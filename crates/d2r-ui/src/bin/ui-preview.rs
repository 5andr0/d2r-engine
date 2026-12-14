//! ui CPU preview: draws a panel of the overlay from the installed game files with the CPU
//! reference rasterizer (`draw::raster`) into a PNG. Development tool; the viewer draws with wgpu.
//!
//! ui-preview --screen pause|options --tab 0..3 --size 1920x1080 --cursor X,Y --frames N --out F.png
//! [--bg in.png] (an RGBA/RGB PNG of the same size under the panel; default dark grey)
//! [--layout NAME=PATH] (a layout file read by the same parser in place of NAME, e.g. a 6-tab options window)
use d2r_ui::assets::{Files, GameReader};
use d2r_ui::overlay::{Overlay, Screen};
use d2r_ui::ui::Input;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let (w, h) = arg("--size").and_then(|s| s.split_once('x').map(|(a, b)| (a.parse().unwrap_or(1920), b.parse().unwrap_or(1080)))).unwrap_or((1920u32, 1080u32));
    let out = arg("--out").unwrap_or_else(|| "ui-preview.png".into());
    let files: Box<dyn Files> = Box::new(GameReader::new().unwrap_or_else(|e| panic!("game files: {e}")));
    let mut ov = Overlay::new(files, None).unwrap_or_else(|e| panic!("overlay: {e}"));
    // --set ID=JSON (repeatable): an option value in the in-memory store, e.g. --set gameplay.show_clock=true
    for (i, x) in a.iter().enumerate() {
        if x == "--set" {
            let (id, v) = a.get(i + 1).and_then(|s| s.split_once('=')).unwrap_or_else(|| panic!("--set ID=JSON"));
            let v = serde_json::from_str(v).unwrap_or_else(|_| serde_json::Value::from(v));
            ov.options.store.write().unwrap_or_else(|e| e.into_inner()).set(id, v);
        }
    }
    // --layout NAME=PATH (repeatable): a layout file in the game's syntax read by the same parser in place of NAME
    for (i, x) in a.iter().enumerate() {
        if x == "--layout" {
            let (name, path) = a.get(i + 1).and_then(|s| s.split_once('=')).unwrap_or_else(|| panic!("--layout NAME=PATH"));
            let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
            let v = d2r_ui::jsonc::parse(&text).unwrap_or_else(|e| panic!("{path}: {e}"));
            ov.assets.insert_layout(name, v);
            println!("ui-preview: layout {name} <- {path}");
        }
    }
    // --dump-file data/...: one installed file as it is (reading layouts; local only, never committed)
    if let Some(rel) = arg("--dump-file") {
        let b = GameReader::new().and_then(|r| r.read(&rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        std::fs::write(&out, &b).unwrap_or_else(|e| panic!("{out}: {e}"));
        println!("ui-preview: {rel} {} bytes -> {out}", b.len());
        return;
    }
    // --dump-sprite NAME: frame 0 of a layout sprite as a PNG (measuring slice lines)
    if let Some(name) = arg("--dump-sprite") {
        let s = ov.assets.sheet(&name).unwrap_or_else(|| panic!("no sprite {name}"));
        let mut px = Vec::with_capacity((s.frame_w * s.h * 4) as usize);
        for y in 0..s.h as usize {
            let o = (y * s.strip_w as usize) * 4;
            px.extend_from_slice(&s.rgba[o..o + s.frame_w as usize * 4]);
        }
        write_png(&out, s.frame_w, s.h, &px);
        println!("ui-preview: sprite {name} {}x{} frames {} -> {out}", s.frame_w, s.h, s.frames);
        return;
    }
    // --inventory: panel background sprites and the layouts' nine-tile / growable widgets (item 3)
    if a.iter().any(|x| x == "--layout-stats") {
        layout_stats();
        return;
    }
    if a.iter().any(|x| x == "--inventory") {
        inventory();
        return;
    }
    match arg("--screen").as_deref().unwrap_or("pause") {
        "growables" | "playtest-hud" | "playtest-inventory" => {}
        "options" => {
            ov.open(Screen::Pause);
            ov.open(Screen::Options);
            // About page: the shipped viewer links the NGX loader (--no-ngx: the build without it)
            ov.options.build = d2r_ui::credits::Build {
                ngx: !std::env::args().any(|x| x == "--no-ngx"),
                ffmpeg: std::env::args().any(|x| x == "--ffmpeg") || d2r_ui::credits::ffmpeg_beside_exe(),
                steam: std::env::args().any(|x| x == "--steam") || d2r_ui::credits::phonon_beside_exe(),
            };
            if let Some(t) = arg("--tab").and_then(|t| t.parse().ok()) {
                ov.options.tab = t;
            }
            // --preview: the see-through Preview toggle on
            ov.options.preview = std::env::args().any(|x| x == "--preview");
            // --vram USED_MIB,TOTAL_MIB[,BUDGET_MIB]: the Video page VRAM Usage bar's figures (the viewer sets them from
            // the scene); without a budget the threshold is the total
            ov.options.vram = arg("--vram").and_then(|s| {
                let v: Vec<u64> = s.split(',').map(|x| x.parse::<u64>().ok().map(|m| m << 20)).collect::<Option<_>>()?;
                match v[..] {
                    [used, total] => Some(d2r_ui::options::VramBar { used, total, budget: total }),
                    [used, total, budget] => Some(d2r_ui::options::VramBar { used, total, budget }),
                    _ => None,
                }
            });
        }
        "closed" => {}
        _ => ov.open(Screen::Pause),
    }
    let cursor = arg("--cursor").and_then(|s| s.split_once(',').map(|(a, b)| [a.parse().unwrap_or(-1.), b.parse().unwrap_or(-1.)])).unwrap_or([-1., -1.]);
    let frames: u32 = arg("--frames").and_then(|s| s.parse().ok()).unwrap_or(2);
    // --wheel N: wheel notches in the first frame at --cursor (scrolls a list; negative = down)
    let wheel: i32 = arg("--wheel").and_then(|s| s.parse().ok()).unwrap_or(0);
    // --drag X0,Y0:X1,Y1: left press at the first point in frame 0, held while the cursor moves to the second point over
    // the frames (still held in the last one: a slider held and moving)
    let pt = |s: &str| s.split_once(',').map(|(a, b)| [a.parse().unwrap_or(-1.), b.parse().unwrap_or(-1.)]);
    let drag = arg("--drag").and_then(|s| s.split_once(':').and_then(|(a, b)| Some((pt(a)?, pt(b)?))));
    let mut out_list = None;
    for f in 0..frames {
        let mut input = Input { cursor, dt: 1. / 60., wheel: if f == 0 { wheel } else { 0 }, ..Default::default() };
        if let Some((p0, p1)) = drag {
            let t = f as f32 / (frames.max(2) - 1) as f32;
            input.cursor = [p0[0] + (p1[0] - p0[0]) * t, p0[1] + (p1[1] - p0[1]) * t];
            input.down = true;
            input.pressed = f == 0;
        }
        out_list = Some(ov.frame(&input, w, h));
    }
    let mut fo = out_list.expect("frames >= 1");
    // --screen growables: every growing widget art of the HD layouts at three sizes (root item 3)
    if arg("--screen").as_deref() == Some("growables") {
        fo = ov.custom(&Input { cursor: [-1., -1.], ..Default::default() }, w, h, growables);
    }
    let inventory_preview = arg("--screen").as_deref() == Some("playtest-inventory");
    if inventory_preview || arg("--screen").as_deref() == Some("playtest-hud") {
        use d2r_ui::{draw::Rect, playtest_hud::{LowerBar, Resource, draw}};
        use d2r_ui::inventory::{BODY_SLOTS, Inventory, InventoryPanel, Item, Location, PanelFrame, Variant, WeaponSet, body_loc};
        use d2r_ui::inventory_layout::InventoryLayout;
        use std::num::NonZeroU32;
        let mut panel = InventoryPanel::default();
        panel.set_open(inventory_preview);
        fo = ov.custom(&Input::default(), w, h, |ui| {
            let width = (w as f32 * 0.72).min(ui.px(1260.));
            let height = ui.px(74.);
            draw(ui, Rect::new((w as f32 - width) * 0.5, h as f32 - height - ui.px(18.), width, height), LowerBar {
                life: Resource { current: Some(36), maximum: NonZeroU32::new(52) },
                mana: Resource { current: Some(18), maximum: NonZeroU32::new(36) },
                primary_skill: Some("Primary"),
                secondary_skill: Some("Secondary"),
            });
            if inventory_preview {
                // installed item codes hax / buc / cap / rin / hp1 / lbt (sizes from weapons / armor / misc.txt)
                let items = [
                    Item { id: 1, label: "Hand Axe", size: [1, 3], location: Location::Equipment(body_loc::RIGHT_ARM), icon: Some("items/weapon/axe/hand_axe") },
                    Item { id: 2, label: "Buckler", size: [2, 2], location: Location::Equipment(body_loc::LEFT_ARM), icon: Some("items/armor/shield/buckler") },
                    Item { id: 3, label: "Cap", size: [2, 2], location: Location::Equipment(body_loc::HEAD), icon: Some("items/armor/helmet/cap_hat") },
                    Item { id: 4, label: "Ring", size: [1, 1], location: Location::Equipment(body_loc::LEFT_RING), icon: Some("items/misc/ring/ring") },
                    Item { id: 5, label: "Minor Healing Potion", size: [1, 1], location: Location::Bag { column: 0, row: 0 }, icon: Some("items/misc/potion/lesser_healing_potion") },
                    Item { id: 6, label: "Boots", size: [2, 2], location: Location::Bag { column: 2, row: 1 }, icon: Some("items/armor/boot/leather_boots") },
                ];
                let inventory = Inventory { size: [10, 4], equipment: &BODY_SLOTS, items: &items };
                let variant = if arg("--inventory-variant").as_deref() == Some("classic") { Variant::Classic } else { Variant::Expansion };
                match InventoryLayout::load(ui.assets, variant) {
                    Ok(layout) => {
                        let _ = panel.draw(ui, &layout, &PanelFrame { inventory: &inventory, gold: Some(1234), weapon_set: Some(WeaponSet::One) });
                    }
                    Err(e) => println!("ui-preview MISSING inventory layout: {e}"),
                }
            }
        });
    }
    let mut px = vec![0u8; (w * h * 4) as usize];
    match arg("--bg") {
        Some(bg) => load_bg(&bg, w, h, &mut px),
        None => {
            for p in px.chunks_mut(4) {
                p.copy_from_slice(&[64, 64, 64, 255]);
            }
        }
    }
    let t = std::time::Instant::now();
    d2r_ui::draw::raster(&fo.list, ov.glyphs(), &mut px, w, h);
    for p in px.chunks_mut(4) {
        p[3] = 255;
    }
    write_png(&out, w, h, &px);
    println!("ui-preview: {out} {w}x{h} quads {} raster {:.0} ms", fo.list.quads.len(), t.elapsed().as_secs_f64() * 1000.);
    for m in ov.assets.missing.borrow().iter() {
        println!("ui-preview MISSING {m}");
    }
}

fn load_bg(path: &str, w: u32, h: u32, px: &mut [u8]) {
    let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap_or_else(|e| panic!("{path}: {e}"))));
    let mut r = dec.read_info().expect("bg png");
    let mut buf = vec![0; r.output_buffer_size().unwrap_or(0)];
    let info = r.next_frame(&mut buf).expect("bg frame");
    let ch = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        _ => panic!("bg: RGB or RGBA 8-bit only"),
    };
    for y in 0..h {
        for x in 0..w {
            let sx = (x as u64 * info.width as u64 / w as u64) as usize;
            let sy = (y as u64 * info.height as u64 / h as u64) as usize;
            let s = (sy * info.width as usize + sx) * ch;
            let o = ((y * w + x) * 4) as usize;
            px[o..o + 3].copy_from_slice(&buf[s..s + 3]);
            px[o + 3] = 255;
        }
    }
}

