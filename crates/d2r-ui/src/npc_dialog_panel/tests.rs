use super::*;
use crate::jsonc::parse;

/// Tiny synthetic profile: only the names the synthetic layouts use (authored values, not installed ones).
fn profile() -> Profile {
    Profile::from_value(parse(r#"{
        "Size": 20,
        "Gold": { "r": 200, "g": 100, "b": 0, "a": 255 },
        "White": { "r": 250, "g": 250, "b": 250, "a": 255 },
        "Blue": { "r": 0, "g": 0, "b": 250, "a": 255 },
        "Offset": -300,
        "Speech": { "fontFace": "Formal", "pointSize": 18, "alignment": { "h": "left" } },
    }"#).unwrap())
}

/// Synthetic dialog of the installed file's shape (names and widget types; numbers are authored).
const DIALOG: &str = r#"{
    "type": "NpcDialogPanel", "name": "NpcDialogPanel",
    "fields": { "verticalOffset": 7, "rect": { "x": 1, "y": 2 }, "padding": { "left": 3, "top": 4, "right": 5, "bottom": 6 },
        "listEntryPadding": { "x": 0, "y": 9 }, "listStyle": { "pointSize": "$Size", "alignment": { "h": "center" } } },
    "children": [
        { "type": "ClickCatcherWidget", "name": "ClickCatcher" },
        { "type": "NineTileImageWidget", "name": "DialogBorder", "fields": { "filename": "Border", "backgroundColor": [0, 0, 0, 0.5], "tileScale": 2 } },
        { "type": "Widget", "name": "Templates", "children": [
            { "type": "TextBoxWidget", "name": "TextTemplate", "fields": { "style": { "fontColor": "$Gold", "pointSize": "$Size" } } },
            { "type": "ListWidget", "name": "ListTemplate", "fields": { "selectionChangedSound": "tick" }, "children": [
                { "type": "HoverListItemWidget", "name": "ItemTemplate", "fields": { "baseColor": "$White", "hoveredColor": "$Blue" } } ] } ] }
    ]
}"#;

/// Synthetic speech panel of the installed file's shape (numbers are authored).
const SPEECH: &str = r#"{
    "type": "ScrollSpeechPanel", "name": "ScrollSpeechPanel",
    "fields": { "rect": { "x": "$Offset", "y": 10, "width": 600, "height": 200 }, "anchor": { "x": 0.5, "y": 0 }, "scrollStartOffset": -40 },
    "children": [
        { "type": "NineTileImageWidget", "name": "DialogBorder",
          "fields": { "rect": { "x": 0, "y": 0, "width": 600, "height": 220 }, "filename": "Border", "backgroundColor": [0, 0, 0, 0.5] },
          "children": [
            { "type": "ScrollingSpeechWidget", "name": "ScrollSpeechWidget", "fields": { "rect": { "x": 20, "y": 5, "width": 500, "height": 210 }, "scrollRate": -0.5 },
              "children": [ { "type": "TextBoxWidget", "name": "ScrollingText", "fields": { "rect": { "x": 0, "y": 210, "width": 500, "height": 900 }, "style": "$Speech" } } ] },
            { "type": "ImageWidget", "name": "ScrollBarBackground", "fields": { "anchor": { "x": 1.0 } }, "children": [
                { "type": "ScrollControllerWidget", "name": "ScrollController",
                  "fields": { "rect": { "x": -30, "y": 20, "width": 20, "height": 180 }, "upArrowFilepath": "Up", "downArrowFilepath": "Down",
                    "barFilepath": "Bar", "wheelScrollAmount": 12, "buttonScrollAmount": 60 } } ] } ] }
    ]
}"#;

