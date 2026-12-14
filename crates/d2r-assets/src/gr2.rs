//! Bounded little endian, 64-bit GR2 v7 graph reader. Port of retained authored source.
use crate::{Error, Result, require, u32_at};
use std::{borrow::Cow, collections::{BTreeMap, BTreeSet, VecDeque}, sync::{Arc, Mutex, OnceLock, atomic::{AtomicU64, Ordering}}};
const LIMIT: usize = 128 * 1024 * 1024;
/// General graph limit. Only validated mesh topology can carry more elements.
pub const ARRAY_LIMIT: u32 = 1_000_000;
// At most 12 MiB of decoded u32 indices per topology.
const TOPOLOGY_INDEX_BYTES: usize = 12 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Ref {
    pub section: u32,
    pub offset: u32,
}
impl Default for Ref {
    fn default() -> Self {
        Self {
            section: u32::MAX,
            offset: 0,
        }
    }
}
impl Ref {
    pub fn valid(self) -> bool {
        self.section != u32::MAX
    }
    pub fn add(self, n: u32) -> Result<Self> {
        Ok(Self {
            section: self.section,
            offset: self
                .offset
                .checked_add(n)
                .ok_or_else(|| Error("GR2 offset overflow".into()))?,
        })
    }
}
#[derive(Clone, Debug, Default)]
pub struct Member {
    pub kind: u32,
    pub array: u32,
    pub offset: u32,
    pub size: u32,
    pub name: String,
    pub child: Ref,
}
#[derive(Clone, Debug, Default)]
pub struct Type {
    pub members: Vec<Member>,
    pub size: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub type_ref: Ref,
    pub data: Ref,
}
#[derive(Clone, Debug)]
pub struct Field {
    pub member: Member,
    pub data: Ref,
}
struct ArrayLayout {
    element_type: Ref,
    data: Ref,
    count: u32,
    stride: u32,
    indirect: bool,
}

struct Section {
    data: Vec<u8>,
    /// Pointer fixups (position in this section, target), sorted by position.
    pointers: Vec<(u32, Ref)>,
}
/// The expanded, checked sections of one file. Readers of the same file bytes share them: a clip
/// bundle is opened once per clip by several loaders, and expanding it each time was most of the avatar load.
pub struct Reader {
    sections: Arc<Vec<Section>>,
    types: BTreeMap<Ref, Type>,
    building: BTreeSet<Ref>,
    root: Node,
}

/// Recently expanded files, most recent last: (length and content hash, sections, bytes held).
type Shared = VecDeque<((usize, [u64; 2]), Arc<Vec<Section>>, usize)>;
static SHARED: Mutex<Shared> = Mutex::new(VecDeque::new());
static SHARED_HITS: AtomicU64 = AtomicU64::new(0);
static SHARED_MISSES: AtomicU64 = AtomicU64::new(0);
pub const SHARED_ENV: &str = "D2R_GR2_SHARED_MB";

/// Bytes of expanded sections kept for reuse: `D2R_GR2_SHARED_MB` (default 128, 0 = every reader expands its file).
fn shared_budget() -> usize {
    static BUDGET: OnceLock<usize> = OnceLock::new();
    *BUDGET.get_or_init(|| std::env::var(SHARED_ENV).ok().and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(128) << 20)
}

/// (readers that shared expanded sections, readers that expanded their file) since the process started.
pub fn shared_counts() -> (u64, u64) {
    (SHARED_HITS.load(Ordering::Relaxed), SHARED_MISSES.load(Ordering::Relaxed))
}

/// Drop the expanded sections kept for reuse (after a load; live readers keep theirs).
pub fn release_shared() {
    if let Ok(mut g) = SHARED.lock() {
        g.clear();
    }
}

/// 128-bit content hash of the whole file: two lanes of xor, odd multiply and rotate (each step a bijection of its
/// lane, so files that differ in a single word never collide).
fn content_hash(b: &[u8]) -> [u64; 2] {
    const K: [u64; 2] = [0x9e37_79b9_7f4a_7c15, 0xc2b2_ae3d_27d4_eb4f];
    let mut h = [0x243f_6a88_85a3_08d3 ^ b.len() as u64, 0x1319_8a2e_0370_7344];
    let step = |h: &mut [u64; 2], w: &[u8]| {
        h[0] = (h[0] ^ u64::from_le_bytes(w[..8].try_into().unwrap())).wrapping_mul(K[0]).rotate_left(31);
        h[1] = (h[1] ^ u64::from_le_bytes(w[8..16].try_into().unwrap())).wrapping_mul(K[1]).rotate_left(29);
    };
    let mut chunks = b.chunks_exact(16);
    for w in &mut chunks {
        step(&mut h, w);
    }
    let mut tail = [0u8; 16];
    tail[..chunks.remainder().len()].copy_from_slice(chunks.remainder());
    step(&mut h, &tail);
    [h[0] ^ h[1].rotate_left(17), h[1] ^ (h[0] >> 23)]
}

