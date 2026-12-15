use super::*;
use crate::inventory_layout::body_loc;
use crate::jsonc::{parse, Profile};

/// Tiny AUTHORED profile: only the names the fixture uses (not installed values).
fn profile() -> Profile {
    Profile::from_value(parse(r#"{
        "PanelRect": { "x": 10, "y": -20, "width": 300, "height": 400 },
        "PanelAnchor": { "x": 0.0, "y": 0.5 },
        "Cell": { "x": 10, "y": 10 },
        "White": { "r": 255, "g": 255, "b": 255, "a": 255 },
    }"#).unwrap())
}

/// AUTHORED fixture in the shape of the installed `hirelinginventorypanelhd.json` (module note): the same widget
/// types, names, keys and messages; rects are small authored numbers. The override rows copy the installed ones.
const LAYOUT_TEXT: &str = r#"{
    "type": "HirelingInventoryPanel", "name": "HirelingInventoryPanel",
    "fields": {
        "rect": "$PanelRect", "anchor": "$PanelAnchor",
        "slotBackgroundFilename": "PANEL\\Hireling\\HireablePanel\\Hireables_Paperdoll",
        // limited to 20 overrides
        "slotBackgroundOverrides": [
            { "monsterClass": 271, "rightBackgroundFrame": 0, "leftBackgroundFrame": 0 },
            { "monsterClass": 338, "rightBackgroundFrame": 1, "leftBackgroundFrame": 1 },
            { "monsterClass": 359, "rightBackgroundFrame": 2, "leftBackgroundFrame": 3 },
            { "monsterClass": 560, "rightBackgroundFrame": 4, "leftBackgroundFrame": 4 },
            { "monsterClass": 561, "rightBackgroundFrame": 2, "leftBackgroundFrame": 2 },
        ]
    },
    "children": [
        { "type": "ImageWidget", "name": "Background", "fields": { "rect": { "x": 0, "y": 0 }, "filename": "Art" } },
        { "type": "ClickCatcherWidget", "fields": { "rect": { "x": 0, "y": 0, "width": 300, "height": 400 } } },
        { "type": "TextBoxWidget", "name": "Title", "fields": { "rect": { "x": 1, "y": 1, "width": 9, "height": 9 }, "text": "@MiniPanelHireinv" } },
        { "type": "InventorySlotWidget", "name": "slot_head", "fields": { "rect": { "x": 50, "y": 10, "width": 20, "height": 20 }, "cellSize": "$Cell", "location": "head", "backgroundFilename": "Head", "isHireable": true } },
        { "type": "InventorySlotWidget", "name": "slot_torso", "fields": { "rect": { "x": 50, "y": 40, "width": 20, "height": 30 }, "cellSize": "$Cell", "location": "torso", "backgroundFilename": "Chest", "isHireable": true } },
        { "type": "InventorySlotWidget", "name": "slot_right_arm", "fields": { "rect": { "x": 10, "y": 30, "width": 20, "height": 40 }, "cellSize": "$Cell", "location": "right_arm", "backgroundFilename": "Weapon", "isHireable": true } },
        { "type": "InventorySlotWidget", "name": "slot_left_arm", "fields": { "rect": { "x": 90, "y": 30, "width": 20, "height": 40 }, "cellSize": "$Cell", "location": "left_arm", "backgroundFilename": "Weapon", "isHireable": true } },
        { "type": "TextBoxWidget", "name": "CharacterName", "fields": { "rect": { "x": 10, "y": 80, "width": 50, "height": 5 }, "style": { "fontColor": "$White" } } },
        { "type": "TextBoxWidget", "name": "HPTitle", "fields": { "rect": { "x": 9, "y": 95 }, "text": "@strchrlif" } },
        { "type": "TextBoxWidget", "name": "HPStat", "fields": { "rect": { "x": 30, "y": 95 } } },
        { "type": "TextBoxWidget", "name": "HireTypeText", "fields": { "rect": { "x": 12, "y": 87 }, "text": "@strchrlvl" } },
        { "type": "ExpBarWidget", "name": "XpProgress", "fields": { "rect": { "x": 13, "y": 84, "width": 88, "height": 1 }, "filename": "Bar", "frame": 0, "isHireling": true } },
        /* { "type": "TextBoxWidget", "name": "CurrentXP", "fields": { "rect": { "x": 1, "y": 1 } } }, */
        { "type": "TextBoxWidget", "name": "StrengthStat", "fields": { "rect": { "x": 30, "y": 103 } } },
        { "type": "TextBoxWidget", "name": "DexStat", "fields": { "rect": { "x": 30, "y": 112 } } },
        { "type": "Widget", "name": "Damage", "fields": { "rect": { "x": 30, "y": 120, "width": 23, "height": 6 } },
          "children": [
            { "type": "TextBoxWidget", "name": "DamageStat", "fields": { "rect": { "x": 0, "y": 0, "width": 23, "height": 6 } } },
            { "type": "TextBoxWidget", "name": "DamageStatTop", "fields": { "rect": { "x": 0, "y": 0, "width": 23, "height": 6 } } },
            { "type": "TextBoxWidget", "name": "DamageStatBottom", "fields": { "rect": { "x": 0, "y": -1, "width": 23, "height": 6 } } },
          ] },
        { "type": "TextBoxWidget", "name": "ArmorClass", "fields": { "rect": { "x": 30, "y": 129 } } },
        { "type": "TextBoxWidget", "name": "FireResistanceTitle", "fields": { "rect": { "x": 60, "y": 103 }, "text": "@strchrfir" } },
        { "type": "TextBoxWidget", "name": "FireText", "fields": { "rect": { "x": 95, "y": 103 } } },
        { "type": "TextBoxWidget", "name": "ColdText", "fields": { "rect": { "x": 95, "y": 112 } } },
        { "type": "TextBoxWidget", "name": "LightningText", "fields": { "rect": { "x": 95, "y": 120 } } },
        { "type": "TextBoxWidget", "name": "PoisonText", "fields": { "rect": { "x": 95, "y": 129 } } },
        { "type": "ButtonWidget", "name": "AdvancedStats", "fields": { "rect": { "x": 110, "y": 71 }, "filename": "Adv", "hoveredFrame": 3, "onClickMessage": "HirelingInventoryPanelMessage:ToggleAdvancedStats", "tooltipString": "@AdvancedStats" } },
        { "type": "ButtonWidget", "name": "CloseButton", "fields": { "rect": { "x": 107, "y": 1 }, "filename": "X", "hoveredFrame": 3, "onClickMessage": "HirelingInventoryPanelMessage:Close", "sound": "cursor_close_window_hd" } },
        { "type": "HirelingSkillIconWidget", "name": "Skill0", "fields": { "rect": { "x": 67, "y": 94, "scale": 0.60 }, "skillIconFilename": "Spells/Hireables/HrSkillIcon" } },
        { "type": "HirelingSkillIconWidget", "name": "Skill1", "fields": { "rect": { "x": 78, "y": 94, "scale": 0.60 }, "skillIconFilename": "Spells/Hireables/HrSkillIcon" } },
        { "type": "HirelingSkillIconWidget", "name": "Skill2", "fields": { "rect": { "x": 88, "y": 94, "scale": 0.60 }, "skillIconFilename": "Spells/Hireables/HrSkillIcon" } },
    ]
}"#;

