//! Quest Log progress: the page text, counts and Tal Rasha symbol of a quest, from the server's confirmed status
//! bytes, record flags and quest values. Nothing here invents a status or a count: an input the product has not
//! confirmed gives no text (`None`), never a guess.
//!
//! SOURCE (legacy code reconstruction of the classic 1.13c client: diablo2-web, MIT, troytt,
//! `src/client/world/quest-log-state.ts` and `src/common/data/canonical-quest-data.ts`, read 2026-11-27 at b6d768c;
//! facts only, no code or addresses taken; D2R parity is a HYPOTHESIS):
//! - Each quest of the log has a 16-slot state table of (text key, speech key) pairs ([`STATE_TABLES`]). The page of
//!   status byte `s` is text slot `s`; its replayable speech is speech slot `s + 1`; speech slot 0 is the quest name.
//! - The page rule ([`page`]) reads the player's record word of the quest (0x28) with:
//!   - A = bit 0, C = bit 1, B = bit 13;
//!   - the game's quest flag word (0x29) for the s = 0 and "other player" cases;
//!   - the status byte, and the Den of Evil / soldier counters.
//!   - Bit 13 is `QuestFlag::PrimaryGoalDone` in the D2MOO enum; the reconstruction calls it "completed now". The
//!     raw bit is what counts.
//! - Generic results:
//!   - B and A: `qstsComplete` "Quest completed.";
//!   - A only: `qstsprevious` "You completed this quest in a previous game.";
//!   - C with bit 15: text slot 10 (the reward pending page);
//!   - `qstsother` / `qstsThankYouComeAgain` / `qstsThankYouComeAgainMulti`: quests another player finished in
//!     this game.
//! - Counts:
//!   - Den of Evil statuses 3 / 4 show the monsters left; one left shows `qstsa1q140` "One monster left.".
//!   - Rescue on Mount Arreat page `qstsa5q22` "Rescue %d more Soldiers ..." shows the soldiers left; none left
//!     shows `qstsThankYouComeAgain`.
//! - Client status rules ([`QuestLogClient`]):
//!   - 0x52 replaces all 41 status bytes.
//!   - A 0x5D writes its status byte only while the Quest Log is open; otherwise it raises the quest alert and
//!     highlights the quest.
//!   - A 0x5D with flags 1, flags 2 or flags 0x10 is a quest effect and changes no status.
//!   - `apply_5d` returns the quest whose status it dropped (log closed); the product passes such quests as
//!     [`QuestProgress::stale`] so their outdated page is not shown until a fresh status arrives (port policy).
//!   - Only the 0x20 flag branch consumes a 0x5D count. Chain 32 updates the soldiers (record 36).
//!     The Den branch excludes chains 32 and 33.
//! - Tal Rasha symbol: drawn only for the selected Tal Rasha's Tomb quest (record 14) on the page `qstsa2q61a`
//!   "The Symbol of the True Tomb of Tal Rasha."; the frame is the tomb offset, or 0 when outside 0..=6
//!   ([`tomb_symbol_frame`]).
//! - The client asks for a fresh 0x52 with client 0x40 (1 byte) when the Quest Log opens (and after an NPC quest
//!   message). That trigger is shared with the protocol owner; this module sends nothing.
//!
//! Quest values on the wire (0x50, zero-based little-endian words)
//! - Type 1 supplies the Den count, tomb offset and soldiers in words 0, 1 and 2. Type 4 supplies the stone order.
//! - Type 13 supplies just the tomb offset in word 0. Type 36 carries a monster ID for the final Act V quest
//!   (record 40). It has no quest log counter.
//!
//! Installed D2R strings (frozen host 3.3.93847, `quests.json` / `ui.json`): every text key the tables use in slots
//! 1..=13 is installed, with the same wording as the classic texts. D2R adds `%d` to `qstsa1q14`
//! "Monsters remaining: %d".
//!
//! HYPOTHESIS:
//! - D2R keeps the classic rule and tables.
//! - A count page fills the first `%d` of its text. A text without `%d` gets the number appended after a space
//!   (classic appended the count; D2R moved it into the string). An empty text shows the number alone (Den status 3:
//!   `qstsa1q13` is empty).
//!
//! UNRESOLVED (no text shown):
//! - a text slot that holds no quest string (slot 14 of every table but record 19 holds a gossip speech key;
//!   the classic client would read it as text, the server never sends status 14 there);
//! - pages whose key is `qstsnull` (installed "Invalid State");
//! - any case that needs the game flags (0x29) or the game type (single / multiplayer) while the product has not
//!   confirmed them;
//! - icon frames and the completion overlay;
//! - the D2R quest alert ("Quest has been updated.") display and the highlight selection on open.

use super::{LogQuest, QuestNames, QuestRecord, QUEST_STATUS_COUNT};
use crate::assets::Assets;

pub const COMPLETE: &str = "qstsComplete";
pub const PREVIOUS: &str = "qstsprevious";
pub const OTHER: &str = "qstsother";
pub const THANK_YOU: &str = "qstsThankYouComeAgain";
pub const THANK_YOU_MULTI: &str = "qstsThankYouComeAgainMulti";
pub const NULL: &str = "qstsnull";
pub const DEN_RECORD: u8 = 1;
pub const DEN_ONE_LEFT: &str = "qstsa1q140";
pub const SOLDIERS_RECORD: u8 = 36;
pub const SOLDIERS_LEFT: &str = "qstsa5q22";
pub const TOMB_RECORD: u8 = 14;
pub const TRUE_TOMB_TEXT: &str = "qstsa2q61a";
/// `TalRashaSymbol` frames (installed sprite) = the seven tombs.
pub const TOMB_SYMBOL_FRAMES: i32 = 7;
/// The client's Den counter when a 0x5D count is outside 0..=5.
pub const DEN_SENTINEL: i32 = 666;
/// Highest status the client reads a text slot for (speech reads slot + 1 of 16).
pub const MAX_TEXT_STATUS: u8 = 14;

