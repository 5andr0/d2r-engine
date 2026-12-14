//! bank_template (captured-input problem P3): the Bank45 root-constant template and the two IBL
//! globals t34/t37 of `synchronous-water/pond19/base-packet.bin`, computed from installed game
//! files and game constants instead of being read from that 203 MB file.
//!
//! What the "captured" template really was (STATIC, read from our own scripts): the 28 x 1536 B
//! bank was never read from the running game. `pond19/prepare.py` copied it from
//! `native_inputs/prepare_draw.py`, which copied it from `native05/prepare_packet.py`, an AUTHORED
//! Water-shader diagnostic. Every row the window code does not overwrite comes from there.
//! Which rows matter was decided from the original shaders that read the bank on the tile path
//! (terrain VS/HS/DS/PS, models VS keys 0/1/4 + PS key 0, foliage PS key 1, the three grass
//! programs): [`constant_reads`] walks their DXBC (CPU test `bank_template_tests`).
//!
//! Evidence grades: STATIC = static reading of the game or a shader; CPU = CPU test;
//! AUTHORED = host choice, not game behaviour; UNRESOLVED = unknown, never tuned. Summary:
//! `wiki/Technical/Bank45 template and IBL globals.md`.
//!
//! Rows (stage block = 14 * stage + register; VS stage 0, PS stage 1):
//! * CB10[55] (VS block 10, PS block 24) = weather wind: normalised `windDirection` and
//!   `windScale` of the visual profile, copied by the frame writer (STATIC). Read by the foliage VS (wind sway). The
//!   capture had strength 0 (no sway): an AUTHORED value that differs from the game.
//! * CB10[57] = (1, 1, 1.3, 1.3), a constant float4 (STATIC). Read by the foliage VS. The capture had 0: differs from
//!   the game.
//! * CB10[13] = (unread x, texture LOD bias, light-grid cells x, y). The game writes 32 / 20
//!   (STATIC) for ITS light grid; the viewer binds its own light
//!   grid, so the size is viewer state ([`Feed::light_grid`]). y = 0 unless the game's
//!   resolution-scale flag is set: then log2(render / output width) + const
//!   (STATIC; the viewer feeds 0 at native resolution).
//! * CB10[85..86] = light-volume box: origin, size; .w of each enables volume A / B. With both
//!   .w = 0 the xyz values are unobservable in every tile-path PS (STATIC data flow, models PS
//!   asm lines 1867-1920). Where the game's values come from is UNRESOLVED; the viewer has no
//!   light volumes, so the template keeps the neutral divisor (1, 1, 1, 0) (AUTHORED, unobservable).
//! * CB3[3] (VS block 3, PS block 17) = viewport uv scale (W'/w, H'/h, w/W', h/H'): the game's
//!   view-block writer (STATIC) with W' = the size scaled by sqrt(dynamic-resolution scale); (1, 1, 1, 1) without
//!   dynamic resolution. No tile-path program reads it, but the planar-reflection family takes .xy from the bank
//!   (`map_reflections::frame_rows`; ps_ppr_reflection_p reads .zw). The capture had (1, 1, 0, 0).
//! * Rows no bank-bound program reads as stored (CB10[53], CB10[0].yzw): not produced (zero).
//!   CB10[53] is written by the reflection family itself (`frame_rows`).
//!   CB10[0].yzw are 0 in the game too (STATIC). VS/PS CB4 (the capture holds
//!   a river Water material there) are replaced per draw by packet.rs and unread by terrain.
//! Everything else in the bank is written per window/frame by existing code (camera, raster,
//! setter environment rows, exposure, clock, window origin, shadows) or is zero in both.
use d2r_assets::prepared::{Inputs, Outputs, Preparer};
use std::collections::{BTreeMap, BTreeSet};

pub const BLOCK: usize = 1536;
pub const BANK_BYTES: usize = 28 * BLOCK;
/// Root block of register `b<cb>` of stage 0 (VS) / 1 (PS) in the 28-root bank.
pub const fn block(stage: usize, cb: usize) -> usize {
    stage * 14 + cb
}
/// Byte offset of row `row` of register `b<cb>` of `stage`.
pub const fn row_at(stage: usize, cb: usize, row: usize) -> usize {
    block(stage, cb) * BLOCK + row * 16
}

