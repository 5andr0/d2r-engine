//! Full Gameplay panel with installed sprites and fonts, isolated from user settings.
use super::{Action, GAMEPLAY, Host, Options, Page, Support, draw, page, page_rows, panel_rect, store, tab_count};
use super::{KEYS, carousel_parts, command_name};
use crate::assets::{Assets, GameReader};
use crate::bindings::{COMMANDS, Input as Binding, KeyRow, key_rows_for};
use crate::draw::{Rect, Tex};
use crate::gpu::Renderer;
use crate::jsonc::{num, rect_of};
use crate::text::Fonts;
use crate::ui::{Input, Ui, UiState, id};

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

#[test]
#[ignore = "installed game files and a hardware GPU under gpu_run, writes D2R_UI_DUMP_DIR"]
fn installed_show_item_level_gpu() {
    let dir = std::path::PathBuf::from(std::env::var_os("D2R_UI_DUMP_DIR").expect("set D2R_UI_DUMP_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    d2r_assets::gamefiles::require();
    let assets = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let mut options = Options::in_memory();
    options.set_host(Host {
        name: "test",
        option: |_| Support::Applies,
        command: |_| Support::Applies,
        keys: None,
    });
    options.begin_edit();
    options.tab = (0..tab_count(&assets))
        .find(|&i| page(&assets, i) == Page::Gameplay)
        .expect("Gameplay tab");
    let key = store::gameplay::ids::SHOW_ITEM_LEVEL;
    let idle = Input {
        cursor: [-1., -1.],
        dt: 1. / 60.,
        ..Default::default()
    };
    let (cursor, label_rect, sheet, offset) = {
        let ui = Ui::new(&assets, &mut fonts, &idle, &mut state, W, H);
        let rows = page_rows(&ui, &options, GAMEPLAY);
        let index = rows
            .iter()
            .position(|(name, _)| name == "Row ShowItemLevel")
            .expect("listed item level row");
        let widgets = &rows[index].1;
        let label = &widgets.iter().find(|(kind, _, _)| kind == "TextBoxWidget").unwrap().2;
        assert_eq!(assets.text(label["text"].as_str().unwrap()), "Show Item Level");
        let toggle = &widgets
            .iter()
            .find(|(kind, _, f)| kind == "ToggleButtonWidget" && f["optionId"] == key)
            .unwrap()
            .2;
        let sheet = assets
            .sheet(toggle["filename"].as_str().unwrap())
            .expect("installed checkbox");
        let panel = panel_rect(&ui);
        let h = ui.px(num(Some(&assets.var("OptionsTableRowHeight"))).unwrap());
        let column = |key: &str| ui.px(num(assets.var(key).get("width")).unwrap());
        let c1 = column("OptionsTableColumn1");
        let x = panel.x + c1 + column("OptionsTableColumn2") * 0.5;
        let center = (index as f32 + 0.5) * h;
        let offset = (center - panel.h * 0.5).clamp(0., (rows.len() as f32 * h - panel.h).max(0.));
        let y = panel.y + center - offset;
        assert!(panel.contains([x, y]));
        ([x, y], Rect::new(panel.x, y - h * 0.5, c1, h), sheet, offset)
    };
    state
        .scroll
        .insert(id(&[&format!("options/{GAMEPLAY}/scroll")]), offset);
    let (arrow, reveal_offset, reveal_rect) = {
        let ui = Ui::new(&assets, &mut fonts, &idle, &mut state, W, H);
        let rows = page_rows(&ui, &options, GAMEPLAY);
        let index = rows
            .iter()
            .position(|r| r.0 == "Row UnfilteredItemNameDisplayMode")
            .unwrap();
        let widgets = &rows[index].1;
        assert_eq!(widgets[0].2["text"], "@CfgShowItemsUnfiltered");
        let f = &widgets[1].2;
        assert_eq!(f["optionId"], store::gameplay::ids::UNFILTERED_ITEM_LABEL_DISPLAY);
        let panel = panel_rect(&ui);
        let h = ui.px(num(Some(&assets.var("OptionsTableRowHeight"))).unwrap());
        let column = |key: &str| ui.px(num(assets.var(key).get("width")).unwrap());
        let width = ui.px(rect_of(f.get("rect")).w);
        let arrow = ui.sheet_px(&carousel_parts(&ui, f).left)[0];
        let x = panel.x + column("OptionsTableColumn1") + column("OptionsTableColumn2") * 0.5;
        let center = (index as f32 + 0.5) * h;
        let off = (center - panel.h * 0.5).clamp(0., (rows.len() as f32 * h - panel.h).max(0.));
        let y = panel.y + center - off;
        (
            [x + (width - arrow) * 0.5, y],
            off,
            Rect::new(x - width * 0.5, y - h * 0.5, width, h),
        )
    };
    let controls = {
        let ui = Ui::new(&assets, &mut fonts, &idle, &mut state, W, H);
        let panel = panel_rect(&ui);
        let list = rect_of(assets.fields(KEYS, "BindingsList").get("rect"));
        let template = rect_of(assets.fields(KEYS, "Template").get("rect"));
        let cell = rect_of(assets.fields(KEYS, "PrimaryKeyButton").get("rect"));
        let wrapper = rect_of(assets.fields(KEYS, "BindingNameWrapper").get("rect"));
        let rows = key_rows_for(true);
        let h = ui.px(template.h);
        let view_h = ui.px(list.h);
        [("loot_filter", 0x78), ("show_items_unfiltered", 0xdc)].map(|(name, vk)| {
            let ci = COMMANDS.iter().position(|c| c.id == name).unwrap();
            let row = KeyRow::Cmd(ci);
            assert_eq!(rows.iter().filter(|&&r| r == row).count(), 1);
            let index = rows.iter().position(|r| *r == row).unwrap();
            let label = command_name(&ui, ci);
            assert!(!label.trim().is_empty());
            eprintln!("{name}: {label}");
            let off = ((index as f32 + 0.5) * h - view_h * 0.5).clamp(0., (rows.len() as f32 * h - view_h).max(0.));
            let y = panel.y + ui.px(list.y) + index as f32 * h - off;
            let x = panel.x + ui.px(list.x);
            let button = Rect::new(x + ui.px(cell.x), y, ui.px(cell.w), ui.px(cell.h));
            let label = Rect::new(x + ui.px(wrapper.x), y, ui.px(wrapper.w), ui.px(cell.h));
            (name, ci, Binding::Key(vk), off, button, label)
        })
    };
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
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let backdrop = [32u8, 30, 28, 255].repeat((W * H) as usize);
    let mut capture =
        |name: &str, options: &mut Options, state: &mut UiState, click: Option<[f32; 2]>, binding: Option<Binding>| {
            if let Some(click) = click {
                for down in [true, false] {
                    let input = Input {
                        cursor: click,
                        down,
                        pressed: down,
                        released: !down,
                        ..idle.clone()
                    };
                    let mut ui = Ui::new(&assets, &mut fonts, &input, state, W, H);
                    assert_eq!(draw(&mut ui, options, &[]), Action::None);
                    let _ = ui.finish();
                }
            }
            if let Some(key) = binding {
                assert!(options.capturing(), "{name}: primary cell did not start capture");
                options.capture_key(key);
                assert!(!options.capturing());
            }
            let mut ui = Ui::new(&assets, &mut fonts, &idle, state, W, H);
            assert_eq!(draw(&mut ui, options, &[]), Action::None);
            let (list, _, _) = ui.finish();
            let pixels = renderer
                .composite_rgba(&device, &queue, &backdrop, W, H, &list, &fonts.atlas)
                .unwrap();
            let path = dir.join(format!("settings-{name}-gpu.png"));
            let file = std::fs::File::create(&path).unwrap();
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), W, H);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&pixels).unwrap();
            writer.finish().unwrap();
            assert!(pixels != backdrop, "empty frame {name}");
            eprintln!("{path:?} click={click:?} missing={:?}", assets.missing.borrow());
            (pixels, list)
        };
    let mut crops = Vec::new();
    let mut failures = Vec::new();
    for (name, expected) in [("default-on", true), ("off", false), ("on", true)] {
        let click = (!crops.is_empty()).then_some(cursor);
        let (pixels, list) = capture(
            &format!("show-item-level-{name}"),
            &mut options,
            &mut state,
            click,
            None,
        );
        let value = options.store.read().unwrap().get_bool(key);
        let frame = sheet.frame_rect(if expected { 4 } else { 0 });
        let mut glyphs = false;
        let mut checkbox = false;
        for q in &list.quads {
            let [x, y, w, h] = q.dst;
            let rect = Rect::new(x, y, w, h);
            match &q.tex {
                Tex::Glyphs if label_rect.contains(rect.center()) => glyphs = true,
                Tex::Sheet(s) if std::sync::Arc::ptr_eq(s, &sheet) && rect.contains(cursor) => {
                    checkbox = (q.src[0] - frame[0] as f32).abs() < 0.5 && (q.src[1] - frame[1] as f32).abs() < 0.5;
                }
                _ => {}
            }
        }
        eprintln!(
            "{name} center={cursor:?} value={value} glyphs={glyphs} checkbox={checkbox} missing={:?}",
            assets.missing.borrow()
        );
        if value != expected || !glyphs || !checkbox {
            failures.push(format!(
                "{name}: value={value}, glyphs={glyphs}, expected sprite={checkbox}"
            ));
        }
        // Compare only the checkbox, since Apply and Discard also change when the edit is dirty.
        let mut crop = Vec::new();
        let [cx, cy] = cursor.map(|x| x.round() as usize);
        let half = (label_rect.h * 0.5).floor() as usize;
        for y in cy - half..cy + half {
            let mid = (y * W as usize + cx) * 4;
            crop.extend_from_slice(&pixels[mid - half * 4..mid + half * 4]);
        }
        crops.push(crop);
    }
    if crops[0] == crops[1] || crops[0] != crops[2] {
        failures.push("rendered checkbox must change and return to its initial pixels".to_owned());
    }
    let has_text = |list: &crate::draw::DrawList, area: Rect| {
        list.quads.iter().any(|q| {
            let [x, y, w, h] = q.dst;
            matches!(&q.tex, Tex::Glyphs) && area.contains(Rect::new(x, y, w, h).center())
        })
    };
    state
        .scroll
        .insert(id(&[&format!("options/{GAMEPLAY}/scroll")]), reveal_offset);
    for expected in ["toggle", "timed"] {
        let (_, list) = capture(
            &format!("unfiltered-{expected}"),
            &mut options,
            &mut state,
            Some(arrow),
            None,
        );
        let s = options.store.read().unwrap();
        if s.get(store::gameplay::ids::UNFILTERED_ITEM_LABEL_DISPLAY) != expected
            || s.get(store::gameplay::ids::ITEM_LABEL_DISPLAY) != "hold"
            || !has_text(&list, reveal_rect)
        {
            failures.push(format!("unfiltered carousel: expected {expected} only on reveal"));
        }
    }
    options.tab = (0..tab_count(&assets))
        .find(|&i| page(&assets, i) == Page::KeyBindings)
        .expect("Controls tab");
    for (name, ci, input, off, button, label) in controls {
        state.scroll.insert(id(&["options/keys/scroll"]), off);
        let (_, list) = capture(
            &format!("controls-{name}"),
            &mut options,
            &mut state,
            Some(button.center()),
            Some(input),
        );
        if options.edit.get(ci, 0) != Some(input) || !has_text(&list, label) || !has_text(&list, button) {
            failures.push(format!("Controls: missing label, key or capture for {name}"));
        }
    }
    options.apply();
    options.reload();
    assert!(options.last_error.is_none());
    for (name, ci, input, ..) in controls {
        assert_eq!(options.bindings().get(ci, 0), Some(input), "{name} reload");
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
#[ignore = "installed game files and a hardware GPU under gpu_run, writes D2R_UI_DUMP_DIR"]
fn installed_video_quality_rows_gpu() {
    use super::VIDEO;
    let dir = std::path::PathBuf::from(std::env::var_os("D2R_UI_DUMP_DIR").expect("set D2R_UI_DUMP_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    d2r_assets::gamefiles::require();
    let assets = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let mut options = Options::in_memory();
    options.set_host(Host {
        name: "the client",
        option: |id| match id {
            "video.texture_anisotropy"
            | "video.texture_quality"
            | "video.character_detail"
            | "video.environment_detail"
            | "video.transparency_quality"
            | "video.vfx_quality" => Support::NextStart,
            _ => Support::Applies,
        },
        command: |_| Support::Applies,
        keys: None,
    });
    options.begin_edit();
    options.tab = (0..tab_count(&assets))
        .find(|&i| page(&assets, i) == Page::Video)
        .expect("Video tab");
    let idle = Input {
        cursor: [-1., -1.],
        dt: 1. / 60.,
        ..Default::default()
    };
    let mut locate_row = |state: &mut UiState, row_name: &str, option_id: &str| {
        let ui = Ui::new(&assets, &mut fonts, &idle, state, W, H);
        let rows = page_rows(&ui, &options, VIDEO);
        let index = rows
            .iter()
            .position(|(name, _)| name == row_name)
            .unwrap_or_else(|| panic!("missing {row_name} in Video page"));
        let widgets = &rows[index].1;
        let label = assets.text(widgets[0].2["text"].as_str().unwrap());
        let carousel = &widgets[1].2;
        assert_eq!(carousel["optionId"], option_id);
        let panel = panel_rect(&ui);
        let h = ui.px(num(Some(&assets.var("OptionsTableRowHeight"))).unwrap());
        let column = |key: &str| ui.px(num(assets.var(key).get("width")).unwrap());
        let width = ui.px(rect_of(carousel.get("rect")).w);
        let arrow = ui.sheet_px(&carousel_parts(&ui, carousel).left)[0];
        let x_left = panel.x + column("OptionsTableColumn1") + (column("OptionsTableColumn2") - width + arrow) * 0.5;
        let center = (index as f32 + 0.5) * h;
        let offset = (center - panel.h * 0.5).clamp(0., (rows.len() as f32 * h - panel.h).max(0.));
        let y = panel.y + center - offset;
        assert!(panel.contains([x_left, y]));
        (label, [x_left, y], offset)
    };
    let (aniso_label, aniso_left, aniso_offset) =
        locate_row(&mut state, "Row TextureAnisotropy", store::video::ids::TEXTURE_ANISOTROPY);
    assert_eq!(aniso_label, "Anisotropic Filtering");
    let (vfx_light_label, vfx_light_left, vfx_light_offset) =
        locate_row(&mut state, "Row VfxLightingQuality", store::video::ids::VFX_LIGHTING_QUALITY);
    assert_eq!(vfx_light_label, "VFX Lighting Quality");

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .expect("headless graphics adapter");
    let info = adapter.get_info();
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    let (device, queue) = block_on(adapter.request_device(&Default::default())).unwrap();
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    let backdrop = [32u8, 30, 28, 255].repeat((W * H) as usize);

    let mut capture = |name: &str, options: &mut Options, state: &mut UiState, click: Option<[f32; 2]>| {
        if let Some(click) = click {
            for down in [true, false] {
                let input = Input {
                    cursor: click,
                    down,
                    pressed: down,
                    released: !down,
                    ..idle.clone()
                };
                let mut ui = Ui::new(&assets, &mut fonts, &input, state, W, H);
                assert_eq!(draw(&mut ui, options, &[]), Action::None);
                let _ = ui.finish();
            }
        }
        let mut ui = Ui::new(&assets, &mut fonts, &idle, state, W, H);
        assert_eq!(draw(&mut ui, options, &[]), Action::None);
        let (list, _, _) = ui.finish();
        let pixels = renderer
            .composite_rgba(&device, &queue, &backdrop, W, H, &list, &fonts.atlas)
            .unwrap();
        let path = dir.join(format!("video-{name}-gpu.png"));
        let file = std::fs::File::create(&path).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), W, H);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        assert!(pixels != backdrop, "empty frame {name}");
        eprintln!("{path:?} missing={:?}", assets.missing.borrow());
        pixels
    };

    state.scroll.insert(id(&[&format!("options/{VIDEO}/scroll")]), aniso_offset);
    let p_aniso_16 = capture("anisotropy-16x", &mut options, &mut state, None);
    assert_eq!(options.store.read().unwrap().get(store::video::ids::TEXTURE_ANISOTROPY), "16x");
    let p_aniso_8 = capture("anisotropy-8x", &mut options, &mut state, Some(aniso_left));
    assert_eq!(options.store.read().unwrap().get(store::video::ids::TEXTURE_ANISOTROPY), "8x");
    assert_ne!(p_aniso_16, p_aniso_8, "clicking Anisotropic Filtering must visibly update the rendered frame");

    state.scroll.insert(id(&[&format!("options/{VIDEO}/scroll")]), vfx_light_offset);
    let p_vfx_ultra = capture("vfx-lighting-ultra", &mut options, &mut state, None);
    assert_eq!(options.store.read().unwrap().get(store::video::ids::VFX_LIGHTING_QUALITY), "ultra");
    let p_vfx_high = capture("vfx-lighting-high", &mut options, &mut state, Some(vfx_light_left));
    assert_eq!(options.store.read().unwrap().get(store::video::ids::VFX_LIGHTING_QUALITY), "high");
    assert_ne!(p_vfx_ultra, p_vfx_high, "clicking VFX Lighting Quality must visibly update the rendered frame");
}
