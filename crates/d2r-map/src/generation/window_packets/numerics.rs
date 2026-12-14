//! Float64 arithmetic profile of the retained NumPy 2.5.4 / scipy-openblas 0.3.34
//! (DYNAMIC_ARCH, Zen/Haswell kernels) host that produced the from_window_sources packets.
//!
//! AUTHORED host profile, not original game arithmetic. Each rule was checked
//! bit-for-bit against that NumPy build on random and source matrices
//! (908 window_packets bit checks):
//! * 2-D `@` with at least two rows (dgemm): per element a fused multiply-add chain
//!   from +0 over k in order, then added to the zeroed output.
//! * 1-D `@` / `norm` (ddot scalar tail): plain sequential sums.
//! * `inv` (dgesv = getf2 + getrs): unblocked left-looking LU with plain dot/gemv
//!   tails and reciprocal pivot scaling; the triangular solves use the generic
//!   trsm `solve` (plain products) with fused gemm updates between 4/2/1 row blocks.

/// `a @ b` for `n >= 2` rows (dgemm profile).
pub(super) fn gemm<const N: usize, const K: usize, const M: usize>(
    a: &[[f64; K]; N],
    b: &[[f64; M]; K],
) -> [[f64; M]; N] {
    let mut c = [[0.0; M]; N];
    for i in 0..N {
        for j in 0..M {
            c[i][j] = 0.0 + gemm_dot(K, |q| a[i][q], |q| b[q][j]);
        }
    }
    c
}

/// Fused accumulation used by the dgemm micro kernel.
pub(super) fn gemm_dot(k: usize, a: impl Fn(usize) -> f64, b: impl Fn(usize) -> f64) -> f64 {
    let mut t = 0.0f64;
    for q in 0..k {
        t = a(q).mul_add(b(q), t);
    }
    t
}

/// 1-D dot (ddot scalar tail).
pub(super) fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut t = 0.0;
    for (x, y) in a.iter().zip(b) {
        t += x * y;
    }
    t
}

pub(super) fn norm(a: &[f64]) -> f64 {
    dot(a, a).sqrt()
}

pub(super) fn transpose<const N: usize>(a: &[[f64; N]; N]) -> [[f64; N]; N] {
    let mut t = [[0.0; N]; N];
    for i in 0..N {
        for j in 0..N {
            t[i][j] = a[j][i];
        }
    }
    t
}

/// getf2 LU in LAPACK column-major storage; returns (columns, pivots).
fn getf2<const N: usize>(m: &[[f64; N]; N]) -> ([[f64; N]; N], [usize; N]) {
    // a[col][row]
    let mut a = [[0.0; N]; N];
    for r in 0..N {
        for c in 0..N {
            a[c][r] = m[r][c];
        }
    }
    let mut ipiv = [0usize; N];
    for j in 0..N {
        for i in 0..j {
            let jp = ipiv[i];
            if jp != i {
                a[j].swap(i, jp);
            }
        }
        for i in 1..j {
            let mut d = 0.0;
            for k in 0..i {
                d += a[k][i] * a[j][k];
            }
            a[j][i] -= d;
        }
        if j > 0 {
            for r in j..N {
                let mut t = 0.0;
                for k in 0..j {
                    t += a[k][r] * a[j][k];
                }
                a[j][r] += -1.0 * t;
            }
        }
        let mut jp = j;
        for r in j + 1..N {
            if a[j][r].abs() > a[j][jp].abs() {
                jp = r;
            }
        }
        ipiv[j] = jp;
        let pivot = a[j][jp];
        if pivot != 0.0 {
            if jp != j {
                for c in 0..=j {
                    a[c].swap(j, jp);
                }
            }
            let r = 1.0 / pivot;
            for k in j + 1..N {
                a[j][k] *= r;
            }
        }
    }
    (a, ipiv)
}

/// Row blocks of the generic trsm kernels for GEMM_UNROLL_M = 4.
fn blocks(n: usize, forward: bool) -> Option<&'static [(usize, usize)]> {
    match (n, forward) {
        (4, _) => Some(&[(0, 4)]),
        (3, true) => Some(&[(0, 2), (2, 3)]),
        (3, false) => Some(&[(2, 3), (0, 2)]),
        _ => None,
    }
}

/// `np.linalg.inv` for 3x3/4x4 (None when singular or unsupported size).
pub(super) fn inv<const N: usize>(m: &[[f64; N]; N]) -> Option<[[f64; N]; N]> {
    let (a, ipiv) = getf2(m);
    if (0..N).any(|i| a[i][i] == 0.0 || !a[i][i].is_finite()) {
        return None;
    }
    let l = |r: usize, c: usize| a[c][r];
    // B = identity in column-major, laswp.
    let mut b = [[0.0; N]; N];
    for (c, col) in b.iter_mut().enumerate() {
        col[c] = 1.0;
    }
    for (i, &jp) in ipiv.iter().enumerate() {
        if jp != i {
            for col in b.iter_mut() {
                col.swap(i, jp);
            }
        }
    }
    let fwd = blocks(N, true)?;
    let bwd = blocks(N, false)?;
    for c in b.iter_mut() {
        for &(s, e) in fwd {
            if s > 0 {
                for r in s..e {
                    let t = gemm_dot(s, |k| l(r, k), |k| c[k]);
                    c[r] += -1.0 * t;
                }
            }
            for i in s..e {
                let bb = c[i] * 1.0;
                c[i] = bb;
                for k in i + 1..e {
                    c[k] -= bb * l(k, i);
                }
            }
        }
        for &(s, e) in bwd {
            if e < N {
                for r in s..e {
                    let t = gemm_dot(N - e, |k| l(r, e + k), |k| c[e + k]);
                    c[r] += -1.0 * t;
                }
            }
            for i in (s..e).rev() {
                let bb = c[i] * (1.0 / l(i, i));
                c[i] = bb;
                for k in s..i {
                    c[k] -= bb * l(k, i);
                }
            }
        }
    }
    let mut out = [[0.0; N]; N];
    for r in 0..N {
        for col in 0..N {
            out[r][col] = b[col][r];
        }
    }
    Some(out)
}

/// Sign of `np.linalg.det` (LU diagonal product and pivot parity).
pub(super) fn det_positive<const N: usize>(m: &[[f64; N]; N]) -> bool {
    let (a, ipiv) = getf2(m);
    let mut negative = false;
    for i in 0..N {
        if ipiv[i] != i {
            negative = !negative;
        }
        let d = a[i][i];
        if d == 0.0 {
            return false;
        }
        if d < 0.0 {
            negative = !negative;
        }
    }
    !negative
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_and_known_noise() {
        let i = inv(&[[2.0, 0.0, 0.0], [0.0, 4.0, 0.0], [0.0, 0.0, 0.5]]).unwrap();
        assert_eq!(i, [[0.5, 0.0, 0.0], [0.0, 0.25, 0.0], [0.0, 0.0, 2.0]]);
        assert!(inv(&[[0.0; 3]; 3]).is_none());
        assert!(det_positive(&[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]));
        assert!(!det_positive(&[[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]));
    }
}
