use super::*;
use crate::stash_panel::{StashLayout, TabState};

#[test]
fn pages_fill_the_installed_placeholders() {
    assert_eq!(format_pages("Page %u / %u", 2, 5), "Page 2 / 5");
    assert_eq!(format_pages("%u", 1, 9), "1");
    assert_eq!(format_pages("none", 1, 2), "none");
}

#[test]
fn capabilities_gate_the_tabs() {
    let none = StashCaps::default();
    assert!(none.tab_enabled(PERSONAL) && !none.tab_enabled(SHARED) && !(2..=4).any(|t| none.tab_enabled(t)));
    let mut tabs = StashTabs::default();
    tabs.set_caps(none.clone());
    assert!(!tabs.select(SHARED) && !tabs.select(2));
    assert_eq!(tabs.tab(), PERSONAL);
    tabs.set_caps(StashCaps { shared_pages: 5, advanced: Some(vec![]), shared_gold: Some(7), cube: false });
    assert_eq!(tabs.gold(), None, "Personal keeps the bank gold");
    assert!(tabs.select(SHARED));
    assert_eq!(tabs.gold(), Some(7));
    tabs.set_page(4);
    assert_eq!(tabs.page(), 4);
    tabs.set_page(5);
    assert_eq!(tabs.page(), 4, "past the last page is refused");
    assert!(tabs.select(4));
    // the capability goes away: back to Personal, page 0
    tabs.set_caps(none);
    assert_eq!((tabs.tab(), tabs.page()), (PERSONAL, 0));
}

/// Installed (skipped without game files): the SOURCE widgets and the 1.14d tab states.
#[test]
fn installed_extra_tabs() {
    use crate::assets::{Assets, GameReader};
    use crate::inventory_layout::{merged, Variant};
    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let tree = merged(&assets, crate::stash_panel::layout_file(Variant::Expansion), 0);
    let l = StashTabsLayout::from_tree(&tree, &assets.profile).unwrap();
    assert_eq!(l.backgrounds.len(), 5);
    assert_eq!(l.backgrounds[1], "PANEL\\Stash\\StashPanel_BG_Shared");
    assert_eq!(l.nav_at, [369., 1211.]);
    let left = l.left.as_ref().unwrap();
    assert_eq!((left.rect, left.sheet.as_str()), (LRect { x: 29., y: 13., w: 64., h: 64. }, "PANEL\\Stash\\Stash_LeftArrow"));
    assert_eq!((left.frames.normal, left.frames.hovered, left.frames.pressed, left.frames.disabled), (0, 1, 2, 3));
    assert_eq!(l.page_text.as_ref().map(|(r, k, _)| (*r, k.as_str())), Some((LRect { x: 95., y: 13., w: 230., h: 64. }, "@SharedStashPage")));
    assert_eq!([l.slots[0].len(), l.slots[1].len(), l.slots[2].len()], [35, 23, 33]);
    assert_eq!(l.slots(2)[0], Slot { code: "gcw".into(), rect: LRect { x: 164., y: 232., w: 98., h: 98. } });
    assert_eq!(l.slots(4).last().map(|s| s.code.as_str()), Some("r33"));
    assert_eq!(l.cube_grid, Some(([431., 784.], [3, 4])));

    // Automatic deposits from Personal must work even before the first confirmed count.
    let mut deposits = StashTabs::default();
    deposits.set_caps(StashCaps { advanced: Some(vec![]), ..Default::default() });
    let missing = deposits.clone();
    deposits.load(|| tree.clone(), &assets.profile);
    let mut unavailable = deposits.clone();
    unavailable.set_caps(StashCaps { shared_pages: 3, ..Default::default() });
    // Read the expected codes directly from the widgets so a dropped or substituted slot fails.
    for ((tab, name), expected) in ADVANCED.into_iter().zip([35, 23, 33]) {
        let children = jsonc::find(&tree, name).unwrap()["children"].as_array().unwrap();
        let mut seen = 0;
        for widget in children.iter().filter(|w| w["type"] == "AdvancedStashSlotWidget") {
            let fields = assets.profile.resolve(&widget["fields"]);
            let code = fields["itemCode"].as_str().unwrap();
            assert_eq!(l.slots(tab)[seen].code, code, "{name} slot {seen}");
            assert!(deposits.has_material_slot(code), "{name} first deposit {code:?}");
            assert!(deposits.has_material_slot(&format!(" {} ", code.to_ascii_uppercase())), "{name} normalized {code:?}");
            assert!(!missing.has_material_slot(code), "{name} without layout {code:?}");
            assert!(!unavailable.has_material_slot(code), "{name} without advanced capability {code:?}");
            seen += 1;
        }
        assert_eq!(seen, expected, "{name} installed slots");
    }
    for code in ["", "   ", "box", "cm1", "r3", "r34", "r33x"] {
        assert!(!deposits.has_material_slot(code), "unexpected deposit {code:?}");
    }
    deposits.set_caps(StashCaps {
        advanced: Some(vec![AdvancedCount { code: "box".into(), count: 1, icon: None }]),
        ..Default::default()
    });
    assert!(!deposits.has_material_slot("box"), "counts cannot create a slot");
    assert!(deposits.has_material_slot("r33"), "counts cannot hide an installed slot");
    deposits.reload_layout();
    assert!(!deposits.has_material_slot("r33"));
    deposits.load(|| Value::Null, &assets.profile);
    assert!(!deposits.has_material_slot("r33"), "failed layout load");
    for sheet in l.backgrounds.iter().chain([&left.sheet, &l.right.as_ref().unwrap().sheet]) {
        assert!(assets.sheet(sheet).is_some(), "installed sprite {sheet}");
    }
    assert_eq!(assets.text("@SharedStashPage"), "Page %u / %u");
    // 1.14d: Personal active, the others disabled (installed disabledFrames [-1, 0, 0, 0, 0])
    let stash = StashLayout::load(&assets, Variant::Expansion).unwrap();
    let bar = stash.tabs.as_ref().unwrap();
    let tabs = StashTabs::default();
    let states: Vec<TabState> = (0..5).map(|i| tabs.state(bar, i)).collect();
    assert_eq!(states, [TabState::Active, TabState::Disabled, TabState::Disabled, TabState::Disabled, TabState::Disabled]);
}

