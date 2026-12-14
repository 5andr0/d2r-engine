//! face CPU probe: decode one mip of original `.texture` files to RGBA8 PNG (for looking
//! at the source data only; nothing is written back). Reads only the given original files.
//!
//! `cargo run --offline -p d2r-render --example texture_png -- <mip> <out_dir> <file.texture>...`
fn main() {
    let mut args = std::env::args().skip(1);
    let mip: usize = args.next().expect("mip").parse().expect("mip number");
    let out = std::path::PathBuf::from(args.next().expect("out dir"));
    std::fs::create_dir_all(&out).expect("out dir");
    for path in args {
        let bytes = std::fs::read(&path).expect("read texture");
        let t = d2r_assets::texture::read_texture(&bytes).expect("texture");
        let m = &t.mips[mip.min(t.mips.len() - 1)];
        let rgba = t.rgba8(mip.min(t.mips.len() - 1)).expect("rgba8");
        let name = std::path::Path::new(&path).file_stem().unwrap().to_string_lossy().to_string();
        let file = out.join(format!("{name}-mip{mip}.png"));
        let mut e = png::Encoder::new(std::fs::File::create(&file).expect("png"), m.width, m.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().expect("header").write_image_data(&rgba).expect("data");
        println!("{path}: format {:?} source {} {}x{} mips {} -> {}", t.format, t.source_format, m.width, m.height, t.mips.len(), file.display());
    }
}