fn write_png(out: &str, w: u32, h: u32, px: &[u8]) {
    let f = std::fs::File::create(out).unwrap_or_else(|e| panic!("{out}: {e}"));
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().and_then(|mut wr| wr.write_image_data(px)).expect("png");
}

/// Panel background sprites (data/hd/global/ui/panel, size and frames) and every NineTileImageWidget /
/// GrowableImageWidget in the layouts with its art.
fn inventory() {
    let mut casc = d2r_assets::casc::CascSource::locate().unwrap_or_else(|e| panic!("casc: {}", e.0));
    let all = casc.list().unwrap_or_else(|e| panic!("list: {}", e.0));
    println!("## Sprites under data/hd/global/ui/panel (frame size, frames)\n\n| sprite | frame w x h | frames |\n|---|---|---|");
    let mut panel: Vec<_> = all.iter().filter(|e| e.path.starts_with("data/hd/global/ui/panel/") && e.path.ends_with(".sprite") && !e.path.ends_with(".lowend.sprite")).map(|e| e.path.clone()).collect();
    panel.sort();
    panel.dedup();
    for p in &panel {
        match casc.read_raw(p).map_err(|e| e.0).and_then(|b| d2r_ui::assets::Sheet::decode(p, &b)) {
            Ok(s) => println!("| {} | {} x {} | {} |", &p["data/hd/global/ui/".len()..], s.frame_w, s.h, s.frames),
            Err(e) => println!("| {} | ? | {e} |", &p["data/hd/global/ui/".len()..]),
        }
    }
    println!("\n## NineTileImageWidget / GrowableImageWidget in data/global/ui/layouts\n\n| layout | widget | type | art fields |\n|---|---|---|---|");
    let mut layouts: Vec<_> = all.iter().filter(|e| e.path.starts_with("data/global/ui/layouts/") && e.path.ends_with(".json")).map(|e| e.path.clone()).collect();
    layouts.sort();
    layouts.dedup();
    for p in &layouts {
        let Ok(bytes) = casc.read_raw(p) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        if !text.contains("NineTileImageWidget") && !text.contains("GrowableImageWidget") {
            continue;
        }
        let file = &p["data/global/ui/layouts/".len()..];
        match d2r_ui::jsonc::parse(&text) {
            Ok(v) => walk(&v, file),
            Err(e) => println!("| {file} | ? | parse error {e} | |"),
        }
    }
}

