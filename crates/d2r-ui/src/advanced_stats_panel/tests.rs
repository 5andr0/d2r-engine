//! File-free parser fixtures and separate checks against installed data.
use super::*;
use serde_json::json;

fn sample_layout() -> AdvancedStatsLayout {
    let profile = Profile::from_value(json!({
        "pin": {"x": 0, "y": 0.397}, "caption": {"pointSize": 36},
        "ink": {"r": 240, "g": 240, "b": 240, "a": 255}, "size": 22
    }));
    let part = |name: &str, fields: Value| json!({"name": name, "fields": fields});
    let rect = |x, y, w, h| json!({"x": x, "y": y, "width": w, "height": h});
    let mut row = part("OptionTemplate", json!({"rect": rect(0, 10, 576, 70)}));
    row["children"] = json!([
        part("StatText", json!({"rect": rect(20, 0, 516, 50), "style": {"pointSize": "$size", "fontColor": "$ink",
            "options": {"lineWrap": true}}})),
        part("TextContainer", json!({"filename": "cell", "tileScale": 1.0, "rect": rect(0, 0, 576, 0)}))
    ]);
    let mut list = part("ListContainer", json!({"rect": rect(148, 212, 576, 1231)}));
    list["children"] = json!([row]);
    let tree = json!({
        "type": "AdvancedStatsPanel",
        "fields": {"anchor": "$pin", "textPadding": 16, "rect": rect(1398, -651, 0, 0)},
        "children": [
            list, part("Title", json!({"style": "$caption", "text": "@sample"})),
            part("Background", json!({"filename": "paper"})),
            part("ScrollBar", json!({"barFilepath": "handle", "upArrowFilepath": "", "downArrowFilepath": "",
                "rect": rect(765, 160, 36, 1233)})),
            part("ScrollBackground", json!({"filename": "rail", "rect": rect(765, 150, 0, 0)})),
            part("ClickCatcher", json!({"rect": rect(0, 0, 875, 1500)})),
            part("CloseButton", json!({"filename": "button", "rect": rect(791, 10, 0, 0),
                "onClickMessage": "dismiss", "hoveredFrame": 3, "sound": "tick"}))
        ]
    });
    AdvancedStatsLayout::from_tree(&tree, &profile).unwrap()
}

// Use a different column order, including a key absent from the dictionary.
fn costs(ids: impl IntoIterator<Item = u16>) -> String {
    let mut rows = vec!["*ID\tdescstrneg\tStat\tdescfunc\tdescstrpos\tdescpriority".to_owned()];
    for id in ids {
        let (key, neg, func, priority) = match id {
            0 => ("units", "units", "19", "67"),
            5 => ("absent", "absent", "19", ""),
            34 => ("flat", "flat", "19", "22"),
            36 => ("ratio", "loss", "29", "22"),
            39 => ("delta", "delta", "19", "36"),
            74 => ("gain", "loss", "19", "56"),
            80 => ("share", "share", "19", "8"),
            105 => ("rate", "rate", "19", "142"),
            _ => ("", "", "", ""),
        };
        rows.push(format!("{id}\t{neg}\tsample{id}\t{func}\t{key}\t{priority}"));
    }
    rows.join("\n")
}

fn modifiers() -> String {
    let rows = [
        ("units", "%+d units"), ("flat", "offset %d"), ("ratio", "part %d%%"), ("delta", "change %+d%%"),
        ("gain", "credit %+d"), ("loss", "debit %d"), ("share", "%d%% share"), ("rate", "%+d%% rate"),
    ].map(|(key, text)| json!({"Key": key, "enUS": text, "frFR": "other"}));
    format!("\u{feff}{}", json!(rows))
}

