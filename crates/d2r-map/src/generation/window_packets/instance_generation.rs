//! Lane 933 (S2): window instance lists from the generator scene, asset resolution by game
//! path over the shared catalog, and the BMMP2101 reference serialisation used only to prove
//! that the instance list plus the shared assets carry every byte of the pinned packets.
//!
//! * [`window_instances`]: the placements owned by a window plus its clipped terrain, as a
//!   [`WindowInstances`] (a few KB plus the terrain patch). Nothing else is per window.
//! * [`resolve`]: the draws of one material family for an instance list, resolved by game
//!   path through the catalog (parts, material techniques, raw vertices, original texture
//!   files). Every resolved byte slice is an `Arc` shared by every window that uses it.
//!   These are the rules of `packet::build` (technique/stride/texture-format admission and
//!   the AUTHORED bank slot-12 BC3 alpha gate), restated here because `packet.rs` keeps
//!   them private; the reference serialisation below proves the restatement exact.
//! * [`reference_packet`], [`InstancedGrassTemplate::input`], [`InstancedGrassTemplate::runtime`]: the
//!   pinned BMMP2101 / D2GRASS1 / D2GRRUN1 byte streams rebuilt from the instance list,
//!   streamed into a sink (no packet allocation). Reference/test path only: the renderer
//!   consumes the resolved draws directly and never these streams.
//!
//! The camera of the reference stream is the AUTHORED packet fixture
//! ([`Camera::source_fixture`]); the renderer computes camera rows per frame.
use super::numerics::{det_positive, gemm};
use super::packet::{BLOCK, CB_BYTES, Camera, Family, RING_SIZE, RingOutputs};
use super::scene::{Part, RawMesh, SourceCatalog, TextureFile, WindowScene, WindowTerrain, normal_matrix, world3};
use super::{Result, err};
use crate::instances::{Instance, WindowInstances};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Instance list of window `key` (tiles): owned placements in scene order + clipped terrain.
pub fn window_instances(scene: &WindowScene, key: [i32; 2]) -> WindowInstances {
    let mut out = WindowInstances { key, ..Default::default() };
    let mut assets: HashMap<String, u32> = HashMap::new();
    let mut entities: HashMap<String, u32> = HashMap::new();
    let intern = |table: &mut HashMap<String, u32>, list: &mut Vec<String>, s: &str| -> u32 {
        *table.entry(s.to_owned()).or_insert_with(|| {
            list.push(s.to_owned());
            list.len() as u32 - 1
        })
    };
    for p in scene.owned(key) {
        let asset = intern(&mut assets, &mut out.assets, &p.model);
        let entity = intern(&mut entities, &mut out.entities, &p.entity);
        out.instances.push(Instance { asset, entity, visible: p.visible, shadow_mask: p.shadow_mask, world: p.world });
    }
    let t = scene.terrain(key);
    out.terrain_vertices = t.vertices;
    out.terrain_indices = t.indices;
    out
}

fn technique(f: Family) -> &'static str {
    match f {
        Family::Bank => "StandardMaterial",
        Family::Foliage => "FoliageMaterial",
    }
}
fn stride(f: Family) -> u64 {
    match f {
        Family::Bank => 20,
        Family::Foliage => 24,
    }
}
fn maps(f: Family) -> &'static [(u32, &'static str)] {
    match f {
        Family::Bank => &[(10, "AlbedoTexture"), (11, "NormalTexture"), (12, "ORMTexture")],
        Family::Foliage => &[(10, "AlbedoTexture"), (11, "NormalTexture"), (12, "ORMTexture"), (13, "BackscatterTexture")],
    }
}
/// Original texture tag -> DXGI format of the draw binding.
fn format(f: Family, tag: u16) -> Option<u32> {
    match (f, tag) {
        (_, 61) => Some(77),
        (_, 62) => Some(78),
        (Family::Foliage, 63) => Some(80),
        _ => None,
    }
}

