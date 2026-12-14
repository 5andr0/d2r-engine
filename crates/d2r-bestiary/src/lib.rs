//! bestiary: the monster catalogue behind the Bestiary page.
//!
//! Every value comes from the installed game at run time (the caller passes a reader over original
//! `data/...` paths, normally the viewer's GameFiles/CASC reader); nothing game-derived is bundled and
//! no monster is typed in by hand. A field whose source is not read is `None` and shown "unknown".
//!
//! Sources:
//! - `data/global/excel/monstats.txt`, `monstats2.txt`, `montype.txt`, `monlvl.txt`, `levels.txt`,
//!   `superuniques.txt`, `monsounds.txt`, `monmode.txt`, `monpreset.txt`, `monumod.txt`, `skills.txt`,
//!   `skilldesc.txt`, `missiles.txt`, `states.txt`, `sounds.txt`, `weapons.txt`, `armor.txt`;
//! - `lvlprest.txt` and the whole-area Act I `.ds1` files it references (authored preset placements);
//! - `data/hd/global/excel/desecratedzones.json` (terror zone bounds, boosts, zone levels);
//! - `data/hd/character/monsters.json` (monstats id -> HD unit directory);
//! - `data/local/lng/strings/{monsters,npcs,levels,skills,item-names}.json` (in-game names, enUS).
//!
//! Status words as in the wiki: DATA (a table value shown as it is), SOURCE (a rule of the classic
//! reference, ported), STATIC / UNRESOLVED (a hardcoded rule not read yet: shown "unknown").
pub mod catalog;
pub mod modifiers;
// The per-NPC speech catalogue of the Sounds drop-down.
pub mod npc_speech;
mod indirect;
pub mod page;
pub mod palette;
mod presets;
pub mod sounds;
pub mod skill_damage;
pub mod stats;
pub mod support;
pub mod tables;
pub mod terror;
pub mod tsv;

pub use catalog::{Entry, EntryKind, Filter, Info};
pub use stats::Stats;
pub use support::{Check, Probe, Support, SupportLevel};
pub use tables::Tables;
pub use terror::TerrorRules;

/// Reader over original `data/...` paths (same shape as `d2r_audio::tables::Read`).
pub type Read<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

/// Reader over the active GameFiles (D2R_GAME_FILES) or `legacy_root` when GameFiles is inactive.
pub fn game_reader(legacy_root: std::path::PathBuf) -> impl Fn(&str) -> Result<Vec<u8>, String> {
    move |rel: &str| d2r_assets::gamefiles::read_under(&legacy_root, rel).map_err(|e| format!("{rel}: {e}"))
}

#[cfg(test)]
mod tests;
