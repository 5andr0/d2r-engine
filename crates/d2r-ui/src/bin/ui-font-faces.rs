//! uifont font face check: which faces the installed layouts name, which installed font draws each face, and CPU
//! raster dumps of installed layouts with the real faces. Development tool; reads the installed game at run time
//! (GameFiles or CASC) and copies no layout contents. The dumps are local files, never committed.
//!
//! ui-font-faces --scan
//!     every `fontFace` of `data/global/ui/layouts/**` with its file count, the `LanguageFontRemapper` fonts, their
//!     installed files and the font drawing each face in English
//! ui-font-faces --dump OUT_DIR [--legacy] [--size 1920x1080] LAYOUT...
//!     one PNG per installed layout: its images (frame 0) and the text of every styled widget in its resolved style
//!     and rect (a text box without text shows its widget name; a chat list repeats its row template with installed
//!     ui strings). `vendor` draws the vendor panel with its own code. `--legacy`: the mapping before uifont
//!     (every face but Formal in Exocet). Prints, per text widget with its rect, the measured width and whether it
//!     fits (label sizing check).
use d2r_ui::assets::{font_file, font_names, remapper_of, Assets, Face, Files, GameReader, FONT_LANGUAGE, GLOBAL_DATA, LAYOUTS};
use d2r_ui::draw::Rect;
use d2r_ui::jsonc::{self, num, xy_of};
use d2r_ui::style::style_of;
use d2r_ui::text::{Fonts, Style};
use d2r_ui::ui::{Input, Ui, UiState};
use serde_json::Value;
use std::collections::BTreeMap;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    if a.iter().any(|x| x == "--scan") {
        return scan();
    }
    let Some(out) = arg("--dump") else {
        eprintln!("usage: ui-font-faces --scan | --dump OUT_DIR [--legacy] [--size WxH] LAYOUT...");
        std::process::exit(2);
    };
    let (w, h) = arg("--size").and_then(|s| s.split_once('x').map(|(a, b)| (a.parse().unwrap_or(1920), b.parse().unwrap_or(1080)))).unwrap_or((1920u32, 1080u32));
    let legacy = a.iter().any(|x| x == "--legacy");
    let skip = ["--dump", "--size"];
    let layouts: Vec<&String> = a.iter().enumerate().skip(1).filter(|(i, x)| !x.starts_with("--") && !skip.contains(&a[i - 1].as_str())).map(|(_, x)| x).collect();
    std::fs::create_dir_all(&out).unwrap_or_else(|e| panic!("{out}: {e}"));
    let files: Box<dyn Files> = Box::new(GameReader::new().unwrap_or_else(|e| panic!("game files: {e}")));
    let mut assets = Assets::load(files).unwrap_or_else(|e| panic!("assets: {e}"));
    if legacy {
        assets.legacy_faces();
    }
    println!("ui-font-faces: faces {}", Face::ALL.map(|f| format!("{}={}", f.name(), assets.font_name(f))).join(" "));
    let mut fonts = Fonts::new(&assets).unwrap_or_else(|e| panic!("fonts: {e}"));
    let mut failed = 0;
    for name in layouts {
        let mut st = UiState::default();
        let input = Input { cursor: [-1., -1.], ..Default::default() };
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut st, w, h);
        let mut report = Vec::new();
        if name == "vendor" {
            vendor(&mut ui);
        } else {
            let file = if name.ends_with(".json") { name.clone() } else { format!("{name}.json") };
            let layout = ui.assets.layout(&file);
            if layout.is_null() {
                println!("ui-font-faces MISSING layout {file}");
                failed += 1;
                continue;
            }
            specimen(&mut ui, &layout, &mut report);
        }
        let (list, _, _) = ui.finish();
        let mut px = vec![0u8; (w * h * 4) as usize];
        for p in px.chunks_mut(4) {
            p.copy_from_slice(&[40, 40, 44, 255]);
        }
        d2r_ui::draw::raster(&list, &fonts.atlas, &mut px, w, h);
        for p in px.chunks_mut(4) {
            p[3] = 255;
        }
        let stem = name.trim_end_matches(".json").replace('/', "_");
        let path = format!("{out}/{stem}{}.png", if legacy { "-legacy" } else { "" });
        write_png(&path, w, h, &px);
        println!("ui-font-faces: {path} quads {}", list.quads.len());
        for r in &report {
            println!("  {r}");
        }
    }
    for m in assets.missing.borrow().iter() {
        println!("ui-font-faces MISSING {m}");
    }
    if failed > 0 {
        std::process::exit(1);
    }
}

