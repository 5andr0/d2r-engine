//! Native CPU frames from the installed Chronicle browser. No saved character is read.
use super::model::{self, Filter, Found, Kind, Progress};
use super::{ChroniclePanel, catalog};
use crate::assets::{Assets, GameReader};
use crate::draw::{self, Rect, Tex};
use crate::frontend::tree::{self, Tree};
use crate::text::Fonts;
use crate::ui::{Input, Ui, UiState};

const W: u32 = 1920;
const H: u32 = 1080;

fn snapshot(name: &str, pixels: &[u8]) {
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
#[ignore = "requires installed 95032 GameFiles and CPU rasterization"]
fn installed_95032_chronicle_browser_frames() {
    d2r_assets::gamefiles::require();
    let assets = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
    let entries = catalog::load(&assets).unwrap();
    let mut progress = Progress::default();
    let totals = [Kind::Unique, Kind::Set, Kind::Runeword]
        .map(|kind| model::count(&entries, &progress, kind).1);
    assert_eq!(totals, [403, 135, 99], "95032 catalogue");

    let source = catalog::source_name(3060).expect("installed discovery source");
    for (i, row) in model::matching(&entries, &progress, &Filter::default())
        .into_iter().take(6).step_by(2).enumerate()
    {
        progress.found.insert(row.key, Found {
            minutes: 29_000_000 + i as u32 * 1501,
            source: source.clone(),
        });
    }

    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let mut panel = ChroniclePanel::default();
    panel.open();
    let layout = Tree::load(&assets, "chroniclebaselistpanelhd.json").unwrap();
    let fields = assets.fields("chroniclerewardspanelhd.json", "RewardsBg");
    let reward = assets.sheet(fields["filename"].as_str().unwrap()).expect("reward background");
    let idle = Input::default();
    let (row, button, labels) = {
        let ui = Ui::new(&assets, &mut fonts, &idle, &mut state, W, H);
        let rect = |name| tree::rect(&ui, layout.get(name).unwrap(), [0.; 2]);
        let row = rect("ItemSlotBackground_Unlocked").intersect(&rect("ItemScrollViewContainer"));
        let parent = layout.index("ItemSlotBackground_Unlocked").unwrap();
        let labels = ["ItemSlotTimestamp", "ItemSlotSpawnerName"].map(|name| {
            let node = &layout.nodes[layout.index_in(parent, name).unwrap()];
            tree::rect(&ui, node, [0.; 2]).intersect(&row)
        });
        (row, rect("RewardsButton"), labels)
    };
    eprintln!("native bounds: first row={row:?}, rewards button={button:?}, timestamp/source={labels:?}");
    let screen = Rect::new(0., 0., W as f32, H as f32);
    for target in [row, button] {
        assert!(target.w > 0. && target.h > 0. && screen.contains(target.center()), "{target:?}");
    }

    let mut frame = |name: &str, input: Input, data: &Progress, rewards: bool| {
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, W, H);
        let request = panel.draw(&mut ui, data, false, 3);
        let (list, _, consumed) = ui.finish();
        let mut glyphs = 0;
        let mut label_glyphs = [0; 2];
        let mut background = None;
        for q in &list.quads {
            let [x, y, w, h] = q.dst;
            let r = Rect::new(x, y, w, h);
            match &q.tex {
                Tex::Glyphs => {
                    glyphs += 1;
                    for (bounds, count) in labels.iter().zip(&mut label_glyphs) {
                        if bounds.contains(r.center()) {
                            *count += 1;
                        }
                    }
                }
                Tex::Sheet(sheet) if std::sync::Arc::ptr_eq(sheet, &reward) => background = Some(r),
                _ => {}
            }
        }
        eprintln!(
            "{name}: cursor={:?}, quads={}, glyphs={glyphs}, timestamp/source glyphs={label_glyphs:?}, \
             rewards bounds={background:?}, missing={:?}",
            input.cursor, list.quads.len(), assets.missing.borrow()
        );
        let mut pixels = vec![0; (W * H * 4) as usize];
        draw::raster(&list, &fonts.atlas, &mut pixels, W, H);
        snapshot(name, &pixels);
        assert!(panel.is_open() && consumed && request.is_none(), "{name}: {request:?}");
        assert!(glyphs > 0, "{name}: no text");
        assert_eq!(background.is_some(), rewards, "{name}: rewards visibility");
        if let Some(bg) = background {
            assert!(screen.contains(bg.center()), "{name}: offscreen rewards {bg:?}");
        }
        (glyphs, label_glyphs, pixels)
    };

    let (_, locked, _) = frame("empty", idle.clone(), &Progress::default(), false);
    let (base, found, open) = frame("open", idle.clone(), &progress, false);
    for i in 0..2 {
        assert!(found[i] > locked[i], "missing discovery label at {:?}: {found:?} vs {locked:?}", labels[i]);
    }
    let hover = Input { cursor: row.center(), ..Default::default() };
    let (tips, _, hovered) = frame("hover", hover, &progress, false);
    assert!(tips > base && hovered != open, "missing tooltip at {row:?}");
    let cursor = button.center();
    frame("press", Input { cursor, pressed: true, down: true, ..Default::default() }, &progress, false);
    frame("release", Input { cursor, released: true, ..Default::default() }, &progress, false);
    let (_, _, expanded) = frame("rewards", idle, &progress, true);
    assert!(expanded != open, "unchanged rewards frame after click at {cursor:?}");
}
