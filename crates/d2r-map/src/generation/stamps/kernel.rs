//! Binary32 kernels of the terrain stamp selector.
//!
//! Terrain stamp math. Every operation is a separately rounded binary32 operation in the
//! original grouping (Rust never contracts to fused multiply-add). Matrices are row-major,
//! row-vector convention: rows 0..2 are the axes, row 3 the translation.

pub type Mat = [[f32; 4]; 4];
pub type V4 = [f32; 4];

#[inline]
pub fn hsum4(a: V4) -> f32 {
    (a[0] + a[1]) + (a[2] + a[3])
}
#[inline]
fn mul4(a: V4, b: V4) -> V4 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2], a[3] * b[3]]
}
#[inline]
fn add4(a: V4, b: V4) -> V4 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}
#[inline]
fn sub4(a: V4, b: V4) -> V4 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]]
}
#[inline]
fn scale4(s: f32, a: V4) -> V4 {
    [s * a[0], s * a[1], s * a[2], s * a[3]]
}

/// Translation-rotation-scale constructor (quaternion `q = x, y, z, w`).
pub fn trs(p: [f32; 3], q: V4, s: [f32; 3]) -> Mat {
    let [x, y, z, w] = q;
    let (x2, y2, z2, w2) = (x + x, y + y, z + z, w + w);
    let (xx, yy, zz) = (x2 * x, y2 * y, z2 * z);
    let (xy, xz, yz) = (x2 * y, x2 * z, y2 * z);
    let (wx, wy, wz) = (w2 * x, w2 * y, w2 * z);
    let r0 = [(1.0 - yy) - zz, xy + wz, xz - wy, 0.0];
    let r1 = [xy - wz, (1.0 - xx) - zz, wx + yz, 0.0];
    let r2 = [wy + xz, yz - wx, (1.0 - xx) - yy, 0.0];
    [scale4(s[0], r0), scale4(s[1], r1), scale4(s[2], r2), [p[0], p[1], p[2], 1.0]]
}

/// Binary64 evaluation rounded to binary32 (the original's libm convention).
#[inline]
fn atan2f(y: f32, x: f32) -> f32 {
    (y as f64).atan2(x as f64) as f32
}
#[inline]
fn sinf(a: f32) -> f32 {
    (a as f64).sin() as f32
}
#[inline]
fn cosf(a: f32) -> f32 {
    (a as f64).cos() as f32
}
/// `maxss(a, b)`: `a` when `a > b`, else `b`.
#[inline]
fn max_ss(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// Flattens a stamp world matrix to the XZ plane and applies the snap bits
/// (4: scale to multiples of 10, 1: position to the 10-unit grid, 2: yaw to quarter turns).
pub fn flatten_snap(w: &Mat, snap: u32) -> Mat {
    let mut sx = (w[0][2] * w[0][2] + w[0][0] * w[0][0]).sqrt();
    let mut sz = (w[2][2] * w[2][2] + w[2][0] * w[2][0]).sqrt();
    let mut yaw = -atan2f(-w[0][2], w[0][0]);
    let (mut tx, mut tz) = (w[3][0], w[3][2]);
    if snap & 4 != 0 {
        sx = max_ss(10.0, (sx / 10.0).round() * 10.0);
        sz = max_ss(10.0, (sz / 10.0).round() * 10.0);
    }
    if snap & 1 != 0 {
        let h = sx * 0.5;
        tx = ((tx - h) / 10.0).round() * 10.0 + h;
        let h = sz * 0.5;
        tz = ((tz - h) / 10.0).round() * 10.0 + h;
    }
    if snap & 2 != 0 {
        const QUARTER: f32 = 1.570_796_4;
        yaw = (yaw / QUARTER).round() * QUARTER;
    }
    let a = yaw * 0.5;
    let (s, c) = (sinf(a), cosf(a));
    trs([tx, 0.0, tz], [s * 0.0, s, s * 0.0, c], [sx, 1.0, sz])
}

/// Oriented rectangle in the XZ plane.
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub extent: V4,
    pub centre: V4,
    pub u: V4,
    pub v: V4,
    pub corners: [V4; 4],
}

