//! The drop gold dialog opened by the inventory panel's gold button ([`super::PanelEvent::DropGold`]).
//!
//! SOURCE (installed `data/global/ui/layouts/dropgoldmodalhd.json`, `DropGoldModal` "DropGoldModal"):
//! - The root has rect {-627, -275}, anchor {0.5, 0.5}, `confirmMessage` `GoldPanelMessage:DropGold` and `drawTint`
//!   false, so nothing dims the screen behind it.
//! - Children:
//!   - `ClickCatcher` (1248 x 457);
//!   - `Background` (`PANEL/Modals/Modal_BG`);
//!   - `Title` (72, 34, 1096, 60): `@strDropGoldInfo`, `$PanelTitleColor`, `$LargeFontSize`, centred;
//!   - `BackgroundBox` (244, 143): `PANEL/Modals/Gold_Drop_Bar`;
//!   - `InputTextBox` (`NumericInputTextBoxWidget`, 323, 162, 630, 69): fontStyle Exocet {150, 128, 77},
//!     `$LargeFontSize`, v centre; its `scrollUpButton` (-50, 4) and `scrollDownButton` (-50, 37) use
//!     `PANEL/Modals/Modal_Up_Arrow` / `Modal_Down_Arrow` with hoveredFrame 2, repeatDelayMS 100 and
//!     `NumericInputTextBoxWidgetMessage:ScrollUp` / `ScrollDown`;
//!   - `Confirm` (79, 302) and `Cancel` (625, 302): `PANEL/Modals/ModalButton`, hoveredFrame 3, disabledFrame 2,
//!     `@ok` / `@Back`, `$LargeFontSize`, `$LightButtonTextColor`, `ModalMessage:Confirm` / `ModalMessage:Dismiss`.
//! - STATIC (installed sprites):
//!   - `modal_bg` 1245 x 453;
//!   - `gold_drop_bar` 742 x 113;
//!   - `modal_up_arrow` / `modal_down_arrow` 36 x 33, 4 frames;
//!   - `modalbutton` 531 x 102, 4 frames.
//!   - `gold_drop_coins` (42 x 42) is installed but the layout does not reference it, so it is not drawn.
//! - The Classic `dropgoldmodal.json` and the controller layout are not read (HD mouse dialog only).
//! - Wire rule (ui-commands, d2-proto `crates/d2-gs/src/ui_commands.rs`, from D2MOO `PLAYER_DropGold`): the server
//!   accepts at most min(gold, 10000 x level). The host passes that as [`GoldDropFrame::max`].
//!
//! Behaviour:
//! - Opening is local and sends nothing. Inventory drop opens empty; stash transfers start at the known maximum.
//! - A positive amount within the confirmed cap can be submitted by the existing confirm controls.
//! - Cancel emits [`GoldDropEvent::Cancel`]; the host sends nothing.
//! - Nothing here changes the gold; the server publishes the new amount.
//!
//! HYPOTHESIS:
//! - The arrows step by 1 (the same widget class serves the 1..8 player count in `gamecreatorpanelhd.json`).
//!   They repeat every repeatDelayMS after a 0.4 s initial delay (the ui `number` widget's delay).
//! - The scroll button rects are relative to the input box.
//! - Typed digits append. An amount above the known maximum is clamped to it, like ui-commands'
//!   `GoldDropDialog::set_amount`.
//! - OK is disabled (frame 2) while the field is empty, zero or the maximum is unknown.
//! - Enter confirms and Esc cancels.
//! - The amount is drawn left-aligned (no `h` in the font style).
//! - While the dialog is open the inventory panel takes no clicks ([`super::InventoryPanel::block_input`]).
//!
//! UNRESOLVED (not drawn):
//! - whether the ordinary inventory drop opens with an amount in the original;
//! - the arrows' pressed and disabled frames (frame 1 pressed is the ui default; the arrows are never disabled);
//! - whether the dialog blocks the world and the HUD outside its rect.

use crate::assets::Assets;
use crate::draw::Rect;
use crate::inventory_layout::{ImageLayout, TextLayout};
use crate::jsonc::{self, LRect};
use crate::style::{button_text, style_of};
use crate::text::{HAlign, Style, VAlign};
use crate::ui::{id, Frames, Ui};
use serde_json::Value;

/// The installed HD dialog file.
pub const LAYOUT_FILE: &str = "dropgoldmodalhd.json";

/// One of the two `scrollUpButton` / `scrollDownButton` buttons of the input box.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrowLayout {
    /// dialog space (the input box origin plus the button's own rect)
    pub at: [f32; 2],
    pub sheet: String,
    pub hovered_frame: u32,
    /// `repeatDelayMS` in seconds
    pub repeat_s: f32,
}

/// The `Confirm` / `Cancel` `ButtonWidget`.
#[derive(Clone, Debug)]
pub struct ModalButtonLayout {
    pub at: [f32; 2],
    pub sheet: String,
    pub frames: Frames,
    /// `textString` (`@Key`)
    pub text: String,
    pub style: Style,
    /// `onClickMessage`
    pub message: String,
}

/// The dialog, in layout units relative to its origin (`anchor` x output size + `rect.x/y` x scale).
#[derive(Clone, Debug)]
pub struct GoldDropLayout {
    pub anchor: [f32; 2],
    /// x/y from the root rect; width/height from the click catcher
    pub rect: LRect,
    pub click_catcher: LRect,
    /// `confirmMessage`
    pub confirm_message: String,
    pub draw_tint: bool,
    pub background: Option<ImageLayout>,
    pub title: Option<TextLayout>,
    pub bar: Option<ImageLayout>,
    pub input: LRect,
    pub input_style: Style,
    pub up: Option<ArrowLayout>,
    pub down: Option<ArrowLayout>,
    pub confirm: ModalButtonLayout,
    pub cancel: ModalButtonLayout,
}

