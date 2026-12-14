//! Finite retained background guards; CPU source checks, never physical authority.
//! Construction authenticates immutable original owners. Preparation repeats the
//! predicate and execution-shape checks. Serialized reports cannot construct it.
use crate::caller_projection::{
    CallerCapability, CallerProjectionReport, ProjectedOperation, UnreadResource,
};
use crate::resource_contract::{CallerContract, RegisterClass, ResourceContractKind as K};
use crate::{Error, Result, SourceIdentity, SourceShader, Stage, sha256};
use ir::Expression as E;
use iridia_naga as ir;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const BACKGROUND_GUARD_REVISION: &str = "retained177-background-three-draw-guards-v1";
const SHAPE: &str = "sha256:ba7fe1104870d4bcdb9a58f7115f548dfb025875bf40f4fdcf36f282611d114a";
const PS: &str = "7a396f77cfddbd13aec8f29a33bc1a3262a557fca37dcb8ada0fa97458b5fd1d";
const VS: &str = "86f4e86f236d3c5ae512733c3d54e319f08e6c8c299057eebbb3b6708e262340";
// SHA-256 of exact UTF-8 keys in the authenticated inventory, without normalization.
const PACKET_NAME: &str = "e5743dd991707e059a0c3ef6d9c4ab0a7b228c8fd8775dd25fdada43ff51b49a";
const BASE_NAME: &str = "ed373ab62124a35417d445e65bdb5ccbaea197ba3517108c73bea68193ae4319";
const UNIT_NAME: &str = "3d7bf8304f79a86e1ecf64aee2630669eee2cc5cd65b70e8f51acf7a20ce61be";
const COMMAND_NAME: &str = "b635f4528297d5df452332741213c43d562310aabf7f9cb312b9ca32cb2c4dad";
const BANKS: [[&str; 3]; 2] = [
    [
        "773bd37459109d37c59418ac778f87d5803b4501bcbcb80398237c43e16d7b43",
        "773bd37459109d37c59418ac778f87d5803b4501bcbcb80398237c43e16d7b43",
        "b7edf5a7cfc06268bb4e8400245ddda8e361ab583fcd9dca71d7eae60031fd8f",
    ],
    [
        "ec1c48383641cf3b4fed3aa304d9f93a2f8972a814fb1074b70fbdd9169d746f",
        "ec1c48383641cf3b4fed3aa304d9f93a2f8972a814fb1074b70fbdd9169d746f",
        "96143dedbc53fb53de1e12d8e184ab42f6db7f63e66a2ba73e50ec4dc7e702d7",
    ],
];
const SITES: [(usize, u32); 16] = [
    (3180, 32),
    (3591, 32),
    (3715, 32),
    (3807, 32),
    (3897, 32),
    (4058, 31),
    (4393, 30),
    (4576, 32),
    (19402, 40),
    (19455, 40),
    (19521, 40),
    (19598, 40),
    (20844, 33),
    (20881, 33),
    (20931, 33),
    (20993, 33),
];
fn bad(s: impl Into<String>) -> Error {
    Error::Unsupported(s.into())
}
fn require(b: bool, s: &str) -> Result<()> {
    if b { Ok(()) } else { Err(bad(s)) }
}
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
#[derive(Deserialize)]
struct Pin {
    bytes: usize,
    sha256: String,
}

type Shapes = BTreeMap<usize, String>;

struct Fixtures {
    pins: BTreeMap<String, Pin>,
    shapes: Shapes,
}

fn checked_bytes(reader: impl Read, size: usize, digest: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(size + 1);
    reader.take(size as u64 + 1).read_to_end(&mut bytes)?;
    require(
        bytes.len() == size && sha256(&bytes) == digest,
        "background438 required input size or SHA-256 mismatch",
    )?;
    Ok(bytes)
}

fn read_pinned(path: &Path, size: usize, digest: &str) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    require(
        file.metadata()?.is_file(),
        "background438 regular file required",
    )?;
    checked_bytes(file, size, digest)
}