fn layout() -> HirelingLayout {
    HirelingLayout::from_tree(&parse(LAYOUT_TEXT).unwrap(), &profile()).unwrap()
}

/// Stand-in for the installed strings the panel formats with (enUS values of `ui.json`).
fn text(key: &str) -> String {
    match key {
        "@strchrlvl" => "Level",
        "@CharacterSheetResistanceStat" => "%d%%",
        other => other,
    }
    .to_string()
}

#[test]
fn layout_reads_root_overrides_and_flattens_children_in_file_order() {
    let l = layout();
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    assert_eq!(l.anchor, [0., 0.5]);
    assert_eq!((l.rect.x, l.rect.y, l.rect.w, l.rect.h), (10., -20., 300., 400.));
    assert_eq!(l.slot_sheet.as_deref(), Some("PANEL\\Hireling\\HireablePanel\\Hireables_Paperdoll"));
    assert_eq!(l.overrides.len(), 5);
    assert_eq!(l.overrides[2], SlotOverride { monster_class: 359, right_frame: 2, left_frame: 3 });
    // File order is drawing order; the background comes first, the skill icons last.
    assert_eq!(l.widgets.first().map(|w| w.path.as_str()), Some("Background"));
    assert_eq!(l.widgets.last().map(|w| w.path.as_str()), Some("Skill2"));
    // A child rect is relative to its parent group (the character panel's rule).
    let bottom = l.widget("Damage/DamageStatBottom").unwrap();
    assert_eq!((bottom.rect.x, bottom.rect.y), (30., 119.));
    // The commented-out box is not a widget; every value box the module fills is present.
    assert!(l.widget("CurrentXP").is_none());
    assert!(l.missing_value_boxes().is_empty(), "{:?}", l.missing_value_boxes());
    let slots: Vec<_> = l.widgets.iter().filter_map(HirelingWidget::body_loc).collect();
    assert_eq!(slots, [body_loc::HEAD, body_loc::TORSO, body_loc::RIGHT_ARM, body_loc::LEFT_ARM]);
}