/// The ORM alpha (slot 12) is read by the models_p key0 PS only as
/// `emissive = albedo * (1 - ORM.a) * b4.w` (STATIC: `ps_models_p` key0, t12 sample -> `1 - a`
/// -> `* cb4[0].w` -> emissive). The original uploads the material's 16-byte scalar block
/// unchanged as PS b4 (STATIC, Source32 chain; see [`scalar_b4`]). When the packet's PS b4
/// equals the original block, the draw is the original one for any ORM alpha, so the AUTHORED
/// all-255 gate does not apply:
/// - an all-zero block: the zero-filled b4 equals it;
/// - a nonzero block: written into b4 by [`scalar_b4`] (default on; `D2R_SCALAR_B4=0` = zero
///   fill, which keeps the gate for these sections as before).
/// Folder parts (no block) keep the gate.
/// `D2R_SLOT12_GATE=authored` restores the previous all-255 gate for every part (diagnostic
/// comparison frames only; the run log names the mode).
pub(super) fn orm_alpha_unread(part: &super::scene::Part) -> bool {
    static AUTHORED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let authored = *AUTHORED.get_or_init(|| {
        let a = std::env::var("D2R_SLOT12_GATE").is_ok_and(|v| v == "authored");
        eprintln!("SLOT12_GATE {} (parts; D2R_SLOT12_GATE=authored = previous all-255 gate)", if a { "authored" } else { "scalar-block" });
        a
    });
    !authored && (part.scalar_block == Some([0; 4]) || scalar_b4(part).is_some())
}

/// parts 2a: the 16 bytes a Standard section's per-draw PS b4 (bank root 18) carries when
/// they are not the zero fill: the section's original scalar block (`model_import::scalar_block`:
/// word 3 = `EmissiveIntensity`, words 0..2 = enabled thresholds; raw 32-bit words), uploaded
/// unchanged as the original per-draw upload does (STATIC). `None` for an all-zero block, a
/// folder part (no block) or `D2R_SCALAR_B4=0` (previous zero fill).
pub(super) fn scalar_b4(part: &super::scene::Part) -> Option<[u8; 16]> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| {
        let on = std::env::var("D2R_SCALAR_B4").ok().as_deref() != Some("0");
        eprintln!(
            "SCALAR_B4 {} (parts 2a; default on, D2R_SCALAR_B4=0 = previous zero fill: Standard sections with a nonzero original scalar block (EmissiveIntensity / enabled thresholds) upload it as PS b4 and skip the AUTHORED slot-12 gate)",
            if on { "on" } else { "off" }
        );
        on
    });
    let b = part.scalar_block.filter(|b| on && *b != [0; 4])?;
    let mut out = [0u8; 16];
    for (i, w) in b.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    Some(out)
}

/// One texture binding of a draw: an original texture file shared by path.
pub struct ResolvedTexture {
    pub slot: u32,
    /// Lower-case game path (cache key with the file's content hash).
    pub path: String,
    /// DXGI format of the binding.
    pub format: u32,
    file: Arc<TextureFile>,
}
impl ResolvedTexture {
    pub fn width(&self) -> u32 {
        self.file.width
    }
    pub fn height(&self) -> u32 {
        self.file.height
    }
    pub fn mips(&self) -> usize {
        self.file.levels.len()
    }
    pub fn level(&self, i: usize) -> &[u8] {
        self.file.level(i)
    }
    /// Identity of the shared allocation (accounting: one entry per file in memory).
    pub fn allocation(&self) -> usize {
        Arc::as_ptr(&self.file) as usize
    }
    pub fn bytes(&self) -> usize {
        self.file.levels.iter().map(|l| l.1).sum()
    }
}

/// One draw of an instance: a model part with its shared vertex/index bytes and textures.
pub struct ResolvedDraw {
    /// Index into [`WindowInstances::instances`].
    pub instance: u32,
    pub part_name: String,
    pub vertex_count: u32,
    pub index_count: u32,
    pub stride: u32,
    pub textures: Vec<ResolvedTexture>,
    /// parts B1.1: index of the part in the catalogue's part list of the model (the draw's
    /// key into the GPU model asset with the model path).
    pub part_ordinal: u32,
    /// parts B1.1: index of the part's vertex block in the model's raw meshes.
    pub raw_mesh: u32,
    raw: Arc<Vec<RawMesh>>,
    raw_index: usize,
    part: Arc<Part>,
}
impl ResolvedDraw {
    pub fn vertex_bytes(&self) -> &[u8] {
        &self.raw[self.raw_index].vertices.as_ref().expect("resolved vertices").bytes
    }
    pub fn index_bytes(&self) -> &[u8] {
        self.part.index_bytes()
    }
    /// Identities of the shared vertex and index allocations (accounting).
    pub fn allocations(&self) -> (usize, usize) {
        (Arc::as_ptr(&self.raw) as usize * 4096 + self.raw_index, Arc::as_ptr(&self.part) as usize)
    }
}