fn walk(v: &serde_json::Value, file: &str) {
    match v {
        serde_json::Value::Object(m) => {
            if let Some(t) = m.get("type").and_then(|t| t.as_str()) {
                if t == "NineTileImageWidget" || t == "GrowableImageWidget" {
                    let name = m.get("name").and_then(|n| n.as_str()).unwrap_or("?");
                    let fields = m.get("fields").map(|f| f.to_string()).unwrap_or_default();
                    println!("| {file} | {name} | {t} | `{}` |", fields.replace('|', "/"));
                }
            }
            for x in m.values() {
                walk(x, file);
            }
        }
        serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, file)),
        _ => {}
    }
}

/// One widget of an installed layout: (layout file, widget name, type, own fields as written).
pub struct Found {
    pub file: String,
    pub name: String,
    pub ty: String,
    pub fields: serde_json::Value,
}

/// Every widget of every HD layout (`data/global/ui/layouts/**/*hd.json`).
fn hd_widgets() -> Vec<Found> {
    let mut casc = d2r_assets::casc::CascSource::locate().unwrap_or_else(|e| panic!("casc: {}", e.0));
    let all = casc.list().unwrap_or_else(|e| panic!("list: {}", e.0));
    let mut layouts: Vec<_> = all.iter().filter(|e| e.path.starts_with("data/global/ui/layouts/") && e.path.ends_with("hd.json")).map(|e| e.path.clone()).collect();
    layouts.sort();
    layouts.dedup();
    let mut out = Vec::new();
    for p in &layouts {
        let Ok(bytes) = casc.read_raw(p) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        let file = p["data/global/ui/layouts/".len()..].to_string();
        match d2r_ui::jsonc::parse(&text) {
            Ok(v) => collect(&v, &file, &mut out),
            Err(e) => eprintln!("{file}: parse error {e}"),
        }
    }
    out
}

