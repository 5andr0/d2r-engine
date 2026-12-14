//! The Recording section of the Video page exposes the host recorder's command-line switches
//! (`map-viewer/record.rs`). The game has no recorder. The layout and the settings
//! policy are viewer extensions.
//!
//! | id | recorder flag | environment | default |
//! |---|---|---|---|
//! | `record.encoder` | `--record-encoder auto\|sw\|nvenc` | `D2R_RECORD_ENCODER` | auto |
//! | `record.codec` | `--record-codec h264\|h265\|av1` | `D2R_RECORD_CODEC` | h265 |
//! | `record.quality` | `--record-crf N` / `--record-quality N` (0-63, lower = better and larger) | `D2R_RECORD_CRF` | 26 |
//! | `record.preset` | `--record-preset NAME` | `D2R_RECORD_PRESET` | medium |
//! | `record.audio` | `--record-audio 0\|1` | none | on |
//! | `record.audio_bitrate` | `--record-audio-bitrate Nk` (kbit/s here) | none | 192 |
//! | `record.ffmpeg_args` | `--record-ffmpeg-args "<raw>"` | `D2R_RECORD_FFMPEG_ARGS` | none |
//!
//! The page uses the recorder's defaults, including quality 26 for HEVC.
//!
//! Precedence for a recording: built-in default < options document (or a change in the window) <
//! environment < command line. Env and command-line values are never written. The recorder resolves
//! its settings when a recording starts (K), so a change applies to the next recording; [`lookup`] is
//! its layer below the command line. The recorder reports back on the [`Status`] board: whether it
//! reads these options at all (`wired`), its ffmpeg, the encoder probe, the next command, whether a
//! recording runs, and which settings the command line fixed.
use crate::{Def, Kind, Source, Store};
use serde_json::{json, Value};
use std::sync::RwLock;

/// Option ids (permanent document keys).
pub mod ids {
    pub const ENCODER: &str = "record.encoder";
    pub const CODEC: &str = "record.codec";
    pub const QUALITY: &str = "record.quality";
    pub const PRESET: &str = "record.preset";
    pub const AUDIO: &str = "record.audio";
    pub const AUDIO_BITRATE: &str = "record.audio_bitrate";
    pub const FFMPEG_ARGS: &str = "record.ffmpeg_args";
}

/// SOURCE: record `encoder_kind` (auto | sw = x264/x265 on the CPU | nvenc).
pub const ENCODERS: &[&str] = &["auto", "sw", "nvenc"];
/// SOURCE: record `CODECS`.
pub const CODECS: &[&str] = &["h264", "h265", "av1"];
/// The x264 preset names (SOURCE: the names record `nvenc_preset` maps; `placebo` left out).
pub const PRESETS: &[&str] = &["ultrafast", "superfast", "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow"];
/// SOURCE: record accepts a quality of 0..63.
pub const QUALITY_MAX: i64 = 63;
/// AUTHORED range and step of the audio bitrate in kbit/s (the recorder takes any number).
pub const AUDIO_KBITS: [i64; 2] = [32, 512];
pub const AUDIO_KBITS_STEP: i64 = 32;
/// AUTHORED limit of the stored extra ffmpeg arguments.
pub const FFMPEG_ARGS_MAX: usize = 2000;

/// One recorder switch: option id, recorder command-line flag, environment variable.
#[derive(Clone, Copy, Debug)]
pub struct Switch {
    pub id: &'static str,
    pub flag: &'static str,
    pub env: Option<&'static str>,
}

/// Every recorder switch the page shows (SOURCE: record `arg` and `resolve`).
pub const SWITCHES: &[Switch] = &[
    Switch { id: ids::ENCODER, flag: "--record-encoder", env: Some("D2R_RECORD_ENCODER") },
    Switch { id: ids::CODEC, flag: "--record-codec", env: Some("D2R_RECORD_CODEC") },
    Switch { id: ids::QUALITY, flag: "--record-crf", env: Some("D2R_RECORD_CRF") },
    Switch { id: ids::PRESET, flag: "--record-preset", env: Some("D2R_RECORD_PRESET") },
    Switch { id: ids::AUDIO, flag: "--record-audio", env: None },
    Switch { id: ids::AUDIO_BITRATE, flag: "--record-audio-bitrate", env: None },
    Switch { id: ids::FFMPEG_ARGS, flag: "--record-ffmpeg-args", env: Some("D2R_RECORD_FFMPEG_ARGS") },
];