#[test]
fn shared_stash_pages_and_cube_unique_charm_rules() {
    let mut tabs = StashTabs::default();
    tabs.set_caps(StashCaps { shared_pages: 3, advanced: None, shared_gold: Some(250_000), cube: false });
    assert_eq!(tabs.tab(), PERSONAL);
    assert!(tabs.select(SHARED));
    for page in 0..3u8 {
        tabs.set_page(page);
        assert_eq!(tabs.page(), page);
        assert_eq!(tabs.gold(), Some(250_000));
    }
    tabs.set_page(3);
    assert_eq!(tabs.page(), 2, "Shared 1..3 clamps at page index 2");

    // Horadric Cube refused on Shared Stash; normal items & distinct unique charms allowed; duplicate unique charm refused.
    assert_eq!(shared_stash_item_allowed(Some("box"), false, &[]), Err(SharedStashItemRefusal::HoradricCube));
    assert_eq!(shared_stash_item_allowed(Some("cm1"), true, &[]), Ok(()));
    assert_eq!(shared_stash_item_allowed(Some("cm2"), true, &["cm1"]), Ok(()));
    assert_eq!(shared_stash_item_allowed(Some("cm3"), true, &["cm1", "cm2"]), Ok(()));
    assert_eq!(
        shared_stash_item_allowed(Some("cm1"), true, &["cm1"]),
        Err(SharedStashItemRefusal::DuplicateUniqueCharm),
    );
    assert_eq!(shared_stash_item_allowed(Some("cm1"), false, &["cm1"]), Ok(()), "non-unique small charms stack freely");
}

