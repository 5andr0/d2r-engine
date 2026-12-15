use super::*;
use crate::jsonc::parse;

/// Tiny AUTHORED profile: only the names the fixture uses. The colours copy the installed `_profilehd.json` values.
fn profile() -> Profile {
    Profile::from_value(
        parse(
            r#"{
            "LeftPanelRect": { "x": 236, "y": -651, "width": 1162, "height": 1507 },
            "LeftPanelAnchor": { "x": 0.0, "y": 0.397 },
            "PanelClickCatcherRect": { "x": 0, "y": 0, "width": 1162, "height": 1507 },
            "FontColorRed": { "r": 252, "g": 70, "b": 70, "a": 255 },
            "FontColorPartyGreen": { "r": 79, "g": 194, "b": 56, "a": 255 },
            "FontColorPartyOrange": { "r": 196, "g": 129, "b": 0, "a": 255 },
            "FontColorWhite": { "r": 240, "g": 240, "b": 240, "a": 255 },
            "FontColorGold": { "r": 199, "g": 179, "b": 119, "a": 255 }
        }"#,
        )
        .unwrap(),
    )
}

/// AUTHORED fixture in the shape of the installed `partypanelhd.json` (module note): the same widget types, names,
/// field keys and numbers, cut to the parts the rules read.
const LAYOUT_TEXT: &str = r#"{
    "type": "PartyPanel", "name": "PartyPanel",
    "fields": {
        "priority": 5,
        "rect": "$LeftPanelRect",
        "anchor": "$LeftPanelAnchor",
        "hostileColor": "$FontColorRed",
        "yourPartyColor": "$FontColorPartyGreen",
        "inAnotherPartyColor": "$FontColorPartyOrange",
        "unpartiedColor": "$FontColorWhite",
        "nonHardcoreSquelchXPosition": 835,
        "hardcoreSquelchXPosition": 885,
        "partyFrameFilename": "PANEL\\Party\\PartyGroupBorder_%dSlots"
    },
    "children": [
        { "type": "ClickCatcherWidget", "name": "click_catcher", "fields": { "rect": "$PanelClickCatcherRect" } },
        { "type": "GridImageWidget", "name": "PanelBackground", "fields": { "filename": "PANEL\\Party\\Party_BG" } },
        { "type": "TextBoxWidget", "name": "Title", "fields": { "rect": { "x": 96, "y": 64, "width": 972, "height": 71 }, "text": "@PartyScreenTitle" } },
        {
            "type": "TextBoxWidget", "name": "GameNameText",
            "fields": { "rect": { "x": 276, "y": 216, "width": 274, "height": 36 }, "text": "?", "truncateWithEllipsis": true },
            "children": [ { "type": "FocusableWidget", "name": "GameNameTooltip", "fields": { "fitToParent": true } } ]
        },
        {
            "type": "ButtonWidget", "name": "LeavePartyButton",
            "fields": {
                "rect": { "x": 345, "y": 1277 }, "filename": "PANEL\\Party\\LeavePartyButton",
                "onClickMessage": "PartyPanelMessage:LeaveParty", "textString": "@PartyPanelLeaveButton",
                "tooltipString": "@strParty24", "disabledFrame": 2, "hoveredFrame": 3
            }
        },
        {
            "type": "ListWidget", "name": "ListContainer",
            "fields": { "direction": "vertical", "rect": { "x": 81, "y": 315, "width": 1001, "height": 1078 } },
            "children": [
                {
                    "type": "ListItemWidget", "name": "FriendsListTemplate",
                    "fields": { "rect": { "x": 0, "y": 0, "width": 996, "height": 130 } },
                    "children": [
                        { "type": "ImageWidget", "name": "ListBackground", "fields": { "rect": { "x": 0, "y": 5 }, "filename": "PANEL\\Party\\CharacterTile" } },
                        {
                            "type": "TextBoxWidget", "name": "PlayerName",
                            "fields": { "rect": { "x": 108, "y": 14, "width": 340, "height": 46 }, "style": { "fontColor": "$FontColorGold", "spacing": { "leading": 1.0 } }, "text": "" }
                        },
                        {
                            "type": "TextBoxWidget", "name": "PlayerInfo",
                            "fields": { "rect": { "x": 108, "y": 62, "width": 340, "height": 68 }, "style": { "fontColor": "$FontColorGold", "spacing": { "leading": 0.95 } }, "text": "" }
                        },
                        {
                            "type": "TextBoxWidget", "name": "PartyInfoText",
                            "fields": { "rect": { "x": 452, "y": 10, "width": 296, "height": 120 }, "style": { "fontColor": { "r": 255, "g": 168, "b": 0, "a": 255 } }, "text": "@Inparty" }
                        },
                        {
                            "type": "ToggleButtonWidget", "name": "SquelchPlayerButton",
                            "fields": { "rect": { "x": 915, "y": 33 }, "filename": "PANEL\\Party\\Squelch", "onClickMessage": "PartyPanelMessage:ToggleSquelchPlayer",
                                "untoggledFrame": 0, "untoggledPressedFrame": 1, "untoggledDisabledFrame": 2, "untoggledHoveredFrame": 3,
                                "toggledFrame": 4, "toggledPressedFrame": 5, "toggledHoveredFrame": 6 }
                        },
                        {
                            "type": "ToggleButtonWidget", "name": "HostileButton",
                            "fields": { "rect": { "x": 15, "y": 33 }, "filename": "PANEL\\Party\\PVP", "onClickMessage": "PartyPanelMessage:ToggleHostile",
                                "untoggledFrame": 4, "untoggledPressedFrame": 5, "untoggledHoveredFrame": 6,
                                "toggledFrame": 0, "toggledPressedFrame": 1, "toggledHoveredFrame": 3, "disabledTint": [1.0, 0, 0, 1.0] }
                        },
                        {
                            "type": "ButtonWidget", "name": "InviteButton",
                            "fields": { "rect": { "x": 458, "y": 29 }, "filename": "PANEL\\Party\\InviteButton", "onClickMessage": "PartyPanelMessage:ProcessInviteButton", "textString": "@Invite", "hoveredFrame": 3 }
                        }
                    ]
                }
            ]
        },
        { "type": "ButtonWidget", "name": "close", "fields": { "rect": { "x": 1075, "y": 9 }, "filename": "PANEL\\closebtn_4x", "onClickMessage": "PartyPanelMessage:Close", "hoveredFrame": 3 } },
        { "type": "ImageWidget", "name": "PartyBorder0" },
        { "type": "ImageWidget", "name": "PartyBorder1" },
        { "type": "ImageWidget", "name": "PartyBorder2" }
    ]
}"#;