impl Fixtures {
    fn load() -> Result<Self> {
        let root = std::env::var_os("D2R_BACKGROUND_GUARD_FIXTURES")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| bad("background438 absolute D2R_BACKGROUND_GUARD_FIXTURES required"))?;
        let pins = read_pinned(
            &root.join("background_pins438.json"),
            3972,
            "dee6e444266c671fafbae21b355f3e180efa63546599d6cc3125eb1f7bdf6bb9",
        )?;
        let shapes = read_pinned(
            &root.join("background_shapes438.json"),
            9068,
            "cdecae73a4791fa45e877116dd383fd212ea13863185a5e4d9fdab0f289d95d4",
        )?;
        let out = Self {
            pins: serde_json::from_slice(&pins)?,
            shapes: serde_json::from_slice(&shapes)?,
        };
        require(
            out.pins.len() == 21 && out.shapes.len() == 206,
            "background438 incomplete fixture inventory",
        )?;
        Ok(out)
    }

    fn name(&self, digest: &str) -> Result<&str> {
        let mut matches = self
            .pins
            .keys()
            .filter(|key| sha256(key.as_bytes()) == digest);
        let key = matches
            .next()
            .ok_or_else(|| bad("background438 missing role"))?;
        require(matches.next().is_none(), "background438 ambiguous role")?;
        Ok(key)
    }
}

struct SourceNames {
    packet: String,
    base: String,
    unit: String,
    command: String,
}

