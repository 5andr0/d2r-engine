//! Synthetic table and layout inputs for belt capacity, hotkeys and geometry. Installed art is checked separately.
use super::*;
use serde_json::json;

fn belt_tables() -> (String, String) {
    let mut belts = String::from("name\tnumboxes\tunused\n");
    for (id, rows) in [3, 2, 1, 4, 2, 3, 4].into_iter().enumerate() {
        belts.push_str(&format!("case{id}\t{}\t0\n", rows * 4));
    }
    belts.push_str("Expansion\t\t\nextra\t12\t1\nmore\t8\t1\n");
    let mut armor = String::from("unused\tcode\tbelt\n");
    for (code, index) in [("mbl", 0), ("lbl", 1), ("hbl", 3), ("vbl", 4), ("tbl", 5)] {
        armor.push_str(&format!("item\t{code}\t{index}\n"));
    }
    armor.push_str("other\tcap\t\n");
    (belts, armor)
}

fn belt_hud() -> Value {
    let xy = |x: i32, y: i32| json!({"x": x, "y": y});
    let belt = json!({
        "cellSize": "$cell", "cellPadding": xy(27, 15), "cellOffsetInRow": xy(12, 6),
        "itemOffsetInCell": xy(1, 1), "rect": xy(1704, 278)
    });
    let tree = json!({
        "name": "HUDPanel", "fields": {"rect": xy(-1454, -412), "anchor": {"x":0.5,"y":1}},
        "children": [
            {"name": "Belt", "fields": belt},
            {"name": "BeltPopupArrow", "fields": {"rect": xy(1695, 253)}}
        ]
    });
    jsonc::parse(&tree.to_string()).unwrap()
}

fn layout() -> BeltLayout {
    let profile = Profile::from_value(json!({"cell": {"x": 98, "y": 98}}));
    BeltLayout::from_layout(&belt_hud(), &profile).unwrap()
}

#[test]
fn belt_rows_follow_belts_txt_and_the_no_belt_default() {
    let (belts, armor) = belt_tables();
    let t = BeltTable::parse(&belts).unwrap();
    // only the 640x480 block before the `Expansion` marker
    assert_eq!((0..8).map(|i| t.boxes(Some(i))).collect::<Vec<_>>(), [12, 8, 4, 16, 8, 12, 16, 0]);
    assert_eq!(t.boxes(None), 4, "no belt = belt type 2 `default`");
    assert_eq!(t.rows(None), 1);
    let rows = |code| t.rows(belt_type_of(&armor, code));
    assert_eq!([rows("lbl"), rows("vbl"), rows("mbl"), rows("tbl"), rows("hbl")], [2, 2, 3, 3, 4]);
    assert_eq!(belt_type_of(&armor, "cap"), None);
    assert_eq!(belt_type_of(&armor, "zzz"), None);
    assert!(BeltTable::parse("name\tother\n").is_err());
}

#[test]
fn slots_hotkeys_and_published_items() {
    assert_eq!([slot_cell(0), slot_cell(3), slot_cell(4), slot_cell(15)], [(0, 0), (3, 0), (0, 1), (3, 3)]);
    assert_eq!((0..5).map(hotkey_slot).collect::<Vec<_>>(), [Some(0), Some(1), Some(2), Some(3), None]);
    let items = [
        BeltItem { id: 7, slot: 1, icon: Some("items/misc/potion/hp1"), label: "Minor Healing Potion" },
        BeltItem { id: 8, slot: 5, icon: None, label: "Minor Mana Potion" },
        BeltItem { id: 9, slot: 13, icon: None, label: "Antidote" },
    ];
    let sash = BeltState { boxes: Some(8), items: &items };
    assert_eq!(sash.rows(), 2);
    assert_eq!(sash.item(5).map(|i| i.id), Some(8));
    assert_eq!(sash.item(13), None, "a slot beyond the box count is not shown");
    assert_eq!(BeltState { boxes: None, items: &items }.rows(), 1);
    let panel = BeltPanel::default();
    assert_eq!(panel.hotkey(&sash, 1), Some(BeltEvent::Use { slot: 1, item_id: 7 }), "hotkeys work while closed");
    assert_eq!(panel.hotkey(&sash, 0), None, "empty slot");
    assert_eq!(panel.hotkey(&sash, 5), None, "bottom row only");
    let mut p = panel;
    p.toggle();
    assert!(p.open);
    p.toggle();
    assert!(!p.open);
}