pub fn switch(id: &str) -> Option<&'static Switch> {
    SWITCHES.iter().find(|s| s.id == id)
}

/// The store definitions (part of the viewer's one table, `viewer_defs`).
pub fn defs() -> Vec<Def> {
    let env = |id| switch(id).and_then(|s| s.env);
    vec![
        Def { id: ids::ENCODER, kind: Kind::Word(ENCODERS), default: json!("auto"), env: env(ids::ENCODER) },
        Def { id: ids::CODEC, kind: Kind::Word(CODECS), default: json!("h265"), env: env(ids::CODEC) },
        Def { id: ids::QUALITY, kind: Kind::Int { min: 0, max: QUALITY_MAX }, default: json!(26), env: env(ids::QUALITY) },
        Def { id: ids::PRESET, kind: Kind::Word(PRESETS), default: json!("medium"), env: env(ids::PRESET) },
        Def { id: ids::AUDIO, kind: Kind::Bool, default: json!(true), env: None },
        Def { id: ids::AUDIO_BITRATE, kind: Kind::Int { min: AUDIO_KBITS[0], max: AUDIO_KBITS[1] }, default: json!(192), env: None },
        Def { id: ids::FFMPEG_ARGS, kind: Kind::Text { max: FFMPEG_ARGS_MAX }, default: json!(""), env: env(ids::FFMPEG_ARGS) },
    ]
}

/// The other spellings the recorder accepts for a word (lowercase in, the stored word out).
/// SOURCE: record `encoder_kind`, `codec_name`, `nvenc_preset` (p1..p7 -> the first x264 name
/// that maps to it).
pub fn alias(w: &str) -> Option<&'static str> {
    Some(match w {
        "cpu" | "x" => "sw",
        "gpu" => "nvenc",
        "default" => "auto",
        "264" | "x264" | "avc" => "h264",
        "265" | "x265" | "hevc" => "h265",
        "p1" => "ultrafast",
        "p2" => "veryfast",
        "p3" => "faster",
        "p4" => "fast",
        "p5" => "medium",
        "p6" => "slow",
        "p7" => "slower",
        _ => return None,
    })
}

/// The ffmpeg encoder for (codec, encoder); `auto` = nvenc first. Mirror of record
/// `encoder_name` (SOURCE; av1 on the CPU = libsvtav1, AUTHORED there).
pub fn encoder_name(codec: &str, encoder: &str) -> &'static str {
    match (codec, encoder) {
        ("h264", "nvenc") | ("h264", "auto") => "h264_nvenc",
        ("h265", "nvenc") | ("h265", "auto") => "hevc_nvenc",
        ("av1", "nvenc") | ("av1", "auto") => "av1_nvenc",
        ("h265", _) => "libx265",
        ("av1", _) => "libsvtav1",
        _ => "libx264",
    }
}

/// NVENC preset for an x264 preset name. Mirror of record `nvenc_preset` (AUTHORED there).
pub fn nvenc_preset(p: &str) -> &'static str {
    match p {
        "ultrafast" | "superfast" => "p1",
        "veryfast" => "p2",
        "faster" => "p3",
        "fast" => "p4",
        "medium" => "p5",
        "slow" => "p6",
        _ => "p7",
    }
}

/// The ffmpeg encoders the recorder's probe should report (`Status::probe`).
pub const PROBE_ENCODERS: &[&str] = &["h264_nvenc", "hevc_nvenc", "av1_nvenc", "libx264", "libx265"];

/// A store value in the recorder's own syntax (`--record-audio 1`, `--record-audio-bitrate 192k`).
fn recorder_value(id: &str, v: &Value) -> Option<String> {
    match id {
        ids::AUDIO => v.as_bool().map(|b| if b { "1" } else { "0" }.to_string()),
        ids::AUDIO_BITRATE => v.as_i64().map(|k| format!("{k}k")),
        ids::QUALITY => v.as_i64().map(|q| q.to_string()),
        _ => v.as_str().filter(|s| !s.trim().is_empty()).map(str::to_string),
    }
}