fn slice(b: &[u8], at: usize, count: usize) -> Result<&[u8]> {
    b.get(
        at..at
            .checked_add(count)
            .ok_or_else(|| Error("GR2 range overflow".into()))?,
    )
    .ok_or_else(|| Error("Truncated GR2 section".into()))
}
fn bitknit(input: &[u8], expected: usize) -> Result<Vec<u8>> {
    require(
        input.len() % 2 == 0 && input.len() <= LIMIT && expected <= LIMIT,
        "Unsupported/big BitKnit stream",
    )?;
    if expected == 0 {
        require(input.is_empty(), "Unexpected zero-length stream")?;
        return Ok(vec![]);
    }
    // Safe Rust port of the pybg3 BitKnit2 decoder (crate::bitknit).
    crate::bitknit::decode(input, expected)
        .map_err(|e| Error(format!("Standalone BitKnit2 decode failed: {e}")))
}
impl Reader {
    pub fn new(input: &[u8]) -> Result<Self> {
        const MAGIC: &[u8] = &[
            0xe5, 0x9b, 0x49, 0x5e, 0x6f, 0x63, 0x1f, 0x14, 0x1e, 0x13, 0xeb, 0xa9, 0x90, 0xbe,
            0xed, 0xc4,
        ];
        require(
            input.len() >= 104 && &input[..16] == MAGIC,
            "Only original little-endian64 GR2v7 is supported",
        )?;
        let count = u32_at(input, 48)? as usize;
        require(
            u32_at(input, 32)? == 7
                && u32_at(input, 36)? as usize == input.len()
                && u32_at(input, 44)? == 72
                && count > 0
                && count <= 64,
            "Invalid GR2 header/count",
        )?;
        slice(input, 104, count * 44)?;
        let root = Node {
            type_ref: Ref {
                section: u32_at(input, 52)?,
                offset: u32_at(input, 56)?,
            },
            data: Ref {
                section: u32_at(input, 60)?,
                offset: u32_at(input, 64)?,
            },
        };
        let budget = shared_budget();
        let key = (budget > 0).then(|| (input.len(), content_hash(input)));
        let held = key.and_then(|key| {
            let mut g = SHARED.lock().ok()?;
            let at = g.iter().position(|e| e.0 == key)?;
            let e = g.remove(at)?;
            let sections = e.1.clone();
            g.push_back(e);
            Some(sections)
        });
        let sections = match held {
            Some(s) => {
                SHARED_HITS.fetch_add(1, Ordering::Relaxed);
                s
            }
            None => {
                SHARED_MISSES.fetch_add(1, Ordering::Relaxed);
                let s = Arc::new(Self::expand(input, count)?);
                if let (Some(key), Ok(mut g)) = (key, SHARED.lock()) {
                    let bytes: usize = s.iter().map(|x| x.data.len() + x.pointers.len() * 12).sum();
                    if bytes <= budget && !g.iter().any(|e| e.0 == key) {
                        g.push_back((key, s.clone(), bytes));
                        while g.iter().map(|e| e.2).sum::<usize>() > budget {
                            g.pop_front();
                        }
                    }
                }
                s
            }
        };
        let mut r = Self {
            sections,
            types: BTreeMap::new(),
            building: BTreeSet::new(),
            root,
        };
        let length = r.cached_definition(root.type_ref)?.size;
        r.bytes(root.data, length as usize)?;
        Ok(r)
    }
    /// Expand every section of `input` and check its pointer fixups (the part readers of one file share).
    fn expand(input: &[u8], count: usize) -> Result<Vec<Section>> {
        let mut sections = Vec::with_capacity(count);
        let mut total = 0;
        for i in 0..count {
            let h = 104 + i * 44;
            let mode = u32_at(input, h)?;
            let off = u32_at(input, h + 4)? as usize;
            let stored = u32_at(input, h + 8)? as usize;
            let expanded = u32_at(input, h + 12)? as usize;
            require(
                expanded <= LIMIT && total <= 4 * LIMIT - expanded,
                "Aggregate GR2 limit",
            )?;
            total += expanded;
            require(mode == 0 || mode == 4, "Unsupported GR2 compression")?;
            let compressed = slice(input, off, stored)?;
            let data = if mode == 0 {
                require(stored == expanded, "Raw GR2 section length mismatch")?;
                compressed.to_vec()
            } else {
                bitknit(compressed, expanded)?
            };
            let reloc = u32_at(input, h + 28)? as usize;
            let n = u32_at(input, h + 32)? as usize;
            // The installed Barbarian clip bundle has more than 1 000 000 fixups in one section; each
            // fixup patches an 8-byte pointer inside the expanded section, so expanded / 8 bounds a well-formed count
            // (the old AUTHORED 1 000 000 stays the floor).
            require(n <= (expanded / 8).max(1_000_000), "Too many GR2 fixups")?;
            let mut pointers = Vec::with_capacity(n);
            if n > 0 {
                let rows = if mode == 4 {
                    let length = u32_at(input, reloc)? as usize;
                    bitknit(slice(input, reloc + 4, length)?, n * 12)?
                } else {
                    slice(input, reloc, n * 12)?.to_vec()
                };
                for j in 0..n {
                    let pos = u32_at(&rows, j * 12)?;
                    let target = Ref {
                        section: u32_at(&rows, j * 12 + 4)?,
                        offset: u32_at(&rows, j * 12 + 8)?,
                    };
                    require(
                        pos as usize <= expanded
                            && expanded - pos as usize >= 8
                            && target.section < count as u32,
                        "Invalid GR2 pointer fixup",
                    )?;
                    pointers.push((pos, target));
                }
                if !pointers.windows(2).all(|w| w[0].0 < w[1].0) {
                    pointers.sort_unstable_by_key(|e| e.0);
                    require(
                        pointers.windows(2).all(|w| w[0].0 != w[1].0),
                        "Duplicate GR2 pointer fixup",
                    )?;
                }
            }
            sections.push(Section { data, pointers });
        }
        for s in &sections {
            for (_, target) in &s.pointers {
                let to = sections
                    .get(target.section as usize)
                    .ok_or_else(|| Error("GR2 section reference outside file".into()))?;
                slice(&to.data, target.offset as usize, 0)?;
            }
        }
        Ok(sections)
    }
    pub fn root(&self) -> Node {
        self.root
    }
    pub fn bytes(&self, p: Ref, length: usize) -> Result<&[u8]> {
        let s = self
            .sections
            .get(p.section as usize)
            .ok_or_else(|| Error("GR2 section reference outside file".into()))?;
        slice(&s.data, p.offset as usize, length)
    }
    pub fn int(&self, p: Ref) -> Result<u32> {
        u32_at(self.bytes(p, 4)?, 0)
    }
    pub fn pointer(&self, p: Ref) -> Result<Ref> {
        let bytes = self.bytes(p, 8)?;
        let pointers = &self.sections[p.section as usize].pointers;
        if let Ok(at) = pointers.binary_search_by_key(&p.offset, |e| e.0) {
            return Ok(pointers[at].1);
        }
        require(
            bytes.iter().all(|v| *v == 0),
            "Unresolved non-null GR2 pointer",
        )?;
        Ok(Ref::default())
    }
    pub fn text(&self, p: Ref) -> Result<String> {
        if !p.valid() {
            return Ok(String::new());
        }
        self.bytes(p, 0)?;
        let bytes = &self.sections[p.section as usize].data[p.offset as usize..];
        let end = bytes
            .iter()
            .take(32768)
            .position(|v| *v == 0)
            .ok_or_else(|| Error("Unterminated GR2 string".into()))?;
        String::from_utf8(bytes[..end].to_vec())
            .map_err(|_| Error("Invalid UTF8 GR2 string".into()))
    }
    pub fn element_size(&mut self, kind: u32, child: Ref) -> Result<u32> {
        Ok(match kind {
            1 => self.cached_definition(child)?.size,
            2 | 8 | 22 => 8,
            3 | 4 => 12,
            5 => 16,
            7 => 20,
            9 => 68,
            10 | 19 | 20 => 4,
            11..=14 => 1,
            15..=18 | 21 => 2,
            _ => return Err(Error(format!("Unsupported GR2 member kind {kind}"))),
        })
    }
    pub fn definition(&mut self, p: Ref) -> Result<Type> {
        self.cached_definition(p).cloned()
    }
    fn cached_definition(&mut self, p: Ref) -> Result<&Type> {
        require(p.valid(), "Missing GR2 type definition")?;
        if self.types.contains_key(&p) {
            return Ok(&self.types[&p]);
        }
        require(
            self.building.len() < 64 && self.building.insert(p),
            "Recursive inline GR2 type",
        )?;
        let result = (|| {
            let mut t = Type::default();
            for i in 0..1024 {
                let at = p.add(i * 44)?;
                let kind = self.int(at)?;
                if kind == 0 {
                    return Ok(t);
                }
                let name = self.text(self.pointer(at.add(4)?)?)?;
                let child = self.pointer(at.add(12)?)?;
                let array = self.int(at.add(20)?)?;
                require(
                    !name.is_empty() && array <= 1_000_000,
                    "Invalid GR2 field metadata",
                )?;
                let size = self.element_size(kind, child)? as u64 * array.max(1) as u64;
                require(
                    size <= LIMIT as u64 && t.size as u64 + size <= LIMIT as u64,
                    "Oversized GR2 type",
                )?;
                t.members.push(Member {
                    kind,
                    array,
                    offset: t.size,
                    size: size as u32,
                    name,
                    child,
                });
                t.size += size as u32;
            }
            Err(Error("Unterminated GR2 type".into()))
        })();
        self.building.remove(&p);
        Ok(self.types.entry(p).or_insert(result?))
    }
    pub fn members(&mut self, n: Node) -> Result<Vec<Member>> {
        Ok(self.definition(n.type_ref)?.members)
    }
    pub fn find(&mut self, n: Node, name: &str) -> Result<Field> {
        let m = self
            .cached_definition(n.type_ref)?
            .members
            .iter()
            .find(|m| m.name == name)
            .ok_or_else(|| Error(format!("GR2 field missing: {name}")))?;
        Ok(Field {
            data: n.data.add(m.offset)?,
            member: m.clone(),
        })
    }
    pub fn has(&mut self, n: Node, name: &str) -> Result<bool> {
        Ok(self.cached_definition(n.type_ref)?.members.iter().any(|m| m.name == name))
    }
    pub fn object(&self, f: Field) -> Result<Node> {
        Ok(match f.member.kind {
            1 => Node {
                type_ref: f.member.child,
                data: f.data,
            },
            2 => Node {
                type_ref: f.member.child,
                data: self.pointer(f.data)?,
            },
            5 => Node {
                type_ref: self.pointer(f.data)?,
                data: self.pointer(f.data.add(8)?)?,
            },
            _ => return Err(Error("GR2 field is not a struct reference".into())),
        })
    }
    pub fn string(&self, f: Field) -> Result<String> {
        require(f.member.kind == 8, "GR2 field is not string")?;
        self.text(self.pointer(f.data)?)
    }
    fn array_layout(&mut self, f: Field) -> Result<Option<ArrayLayout>> {
        let k = f.member.kind;
        require(k == 3 || k == 4 || k == 7, "GR2 field is not an array")?;
        let (ty, count, data) = if k == 7 {
            (
                self.pointer(f.data)?,
                self.int(f.data.add(8)?)?,
                self.pointer(f.data.add(12)?)?,
            )
        } else {
            (
                f.member.child,
                self.int(f.data)?,
                self.pointer(f.data.add(4)?)?,
            )
        };
        require(count <= ARRAY_LIMIT, "Oversized GR2 array")?;
        if count == 0 {
            return Ok(None);
        }
        require(ty.valid() && data.valid(), "Nonempty null GR2 array")?;
        let stride = if k == 4 { 8 } else { self.cached_definition(ty)?.size };
        require(
            stride > 0 && stride as u64 * count as u64 <= LIMIT as u64,
            "GR2 array byte limit",
        )?;
        self.bytes(data, stride as usize * count as usize)?;
        Ok(Some(ArrayLayout { element_type: ty, data, count, stride, indirect: k == 4 }))
    }
    pub fn array(&mut self, f: Field) -> Result<Vec<Node>> {
        let Some(layout) = self.array_layout(f)? else { return Ok(vec![]) };
        (0..layout.count)
            .map(|i| {
                let at = layout.data.add(i * layout.stride)?;
                let data = if layout.indirect { self.pointer(at)? } else { at };
                Ok(Node { type_ref: layout.element_type, data })
            })
            .collect()
    }
    /// Read dense vertex or topology data in source order. Inline rows borrow the checked
    /// section directly. Arrays of pointers gather each referenced row in its declared order.
    pub fn array_rows(&mut self, f: Field) -> Result<Option<(Type, u32, Cow<'_, [u8]>)>> {
        let Some(layout) = self.array_layout(f)? else { return Ok(None) };
        let definition = self.definition(layout.element_type)?;
        let size = definition.size as usize;
        let len = size.checked_mul(layout.count as usize)
            .ok_or_else(|| Error("GR2 array byte limit".into()))?;
        let rows = if layout.indirect {
            let mut bytes = Vec::new();
            for i in 0..layout.count {
                let reference = self.pointer(layout.data.add(i * layout.stride)?)?;
                bytes.extend_from_slice(self.bytes(reference, size)?);
            }
            Cow::Owned(bytes)
        } else {
            Cow::Borrowed(self.bytes(layout.data, len)?)
        };
        Ok(Some((definition, layout.count, rows)))
    }
    /// Read a mesh's primary topology, preferring Indices over Indices16. Only a
    /// direct 32-bit list with complete group coverage can exceed the graph limit.
    /// Callers must still check the indices against their own vertex list.
    pub fn topology_indices(&mut self, topology: Node) -> Result<Vec<u32>> {
        for name in ["Indices", "Indices16"] {
            if !self.has(topology, name)? {
                continue;
            }
            let field = self.find(topology, name)?;
            if name == "Indices" && field.member.kind == 3 {
                let count = self.int(field.data)?;
                if count > ARRAY_LIMIT {
                    return self.large_topology_indices(topology, field, count);
                }
            }
            let indices = self.indices(field)?;
            if !indices.is_empty() {
                return Ok(indices);
            }
        }
        Ok(Vec::new())
    }

