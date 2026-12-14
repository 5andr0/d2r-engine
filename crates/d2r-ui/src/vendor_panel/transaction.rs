//! Shop transactions: the optional verify dialog, the pending state and the server's transaction results. Nothing
//! here buys, sells, repairs or pays. The dialog only returns the request the user confirmed; the product sends it.
//!
//! SOURCE (installed `data/global/ui/layouts/`, frozen host 3.3.93847):
//! - `confirmationmodalhd.json`, `ConfirmationModal`: anchor {0.5, 0.5}. It has no priority and no `isDismissable`.
//!   - `Frame` (-627, -270): `Panel\Modals\Modal_No_Title_BG`. Its children:
//!     - `ClickCatcher` (`fitToParent`);
//!     - `Prompt` (78, 85, 1076 x 170): `$StyleModalDialogDescription`, centered with standard newlines and line wrapping;
//!     - `Confirm` (79, 302) and `Dismiss` (625, 302): `Panel\Modals\ModalButton`, hoveredFrame 3,
//!       `ModalMessage:Confirm` / `ModalMessage:Dismiss`, `$LightButtonTextColor`, `$StyleFEButtonText` /
//!       `$StyleFEMultiLineButtonText`. Neither button has a `textString`: the caller supplies the labels.
//! - `dismissablemodalhd.json` (`isDismissable`, priority 2050000000, a single Dismiss) is a message box. It is not
//!   used here (see UNRESOLVED).
//! - Installed `ui` strings of the classic transaction box:
//!   - `VerifyTransaction1` "Yes", `2` "No", `3` "Gold:";
//!   - `4` "Sell", `5` "Buy", `6` "Hire", `7` "Identify", `8` "Repair";
//!   - `9` "This Mercenary will replace your current one." (with `9p2` / `9p3`);
//!   - `TransactionMenu1a` "     Your Gold: ";
//!   - `TransactionResults1..11`: "Waiting for confirmation of transaction...", then the refusals.
//!   - The price lines (`cost`, `Sell`, `Repair`, `Identify`, `NPCIdentify2`, `strThisShouldBeIn104`) are listed
//!     in [`PRICE_STRINGS`].
//!
//! SOURCE (D2MOO 2d432281b95a, MIT; third-party classic server; D2R parity is a HYPOTHESIS):
//! - `SCmd.cpp` `D2GAME_SendPacket0x2A`: Srv 0x2A, 15 bytes: header, transaction type, result, u32 ?, u32 unit GUID,
//!   u32 gold ([`TransactionResult::parse`]; the struct and its static size check are in `D2PacketDef.h`).
//! - `SUnitNpc.cpp`: the results sent in each server path ([`Outcome::of`]):
//!   - 0 bought (type 4) or stack / book filled (type 5);
//!   - 1 sold (type 3); 2 repaired (type 1); 3 identified; 5 hired;
//!   - 7: the store item is gone, or the cursor holds an item;
//!   - 9: not the NPC the player talks to, or the item could not be copied;
//!   - 10: the bought item could not be placed;
//!   - 11: the item is not the player's, or a quest gate;
//!   - 12: not enough gold (gold + stash gold) to pay;
//!   - 15: the hireling could not be spawned.
//!   - Some refusals send no 0x2A at all: a sell of an unknown item returns before any packet.
//!
//! SOURCE (public documentation, BNETDocs `S>C 0x2A D2GS_TRADERESULT`, "In Research Draft", classic D2 / LoD;
//! <https://bnetdocs.org/packet/523/d2gs-traderesult>): the result texts, here paired with the installed
//! `TransactionResults` strings of the same wording ([`message_key`]):
//!   - 0x07 / 0x08 → 6 "That item has just been traded.";
//!   - 0x0A → 4 "You do not have enough free space to do that.";
//!   - 0x0B → 8 "Something tells me that you do not have that item.";
//!   - 0x0C → 10 "You do not have enough gold for that.";
//!   - 0x0F → 11 "She cannot come right now.  Try again later.";
//!   - 0x10 → 5 "You already have the maximum number of Mercenaries.";
//!   - any other refusal → 9 "I cannot complete that request.".
//!   - Its trade types: 0 to inventory (buying), 3 from inventory / belt (selling, gambling included), 4 to belt,
//!     5 to books / keys. They differ from the D2MOO paths (bought = 4, repaired = 1), so the type is kept raw.
//!   - BNETDocs names only 0 and 1 as successes; D2MOO also sends 2 / 3 / 5 for repaired / identified / hired. Those
//!     three are treated as successes (no text): UNRESOLVED which is right for D2R.
//!
//! HYPOTHESIS:
//! - D2R uses the classic codes and texts above (classic sources only).
//! - The verify dialog uses `ConfirmationModal`: Prompt = the verb, plus "Gold: n" only when the product knows the
//!   price; Confirm = "Yes", Dismiss = "No". Enter confirms and Esc dismisses (the drop gold dialog's keys). The
//!   dialog dismisses only itself and leaves the shop open.
//! - Pending: after sending a request, the product marks its item pending ([`super::VendorPanel::set_pending`]). The
//!   panel then refuses a second request for that item until the product clears it: on the 0x2A answer, the item
//!   update, or the product's own timeout, since some refusals send nothing.
//!
//! UNRESOLVED:
//! - Whether D2R asks for any confirmation in a shop. No installed vendor layout names a dialog, and buy and sell
//!   have none in the HD tooltip hints. So [`VerifyPolicy`] defaults to never; the product turns a case on only with
//!   evidence. vendor: the classic 1.14d client asks before a left click buy and sends a right click buy at once
//!   (redivivus `ShopAction` skip-confirm argument, [`super::VendorAction::BuyAsk`]); the product asks for `BuyAsk`
//!   only, with [`VerifyDialog::draw_named`] (HYPOTHESIS for D2R).
//! - Where a refusal text and the pending text are shown: the HUD message list, the NPC's overhead text, or a
//!   message box. The panel draws neither.
//! - Space (Clear Screen) while the dialog is open.