/// The recorder's layer below its command line for `flag`: (value in the recorder's syntax, where it
/// came from). Env first: the store's parsed override, or the raw variable when the store refused it
/// (the recorder then checks it and reports, as before); then a stored value. None = the default.
pub fn lookup_in(s: &Store, flag: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<(String, String)> {
    let sw = SWITCHES.iter().find(|w| w.flag == flag || (w.id == ids::QUALITY && flag == "--record-quality"))?;
    match s.source(sw.id) {
        Source::Env => return recorder_value(sw.id, &s.get(sw.id)).map(|v| (v, sw.env.unwrap_or("env").to_string())),
        _ => {
            if let Some(raw) = sw.env.and_then(|e| env(e)).filter(|r| !r.trim().is_empty()) {
                return Some((raw, sw.env.unwrap_or("env").to_string()));
            }
        }
    }
    if s.source(sw.id) == Source::Stored && s.get(sw.id) != s.def(sw.id)?.default {
        return recorder_value(sw.id, &s.get(sw.id)).map(|v| (v, format!("options window ({})", sw.id)));
    }
    None
}

/// [`lookup_in`] over the installed store and this process's environment. Without an installed store
/// only the environment is read.
pub fn lookup(flag: &str) -> Option<(String, String)> {
    let env = |k: &str| std::env::var(k).ok();
    match crate::global().and_then(|g| g.read().ok()) {
        Some(s) => lookup_in(&s, flag, &env),
        None => {
            let sw = SWITCHES.iter().find(|w| w.flag == flag || (w.id == ids::QUALITY && flag == "--record-quality"))?;
            sw.env.and_then(|e| env(e).filter(|r| !r.trim().is_empty()).map(|v| (v, e.to_string())))
        }
    }
}

/// Every setting's effective store value as recorder command-line flags, in [`SWITCHES`] order (the
/// extra ffmpeg arguments only when set). For the recorder's test that the argument block built from
/// the store equals the one built from the same flags.
pub fn as_flags(s: &Store) -> Vec<String> {
    let mut out = Vec::new();
    for sw in SWITCHES {
        if let Some(v) = recorder_value(sw.id, &s.get(sw.id)) {
            out.push(sw.flag.to_string());
            out.push(v);
        }
    }
    out
}

// ---------------------------------------------------------------- status board (written by the recorder)

/// The recorder's encoder probe.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Probe {
    /// not started (no recorder, or the recorder does not probe these encoders)
    #[default]
    Unknown,
    Running,
    /// per ffmpeg encoder name ([`PROBE_ENCODERS`]): Ok = opens on this machine, Err = why not
    Done(Vec<(String, Result<(), String>)>),
}

/// What the recorder tells the page (sound writes it with [`update`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// the recorder resolves its settings through [`lookup`] at each recording start
    pub wired: bool,
    /// the ffmpeg the recorder found (None = not found)
    pub ffmpeg: Option<String>,
    pub probe: Probe,
    /// the next recording: Ok("<encoder>: ffmpeg ... arguments") or Err(why K would refuse)
    pub next: Option<Result<String, String>>,
    /// a recording runs
    pub live: bool,
    /// settings fixed on this run's command line: (option id, value as given)
    pub cli: Vec<(String, String)>,
}

static STATUS: RwLock<Option<Status>> = RwLock::new(None);

/// The recorder updates the board (cheap; call when something changed).
pub fn update(f: impl FnOnce(&mut Status)) {
    let mut g = STATUS.write().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Status::default));
}

