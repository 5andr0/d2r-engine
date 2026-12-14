//! The two-output
//! atlas ribbon UV kernel of the shared lightning caster's Runes layer (light_cast_2 layer 11, renderer 0x276,
//! T_FX_Lightning_Rune_Atlas_03, Atlas.SubDiv 9 x 1, TextureUVs.RotateTexture on).
//!
//! - SOURCE (the two-output CustomU atlas ribbon kernel): the original mode-0 ribbon task writes TWO float2 UV arrays per vertex, the current
//!   atlas tile and the following tile (clamped to the tile count), from the particle's CustomU and
//!   Atlas.TextureID; the ribbon shader in UV_MODE 2 reads both and the texture ID (vertex t4 via cb4[16].y).
//! - PORT: the closed form below reproduces the retained outputs of the original code exactly:
//!   `artifacts/synchronous-sorc101/rune-kernels/proof.json` (16 controls, eight selector combinations, 2 / 3
//!   points, fixture tiles) and `source-packets01/proof.json` (22 actual Rune frames of the accepted capture,
//!   1018 segments, original 9 x 1 grid): `S/sorclight1152/arcs/atlas_model.py`, all match within 2e-6.
//!   * segment s joins points s and s + 1 and writes 4 vertices: (u_s side 0, u_s side 1, u_s+1 side 0,
//!     u_s+1 side 1);
//!   * the tile of segment 0 is the texture ID of point 0, the tile of segment s >= 1 the texture ID of point s + 1
//!     (`trunc(min(|id|, count - 1))`, clamps, no wrap); the second array uses the following tile (clamped);
//!   * side k = lerp(corner a_k, corner b_k, u) with the corner pairs of `SIDES` per selector bytes
//!     (flip0, flip1, rotate); corners in the grid order (u0, v1), (u1, v1), (u1, v0), (u0, v0)
//!     (`tools/particle_atlas.py grid_tile`).
//! - UNRESOLVED (as recorded): live task / upload association of the arrays; the GPU result of the atlas ribbon.

/// Side corner pairs per selector bytes (flip0, flip1, rotate): (side 0 from, to), (side 1 from, to).
pub const SIDES: [((usize, usize), (usize, usize)); 8] = [
    ((3, 2), (0, 1)), // 000
    ((0, 3), (1, 2)), // 001
    ((0, 1), (3, 2)), // 010
    ((3, 0), (2, 1)), // 011
    ((2, 3), (1, 0)), // 100
    ((1, 2), (0, 3)), // 101
    ((1, 0), (2, 3)), // 110
    ((2, 1), (3, 0)), // 111
];

/// The four corners of tile `index` of a `columns` x `rows` grid (grid_tile order, f32 arithmetic).
pub fn grid_corners(index: u32, columns: u32, rows: u32) -> [[f32; 2]; 4] {
    let (x, y) = (index % columns, index / columns);
    let (dx, dy) = (1.0 / columns as f32, 1.0 / rows as f32);
    let (u0, v0) = (x as f32 * dx, y as f32 * dy);
    let (u1, v1) = (u0 + dx, v0 + dy);
    [[u0, v1], [u1, v1], [u1, v0], [u0, v0]]
}

/// Tile selection: `trunc(min(|id|, count - 1))`.
pub fn tile(id: f32, count: usize) -> usize {
    id.abs().min((count - 1) as f32) as usize
}