fn check_layout(l: &AdvancedStatsLayout) {
    assert_eq!((l.anchor, [l.rect.x, l.rect.y], l.text_padding), ([0., 0.397], [1398., -651.], Some(16.)));
    assert_eq!(l.background.as_ref().unwrap().at, [0., 0.]);
    assert_eq!([l.click_catcher.w, l.click_catcher.h], [875., 1500.]);
    assert_eq!(l.scroll_background.as_ref().map(|b| b.at), Some([765., 150.]));
    assert_eq!([l.scroll_bar.x, l.scroll_bar.y, l.scroll_bar.w, l.scroll_bar.h], [765., 160., 36., 1233.]);
    assert_eq!((l.scroll.up.as_str(), l.scroll.down.as_str()), ("", ""), "no arrows");
    assert_eq!([l.list.x, l.list.y, l.list.w, l.list.h], [148., 212., 576., 1231.]);
    assert_eq!(([l.row.y, l.row.h], l.row_pitch()), ([10., 70.], 80.));
    let cell = l.cell.as_ref().unwrap();
    assert_eq!((cell.rect.w, cell.rect.h, cell.tile_scale), (576., 0., 1.));
    let t = &l.stat_text;
    assert!(t.style.wrap);
    assert_eq!(([t.rect.x, t.rect.w, t.rect.h], t.style.size, t.style.color), ([20., 516., 50.], 22., [240. / 255., 240. / 255., 240. / 255., 1.]));
    let close = l.close.as_ref().unwrap();
    assert_eq!((close.at, close.frames.hovered), ([791., 10.], 3));
}

#[test]
fn sample_layout_resolves_nested_fields() {
    let l = sample_layout();
    check_layout(&l);
    assert_eq!(l.background.unwrap().file, "paper");
    assert_eq!(l.scroll.thumb, "handle");
    assert_eq!(l.title.as_ref().unwrap().style.size, 36.);
    assert_eq!(l.title.unwrap().text.as_deref(), Some("@sample"));
    let close = l.close.unwrap();
    assert_eq!((close.message.as_deref(), close.sound.as_deref()), (Some("dismiss"), Some("tick")));
    assert!(AdvancedStatsLayout::from_tree(&json!({"type": "CharacterStatsPanel"}), &Profile::default()).is_err());
}

#[test]
fn installed_layout_values() {
    d2r_assets::gamefiles::require();
    let assets = Assets::load(Box::new(crate::assets::GameReader::new().unwrap())).unwrap();
    let l = AdvancedStatsLayout::load(&assets).unwrap();
    check_layout(&l);
    assert_eq!(l.background.unwrap().file, "PANEL\\AdvancedCharacterSheet\\AdvancedCharacterSheet_BG");
    assert_eq!(l.scroll.thumb, "PANEL\\AdvancedCharacterSheet\\AdvancedCharacterSheet_ScrollIndicator");
    assert_eq!(l.title.as_ref().unwrap().style.size, 38.);
    assert_eq!(l.title.unwrap().text.as_deref(), Some("@AdvancedStats"));
    let close = l.close.unwrap();
    assert_eq!((close.message.as_deref(), close.sound.as_deref()), (Some(CLOSE_MESSAGE), Some("cursor_close_window_hd")));
}