const A_REWARD_GRANTED: u16 = 1 << 0;
const C_REWARD_PENDING: u16 = 1 << 1;
const BIT3: u16 = 1 << 3;
const BIT4: u16 = 1 << 4;
const BIT8: u16 = 1 << 8;
const BIT9: u16 = 1 << 9;
const B_BIT13: u16 = 1 << 13;
const BIT14: u16 = 1 << 14;
const BIT15: u16 = 1 << 15;

/// One quest's client state table (module SOURCE).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateTable {
    /// quest record index (= status index)
    pub record: u8,
    /// `D2Quests` id
    pub quest_id: u8,
    /// 0-based act
    pub act: u8,
    /// the client's local quest index in its act (selection and highlight)
    pub local: u8,
    /// the reward pending slot base: the page is text slot `slot + 1`
    pub reward_pending_slot: Option<u8>,
    pub text: [&'static str; 16],
    pub speech: [&'static str; 16],
}

impl StateTable {
    /// Speech slot 0: the quest's name key.
    pub fn title(&self) -> &'static str {
        self.speech[0]
    }
}

pub fn state_table(record: u8) -> Option<&'static StateTable> {
    STATE_TABLES.iter().find(|t| t.record == record)
}

/// The text of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageText {
    /// an installed string key (no `@`)
    Key(&'static str),
    /// a count shown with a key's text, or alone (`None`)
    Count { key: Option<&'static str>, count: i32 },
}

/// One quest page: its text and the replayable speech key (None: no speech).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub text: PageText,
    pub speech: Option<&'static str>,
}

impl Page {
    pub fn key(&self) -> Option<&'static str> {
        match self.text {
            PageText::Key(k) => Some(k),
            PageText::Count { key, .. } => key,
        }
    }

    /// The page text from the installed strings (module HYPOTHESIS for the count); None when a key is not installed.
    pub fn text(&self, names: &QuestNames, assets: &Assets) -> Option<String> {
        self.text_with(&|k| names.text(k).or_else(|| assets.strings.get(k).map(String::as_str)).map(str::to_string))
    }

    /// [`Page::text`] with any string lookup (`quests.json` then `ui.json`).
    pub fn text_with(&self, lookup: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        match self.text {
            PageText::Key(k) => lookup(k),
            PageText::Count { key: None, count } => Some(fill_count("", count)),
            PageText::Count { key: Some(k), count } => Some(fill_count(&lookup(k)?, count)),
        }
    }
}

/// Fills a count into a template (module HYPOTHESIS).
pub fn fill_count(template: &str, count: i32) -> String {
    if template.contains("%d") {
        template.replacen("%d", &count.to_string(), 1)
    } else if template.is_empty() {
        count.to_string()
    } else {
        format!("{template} {count}")
    }
}

/// Everything the page rule reads, as the product confirmed it.
#[derive(Clone, Copy, Debug)]
pub struct PageInputs<'a> {
    /// the player's record (0x28 unit type 6, this difficulty)
    pub player: &'a QuestRecord,
    /// the game's quest flags (0x29); None until confirmed
    pub game: Option<&'a QuestRecord>,
    /// the client status byte of the quest ([`QuestLogClient::status`])
    pub status: u8,
    /// [`QuestLogClient::den`]
    pub den: Option<i32>,
    /// [`QuestLogClient::soldiers`]
    pub soldiers: Option<i32>,
    /// None until the product knows the game type
    pub multiplayer: Option<bool>,
}

fn thank_you(multiplayer: Option<bool>) -> Option<&'static str> {
    multiplayer.map(|m| if m { THANK_YOU_MULTI } else { THANK_YOU })
}

/// A text slot that names a quest string (module UNRESOLVED: `qstsnull` and speech keys in text slots).
/// Matched ASCII case-insensitively because installed tables include capitalized `Qstsyouarenot8`.
fn is_text(k: &str) -> bool {
    k != NULL && k.len() >= 3 && k[..3].eq_ignore_ascii_case("qst")
}

