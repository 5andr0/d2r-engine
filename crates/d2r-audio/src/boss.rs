//! music boss: boss and unique monster voice rules that are pure data or sound selection
//! The calls are hook diffs for path (AI), monster (unit
//! events) and sound (playback, `audio::unit_row` keeps the row choice); nothing here
//! plays a sound.
//!
//! Taunt (monsounds `Taunt`), STATIC, equal to the classic reference
//! `AITHINK_HandleMonsterAiPreActions` (D2MOO 2eef3a65):
//! - who: the Summoner (monstats `*hcIdx` 250), a unit with the unique type flag (unique and
//!   superunique: the classic spawn path sets the unique flag for superuniques too), or a monstats
//!   row with `boss` = 1;
//! - when: in the AI pre-action step, before the AI function: the unit's target is a player closer
//!   than 20 (the AI's target distance) and the AI control flag 0x10 is clear;
//! - then: unit event 17 (client: monsounds `Taunt`, no chance, no delay), the flag 0x10 is set (so
//!   once per AI control), the unit idles in neutral for 20 frames, and the AI function does not run
//!   this think.
//!
//! Flee (monsounds `Flee`), STATIC: the Fallen flee decision draws 1 in 20 and sends unit event 18;
//! the client plays `Flee` only when the global sound counter moved at least 4 since the last sound
//! action. monster's `FleeStarted { sound17 }` already carries the draw (classic numbering 17).
//!
//! UNRESOLVED: which monstats column the D2R boss bit is (the flag byte read in the pre-action; `boss`
//! is the classic `MONSTERS_IsBoss` column, HYPOTHESIS for D2R); when the AI control flag 0x10 is
//! cleared again (a new AI control, not traced).
use crate::tables::Tsv;

/// AI target distance below which the taunt fires (STATIC, `< 20`).
pub const TAUNT_RANGE: u32 = 20;
/// Neutral idle after the taunt, in AI frames (STATIC).
pub const TAUNT_IDLE_FRAMES: u32 = 20;
/// Client unit event code that plays monsounds `Taunt` (STATIC; the classic reference sends 16).
pub const TAUNT_EVENT: u16 = 17;
/// Client unit event code that plays monsounds `Flee` (STATIC; classic 17).
pub const FLEE_EVENT: u16 = 18;
/// The Fallen flee cry: one draw of this, 0 plays (STATIC, `roll % 20 < 1`).
pub const FLEE_CHANCE: u32 = 20;
/// The client plays `Flee` only when the global sound counter advanced by at least this (STATIC).
pub const FLEE_GLOBAL_GAP: u32 = 4;
/// monstats `*hcIdx` of the Summoner (STATIC, the pre-action compares the class with 250).
pub const SUMMONER_HC_IDX: i64 = 250;

/// The monster's spawn class as the game's type flags see it (map_units `UnitClass`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonClass {
    Normal,
    Champion,
    Unique,
    Minion,
    SuperUnique,
}

impl MonClass {
    /// The unique type flag (0x08) is set: uniques and superuniques (classic reference spawn path).
    pub fn unique_flag(self) -> bool {
        matches!(self, MonClass::Unique | MonClass::SuperUnique)
    }
}

/// The pre-action taunt applies to this unit at all (STATIC rule, see the module text).
pub fn taunt_eligible(class: MonClass, monstats_boss: bool, hc_idx: i64) -> bool {
    hc_idx == SUMMONER_HC_IDX || class.unique_flag() || monstats_boss
}

/// One AI think: the taunt fires now. `target_distance` is the AI's target distance; `flag_0x10` the
/// unit's AI control flag (set after the first taunt).
pub fn taunt_due(eligible: bool, target_is_player: bool, target_distance: u32, flag_0x10: bool) -> bool {
    eligible && target_is_player && target_distance < TAUNT_RANGE && !flag_0x10
}

/// The `Taunt` sound of a monsounds row (None: the row sets none, the unit taunts silently).
pub fn taunt_sound(monsounds: &Tsv, row_id: &str) -> Option<String> {
    let row = monsounds.rows.iter().find(|r| monsounds.get(r, "Id") == row_id)?;
    Some(monsounds.get(row, "Taunt").to_string()).filter(|s| !s.is_empty())
}

/// An Act 1 boss or unique of the night-8 audit: display name, monstats `Id`, superuniques.txt name
/// (None: placed by its monstats row alone), and the class the spawn gives it.
pub const ACT1_AUDIT: [(&str, &str, Option<&str>, MonClass); 10] = [
    ("Bishibosh", "fallenshaman1", Some("Bishibosh"), MonClass::SuperUnique),
    ("Corpsefire", "zombie1", Some("Corpsefire"), MonClass::SuperUnique),
    ("Blood Raven", "bloodraven", None, MonClass::Normal),
    ("Griswold", "griswold", Some("Griswold"), MonClass::SuperUnique),
    ("The Smith", "smith", Some("The Smith"), MonClass::SuperUnique),
    ("The Countess", "corruptrogue3", Some("The Countess"), MonClass::SuperUnique),
    ("Andariel", "andariel", None, MonClass::Normal),
    ("Fallen", "fallen1", None, MonClass::Normal),
    ("Fallen Shaman", "fallenshaman1", None, MonClass::Normal),
    ("Quill Rat", "quillrat1", None, MonClass::Normal),
];

/// The row a unit plays (SOURCE: superuniques.txt `MonSound` when set, else monstats `MonSound`;
/// `UMonSound` stays UNRESOLVED as in sound's `unit_row`, which owns this choice in the viewer).
pub fn monsounds_row(monstats: &Tsv, superuniques: &Tsv, monstats_id: &str, superunique: Option<&str>) -> Option<String> {
    if let Some(name) = superunique {
        let su = superuniques.rows.iter().find(|r| superuniques.get(r, "Superunique") == name)?;
        let s = superuniques.get(su, "MonSound");
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    let ms = monstats.rows.iter().find(|r| monstats.get(r, "Id") == monstats_id)?;
    Some(monstats.get(ms, "MonSound").to_string()).filter(|s| !s.is_empty())
}

/// One audit line: what the game would taunt with for a monster of [`ACT1_AUDIT`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TauntLine {
    pub name: &'static str,
    pub row: String,
    pub eligible: bool,
    pub taunt: Option<String>,
}

/// The taunt audit of [`ACT1_AUDIT`] from the installed tables.
pub fn act1_taunts(monstats: &Tsv, superuniques: &Tsv, monsounds: &Tsv) -> Result<Vec<TauntLine>, String> {
    let hc = if monstats.has("*hcIdx") { "*hcIdx" } else { "hcIdx" };
    ACT1_AUDIT
        .iter()
        .map(|&(name, id, su, class)| {
            let ms = monstats.rows.iter().find(|r| monstats.get(r, "Id") == id).ok_or(format!("monstats has no {id}"))?;
            let row = monsounds_row(monstats, superuniques, id, su).ok_or(format!("{name}: no monsounds row"))?;
            let eligible = taunt_eligible(class, monstats.get(ms, "boss") == "1", monstats.int(ms, hc));
            Ok(TauntLine { name, taunt: taunt_sound(monsounds, &row), row, eligible })
        })
        .collect()
}

#[cfg(test)]
#[path = "boss_tests.rs"]
mod tests;
