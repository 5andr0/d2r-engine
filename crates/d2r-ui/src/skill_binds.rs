//! OP5 Display Active Skill Bindings: the HUD row of bound skills (`hudpanelhd.json` `SkillBindTemplate`).
//!
//! SOURCE (installed `hudpanelhd.json`, the HUD panel the skill buttons belong to):
//! - `HUDPanel` fields: `anchor` (0.5, 1), `rect` origin (-1454, -412) and `skillsOnRow` 13.
//! - Child `SkillBindTemplate` (`SkillSelectButtonWidget`, `side` "bind"): `rect` (690, 80) with `scale` 0.9. Its
//!   children are `HotkeyText` (the same `$SkillHotkeyText*` fields as `LeftSkillButton` / `RightSkillButton`) and
//!   `QuantityText`.
//!
//! PUBLIC DOCUMENTATION (Blizzard patch 2.3 notes, news.blizzard.com article 23746020; GameSpot and BlizzPro on
//! patch 2.3): the setting shows the currently bound skills as an always-visible bar above the HUD, up to 16 skills,
//! each used by its hotkey. Clicking the bar does nothing.
//!
//! What follows from that here:
//! - The viewer binds eight skill keys, so one row of at most 8 is drawn (`skillsOnRow` 13 is never exceeded).
//! - Display only: no hit test.
//! - The row is hidden while the setting is off.
//!
//! HYPOTHESIS (unchecked in game):
//! - The template rect is the first button. Buttons follow at the template's scaled width without a gap, left to
//!   right in hotkey order (skill 1 first).
//! - Further rows would stack upwards.
//!
//! UNRESOLVED (player-only checks):
//! - the game's order of the bound skills;
//! - the alignment of a partial row;
//! - the gap between buttons;
//! - whether the row hides while the skill selection panel or other panels are open.

use serde_json::Value;

/// The `SkillBindTemplate` row geometry, layout units of the HUD panel's layout space.
#[derive(Clone, Debug, PartialEq)]
pub struct BindRow {
    /// `HUDPanel` anchor (fraction of the output).
    pub anchor: [f32; 2],
    /// `HUDPanel` rect origin + `SkillBindTemplate` rect origin.
    pub origin: [f32; 2],
    /// `SkillBindTemplate` rect scale.
    pub scale: f32,
    /// `HUDPanel` `skillsOnRow`.
    pub per_row: usize,
}

fn num(v: &Value) -> Option<f32> {
    v.as_f64().map(|n| n as f32)
}

impl BindRow {
    /// From the parsed `hudpanelhd.json`.
    pub fn from_layout(hud: &Value) -> Result<Self, String> {
        let f = &hud["fields"];
        let template = hud["children"].as_array().and_then(|c| c.iter().find(|w| w["name"] == "SkillBindTemplate"))
            .ok_or("hudpanelhd.json: no SkillBindTemplate")?;
        let t = &template["fields"]["rect"];
        let per_row = f["skillsOnRow"].as_u64().filter(|&n| n > 0).ok_or("hudpanelhd.json: no skillsOnRow")? as usize;
        Ok(BindRow {
            anchor: [num(&f["anchor"]["x"]).unwrap_or(0.), num(&f["anchor"]["y"]).unwrap_or(0.)],
            origin: [
                num(&f["rect"]["x"]).unwrap_or(0.) + num(&t["x"]).unwrap_or(0.),
                num(&f["rect"]["y"]).unwrap_or(0.) + num(&t["y"]).unwrap_or(0.),
            ],
            scale: num(&t["scale"]).unwrap_or(1.),
            per_row,
        })
    }

    /// `[x, y, size]` in output pixels of `n` buttons for an output of `w x h`.
    /// `frame` is the skill icon frame in layout units (130).
    /// `layout_height` is the layout space height the skill buttons use (`skills::ButtonPlacement`).
    pub fn rects(&self, n: usize, w: u32, h: u32, frame: f32, layout_height: f32) -> Vec<[f32; 3]> {
        let s = h as f32 / layout_height.max(1.);
        let step = frame * self.scale;
        (0..n).map(|i| {
            let (col, row) = ((i % self.per_row) as f32, (i / self.per_row) as f32);
            [
                self.anchor[0] * w as f32 + (self.origin[0] + col * step) * s,
                self.anchor[1] * h as f32 + (self.origin[1] - row * step) * s,
                step * s,
            ]
        }).collect()
    }
}

