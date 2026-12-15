//! Quest Log progress CPU tests.
//! - `installed_*`: `quests.json` / `ui.json` read from the local game (GameFiles or CASC, `D2R_GAME`); skipped with a
//!   note when no game files are found. Expected values: host 3.3.93847.
//! - the others: small authored records and messages (no game data).
use super::*;
use crate::assets::{Files, GameReader};
use crate::quest_log_panel::{DEFAULT_LANGUAGE, LOG_QUESTS, QuestNames};

/// A 96-byte record with the given (record index, word) pairs.
fn record(words: &[(u8, u16)]) -> QuestRecord {
    let mut b = [0u8; 96];
    for &(q, w) in words {
        let i = usize::from(q) * 2;
        b[i..i + 2].copy_from_slice(&w.to_le_bytes());
    }
    QuestRecord::from_bytes(&b).unwrap()
}

fn inputs<'a>(player: &'a QuestRecord, game: Option<&'a QuestRecord>, status: u8) -> PageInputs<'a> {
    PageInputs { player, game, status, den: None, soldiers: None, multiplayer: None }
}

fn key(p: Option<Page>) -> Option<&'static str> {
    p.and_then(|p| p.key())
}

const A: u16 = 1;
const C: u16 = 2;
const B: u16 = 1 << 13;

// ---- tables ----

#[test]
fn tables_cover_every_log_quest_once() {
    let mut records: Vec<u8> = STATE_TABLES.iter().map(|t| t.record).collect();
    let mut log: Vec<u8> = (0..LOG_QUESTS).filter_map(LogQuest::from_log_index).map(|q| q.record).collect();
    records.sort_unstable();
    log.sort_unstable();
    assert_eq!(records, log);
    // the quest ids follow the record order of each act (D2MOO D2Quests)
    assert_eq!(record_of_status_quest(1), Some(1));
    assert_eq!(record_of_status_quest(13), Some(TOMB_RECORD));
    assert_eq!(record_of_status_quest(0x20), Some(SOLDIERS_RECORD));
    assert_eq!(record_of_status_quest(0), None);
    // titles are the quest name keys
    for t in &STATE_TABLES {
        let q = (0..LOG_QUESTS).filter_map(LogQuest::from_log_index).find(|q| q.record == t.record).unwrap();
        assert_eq!(t.title(), q.name_key(), "record {}", t.record);
    }
    assert_eq!(state_table(DEN_RECORD).unwrap().text[4], "qstsa1q14");
    assert_eq!(state_table(TOMB_RECORD).unwrap().text[7], TRUE_TOMB_TEXT);
    assert_eq!(state_table(SOLDIERS_RECORD).unwrap().text[2], SOLDIERS_LEFT);
}

#[test]
fn counts_fill_the_d2r_template_or_append() {
    assert_eq!(fill_count("Monsters remaining: %d", 3), "Monsters remaining: 3");
    assert_eq!(fill_count("Rescue %d more Soldiers in the Frigid Highlands.", 12), "Rescue 12 more Soldiers in the Frigid Highlands.");
    assert_eq!(fill_count("Monsters remaining:", 3), "Monsters remaining: 3");
    assert_eq!(fill_count("", 4), "4");
}

// ---- the page rule ----

#[test]
fn general_flags_give_complete_previous_and_reward_pages() {
    let r = record(&[(2, A | B)]);
    assert_eq!(key(page(2, &inputs(&r, None, 7))), Some(COMPLETE));
    let r = record(&[(2, A)]);
    assert_eq!(key(page(2, &inputs(&r, None, 0))), Some(PREVIOUS));
    // B without A: the reward pending slot (record 2: slot 2 + 1) once C is set, else the status pages
    let r = record(&[(2, B | C)]);
    assert_eq!(key(page(2, &inputs(&r, None, 1))), Some(state_table(2).unwrap().text[3]));
    // C with bit 15: slot 10
    let r = record(&[(3, C | 0x8000)]);
    assert_eq!(key(page(3, &inputs(&r, None, 0))), Some(state_table(3).unwrap().text[10]));
    // Anya: bit 8 without bit 9 -> slot 6; neither -> slot 5
    let r = record(&[(37, C | 0x8000 | 0x100)]);
    assert_eq!(key(page(37, &inputs(&r, None, 0))), Some("qstsa5q35"));
    let r = record(&[(37, C | 0x8000)]);
    assert_eq!(key(page(37, &inputs(&r, None, 0))), Some("qstsa5q34"));
}