fn lerp(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// The two UV arrays (4 vertices per segment) of one point sequence.
pub fn atlas_uvs(u: &[f32], ids: &[f32], flags: [u8; 3], tiles: &[[[f32; 2]; 4]]) -> (Vec<[f32; 2]>, Vec<[f32; 2]>) {
    let n = u.len().min(ids.len());
    let mut uv0 = Vec::with_capacity(4 * n.saturating_sub(1));
    let mut uv1 = Vec::with_capacity(uv0.capacity());
    if n < 2 || tiles.is_empty() {
        return (uv0, uv1);
    }
    let sel = ((flags[0] & 1) << 2 | (flags[1] & 1) << 1 | (flags[2] & 1)) as usize;
    let ((a0, b0), (a1, b1)) = SIDES[sel];
    let count = tiles.len();
    for s in 0..n - 1 {
        let t = tile(if s == 0 { ids[0] } else { ids[s + 1] }, count);
        let t1 = (t + 1).min(count - 1);
        for (out, k) in [(&mut uv0, t), (&mut uv1, t1)] {
            let c = &tiles[k];
            for x in [u[s], u[s + 1]] {
                out.push(lerp(c[a0], c[b0], x));
                out.push(lerp(c[a1], c[b1], x));
            }
        }
    }
    (uv0, uv1)
}

// ---- Draw wiring of the atlas ribbon on the enchant node strip (zip -21).
// - SOURCE (the accepted native host of caster129, `artifacts/synchronous-sorc101/tele129/native129/src/
//   ice_blast_source_ribbon.h` `SourceRibbonMaterial`, and its packager `owned_packager.py`): an atlas ribbon draws
//   the original ribbon pair selected with UV_MODE 2 (`builder.shader(features, billboard=True)`); the vertices
//   carry the two kernel outputs at uv (VFX76 44) and uv2 (52); material words 16..19 = (Atlas.Blending,
//   AlphaMask.AtlasAlphaOnly, columns, rows), word 65 (cb4[16].y, the VS texture ID place) = 164 * n with the
//   points' Atlas.TextureID at raw offset 164 of the SoA stream; Runes: 9 x 1, Blending 0, Atlas.Source 1.
// - PORT: one draw per segment with n = 2 points (the enchant node strip): word 65 and the SoA place times 2.
// - HYPOTHESIS (no live packet compared): the kernel's point s is the segment's newer node and side 0 is the node
//   strip's + side (both agree with `kernel_uv` for the eight selector combinations); the chain's first
//   segment is the one whose newer node is the chain head.
// `D2R_RIBBON_ATLAS=0`: Atlas ribbons keep the former quads (read at pack time: no sidecar; and at load time).

pub const ENV: &str = "D2R_RIBBON_ATLAS";
/// Pack sidecar of an atlas ribbon record: D2NVB101 + frame count + VS + PS (the UV_MODE 2 ribbon pair), then
/// D2RATL01 + columns, rows, AlphaMask.AtlasAlphaOnly, Atlas.Blending (the accepted packager's atlas sidecar).
pub const RIBBON_ATLAS: &str = "ribbon-atlas-source.d12";
/// Live frame side entry of an atlas node segment: uv2 of the four vertices (4 x float2), then the TextureID of
/// the newer and of the older node (2 x f32).
pub const ATLAS_SIDE: &str = "ribbon-atlas";
const SIDE_BYTES: usize = 4 * 8 + 8;
/// The raw sample offset of Atlas.TextureID in the original SoA stream (native `m[16*4+1] = 164 * n`).
pub const TEXTURE_ID_PLACE: usize = 164;

/// ON unless `D2R_RIBBON_ATLAS=0`.
pub fn atlas_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| atlas_from(std::env::var(ENV).ok().as_deref()))
}
/// The decision of [`atlas_on`] for an [`ENV`] value (`None` = unset).
pub fn atlas_from(value: Option<&str>) -> bool {
    value.map_or(true, |v| v.trim() != "0" && v.trim() != "off")
}

/// The tile corners of a `columns` x `rows` grid.
pub fn tiles(columns: u32, rows: u32) -> Vec<[[f32; 2]; 4]> {
    (0..columns * rows).map(|i| grid_corners(i, columns, rows)).collect()
}

/// The two UV arrays of ONE segment (the 4 vertices of `atlas_uvs`): u of point s `u_s`, of point s + 1
/// `u_s1`, the segment's tile `id`.
pub fn segment_uvs(u_s: f32, u_s1: f32, id: f32, flags: [u8; 3], tiles: &[[[f32; 2]; 4]]) -> ([[f32; 2]; 4], [[f32; 2]; 4]) {
    let sel = ((flags[0] & 1) << 2 | (flags[1] & 1) << 1 | (flags[2] & 1)) as usize;
    let ((a0, b0), (a1, b1)) = SIDES[sel];
    let count = tiles.len();
    let t = tile(id, count);
    let t1 = (t + 1).min(count - 1);
    let side = |k: usize| -> [[f32; 2]; 4] {
        let c = &tiles[k];
        [lerp(c[a0], c[b0], u_s), lerp(c[a1], c[b1], u_s), lerp(c[a0], c[b0], u_s1), lerp(c[a1], c[b1], u_s1)]
    };
    (side(t), side(t1))
}