#[test]
fn other_panels_are_refused() {
    let tree = parse(r#"{ "type": "CharacterStatsPanel", "children": [] }"#).unwrap();
    assert!(HirelingLayout::from_tree(&tree, &profile()).is_err());
}

#[test]
fn arm_backgrounds_follow_the_class_override_and_others_keep_their_own() {
    let l = layout();
    let slot = |name: &str| l.widget(name).unwrap();
    let sheet = "PANEL\\Hireling\\HireablePanel\\Hireables_Paperdoll";
    assert_eq!(l.slot_background(slot("slot_right_arm"), Some(359)), Some((sheet, 2)));
    assert_eq!(l.slot_background(slot("slot_left_arm"), Some(359)), Some((sheet, 3)));
    assert_eq!(l.slot_background(slot("slot_left_arm"), Some(560)), Some((sheet, 4)));
    // Head and torso keep their own; an unknown or unlisted class keeps the slot's own background.
    assert_eq!(l.slot_background(slot("slot_head"), Some(359)), Some(("Head", 0)));
    assert_eq!(l.slot_background(slot("slot_right_arm"), None), Some(("Weapon", 0)));
    assert_eq!(l.slot_background(slot("slot_right_arm"), Some(9999)), Some(("Weapon", 0)));
}

#[test]
fn missing_values_stay_empty_and_nothing_is_estimated() {
    let blank = HirelingSheet::default();
    for path in VALUE_BOXES.iter().filter(|p| **p != "HireTypeText") {
        assert_eq!(content(path, &blank, &text), Content::Hidden, "{path}");
    }
    // Without a level the level box keeps its installed label alone.
    assert_eq!(content("HireTypeText", &blank, &text), Content::Layout);
    // Static titles stay the layout's text.
    assert_eq!(content("HPTitle", &blank, &text), Content::Layout);
    // Life needs both figures.
    let half = HirelingSheet { life: [Some(10), None], ..Default::default() };
    assert_eq!(content("HPStat", &half, &text), Content::Hidden);
    assert_eq!(blank.level_progress(), None);
}

#[test]
fn supplied_values_use_the_character_sheet_formats() {
    let sheet = HirelingSheet {
        name: Some("Paige"),
        level: Some(25),
        life: [Some(221), Some(305)],
        strength: Some(63),
        dexterity: Some(89),
        damage: Measured::One([7, 9]),
        defense: Some(147),
        resistances: [Some(44), Some(-10), None, Some(0)],
        experience: Some(150),
        level_bounds: Some([100, 300]),
        ..Default::default()
    };
    let t = |s: &str| Content::Text(s.to_string());
    assert_eq!(content("CharacterName", &sheet, &text), t("Paige"));
    assert_eq!(content("HireTypeText", &sheet, &text), t("Level 25"));
    assert_eq!(content("HPStat", &sheet, &text), t("221/305"));
    assert_eq!(content("StrengthStat", &sheet, &text), t("63"));
    assert_eq!(content("DexStat", &sheet, &text), t("89"));
    assert_eq!(content("Damage/DamageStat", &sheet, &text), t("7-9"));
    assert_eq!(content("Damage/DamageStatTop", &sheet, &text), Content::Hidden);
    assert_eq!(content("ArmorClass", &sheet, &text), t("147"));
    assert_eq!(content("FireText", &sheet, &text), t("44%"));
    assert_eq!(content("ColdText", &sheet, &text), t("-10%"));
    assert_eq!(content("LightningText", &sheet, &text), Content::Hidden);
    assert_eq!(content("PoisonText", &sheet, &text), t("0%"));
    assert_eq!(sheet.level_progress(), Some(0.25));
    let two = HirelingSheet { damage: Measured::Two([1, 2], [3, 4]), ..Default::default() };
    assert_eq!(content("Damage/DamageStat", &two, &text), Content::Hidden);
    assert_eq!(content("Damage/DamageStatTop", &two, &text), t("1-2"));
    assert_eq!(content("Damage/DamageStatBottom", &two, &text), t("3-4"));
}

#[test]
fn only_equipped_items_are_found_by_body_location() {
    let items = [
        Item { id: 7, label: "Cap", size: [2, 2], location: Location::Equipment(body_loc::HEAD), icon: None },
        Item { id: 8, label: "Stray", size: [1, 1], location: Location::Bag { column: 0, row: 0 }, icon: None },
    ];
    let sheet = HirelingSheet { equipment: &items, ..Default::default() };
    assert_eq!(sheet.equipped(body_loc::HEAD).map(|i| i.id), Some(7));
    assert!(sheet.equipped(body_loc::TORSO).is_none());
    assert!(sheet.equipped(body_loc::LEFT_ARM).is_none(), "a bag item is not equipped");
}

#[test]
fn socket_pictures_sit_on_equipped_items_in_slots_with_a_socket_picture() {
    // The fixture with the installed socket picture name on the head slot only (rect 50, 10, 20 x 20; cells of 10).
    let with_socket = LAYOUT_TEXT.replace(r#""location": "head", "#, r#""location": "head", "gemSocketFilename": "PANEL\\gemsocket", "#);
    let l = HirelingLayout::from_tree(&parse(&with_socket).unwrap(), &profile()).unwrap();
    let items = [
        Item { id: 7, label: "Cap", size: [1, 2], location: Location::Equipment(body_loc::HEAD), icon: None },
        Item { id: 9, label: "Armor", size: [2, 3], location: Location::Equipment(body_loc::TORSO), icon: None },
        Item { id: 8, label: "Stray", size: [1, 1], location: Location::Bag { column: 0, row: 0 }, icon: None },
        Item { id: 6, label: "Second", size: [1, 1], location: Location::Equipment(body_loc::HEAD), icon: None },
    ];
    let mut panel = HirelingPanel::default();
    assert_eq!(panel.socket_area(&l, &items, 7), None, "closed");
    panel.set_open(true);
    let area = LRect { x: 55., y: 10., w: 10., h: 20. };
    assert_eq!(
        panel.socket_area(&l, &items, 7),
        Some(crate::inventory::SocketArea { sheet: "PANEL\\gemsocket", area, size: [1, 2] }),
        "cells centred in the slot"
    );
    assert_eq!(panel.socket_area(&layout(), &items, 7), None, "a slot without gemSocketFilename");
    assert_eq!(panel.socket_area(&l, &items, 9), None, "the torso slot of this fixture has no socket picture");
    assert_eq!(panel.socket_area(&l, &items, 8), None, "not equipped");
    assert_eq!(panel.socket_area(&l, &items, 6), None, "not the item the slot shows");
    assert_eq!(panel.socket_area(&l, &items, 5), None, "unknown item");
}

#[test]
fn all_five_hireling_classes_validate_equipment_slots_and_paperdoll_overrides() {
    use HirelingClass::*;
    let l = layout();
    let sheet = "PANEL\\Hireling\\HireablePanel\\Hireables_Paperdoll";
    let right_slot = l.widget("slot_right_arm").unwrap();
    let left_slot = l.widget("slot_left_arm").unwrap();

    for (raw, expected, offhand, right_frame, left_frame) in [
        (271u32, Act1Rogue, false, 0u32, 0u32),
        (338, Act2Desert, false, 1, 1),
        (359, Act3IronWolf, true, 2, 3),
        (560, Act5BarbarianFrenzy, true, 4, 4),
        (561, Act5BarbarianTwoHand, false, 2, 2),
    ] {
        let class = HirelingClass::from_monster_class(raw).expect("known hireling class");
        assert_eq!(class, expected);
        assert_eq!(class.monster_class(), raw);
        assert_eq!(class.allows_offhand(), offhand);
        assert!(class.accepts_body_loc(body_loc::HEAD));
        assert!(class.accepts_body_loc(body_loc::TORSO));
        assert!(class.accepts_body_loc(body_loc::RIGHT_ARM));
        assert_eq!(class.accepts_body_loc(body_loc::LEFT_ARM), offhand);
        assert!(!class.accepts_body_loc(body_loc::BELT));
        assert!(!class.accepts_body_loc(body_loc::GLOVES));
        assert_eq!(l.slot_background(right_slot, Some(raw)), Some((sheet, right_frame)));
        assert_eq!(l.slot_background(left_slot, Some(raw)), Some((sheet, left_frame)));
        // Every merc wears standard helms, circlets, and body armor; none wear Druid pelts.
        assert!(class.accepts_item_type(body_loc::HEAD, "helm", false));
        assert!(class.accepts_item_type(body_loc::HEAD, "circ", false));
        assert!(!class.accepts_item_type(body_loc::HEAD, "pelt", false));
        assert!(class.accepts_item_type(body_loc::TORSO, "tors", false));
        assert!(!class.accepts_item_type(body_loc::TORSO, "helm", false));
    }
    assert_eq!(HirelingClass::from_monster_class(999), None);

    // Act I Rogue: bows & Amazon bows only (no crossbows, no off-hand).
    assert!(Act1Rogue.accepts_item_type(body_loc::RIGHT_ARM, "bow", true));
    assert!(Act1Rogue.accepts_item_type(body_loc::RIGHT_ARM, "abow", true));
    assert!(!Act1Rogue.accepts_item_type(body_loc::RIGHT_ARM, "xbow", true));
    assert!(!Act1Rogue.accepts_item_type(body_loc::LEFT_ARM, "shie", false));
    assert!(!Act1Rogue.accepts_item_type(body_loc::HEAD, "phlm", false));

    // Act II Desert Mercenary: polearms, spears, javelins (no bows, no swords, no off-hand).
    assert!(Act2Desert.accepts_item_type(body_loc::RIGHT_ARM, "pole", true));
    assert!(Act2Desert.accepts_item_type(body_loc::RIGHT_ARM, "spea", true));
    assert!(Act2Desert.accepts_item_type(body_loc::RIGHT_ARM, "jave", false));
    assert!(!Act2Desert.accepts_item_type(body_loc::RIGHT_ARM, "swor", false));
    assert!(!Act2Desert.accepts_item_type(body_loc::LEFT_ARM, "shie", false));

    // Act III Iron Wolf: 1H sword + shield (no 2H sword, no Paladin-only shield, no dual sword).
    assert!(Act3IronWolf.accepts_item_type(body_loc::RIGHT_ARM, "swor", false));
    assert!(!Act3IronWolf.accepts_item_type(body_loc::RIGHT_ARM, "swor", true));
    assert!(Act3IronWolf.accepts_item_type(body_loc::LEFT_ARM, "shie", false));
    assert!(!Act3IronWolf.accepts_item_type(body_loc::LEFT_ARM, "ashd", false));
    assert!(!Act3IronWolf.accepts_item_type(body_loc::LEFT_ARM, "swor", false));

    // Act V Barbarian 1H+1H Frenzy: Barbarian helm, dual 1H swords (no 2H sword, no shield).
    assert!(Act5BarbarianFrenzy.accepts_item_type(body_loc::HEAD, "phlm", false));
    assert!(Act5BarbarianFrenzy.accepts_item_type(body_loc::RIGHT_ARM, "swor", false));
    assert!(!Act5BarbarianFrenzy.accepts_item_type(body_loc::RIGHT_ARM, "swor", true));
    assert!(Act5BarbarianFrenzy.accepts_item_type(body_loc::LEFT_ARM, "swor", false));
    assert!(!Act5BarbarianFrenzy.accepts_item_type(body_loc::LEFT_ARM, "swor", true));
    assert!(!Act5BarbarianFrenzy.accepts_item_type(body_loc::LEFT_ARM, "shie", false));

    // Act V Barbarian 2H: Barbarian helm, 1H or 2H sword in right arm, no off-hand.
    assert!(Act5BarbarianTwoHand.accepts_item_type(body_loc::HEAD, "phlm", false));
    assert!(Act5BarbarianTwoHand.accepts_item_type(body_loc::RIGHT_ARM, "swor", false));
    assert!(Act5BarbarianTwoHand.accepts_item_type(body_loc::RIGHT_ARM, "swor", true));
    assert!(!Act5BarbarianTwoHand.accepts_item_type(body_loc::LEFT_ARM, "swor", false));
    assert!(!Act5BarbarianTwoHand.accepts_item_type(body_loc::LEFT_ARM, "shie", false));
}

#[test]
fn installed_static_help_follows_buttons_and_panel_input() {
    use crate::assets::GameReader;
    use crate::draw::DrawList;
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};

    let reader = GameReader::new().expect("the installed game files");
    let mut assets = Assets::load(Box::new(reader)).expect("installed UI assets");
    let items = [Item {
        id: 7,
        label: "Cap",
        size: [2, 2],
        location: Location::Equipment(body_loc::HEAD),
        icon: None,
    }];
    let sheet = HirelingSheet {
        experience: Some(150),
        level_bounds: Some([100, 300]),
        skill_icons: [Some(0), None, None],
        equipment: &items,
        ..Default::default()
    };
    let labels = [
        ("AdvancedStats", "@AdvancedStats", "Advanced Stats"),
        ("CloseButton", "@strClose", "Close"),
    ];

    for large_font in [false, true] {
        assets.set_large_font(large_font);
        assert_eq!(assets.large_font(), large_font);
        let layout = HirelingLayout::load(&assets).expect("installed hireling layout");
        let tips: Vec<_> = layout.widgets.iter().filter_map(|w| {
            w.str("tooltipString").map(|text| (w.path.as_str(), text))
        }).collect();
        assert_eq!(tips, labels.map(|(name, key, _)| (name, key)));
        let mut fonts = Fonts::new(&assets).unwrap();

        for [width, height] in [[1920, 1080], [1440, 810]] {
            let mut state = UiState::default();
            let mut panel = HirelingPanel::default();
            panel.set_open(true);
            let (buttons, quiet, item_slot, expected) = {
                let input = Input::default();
                let ui = Ui::new(&assets, &mut fonts, &input, &mut state, width, height);
                let [x, y] = HirelingPanel::origin(&ui, &layout);
                let area = |name| {
                    let w = layout.widget(name).unwrap();
                    let scale = ui.scale * layout.panel_scale;
                    Rect::new(x + w.rect.x * scale, y + w.rect.y * scale, w.rect.w * scale, w.rect.h * scale)
                };
                let buttons = labels.map(|(name, _, _)| {
                    let mut area = area(name);
                    let [w, h] = ui.sheet_px(layout.widget(name).unwrap().str("filename").unwrap());
                    assert!(w > 0. && h > 0., "{name} uses its installed sprite");
                    area.w = w * layout.panel_scale;
                    area.h = h * layout.panel_scale;
                    area
                });
                let quiet = [
                    area("StrengthTitle").center(),
                    area("DexTitle").center(),
                    area("HPTitle").center(),
                    area("DamageTitle").center(),
                    area("ArmorClassTitle").center(),
                    area("FireResistanceTitle").center(),
                    area("ColdResistanceTitle").center(),
                    area("LightningResistanceTitle").center(),
                    area("PoisonResistanceTitle").center(),
                    area("XpProgress").center(),
                    // Skill icons have position and scale, and no explicit width or height.
                    [area("Skill0").x + 1., area("Skill0").y + 1.],
                ];
                let item_slot = area("slot_head").center();
                let expected = labels.map(|(name, key, english)| {
                    assert_eq!(assets.text(key), english);
                    let w = layout.widget(name).unwrap();
                    let style = crate::options::tip_style(&ui, &w.fields);
                    assert_eq!(style.delay_s, 0.);
                    style
                });
                (buttons, quiet, item_slot, expected)
            };

            let paint = |panel: &mut HirelingPanel, fonts: &mut Fonts, state: &mut UiState, input: Input| {
                let mut ui = Ui::new(&assets, fonts, &input, state, width, height);
                let event = panel.draw(&mut ui, &layout, &sheet);
                (event, ui.top, ui.sounds)
            };
            let hover = |cursor| Input { cursor, ..Input::default() };
            for (i, rect) in buttons.into_iter().enumerate() {
                let input = hover(rect.center());
                let (_, actual, _) = paint(&mut panel, &mut fonts, &mut state, input.clone());
                let mut reference_state = UiState::default();
                let mut reference = Ui::new(&assets, &mut fonts, &input, &mut reference_state, width, height);
                reference.tooltip(id(&["expected hireling tip"]), rect, labels[i].2, &expected[i]);
                let quads = |list: &DrawList| list.quads.iter().map(|q| (q.tex.key(), q.src, q.dst, q.tint)).collect::<Vec<_>>();
                assert!(!actual.quads.is_empty(), "{}", labels[i].0);
                assert_eq!(quads(&actual), quads(&reference.top), "{}", labels[i].0);
                let (_, outside, _) = paint(&mut panel, &mut fonts, &mut state, hover([rect.right(), rect.center()[1]]));
                assert!(outside.quads.is_empty(), "right edge of {}", labels[i].0);
            }
            for point in quiet {
                let (_, top, _) = paint(&mut panel, &mut fonts, &mut state, hover(point));
                assert!(top.quads.is_empty(), "no static help at {point:?}");
            }
            let (_, top, _) = paint(&mut panel, &mut fonts, &mut state, hover(item_slot));
            assert!(top.quads.is_empty());
            assert_eq!(panel.hovered_item(), Some(7), "equipment gets the separate item tooltip route");

            panel.block_input(true);
            for cursor in [buttons[0].center(), buttons[1].center(), item_slot] {
                let (event, top, _) = paint(&mut panel, &mut fonts, &mut state, hover(cursor));
                assert!(event.is_none() && top.quads.is_empty());
                assert_eq!(panel.hovered_item(), None);
            }
            panel.block_input(false);
            for (button, want) in buttons.into_iter().zip([HirelingEvent::ToggleAdvancedStats, HirelingEvent::Close]) {
                let cursor = button.center();
                let (event, _, _) = paint(&mut panel, &mut fonts, &mut state, Input { cursor, down: true, pressed: true, ..Input::default() });
                assert_eq!(event, None);
                let (event, _, sounds) = paint(&mut panel, &mut fonts, &mut state, Input { cursor, released: true, ..Input::default() });
                assert_eq!(event, Some(want));
                if want == HirelingEvent::Close {
                    assert_eq!(sounds, ["cursor_close_window_hd"]);
                }
            }
            assert!(!panel.is_open());
            let (_, top, _) = paint(&mut panel, &mut fonts, &mut state, hover(buttons[1].center()));
            assert!(top.quads.is_empty());
        }
    }
}