#[test]
fn status_zero_needs_the_game_flags_and_game_type() {
    let r = record(&[]);
    // unconfirmed game flags: no text
    assert_eq!(page(4, &inputs(&r, None, 0)), None);
    // no game flags set: blank
    let g = record(&[]);
    assert_eq!(page(4, &inputs(&r, Some(&g), 0)), None);
    // another player finished it (game bit 15): thank-you text once the game type is known
    let g = record(&[(4, 0x8000)]);
    assert_eq!(page(4, &inputs(&r, Some(&g), 0)), None);
    let mut i = inputs(&r, Some(&g), 0);
    i.multiplayer = Some(true);
    assert_eq!(key(page(4, &i)), Some(THANK_YOU_MULTI));
    i.multiplayer = Some(false);
    assert_eq!(key(page(4, &i)), Some(THANK_YOU));
}

#[test]
fn status_pages_use_the_table_and_speech() {
    let r = record(&[]);
    let g = record(&[]);
    let p = page(36, &inputs(&r, Some(&g), 1)).unwrap();
    assert_eq!(p, Page { text: PageText::Key("qstsa5q21"), speech: Some("A5Q2InitQualKehk") });
    // statuses past the table's quest strings and `qstsnull` slots give nothing
    assert_eq!(page(36, &inputs(&r, Some(&g), 8)), None);
    assert_eq!(page(36, &inputs(&r, Some(&g), 14)), None);
    assert_eq!(page(36, &inputs(&r, Some(&g), 15)), None);
    // the status pages without any flag need the game flags
    assert_eq!(page(36, &inputs(&r, None, 1)), None);
    // with a reward flag set they do not
    let r = record(&[(36, C)]);
    assert_eq!(key(page(36, &inputs(&r, None, 1))), Some("qstsa5q21"));
    // record 19 keeps a quest string in slot 14
    let r = record(&[]);
    assert_eq!(key(page(19, &inputs(&r, Some(&g), 14))), Some(COMPLETE));
    // Siege on Harrogath with C: status 0 reads as 4
    let r = record(&[(35, C)]);
    assert_eq!(key(page(35, &inputs(&r, None, 0))), Some("qsta5q14"));
    // Tools of the Trade (record 3) status 4 uses capitalized `Qstsyouarenot8`
    let r = record(&[]);
    assert_eq!(key(page(3, &inputs(&r, Some(&g), 4))), Some("Qstsyouarenot8"));
}

#[test]
fn den_of_evil_shows_the_confirmed_monster_count() {
    let r = record(&[]);
    let mut i = inputs(&r, None, 4);
    assert_eq!(page(DEN_RECORD, &i), None, "count unknown");
    i.den = Some(3);
    let p = page(DEN_RECORD, &i).unwrap();
    assert_eq!(p.text, PageText::Count { key: Some("qstsa1q14"), count: 3 });
    assert_eq!(p.speech, Some("A1Q1InitAkara"));
    let lookup = |k: &str| (k == "qstsa1q14").then(|| "Monsters remaining: %d".to_string());
    assert_eq!(p.text_with(&lookup).as_deref(), Some("Monsters remaining: 3"));
    i.status = 3;
    assert_eq!(page(DEN_RECORD, &i).unwrap().text_with(&lookup).as_deref(), Some("3"));
    i.den = Some(1);
    assert_eq!(key(page(DEN_RECORD, &i)), Some(DEN_ONE_LEFT));
    i.status = 2;
    assert_eq!(key(page(DEN_RECORD, &i)), Some("qstsa1q12"));
    i.status = 6;
    assert_eq!(page(DEN_RECORD, &i), None, "qstsnull");
    // a missing string is not shown
    i.status = 2;
    assert_eq!(page(DEN_RECORD, &i).unwrap().text_with(&lookup), None);
}

#[test]
fn soldiers_page_shows_the_confirmed_count() {
    let r = record(&[]);
    let g = record(&[]);
    let mut i = inputs(&r, Some(&g), 2);
    assert_eq!(page(SOLDIERS_RECORD, &i), None, "count unknown");
    i.soldiers = Some(5);
    assert_eq!(page(SOLDIERS_RECORD, &i).unwrap().text, PageText::Count { key: Some(SOLDIERS_LEFT), count: 5 });
    i.soldiers = Some(0);
    assert_eq!(key(page(SOLDIERS_RECORD, &i)), Some(THANK_YOU));
    // another player's quest in this game: `qstsother`, or its single player text
    let mut i = inputs(&r, Some(&g), 12);
    assert_eq!(page(SOLDIERS_RECORD, &i), None, "game type unknown");
    i.multiplayer = Some(true);
    assert_eq!(key(page(SOLDIERS_RECORD, &i)), Some(OTHER));
    i.multiplayer = Some(false);
    assert_eq!(key(page(SOLDIERS_RECORD, &i)), Some(THANK_YOU));
}

