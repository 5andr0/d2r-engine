//! Character select's Play dialog uses the installed HD layout. The difficulty number is the suffix of each
//! button's CharacterSelect:LoadCharacter message.

use crate::assets::Assets;
use crate::draw::Rect;
use crate::text::VAlign;
use crate::ui::Ui;

use super::text_input::TextKey;
use super::tree::{self, Tree};

pub const FILE: &str = "characterdifficultymodalhd.json";
const CHOOSE: &str = "CharacterSelect:LoadCharacter:";

pub fn eligible(difficulty: u8, max: u8) -> bool {
    difficulty <= 2 && difficulty <= max
}

/// Keyboard shortcuts for Character Select Difficulty Modal (`N` Normal, `M` Nightmare,
/// `H` Hell, `Enter` highest unlocked difficulty; `D2R_DIFFICULTY_KEYS=0` disables).
pub fn difficulty_keys_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_DIFFICULTY_KEYS").map_or(true, |v| v.trim() != "0"))
}

pub fn key_choice(keys: &[TextKey], max: u8) -> Option<u8> {
    if !difficulty_keys_on() {
        return None;
    }
    for k in keys {
        let want = match k {
            TextKey::Char('n' | 'N') => Some(0),
            TextKey::Char('m' | 'M') => Some(1),
            TextKey::Char('h' | 'H') => Some(2),
            TextKey::Enter => Some(max.min(2)),
            _ => None,
        };
        if let Some(d) = want.filter(|&d| eligible(d, max)) {
            return Some(d);
        }
    }
    None
}

pub(super) fn load(assets: &Assets) -> Result<Tree, String> {
    let mut layout = Tree::load(assets, FILE)?;
    let frame_index = layout.index("Frame").ok_or("difficulty modal has no frame")?;
    let frame = &layout.nodes[frame_index];
    let art = frame.str("filename").and_then(|path| assets.sheet(path)).ok_or("difficulty modal frame art is missing")?;
    let parent_anchor = frame.anchor;
    // The title and buttons are centred inside the frame in the field reference. Their own x=0.5
    // anchor is a fraction of that sprite's width, as with the settings cog under Play.
    for node in layout.nodes.iter_mut().filter(|n| n.parent == Some(frame_index)) {
        node.at[0] += (node.anchor[0] - parent_anchor[0]) * art.frame_w as f32;
        node.anchor[0] = parent_anchor[0];
    }
    Ok(layout)
}

/// Draws over character select. Escape and screen-level input blocking belong to the host.
pub fn draw(ui: &mut Ui<'_>, layout: &Tree, max: u8) -> Option<u8> {
    // The playtest reference shows the scene and controls darkened below the modal.
    // The installed layout has no dimmer value, so this is a presentation approximation.
    ui.fill(Rect::new(0., 0., ui.w, ui.h), [0., 0., 0., 0.5]);
    let mut chosen = None;
    for node in &layout.nodes {
        if let Some(difficulty) = node.str("onClickMessage").and_then(|msg| msg.strip_prefix(CHOOSE)).and_then(|value| value.parse::<u8>().ok()) {
            if tree::button(ui, "frontend/play-difficulty", node, [0., 0.], eligible(difficulty, max)) {
                chosen = Some(difficulty);
            }
        } else if node.name == "Prompt" {
            let text = node.str("text").map(|key| ui.assets.text(key)).unwrap_or_default();
            let style = node.style("style");
            ui.text(&text, &style.align(style.h, VAlign::Top), tree::rect(ui, node, [0., 0.]));
        } else {
            tree::draw_static(ui, node, [0., 0.]);
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn difficulty_modal_keyboard_shortcuts_respect_unlocked_max() {
        assert!(difficulty_keys_on());
        // Normal-only character (max = 0): N and Enter choose Normal (0); M and H are blocked.
        assert_eq!(key_choice(&[TextKey::Char('n')], 0), Some(0));
        assert_eq!(key_choice(&[TextKey::Char('N')], 0), Some(0));
        assert_eq!(key_choice(&[TextKey::Char('m')], 0), None);
        assert_eq!(key_choice(&[TextKey::Char('h')], 0), None);
        assert_eq!(key_choice(&[TextKey::Enter], 0), Some(0));

        // Nightmare character (max = 1): N=0, M=1, Enter=1; H blocked.
        assert_eq!(key_choice(&[TextKey::Char('n')], 1), Some(0));
        assert_eq!(key_choice(&[TextKey::Char('M')], 1), Some(1));
        assert_eq!(key_choice(&[TextKey::Char('h')], 1), None);
        assert_eq!(key_choice(&[TextKey::Enter], 1), Some(1));

        // Hell character (max = 2): N=0, M=1, H=2, Enter=2.
        assert_eq!(key_choice(&[TextKey::Char('n')], 2), Some(0));
        assert_eq!(key_choice(&[TextKey::Char('m')], 2), Some(1));
        assert_eq!(key_choice(&[TextKey::Char('H')], 2), Some(2));
        assert_eq!(key_choice(&[TextKey::Enter], 2), Some(2));
        assert_eq!(key_choice(&[TextKey::Escape], 2), None);
    }
}