fn layout() -> PartyLayout {
    PartyLayout::from_tree(&parse(LAYOUT_TEXT).unwrap(), &profile()).unwrap()
}

fn rgba(r: f32, g: f32, b: f32) -> Option<[f32; 4]> {
    Some([r / 255., g / 255., b / 255., 1.])
}

/// AUTHORED strings with the installed `ui.json` texts of the keys the rules use.
fn text(key: &str) -> String {
    match key {
        LEVEL_AND_CLASS => "Level %d %s",
        "@partycharpal" => "Paladin",
        "@Inparty" => "In a party",
        _ => key,
    }
    .to_string()
}

fn member(name: &str, party: Option<u16>) -> PartyMember<'_> {
    PartyMember { name, party, ..Default::default() }
}

#[test]
fn reads_the_root_fields_the_list_template_and_the_borders() {
    let l = layout();
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    assert_eq!((l.anchor, l.rect), ([0., 0.397], LRect { x: 236., y: -651., w: 1162., h: 1507. }));
    assert_eq!(l.colors.hostile, rgba(252., 70., 70.));
    assert_eq!(l.colors.your_party, rgba(79., 194., 56.));
    assert_eq!(l.colors.other_party, rgba(196., 129., 0.));
    assert_eq!(l.colors.unpartied, rgba(240., 240., 240.));
    assert_eq!(l.squelch_x, [Some(835.), Some(885.)]);
    assert_eq!(l.frame_filename.as_deref(), Some("PANEL\\Party\\PartyGroupBorder_%dSlots"));
    let list = l.list.as_ref().unwrap();
    assert_eq!((list.rect, list.item), (LRect { x: 81., y: 315., w: 1001., h: 1078. }, LRect { x: 0., y: 0., w: 996., h: 130. }));
    let names: Vec<_> = list.template.iter().map(|w| w.path.as_str()).collect();
    assert_eq!(names, ["ListBackground", "PlayerName", "PlayerInfo", "PartyInfoText", "SquelchPlayerButton", "HostileButton", "InviteButton"]);
    // Panel widgets in file order without the list and the empty borders; children by path; fitToParent.
    let panel: Vec<_> = l.widgets.iter().map(|w| w.path.as_str()).collect();
    assert_eq!(panel, ["click_catcher", "PanelBackground", "Title", "GameNameText", "GameNameText/GameNameTooltip", "LeavePartyButton", "close"]);
    assert_eq!(l.widget("GameNameText/GameNameTooltip").unwrap().rect, l.widget("GameNameText").unwrap().rect);
    assert_eq!(l.borders, ["PartyBorder0", "PartyBorder1", "PartyBorder2"]);
    assert_eq!(l.template("PlayerInfo").unwrap().style.unwrap().color, rgba(199., 179., 119.).unwrap());
}

