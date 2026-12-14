//! Viewer tab options (the extra "Viewer" tab, owner ui). The game has no such page: every
//! row, label and tooltip is AUTHORED; the widgets are the game's.
//!
//! First set: feature switches their owners read once at start-up from their env variables (features ship ON,
//! env turns them off). The owners' code stays unchanged: like the Video page's next-start options, the viewer
//! exports a stored value in the owner's syntax at the start of an unscripted windowed run ([`exports`]), never
//! over a variable the run sets (HOST POLICY).
//!
//! | id | env (owner, reader) |
//! |---|---|
//! | `viewer.audio` | `D2R_AUDIO` (sound audio, also the loading screen sound; `0` = off) |
//! | `viewer.audio_3d` | `D2R_AUDIO_3D` (sound audio spatial voices; `0` / off / false / no = off) |
//! | `viewer.audio_steam` | `D2R_AUDIO_STEAM` (sound steam_mixer, on when phonon.dll is beside the exe; `0` / off / false / no = off) |
//! | `viewer.audio_steam_output` | `D2R_AUDIO_STEAM_OUTPUT` (steam_mixer: headphones = HRTF (default) / speakers = Steam panning) |
//! | `viewer.audio_compressor` | `D2R_AUDIO_COMPRESSOR` (sound audio `compressor_switch`) |
//! | `viewer.music` | `D2R_MUSIC` (music `ENV_SWITCH`) |
//! | `viewer.monsters` | `D2R_MONSTERS` (monster `enabled`; only `0` = off) |
//! | `viewer.monster_mode` | `D2R_MONSTER_MODE` (monster `SpawnMode::parse`: game (default) / cows / all; key C) |
//! | `viewer.monster_density` | `D2R_MONSTER_DENSITY` (monster `density_from_env`: 1 (default) / 2 / 4 / 8, the key B steps) |
//! | `viewer.difficulty` | `D2R_DIFFICULTY` (new; words of seed_world `difficulty_ref`: normal / nightmare / hell, `0..2`). Default `viewer` = today's mix (Normal tables, Static Field with the Hell floor), nothing exported. No owner reads the selected difficulty yet (sorclight proposal). |
//! | `viewer.loading_screen` | `D2R_LOADSCREEN` (load `mode_from`: fit (default, `center`) / corner (`source`) / off (`0`)) |
//! | `viewer.intro_video` | `D2R_LOGO_VIDEO` (logo in loadscreen `video_on_from`) |
//!
//! Live: `viewer.hud` (the viewer text HUD, key H; no env) is synced with `Hud::visible` each window frame.
//! Live: the free-fly camera rows ([`FLY`]: speed, fast multiplier, mouse sensitivity, field of view; CLI `--speed`,
//! `--fast-multiplier`, `--sensitivity`, `--vfov`, no env) are synced with viewer `FlyParams` each window frame; the
//! wheel and +/- keys change the speed and write it back.
use crate::{Def, Kind, Source, Store};
use serde_json::{json, Value};

/// Shared temporal stabilization preference for the Video tab and Bestiary preview.
pub const DLSS5_STABILIZATION: &str = "video.dlss5_stabilization";
pub(crate) const BESTIARY_DLSS_NR_DEF: Def = Def {
    id: ids::BESTIARY_DLSS_NR, kind: Kind::OptionalBool, default: Value::Null, env: None,
};

/// Option ids (permanent document keys).
pub mod ids {
    pub const BESTIARY_DLSS_NR: &str = "viewer.bestiary_dlss_nr";
    pub const AUDIO: &str = "viewer.audio";
    pub const AUDIO_3D: &str = "viewer.audio_3d";
    pub const AUDIO_COMPRESSOR: &str = "viewer.audio_compressor";
    pub const AUDIO_STEAM: &str = "viewer.audio_steam";
    pub const AUDIO_STEAM_OUTPUT: &str = "viewer.audio_steam_output";
    pub const MUSIC: &str = "viewer.music";
    pub const MONSTERS: &str = "viewer.monsters";
    pub const MONSTER_MODE: &str = "viewer.monster_mode";
    pub const MONSTER_DENSITY: &str = "viewer.monster_density";
    pub const DIFFICULTY: &str = "viewer.difficulty";
    pub const LOADING_SCREEN: &str = "viewer.loading_screen";
    pub const INTRO_VIDEO: &str = "viewer.intro_video";
    pub const HUD: &str = "viewer.hud";
    pub const FLY_SPEED: &str = "viewer.fly_speed";
    pub const FLY_FAST: &str = "viewer.fly_fast_multiplier";
    pub const MOUSE_SENSITIVITY: &str = "viewer.mouse_sensitivity";
    pub const FLY_FOV: &str = "viewer.fly_fov";
}