#[test]
fn stack_count_formatting_and_advanced_tab_filtering() {
    assert_eq!(format_stack_count(0), None);
    assert_eq!(format_stack_count(1), Some("1".into()));
    assert_eq!(format_stack_count(99), Some("99".into()));
    assert_eq!(format_stack_count(9_999), Some("9999".into()));
    assert_eq!(format_stack_count(10_000), Some("10k".into()));
    assert_eq!(format_stack_count(70_500), Some("70k".into()));
    assert_eq!(format_stack_count(1_500_000), Some("1M".into()));
    assert!(!is_advanced_tab(PERSONAL) && !is_advanced_tab(SHARED));
    assert!(is_advanced_tab(2) && is_advanced_tab(3) && is_advanced_tab(4) && !is_advanced_tab(5));

    let tree = serde_json::json!({
        "fields": { "backgroundFile": ["p", "s", "g", "m", "r"] },
        "children": [
            { "name": "advancedstash_gems", "children": [
                { "type": "AdvancedStashSlotWidget", "fields": { "itemCode": "gcv", "rect": { "x": 0, "y": 0, "width": 98, "height": 98 } } },
                { "type": "AdvancedStashSlotWidget", "fields": { "itemCode": "gcr", "rect": { "x": 98, "y": 0, "width": 98, "height": 98 } } }
            ] },
            { "name": "advancedstash_materials", "children": [
                { "type": "AdvancedStashSlotWidget", "fields": { "itemCode": "pk1", "rect": { "x": 0, "y": 0, "width": 98, "height": 98 } } }
            ] },
            { "name": "advancedstash_runes", "children": [
                { "type": "AdvancedStashSlotWidget", "fields": { "itemCode": "r01", "rect": { "x": 0, "y": 0, "width": 98, "height": 98 } } },
                { "type": "AdvancedStashSlotWidget", "fields": { "itemCode": "r33", "rect": { "x": 98, "y": 0, "width": 98, "height": 98 } } }
            ] }
        ]
    });
    let layout = StashTabsLayout::from_tree(&tree, &Profile::default()).unwrap();
    assert_eq!(layout.tab_for_code("GCV "), Some(2));
    assert_eq!(layout.tab_for_code("pk1"), Some(3));
    assert_eq!(layout.tab_for_code(" R33"), Some(4));
    assert_eq!(layout.tab_for_code("box"), None);
    assert_eq!(layout.tab_for_code("  "), None);

    let mut tabs = StashTabs::default();
    tabs.load(|| tree.clone(), &Profile::default());
    // Edition 2 (Shared only, no RotW stackables): advanced tabs remain disabled and return no filtered slots.
    tabs.set_caps(StashCaps { shared_pages: 3, advanced: None, shared_gold: Some(100), cube: true });
    assert!(tabs.select(SHARED));
    assert!(!tabs.select(2) && !tabs.select(3) && !tabs.select(4));
    assert!(tabs.filter_slots(2, "", false).is_empty());

    // Edition 3 (RotW stackables active): case-insensitive counts, code query and non-empty filtering.
    tabs.set_caps(StashCaps {
        shared_pages: 5,
        advanced: Some(vec![
            AdvancedCount { code: " GCV ".into(), count: 12, icon: None },
            AdvancedCount { code: "R33".into(), count: 3, icon: None },
        ]),
        shared_gold: Some(2_500_000),
        cube: true,
    });
    assert_eq!(tabs.slot_count("gcv"), 12);
    assert_eq!(tabs.slot_count("GCR"), 0);
    assert_eq!(tabs.slot_count("r33 "), 3);
    assert_eq!(tabs.filter_slots(2, "", false), vec![("gcv".into(), 12), ("gcr".into(), 0)]);
    assert_eq!(tabs.filter_slots(2, "", true), vec![("gcv".into(), 12)]);
    assert_eq!(tabs.filter_slots(4, "33", false), vec![("r33".into(), 3)]);
    assert_eq!(tabs.filter_slots(4, "01", true), vec![]);
    assert!(tabs.filter_slots(PERSONAL, "", false).is_empty());
    assert!(tabs.filter_slots(SHARED, "", false).is_empty());
}
