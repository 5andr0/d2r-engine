//! CPU diagnostics. Exact equality is the only selected Ice acceptance gate.
use crate::{Result, need};
use std::path::Path;
#[derive(Default)]
struct Stats {
    count: usize,
    positive: Vec<f64>,
}
impl Stats {
    fn add(&mut self, value: f64) {
        self.count += 1;
        if value != 0. {
            self.positive.push(value);
        }
    }
    fn json(mut self) -> serde_json::Value {
        if self.count == 0 {
            return serde_json::Value::Null;
        }
        self.positive.sort_by(f64::total_cmp);
        let zeros = self.count - self.positive.len();
        let at = |i: usize| {
            if i < zeros {
                0.
            } else {
                self.positive[i - zeros]
            }
        };
        let q = |p: f64| {
            let f = p * (self.count - 1) as f64;
            let i = f.floor() as usize;
            let j = (i + 1).min(self.count - 1);
            at(i) + (at(j) - at(i)) * (f - i as f64)
        };
        serde_json::json!({"count":self.count,"min":at(0),"max":at(self.count-1),"percentiles":{"50":q(0.5),"90":q(0.9),"99":q(0.99),"99.9":q(0.999)}})
    }
}
fn ordered(h: u16) -> i32 {
    if h & 0x8000 != 0 {
        0x8000 - (h & 0x7fff) as i32
    } else {
        0x8000 + h as i32
    }
}
fn word(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i * 2], b[i * 2 + 1]])
}
fn image(path: &Path, bytes: &[u8], width: u32, height: u32) -> Result<()> {
    let f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let mut encoder = png::Encoder::new(f, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(bytes)?;
    Ok(())
}
pub fn metrics(
    a: &[u8],
    b: &[u8],
    target: usize,
    width: u32,
    height: u32,
    output: &Path,
    name: &str,
) -> Result<serde_json::Value> {
    let pixels = width as usize * height as usize;
    need(
        target < 2 && a.len() == pixels * 8 && b.len() == a.len(),
        "FP16 comparator dimensions",
    )?;
    let clear = if target == 0 { 0 } else { 0x3c00 };
    let mask = |bytes: &[u8]| -> Vec<bool> {
        bytes
            .chunks_exact(8)
            .map(|p| {
                p.chunks_exact(2)
                    .any(|h| u16::from_le_bytes(h.try_into().unwrap()) != clear)
            })
            .collect()
    };
    let ma = mask(a);
    let mb = mask(b);
    let union: Vec<_> = ma.iter().zip(&mb).map(|(a, b)| *a || *b).collect();
    let mut boundary = vec![false; pixels];
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let p = y as usize * width as usize + x as usize;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let xx = x + dx;
                    let yy = y + dy;
                    let neighbor = xx >= 0
                        && yy >= 0
                        && xx < width as i32
                        && yy < height as i32
                        && union[yy as usize * width as usize + xx as usize];
                    boundary[p] |= neighbor != union[p];
                }
            }
        }
    }
    let mut coverage_image = Vec::with_capacity(pixels * 4);
    let mut diff_image = Vec::with_capacity(pixels * 4);
    let mut changed_pixels = 0;
    let mut different_half_words = 0;
    for p in 0..pixels {
        coverage_image.extend_from_slice(match (ma[p], mb[p]) {
            (true, true) => &[255, 255, 255, 255],
            (true, false) => &[0, 255, 0, 255],
            (false, true) => &[255, 0, 255, 255],
            (false, false) => &[0, 0, 0, 255],
        });
        let diff = a[p * 8..p * 8 + 8] != b[p * 8..p * 8 + 8];
        changed_pixels += diff as usize;
        diff_image.extend_from_slice(if diff {
            &[255, 0, 0, 255]
        } else {
            &[0, 0, 0, 255]
        });
        different_half_words += (0..4)
            .filter(|c| word(a, p * 4 + c) != word(b, p * 4 + c))
            .count();
    }
    image(
        &output.join(format!("{name}-coverage.png")),
        &coverage_image,
        width,
        height,
    )?;
    image(
        &output.join(format!("{name}-changed-pixels.png")),
        &diff_image,
        width,
        height,
    )?;
    let mut regions = serde_json::Map::new();
    for region in 0..4 {
        let mut absolute = Stats::default();
        let mut relative = Stats::default();
        let mut ulp = Stats::default();
        for p in 0..pixels {
            let selected = match region {
                0 => true,
                1 => union[p],
                2 => boundary[p],
                _ => ma[p] && mb[p] && !boundary[p],
            };
            if !selected {
                continue;
            }
            for c in 0..4 {
                let ha = word(a, p * 4 + c);
                let hb = word(b, p * 4 + c);
                let fa = half::f16::from_bits(ha).to_f64();
                let fb = half::f16::from_bits(hb).to_f64();
                need(
                    fa.is_finite() && fb.is_finite(),
                    "Nonfinite FP16 comparator input",
                )?;
                let d = (fa - fb).abs();
                absolute.add(d);
                relative.add(d / fa.abs().max(fb.abs()).max(1e-20));
                ulp.add((ordered(ha) - ordered(hb)).unsigned_abs() as f64);
            }
        }
        regions.insert(["all","coverage_union","one_pixel_boundary","coverage_interior"][region].into(),serde_json::json!({"absolute":absolute.json(),"relative":relative.json(),"signed_order_half_ulp":ulp.json()}));
    }
    Ok(
        serde_json::json!({"different_half_words":different_half_words,"changed_pixels":changed_pixels,"regions":regions,"coverage_image_legend":"white=both; green=original DXBC only; magenta=WGSL only; black=neither","changed_pixels_image_legend":"red=any unequal half word; black=all bytes equal","acceptance":"Byte exact, original retained C++ hashes and nonempty finite coverage; no numeric tolerance"}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn half_order_is_monotonic_and_signed_zero_equal() {
        assert_eq!(ordered(0), ordered(0x8000));
        assert_eq!(ordered(0x3c01) - ordered(0x3c00), 1);
        assert!(ordered(0xbc00) < ordered(0x8000));
    }
    #[test]
    fn sparse_percentiles_include_the_zero_population() {
        let mut s = Stats::default();
        for _ in 0..99 {
            s.add(0.);
        }
        s.add(2.);
        let j = s.json();
        assert_eq!(j["count"], 100);
        assert_eq!(j["percentiles"]["50"], 0.);
        assert_eq!(j["max"], 2.);
        assert!((j["percentiles"]["99"].as_f64().unwrap() - 0.02).abs() < 1e-12);
    }
    #[test]
    fn malformed_extent_fails_before_writing_images() {
        assert!(metrics(&[0; 8], &[0; 8], 0, 1920, 1080, Path::new("missing"), "bad").is_err());
    }
}