/// The text styles of a widget's resolved fields.
fn styles(f: &Value) -> Option<&Value> {
    ["style", "text/style", "fontStyle", "textStyle"].iter().find_map(|k| f.get(*k).filter(|v| v.is_object()))
}

/// Static text of a widget, if any.
fn static_text(f: &Value) -> Option<String> {
    for k in ["text", "textString", "string", "defaultText"] {
        if let Some(s) = f.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()) {
            return Some(s.to_string());
        }
    }
    f.get("textStrings").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str).map(str::to_string)
}

/// Installed ui strings for chat rows (the 0x5A / 0x26 receiver keys of the Connected client wiring page).
const CHAT_KEYS: [&str; 5] = ["sysmsg1", "chatmsg1", "Party3", "strwhisperworked", "SOJSold"];

/// A chat row from an installed string: the classic messages follow the name (a leading space), `%s` / `%d` take a
/// sample name / number, and the `ÿc` colour codes are left out (the specimen draws one colour).
fn fill(ui: &Ui<'_>, key: &str) -> String {
    let t = ui.assets.text(&format!("@{key}"));
    let t = if t.starts_with(' ') { format!("Player{t}") } else { t };
    let t = t.replacen("%s", "Player", 3).replacen("%d", "1", 3).replace("%u", "1");
    let mut out = String::new();
    let mut it = t.chars();
    while let Some(c) = it.next() {
        if c == '\u{ff}' && it.clone().next() == Some('c') {
            it.next();
            it.next();
        } else {
            out.push(c);
        }
    }
    out
}

fn specimen(ui: &mut Ui<'_>, layout: &Value, report: &mut Vec<String>) {
    let profile = ui.assets.profile.clone();
    let root = profile.resolve(layout.get("fields").unwrap_or(&Value::Null));
    let r = jsonc::rect_of(root.get("rect"));
    let anchor = xy_of(root.get("anchor"));
    let origin = ui.anchored(anchor, [r.x, r.y]);
    for c in layout.get("children").and_then(Value::as_array).into_iter().flatten() {
        widget(ui, &profile, c, origin, report, 0);
    }
}