#[test]
fn tal_rasha_tomb_pages_and_symbol() {
    // Horadric Staff placed (record 12 A) and status 1: the True Tomb page
    let r = record(&[(12, A)]);
    let p = page(TOMB_RECORD, &inputs(&r, None, 1));
    assert_eq!(key(p), Some(TRUE_TOMB_TEXT));
    assert_eq!(tomb_symbol_frame(TOMB_RECORD, p.as_ref(), Some(3)), Some(3));
    assert_eq!(tomb_symbol_frame(TOMB_RECORD, p.as_ref(), Some(9)), Some(0));
    assert_eq!(tomb_symbol_frame(TOMB_RECORD, p.as_ref(), None), None, "offset unknown");
    assert_eq!(tomb_symbol_frame(13, p.as_ref(), Some(3)), None);
    // bit 3 / bit 4 of the tomb word
    let r = record(&[(TOMB_RECORD, 1 << 3)]);
    assert_eq!(key(page(TOMB_RECORD, &inputs(&r, None, 2))), Some("qstsa2q64"));
    let r = record(&[(TOMB_RECORD, 1 << 4)]);
    let p = page(TOMB_RECORD, &inputs(&r, None, 2));
    assert_eq!(key(p), Some("qstsa2q65"));
    assert_eq!(tomb_symbol_frame(TOMB_RECORD, p.as_ref(), Some(3)), None);
    // none of them: straight to the status pages (no general flags)
    let r = record(&[]);
    let g = record(&[]);
    assert_eq!(key(page(TOMB_RECORD, &inputs(&r, Some(&g), 2))), Some("qstsa2q62"));
}

// ---- client state ----

#[test]
fn client_status_follows_52_and_open_log_5d() {
    let mut c = QuestLogClient::default();
    let mut st = [0u8; QUEST_STATUS_COUNT];
    st[4] = 2;
    c.apply_52(&st);
    assert_eq!(c.status(4), 2);
    // closed log: the alert, no status change; the dropped record is reported
    assert_eq!(c.apply_5d(4, 0, 3, 0, None, false), Some(4));
    assert_eq!((c.status(4), c.alert(), c.alert_visible()), (2, Alert::Pending, true));
    assert_eq!(c.highlight(0).map(|q| q.record), Some(4));
    // a second closed-log message changes nothing
    assert_eq!(c.apply_5d(5, 0, 3, 0, None, false), Some(5));
    assert_eq!((c.status(5), c.highlight(0).map(|q| q.record)), (0, Some(4)));
    // opening shows the highlight and ends the alert
    assert_eq!(c.open_log(0).map(|q| q.record), Some(4));
    assert!(!c.alert_visible());
    assert_eq!(c.take_highlight(0).map(|q| q.record), Some(4));
    assert_eq!(c.highlight(0), None);
    // open log: the status is written
    assert_eq!(c.apply_5d(4, 0, 3, 0, None, false), None);
    assert_eq!(c.status(4), 3);
    // effect messages change nothing
    c.apply_5d(4, 0x01, 9, 0, None, false);
    c.apply_5d(4, 0x02, 9, 0, None, false);
    c.apply_5d(4, 0x10, 9, 0, None, false);
    assert_eq!(c.status(4), 3);
    c.close_log();
    assert_eq!(c.alert(), Alert::Idle);
    // a dead player gets no visible alert
    assert_eq!(c.apply_5d(4, 0, 4, 0, None, true), Some(4));
    assert_eq!((c.alert(), c.alert_visible(), c.status(4)), (Alert::Pending, false, 3));
    // the Den direct write is not dropped
    assert_eq!(c.apply_5d(1, 0x20, 4, 3, Some(0), false), None);
    assert_eq!((c.status(1), c.den()), (4, Some(3)));
}