fn speech_key(k: &'static str) -> Option<&'static str> {
    (k != NULL && k != "NONE" && !k.is_empty()).then_some(k)
}

/// The page of quest record `record` (module SOURCE); None = blank page, or an input it needs is unconfirmed.
pub fn page(record: u8, i: &PageInputs<'_>) -> Option<Page> {
    let table = state_table(record)?;
    let pw = i.player.word(record)?;
    let gw = i.game.map(|g| g.word(record).unwrap_or(0));
    let (a, c, b) = (pw & A_REWARD_GRANTED != 0, pw & C_REWARD_PENDING != 0, pw & B_BIT13 != 0);
    let slot = |k: usize| -> Option<Page> {
        let key = *table.text.get(k)?;
        is_text(key).then(|| Page { text: PageText::Key(key), speech: table.speech.get(k + 1).copied().and_then(speech_key) })
    };
    let mut s = i.status;

    // Siege on Harrogath with a pending reward: status 0 reads as 4, straight to the status pages.
    let siege_pending = record == 35 && c;
    if siege_pending && s == 0 {
        s = 4;
    }
    if !siege_pending {
        let mut general = true;
        let mut reward_path = false;
        // Tal Rasha's Tomb: A goes the general way; B straight to the reward pending page; else its own pages.
        if record == TOMB_RECORD && !a {
            if b {
                general = false;
                reward_path = true;
            } else {
                let pw12 = i.player.word(12)?;
                if pw12 & (A_REWARD_GRANTED | B_BIT13) != 0 && s == 1 {
                    return slot(7);
                }
                if pw & BIT3 != 0 {
                    return slot(5);
                }
                if pw & BIT4 != 0 {
                    return slot(6);
                }
                general = false;
            }
        }
        if general {
            match (b, a) {
                (true, true) => return Some(Page { text: PageText::Key(COMPLETE), speech: speech_key(table.text[0]) }),
                (true, false) => reward_path = true,
                (false, true) => return Some(Page { text: PageText::Key(PREVIOUS), speech: speech_key(table.text[0]) }),
                (false, false) => {}
            }
        }
        let mut skip_pending_page = false;
        if reward_path {
            match table.reward_pending_slot {
                None => {}
                Some(_) if !c => skip_pending_page = true,
                Some(rp) => return slot(usize::from(rp) + 1),
            }
        }
        if !skip_pending_page && c && pw & BIT15 != 0 {
            let mut k = 10;
            if record == 37 {
                if pw & BIT8 != 0 && pw & BIT9 == 0 {
                    k = 6;
                } else if pw & BIT8 == 0 {
                    k = 5;
                }
            }
            return slot(k);
        }
        if s == 0 {
            let gw = gw?;
            if gw & B_BIT13 != 0 {
                if record == 21 {
                    let pw21 = i.player.word(21)?;
                    if pw21 & A_REWARD_GRANTED == 0 && pw21 & BIT4 != 0 {
                        return Some(Page { text: PageText::Key("qstsa3q53"), speech: None });
                    }
                }
                if b || c {
                    return None;
                }
                return Some(Page { text: PageText::Key(thank_you(i.multiplayer)?), speech: None });
            }
            if gw & BIT15 == 0 || b || c {
                return None;
            }
            return Some(Page { text: PageText::Key(thank_you(i.multiplayer)?), speech: None });
        }
    }

    if !(1..=MAX_TEXT_STATUS).contains(&s) {
        return None;
    }
    let speech = table.speech.get(usize::from(s) + 1).copied().and_then(speech_key);
    let key = table.text[usize::from(s)];
    if record == DEN_RECORD {
        if s == 3 || s == 4 {
            let den = i.den?;
            if den > 1 {
                return Some(Page { text: PageText::Count { key: (s == 4).then_some(key), count: den }, speech });
            }
            return Some(Page { text: PageText::Key(DEN_ONE_LEFT), speech });
        }
        return is_text(key).then_some(Page { text: PageText::Key(key), speech });
    }
    if pw & BIT14 != 0 {
        return Some(Page { text: PageText::Key(thank_you(i.multiplayer)?), speech });
    }
    if !a && !b && !c && record != 19 && gw? & B_BIT13 != 0 {
        return Some(Page { text: PageText::Key(thank_you(i.multiplayer)?), speech });
    }
    let key = if key == OTHER && !i.multiplayer? { THANK_YOU } else { key };
    if record == SOLDIERS_RECORD && key == SOLDIERS_LEFT {
        let soldiers = i.soldiers?;
        if soldiers == 0 {
            return Some(Page { text: PageText::Key(THANK_YOU), speech });
        }
        return Some(Page { text: PageText::Count { key: Some(SOLDIERS_LEFT), count: soldiers }, speech });
    }
    is_text(key).then_some(Page { text: PageText::Key(key), speech })
}

/// What the panel reads for the progress of the selected quest; the product passes it only once the player's record
/// (0x28) has arrived.
#[derive(Clone, Copy, Debug)]
pub struct QuestProgress<'a> {
    pub player: &'a QuestRecord,
    /// the game's quest flags (0x29); None until confirmed
    pub game: Option<&'a QuestRecord>,
    pub client: &'a QuestLogClient,
    /// None until the product knows the game type
    pub multiplayer: Option<bool>,
    /// Quest record indices whose status the client knows to be out of date (a dropped 0x5D, see
    /// [`QuestLogClient::apply_5d`]); their page is not shown until a fresh status arrives.
    pub stale: &'a [u8],
}

impl QuestProgress<'_> {
    pub fn inputs(&self, record: u8) -> PageInputs<'_> {
        PageInputs {
            player: self.player,
            game: self.game,
            status: self.client.status(record),
            den: self.client.den(),
            soldiers: self.client.soldiers(),
            multiplayer: self.multiplayer,
        }
    }

    /// The page of a quest record index; None while its status is stale.
    pub fn page(&self, record: u8) -> Option<Page> {
        if self.stale.contains(&record) {
            return None;
        }
        page(record, &self.inputs(record))
    }

    /// The `TalRashaSymbol` frame for the selected quest, None = not drawn.
    pub fn tomb_symbol_frame(&self, record: u8) -> Option<u32> {
        tomb_symbol_frame(record, self.page(record).as_ref(), self.client.tomb_offset())
    }

    /// How the log draws quest record `record`. See [`Display`] for the source and parity assumptions.
    pub fn display(&self, record: u8) -> Display {
        let Some(pw) = self.player.word(record) else { return Display::Dark };
        if pw & A_REWARD_GRANTED != 0 {
            return Display::Completed;
        }
        let started = self.client.status(record) != 0
            || pw & B_BIT13 != 0
            || (pw & C_REWARD_PENDING != 0 && pw & BIT15 != 0)
            || self.stale.contains(&record);
        if started || self.page(record).is_some() { Display::Active } else { Display::Dark }
    }

    /// Whether the act tab `act` (0 = Act I) is drawn and selectable ([`act_unlocked`]).
    pub fn act_unlocked(&self, act: usize) -> bool {
        act_unlocked(Some(self.player), act)
    }
}