/// Immutable retained inactive-family inputs. No deserialization, mutable accessor,
/// arbitrary view constructor, UNIT witness, current-frame t8 or upload permission.
pub struct BackgroundOwnedInputs {
    sources: BTreeMap<String, Arc<[u8]>>,
    names: SourceNames,
    shapes: Shapes,
    banks: [[Arc<[u8]>; 3]; 2],
    counts: Arc<[u8]>,
    indices: Arc<[u8]>,
    initial_unit: Arc<[u8]>,
    associations: Value,
}
impl BackgroundOwnedInputs {
    /// Boundary for the cold source loader: complete original owners, not receipts.
    /// Exact source authentication is repeated here independently of the renderer.
    /// D2R_BACKGROUND_GUARD_FIXTURES must point to an absolute directory containing
    /// both pinned JSON files. Read once per owner, never during preparation.
    pub fn authenticate(
        sources: BTreeMap<String, Arc<[u8]>>,
        banks: [[Arc<[u8]>; 3]; 2],
        counts: Arc<[u8]>,
        indices: Arc<[u8]>,
        initial_unit: Arc<[u8]>,
    ) -> Result<Arc<Self>> {
        let fixtures = Fixtures::load()?;
        authenticate_sources(&sources, &fixtures.pins)?;
        let names = SourceNames {
            packet: fixtures.name(PACKET_NAME)?.to_owned(),
            base: fixtures.name(BASE_NAME)?.to_owned(),
            unit: fixtures.name(UNIT_NAME)?.to_owned(),
            command: fixtures.name(COMMAND_NAME)?.to_owned(),
        };
        let associations = associations(&sources, &names.packet)?;
        let out = Arc::new(Self {
            sources,
            names,
            shapes: fixtures.shapes,
            banks,
            counts,
            indices,
            initial_unit,
            associations,
        });
        out.recheck()?;
        Ok(out)
    }
    fn recheck(&self) -> Result<()> {
        // Full source authentication occurred before private construction. All source
        // Arcs remain retained here and cannot be replaced through this API. Re-read
        // actual predicate bytes and final-bank hashes at each preparation boundary.
        let base = &self.sources[&self.names.base];
        require(
            base.len() == 256_467_912 && word(base, 256_467_908) == 0,
            "background438 original complete packet point_count0/EOF",
        )?;
        let cmd: Value = serde_json::from_slice(&self.sources[&self.names.command])?;
        require(
            cmd["environment"]["D2R_BANK_UNIT_LIGHT"] == "1",
            "background438 explicit global storage request",
        )?;
        require(
            self.counts.as_ref() == [0, 0, 0, 1] && self.indices.as_ref() == [0u8; 1024],
            "background438 original inactive storage producer bytes",
        )?;
        require(
            Arc::ptr_eq(&self.initial_unit, &self.sources[&self.names.unit]),
            "background438 initialt8 must retain original owner",
        )?;
        for (extent, banks) in self.banks.iter().enumerate() {
            for (draw, b) in banks.iter().enumerate() {
                require(b.len() == 43008, "background438 actual bank extent")?;
                require(
                    word(b, 16 * 1536 + 320) == 0,
                    "background438 actual PSb2 mask must be zero",
                )?;
                require(
                    word(b, 24 * 1536 + 216) == 1 && word(b, 24 * 1536 + 220) == 1,
                    "background438 actual uint1x1 grid required",
                )?;
                require(
                    sha256(b) == BANKS[extent][draw],
                    "background438 final owner/source draw/extent association",
                )?;
            }
        }
        Ok(())
    }
    pub fn counts(&self) -> &Arc<[u8]> {
        &self.counts
    }
    pub fn indices(&self) -> &Arc<[u8]> {
        &self.indices
    }
    pub fn initial_unit(&self) -> &Arc<[u8]> {
        &self.initial_unit
    }
    pub fn banks(&self, derived1080: bool) -> &[Arc<[u8]>; 3] {
        &self.banks[usize::from(derived1080)]
    }
    fn evidence(&self) -> Value {
        json!({"domain":BACKGROUND_GUARD_REVISION,"revision":"438-finite-emit-dependencies-v1","cohort":sha256(&self.sources[&self.names.packet]),"source_generation":1,"associations":self.associations,"banks":self.banks.each_ref().map(|b|b.each_ref().map(|v|sha256(v))),"counts":sha256(&self.counts),"indices":sha256(&self.indices),"initialt8":sha256(&self.initial_unit),"predicates":{"mask":0,"grid_uint":[1,1],"t4_element":0,"t4_midbyte":0},"views":[[4,0,1,4,4],[5,0,1,1024,1024],[8,0,4,16,64]],"storage_provenance":"explicit retained inactive SourceBank45; global UNIT storage request distinct from bank UNIT=false","historical_override_absence_proved":false,"current_frame_t8_resolved":false,"physical_upload_permit":false})
    }
}
fn authenticate_sources(
    sources: &BTreeMap<String, Arc<[u8]>>,
    pins: &BTreeMap<String, Pin>,
) -> Result<()> {
    require(
        sources.len() == pins.len(),
        "background438 complete original owner inventory",
    )?;
    for (name, pin) in pins {
        let b = sources
            .get(name)
            .ok_or_else(|| bad("background438 missing original owner"))?;
        require(
            b.len() == pin.bytes && sha256(b) == pin.sha256,
            "background438 original owner authentication",
        )?;
    }
    Ok(())
}
/// Parse the pinned original three-draw packet, retaining raw geometry, material
/// and bank associations in order. The full packet pin authenticates mip content.
fn associations(sources: &BTreeMap<String, Arc<[u8]>>, packet: &str) -> Result<Value> {
    let b = sources
        .get(packet)
        .ok_or_else(|| bad("background438 missing three-draw packet"))?;
    require(
        b.len() == 5_518_836
            && sha256(b) == "f51d1dbb88c6e4283fcc4ed2593a6fc5b5414baf186cc4c7b83c01db69556e2f",
        "background438 three-draw source owner",
    )?;
    let mut at = 12;
    require(
        &b[..8] == b"D2BG1771" && word(b, 8) == 3,
        "background438 draw tag/order",
    )?;
    fn take<'a>(b: &'a [u8], at: &mut usize, n: usize) -> Result<&'a [u8]> {
        let end = at
            .checked_add(n)
            .filter(|e| *e <= b.len())
            .ok_or_else(|| bad("background438 packet range"))?;
        let out = &b[*at..end];
        *at = end;
        Ok(out)
    }
    let mut rows = vec![];
    for (draw, (cull, nv, ni)) in [(3u32, 99u32, 384u32), (3, 99, 384), (1, 1971, 8415)]
        .into_iter()
        .enumerate()
    {
        let hdr = take(b, &mut at, 12)?;
        require(
            [word(hdr, 0), word(hdr, 4), word(hdr, 8)] == [cull, nv, ni],
            "background438 raw draw association",
        )?;
        let bank = take(b, &mut at, 43008)?;
        let vb = take(b, &mut at, nv as usize * 20)?;
        let ib = take(b, &mut at, ni as usize * 4)?;
        let material_start = at;
        let n = word(take(b, &mut at, 4)?, 0);
        require(n == 3, "background438 local material count")?;
        let mut descs = vec![];
        for _ in 0..n {
            let d = take(b, &mut at, 32)?;
            let desc: [u32; 8] = std::array::from_fn(|i| word(d, 4 * i));
            require(
                desc[2] == 2 && desc[5] == 1 && desc[6] <= 14,
                "background438 local material shape",
            )?;
            descs.push(desc);
            for _ in 0..desc[6] {
                let size = u64::from_le_bytes(take(b, &mut at, 8)?.try_into().unwrap());
                take(
                    b,
                    &mut at,
                    usize::try_from(size).map_err(|_| bad("background438 mip extent"))?,
                )?;
            }
        }
        rows.push(json!({"order":draw,"block":243+draw,"cull":cull,"raw_vertex20_sha256":sha256(vb),"indices_sha256":sha256(ib),"source_bank_sha256":sha256(bank),"material_sha256":sha256(&b[material_start..at]),"material_descriptors":descs}));
    }
    require(at == b.len(), "background438 exact three-draw EOF")?;
    Ok(json!(rows))
}