use super::VendorAction;
use crate::assets::Assets;
use crate::draw::Rect;
use crate::inventory::gold_drop::ModalButtonLayout;
use crate::inventory_layout::{ImageLayout, TextLayout};
use crate::jsonc::{self, LRect};
use crate::style::{button_text, style_of};
use crate::text::{em_px, HAlign, VAlign};
use crate::ui::{id, Frames, Ui};
use serde_json::Value;

pub const LAYOUT_FILE: &str = "confirmationmodalhd.json";
pub const CONFIRM_MESSAGE: &str = "ModalMessage:Confirm";
pub const DISMISS_MESSAGE: &str = "ModalMessage:Dismiss";

pub const YES: &str = "@VerifyTransaction1";
pub const NO: &str = "@VerifyTransaction2";
pub const GOLD_LABEL: &str = "@VerifyTransaction3";
pub const YOUR_GOLD: &str = "@TransactionMenu1a";
pub const PENDING_MESSAGE: &str = "@TransactionResults1";

/// The installed price display strings: (key, what the number is). Every number comes from the product.
pub const PRICE_STRINGS: [(&str, &str); 7] = [
    ("@cost", "Cost: %d: store item price (buy, gamble)"),
    ("@Sell", "Sell value: %d: inventory item value"),
    ("@Repair", "Repair Cost: %d: one item's repair price"),
    ("@strThisShouldBeIn104", "Repair all equipment: %d: the repair all button tooltip"),
    ("@Identify", "Identify cost: (no %d; the number follows)"),
    ("@NPCIdentify2", "Identify Items: %d"),
    ("@VerifyTransaction3", "Gold: (the verify box price label)"),
];

/// The verb of a transaction (`VerifyTransaction4..8`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactionKind {
    Sell,
    Buy,
    Hire,
    Identify,
    Repair,
}

impl TransactionKind {
    pub fn verb_key(self) -> &'static str {
        match self {
            Self::Sell => "@VerifyTransaction4",
            Self::Buy => "@VerifyTransaction5",
            Self::Hire => "@VerifyTransaction6",
            Self::Identify => "@VerifyTransaction7",
            Self::Repair => "@VerifyTransaction8",
        }
    }

    /// The verb of a vendor request; None for Close and Refresh (not transactions).
    pub fn of(action: VendorAction) -> Option<Self> {
        match action {
            VendorAction::Buy { .. } | VendorAction::BuyAsk { .. } => Some(Self::Buy),
            VendorAction::Sell { .. } => Some(Self::Sell),
            VendorAction::Repair | VendorAction::RepairAll => Some(Self::Repair),
            VendorAction::Close | VendorAction::Refresh => None,
        }
    }
}

/// Which requests the product verifies first. Default: none (module UNRESOLVED).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VerifyPolicy {
    pub buy: bool,
    pub sell: bool,
    pub repair: bool,
}