#[derive(Debug, Clone)]
pub struct Error(pub String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
fn bad<T>(s: impl Into<String>) -> Result<T> {
    Err(Error(format!("bank: {}", s.into())))
}

// ------------------------------------------------------------------ constants ----
/// CB10[57]: a constant float4 (bytes 0000803f 0000803f 6666a63f 6666a63f), copied
/// every frame by the frame writer (STATIC). 3.4 risk: low (a literal of the wind shader interface); a changed foliage
/// VS read set ([`constant_reads`]) is the runtime signal.
pub const CB10_57_BITS: [u32; 4] = [0x3f80_0000, 0x3f80_0000, 0x3fa6_6666, 0x3fa6_6666];
/// The game's own light-grid size written to CB10[13].zw (STATIC). Recorded only: the viewer binds its own grid.
pub const GAME_LIGHT_GRID: [u32; 2] = [32, 20];
/// Light-grid size of the viewer's own light pack (`map_lights`: one cell; AUTHORED host,
/// particle_gpu "one light-grid cell (CB10[13].zw = 1,1)").
pub const VIEWER_LIGHT_GRID: [u32; 2] = [1, 1];
/// CB10[86] neutral light-volume divisor with volume B disabled (AUTHORED; xyz unobservable while
/// CB10[85].w = CB10[86].w = 0, STATIC data flow of the tile-path PS).
pub const NO_LIGHT_VOLUME_86: [u32; 4] = [0x3f80_0000, 0x3f80_0000, 0x3f80_0000, 0];
/// Original split-sum BRDF lookup (t37), STATIC. 3.4 risk: low;
/// a missing file is reported by [`ibl_globals`] by name.
pub const SPLITSUM_DDS: &str = "data/hd/env/ibl/resources/splitsum.dds";
/// Biome of the streamed Act I outdoor windows (`window_packets` reads the same file).
pub const ACT1_OUTDOORS_BIOME: &str = "data/hd/env/biome/act1_outdoors.json";
/// Day profile of that biome (all eight act1_outdoors profiles carry the same wind).
pub const ACT1_OUTDOORS_DAY: &str = "data/hd/env/vis/act1_outdoors_day.json";

/// Packet global header words (BMMP2101/TRNP0801 container: AUTHORED host layout of
/// `native05/prepare_packet.py`): visibility mask 2 = PS, kind 2 = 2D, kind 6 = cube.
const MASK_PS: u32 = 2;
const KIND_2D: u32 = 2;
const KIND_CUBE: u32 = 6;

/// Process-wide CB10[13].y of the viewer (0 unless DLSS SR is on). With the DLSS
/// object present the game writes CB10[13].y = log2(a / b) + 2^-23 (STATIC; a / b = render / output width is a
/// HYPOTHESIS).
static VIEWER_LOD_BIAS_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub fn set_viewer_lod_bias(bias: f32) {
    VIEWER_LOD_BIAS_BITS.store(bias.to_bits(), std::sync::atomic::Ordering::Relaxed);
}
pub fn viewer_lod_bias() -> f32 {
    f32::from_bits(VIEWER_LOD_BIAS_BITS.load(std::sync::atomic::Ordering::Relaxed))
}
/// Process-wide CB10[13].zw the bank setters write. Default
/// [`VIEWER_LIGHT_GRID`] (one cell, the source bytes stay); the map viewer sets [`GAME_LIGHT_GRID`]
/// once at start when its light buffers carry the per-tile lists (`map_lights::tiles`).
static VIEWER_LIGHT_TILES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1 << 16 | 1);
pub fn set_viewer_light_grid(grid: [u32; 2]) {
    VIEWER_LIGHT_TILES.store(grid[0] << 16 | (grid[1] & 0xffff), std::sync::atomic::Ordering::Relaxed);
}
pub fn viewer_light_grid() -> [u32; 2] {
    let v = VIEWER_LIGHT_TILES.load(std::sync::atomic::Ordering::Relaxed);
    [v >> 16, v & 0xffff]
}
/// CB3[29..32] of the viewer while the original velocity pass runs with
/// DLSS SR: the previous frame's jittered view x projection (the game writes the previous VP there
/// in DLSS mode). `None` (default) = the setters keep writing the current VP.
static VIEWER_PREVIOUS_VP: std::sync::Mutex<Option<[f32; 16]>> = std::sync::Mutex::new(None);
pub fn set_viewer_previous_vp(vp: Option<[f32; 16]>) {
    *VIEWER_PREVIOUS_VP.lock().unwrap_or_else(|e| e.into_inner()) = vp;
}
pub fn viewer_previous_vp() -> Option<[f32; 16]> {
    FROZEN_PREVIOUS_VP.with(|f| f.get()).unwrap_or_else(|| *VIEWER_PREVIOUS_VP.lock().unwrap_or_else(|e| e.into_inner()))
}
// dlsskeys DS1 (root 04:16, zip -53 "DLSS on slower"): the frame thread rewrites the previous VP every
// frame while setter runs of one window happen on worker threads. A window's setter run compares draws of one
// source-root group (map_foliage_stream admit / audits); with the value changing between two draws of the same group
// the comparison failed and the window was refused, so DLSS SR showed no foliage. One run now reads one value.
thread_local! {
    static FROZEN_PREVIOUS_VP: std::cell::Cell<Option<Option<[f32; 16]>>> = const { std::cell::Cell::new(None) };
}
/// Runs `f` with [`viewer_previous_vp`] fixed to its value at entry (on this thread; nested calls keep the outer value).
pub fn with_frozen_previous_vp<R>(f: impl FnOnce() -> R) -> R {
    if FROZEN_PREVIOUS_VP.with(|c| c.get()).is_some() {
        return f();
    }
    let live = *VIEWER_PREVIOUS_VP.lock().unwrap_or_else(|e| e.into_inner());
    FROZEN_PREVIOUS_VP.with(|c| c.set(Some(live)));
    struct Thaw;
    impl Drop for Thaw {
        fn drop(&mut self) {
            FROZEN_PREVIOUS_VP.with(|c| c.set(None));
        }
    }
    let _thaw = Thaw;
    f()
}
/// The DLSS texture LOD bias of the original for render width `render` and output width `output`
/// (f32 log2 of the f32 ratio, plus the stored constant 2^-23 = 0x34000000).
pub fn dlss_lod_bias(render: u32, output: u32) -> f32 {
    (render as f32 / output as f32).log2() + f32::from_bits(0x3400_0000)
}