#[test]
fn popped_geometry_from_the_installed_layout() {
    let l = layout();
    assert_eq!((l.anchor, l.panel, l.arrow, l.belt), ([0.5, 1.], [-1454., -412.], [1695., 253.], [1704., 278.]));
    assert_eq!(l.row_pitch(), 113., "the 113 high belt_popped_row sprite");
    // bottom row: the same cells as the lower HUD draws
    assert_eq!(l.cell(0), [1716., 284., 98., 98.]);
    assert_eq!(l.cell(3), [1716. + 3. * 125., 284., 98., 98.]);
    // HYPOTHESIS: rows stacked upward by one row height (each repeats the bottom row's art)
    assert_eq!(l.row_origin(1), [1704., 165.]);
    assert_eq!(l.cell(4), [1716., 171., 98., 98.]);
    assert_eq!(l.cell(15)[..2], [1716. + 375., 278. - 3. * 113. + 6.]);
    // The cap (16 high) rests on the top row as the arrow (28 high, 25 above the Belt rect) rests on the bottom row:
    // its bottom 3 units below the top row's top edge, at the arrow's x.
    let (arrow_h, cap_h) = (28., 16.);
    assert_eq!(l.cap_origin(4, arrow_h, cap_h), [1695., 278. - 3. * 113. - 13.]);
    assert_eq!(l.cap_origin(2, arrow_h, cap_h), [1695., 165. - 13.]);
    assert_eq!(l.cap_origin(3, arrow_h, cap_h)[1] + cap_h, l.row_origin(2)[1] + 3.);
    // With one row the cap is exactly the arrow's lower 16 rows (the arrow = cap + 12 pixel tip, STATIC).
    assert_eq!(l.cap_origin(1, arrow_h, cap_h), [l.arrow[0], l.arrow[1] + arrow_h - cap_h]);
    // the four cells fit the 493 wide row sprite
    assert!(l.cell(3)[0] + l.cell(3)[2] - l.belt[0] <= 493.);
    // without a resolved cell size there is no geometry
    assert_eq!(BeltLayout::from_layout(&belt_hud(), &Profile::default()), None);
}

use crate::assets::Sheet;

/// Mean RGB difference (0..255) over the pixels opaque (alpha > 200) in both sheets, comparing `size` pixels from `a`
/// at `at_a` with `b` at `at_b`; columns `skip` (of `a`) are left out. Returns the mean and the compared pixel count.
fn opaque_difference(a: &Sheet, at_a: [u32; 2], b: &Sheet, at_b: [u32; 2], size: [u32; 2], skip: std::ops::Range<u32>) -> (f64, usize) {
    fn px(s: &Sheet, x: u32, y: u32) -> &[u8] {
        let i = ((y * s.strip_w + x) * 4) as usize;
        &s.rgba[i..i + 4]
    }
    let (mut sum, mut n) = (0u64, 0usize);
    for y in 0..size[1] {
        for x in (0..size[0]).filter(|x| !skip.contains(&(at_a[0] + x))) {
            let (p, q) = (px(a, at_a[0] + x, at_a[1] + y), px(b, at_b[0] + x, at_b[1] + y));
            if p[3] > 200 && q[3] > 200 {
                sum += (0..3).map(|c| u64::from(p[c].abs_diff(q[c]))).sum::<u64>();
                n += 1;
            }
        }
    }
    (if n == 0 { f64::INFINITY } else { sum as f64 / (3 * n) as f64 }, n)
}