#[test]
fn only_descfunc_19_rows_with_installed_strings_are_worded() {
    let files = d2r_assets::gamefiles::require();
    let bytes = files.read(ITEMSTATCOST).unwrap();
    let table = String::from_utf8_lossy(&bytes);
    let modifiers = files.read(ITEM_MODIFIERS).unwrap();
    let strings = strings_en(&String::from_utf8_lossy(&modifiers)).unwrap();
    // Use the full table for sparse IDs and the contiguous prefix for the strict parser.
    let sparse = StatDescriptions::parse_by_id(&table, &strings).unwrap();
    assert_eq!(sparse.line(36, 18).as_deref(), Some("Physical Damage Received Reduced by 18%"));
    assert_eq!(sparse.line(80, 149).as_deref(), Some("149% Better Chance of Getting Magic Items"));
    assert_eq!(sparse.line(105, 125).as_deref(), Some("+125% Faster Cast Rate"));
    let prefix = table.lines().take(1 + 106).collect::<Vec<_>>().join("\n");
    let d = StatDescriptions::parse(&prefix, &strings).unwrap();
    assert_eq!(d.len(), 106);
    assert_eq!(d.line(36, 10), None);
    assert_eq!(d.get(105).map(|r| (r.stat.as_str(), r.priority)), Some(("item_fastercastrate", Some(142))));
    assert_eq!(d.line(105, 9).as_deref(), Some("+9% Faster Cast Rate"));
    assert_eq!(format_value(d.get(105).unwrap().pos.as_deref().unwrap(), 0).as_deref(), Some("+0% Faster Cast Rate"));
    assert_eq!(d.len(), 106);
    assert_eq!(d.line(105, 20).as_deref(), Some("+20% Faster Cast Rate"));
    assert_eq!(d.line(80, 150).as_deref(), Some("150% Better Chance of Getting Magic Items"));
    assert_eq!(d.line(39, -15).as_deref(), Some("Fire Resist -15%"));
    assert_eq!(d.line(34, 7).as_deref(), Some("Damage Reduced by 7"));
    assert_eq!(d.line(0, 25).as_deref(), Some("+25 to Strength"));
    assert_eq!(d.line(74, 4).as_deref(), Some("Replenish Life +4"));
    assert_eq!(d.line(74, -4), None);
}

#[test]
fn synthetic_descriptions_skip_missing_and_unsupported_rows() {
    let d = StatDescriptions::parse(&costs(0..=105), &strings_en(&modifiers()).unwrap()).unwrap();
    assert_eq!(d.len(), 106);
    assert_eq!(d.line(105, 20).as_deref(), Some("+20% rate"));
    assert_eq!(d.line(80, 150).as_deref(), Some("150% share"));
    assert_eq!(d.line(39, -15).as_deref(), Some("change -15%"));
    assert_eq!(d.line(34, 7).as_deref(), Some("offset 7"));
    assert_eq!(d.line(0, 25).as_deref(), Some("+25 units"));
    assert_eq!(d.line(74, 4).as_deref(), Some("credit +4"));
    assert_eq!(d.line(74, -4), None, "descstrneg differs: sign handling unresolved");
    assert_eq!((d.line(105, 0), d.line(74, 0)), (None, None), "a statlist keeps no stat with value 0");
    assert_eq!(d.line(36, 10), None, "descfunc 29 is not worded");
    assert_eq!(d.line(4, 5), None, "no description");
    assert_eq!(d.line(5, 1), None, "no string");
    assert_eq!(d.line(400, 1), None, "not in the table");
    assert_eq!(d.get(105).map(|r| (r.stat.as_str(), r.priority)), Some(("sample105", Some(142))));
}

#[test]
fn format_value_takes_one_integer() {
    assert_eq!(format_value("%+d%% rate", 0).as_deref(), Some("+0% rate"));
    assert_eq!(format_value("%d%%", -3).as_deref(), Some("-3%"));
    assert_eq!(format_value("%u", 3).as_deref(), Some("3"));
    assert_eq!(format_value("%u", -3), None);
    assert_eq!(format_value("%d-%d", 1), None, "two values");
    assert_eq!(format_value("%s", 1), None);
    assert_eq!(format_value("constant label", 1).as_deref(), Some("constant label"));
    assert_eq!(format_value("50%", 1), None, "a trailing % is no conversion");
}

#[test]
fn table_errors() {
    let s = strings_en(&modifiers()).unwrap();
    assert!(StatDescriptions::parse("Stat\t*ID\n", &s).is_err(), "missing columns");
    assert!(StatDescriptions::parse("Stat\t*ID\tdescpriority\tdescfunc\tdescstrpos\tdescstrneg\na\t3\t\t\t\t", &s).is_err(), "*ID differs from the row");
    assert!(strings_en("{}").is_err());
    let read = |rel: &str| match rel {
        ITEMSTATCOST => Ok(costs(0..=105).into_bytes()),
        ITEM_MODIFIERS => Ok(modifiers().into_bytes()),
        _ => Err(format!("no {rel}")),
    };
    assert_eq!(StatDescriptions::load(read).unwrap().line(105, 9).as_deref(), Some("+9% rate"));
    assert!(StatDescriptions::load(|rel: &str| Err(format!("no {rel}"))).is_err());
}