// ---------------------------------------------------------------------- feed ----
/// State the template depends on that the capture does not record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feed {
    /// CB10[55]: [`wind_row`] of the current (blended) visual profile.
    pub wind: [f32; 4],
    /// CB10[13].y: texture LOD bias (0 at native resolution).
    pub lod_bias: f32,
    /// CB10[13].zw: cells of the light grid the viewer binds.
    pub light_grid: [u32; 2],
    /// CB3[3].xy: dynamic-resolution uv scale (1, 1 without dynamic resolution).
    pub uv_scale: [f32; 2],
}
impl Feed {
    /// Viewer state with the viewer's one-cell light grid; CB10[13].y = [`viewer_lod_bias`]
    /// (0 at native resolution).
    pub fn viewer(wind: [f32; 4]) -> Self {
        Self { wind, lod_bias: viewer_lod_bias(), light_grid: VIEWER_LIGHT_GRID, uv_scale: [1.0, 1.0] }
    }
}

/// CB10[55] from a profile's `windDirection` / `windScale`, with the game's f32 operations
/// (x*x + y*y + z*z, sqrt, 1.0 / len, three products; STATIC).
pub fn wind_row(direction: [f32; 3], scale: f32) -> [f32; 4] {
    let [x, y, z] = direction;
    let len2 = x * x + y * y + z * z;
    let inv = 1.0f32 / len2.sqrt();
    [x * inv, y * inv, z * inv, scale]
}

/// `windDirection` / `windScale` of the VisualDataComponent of a visual-profile JSON.
/// Blending between profiles: the applied visual record (HYPOTHESIS:
/// blended like the other fields); all Act I outdoor profiles carry (1,0,0) / 0.5, so blending
/// has no effect there.
pub fn profile_wind(json: &[u8]) -> Result<[f32; 4]> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|e| Error(format!("bank: profile JSON: {e}")))?;
    let c = v["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|e| e["components"].as_array().into_iter().flatten())
        .find(|c| c["type"] == "VisualDataComponent");
    let Some(c) = c else { return bad("profile has no VisualDataComponent") };
    let f = |v: &serde_json::Value| v.as_f64().map(|x| x as f32);
    let d = &c["windDirection"];
    match (f(&d["x"]), f(&d["y"]), f(&d["z"]), f(&c["windScale"])) {
        (Some(x), Some(y), Some(z), Some(s)) => Ok(wind_row([x, y, z], s)),
        _ => bad("profile windDirection / windScale"),
    }
}