impl GoldDropLayout {
    /// Reads the installed HD dialog through the profile.
    pub fn load(assets: &Assets) -> Result<Self, String> {
        Self::from_tree(&assets.layout(LAYOUT_FILE), &assets.profile)
    }

    pub fn from_tree(tree: &Value, profile: &jsonc::Profile) -> Result<Self, String> {
        if tree.get("type").and_then(Value::as_str) != Some("DropGoldModal") {
            return Err(format!("{LAYOUT_FILE}: no DropGoldModal"));
        }
        let fields = |name: &str| jsonc::fields(tree, profile, name);
        let root = profile.resolve(tree.get("fields").unwrap_or(&Value::Null));
        let string = |f: &Value, k: &str| f.get(k).and_then(Value::as_str).map(str::to_string);
        let image = |name: &str| -> Option<ImageLayout> {
            let f = fields(name)?;
            Some(ImageLayout { at: jsonc::xy_of(f.get("rect")), sheet: string(&f, "filename")?, frame: jsonc::num(f.get("frame")).unwrap_or(0.) as u32 })
        };
        let click_catcher = fields("ClickCatcher").map(|f| jsonc::rect_of(f.get("rect"))).ok_or("no ClickCatcher")?;
        let at = jsonc::xy_of(root.get("rect"));
        let title = fields("Title").map(|f| TextLayout {
            rect: jsonc::rect_of(f.get("rect")),
            style: style_of(f.get("style").unwrap_or(&Value::Null)),
            text: string(&f, "text").unwrap_or_default(),
        });
        let input_fields = fields("InputTextBox").ok_or("no InputTextBox")?;
        let input = jsonc::rect_of(input_fields.get("rect"));
        let arrow = |key: &str| -> Option<ArrowLayout> {
            let f = input_fields.get(key)?;
            let off = jsonc::xy_of(f.get("rect"));
            Some(ArrowLayout {
                at: [input.x + off[0], input.y + off[1]],
                sheet: string(f, "filename")?,
                hovered_frame: jsonc::num(f.get("hoveredFrame")).unwrap_or(3.) as u32,
                repeat_s: jsonc::num(f.get("repeatDelayMS")).unwrap_or(100.) / 1000.,
            })
        };
        let button = |name: &str| -> Result<ModalButtonLayout, String> {
            let f = fields(name).ok_or_else(|| format!("no {name} button"))?;
            let frame = |k: &str, d: u32| jsonc::num(f.get(k)).map_or(d, |v| v as u32);
            Ok(ModalButtonLayout {
                at: jsonc::xy_of(f.get("rect")),
                sheet: string(&f, "filename").ok_or_else(|| format!("{name}: no filename"))?,
                frames: Frames { normal: frame("normalFrame", 0), pressed: frame("pressedFrame", 1), disabled: frame("disabledFrame", 2), hovered: frame("hoveredFrame", 3) },
                text: string(&f, "textString").unwrap_or_default(),
                style: button_text(&f),
                message: string(&f, "onClickMessage").unwrap_or_default(),
            })
        };
        Ok(GoldDropLayout {
            anchor: jsonc::xy_of(root.get("anchor")),
            rect: LRect { x: at[0], y: at[1], w: click_catcher.w, h: click_catcher.h },
            click_catcher,
            confirm_message: string(&root, "confirmMessage").unwrap_or_default(),
            draw_tint: root.get("drawTint").and_then(Value::as_bool).unwrap_or(false),
            background: image("Background"),
            title,
            bar: image("BackgroundBox"),
            input,
            input_style: style_of(input_fields.get("fontStyle").unwrap_or(&Value::Null)),
            up: arrow("scrollUpButton"),
            down: arrow("scrollDownButton"),
            confirm: button("Confirm")?,
            cancel: button("Cancel")?,
        })
    }
}

/// What the dialog asks the host to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldDropEvent {
    /// OK with the entered amount (> 0, at most the known maximum). The host sends the drop; the server validates.
    Confirm(u32),
    /// Cancel (or Esc). Nothing is sent.
    Cancel,
}

/// This frame's published values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GoldDropFrame {
    /// min(gold carried, 10000 x level) once both are published; None = unknown (OK stays disabled)
    pub max: Option<u32>,
}

/// This frame's keyboard input that the shared [`crate::ui::Input`] does not carry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GoldDropKeys<'a> {
    /// characters typed this frame (non-digits are ignored)
    pub typed: &'a str,
    /// Backspace presses this frame
    pub backspace: u32,
    /// Enter went down this frame
    pub enter: bool,
    /// Esc went down this frame
    pub escape: bool,
}

impl GoldDropKeys<'_> {
    pub const NONE: GoldDropKeys<'static> = GoldDropKeys { typed: "", backspace: 0, enter: false, escape: false };
}

/// One key on the open dialog, in the order the window received it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldDropKey {
    Digit(u32),
    Backspace,
    /// `Delete` clears the amount field cleanly.
    Clear,
    /// `ArrowUp` / `ArrowDown` step the amount by 1.
    StepUp,
    StepDown,
    /// `End` / `M` sets the amount to the confirmed maximum (`max`).
    Max,
    Enter,
    Escape,
}

