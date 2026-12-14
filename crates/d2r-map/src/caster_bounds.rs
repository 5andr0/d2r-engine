//! parts B1.2b: the world AABB of one raw20 draw, as `map_shadows::caster_bounds` computes
//! it for the shadow casters. One copy shared by the renderer (packet route) and the thin bank
//! packet producer (bank_template), which writes the AABB into the model reference record because
//! the GPU asset cache keeps no CPU vertex bytes.
//!
//! Arithmetic (must stay bit-identical to the renderer's former inline code):
//! - position: snorm16 x/y/z scaled by `exp2(13 * snorm16 w)`, each snorm `max(-1)`;
//! - world: the first 16 f32 of the draw's root-0 bank bytes (row-vector convention,
//!   `p.x*m[c] + p.y*m[4+c] + p.z*m[8+c] + m[12+c]`, evaluated left to right);
//! - AABB: f32 min/max over every vertex; every bound must be finite.

/// Bytes per raw20 vertex.
pub const RAW20_STRIDE: usize = 20;

/// Object-space position of one raw20 vertex (its first 8 bytes).
pub fn raw20_position(v: &[u8]) -> [f32; 3] {
    let s = |i: usize| (i16::from_le_bytes([v[i * 2], v[i * 2 + 1]]) as f32 / 32767.).max(-1.);
    let k = (13. * s(3)).exp2();
    [s(0) * k, s(1) * k, s(2) * k]
}

/// The world matrix of a draw: the first 16 f32 of its root-0 bank bytes.
pub fn root0_world(root0: &[u8]) -> Result<[f32; 16], String> {
    if root0.len() < 64 {
        return Err(format!("root 0 holds {} bytes, a world matrix needs 64", root0.len()));
    }
    Ok(std::array::from_fn(|k| f32::from_le_bytes(root0[k * 4..k * 4 + 4].try_into().unwrap())))
}

/// World AABB `[lo, hi]` of raw20 `vertices` under `world`.
pub fn raw20_world_aabb(vertices: &[u8], world: &[f32; 16]) -> Result<[[f32; 3]; 2], String> {
    if vertices.is_empty() || vertices.len() % RAW20_STRIDE != 0 {
        return Err("raw20 caster vertices".into());
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for v in vertices.chunks_exact(RAW20_STRIDE) {
        let p = raw20_position(v);
        for c in 0..3 {
            let w = p[0] * world[c] + p[1] * world[4 + c] + p[2] * world[8 + c] + world[12 + c];
            lo[c] = lo[c].min(w);
            hi[c] = hi[c].max(w);
        }
    }
    if !lo.iter().chain(&hi).all(|x| x.is_finite()) {
        return Err("finite caster bounds".into());
    }
    Ok([lo, hi])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_world_bounds_the_decoded_positions() {
        let mut v = vec![0u8; 40];
        // vertex 0: x = 1.0 (32767), scale exponent 0; vertex 1: y = -1.0 (-32768 clamps to -1).
        v[0..2].copy_from_slice(&32767i16.to_le_bytes());
        v[22..24].copy_from_slice(&(-32768i16).to_le_bytes());
        let id: [f32; 16] = std::array::from_fn(|k| if k % 5 == 0 { 1. } else { 0. });
        assert_eq!(raw20_world_aabb(&v, &id).unwrap(), [[0., -1., 0.], [1., 0., 0.]]);
        assert!(raw20_world_aabb(&v[..30], &id).is_err());
        assert!(root0_world(&[0; 63]).is_err());
    }
}