    fn large_topology_indices(&mut self, topology: Node, field: Field, count: u32) -> Result<Vec<u32>> {
        let len = (count as usize).checked_mul(4)
            .filter(|&bytes| bytes <= TOPOLOGY_INDEX_BYTES)
            .ok_or_else(|| Error("GR2 topology index byte limit".into()))?;
        require(count % 3 == 0, "Invalid source triangle array")?;
        let ty = self.cached_definition(field.member.child)?;
        let [word] = ty.members.as_slice() else {
            return Err(Error("Index array has non-scalar element".into()));
        };
        require(
            field.member.array <= 1 && field.member.size == 12 && ty.size == 4
                && matches!(word.kind, 19 | 20) && word.array <= 1 && word.offset == 0 && word.size == 4,
            "Invalid large GR2 index layout",
        )?;
        let signed = word.kind == 19;
        let data = self.pointer(field.data.add(4)?)?;
        require(data.valid(), "Nonempty null GR2 array")?;
        let end = data.add(len as u32)?;
        self.bytes(data, len)?;
        // An eight-byte pointer fixup must not intersect even the first or last word.
        let fixups = &self.sections[data.section as usize].pointers;
        let after = fixups.partition_point(|&(pos, _)| pos < end.offset);
        require(
            after == 0 || u64::from(fixups[after - 1].0) + 8 <= u64::from(data.offset),
            "Pointer in GR2 index data",
        )?;

        // Check the partition before allocating. Overlapping ranges would also
        // multiply the number of indices copied into material parts.
        let groups = self.find(topology, "Groups")?;
        require(groups.member.kind == 3 && groups.member.array <= 1, "Invalid GR2 triangle groups")?;
        let layout = self.array_layout(groups)?.ok_or_else(|| Error("Missing GR2 triangle groups".into()))?;
        let mut next = 0u32;
        for i in 0..layout.count {
            let group = Node {
                type_ref: layout.element_type,
                data: layout.data.add(i * layout.stride)?,
            };
            let mut scalar = |name: &str| {
                let f = self.find(group, name)?;
                require(matches!(f.member.kind, 19 | 20) && f.member.size == 4, "Invalid GR2 triangle group")?;
                self.int(f.data)
            };
            let first = scalar("TriFirst")?;
            let n = scalar("TriCount")?;
            require(first == next && n > 0 && n <= count / 3 - next, "Invalid GR2 triangle group range")?;
            next += n;
        }
        require(next == count / 3, "Incomplete GR2 triangle groups")?;

        let rows = self.bytes(data, len)?;
        let mut indices = Vec::new();
        indices.try_reserve_exact(count as usize).map_err(|_| Error("GR2 index allocation failed".into()))?;
        for row in rows.chunks_exact(4) {
            let v = u32::from_le_bytes(row.try_into().unwrap());
            require(!signed || v <= i32::MAX as u32, "Negative triangle index")?;
            indices.push(v);
        }
        Ok(indices)
    }