impl VerifyPolicy {
    pub fn wants(self, action: VendorAction) -> bool {
        match TransactionKind::of(action) {
            Some(TransactionKind::Buy) => self.buy,
            Some(TransactionKind::Sell) => self.sell,
            Some(TransactionKind::Repair) => self.repair,
            _ => false,
        }
    }
}

/// One request waiting for Yes / No.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verify {
    pub request: VendorAction,
    /// the product's price; None = no number is shown
    pub cost: Option<u32>,
}

impl Verify {
    /// The prompt lines: the verb, then "Gold: n" when the price is known.
    pub fn prompt(&self, assets: &Assets) -> Vec<String> {
        self.prompt_named(assets, None)
    }

    /// The prompt lines with the item's name after the verb, as the classic client's buy and sell dialog
    /// (redivivus `NPCMENU_ShowTransactionConfirmDialog`: the verb, the item name up to its first newline, "Gold:" and
    /// the cost). An empty name adds no line.
    pub fn prompt_named(&self, assets: &Assets, name: Option<&str>) -> Vec<String> {
        let verb = TransactionKind::of(self.request).map(|k| assets.text(k.verb_key())).unwrap_or_default();
        let mut lines = vec![verb];
        if let Some(name) = name.and_then(|n| n.split('\n').next()).filter(|n| !n.is_empty()) {
            lines.push(name.to_owned());
        }
        if let Some(c) = self.cost {
            lines.push(format!("{} {c}", assets.text(GOLD_LABEL)));
        }
        lines
    }
}

/// What the dialog asks the host to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyEvent {
    /// Yes / Enter: send this request (nothing was sent yet)
    Confirm(VendorAction),
    /// No / Esc: send nothing; the shop stays open
    Dismiss,
}

/// The installed `ConfirmationModal`, in layout units relative to its frame origin.
#[derive(Clone, Debug)]
pub struct ConfirmLayout {
    pub anchor: [f32; 2],
    pub frame: ImageLayout,
    pub prompt: TextLayout,
    prompt_wrap: bool,
    pub confirm: ModalButtonLayout,
    pub dismiss: ModalButtonLayout,
}

impl ConfirmLayout {
    pub fn load(assets: &Assets) -> Result<Self, String> {
        Self::from_tree(&assets.layout(LAYOUT_FILE), &assets.profile)
    }

    pub fn from_tree(tree: &Value, profile: &jsonc::Profile) -> Result<Self, String> {
        if tree.get("type").and_then(Value::as_str) != Some("ConfirmationModal") {
            return Err(format!("{LAYOUT_FILE}: no ConfirmationModal"));
        }
        let root = profile.resolve(tree.get("fields").unwrap_or(&Value::Null));
        let fields = |name: &str| jsonc::fields(tree, profile, name);
        let string = |f: &Value, k: &str| f.get(k).and_then(Value::as_str).map(str::to_string);
        let f = fields("Frame").ok_or("no Frame")?;
        let frame = ImageLayout { at: jsonc::xy_of(f.get("rect")), sheet: string(&f, "filename").ok_or("Frame: no filename")?, frame: 0 };
        let p = fields("Prompt").ok_or("no Prompt")?;
        let prompt_style = p.get("style").unwrap_or(&Value::Null);
        let prompt_wrap = prompt_style.get("options").and_then(|v| v.get("lineWrap")).and_then(Value::as_bool).unwrap_or(false);
        let prompt = TextLayout {
            rect: jsonc::rect_of(p.get("rect")),
            style: style_of(prompt_style),
            text: string(&p, "text").unwrap_or_default(),
        };
        let button = |name: &str, label: &str| -> Result<ModalButtonLayout, String> {
            let f = fields(name).ok_or_else(|| format!("no {name} button"))?;
            let frame = |k: &str, d: u32| jsonc::num(f.get(k)).map_or(d, |v| v as u32);
            Ok(ModalButtonLayout {
                at: jsonc::xy_of(f.get("rect")),
                sheet: string(&f, "filename").ok_or_else(|| format!("{name}: no filename"))?,
                frames: Frames { normal: frame("normalFrame", 0), pressed: frame("pressedFrame", 1), disabled: frame("disabledFrame", 2), hovered: frame("hoveredFrame", 3) },
                // no textString in the file: the transaction labels (module HYPOTHESIS)
                text: string(&f, "textString").unwrap_or_else(|| label.to_string()),
                style: button_text(&f),
                message: string(&f, "onClickMessage").unwrap_or_default(),
            })
        };
        Ok(ConfirmLayout {
            anchor: jsonc::xy_of(root.get("anchor")),
            frame,
            prompt,
            prompt_wrap,
            confirm: button("Confirm", YES)?,
            dismiss: button("Dismiss", NO)?,
        })
    }
    /// Draw the installed modal's text block at the frame origin, including standard newlines.
    pub fn draw_prompt(&self, ui: &mut Ui<'_>, origin: [f32; 2], text: &str) {
        let p = self.prompt.rect;
        let area = Rect::new(origin[0] + ui.px(p.x), origin[1] + ui.px(p.y), ui.px(p.w), ui.px(p.h));
        let style = &self.prompt.style;
        let rows = prompt_rows(text, |row| !self.prompt_wrap || ui.text_width(row, style) <= area.w);
        let (ascent, descent) = ui.fonts.metrics(style.face, em_px(style.size, ui.scale));
        let row_h = ascent - descent;
        let height = row_h * rows.len() as f32;
        let top = match style.v {
            VAlign::Top => area.y,
            VAlign::Center => area.y + (area.h - height) * 0.5,
            VAlign::Bottom => area.bottom() - height,
        };
        ui.push_clip(area);
        for (i, row) in rows.iter().enumerate() {
            ui.text(row, style, Rect::new(area.x, top + row_h * i as f32, area.w, row_h));
        }
        ui.pop_clip();
    }
}

