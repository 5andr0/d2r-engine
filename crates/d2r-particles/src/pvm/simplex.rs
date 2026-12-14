//! `noise(x)` (904): exact port of the reference `dispatchNoise` simplex kernels (`simplexNoise1..4`,
//! probe_b/probe `cbem_dispatchers.cpp`). Distinct from `fast.noise` (D2R scalar noise, `noise.rs`).
use super::libm::floorf;

const PERM: [u8; 256] = super::noise::perlin_permutation!();
#[inline]
fn perm(i: u32) -> u8 {
    PERM[(i & 255) as usize]
}
/// `static_cast<i32>(float)` then `static_cast<u8>` (x64: out of range -> 0x80000000 -> 0).
#[inline]
fn u8_of(v: f32) -> u32 {
    (super::libm::f2i(v) as u8) as u32
}

#[inline]
fn grad1(hash: u8) -> f32 {
    let mag = (hash & 7) as f32 + 1.0;
    if hash & 8 != 0 { -mag } else { mag }
}
pub fn noise1(x: f32) -> f32 {
    let i0 = floorf(x);
    let x0 = x - i0;
    let x1 = x0 - 1.0;
    let u0 = super::libm::f2i(i0) as u8;
    let t0 = 1.0 - (x0 * x0);
    let t1 = 1.0 - (x1 * x1);
    let t0s = t0 * t0;
    let t1s = t1 * t1;
    let n0 = t0s * t0s * x0 * grad1(perm(u0 as u32));
    // `u0 + 1U`: u8 promoted to unsigned, then perm masks with 255.
    let n1 = t1s * t1s * x1 * grad1(perm(u0 as u32 + 1));
    0.395_000_01 * (n0 + n1)
}

#[inline]
fn grad2(hash: u8, x: f32, y: f32) -> f32 {
    let h = (hash & 7) as u32;
    let (u, v) = if h >= 4 { (y, x) } else { (x, y) };
    let su = if hash & 1 != 0 { -u } else { u };
    let sv = if hash & 2 != 0 { -v } else { v };
    su + (2.0 * sv)
}
pub fn noise2(x: f32, y: f32) -> f32 {
    const F2: f32 = 0.366_025_39;
    const G2: f32 = 0.211_324_87;
    const G2X2: f32 = 0.422_649_74;
    let fast_floor = |v: f32| if v <= 0.0 { super::libm::f2i(v).wrapping_sub(1) } else { super::libm::f2i(v) };
    let s = (x + y) * F2;
    let i = fast_floor(x + s);
    let j = fast_floor(y + s);
    let t = i.wrapping_add(j) as f32 * G2;
    let x0 = x - (i as f32 - t);
    let y0 = y - (j as f32 - t);
    let (i1, j1) = if x0 <= y0 { (0i32, 1i32) } else { (1, 0) };
    let x1 = (x0 - i1 as f32) + G2;
    let y1 = (y0 - j1 as f32) + G2;
    let x2 = (x0 - 1.0) + G2X2;
    let y2 = (y0 - 1.0) + G2X2;
    let ii = (i as u8) as u32;
    let jj = (j as u8) as u32;
    let corner = |t_: f32, hash: u8, cx: f32, cy: f32| {
        if t_ < 0.0 {
            return 0.0;
        }
        let t2 = t_ * t_;
        t2 * t2 * grad2(hash, cx, cy)
    };
    let n0 = corner((0.5 - (x0 * x0)) - (y0 * y0), perm(perm(jj) as u32 + ii), x0, y0);
    let n1 = corner((0.5 - (x1 * x1)) - (y1 * y1), perm(perm(j1 as u32 + jj) as u32 + i1 as u32 + ii), x1, y1);
    let n2 = corner((0.5 - (x2 * x2)) - (y2 * y2), perm(ii + 1 + perm(jj + 1) as u32), x2, y2);
    40.0 * ((n0 + n1) + n2)
}

#[inline]
fn grad3(hash: u8, x: f32, y: f32, z: f32) -> f32 {
    let h = (hash & 15) as u32;
    let u = if h < 8 { x } else { y };
    let b = if h == 12 || h == 14 { x } else { z };
    let v = if h < 4 { y } else { b };
    let su = if h & 1 != 0 { -u } else { u };
    let sv = if h & 2 != 0 { -v } else { v };
    su + sv
}
const ORDER3: [[u8; 6]; 8] = [[1, 0, 0, 1, 1, 0], [0, 1, 0, 0, 1, 1], [0, 0, 1, 1, 0, 1], [0, 0, 1, 0, 1, 1], [1, 0, 0, 1, 1, 0], [0, 1, 0, 1, 1, 0], [1, 0, 0, 1, 0, 1], [0, 0, 1, 0, 1, 1]];
pub fn noise3(x: f32, y: f32, z: f32) -> f32 {
    const F3: f32 = 0.333_333_34;
    const G3: f32 = 0.166_666_67;
    const STEP1: [f32; 2] = [G3, -1.0 + G3];
    const STEP2: [f32; 2] = [G3 + G3, -1.0 + (G3 + G3)];
    const STEP3: f32 = -0.5;
    let s = ((x + y) + z) * F3;
    let fi = floorf(x + s);
    let fj = floorf(y + s);
    let fk = floorf(z + s);
    let t = ((fi + fj) + fk) * G3;
    let x0 = (x - fi) + t;
    let y0 = (y - fj) + t;
    let z0 = (z - fk) + t;
    let mask = (x0 < y0) as usize | (((y0 < z0) as usize) << 1) | (((z0 < x0) as usize) << 2);
    let o = &ORDER3[mask];
    let (ii, jj, kk) = (u8_of(fi), u8_of(fj), u8_of(fk));
    let cx = [x0, x0 + STEP1[o[0] as usize], x0 + STEP2[o[3] as usize], x0 + STEP3];
    let cy = [y0, y0 + STEP1[o[1] as usize], y0 + STEP2[o[4] as usize], y0 + STEP3];
    let cz = [z0, z0 + STEP1[o[2] as usize], z0 + STEP2[o[5] as usize], z0 + STEP3];
    let o32 = |k: usize| o[k] as u32;
    let h = [
        perm(perm(perm(kk) as u32 + jj) as u32 + ii),
        perm(perm(perm(kk + o32(2)) as u32 + jj + o32(1)) as u32 + ii + o32(0)),
        perm(perm(perm(kk + o32(5)) as u32 + jj + o32(4)) as u32 + ii + o32(3)),
        perm(perm(perm(kk + 1) as u32 + 1 + jj) as u32 + 1 + ii),
    ];
    let mut sum = 0.0f32;
    for c in 0..4 {
        let raw = ((-0.600_000_02 + (cx[c] * cx[c])) + (cy[c] * cy[c])) + (cz[c] * cz[c]);
        let tc = if raw < 0.0 { raw } else { 0.0 };
        let tc2 = tc * tc;
        sum += tc2 * tc2 * grad3(h[c], cx[c], cy[c], cz[c]);
    }
    32.0 * sum
}