fn collect(v: &serde_json::Value, file: &str, out: &mut Vec<Found>) {
    match v {
        serde_json::Value::Object(m) => {
            if let Some(t) = m.get("type").and_then(|t| t.as_str()) {
                out.push(Found {
                    file: file.to_string(),
                    name: m.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
                    ty: t.to_string(),
                    fields: m.get("fields").cloned().unwrap_or(serde_json::Value::Null),
                });
            }
            for x in m.values() {
                collect(x, file, out);
            }
        }
        serde_json::Value::Array(a) => a.iter().for_each(|x| collect(x, file, out)),
        _ => {}
    }
}

/// Widget type counts, field keys per type, tab bars (markdown on stdout).
fn layout_stats() {
    use std::collections::{BTreeMap, BTreeSet};
    let ws = hd_widgets();
    let files: BTreeSet<&str> = ws.iter().map(|w| w.file.as_str()).collect();
    let mut types: BTreeMap<&str, (usize, BTreeSet<&str>, BTreeSet<String>)> = BTreeMap::new();
    for w in &ws {
        let e = types.entry(w.ty.as_str()).or_default();
        e.0 += 1;
        e.1.insert(w.file.as_str());
        if let Some(m) = w.fields.as_object() {
            e.2.extend(m.keys().cloned());
        }
    }
    println!("## Widget types in the HD layouts ({} files, {} widgets)\n", files.len(), ws.len());
    println!("| type | widgets | files | field keys used |\n|---|---|---|---|");
    let mut rows: Vec<_> = types.iter().collect();
    rows.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(b.0)));
    for (t, (n, f, k)) in rows {
        println!("| {t} | {n} | {} | {} |", f.len(), k.iter().cloned().collect::<Vec<_>>().join(", "));
    }
    println!("\n## TabBarWidget\n\n| layout | widget | tabCount | tabSize | tabPadding | tabSizingMethod | rect | filename |\n|---|---|---|---|---|---|---|---|");
    for w in ws.iter().filter(|w| w.ty == "TabBarWidget") {
        let g = |k: &str| w.fields.get(k).map(|v| v.to_string()).unwrap_or_default();
        println!("| {} | {} | {} | {} | {} | {} | {} | {} |", w.file, w.name, g("tabCount"), g("tabSize"), g("tabPadding"), g("tabSizingMethod"), g("rect"), g("filename"));
    }
}