fn widget(ui: &mut Ui<'_>, profile: &jsonc::Profile, v: &Value, parent: [f32; 2], report: &mut Vec<String>, depth: usize) {
    let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
    let name = v.get("name").and_then(Value::as_str).unwrap_or("");
    let f = profile.resolve(v.get("fields").unwrap_or(&Value::Null));
    let r = jsonc::rect_of(f.get("rect"));
    let at = [parent[0] + ui.px(r.x), parent[1] + ui.px(r.y)];
    if let Some(file) = f.get("filename").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        if kind == "ImageWidget" || kind == "ButtonWidget" {
            ui.image(file, 0, at, [1.; 4]);
        }
    }
    if let Some(sv) = styles(&f) {
        let style: Style = style_of(sv);
        let face = Face::of(sv.get("fontFace").and_then(Value::as_str));
        let (rw, rh) = (if r.w > 0. { r.w } else { 600. }, if r.h > 0. { r.h } else { num(sv.get("pointSize")).unwrap_or(26.) * 2. });
        let area = Rect::new(at[0], at[1], ui.px(rw), ui.px(rh));
        let text = static_text(&f).map(|t| ui.assets.text(&t)).unwrap_or_else(|| name.to_string());
        let line = text.lines().next().unwrap_or("").to_string();
        ui.fill(Rect::new(area.x, area.y, area.w, 1.), [0.35, 0.6, 1., 0.6]);
        ui.fill(Rect::new(area.x, area.bottom() - 1., area.w, 1.), [0.35, 0.6, 1., 0.6]);
        ui.text(&line, &style, area);
        let width = ui.text_width(&line, &style);
        report.push(format!("{name:28} face {:15} pt {:>4} rect w {:>5} text w {:>6.1} px of {:>6.1} {} {:?}", face.name(), style.size, rw, width, area.w,
            if width <= area.w + 0.5 { "fits" } else { "OVERFLOWS" }, line));
    }
    let children: Vec<&Value> = v.get("children").and_then(Value::as_array).into_iter().flatten().collect();
    // a chat list: its row template repeated (growsBottomUp: rows stack up from the bottom of the list rect)
    if kind == "ChatListWidget" {
        if let Some(t) = children.iter().find(|c| c.get("type").and_then(Value::as_str) == Some("ListItemWidget")) {
            let tf = profile.resolve(t.get("fields").unwrap_or(&Value::Null));
            let tr = jsonc::rect_of(tf.get("rect"));
            let up = f.get("growsBottomUp").and_then(Value::as_bool).unwrap_or(false);
            for (i, key) in CHAT_KEYS.iter().enumerate() {
                let y = if up { r.h - tr.h * (CHAT_KEYS.len() - i) as f32 } else { tr.h * i as f32 };
                let row = [at[0] + ui.px(tr.x), at[1] + ui.px(y)];
                let text = fill(ui, key);
                for c in t.get("children").and_then(Value::as_array).into_iter().flatten() {
                    let cf = profile.resolve(c.get("fields").unwrap_or(&Value::Null));
                    if let Some(sv) = styles(&cf) {
                        let style = style_of(sv);
                        let area = Rect::new(row[0], row[1], ui.px(tr.w), ui.px(tr.h));
                        ui.text(&text, &style, area);
                        let width = ui.text_width(&text, &style);
                        report.push(format!("{:28} face {:15} pt {:>4} row w {:>5} text w {:>6.1} px of {:>6.1} {} {:?}", format!("row {key}"),
                            Face::of(sv.get("fontFace").and_then(Value::as_str)).name(), style.size, tr.w, width, area.w,
                            if width <= area.w + 0.5 { "fits" } else { "wraps" }, text));
                    }
                }
            }
        }
        return;
    }
    if depth < 32 {
        for c in children {
            widget(ui, profile, c, at, report, depth + 1);
        }
    }
}

/// The vendor panel drawn by its own code (`vendor_panel`), trade mode with installed item art.
fn vendor(ui: &mut Ui<'_>) {
    use d2r_ui::inventory::{Item, Location};
    use d2r_ui::vendor_panel::{StoreItem, VendorFrame, VendorInput, VendorLayout, VendorMode, VendorPanel, SERVER_GRID};
    let layout = match VendorLayout::load(ui.assets) {
        Ok(l) => l,
        Err(e) => return println!("ui-font-faces MISSING vendor layout: {e}"),
    };
    let store = [
        StoreItem { tab: 0, item: Item { id: 1, label: "Cap", size: [2, 2], location: Location::Bag { column: 0, row: 0 }, icon: Some("items/armor/helmet/cap_hat") } },
        StoreItem { tab: 0, item: Item { id: 2, label: "Buckler", size: [2, 2], location: Location::Bag { column: 2, row: 0 }, icon: Some("items/armor/shield/buckler") } },
        StoreItem { tab: 0, item: Item { id: 3, label: "Boots", size: [2, 2], location: Location::Bag { column: 4, row: 0 }, icon: Some("items/armor/boot/leather_boots") } },
    ];
    // the title is the NPC's name (UNRESOLVED source in vendor_panel): none drawn
    let frame = VendorFrame { mode: VendorMode::Trade, title: None, store: &store, grid: SERVER_GRID, gold_bank: Some(1234), available: None, repair_all_cost: None, inventory: None };
    let mut panel = VendorPanel::default();
    panel.set_open(true);
    let _ = panel.draw(ui, &layout, &frame, VendorInput::default());
}

