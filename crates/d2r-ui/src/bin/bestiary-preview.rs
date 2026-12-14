//! bestiary CPU preview: the Bestiary page drawn from the installed game files with the CPU reference rasterizer
//! (`draw::raster`) into a PNG. Development tool; the viewer draws with wgpu.
//!
//! bestiary-preview --size 1920x1080 --out F.png [--select NAME] [--search TEXT] [--filter N] [--difficulty 0..2]
//! [--terror LEVEL] [--anim N] [--weapon N] [--cursor X,Y] [--click X,Y] [--wheel N] [--frames N] [--list]
//! --list: print every entry with its support level and reasons (no PNG).
use d2r_ui::assets::{Files, GameReader};
use d2r_ui::overlay::{Overlay, Screen};
use d2r_ui::ui::Input;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let pt = |s: String| s.split_once(',').map(|(x, y)| [x.parse().unwrap_or(-1.), y.parse().unwrap_or(-1.)]);
    let (w, h) = arg("--size").and_then(|s| s.split_once('x').map(|(a, b)| (a.parse().unwrap_or(1920), b.parse().unwrap_or(1080)))).unwrap_or((1920u32, 1080u32));
    let out = arg("--out").unwrap_or_else(|| "bestiary-preview.png".into());
    let _ = d2r_assets::gamefiles::init_from_env();
    let files: Box<dyn Files> = Box::new(GameReader::new().unwrap_or_else(|e| panic!("game files: {e}")));
    let mut ov = Overlay::new(files, None).unwrap_or_else(|e| panic!("overlay: {e}"));
    ov.open(Screen::Pause);
    ov.open(Screen::Bestiary);
    let t = std::time::Instant::now();
    ov.bestiary.wait_loaded().unwrap_or_else(|e| panic!("catalogue: {e}"));
    let c = ov.bestiary.catalogue().expect("loaded");
    println!("bestiary-preview: catalogue {} entries, load {:.0} ms (wall {:.0} ms), missing {:?}", c.entries.len(), c.load_ms, t.elapsed().as_secs_f64() * 1000., c.tables.missing);
    if a.iter().any(|x| x == "--list") {
        let probe = d2r_assets::gamefiles::active().map(|g| d2r_bestiary::support::StorageProbe(move |p: &str| g.contains(p)));
        for (i, e) in c.entries.iter().enumerate() {
            let s = match &probe {
                Some(p) => c.tables.support_of(e, p),
                None => c.tables.support_of(e, &d2r_bestiary::support::NoEngine),
            };
            println!("{}\t{}\t{:?}\t{}", e.label(), e.id, c.support[i], s.reasons().join(" | "));
        }
        return;
    }
    if let Some(s) = arg("--search") {
        ov.bestiary.search = s;
    }
    if let Some(n) = arg("--filter").and_then(|s| s.parse().ok()) {
        ov.bestiary.filter = n;
    }
    if let Some(n) = arg("--select") {
        if !ov.bestiary.select_by_name(&n) {
            println!("bestiary-preview: no entry named {n}");
        }
    }
    if let Some(d) = arg("--difficulty").and_then(|s| s.parse().ok()) {
        ov.bestiary.difficulty = d;
    }
    if let Some(l) = arg("--terror").and_then(|s| s.parse().ok()) {
        ov.bestiary.terror = true;
        ov.bestiary.terror_level = l;
    }
    if let Some(n) = arg("--players").and_then(|s| s.parse::<usize>().ok()) {
        ov.bestiary.players = n.clamp(1, 8) - 1;
    }
    if let Some(n) = arg("--herald").and_then(|s| s.parse().ok()) {
        ov.bestiary.herald = n;
    }
    let cursor = arg("--cursor").and_then(pt).unwrap_or([-1., -1.]);
    let click = arg("--click").and_then(pt);
    let wheel: i32 = arg("--wheel").and_then(|s| s.parse().ok()).unwrap_or(0);
    let frames: u32 = arg("--frames").and_then(|s| s.parse().ok()).unwrap_or(3);
    // first frame selects (the page computes the selection's lists), then the drop-down indices apply
    let mut fo = ov.frame(&Input { cursor, dt: 1. / 60., ..Default::default() }, w, h);
    if let Some(n) = arg("--anim").and_then(|s| s.parse().ok()) {
        ov.bestiary.anim = n;
    }
    if let Some(n) = arg("--weapon").and_then(|s| s.parse().ok()) {
        ov.bestiary.weapon = n;
    }
    for f in 0..frames {
        let mut input = Input { cursor, dt: 1. / 60., wheel: if f == 0 { wheel } else { 0 }, ..Default::default() };
        if let (Some(p), 0) = (click, f) {
            input.cursor = p;
            input.down = true;
            input.pressed = true;
        } else if let (Some(p), 1) = (click, f) {
            input.cursor = p;
            input.released = true;
        }
        fo = ov.frame(&input, w, h);
        if !fo.sounds.is_empty() {
            println!("bestiary-preview: frame {f} sounds {:?}", fo.sounds);
        }
    }
    if let Some(v) = ov.bestiary.view() {
        println!("bestiary-preview: view {:?}", v);
    }
    if let Some((w, l)) = &ov.bestiary.widest_label {
        println!("bestiary-preview: widest list label {w:.0} layout px: {l}");
    }
    let mut px = vec![0u8; (w * h * 4) as usize];
    for p in px.chunks_mut(4) {
        p.copy_from_slice(&[64, 64, 64, 255]);
    }
    d2r_ui::draw::raster(&fo.list, ov.glyphs(), &mut px, w, h);
    for p in px.chunks_mut(4) {
        p[3] = 255;
    }
    let f = std::fs::File::create(&out).unwrap_or_else(|e| panic!("{out}: {e}"));
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().and_then(|mut wr| wr.write_image_data(&px)).expect("png");
    println!("bestiary-preview: {out} {w}x{h} quads {}", fo.list.quads.len());
    for m in ov.assets.missing.borrow().iter() {
        println!("bestiary-preview MISSING {m}");
    }
}