/// STATIC (module note): the popped row repeats the HUD's bottom belt row of the `Overlay` art, and the cap is the
/// up arrow's lower 16 rows (the arrow's tip left out). Reads the installed archives; fails without them.
#[test]
fn installed_popped_art_repeats_the_hud_row_and_the_arrow_rim() {
    use crate::assets::{Assets, GameReader};
    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let hud = assets.layout(HUD_PANEL);
    let profile = &assets.profile;
    let l = BeltLayout::from_layout(&hud, profile).unwrap();
    assert_eq!((l.arrow, l.belt), ([1695., 253.], [1704., 278.]), "installed arrow and belt offsets");
    let overlay_fields = jsonc::fields(&hud, profile, "Overlay").unwrap();
    let overlay = jsonc::rect_of(overlay_fields.get("rect"));
    let front = assets.sheet(overlay_fields.get("filename").and_then(Value::as_str).unwrap()).unwrap();
    let arrow = assets.sheet(&arrow_file(&hud, profile).unwrap()).unwrap();
    let row = assets.sheet(&popped_file(&hud, profile, "poppedRowFilename").unwrap()).unwrap();
    let cap = assets.sheet(&popped_file(&hud, profile, "poppedCapFilename").unwrap()).unwrap();
    assert_eq!([row.size(), cap.size(), arrow.size()], [[493., 113.], [514., 16.], [514., 28.]]);
    // The row against the Overlay art at the Belt rect, one unit right of it, and one unit lower.
    let in_front = |dx: u32, dy: u32| [(l.belt[0] - overlay.x) as u32 + dx, (l.belt[1] - overlay.y) as u32 + dy];
    let at_row = |dx, dy| opaque_difference(&row, [0, 0], &front, in_front(dx, dy), [row.frame_w, row.h], 0..0);
    let (same, n) = at_row(1, 0);
    assert!(same < 1. && n > 50_000, "row = bottom row art at x + 1: {same} over {n}");
    assert!(at_row(0, 0).0 > 3. && at_row(2, 0).0 > 3. && at_row(1, 1).0 > 3., "the match is unique");
    // The cap against the arrow's rows 12..27 at the same x, the arrow's centre 100 columns (its tip) left out.
    let tip = arrow.frame_w / 2 - 50..arrow.frame_w / 2 + 50;
    let (rim, n) = opaque_difference(&arrow, [0, arrow.h - cap.h], &cap, [0, 0], [cap.frame_w, cap.h], tip);
    assert!(rim < 0.5 && n > 2_000, "cap = arrow rim: {rim} over {n}");
}