// ------------------------------------------------------------------ template ----
fn put_bits(b: &mut [u8], at: usize, v: [u32; 4]) {
    for (i, w) in v.iter().enumerate() {
        b[at + 4 * i..at + 4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
}

/// The 28 x 1536 B root-constant template that replaces `BasePacket.cb` (format version 2:
/// CB3[3] added after the viewer's reflection pass refused the zero row). Only the rows listed in
/// the module documentation are written; CB10 is one frame block in the game, so both stage
/// copies carry the same rows.
pub fn template(feed: &Feed) -> Vec<u8> {
    let mut b = vec![0u8; BANK_BYTES];
    for stage in 0..2 {
        put_bits(&mut b, row_at(stage, 10, 55), feed.wind.map(f32::to_bits));
        put_bits(&mut b, row_at(stage, 10, 57), CB10_57_BITS);
        put_bits(&mut b, row_at(stage, 10, 13), [0, feed.lod_bias.to_bits(), feed.light_grid[0], feed.light_grid[1]]);
        put_bits(&mut b, row_at(stage, 10, 86), NO_LIGHT_VOLUME_86);
        // view writer order: scaled / size, size / scaled (1 / x here, the scale itself is the ratio)
        let [sx, sy] = feed.uv_scale;
        put_bits(&mut b, row_at(stage, 3, 3), [sx, sy, 1.0 / sx, 1.0 / sy].map(f32::to_bits));
    }
    b
}

/// Byte ranges of the bank that existing code writes per window / frame / draw after the
/// template (they never survive from the template): packet.rs `root_constants` + per-draw rows,
/// the SourceBank setter `patch_map_bank45`, map_environment / map_shadows rows.
pub fn written_elsewhere() -> Vec<(std::ops::Range<usize>, &'static str)> {
    let mut v = vec![
        (0..4 * 16, "VS CB0 rows 0..3 world (packet.rs)"),
        (8 * 16..11 * 16, "VS CB0 rows 8..10 normal (packet.rs / setter)"),
        (16 * 16..17 * 16, "VS CB0 row 16 mirror sign (packet.rs, per draw)"),
        (row_at(0, 4, 0)..row_at(0, 5, 0), "VS CB4 whole block (packet.rs zero-fills per draw)"),
        (row_at(1, 4, 0)..row_at(1, 5, 0), "PS CB4 whole block (packet.rs zero-fills per draw; parts material scalar block)"),
        (row_at(1, 0, 0)..row_at(1, 0, 10), "PS CB0 rows 0..9 IBL row + SH (setter, map_environment)"),
        (row_at(1, 1, 0)..row_at(1, 1, 4), "PS CB1 rows 0..3 key light (setter, map_environment)"),
        (row_at(1, 2, 19) + 8..row_at(1, 2, 19) + 12, "PS CB2 row 19.z foliage fade (packet.rs)"),
        (row_at(1, 2, 20)..row_at(1, 2, 20) + 4, "PS CB2 row 20.x light flags (setter)"),
        (row_at(1, 10, 49)..row_at(1, 10, 49) + 4, "PS CB10 row 49.x character darkness (map_environment)"),
    ];
    for stage in 0..2 {
        for (rows, what) in [(0..2, "CB3 rows 0..1 raster"), (5..13, "CB3 rows 5..12 view / inverse view"), (13..17, "CB3 rows 13..16 projection (setter, clutter)"), (21..25, "CB3 rows 21..24 view-projection"), (29..33, "CB3 rows 29..32 view-projection")] {
            v.push((row_at(stage, 3, rows.start)..row_at(stage, 3, rows.end), what));
        }
        v.push((row_at(stage, 10, 0)..row_at(stage, 10, 0) + 4, "CB10 row 0.x exposure (setter)"));
        v.push((row_at(stage, 10, 2) + 12..row_at(stage, 10, 2) + 16, "CB10 row 2.w clock (setter)"));
        v.push((row_at(stage, 10, 3) + 8..row_at(stage, 10, 3) + 16, "CB10 row 3.zw window origin (packet.rs)"));
    }
    v
}

// ------------------------------------------------------------- DXBC read sets ----
/// Constant-buffer rows read by one DXBC program (SM4/5 token walk of SHEX/SHDR).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConstantReads {
    /// Declared size in rows of each `cb#`.
    pub declared: BTreeMap<u32, u32>,
    /// Rows read with an immediate index.
    pub rows: BTreeSet<(u32, u32)>,
    /// `(cb, base)` of relative reads `cb[r + base]` (bounds need the program's data flow).
    pub relative: BTreeSet<(u32, u32)>,
}

fn word(d: &[u8], i: usize) -> Result<u32> {
    d.get(4 * i..4 * i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).map_or_else(|| bad("DXBC token range"), Ok)
}

/// Walks the shader tokens of a DXBC container and lists its constant-buffer reads.
pub fn constant_reads(dxbc: &[u8]) -> Result<ConstantReads> {
    if dxbc.len() < 32 || &dxbc[..4] != b"DXBC" {
        return bad("not a DXBC container");
    }
    let count = u32::from_le_bytes(dxbc[28..32].try_into().unwrap()) as usize;
    let mut code = None;
    for i in 0..count {
        let at = dxbc.get(32 + 4 * i..36 + 4 * i).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
        let Some(at) = at else { return bad("DXBC chunk table") };
        let tag = dxbc.get(at..at + 4);
        if tag == Some(b"SHEX") || tag == Some(b"SHDR") {
            let size = u32::from_le_bytes(dxbc[at + 4..at + 8].try_into().unwrap()) as usize;
            code = dxbc.get(at + 8..at + 8 + size);
        }
    }
    let Some(t) = code else { return bad("DXBC without SHEX/SHDR") };
    let len = word(t, 1)? as usize;
    let mut out = ConstantReads::default();
    let mut i = 2;
    while i < len {
        let tok = word(t, i)?;
        let op = tok & 0x7ff;
        if op == 0x35 {
            // customdata (immediate constant buffer, comments): length in the next token
            let n = word(t, i + 1)? as usize;
            if n < 2 {
                return bad("customdata length");
            }
            i += n;
            continue;
        }
        let n = ((tok >> 24) & 0x7f) as usize;
        if n == 0 {
            return bad("instruction length 0");
        }
        let end = i + n;
        let mut p = i + 1;
        if tok >> 31 != 0 {
            loop {
                let e = word(t, p)?;
                p += 1;
                if e >> 31 == 0 {
                    break;
                }
            }
        }
        let declaration = (0x58..=0x6a).contains(&op) || (0x8f..=0xa6).contains(&op) || op == 0xce || (0x71..=0x74).contains(&op);
        if op == 0x59 {
            // dcl_constantbuffer cb#[size]
            let mut r = ConstantReads::default();
            let (cb, size) = operand(t, &mut p, end, &mut r)?.ok_or_else(|| Error("bank: dcl_constantbuffer operand".into()))?;
            out.declared.insert(cb, size);
        } else if !declaration {
            while p < end {
                if let Some(read) = operand(t, &mut p, end, &mut out)? {
                    out.rows.insert(read);
                }
            }
            if p != end {
                return bad(format!("operands overrun opcode {op:#x}"));
            }
        }
        i = end;
    }
    Ok(out)
}

/// One operand at `p`; returns `(cb, row)` for an immediate 2D constant-buffer index and records
/// relative constant-buffer reads (also nested ones) in `out`.
fn operand(t: &[u8], p: &mut usize, end: usize, out: &mut ConstantReads) -> Result<Option<(u32, u32)>> {
    if *p >= end {
        return bad("operand past instruction");
    }
    let o = word(t, *p)?;
    *p += 1;
    if o >> 31 != 0 {
        loop {
            let e = word(t, *p)?;
            *p += 1;
            if e >> 31 == 0 {
                break;
            }
        }
    }
    let ty = (o >> 12) & 0xff;
    let comps = o & 3;
    match ty {
        4 => {
            *p += if comps == 2 { 4 } else { 1 };
            return Ok(None);
        }
        5 => {
            *p += if comps == 2 { 8 } else { 2 };
            return Ok(None);
        }
        _ => {}
    }
    let dim = ((o >> 20) & 3) as usize;
    let mut idx = [None::<u32>; 3];
    let mut relative = [false; 3];
    for k in 0..dim {
        match (o >> (22 + 3 * k)) & 7 {
            0 => {
                idx[k] = Some(word(t, *p)?);
                *p += 1;
            }
            1 => *p += 2,
            2 => {
                relative[k] = true;
                operand(t, p, end, out)?.map(|r| out.rows.insert(r));
            }
            3 => {
                idx[k] = Some(word(t, *p)?);
                *p += 1;
                relative[k] = true;
                operand(t, p, end, out)?.map(|r| out.rows.insert(r));
            }
            4 => {
                *p += 2;
                relative[k] = true;
                operand(t, p, end, out)?.map(|r| out.rows.insert(r));
            }
            r => return bad(format!("index representation {r}")),
        }
    }
    if ty == 8 && dim == 2 {
        let cb = idx[0].ok_or_else(|| Error("bank: relative cb register".into()))?;
        if relative[1] {
            out.relative.insert((cb, idx[1].unwrap_or(0)));
            return Ok(None);
        }
        return Ok(idx[1].map(|row| (cb, row)));
    }
    Ok(None)
}

/// The original programs that read this bank on the tile path: (container, permutation key,
/// stage 0 VS / 1 PS, registers bound from the bank). Keys: `d2r-render` map_draw.rs storage table
/// and map_actor (actor = models VS key 4 + models PS key 0). Register lists: terrain binds
/// every `b0..b13` from the bank (map_terrain `uniform_dyn`); Standard / foliage / actor bind
/// VS b0 b3 b10 and PS b0..b13 from it (map_standard FRAME_ROOTS + SOURCE_ROOTS, map_foliage_stream
/// GROUP_ROOTS) except the actor VS b2 bone palette; grass binds VS b3 and PS b0 b1 b3 b6 b10
/// (map_grass_draw `LIT_BANK_CBS`; its VS b4 / PS b2 b4 are the biome and grass constants).
/// Terrain HS/DS and the grass visibility PS read no bank register (STATIC, no `dcl_constantbuffer`
/// of a bank register).
pub const TILE_PROGRAMS: [(&str, u32, usize, &[u32]); 9] = [
    ("data/hd/shaders/vs_terrain.bin", 0, 0, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]),
    ("data/hd/shaders/ps_terrain.bin", 0, 1, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]),
    ("data/hd/shaders/vs_models_v.bin", 0, 0, &[0, 3, 10]),
    ("data/hd/shaders/vs_models_v.bin", 1, 0, &[0, 3, 10]),
    ("data/hd/shaders/vs_models_v.bin", 4, 0, &[0, 3, 10]),
    ("data/hd/shaders/ps_models_p.bin", 0, 1, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]),
    ("data/hd/shaders/ps_foliage_p.bin", 1, 1, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]),
    ("data/hd/shaders/ps_grass_lighting_p.bin", 0, 1, &[0, 1, 3, 6, 10]),
    ("data/hd/shaders/vs_grass_visibility_v.bin", 0, 0, &[3]),
];
/// Relative CB10 reads with their bounds from the programs' data flow (STATIC, models / foliage PS
/// asm lines 122-141): `cb10[r + 7]`, r = (18 x 18 ring cell index) >> 6 in 0..=5 -> rows 7..12;
/// `cb10[r + 69]`, r = ((mask & 3) << 2) + CB2[28].x -> rows 69, 73, 77, 81 while CB2[28].x = 0,
/// bounded here by the declared size (90 rows) for any CB2[28].x. Relative cb6 reads of row 0..3
/// + r stay inside block 20 (declared 16 rows) and are counted whole.
pub const CB10_RELATIVE_ROWS: [(u32, std::ops::Range<u32>); 2] = [(7, 7..13), (69, 69..90)];