    /// Decode the original unsigned 16/32-bit topology words (or checked signed 32-bit
    /// words). The first scalar in each element is the same one consumed by `index`.
    pub fn indices(&mut self, f: Field) -> Result<Vec<u32>> {
        // Indirect arrays can point to larger records repeatedly. Read only the scalar
        // from each referenced element, as in the original single-index path.
        if f.member.kind == 4 {
            return self.array(f)?.into_iter().map(|node| self.index(node)).collect();
        }
        let Some((definition, _, rows)) = self.array_rows(f)? else { return Ok(vec![]) };
        let [member] = definition.members.as_slice() else {
            return Err(Error("Index array has non-scalar element".into()));
        };
        match member.kind {
            15 | 16 => Ok(rows.chunks_exact(definition.size as usize)
                .map(|row| u16::from_le_bytes([row[0], row[1]]) as u32).collect()),
            19 | 20 => {
                let words: Vec<_> = rows.chunks_exact(definition.size as usize)
                    .map(|row| u32::from_le_bytes(row[..4].try_into().unwrap())).collect();
                require(member.kind == 20 || words.iter().all(|&v| v <= i32::MAX as u32),
                    "Negative triangle index")?;
                Ok(words)
            }
            _ => Err(Error("Unsupported triangle index type".into())),
        }
    }
    pub fn number(&mut self, f: Field, item: u32) -> Result<f32> {
        require(item < f.member.array.max(1), "GR2 scalar array index")?;
        let size = self.element_size(f.member.kind, f.member.child)?;
        let p = f.data.add(item * size)?;
        let b = self.bytes(p, size as usize)?;
        let value = match f.member.kind {
            10 => f32::from_le_bytes(b.try_into().unwrap()),
            21 => half(u16::from_le_bytes(b.try_into().unwrap())),
            11 => b[0] as i8 as f32,
            12 => b[0] as f32,
            13 => (b[0] as i8 as f32 / 127.).max(-1.),
            14 => b[0] as f32 / 255.,
            15 => i16::from_le_bytes(b.try_into().unwrap()) as f32,
            16 => u16::from_le_bytes(b.try_into().unwrap()) as f32,
            17 => (i16::from_le_bytes(b.try_into().unwrap()) as f32 / 32767.).max(-1.),
            18 => u16::from_le_bytes(b.try_into().unwrap()) as f32 / 65535.,
            19 => i32::from_le_bytes(b.try_into().unwrap()) as f32,
            20 => u32::from_le_bytes(b.try_into().unwrap()) as f32,
            _ => return Err(Error("GR2 nonnumeric field".into())),
        };
        require(value.is_finite(), "Nonfinite GR2 numeric value")?;
        Ok(value)
    }
    pub fn index(&mut self, n: Node) -> Result<u32> {
        let members = &self.cached_definition(n.type_ref)?.members;
        require(members.len() == 1, "Index array has non-scalar element")?;
        let data = n.data.add(members[0].offset)?;
        match members[0].kind {
            20 => self.int(data),
            19 => {
                let v = self.int(data)?;
                require(v <= i32::MAX as u32, "Negative triangle index")?;
                Ok(v)
            }
            15 | 16 => Ok(u16::from_le_bytes(self.bytes(data, 2)?.try_into().unwrap()) as u32),
            _ => Err(Error("Unsupported triangle index type".into())),
        }
    }
}
pub fn half(h: u16) -> f32 {
    let sign = ((h & 0x8000) as u32) << 16;
    let exp = (h >> 10) & 31;
    let mut mant = (h & 1023) as u32;
    let bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut e = -14;
            while mant & 1024 == 0 {
                mant <<= 1;
                e -= 1;
            }
            sign | (((e + 127) as u32) << 23) | ((mant & 1023) << 13)
        }
    } else {
        sign | ((if exp == 31 { 255 } else { exp as u32 + 112 }) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two array headers, a group row, then the index payload. Keep the payload
    // independent of the declared count so malformed lengths need no allocation.
    fn topology(count: u32, payload: usize) -> Reader {
        let at = |offset| Ref { section: 0, offset };
        let field = |name: &str, kind, offset, size, child| Member {
            name: name.into(), kind, offset, size, child, ..Default::default()
        };
        let mut data = vec![0; 36 + payload];
        data[..4].copy_from_slice(&1u32.to_le_bytes());
        data[12..16].copy_from_slice(&count.to_le_bytes());
        data[32..36].copy_from_slice(&(count / 3).to_le_bytes());
        let pointers = vec![(4, at(24)), (16, at(36))];
        let types = BTreeMap::from([
            (at(0), Type { size: 24, members: vec![
                field("Groups", 3, 0, 12, at(1)),
                field("Indices", 3, 12, 12, at(2)),
            ] }),
            (at(1), Type { size: 12, members: vec![
                field("MaterialIndex", 19, 0, 4, Ref::default()),
                field("TriFirst", 19, 4, 4, Ref::default()),
                field("TriCount", 19, 8, 4, Ref::default()),
            ] }),
            (at(2), Type { size: 4, members: vec![field("Index", 19, 0, 4, Ref::default())] }),
        ]);
        Reader {
            sections: Arc::new(vec![Section { data, pointers }]),
            types, building: BTreeSet::new(), root: Node { type_ref: at(0), data: at(0) },
        }
    }

    #[test]
    fn large_topology_keeps_generic_and_indirect_limits() {
        let count = ARRAY_LIMIT + 2; // first whole triangle above the generic limit
        let mut r = topology(count, count as usize * 4);
        let root = r.root();
        let f = r.find(root, "Indices").unwrap();
        assert_eq!(r.array(f.clone()).unwrap_err().0, "Oversized GR2 array");
        assert_eq!(r.array_rows(f.clone()).unwrap_err().0, "Oversized GR2 array");
        assert_eq!(r.indices(f).unwrap_err().0, "Oversized GR2 array");
        let section = Arc::get_mut(&mut r.sections).unwrap().first_mut().unwrap();
        section.data[36..40].copy_from_slice(&17u32.to_le_bytes());
        *section.data.last_mut().unwrap() = 1;
        let indices = r.topology_indices(root).unwrap();
        assert_eq!((indices.len(), indices[0], indices[indices.len() - 1]), (count as usize, 17, 1 << 24));
        drop(indices);
        *Arc::get_mut(&mut r.sections).unwrap()[0].data.last_mut().unwrap() = 128;
        assert_eq!(r.topology_indices(root).unwrap_err().0, "Negative triangle index");
        r.types.get_mut(&root.type_ref).unwrap().members[1].kind = 4;
        assert_eq!(r.topology_indices(root).unwrap_err().0, "Oversized GR2 array");
        r.types.get_mut(&root.type_ref).unwrap().members[1].kind = 7;
        let section = &mut Arc::get_mut(&mut r.sections).unwrap()[0];
        section.pointers[1].0 = 12;
        section.data[20..24].copy_from_slice(&count.to_le_bytes());
        assert_eq!(r.topology_indices(root).unwrap_err().0, "Oversized GR2 array");

        // The narrow fallback remains available under the ordinary guard.
        let mut r = topology(3, 6);
        let fields = &mut r.types.get_mut(&root.type_ref).unwrap().members;
        fields[0].name = "Indices".into();
        fields[1].name = "Indices16".into();
        let ty = fields[1].child;
        let word = r.types.get_mut(&ty).unwrap();
        word.size = 2;
        word.members[0].kind = 16;
        word.members[0].size = 2;
        let section = &mut Arc::get_mut(&mut r.sections).unwrap()[0];
        section.data[..4].fill(0);
        section.data[36..].copy_from_slice(&[0, 0, 1, 0, 2, 0]);
        assert_eq!(r.topology_indices(root).unwrap(), [0, 1, 2]);
        Arc::get_mut(&mut r.sections).unwrap()[0].data[12..16].copy_from_slice(&count.to_le_bytes());
        assert_eq!(r.topology_indices(root).unwrap_err().0, "Oversized GR2 array");
    }

    #[test]
    fn large_topology_checks_layout_span_and_budget_before_allocation() {
        let cap = (TOPOLOGY_INDEX_BYTES / 4) as u32;
        for (n, reason) in [
            (ARRAY_LIMIT, "Truncated GR2 section"),
            (ARRAY_LIMIT + 1, "Invalid source triangle array"),
            (cap, "Truncated GR2 section"),
            (cap + 3, "GR2 topology index byte limit"),
            (u32::MAX, "GR2 topology index byte limit"),
        ] {
            let mut r = topology(n, 0);
            assert_eq!(r.topology_indices(r.root()).unwrap_err().0, reason);
        }
        let mut r = topology(ARRAY_LIMIT + 2, 0);
        let root = r.root();
        let ty = r.find(root, "Indices").unwrap().member.child;
        for (kind, array, size) in [(10, 0, 4), (16, 0, 2), (19, 2, 8)] {
            let t = r.types.get_mut(&ty).unwrap();
            t.size = size;
            t.members[0] = Member { kind, array, size, ..Default::default() };
            assert_eq!(r.topology_indices(root).unwrap_err().0, "Invalid large GR2 index layout");
        }
        let mut r = topology(ARRAY_LIMIT + 2, 0);
        Arc::get_mut(&mut r.sections).unwrap()[0].pointers[1].1.offset = u32::MAX;
        assert_eq!(r.topology_indices(root).unwrap_err().0, "GR2 offset overflow");
        Arc::get_mut(&mut r.sections).unwrap()[0].pointers.pop();
        assert_eq!(r.topology_indices(root).unwrap_err().0, "Nonempty null GR2 array");
    }

    #[test]
    fn large_topology_rejects_fixups_and_incomplete_groups() {
        let count = ARRAY_LIMIT + 2;
        let mut r = topology(count, 4 * count as usize);
        let root = r.root();
        Arc::get_mut(&mut r.sections).unwrap()[0].pointers.push((32, root.data));
        assert_eq!(r.topology_indices(root).unwrap_err().0, "Pointer in GR2 index data");
        Arc::get_mut(&mut r.sections).unwrap()[0].pointers.pop();
        for (first, n) in [(1u32, count / 3), (0, count / 3 - 1), (0, u32::MAX)] {
            let data = &mut Arc::get_mut(&mut r.sections).unwrap()[0].data;
            data[28..32].copy_from_slice(&first.to_le_bytes());
            data[32..36].copy_from_slice(&n.to_le_bytes());
            assert!(r.topology_indices(root).is_err());
        }
    }

    #[test]
    fn bulk_topology_matches_scalar_for_inline_variant_and_pointer_arrays() {
        let make_ref = |offset| Ref { section: 0, offset };
        let ty = make_ref(64);
        for storage in [3, 4, 7] {
            for (kind, width) in [(15, 2), (16, 2), (19, 4), (20, 4)] {
                let mut data = vec![0; 96];
                let count_at = if storage == 7 { 8 } else { 0 };
                data[count_at..count_at + 4].copy_from_slice(&2u32.to_le_bytes());
                let mut pointers = BTreeMap::from([((count_at + 4) as u32, make_ref(32))]);
                if storage == 7 { pointers.insert(0, ty); }
                let (a, b) = if storage == 4 {
                    pointers.insert(32, make_ref(88));
                    pointers.insert(40, make_ref(64));
                    (88, 64)
                } else { (32, 32 + 2 * width) };
                for (at, value) in [(a, 60000u32), (b, 99)] {
                    data[at..at + width].copy_from_slice(&value.to_le_bytes()[..width]);
                }
                let member = Member { kind, array: 2, size: (2 * width) as u32, ..Default::default() };
                let root = Node { data: make_ref(0), type_ref: ty };
                let mut reader = Reader {
                    sections: Arc::new(vec![Section { data, pointers: pointers.into_iter().collect() }]),
                    types: BTreeMap::from([(ty, Type { size: member.size, members: vec![member] })]),
                    building: BTreeSet::new(), root,
                };
                let field = Field { data: root.data, member: Member { kind: storage, child: ty, ..Default::default() } };
                let nodes = reader.array(field.clone()).unwrap();
                let expected = nodes.into_iter().map(|node| reader.index(node).unwrap()).collect::<Vec<_>>();
                assert_eq!(expected, [60000, 99]);
                assert_eq!(reader.indices(field.clone()).unwrap(), expected);
                if kind == 19 {
                    Arc::get_mut(&mut reader.sections).unwrap()[0].data[b + 3] = 128;
                    assert_eq!(reader.indices(field).unwrap_err().0, "Negative triangle index");
                }
            }
        }
    }

    #[test]
    fn cached_lookups_return_owned_fields_and_preserve_index_checks() {
        let base = Ref { section: 0, offset: 0 };
        let node = Node { type_ref: base, data: base };
        let member = Member { name: "Index".into(), kind: 19, offset: 1, size: 4, ..Member::default() };
        let mut r = Reader {
            sections: Arc::new(vec![Section { data: vec![0, 17, 0, 0, 0], pointers: Vec::new() }]),
            types: BTreeMap::from([(base, Type { size: 5, members: vec![member] })]),
            building: BTreeSet::new(),
            root: node,
        };
        r.definition(base).unwrap().members.clear();
        r.members(node).unwrap()[0].kind = 0;
        r.find(node, "Index").unwrap().member.name.clear();
        assert!(r.has(node, "Index").unwrap());
        assert!(!r.has(node, "other").unwrap());
        assert_eq!(r.find(node, "other").unwrap_err().0, "GR2 field missing: other");
        assert_eq!(r.index(node).unwrap(), 17);
        let overflow = Node { data: Ref { section: 0, offset: u32::MAX }, ..node };
        assert_eq!(r.find(overflow, "Index").unwrap_err().0, "GR2 offset overflow");
        assert_eq!(r.index(overflow).unwrap_err().0, "GR2 offset overflow");
        Arc::get_mut(&mut r.sections).unwrap()[0].data[4] = 128;
        assert_eq!(r.index(node).unwrap_err().0, "Negative triangle index");
        r.types.get_mut(&base).unwrap().members.clear();
        assert_eq!(r.index(node).unwrap_err().0, "Index array has non-scalar element");
    }

    /// A smallest valid file: one raw section of `data`, root type and root data at its start.
    fn file(data: &[u8]) -> Vec<u8> {
        let mut f = vec![0u8; 148];
        f[..16].copy_from_slice(&[0xe5, 0x9b, 0x49, 0x5e, 0x6f, 0x63, 0x1f, 0x14, 0x1e, 0x13, 0xeb, 0xa9, 0x90, 0xbe, 0xed, 0xc4]);
        let put = |f: &mut Vec<u8>, at: usize, v: u32| f[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut f, 32, 7);
        put(&mut f, 36, (148 + data.len()) as u32);
        put(&mut f, 44, 72);
        put(&mut f, 48, 1);
        put(&mut f, 108, 148);
        put(&mut f, 112, data.len() as u32);
        put(&mut f, 116, data.len() as u32);
        f.extend_from_slice(data);
        f
    }

    #[test]
    fn readers_of_the_same_bytes_share_expanded_sections_and_other_bytes_do_not() {
        let a = file(&[0, 0, 0, 0, 1, 2, 3, 4, 0x12, 0x04, 0, 0]);
        let mut b = a.clone();
        *b.last_mut().unwrap() = 9;
        let (first, second, other) = (Reader::new(&a).unwrap(), Reader::new(&a).unwrap(), Reader::new(&b).unwrap());
        if shared_budget() > 0 {
            assert!(Arc::ptr_eq(&first.sections, &second.sections));
        }
        assert!(!Arc::ptr_eq(&first.sections, &other.sections));
        let at = Ref { section: 0, offset: 8 };
        assert_eq!((first.int(at).unwrap(), second.int(at).unwrap(), other.int(at).unwrap()), (0x0412, 0x0412, 0x0900_0412));
        assert_ne!(content_hash(&a), content_hash(&b));
        assert_ne!(content_hash(&a[..a.len() - 1]), content_hash(&a[..a.len() - 2]));
        release_shared();
        assert!(!Arc::ptr_eq(&first.sections, &Reader::new(&a).unwrap().sections));
    }
}