/// A live free-fly row: (id, viewer default in its unit, store units per viewer unit). The store keeps integers:
/// speed HD/s, multiplier, sensitivity in % of the viewer default (0.12 degrees per mouse count), field of view degrees.
/// Defaults and limits: viewer `FlyParams::default` / `FLY_SPEED_RANGE` (speed below 1 HD/s only by wheel / keys)
/// and `FlyParams::check` (AUTHORED viewer values, no game counterpart).
pub const FLY: &[(&str, f32, f32)] = &[(ids::FLY_SPEED, 60., 1.), (ids::FLY_FAST, 5., 1.), (ids::MOUSE_SENSITIVITY, 0.12, 100. / 0.12), (ids::FLY_FOV, 60., 1.)];

pub const LOADING_SCREEN: &[&str] = &["fit", "corner", "off"];
/// monster spawn modes (`SpawnMode::word`) and the key B density steps (`DENSITY_STEPS`).
pub const MONSTER_MODE: &[&str] = &["game", "cows", "all"];
pub const MONSTER_DENSITY: &[&str] = &["1", "2", "4", "8"];
/// `viewer` = today's viewer (HOST POLICY: Normal rows and monster columns, Static Field with the Hell
/// `StaticFieldMin`); then the game's three difficulties (difficultylevels.txt rows).
pub const DIFFICULTY: &[&str] = &["viewer", "normal", "nightmare", "hell"];
/// steam_mixer `D2R_AUDIO_STEAM_OUTPUT` words (an unknown word: headphones and one console note, the owner's rule).
pub const STEAM_OUTPUT: &[&str] = &["headphones", "speakers"];

/// A live free-fly value (viewer unit, [`FLY`]) as the stored integer, clamped to the row's range (the wheel can go
/// below 1 HD/s: stored as 1).
pub fn fly_store_value(id: &str, live: f32) -> Option<i64> {
    let (_, _, k) = FLY.iter().find(|(i, _, _)| *i == id)?;
    let v = (live * k).round() as i64;
    match defs().into_iter().find(|d| d.id == id)?.kind {
        Kind::Int { min, max } => Some(v.clamp(min, max)),
        _ => None,
    }
}

pub fn defs() -> Vec<Def> {
    let on = |id, env| Def { id, kind: Kind::Bool, default: json!(true), env: Some(env) };
    vec![
        on(ids::AUDIO, "D2R_AUDIO"),
        on(ids::AUDIO_3D, "D2R_AUDIO_3D"),
        on(ids::AUDIO_COMPRESSOR, "D2R_AUDIO_COMPRESSOR"),
        on(ids::AUDIO_STEAM, "D2R_AUDIO_STEAM"),
        Def { id: ids::AUDIO_STEAM_OUTPUT, kind: Kind::Word(STEAM_OUTPUT), default: json!("headphones"), env: Some("D2R_AUDIO_STEAM_OUTPUT") },
        on(ids::MUSIC, "D2R_MUSIC"),
        on(ids::MONSTERS, "D2R_MONSTERS"),
        Def { id: ids::MONSTER_MODE, kind: Kind::Word(MONSTER_MODE), default: json!("game"), env: Some("D2R_MONSTER_MODE") },
        Def { id: ids::MONSTER_DENSITY, kind: Kind::Word(MONSTER_DENSITY), default: json!("1"), env: Some("D2R_MONSTER_DENSITY") },
        Def { id: ids::DIFFICULTY, kind: Kind::Word(DIFFICULTY), default: json!("viewer"), env: Some("D2R_DIFFICULTY") },
        Def { id: ids::LOADING_SCREEN, kind: Kind::Word(LOADING_SCREEN), default: json!("fit"), env: Some("D2R_LOADSCREEN") },
        on(ids::INTRO_VIDEO, "D2R_LOGO_VIDEO"),
        Def { id: ids::HUD, kind: Kind::Bool, default: json!(true), env: None },
        Def { id: ids::FLY_SPEED, kind: Kind::Int { min: 1, max: 600 }, default: json!(60), env: None },
        Def { id: ids::FLY_FAST, kind: Kind::Int { min: 1, max: 20 }, default: json!(5), env: None },
        Def { id: ids::MOUSE_SENSITIVITY, kind: Kind::Int { min: 10, max: 500 }, default: json!(100), env: None },
        Def { id: ids::FLY_FOV, kind: Kind::Int { min: 20, max: 120 }, default: json!(60), env: None },
    ]
}

