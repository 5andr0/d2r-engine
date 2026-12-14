//! Lower-bar view driven by a snapshot from the active game.

use std::num::NonZeroU32;

use crate::{draw::Rect, ui::Ui};

mod lower; // the original lower HUD from the installed hudpanelhd.json (see its module notes)
pub use lower::{draw_lower, draw_skill_binds, draw_orbs, draw_orbs_with_poison, draw_resource_bars, panel_bounds, ui_hud_cache_on, HudEvents, Icon, LowerHud, MenuStatus, MiniMenu, Panel, SkillSlot, HUD_PANEL, UNUSABLE_TINT};
pub(crate) use lower::{LowerHudCache, overlay_top_opaque_rows};
mod skill_select; // the installed skill selection panel over the left / right skill buttons
pub use skill_select::{bind_runs, category as skill_category, Choice, PickResult, Side, SkillSelect, SKILL_SELECT};

#[derive(Clone, Copy, Debug, Default)]
pub struct Resource {
    pub current: Option<u32>,
    pub maximum: Option<NonZeroU32>,
}

impl Resource {
    pub fn fraction(self) -> Option<f32> {
        Some((self.current? as f32 / self.maximum?.get() as f32).clamp(0., 1.))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LowerBar<'a> {
    pub life: Resource,
    pub mana: Resource,
    pub primary_skill: Option<&'a str>,
    pub secondary_skill: Option<&'a str>,
}

/// Draw the lower bar: the installed HUD panel ([`draw_lower`]) at its own place (anchored to the output bottom at
/// native size), so `area` no longer positions it; [`panel_bounds`] gives the rectangle it occupies.
/// The skill names cannot select an icon here (that table lives in `d2r_game::skills`), so the skill buttons
/// stay empty on this path; a host with icons calls [`draw_lower`] with [`SkillSlot::icon`].
pub fn draw(ui: &mut Ui<'_>, area: Rect, snapshot: LowerBar<'_>) {
    let _ = (area, snapshot.primary_skill, snapshot.secondary_skill);
    draw_lower(ui, &LowerHud { life: snapshot.life, mana: snapshot.mana, ..Default::default() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_uses_reported_cap_and_preserves_unknowns() {
        let resource = Resource {
            current: Some(30),
            maximum: NonZeroU32::new(120),
        };
        assert_eq!(resource.fraction(), Some(0.25));
        assert_eq!(
            Resource {
                current: Some(200),
                ..resource
            }
            .fraction(),
            Some(1.)
        );
        assert_eq!(
            Resource {
                maximum: None,
                ..resource
            }
            .fraction(),
            None
        );
        assert_eq!(
            Resource {
                current: None,
                ..resource
            }
            .fraction(),
            None
        );
    }
}