/// When `D2R_GOLD_DIALOG_UX` is enabled (default ON, `=0` off),
/// typing digits into a pre-filled Stash Deposit/Withdraw dialog replaces the initial pre-filled max
/// instead of appending onto it and clamping back to max.
fn gold_dialog_ux_on() -> bool {
    std::env::var("D2R_GOLD_DIALOG_UX").map_or(true, |v| v.trim() != "0")
}

/// The dialog's local state: open or closed, and the amount the user entered.
#[derive(Clone, Debug, Default)]
pub struct GoldDropDialog {
    open: bool,
    amount: Option<u32>,
    transfer: bool,
    replace_on_type: bool,
    /// Player-to-player trade gold allows confirming 0 (or an empty field) to withdraw offered gold.
    allow_zero: bool,
}

impl GoldDropDialog {
    /// The gold button: opens the dialog with an empty field. Sends nothing.
    pub fn open(&mut self) {
        self.open = true;
        self.amount = None;
        self.transfer = false;
        self.replace_on_type = false;
        self.allow_zero = false;
    }

    /// Opens a stash transfer with the latest known amount the character can move.
    pub fn open_transfer(&mut self, max: Option<u32>) {
        self.open = true;
        self.amount = max;
        self.transfer = true;
        // An unknown initial limit is still an untouched transfer, not a user-cleared field.
        self.replace_on_type = true;
        self.allow_zero = false;
    }