#[test]
fn synthetic_dialog_layout_reads_the_installed_widgets() {
    let l = DialogLayout::from_tree(&parse(DIALOG).unwrap(), &profile()).unwrap();
    assert_eq!((l.rect, l.vertical_offset), (LRect { x: 1., y: 2., w: 0., h: 0. }, 7.));
    assert_eq!((l.padding, l.entry_gap), ([3., 4., 5., 6.], 9.));
    assert_eq!((l.list.size, l.list.h), (20., HAlign::Center));
    assert_eq!((l.base, l.hovered), ([250. / 255., 250. / 255., 250. / 255., 1.], [0., 0., 250. / 255., 1.]));
    assert_eq!((l.title.color, l.title.size), ([200. / 255., 100. / 255., 0., 1.], 20.));
    assert_eq!(l.border, Border { sheet: "Border".into(), background: [0., 0., 0., 0.5], tile_scale: 2. });
    assert_eq!(l.hover_sound.as_deref(), Some("tick"));
    // another panel type, or a missing widget, is an error (the presenter then draws nothing)
    assert!(DialogLayout::from_tree(&parse(SPEECH).unwrap(), &profile()).is_err());
    let no_items = DIALOG.replace("\"ItemTemplate\"", "\"Other\"");
    assert!(DialogLayout::from_tree(&parse(&no_items).unwrap(), &profile()).unwrap_err().contains("ItemTemplate"));
}

#[test]
fn synthetic_speech_layout_reads_the_installed_widgets() {
    let l = SpeechLayout::from_tree(&parse(SPEECH).unwrap(), &profile()).unwrap();
    assert_eq!((l.anchor, l.rect), ([0.5, 0.], LRect { x: -300., y: 10., w: 600., h: 200. }));
    assert_eq!((l.border_rect, l.view), (LRect { x: 0., y: 0., w: 600., h: 220. }, LRect { x: 20., y: 5., w: 500., h: 210. }));
    assert_eq!((l.text_y, l.text_w, l.style.size, l.style.h), (210., 500., 18., HAlign::Left));
    assert_eq!((l.scroll_start_offset, l.scroll_rate), (-40., -0.5));
    assert_eq!(l.controller, LRect { x: -30., y: 20., w: 20., h: 180. });
    let p = &l.parts;
    assert_eq!((p.up.as_str(), p.down.as_str(), p.thumb.as_str()), ("Up", "Down", "Bar"));
    assert_eq!((p.wheel_amount, p.button_amount, p.button_delay_s), (12., 60., BUTTON_DELAY_S));
    assert!(SpeechLayout::from_tree(&parse(DIALOG).unwrap(), &profile()).is_err());
}

#[test]
fn dialog_geometry_pads_stacks_and_places_over_the_anchor() {
    // two rows of 10 px with a 4 px gap, padding 3 / 4 / 5 / 6
    assert_eq!(dialog_size(50., 2, 10., 4., [3., 4., 5., 6.]), [58., 34.]);
    assert_eq!(dialog_size(50., 0, 10., 4., [3., 4., 5., 6.]), [58., 10.]);
    // centred on x, bottom on y, kept inside the output
    assert_eq!(place_over([100., 100.], [40., 30.], [400., 300.]), Rect::new(80., 70., 40., 30.));
    assert_eq!(place_over([5., 10.], [40., 30.], [400., 300.]), Rect::new(0., 0., 40., 30.));
    assert_eq!(place_over([399., 299.], [40., 30.], [400., 300.]), Rect::new(360., 269., 40., 30.));
    // rows from y 20, 10 px lines with a 4 px gap: each band is 14 px
    assert_eq!(row_at(19.9, 20., 10., 4., 3), None);
    assert_eq!(row_at(20., 20., 10., 4., 3), Some(0));
    assert_eq!(row_at(33.9, 20., 10., 4., 3), Some(0));
    assert_eq!(row_at(34., 20., 10., 4., 3), Some(1));
    assert_eq!(row_at(61., 20., 10., 4., 3), Some(2));
    assert_eq!(row_at(62., 20., 10., 4., 3), None);
}