/// An explicit local Bestiary setting. An absent setting inherits the saved Video setting.
pub fn bestiary_dlss_nr_preference(s: &Store) -> Option<bool> {
    s.get(ids::BESTIARY_DLSS_NR).as_bool()
}

/// The Bestiary checkbox and hotkey persist only their local setting.
pub fn save_bestiary_dlss_nr(s: &mut Store, on: bool) -> Result<(), String> {
    s.save_option(ids::BESTIARY_DLSS_NR, Value::Bool(on))
}

/// Persist the shared Video preference from a Bestiary checkbox or shortcut.
pub fn save_dlss5_stabilization(s: &mut Store, on: bool) -> Result<(), String> {
    s.save_option(DLSS5_STABILIZATION, Value::Bool(on))
}

/// The owner's env spelling -> the stored value. Each switch reads only its "off" words as off (anything else,
/// including `1`, leaves the feature on); `D2R_AUDIO` knows only `0`.
pub fn bool_alias(id: &str, w: &str) -> Option<bool> {
    let w = w.trim().to_ascii_lowercase();
    match id {
        ids::AUDIO | ids::MONSTERS => Some(w != "0"),
        ids::AUDIO_3D | ids::AUDIO_COMPRESSOR | ids::AUDIO_STEAM | ids::MUSIC | ids::INTRO_VIDEO => Some(!matches!(w.as_str(), "0" | "off" | "false" | "no")),
        _ => None,
    }
}

/// `D2R_LOADSCREEN` spellings (load `mode_from`).
pub fn alias(id: &str, w: &str) -> Option<&'static str> {
    Some(match (id, w) {
        (ids::LOADING_SCREEN, "center" | "") => "fit",
        (ids::LOADING_SCREEN, "source") => "corner",
        (ids::LOADING_SCREEN, "0") => "off",
        (ids::MONSTER_MODE, "lists" | "levels") => "game",
        (ids::MONSTER_MODE, "cow") => "cows",
        (ids::DIFFICULTY, "0") => "normal",
        (ids::DIFFICULTY, "1") => "nightmare",
        (ids::DIFFICULTY, "2") => "hell",
        _ => return None,
    })
}

/// The stored value in the owner's env syntax; `None` = the owner's default (on / fit), nothing to set.
pub fn env_value(id: &str, v: &Value) -> Option<String> {
    match (id, v) {
        (ids::LOADING_SCREEN, Value::String(w)) => match w.as_str() {
            "corner" => Some("corner".into()),
            "off" => Some("0".into()),
            _ => None,
        },
        (ids::MONSTER_MODE, Value::String(w)) => (w != "game").then(|| w.clone()),
        (ids::MONSTER_DENSITY, Value::String(w)) => (w != "1").then(|| w.clone()),
        (ids::DIFFICULTY, Value::String(w)) => (w != "viewer").then(|| w.clone()),
        (ids::AUDIO_STEAM_OUTPUT, Value::String(w)) => (w == "speakers").then(|| "speakers".into()),
        (_, Value::Bool(false)) => Some("0".into()),
        _ => None,
    }
}