/// The skill slots shown on the row, in hotkey order. A slot is listed when it carries a skill now
/// (`has_skill`: the skill bar's slot binding, either hand) and has a key label. `key` is normally
/// `d2r_options::gameplay::skill_key`, which is None while the setting is off.
pub fn bound_slots(has_skill: impl Fn(u8) -> bool, key: impl Fn(u8) -> Option<String>) -> Vec<u8> {
    (1..=crate::bindings::SKILL_BINDING_SLOTS as u8).filter(|&n| key(n).is_some_and(|k| !k.trim().is_empty()) && has_skill(n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bind_hud() -> Value {
        use serde_json::json;
        let button = |name: &str, rect: Value| json!({"name": name, "fields": {"rect": rect}});
        // Split the expected origin between parent and child. The first button is a decoy.
        let tree = json!({
            "children": [
                button("RightSkillButton", json!({"x": 1, "y": 2})),
                button("SkillBindTemplate", json!({"scale": 0.9, "x": 36, "y": 68}))
            ],
            "fields": {"skillsOnRow": 13, "rect": {"x": -800, "y": -400}, "anchor": {"x": 0.5, "y": 1}}
        });
        crate::jsonc::parse(&tree.to_string()).unwrap()
    }

    #[test]
    fn bind_row_follows_the_template_and_the_hud_anchor() {
        let row = BindRow::from_layout(&bind_hud()).unwrap();
        assert_eq!(row, BindRow { anchor: [0.5, 1.], origin: [-764., -332.], scale: 0.9, per_row: 13 });
        // 2160 layout units high (the side catcher height) on a 3840x2160 output: one pixel per unit
        let r = row.rects(3, 3840, 2160, 130., 2160.);
        assert_eq!(r[0], [1920. - 764., 2160. - 332., 117.]);
        assert_eq!(r[1][0] - r[0][0], 117., "the scaled template width, no gap (HYPOTHESIS)");
        assert_eq!((r[2][1], r[2][2]), (r[0][1], 117.));
        // half the height: half the size, the same anchor
        let half = row.rects(1, 1920, 1080, 130., 2160.);
        assert_eq!(half[0], [960. - 382., 1080. - 166., 58.5]);
        // a 14th button starts a second row above the first (HYPOTHESIS; the viewer binds 8)
        let many = row.rects(14, 3840, 2160, 130., 2160.);
        assert_eq!((many[13][0], many[13][1]), (r[0][0], r[0][1] - 117.));
        assert!(BindRow::from_layout(&serde_json::json!({ "fields": {}, "children": [] })).is_err());
    }

    /// The installed layout carries the same row fields, and the row's `HotkeyText` uses the skill buttons' fields.
    #[test]
    fn installed_hud_panel_defines_the_bind_row() {
        let reader = crate::assets::GameReader::new().expect("the installed game files");
        let assets = crate::assets::Assets::load(Box::new(reader)).unwrap();
        let hud = assets.layout("hudpanelhd.json");
        let row = BindRow::from_layout(&hud).unwrap();
        assert_eq!(row, BindRow::from_layout(&bind_hud()).unwrap());
        let text = |button: &str| crate::jsonc::find(&hud, button).and_then(|b| crate::jsonc::find(b, "HotkeyText")).map(|t| t["fields"].clone());
        assert_eq!(text("SkillBindTemplate"), text("RightSkillButton"));
        assert!(text("SkillBindTemplate").is_some());
    }

    #[test]
    fn bound_slots_list_keyed_working_slots_in_hotkey_order() {
        let keys = |n: u8| match n {
            1 => Some("1".to_string()),
            3 => Some("Q".to_string()),
            4 => Some(" ".to_string()),
            7 => Some("MOUSE 4".to_string()),
            _ => None,
        };
        assert_eq!(bound_slots(|_| true, keys), vec![1, 3, 7]);
        assert_eq!(bound_slots(|n| n <= 5, keys), vec![1, 3], "slot 7 carries no skill");
        assert!(bound_slots(|_| true, |_| None).is_empty(), "setting off: no row");
        assert_eq!(bound_slots(|_| true, |slot| [2, 9, 16].contains(&slot).then(|| "K".to_string())), [2, 9, 16]);
    }
}
