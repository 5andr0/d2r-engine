//! Ordered original material facts. No shader selection, CB packing or source authority.
use crate::bank::{Error, Result};
use d2r_assets::{
    gr2::{Node, Reader, Ref},
    model::Model,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct SourceAddress {
    pub section: u32,
    pub offset: u32,
}
fn address(r: Ref) -> Option<SourceAddress> {
    r.valid().then_some(SourceAddress {
        section: r.section,
        offset: r.offset,
    })
}
#[derive(Debug, Serialize)]
pub struct SourcePointer {
    pub storage_offset: u32,
    pub target: Option<SourceAddress>,
}
#[derive(Debug, Serialize)]
pub struct SourceField {
    name: String,
    kind: u32,
    array: u32,
    member_offset: u32,
    declared_type: Option<SourceAddress>,
    storage: SourceAddress,
    bytes: Box<[u8]>,
    pointers: Box<[SourcePointer]>,
    text: Option<String>,
}
impl SourceField {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn kind(&self) -> u32 {
        self.kind
    }
    pub fn array_count(&self) -> u32 {
        self.array
    }
    pub fn declared_type(&self) -> Option<SourceAddress> {
        self.declared_type
    }
    pub fn storage(&self) -> SourceAddress {
        self.storage
    }
    pub fn member_offset(&self) -> u32 {
        self.member_offset
    }
    /// Exact decompressed source storage. Pointer relocation targets are separate.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
    pub fn pointers(&self) -> &[SourcePointer] {
        &self.pointers
    }
}
#[derive(Debug, Serialize)]
pub struct ExtendedFacts {
    present: bool,
    null: bool,
    fields: Box<[SourceField]>,
}
impl ExtendedFacts {
    pub fn present(&self) -> bool {
        self.present
    }
    pub fn is_null(&self) -> bool {
        self.null
    }
    pub fn fields(&self) -> &[SourceField] {
        &self.fields
    }
    pub fn unique(&self, name: &str) -> Result<Option<&SourceField>> {
        let mut hits = self.fields.iter().filter(|v| v.name == name);
        let first = hits.next();
        need(hits.next().is_none(), "ambiguous original material field")?;
        Ok(first)
    }
    pub fn u32(&self, name: &str) -> Result<Option<u32>> {
        self.unique(name)?
            .map(|f| {
                need(
                    f.kind == 20 && f.array == 0 && f.bytes.len() == 4,
                    "original UInt32 field type",
                )?;
                Ok(u32::from_le_bytes(f.bytes.as_ref().try_into().unwrap()))
            })
            .transpose()
    }
}
#[derive(Debug, Serialize)]
pub struct TextureFact {
    pub source: Option<SourceAddress>,
    pub filename_present: bool,
    pub filename_target: Option<SourceAddress>,
    pub filename: Option<String>,
}
#[derive(Debug, Serialize)]
pub struct MapEdge {
    pub usage: String,
    pub material_node: Option<usize>,
}
#[derive(Debug, Serialize)]
pub struct MaterialNode {
    pub source: SourceAddress,
    pub name: String,
    pub extended: ExtendedFacts,
    pub texture: Option<TextureFact>,
    pub maps_present: bool,
    pub maps: Box<[MapEdge]>,
}
#[derive(Debug, Serialize)]
pub struct MeshMaterialFacts {
    pub name: String,
    pub extended: ExtendedFacts,
    pub bindings_present: bool,
    pub bindings: Box<[Option<usize>]>,
}
#[derive(Debug, Serialize)]
pub struct ModelMaterialFacts {
    pub root: ExtendedFacts,
    pub meshes: Box<[MeshMaterialFacts]>,
    pub materials: Box<[MaterialNode]>,
}
fn need(v: bool, msg: &'static str) -> Result<()> {
    if v { Ok(()) } else { Err(Error::Invalid(msg)) }
}
fn object(r: &mut Reader, node: Node, name: &str) -> Result<Node> {
    let f = r.find(node, name)?;
    Ok(r.object(f)?)
}
fn array(r: &mut Reader, node: Node, name: &str) -> Result<Vec<Node>> {
    let f = r.find(node, name)?;
    Ok(r.array(f)?)
}
fn string(r: &mut Reader, node: Node, name: &str) -> Result<String> {
    let f = r.find(node, name)?;
    Ok(r.string(f)?)
}
fn fields(r: &mut Reader, node: Node) -> Result<Box<[SourceField]>> {
    let mut out = Vec::new();
    for m in r.members(node)? {
        let data = node.data.add(m.offset)?;
        let bytes = r.bytes(data, m.size as usize)?.to_vec().into_boxed_slice();
        let mut pointers = Vec::new();
        // Preserve original relocation targets; do not turn flattened audit pointers into source bytes.
        let offsets: &[u32] = match m.kind {
            2 | 8 => &[0],
            3 | 4 => &[4],
            5 => &[0, 8],
            7 => &[0, 12],
            _ => &[],
        };
        let stride = r.element_size(m.kind, m.child)?;
        for item in 0..m.array.max(1) {
            for &offset in offsets {
                let offset = item
                    .checked_mul(stride)
                    .and_then(|v| v.checked_add(offset))
                    .ok_or(Error::Invalid("material pointer offset"))?;
                pointers.push(SourcePointer {
                    storage_offset: offset,
                    target: address(r.pointer(data.add(offset)?)?),
                });
            }
        }
        let text = if m.kind == 8 && m.array == 0 {
            let p = r.pointer(data)?;
            if p.valid() { Some(r.text(p)?) } else { None }
        } else {
            None
        };
        out.push(SourceField {
            name: m.name,
            kind: m.kind,
            array: m.array,
            member_offset: m.offset,
            declared_type: address(m.child),
            storage: address(data).ok_or(Error::Invalid("material field address"))?,
            bytes,
            pointers: pointers.into_boxed_slice(),
            text,
        });
    }
    Ok(out.into_boxed_slice())
}
fn extended(r: &mut Reader, node: Node) -> Result<ExtendedFacts> {
    if !r.has(node, "ExtendedData")? {
        return Ok(ExtendedFacts {
            present: false,
            null: false,
            fields: Box::new([]),
        });
    }
    let ext = object(r, node, "ExtendedData")?;
    if !ext.data.valid() || !ext.type_ref.valid() {
        return Ok(ExtendedFacts {
            present: true,
            null: true,
            fields: Box::new([]),
        });
    }
    Ok(ExtendedFacts {
        present: true,
        null: false,
        fields: fields(r, ext)?,
    })
}
struct Graph {
    done: BTreeMap<(Ref, Ref), usize>,
    active: BTreeSet<(Ref, Ref)>,
    nodes: Vec<MaterialNode>,
}
impl Graph {
    fn visit(&mut self, r: &mut Reader, node: Node, depth: usize) -> Result<Option<usize>> {
        if !node.data.valid() || !node.type_ref.valid() {
            return Ok(None);
        }
        need(depth < 12, "material texture graph depth")?;
        let key = (node.type_ref, node.data);
        need(!self.active.contains(&key), "material texture graph cycle")?;
        if let Some(&id) = self.done.get(&key) {
            return Ok(Some(id));
        }
        need(
            self.nodes.len() + self.active.len() < 4096,
            "material texture graph nodes",
        )?;
        self.active.insert(key);
        let name = string(r, node, "Name")?;
        let ext = extended(r, node)?;
        let texture = if r.has(node, "Texture")? {
            let t = object(r, node, "Texture")?;
            let mut f = TextureFact {
                source: address(t.data),
                filename_present: false,
                filename_target: None,
                filename: None,
            };
            if t.data.valid() && t.type_ref.valid() && r.has(t, "FromFileName")? {
                f.filename_present = true;
                let field = r.find(t, "FromFileName")?;
                need(
                    field.member.kind == 8 && field.member.array == 0,
                    "material texture filename type",
                )?;
                let p = r.pointer(field.data)?;
                f.filename_target = address(p);
                if p.valid() {
                    f.filename = Some(r.text(p)?)
                }
            }
            Some(f)
        } else {
            None
        };
        let maps_present = r.has(node, "Maps")?;
        let mut maps = Vec::new();
        if maps_present {
            for m in array(r, node, "Maps")? {
                let usage = string(r, m, "Usage")?;
                let child = object(r, m, "Map")?;
                maps.push(MapEdge {
                    usage,
                    material_node: self.visit(r, child, depth + 1)?,
                });
            }
        }
        let id = self.nodes.len();
        self.nodes.push(MaterialNode {
            source: address(node.data).unwrap(),
            name,
            extended: ext,
            texture,
            maps_present,
            maps: maps.into_boxed_slice(),
        });
        self.active.remove(&key);
        self.done.insert(key, id);
        Ok(Some(id))
    }
}
pub(crate) fn read(r: &mut Reader, model: &Model) -> Result<ModelMaterialFacts> {
    let root = r.root();
    let ext = extended(r, root)?;
    let nodes = array(r, root, "Meshes")?;
    need(
        nodes.len() == model.meshes.len(),
        "material mesh count join",
    )?;
    let mut graph = Graph {
        done: BTreeMap::new(),
        active: BTreeSet::new(),
        nodes: Vec::new(),
    };
    let mut meshes = Vec::new();
    for (node, decoded) in nodes.into_iter().zip(&model.meshes) {
        let name = string(r, node, "Name")?;
        need(name == decoded.name, "material mesh index/name join")?;
        let extended = extended(r, node)?;
        let bindings_present = r.has(node, "MaterialBindings")?;
        let mut bindings = Vec::new();
        if bindings_present {
            for b in array(r, node, "MaterialBindings")? {
                let m = object(r, b, "Material")?;
                bindings.push(graph.visit(r, m, 0)?);
            }
        }
        for group in &decoded.groups {
            need(
                (group.material as usize) < bindings.len(),
                "material group index join",
            )?;
        }
        meshes.push(MeshMaterialFacts {
            name,
            extended,
            bindings_present,
            bindings: bindings.into_boxed_slice(),
        });
    }
    let facts = ModelMaterialFacts {
        root: ext,
        meshes: meshes.into_boxed_slice(),
        materials: graph.nodes.into_boxed_slice(),
    };
    // Independently retain source graph and check its ordered flattening against the unchanged decoder.
    for (mesh, decoded) in facts.meshes.iter().zip(&model.meshes) {
        for group in &decoded.groups {
            let mut flat = BTreeMap::new();
            facts.flatten(mesh.bindings[group.material as usize], "", &mut flat)?;
            need(
                flat == group.texture_maps,
                "material texture graph/group join",
            )?;
        }
    }
    Ok(facts)
}
impl ModelMaterialFacts {
    pub fn binding(&self, mesh: usize, material: u32) -> Result<&MaterialNode> {
        let mesh = self
            .meshes
            .get(mesh)
            .ok_or(Error::Invalid("material mesh index"))?;
        let id = mesh
            .bindings
            .get(material as usize)
            .and_then(|v| *v)
            .ok_or(Error::Invalid("missing selected material node"))?;
        self.materials
            .get(id)
            .ok_or(Error::Invalid("material node index"))
    }
    fn flatten(
        &self,
        id: Option<usize>,
        usage: &str,
        out: &mut BTreeMap<String, String>,
    ) -> Result<()> {
        if let Some(id) = id {
            let n = self
                .materials
                .get(id)
                .ok_or(Error::Invalid("material graph node index"))?;
            if let Some(t) = &n.texture {
                if let Some(path) = &t.filename {
                    if !path.is_empty() {
                        out.insert(usage.into(), path.clone());
                    }
                }
            }
            for edge in &n.maps {
                self.flatten(edge.material_node, &edge.usage, out)?;
            }
        }
        Ok(())
    }
    pub(crate) fn accounted_bytes(&self) -> Result<u64> {
        fn add(n: &mut u64, b: usize) -> Result<()> {
            *n = n
                .checked_add(b as u64)
                .ok_or(Error::Invalid("material facts byte count"))?;
            Ok(())
        }
        fn array_bytes<T>(n: usize) -> Result<usize> {
            n.checked_mul(std::mem::size_of::<T>())
                .ok_or(Error::Invalid("material facts allocation size"))
        }
        fn fields(n: &mut u64, e: &ExtendedFacts) -> Result<()> {
            add(n, array_bytes::<SourceField>(e.fields.len())?)?;
            for f in &e.fields {
                add(n, f.name.capacity())?;
                add(n, f.bytes.len())?;
                add(n, array_bytes::<SourcePointer>(f.pointers.len())?)?;
                if let Some(s) = &f.text {
                    add(n, s.capacity())?;
                }
            }
            Ok(())
        }
        let mut n = std::mem::size_of::<Self>() as u64;
        fields(&mut n, &self.root)?;
        add(&mut n, array_bytes::<MeshMaterialFacts>(self.meshes.len())?)?;
        for m in &self.meshes {
            add(&mut n, m.name.capacity())?;
            fields(&mut n, &m.extended)?;
            add(&mut n, array_bytes::<Option<usize>>(m.bindings.len())?)?;
        }
        add(&mut n, array_bytes::<MaterialNode>(self.materials.len())?)?;
        for m in &self.materials {
            add(&mut n, m.name.capacity())?;
            fields(&mut n, &m.extended)?;
            if let Some(t) = &m.texture {
                if let Some(s) = &t.filename {
                    add(&mut n, s.capacity())?;
                }
            }
            add(&mut n, array_bytes::<MapEdge>(m.maps.len())?)?;
            for e in &m.maps {
                add(&mut n, e.usage.capacity())?;
            }
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(name: &str, kind: u32, array: u32, bytes: &[u8]) -> SourceField {
        SourceField {
            name: name.into(),
            kind,
            array,
            member_offset: 0,
            declared_type: None,
            storage: SourceAddress {
                section: 0,
                offset: 4,
            },
            bytes: bytes.into(),
            pointers: Box::new([]),
            text: None,
        }
    }
    fn ext(fields: Vec<SourceField>) -> ExtendedFacts {
        ExtendedFacts {
            present: true,
            null: false,
            fields: fields.into_boxed_slice(),
        }
    }
    #[test]
    fn typed_presence_bits_duplicates_and_width_are_distinct() {
        let a = ext(vec![
            f("modelType", 20, 0, &u32::MAX.to_le_bytes()),
            f("zero", 20, 0, &[0; 4]),
            f("signed", 19, 0, &[0; 4]),
            f("array", 20, 1, &[0; 4]),
            f("short", 20, 0, &[0; 2]),
            f("duplicate", 20, 0, &[0; 4]),
            f("duplicate", 20, 0, &[1; 4]),
            f("negativeZero", 10, 0, &0x80000000u32.to_le_bytes()),
            f("nanPayload", 10, 0, &0x7fc00123u32.to_le_bytes()),
        ]);
        assert_eq!(a.u32("modelType").unwrap(), Some(u32::MAX));
        assert_eq!(a.u32("zero").unwrap(), Some(0));
        assert_eq!(a.u32("absent").unwrap(), None);
        for n in ["signed", "array", "short", "duplicate"] {
            assert!(a.u32(n).is_err());
        }
        assert_eq!(
            a.fields()
                .iter()
                .filter(|v| v.name() == "duplicate")
                .count(),
            2
        );
        assert_eq!(
            a.unique("negativeZero").unwrap().unwrap().bytes(),
            0x80000000u32.to_le_bytes()
        );
        assert_eq!(
            a.unique("nanPayload").unwrap().unwrap().bytes(),
            0x7fc00123u32.to_le_bytes()
        );
        let absent = ExtendedFacts {
            present: false,
            null: false,
            fields: Box::new([]),
        };
        let null = ExtendedFacts {
            present: true,
            null: true,
            fields: Box::new([]),
        };
        assert!(!absent.present());
        assert!(null.present() && null.is_null());
        assert_eq!(absent.u32("modelType").unwrap(), None);
    }
    // Deliberately tiny authored GR2 graph controls, never production geometry or an original oracle.
    fn graph_reader(count: usize, cycle: bool, duplicate_edge: bool) -> Reader {
        fn put(b: &mut [u8], at: usize, n: u32) {
            b[at..at + 4].copy_from_slice(&n.to_le_bytes())
        }
        let mut data = vec![0u8; 264];
        let mut fix = Vec::<(u32, u32)>::new();
        fn text(data: &mut Vec<u8>, s: &str) -> u32 {
            let n = data.len() as u32;
            data.extend_from_slice(s.as_bytes());
            data.push(0);
            n
        }
        let names = ["Name", "Maps", "Usage", "Map"].map(|s| text(&mut data, s));
        for (at, kind, name, child) in [
            (0, 8, names[0], None),
            (44, 3, names[1], Some(132)),
            (132, 8, names[2], None),
            (176, 2, names[3], Some(0)),
        ] {
            put(&mut data, at, kind);
            fix.push(((at + 4) as u32, name));
            if let Some(child) = child {
                fix.push(((at + 12) as u32, child));
            }
        }
        let name = text(&mut data, "material");
        let usage = text(&mut data, "AlbedoTexture");
        let nodes = data.len();
        data.resize(nodes + count * 20, 0);
        for i in 0..count {
            fix.push(((nodes + i * 20) as u32, name));
            let target = if i + 1 < count {
                Some(i + 1)
            } else if cycle {
                Some(0)
            } else {
                None
            };
            if let Some(target) = target {
                let edges = if duplicate_edge && i == 0 { 2 } else { 1 };
                let rows = data.len();
                data.resize(rows + edges * 16, 0);
                put(&mut data, nodes + i * 20 + 8, edges as u32);
                fix.push(((nodes + i * 20 + 12) as u32, rows as u32));
                for e in 0..edges {
                    fix.push(((rows + e * 16) as u32, usage));
                    fix.push(((rows + e * 16 + 8) as u32, (nodes + target * 20) as u32));
                }
            }
        }
        let mut file = vec![0u8; 148];
        file[..16].copy_from_slice(&[
            0xe5, 0x9b, 0x49, 0x5e, 0x6f, 0x63, 0x1f, 0x14, 0x1e, 0x13, 0xeb, 0xa9, 0x90, 0xbe,
            0xed, 0xc4,
        ]);
        put(&mut file, 32, 7);
        put(&mut file, 44, 72);
        put(&mut file, 48, 1);
        put(&mut file, 64, nodes as u32);
        put(&mut file, 108, 148);
        put(&mut file, 112, data.len() as u32);
        put(&mut file, 116, data.len() as u32);
        put(&mut file, 132, (148 + data.len()) as u32);
        put(&mut file, 136, fix.len() as u32);
        file.extend(data);
        for (at, to) in fix {
            file.extend(at.to_le_bytes());
            file.extend(0u32.to_le_bytes());
            file.extend(to.to_le_bytes());
        }
        let len = file.len() as u32;
        put(&mut file, 36, len);
        Reader::new(&file).unwrap()
    }
    fn graph() -> Graph {
        Graph {
            done: BTreeMap::new(),
            active: BTreeSet::new(),
            nodes: Vec::new(),
        }
    }
    #[test]
    fn original_reference_graph_preserves_order_sharing_and_rejects_cycles_depth() {
        let mut r = graph_reader(2, false, true);
        let root = r.root();
        let mut g = graph();
        let id = g.visit(&mut r, root, 0).unwrap().unwrap();
        assert_eq!(g.nodes.len(), 2);
        assert_eq!(g.nodes[id].maps.len(), 2);
        assert_eq!(
            g.nodes[id].maps[0].material_node,
            g.nodes[id].maps[1].material_node
        );
        assert!(g.nodes[id].maps_present);
        assert!(!g.nodes[id].extended.present());
        for (n, cycle, reason) in [(2, true, "cycle"), (13, false, "depth")] {
            let mut r = graph_reader(n, cycle, false);
            let root = r.root();
            assert!(
                graph()
                    .visit(&mut r, root, 0)
                    .unwrap_err()
                    .to_string()
                    .contains(reason)
            );
        }
        let mut r = graph_reader(2, false, false);
        let invalid = Node {
            type_ref: r.root().type_ref,
            data: Ref {
                section: 0,
                offset: u32::MAX,
            },
        };
        assert!(graph().visit(&mut r, invalid, 0).is_err());
    }
    #[test]
    fn selected_material_binding_is_explicit_and_accounted() {
        let facts = ModelMaterialFacts {
            root: ext(vec![f("modelType", 20, 0, &2u32.to_le_bytes())]),
            meshes: vec![MeshMaterialFacts {
                name: "mesh".into(),
                extended: ext(vec![]),
                bindings_present: true,
                bindings: vec![None, Some(0)].into_boxed_slice(),
            }]
            .into_boxed_slice(),
            materials: vec![MaterialNode {
                source: SourceAddress {
                    section: 0,
                    offset: 8,
                },
                name: "material".into(),
                extended: ext(vec![]),
                texture: None,
                maps_present: false,
                maps: Box::new([]),
            }]
            .into_boxed_slice(),
        };
        assert!(facts.binding(1, 0).is_err());
        assert!(facts.binding(0, 0).is_err());
        assert!(facts.binding(0, 2).is_err());
        assert_eq!(facts.binding(0, 1).unwrap().name, "material");
        assert!(facts.accounted_bytes().unwrap() > std::mem::size_of_val(&facts) as u64);
    }
}