/// Keep explicit newline boundaries and wrap only paragraphs that exceed the prompt's measured width.
fn prompt_rows(text: &str, fits: impl Fn(&str) -> bool) -> Vec<String> {
    let mut rows = Vec::new();
    for paragraph in text.split('\n') {
        let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
        if fits(paragraph) {
            rows.push(paragraph.to_owned());
            continue;
        }
        let mut line = String::new();
        for word in paragraph.split_ascii_whitespace() {
            if line.is_empty() {
                line.push_str(word);
                continue;
            }
            let end = line.len();
            line.push(' ');
            line.push_str(word);
            if !fits(&line) {
                line.truncate(end);
                rows.push(std::mem::replace(&mut line, word.to_owned()));
            }
        }
        rows.push(line);
    }
    rows
}

/// This frame's keys for the dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VerifyKeys {
    pub enter: bool,
    pub escape: bool,
}

/// The verify dialog's local state. While it is open the host blocks the vendor and inventory panels.
#[derive(Clone, Debug, Default)]
pub struct VerifyDialog {
    open: Option<Verify>,
}

impl VerifyDialog {
    pub fn open(&mut self, verify: Verify) {
        self.open = Some(verify);
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn current(&self) -> Option<Verify> {
        self.open
    }

    pub fn confirm(&mut self) -> Option<VerifyEvent> {
        self.open.take().map(|v| VerifyEvent::Confirm(v.request))
    }

    pub fn dismiss(&mut self) -> Option<VerifyEvent> {
        self.open.take().map(|_| VerifyEvent::Dismiss)
    }

    /// Enter confirms and Esc dismisses (Esc wins when both arrive in one frame).
    pub fn keys(&mut self, keys: VerifyKeys) -> Option<VerifyEvent> {
        if keys.escape {
            self.dismiss()
        } else if keys.enter {
            self.confirm()
        } else {
            None
        }
    }

    /// Draws the open dialog over everything drawn before it and handles its input.
    pub fn draw(&mut self, ui: &mut Ui<'_>, layout: &ConfirmLayout, keys: VerifyKeys) -> Option<VerifyEvent> {
        self.draw_named(ui, layout, keys, None)
    }

    /// [`Self::draw`] with the item's name in the prompt ([`Verify::prompt_named`]).
    pub fn draw_named(&mut self, ui: &mut Ui<'_>, layout: &ConfirmLayout, keys: VerifyKeys, name: Option<&str>) -> Option<VerifyEvent> {
        let verify = self.open?;
        if let Some(event) = self.keys(keys) {
            return Some(event);
        }
        let origin = ui.anchored(layout.anchor, layout.frame.at);
        let size = ui.sheet_px(&layout.frame.sheet);
        ui.interact(id(&["vendor_verify", "click_catcher"]), Rect::new(origin[0], origin[1], size[0], size[1]), true);
        ui.image(&layout.frame.sheet, layout.frame.frame, origin, [1.; 4]);
        let prompt = verify.prompt_named(ui.assets, name).join("\n");
        layout.draw_prompt(ui, origin, &prompt);
        let mut event = None;
        for (b, wid, yes) in [(&layout.confirm, "vendor_verify/confirm", true), (&layout.dismiss, "vendor_verify/dismiss", false)] {
            let at = [origin[0] + ui.px(b.at[0]), origin[1] + ui.px(b.at[1])];
            let label = ui.assets.text(&b.text);
            let style = b.style.clone().align(HAlign::Center, VAlign::Center);
            if ui.button(wid, &b.sheet, b.frames, at, &label, &style, true, false, None).clicked {
                event = if yes { self.confirm() } else { self.dismiss() };
            }
        }
        event
    }
}

/// Srv 0x2A as D2MOO sends it (module SOURCE).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransactionResult {
    pub transaction_type: u8,
    pub result: u8,
    pub unit_guid: u32,
    /// the player's carried gold after the transaction (`STAT_GOLD`)
    pub gold: u32,
}