/// Per-instance constant rows: world (4 rows), `normal @ view3` (3 rows), handedness sign.
/// `view3` = rotation of the frame's view; the renderer evaluates this per frame.
pub fn instance_rows(world: &[[f64; 4]; 4], view3: &[[f64; 3]; 3]) -> Result<([[f64; 4]; 4], [[f64; 3]; 3], f64)> {
    let normal = gemm(&normal_matrix(world)?, view3);
    let sign = if det_positive(&world3(world)) { 1.0 } else { -1.0 };
    Ok((*world, normal, sign))
}

/// Draws of family `fam` for `inst`, in packet order. `opaque` caches the slot-12 gate
/// per lower-case path (deterministic per file; share it between windows).
pub fn resolve(fam: Family, inst: &WindowInstances, catalog: &SourceCatalog, opaque: &Mutex<HashMap<String, bool>>) -> Result<Vec<ResolvedDraw>> {
    let mut out = Vec::new();
    for (n, place) in inst.instances.iter().enumerate() {
        let model = inst.assets.get(place.asset as usize).ok_or_else(|| super::WindowError("instance asset".into()))?;
        let Some(rec) = catalog.record(model) else { continue };
        let raw = catalog.raw_model(&rec)?;
        for (ordinal, part) in catalog.parts(model).iter().enumerate() {
            if place.visible & part.render_layer == 0 {
                continue;
            }
            let tech = rec.part_techniques(part);
            let vi = part.raw_index(&raw);
            let vd = match vi {
                Some(i) => Some(raw[i].vertices.as_ref().ok_or_else(|| super::WindowError("PrimaryVertexData".into()))?),
                None => None,
            };
            if tech.is_empty() || tech.iter().any(|t| *t != Some(technique(fam))) {
                continue;
            }
            let Some(vd) = vd.filter(|v| v.stride == stride(fam)) else { continue };
            if !part.maps.is_object() {
                return err("materialMaps is not an object");
            }
            let mut textures = Vec::new();
            let mut ok = true;
            for &(slot, name) in maps(fam) {
                let Some(path) = part.texture_path(name)? else {
                    ok = false;
                    break;
                };
                let t = catalog.texture(path)?;
                let Some(f) = format(fam, t.tag) else {
                    ok = false;
                    break;
                };
                let lower = path.to_lowercase();
                if fam == Family::Bank && slot == 12 && !orm_alpha_unread(part) {
                    let known = opaque.lock().unwrap().get(&lower).copied();
                    let o = match known {
                        Some(o) => o,
                        None => {
                            let o = t.omitted_bc3_opaque && (0..t.levels.len()).all(|i| super::packet::bc3_alpha_opaque(t.level(i)));
                            opaque.lock().unwrap().insert(lower.clone(), o);
                            o
                        }
                    };
                    if !o {
                        ok = false;
                        break;
                    }
                }
                textures.push(ResolvedTexture { slot, path: lower, format: f, file: t });
            }
            if !ok {
                continue;
            }
            out.push(ResolvedDraw {
                instance: n as u32,
                part_name: part.name.clone(),
                vertex_count: vd.count,
                index_count: part.indices.count as u32,
                stride: vd.stride as u32,
                textures,
                part_ordinal: ordinal as u32,
                raw_mesh: vi.expect("resolved raw mesh") as u32,
                raw: raw.clone(),
                raw_index: vi.expect("resolved raw mesh"),
                part: part.clone(),
            });
        }
    }
    Ok(out)
}