impl Rect {
    fn build(extent: V4, centre: V4, u: V4) -> Self {
        let v = [-u[1], u[0], 0.0, 0.0];
        let half = scale4(0.5, extent);
        let a = mul4(half, u);
        let b = mul4(half, v);
        let cma = sub4(centre, a);
        let apc = add4(a, centre);
        Rect { extent, centre, u, v, corners: [sub4(cma, b), sub4(apc, b), add4(apc, b), add4(cma, b)] }
    }
    /// Rectangle of a transform: x axis and z axis lengths in XZ, centred on the translation.
    pub fn of(m: &Mat) -> Self {
        let ur = [m[0][0], m[0][2], 0.0, 0.0];
        let len0 = hsum4(mul4(ur, ur)).sqrt();
        let len2 = ((m[2][0] * m[2][0] + 0.0 * 0.0) + m[2][2] * m[2][2]).sqrt();
        let inv = 1.0 / hsum4(mul4(ur, ur)).sqrt();
        Self::build([len0, len2, 0.0, 0.0], [m[3][0], m[3][2], m[3][1], 0.0], scale4(inv, ur))
    }
    /// The 180x180 window query rectangle at absolute origin tile `o`.
    pub fn query(o: [i32; 2]) -> Self {
        let angle: f32 = -0.0;
        let u = [-cosf(angle), sinf(angle), 0.0, 0.0];
        let centre = [o[0] as f32 * 10.0 + 90.0, o[1] as f32 * 10.0 + 90.0, 0.0, 0.0];
        Self::build([180.0, 180.0, 0.0, 0.0], centre, u)
    }
    pub fn half(&self) -> V4 {
        scale4(0.5, self.extent)
    }
}

/// Separating-axis test of two rectangles after a squared-radius rejection.
pub fn overlap(a: &Rect, b: &Rect) -> bool {
    let ha = a.half();
    let hb = b.half();
    let sa = hsum4(mul4(ha, ha));
    let sb = hsum4(mul4(hb, hb));
    let d = sub4(a.centre, b.centre);
    if hsum4(mul4(d, d)) > sa + sb {
        return false;
    }
    for axis in [a.u, a.v, b.u, b.v] {
        let range = |r: &Rect| {
            let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
            for c in &r.corners {
                let p = hsum4(mul4(axis, *c));
                lo = lo.min(p);
                hi = hi.max(p);
            }
            (lo, hi)
        };
        let (amin, amax) = range(a);
        let (bmin, bmax) = range(b);
        if bmin >= amax || amin >= bmax {
            return false;
        }
    }
    true
}

/// Transform of absolute cache tile `(x, z)` (10x10 units, centred, elevation 0).
pub fn tile_matrix(x: i32, z: i32) -> Mat {
    let px = (x as f32 * 10.0 + 5.0) + 0.0;
    let pz = (z as f32 * 10.0 + 5.0) + 0.0;
    trs([px, 0.0, pz], [0.0, 0.0, 0.0, 1.0], [10.0, 1.0, 10.0])
}