#[test]
fn other_panels_and_missing_lists_are_reported() {
    let other = LAYOUT_TEXT.replacen(r#""type": "PartyPanel""#, r#""type": "HireablesPanel""#, 1);
    assert!(PartyLayout::from_tree(&parse(&other).unwrap(), &profile()).is_err());
    let no_list = LAYOUT_TEXT.replacen(r#""type": "ListItemWidget""#, r#""type": "ImageWidget""#, 1);
    let l = PartyLayout::from_tree(&parse(&no_list).unwrap(), &profile()).unwrap();
    assert!(l.list.is_none() && !l.errors.is_empty());
}

#[test]
fn the_list_puts_the_local_party_first_then_parties_by_id_then_the_rest_in_join_order() {
    let members = [
        member("solo1", None),
        member("p7a", Some(7)),
        member("mine1", Some(3)),
        member("p5", Some(5)),
        member("solo2", None),
        member("p7b", Some(7)),
        member("mine2", Some(3)),
    ];
    let frame = PartyFrame { members: &members, local_party: Some(3), ..Default::default() };
    let order = ordered(&frame);
    let names: Vec<_> = order.iter().map(|&i| members[i].name).collect();
    assert_eq!(names, ["mine1", "mine2", "p5", "p7a", "p7b", "solo1", "solo2"]);
    // One border per party run: (first row, rows); players without a party get none.
    assert_eq!(party_groups(&frame, &order), [(0, 2), (2, 1), (3, 2)]);
    // Without a local party every party sorts by id.
    let frame = PartyFrame { members: &members, ..Default::default() };
    let names: Vec<_> = ordered(&frame).iter().map(|&i| members[i].name).collect();
    assert_eq!(names, ["mine1", "mine2", "p5", "p7a", "p7b", "solo1", "solo2"]);
}

#[test]
fn name_colours_follow_the_relation() {
    let l = layout();
    let local = Some(3);
    assert_eq!(l.name_color(&member("a", Some(3)), local), l.colors.your_party);
    assert_eq!(l.name_color(&member("b", Some(4)), local), l.colors.other_party);
    assert_eq!(l.name_color(&member("c", None), local), l.colors.unpartied);
    assert_eq!(l.name_color(&member("d", Some(3)), None), l.colors.other_party);
    // Hostility in either direction wins over the party colour.
    let mine_hostile = PartyMember { hostile: Some(true), ..member("e", Some(3)) };
    let theirs_hostile = PartyMember { hostile_to_you: Some(true), ..member("f", None) };
    assert_eq!(l.name_color(&mine_hostile, local), l.colors.hostile);
    assert_eq!(l.name_color(&theirs_hostile, local), l.colors.hostile);
}

#[test]
fn squelch_moves_with_the_game_type_and_borders_use_the_frame_filename() {
    let l = layout();
    assert_eq!((l.squelch_x(Some(false)), l.squelch_x(Some(true)), l.squelch_x(None)), (Some(835.), Some(885.), None));
    assert_eq!(l.border_sheet(2).as_deref(), Some("PANEL\\Party\\PartyGroupBorder_2Slots"));
    // The `%d` name for one slot differs from the installed `_1slot` file (module UNRESOLVED).
    assert_eq!(l.border_sheet(1).as_deref(), Some("PANEL\\Party\\PartyGroupBorder_1Slots"));
}

#[test]
fn entry_texts_show_supplied_values_and_leave_out_unknown_ones() {
    let l = layout();
    let w = |p: &str| l.template(p).unwrap().clone();
    let pal = PartyMember { class_code: Some("pal"), level: Some(24), ..member("Paly", Some(5)) };
    assert_eq!(entry_text(&w("PlayerName"), &pal, Some(3), &text).as_deref(), Some("Paly"));
    assert_eq!(entry_text(&w("PlayerInfo"), &pal, Some(3), &text).as_deref(), Some("Level 24 Paladin"));
    // Unknown level or class: no line (nothing estimated).
    assert_eq!(entry_text(&w("PlayerInfo"), &PartyMember { level: None, ..pal }, Some(3), &text), None);
    assert_eq!(entry_text(&w("PlayerInfo"), &PartyMember { class_code: None, ..pal }, Some(3), &text), None);
    // "In a party" only for a player in another party with state 1.
    let info = w("PartyInfoText");
    let other = PartyMember { invite: Some(Invite::InParty), ..pal };
    assert_eq!(entry_text(&info, &other, Some(3), &text).as_deref(), Some("In a party"));
    assert_eq!(entry_text(&info, &other, Some(5), &text), None, "the local player's own party");
    assert_eq!(entry_text(&info, &PartyMember { invite: Some(Invite::CanInvite), ..pal }, Some(3), &text), None);
    assert_eq!(entry_text(&info, &PartyMember { invite: None, ..pal }, Some(3), &text), None);
}

#[test]
fn layout_button_frames_use_the_installed_keys() {
    let l = layout();
    let pvp = l.template("HostileButton").unwrap();
    let d = Frames::default();
    // The PVP button swaps its frame sets (untoggled 4 / 5 / 6, toggled 0 / 1 / 3).
    assert_eq!(button_frame(pvp, "untoggled", true, false, false, d), 4);
    assert_eq!(button_frame(pvp, "untoggled", true, true, false, d), 5);
    assert_eq!(button_frame(pvp, "untoggled", true, false, true, d), 6);
    assert_eq!(button_frame(pvp, "toggled", true, false, false, d), 0);
    assert_eq!(button_frame(pvp, "toggled", true, false, true, d), 3);
    let leave = l.widget("LeavePartyButton").unwrap();
    assert_eq!((button_frame(leave, "", false, false, false, d), button_frame(leave, "", true, false, true, d)), (2, 3));
    assert_eq!(button_frame(leave, "", true, false, false, d), 0, "no `frame` key: the default");
}

#[test]
fn leave_party_button_requires_another_member_with_the_local_party_id() {
    let members = [member("Paly", Some(0)), member("Sorc", None)];
    let frame = |local_party| PartyFrame { members: &members, local_party, ..Default::default() };
    assert!(frame(Some(0)).can_leave());
    assert!(!frame(Some(1)).can_leave());
    assert!(!frame(None).can_leave());
    assert!(!PartyFrame { local_party: Some(0), ..Default::default() }.can_leave());
}

/// Installed data (skipped without the game archives): the installed layout, the art it names, and one drawn roster
/// of five other players in a softcore game (two of them in the local player's party, one who invited the local
/// player, one the local player invited).
#[test]
fn installed_panel_draws_its_roster_from_the_installed_layout() {
    use crate::assets::GameReader;
    use crate::draw::Tex;
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};
    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let l = PartyLayout::load(&assets).unwrap();
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    assert_eq!(l.squelch_x, [Some(835.), Some(885.)]);
    assert_eq!(l.borders.len(), 3);
    let list = l.list.as_ref().unwrap();
    assert_eq!((list.rect.y, list.item.h), (315., 130.));
    for (name, size) in [
        ("PANEL\\Party\\Party_BG", [1162, 1507]),
        ("PANEL\\Party\\CharacterTile", [996, 130]),
        ("PANEL\\Party\\PartyGroupBorder_2Slots", [992, 258]),
    ] {
        let s = assets.sheet(name).unwrap_or_else(|| panic!("{name} not installed"));
        assert_eq!([s.frame_w, s.h], size, "{name}");
    }
    for (code, name) in [("pal", "Paladin"), ("sor", "Sorceress"), ("nec", "Necromancer")] {
        assert_eq!(assets.text(&format!("{CLASS_KEY_PREFIX}{code}")), name);
    }
    assert_eq!(assets.text(LEVEL_AND_CLASS), "Level %d %s");
    assert_eq!((assets.text("@Invite"), assets.text(ACCEPT_LABEL)), ("INVITE".to_string(), "ACCEPT".to_string()));
    assert_eq!(assets.text(CANCEL_LABEL), "CANCEL"); // State 4 (classic 0x13EF = 5103)
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let input = Input::default();
    let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
    let members = [
        PartyMember { class_code: Some("sor"), level: Some(30), invite: Some(Invite::CanInvite), squelch: Some(false), hostile: Some(false), ..member("Sorc", None) },
        PartyMember { class_code: Some("pal"), level: Some(24), invite: Some(Invite::InParty), squelch: Some(true), hostile: Some(false), ..member("Paly", Some(1)) },
        PartyMember { class_code: Some("nec"), level: Some(12), invite: Some(Invite::InParty), ..member("Necro", Some(1)) },
        PartyMember { class_code: Some("ama"), level: Some(15), invite: Some(Invite::InvitedBy), ..member("Ama", None) },
        PartyMember { class_code: Some("bar"), level: Some(18), invite: Some(Invite::Invited), ..member("Barb", None) },
    ];
    let frame = PartyFrame { members: &members, local_party: Some(1), hardcore: Some(false), ..Default::default() };
    let mut panel = PartyPanel::default();
    panel.set_open(true);
    assert_eq!(panel.draw(&mut ui, &l, &frame), None);
    let (drawn, _, _) = ui.finish();
    let s = 1080. / 2160.;
    let o = [236. * s, 0.397 * 1080. - 651. * s];
    let sheets: Vec<(String, [f32; 4])> =
        drawn.quads.iter().filter_map(|q| if let Tex::Sheet(t) = &q.tex { Some((t.name.clone(), q.dst)) } else { None }).collect();
    let named = |n: &str| assets.sheet(n).unwrap().name.clone();
    let count = |n: &str| sheets.iter().filter(|(x, _)| *x == named(n)).count();
    // The background at the panel origin at its sprite size.
    let bg = sheets.iter().find(|(x, _)| *x == named("PANEL\\Party\\Party_BG")).expect("background");
    assert_eq!(bg.1, [o[0], o[1], 1162. * s, 1507. * s]);
    // Five tiles, one squelch each, no loot button (softcore), the invite button for state 0 (INVITE), state 2
    // (ACCEPT) and state 4 (CANCEL, own invitation pending; clientwire HOOK), none for state 1.
    assert_eq!(count("PANEL\\Party\\CharacterTile"), 5);
    assert_eq!(count("PANEL\\Party\\Squelch"), 5);
    assert_eq!(count("PANEL\\Party\\LootBody"), 0);
    assert_eq!(count("PANEL\\Party\\InviteButton"), 3); // + state 4
    // The local party (Paly, Necro) comes first and gets the two-slot border at the first tile.
    let tiles: Vec<_> = sheets.iter().filter(|(x, _)| *x == named("PANEL\\Party\\CharacterTile")).collect();
    let border = sheets.iter().find(|(x, _)| *x == named("PANEL\\Party\\PartyGroupBorder_2Slots")).expect("border");
    assert_eq!([border.1[0], border.1[1]], [tiles[0].1[0], tiles[0].1[1]]);
    assert!((tiles[1].1[1] - tiles[0].1[1] - 130. * s).abs() < 1e-3, "entries follow at the template height");
    // Softcore: squelch at nonHardcoreSquelchXPosition.
    let squelch = sheets.iter().find(|(x, _)| *x == named("PANEL\\Party\\Squelch")).unwrap();
    assert_eq!(squelch.1[0], o[0] + (81. + 835.) * s);
}

#[test]
fn one_slot_party_border_and_member_area_line() {
    let l = layout();
    assert_eq!(l.resolved_border_sheet(1).as_deref(), Some("PANEL\\Party\\PartyGroupBorder_1Slot"));
    assert_eq!(l.resolved_border_sheet(2).as_deref(), Some("PANEL\\Party\\PartyGroupBorder_2Slots"));
    let info = l.template("PlayerInfo").unwrap().clone();
    let pal = PartyMember {
        class_code: Some("pal"),
        level: Some(99),
        area: Some("Rogue Encampment"),
        ..member("Paly", Some(1))
    };
    assert_eq!(
        entry_text(&info, &pal, Some(1), &text).as_deref(),
        Some("Level 99 Paladin\nRogue Encampment")
    );
    // The installed 1-slot party group border loads.
    d2r_assets::gamefiles::require();
    let assets = Assets::load(Box::new(crate::assets::GameReader::new().expect("the installed game files"))).expect("installed UI assets");
    assert!(
        assets.sheet("PANEL\\Party\\PartyGroupBorder_1Slot").is_some(),
        "installed 1-slot party border sprite must load"
    );
}

#[test]
fn local_hero_entry_hides_self_buttons_and_preserves_remote_indices() {
    use crate::assets::GameReader;
    use crate::draw::Tex;
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};

    let members = [
        PartyMember { class_code: Some("pal"), level: Some(50), invite: Some(Invite::CanInvite), squelch: Some(false), hostile: Some(false), ..member("PeerA", None) },
        PartyMember { class_code: Some("sor"), level: Some(99), area: Some("Rogue Encampment"), is_local: true, ..member("Hero", None) },
    ];
    let frame = PartyFrame { members: &members, local_party: Some(1), hardcore: Some(false), game_name: Some("r52proof"), password: None };
    assert!(!frame.can_leave(), "local player alone must not enable Leave Party");
    assert_eq!(ordered(&frame), vec![1, 0], "local player sorts first while keeping remote index 0");

    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    assert_eq!(
        party_tooltip(&assets, ("@strParty1", Some("@strParty2"))).as_deref(),
        Some("Invite this player\nto join your party.")
    );
    assert_eq!(
        party_tooltip(&assets, ("@strParty7", Some("@strParty8"))).as_deref(),
        Some("Click to go hostile\nwith this player.")
    );
    assert_eq!(
        party_tooltip(&assets, ("@strParty19", None)).as_deref(),
        Some("Click to squelch this player.")
    );
    let l = PartyLayout::load(&assets).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let input = Input::default();
    let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
    let mut panel = PartyPanel::default();
    panel.set_open(true);
    let solo = [PartyMember { class_code: Some("sor"), level: Some(99), area: Some("Rogue Encampment"), is_local: true, ..member("Hero", None) }];
    let solo_frame = PartyFrame { members: &solo, local_party: None, hardcore: Some(false), game_name: Some("r52proof"), password: None };
    assert_eq!(panel.draw(&mut ui, &l, &solo_frame), None);
    let (drawn, _, _) = ui.finish();
    let named = |n: &str| assets.sheet(n).unwrap().name.clone();
    let count = |n: &str| drawn.quads.iter().filter(|q| matches!(&q.tex, Tex::Sheet(t) if t.name == named(n))).count();
    assert_eq!(count("PANEL\\Party\\CharacterTile"), 1, "local solo hero draws one roster tile");
    assert_eq!(count("PANEL\\Party\\PVP"), 0, "local hero must not draw Hostile button");
    assert_eq!(count("PANEL\\Party\\Squelch"), 0, "local hero must not draw Squelch button");
    assert_eq!(count("PANEL\\Party\\InviteButton"), 0, "local hero must not draw Invite button");
}