/// Non-deserializable finite capability, owning the actual immutable inputs and
/// the independently sealed, unchanged Standard null39 rule.
pub struct BackgroundGuardCapability {
    owner: Arc<BackgroundOwnedInputs>,
    null39: CallerCapability,
    vertex: SourceIdentity,
    fragment: SourceIdentity,
    declarations: Value,
    vertex_declarations: Value,
    draw: usize,
    derived1080: bool,
}
impl BackgroundGuardCapability {
    pub fn seal(
        owner: Arc<BackgroundOwnedInputs>,
        vs: &SourceShader,
        ps: &SourceShader,
        null39: CallerCapability,
        physical: &CallerContract,
        draw: usize,
        derived1080: bool,
    ) -> Result<Self> {
        require(draw < 3, "background438 exact retained draw selection")?;
        owner.recheck()?;
        require(
            vs.identity().stage == Stage::Vertex
                && vs.identity().dxbc_sha256 == VS
                && ps.identity().stage == Stage::Fragment
                && ps.identity().dxbc_sha256 == PS,
            "background438 original shader pair",
        )?;
        for (shader, path, parent, bytes, offset, count) in [
            (
                vs,
                "data/hd/shaders/vs_models_v.bin",
                "9cedad26a9cbdafad11f960a624842cd526914b0d612c5cca27fc3c463f5c555",
                31684,
                400,
                1440,
            ),
            (
                ps,
                "data/hd/shaders/ps_models_p.bin",
                "af7daf1fd88d3e76460e2a22e497eedcd3e4a4e94299654b21bcf717196d958a",
                12012288,
                1360,
                57752,
            ),
        ] {
            let id = shader.identity();
            require(
                id.path == path
                    && id.resource_sha256 == parent
                    && id.resource_bytes == bytes
                    && id.offset == offset
                    && id.byte_count == count,
                "background438 exact original parent/range identity",
            )?;
        }
        let e = null39.evidence();
        require(
            e.profile == "standard-rock0-source-profile-v1"
                && e.fixtures.len() == 1
                && e.fixtures[0].binding == 71
                && e.unit_consumed_t4.is_none()
                && e.null_buffers.is_empty(),
            "background438 separately sealed Standard null39 required",
        )?;
        validate_physical(physical)?;
        let (mut p, _) = crate::prepare::bound_controlled_program(ps, physical)?;
        check_execution(&p, &owner.shapes)?;
        // Revalidate null39's exact fifty sites through the existing independent rule.
        crate::caller_projection::apply_caller_projection(&mut p, &null39).map_err(bad)?;
        let declarations = crate::prepare::source_declarations(&crate::lift(ps)?)?;
        let vertex_declarations = crate::prepare::source_declarations(&crate::lift(vs)?)?;
        Ok(Self {
            owner,
            null39,
            vertex: vs.identity().clone(),
            fragment: ps.identity().clone(),
            declarations,
            vertex_declarations,
            draw,
            derived1080,
        })
    }
    pub fn evidence(&self) -> Value {
        json!({"inputs":self.owner.evidence(),"selected_draw":self.draw,"derived1080":self.derived1080,"vertex":self.vertex,"fragment":self.fragment,"fragment_declarations":self.declarations,"vertex_declarations":self.vertex_declarations,"null39":self.null39.evidence(),"nulls":[{"slots":[30,31,32],"dimension":"Texture2D","format":"R32G32B32A32_FLOAT","layers":0},{"slots":[33],"dimension":"TextureCube","format":"R32G32B32A32_FLOAT","layers":0},{"slots":[40],"dimension":"Texture2DArray","format":"R32G32B32A32_FLOAT","layers":1}],"descriptor_fields":{"is_null":true,"mips":1,"first_slice":0,"most_detailed_mip":0,"mapping":5768,"plane":0,"min_lod_bits":0},"exact_sites":16,"separate_null39_sites":50,"physical_authority":false})
    }
    pub(crate) fn null39(&self) -> &CallerCapability {
        &self.null39
    }
    pub(crate) fn recheck(
        &self,
        owner: &Arc<BackgroundOwnedInputs>,
        vs: &SourceShader,
        ps: &SourceShader,
    ) -> Result<()> {
        require(
            Arc::ptr_eq(owner, &self.owner),
            "background438 foreign/replaced byte owner",
        )?;
        owner.recheck()?;
        require(
            vs.identity() == &self.vertex && ps.identity() == &self.fragment,
            "background438 stale source/capability",
        )
    }
}
pub(crate) fn validate_physical(c: &CallerContract) -> Result<()> {
    require(
        c.resources.len() == 34,
        "background438 complete original physical caller",
    )?;
    for (slot, bytes, stride, count) in [(4, 4, 4, 1), (5, 1024, 1024, 1), (8, 64, 16, 4)] {
        let row = c
            .resources
            .iter()
            .find(|r| r.class == RegisterClass::ShaderResource && r.register == slot)
            .ok_or_else(|| bad("background438 storage view absent"))?;
        let view = match &row.resource {
            K::StructuredBuffer { stride_bytes, view } if slot != 8 && *stride_bytes == stride => {
                view
            }
            K::TypedBuffer { format, view } if slot == 8 && format == "R32G32B32A32_FLOAT" => view,
            _ => {
                return Err(bad(
                    "background438 retained inactive storage family required",
                ));
            }
        };
        require(
            row.group == 1
                && row.binding == 32 + slot
                && row.space == 0
                && row.count == 1
                && view.source_first_element == 0
                && view.source_num_elements == count
                && view.source_stride_bytes == u64::from(stride)
                && view.source_resource_bytes == bytes,
            "background438 foreign/active storage view",
        )?;
    }
    for slot in [30, 31, 32, 33, 40] {
        let r = c
            .resources
            .iter()
            .find(|r| r.class == RegisterClass::ShaderResource && r.register == slot)
            .ok_or_else(|| bad("background438 original NULL declaration absent"))?;
        if let K::UnreadDeclaration {
            reason: crate::resource_contract::UnreadReason::UnobservedSourceBranch,
            ..
        } = &r.resource
        {
            continue;
        }
        let dimension = if slot == 33 { "cube" } else { "d2" };
        require(
            matches!(&r.resource,K::Texture{dimension:d,arrayed,multisampled:false,sample} if d==dimension&&*arrayed==(slot==40)&&sample=="float"),
            "background438 exact retained NULL view",
        )?;
    }
    Ok(())
}

