//! The installed tables the Bestiary reads (one load, shared read-only afterwards).
use crate::terror::TerrorRules;
use crate::tsv::Tsv;
use crate::Read;
use std::collections::HashMap;

pub const MONSTATS: &str = "data/global/excel/monstats.txt";
pub const MONSTATS2: &str = "data/global/excel/monstats2.txt";
pub const MONTYPE: &str = "data/global/excel/montype.txt";
pub const MONLVL: &str = "data/global/excel/monlvl.txt";
pub const LEVELS: &str = "data/global/excel/levels.txt";
pub const SUPERUNIQUES: &str = "data/global/excel/superuniques.txt";
pub const MONSOUNDS: &str = "data/global/excel/monsounds.txt";
pub const MONMODE: &str = "data/global/excel/monmode.txt";
pub const MONPRESET: &str = "data/global/excel/monpreset.txt";
pub const MONPLACE: &str = "data/global/excel/monplace.txt";
pub const LVLPREST: &str = "data/global/excel/lvlprest.txt";
pub const MONUMOD: &str = "data/global/excel/monumod.txt";
pub const DIFFICULTY_LEVELS: &str = "data/global/excel/difficultylevels.txt";
pub const MON_EQUIP: &str = "data/global/excel/monequip.txt";
pub const SKILLS: &str = "data/global/excel/skills.txt";
pub const SKILLDESC: &str = "data/global/excel/skilldesc.txt";
pub const MISSILES: &str = "data/global/excel/missiles.txt";
pub const STATES: &str = "data/global/excel/states.txt";
pub const SOUNDS: &str = "data/global/excel/sounds.txt";
pub const WEAPONS: &str = "data/global/excel/weapons.txt";
pub const ARMOR: &str = "data/global/excel/armor.txt";
pub const DESECRATED: &str = "data/hd/global/excel/desecratedzones.json";
pub const HD_MONSTERS: &str = "data/hd/character/monsters.json";
pub const STR_MONSTERS: &str = "data/local/lng/strings/monsters.json";
pub const STR_NPCS: &str = "data/local/lng/strings/npcs.json";
pub const STR_LEVELS: &str = "data/local/lng/strings/levels.json";
pub const STR_SKILLS: &str = "data/local/lng/strings/skills.json";
pub const STR_ITEMS: &str = "data/local/lng/strings/item-names.json";

/// Every installed file this crate reads (package input audit).
pub const INPUTS: &[&str] = &[
    MONSTATS, MONSTATS2, MONTYPE, MONLVL, LEVELS, SUPERUNIQUES, MONSOUNDS, MONMODE, MONPRESET, MONPLACE, LVLPREST, MONUMOD, DIFFICULTY_LEVELS, MON_EQUIP, SKILLS, SKILLDESC, MISSILES, STATES, SOUNDS, WEAPONS, ARMOR, DESECRATED, HD_MONSTERS,
    STR_MONSTERS, STR_NPCS, STR_LEVELS, STR_SKILLS, STR_ITEMS,
];

