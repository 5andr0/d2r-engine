//! Offline installed UI check. Run the ignored test with the gpu feature under the GPU lock.
use super::{CharacterSelect, tests};
use crate::draw::{self, DrawList, Rect, Tex};
use crate::frontend::chat::{self, Chat, ChatLine, ChatView};
use crate::frontend::{Layouts, testing, tree};
use crate::gpu::Renderer;
use crate::text::{HAlign, PX_PER_POINT, Style, VAlign};
use crate::ui::{Ui, UiState};
use ab_glyph::Font;

const W: u32 = 1920;
const H: u32 = 1080;
type Color = [f32; 4];

fn rgb(hex: u32) -> Color {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b, 255].map(|v| f32::from(v) / 255.)
}

// Specify visible text, row breaks and tints independently of the colour parser and word wrapper.
// Use the installed font's own advances, glyphs and shadow at the layout's point size.
fn reference(ui: &mut Ui<'_>, view: Rect, area: Rect, style: Style, rows: &[&[(&str, Color)]]) -> DrawList {
    let font = ui.assets.font(style.face).unwrap();
    let name = ui.assets.font_name(style.face);
    assert_eq!(name, style.face.name());
    eprintln!("{name} {} pt, {}, view {view:?}", style.size, crate::assets::font_file(name).unwrap());
    let mut list = DrawList::new();
    list.push_clip(view);
    for (i, row) in rows.iter().enumerate() {
        let width: f32 = row.iter().map(|(s, _)| ui.text_width(s, &style)).sum();
        assert!(width <= area.w, "row {i} too wide: {row:?}");
        let mut x = match style.h {
            HAlign::Center => area.x + (area.w - width) / 2.,
            HAlign::Left => area.x,
            HAlign::Right => panic!("unexpected right alignment"),
        };
        let y = area.y + area.h * i as f32;
        eprintln!("row {i} at {x:.1},{y:.1} width {width:.1}: {row:?}");
        for &(s, tint) in *row {
            let count = s.chars().filter(|c| !c.is_whitespace()).count();
            assert!(s.chars().all(|c| font.glyph_id(c).0 != 0), "missing glyph in {s:?}");
            let before = list.quads.len();
            let span = style.align(HAlign::Left, style.v).color(tint);
            let rect = Rect::new(x, y, ui.text_width(s, &span), area.h);
            x += ui.fonts.draw(&mut list, s, &span, rect, ui.scale);
            let copies = if style.shadow.is_some_and(|(c, _)| c[3] > 0.) { 2 } else { 1 };
            assert_eq!(list.quads.len() - before, count * copies, "clipped or missing glyph in {s:?}");
        }
    }
    list
}

fn motd(ui: &mut Ui<'_>, layouts: &Layouts) -> (Rect, DrawList) {
    let mut screen = CharacterSelect { motd: tests::SYNTHETIC_MOTD.into(), ..Default::default() };
    assert_eq!(screen.draw(ui, layouts, &tests::rows(), false, &[]), None);
    let view = tree::rect(ui, layouts.ribbon.get("MotDScrollView").unwrap(), [0.; 2]);
    let body = layouts.ribbon.get("MotDBodyText").unwrap();
    let style = body.style("style");
    assert_eq!(style.h, HAlign::Center);
    let mut area = tree::rect(ui, body, [0.; 2]);
    area.h = ui.px(style.size * PX_PER_POINT * 1.2 * style.leading);
    let white = [1.; 4];
    let expected = reference(
        ui,
        view,
        area,
        style.align(HAlign::Center, VAlign::Center),
        &[
            &[("Welcome ", rgb(0xff0000)), ("to ", rgb(0xff9933)), ("the ", rgb(0x00ccff)), ("Moonlit Market", rgb(0xff66ff))],
            &[("Preview ", rgb(0x00cc00)), ("Build 3.14.2.6.5-TEST", rgb(0x9999ff))],
            &[],
            &[("There are 6 players taking part in 2", white)],
            &[("games in the Moonlit Market area.", white)],
            &[("Across all realms, 9 players share 3", white)],
            &[("games and 12 open chat channels.", white)],
        ],
    );
    (view, expected)
}

