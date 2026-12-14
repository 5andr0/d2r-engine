//! classes: every hero class of the install and every one of its skills, read through one generic,
//! table-driven chain (user order 2026-11-22 17:15: "integrate all hero classes and all their skills ... a test
//! binary so I can test the skills which are rendered dynamically").
//!
//! Every value comes from the installed game at run time (the caller passes a reader over original `data/...`
//! paths, normally GameFiles / CASC); nothing game-derived is bundled and no class or skill is typed in.
//!
//! Chain per skill ([`chain::SkillChain`]), each link with its source:
//! - `playerclass.txt` (class list, rows with a code) -> `charstats.txt` -> HD class entity
//!   `data/hd/character/player/<class name lower case>.json` (HYPOTHESIS: the folder is the lower-case class name;
//!   verified by presence for every class) -> its state machine, skeleton and part models;
//! - `skills.txt` row (`charclass`) -> `anim` (plrmode code) -> HD state (the skill's own `skillIndex` state, else
//!   the generic state of the mode; the map_avatar cast clip rule, PORT) -> clip per weapon family -> timeline
//!   release point;
//! - `srvmissile*` / `cltmissile*` -> `missiles.txt` row -> its sub, hit and explosion missiles ->
//!   `data/hd/missiles/missiles.json` -> HD entity -> `.particles` programs (the cast entity rule, PORT);
//! - `castoverlay` / `srvoverlay` / `tgtoverlay` / `prgoverlay` / `cltoverlaya/b` / `sumoverlay` -> `overlay.txt`
//!   `Character` -> `data/hd/overlays/<Character>/<overlay>.json` (the castoverlay rule, PORT) -> programs;
//! - `aurastate` / `auratargetstate` / `passivestate` / `State1..3` -> `states.txt` overlay columns -> overlays;
//! - `stsound` / `dosound*` / `tgtsound` / `prgsound` and the missiles' sound columns -> `sounds.txt` (Redirect)
//!   -> installed file (d2r_audio::tables, the sound resolver);
//! - the original function numbers the row names (`srvstfunc`, `srvdofunc`, `cltstfunc`, `cltdofunc`, ... and the
//!   missiles' `pSrvDoFunc` / `pCltDoFunc` / `pSrvHitFunc` / `pCltHitFunc`), with how many rows share each number.
//!
//! Status words as in the wiki: DATA (a table value), PORT (an existing project rule reused), HYPOTHESIS,
//! UNRESOLVED (shown "unknown").
pub mod chain;
pub mod names;
pub mod report;
pub mod tables;

pub use chain::{ClassChain, Listing, SkillChain};
pub use tables::Tables;

/// Reader over original `data/...` paths (same shape as `d2r_audio::tables::Read`).
pub type Read<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;
/// Presence probe over original `data/...` paths (no read of the bytes).
pub type Exists<'a> = &'a dyn Fn(&str) -> bool;

/// Reader over the active GameFiles (D2R_GAME_FILES) or `legacy_root` when GameFiles is inactive.
pub fn game_reader(legacy_root: std::path::PathBuf) -> impl Fn(&str) -> Result<Vec<u8>, String> {
    move |rel: &str| d2r_assets::gamefiles::read_under(&legacy_root, rel).map_err(|e| format!("{rel}: {e}"))
}

/// Presence probe: the storage listing when GameFiles is active, else a file under `legacy_root`.
pub fn game_exists(legacy_root: std::path::PathBuf) -> impl Fn(&str) -> bool {
    move |rel: &str| match d2r_assets::gamefiles::active() {
        Some(g) => g.contains(rel),
        None => legacy_root.join(rel).is_file(),
    }
}

#[cfg(test)]
mod tests;
