use super::*;
use crate::jsonc::{parse, Profile};

/// Tiny AUTHORED profile: only the names the fixture uses (not installed values).
fn profile() -> Profile {
    Profile::from_value(
        parse(r#"{ "Gold": { "r": 1, "g": 2, "b": 3, "a": 255 }, "Grey": { "r": 240, "g": 240, "b": 240, "a": 255 }, "SecondOffset": { "y": -10 } }"#)
            .unwrap(),
    )
}

/// AUTHORED fixture in the shape of the installed `hireablespanelhd.json` (module note): the same widget types,
/// names and field keys; the numbers copy the installed HD values.
const LAYOUT_TEXT: &str = r#"{
    "type": "HireablesPanel", "name": "HireablesPanel",
    "fields": {
        "priority": -100,
        "rect": { "x": 46, "y": 266 },
        "nextIconOffset": { "y": 204 },
        "summonsUseSecondSet": true,
        "secondSetPosition": { "x": 0, "y": -206 },
        "nextIconOffsetSecondSet": "$SecondOffset",
        "tooltipOffset": { "x": 160, "y": 115 },
        "baseTransparency": 0.65,
        "mercenaryIconTooltipMouseoverDelay": 700,
        "allyPlayerFontColor": "$Gold",
        "allyNPCFontColor": "$Grey",
//        "testPartyIcons": true
    },
    "children": [
        {
            "type": "AbstractImageWidget", "name": "Template",
            "children": [
                { "type": "TextBoxWidget", "name": "Name", "fields": { "anchor": { "x": 0, "y": 0.98 }, "style": { "fontFace": "Formal", "fontColor": "$Gold", "pointSize": 22, "alignment": { "h": "left" } } } },
                { "type": "TextBoxWidget", "name": "Counter", "fields": { "rect": { "x": 12, "y": 70 } } },
                {
                    "type": "HealthBarWidget", "name": "Health",
                    "fields": { "rect": { "y": -19, "width": 120, "height": 18 }, "transparency": 0.95, "backgroundTransparency": 0.95, }
                },
            ]
        },
    ]
}"#;

fn layout() -> HireablesLayout {
    HireablesLayout::from_tree(&parse(LAYOUT_TEXT).unwrap(), &profile()).unwrap()
}