#[test]
fn speech_rects_follow_the_anchor_border_view_and_bar() {
    let l = SpeechLayout::from_tree(&parse(SPEECH).unwrap(), &profile()).unwrap();
    let (border, view, bar) = speech_rects(&l, |v| v * 0.5, [1920., 1080.]);
    assert_eq!(border, Rect::new(960. - 150., 5., 300., 110.));
    assert_eq!(view, Rect::new(810. + 10., 5. + 2.5, 250., 105.));
    assert_eq!(bar, Rect::new(810. + 300. - 15., 5. + 10., 10., 90.));
}

/// Installed files (skipped without them): the SOURCE values of both layouts.
#[test]
fn installed_npc_dialog_layouts() {
    use crate::assets::GameReader;
    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let d = DialogLayout::load(&assets).unwrap();
    assert_eq!((d.rect, d.vertical_offset), (LRect { x: 400., y: 400., w: 0., h: 0. }, 20.));
    assert_eq!((d.padding, d.entry_gap), ([32., 24., 32., 24.], 10.));
    assert_eq!((d.list.size, d.list.h, d.title.size), (26., HAlign::Center, 26.));
    assert_eq!(d.title.color, [199. / 255., 179. / 255., 119. / 255., 1.]);
    assert_eq!((d.base, d.hovered), ([240. / 255., 240. / 255., 240. / 255., 1.], [110. / 255., 110. / 255., 1., 1.]));
    assert_eq!(d.border, Border { sheet: "PANEL/TooltipBorder/TooltipBorder".into(), background: [0., 0., 0., 0.7], tile_scale: 1. });
    assert_eq!(d.hover_sound.as_deref(), Some("cursor_pass"));
    let s = SpeechLayout::load(&assets).unwrap();
    assert_eq!((s.anchor, s.rect), ([0.5, 0.], LRect { x: -400., y: 50., w: 800., h: 325. }));
    assert_eq!((s.border_rect, s.view), (LRect { x: 0., y: 0., w: 800., h: 345. }, LRect { x: 50., y: 8., w: 700., h: 330. }));
    assert_eq!((s.text_y, s.text_w, s.style.size, s.style.h), (330., 700., 26., HAlign::Left));
    assert_eq!((s.scroll_start_offset, s.scroll_rate), (-80., -0.575));
    assert_eq!(s.controller, LRect { x: -33., y: 28., w: 26., h: 290. });
    assert_eq!((s.parts.wheel_amount, s.parts.button_amount), (30., 150.));
    for sheet in [d.border.sheet.as_str(), s.parts.up.as_str(), s.parts.down.as_str(), s.parts.thumb.as_str()] {
        assert!(assets.sheet(sheet).is_some(), "installed sprite {sheet}");
    }
}