/// Bank rows `(block, row)` read by the tile programs: immediate reads plus relative reads
/// (CB10 by [`CB10_RELATIVE_ROWS`], other registers as their whole declared size).
/// `programs` = (stage, bank registers, reads) of each program.
pub fn bank_rows_read(programs: &[(usize, &[u32], ConstantReads)]) -> Result<BTreeSet<(usize, usize)>> {
    let mut rows = BTreeSet::new();
    for (stage, bank, r) in programs {
        for &(cb, row) in &r.rows {
            if bank.contains(&cb) {
                rows.insert((block(*stage, cb as usize), row as usize));
            }
        }
        for &(cb, base) in &r.relative {
            if !bank.contains(&cb) {
                continue;
            }
            let range = if cb == 10 {
                let Some((_, range)) = CB10_RELATIVE_ROWS.iter().find(|(b, _)| *b == base) else {
                    return bad(format!("unbounded relative read cb10[r + {base}]"));
                };
                range.clone()
            } else {
                0..r.declared.get(&cb).copied().unwrap_or(96).min(96)
            };
            for row in range {
                rows.insert((block(*stage, cb as usize), row as usize));
            }
        }
    }
    Ok(rows)
}

// ------------------------------------------------------------------- globals ----
/// Minimal DDS reader for the two IBL files (legacy FourCC 113 and DX10 headers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dds {
    pub width: u32,
    pub height: u32,
    pub mips: u32,
    pub faces: u32,
    /// DXGI format number.
    pub format: u32,
    /// Subresource byte ranges, face-major (face 0 mips 0.., face 1 ...).
    pub parts: Vec<std::ops::Range<usize>>,
    /// Bytes after the last subresource (splitsum.dds has a 131072 B zero tail).
    pub tail: usize,
}

