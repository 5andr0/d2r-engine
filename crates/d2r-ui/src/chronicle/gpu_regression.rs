//! Headless Chronicle regression. Synthetic progress only, no realm or saved character.
use crate::gpu::Renderer;
use super::model::{self, Filter, Found, Kind, Progress};
use super::{ChroniclePanel, catalog};
use crate::assets::{Assets, GameReader};
use crate::draw::{Rect, Tex};
use crate::frontend::tree::{self, Tree};
use crate::text::Fonts;
use crate::ui::{Input, Ui, UiState};

const W: u32 = 1920;
const H: u32 = 1080;

// Native wgpu device setup, using the same park/unpark loop as d2r-render-core.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    use std::task::{Context, Poll, Wake, Waker};
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::park();
    }
}

fn hardware_device() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .expect("headless graphics adapter");
    let info = adapter.get_info();
    eprintln!("{} {:?} {}", info.name, info.backend, info.driver_info);
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    let (device, queue) = block_on(adapter.request_device(&Default::default())).unwrap();
    (device, queue)
}

fn write_png(path: &std::path::Path, pixels: &[u8]) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), W, H);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
}

#[test]
#[ignore = "installed game files and a hardware GPU under gpu_run, writes D2R_UI_DUMP_DIR"]
fn installed_95032_chronicle_gpu() {
    let dir = std::path::PathBuf::from(std::env::var_os("D2R_UI_DUMP_DIR").expect("set D2R_UI_DUMP_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    d2r_assets::gamefiles::require();
    let assets = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
    let entries = catalog::load(&assets).unwrap();
    let mut progress = Progress::default();
    let totals = [Kind::Unique, Kind::Set, Kind::Runeword]
        .map(|kind| model::count(&entries, &progress, kind).1);
    eprintln!("installed Unique/Set/Runeword totals {totals:?}");
    assert!(totals.iter().all(|n| *n > 0));
    let source = catalog::source_name(3060).expect("installed discovery source");
    for (i, row) in model::matching(&entries, &progress, &Filter::default())
        .into_iter().take(6).step_by(2).enumerate()
    {
        progress.found.insert(row.key, Found {
            minutes: 29_000_000 + i as u32 * 1501,
            source: source.clone(),
        });
    }

    // One completed and enabled category, one partial and one empty.
    for entry in entries.iter().filter(|e| e.key.kind == Kind::Set) {
        progress.found.insert(entry.key, Found { minutes: 29_000_000, source: source.clone() });
    }
    progress.enabled[Kind::Set.index()] = true;
    let (device, queue) = hardware_device();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let backdrop = [32u8, 30, 28, 255].repeat((W * H) as usize);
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

    let mut failures = Vec::new();
    let mut frame = |name: &str, input: Input, data: &Progress, rewards: bool, tip: bool| {
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, W, H);
        let request = panel.draw(&mut ui, data, false, 3);
        let split = ui.list.quads.len();
        let (mut list, _, consumed) = ui.finish();
        let mut background = None;
        let mut preview = None;
        let mut previews = [false; 3];
        for q in &list.quads {
            if let Tex::Sheet(sheet) = &q.tex {
                let [x, y, w, h] = q.dst;
                let area = Rect::new(x, y, w, h);
                if std::sync::Arc::ptr_eq(sheet, &reward) {
                    background = Some(area);
                }
                if sheet.name.ends_with("chroniclereward_footsteps_p.sprite") {
                    preview = Some(area.center());
                }
                for (seen, suffix) in previews.iter_mut().zip(["aura_p", "footsteps_p", "portal"]) {
                    *seen |= sheet.name.ends_with(&format!("chroniclereward_{suffix}.sprite"));
                }
            }
        }
        let mut render = |list: &crate::draw::DrawList| {
            renderer.composite_rgba(&device, &queue, &backdrop, W, H, list, &fonts.atlas).unwrap()
        };
        let pixels = render(&list);
        let path = dir.join(format!("chronicle-{name}-gpu.png"));
        write_png(&path, &pixels);
        eprintln!("{path:?} cursor={:?} rewards={background:?} previews={previews:?} missing={:?}",
            input.cursor, assets.missing.borrow());
        if !panel.is_open() || !consumed || request.is_some() || pixels == backdrop {
            failures.push(format!("{name}: invalid panel frame, request={request:?}"));
        }
        if background.is_some() != rewards || background.is_some_and(|r| !screen.contains(r.center()))
            || (rewards && previews.contains(&false)) {
            failures.push(format!("{name}: rewards={background:?}, previews={previews:?}"));
        }
        // Keep every sprite and tooltip backing. Only remove the relevant glyphs.
        let mut index = 0;
        list.quads.retain(|q| {
            let remove = (!tip || index >= split) && matches!(q.tex, Tex::Glyphs);
            index += 1;
            !remove
        });
        let stripped = render(&list);
        if name == "browser" {
            for area in labels {
                let visible = (area.y.max(0.) as u32..area.bottom().min(H as f32) as u32).any(|y| {
                    (area.x.max(0.) as u32..area.right().min(W as f32) as u32).any(|x| {
                        let i = ((y * W + x) * 4) as usize;
                        pixels[i..i+3] != stripped[i..i+3]
                    })
                });
                if !visible {
                    failures.push(format!("no discovery text in {area:?}"));
                }
            }
        }
        if stripped == pixels {
            failures.push(format!("{name}: no visible {} text", if tip { "hover" } else { "panel" }));
        }
        (pixels, preview)
    };

    let (empty, _) = frame("empty", idle.clone(), &Progress::default(), false, false);
    let (open, _) = frame("browser", idle.clone(), &progress, false, false);
    let hover = Input { cursor: row.center(), ..Default::default() };
    let (item, _) = frame("item-hover", hover, &progress, false, true);
    let cursor = button.center();
    frame("press", Input { cursor, pressed: true, down: true, ..Default::default() }, &progress, false, false);
    frame("release", Input { cursor, released: true, ..Default::default() }, &progress, false, false);
    let (expanded, preview) = frame("rewards", idle, &progress, true, false);
    let hover = Input { cursor: preview.unwrap_or([-1.; 2]), ..Default::default() };
    let (card, _) = frame("reward-hover", hover, &progress, true, true);
    for (name, a, b) in [
        ("discovery", &empty, &open),
        ("item hover", &open, &item),
        ("rewards", &open, &expanded),
        ("reward hover", &expanded, &card),
    ] {
        if a == b {
            failures.push(format!("{name}: unchanged GPU readback"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "installed 95032 enUS and hardware GPU under gpu_run, writes D2R_UI_DUMP_DIR"]
fn installed_95032_chronicle_expanded_category_gpu() {
    use super::model::Group;
    use crate::ui::id;

    fn changed(a: &[u8], b: &[u8], area: Rect) -> bool {
        (area.y.max(0.).ceil() as u32..area.bottom().min(H as f32) as u32).any(|y| {
            (area.x.max(0.).ceil() as u32..area.right().min(W as f32) as u32).any(|x| {
                let i = ((y * W + x) * 4) as usize;
                a[i..i + 3] != b[i..i + 3]
            })
        })
    }

    let dir = std::path::PathBuf::from(std::env::var_os("D2R_UI_DUMP_DIR").expect("set D2R_UI_DUMP_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    d2r_assets::gamefiles::require();
    let assets = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
    let entries = catalog::load(&assets).unwrap();
    // Predict the first installed Armor child independently of the hit test.
    let category = entries.iter()
        .filter(|e| e.key.kind == Kind::Unique && e.group == Group::Armor)
        .flat_map(|e| e.categories()).next().unwrap();
    let filter = Filter {
        group: Some(Group::Armor), category: Some(category.to_owned()), ..Default::default()
    };
    let mut progress = Progress::default();
    let cards = model::matching(&entries, &progress, &filter);
    let first = cards[0];
    let source = catalog::source_name(3060).expect("installed discovery source");
    for (i, card) in cards.iter().take(6).step_by(2).enumerate() {
        progress.found.insert(card.key, Found {
            minutes: 29_000_000 + i as u32 * 1501, source: source.clone(),
        });
    }
    eprintln!("Armor child={category:?} cards={} first={:?} {:?}", cards.len(), first.key, first.name);
    let layout = Tree::load(&assets, "chroniclebaselistpanelhd.json").unwrap();
    let child = |parent: &str, name: &str| {
        &layout.nodes[layout.index_in(layout.index(parent).unwrap(), name).unwrap()]
    };
    let button = child("SubCategoryContainerWidget", "CategoryButton");
    let title = child("ItemSlotBackground_Unlocked", "ItemSlotText");
    let row = assets.sheet(button.str("filename").unwrap()).unwrap();
    let thumb = assets.sheet(layout.get("TypeScrollController").unwrap().str("barFilepath").unwrap()).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let mut panel = ChroniclePanel::default();
    panel.open();
    let idle = Input::default();
    let (view, bar, toggle, step, target, items) = {
        let ui = Ui::new(&assets, &mut fonts, &idle, &mut state, W, H);
        let rect = |name| tree::rect(&ui, layout.get(name).unwrap(), [0.; 2]);
        let view = rect("TabScrollViewContainer");
        let target = tree::rect(&ui, button, [0.; 2]).intersect(&view);
        (view, rect("TypeScrollBarBackground"), rect("CategoryExpandButton").center(),
            rect("CategoryTabTemplate").h, target, rect("ItemScrollViewContainer"))
    };
    let (device, queue) = hardware_device();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let backdrop = [32u8, 30, 28, 255].repeat((W * H) as usize);
    let mut capture = |name: &str, cursor, wheel, click, offset, selected| {
        // Capture at rest so hover cannot masquerade as the selected highlight.
        let input = Input { cursor, wheel, pressed: click, released: click, ..Input::default() };
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, W, H);
        assert_eq!(panel.draw(&mut ui, &progress, false, 3), None);
        drop(ui);
        let mut ui = Ui::new(&assets, &mut fonts, &idle, &mut state, W, H);
        assert_eq!(panel.draw(&mut ui, &progress, false, 3), None);
        assert!(panel.is_open() && ui.consumed);
        assert_eq!(ui.st.scroll.get(&id(&["chronicle/groups"])).copied().unwrap_or_default(), offset);
        assert_eq!(ui.st.scroll.get(&id(&["chronicle/items"])).copied().unwrap_or_default(), 0.);
        let mut thumb_y = None;
        let mut clipped = false;
        for q in &ui.list.quads {
            let Tex::Sheet(s) = &q.tex else { continue };
            let [x, y, w, h] = q.dst;
            let dst = Rect::new(x, y, w, h);
            if std::sync::Arc::ptr_eq(s, &thumb) && bar.contains(dst.center()) {
                thumb_y = Some(y);
            }
            if std::sync::Arc::ptr_eq(s, &row) {
                assert_eq!(dst.intersect(&view), dst, "{name}: child outside category viewport");
                clipped |= dst.bottom() == view.bottom() && h < ui.px(row.h as f32);
            }
        }
        if offset == 0. {
            assert!(clipped, "missing partially visible child");
        }
        if selected {
            let actual = std::mem::take(&mut ui.list.quads);
            let area = tree::rect(&ui, title, [0.; 2]);
            let mut style = title.style("style");
            let width = ui.text_width(&first.name, &style);
            if width > area.w {
                style.size *= area.w / width;
            }
            ui.text(&first.name, &style, area);
            let glyphs = |qs: &[crate::draw::Quad]| qs.iter()
                .filter(|q| matches!(&q.tex, Tex::Glyphs))
                .map(|q| [q.src, q.dst, q.tint]).collect::<Vec<_>>();
            let expected = glyphs(&ui.list.quads);
            assert!(!expected.is_empty());
            assert!(glyphs(&actual).windows(expected.len()).any(|w| w == expected.as_slice()),
                "first filtered card mismatch: {}", first.name);
            ui.list.quads = actual;
        }
        let (list, _, _) = ui.finish();
        let pixels = renderer.composite_rgba(&device, &queue, &backdrop, W, H, &list, &fonts.atlas).unwrap();
        let path = dir.join(format!("chronicle-category-{name}-gpu.png"));
        write_png(&path, &pixels);
        eprintln!("{path:?} scroll={offset} thumb={thumb_y:?} clipped={clipped}");
        (pixels, thumb_y.expect("category scrollbar thumb"))
    };

    let (expanded, top) = capture("expanded", toggle, 0, true, 0., false);
    let (scrolled, moved) = capture("scrolled", view.center(), -1, false, step, false);
    let (selected, held) = capture("selected", target.center(), 0, true, step, true);
    assert!(moved > top && held == moved);
    assert!(changed(&expanded, &scrolled, bar), "thumb did not move on GPU");
    assert!(changed(&expanded, &scrolled, view), "category list did not scroll");
    assert!(!changed(&expanded, &scrolled, items), "wheel changed the item viewport");
    assert!(changed(&scrolled, &selected, target), "selection highlight missing");
    assert!(changed(&scrolled, &selected, items), "filtered cards unchanged");
}