fn lobby(ui: &mut Ui<'_>, layouts: &Layouts) -> (Rect, DrawList) {
    let lines = [
        ChatLine::Info("|c0000CCFFEastern-Watchtower-Checkpoint Western-Watchtower-Checkpoint".into()),
        ChatLine::Talk {
            who: "Ivy".into(),
            // Unknown U must leave the middle of "Plum" purple.
            text: "ÿc6Ink ÿc7Gold ÿc:Pine ÿc;PlÿcUum ÿc<Leaf |c00FF9933Sun |rPlain".into(),
        },
        ChatLine::WhisperFrom { who: "Ivy".into(), text: "|c00FF66FFDusk |rMist".into() },
    ];
    let chat = ChatView { lines: &lines, channel: "Lobby", ..Default::default() };
    let t = &layouts.chat;
    assert_eq!(Chat::default().draw(ui, t, &chat, true), None);
    let view = tree::rect(ui, t.get("ListContainer").unwrap(), [0.; 2]);
    let tpl = t.index("ChatEntryTemplate").unwrap();
    let mut area = tree::rect(ui, &t.nodes[tpl], [0.; 2]);
    let message = &t.nodes[t.index_in(tpl, "MessageText").unwrap()];
    let style = chat::chat_style(ui, message.style("text/style"));
    assert_eq!(style.h, HAlign::Left);
    // Talk's |r restores the installed MessageText colour. The MOTD uses an explicit |c00FFFFFF.
    let talk_base = crate::jsonc::color_of(message.fields["text/style"].get("fontColor")).expect("MessageText fontColor");
    let gold = crate::style::color(ui.assets, "FontColorGold");
    let gray = crate::style::color(ui.assets, "FontColorLightGray");
    let whisper = format!("Ivy{}", ui.assets.text("@chatmsg1"));
    let rows: &[&[(&str, Color)]] = &[
        &[("Eastern-Watchtower-Checkpoint", rgb(0x00ccff))],
        &[("Western-Watchtower-Checkpoint", rgb(0x00ccff))],
        &[
            ("<Ivy> ", gold),
            ("Ink ", rgb(0)),
            ("Gold ", rgb(0xd0c27d)),
            ("Pine ", rgb(0x008000)),
            ("Plum ", rgb(0xae00ff)),
            ("Leaf ", rgb(0x00c800)),
            ("Sun ", rgb(0xff9933)),
            ("Plain", talk_base),
        ],
        &[(&whisper, gray), ("Dusk ", rgb(0xff66ff)), ("Mist", gray)],
    ];
    area.y = view.bottom() - area.h * rows.len() as f32;
    (view, reference(ui, view, area, style, rows))
}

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
fn installed_realm_colors_gpu_dump() {
    let dir = std::path::PathBuf::from(std::env::var_os("D2R_UI_DUMP_DIR").expect("set D2R_UI_DUMP_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    d2r_assets::gamefiles::require();
    let (assets, mut fonts) = testing::installed();
    let layouts = Layouts::load(&assets).expect("installed frontend layouts");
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
    let mut failures = Vec::new();
    for (name, select) in [("select-motd-pvpgn-gpu.png", true), ("realm-chat-colors-gpu.png", false)] {
        let mut state = UiState::default();
        let input = testing::idle();
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, W, H);
        let (view, expected) = if select { motd(&mut ui, &layouts) } else { lobby(&mut ui, &layouts) };
        let mut list = ui.finish().0;
        let mut render =
            |list: &DrawList| renderer.composite_rgba(&device, &queue, &backdrop, W, H, list, &fonts.atlas).unwrap();
        let pixels = render(&list);
        let path = dir.join(name);
        let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&path).unwrap()), W, H);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&pixels).unwrap();

        // Remove only the body/history glyphs. This preserves the installed panel art under
        // antialiased edges and in the empty row. Compare every glyph, including black on dark.
        let mut glyphs = Vec::new();
        list.quads.retain(|q| {
            let [x, y, w, h] = q.dst;
            if matches!(q.tex, Tex::Glyphs) && view.contains([x + w / 2., y + h / 2.]) {
                glyphs.push((q.src, q.dst, q.tint));
                return false;
            }
            true
        });
        let wanted: Vec<_> = expected.quads.iter().map(|q| (q.src, q.dst, q.tint)).collect();
        if glyphs != wanted {
            let first = glyphs.iter().zip(&wanted).take_while(|(a, b)| a == b).count();
            failures.push(format!(
                "{name}: first differing glyph quad {first}, got {:?}, expected {:?}",
                glyphs.get(first),
                wanted.get(first)
            ));
        }
        let mut reference = render(&list);
        draw::raster_straight_rgba(&expected, &fonts.atlas, &mut reference, W, H);
        // Pixel-snapped atlas quads sample texel centres. Allow UNORM blend rounding and
        // exclude the clip boundary where a fractional scissor can cut through a pixel.
        let mut mismatches = 0;
        for y in view.y.ceil() as usize..view.bottom().floor() as usize {
            for x in view.x.ceil() as usize..view.right().floor() as usize {
                let i = (y * W as usize + x) * 4;
                if (i..i + 3).any(|j| pixels[j].abs_diff(reference[j]) > 4) {
                    if mismatches == 0 {
                        failures.push(format!(
                            "{name}: first mismatch at {x},{y}, got {:?}, expected {:?}",
                            &pixels[i..i + 3],
                            &reference[i..i + 3]
                        ));
                    }
                    mismatches += 1;
                }
            }
        }
        eprintln!("{}: {} glyph quads, {mismatches} mismatched pixels", path.display(), glyphs.len());
    }
    assert!(renderer.refused.is_empty(), "{:?}", renderer.refused);
    assert!(!fonts.atlas.full);
    assert!(
        assets.missing.borrow().iter().all(|m| !m.starts_with("font ") && !m.contains("sprite")),
        "{:?}",
        assets.missing.borrow()
    );
    assert!(failures.is_empty(), "{failures:#?}");
}