/// Finite shape proof: exact dependency templates plus executable Emit/CFG audit.
/// The final module pin seals every other store/clobber/arithmetic/declaration;
/// source hash and operation counts by themselves never admit a projection.
fn check_execution(p: &iridia::Program, shapes: &Shapes) -> Result<()> {
    require(
        p.stage == iridia::Stage::Pixel
            && p.provenance.source_hash.as_deref() == Some(&format!("sha256:{PS}")),
        "background438 execution source",
    )?;
    p.precision
        .validate(&p.module, p.provenance.source_hash.as_deref())
        .map_err(bad)?;
    require(
        p.module.functions.is_empty()
            && p.module.entry_points.len() == 1
            && p.interface.resources.len() == 34,
        "background438 exact entry/declaration set",
    )?;
    let f = &p.module.entry_points[0].function;
    check_stores(f)?;
    for (&i, expected) in shapes {
        let e = f
            .expressions
            .iter()
            .find(|(h, _)| h.index() == i)
            .ok_or_else(|| bad("background438 dependency missing"))?
            .1;
        let actual: String = format!("{e:?}")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        require(
            &actual == expected,
            "background438 altered mask/grid/index/count/loop dependency",
        )?;
    }
    let mut targets = BTreeMap::new();
    for (h, e) in f.expressions.iter() {
        let (image, gather) = match e {
            E::ImageSample { image, gather, .. } => (*image, gather.is_some()),
            E::ImageLoad { image, .. } | E::ImageQuery { image, .. } => (*image, true),
            _ => continue,
        };
        let E::GlobalVariable(g) = f.expressions[image] else {
            return Err(bad("background438 indirect image operation"));
        };
        let slot = p.module.global_variables[g]
            .binding
            .ok_or_else(|| bad("background438 image binding"))?
            .binding;
        if [30, 31, 32, 33, 40].contains(&slot) {
            require(!gather, "background438 extra read/query/gather")?;
            targets.insert(h.index(), slot);
        }
    }
    require(
        targets == SITES.into(),
        "background438 exact sixteen result expressions",
    )?;
    let mut seen = BTreeMap::new();
    walk(&f.body, &targets, &mut seen, false, false, false)?;
    require(
        seen == targets.iter().map(|(h, s)| (*h, (*s, 1))).collect(),
        "background438 moved/hoisted/extra/missing Emit",
    )?;
    require(
        iridia::precision::module_identity(&p.module) == SHAPE,
        "background438 altered complete lifted execution/declarations/dependencies",
    )?;
    Ok(())
}

