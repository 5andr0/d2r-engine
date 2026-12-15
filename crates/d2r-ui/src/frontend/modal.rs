//! The realm screens' confirmation modal: `confirmationmodalhd.json` (Frame `Panel\Modals\Modal_No_Title_BG`, Prompt,
//! Confirm and Dismiss `Panel\Modals\ModalButton`) and `deletecharactermodalhd.json` based on it.
//!
//! SOURCE: `strdeletecharmessage` reads "Press and hold to permanently delete all versions of this character.", so
//! the delete modal's Confirm is a press-and-hold button.
//! SOURCE (retail D2R capture): idle buttons read YES (`@strdeletecharok`) / NO (`@strdeletecharnot`); holding YES
//! counts down 5 -> 4 -> 3 -> 2 -> 1 in place of the YES label over 5.0 seconds, resets to YES if released early,
//! and deletes only after the full 5.0 seconds.
//! HYPOTHESIS: messages (realm errors) and the Convert to Expansion question use the same modal; the original's
//! convert modal layout was not read. With one button, Dismiss is hidden.

use super::tree::{self, Tree};
use crate::draw::Rect;
use crate::ui::Ui;

pub const CONFIRM_FILE: &str = "confirmationmodalhd.json";
pub const DELETE_FILE: &str = "deletecharactermodalhd.json";
pub const HOLD_S: f32 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Modal {
    pub prompt: String,
    /// label keys or text (`@` keys resolve)
    pub confirm: String,
    pub dismiss: Option<String>,
    /// seconds Confirm must be held; None: a click
    pub hold_s: Option<f32>,
    held: f32,
}

impl Modal {
    pub fn new(prompt: impl Into<String>, confirm: &str, dismiss: Option<&str>) -> Self {
        Self { prompt: prompt.into(), confirm: confirm.into(), dismiss: dismiss.map(str::to_string), hold_s: None, held: 0. }
    }

    /// The delete modal with its installed labels.
    pub fn delete(tree: &Tree) -> Self {
        let text = |name: &str, key: &str, d: &str| tree.get(name).and_then(|n| n.str(key)).unwrap_or(d).to_string();
        Self {
            prompt: text("Prompt", "text", "@strdeletecharmessage"),
            confirm: text("Confirm", "textString", "@strdeletecharok"),
            dismiss: Some(text("Dismiss", "textString", "@strdeletecharnot")),
            hold_s: Some(HOLD_S),
            held: 0.,
        }
    }

    /// A message with one OK button.
    pub fn message(text: impl Into<String>) -> Self {
        Self::new(text, "@strOk", None)
    }

    /// Draws the modal; Some(true) on Confirm (or Enter), Some(false) on Dismiss (or Escape).
    pub fn draw(&mut self, ui: &mut Ui<'_>, tree: &Tree, enter: bool, escape: bool) -> Option<bool> {
        // the modal takes the whole screen's clicks (HYPOTHESIS: the original dims nothing; ClickCatcher covers the
        // frame only, the panels below are blocked by the host while the modal is open)
        let mut out = None;
        for n in &tree.nodes {
            match n.name.as_str() {
                "Prompt" => {
                    let text = ui.assets.text(&self.prompt);
                    let mut style = n.style("style");
                    style.h = crate::text::HAlign::Center;
                    let r = tree::rect(ui, n, [0., 0.]);
                    super::wrapped_text(ui, &text, &style, r); // Long prompts wrap in the frame
                }
                "Confirm" => {
                    let sheet = n.str("filename").unwrap_or("");
                    let at = tree::origin(ui, n, [0., 0.]);
                    let style = crate::style::button_text(&n.fields).align(crate::text::HAlign::Center, crate::text::VAlign::Center);
                    match self.hold_s {
                        Some(need) => {
                            let resp = ui.button("frontend/modal/confirm", sheet, n.frames(), at, "", &style, true, false, None);
                            let mut shown = ui.assets.text(&self.confirm);
                            if resp.held {
                                self.held += ui.input.dt;
                                if self.held >= need {
                                    self.held = 0.;
                                    out = Some(true);
                                } else {
                                    shown = format!("{}", hold_countdown_seconds(need, self.held));
                                }
                            } else {
                                self.held = 0.;
                            }
                            if let Some(s) = ui.sheet(sheet) {
                                let r = Rect::new(at[0], at[1], ui.px(s.frame_w as f32), ui.px(s.h as f32));
                                ui.text(&shown, &style, r);
                            }
                        }
                        None => {
                            let label = ui.assets.text(&self.confirm);
                            if ui.button("frontend/modal/confirm", sheet, n.frames(), at, &label, &style, true, false, None).clicked {
                                out = Some(true);
                            }
                        }
                    }
                }
                "Dismiss" => {
                    let Some(key) = &self.dismiss else { continue };
                    let label = ui.assets.text(key);
                    let at = tree::origin(ui, n, [0., 0.]);
                    let style = crate::style::button_text(&n.fields).align(crate::text::HAlign::Center, crate::text::VAlign::Center);
                    if ui.button("frontend/modal/dismiss", n.str("filename").unwrap_or(""), n.frames(), at, &label, &style, true, false, None).clicked {
                        out = Some(false);
                    }
                }
                _ => tree::draw_static(ui, n, [0., 0.]),
            }
        }
        if enter && self.hold_s.is_none() {
            out = Some(true);
        }
        if escape {
            out = Some(false);
        }
        // the frame and everything outside it swallow the click
        if ui.input.pressed {
            ui.consumed = true;
        }
        out
    }

    /// The frame rect (for tests and click routing).
    pub fn frame_rect(ui: &Ui<'_>, tree: &Tree) -> Option<Rect> {
        tree.get("Frame").map(|n| tree::rect(ui, n, [0., 0.]))
    }
}

/// Displayed integer countdown seconds while holding a hold-to-confirm button (e.g. 5 -> 4 -> 3 -> 2 -> 1).
pub fn hold_countdown_seconds(need: f32, held: f32) -> u32 {
    let max_sec = (need.ceil() as u32).max(1);
    ((need - held).ceil() as u32).clamp(1, max_sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_hold_countdown_runs_five_to_one() {
        assert_eq!(HOLD_S, 5.0);
        assert_eq!(hold_countdown_seconds(HOLD_S, 0.01), 5);
        assert_eq!(hold_countdown_seconds(HOLD_S, 0.99), 5);
        assert_eq!(hold_countdown_seconds(HOLD_S, 1.01), 4);
        assert_eq!(hold_countdown_seconds(HOLD_S, 2.01), 3);
        assert_eq!(hold_countdown_seconds(HOLD_S, 3.01), 2);
        assert_eq!(hold_countdown_seconds(HOLD_S, 4.01), 1);
        assert_eq!(hold_countdown_seconds(HOLD_S, 4.99), 1);
    }
}
