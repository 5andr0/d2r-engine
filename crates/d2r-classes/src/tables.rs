//! The installed tables classes reads (one load, shared read-only afterwards).
use crate::Read;
use d2r_bestiary::tables::Strings;
use d2r_bestiary::tsv::Tsv;
use serde_json::Value;
use std::collections::HashMap;

pub const PLAYERCLASS: &str = "data/global/excel/playerclass.txt";
pub const CHARSTATS: &str = "data/global/excel/charstats.txt";
pub const PLRMODE: &str = "data/global/excel/plrmode.txt";
pub const SKILLS: &str = "data/global/excel/skills.txt";
pub const SKILLDESC: &str = "data/global/excel/skilldesc.txt";
pub const MISSILES: &str = "data/global/excel/missiles.txt";
pub const OVERLAY: &str = "data/global/excel/overlay.txt";
pub const STATES: &str = "data/global/excel/states.txt";
pub const MISSILES_JSON: &str = "data/hd/missiles/missiles.json";
pub const STR_SKILLS: &str = "data/local/lng/strings/skills.json";

/// Every installed file this crate reads directly (package input audit); the sound bank adds
/// `d2r_audio::tables::INPUTS` (sounds.txt, soundchannels.json).
pub const INPUTS: &[&str] = &[PLAYERCLASS, CHARSTATS, PLRMODE, SKILLS, SKILLDESC, MISSILES, OVERLAY, STATES, MISSILES_JSON, STR_SKILLS];

pub struct Tables {
    pub playerclass: Tsv,
    pub charstats: Tsv,
    pub plrmode: Tsv,
    pub skills: Tsv,
    pub skilldesc: Tsv,
    pub missiles: Tsv,
    pub overlay: Tsv,
    pub states: Tsv,
    pub missiles_json: Value,
    pub strings: Strings,
    pub sounds: Option<d2r_audio::tables::Bank>,
    /// Why the sound bank is missing (the sound links then read "unknown").
    pub sounds_err: Option<String>,
    missile_rows: HashMap<String, usize>,
    overlay_rows: HashMap<String, usize>,
    state_rows: HashMap<String, usize>,
    skill_rows: HashMap<String, usize>,
}

fn index(t: &Tsv, col: &str) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    if let Some(c) = t.col(col) {
        for (i, r) in t.rows.iter().enumerate() {
            if let Some(v) = r.get(c).filter(|v| !v.is_empty()) {
                m.entry(v.to_ascii_lowercase()).or_insert(i);
            }
        }
    }
    m
}

impl Tables {
    pub fn load(read: Read) -> Result<Self, String> {
        let tsv = |p: &str| read(p).map(|b| Tsv::parse(&b));
        let mut strings = Strings::default();
        if let Ok(b) = read(STR_SKILLS) {
            strings.parse_into(&b).map_err(|e| format!("{STR_SKILLS}: {e}"))?;
        }
        let missiles_json = serde_json::from_slice(&read(MISSILES_JSON)?).map_err(|e| format!("{MISSILES_JSON}: {e}"))?;
        let (sounds, sounds_err) = match d2r_audio::tables::Bank::load(read) {
            Ok(b) => (Some(b), None),
            Err(e) => (None, Some(e)),
        };
        let t = Tables {
            playerclass: tsv(PLAYERCLASS)?,
            charstats: tsv(CHARSTATS)?,
            plrmode: tsv(PLRMODE)?,
            skills: tsv(SKILLS)?,
            skilldesc: tsv(SKILLDESC)?,
            missiles: tsv(MISSILES)?,
            overlay: tsv(OVERLAY)?,
            states: tsv(STATES)?,
            missiles_json,
            strings,
            sounds,
            sounds_err,
            missile_rows: HashMap::new(),
            overlay_rows: HashMap::new(),
            state_rows: HashMap::new(),
            skill_rows: HashMap::new(),
        };
        Ok(t.indexed())
    }

    /// Tables from authored text (synthetic tests).
    pub fn from_parts(files: &HashMap<&str, &str>) -> Result<Self, String> {
        let read = |p: &str| files.get(p).map(|s| s.as_bytes().to_vec()).ok_or(format!("{p}: missing"));
        Self::load(&read)
    }

    fn indexed(mut self) -> Self {
        self.missile_rows = index(&self.missiles, "Missile");
        self.overlay_rows = index(&self.overlay, "overlay");
        self.state_rows = index(&self.states, "state");
        self.skill_rows = index(&self.skills, "skill");
        self
    }

    pub fn missile_row(&self, name: &str) -> Option<usize> {
        self.missile_rows.get(&name.to_ascii_lowercase()).copied()
    }
    pub fn overlay_row(&self, name: &str) -> Option<usize> {
        self.overlay_rows.get(&name.to_ascii_lowercase()).copied()
    }
    pub fn state_row(&self, name: &str) -> Option<usize> {
        self.state_rows.get(&name.to_ascii_lowercase()).copied()
    }
    pub fn skill_row(&self, name: &str) -> Option<usize> {
        self.skill_rows.get(&name.to_ascii_lowercase()).copied()
    }

    /// `missiles.json` key of a missiles.txt name: the name, else `_` before its trailing digits
    /// (blizzard1 -> blizzard_1). PORT of cast `hd_missile`.
    pub fn hd_missile(&self, name: &str) -> Option<String> {
        let map = &self.missiles_json;
        let lower = name.to_ascii_lowercase();
        if let Some(v) = map.get(&lower).and_then(Value::as_str) {
            return Some(v.to_string());
        }
        let digits = lower.len() - lower.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        if digits == 0 || digits == lower.len() {
            return None;
        }
        let (a, b) = lower.split_at(lower.len() - digits);
        map.get(format!("{a}_{b}")).and_then(Value::as_str).map(str::to_string)
    }

    /// Display name of a skills.txt row: skilldesc `str name` -> skills.json enUS.
    pub fn skill_display(&self, row: usize) -> Option<String> {
        let desc = self.skills.get(row, "skilldesc");
        let d = self.skilldesc.find("skilldesc", desc)?;
        let key = self.skilldesc.get(d, "str name");
        self.strings.get(key).map(str::to_owned)
    }
}