/// The `ribbon-atlas-source.d12` sidecar of an Atlas ribbon record (`ribbon_source` returns
/// `None` for Atlas). `None` (former quads): switch off, not Atlas, lit, CorrectDeformation, Atlas.Source 0, no
/// valid SubDiv.
#[allow(clippy::type_complexity)]
pub fn ribbon_atlas_source<E>(
    num: &dyn Fn(&str) -> u32,
    words: &dyn Fn(&str) -> Option<Vec<u32>>,
    additive: bool,
    lit: bool,
    frames: usize,
    select: &dyn Fn(&crate::prepared::shaders::Features) -> std::result::Result<[(Vec<u8>, crate::prepared::shaders::Selected); 2], E>,
) -> std::result::Result<Option<Vec<u8>>, E> {
    if !atlas_on() || num("Atlas") == 0 || lit || num("CorrectDeformation") != 0 || num("Atlas.Source") == 0 {
        return Ok(None);
    }
    let Some(sub) = words("Atlas.SubDiv").filter(|s| s.len() >= 2 && s[0] >= 1 && s[1] >= 1 && s[0] * s[1] <= 4096) else { return Ok(None) };
    let mut f: crate::prepared::shaders::Features =
        [("GRADIENT_REMAP", "GradientRemap"), ("FRESNEL", "Fresnel"), ("UV_DISTORTION", "UVDistortion"), ("ALPHA_REMAP", "AlphaRemap"), ("POPCORN_BLEND", "Blend"), ("POPCORN_BLEND_MASK", "BlendMask")]
            .iter()
            .filter(|(_, p)| num(p) != 0)
            .map(|(f, _)| (f.to_string(), "1".to_string()))
            .collect();
    if additive {
        f.insert("POPCORN_ADDITIVE".into(), "1".into());
    }
    f.insert("UV_MODE".into(), "2".into());
    let sel = select(&f)?;
    let mut v = b"D2NVB101".to_vec();
    v.extend_from_slice(&(frames as u32).to_le_bytes());
    for (b, _) in &sel {
        v.extend_from_slice(&(b.len() as u32).to_le_bytes());
        v.extend_from_slice(b);
    }
    v.extend_from_slice(b"D2RATL01");
    for w in [sub[0], sub[1], num("AlphaMask.AtlasAlphaOnly"), num("Atlas.Blending")] {
        v.extend_from_slice(&w.to_le_bytes());
    }
    Ok(Some(v))
}

/// The atlas words (columns, rows, AlphaMask.AtlasAlphaOnly, Atlas.Blending) after the two blobs of the sidecar.
pub fn params(side: &[u8]) -> Option<[u32; 4]> {
    let u = |at: usize| side.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let mut at = 12;
    for _ in 0..2 {
        at += 4 + u(at)? as usize;
    }
    (side.get(at..at + 8)? == b"D2RATL01").then_some(())?;
    Some([u(at + 8)?, u(at + 12)?, u(at + 16)?, u(at + 20)?])
}

/// A node record of an atlas ribbon (its shader container is the atlas sidecar).
pub fn atlas_record(rec: &super::ParticleRecord) -> bool {
    rec.container.file_name().is_some_and(|n| n == RIBBON_ATLAS)
}

