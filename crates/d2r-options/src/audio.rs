//! Audio page Advanced block (UI2 Audio; owner ui; live through sound gains).
//!
//! SOURCE (`soundoptionspanelhd.json`, section `@AudioAccessibility` "Audio Accessibility"): `Row AdvancedAudioPreset`
//! (`@Preset`, CarouselWidget, states "1" / "2" / "3", tooltip `@SoundOptionsMenuPresetTooltip` "Stores and recalls 3
//! sets of user-created audio options.") and eight SettingsSliderWidget rows, in this order: `AdvancedVO` (Voices),
//! `AdvancedSFX` (Sound Effects), `AdvancedUI` (User Interface), `AdvancedItems`, `AdvancedMonsters`,
//! `AdvancedPlayerSkills` (Skills), `AdvancedAmbient`, `AdvancedCombat`. The game's settings keys are
//! "Audio <Name> Preset <n>": each preset keeps its own value of
//! every slider. The sliders show and change the selected preset's values; the selected preset's values are the ones
//! heard (HYPOTHESIS from the tooltip and the key names; when the game applies them is UNRESOLVED).
//!
//! Defaults: 100 in every preset (HOST POLICY: the game's per-preset defaults are not traced, UNRESOLVED; 100 = no
//! change of the channel volume). No env here: audio reads its own start values (`D2R_AUDIO_VOLUME_<NAME>`); the
//! viewer glue sends the selected preset's values with `audio::set_category_volume`.
use crate::{Def, Kind, Store};
use serde_json::json;

/// Option ids (permanent document keys).
pub mod ids {
    /// The selected preset (`Row AdvancedAudioPreset`), one of [`super::PRESETS`].
    pub const ADVANCED_PRESET: &str = "audio.advanced_preset";
    /// The installed Audio page's NPC Speech carousel.
    pub const NPC_SPEECH: &str = "audio.npc_speech";
}

pub const NPC_SPEECH_ENV: &str = "D2R_AUDIO_NPC_SPEECH";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NpcSpeech {
    AudioOnly = 0,
    TextOnly = 1,
    /// Host default, matching the Settings.json observed on the test host.
    #[default]
    AudioAndText = 2,
}

impl NpcSpeech {
    pub const ALL: [Self; 3] = [Self::AudioOnly, Self::TextOnly, Self::AudioAndText];

    pub fn word(self) -> &'static str {
        NPC_SPEECH[self as usize]
    }

    pub fn from_stored(value: i64) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| *mode as i64 == value)
    }

    /// Keep the launch switch's original numbers, words, labels and installed string keys.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if let Ok(n) = value.parse() {
            return Self::from_stored(n);
        }
        let key: String = value.bytes().filter(u8::is_ascii_alphanumeric)
            .map(|byte| char::from(byte.to_ascii_lowercase())).collect();
        match key.strip_prefix("optionsmenunpcspeech").unwrap_or(&key) {
            "audioonly" => Some(Self::AudioOnly),
            "textonly" => Some(Self::TextOnly),
            "audioandtext" => Some(Self::AudioAndText),
            _ => None,
        }
    }

    pub fn audio(self) -> bool {
        self != Self::TextOnly
    }

    pub fn text(self) -> bool {
        self != Self::AudioOnly
    }
}

pub(crate) fn alias(id: &str, value: &str) -> Option<&'static str> {
    (id == ids::NPC_SPEECH).then(|| NpcSpeech::parse(value).map(NpcSpeech::word)).flatten()
}

pub fn npc_speech(store: &Store) -> NpcSpeech {
    store.get(ids::NPC_SPEECH).as_str().and_then(NpcSpeech::parse).unwrap_or_default()
}

/// Apply this choice without saving unrelated edits or replacing the bindings document.
pub fn save_npc_speech(store: &mut Store, mode: NpcSpeech) -> Result<(), String> {
    store.save_option(ids::NPC_SPEECH, json!(mode.word()))
}