/// Inherited base packet constants/globals (the reference stream's fixed part).
pub struct InstanceBase {
    cb: Vec<u8>,
    globals: Vec<u8>,
    count: u32,
}
impl InstanceBase {
    pub fn load(path: &Path) -> Result<Self> {
        let base = std::fs::read(path)?;
        let u = |at: usize| -> Result<u32> { base.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| super::WindowError("base range".into())) };
        let (nv, ni) = (u(16)? as usize, u(20)? as usize);
        let cb = base.get(24..24 + CB_BYTES).ok_or_else(|| super::WindowError("base cb".into()))?.to_vec();
        let mut at = 24 + CB_BYTES + nv * 28 + ni * 4;
        let nt = u(at)?;
        at += 4;
        let (mut globals, mut count) = (Vec::new(), 0);
        for _ in 0..nt {
            let start = at;
            let head: Vec<u32> = (0..8).map(|i| u(at + 4 * i)).collect::<Result<_>>()?;
            at += 32;
            let levels = if head[2] == 3 { head[6] } else { head[5] * head[6] };
            for _ in 0..levels {
                let n = u64::from_le_bytes(base.get(at..at + 8).ok_or_else(|| super::WindowError("base level".into()))?.try_into().unwrap());
                at += 8 + n as usize;
            }
            if at > base.len() {
                return err("base global range");
            }
            if head[1] != 35 && head[1] != 36 {
                globals.extend_from_slice(&base[start..at]);
                count += 1;
            }
        }
        Ok(Self { cb, globals, count })
    }
}

fn put4(b: &mut [u8], at: usize, v: [f64; 4]) {
    for (i, x) in v.iter().enumerate() {
        b[at + 4 * i..at + 4 * i + 4].copy_from_slice(&(*x as f32).to_le_bytes());
    }
}
fn words(sink: &mut dyn FnMut(&[u8]), v: [u32; 8]) {
    for x in v {
        sink(&x.to_le_bytes());
    }
}

/// Window root constants of the reference stream (fixture camera + cache origin).
fn root_constants(base: &InstanceBase, camera: &Camera, key: [i32; 2]) -> Vec<u8> {
    let mut cb = base.cb.clone();
    let (w, h) = (camera.width as f64, camera.height as f64);
    for stage in 0..2 {
        let blk = (stage * 14 + 3) * BLOCK;
        for row in 0..2 {
            put4(&mut cb, blk + row * 16, [w, h, 1.0 / w, 1.0 / h]);
        }
        for (start, m) in [(5, &camera.view), (9, &camera.inverse_view), (21, &camera.view_projection), (29, &camera.view_projection)] {
            for (i, r) in m.iter().enumerate() {
                put4(&mut cb, blk + (start + i) * 16, *r);
            }
        }
    }
    put4(&mut cb, 0, [1.0, 0.0, 0.0, 0.0]);
    put4(&mut cb, 16, [0.0, 1.0, 0.0, 0.0]);
    put4(&mut cb, 32, [0.0, 0.0, 1.0, 0.0]);
    put4(&mut cb, 48, [0.0, 0.0, 0.0, 1.0]);
    let v3 = world3(&camera.view);
    for (j, r) in v3.iter().enumerate() {
        put4(&mut cb, (8 + j) * 16, [r[0], r[1], r[2], 0.0]);
    }
    // grassref GR1: the anchored ring origin (game_ring).
    let origin = crate::generation::game_ring::ring_base(key).map(|t| (t as i64 * 10) as f32);
    for stage in 0..2 {
        let at = (stage * 14 + 10) * BLOCK + 3 * 16 + 8;
        cb[at..at + 4].copy_from_slice(&origin[0].to_le_bytes());
        cb[at + 4..at + 8].copy_from_slice(&origin[1].to_le_bytes());
    }
    cb
}