/// A string table (`Key` -> `enUS`), first entry of a key wins.
#[derive(Clone, Debug, Default)]
pub struct Strings(pub HashMap<String, String>);
impl Strings {
    pub fn parse_into(&mut self, bytes: &[u8]) -> Result<(), String> {
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim_start_matches('\u{feff}');
        let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        for e in v.as_array().into_iter().flatten() {
            if let (Some(k), Some(s)) = (e.get("Key").and_then(|x| x.as_str()), e.get("enUS").and_then(|x| x.as_str())) {
                self.0.entry(k.to_owned()).or_insert_with(|| s.to_owned());
            }
        }
        Ok(())
    }
    pub fn get(&self, key: &str) -> Option<&str> {
        if let Some(exact) = self.0.get(key) {
            return Some(exact.as_str());
        }
        if key.is_empty() {
            return None;
        }
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Tables {
    pub monstats: Tsv,
    pub monstats2: Tsv,
    pub montype: Tsv,
    pub monlvl: Tsv,
    pub levels: Tsv,
    pub superuniques: Tsv,
    pub monsounds: Tsv,
    pub monmode: Tsv,
    pub monpreset: Tsv,
    pub(crate) monplace: Tsv,
    pub(crate) preset_placements: crate::presets::PresetIndex,
    pub monumod: Tsv,
    pub difficulty_levels: Tsv,
    pub mon_equip: Tsv,
    pub skills: Tsv,
    pub skilldesc: Tsv,
    pub missiles: Tsv,
    pub states: Tsv,
    /// sounds.txt `Sound` -> `FileName` (only these two columns are kept: the table is 2 MB).
    pub sound_files: HashMap<String, String>,
    /// sounds.txt rows in table order, the columns the special-sound groups need (sounds.rs).
    pub sound_rows: Vec<crate::sounds::SoundRow>,
    /// sounds.txt `Sound` -> index into `sound_rows` (first row of that name).
    pub sound_index: HashMap<String, usize>,
    /// sounds.txt rows (lower case) a table links: any monsounds sound cell, any skills / missiles cell naming
    /// a sounds.txt row, each with its Redirect and group rows (sounds.rs `index_links`).
    pub sound_linked: std::collections::HashSet<String>,
    /// sounds.txt rows (lower case) that are only variants of another row (Redirect targets, group members).
    pub sound_variant_rows: std::collections::HashSet<String>,
    pub weapons: Tsv,
    pub armor: Tsv,
    /// Monster and NPC names (monsters.json, then npcs.json).
    pub mon_names: Strings,
    pub level_names: Strings,
    pub skill_names: Strings,
    pub item_names: Strings,
    /// monstats id -> HD unit directory (data/hd/character/monsters.json), lower-case keys.
    pub hd_dirs: HashMap<String, String>,
    /// NPC voice line texts by audio file (vo.json + metadata-audio-vo.json).
    pub npc_captions: crate::npc_speech::Captions,
    pub terror: Option<TerrorRules>,
    /// Files that could not be read or parsed (the fields they feed show "unknown").
    pub missing: Vec<String>,
}

impl Tables {
    /// monumod.txt `constants` of file row `row` (DATA; rows 1-3 / 4-6 / 7-9 are the minion / champion /
    /// unique life percents of Normal / Nightmare / Hell by the file's own row comments and the STATIC read).
    pub fn monumod_constant(&self, row: usize) -> Option<i32> {
        (row < self.monumod.len()).then(|| self.monumod.int_opt(row, "constants")).flatten()
    }

    /// Reads every input. monstats, monstats2, monlvl and levels are required; any other file that is
    /// missing is listed in [`Tables::missing`] and its fields stay unknown.
    pub fn load(read: Read) -> Result<Self, String> {
        let mut t = Tables::default();
        let req = |p: &str| read(p).map(|b| Tsv::parse(&b));
        t.monstats = req(MONSTATS)?;
        t.monstats2 = req(MONSTATS2)?;
        t.monlvl = req(MONLVL)?;
        t.levels = req(LEVELS)?;
        let mut missing = Vec::new();
        let mut opt = |p: &str| match read(p) {
            Ok(b) => Tsv::parse(&b),
            Err(e) => {
                missing.push(format!("{p}: {e}"));
                Tsv::default()
            }
        };
        t.montype = opt(MONTYPE);
        t.superuniques = opt(SUPERUNIQUES);
        t.monsounds = opt(MONSOUNDS);
        t.monmode = opt(MONMODE);
        t.monpreset = opt(MONPRESET);
        t.monplace = opt(MONPLACE);
        let lvlprest = opt(LVLPREST);
        t.monumod = opt(MONUMOD);
        t.difficulty_levels = opt(DIFFICULTY_LEVELS);
        t.mon_equip = opt(MON_EQUIP);
        t.skills = opt(SKILLS);
        t.skilldesc = opt(SKILLDESC);
        t.missiles = opt(MISSILES);
        t.states = opt(STATES);
        t.weapons = opt(WEAPONS);
        t.armor = opt(ARMOR);
        let sounds = opt(SOUNDS);
        drop(opt);
        t.preset_placements = crate::presets::load(&t, &lvlprest, read);
        if let (Some(s), Some(f)) = (sounds.col("Sound"), sounds.col("FileName")) {
            for r in &sounds.rows {
                if let Some(name) = r.get(s).filter(|v| !v.is_empty()) {
                    t.sound_files.entry(name.clone()).or_insert_with(|| r.get(f).cloned().unwrap_or_default());
                }
            }
        }
        for i in 0..sounds.len() {
            let name = sounds.get(i, "Sound");
            if name.is_empty() {
                continue;
            }
            t.sound_index.entry(name.to_owned()).or_insert(t.sound_rows.len());
            t.sound_rows.push(crate::sounds::SoundRow {
                name: name.to_owned(),
                file: sounds.get(i, "FileName").to_owned(),
                redirect: sounds.get(i, "Redirect").to_owned(),
                local: sounds.flag(i, "IsLocal"),
                group: sounds.int(i, "Group Size"),
                looped: sounds.flag(i, "Loop"),
                channel: sounds.get(i, "Channel").to_owned(),
            });
        }
        for (path, dst) in [(STR_MONSTERS, 0), (STR_NPCS, 0), (STR_LEVELS, 1), (STR_SKILLS, 2), (STR_ITEMS, 3)] {
            let s = match dst {
                0 => &mut t.mon_names,
                1 => &mut t.level_names,
                2 => &mut t.skill_names,
                _ => &mut t.item_names,
            };
            if let Err(e) = read(path).and_then(|b| s.parse_into(&b)) {
                missing.push(format!("{path}: {e}"));
            }
        }
        match read(HD_MONSTERS).and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).map_err(|e| e.to_string())) {
            Ok(v) => {
                for (k, d) in v.as_object().into_iter().flatten() {
                    if let Some(d) = d.as_str() {
                        t.hd_dirs.insert(k.to_ascii_lowercase(), d.to_owned());
                    }
                }
            }
            Err(e) => missing.push(format!("{HD_MONSTERS}: {e}")),
        }
        match read(DESECRATED).and_then(|b| TerrorRules::parse(&b)) {
            Ok(r) => t.terror = Some(r),
            Err(e) => missing.push(format!("{DESECRATED}: {e}")),
        }
        t.npc_captions = crate::npc_speech::Captions::load(read, crate::npc_speech::TEXT_LANGUAGE);
        if let Some(e) = &t.npc_captions.error {
            missing.push(e.clone());
        }
        t.missing = missing;
        crate::sounds::index_links(&mut t);
        Ok(t)
    }