fn scan() {
    let mut casc = d2r_assets::casc::CascSource::locate().unwrap_or_else(|e| panic!("game storage: {}", e.0));
    let mut paths: Vec<String> = casc.list().unwrap_or_else(|e| panic!("list: {}", e.0)).into_iter().map(|e| e.path).collect();
    paths.sort_unstable();
    paths.dedup();
    let mut faces: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    fn walk(v: &Value, file: &str, out: &mut BTreeMap<String, BTreeMap<String, usize>>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    if k == "fontFace" {
                        if let Some(s) = x.as_str() {
                            *out.entry(s.to_string()).or_default().entry(file.to_string()).or_default() += 1;
                        }
                    }
                    walk(x, file, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, file, out)),
            _ => {}
        }
    }
    for p in paths.iter().filter(|p| p.starts_with(LAYOUTS) && p.ends_with(".json")) {
        match casc.read_raw(p).map(|b| jsonc::parse(&String::from_utf8_lossy(&b))) {
            Ok(Ok(v)) => walk(&v, &p[LAYOUTS.len()..], &mut faces),
            Ok(Err(e)) => println!("ERROR {p}: {e}"),
            Err(e) => println!("ERROR {p}: {}", e.0),
        }
    }
    let mut unknown = 0;
    for (face, files) in &faces {
        let known = Face::ALL.iter().any(|f| f.name().eq_ignore_ascii_case(face));
        unknown += usize::from(!known);
        println!("fontFace {face:?}: {} uses in {} files{}", files.values().sum::<usize>(), files.len(), if known { "" } else { " UNKNOWN" });
    }
    let global = casc.read_raw(GLOBAL_DATA).ok().and_then(|b| jsonc::parse(&String::from_utf8_lossy(&b)).ok());
    let remapper = global.as_ref().and_then(remapper_of);
    let mut loaded: Vec<String> = remapper.and_then(|r| r.get("fontLoadingInfo")).and_then(Value::as_array).into_iter().flatten()
        .filter_map(|r| r.get("loadFont").and_then(Value::as_str).map(str::to_string)).collect();
    loaded.sort();
    loaded.dedup();
    let mut missing = 0;
    for name in &loaded {
        let file = font_file(name);
        let present = file.is_some_and(|f| paths.iter().any(|p| p == f));
        missing += usize::from(!present);
        println!("loadFont {name:?} -> {} {}", file.unwrap_or("(no file)"), if present { "present" } else { "MISSING" });
    }
    let mut languages: Vec<&str> = remapper.and_then(|r| r.get("fontRemapping")).and_then(Value::as_array).into_iter().flatten()
        .filter_map(|r| r.get("inLanguage").and_then(Value::as_str)).collect();
    languages.sort();
    languages.dedup();
    for lang in std::iter::once(FONT_LANGUAGE).chain(languages) {
        let names = font_names(remapper, lang);
        println!("{lang}: {}", Face::ALL.iter().zip(&names).map(|(f, n)| format!("{}={n}", f.name())).collect::<Vec<_>>().join(" "));
    }
    if unknown + missing > 0 || remapper.is_none() {
        println!("ui-font-faces: {unknown} unknown faces, {missing} fonts without an installed file, remapper {}", remapper.is_some());
        std::process::exit(1);
    }
}

fn write_png(out: &str, w: u32, h: u32, px: &[u8]) {
    let f = std::fs::File::create(out).unwrap_or_else(|e| panic!("{out}: {e}"));
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().and_then(|mut w| w.write_image_data(px)).unwrap_or_else(|e| panic!("{out}: {e}"));
}