/// The growing widget arts of the HD layouts (`NineTileImageWidget`, `GrowableImageWidget`), each at three
/// sizes in layout units, labelled with type, art and where the layouts use it (root item 3, user decision
/// 2026-11-21 19:10). Uses counted over `data/global/ui/layouts/**/*hd.json` (`--inventory`).
fn growables(ui: &mut d2r_ui::ui::Ui) {
    use d2r_ui::assets::Face;
    use d2r_ui::draw::Rect;
    use d2r_ui::text::{HAlign, Style, VAlign};
    let gold = [199. / 255., 179. / 255., 119. / 255., 1.];
    let white = d2r_ui::style::WHITE;
    let lab = |ui: &mut d2r_ui::ui::Ui, t: &str, x: f32, y: f32, size: f32, c: [f32; 4]| {
        let st = Style::new(Face::Exocet, size, c).align(HAlign::Left, VAlign::Top);
        let r = Rect::new(ui.px(x), ui.px(y), ui.px(3800.), ui.px(size * 1.4));
        ui.text(t, &st, r);
    };
    lab(ui, "Growing widget art in the HD layouts, each at three sizes (layout units; drawn by ui, tile rules HYPOTHESIS)", 60., 30., 44., gold);
    enum Kind {
        Nine(&'static str, [f32; 4]),
        Grow(&'static str, &'static str, &'static str, bool),
    }
    let rows: [(&str, Kind, [[f32; 2]; 3]); 7] = [
        ("NineTileImageWidget  PANEL/TooltipBorder/TooltipBorder (9 frames 48x48, backgroundColor black 0.7-1.0)  35 widgets: tooltips, EULA / rename / account / compliance modals, NPC dialog, scroll speech, notifications, MotD, bug report, game queue",
         Kind::Nine("PANEL/TooltipBorder/TooltipBorder", [0., 0., 0., 0.8]), [[300., 100.], [800., 200.], [1600., 260.]]),
        ("NineTileImageWidget  PANEL/AdvancedCharacterSheet/AdvancedCharacterSheet_Cell (9 frames 33x33)  2 widgets: advanced character stats cells (576 x n, controller 2563 x 104)",
         Kind::Nine("PANEL/AdvancedCharacterSheet/AdvancedCharacterSheet_Cell", [0.; 4]), [[300., 66.], [576., 104.], [1200., 200.]]),
        ("NineTileImageWidget  Controller/PANEL/ControllerSelector/ControllerSelectorBorder (9 frames 48x48, padding 15)  1 widget: controller focus frame around the selected control",
         Kind::Nine("Controller/PANEL/ControllerSelector/ControllerSelectorBorder", [0.; 4]), [[200., 100.], [500., 150.], [1000., 200.]]),
        ("GrowableImageWidget  PANEL/DropdownTile_Left / _Center / _Right (127x43, 4x43, 127x43; 4 frames)  2 widgets: drop-down list entries (625 x 40), IME candidate list",
         Kind::Grow("PANEL/DropdownTile_Left", "PANEL/DropdownTile_Center", "PANEL/DropdownTile_Right", false), [[300., 43.], [625., 43.], [1200., 43.]]),
        ("GrowableImageWidget  PANEL/Chronicle/Chronicle_InputBox_Left / _Center / _Right (45x113 each)  4 widgets: Chronicle search boxes",
         Kind::Grow("PANEL/Chronicle/Chronicle_InputBox_Left", "PANEL/Chronicle/Chronicle_InputBox_Center", "PANEL/Chronicle/Chronicle_InputBox_Right", false), [[300., 113.], [700., 113.], [1200., 113.]]),
        ("GrowableImageWidget  Controller/HUD/MonsterHealth/monster_healthbar_unique + caps (16x72, caps 8x72 outside the rect)  2 widgets: unique monster health bar",
         Kind::Grow("Controller/HUD/MonsterHealth/monster_healthbar_unique_left_cap", "Controller/HUD/MonsterHealth/monster_healthbar_unique", "Controller/HUD/MonsterHealth/monster_healthbar_unique_right_cap", true), [[200., 72.], [500., 72.], [1000., 72.]]),
        ("GrowableImageWidget  Controller/HUD/MonsterHealth/monster_healthbar_normal + caps (16x72, caps 8x72 outside the rect)  2 widgets: normal monster health bar",
         Kind::Grow("Controller/HUD/MonsterHealth/monster_healthbar_normal_left_cap", "Controller/HUD/MonsterHealth/monster_healthbar_normal", "Controller/HUD/MonsterHealth/monster_healthbar_normal_right_cap", true), [[200., 72.], [500., 72.], [1000., 72.]]),
    ];
    let mut y = 130.;
    for (label, kind, sizes) in rows {
        let (head, uses) = label.rsplit_once("  ").unwrap_or((label, ""));
        lab(ui, head, 60., y, 30., white);
        lab(ui, uses, 60., y + 42., 28., [0.75, 0.75, 0.75, 1.]);
        y += 92.;
        let mut x = 80.;
        let row_h = sizes.iter().map(|s| s[1]).fold(0., f32::max);
        for [sw, sh] in sizes {
            let r = Rect::new(ui.px(x), ui.px(y), ui.px(sw), ui.px(sh));
            match &kind {
                Kind::Nine(sheet, bg) => {
                    if bg[3] > 0. {
                        let t = ui.px(12.);
                        ui.fill(Rect::new(r.x + t, r.y + t, (r.w - 2. * t).max(0.), (r.h - 2. * t).max(0.)), *bg);
                    }
                    ui.nine_tile(sheet, r, 1.);
                }
                Kind::Grow(l, c, rt, outside) => {
                    let r = if *outside { Rect::new(r.x - ui.px(8.), r.y, r.w + ui.px(16.), r.h) } else { r };
                    ui.growable(l, c, rt, 0, r, true);
                }
            }
            lab(ui, &format!("{sw} x {sh}"), x, y + sh + 6., 24., gold);
            x += sw + 90.;
        }
        y += row_h + 44.;
    }
}