/// How the Quest Log draws one quest.
///
/// SOURCE (legacy code reconstruction of the classic 1.14d client: redivivus c0c26ad
/// `Source/D2Client/UI/QuestLog.cpp`, `QUESTLOG_PopulateQuestEntry`, `DRAW_UI_Quest`, `QUESTLOG_OnMouseDown`; D2R
/// parity is a HYPOTHESIS consistent with observed retail behavior):
/// - display state 2 (no description: the quest has no step, no completion, no pending reward and no history in
///   this game) draws the icon's frame 0x1a (26, the dark picture) and has no description, so a click does not
///   select it (`QUESTLOG_OnMouseDown` selects an entry only with `bHasDescription`);
/// - display state 3 (a step, a pending reward or a page from the game history) draws frame 0 (0x19 selected) and
///   is selectable;
/// - display states 0 / 1 (completed: bit 0) draw the grey end of the fade (0x18) and are selectable.
///
/// PORT RULE (HYPOTHESIS): Active = a confirmed status byte other than 0, bit 13 (just completed), a pending reward
/// from an earlier game (bits 1 and 15), a dropped 0x5D (the status moved on), or a page from [`page`]. The classic
/// timed grey-out of display state 0 is not ported here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    /// Not activated: the dark icon frame, not selectable.
    Dark,
    /// Activated: the gold icon, selectable.
    Active,
    /// Completed (bit 0): the grey icon, selectable.
    Completed,
}

/// Quest record index of `QUEST_AbleGoToAct2 / 3 / 4` and `QUEST_TerrorsEnd` (D2MOO `D2Quests`, legacy code
/// reconstruction), the act tab gates of `DRAW_UI_Quest` / `QUESTLOG_SetActiveAct`.
pub const ACT_GATE_RECORDS: [u8; 4] = [7, 15, 23, 26];

/// Whether the act tab `act` is drawn and selectable. SOURCE (redivivus `DRAW_UI_Quest`, `QUESTLOG_SetActiveAct`):
/// Act I always; Act II..IV when `QUEST_AbleGoToActN` (records 7, 15, 23) has `QUESTSTATE_Completed` (bit 0); Act V
/// when Terror's End (26) has bit 0 (the expansion check is the layout variant's tab count). A locked tab is not
/// drawn. A new character in retail shows only tab I. Without a confirmed record, show only Act I.
pub fn act_unlocked(player: Option<&QuestRecord>, act: usize) -> bool {
    match act {
        0 => true,
        1..=4 => player
            .and_then(|p| p.word(ACT_GATE_RECORDS[act - 1]))
            .is_some_and(|w| w & A_REWARD_GRANTED != 0),
        _ => false,
    }
}

/// The tab `QUESTLOG_SetActiveAct` lands on for a wanted `act`: the highest unlocked act at or below it.
pub fn clamp_act(player: Option<&QuestRecord>, act: usize, extra: impl Fn(usize) -> bool) -> usize {
    (0..=act).rev().find(|&a| act_unlocked(player, a) || extra(a)).unwrap_or(0)
}

/// The `TalRashaSymbol` frame for the selected quest's page (module SOURCE); None = not drawn.
pub fn tomb_symbol_frame(record: u8, page: Option<&Page>, tomb_offset: Option<i32>) -> Option<u32> {
    if record != TOMB_RECORD || page?.key() != Some(TRUE_TOMB_TEXT) {
        return None;
    }
    let offset = tomb_offset?;
    Some(if (0..TOMB_SYMBOL_FRAMES).contains(&offset) { offset as u32 } else { 0 })
}

/// The client's quest alert state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alert {
    #[default]
    Idle,
    /// a 0x5D arrived while the log was closed (D2R display UNRESOLVED)
    Pending,
    /// the Quest Log is open
    LogOpen,
}

/// The status-byte outcome of one 0x5D update.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusWrite {
    /// No status was written or deferred. A counter or alert may still have changed.
    Unchanged,
    /// The client wrote the given record's status.
    Written(u8),
    /// The closed log deferred the given record's status.
    Deferred(u8),
}

/// The client side of the quest log values (module SOURCE). The product feeds it the server's messages in arrival
/// order and the log's open / close; the panel reads it. One per game session.
#[derive(Clone, Debug)]
pub struct QuestLogClient {
    status: [u8; QUEST_STATUS_COUNT],
    den: Option<i32>,
    tomb_offset: Option<i32>,
    soldiers: Option<i32>,
    stone_order: Option<[u16; 5]>,
    alert: Alert,
    alert_visible: bool,
    log_open: bool,
    /// per act, the local index of the quest a closed-log 0x5D named
    highlights: [Option<u8>; 5],
}