#[test]
fn client_counts_from_5d_and_50() {
    let mut c = QuestLogClient::default();
    c.open_log(0);
    // Den count: unknown Den word -> ignored
    c.apply_5d(1, 0x20, 3, 4, None, false);
    assert_eq!((c.den(), c.status(1)), (None, 0));
    c.apply_5d(1, 0x20, 3, 4, Some(0), false);
    assert_eq!((c.den(), c.status(1)), (Some(4), 3));
    // reward granted or pending: ignored
    c.apply_5d(1, 0x20, 4, 2, Some(C), false);
    assert_eq!((c.den(), c.status(1)), (Some(4), 3));
    // out of range: the client sentinel
    c.apply_5d(1, 0x20, 4, 9, Some(0), false);
    assert_eq!((c.den(), c.status(1)), (Some(DEN_SENTINEL), 4));
    // five left: the common path writes the quest's status (open log)
    c.apply_5d(1, 0x20, 2, 5, Some(0), false);
    assert_eq!((c.den(), c.status(1)), (Some(5), 2));
    // soldiers
    c.apply_5d(0x20, 0x20, 2, 7, None, false);
    assert_eq!((c.soldiers(), c.status(SOLDIERS_RECORD)), (Some(7), 2));
    c.apply_5d(0x21, 0x20, 5, 1, None, false);
    assert_eq!(c.status(37), 0);
    // 0x50
    c.apply_50(1, [2, 5, 15, 0, 0, 0]);
    assert_eq!((c.den(), c.tomb_offset(), c.soldiers()), (Some(2), Some(5), Some(15)));
    c.apply_50(4, [3, 1, 4, 0, 2, 0]);
    assert_eq!(c.stone_order(), Some([3, 1, 4, 0, 2]));
    c.apply_50(2, [1, 1, 1, 1, 1, 1]);
    assert_eq!(c.soldiers(), Some(15));
}

#[test]
fn tomb_values_update_only_the_offset_and_preserve_zero() {
    let mut c = QuestLogClient::default();
    c.apply_50(13, [6, 1, 2, 0, 0, 0]);
    assert_eq!((c.den(), c.tomb_offset(), c.soldiers()), (None, Some(6), None));
    c.apply_50(1, [4, 3, 15, 0, 0, 0]);
    for offset in 0..=6 {
        c.apply_50(13, [offset, 1, 2, 0, 0, 0]);
        assert_eq!((c.den(), c.tomb_offset(), c.soldiers()), (Some(4), Some(i32::from(offset)), Some(15)));
    }
}

#[test]
fn zoo_values_never_set_or_replace_the_rescue_count() {
    let mut c = QuestLogClient::default();
    c.apply_50(36, [512, 0, 0, 0, 0, 0]);
    assert_eq!(c.soldiers(), None);
    c.apply_50(1, [3, 4, 15, 0, 0, 0]);
    c.apply_50(36, [0; 6]);
    assert_eq!(c.soldiers(), Some(15));
    c.open_log(4);
    c.apply_5d(32, 0x20, 2, 9, None, false);
    c.apply_5d(32, 0, 2, 6, None, false);
    c.apply_5d(36, 0, 3, 0, None, false);
    c.apply_50(36, [512, 0, 0, 0, 0, 0]);
    assert_eq!((c.den(), c.tomb_offset(), c.soldiers()), (Some(3), Some(4), Some(9)));
    assert_eq!((c.status(SOLDIERS_RECORD), c.status(40)), (2, 3));
}

#[test]
fn progress_reads_the_client() {
    let r = record(&[(12, A)]);
    let mut c = QuestLogClient::default();
    let mut st = [0u8; QUEST_STATUS_COUNT];
    st[usize::from(TOMB_RECORD)] = 1;
    c.apply_52(&st);
    c.apply_50(1, [0, 4, 0, 0, 0, 0]);
    let p = QuestProgress { player: &r, game: None, client: &c, multiplayer: None, stale: &[] };
    assert_eq!(key(p.page(TOMB_RECORD)), Some(TRUE_TOMB_TEXT));
    assert_eq!(p.tomb_symbol_frame(TOMB_RECORD), Some(4));
    let p = QuestProgress { stale: &[TOMB_RECORD], ..p };
    assert_eq!((p.page(TOMB_RECORD), p.tomb_symbol_frame(TOMB_RECORD)), (None, None));
}

// ---- installed strings ----

