//! gains: the options panel's Advanced audio sliders and the channels each one scales, shared by the viewer
//! (`map-viewer/audio.rs`, which re-exports [`Category`]) and the connected client (`d2r-client` ui audio
//! seam). Moved here unchanged from the viewer (clientui, 2026-11-28).
//!
//! The sliders are `soundoptionspanelhd.json` `Advanced<Name>` (settings keys "Audio <Name> Preset <n>", 0..100).
//! STATIC: each slider writes clamp(value / 100, 0, 1) as the
//! runtime volume multiplier of its channels ([`crate::mix::Mixer::set_channel_multiplier`]), and a channel's
//! group volume is its json `volume` x that multiplier, so it scales every sound of the channel and of its child
//! channels, before the channel DSP. Master Volume and Music Volume do the same on `master` / `music` (music's
//! Sound / Music seam keeps those two).

/// One Advanced audio slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Vo,
    Sfx,
    Ambient,
    Combat,
    Ui,
    Items,
    Monsters,
    PlayerSkills,
}

impl Category {
    pub const ALL: [Category; 8] = [Category::Vo, Category::Sfx, Category::Ambient, Category::Combat, Category::Ui, Category::Items, Category::Monsters, Category::PlayerSkills];
    /// The slider's name in the game's strings (`Advanced<Name>`, settings key "Audio <Name> Preset <n>").
    pub fn name(self) -> &'static str {
        match self {
            Category::Vo => "VO",
            Category::Sfx => "SFX",
            Category::Ambient => "Ambient",
            Category::Combat => "Combat",
            Category::Ui => "UI",
            Category::Items => "Items",
            Category::Monsters => "Monsters",
            Category::PlayerSkills => "PlayerSkills",
        }
    }
    /// The channels the slider scales (SOURCE: the slider's channel list in the game's static initialisers).
    pub fn channels(self) -> &'static [&'static str] {
        match self {
            Category::Vo => &["vo"],
            Category::Sfx => &["sfx"],
            Category::Ambient => &["sfx/ambient"],
            Category::Combat => &["sfx/combat"],
            Category::Ui => &["sfx/cursor-ui_hd", "sfx/cursor-ui_sd"],
            Category::Items => &["sfx/items_hd", "sfx/items_sd"],
            Category::Monsters => &["sfx/monster_hd", "sfx/monster_sd", "sfx/act-boss_hd", "sfx/act-boss_sd", "sfx/eax/monster_neutral_hd", "sfx/eax/monster_neutral_sd"],
            Category::PlayerSkills => &["sfx/player-skills_hd", "sfx/player-skills_sd", "sfx/eax/player-skills_shouts"],
        }
    }
    /// The position in [`Self::ALL`].
    pub fn index(self) -> usize {
        Category::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }
    /// The slider of a layout widget name (`Advanced<Name>`, the options store's `audio::ADVANCED` order).
    pub fn of_widget(widget: &str) -> Option<Category> {
        Category::ALL.into_iter().find(|c| widget.strip_prefix("Advanced") == Some(c.name()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_slider_has_its_index_and_widget_name() {
        for (i, c) in Category::ALL.into_iter().enumerate() {
            assert_eq!(c.index(), i);
            assert_eq!(Category::of_widget(&format!("Advanced{}", c.name())), Some(c));
            assert!(!c.channels().is_empty());
        }
        assert_eq!(Category::of_widget("AdvancedAudioPreset"), None);
    }
}
