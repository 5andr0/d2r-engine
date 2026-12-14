//! Panel slot CPU tests.
//! - `installed_*`: the panel layouts and profile read from the local game (GameFiles or CASC, `D2R_GAME`); skipped
//!   with a note when no game files are found. Expected values: host 3.3.93847.
//! - the others: small authored fixtures (no game data).
use super::*;
use crate::assets::GameReader;
use crate::jsonc::parse;

use super::PanelKind::*;

fn profile() -> Profile {
    Profile::from_value(
        parse(
            r#"{ "LeftPanelAnchor": { "x": 0.0, "y": 0.397 }, "RightPanelAnchor": { "x": 1.0, "y": 0.397 },
                 "LeftPanelRect": { "x": 236, "y": -651, "width": 1162, "height": 1507 },
                 "RightPanelRect": { "x": -1394, "y": -651, "width": 1162, "height": 1507 } }"#,
        )
        .unwrap(),
    )
}

/// A panel root as the installed files write it.
fn tree(side: &str, priority: Option<i64>) -> Value {
    let p = priority.map(|p| format!(r#""priority": {p},"#)).unwrap_or_default();
    parse(&format!(r#"{{ "type": "Panel", "fields": {{ {p} "rect": "${side}PanelRect", "anchor": "${side}PanelAnchor" }} }}"#)).unwrap()
}

const ADVANCED: &str = r#"{ "type": "AdvancedStatsPanel", "fields": { "rect": { "x": 1398, "y": -651 }, "anchor": "$LeftPanelAnchor" },
    "children": [ { "type": "ImageWidget", "name": "Background" },
                  { "type": "ClickCatcherWidget", "name": "ClickCatcher", "fields": { "rect": { "width": 875, "height": 1500 } } } ] }"#;

fn slots() -> PanelSlots {
    let p = profile();
    let mut places = Vec::new();
    for (k, side, prio) in [
        (Character, "Left", None),
        (QuestLog, "Left", None),
        (Hireling, "Left", None),
        (Waypoints, "Left", None),
        (Inventory, "Right", None),
        (SkillTree, "Right", None),
        (Stash, "Left", Some(5)),
        (Cube, "Left", Some(10)),
    ] {
        places.push(PanelPlace::from_tree(k, &tree(side, prio), &p).unwrap());
    }
    places.push(PanelPlace::from_tree(AdvancedStats, &parse(ADVANCED).unwrap(), &p).unwrap());
    PanelSlots::from_places(places)
}

const WIDE: f32 = 3840.; // 16:9
fn open(kind: PanelKind) -> OpenPanel {
    OpenPanel { kind, modal: false }
}

#[test]
fn places_come_from_the_slot_variables() {
    let s = slots();
    let c = s.place(Character).unwrap();
    assert_eq!((c.slot(), c.rect_var.as_deref(), c.priority, c.span(WIDE)), (Some(Slot::Left), Some(LEFT_SLOT), None, [236., 1398.]));
    assert_eq!(s.place(Inventory).map(|p| (p.slot(), p.span(WIDE))), Some((Some(Slot::Right), [2446., 3608.])));
    let a = s.place(AdvancedStats).unwrap();
    assert_eq!((a.slot(), a.rect_var.as_deref(), a.rect.w, a.span(WIDE)), (None, None, 875., [1398., 2273.]));
    assert_eq!(s.place(Cube).and_then(|p| p.priority), Some(10));
    assert_eq!(layout_width(1920., 1080.), 3840.);
    assert_eq!(layout_width(1., 0.), 0.);
    assert!(PanelPlace::from_tree(Party, &parse(r#"{ "fields": { "rect": { "x": 1 } } }"#).unwrap(), &profile()).is_err(), "no width");
}

#[test]
fn same_slot_closes_other_slot_keeps() {
    let s = slots();
    let all = [open(QuestLog), open(Hireling), open(Waypoints), open(Inventory), open(Character)];
    // the opening panel itself is skipped
    assert_eq!(s.to_close(Character, &all, WIDE), vec![QuestLog, Hireling, Waypoints]);
    assert_eq!(s.decide_one(Character, open(Inventory), WIDE), Decision::Keep(KeepReason::Separate));
    assert_eq!(s.to_close(SkillTree, &[open(Inventory), open(Waypoints)], WIDE), vec![Inventory]);
    assert_eq!(s.to_close(Inventory, &[open(SkillTree)], WIDE), vec![SkillTree]);
    assert_eq!(s.to_close(Waypoints, &[open(Character), open(QuestLog), open(SkillTree)], WIDE), vec![Character, QuestLog]);
}

#[test]
fn priorities_companions_modals_and_narrow_outputs_stay_unresolved() {
    let s = slots();
    assert_eq!(s.decide_one(Character, open(Stash), WIDE), Decision::Unresolved(Unresolved::Stacked { opening: None, open: Some(5) }));
    assert_eq!(s.decide_one(Stash, open(QuestLog), WIDE), Decision::Unresolved(Unresolved::Stacked { opening: Some(5), open: None }));
    assert_eq!(s.decide_one(Cube, open(Stash), WIDE), Decision::Unresolved(Unresolved::Stacked { opening: Some(10), open: Some(5) }));
    assert_eq!(s.decide_one(Stash, open(Inventory), WIDE), Decision::Keep(KeepReason::Separate));
    // the companion
    assert_eq!(s.decide_one(Character, open(AdvancedStats), WIDE), Decision::Keep(KeepReason::Companion));
    assert_eq!(s.decide_one(AdvancedStats, open(Character), WIDE), Decision::Keep(KeepReason::Companion));
    assert_eq!(s.decide_one(QuestLog, open(AdvancedStats), WIDE), Decision::Unresolved(Unresolved::CompanionFollowsOwner));
    assert_eq!(s.decide_one(AdvancedStats, open(Inventory), WIDE), Decision::Keep(KeepReason::Separate));
    // 4:3 (2880 units): the companion reaches under the right slot; 5:4 (2700): the two slots overlap
    assert_eq!(s.decide_one(AdvancedStats, open(Inventory), 2880.), Decision::Unresolved(Unresolved::Overlap));
    assert_eq!(s.decide_one(Character, open(Inventory), 2880.), Decision::Keep(KeepReason::Separate));
    assert_eq!(s.decide_one(Character, open(Inventory), 2700.), Decision::Unresolved(Unresolved::Overlap));
    // a panel whose modal holds the input is never closed
    assert_eq!(s.decide_one(SkillTree, OpenPanel { kind: Inventory, modal: true }, WIDE), Decision::Unresolved(Unresolved::ModalHoldsInput));
    assert!(s.to_close(SkillTree, &[OpenPanel { kind: Inventory, modal: true }], WIDE).is_empty());
    // a place that was not read
    assert_eq!(s.decide_one(Party, open(Character), WIDE), Decision::Unresolved(Unresolved::NotLoaded));
    assert_eq!(PanelSlots::default().decide_one(Character, open(QuestLog), WIDE), Decision::Unresolved(Unresolved::NotLoaded));
}

#[test]
fn installed_places_and_decisions() {
    let reader = GameReader::new().unwrap_or_else(|e| panic!("the installed game files: {e}"));
    let assets = Assets::load(Box::new(reader)).unwrap_or_else(|e| panic!("installed UI assets: {e}"));
    let (s, missing) = PanelSlots::load(&assets);
    assert!(missing.is_empty(), "{missing:?}");
    for k in [Character, QuestLog, Hireling, Waypoints, Stash, Cube, Vendor, Trade, Party] {
        assert_eq!(s.place(k).and_then(PanelPlace::slot), Some(Slot::Left), "{k:?}");
    }
    for k in [Inventory, SkillTree] {
        assert_eq!(s.place(k).and_then(PanelPlace::slot), Some(Slot::Right), "{k:?}");
    }
    let prio = |k| s.place(k).and_then(|p| p.priority);
    assert_eq!([Character, QuestLog, Hireling, Waypoints, Inventory, SkillTree].map(prio), [None; 6]);
    assert_eq!([Stash, Vendor, Trade, Party, Cube].map(prio), [Some(5), Some(5), Some(5), Some(5), Some(10)]);
    let a = s.place(AdvancedStats).unwrap();
    assert_eq!((a.slot(), a.span(WIDE)), (None, [1398., 2273.]));
    let six = [open(Character), open(QuestLog), open(Hireling), open(Waypoints), open(Inventory), open(SkillTree)];
    assert_eq!(s.to_close(Hireling, &six, WIDE), vec![Character, QuestLog, Waypoints]);
    assert_eq!(s.to_close(SkillTree, &six, WIDE), vec![Inventory]);
}