/// General 4x4 inverse by adjugate and determinant in the original operation order.
#[rustfmt::skip]
pub fn inverse(m: &Mat) -> Mat {
    let [[m00, m01, m02, m03], [m10, m11, m12, m13], [m20, m21, m22, m23], [m30, m31, m32, m33]] = *m;
    let adj = [
        [
            ((((m12*m23)*m31 + (m11*m22)*m33) + (m13*m21)*m32) - (m13*m22)*m31) - (m12*m21)*m33 - (m11*m23)*m32,
            -(((((m02*m23)*m31 + (m01*m22)*m33) + (m03*m21)*m32) - (m03*m22)*m31) - (m02*m21)*m33 - (m01*m23)*m32),
            ((((m02*m13)*m31 + (m01*m12)*m33) + (m03*m11)*m32) - (m03*m12)*m31) - (m02*m11)*m33 - (m01*m13)*m32,
            -(((((m02*m13)*m21 + (m01*m12)*m23) + (m03*m11)*m22) - (m03*m12)*m21) - (m02*m11)*m23 - (m01*m13)*m22),
        ],
        [
            -(((((m10*m22)*m33 + (m12*m23)*m30) + (m20*m13)*m32) - (m13*m22)*m30) - (m20*m12)*m33 - (m10*m23)*m32),
            ((((m00*m22)*m33 + (m02*m23)*m30) + (m20*m03)*m32) - (m03*m22)*m30) - (m20*m02)*m33 - (m00*m23)*m32,
            -(((((m00*m12)*m33 + (m02*m13)*m30) + (m10*m03)*m32) - (m03*m12)*m30) - (m10*m02)*m33 - (m00*m13)*m32),
            ((((m02*m13)*m20 + (m00*m12)*m23) + (m10*m03)*m22) - (m03*m12)*m20) - (m10*m02)*m23 - (m00*m13)*m22,
        ],
        [
            ((((m10*m21)*m33 + (m11*m23)*m30) + (m20*m13)*m31) - (m13*m21)*m30) - (m20*m11)*m33 - (m10*m23)*m31,
            -(((((m00*m21)*m33 + (m01*m23)*m30) + (m20*m03)*m31) - (m03*m21)*m30) - (m20*m01)*m33 - (m00*m23)*m31),
            ((((m00*m11)*m33 + (m01*m13)*m30) + (m10*m03)*m31) - (m03*m11)*m30) - (m10*m01)*m33 - (m00*m13)*m31,
            -(((((m01*m13)*m20 + (m00*m11)*m23) + (m10*m03)*m21) - (m03*m11)*m20) - (m10*m01)*m23 - (m00*m13)*m21),
        ],
        [
            -(((((m10*m21)*m32 + (m11*m22)*m30) + (m20*m12)*m31) - (m12*m21)*m30) - (m20*m11)*m32 - (m10*m22)*m31),
            ((((m00*m21)*m32 + (m01*m22)*m30) + (m20*m02)*m31) - (m02*m21)*m30) - (m20*m01)*m32 - (m00*m22)*m31,
            -(((((m00*m11)*m32 + (m01*m12)*m30) + (m10*m02)*m31) - (m02*m11)*m30) - (m10*m01)*m32 - (m00*m12)*m31),
            ((((m01*m12)*m20 + (m00*m11)*m22) + (m10*m02)*m21) - (m02*m11)*m20) - (m10*m01)*m22 - (m00*m12)*m21,
        ],
    ];
    let d0 = ((((m12*m23)*m31 + (m11*m22)*m33) + (m13*m21)*m32) - (m13*m22)*m31) - (m12*m21)*m33 - (m11*m23)*m32;
    let d1 = ((((m12*m23)*m30 + (m10*m22)*m33) + (m20*m13)*m32) - (m13*m22)*m30) - (m20*m12)*m33 - (m10*m23)*m32;
    let d2 = ((((m11*m23)*m30 + (m10*m21)*m33) + (m20*m13)*m31) - (m13*m21)*m30) - (m20*m11)*m33 - (m10*m23)*m31;
    let d3 = ((((m11*m22)*m30 + (m10*m21)*m32) + (m20*m12)*m31) - (m12*m21)*m30) - (m20*m11)*m32 - (m10*m22)*m31;
    let det = (((d0*m00) - (d1*m01)) + (d2*m02)) - (d3*m03);
    let r = 1.0 / det;
    adj.map(|row| row.map(|x| r * x))
}

/// Row-vector product `a @ b`, each element accumulated `((+0 + p0) + p1) + p2) + p3`.
pub fn matmul(a: &Mat, b: &Mat) -> Mat {
    let mut out = [[0.0f32; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            let mut acc = 0.0f32;
            for k in 0..4 {
                acc += a[i][k] * b[k][j];
            }
            out[i][j] = acc;
        }
    }
    out
}

pub const IDENTITY: Mat = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