impl TransactionResult {
    pub const SIZE: usize = 15;

    /// Parses a whole frame starting with the 0x2A header.
    pub fn parse(frame: &[u8]) -> Option<Self> {
        if frame.len() < Self::SIZE || frame[0] != 0x2A {
            return None;
        }
        let u = |o: usize| u32::from_le_bytes([frame[o], frame[o + 1], frame[o + 2], frame[o + 3]]);
        Some(Self { transaction_type: frame[1], result: frame[2], unit_guid: u(7), gold: u(11) })
    }

    pub fn outcome(&self) -> Outcome {
        Outcome::of(self.result)
    }
}

/// What a result code means in the D2MOO server paths (module SOURCE).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// 0: bought, or a stack / book filled
    Bought,
    /// 1
    Sold,
    /// 2
    Repaired,
    /// 3
    Identified,
    /// 5
    Hired,
    /// any other code: refused, nothing changed
    Refused(u8),
}

impl Outcome {
    pub fn of(result: u8) -> Self {
        match result {
            0 => Self::Bought,
            1 => Self::Sold,
            2 => Self::Repaired,
            3 => Self::Identified,
            5 => Self::Hired,
            other => Self::Refused(other),
        }
    }
}

/// The refusal text of a result code (BNETDocs `D2GS_TRADERESULT`, module SOURCE); None for the D2MOO success codes.
pub fn message_key(result: u8) -> Option<&'static str> {
    Some(match result {
        0 | 1 | 2 | 3 | 5 => return None,
        7 | 8 => "@TransactionResults6",
        10 => "@TransactionResults4",
        11 => "@TransactionResults8",
        12 => "@TransactionResults10",
        15 => "@TransactionResults11",
        16 => "@TransactionResults5",
        _ => "@TransactionResults9",
    })
}

#[cfg(test)]
mod tests {
    //! - `installed_*`: the dialog layout and `ui` strings from the local game (skipped without it; host 3.3.93847).
    //! - the others: a small authored fixture and synthetic strings (no game data).
    use super::*;
    use crate::inventory::Location;
    use crate::jsonc::{parse, Profile};
    use std::collections::HashMap;

    /// Tiny synthetic profile: only the names the fixture uses (not installed values).
    fn profile() -> Profile {
        Profile::from_value(parse(r#"{
            "Light": { "r": 255, "g": 0, "b": 0, "a": 255 },
            "LightButtonTextColor": "$Light",
            "StyleDescription": { "pointSize": 30 },
            "StyleButton": { "pointSize": 40 },
        }"#).unwrap())
    }

    /// Authored in the installed file's shape: Frame with the prompt and the two label-less buttons as children.
    const FIXTURE: &str = r#"{
        "type": "ConfirmationModal", "name": "ConfirmationModal",
        "fields": { "anchor": { "x": 0.5, "y": 0.5 } },
        "children": [ { "type": "ImageWidget", "name": "Frame", "fields": { "rect": { "x": -10, "y": -20 }, "filename": "Fixture\\Frame" },
            "children": [
                { "type": "ClickCatcherWidget", "name": "ClickCatcher", "fields": { "fitToParent": true } },
                { "type": "TextBoxWidget", "name": "Prompt", "fields": { "rect": { "x": 1, "y": 2, "width": 30, "height": 40 }, "style": "$StyleDescription" } },
                { "type": "ButtonWidget", "name": "Confirm", "fields": { "rect": { "x": 5, "y": 50 }, "filename": "Fixture\\Button", "hoveredFrame": 3,
                  "onClickMessage": "ModalMessage:Confirm", "textColor": "$LightButtonTextColor", "text/style": "$StyleButton" } },
                { "type": "ButtonWidget", "name": "Dismiss", "fields": { "rect": { "x": 60, "y": 50 }, "filename": "Fixture\\Button", "hoveredFrame": 3,
                  "onClickMessage": "ModalMessage:Dismiss", "textColor": "$LightButtonTextColor", "text/style": "$StyleButton" } },
            ] } ]
    }"#;

