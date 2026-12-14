//! The realm screens' confirmation modal: `confirmationmodalhd.json` (Frame `Panel\Modals\Modal_No_Title_BG`, Prompt,
//! Confirm and Dismiss `Panel\Modals\ModalButton`) and `deletecharactermodalhd.json` based on it.
//!
//! SOURCE: `strdeletecharmessage` reads "Press and hold to permanently delete all versions of this character.", so
//! the delete modal's Confirm is a hold button.
//! HYPOTHESIS: the hold lasts 1 s; the original's hold time and its progress art are not in the layouts (UNRESOLVED).
//! HYPOTHESIS: messages (realm errors) and the Convert to Expansion question use the same modal; the original's
//! convert modal layout was not read. With one button, Dismiss is hidden.

use super::tree::{self, Tree};
use crate::draw::Rect;
use crate::ui::Ui;

pub const CONFIRM_FILE: &str = "confirmationmodalhd.json";
pub const DELETE_FILE: &str = "deletecharactermodalhd.json";
pub const HOLD_S: f32 = 1.0;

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
                    let label = ui.assets.text(&self.confirm);
                    let at = tree::origin(ui, n, [0., 0.]);
                    let style = crate::style::button_text(&n.fields).align(crate::text::HAlign::Center, crate::text::VAlign::Center);
                    let resp = ui.button("frontend/modal/confirm", n.str("filename").unwrap_or(""), n.frames(), at, &label, &style, true, false, None);
                    match self.hold_s {
                        Some(need) => {
                            if resp.held {
                                self.held += ui.input.dt;
                                if self.held >= need {
                                    self.held = 0.;
                                    out = Some(true);
                                }
                            } else {
                                self.held = 0.;
                            }
                            if super::character_create::realm_polish_on() && self.held > 0. && need > 0. {
                                let frac = (self.held / need).clamp(0., 1.);
                                let size = n.str("filename").map(|s| ui.sheet_px(s)).unwrap_or([ui.px(n.size[0]), ui.px(n.size[1])]);
                                if size[0] > 0. && size[1] > 0. {
                                    let bar_h = ui.px(8.).max(3.);
                                    let pad_x = ui.px(10.);
                                    let bw = (size[0] - pad_x * 2.).max(1.);
                                    ui.fill(Rect::new(at[0] + pad_x, at[1] + size[1] - bar_h - ui.px(6.), bw, bar_h), [0.1, 0.08, 0.05, 0.85]);
                                    ui.fill(Rect::new(at[0] + pad_x, at[1] + size[1] - bar_h - ui.px(6.), bw * frac, bar_h), [0.92, 0.74, 0.28, 0.95]);
                                }
                            }
                        }
                        None if resp.clicked => out = Some(true),
                        None => {}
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