    /// monlvl record of `level` (records in row order, clamped to the last record: SOURCE
    /// `DATATBLS_CalculateMonsterStatsByLevel` as ported in monster_hp) and the cell of `col`.
    pub fn monlvl(&self, level: i32, col: &str) -> Option<i32> {
        if self.monlvl.is_empty() || !self.monlvl.has(col) {
            return None;
        }
        let l = level.clamp(0, self.monlvl.len() as i32 - 1) as usize;
        Some(self.monlvl.int(l, col))
    }

    /// Item display name of an item code (weapons.txt / armor.txt `namestr` -> item-names.json).
    pub fn item_name(&self, code: &str) -> Option<String> {
        for t in [&self.weapons, &self.armor] {
            if let Some(r) = t.find("code", code) {
                let key = t.get(r, "namestr");
                if let Some(s) = self.item_names.get(key) {
                    return Some(s.to_owned());
                }
                let n = t.get(r, "name");
                if !n.is_empty() {
                    return Some(n.to_owned());
                }
            }
        }
        None
    }

    /// Display name of a levels.txt row (`LevelName` -> levels.json; the raw `LevelName` else).
    pub fn level_name(&self, row: usize) -> String {
        let key = self.levels.get(row, "LevelName");
        let key = if key.is_empty() { self.levels.get(row, "Name") } else { key };
        self.level_names.get(key).map_or_else(|| key.to_owned(), |s| s.to_owned())
    }
}