#[test]
fn the_character_panel_toggle_opens_and_its_close_closes() {
    let mut p = AdvancedStatsPanel::default();
    p.follow(None, true);
    assert!(!p.is_open());
    p.follow(Some(PanelAction::ToggleAdvancedStats), true);
    assert!(p.is_open());
    p.follow(Some(PanelAction::SpendStatPoint(crate::character_panel::Attribute::Strength)), true);
    assert!(p.is_open());
    p.follow(Some(PanelAction::ToggleAdvancedStats), true);
    assert!(!p.is_open());
    p.follow(Some(PanelAction::ToggleAdvancedStats), true);
    p.follow(Some(PanelAction::Close), false);
    assert!(!p.is_open(), "closing the character panel closes it");
}

#[test]
fn parse_by_id_handles_id_gaps_and_descfunc29() {
    let s = strings_en(&modifiers()).unwrap();
    let with_gap = costs([36, 80, 105, 213]);
    let d = StatDescriptions::parse_by_id(&with_gap, &s).unwrap();
    assert_eq!(d.len(), 4);
    assert_eq!(d.line(36, 18).as_deref(), Some("part 18%"));
    assert_eq!(d.line(36, -18).as_deref(), Some("debit 18"));
    assert_eq!(d.line(80, 149).as_deref(), Some("149% share"));
    assert_eq!(d.line(105, 125).as_deref(), Some("+125% rate"));
    assert!(d.get(213).is_some());
    assert!(d.get(212).is_none());
}

#[test]
fn installed_advanced_stats_cover_combat_sunder_and_pierce_rows() {
    let files = d2r_assets::gamefiles::require();
    let table = String::from_utf8_lossy(&files.read(ITEMSTATCOST).unwrap()).into_owned();
    let strings = strings_en(&String::from_utf8_lossy(&files.read(ITEM_MODIFIERS).unwrap())).unwrap();
    let d = StatDescriptions::parse_by_id(&table, &strings).unwrap();
    for (stat, value, expected) in [
        (36u16, 15, "Physical Damage Received Reduced by 15%"),
        (36, -10, "Physical Damage Received Increased by 10%"),
        (37, -45, "Magic Resist -45%"),
        (60, 7, "7% Life stolen per hit"),
        (62, 5, "5% Mana stolen per hit"),
        (79, 200, "200% Extra Gold from Monsters"),
        (80, 149, "149% Better Chance of Getting Magic Items"),
        (93, 40, "+40% Increased Attack Speed"),
        (96, 30, "+30% Faster Run/Walk"),
        (99, 86, "+86% Faster Hit Recovery"),
        (105, 105, "+105% Faster Cast Rate"),
        (135, 25, "+25% Chance of Open Wounds"),
        (136, 35, "+35% Chance of Crushing Blow"),
        (141, 15, "+15% Deadly Strike"),
        (187, 300, "Monster Cold Immunity is Sundered"),
        (189, 300, "Monster Fire Immunity is Sundered"),
        (190, 300, "Monster Lightning Immunity is Sundered"),
        (191, 300, "Monster Poison Immunity is Sundered"),
        (192, 300, "Monster Physical Immunity is Sundered"),
        (193, 300, "Monster Magic Immunity is Sundered"),
        (333, 15, "-15% to Enemy Fire Resistance"),
        (334, 20, "-20% to Enemy Lightning Resistance"),
        (335, 10, "-10% to Enemy Cold Resistance"),
        (336, 25, "-25% to Enemy Poison Resistance"),
        (358, 12, "-12% to Enemy Magic Resistance"),
        (366, 10, "-10% to Enemy Physical Damage Resistance"),
    ] {
        assert_eq!(d.line(stat, value).as_deref(), Some(expected), "stat {stat} value {value}");
    }
}