#[test]
fn installed_strings_hold_every_page_key() {
    let reader = GameReader::new().unwrap_or_else(|e| panic!("the installed game files: {e}"));
    let quests = QuestNames::load(|p| reader.read(p), DEFAULT_LANGUAGE).unwrap();
    let ui = QuestNames::parse(&String::from_utf8_lossy(&reader.read("data/local/lng/strings/ui.json").unwrap()), DEFAULT_LANGUAGE).unwrap();
    let text = |k: &str| quests.text(k).or_else(|| ui.text(k)).map(str::to_string);
    for t in &STATE_TABLES {
        for (s, k) in t.text.iter().enumerate().skip(1) {
            if is_text(k) {
                assert!(text(*k).is_some(), "record {} slot {s}: {k}", t.record);
            }
        }
    }
    for k in [COMPLETE, PREVIOUS, OTHER, THANK_YOU, THANK_YOU_MULTI, NULL, DEN_ONE_LEFT, SOLDIERS_LEFT, TRUE_TOMB_TEXT] {
        assert!(text(k).is_some(), "{k}");
    }
    assert_eq!(text(COMPLETE).as_deref(), Some("Quest completed."));
    assert_eq!(text("qstsa1q14").as_deref(), Some("Monsters remaining: %d"));
    let p = Page { text: PageText::Count { key: Some(SOLDIERS_LEFT), count: 4 }, speech: None };
    assert_eq!(p.text_with(&text).as_deref(), Some("Rescue 4 more Soldiers in the Frigid Highlands."));
}

#[test]
fn quest_status_write_distinguishes_deferred_effects_and_direct_den_updates() {
    let mut c = QuestLogClient::default();
    assert_eq!(c.apply_5d_status(1, 0, 5, 0, Some(0), false), StatusWrite::Deferred(DEN_RECORD));
    assert_eq!(c.status(DEN_RECORD), 0);
    c.open_log(0);
    for flags in [0x01, 0x02, 0x10] {
        assert_eq!(c.apply_5d_status(1, flags, 5, 0, Some(0), false), StatusWrite::Unchanged);
        assert_eq!(c.status(DEN_RECORD), 0);
    }
    assert_eq!(c.apply_5d_status(1, 0x20, 4, 3, None, false), StatusWrite::Unchanged);
    assert_eq!(c.apply_5d_status(1, 0x20, 4, 3, Some(C), false), StatusWrite::Unchanged);
    assert_eq!(c.apply_5d_status(1, 0, 5, 0, Some(0), false), StatusWrite::Written(DEN_RECORD));
    c.close_log();
    // A count-bearing update whose status goes to the Den even though the message names a different quest.
    assert_eq!(c.apply_5d_status(2, 0x20, 4, 3, Some(0), false), StatusWrite::Written(DEN_RECORD));
    assert_eq!((c.status(DEN_RECORD), c.status(2), c.den()), (4, 0, Some(3)));
}

/// 2026-12-08: a new character (empty record, all statuses 0) shows every quest dark and only Act I; Akara's
/// Den of Evil speech (status 1) activates that one quest; bit 0 completes it; the act gates follow records 7 / 15 /
/// 23 / 26 (redivivus `QuestLog.cpp`, legacy code reconstruction).
#[test]
fn display_states_and_act_gates_for_a_new_character() {
    let fresh = record(&[]);
    let mut c = QuestLogClient::default();
    let p = QuestProgress { player: &fresh, game: None, client: &c, multiplayer: Some(true), stale: &[] };
    for q in (0..LOG_QUESTS).filter_map(LogQuest::from_log_index) {
        assert_eq!(p.display(q.record), Display::Dark, "record {}", q.record);
    }
    assert!(p.act_unlocked(0) && !(1..5).any(|a| p.act_unlocked(a)));
    assert_eq!(clamp_act(Some(&fresh), 3, |_| false), 0);

    let mut status = [0u8; QUEST_STATUS_COUNT];
    status[usize::from(DEN_RECORD)] = 1;
    c.apply_52(&status);
    let p = QuestProgress { player: &fresh, game: None, client: &c, multiplayer: Some(true), stale: &[] };
    assert_eq!(p.display(DEN_RECORD), Display::Active);
    assert_eq!(p.display(2), Display::Dark, "Sisters' Burial Grounds still dark");
    let stale = QuestProgress { stale: &[2], ..p };
    assert_eq!(stale.display(2), Display::Active, "a dropped 0x5D: the quest moved on");

    let done = record(&[(DEN_RECORD, A | B), (7, A), (15, A)]);
    let p = QuestProgress { player: &done, game: None, client: &c, multiplayer: Some(true), stale: &[] };
    assert_eq!(p.display(DEN_RECORD), Display::Completed);
    assert!(p.act_unlocked(1) && p.act_unlocked(2) && !p.act_unlocked(3) && !p.act_unlocked(4));
    assert_eq!(clamp_act(Some(&done), 4, |_| false), 2);
    let all = record(&[(7, A), (15, A), (23, A), (26, A)]);
    assert!((0..5).all(|a| act_unlocked(Some(&all), a)));
    assert!(!act_unlocked(None, 1) && act_unlocked(None, 0));
}
