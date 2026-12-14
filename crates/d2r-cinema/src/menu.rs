//! The Cinematics menu: `cinematicsmodalhd.json`.
//!
//! SOURCE (installed 3.3.93847): root `CinematicsModal` anchor {0.45, 0.1}, rect {x -384}, `isDismissable`,
//! `drawTint`; `Background` `GridImageWidget` `FrontEnd\HD\Final\Cinematics\CinematicsBG`; `Title`
//! `@strselectcinematics` (`$StyleTitleBlock`); `Close` `PANEL\closebtn_4x` (hovered frame 3, `Cinematics:Close`,
//! sound `cursor_close_window_hd`, `acceptsEscKeyEverywhere`: Esc closes the menu); `Option0`..`Option6`
//! `FrontEnd\HD\Final\Cinematics\CinematicsBtn` (hovered frame 3, `$StyleCinematicsButtonText`,
//! `$LightButtonTextColor`); `LegacyCheckbox` (`Lobby\CreateGame\CreateGame_AdvancedCheckbox`, its frames, sound
//! `cursor_menu_select_hd`, `Cinematics:LegacyToggle`) and `LegacyCinematicsText` `@ViewLegacyCinematics`.
//!
//! MEASURED (user references 01 and 06): with the menu open everything behind it is drawn at 0.50 of its brightness
//! (mean ratio 0.488-0.503 over six regions of the character select screen) = `drawTint` black at alpha 0.5.
//!
//! SOURCE: the labels `@act1X`..`@act5X` are in `data/local/lng/strings/levels.json` (ids 21797-21800, 21802), not in
//! the tables ui loads (`ui.json` holds `strepilogueX` and `strlastcinematic`): [`levels_labels`] reads them.
//!
//! UNRESOLVED: which cinematics are available (the reference account shows all seven enabled; the classic game's
//! unlock by progress was not traced in D2R): all are enabled unless the host passes `available`; whether a click
//! outside the frame closes the menu (`isDismissable`; here it does not, the click is swallowed); whether the legacy
//! choice persists (session only here); the Option buttons' click sound (the layout names none; none here).

use crate::catalog::CINEMATICS;
use d2r_ui::frontend::tree::{self, Tree};
use d2r_ui::text::{HAlign, VAlign};
use d2r_ui::ui::Ui;

pub const FILE: &str = "cinematicsmodalhd.json";
/// MEASURED: the `drawTint` dimming (black, alpha 0.5).
pub const TINT: [f32; 4] = [0., 0., 0., 0.5];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    Close,
    /// play cinematic i (legacy files when the check box is on)
    Play(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub legacy: bool,
    pub available: [bool; 7],
    /// button labels the UI string tables lack (from `levels.json`)
    pub labels: [Option<String>; 7],
}

impl Default for Menu {
    fn default() -> Self {
        Self { legacy: false, available: [true; 7], labels: Default::default() }
    }
}

/// The table holding the act labels.
pub const LEVELS_STRINGS: &str = "data/local/lng/strings/levels.json";

/// The labels of [`CINEMATICS`] found in a string table (`[{"Key": .., "enUS": ..}]`, UTF-8 with or without BOM);
/// `language` is the column (`enUS`).
pub fn levels_labels(bytes: &[u8], language: &str) -> [Option<String>; 7] {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let rows: Vec<serde_json::Value> = serde_json::from_slice(b).unwrap_or_default();
    CINEMATICS.map(|c| {
        let key = c.label.trim_start_matches('@');
        rows.iter().find(|r| r.get("Key").and_then(|k| k.as_str()) == Some(key)).and_then(|r| r.get(language)).and_then(|v| v.as_str()).map(str::to_string)
    })
}

impl Menu {
    pub fn draw(&mut self, ui: &mut Ui<'_>, tree: &Tree, escape: bool) -> Option<MenuEvent> {
        ui.fill(d2r_ui::draw::Rect::new(0., 0., ui.w, ui.h), TINT);
        let mut out = None;
        for n in &tree.nodes {
            match (n.kind.as_str(), n.name.as_str()) {
                ("GridImageWidget", _) => {
                    if let Some(f) = n.str("filename") {
                        let at = tree::origin(ui, n, [0., 0.]);
                        ui.image(f, 0, at, [1.; 4]);
                    }
                }
                ("ButtonWidget", "Close") => {
                    let at = tree::origin(ui, n, [0., 0.]);
                    let sheet = n.str("filename").unwrap_or("");
                    let style = d2r_ui::style::button_text(&n.fields);
                    if ui.button("cinema/menu/close", sheet, n.frames(), at, "", &style, true, false, n.str("sound")).clicked {
                        out = Some(MenuEvent::Close);
                    }
                }
                ("ButtonWidget", name) if name.starts_with("Option") => {
                    let Ok(i) = name["Option".len()..].parse::<usize>() else { continue };
                    if i >= CINEMATICS.len() {
                        continue;
                    }
                    // tree::button with the label resolved from the UI tables, else from levels.json
                    let Some(sheet) = n.str("filename") else { continue };
                    let key = n.str("textString").unwrap_or("");
                    let known = key.strip_prefix('@').is_some_and(|k| ui.assets.strings.contains_key(k));
                    let label = match (&self.labels[i], known) {
                        (Some(l), false) => l.clone(),
                        _ => ui.assets.text(key),
                    };
                    let style = d2r_ui::style::button_text(&n.fields).align(HAlign::Center, VAlign::Center);
                    let at = tree::origin(ui, n, [0., 0.]);
                    let wid = format!("cinema/menu/{}", n.name);
                    if ui.button(&wid, sheet, n.frames(), at, &label, &style, self.available[i], false, None).clicked {
                        out = Some(MenuEvent::Play(i));
                    }
                }
                ("ToggleButtonWidget", "LegacyCheckbox") => {
                    if tree::toggle(ui, "cinema/menu", n, [0., 0.], self.legacy, true) {
                        self.legacy = !self.legacy;
                        if let Some(s) = n.str("sound") {
                            ui.sounds.push(s.to_string());
                        }
                    }
                }
                _ => tree::draw_static(ui, n, [0., 0.]),
            }
        }
        if escape {
            out = Some(MenuEvent::Close);
        }
        // the modal takes every click while it is open
        if ui.input.pressed {
            ui.consumed = true;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn act_labels_from_the_levels_table() {
        let t = "\u{feff}[{\"id\": 21797, \"Key\": \"act1X\", \"enUS\": \"FIRST LABEL\"}, {\"id\": 21802, \"Key\": \"act5X\", \"enUS\": \"FIFTH ACT LABEL\"}]";
        let l = levels_labels(t.as_bytes(), "enUS");
        assert_eq!(l[0].as_deref(), Some("FIRST LABEL"));
        assert_eq!(l[5].as_deref(), Some("FIFTH ACT LABEL"));
        assert_eq!(l[4], None, "strepilogueX is in ui.json");
    }
}