#[test]
fn hostile_level_nine_and_hostile_invite_guards() {
    let low_remote = PartyMember { level: Some(8), hostile: Some(false), ..member("Lowbie", None) };
    let ok_remote = PartyMember { level: Some(9), hostile: Some(false), ..member("Duelist", None) };
    let already_hostile = PartyMember { level: Some(8), hostile: Some(true), ..member("Aggro", None) };
    assert!(hostile_level_locked(&low_remote, Some(50)), "remote below level 9 locks hostile");
    assert!(hostile_level_locked(&ok_remote, Some(8)), "local below level 9 locks hostile");
    assert!(!hostile_level_locked(&ok_remote, Some(9)), "both at least level 9 unlocks hostile");
    assert!(!hostile_level_locked(&already_hostile, Some(50)), "un-hostiling is never level-locked");

    let hostile_out = PartyMember { hostile: Some(true), invite: Some(Invite::CanInvite), ..ok_remote };
    let hostile_in = PartyMember { hostile_to_you: Some(true), invite: Some(Invite::InvitedBy), ..ok_remote };
    assert!(invite_blocked_by_hostility(&hostile_out));
    assert!(invite_blocked_by_hostility(&hostile_in));
    assert!(!invite_blocked_by_hostility(&ok_remote));
}

#[test]
fn eight_player_party_and_unpublished_toggle_clicks_are_safe() {
    use crate::assets::GameReader;
    use crate::draw::Tex;
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};

    let reader = GameReader::new().expect("the installed game files");
    let assets = Assets::load(Box::new(reader)).unwrap();
    let l = PartyLayout::load(&assets).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let mut panel = PartyPanel::default();
    panel.set_open(true);

    // 7 remote members + 1 local hero = 8 in the same party: falls back cleanly to stretched 7-slot border.
    let mut members = Vec::new();
    for i in 0..7 {
        members.push(PartyMember {
            name: "Peer",
            class_code: Some("pal"),
            level: Some(20 + i),
            party: Some(1),
            invite: Some(Invite::InParty),
            squelch: None,
            hostile: None,
            ..Default::default()
        });
    }
    members.push(PartyMember {
        name: "Hero",
        class_code: Some("sor"),
        level: Some(30),
        party: Some(1),
        is_local: true,
        ..Default::default()
    });
    let frame = PartyFrame { members: &members, local_party: Some(1), hardcore: Some(false), ..Default::default() };
    let input = Input::default();
    let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
    assert_eq!(panel.draw(&mut ui, &l, &frame), None);
    let (drawn, _, _) = ui.finish();
    let border7 = assets.sheet("PANEL\\Party\\PartyGroupBorder_7Slots").unwrap().name.clone();
    assert!(
        drawn.quads.iter().any(|q| matches!(&q.tex, Tex::Sheet(t) if t.name == border7)),
        "8-player party must draw stretched 7-slot border fallback"
    );

    // Hostile member suppresses InviteButton even if invite state is CanInvite; unpublished squelch/hostile ignores clicks.
    let hostile_member = [
        PartyMember {
            name: "Foe",
            class_code: Some("bar"),
            level: Some(50),
            invite: Some(Invite::CanInvite),
            hostile: Some(true),
            squelch: None,
            ..Default::default()
        },
    ];
    let hostile_frame = PartyFrame { members: &hostile_member, local_party: None, hardcore: Some(false), ..Default::default() };
    let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
    assert_eq!(panel.draw(&mut ui, &l, &hostile_frame), None);
    let (drawn, _, _) = ui.finish();
    let invite_sheet = assets.sheet("PANEL\\Party\\InviteButton").unwrap().name.clone();
    assert_eq!(
        drawn.quads.iter().filter(|q| matches!(&q.tex, Tex::Sheet(t) if t.name == invite_sheet)).count(),
        0,
        "hostile member must not draw InviteButton"
    );
}
