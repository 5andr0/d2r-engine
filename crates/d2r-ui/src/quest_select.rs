//! panels: the Quest Log's per-quest socket gem and the selected quest's gold outline.
//!
//! SOURCE (installed, frozen host 3.3.93847; no layout names these sprites, so the quest button class picks them):
//! - `questicons/questgem.sprite`: 28 frames of 60 x 56. Frames 0..24 fade from a gold rim with a gold gem to a grey
//!   rim with a grey gem, the same 25-step fade as the quest icons' frames 0..24. 25 is a gold rim with a blue gem,
//!   26 an empty socket, 27 a grey rim with a blue gem.
//! - `questicons/goldframe.sprite`: 2 frames of 228 x 281. Frame 0 is empty; frame 1 is a gold outline of the
//!   background's quest pedestal, including its pyramid.
//! - `QuestLog_BG` has an empty socket at each pedestal's pyramid apex and no gem.
//!
//! Measured on ref 30 (approved; no layout places these sprites. Retail capture 30, scale 1.00, template SSD per
//! opaque pixel; evidence in
//! `wiki/Technical/Connected client panels.md`):
//! - The selected quest (Tools of the Trade, icon frame 0 at 561, 660, SSD 76) shows `questgem` frame 25 at the icon's
//!   top-left + (54, -58) (SSD 105) and `goldframe` frame 1 at the icon's top-left + (-30, -78) (SSD 105).
//! - The unselected gold quests (icon frame 6) show gem frame 0 (SSD 107 / 110, against 559 / 562 for frame 6). The
//!   grey quests show the grey end of the fade: frames 17..24 are identical, SSD 112 to 114.
//!
//! HYPOTHESIS (from the frame structure and capture 30, not traced in the client):
//! - An unselected quest's gem is frame 0 while its icon is in the gold half of the fade (icon frame 0..12 or 25), and
//!   frame 24 in the grey half (13..24).
//! - A selected quest's gem is 25 on a gold icon and 27 on a grey one; the gold outline is drawn for either.
//! - Icon frame 26, the small dark picture, takes the empty socket (26) and is still outlined when selected.
//!
//! UNRESOLVED: what each icon frame means for quest progress (the quest_log_panel owner's `icon_frames`), and
//! whether the fade frames animate.

use crate::draw::Rect;
use crate::ui::Ui;

/// `QuestIcons\questgem` (layout sprite name).
pub const GEM: &str = "QuestIcons\\questgem";
/// `QuestIcons\goldframe`.
pub const GOLD_FRAME: &str = "QuestIcons\\goldframe";
/// The gem's top-left from the icon's top-left, in sprite pixels, measured on ref 30 (approved).
pub const GEM_OFFSET: [f32; 2] = [54., -58.];
/// The gold outline's top-left from the icon's top-left, in sprite pixels, measured on ref 30 (approved).
pub const GOLD_FRAME_OFFSET: [f32; 2] = [-30., -78.];

/// The socket gem frame for an icon frame (module HYPOTHESIS).
pub fn gem_frame(icon_frame: u32, selected: bool) -> u32 {
    let grey = (13..=24).contains(&icon_frame);
    match (icon_frame, selected) {
        (26, _) => 26,
        (_, true) if grey => 27,
        (_, true) => 25,
        (_, false) if grey => 24,
        _ => 0,
    }
}

/// Draw the gem over the pedestal's socket and, for the selected quest, the gold outline. `icon` is the icon's
/// drawn rect.
pub fn draw(ui: &mut Ui<'_>, icon: Rect, icon_frame: u32, selected: bool) {
    if selected && let Some(s) = ui.sheet(GOLD_FRAME) {
        let r = Rect::new(icon.x + ui.px(GOLD_FRAME_OFFSET[0]), icon.y + ui.px(GOLD_FRAME_OFFSET[1]), ui.px(s.frame_w as f32), ui.px(s.h as f32));
        ui.image_in(&s, 1.min(s.frames.saturating_sub(1)), r, [1.; 4]);
    }
    if let Some(s) = ui.sheet(GEM) {
        let r = Rect::new(icon.x + ui.px(GEM_OFFSET[0]), icon.y + ui.px(GEM_OFFSET[1]), ui.px(s.frame_w as f32), ui.px(s.h as f32));
        ui.image_in(&s, gem_frame(icon_frame, selected).min(s.frames.saturating_sub(1)), r, [1.; 4]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gem_frames_follow_the_icon_half_and_the_selection() {
        assert_eq!([gem_frame(0, false), gem_frame(6, false), gem_frame(25, false)], [0, 0, 0]);
        assert_eq!([gem_frame(16, false), gem_frame(24, false)], [24, 24]);
        assert_eq!([gem_frame(0, true), gem_frame(25, true), gem_frame(20, true)], [25, 25, 27]);
        assert_eq!([gem_frame(26, false), gem_frame(26, true)], [26, 26]);
    }

    /// The installed sprites have the frame counts the module relies on.
    #[test]
    fn installed_gem_and_gold_frame_sprites() {
        use crate::assets::{Assets, GameReader};
        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let gem = assets.sheet(GEM).expect("questgem sprite");
        let frame = assets.sheet(GOLD_FRAME).expect("goldframe sprite");
        assert_eq!((gem.frames, gem.frame_w, gem.h), (28, 60, 56));
        assert_eq!((frame.frames, frame.frame_w, frame.h), (2, 228, 281));
    }
}