/// (env variable, value) for every viewer switch the options file sets and the run's environment does not.
pub fn exports(s: &Store) -> Vec<(&'static str, String)> {
    defs()
        .iter()
        .filter(|d| s.source(d.id) == Source::Stored)
        .filter_map(|d| Some((d.env?, env_value(d.id, &s.get(d.id))?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemBackend, DOC};

    fn store(doc: Option<&str>, env: &[(&str, &str)]) -> Store {
        let mut b = MemBackend::default();
        if let Some(d) = doc {
            b.docs.insert(DOC.into(), d.into());
        }
        let env: Vec<(String, String)> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Store::load(Box::new(b), move |k| env.iter().find(|(e, _)| e == k).map(|(_, v)| v.clone()))
    }

    #[test]
    fn stored_switches_export_off_words_only() {
        let doc = r#"{"format":"d2rvs-options","version":2,"options":{"viewer.music":false,"viewer.audio_3d":false,"viewer.loading_screen":"corner","viewer.intro_video":false}}"#;
        let mut e = exports(&store(Some(doc), &[]));
        e.sort();
        assert_eq!(e, vec![("D2R_AUDIO_3D", "0".to_string()), ("D2R_LOADSCREEN", "corner".to_string()), ("D2R_LOGO_VIDEO", "0".to_string()), ("D2R_MUSIC", "0".to_string())]);
        // the run's own variable wins and is not exported again
        let s = store(Some(doc), &[("D2R_MUSIC", "1"), ("D2R_LOADSCREEN", "source")]);
        assert_eq!(s.get(ids::MUSIC), json!(true), "music reads only off words as off");
        assert_eq!(s.get(ids::LOADING_SCREEN), json!("corner"));
        assert!(!exports(&s).iter().any(|(k, _)| *k == "D2R_MUSIC" || *k == "D2R_LOADSCREEN"));
        // defaults: nothing exported
        assert!(exports(&store(None, &[])).is_empty());
    }

    #[test]
    fn fly_rows_default_to_the_viewer_values() {
        let s = store(None, &[]);
        for (id, dflt, k) in FLY {
            assert_eq!(s.get_i64(id), (dflt * k).round() as i64, "{id}");
        }
        assert!(exports(&s).is_empty(), "live rows export nothing");
        assert_eq!(fly_store_value(ids::FLY_SPEED, 0.25), Some(1), "wheel speeds below 1 HD/s store as 1");
        assert_eq!(fly_store_value(ids::MOUSE_SENSITIVITY, 0.06), Some(50));
        assert_eq!(fly_store_value(ids::FLY_FOV, 200.), Some(120));
        assert_eq!(fly_store_value(ids::HUD, 1.), None);
    }

    #[test]
    fn env_spellings_follow_each_owner() {
        assert_eq!(store(None, &[("D2R_MONSTERS", "off")]).get(ids::MONSTERS), json!(true), "monster knows only 0");
        assert_eq!(store(None, &[("D2R_MONSTERS", "0")]).get(ids::MONSTERS), json!(false));
        assert_eq!(store(None, &[("D2R_MONSTER_MODE", "COW")]).get(ids::MONSTER_MODE), json!("cows"));
        assert_eq!(store(None, &[("D2R_MONSTER_DENSITY", "4")]).get(ids::MONSTER_DENSITY), json!("4"));
        assert_eq!(env_value(ids::MONSTER_MODE, &json!("all")).as_deref(), Some("all"));
        assert_eq!(env_value(ids::MONSTER_DENSITY, &json!("1")), None, "the owner's default: nothing exported");
        assert_eq!(store(None, &[("D2R_DIFFICULTY", "2")]).get(ids::DIFFICULTY), json!("hell"));
        assert_eq!(store(None, &[("D2R_DIFFICULTY", "Nightmare")]).get(ids::DIFFICULTY), json!("nightmare"));
        assert_eq!(env_value(ids::DIFFICULTY, &json!("viewer")), None, "today's mix: nothing exported");
        assert_eq!(env_value(ids::DIFFICULTY, &json!("normal")).as_deref(), Some("normal"));
        assert_eq!(store(None, &[("D2R_AUDIO_STEAM", "no")]).get(ids::AUDIO_STEAM), json!(false), "steam off words");
        assert_eq!(store(None, &[("D2R_AUDIO_STEAM", "1")]).get(ids::AUDIO_STEAM), json!(true));
        assert_eq!(store(None, &[("D2R_AUDIO_STEAM_OUTPUT", "Speakers")]).get(ids::AUDIO_STEAM_OUTPUT), json!("speakers"));
        assert_eq!(env_value(ids::AUDIO_STEAM_OUTPUT, &json!("speakers")).as_deref(), Some("speakers"));
        assert_eq!(env_value(ids::AUDIO_STEAM_OUTPUT, &json!("headphones")), None, "the owner's default: nothing exported");
        assert_eq!(store(None, &[("D2R_AUDIO", "off")]).get(ids::AUDIO), json!(true), "audio knows only 0");
        assert_eq!(store(None, &[("D2R_AUDIO", "0")]).get(ids::AUDIO), json!(false));
        assert_eq!(store(None, &[("D2R_AUDIO_COMPRESSOR", "no")]).get(ids::AUDIO_COMPRESSOR), json!(false));
        assert_eq!(store(None, &[("D2R_LOADSCREEN", "0")]).get(ids::LOADING_SCREEN), json!("off"));
        assert_eq!(store(None, &[("D2R_LOADSCREEN", "CENTER")]).get(ids::LOADING_SCREEN), json!("fit"));
        for w in LOADING_SCREEN {
            let back = env_value(ids::LOADING_SCREEN, &json!(w)).unwrap_or_else(|| "center".into());
            assert_eq!(store(None, &[("D2R_LOADSCREEN", &back)]).get(ids::LOADING_SCREEN), json!(w), "round trip {w}");
        }
    }
}
