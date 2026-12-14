//! The seven cinematics of the Cinematics menu and the Credits background movie.
//!
//! SOURCE (installed 3.3.93847):
//! - `cinematicsmodalhd.json`: `Option0`..`Option6` with `@act1X`, `@act2X`, `@act3X`, `@act4X`, `@strepilogueX`,
//!   `@act5X`, `@strlastcinematic`, `onClickMessage` `Cinematics:Play:0`..`6`, and `LegacyCheckbox`
//!   (`Cinematics:LegacyToggle`, `@ViewLegacyCinematics`);
//! - the movie base names: `d2intro`, `act2/act02start`, `act3/act03start`,
//!   `act4/act04start`, `act4/act04end`, `d2x_intro`, `act5/d2x_out`, and the path pattern `%s/video/%s%s` with the
//!   roots `data/hd/global` + `.webm` and `data/hd/local` + `.flac`;
//! - installed files: the remastered movies under `data/hd/global/video/` with their sound under
//!   `data/hd/local/video/`, the legacy movies under `data/global/video/` with their sound under `data/local/video/`.
//!
//! HYPOTHESIS (public game knowledge, the order of the classic game's act cinematics; the button labels read "The
//! Sister's Lament", "Desert Journey", "Mephisto's Jungle", "Enter Hell", "Terror's End", "Search for Baal",
//! "Destruction's End"): button i plays movie i of [`CINEMATICS`].
//! HYPOTHESIS: the legacy check box switches all seven to the legacy files (`data/global/video`, `data/local/video`).

/// One menu entry: its label key and movie base name (`%s/video/<base>.webm`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cinematic {
    pub label: &'static str,
    pub base: &'static str,
}

pub const CINEMATICS: [Cinematic; 7] = [
    Cinematic { label: "@act1X", base: "d2intro" },
    Cinematic { label: "@act2X", base: "act2/act02start" },
    Cinematic { label: "@act3X", base: "act3/act03start" },
    Cinematic { label: "@act4X", base: "act4/act04start" },
    Cinematic { label: "@strepilogueX", base: "act4/act04end" },
    Cinematic { label: "@act5X", base: "d2x_intro" },
    Cinematic { label: "@strlastcinematic", base: "act5/d2x_out" },
];

/// The Credits background (SOURCE: `creditsmodalhd.json` `CreditsBackground`
/// `MoviePlayerWidget`). There is no `creditsloop.flac`.
pub const CREDITS_MOVIE: &str = "data/hd/global/video/creditsloop.webm";

impl Cinematic {
    /// (movie, sound) paths of the remastered or the legacy version.
    pub fn files(&self, legacy: bool) -> (String, String) {
        let (g, l) = if legacy { ("data/global", "data/local") } else { ("data/hd/global", "data/hd/local") };
        (format!("{g}/video/{}.webm", self.base), format!("{l}/video/{}.flac", self.base))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_follow_the_game_pattern() {
        assert_eq!(CINEMATICS[0].files(false), ("data/hd/global/video/d2intro.webm".into(), "data/hd/local/video/d2intro.flac".into()));
        assert_eq!(CINEMATICS[6].files(true), ("data/global/video/act5/d2x_out.webm".into(), "data/local/video/act5/d2x_out.flac".into()));
    }
}