/// Replaces the uv of the node side entry `nodes` with the
/// current-tile output of the atlas kernel and returns the `ATLAS_SIDE` entry (uv2 = following tile, the two
/// TextureIDs). `None`: not an atlas record or no sidecar parameters.
pub fn nodes(rec: &super::ParticleRecord, renderer: u64, rows: &[Vec<super::live_particles::InputRow>], seg: &super::live_particles::RibbonSeg, flags: [bool; 3], nodes: &mut [u8]) -> Option<Vec<u8>> {
    if !atlas_record(rec) || nodes.len() < 512 + 4 * 20 {
        return None;
    }
    let [columns, grid_rows, _, _] = params(rec.files.get(RIBBON_ATLAS)?)?;
    let named = |i: usize, name: &str| rows[i].iter().rev().find(|r| r.renderer == Some(renderer) && r.resolved && r.name == name).map(|r| f32::from_bits(r.words[0]));
    let [_, a, b, hi] = seg.chain;
    let (ua, ub) = named(a, "CustomTextureU.TextureU").zip(named(b, "CustomTextureU.TextureU")).unwrap_or((0.0, 1.0));
    let (ida, idb) = (named(a, "Atlas.TextureID").unwrap_or(0.0), named(b, "Atlas.TextureID").unwrap_or(0.0));
    let first = hi == b;
    let (uv0, uv1) = segment_uvs(ub, ua, if first { idb } else { ida }, flags.map(u8::from), &tiles(columns, grid_rows));
    let mut side = Vec::with_capacity(SIDE_BYTES);
    for k in 0..4 {
        for (i, x) in uv0[k].iter().enumerate() {
            nodes[512 + k * 20 + 12 + i * 4..512 + k * 20 + 16 + i * 4].copy_from_slice(&x.to_le_bytes());
        }
        for x in uv1[k] {
            side.extend_from_slice(&x.to_le_bytes());
        }
    }
    side.extend_from_slice(&idb.to_le_bytes());
    side.extend_from_slice(&ida.to_le_bytes());
    Some(side)
}

/// Uv2 (VFX76 52) of an atlas node segment = the following tile.
pub fn second_uv(fr: &super::ParticleFrame, out: &mut [u8]) {
    let Some(s) = fr.side.get(ATLAS_SIDE).filter(|s| s.len() == SIDE_BYTES) else { return };
    if out.len() != 4 * 76 {
        return;
    }
    for k in 0..4 {
        out[k * 76 + 52..k * 76 + 60].copy_from_slice(&s[k * 8..k * 8 + 8]);
    }
}