#[inline]
fn grad4(hash: u8, x: f32, y: f32, z: f32, w: f32) -> f32 {
    let h = (hash & 31) as u32;
    let u = if h < 24 { x } else { y };
    let v = if h < 16 { y } else { z };
    let t = if h < 8 { z } else { w };
    let su = if hash & 1 != 0 { -u } else { u };
    let sv = if hash & 2 != 0 { -v } else { v };
    let st = if hash & 4 != 0 { -t } else { t };
    (su + sv) + st
}
const ORDER4: [[u8; 4]; 64] = [
    [0, 1, 2, 3], [1, 0, 2, 3], [0, 2, 1, 3], [0, 0, 0, 0], [0, 1, 3, 2], [1, 0, 3, 2], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [2, 0, 1, 3], [1, 2, 0, 3], [2, 1, 0, 3], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0],
    [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [2, 0, 3, 1], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [3, 0, 1, 2], [0, 0, 0, 0], [3, 1, 0, 2], [0, 0, 0, 0], [3, 0, 2, 1], [0, 0, 0, 0], [0, 0, 0, 0],
    [0, 0, 0, 0], [0, 0, 0, 0], [0, 3, 1, 2], [0, 0, 0, 0], [0, 2, 3, 1], [0, 0, 0, 0], [0, 3, 2, 1], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [1, 3, 0, 2], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0],
    [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [1, 2, 3, 0], [2, 1, 3, 0], [1, 3, 2, 0], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [2, 3, 0, 1], [3, 2, 0, 1], [0, 0, 0, 0], [3, 1, 2, 0], [2, 3, 1, 0], [3, 2, 1, 0],
];
pub fn noise4(x: f32, y: f32, z: f32, w: f32) -> f32 {
    const F4: f32 = 0.309_017;
    const G4: f32 = 0.138_196_6;
    const G4X2: f32 = 0.276_393_2;
    const G4X3: f32 = 0.414_589_82;
    const G4X4M1: f32 = -0.447_213_59;
    let s = (((x + y) + z) + w) * F4;
    let fi = floorf(x + s);
    let fj = floorf(y + s);
    let fk = floorf(z + s);
    let fl = floorf(w + s);
    let t = (((fi + fj) + fk) + fl) * G4;
    let p0 = [(x - fi) + t, (y - fj) + t, (z - fk) + t, (w - fl) + t];
    let xc = (p0[0] > p0[1]) as usize
        | (((p0[1] > p0[2]) as usize) << 1)
        | (((p0[2] > p0[3]) as usize) << 2)
        | (((p0[0] > p0[2]) as usize) << 3)
        | (((p0[0] > p0[3]) as usize) << 4)
        | (((p0[1] > p0[3]) as usize) << 5);
    let rank = &ORDER4[xc];
    let base = [u8_of(fi), u8_of(fj), u8_of(fk), u8_of(fl)];
    let mut c = [[0f32; 4]; 5];
    let mut idx = [[0u32; 4]; 5];
    for a in 0..4 {
        let s1 = (rank[a] > 2) as u32;
        let s2 = (rank[a] > 1) as u32;
        let s3 = (rank[a] > 0) as u32;
        c[0][a] = p0[a];
        c[1][a] = (p0[a] - s1 as f32) + G4;
        c[2][a] = (p0[a] - s2 as f32) + G4X2;
        c[3][a] = (p0[a] - s3 as f32) + G4X3;
        c[4][a] = p0[a] + G4X4M1;
        idx[0][a] = base[a];
        idx[1][a] = base[a] + s1;
        idx[2][a] = base[a] + s2;
        idx[3][a] = base[a] + s3;
        idx[4][a] = base[a] + 1;
    }
    let mut sum = 0.0f32;
    for k in 0..5 {
        let tc = 0.600_000_02 - ((((c[k][0] * c[k][0]) + (c[k][1] * c[k][1])) + (c[k][2] * c[k][2])) + (c[k][3] * c[k][3]));
        if tc < 0.0 {
            continue;
        }
        let h = perm(perm(perm(perm(idx[k][3]) as u32 + idx[k][2]) as u32 + idx[k][1]) as u32 + idx[k][0]);
        let tc2 = tc * tc;
        sum += tc2 * tc2 * grad4(h, c[k][0], c[k][1], c[k][2], c[k][3]);
    }
    27.0 * sum
}