/// Installed files (skipped without them): hover, the hover sound and the speech panel's start scroll through the
/// draw functions.
#[test]
fn installed_dialog_hover_and_speech_start() {
    use crate::assets::GameReader;
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};
    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let (w, h) = (1920, 1080);
    let d = DialogLayout::load(&assets).unwrap();
    let rows = [DialogRow { text: "Talk", enabled: true }, DialogRow { text: "Trade", enabled: false }, DialogRow { text: "Leave", enabled: true }];
    let mut dst = DialogState::default();
    let anchor = [w as f32 * 0.5, h as f32 * 0.5];
    let list_line = fonts.line_height(d.list.face, crate::text::em_px(26., h as f32 / 2160.));
    let mut frame = |cursor: [f32; 2], dst: &mut DialogState| {
        let input = Input { cursor, ..Default::default() };
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, w, h);
        let drawn = draw_dialog(&mut ui, &d, dst, anchor, Some("Akara"), &rows, true).unwrap();
        (drawn, ui.sounds.clone(), ui.scale)
    };
    let (away, sounds, scale) = frame([0., 0.], &mut dst);
    assert_eq!((away.hovered, sounds.len()), (None, 0));
    assert!((away.rect.bottom() - anchor[1]).abs() < 1e-3);
    let line_h = list_line;
    let band = line_h + 10. * scale;
    let row_y = |i: usize| away.rect.y + 24. * scale + band * (i + 1) as f32 + line_h * 0.5;
    let x = anchor[0];
    let (on_leave, sounds, _) = frame([x, row_y(2)], &mut dst);
    assert_eq!((on_leave.hovered, sounds), (Some(2), vec!["cursor_pass".to_string()]));
    let (again, sounds, _) = frame([x, row_y(2)], &mut dst);
    assert_eq!((again.hovered, sounds.len()), (Some(2), 0));
    let (disabled, sounds, _) = frame([x, row_y(1)], &mut dst);
    assert_eq!((disabled.hovered, sounds.len()), (None, 0));

    let s = SpeechLayout::load(&assets).unwrap();
    let text = "Stay a while and listen. ".repeat(40);
    let input = Input::default();
    let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, w, h);
    let drawn = draw_speech(&mut ui, &s, "speech", &text, true);
    let px = ui.scale;
    drop(ui);
    assert_eq!(drawn.rect, Rect::new(960. - 400. * px, 50. * px, 800. * px, 345. * px));
    assert!(!drawn.over_bar);
    // The retained reading position is `scrollStartOffset` in layout units.
    assert_eq!(state.scroll.get(&id(&["speech"])), Some(&80.));
}