/// The atlas material words and the two
/// TextureIDs at their SoA place (n = 2: newer node first, as the node SoA).
pub fn export(rec: &super::ParticleRecord, fr: &super::ParticleFrame, cb: &mut [u8], stream: &mut [u8]) {
    let (Some(s), Some(p)) = (fr.side.get(ATLAS_SIDE).filter(|s| s.len() == SIDE_BYTES), rec.files.get(RIBBON_ATLAS).and_then(|f| params(f))) else { return };
    let [columns, rows, alpha_only, blending] = p;
    for (index, v) in [(16, blending), (17, alpha_only), (18, columns), (19, rows), (65, (TEXTURE_ID_PLACE * 2) as u32)] {
        super::word(cb, index, v);
    }
    let at = TEXTURE_ID_PLACE * 2;
    if stream.len() >= at + 8 {
        stream[at..at + 8].copy_from_slice(&s[32..40]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<[[f32; 2]; 4]> {
        (0..9).map(|k| {
            let k = k as f32;
            [[k + 0.1, k + 0.2], [k + 0.7, k + 0.2], [k + 0.7, k + 0.9], [k + 0.1, k + 0.9]]
        }).collect()
    }
    fn close(a: &[[f32; 2]], b: &[[f32; 2]]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(p, q)| (p[0] - q[0]).abs() < 2e-6 && (p[1] - q[1]).abs() < 2e-6)
    }

    /// rune-kernels/proof.json controls (original code), fixture tiles: flags 000 and 001 (the Runes setting).
    #[test]
    fn original_kernel_controls() {
        let t = fixture();
        let (a, b) = atlas_uvs(&[0., 0.5, 1.], &[1., 2., 3.], [0, 0, 0], &t);
        assert!(close(&a, &[[1.1, 1.9], [1.1, 1.2], [1.4, 1.9], [1.4, 1.2], [3.4, 3.9], [3.4, 3.2], [3.7, 3.9], [3.7, 3.2]]));
        assert!(close(&b, &[[2.1, 2.9], [2.1, 2.2], [2.4, 2.9], [2.4, 2.2], [4.4, 4.9], [4.4, 4.2], [4.7, 4.9], [4.7, 4.2]]));
        let (a, b) = atlas_uvs(&[0., 0.5, 1.], &[1., 2., 3.], [0, 0, 1], &t);
        assert!(close(&a, &[[1.1, 1.2], [1.7, 1.2], [1.1, 1.55], [1.7, 1.55], [3.1, 3.55], [3.7, 3.55], [3.1, 3.9], [3.7, 3.9]]));
        assert!(close(&b, &[[2.1, 2.2], [2.7, 2.2], [2.1, 2.55], [2.7, 2.55], [4.1, 4.55], [4.7, 4.55], [4.1, 4.9], [4.7, 4.9]]));
        let (a, _) = atlas_uvs(&[0., 1.], &[1., 1.], [1, 1, 1], &t);
        assert!(close(&a, &[[1.7, 1.9], [1.1, 1.9], [1.7, 1.2], [1.1, 1.2]]));
        let (a, _) = atlas_uvs(&[0., 1.], &[1., 1.], [1, 0, 0], &t);
        assert!(close(&a, &[[1.7, 1.9], [1.7, 1.2], [1.1, 1.9], [1.1, 1.2]]));
    }

    /// source-packets01 frame 5 (actual Rune points, 9 x 1 grid, rotate): first three segments.
    #[test]
    fn actual_rune_frame_and_clamp() {
        let tiles: Vec<_> = (0..9).map(|i| grid_corners(i, 9, 1)).collect();
        let u = [0.29126, 0.24272, 0.24272, 0.19417];
        let (a, b) = atlas_uvs(&u, &[1., 1., 1., 1.], [0, 0, 1], &tiles);
        assert!((a[0][0] - 1. / 9.).abs() < 1e-6 && (a[0][1] - (1. - 0.29126)).abs() < 1e-6);
        assert!((a[1][0] - 2. / 9.).abs() < 1e-6 && (b[0][0] - 2. / 9.).abs() < 1e-6 && (b[1][0] - 3. / 9.).abs() < 1e-6);
        assert_eq!(a.len(), 12);
        // clamp, no wrap; negative IDs use |id|
        assert_eq!(tile(42., 9), 8);
        assert_eq!(tile(-2.5, 9), 2);
        let (_, b) = atlas_uvs(&[0., 1.], &[8., 8.], [0, 0, 1], &tiles);
        assert!((b[0][0] - 8. / 9.).abs() < 1e-6);
    }

    /// The per-segment form used by the node strip equals the whole-sequence kernel (all eight selectors,
    /// first segment uses point 0's ID, later segments point s + 1's).
    #[test]
    fn segment_form_equals_the_kernel() {
        let tiles: Vec<_> = (0..9).map(|i| grid_corners(i, 9, 1)).collect();
        let (u, ids) = ([0.9f32, 0.6, 0.35, 0.1], [2.0f32, 5.0, 7.0, 3.0]);
        for sel in 0..8u8 {
            let flags = [sel >> 2 & 1, sel >> 1 & 1, sel & 1];
            let (a, b) = atlas_uvs(&u, &ids, flags, &tiles);
            for s in 0..3 {
                let id = if s == 0 { ids[0] } else { ids[s + 1] };
                let (x, y) = segment_uvs(u[s], u[s + 1], id, flags, &tiles);
                assert!(close(&a[4 * s..4 * s + 4], &x) && close(&b[4 * s..4 * s + 4], &y), "selector {sel} segment {s}");
            }
        }
    }

    /// The pack sidecar carries the atlas words after the two blobs; a sidecar without them gives `None`.
    #[test]
    fn sidecar_atlas_words() {
        let mut v = b"D2NVB101".to_vec();
        v.extend_from_slice(&5u32.to_le_bytes());
        for blob in [&b"vs"[..], &b"pixel"[..]] {
            v.extend_from_slice(&(blob.len() as u32).to_le_bytes());
            v.extend_from_slice(blob);
        }
        assert_eq!(params(&v), None);
        v.extend_from_slice(b"D2RATL01");
        for w in [9u32, 1, 0, 0] {
            v.extend_from_slice(&w.to_le_bytes());
        }
        assert_eq!(params(&v), Some([9, 1, 0, 0]));
    }
}