    /// Opens the player trade gold offer dialog: prefills any positive current offer (replaced on
    /// first typed digit) and permits confirming 0 or an empty field to take offered gold back.
    pub fn open_trade(&mut self, current_offer: Option<u32>) {
        self.open = true;
        self.amount = current_offer.filter(|&v| v > 0);
        self.transfer = false;
        self.replace_on_type = self.amount.is_some();
        self.allow_zero = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.amount = None;
        self.transfer = false;
        self.replace_on_type = false;
        self.allow_zero = false;
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    /// The entered amount; None while the field is empty.
    pub fn amount(&self) -> Option<u32> {
        self.amount
    }

    /// One typed digit (module note: appended, clamped to `max` when known; replaces pre-filled transfer max on first digit).
    pub fn type_digit(&mut self, digit: u32, max: Option<u32>) {
        if !self.open || digit > 9 {
            return;
        }
        let base = if self.replace_on_type && gold_dialog_ux_on() {
            self.replace_on_type = false;
            0
        } else {
            self.replace_on_type = false;
            self.amount.unwrap_or(0)
        };
        let n = base.saturating_mul(10).saturating_add(digit);
        self.amount = Some(clamp(n, max));
    }

    /// Backspace: drops the last digit; the field is empty after the last one.
    pub fn backspace(&mut self) {
        if self.open {
            self.replace_on_type = false;
            self.amount = self.amount.and_then(|n| (n >= 10).then_some(n / 10));
        }
    }

    /// Clears the entered amount (Delete key).
    pub fn clear_amount(&mut self) {
        if self.open {
            self.replace_on_type = false;
            self.amount = None;
        }
    }

    /// Fills the confirmed maximum amount (`End` / `M` hotkey).
    pub fn set_max(&mut self, max: Option<u32>) {
        if self.open && gold_dialog_ux_on() {
            self.replace_on_type = false;
            self.amount = max;
        }
    }

    /// One arrow step (module note): up from an empty field gives 1, down stops at 0 and leaves an empty field empty.
    pub fn step(&mut self, up: bool, max: Option<u32>) {
        if !self.open {
            return;
        }
        self.replace_on_type = false;
        self.amount = match (self.amount, up) {
            (n, true) => Some(clamp(n.unwrap_or(0).saturating_add(1), max)),
            (Some(n), false) => Some(n.saturating_sub(1)),
            (None, false) => None,
        };
    }

    /// True when OK may be pressed: a positive amount and a known, positive maximum
    /// (or any known maximum including 0 when opened for player trade gold withdrawal).
    pub fn can_confirm(&self, max: Option<u32>) -> bool {
        if !self.open {
            return false;
        }
        if self.allow_zero {
            max.is_some()
        } else {
            max.is_some_and(|n| n > 0) && self.amount.is_some_and(|n| n > 0)
        }
    }

    /// OK: closes the dialog and returns the amount; None (nothing happens) while OK is disabled.
    pub fn confirm(&mut self, max: Option<u32>) -> Option<GoldDropEvent> {
        if !self.can_confirm(max) {
            return None;
        }
        let raw = if self.allow_zero { self.amount.unwrap_or(0) } else { self.amount? };
        let amount = clamp(raw, max);
        self.close();
        Some(GoldDropEvent::Confirm(amount))
    }

    /// Cancel: closes the dialog; the host sends nothing.
    pub fn cancel(&mut self) -> Option<GoldDropEvent> {
        if !self.open {
            return None;
        }
        self.close();
        Some(GoldDropEvent::Cancel)
    }

    fn apply_key_events(&mut self, max: Option<u32>, keys: impl IntoIterator<Item = GoldDropKey>) -> Option<GoldDropEvent> {
        if !self.open {
            return None;
        }
        // The prefill follows confirmed limits until the first edit for stash transfers.
        // Never promote a queued Enter to a larger transfer than the user has seen.
        let raised = self.transfer && self.replace_on_type && max > self.amount;
        self.amount = if self.transfer && self.replace_on_type {
            max
        } else {
            self.amount.map(|amount| clamp(amount, max))
        };
        for key in keys {
            match key {
                GoldDropKey::Digit(digit) => self.type_digit(digit, max),
                GoldDropKey::Backspace => self.backspace(),
                GoldDropKey::Clear => self.clear_amount(),
                GoldDropKey::StepUp => self.step(true, max),
                GoldDropKey::StepDown => self.step(false, max),
                GoldDropKey::Max => self.set_max(max),
                GoldDropKey::Enter if raised => continue,
                GoldDropKey::Enter => {
                    if let Some(event) = self.confirm(max) {
                        return Some(event);
                    }
                }
                GoldDropKey::Escape => return self.cancel(),
            }
        }
        None
    }

    /// Draws the open dialog with a batch of typed text and controls.
    pub fn draw(&mut self, ui: &mut Ui<'_>, layout: &GoldDropLayout, frame: &GoldDropFrame, keys: GoldDropKeys<'_>) -> Option<GoldDropEvent> {
        let events = keys.typed.chars().filter_map(|c| c.to_digit(10)).map(GoldDropKey::Digit)
            .chain(std::iter::repeat_n(GoldDropKey::Backspace, keys.backspace as usize))
            .chain(keys.escape.then_some(GoldDropKey::Escape))
            .chain(keys.enter.then_some(GoldDropKey::Enter));
        self.draw_with_key_events(ui, layout, frame, events)
    }

    /// Draws over the panel and applies queued key events against this frame's confirmed cap.
    pub fn draw_with_key_events(
        &mut self, ui: &mut Ui<'_>, layout: &GoldDropLayout, frame: &GoldDropFrame, keys: impl IntoIterator<Item = GoldDropKey>,
    ) -> Option<GoldDropEvent> {
        if !self.open {
            return None;
        }
        let max = frame.max;
        // A release over OK can also arrive on the first frame with a higher limit.
        let raised = self.transfer && self.replace_on_type && max > self.amount;
        if let Some(event) = self.apply_key_events(max, keys) {
            return Some(event);
        }
        let origin = ui.anchored(layout.anchor, [layout.rect.x, layout.rect.y]);
        let at = |ui: &Ui<'_>, p: [f32; 2]| [origin[0] + ui.px(p[0]), origin[1] + ui.px(p[1])];
        let rect = |ui: &Ui<'_>, r: LRect| Rect::new(origin[0] + ui.px(r.x), origin[1] + ui.px(r.y), ui.px(r.w), ui.px(r.h));

        let catcher = rect(ui, layout.click_catcher);
        ui.interact(id(&["gold_drop", "click_catcher"]), catcher, true);
        for image in [&layout.background, &layout.bar].into_iter().flatten() {
            let p = at(ui, image.at);
            ui.image(&image.sheet, image.frame, p, [1.; 4]);
        }
        if let Some(title) = &layout.title {
            let (text, area) = (ui.assets.text(&title.text), rect(ui, title.rect));
            if !text.is_empty() {
                ui.text(&text, &title.style, area);
            }
        }
        let area = rect(ui, layout.input);
        let amount = self.amount.map(|n| n.to_string()).unwrap_or_default();
        if !amount.is_empty() {
            ui.text(&amount, &layout.input_style, area);
        }
        if self.transfer {
            // Measured on the retail Deposit reference at layout scale, beside the amount 5258.
            let width = ui.px(8.).max(1.).min(area.w);
            let height = ui.px(57.).min(area.h);
            let x = (area.x + ui.text_width(&amount, &layout.input_style)).min(area.right() - width);
            ui.fill(Rect::new(x, area.y + (area.h - height) * 0.5, width, height), [104. / 255., 104. / 255., 104. / 255., 1.]);
        }
        for (arrow, up) in [(&layout.up, true), (&layout.down, false)] {
            let Some(arrow) = arrow else { continue };
            let p = at(ui, arrow.at);
            let frames = Frames { hovered: arrow.hovered_frame, ..Frames::default() };
            let style = layout.input_style.clone();
            let resp = ui.button(if up { "gold_drop/up" } else { "gold_drop/down" }, &arrow.sheet, frames, p, "", &style, true, false, None);
            if resp.held && ui.input.pressed {
                self.step(up, max);
                ui.st.repeat = 0.;
            } else if resp.held {
                ui.st.repeat += ui.input.dt;
                if ui.st.repeat > 0.4 {
                    ui.st.repeat -= arrow.repeat_s.max(1e-3);
                    self.step(up, max);
                }
            }
        }
        let enabled = !raised && self.can_confirm(max);
        let (ok_at, cancel_at) = (at(ui, layout.confirm.at), at(ui, layout.cancel.at));
        let ok = modal_button(ui, "gold_drop/confirm", &layout.confirm, ok_at, enabled);
        let cancel = modal_button(ui, "gold_drop/cancel", &layout.cancel, cancel_at, true);
        if cancel {
            return self.cancel();
        }
        if ok {
            return self.confirm(max);
        }
        None
    }
}

fn clamp(n: u32, max: Option<u32>) -> u32 {
    max.map_or(n, |m| n.min(m))
}

fn modal_button(ui: &mut Ui<'_>, wid: &str, b: &ModalButtonLayout, at: [f32; 2], enabled: bool) -> bool {
    let label = ui.assets.text(&b.text);
    let style = b.style.clone().align(HAlign::Center, VAlign::Center);
    ui.button(wid, &b.sheet, b.frames, at, &label, &style, enabled, false, None).clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonc::{parse, Profile};
    use serde_json::json;

    fn dialog_input() -> (Value, Profile) {
        let profile = Profile::from_value(parse(r#"{
            "size": 38, "heading": "$ink", "caption": "$paper",
            "ink": {"r":199,"g":179,"b":119,"a":255},
            "paper": {"r":255,"g":246,"b":227,"a":255},
        }"#).unwrap());
        let child = |name: &str, fields: Value| json!({"name": name, "fields": fields});
        let arrow = |direction: &str, y: i32| json!({
            "filename": format!("PANEL/Modals/Modal_{direction}_Arrow"),
            "hoveredFrame": 2, "repeatDelayMS": 100, "rect": {"x": -50, "y": y}
        });
        let button = |name: &str, x: i32, key: &str, action: &str| child(name, json!({
            "textString": key, "onClickMessage": action, "textColor": "$caption", "pointSize": "$size",
            "disabledFrame": 2, "hoveredFrame": 3, "filename": "PANEL/Modals/ModalButton",
            "rect": {"x": x, "y": 302}
        }));
        let input = child("InputTextBox", json!({
            "scrollDownButton": arrow("Down", 37), "scrollUpButton": arrow("Up", 4),
            "fontStyle": {"pointSize": "$size", "fontFace": "Exocet", "alignment": {"v": "center"},
                          "fontColor": {"r":150,"g":128,"b":77,"a":255}},
            "rect": {"x": 323, "y": 162, "width": 630, "height": 69}
        }));
        let title = child("Title", json!({
            "text": "@strDropGoldInfo", "rect": {"x": 72, "y": 34, "width": 1096, "height": 60},
            "style": {"pointSize": "$size", "fontColor": "$heading", "options": {"lineWrap": true},
                      "alignment": {"h": "center", "v": "center"}}
        }));
        let tree = json!({
            "type": "DropGoldModal",
            "fields": {"drawTint": false, "confirmMessage": "GoldPanelMessage:DropGold",
                       "anchor": {"x": 0.5, "y": 0.5}, "rect": {"x": -627, "y": -275}},
            "children": [
                input, title, button("Cancel", 625, "@Back", "ModalMessage:Dismiss"),
                button("Confirm", 79, "@ok", "ModalMessage:Confirm"),
                child("ClickCatcher", json!({"rect": {"width": 1248, "height": 457}})),
                child("Background", json!({"filename": "PANEL/Modals/Modal_BG"})),
                child("BackgroundBox", json!({"filename": "PANEL/Modals/Gold_Drop_Bar", "rect": {"x": 244, "y": 143}}))
            ]
        });
        (parse(&tree.to_string()).unwrap(), profile)
    }

    #[test]
    fn dialog_from_the_installed_layout() {
        let (tree, profile) = dialog_input();
        let l = GoldDropLayout::from_tree(&tree, &profile).unwrap();
        assert_eq!((l.anchor, l.rect), ([0.5, 0.5], LRect { x: -627., y: -275., w: 1248., h: 457. }));
        assert_eq!((l.confirm_message.as_str(), l.draw_tint), ("GoldPanelMessage:DropGold", false));
        assert_eq!(l.background, Some(ImageLayout { at: [0., 0.], sheet: "PANEL/Modals/Modal_BG".into(), frame: 0 }));
        assert_eq!(l.bar, Some(ImageLayout { at: [244., 143.], sheet: "PANEL/Modals/Gold_Drop_Bar".into(), frame: 0 }));
        let title = l.title.as_ref().unwrap();
        assert_eq!((title.rect, title.text.as_str(), title.style.size, title.style.h), (LRect { x: 72., y: 34., w: 1096., h: 60. }, "@strDropGoldInfo", 38., HAlign::Center));
        assert_eq!(title.style.color, [199. / 255., 179. / 255., 119. / 255., 1.]);
        assert_eq!(l.input, LRect { x: 323., y: 162., w: 630., h: 69. });
        assert_eq!((l.input_style.size, l.input_style.color, l.input_style.h), (38., [150. / 255., 128. / 255., 77. / 255., 1.], HAlign::Left));
        assert_eq!(l.up, Some(ArrowLayout { at: [273., 166.], sheet: "PANEL/Modals/Modal_Up_Arrow".into(), hovered_frame: 2, repeat_s: 0.1 }));
        assert_eq!(l.down, Some(ArrowLayout { at: [273., 199.], sheet: "PANEL/Modals/Modal_Down_Arrow".into(), hovered_frame: 2, repeat_s: 0.1 }));
        for (b, at, text, message) in [(&l.confirm, [79., 302.], "@ok", "ModalMessage:Confirm"), (&l.cancel, [625., 302.], "@Back", "ModalMessage:Dismiss")] {
            assert_eq!((b.at, b.sheet.as_str(), b.text.as_str(), b.message.as_str()), (at, "PANEL/Modals/ModalButton", text, message));
            assert_eq!((b.frames.normal, b.frames.pressed, b.frames.disabled, b.frames.hovered), (0, 1, 2, 3));
            assert_eq!((b.style.size, b.style.color), (38., [1., 246. / 255., 227. / 255., 1.]));
        }
    }

    #[test]
    fn queued_keyboard_actions_follow_input_order_at_the_current_cap() {
        use GoldDropKey::{Backspace, Digit, Enter, Escape};

        let mut dialog = GoldDropDialog::default();
        dialog.open();
        assert_eq!(dialog.apply_key_events(Some(100), [Digit(1), Backspace, Digit(2), Enter]), Some(GoldDropEvent::Confirm(2)));
        assert_eq!(dialog.amount(), None);

        dialog.open();
        assert_eq!(dialog.apply_key_events(Some(100), [Enter, Digit(3)]), None, "an empty Enter cannot confirm a later digit");
        assert_eq!(dialog.amount(), Some(3));
        assert_eq!(dialog.apply_key_events(Some(100), [Enter, Escape]), Some(GoldDropEvent::Confirm(3)));

        dialog.open();
        assert_eq!(dialog.apply_key_events(Some(100), [Digit(8), Escape, Enter]), Some(GoldDropEvent::Cancel));
        assert_eq!(dialog.apply_key_events(Some(100), [Digit(9), Enter]), None);
        assert_eq!(dialog.amount(), None);

        dialog.open();
        assert_eq!(dialog.apply_key_events(Some(100), [Digit(8), Digit(8)]), None);
        assert_eq!(dialog.apply_key_events(Some(42), [Backspace, Digit(1), Enter]), Some(GoldDropEvent::Confirm(41)));
        for cap in [None, Some(0)] {
            dialog.open();
            assert_eq!(dialog.apply_key_events(cap, [Digit(3), Enter]), None);
            assert!(dialog.is_open());
        }
    }

    #[test]
    fn opening_proposes_nothing_confirm_gives_the_entered_amount_and_cancel_nothing() {
        let max = Some(2500);
        let mut d = GoldDropDialog::default();
        d.type_digit(5, max);
        assert_eq!((d.is_open(), d.amount()), (false, None), "a closed dialog takes no input");
        d.open();
        assert_eq!(d.amount(), None, "the field opens empty");
        assert_eq!(d.confirm(max), None, "OK disabled on an empty field");
        for digit in [1, 2, 0] {
            d.type_digit(digit, max);
        }
        assert_eq!(d.amount(), Some(120));
        d.step(true, max);
        d.step(false, max);
        d.step(false, max);
        assert_eq!(d.amount(), Some(119));
        assert!(!d.can_confirm(None), "unknown maximum");
        assert_eq!(d.confirm(max), Some(GoldDropEvent::Confirm(119)));
        assert!(!d.is_open());

        d.open();
        for digit in [9, 9, 9, 9] {
            d.type_digit(digit, max);
        }
        assert_eq!(d.amount(), Some(2500), "clamped to the maximum");
        d.backspace();
        assert_eq!(d.amount(), Some(250));
        assert_eq!(d.cancel(), Some(GoldDropEvent::Cancel));
        assert_eq!((d.is_open(), d.amount()), (false, None));
        assert_eq!(d.cancel(), None);

        d.open();
        d.type_digit(0, max);
        assert!(!d.can_confirm(max), "zero cannot be confirmed");
        d.backspace();
        assert_eq!(d.amount(), None);
        d.step(false, max);
        assert_eq!(d.amount(), None, "down leaves an empty field empty");
        d.step(true, max);
        assert_eq!(d.amount(), Some(1));
        d.type_digit(7, None);
        assert_eq!(d.amount(), Some(17), "without a maximum the digits stay as typed");
    }

    #[test]
    fn untouched_transfer_tracks_confirmed_limits_but_edits_stay_explicit() {
        use GoldDropKey::{Clear, Digit, Enter};
        let mut d = GoldDropDialog::default();
        d.open_transfer(None);
        assert_eq!(d.apply_key_events(Some(10), [Enter]), None);
        assert_eq!(d.amount(), Some(10));
        for cap in [Some(0), None, Some(10), Some(989_997)] {
            assert_eq!(d.apply_key_events(cap, []), None);
            assert_eq!(d.amount(), cap);
        }
        assert_eq!(d.apply_key_events(Some(10), [Clear, Digit(7)]), None);
        assert_eq!(d.apply_key_events(Some(989_997), [Enter]), Some(GoldDropEvent::Confirm(7)));
        d.open_transfer(Some(10));
        assert_eq!(d.apply_key_events(Some(10), [Clear]), None);
        assert_eq!(d.apply_key_events(Some(989_997), [Enter]), None);
        assert_eq!(d.amount(), None);
    }

    #[test]
    fn a_live_gold_cap_blocks_zero_and_clamps_confirm_after_a_balance_change() {
        let mut d = GoldDropDialog::default();
        d.open();
        d.type_digit(9, Some(100));
        assert_eq!(d.confirm(None), None);
        assert_eq!(d.confirm(Some(0)), None);
        assert!(d.is_open());
        assert_eq!(d.confirm(Some(4)), Some(GoldDropEvent::Confirm(4)));
        d.open();
        assert_eq!(d.amount(), None);
    }

    /// Installed files (skipped without them): the dialog's sprites and strings exist, and a frame sequence types
    /// an amount, confirms it with the OK button, then reopens and cancels with the Cancel button and with Esc.
    #[test]
    fn installed_dialog_draws_and_clicks_through_the_original_rects() {
        use crate::{assets::GameReader, text::Fonts, ui::{Input, UiState}};
        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let layout = GoldDropLayout::load(&assets).unwrap();
        for s in [&layout.background, &layout.bar].into_iter().flatten().map(|i| i.sheet.as_str()).chain([layout.confirm.sheet.as_str(), layout.cancel.sheet.as_str()]).chain([&layout.up, &layout.down].into_iter().flatten().map(|a| a.sheet.as_str())) {
            assert!(assets.sheet(s).is_some(), "installed sprite {s}");
        }
        // Presence in the installed string tables, not `text() != key`: the installed enUS of `ok` is "ok" itself,
        // so the fallback for a missing key reads the same. (3.3.93847: "Drop Gold", "ok", "cancel".)
        for key in ["strDropGoldInfo", "ok", "Back"] {
            assert!(assets.strings.get(key).is_some_and(|t| !t.is_empty()), "installed string {key}");
        }
        let (w, h) = (1920, 1080);
        let scale = h as f32 / crate::ui::LAYOUT_HEIGHT;
        let origin = [layout.anchor[0] * w as f32 + layout.rect.x * scale, layout.anchor[1] * h as f32 + layout.rect.y * scale];
        let centre_of = |at: [f32; 2], sheet: &str| {
            let s = assets.sheet(sheet).unwrap().size();
            [origin[0] + (at[0] + s[0] * 0.5) * scale, origin[1] + (at[1] + s[1] * 0.5) * scale]
        };
        let ok = centre_of(layout.confirm.at, &layout.confirm.sheet);
        let cancel = centre_of(layout.cancel.at, &layout.cancel.sheet);
        let up = centre_of(layout.up.as_ref().unwrap().at, &layout.up.as_ref().unwrap().sheet);
        let mut dialog = GoldDropDialog::default();
        // One left click (press frame, release frame) at `cursor`, with `keys` on the first frame.
        let mut run = |dialog: &mut GoldDropDialog, cursor: [f32; 2], click: bool, max, keys: GoldDropKeys<'_>| {
            let frame = GoldDropFrame { max };
            let inputs = if click {
                vec![Input { cursor, down: true, pressed: true, ..Default::default() }, Input { cursor, released: true, ..Default::default() }]
            } else {
                vec![Input { cursor, ..Default::default() }]
            };
            let mut out = None;
            for (i, input) in inputs.iter().enumerate() {
                let mut ui = Ui::new(&assets, &mut fonts, input, &mut state, w, h);
                out = dialog.draw(&mut ui, &layout, &frame, if i == 0 { keys } else { GoldDropKeys::NONE }).or(out);
            }
            out
        };
        assert_eq!(run(&mut dialog, ok, true, Some(1000), GoldDropKeys::NONE), None, "closed: nothing drawn or emitted");
        dialog.open();
        assert_eq!(run(&mut dialog, ok, true, Some(1000), GoldDropKeys::NONE), None, "OK disabled on the empty field");
        assert!(dialog.is_open());
        assert_eq!(run(&mut dialog, [0., 0.], false, Some(1000), GoldDropKeys { typed: "4x2", ..GoldDropKeys::NONE }), None);
        assert_eq!(dialog.amount(), Some(42));
        assert_eq!(run(&mut dialog, up, true, Some(1000), GoldDropKeys::NONE), None);
        assert_eq!(dialog.amount(), Some(43), "the up arrow steps once on its press");
        assert_eq!(run(&mut dialog, ok, true, Some(1000), GoldDropKeys::NONE), Some(GoldDropEvent::Confirm(43)));
        assert!(!dialog.is_open());
        dialog.open();
        assert_eq!(run(&mut dialog, [0., 0.], false, Some(1000), GoldDropKeys { typed: "5", ..GoldDropKeys::NONE }), None);
        assert_eq!(run(&mut dialog, cancel, true, Some(1000), GoldDropKeys::NONE), Some(GoldDropEvent::Cancel));
        dialog.open();
        assert_eq!(run(&mut dialog, [0., 0.], false, Some(1000), GoldDropKeys { typed: "5", escape: true, ..GoldDropKeys::NONE }), Some(GoldDropEvent::Cancel));
        dialog.open();
        assert_eq!(run(&mut dialog, [0., 0.], false, Some(1000), GoldDropKeys { typed: "77", enter: true, ..GoldDropKeys::NONE }), Some(GoldDropEvent::Confirm(77)));
        dialog.open();
        assert_eq!(run(&mut dialog, [0., 0.], false, Some(100), GoldDropKeys { typed: "88", ..GoldDropKeys::NONE }), None);
        assert_eq!(run(&mut dialog, [0., 0.], false, Some(42), GoldDropKeys { backspace: 1, ..GoldDropKeys::NONE }), None);
        assert_eq!(dialog.amount(), Some(4), "the current cap applies before editing the displayed value");
        assert_eq!(run(&mut dialog, ok, true, Some(0), GoldDropKeys::NONE), None);
        assert_eq!((dialog.is_open(), dialog.amount()), (true, Some(0)));
        dialog.open();
        let input = Input::default();
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, w, h);
        use GoldDropKey::{Backspace, Digit, Enter};
        assert_eq!(
            dialog.draw_with_key_events(&mut ui, &layout, &GoldDropFrame { max: Some(42) }, [Digit(1), Backspace, Digit(2), Enter]),
            Some(GoldDropEvent::Confirm(2)),
        );
        drop(ui);
        // UI.gold-dialog caret: a stash transfer draws one steady gray bar (8 x 57 at layout scale, RGB 104) right
        // after its prefilled digits; the ordinary drop field draws none.
        let caret = |dialog: &mut GoldDropDialog, fonts: &mut Fonts, state: &mut UiState| {
            let mut ui = Ui::new(&assets, fonts, &input, state, w, h);
            assert_eq!(dialog.draw(&mut ui, &layout, &GoldDropFrame { max: Some(5258) }, GoldDropKeys::NONE), None);
            let grey = [104. / 255., 104. / 255., 104. / 255., 1.];
            let bars: Vec<[f32; 4]> = ui.list.quads.iter().filter(|q| matches!(q.tex, crate::draw::Tex::White) && q.tint == grey).map(|q| q.dst).collect();
            (bars, ui.text_width("5258", &layout.input_style))
        };
        dialog.open_transfer(Some(5258));
        let (bars, digits) = caret(&mut dialog, &mut fonts, &mut state);
        let field_x = origin[0] + layout.input.x * scale;
        assert_eq!(bars.len(), 1, "one caret: {bars:?}");
        assert!(digits > 0. && (bars[0][0] - (field_x + digits)).abs() < 0.5, "caret right after the digits: {bars:?} {field_x} {digits}");
        assert!((bars[0][2] - 8. * scale).abs() < 0.01 && (bars[0][3] - 57. * scale).abs() < 0.01, "8 x 57 at layout scale: {bars:?}");
        let mut a = GoldDropDialog::default();
        let (first, _) = caret(&mut a, &mut fonts, &mut state);
        assert!(first.is_empty(), "a closed dialog draws no caret");
        let (second, _) = caret(&mut dialog, &mut fonts, &mut state);
        assert_eq!(second, bars, "steady: the same bar on the next frame");
        dialog.open();
        let (drop_bars, _) = caret(&mut dialog, &mut fonts, &mut state);
        assert!(drop_bars.is_empty(), "the inventory drop field has no caret: {drop_bars:?}");
        assert!(assets.missing.borrow().iter().all(|m| !m.to_ascii_lowercase().contains("modal")), "{:?}", assets.missing.borrow());
    }