/// Reference BMMP2101 stream of family `fam` for `inst` (resolved by [`resolve`]).
pub fn reference_packet(fam: Family, inst: &WindowInstances, draws: &[ResolvedDraw], base: &InstanceBase, camera: &Camera, ring: &RingOutputs, sink: &mut dyn FnMut(&[u8])) -> Result<()> {
    let cb = root_constants(base, camera, inst.key);
    sink(b"BMMP2101");
    for v in [camera.width, camera.height, inst.terrain_vertices.len() as u32, inst.terrain_indices.len() as u32, draws.len() as u32] {
        sink(&v.to_le_bytes());
    }
    sink(&cb);
    for v in &inst.terrain_vertices {
        for x in v {
            sink(&x.to_le_bytes());
        }
    }
    for i in &inst.terrain_indices {
        sink(&i.to_le_bytes());
    }
    let extra = if fam == Family::Foliage { 3 } else { 2 };
    sink(&(base.count + extra).to_le_bytes());
    sink(&base.globals);
    for (slot, levels) in [(35u32, [&ring.u4, &ring.u6]), (36, [&ring.u5, &ring.u7])] {
        words(sink, [2, slot, 2, RING_SIZE, RING_SIZE, 1, 2, ring.format.dxgi()]);
        for l in levels {
            sink(&((l.len() - 16) as u64).to_le_bytes());
            sink(&l[16..]);
        }
    }
    if fam == Family::Foliage {
        words(sink, [2, 42, 2, 1, 1, 1, 1, 2]);
        sink(&16u64.to_le_bytes());
        for _ in 0..4 {
            sink(&1.0f32.to_le_bytes());
        }
    }
    let mut next = base.count + extra;
    let mut registered: HashMap<(String, u32), u32> = HashMap::new();
    let view3 = world3(&camera.view);
    let mut rc = cb.clone();
    for d in draws {
        let place = &inst.instances[d.instance as usize];
        let (world, normal, sign) = instance_rows(&place.world, &view3)?;
        rc.copy_from_slice(&cb);
        if fam == Family::Foliage {
            let at = 16 * BLOCK + 19 * 16 + 8;
            rc[at..at + 4].copy_from_slice(&1.0f32.to_le_bytes());
        }
        for stage in 0..2 {
            let s = (stage * 14 + 4) * BLOCK;
            rc[s..s + BLOCK].fill(0);
        }
        for (i, r) in world.iter().enumerate() {
            put4(&mut rc, i * 16, *r);
        }
        for (i, r) in normal.iter().enumerate() {
            put4(&mut rc, (8 + i) * 16, [r[0], r[1], r[2], 0.0]);
        }
        put4(&mut rc, 16 * 16, [sign, 0.0, 0.0, 0.0]);
        if fam == Family::Bank {
            if let Some(b4) = scalar_b4(&d.part) {
                rc[super::packet::PS_B4_AT..super::packet::PS_B4_AT + 16].copy_from_slice(&b4);
            }
        }
        sink(&d.vertex_count.to_le_bytes());
        sink(&d.index_count.to_le_bytes());
        sink(&rc);
        sink(d.vertex_bytes());
        sink(d.index_bytes());
        sink(&(d.textures.len() as u32).to_le_bytes());
        for t in &d.textures {
            if let Some(&idx) = registered.get(&(t.path.clone(), t.slot)) {
                words(sink, [2, t.slot, 0, idx, 0, 0, 0, 0]);
                continue;
            }
            registered.insert((t.path.clone(), t.slot), next);
            next += 1;
            words(sink, [2, t.slot, 2, t.width(), t.height(), 1, t.mips() as u32, t.format]);
            for i in 0..t.mips() {
                let l = t.level(i);
                sink(&(l.len() as u64).to_le_bytes());
                sink(l);
            }
        }
    }
    sink(&0u32.to_le_bytes());
    Ok(())
}

const N: usize = 2304;
const TEXTURE_BYTES: usize = N * N * 16;
const GRID: u32 = 1152;
const C10: usize = 0;
const C3: usize = 928;
const C2: usize = 928 + 400 + 56336;

