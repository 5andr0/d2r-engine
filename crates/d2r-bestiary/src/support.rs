//! The derived "supported" flag (never typed in): each check reads the data or asks the engine
//! ([`Probe`], answered by the viewer from d2r-render: model load, clip keys, ported skills, approval).
//! A check the probe cannot answer is `None` ("unknown") and keeps the level from "full".
use crate::catalog::{Mode, SkillSlot, SoundRef};
use crate::tables::Tables;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SupportLevel {
    /// Every check passes and a human approval exists.
    Full,
    /// Every engine check passes; no human approval (or approval unknown).
    Engine,
    /// The model loads; some clips, skills or sounds are missing or unknown.
    Partial,
    /// No HD model, or the engine cannot load it.
    None,
    /// The HD model data exists but the engine was not asked whether it loads (no engine probe).
    Unknown,
}

impl SupportLevel {
    pub fn label(self) -> &'static str {
        match self {
            SupportLevel::Full => "Full support",
            SupportLevel::Engine => "Engine support (no human approval)",
            SupportLevel::Partial => "Partial support",
            SupportLevel::None => "Not supported",
            SupportLevel::Unknown => "Support unknown (engine not asked)",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub name: &'static str,
    /// `None` = unknown (not answerable here).
    pub pass: Option<bool>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Support {
    pub level: SupportLevel,
    pub checks: Vec<Check>,
}

impl Support {
    /// Update the catalogue checks with the completed default preview load.
    /// This proves the model and pose paths only. Materials, sound playback,
    /// skill effects and approval still require their own checks.
    pub fn record_preview_model(&mut self, modes: &[Mode], result: Result<&[String], &str>) {
        let (load, clips) = match result {
            Ok(clips) => (
                Check { name: "model loads", pass: Some(true), detail: "default Bestiary preview loaded".into() },
                clip_check(modes, clips),
            ),
            Err(error) => (
                Check { name: "model loads", pass: Some(false), detail: error.to_owned() },
                Check { name: "clips", pass: None, detail: "model not loaded".into() },
            ),
        };
        for check in &mut self.checks {
            match check.name {
                "model loads" => *check = load.clone(),
                "clips" => *check = clips.clone(),
                _ => {}
            }
        }
        self.level = support_level(&self.checks);
    }

    /// Failed or unknown checks, one line each (the listing tool's "why").
    pub fn reasons(&self) -> Vec<String> {
        self.checks
            .iter()
            .filter(|c| c.pass != Some(true))
            .map(|c| format!("{}: {}{}", c.name, if c.pass.is_none() { "unknown, " } else { "" }, c.detail))
            .collect()
    }
}

/// Model answer of the engine for one HD unit directory.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelProbe {
    /// The unit's clip keys (`combined.animations` timeline keys: neutral, walk, attack1, ...).
    pub clips: Vec<String>,
    /// The HD variant entry the engine would draw is the identity colourisation (map_cows rule).
    pub palette_identity: Option<bool>,
}

/// Engine questions (the viewer implements this over d2r-render; CPU tests use [`NoEngine`]).
pub trait Probe {
    /// Does a mapped enemy or NPC definition exist in storage? `None` unknown.
    fn entity_exists(&self, hd_dir: &str) -> Option<bool>;
    /// Load the HD unit as the scene does (ActorSet): `Some(Ok)` loads, `Some(Err)` the error, `None` not asked.
    fn model(&self, hd_dir: &str) -> Option<Result<ModelProbe, String>>;
    /// Is the skill played by the engine for this monster (map_monsters::skill_ported)? `None` unknown.
    fn skill_ported(&self, monstats_id: &str, slot: &SkillSlot) -> Option<bool>;
    /// The viewer's approved-kind row: `Some(Some(text))` approved with that text, `Some(None)` not in the
    /// viewer table, `None` unknown.
    fn approval(&self, monstats_id: &str) -> Option<Option<String>>;
    /// Does a sound file exist in the storage? `None` unknown.
    fn sound_file_exists(&self, _file: &str) -> Option<bool> {
        None
    }
}

/// Probe without an engine: every engine answer is unknown.
pub struct NoEngine;
impl Probe for NoEngine {
    fn entity_exists(&self, _: &str) -> Option<bool> {
        None
    }
    fn model(&self, _: &str) -> Option<Result<ModelProbe, String>> {
        None
    }
    fn skill_ported(&self, _: &str, _: &SkillSlot) -> Option<bool> {
        None
    }
    fn approval(&self, _: &str) -> Option<Option<String>> {
        None
    }
}

/// Probe over a storage file list only (entity and sound file existence); engine answers unknown.
pub struct StorageProbe<F: Fn(&str) -> bool>(pub F);
impl<F: Fn(&str) -> bool> Probe for StorageProbe<F> {
    fn entity_exists(&self, hd_dir: &str) -> Option<bool> {
        Some(["enemy", "npc"].iter().any(|category| {
            (self.0)(&format!("data/hd/character/{category}/{hd_dir}.json"))
        }))
    }
    fn model(&self, _: &str) -> Option<Result<ModelProbe, String>> {
        None
    }
    fn skill_ported(&self, _: &str, _: &SkillSlot) -> Option<bool> {
        None
    }
    fn approval(&self, _: &str) -> Option<Option<String>> {
        None
    }
    fn sound_file_exists(&self, file: &str) -> Option<bool> {
        Some(sound_paths(file).iter().any(|p| (self.0)(p)))
    }
}

/// Storage paths a sounds.txt `FileName` can live at, HD tree first (the d2r_audio::tables
/// `SoundRow::paths` rule for sfx rows: `data/hd/global/sfx/<file>`, then `data/global/sfx/<file>`).
pub fn sound_paths(file: &str) -> [String; 2] {
    let f = file.replace('\\', "/").to_ascii_lowercase();
    [format!("data/hd/global/sfx/{f}"), format!("data/global/sfx/{f}")]
}

/// Evaluate the checks of one monster.
pub fn evaluate(_t: &Tables, id: &str, hd_dir: Option<&str>, modes: &[Mode], skills: &[SkillSlot], sounds: &[SoundRef], probe: &dyn Probe) -> Support {
    let mut checks = Vec::new();
    // 1. model data
    let entity = match hd_dir {
        None => {
            checks.push(Check { name: "model data", pass: Some(false), detail: "data/hd/character/monsters.json has no entry for this id".into() });
            Some(false)
        }
        Some(d) => {
            let e = probe.entity_exists(d);
            checks.push(Check { name: "model data", pass: e, detail: format!("mapped enemy or NPC definition for {d}") });
            e
        }
    };
    // 2. engine load + 3. clips + 4. palette
    let model = hd_dir.filter(|_| entity != Some(false)).and_then(|d| probe.model(d));
    match &model {
        None => {
            checks.push(Check { name: "model loads", pass: None, detail: "engine not asked".into() });
        }
        Some(Err(e)) => {
            checks.push(Check { name: "model loads", pass: Some(false), detail: e.clone() });
        }
        Some(Ok(_)) => {
            checks.push(Check { name: "model loads", pass: Some(true), detail: "ActorSet".into() });
        }
    }
    match &model {
        Some(Ok(m)) => {
            checks.push(clip_check(modes, &m.clips));
            checks.push(Check {
                name: "palette",
                pass: m.palette_identity,
                detail: match m.palette_identity {
                    Some(true) => "identity variant".into(),
                    Some(false) => "non-identity unit variant palette: withheld by the viewer (map_cows)".into(),
                    None => "not checked".into(),
                },
            });
        }
        _ => {
            checks.push(Check { name: "clips", pass: None, detail: "model not loaded".into() });
            checks.push(Check { name: "palette", pass: None, detail: "model not loaded".into() });
        }
    }
    // 5. skills
    let mut sk_unknown = false;
    let mut sk_missing = Vec::new();
    for s in skills {
        match probe.skill_ported(id, s) {
            Some(true) => {}
            Some(false) => sk_missing.push(format!("{} ({})", s.skill, s.mode)),
            None => sk_unknown = true,
        }
    }
    checks.push(Check {
        name: "skills",
        pass: if !sk_missing.is_empty() { Some(false) } else if sk_unknown { None } else { Some(true) },
        detail: if skills.is_empty() {
            "no skills".into()
        } else if !sk_missing.is_empty() {
            format!("not played: {}", sk_missing.join(", "))
        } else if sk_unknown {
            format!("{} skill(s), engine not asked", skills.len())
        } else {
            format!("{} skill(s) played", skills.len())
        },
    });
    // 6. sounds
    let mut snd_missing = Vec::new();
    let mut snd_unknown = false;
    for s in sounds {
        match &s.file {
            None => snd_missing.push(format!("{} {} (no sounds.txt row)", s.column, s.sound)),
            Some(f) => match probe.sound_file_exists(f) {
                Some(true) => {}
                Some(false) => snd_missing.push(format!("{} {} (file {f} not in the storage)", s.column, s.sound)),
                None => snd_unknown = true,
            },
        }
    }
    checks.push(Check {
        name: "sounds",
        pass: if !snd_missing.is_empty() { Some(false) } else if snd_unknown { None } else { Some(true) },
        detail: if sounds.is_empty() { "no monsounds row or no sounds".into() } else if snd_missing.is_empty() { format!("{} sound(s)", sounds.len()) } else { snd_missing.join("; ") },
    });
    // 7. viewer approval
    let approval = probe.approval(id);
    checks.push(Check {
        name: "human approval",
        pass: approval.as_ref().map(|a| a.as_ref().is_some_and(|t| !t.trim_start().to_ascii_lowercase().starts_with("none"))),
        detail: match &approval {
            None => "viewer table not asked".into(),
            Some(None) => "not in the viewer's approved kinds".into(),
            Some(Some(t)) => t.clone(),
        },
    });
    Support { level: support_level(&checks), checks }
}

fn clip_check(modes: &[Mode], clips: &[String]) -> Check {
    let missing: Vec<&str> = modes.iter().filter(|mode| !mode.clip.is_empty() && mode.token != "SQ"
        && !clips.iter().any(|clip| clip.eq_ignore_ascii_case(&mode.clip))).map(|mode| mode.token).collect();
    Check {
        name: "clips", pass: Some(missing.is_empty()),
        detail: if missing.is_empty() { format!("{} modes, every one has its clip", modes.len()) }
            else { format!("no HD clip for mode(s) {}", missing.join(", ")) },
    }
}

fn support_level(checks: &[Check]) -> SupportLevel {
    let get = |name| checks.iter().find(|check| check.name == name).and_then(|check| check.pass);
    let loads = get("model loads");
    if get("model data") == Some(false) || loads == Some(false) {
        SupportLevel::None
    } else if loads != Some(true) {
        // Without an engine answer the model is not known to load.
        SupportLevel::Unknown
    } else {
        let engine_ok = ["clips", "palette", "skills", "sounds"].iter().all(|n| get(n) == Some(true));
        match (engine_ok, get("human approval")) {
            (true, Some(true)) => SupportLevel::Full,
            (true, _) => SupportLevel::Engine,
            (false, _) => SupportLevel::Partial,
        }
    }
}