    #[test]
    fn stash_transfer_prefilled_amount_replaces_on_first_digit_and_supports_clear_step() {
        let mut dialog = GoldDropDialog::default();
        dialog.open_transfer(Some(50_000));
        assert_eq!(dialog.amount(), Some(50_000));
        // Typing '1','0','0','0' replaces the pre-filled 50_000 cleanly instead of clamping 500_001 -> 50_000.
        assert_eq!(
            dialog.apply_key_events(Some(50_000), [GoldDropKey::Digit(1), GoldDropKey::Digit(0), GoldDropKey::Digit(0), GoldDropKey::Digit(0)]),
            None
        );
        assert_eq!(dialog.amount(), Some(1_000));
        assert_eq!(dialog.apply_key_events(Some(50_000), [GoldDropKey::StepUp, GoldDropKey::StepUp, GoldDropKey::StepDown]), None);
        assert_eq!(dialog.amount(), Some(1_001));
        assert_eq!(dialog.apply_key_events(Some(50_000), [GoldDropKey::Clear]), None);
        assert_eq!(dialog.amount(), None);
        // Max hotkey restores the confirmed cap; zero/unknown caps block confirm cleanly.
        assert_eq!(dialog.apply_key_events(Some(50_000), [GoldDropKey::Max]), None);
        assert_eq!(dialog.amount(), Some(50_000));
        assert_eq!(dialog.apply_key_events(Some(0), [GoldDropKey::Max, GoldDropKey::Enter]), None);
        assert!(dialog.is_open(), "zero cap must not confirm");
        assert_eq!(dialog.apply_key_events(None, [GoldDropKey::Digit(5), GoldDropKey::Enter]), None);
        assert!(dialog.is_open(), "unknown cap must not confirm");
        assert_eq!(dialog.apply_key_events(Some(50_000), [GoldDropKey::Clear, GoldDropKey::Digit(9), GoldDropKey::Digit(9), GoldDropKey::Digit(9), GoldDropKey::Digit(9), GoldDropKey::Digit(9), GoldDropKey::Enter]), Some(GoldDropEvent::Confirm(50_000)));
    }