/// Shared grass inputs (biome layer table, runtime template, wind): loaded once from the
/// original biome definition and the grass material template; per window only the key and
/// the terrain patch are needed.
pub struct InstancedGrassTemplate {
    layer_tables: Vec<u8>,
    codes: Vec<u8>,
    tail: Arc<[u8]>,
    wind: Vec<u8>,
}
impl InstancedGrassTemplate {
    pub fn load(biome: &Path, material: &Path) -> Result<Self> {
        // The production selector of `GrassTemplate::load` (normal Play and Bestiary): the
        // biome block of the process's Environment Detail with its Ultra fallback, and the same table size check.
        let b = std::fs::read(biome)?;
        let layers = super::GrassTemplate::biome_layers(&b, crate::model_detail::settings().environment_detail)?;
        let layer_tables = super::GrassTemplate::layer_tables(&layers)?;
        let meta = super::grass::decompress_runtime_grass(std::fs::read(material.join("runtime-grass.d12"))?)?;
        let rd = |at: usize| -> Result<usize> { meta.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()) as usize).ok_or_else(|| super::WindowError("runtime template".into())) };
        if meta.get(..8) != Some(b"D2GRRUN1") {
            return err("runtime template magic");
        }
        let mut a = 8;
        a += 4 + rd(a)?;
        let start = a;
        for _ in 0..2 {
            a += 4 + rd(a)?;
        }
        let codes = meta.get(start..a).ok_or_else(|| super::WindowError("runtime codes".into()))?.to_vec();
        a += 4 + rd(a)? * 24;
        let tail: Arc<[u8]> = meta.get(a..).ok_or_else(|| super::WindowError("runtime tail".into()))?.into();
        let wind = std::fs::read(material.join("source-wind.d12"))?;
        Ok(Self { layer_tables, codes, tail, wind })
    }
    pub fn wind(&self) -> &[u8] {
        &self.wind
    }
    /// The shared runtime template tail (one allocation for every window).
    pub fn tail(&self) -> &Arc<[u8]> {
        &self.tail
    }
    /// Window constants (CB10, CB3, CB11, CB2) from the shared layer table and the key.
    pub fn constants(&self, key: [i32; 2]) -> Vec<u8> {
        let mut c = self.layer_tables.clone();
        let put = |c: &mut Vec<u8>, base: usize, row: usize, v: &[f64]| {
            for (col, x) in v.iter().enumerate() {
                let at = base + (row * 4 + col) * 4;
                c[at..at + 4].copy_from_slice(&(*x as f32).to_le_bytes());
            }
        };
        let (ox, oz) = (key[0] as f64 * 10.0, key[1] as f64 * 10.0);
        let (cx, cz) = (ox + 90.0, oz + 90.0);
        put(&mut c, C10, 1, &[cx, 20.0, cz]);
        put(&mut c, C10, 3, &[0.0, 0.0, ox, oz]);
        put(&mut c, C10, 47, &[0.0, 0.0, ox, oz]);
        put(&mut c, C3, 24, &[-2.0 * cx / 180.0, -2.0 * cz / 180.0, 0.5, 1.0]);
        put(&mut c, C2, 3, &[0.0, 0.0, cx, cz]);
        c
    }
    /// Reference D2GRASS1 stream: constants, solid slot 10, ring slots 35/36 de-phased by
    /// `(x mod 18, z mod 18) * 128` texels, slot 41 height raster of the terrain patch.
    pub fn input(&self, inst: &WindowInstances, ring: &RingOutputs, sink: &mut dyn FnMut(&[u8])) {
        let key = inst.key;
        sink(b"D2GRASS1");
        for v in [GRID, GRID, GRID * GRID] {
            sink(&v.to_le_bytes());
        }
        sink(&self.constants(key));
        sink(&4u32.to_le_bytes());
        let head = |sink: &mut dyn FnMut(&[u8]), v: [u32; 6]| v.iter().for_each(|x| sink(&x.to_le_bytes()));
        head(sink, [10, 1, 1, 1, 1, 16]);
        sink(&[0; 16]);
        let phase = crate::generation::game_ring::ring_phase(key).map(|p| p as usize * 128);
        let texel = ring.format.texel_bytes();
        for (slot, raw) in [(35, &ring.u4), (36, &ring.u5)] {
            head(sink, [slot, N as u32, N as u32, 1, 0, (N * N * texel) as u32]);
            let data = &raw[16..];
            let row = N * texel;
            for y in 0..N {
                let src = ((y + phase[1]) % N) * row;
                let split = phase[0] * texel;
                sink(&data[src + split..src + row]);
                sink(&data[src..src + split]);
            }
        }
        head(sink, [41, N as u32, N as u32, 1, 0, TEXTURE_BYTES as u32]);
        let heights = height_raster(&WindowTerrain { vertices: inst.terrain_vertices.clone(), indices: inst.terrain_indices.clone() }, [key[0] as f64 * 10.0, key[1] as f64 * 10.0]);
        let mut row = vec![0u8; N * 16];
        for r in heights.chunks_exact(N) {
            for (i, h) in r.iter().enumerate() {
                row[i * 16..i * 16 + 4].copy_from_slice(&h.to_le_bytes());
            }
            sink(&row);
        }
    }
    /// Reference D2GRRUN1 stream: shared template codes, the terrain ownership triangles
    /// (x, z per vertex) and the shared tail; `input_path` is the host label of the input.
    pub fn runtime(&self, inst: &WindowInstances, input_path: &str, sink: &mut dyn FnMut(&[u8])) {
        sink(b"D2GRRUN1");
        sink(&(input_path.len() as u32).to_le_bytes());
        sink(input_path.as_bytes());
        sink(&self.codes);
        sink(&((inst.terrain_indices.len() / 3) as u32).to_le_bytes());
        for i in &inst.terrain_indices {
            let v = inst.terrain_vertices[*i as usize];
            sink(&v[0].to_le_bytes());
            sink(&v[2].to_le_bytes());
        }
        sink(&self.tail);
    }
}