#[test]
fn installed_speech_resize_keeps_the_reading_position_and_click_regions() {
    use crate::assets::{Files, GameReader};
    use crate::draw::{DrawList, Tex};
    use crate::text::Fonts;
    use crate::ui::{Input, LAYOUT_HEIGHT, UiState};

    let reader = GameReader::new().expect("the installed game files");
    let raw = reader.read("data/local/lng/strings/vo.json").unwrap();
    let raw = std::str::from_utf8(&raw)
        .unwrap()
        .trim_start_matches('\u{feff}');
    let captions: Vec<Value> = serde_json::from_str(raw).unwrap();
    let (key, caption) = captions
        .iter()
        .filter_map(|r| {
            let key = r.get("Key")?.as_str()?;
            let text = r.get("enUS")?.as_str()?;
            (key.starts_with("AkaraIntro") || key.starts_with("GheedIntro")).then_some((key, text))
        })
        .max_by_key(|(_, text)| text.len())
        .unwrap();
    // Use the ordinary English caption form, without the VO record's leading rate field.
    let caption = caption
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let layout = SpeechLayout::load(&assets).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let mut frame = |state: &mut UiState, [w, h]: [u32; 2], input: Input, fresh: bool| {
        let mut ui = Ui::new(&assets, &mut fonts, &input, state, w, h);
        let lines = wrap(&ui, &caption, &layout.style, ui.px(layout.text_w));
        assert!(
            lines.len() >= 4,
            "installed caption {key} must exercise wrapping"
        );
        assert!(
            lines
                .iter()
                .all(|s| ui.text_width(s, &layout.style) <= ui.px(layout.text_w))
        );
        let drawn = draw_speech(&mut ui, &layout, "npc_menu/speech", &caption, fresh);
        let (list, _, consumed) = ui.finish();
        (drawn, list, lines, consumed)
    };
    let rects = |[w, h]: [u32; 2]| {
        speech_rects(
            &layout,
            |p| p * (h as f32 / LAYOUT_HEIGHT),
            [w as f32, h as f32],
        )
    };
    let visible_y = |list: &DrawList, view: Rect, h: u32| {
        let glyphs: Vec<_> = list
            .quads
            .iter()
            .filter(|q| matches!(q.tex, Tex::Glyphs))
            .collect();
        assert!(!glyphs.is_empty(), "the current rows should be visible");
        assert!(
            glyphs.iter().all(|q| {
                let [x, y, w, h] = q.dst;
                x >= view.x
                    && y >= view.y
                    && x + w <= view.right() + 0.001
                    && y + h <= view.bottom() + 0.001
            }),
            "speech glyphs are clipped to the installed text view"
        );
        (glyphs
            .iter()
            .map(|q| q.dst[1])
            .fold(f32::INFINITY, f32::min)
            - view.y)
            / (h as f32 / LAYOUT_HEIGHT)
    };

    let native = [1920, 1080];
    let (border, view, bar) = rects(native);
    assert_eq!(border, Rect::new(760., 25., 400., 172.5));
    assert_eq!(view, Rect::new(785., 29., 350., 165.));
    assert_eq!(bar, Rect::new(1143.5, 39., 13., 145.));
    let (_, fresh, native_lines, _) = frame(&mut state, native, Input::default(), true);
    let (wheel, wheel_list, _, _) = frame(
        &mut state,
        native,
        Input {
            cursor: view.center(),
            wheel: -2,
            ..Default::default()
        },
        false,
    );
    assert_eq!(wheel.rect, border);
    assert!(!wheel.over_bar);
    assert!(
        (visible_y(&fresh, view, native[1]) - visible_y(&wheel_list, view, native[1]) - 60.).abs()
            < 3.
    );

    let point = [bar.x + 1., bar.bottom() - 1.];
    let (arrow, arrow_list, _, consumed) = frame(
        &mut state,
        native,
        Input {
            cursor: point,
            pressed: true,
            down: true,
            ..Default::default()
        },
        false,
    );
    assert!(
        arrow.over_bar && arrow.rect.contains(point) && consumed,
        "the down arrow owns the press"
    );
    let reference = visible_y(&arrow_list, view, native[1]);
    assert!(reference < visible_y(&wheel_list, view, native[1]));
    let _ = frame(
        &mut state,
        native,
        Input {
            cursor: point,
            released: true,
            ..Default::default()
        },
        false,
    );

    // Resized extents whose integer em is the native one times the scale (26 pt: 18 px at 1080, 27 px at 1620).
    // At 810 lines the em rounds to 14 px instead of 13.5 and the speech wraps differently (STATIC rule,
    // `text::em_px`; whether the game wraps at the output size is UNRESOLVED).
    for extent in [[2880, 1620], [2560, 1080], native] {
        let (border, view, bar) = rects(extent);
        let (body, list, lines, consumed) = frame(
            &mut state,
            extent,
            Input {
                cursor: view.center(),
                pressed: true,
                down: true,
                ..Default::default()
            },
            false,
        );
        assert_eq!(body.rect, border);
        assert!(
            body.rect.contains(view.center()) && !body.over_bar && !consumed,
            "the presenter owns a body press"
        );
        assert!(
            !body.rect.contains([border.right(), border.y]),
            "the right border is half-open"
        );
        assert_eq!(lines, native_lines);
        let resized = visible_y(&list, view, extent[1]);
        assert!(
            (resized - reference).abs() < 5.,
            "{key}: from native y={reference} to layout y={resized} at {extent:?}"
        );
        let (bar_hover, _, _, _) = frame(
            &mut state,
            extent,
            Input {
                cursor: bar.center(),
                ..Default::default()
            },
            false,
        );
        assert!(
            bar_hover.over_bar,
            "the resized bar keeps its own input region"
        );
    }

    let small = [1440, 810];
    let (_, small_view, _) = rects(small);
    let (_, new_line, _, _) = frame(&mut state, small, Input::default(), true);
    assert!(
        (visible_y(&new_line, small_view, small[1]) - visible_y(&fresh, view, native[1])).abs()
            < 5.
    );
    eprintln!(
        "installed NPC subtitle {key}: {} wrapped rows, stable scroll and hit geometry on resize",
        native_lines.len()
    );
}