    #[test]
    fn trade_gold_dialog_allows_zero_withdrawal_and_replaces_prefill() {
        let mut dialog = GoldDropDialog::default();
        dialog.open_trade(Some(5_000));
        assert_eq!(dialog.amount(), Some(5_000));
        // Clearing and pressing Enter withdraws offered gold back to 0.
        assert_eq!(dialog.apply_key_events(Some(10_000), [GoldDropKey::Clear, GoldDropKey::Enter]), Some(GoldDropEvent::Confirm(0)));
        assert!(!dialog.is_open());

        // Typing explicit 0 confirms 0 even when carried gold is 0.
        dialog.open_trade(None);
        assert!(dialog.can_confirm(Some(0)));
        assert!(!dialog.can_confirm(None), "unknown carried gold still blocks confirm");
        assert_eq!(dialog.apply_key_events(Some(0), [GoldDropKey::Digit(0), GoldDropKey::Enter]), Some(GoldDropEvent::Confirm(0)));

        // Typing digits replaces the prefilled current offer instead of appending.
        dialog.open_trade(Some(5_000));
        assert_eq!(
            dialog.apply_key_events(Some(10_000), [GoldDropKey::Digit(2), GoldDropKey::Digit(5), GoldDropKey::Digit(0), GoldDropKey::Enter]),
            Some(GoldDropEvent::Confirm(250))
        );

        // Regular drop dialog still refuses 0.
        dialog.open();
        assert!(!dialog.can_confirm(Some(10_000)));
        assert_eq!(dialog.apply_key_events(Some(10_000), [GoldDropKey::Digit(0), GoldDropKey::Enter]), None);
        assert!(dialog.is_open());
    }
}