/// NPC Speech carousel states in the installed order (`OptionsMenuNPCSpeechAudioOnly` / `TextOnly` / `AudioAndText`
/// = the game's Settings.json "NPC Speech" 0 / 1 / 2), stored as stable words that sound's
/// `NpcSpeech::parse` reads. Default audio_and_text (HOST POLICY: the test host's value 2; the fresh-install
/// default is UNRESOLVED). Disable Reverb (`Row Verb Disable`) has no store entry: the mixer has no reverb yet
/// (sound verb), so the row stays an unlisted "not yet" row.
pub const NPC_SPEECH: &[&str] = &["audio_only", "text_only", "audio_and_text"];

/// SOURCE `Row AdvancedAudioPreset` states.
pub const PRESETS: &[&str] = &["1", "2", "3"];

/// The eight Advanced sliders in the game's panel order: (layout widget name = the game's settings name, store id
/// per preset 1 / 2 / 3).
pub const ADVANCED: [(&str, [&str; 3]); 8] = [
    ("AdvancedVO", ["audio.advanced_vo_1", "audio.advanced_vo_2", "audio.advanced_vo_3"]),
    ("AdvancedSFX", ["audio.advanced_sfx_1", "audio.advanced_sfx_2", "audio.advanced_sfx_3"]),
    ("AdvancedUI", ["audio.advanced_ui_1", "audio.advanced_ui_2", "audio.advanced_ui_3"]),
    ("AdvancedItems", ["audio.advanced_items_1", "audio.advanced_items_2", "audio.advanced_items_3"]),
    ("AdvancedMonsters", ["audio.advanced_monsters_1", "audio.advanced_monsters_2", "audio.advanced_monsters_3"]),
    ("AdvancedPlayerSkills", ["audio.advanced_player_skills_1", "audio.advanced_player_skills_2", "audio.advanced_player_skills_3"]),
    ("AdvancedAmbient", ["audio.advanced_ambient_1", "audio.advanced_ambient_2", "audio.advanced_ambient_3"]),
    ("AdvancedCombat", ["audio.advanced_combat_1", "audio.advanced_combat_2", "audio.advanced_combat_3"]),
];

pub fn defs() -> Vec<Def> {
    let mut v = vec![Def { id: ids::ADVANCED_PRESET, kind: Kind::Word(PRESETS), default: json!("1"), env: None }];
    v.push(Def {
        id: ids::NPC_SPEECH,
        kind: Kind::Word(NPC_SPEECH),
        default: json!(NpcSpeech::default().word()),
        env: Some(NPC_SPEECH_ENV),
    });
    for (_, per) in ADVANCED {
        for id in per {
            v.push(Def { id, kind: Kind::Int { min: 0, max: 100 }, default: json!(100), env: None });
        }
    }
    v
}

/// The selected preset as an index 0..3.
pub fn preset(s: &Store) -> usize {
    let w = s.get(ids::ADVANCED_PRESET);
    PRESETS.iter().position(|p| w.as_str() == Some(*p)).unwrap_or(0)
}

/// The store id the slider `widget` shows now (the selected preset's).
pub fn slider_id(s: &Store, widget: &str) -> Option<&'static str> {
    let p = preset(s);
    ADVANCED.iter().find(|(w, _)| *w == widget).map(|(_, per)| per[p])
}

/// The selected preset's values in [`ADVANCED`] order (0..=100).
pub fn active(s: &Store) -> [u8; 8] {
    let p = preset(s);
    ADVANCED.map(|(_, per)| s.get_i64(per[p]).clamp(0, 100) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::load(Box::new(crate::MemBackend::default()), |_| None)
    }

    #[test]
    fn each_preset_keeps_its_own_sliders() {
        let mut s = store();
        assert_eq!(active(&s), [100; 8], "HOST POLICY default 100");
        assert_eq!(slider_id(&s, "AdvancedVO"), Some("audio.advanced_vo_1"));
        s.set("audio.advanced_vo_1", json!(40));
        s.set(ids::ADVANCED_PRESET, json!("2"));
        assert_eq!(slider_id(&s, "AdvancedCombat"), Some("audio.advanced_combat_2"));
        assert_eq!(active(&s), [100; 8], "preset 2 is untouched");
        s.set("audio.advanced_combat_2", json!(7));
        assert_eq!(active(&s)[7], 7);
        s.set(ids::ADVANCED_PRESET, json!("1"));
        assert_eq!(active(&s), [40, 100, 100, 100, 100, 100, 100, 100]);
        assert_eq!(slider_id(&s, "Sound"), None);
    }

    #[test]
    fn npc_speech_keeps_one_of_the_three_installed_states() {
        let mut s = store();
        assert_eq!(s.get(ids::NPC_SPEECH), json!("audio_and_text"), "HOST POLICY default");
        assert!(s.set(ids::NPC_SPEECH, json!("text_only")));
        assert!(!s.set(ids::NPC_SPEECH, json!("muted")), "not an installed state");
        assert_eq!(s.get(ids::NPC_SPEECH), json!("text_only"));
        assert!(s.set_default(ids::NPC_SPEECH));
        assert_eq!(s.get(ids::NPC_SPEECH), json!("audio_and_text"));
        assert!(!s.set("audio.verb_disable", json!(true)), "Disable Reverb has no store entry (no reverb yet)");
    }
}