fn block_bytes(format: u32) -> Option<(u32, u32)> {
    // (bytes per 4x4 block, 0) for block formats, (0, bytes per pixel) otherwise
    match format {
        70..=72 | 79..=81 => Some((8, 0)),
        73..=78 | 82..=84 | 94..=99 => Some((16, 0)),
        10 => Some((0, 8)),
        2 => Some((0, 16)),
        28 | 29 => Some((0, 4)),
        _ => None,
    }
}

pub fn parse_dds(b: &[u8]) -> Result<Dds> {
    let u = |at: usize| -> Result<u32> { word(&b[at.min(b.len())..], 0) };
    if b.len() < 128 || &b[..4] != b"DDS " || u(4)? != 124 {
        return bad("DDS header");
    }
    let flags = u(8)?;
    let (height, width) = (u(12)?, u(16)?);
    // DDSD_MIPMAPCOUNT absent or 0 -> one level (the game's loader reads 0 as one level).
    let mips = if flags & 0x20000 != 0 { u(28)?.max(1) } else { 1 };
    let fourcc = u(84)?;
    let caps2 = u(112)?;
    let (format, mut at, mut faces) = if fourcc == u32::from_le_bytes(*b"DX10") {
        let (dxgi, misc, array) = (u(128)?, u(136)?, u(140)?.max(1));
        (dxgi, 148, if misc & 4 != 0 { 6 * array } else { array })
    } else {
        // legacy D3DFMT 113 = A16B16G16R16F -> DXGI 10
        match fourcc {
            113 => (10, 128, 1),
            _ => return bad(format!("DDS FourCC {fourcc}")),
        }
    };
    if fourcc != u32::from_le_bytes(*b"DX10") && caps2 & 0xfe00 == 0xfe00 {
        faces = 6;
    }
    let Some((block, pixel)) = block_bytes(format) else { return bad(format!("DDS format {format}")) };
    let mut parts = Vec::new();
    for _ in 0..faces {
        for m in 0..mips {
            let (w, h) = ((width >> m).max(1), (height >> m).max(1));
            let n = if block > 0 { w.div_ceil(4) * h.div_ceil(4) * block } else { w * h * pixel } as usize;
            if at + n > b.len() {
                return bad("DDS payload shorter than its subresources");
            }
            parts.push(at..at + n);
            at += n;
        }
    }
    Ok(Dds { width, height, mips, faces, format, parts, tail: b.len() - at })
}