#[test]
fn speech_auto_scrolls_at_layout_rate() {
    use crate::assets::GameReader;
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};

    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let s = SpeechLayout::load(&assets).unwrap();
    assert!(s.scroll_rate < 0., "installed scrollRate is negative (upward): {}", s.scroll_rate);
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let text = "Stay a while and listen. ".repeat(40);
    // Fresh frame starts at -scroll_start_offset (80.0).
    let input0 = Input::default();
    let mut ui = Ui::new(&assets, &mut fonts, &input0, &mut state, 1920, 1080);
    let _ = draw_speech(&mut ui, &s, "speech_auto", &text, true);
    drop(ui);
    let start = state.scroll[&id(&["speech_auto"])];
    assert!((start - 80.).abs() < 1e-3, "expected 80.0, got {start}");
    // Subsequent frame with dt = 0.5 s advances by (-scroll_rate * 60) * 0.5.
    let mut input = Input::default();
    input.dt = 0.5;
    let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
    let _ = draw_speech(&mut ui, &s, "speech_auto", &text, false);
    drop(ui);
    let after = state.scroll[&id(&["speech_auto"])];
    let expected = start + (-s.scroll_rate * 60.) * 0.5;
    assert!(
        (after - expected).abs() < 0.1,
        "expected {expected}, got {after}",
    );
}

#[test]
fn speech_scroll_finishes_when_text_leaves_view_top_and_manual_scroll_holds_control() {
    use crate::assets::GameReader;
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};

    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let s = SpeechLayout::load(&assets).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let text = "Greetings, stranger. Stay a while and listen.";

    // Frame 0 (fresh): starts at -scroll_start_offset (80.0), never finished even for short text.
    let input0 = Input::default();
    let mut ui = Ui::new(&assets, &mut fonts, &input0, &mut state, 1920, 1080);
    let drawn0 = draw_speech(&mut ui, &s, "speech_end", text, true);
    drop(ui);
    assert!(!drawn0.finished, "fresh line must not finish on its first frame");
    assert!((state.scroll[&id(&["speech_end"])] - 80.).abs() < 1e-3);

    // Mid-scroll: 1 second in (80 + 34.5 = 114.5), still below text_y (330) + line height.
    let mid_input = Input { dt: 1.0, ..Default::default() };
    let mut ui = Ui::new(&assets, &mut fonts, &mid_input, &mut state, 1920, 1080);
    let mid = draw_speech(&mut ui, &s, "speech_end", text, false);
    drop(ui);
    assert!(!mid.finished, "line must still be scrolling while visible in the view");

    // Advance enough time for the whole text to scroll cleanly past the top of the view.
    let end_input = Input { dt: 20.0, ..Default::default() };
    let mut ui = Ui::new(&assets, &mut fonts, &end_input, &mut state, 1920, 1080);
    let end = draw_speech(&mut ui, &s, "speech_end", text, false);
    drop(ui);
    assert!(end.finished, "automatic scroll must report finished once text leaves the view top");

    // Starting a fresh line resets manual control; wheel input takes over and suppresses auto-finish.
    let mut ui = Ui::new(&assets, &mut fonts, &input0, &mut state, 1920, 1080);
    let fresh2 = draw_speech(&mut ui, &s, "speech_end", text, true);
    let (_, view, _) = speech_rects(&s, |v| ui.px(v), [ui.w, ui.h]);
    drop(ui);
    assert!(!fresh2.finished);
    let wheel_input = Input { cursor: view.center(), wheel: -1, dt: 0.1, ..Default::default() };
    let mut ui = Ui::new(&assets, &mut fonts, &wheel_input, &mut state, 1920, 1080);
    let manual = draw_speech(&mut ui, &s, "speech_end", text, false);
    drop(ui);
    assert!(!manual.finished);
    let mut ui = Ui::new(&assets, &mut fonts, &end_input, &mut state, 1920, 1080);
    let held = draw_speech(&mut ui, &s, "speech_end", text, false);
    drop(ui);
    assert!(!held.finished, "manual scroll keeps control instead of auto-finishing");
}