/// The board as the recorder last left it.
pub fn status() -> Status {
    STATUS.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Checks an encoder or codec choice against the other setting and the local encoder probe.
/// The page shows the error beside a disabled entry. AV1 requires NVENC because the CPU AV1
/// encoder expects a numeric preset that the page does not offer. This rule applies even
/// before the probe finishes. Other combinations remain available until the probe reports a failure.
pub fn allowed(id: &str, word: &str, codec: &str, encoder: &str, st: &Status) -> Result<(), String> {
    let (codec, encoder) = match id {
        ids::ENCODER => (codec, word),
        ids::CODEC => (word, encoder),
        _ => return Ok(()),
    };
    if codec == "av1" && encoder != "nvenc" {
        return Err("GPU (NVENC) only".into());
    }
    let Probe::Done(list) = &st.probe else { return Ok(()) };
    let opens = |name: &str| match list.iter().find(|(n, _)| n == name) {
        Some((_, r)) => r.clone(),
        None => Ok(()),
    };
    match encoder {
        // auto = nvenc, else the CPU encoder of the same codec; HEVC falls back to x264 (record
        // `fallback_opts`, since software HEVC does not keep 4K60 frames)
        "auto" => opens(encoder_name(codec, "nvenc")).or_else(|a| opens(encoder_name(if codec == "h265" { "h264" } else { codec }, "sw")).map_err(|b| format!("{a}; {b}"))),
        e => opens(encoder_name(codec, e)),
    }
}

/// Why `id` cannot be changed in the window this run, or None.
pub fn locked(s: &Store, st: &Status, id: &str) -> Option<String> {
    if let Some((_, v)) = st.cli.iter().find(|(i, _)| i == id) {
        return Some(format!("set by {} {v} for this run", switch(id).map_or("the command line", |w| w.flag)));
    }
    if s.source(id) == Source::Env {
        return Some(format!("set by {} for this run", switch(id).and_then(|w| w.env).or_else(|| s.def(id).and_then(|d| d.env)).unwrap_or("the environment")));
    }
    if matches!(id, ids::ENCODER | ids::CODEC | ids::QUALITY | ids::PRESET) {
        let raw_cli = st.cli.iter().any(|(i, _)| i == ids::FFMPEG_ARGS);
        let raw = s.get(ids::FFMPEG_ARGS);
        if raw_cli || raw.as_str().is_some_and(|r| !r.trim().is_empty()) {
            return Some("replaced by the extra ffmpeg arguments".into());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemBackend, Store, DOC};

    fn store(doc: Option<&str>, env: &[(&str, &str)]) -> Store {
        let mut b = MemBackend::default();
        if let Some(d) = doc {
            b.docs.insert(DOC.into(), d.into());
        }
        let env: Vec<(String, String)> = env.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        Store::load(Box::new(b), move |k| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()))
    }

    #[test]
    fn defaults_are_the_recorders() {
        let s = store(None, &[]);
        assert_eq!(s.get(ids::ENCODER), json!("auto"));
        assert_eq!(s.get(ids::CODEC), json!("h265"));
        assert_eq!(s.get_i64(ids::QUALITY), 26);
        assert_eq!(s.get(ids::PRESET), json!("medium"));
        assert!(s.get_bool(ids::AUDIO));
        assert_eq!(s.get_i64(ids::AUDIO_BITRATE), 192);
        assert_eq!(s.get(ids::FFMPEG_ARGS), json!(""));
        assert_eq!(as_flags(&s), ["--record-encoder", "auto", "--record-codec", "h265", "--record-crf", "26", "--record-preset", "medium", "--record-audio", "1", "--record-audio-bitrate", "192k"]);
        for sw in SWITCHES {
            assert_eq!(lookup_in(&s, sw.flag, &|_| None), None, "{}: a default is the recorder's own", sw.id);
        }
    }

    #[test]
    fn store_round_trip_keeps_every_recording_option() {
        let mut s = store(None, &[]);
        for (id, v) in [(ids::ENCODER, json!("nvenc")), (ids::CODEC, json!("av1")), (ids::QUALITY, json!(24)), (ids::PRESET, json!("slow")), (ids::AUDIO, json!(false)), (ids::AUDIO_BITRATE, json!(256)), (ids::FFMPEG_ARGS, json!("-c:v libx264 -crf 20"))] {
            assert!(s.set(id, v), "{id}");
        }
        s.save().unwrap();
        let text = s.read_doc(DOC).unwrap().unwrap();
        let back = store(Some(&text), &[]);
        for d in defs() {
            assert_eq!(back.get(d.id), s.get(d.id), "{}", d.id);
            assert_eq!(back.source(d.id), Source::Stored, "{}", d.id);
        }
        // a value set back to its default is not written
        let mut s = back;
        s.set_default(ids::QUALITY);
        s.save().unwrap();
        let doc: Value = serde_json::from_str(&s.read_doc(DOC).unwrap().unwrap()).unwrap();
        assert!(doc["options"].get(ids::QUALITY).is_none());
        assert_eq!(doc["options"][ids::PRESET], json!("slow"));
    }

    #[test]
    fn invalid_values_are_refused() {
        let mut s = store(None, &[]);
        assert!(!s.set(ids::CODEC, json!("vp9")));
        assert!(!s.set(ids::QUALITY, json!(64)));
        assert!(!s.set(ids::PRESET, json!("p5")), "the store holds x264 names");
        assert!(!s.set(ids::AUDIO_BITRATE, json!(16)));
        assert!(!s.set(ids::FFMPEG_ARGS, json!("x".repeat(FFMPEG_ARGS_MAX + 1))));
        let s = store(Some(r#"{"format":"d2rvs-options","version":2,"options":{"record.codec":"vp9","record.quality":99}}"#), &[]);
        assert_eq!(s.get(ids::CODEC), json!("h265"));
        assert_eq!(s.get_i64(ids::QUALITY), 26);
    }

    #[test]
    fn env_override_is_used_and_never_saved() {
        let doc = r#"{"format":"d2rvs-options","version":2,"options":{"record.quality":25,"record.encoder":"sw"}}"#;
        let mut s = store(Some(doc), &[("D2R_RECORD_CRF", "30"), ("D2R_RECORD_ENCODER", "GPU"), ("D2R_RECORD_CODEC", "  ")]);
        assert_eq!(s.get_i64(ids::QUALITY), 30);
        assert_eq!(s.source(ids::QUALITY), Source::Env);
        assert_eq!(s.get(ids::ENCODER), json!("nvenc"), "the recorder's alias gpu");
        assert_eq!(s.source(ids::CODEC), Source::Default, "an empty variable is not set");
        let env = |k: &str| match k {
            "D2R_RECORD_CRF" => Some("30".to_string()),
            "D2R_RECORD_ENCODER" => Some("GPU".to_string()),
            _ => None,
        };
        assert_eq!(lookup_in(&s, "--record-crf", &env), Some(("30".into(), "D2R_RECORD_CRF".into())));
        assert_eq!(lookup_in(&s, "--record-quality", &env), Some(("30".into(), "D2R_RECORD_CRF".into())));
        assert_eq!(lookup_in(&s, "--record-encoder", &env).map(|v| v.0), Some("nvenc".into()));
        // another change is saved; the env values are not, the stored ones stay
        s.set(ids::PRESET, json!("fast"));
        s.save().unwrap();
        let saved: Value = serde_json::from_str(&s.read_doc(DOC).unwrap().unwrap()).unwrap();
        assert_eq!(saved["options"][ids::QUALITY], json!(25));
        assert_eq!(saved["options"][ids::ENCODER], json!("sw"));
        assert_eq!(saved["options"][ids::PRESET], json!("fast"));
        // the page keeps env rows fixed for the run
        assert_eq!(locked(&s, &Status::default(), ids::QUALITY).as_deref(), Some("set by D2R_RECORD_CRF for this run"));
        assert_eq!(locked(&s, &Status::default(), ids::PRESET), None);
    }

    #[test]
    fn a_variable_the_store_refuses_still_reaches_the_recorder() {
        // libsvtav1 takes a numeric preset: not a page value, the recorder checks it itself
        let s = store(None, &[("D2R_RECORD_PRESET", "8")]);
        assert_eq!(s.source(ids::PRESET), Source::Default);
        let env = |k: &str| (k == "D2R_RECORD_PRESET").then(|| "8".to_string());
        assert_eq!(lookup_in(&s, "--record-preset", &env), Some(("8".into(), "D2R_RECORD_PRESET".into())));
    }

    #[test]
    fn stored_values_reach_the_recorder_in_its_syntax() {
        let mut s = store(None, &[]);
        s.set(ids::CODEC, json!("h264"));
        s.set(ids::AUDIO, json!(false));
        s.set(ids::AUDIO_BITRATE, json!(320));
        assert_eq!(lookup_in(&s, "--record-codec", &|_| None).map(|v| v.0), Some("h264".into()));
        assert_eq!(lookup_in(&s, "--record-audio", &|_| None).map(|v| v.0), Some("0".into()));
        assert_eq!(lookup_in(&s, "--record-audio-bitrate", &|_| None).map(|v| v.0), Some("320k".into()));
        assert_eq!(lookup_in(&s, "--record-crf", &|_| None), None);
        // every flag of as_flags that differs from the default is what lookup gives
        let f = as_flags(&s);
        for pair in f.chunks(2) {
            if let Some((v, _)) = lookup_in(&s, &pair[0], &|_| None) {
                assert_eq!(v, pair[1], "{}", pair[0]);
            }
        }
    }

    #[test]
    fn disabled_entries() {
        let mut st = Status::default();
        // AV1 only with NVENC, before and after the probe
        assert!(allowed(ids::CODEC, "av1", "h264", "auto", &st).is_err());
        assert!(allowed(ids::CODEC, "av1", "h264", "sw", &st).is_err());
        assert!(allowed(ids::CODEC, "av1", "h264", "nvenc", &st).is_ok());
        assert!(allowed(ids::ENCODER, "sw", "av1", "nvenc", &st).is_err());
        // probe: no NVENC on this machine
        st.probe = Probe::Done(vec![
            ("h264_nvenc".into(), Err("h264_nvenc: no NVIDIA GPU".into())),
            ("hevc_nvenc".into(), Err("hevc_nvenc: no NVIDIA GPU".into())),
            ("av1_nvenc".into(), Err("av1_nvenc: no NVIDIA GPU".into())),
            ("libx264".into(), Ok(())),
            ("libx265".into(), Err("libx265 is not in this ffmpeg".into())),
        ]);
        assert_eq!(allowed(ids::ENCODER, "nvenc", "h264", "auto", &st), Err("h264_nvenc: no NVIDIA GPU".into()));
        assert!(allowed(ids::ENCODER, "auto", "h264", "auto", &st).is_ok(), "auto falls back to x264");
        assert!(allowed(ids::ENCODER, "sw", "h264", "auto", &st).is_ok());
        assert!(allowed(ids::CODEC, "h265", "h264", "sw", &st).is_err());
        assert!(allowed(ids::CODEC, "h265", "h264", "auto", &st).is_ok(), "hevc26: auto HEVC falls back to x264");
        assert!(allowed(ids::CODEC, "av1", "h264", "nvenc", &st).is_err());
        assert!(allowed(ids::PRESET, "slow", "h264", "sw", &st).is_ok());
    }

    #[test]
    fn command_line_and_raw_arguments_fix_rows() {
        let mut s = store(None, &[]);
        let st = Status { cli: vec![(ids::CODEC.into(), "h265".into())], ..Default::default() };
        assert_eq!(locked(&s, &st, ids::CODEC).as_deref(), Some("set by --record-codec h265 for this run"));
        s.set(ids::FFMPEG_ARGS, json!("-c:v libx264 -crf 20"));
        assert_eq!(locked(&s, &st, ids::QUALITY).as_deref(), Some("replaced by the extra ffmpeg arguments"));
        assert_eq!(locked(&s, &st, ids::AUDIO), None);
    }

    #[test]
    fn mirrors_match_the_recorder_tables() {
        assert_eq!(encoder_name("h264", "sw"), "libx264");
        assert_eq!(encoder_name("h265", "nvenc"), "hevc_nvenc");
        assert_eq!(encoder_name("av1", "sw"), "libsvtav1");
        assert_eq!(PRESETS.iter().map(|p| nvenc_preset(p)).collect::<Vec<_>>(), ["p1", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p7"]);
        for p in ["p1", "p2", "p3", "p4", "p5", "p6", "p7"] {
            assert_eq!(nvenc_preset(alias(p).unwrap()), p, "alias {p}");
        }
    }

    #[test]
    fn status_board_round_trip() {
        update(|s| {
            s.wired = true;
            s.live = true;
        });
        assert!(status().wired && status().live);
        update(|s| *s = Status::default());
        assert_eq!(status(), Status::default());
    }
}
