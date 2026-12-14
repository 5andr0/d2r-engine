use super::model::{self, Entry, Found, Kind, Progress};
use super::{ChroniclePanel, catalog, dates};
use crate::assets::{Assets, GameReader};
use crate::draw::{self, Tex};
use crate::text::Fonts;
use crate::ui::{Input, Ui, UiState};

const W: u32 = 1920;
const H: u32 = 1080;

// Find the Unix minute giving this wall clock reading on the machine doing the draw.
// The February and June examples can have different offsets on the same host.
fn discovery(month: u32, day: u32, hour: u32, minute: u32, source: u16) -> Found {
    let before = match month {
        2 => 31,
        6 => 151,
        _ => unreachable!(),
    };
    let nominal = (20_454 + before + day - 1) * 1440 + hour * 60 + minute;
    let label = format!("{month:02}/{day:02}/2026, {hour:02}:{minute:02}");
    let minutes = (nominal - 1440..=nominal + 1440)
        .find(|&m| dates::format(m) == label)
        .unwrap_or_else(|| panic!("no local minute for {label}"));
    Found { minutes, source: catalog::source_name(source).expect("installed monster name") }
}

fn collection(entries: &[Entry]) -> Progress {
    let mut progress = Progress { enabled: [false, true, false], ..Default::default() };
    let fallback = discovery(2, 20, 16, 26, 3060);
    for kind in [Kind::Unique, Kind::Set, Kind::Runeword] {
        let limit = if kind == Kind::Runeword { 19 } else { usize::MAX };
        for e in entries.iter().filter(|e| e.key.kind == kind).take(limit) {
            progress.found.insert(e.key, fallback.clone());
        }
    }
    for (name, found) in [
        ("Alma Negra", fallback),
        ("Andariel's Visage", discovery(2, 17, 17, 33, 3062)),
        ("Annihilus", discovery(2, 18, 9, 3, 3060)),
        ("Arachnid Mesh", discovery(2, 17, 18, 11, 3062)),
        ("Arioc's Needle", discovery(2, 17, 16, 44, 3062)),
        ("Arkaine's Valor", discovery(2, 26, 22, 47, 3021)),
        ("Latent Bone Break", discovery(6, 2, 16, 53, 3021)),
    ] {
        let e = entries.iter().find(|e| e.key.kind == Kind::Unique && e.name == name)
            .unwrap_or_else(|| panic!("missing installed unique {name}"));
        assert!(progress.found.insert(e.key, found).is_some());
    }
    assert_eq!(
        [Kind::Unique, Kind::Set, Kind::Runeword].map(|k| model::count(entries, &progress, k)),
        [(403, 403), (135, 135), (19, 99)]
    );
    progress
}

fn save(name: &str, pixels: &[u8]) {
    let Some(dir) = std::env::var_os("CHRONICLE_OUT").filter(|p| !p.is_empty()) else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::File::create(dir.join(format!("chronicle-{name}.png"))).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), W, H);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
}

#[test]
#[ignore = "installed 95032 Chronicle CPU reference frames"]
fn installed_95032_chronicle_reference_frames() {
    d2r_assets::gamefiles::require();
    let assets = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
    let entries = catalog::load(&assets).unwrap();
    let progress = collection(&entries);
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let fields = assets.fields("chroniclerewardspanelhd.json", "RewardsBg");
    let bg = assets.sheet(fields["filename"].as_str().unwrap()).unwrap();

    // Click pulses use the same pressed+released input as the browser routing test.
    let mut frame = |panel: &mut ChroniclePanel, data: &Progress, cursor: [f32; 2],
                     click: bool, output: Option<&str>| {
        let input = Input { cursor, pressed: click, released: click, dt: 1. / 30., ..Default::default() };
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, W, H);
        let action = panel.draw(&mut ui, data, false, 7);
        let glyphs = ui.top.quads.iter().filter(|q| matches!(q.tex, Tex::Glyphs)).count();
        let bounds = ui.top.quads.first().map(|q| q.dst);
        let origin = ui.list.quads.iter().find_map(|q| match &q.tex {
            Tex::Sheet(s) if std::sync::Arc::ptr_eq(s, &bg) => Some([q.dst[0], q.dst[1]]),
            _ => None,
        });
        let (list, _, consumed) = ui.finish();
        eprintln!("{output:?} cursor={cursor:?} tooltip={bounds:?} glyphs={glyphs} rewards={origin:?} action={action:?}");
        assert!(panel.is_open() && consumed, "browser failed: {:?}", assets.missing.borrow());
        if let Some(name) = output {
            let mut pixels = vec![0; (W * H * 4) as usize];
            draw::raster(&list, &fonts.atlas, &mut pixels, W, H);
            save(name, &pixels);
        }
        (action, glyphs, origin)
    };

    let mut panel = ChroniclePanel::default();
    panel.open();
    let idle = [0., 0.];
    let row = [1000., 285.];
    for (id, name) in [(345, "andariel"), (431, "bone-break")] {
        let entry = entries.iter().find(|e| e.key.kind == Kind::Unique && e.key.id == id).unwrap();
        assert!(!entry.tooltip.is_empty(), "missing properties for {}", entry.name);
        frame(&mut panel, &progress, [1278., 166.], true, None);
        panel.text(&entry.name);
        panel.text("\r");
        // A failed search focus leaves a second row under the pointer.
        assert_eq!(frame(&mut panel, &progress, [1000., 375.], false, None).1, 0);
        let mut locked = progress.clone();
        assert!(locked.found.remove(&entry.key).is_some());
        let mut tips = Vec::new();
        for (status, data) in [("found", &progress), ("locked", &locked)] {
            let file = format!("{name}-{status}");
            let (action, glyphs, _) = frame(&mut panel, data, row, false, Some(&file));
            assert_eq!(action, None);
            let heading = entry.name.chars().count() + entry.base.chars().count();
            assert!(glyphs > heading, "{file}: expected item properties beyond the heading");
            tips.push(glyphs);
        }
        assert_eq!(tips[0], tips[1], "{name}: discovery changed the catalogue tooltip");
        panel.close();
        panel.open();
    }

    frame(&mut panel, &progress, idle, false, Some("collection"));
    frame(&mut panel, &progress, [640., 800.], true, None);
    let (_, tips, origin) = frame(&mut panel, &progress, idle, false, Some("rewards"));
    assert_eq!(tips, 0);
    let [x, y] = origin.expect("View Rewards did not open the panel");
    // Authored toggle coordinates relative to the drawn rewards background at 1080p.
    for (name, dx, dy, expected) in [
        ("backlight", 340., 640., Some((Kind::Unique, true))),
        ("footprints", 720., 640., Some((Kind::Set, false))),
        ("town-portal", 340., 1190., None),
    ] {
        let cursor = [x + dx * 0.5, y + dy * 0.5];
        let (action, glyphs, _) = frame(&mut panel, &progress, cursor, false, Some(name));
        assert_eq!(action, None);
        assert!(glyphs > 0, "{name}: missing reward tooltip at {cursor:?}");
        assert_eq!(frame(&mut panel, &progress, cursor, true, None).0, expected, "{name}");
    }
    assert_eq!(progress.enabled, [false, true, false]);
}