impl Default for QuestLogClient {
    fn default() -> Self {
        QuestLogClient {
            status: [0; QUEST_STATUS_COUNT],
            den: None,
            tomb_offset: None,
            soldiers: None,
            stone_order: None,
            alert: Alert::Idle,
            alert_visible: false,
            log_open: false,
            highlights: [None; 5],
        }
    }
}

impl QuestLogClient {
    /// The status byte of a quest record index (0 until a message sets it, as in the client).
    pub fn status(&self, record: u8) -> u8 {
        self.status.get(usize::from(record)).copied().unwrap_or(0)
    }
    pub fn den(&self) -> Option<i32> {
        self.den
    }
    pub fn tomb_offset(&self) -> Option<i32> {
        self.tomb_offset
    }
    pub fn soldiers(&self) -> Option<i32> {
        self.soldiers
    }
    pub fn stone_order(&self) -> Option<[u16; 5]> {
        self.stone_order
    }
    pub fn alert(&self) -> Alert {
        self.alert
    }
    pub fn alert_visible(&self) -> bool {
        self.alert_visible
    }
    /// The quest a closed-log 0x5D highlighted in `act` (0-based).
    pub fn highlight(&self, act: u8) -> Option<LogQuest> {
        let local = (*self.highlights.get(usize::from(act))?)?;
        let t = STATE_TABLES.iter().find(|t| t.act == act && t.local == local)?;
        log_quest_of_record(t.record)
    }

    /// Returns the first unread highlighted `(act_index, LogQuest)` across Acts I–V
    /// recorded while the Quest Log was closed so clicking the HUD Quest Alert (`!`) jumps directly to it.
    pub fn first_highlight(&self) -> Option<(u8, LogQuest)> {
        for act in 0..5u8 {
            if let Some(q) = self.highlight(act) {
                return Some((act, q));
            }
        }
        None
    }

    /// Clears the unread HUD Quest Alert badge and pending highlights once viewed.
    pub fn clear_alert(&mut self) {
        self.alert_visible = false;
        self.highlights = [None; 5];
    }

    /// Server 0x52: all 41 status bytes (the payload after the id).
    pub fn apply_52(&mut self, status: &[u8]) {
        for (dst, src) in self.status.iter_mut().zip(status) {
            *dst = *src;
        }
    }

    /// Applies a server 0x5D and returns the record deferred by a closed log, if any.
    pub fn apply_5d(&mut self, quest_id: u8, flags: u8, state: u8, count: u16, den_word: Option<u16>, player_dead: bool) -> Option<u8> {
        match self.apply_5d_status(quest_id, flags, state, count, den_word, player_dead) {
            StatusWrite::Deferred(record) => Some(record),
            StatusWrite::Written(_) | StatusWrite::Unchanged => None,
        }
    }

    /// Applies a server 0x5D and reports whether it wrote a status byte.
    /// `den_word` is the player's Den of Evil word, if known. `player_dead` suppresses the alert.
    pub fn apply_5d_status(&mut self, quest_id: u8, flags: u8, state: u8, count: u16, den_word: Option<u16>, player_dead: bool) -> StatusWrite {
        if flags & 0x01 != 0 || flags & 0x02 != 0 || flags == 0x10 {
            return StatusWrite::Unchanged;
        }
        let signed = count as i16 as i32;
        if flags & 0x20 != 0 {
            match quest_id {
                0x20 => self.soldiers = Some(signed),
                0x21 => return StatusWrite::Unchanged,
                _ => {
                    // Den of Evil counter: ignored once its reward is granted or pending; unknown record: skip.
                    let Some(word) = den_word else {
                        return StatusWrite::Unchanged;
                    };
                    if word & (A_REWARD_GRANTED | C_REWARD_PENDING) != 0 {
                        return StatusWrite::Unchanged;
                    }
                    let den = if (0..=5).contains(&signed) { signed } else { DEN_SENTINEL };
                    self.den = Some(den);
                    if den != 5 {
                        self.status[usize::from(DEN_RECORD)] = state;
                        return StatusWrite::Written(DEN_RECORD);
                    }
                    if quest_id == 0x17 {
                        return StatusWrite::Unchanged;
                    }
                }
            }
        }
        let record = record_of_status_quest(quest_id);
        if self.log_open {
            if let Some(r) = record {
                self.status[usize::from(r)] = state;
                return StatusWrite::Written(r);
            }
            return StatusWrite::Unchanged;
        }
        // Log closed: the status is dropped; the first message raises the alert and highlights its quest.
        if self.alert == Alert::Idle && !self.alert_visible {
            if !player_dead {
                self.alert_visible = true;
            }
            if let Some(t) = record.and_then(state_table) {
                self.highlights[usize::from(t.act)] = Some(t.local);
            }
            self.alert = Alert::Pending;
        }
        record.map_or(StatusWrite::Unchanged, StatusWrite::Deferred)
    }

    /// Server 0x50: `quest_id` and the six words after it.
    pub fn apply_50(&mut self, quest_id: u16, words: [u16; 6]) {
        match quest_id {
            1 => {
                self.den = Some(i32::from(words[0]));
                self.tomb_offset = Some(i32::from(words[1]));
                self.soldiers = Some(i32::from(words[2]));
            }
            4 => self.stone_order = Some([words[0], words[1], words[2], words[3], words[4]]),
            13 => self.tomb_offset = Some(i32::from(words[0])),
            // Type 36 is the Act V zoo monster ID. Only type 1 carries a soldier count here.
            _ => {}
        }
    }