/// One packet global entry: 8 header words, then (u64 size, bytes) per subresource.
fn global_entry(slot: u32, kind: u32, d: &Dds, bytes: &[u8]) -> Vec<u8> {
    let layers = if kind == KIND_CUBE { d.faces } else { 1 };
    let mut out = Vec::with_capacity(32 + d.parts.iter().map(|r| r.len() + 8).sum::<usize>());
    for w in [MASK_PS, slot, kind, d.width, d.height, layers, d.mips, d.format] {
        out.extend_from_slice(&w.to_le_bytes());
    }
    for r in &d.parts {
        out.extend_from_slice(&(r.len() as u64).to_le_bytes());
        out.extend_from_slice(&bytes[r.clone()]);
    }
    out
}

/// `iblSettings.cubemapFilename` of a biome JSON (STATIC).
pub fn biome_cubemap(biome_json: &[u8]) -> Result<String> {
    let v: serde_json::Value = serde_json::from_slice(biome_json).map_err(|e| Error(format!("bank: biome JSON: {e}")))?;
    match v["iblSettings"]["cubemapFilename"].as_str() {
        Some(s) if !s.is_empty() => Ok(s.to_owned()),
        _ => bad("biome iblSettings.cubemapFilename"),
    }
}

/// The two kept globals of the base packet in packet order: t34 (biome cubemap, cube) then t37
/// (split-sum LUT, 2D). Returns (bytes, count = 2).
pub fn ibl_globals(cubemap: &[u8], splitsum: &[u8]) -> Result<(Vec<u8>, u32)> {
    let cube = parse_dds(cubemap)?;
    if cube.faces != 6 {
        return bad("biome cubemap is not a cube");
    }
    let lut = parse_dds(splitsum)?;
    let mut out = global_entry(34, KIND_CUBE, &cube, cubemap);
    out.extend(global_entry(37, KIND_2D, &lut, splitsum));
    Ok((out, 2))
}