/// Packed slot-41 height raster `(512 - y) / 4096` (0 height where uncovered), the
/// arithmetic of `grass.rs::height_texture` (f32 determinant and texel range, f64
/// barycentrics). Row-major N x N, one f32 per texel (channel x of RGBA32F).
pub fn height_raster(terrain: &WindowTerrain, origin: [f64; 2]) -> Vec<f32> {
    let mut heights = vec![f32::NEG_INFINITY; N * N];
    let step = 180f64 / N as f64;
    for ix in terrain.indices.chunks_exact(3) {
        let t = [terrain.vertices[ix[0] as usize], terrain.vertices[ix[1] as usize], terrain.vertices[ix[2] as usize]];
        let x = [t[0][0], t[1][0], t[2][0]];
        let z = [t[0][2], t[1][2], t[2][2]];
        let det = (z[1] - z[2]) * (x[0] - x[2]) + (x[2] - x[1]) * (z[0] - z[2]);
        if det.abs() < 1e-8 {
            continue;
        }
        let range = |v: [f32; 3], o: f64| {
            let lo = v.into_iter().fold(f32::INFINITY, f32::min);
            let hi = v.into_iter().fold(f32::NEG_INFINITY, f32::max);
            let low = (((lo - o as f32) / step as f32 - 0.5f32).ceil() as i64).max(0).min(N as i64) as usize;
            let high = ((((hi - o as f32) / step as f32 - 0.5f32).floor() as i64).saturating_add(1)).max(0).min(N as i64) as usize;
            (low, high)
        };
        let (x0, x1) = range(x, origin[0]);
        let (z0, z1) = range(z, origin[1]);
        let (dz12, dx21, dz20, dx02) = ((z[1] - z[2]) as f64, (x[2] - x[1]) as f64, (z[2] - z[0]) as f64, (x[0] - x[2]) as f64);
        let det = det as f64;
        for row in z0..z1 {
            let zz = origin[1] + (row as f64 + 0.5) * step;
            for col in x0..x1 {
                let xx = origin[0] + (col as f64 + 0.5) * step;
                let a = (dz12 * (xx - x[2] as f64) + dx21 * (zz - z[2] as f64)) / det;
                let c = (dz20 * (xx - x[2] as f64) + dx02 * (zz - z[2] as f64)) / det;
                let d = 1. - a - c;
                if a >= -1e-6 && c >= -1e-6 && d >= -1e-6 {
                    let yy = a * t[0][1] as f64 + c * t[1][1] as f64 + d * t[2][1] as f64;
                    let h = &mut heights[row * N + col];
                    let old = *h as f64;
                    *h = if old > yy { old as f32 } else { yy as f32 };
                }
            }
        }
    }
    heights.iter_mut().for_each(|h| *h = (512f32 - if h.is_finite() { *h } else { 0.0 }) / 4096f32);
    heights
}

#[cfg(test)]
#[path = "admission_tests.rs"]
mod admission_tests;
