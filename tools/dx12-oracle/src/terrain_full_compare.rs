//! Raw pre-tonemap comparison. No chosen error tolerance and no empty pass.
use crate::{Result, need, terrain::hash};
use std::path::Path;
const W: usize = 1920;
const H: usize = 1080;
const PIXELS: usize = W * H;
const NAMES: [&str; 4] = [
    "hdr.rgba16f",
    "normal.rgba16f",
    "unwritten.rg32f",
    "depth.d32f",
];
#[derive(Default)]
struct Stats {
    n: u64,
    nonfinite: u64,
    different: u64,
    max_abs: f64,
    sum_abs: f64,
    sum_sq: f64,
    max_rel: f64,
    max_ulp: u64,
}
impl Stats {
    fn add(&mut self, a: u32, b: u32, half: bool) {
        self.n += 1;
        self.different += (a != b) as u64;
        let (x, y) = if half {
            (
                half::f16::from_bits(a as u16).to_f64(),
                half::f16::from_bits(b as u16).to_f64(),
            )
        } else {
            (f32::from_bits(a) as f64, f32::from_bits(b) as f64)
        };
        if !x.is_finite() || !y.is_finite() {
            self.nonfinite += 1;
            return;
        }
        let d = (x - y).abs();
        self.max_abs = self.max_abs.max(d);
        self.sum_abs += d;
        self.sum_sq += d * d;
        self.max_rel = self.max_rel.max(if x == y {
            0.
        } else {
            d / x.abs().max(y.abs()).max(f64::MIN_POSITIVE)
        });
        let sign = if half { 0x8000 } else { 0x80000000 };
        let ordered = |v: u32| {
            if v & sign != 0 {
                sign as i64 - (v & !sign) as i64
            } else {
                sign as i64 + v as i64
            }
        };
        self.max_ulp = self.max_ulp.max((ordered(a) - ordered(b)).unsigned_abs());
    }
    fn json(&self) -> serde_json::Value {
        serde_json::json!({"components":self.n,"different_raw_words":self.different,"nonfinite_pairs":self.nonfinite,"max_absolute":self.max_abs,"mean_absolute":if self.n>0{self.sum_abs/self.n as f64}else{0.},"root_mean_square":if self.n>0{(self.sum_sq/self.n as f64).sqrt()}else{0.},"max_relative_symmetric":self.max_rel,"max_signed_order_ULP":self.max_ulp})
    }
}
fn png(path: &Path, bytes: &[u8]) -> Result<()> {
    let file = std::fs::File::create(path)?;
    let mut e = png::Encoder::new(std::io::BufWriter::new(file), W as u32, H as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()?.write_image_data(bytes)?;
    Ok(())
}
fn word(bytes: &[u8], at: usize, n: usize) -> u32 {
    if n == 2 {
        u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as u32
    } else {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }
}
fn covered(depth: &[u8]) -> Vec<bool> {
    depth
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()) != 1f32.to_bits())
        .collect()
}
fn boundary(mask: &[bool], p: usize) -> bool {
    let x = p % W;
    let y = p / W;
    if x == 0 || y == 0 || x + 1 == W || y + 1 == H {
        return mask[p];
    }
    let m = mask[p];
    [p - 1, p + 1, p - W, p + W]
        .into_iter()
        .any(|i| mask[i] != m)
}
pub fn compare(output: &Path) -> Result<serde_json::Value> {
    let native = output.join("original-dxbc");
    let wgsl = output.join("canonical-wgsl");
    let da = std::fs::read(native.join(NAMES[3]))?;
    let db = std::fs::read(wgsl.join(NAMES[3]))?;
    need(
        da.len() == PIXELS * 4 && db.len() == PIXELS * 4,
        "Exact depth attachment extents",
    )?;
    let ca = covered(&da);
    let cb = covered(&db);
    let union: Vec<_> = ca.iter().zip(&cb).map(|(a, b)| *a || *b).collect();
    let edge: Vec<_> = (0..PIXELS)
        .map(|p| boundary(&ca, p) || boundary(&cb, p))
        .collect();
    let coverage = [
        ca.iter().filter(|v| **v).count(),
        cb.iter().filter(|v| **v).count(),
        ca.iter().zip(&cb).filter(|(a, b)| **a && **b).count(),
        ca.iter().zip(&cb).filter(|(a, b)| a != b).count(),
    ];
    let mut coverage_image = Vec::with_capacity(PIXELS * 3);
    for p in 0..PIXELS {
        coverage_image.extend_from_slice(&match (ca[p], cb[p]) {
            (false, false) => [0, 0, 0],
            (true, true) => [160, 160, 160],
            (true, false) => [255, 0, 0],
            (false, true) => [0, 255, 255],
        });
    }
    png(&output.join("depth-coverage.png"), &coverage_image)?;
    let mut targets = vec![];
    let mut gate = coverage[0] > 0 && coverage[1] > 0;
    let mut written_meaningful = [false; 2];
    for i in 0..4 {
        let a = if i == 3 {
            da.clone()
        } else {
            std::fs::read(native.join(NAMES[i]))?
        };
        let b = if i == 3 {
            db.clone()
        } else {
            std::fs::read(wgsl.join(NAMES[i]))?
        };
        let bpp = if i == 3 { 4 } else { 8 };
        need(
            a.len() == PIXELS * bpp && b.len() == a.len(),
            "Exact raw full attachment extents",
        )?;
        let n = if i < 2 { 2 } else { 4 };
        let components = bpp / n;
        let mut all = Stats::default();
        let mut interior = Stats::default();
        let mut boundary_stats = Stats::default();
        let mut diff_image = Vec::with_capacity(PIXELS * 3);
        let mut changed_pixels = 0;
        let mut changed_covered = [0usize; 2];
        for p in 0..PIXELS {
            let mut changed = false;
            let mut finite = true;
            for c in 0..components {
                let at = p * bpp + c * n;
                let x = word(&a, at, n);
                let y = word(&b, at, n);
                all.add(x, y, n == 2);
                changed |= x != y;
                finite &= if n == 2 {
                    (x & 0x7c00) != 0x7c00 && (y & 0x7c00) != 0x7c00
                } else {
                    f32::from_bits(x).is_finite() && f32::from_bits(y).is_finite()
                };
                if union[p] {
                    if edge[p] {
                        boundary_stats.add(x, y, n == 2);
                    } else {
                        interior.add(x, y, n == 2);
                    }
                }
                if i < 2 {
                    let clear = if i == 0 {
                        half::f16::from_f32(f32::from_bits(crate::terrain_full::CLEAR_BITS[c]))
                            .to_bits() as u32
                    } else {
                        0
                    };
                    changed_covered[0] += (ca[p] && x != clear) as usize;
                    changed_covered[1] += (cb[p] && y != clear) as usize;
                }
            }
            changed_pixels += changed as usize;
            diff_image.extend_from_slice(&if !finite {
                [255, 0, 255]
            } else if changed {
                [255, 255, 0]
            } else if union[p] {
                [35, 35, 35]
            } else {
                [0, 0, 0]
            });
        }
        png(
            &output.join(format!("{}-raw-difference.png", NAMES[i])),
            &diff_image,
        )?;
        if i < 2 {
            written_meaningful[i] = changed_covered[0] > 0 && changed_covered[1] > 0;
        }
        let exact = a == b;
        let finite = all.nonfinite == 0;
        if i != 2 {
            gate &= exact && finite;
        }
        targets.push(serde_json::json!({"name":NAMES[i],"bytes":a.len(),"native_sha256":hash(&a),"wgsl_sha256":hash(&b),"byte_exact":exact,"different_pixels":changed_pixels,"all":all.json(),"covered_interior":interior.json(),"coverage_boundary":boundary_stats.json(),"nonclear_covered_components_both":changed_covered,"part_of_shader_gate":i!=2,"qualification":if i==2{"Original PS has no o2; diagnostic clear/readback only, no velocity proof"}else if i==3{"Actual D32 writes enabled; coverage is depth word different from1"}else{"Raw pre-tonemap source attachment"}}));
    }
    gate &= written_meaningful.into_iter().all(|x| x);
    // These display images are explicitly authored diagnostics; raw comparisons
    // never use this Reinhard/sRGB display conversion or modify source shader values.
    for (path, label) in [(&native, "native"), (&wgsl, "wgsl")] {
        let b = std::fs::read(path.join(NAMES[0]))?;
        let mut image = vec![];
        for pixel in b.chunks_exact(8) {
            for c in 0..3 {
                let x = half::f16::from_bits(u16::from_le_bytes(
                    pixel[c * 2..c * 2 + 2].try_into().unwrap(),
                ))
                .to_f64();
                let y = if x.is_finite() {
                    x.max(0.) / (1. + x.max(0.))
                } else {
                    0.
                };
                let s = if y <= 0.0031308 {
                    12.92 * y
                } else {
                    1.055 * y.powf(1. / 2.4) - 0.055
                };
                image.push((s.clamp(0., 1.) * 255.).round() as u8);
            }
        }
        png(
            &output.join(format!("{label}-HDR-diagnostic-Reinhard-sRGB.png")),
            &image,
        )?;
    }
    Ok(
        serde_json::json!({"byte_exact_meaningful_finite_gate":gate,"coverage_native":coverage[0],"coverage_WGSL":coverage[1],"coverage_intersection":coverage[2],"coverage_difference":coverage[3],"written_targets_meaningful":written_meaningful,"targets":targets,"acceptance_tolerance":0,"HDR_preview_only":"Authored Reinhard/sRGB visualization, not original resolve; never used for raw comparison"}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_and_nonfinite_are_separate() {
        let mut s = Stats::default();
        s.add(0x3c00, 0x3c01, true);
        assert_eq!(s.max_ulp, 1);
        assert_eq!(s.different, 1);
        s.add(0x7e00, 0x7e00, true);
        assert_eq!(s.nonfinite, 1);
    }
    #[test]
    fn signed_zero_is_raw_difference() {
        let mut s = Stats::default();
        s.add(0, 0x80000000, false);
        assert_eq!(s.different, 1);
        assert_eq!(s.max_abs, 0.);
        assert_eq!(s.max_ulp, 0);
    }
}