/// The computed base packet parts: (root-constant template, globals, global count).
pub struct BasePacket {
    pub cb: Vec<u8>,
    pub globals: Vec<u8>,
    pub count: u32,
}

/// Everything from installed game files through `read` (`data/...` paths): biome -> cubemap,
/// split-sum LUT, day profile wind; the viewer state is [`Feed::viewer`].
pub fn base_packet(read: &mut dyn FnMut(&str) -> Result<Vec<u8>>, biome: &str, profile: &str) -> Result<BasePacket> {
    let cubemap_path = biome_cubemap(&read(biome)?)?;
    let (globals, count) = ibl_globals(&read(&cubemap_path)?, &read(SPLITSUM_DDS)?)?;
    let wind = profile_wind(&read(profile)?)?;
    Ok(BasePacket { cb: template(&Feed::viewer(wind)), globals, count })
}

// ------------------------------------------------------------------- preparer ----
/// First-start entry `bank-base`: `cb.bin` (43008 B template), `globals.bin` (t34 + t37
/// entries), `count.bin` (u32). Only copies / re-frames original files (no decode), cached so the
/// window producer does not need the CASC storage after the first start.
/// Revision of [`base_packet`]'s output: the Bank45 template, the t34/t37 globals and the count.
/// It is the version of the prepared entry and part of the Bestiary stage cache key, which no
/// longer hashes the base bytes on load (user decision 2026-12-09). **Bump it in the same commit
/// as any change to the produced bytes.**
pub const BASE_PACKET_REVISION: u32 = 2;

pub struct BaseConstants {
    pub biome: String,
    pub profile: String,
}
impl Default for BaseConstants {
    fn default() -> Self {
        Self { biome: ACT1_OUTDOORS_BIOME.into(), profile: ACT1_OUTDOORS_DAY.into() }
    }
}
impl Preparer for BaseConstants {
    fn kind(&self) -> String {
        "bank-base".into()
    }
    fn version(&self) -> u32 {
        BASE_PACKET_REVISION
    }
    fn label(&self) -> String {
        "Bank45 constant template and IBL globals".into()
    }
    fn params(&self) -> Vec<u8> {
        format!("{}\n{}", self.biome, self.profile).into_bytes()
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let mut read = |rel: &str| -> Result<Vec<u8>> { input.game(rel).map(|b| b.to_vec()).map_err(|e| Error(e.0)) };
        let b = base_packet(&mut read, &self.biome, &self.profile).map_err(|e| d2r_assets::Error(e.0))?;
        out.put("cb.bin", b.cb)?;
        out.put("globals.bin", b.globals)?;
        out.put("count.bin", b.count.to_le_bytes().to_vec())?;
        Ok(())
    }
}
/// prep hookup: the preparers of this hookup.
pub fn preparers() -> Vec<Box<dyn Preparer>> {
    vec![Box::new(BaseConstants::default())]
}
/// The installed entry (after `prepared::install`), as base-packet parts.
pub fn installed() -> Option<Result<BasePacket>> {
    let e = d2r_assets::prepared::get("bank-base")?;
    let r = (|| -> d2r_assets::Result<BasePacket> {
        let count = e.read("count.bin")?;
        let count = u32::from_le_bytes(count.get(..4).ok_or_else(|| d2r_assets::Error("bank: count.bin".into()))?.try_into().unwrap());
        Ok(BasePacket { cb: e.read("cb.bin")?, globals: e.read("globals.bin")?, count })
    })();
    Some(r.map_err(|e| Error(e.0)))
}

#[cfg(test)]
#[path = "bank_template_tests.rs"]
mod tests;