#[cfg(test)]
mod npc_speech_tests {
    use super::*;
    use crate::{DOC, MemBackend, Source};

    #[test]
    fn npc_speech_round_trips_every_mode_and_keeps_other_options() {
        let mut backend = MemBackend::default();
        let initial = json!({
            "format": crate::FORMAT, "version": crate::CURRENT,
            "options": { "audio.music": 27, "future.option": [1, 2] }
        });
        backend.docs.insert(DOC.into(), initial.to_string());
        let mut s = Store::load(Box::new(backend), |_| None);
        assert_eq!(npc_speech(&s), NpcSpeech::AudioAndText);
        assert!(!s.set(ids::NPC_SPEECH, json!("muted")));
        for mode in NpcSpeech::ALL {
            s.set(crate::ids::MUSIC, json!(45)); // a separate pending edit
            save_npc_speech(&mut s, mode).unwrap();
            assert_eq!(npc_speech(&s), mode);
            let saved = s.read_doc(DOC).unwrap().unwrap();
            let doc: serde_json::Value = serde_json::from_str(&saved).unwrap();
            assert_eq!(doc["options"]["future.option"], json!([1, 2]));
            assert_eq!(doc["options"]["audio.music"], json!(27));
            let mut restart = MemBackend::default();
            restart.docs.insert(DOC.into(), saved);
            assert_eq!(npc_speech(&Store::load(Box::new(restart), |_| None)), mode);
        }
    }

    #[test]
    fn npc_speech_keeps_the_launch_override_ephemeral() {
        let mut backend = MemBackend::default();
        backend.docs.insert(DOC.into(), json!({
            "format": crate::FORMAT, "version": crate::CURRENT,
            "options": { "audio.npc_speech": "audio_only" }
        }).to_string());
        let mut s = Store::load(Box::new(backend), |name| {
            (name == NPC_SPEECH_ENV).then(|| "OptionsMenuNPCSpeechTextOnly".to_owned())
        });
        assert_eq!(npc_speech(&s), NpcSpeech::TextOnly);
        assert_eq!(s.source(ids::NPC_SPEECH), Source::Env);
        s.save().unwrap();
        assert!(s.read_doc(DOC).unwrap().unwrap().contains("audio_only"));
        assert!(!s.read_doc(DOC).unwrap().unwrap().contains("text_only"));
        s.set(ids::NPC_SPEECH, json!(NpcSpeech::AudioAndText.word()));
        assert_eq!(npc_speech(&s), NpcSpeech::AudioAndText);
        assert_eq!(s.source(ids::NPC_SPEECH), Source::Stored);
    }

    #[test]
    fn npc_speech_ignores_invalid_stored_values_and_environment() {
        let mut backend = MemBackend::default();
        backend.docs.insert(DOC.into(), json!({
            "format": crate::FORMAT, "version": crate::CURRENT,
            "options": { "audio.npc_speech": 99 }
        }).to_string());
        let s = Store::load(Box::new(backend), |name| {
            (name == NPC_SPEECH_ENV).then(|| "invalid".to_owned())
        });
        assert_eq!(npc_speech(&s), NpcSpeech::AudioAndText);
        assert_eq!(s.source(ids::NPC_SPEECH), Source::Default);
        assert_eq!(NpcSpeech::parse("0"), Some(NpcSpeech::AudioOnly));
    }
}
