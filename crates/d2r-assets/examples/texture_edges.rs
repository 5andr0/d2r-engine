//! paladin CPU probe: format, size and border statistics of `.texture` files (max channel values
//! on the outer 2-texel frame vs. the whole image), and a binary PAM (RGBA) of mip 0. Read-only.
fn main() {
    let mut args = std::env::args().skip(1);
    let out_dir = std::path::PathBuf::from(args.next().expect("out dir"));
    for path in args {
        let bytes = std::fs::read(&path).unwrap();
        let t = d2r_assets::texture::read_texture(&bytes).unwrap();
        let (w, h) = (t.width as usize, t.height as usize);
        print!("tex {path} tag {} {:?} {w}x{h} mips {}", t.source_format, t.format, t.mips.len());
        let rgba = match t.rgba8(0) {
            Ok(v) => v,
            Err(_) => {
                // BC4 (single channel): decode red into all four lanes for inspection only.
                let m = &t.mips[0];
                let mut v = vec![0u8; w * h * 4];
                for by in 0..h.div_ceil(4) {
                    for bx in 0..w.div_ceil(4) {
                        let b = &m.bytes[(by * w.div_ceil(4) + bx) * 8..][..8];
                        let (r0, r1) = (b[0] as u32, b[1] as u32);
                        let pal: [u32; 8] = if r0 > r1 {
                            [r0, r1, (6 * r0 + r1) / 7, (5 * r0 + 2 * r1) / 7, (4 * r0 + 3 * r1) / 7, (3 * r0 + 4 * r1) / 7, (2 * r0 + 5 * r1) / 7, (r0 + 6 * r1) / 7]
                        } else {
                            [r0, r1, (4 * r0 + r1) / 5, (3 * r0 + 2 * r1) / 5, (2 * r0 + 3 * r1) / 5, (r0 + 4 * r1) / 5, 0, 255]
                        };
                        let bits = u64::from_le_bytes([b[2], b[3], b[4], b[5], b[6], b[7], 0, 0]);
                        for i in 0..16 {
                            let (x, y) = (bx * 4 + i % 4, by * 4 + i / 4);
                            if x < w && y < h {
                                let r = pal[((bits >> (3 * i)) & 7) as usize] as u8;
                                v[(y * w + x) * 4..][..4].copy_from_slice(&[r, r, r, r]);
                            }
                        }
                    }
                }
                v
            }
        };
        let mut edge = [0u8; 4];
        let mut all = [0u8; 4];
        for y in 0..h {
            for x in 0..w {
                let px = &rgba[(y * w + x) * 4..][..4];
                let border = x < 2 || y < 2 || x + 2 >= w || y + 2 >= h;
                for c in 0..4 {
                    all[c] = all[c].max(px[c]);
                    if border {
                        edge[c] = edge[c].max(px[c]);
                    }
                }
            }
        }
        println!(" | border max rgba {edge:?} | image max {all:?}");
        let name = std::path::Path::new(&path).file_stem().unwrap().to_string_lossy().to_string();
        let mut pam = format!("P7\nWIDTH {w}\nHEIGHT {h}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n").into_bytes();
        pam.extend_from_slice(&rgba);
        std::fs::write(out_dir.join(format!("{name}.pam")), pam).unwrap();
    }
}