/// Exact producer-to-use stores in the inspected lift. This checks the mutable
/// temporary lanes as well as the pure expression dependencies: cb10[13].zw
/// reaches the clamp/address, t4 reaches r4.w, and mask/count lanes remain
/// unmodified through their actual condition loads. No values are evaluated.
fn check_stores(f: &ir::Function) -> Result<()> {
    fn stores(b: &ir::Block, out: &mut Vec<(usize, usize)>) {
        for s in b {
            match s {
                ir::Statement::Store { pointer, value } => {
                    out.push((pointer.index(), value.index()))
                }
                ir::Statement::If { accept, reject, .. } => {
                    stores(accept, out);
                    stores(reject, out);
                }
                ir::Statement::Loop {
                    body, continuing, ..
                } => {
                    stores(body, out);
                    stores(continuing, out);
                }
                ir::Statement::Block(b) => stores(b, out),
                ir::Statement::Switch { cases, .. } => {
                    for c in cases {
                        stores(&c.body, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut writes = vec![];
    stores(&f.body, &mut writes);
    let expression = |i| {
        f.expressions
            .iter()
            .find(|(h, _)| h.index() == i)
            .map(|(_, e)| e)
    };
    let target = |i| match expression(i) {
        Some(E::LocalVariable(local)) => Some((local.index(), None)),
        Some(E::AccessIndex { base, index }) => match f.expressions[*base] {
            E::LocalVariable(local) => Some((local.index(), Some(*index))),
            _ => None,
        },
        _ => None,
    };
    // Inclusive source-expression intervals, ending at each actual use. Whole
    // vector writes also count as writes to the protected lane and must refuse.
    for (local, lane, start, end, expected) in [
        (4, 3, 2358, 17664, (2360, 2358)),    // t4 -> r4.w -> ubfe
        (5, 1, 2378, 2386, (2379, 2378)),     // mask&16 -> r5.y -> if
        (5, 2, 2380, 20515, (2381, 2380)),    // mask&2 -> r5.z -> if
        (8, 1, 17691, 18687, (17692, 17691)), // ubfe middle byte -> r8.y
        (8, 0, 18679, 18684, (18681, 18679)), // zero -> entry counter
    ] {
        let actual: Vec<_> = writes
            .iter()
            .copied()
            .filter(|(ptr, value)| {
                (*value >= start && *value <= end)
                    && target(*ptr).is_some_and(|(l, component)| {
                        l == local && component.is_none_or(|c| c == lane)
                    })
            })
            .collect();
        require(
            actual == [expected],
            "background438 protected source lane overwritten/moved",
        )?;
    }
    let actual: Vec<_> = writes
        .into_iter()
        .filter(|(_, value)| (2243..=2386).contains(value))
        .collect();
    require(
        actual
            == [
                (2253, 2252),
                (2255, 2254),
                (2268, 2267),
                (2270, 2269),
                (2282, 2281),
                (2284, 2283),
                (2311, 2310),
                (2321, 2320),
                (2323, 2322),
                (2338, 2336),
                (2360, 2358),
                (2367, 2365),
                (2379, 2378),
                (2381, 2380),
            ],
        "background438 altered grid/address/mask store dependency schedule",
    )
}
fn entry_break(body: &ir::Block) -> bool {
    let mut found = false;
    for s in body {
        match s {
            ir::Statement::Emit(_) => {}
            ir::Statement::Store { pointer, value }
                if pointer.index() == 18693 && value.index() == 18691 => {}
            ir::Statement::If {
                condition,
                accept,
                reject,
            } if condition.index() == 18698 && !found => {
                if accept.len() != 1
                    || !matches!(accept[0], ir::Statement::Break)
                    || !reject.is_empty()
                {
                    return false;
                }
                found = true;
                break;
            }
            _ => return false,
        }
    }
    found
}
fn walk(
    b: &ir::Block,
    targets: &BTreeMap<usize, u32>,
    seen: &mut BTreeMap<usize, (u32, usize)>,
    mask16: bool,
    mask2: bool,
    count_break: bool,
) -> Result<()> {
    for s in b {
        match s {
            ir::Statement::Emit(r) => {
                for h in r.clone() {
                    if let Some(&slot) = targets.get(&h.index()) {
                        require(
                            match slot {
                                30..=32 => mask16,
                                33 => mask2,
                                40 => count_break,
                                _ => false,
                            },
                            "background438 sample evaluation escaped actual guard",
                        )?;
                        let n = seen.entry(h.index()).or_insert((slot, 0));
                        n.1 += 1;
                    }
                }
            }
            ir::Statement::If {
                condition,
                accept,
                reject,
            } => {
                walk(
                    accept,
                    targets,
                    seen,
                    mask16 || condition.index() == 2386,
                    mask2 || condition.index() == 20515,
                    count_break,
                )?;
                walk(reject, targets, seen, mask16, mask2, count_break)?
            }
            ir::Statement::Loop {
                body, continuing, ..
            } => {
                let zero = count_break || entry_break(body);
                walk(body, targets, seen, mask16, mask2, zero)?;
                walk(continuing, targets, seen, mask16, mask2, count_break)?
            }
            ir::Statement::Block(b) => walk(b, targets, seen, mask16, mask2, count_break)?,
            ir::Statement::Switch { cases, .. } => {
                for c in cases {
                    walk(&c.body, targets, seen, mask16, mask2, count_break)?
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn apply(
    p: &mut iridia::Program,
    cap: &BackgroundGuardCapability,
) -> Result<CallerProjectionReport> {
    cap.owner.recheck()?;
    check_execution(p, &cap.owner.shapes)?;
    let mut next = p.clone();
    let name = next.module.entry_points[0].name.clone();
    let f = &mut next.module.entry_points[0].function;
    let mut operations = vec![];
    // Match actual result types before replacing only the sixteen expressions.
    let mut typifier = ir::front::Typifier::new();
    let ctx = ir::proc::ResolveContext::with_locals(
        &p.module,
        &p.module.entry_points[0].function.local_variables,
        &p.module.entry_points[0].function.arguments,
    );
    for (i, slot) in SITES {
        let h = p.module.entry_points[0]
            .function
            .expressions
            .iter()
            .find(|(h, _)| h.index() == i)
            .unwrap()
            .0;
        typifier
            .grow(h, &p.module.entry_points[0].function.expressions, &ctx)
            .map_err(|e| bad(e.to_string()))?;
        let inner = typifier.get(h, &p.module.types);
        let ty = next.module.types.insert(
            ir::Type {
                name: None,
                inner: inner.clone(),
            },
            ir::Span::UNDEFINED,
        );
        f.expressions[h] = E::ZeroValue(ty);
        operations.push(ProjectedOperation {
            function: name.clone(),
            expression: i,
            source_register: slot,
            source_kind: if slot <= 32 {
                "gradient"
            } else {
                "comparison-zero"
            }
            .into(),
            result_type: format!("{inner:?}"),
            source_result_semantics: "UnobservedUnderAuthenticatedBackgroundInputs".into(),
        });
    }
    crate::caller_projection::constant_scopes(
        &mut next.module.entry_points[0].function.body,
        &SITES.map(|s| s.0).into(),
    );
    next.precision = p
        .precision
        .unchanged_arithmetic(
            &p.module,
            &next.module,
            iridia::precision::TransformKind::CallerNull,
        )
        .map_err(bad)?;
    next.validate()
        .map_err(|e| bad(format!("background438 projected validation: {e:?}")))?;
    // Preserve the independently validated Standard null39 rule unchanged.
    let mut report =
        crate::caller_projection::apply_caller_projection(&mut next, &cap.null39).map_err(bad)?;
    require(
        report.operations.len() == 50,
        "background438 separate exact null39 fifty sites",
    )?;
    let unread: BTreeSet<_> = next
        .unread_resources()
        .map_err(|e| bad(e.to_string()))?
        .into_iter()
        .collect();
    for slot in [30, 31, 32, 33, 40] {
        let r = next
            .interface
            .resources
            .iter()
            .find(|r| {
                r.provenance.d3d.is_some_and(|d| {
                    d.class == iridia::D3dClass::ShaderResource && d.register == slot
                })
            })
            .ok_or_else(|| bad("background438 original declaration absent"))?;
        require(
            unread.contains(&r.id),
            "background438 composed resource remains read",
        )?;
        report.unread_resources.push(UnreadResource {
            resource_id: r.id.0,
            register: slot,
            original_resource_sha256: crate::resource_contract::source_declaration_sha256(r)
                .map_err(bad)?,
            reason: "UnobservedSourceBranch".into(),
        });
    }
    report.operations.extend(operations);
    require(
        report.operations.len() == 66,
        "background438 sixteen plus fifty",
    )?;
    *p = next;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_bytes_require_exact_length_and_digest() {
        let data = b"abc";
        let digest = sha256(data);
        assert_eq!(checked_bytes(&data[..], 3, &digest).unwrap(), &data[..]);
        assert!(checked_bytes(&data[..2], 3, &digest).is_err());
        assert!(checked_bytes(&b"abd"[..], 3, &digest).is_err());
        let mut longer = &b"abcde"[..];
        assert!(checked_bytes(&mut longer, 3, &digest).is_err());
        assert_eq!(longer, b"e");
    }

    fn actual() -> (iridia::Program, CallerContract, Shapes) {
        let repo = std::path::PathBuf::from(
            std::env::var_os("D2R_BACKGROUND_REPO").expect("explicit originals"),
        );
        let report =
            std::env::var_os("D2R_BACKGROUND_SOURCE_REPORT").expect("actual source inventory");
        let source: Value = serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap();
        let identity: SourceIdentity =
            serde_json::from_value(source["fragment"]["source"].clone()).unwrap();
        let fixtures = Fixtures::load().unwrap();
        let name = fixtures
            .name("e70c5d2542abfed1ec89181ba2eb4c84578ec9607ea41f8fdc0c6a9d55751229")
            .unwrap();
        let parent = &fixtures.pins[name];
        assert!(repo.is_absolute());
        assert_eq!(identity.stage, Stage::Fragment);
        assert_eq!(identity.dxbc_sha256, PS);
        assert_eq!(identity.path, "data/hd/shaders/ps_models_p.bin");
        assert!(Path::new(name).ends_with(&identity.path));
        assert_eq!(identity.resource_sha256, parent.sha256);
        assert_eq!(identity.resource_bytes, parent.bytes as u64);
        assert_eq!((identity.offset, identity.byte_count), (1360, 57752));
        let shader = crate::extract_original(&identity, |_| {
            read_pinned(&repo.join(name), parent.bytes, &parent.sha256)
        })
        .unwrap();
        let caller: CallerContract =
            serde_json::from_value(source["fragment_physical_caller"].clone()).unwrap();
        let (p, _) = crate::prepare::bound_controlled_program(&shader, &caller).unwrap();
        (p, caller, fixtures.shapes)
    }
    #[test]
    #[ignore = "actual original source and production caller inventory"]
    fn actual_lift_shapes_reject_moved_extra_query_loop_and_stale_source() {
        let (p, _, shapes) = actual();
        check_execution(&p, &shapes).unwrap();
        let h = p.module.entry_points[0]
            .function
            .expressions
            .iter()
            .find(|(h, _)| h.index() == 3180)
            .unwrap()
            .0;
        let mut moved = p.clone();
        crate::caller_projection::constant_scopes(
            &mut moved.module.entry_points[0].function.body,
            &[3180].into(),
        );
        moved.module.entry_points[0].function.body.push(
            ir::Statement::Emit(ir::Range::new_from_bounds(h, h)),
            ir::Span::UNDEFINED,
        );
        assert!(check_execution(&moved, &shapes).is_err());
        let mut extra = p.clone();
        let sample = extra.module.entry_points[0].function.expressions[h].clone();
        extra.module.entry_points[0]
            .function
            .expressions
            .append(sample, ir::Span::UNDEFINED);
        assert!(check_execution(&extra, &shapes).is_err());
        let mut query = p.clone();
        let E::ImageSample { image, .. } = query.module.entry_points[0].function.expressions[h]
        else {
            panic!()
        };
        query.module.entry_points[0].function.expressions.append(
            E::ImageQuery {
                image,
                query: ir::ImageQuery::NumLevels,
            },
            ir::Span::UNDEFINED,
        );
        assert!(check_execution(&query, &shapes).is_err());
        let mut changed = p.clone();
        let f = &mut changed.module.entry_points[0].function;
        let test = f
            .expressions
            .iter()
            .find(|(h, _)| h.index() == 18688)
            .unwrap()
            .0;
        let E::Binary { left, right, .. } = f.expressions[test] else {
            panic!()
        };
        f.expressions[test] = E::Binary {
            op: ir::BinaryOperator::Less,
            left,
            right,
        };
        assert!(check_execution(&changed, &shapes).is_err());
        let mut stale = p.clone();
        stale.provenance.source_hash = Some("sha256:foreign".into());
        assert!(check_execution(&stale, &shapes).is_err());
        let mut arithmetic = p.clone();
        arithmetic.module.entry_points[0]
            .function
            .expressions
            .append(E::Literal(ir::Literal::U32(42)), ir::Span::UNDEFINED);
        assert!(check_execution(&arithmetic, &shapes).is_err());
    }
}