    /// The Quest Log opened: the alert ends. Returns the highlighted quest of `act` (kept for the 0x52 answer).
    pub fn open_log(&mut self, act: u8) -> Option<LogQuest> {
        self.alert_visible = false;
        self.alert = Alert::LogOpen;
        self.log_open = true;
        self.highlight(act)
    }

    pub fn close_log(&mut self) {
        self.log_open = false;
        if self.alert == Alert::LogOpen {
            self.alert = Alert::Idle;
        }
    }

    /// Consumes the highlights after a 0x52 answer (or a tab click): returns `act`'s highlighted quest, if any.
    pub fn take_highlight(&mut self, act: u8) -> Option<LogQuest> {
        let q = self.highlight(act);
        if q.is_some() {
            self.highlights = [None; 5];
        }
        q
    }
}

/// The record index of a `D2Quests` id that has a client table (0x5D quest ids; gossip ids give None).
pub fn record_of_status_quest(quest_id: u8) -> Option<u8> {
    STATE_TABLES.iter().find(|t| t.quest_id == quest_id).map(|t| t.record)
}

fn log_quest_of_record(record: u8) -> Option<LogQuest> {
    (0..super::LOG_QUESTS).filter_map(LogQuest::from_log_index).find(|q| q.record == record)
}

/// The 27 client state tables (module SOURCE; text keys checked against the installed strings).
pub static STATE_TABLES: [StateTable; 27] = [
    StateTable {
        record: 1,
        quest_id: 1,
        act: 0,
        local: 0,
        reward_pending_slot: Some(4),
        text: ["A1Q1SuccessfulAkara", "qstsa1q11", "qstsa1q12", "qstsa1q13", "qstsa1q14", "qstsa1q15", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsa1q15", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa1q1", "WarrivGossip3", "A1Q1InitAkara", "A1Q1InitAkara", "A1Q1InitAkara", "A1Q1InitAkara", "A1Q1InitAkara", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A1Q1InitAkara", "qstsnull", "qstsnull", "A1Q1InitAkara", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 2,
        quest_id: 2,
        act: 0,
        local: 1,
        reward_pending_slot: Some(2),
        text: ["A1Q2SuccessfulKashya", "qstsa1q21", "qstsa1q22", "qstsa1q23", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsa1q23", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa1q2", "WarrivGossip1", "A1Q2InitKashya", "A1Q2InitKashya", "A1Q2InitKashya", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A1Q2InitKashya", "qstsnull", "qstsnull", "A1Q2InitKashya", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 3,
        quest_id: 3,
        act: 0,
        local: 4,
        reward_pending_slot: None,
        text: ["A1Q3SuccessfulCharsi", "qstsa1q31", "qstsa1q32", "qstsa1q3x", "Qstsyouarenot8", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsa1q32b", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa1q3", "NONE", "A1Q3InitCharsi", "A1Q3InitCharsi", "A1Q3InitCharsi", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A1Q3SuccessfulCharsi", "qstsnull", "qstsnull", "A1Q3InitCharsi", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 4,
        quest_id: 4,
        act: 0,
        local: 2,
        reward_pending_slot: None,
        text: ["A1Q4QuestSuccessfulCain", "qstsa1q41", "qstsa1q42", "qstsa1q43", "qstsa1q44", "qstsa1q45", "qstsa1q46", "qstsa1q4x", "qstsnull", "qstsnull", "qstsa1q46b", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa1q4", "NONE", "A1Q4InitAkara", "A1Q4InitAkara", "A1Q4InitAkara", "A1Q4InitAkara", "A1Q4InitAkara", "A1Q4InitAkara", "A1Q4InitAkara", "qstsnull", "qstsnull", "A1Q4InitAkara", "qstsnull", "qstsnull", "A1Q4InitAkara", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 5,
        quest_id: 5,
        act: 0,
        local: 3,
        reward_pending_slot: None,
        text: ["A1Q5InitQuestTome", "qstsa1q51", "qstsa1q52", "qstsa1q51a", "qstsa1q51b", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa1q5", "NONE", "A1Q5InitQuestTome", "A1Q5InitQuestTome", "A1Q5InitQuestTome", "A1Q5InitQuestTome", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A1Q5InitQuestTome", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 6,
        quest_id: 6,
        act: 0,
        local: 5,
        reward_pending_slot: Some(9),
        text: ["A1Q6SuccessfulCain", "qstsa1q61", "qstsa1q62", "qstsa1q63", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsa1q62b", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa1q6", "WarrivGossip8", "A1Q6InitCain", "A1Q6InitCain", "A1Q6InitCain", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A1Q6InitCain", "qstsnull", "qstsnull", "A1Q6SuccessfulCain", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 9,
        quest_id: 8,
        act: 1,
        local: 0,
        reward_pending_slot: Some(2),
        text: ["A2Q1SuccessfulAtma", "qstsa2q11", "qstsa2q12", "qstsa2q13", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsa2q13", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa2q1", "WarrivGossip1", "A2Q1InitAtma", "A2Q1InitAtma", "A2Q1InitAtma", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A2Q1InitAtma", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 10,
        quest_id: 9,
        act: 1,
        local: 1,
        reward_pending_slot: None,
        text: ["A2Q2SuccessfulStaffCain", "qstsa2q21", "qstsa2q22", "qstsa2q23", "qstsa2q25", "qstsa2q24", "qstsa2q24", "qstsnull", "qstsnull", "qstsThankYouComeAgainMulti", "qstsa2q24", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa2q2", "NONE", "qstsnull", "A2Q2EarlyReturnScrollCain", "A2Q2EarlyReturnCubeCain", "qstsnull", "A2Q2SuccessfulStaffCain", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A2Q2SuccessfulStaffCain", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 11,
        quest_id: 10,
        act: 1,
        local: 2,
        reward_pending_slot: None,
        text: ["qstsnull", "qstsa2q31a", "qstsa2q32", "qstsa2q33", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsa2q33", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa2q3", "NONE", "qstsnull", "qstsnull", "A2Q3AfterInitDrognan", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 12,
        quest_id: 11,
        act: 1,
        local: 3,
        reward_pending_slot: None,
        text: ["qstsnull", "qstsa2q41a", "qstsa2q41", "qstsa2q41", "qstsa2q42", "qstsa2q43", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsa2q43", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa2q4", "NONE", "qstsnull", "A2Q4InitDrognan", "A2Q4AfterInitJerhyn", "A2Q4AfterInitJerhyn", "A2Q4SuccessfulNarrator", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A2Q4SuccessfulNarrator", "A2Q4SuccessfulNarrator", "qstsnull", "A2Q4SuccessfulNarrator", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 13,
        quest_id: 12,
        act: 1,
        local: 4,
        reward_pending_slot: None,
        text: ["qstsnull", "qstsa2q51", "qstsa2q52", "qstsComplete", "qstsa2q53", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsa2q53", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa2q5", "NONE", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 14,
        quest_id: 13,
        act: 1,
        local: 5,
        reward_pending_slot: Some(4),
        text: ["A2Q6SuccessfulJerhyn", "qstsa2q61", "qstsa2q62", "qstsa2q63f", "qstsa2q63a", "qstsa2q64", "qstsa2q65", "qstsa2q61a", "qstsThankYouComeAgain", "qstsThankYouComeAgainMulti", "qstsa2q64", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa2q6", "WarrivGossip3", "A2Q6InitJerhyn", "A2Q6AfterInitJerhyn", "A2Q6AfterInitJerhyn", "A2Q6AfterInitJerhyn", "TyraelGossip1", "A2Q6SuccessfulJerhyn", "A2Q4SuccessfulNarrator", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A2Q6SuccessfulJerhyn", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 17,
        quest_id: 15,
        act: 2,
        local: 3,
        reward_pending_slot: None,
        text: ["A3Q1SuccessfulAlkor", "qstsa3q11", "qstsa3q12", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsThankYouComeAgainMulti", "qstsThankYouComeAgain", "qstsnull", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa3q1", "NONE", "A3Q1InitAlkor", "A3Q1InitAlkor", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 18,
        quest_id: 16,
        act: 2,
        local: 2,
        reward_pending_slot: None,
        text: ["A3Q2SuccessfulCain", "qstsa3q21", "qstsa3q22", "qstsa3q23", "qstsa3q24", "qstsa3q25", "qstsa3q26", "qstsa3q21a", "qstsnull", "qstsnull", "qstsnull", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa3q2", "NONE", "A3Q2InitCain", "A3Q2InitCain", "A3Q2InitCain", "A3Q2InitCain", "A3Q2InitCain", "A3Q2SuccessfulCain", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 19,
        quest_id: 17,
        act: 2,
        local: 1,
        reward_pending_slot: None,
        text: ["A3Q3SuccessfulOrmus", "qstsa3q31a", "qstsa3q31", "qstsa3q32", "qstsa3q33", "qstsa3q34", "qstsa3q35", "qstsThankYouComeAgainMulti", "qstsThankYouComeAgain", "qstsnull", "qstsnull", "qstsnull", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1"],
        speech: ["qstsa3q3", "NONE", "qstsnull", "A3Q3InitHratli", "A3Q3InitHratli", "A3Q3InitHratli", "A3Q3SuccessfulOrmus", "A3Q3SuccessfulOrmus", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A3Q3SuccessfulOrmus"],
    },
    StateTable {
        record: 20,
        quest_id: 18,
        act: 2,
        local: 0,
        reward_pending_slot: Some(4),
        text: ["qstsnull", "qstsa3q41", "qstsa3q42", "qstsa3q43", "qstsa3q44", "qstsa3q45", "qstsThankYouComeAgain", "qstsThankYouComeAgainMulti", "qstsnull", "qstsnull", "qstsa3q45", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa3q4", "WarrivGossip3", "qstsnull", "A3Q4Init1CainAct3", "A3Q4Init2MeshifAct3", "A3Q4Init3CainAct3", "A3Q4AfterInitAlkor", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A3Q4AfterInitAlkor", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 21,
        quest_id: 19,
        act: 2,
        local: 4,
        reward_pending_slot: Some(3),
        text: ["qstsnull", "qstsa3q51a", "qstsa3q51", "qstsa3q52", "qstsa3q53", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsa3q53", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa3q5", "WarrivGossip2", "qstsnull", "A3Q5InitOrmus", "A3Q5InitOrmus", "A3Q5InitOrmus", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A3Q5InitOrmus", "A3Q5SuccessfulCainAct3", "qstsnull", "A3Q5SuccessfulCainAct3", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 22,
        quest_id: 20,
        act: 2,
        local: 5,
        reward_pending_slot: Some(4),
        text: ["qstsnull", "qstsa3q61a", "qstsa3q61", "qstsa3q62", "qstsa3q63", "qstsa3q6", "qstsThankYouComeAgain", "qstsThankYouComeAgainMulti", "qstsnull", "qstsnull", "qstsprevious", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa3q6", "WarrivGossip3", "qstsnull", "A3Q6InitOrmus", "A3Q6InitOrmus", "A3Q6InitOrmus", "A3Q6InitOrmus", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 25,
        quest_id: 22,
        act: 3,
        local: 0,
        reward_pending_slot: None,
        text: ["A4Q1SuccessfulIzual", "qstsa4q11", "qstsa4q12", "qstsa4q13a", "qstsa4q13", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsa4q13", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa4q1", "NONE", "A4Q1InitTyrael", "A4Q1InitTyrael", "A4Q1InitTyrael", "A4Q1SuccessfulIzual", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A4Q1SuccessfulTyrael", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 26,
        quest_id: 23,
        act: 3,
        local: 2,
        reward_pending_slot: None,
        text: ["qstsnull", "qstsa4q21", "qstsa4q22", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa4q2", "NONE", "A4Q2InitTyrael", "A4Q2InitTyrael", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 27,
        quest_id: 24,
        act: 3,
        local: 1,
        reward_pending_slot: None,
        text: ["qstsnull", "qstsa4q31", "qstsa4q32", "qstsa4q33", "qstsa4q31", "qstsnull", "qstsThankYouComeAgain", "qstsThankYouComeAgainMulti", "qstsnull", "qstsnull", "qstsprevious", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa4q3", "NONE", "A4Q3InitHasStoneCain", "A4Q3InitHasStoneCain", "A4Q3InitHasStoneCain", "A4Q3InitNoStoneCain", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 35,
        quest_id: 31,
        act: 4,
        local: 0,
        reward_pending_slot: None,
        text: ["A5Q1SuccessfulLarzuk", "qsta5q11", "qsta5q12", "qsta5q13", "qsta5q14", "qstsnull", "qstsThankYouComeAgain", "qstsThankYouComeAgainMulti", "qstsnull", "qstsnull", "qsta5q14", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa5q1", "NONE", "A5Q1InitLarzuk", "A5Q1InitLarzuk", "A5Q1InitLarzuk", "A5Q1SuccessfulLarzuk", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A5Q1SuccessfulLarzuk", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 36,
        quest_id: 32,
        act: 4,
        local: 1,
        reward_pending_slot: None,
        text: ["A5Q2SuccessfulQualKehk", "qstsa5q21", "qstsa5q22", "qstsa5q23", "qstsa5q24", "qstsa5q21a", "qstsThankYouComeAgain", "qstsThankYouComeAgainMulti", "qstsnull", "qstsnull", "qstsa5q23", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa5q2", "NONE", "A5Q2InitQualKehk", "A5Q2EarlyReturnQualKehkMan", "A5Q2InitQualKehk", "A5Q2InitQualKehk", "A5Q2InitQualKehk", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "A5Q2InitQualKehk", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 37,
        quest_id: 33,
        act: 4,
        local: 2,
        reward_pending_slot: None,
        text: ["A5Q3SuccessfulAnya", "qstsa5q31", "qstsa5q31a", "qstsa5q32", "qstsa5q33", "qstsa5q34", "qstsa5q35", "qstsThankYouComeAgainMulti", "qstsnull", "qstsnull", "qstsa5q34", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa5q3", "NONE", "A5Q3InitMalah", "A5Q3InitMalah", "A5Q3InitMalah", "A5Q3InitMalah", "A5Q3InitMalah", "A5Q3InitMalah", "qstsnull", "qstsnull", "qstsnull", "A5Q3InitMalah", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 38,
        quest_id: 34,
        act: 4,
        local: 3,
        reward_pending_slot: None,
        text: ["A5Q4SuccessfulAnya", "qstsa5q41", "qstsa5q42a", "qstsa5q42", "qstsa5q43", "qstsa5q43a", "qstsThankYouComeAgain", "qstsThankYouComeAgainMulti", "qstsnull", "qstsnull", "qstsa5q43a", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa5q4", "NONE", "A5Q4InitAnya", "A5Q4InitAnya", "A5Q4InitAnya", "A5Q4InitAnya", "A5Q4SuccessfulAnya", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 39,
        quest_id: 35,
        act: 4,
        local: 4,
        reward_pending_slot: Some(3),
        text: ["A5Q5SuccessfulQualKehk", "qstsa5q51", "qstsa5q52", "qstsa5q53", "qstsa5q52", "qstsnull", "qstsThankYouComeAgain", "qstsThankYouComeAgainMulti", "qstsnull", "qstsnull", "qstsa5q52", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa5q5", "WarrivGossip2", "A5Q5InitQualKehk", "A5Q5InitQualKehk", "AncientsAct5IntroGossip1", "AncientsAct5IntroGossip1", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "AncientsAct5IntroGossip1", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
    StateTable {
        record: 40,
        quest_id: 36,
        act: 4,
        local: 5,
        reward_pending_slot: None,
        text: ["A5Q6SuccessfulTyrael", "qstsa5q61a", "qstsa5q62b", "qstsa5q62", "qstsa5q63", "qstsa5q64", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsprevious", "qstsprevious", "qstsother", "qstsComplete", "WarrivAct1IntroGossip1", "WarrivAct1IntroGossip1"],
        speech: ["qstsa5q6", "NONE", "A5Q6InitAncients", "A5Q6InitAncients", "A5Q6InitAncients", "A5Q6InitAncients", "A5Q6InitAncients", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "qstsnull", "WarrivAct1IntroGossip1"],
    },
];

#[cfg(test)]
mod tests;