/// The installed-shape entry with the monster title's colour fields (`hudmonsterhealthhd.json` `Health`).
fn with_bar_fields(extra: &str) -> HireablesLayout {
    let text = LAYOUT_TEXT.replace(r#""transparency": 0.95,"#, &format!(r#""transparency": 0.95, {extra}"#));
    HireablesLayout::from_tree(&parse(&text).unwrap(), &profile()).unwrap()
}

fn top_left(off: [f32; 2]) -> [f32; 2] {
    [off[0] * 0.5, off[1] * 0.5]
}

#[test]
fn reads_the_panel_origin_offsets_and_the_template_bar() {
    let l = layout();
    assert_eq!(l.origin, [46., 266.]);
    assert_eq!(l.next_offset, [0., 204.]);
    assert_eq!(l.bar.rect, LRect { x: 0., y: -19., w: 120., h: 18. });
    assert_eq!((l.bar.transparency, l.bar.background_transparency), (Some(0.95), Some(0.95)));
    assert_eq!((l.bar.normal_color, l.bar.warning_percent, l.bar.critical_percent), (None, None, None));
    assert_eq!((l.base_transparency, l.tooltip_delay_ms), (Some(0.65), Some(700.)));
}

#[test]
fn the_name_is_anchored_under_the_portrait_in_the_npc_ally_colour() {
    let n = layout().name.expect("Name box");
    assert_eq!(n.anchor, [0., 0.98]);
    // The retail capture shows the hireling's name grey, not the Name style's gold (module note).
    assert_eq!(n.style.color, [240. / 255., 240. / 255., 240. / 255., 1.]);
    assert_eq!((n.style.size, n.style.h, n.style.v), (22., crate::text::HAlign::Left, VAlign::Top));
    // Without allyNPCFontColor the Name style's own colour stays.
    let text = LAYOUT_TEXT.replace(r#""allyNPCFontColor": "$Grey","#, "");
    let plain = HireablesLayout::from_tree(&parse(&text).unwrap(), &profile()).unwrap();
    assert_eq!(plain.name.unwrap().style.color, [1. / 255., 2. / 255., 3. / 255., 1.]);
}

#[test]
fn only_the_monster_titles_fields_replace_the_sprite_bar_with_a_colour() {
    assert_eq!(layout().bar_colors(), None, "the installed entry draws the healthbar sprite");
    let only_color = with_bar_fields(r#""normalColor": { "r": 0.31, "g": 0, "b": 0 },"#);
    assert_eq!(only_color.bar_colors(), None);
    let one_state = with_bar_fields(r#""normalColor": { "r": 0.31, "g": 0, "b": 0 }, "warningHealthPercent": 0,"#);
    assert_eq!(one_state.bar_colors(), None);
    let resolved = with_bar_fields(r#""normalColor": { "r": 0.31, "g": 0, "b": 0 }, "criticalHealthPercent": 0, "warningHealthPercent": 0,"#);
    assert_eq!(resolved.bar_colors(), Some(BarColors { fill: [0.31, 0., 0., 0.95], background: [0., 0., 0., 0.95] }));
}

#[test]
fn the_bar_sits_at_the_first_entry_and_fills_with_the_fraction() {
    let l = layout();
    let g = l.geometry(0, 0.75, top_left, 0.5);
    assert_eq!(g.bar, Rect::new(23., 123.5, 60., 9.));
    assert_eq!(g.fill, Rect::new(23., 123.5, 45., 9.));
    // A later entry moves by nextIconOffset; the fill is clamped.
    let g = l.geometry(1, 1.5, top_left, 0.5);
    assert_eq!((g.bar.y, g.fill.w), (225.5, 60.));
    assert_eq!(l.geometry(0, -1., top_left, 0.5).fill.w, 0.);
}

#[test]
fn the_portrait_starts_at_the_entry_origin_under_the_bar() {
    let l = layout();
    // The 120 x 120 pettype icon (installed sprite size, capture size).
    let p = l.portrait(0, [120., 120.], top_left, 0.5);
    assert_eq!(p, Rect::new(23., 133., 60., 60.));
    // The capture: the bar spans the portrait's width directly above it (rect y -19, height 18: one unit apart).
    let g = l.geometry(0, 1., top_left, 0.5);
    assert_eq!((g.bar.x, g.bar.w), (p.x, p.w));
    assert_eq!(p.y - (g.bar.y + g.bar.h), 0.5);
    assert_eq!(icon_sheet("act2hireableicon"), "hireables/act2hireableicon");
    assert_eq!(icon_sheet("BindDemon"), "hireables/binddemon");
}

#[test]
fn opacities_follow_the_layout_fields() {
    let [portrait, fill, back] = layout().opacities();
    assert_eq!(portrait, 0.65);
    assert!((fill - 0.6175).abs() < 1e-6 && (back - 0.6175).abs() < 1e-6);
}

#[test]
fn the_fill_comes_from_the_unit_life_percentage_only() {
    assert_eq!([None, Some(0), Some(50), Some(100), Some(140)].map(life_fraction), [None, Some(0.), Some(0.5), Some(1.), Some(1.)]);
    let frame = HireablesFrame { present: true, draw_hp: true, life_percent: Some(40), ..Default::default() };
    assert_eq!(frame.fill_fraction(), Some(0.4));
    assert_eq!(HireablesFrame { life_percent: None, ..frame }.fill_fraction(), None, "no 0x7F yet");
    assert_eq!(HireablesFrame { draw_hp: false, ..frame }.fill_fraction(), None, "pettype drawhp 0");
    assert_eq!(HireablesFrame { present: false, ..frame }.fill_fraction(), None, "no published hireling");
}

#[test]
fn the_bar_turns_orange_below_half_and_red_below_a_quarter_of_life() {
    let l = layout();
    let fill = |p: Option<u16>| l.bar_colors_for_life(p).expect("measured colour").fill;
    let green = l.party_bar_colors().expect("measured colour").fill;
    assert_eq!(green, MEASURED_BAR_RGBA);
    for (p, want) in [(None, green), (Some(100), green), (Some(50), green), (Some(49), LOW_BAR_RGBA), (Some(40), LOW_BAR_RGBA),
        (Some(25), LOW_BAR_RGBA), (Some(24), CRITICAL_BAR_RGBA), (Some(16), CRITICAL_BAR_RGBA), (Some(0), CRITICAL_BAR_RGBA)] {
        assert_eq!(fill(p), want, "{p:?} %");
    }
    let to8 = |c: [f32; 4]| c.map(|v| (v * 255.).round() as u8);
    assert_eq!((to8(LOW_BAR_RGBA), to8(CRITICAL_BAR_RGBA)), ([209, 133, 33, 255], [240, 4, 29, 255]));
    assert_eq!(l.bar_colors_for_life(Some(40)).unwrap().background, l.party_bar_colors().unwrap().background);
}

#[test]
fn the_hireling_row_is_the_second_set_and_players_the_first() {
    let l = layout();
    assert_eq!(l.second_set, Some(([46., 60.], [0., -10.])), "rect + secondSetPosition, nextIconOffsetSecondSet");
    assert_eq!(l.slot_units(Slot::Second(0)), [46., 60.]);
    assert_eq!(l.slot_units(Slot::Second(2)), [46., 40.]);
    assert_eq!(l.slot_units(Slot::First(0)), [46., 266.]);
    assert_eq!(l.slot_units(Slot::First(1)), [46., 470.]);
    assert_eq!(l.slot_origin(Slot::Second(0), top_left), [23., 30.]);
    let flat = HireablesLayout { second_set: None, ..l };
    assert_eq!(flat.slot_units(Slot::Second(1)), [46., 470.], "no second set: the first set's places");
}

#[test]
fn other_trees_are_refused() {
    let refuse = |text: &str| HireablesLayout::from_tree(&parse(text).unwrap(), &profile()).is_err();
    assert!(refuse(r#"{ "type": "HirelingInventoryPanel", "children": [] }"#));
    assert!(refuse(r#"{ "type": "HireablesPanel", "children": [] }"#), "no Template");
    assert!(refuse(r#"{ "type": "HireablesPanel", "children": [ { "type": "AbstractImageWidget", "name": "Template" } ] }"#), "no Health");
    assert!(refuse(
        r#"{ "type": "HireablesPanel", "children": [ { "type": "AbstractImageWidget", "name": "Template",
            "children": [ { "type": "TextBoxWidget", "name": "Health" } ] } ] }"#
    ));
}

/// Installed data (skipped without the game archives): the Act 2 hireling's entry at full life, as in the retail
/// capture of the module note: its portrait, the black back and the full green bar above it, and its name.
#[test]
fn installed_act2_entry_draws_its_portrait_full_bar_and_name() {
    use crate::assets::GameReader;
    use crate::draw::Tex;
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};
    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let l = HireablesLayout::load(&assets).unwrap();
    assert_eq!((l.origin, l.bar.rect), ([46., 266.], LRect { x: 0., y: -19., w: 120., h: 18. }));
    for (name, size) in [("hireables/act2hireableicon", [120, 120]), (BAR_SPRITE, [166, 18]), (BAR_BACK_SPRITE, [166, 18])] {
        let s = assets.sheet(name).unwrap_or_else(|| panic!("{name} not installed"));
        assert_eq!([s.frame_w, s.h], size, "{name}");
    }
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let input = Input::default();
    let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
    let frame = HireablesFrame { present: true, draw_hp: true, life_percent: Some(100), icon: Some("act2hireableicon"), name: Some("Rasan") };
    // The sprite bar (the installed entry has no colour; the measured colour is checked below).
    let drawn = frame.draw_with(&mut ui, &l, l.bar_colors());
    let (list, _, _) = ui.finish();
    let s = 1080. / 2160.;
    assert_eq!(drawn.portrait, Some(Rect::new(46. * s, 266. * s, 120. * s, 120. * s)));
    let bar = drawn.bar.expect("bar");
    assert_eq!((bar.bar, bar.fill), (Rect::new(46. * s, 247. * s, 120. * s, 18. * s), Rect::new(46. * s, 247. * s, 120. * s, 18. * s)));
    // The name's bounds are exactly its drawn glyph quads (shadow included).
    let name = drawn.name.expect("name drawn");
    let glyphs: Vec<[f32; 4]> = list.quads.iter().filter(|q| matches!(q.tex, Tex::Glyphs)).map(|q| q.dst).collect();
    assert!(!glyphs.is_empty());
    let (x0, y0) = glyphs.iter().fold((f32::MAX, f32::MAX), |(x, y), d| (x.min(d[0]), y.min(d[1])));
    let (x1, y1) = glyphs.iter().fold((f32::MIN, f32::MIN), |(x, y), d| (x.max(d[0] + d[2]), y.max(d[1] + d[3])));
    assert_eq!(name, Rect::new(x0, y0, x1 - x0, y1 - y0));
    let sheet_quads: Vec<_> = list.quads.iter().filter_map(|q| if let Tex::Sheet(t) = &q.tex { Some((t.frame_w, t.h, q.src, q.dst)) } else { None }).collect();
    assert_eq!(sheet_quads.len(), 3, "portrait, bar back, bar fill");
    assert_eq!(sheet_quads[0].3, drawn.portrait.unwrap().arr());
    assert_eq!((sheet_quads[1].3, sheet_quads[2].3), (bar.bar.arr(), bar.fill.arr()));
    assert_eq!(sheet_quads[2].2[2], 166., "full life: the whole healthbar sprite");
    // Half life: the bar art is cut to the left half.
    let mut state = UiState::default();
    let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
    let half = HireablesFrame { life_percent: Some(50), ..frame }.draw_with(&mut ui, &l, l.bar_colors());
    let (list, _, _) = ui.finish();
    assert_eq!(half.bar.unwrap().fill.w, 60. * s);
    let fill = list.quads.iter().filter(|q| matches!(q.tex, Tex::Sheet(_))).nth(2).unwrap();
    assert_eq!(fill.src[2], 83.);
    // clientui round 7: the measured colour (refs 1 and 2) as flat quads, the back at backgroundTransparency.
    let mut state = UiState::default();
    let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
    let half = HireablesFrame { life_percent: Some(50), ..frame }.draw_with(&mut ui, &l, l.bar_colors_measured(true));
    let (list, _, _) = ui.finish();
    let g = half.bar.unwrap();
    let flat: Vec<_> = list.quads.iter().filter(|q| matches!(q.tex, Tex::White)).map(|q| (q.dst, q.tint)).collect();
    assert_eq!(flat, vec![(g.bar.arr(), [0., 0., 0., 0.95]), (g.fill.arr(), MEASURED_BAR_RGBA)]);
    assert_eq!(list.quads.iter().filter(|q| matches!(q.tex, Tex::Sheet(_))).count(), 1, "the portrait only, no bar sprite");
}

#[test]
fn poison_portrait_tint_preserves_alpha_and_clears_when_unpoisoned() {
    assert_eq!(portrait_tint(false, 0.65), [1.0, 1.0, 1.0, 0.65]);
    assert_eq!(
        portrait_tint(true, 0.65),
        [POISON_PORTRAIT_TINT[0], POISON_PORTRAIT_TINT[1], POISON_PORTRAIT_TINT[2], 0.65]
    );
    assert!(POISON_PORTRAIT_TINT[1] > POISON_PORTRAIT_TINT[0] && POISON_PORTRAIT_TINT[1] > POISON_PORTRAIT_TINT[2]);
}

#[test]
fn fps_clearance_shifts_top_row_without_overlapping_allies_across_resolutions() {
    // Use installed horizontal step 175 for the second set so all top-row portraits advance cleanly.
    let profile = Profile::from_value(
        parse(r#"{ "Gold": { "r": 1, "g": 2, "b": 3, "a": 255 }, "Grey": { "r": 240, "g": 240, "b": 240, "a": 255 }, "SecondOffset": { "x": 175, "y": 0 } }"#)
            .unwrap(),
    );
    let base = HireablesLayout::from_tree(&parse(LAYOUT_TEXT).unwrap(), &profile).unwrap();
    let shifted = base.with_second_set_x_shift(FPS_CLEARANCE_X);

    // First set (party allies) is untouched and already sits below the `/fps` readout (y = 24..112).
    assert_eq!(shifted.slot_units(Slot::First(0)), [46., 266.]);
    assert_eq!(shifted.slot_units(Slot::First(1)), [46., 470.]);
    // Second set (hireling + summons) clears `/fps` (x = 24..~210) cleanly.
    assert_eq!(shifted.slot_units(Slot::Second(0)), [46. + FPS_CLEARANCE_X, 60.]);
    assert_eq!(shifted.slot_units(Slot::Second(1)), [46. + FPS_CLEARANCE_X + 175., 60.]);

    for [w, h] in [[1280u32, 720], [1920, 1080], [2560, 1440], [3840, 2160]] {
        let scale = h as f32 / 2160.0;
        let anchor = |off: [f32; 2]| [off[0] * scale, off[1] * scale];
        let fps_right = 220.0 * scale;
        let fps_bottom = 112.0 * scale;
        // Hireling + 5 summons fit on screen and stay right of `/fps`.
        for idx in 0..6 {
            let o = shifted.slot_origin(Slot::Second(idx), anchor);
            let bar = shifted.geometry_at(o, 1.0, scale).bar;
            assert!(o[0] > fps_right, "{w}x{h} slot {idx} portrait left {} must clear /fps right {fps_right}", o[0]);
            assert!(bar.x > fps_right, "{w}x{h} slot {idx} bar must clear /fps");
            assert!(o[0] + 120.0 * scale <= w as f32, "{w}x{h} slot {idx} fits horizontally");
        }
        // Party ally 0 bar sits cleanly below both `/fps` and the top-row portraits (y = 60 + 120 = 180).
        let ally0 = shifted.slot_origin(Slot::First(0), anchor);
        let ally0_bar = shifted.geometry_at(ally0, 1.0, scale).bar;
        assert!(ally0_bar.y > fps_bottom, "{w}x{h} ally bar clears /fps");
        assert!(ally0_bar.y > (60.0 + 120.0) * scale, "{w}x{h} ally bar clears top-row portrait bottom");
    }
}