    const BUY: VendorAction = VendorAction::Buy { item_id: 10, tab: 0 };
    const SELL: VendorAction = VendorAction::Sell { item_id: 7, from: Location::Bag { column: 3, row: 1 } };

    #[test]
    fn fixture_reads_the_dialog_and_supplies_the_transaction_labels() {
        let l = ConfirmLayout::from_tree(&parse(FIXTURE).unwrap(), &profile()).unwrap();
        assert_eq!(l.anchor, [0.5, 0.5]);
        assert_eq!(l.frame, ImageLayout { at: [-10., -20.], sheet: "Fixture\\Frame".into(), frame: 0 });
        assert_eq!((l.prompt.rect, l.prompt.style.size, l.prompt.text.as_str()), (LRect { x: 1., y: 2., w: 30., h: 40. }, 30., ""));
        for (b, at, text, message) in [(&l.confirm, [5., 50.], YES, CONFIRM_MESSAGE), (&l.dismiss, [60., 50.], NO, DISMISS_MESSAGE)] {
            assert_eq!((b.at, b.sheet.as_str(), b.text.as_str(), b.message.as_str()), (at, "Fixture\\Button", text, message));
            assert_eq!((b.frames.hovered, b.style.size, b.style.color), (3, 40., [1., 0., 0., 1.]));
        }
        assert!(ConfirmLayout::from_tree(&parse(r#"{ "type": "DismissableModal" }"#).unwrap(), &profile()).is_err());
    }

    #[test]
    fn nothing_is_verified_by_default_and_the_prompt_shows_only_product_prices() {
        assert!(!VerifyPolicy::default().wants(BUY) && !VerifyPolicy::default().wants(SELL));
        let policy = VerifyPolicy { sell: true, ..VerifyPolicy::default() };
        assert!(policy.wants(SELL) && !policy.wants(BUY) && !policy.wants(VendorAction::Close));
        assert_eq!(TransactionKind::of(VendorAction::RepairAll), Some(TransactionKind::Repair));
        assert_eq!(TransactionKind::of(VendorAction::Refresh), None);

        let strings: HashMap<String, String> = [("VerifyTransaction3", "Gold:"), ("VerifyTransaction4", "Sell"), ("VerifyTransaction5", "Buy")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let assets = Assets::synthetic(profile(), Vec::new(), strings);
        assert_eq!(Verify { request: BUY, cost: Some(250) }.prompt(&assets), vec!["Buy", "Gold: 250"]);
        assert_eq!(Verify { request: SELL, cost: None }.prompt(&assets), vec!["Sell"], "no guessed price");
    }

    #[test]
    fn the_dialog_returns_the_request_only_on_yes_and_esc_wins() {
        let mut d = VerifyDialog::default();
        assert_eq!((d.confirm(), d.dismiss(), d.keys(VerifyKeys { enter: true, escape: false })), (None, None, None), "closed");
        d.open(Verify { request: SELL, cost: None });
        assert_eq!(d.keys(VerifyKeys::default()), None);
        assert!(d.is_open());
        assert_eq!(d.keys(VerifyKeys { enter: true, escape: true }), Some(VerifyEvent::Dismiss));
        assert!(!d.is_open());
        d.open(Verify { request: BUY, cost: Some(1) });
        assert_eq!(d.current().map(|v| v.request), Some(BUY));
        assert_eq!(d.keys(VerifyKeys { enter: true, escape: false }), Some(VerifyEvent::Confirm(BUY)));
        assert_eq!(d.current(), None);
    }

    #[test]
    fn transaction_results_parse_and_map_without_changing_anything() {
        let mut frame = [0u8; TransactionResult::SIZE];
        frame[..3].copy_from_slice(&[0x2A, 4, 12]);
        frame[7..11].copy_from_slice(&0x1234u32.to_le_bytes());
        frame[11..15].copy_from_slice(&5000u32.to_le_bytes());
        let r = TransactionResult::parse(&frame).unwrap();
        assert_eq!(r, TransactionResult { transaction_type: 4, result: 12, unit_guid: 0x1234, gold: 5000 });
        assert_eq!((r.outcome(), message_key(r.result)), (Outcome::Refused(12), Some("@TransactionResults10")));
        assert_eq!(TransactionResult::parse(&frame[..14]), None, "short");
        frame[0] = 0x2B;
        assert_eq!(TransactionResult::parse(&frame), None, "other command");
        let outcomes: Vec<_> = [0, 1, 2, 3, 5].into_iter().map(Outcome::of).collect();
        assert_eq!(outcomes, vec![Outcome::Bought, Outcome::Sold, Outcome::Repaired, Outcome::Identified, Outcome::Hired]);
        assert!([0, 1, 2, 3, 5].into_iter().all(|c| message_key(c).is_none()), "successes show no text");
        let refusals: Vec<_> = [7, 8, 10, 11, 15, 16, 9, 4, 200].into_iter().map(|c| message_key(c).unwrap()).collect();
        assert_eq!(
            refusals,
            ["@TransactionResults6", "@TransactionResults6", "@TransactionResults4", "@TransactionResults8", "@TransactionResults11", "@TransactionResults5", "@TransactionResults9", "@TransactionResults9", "@TransactionResults9"]
        );
    }

    #[test]
    fn prompt_wrap_keeps_explicit_lines_and_breaks_at_the_measured_width() {
        let rows = prompt_rows("Repair  item\r\nGold: 1000\n\nSecond long notice", |line| line.len() <= 12);
        assert_eq!(rows, ["Repair  item", "Gold: 1000", "", "Second long", "notice"]);
        assert_eq!(prompt_rows("Repair item", |_| true), ["Repair item"]);
    }

    #[test]
    fn installed_repair_prompt_centers_the_price_as_one_text_block() {
        use crate::{assets::GameReader, draw::Tex, text::{em_px, Fonts}, ui::{Input, UiState}};

        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let layout = ConfirmLayout::load(&assets).unwrap();
        assert!(layout.prompt_wrap, "the installed modal enables wrapping");
        assert_eq!((layout.prompt.style.h, layout.prompt.style.v), (HAlign::Center, VAlign::Center));
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        for [w, h] in [[1920, 1080], [1440, 810]] {
            let input = Input { cursor: [-1., -1.], ..Default::default() };
            let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, w, h);
            let [x, y] = ui.anchored(layout.anchor, layout.frame.at);
            let p = layout.prompt.rect;
            let area = Rect::new(x + ui.px(p.x), y + ui.px(p.y), ui.px(p.w), ui.px(p.h));
            let style = &layout.prompt.style;
            let (asc, desc) = ui.fonts.metrics(style.face, em_px(style.size, ui.scale));
            let mut dialog = VerifyDialog::default();
            dialog.open(Verify { request: VendorAction::Repair, cost: Some(1_234_567) });
            assert_eq!(dialog.draw(&mut ui, &layout, VerifyKeys::default()), None);
            let mid = area.center()[1];
            let mut first = f32::INFINITY;
            let mut second = f32::INFINITY;
            for q in ui.list.quads.iter().filter(|q| matches!(q.tex, Tex::Glyphs)) {
                let [gx, gy, _, gh] = q.dst;
                if !area.contains([gx, gy]) {
                    continue;
                }
                if gy + gh * 0.5 <= mid {
                    first = first.min(gy);
                } else {
                    second = second.min(gy);
                }
            }
            assert!(first.is_finite() && second.is_finite(), "both installed text rows must be visible");
            assert!((second - first - (asc - desc)).abs() <= 3., "installed modal has {:.2}px between rows at {w}×{h}; one font line is {:.2}px", second - first, asc - desc);
            assert!(dialog.is_open());
            drop(ui);

            let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, w, h);
            let phrase = assets.text("@TransactionResults11");
            let notice = [phrase.as_str(); 4].join(" ");
            let rows = prompt_rows(&notice, |row| ui.text_width(row, style) <= area.w);
            assert!(rows.len() > 1);
            assert_eq!(rows.join(" ").split_whitespace().collect::<Vec<_>>(), notice.split_whitespace().collect::<Vec<_>>());
            layout.draw_prompt(&mut ui, [x, y], &notice);
            let glyphs: Vec<_> = ui.list.quads.iter().filter(|q| matches!(q.tex, Tex::Glyphs)).collect();
            assert!(!glyphs.is_empty());
            assert!(glyphs.iter().all(|q| {
                let [x, y, w, h] = q.dst;
                x >= area.x && y >= area.y && x + w <= area.right() + 0.001 && y + h <= area.bottom() + 0.001
            }), "notice glyphs stay inside the installed text box");
        }
    }


    /// Installed files (skipped without them): the dialog values and strings, then a draw sequence that confirms with
    /// the Confirm button, dismisses with the Dismiss button and confirms with Enter.
    #[test]
    fn installed_dialog_strings_and_clicks() {
        use crate::{assets::GameReader, text::Fonts, ui::{Input, UiState}};
        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap_or_else(|e| panic!("installed UI assets: {e}"));
        let layout = ConfirmLayout::load(&assets).unwrap();
        assert_eq!((layout.anchor, layout.frame.at, layout.frame.sheet.as_str()), ([0.5, 0.5], [-627., -270.], "Panel\\Modals\\Modal_No_Title_BG"));
        assert_eq!(layout.prompt.rect, LRect { x: 78., y: 85., w: 1076., h: 170. });
        assert_eq!((layout.confirm.at, layout.confirm.message.as_str()), ([79., 302.], CONFIRM_MESSAGE));
        assert_eq!((layout.dismiss.at, layout.dismiss.message.as_str()), ([625., 302.], DISMISS_MESSAGE));
        assert_eq!((layout.confirm.text.as_str(), layout.dismiss.text.as_str()), (YES, NO), "no installed textString");
        for s in [&layout.frame.sheet, &layout.confirm.sheet] {
            assert!(assets.sheet(s).is_some(), "installed sprite {s}");
        }
        let text = |k: &str| assets.text(k);
        assert_eq!((text(YES), text(NO), text(GOLD_LABEL)), ("Yes".into(), "No".into(), "Gold:".into()));
        let verbs: Vec<_> = [TransactionKind::Sell, TransactionKind::Buy, TransactionKind::Hire, TransactionKind::Identify, TransactionKind::Repair]
            .into_iter()
            .map(|k| text(k.verb_key()))
            .collect();
        assert_eq!(verbs, ["Sell", "Buy", "Hire", "Identify", "Repair"]);
        assert_eq!((text(YOUR_GOLD), text(PENDING_MESSAGE)), ("     Your Gold: ".into(), "Waiting for confirmation of transaction...".into()));
        assert_eq!(text("@TransactionResults10"), "You do not have enough gold for that.");
        assert_eq!(text("@TransactionResults11"), "She cannot come right now.  Try again later.");
        for (key, _) in PRICE_STRINGS {
            assert!(assets.strings.get(&key[1..]).is_some_and(|t| !t.is_empty()), "installed price string {key}");
        }

        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let (w, h) = (1920, 1080);
        let scale = h as f32 / crate::ui::LAYOUT_HEIGHT;
        let origin = [layout.anchor[0] * w as f32 + layout.frame.at[0] * scale, layout.anchor[1] * h as f32 + layout.frame.at[1] * scale];
        let centre_of = |b: &ModalButtonLayout| {
            let s = assets.sheet(&b.sheet).unwrap().size();
            [origin[0] + (b.at[0] + s[0] * 0.5) * scale, origin[1] + (b.at[1] + s[1] * 0.5) * scale]
        };
        let (yes, no) = (centre_of(&layout.confirm), centre_of(&layout.dismiss));
        let mut run = |dialog: &mut VerifyDialog, cursor: [f32; 2], click: bool, keys: VerifyKeys| {
            let inputs = if click {
                vec![Input { cursor, down: true, pressed: true, ..Default::default() }, Input { cursor, released: true, ..Default::default() }]
            } else {
                vec![Input { cursor, ..Default::default() }]
            };
            let mut out = None;
            for (i, input) in inputs.iter().enumerate() {
                let mut ui = Ui::new(&assets, &mut fonts, input, &mut state, w, h);
                out = dialog.draw(&mut ui, &layout, if i == 0 { keys } else { VerifyKeys::default() }).or(out);
            }
            out
        };
        let mut dialog = VerifyDialog::default();
        assert_eq!(run(&mut dialog, yes, true, VerifyKeys::default()), None, "closed: nothing drawn or emitted");
        dialog.open(Verify { request: BUY, cost: Some(35) });
        assert_eq!(run(&mut dialog, yes, true, VerifyKeys::default()), Some(VerifyEvent::Confirm(BUY)));
        dialog.open(Verify { request: SELL, cost: None });
        assert_eq!(run(&mut dialog, no, true, VerifyKeys::default()), Some(VerifyEvent::Dismiss));
        dialog.open(Verify { request: SELL, cost: None });
        assert_eq!(run(&mut dialog, [0., 0.], false, VerifyKeys { enter: true, escape: false }), Some(VerifyEvent::Confirm(SELL)));
        assert!(assets.missing.borrow().iter().all(|m| !m.to_ascii_lowercase().contains("modal")), "{:?}", assets.missing.borrow());
    }
}