#[test]
fn installed_belt_paint_matches_cell_geometry_at_every_capacity_and_resize() {
    use crate::assets::{Assets, GameReader};
    use crate::draw::Tex;
    use crate::inventory::{InventoryLayout, Variant};
    use crate::playtest_hud::{Icon, LowerHud, draw_lower};
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};
    use std::sync::Arc;

    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let hud = assets.layout(HUD_PANEL);
    let belt = BeltLayout::from_layout(&hud, &assets.profile).unwrap();
    let art = [
        "items/misc/potion/lesser_healing_potion", "items/misc/potion/lesser_mana_potion",
        "items/misc/potion/healing_potion", "items/misc/potion/mana_potion",
    ];
    let sheets = art.map(|name| assets.sheet(name).expect(name));
    assert!(sheets.iter().all(|sheet| sheet.size() == [98., 98.]));
    let row = assets.sheet(&popped_file(&hud, &assets.profile, "poppedRowFilename").unwrap()).unwrap();
    let cap = assets.sheet(&popped_file(&hud, &assets.profile, "poppedCapFilename").unwrap()).unwrap();
    let arrow = assets.sheet(&arrow_file(&hud, &assets.profile).unwrap()).unwrap();
    assert_eq!([row.size(), cap.size(), arrow.size()], [[493., 113.], [514., 16.], [514., 28.]]);

    let sheet_index = |slot| (slot + slot / 4) % art.len();
    let items: [BeltItem<'_>; 16] = std::array::from_fn(|slot| BeltItem {
        id: 100 + slot as u32, slot: slot as u8, icon: Some(art[sheet_index(slot)]), label: "Potion",
    });
    let mut state = UiState::default();
    let input = Input::default();
    for variant in [Variant::Classic, Variant::Expansion] {
        let _inventory = InventoryLayout::load(&assets, variant).unwrap();
        let lower = LowerHud {
            belt: std::array::from_fn(|slot| Some(Icon { sheet: items[slot].icon.unwrap(), frame: 0 })),
            right_panel_open: true,
            ..Default::default()
        };
        for [w, h] in [[1920, 1080], [1601, 1001], [2560, 1440]] {
            let mut panel = BeltPanel { open: true };
            // Same published items during a capacity change. The upper rows disappear and return independently of GUIDs.
            for (boxes, open) in [(4, true), (8, true), (12, true), (16, true), (8, true), (16, false), (16, true)] {
                panel.open = open;
                let view = BeltState { boxes: Some(boxes), items: &items };
                let shown = if open { usize::from(boxes) } else { 4 };
                let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, w, h);
                let o = origin(&ui, &belt);
                if [w, h] == [1601, 1001] {
                    let split_offset = (o[0] + ui.px(belt.belt[0])) + ui.px(belt.cell_offset[0] + 2. * (belt.cell_size[0] + belt.cell_padding[0]));
                    assert_ne!(split_offset, belt.cell_rect(&ui, 2).x, "former bottom-row arithmetic differed");
                }
                let expected: Vec<_> = (0..shown).map(|slot| {
                    let cell = belt.cell_rect(&ui, slot as u8);
                    let size = ui.px(98.);
                    [cell.x + ui.px(1.), cell.y + ui.px(1.), size, size]
                }).collect();
                let at = |[x, y]: [f32; 2], [w, h]: [f32; 2]| [o[0] + ui.px(x), o[1] + ui.px(y), ui.px(w), ui.px(h)];
                let row_count = shown / 4 - 1;
                let row_rects: Vec<_> = (1..=row_count).map(|i| at(belt.row_origin(i as u8), row.size())).collect();
                let cap_rect = (row_count > 0).then(|| at(belt.cap_origin((row_count + 1) as u8, 28., 16.), cap.size()));
                let arrow_rect = at(belt.arrow, arrow.size());
                let bounds = panel.bounds(&ui, &view);

                draw_lower(&mut ui, &lower);
                assert_eq!(panel.draw(&mut ui, &view), None);
                let (list, _, _) = ui.finish();
                let sprite_is = |tex: &Tex, sheet: &Arc<Sheet>| matches!(tex, Tex::Sheet(s) if Arc::ptr_eq(s, sheet));
                let icons: Vec<_> = list.quads.iter().filter(|q| sheets.iter().any(|s| sprite_is(&q.tex, s))).collect();
                assert_eq!(icons.len(), shown, "{variant:?} {w}x{h}, boxes={boxes}, open={open}");
                for (slot, (quad, rect)) in icons.iter().zip(expected).enumerate() {
                    assert!(sprite_is(&quad.tex, &sheets[sheet_index(slot)]), "slot {slot} follows row-major order");
                    assert_eq!((quad.dst, quad.src), (rect, [0., 0., 98., 98.]), "installed offset and frame zero in slot {slot}");
                }
                assert_eq!(
                    list.quads.iter().filter(|q| sprite_is(&q.tex, &row)).map(|q| q.dst).collect::<Vec<_>>(), row_rects,
                );
                assert_eq!(
                    list.quads.iter().filter(|q| sprite_is(&q.tex, &cap)).map(|q| q.dst).collect::<Vec<_>>(),
                    cap_rect.into_iter().collect::<Vec<_>>(),
                );
                assert_eq!(list.quads.iter().find(|q| sprite_is(&q.tex, &arrow)).map(|q| q.dst), Some(arrow_rect));
                assert_eq!(bounds.is_some(), row_count > 0);
                if let Some(bounds) = bounds {
                    for q in list.quads.iter().filter(|q| sprite_is(&q.tex, &row) || sprite_is(&q.tex, &cap)) {
                        let [x, y, w, h] = q.dst;
                        assert!(bounds.contains([x + w * 0.5, y + h * 0.5]));
                    }
                }
            }
        }
    }
}
