//! Which gameplay side panels close when another opens, from the places their installed HD layouts give them. Pure
//! CPU, no panel state: the host asks [`PanelSlots::decide`] before it opens a panel and applies only the `Close`
//! decisions; `Keep` and `Unresolved` leave the open panel to the host's own rules (traced).
//!
//! SOURCE (installed `data/global/ui/layouts/*hd.json`, host 3.3.93847; `_profilehd.json`):
//! - No panel layout has a member that names another panel, an exclusivity group or a closing rule. What the layouts
//!   do author is the place: the root `rect` / `anchor` strings.
//!   - `$LeftPanelRect` / `$LeftPanelAnchor` ((236, -651) 1162 x 1507 at anchor (0, 0.397)): `CharacterStatsPanel`,
//!     `QuestLogPanel` (both variants), `HirelingInventoryPanel`, `WaypointsPanel`, `BankPanel`, `HoradricCubePanel`,
//!     `VendorPanel`, `TradePanel`, `PartyPanel` (and `HireMenuPanel`, `ImbueItemsPanel`, `ScrollOfInifussPanel`,
//!     not listed here).
//!   - `$RightPanelRect` / `$RightPanelAnchor` ((-1394, -651) 1162 x 1507 at anchor (1, 0.397)): `PlayerInventoryPanel`
//!     (both variants), `SkillsTreePanel`.
//!   - `AdvancedStatsPanel`: its own rect (1398, -651) at `$LeftPanelAnchor`, i.e. the left slot's right edge
//!     (236 + 1162); width 875 from its `ClickCatcher`. The character panel's `AdvancedStats` button sends
//!     `CharacterStatsPanelMessage:ToggleAdvancedStats`; its own close sends `PanelManager:ClosePanel:AdvancedStatsPanel`.
//! - `priority`: `BankPanel`, `VendorPanel`, `TradePanel`, `PartyPanel` 5, `HoradricCubePanel` 10; the six panels of
//!   this order have none.
//! - `hudpanelhd.json`: the `StatUp` / `QuestAlert` buttons carry one `leftPanelOffset` (x 1080), `SkillUp` one
//!   `rightPanelOffset` (x -1080): the HUD treats "a left panel is open" and "a right panel is open" as one state
//!   per side.
//!
//! HYPOTHESIS (the rule this module applies):
//! - Two panels whose root rect is the same named slot and that carry no `priority` cover the same screen area, so one
//!   closes the other ([`Decision::Close`]). The current presenter rules agree (character / quest log, inventory /
//!   skill tree).
//! - Panels in different places stay open while their spans do not overlap at the output's layout width
//!   ([`Decision::Keep`]). The two slots overlap below a layout width of 2792 units (output aspect under 1.29).
//! - `AdvancedStatsPanel` is the character panel's companion: opening one keeps the other.
//!
//! UNRESOLVED ([`Decision::Unresolved`], never closed by this module):
//! - Same slot with a `priority` on either side (the stash, cube, vendor, trade and party against the left panels,
//!   and each other). `priority` may be a draw / input order (the cube is drawn over the stash in the classic game),
//!   not a closing rule.
//! - What closes the companion when another left panel opens or its owner closes.
//! - Any overlap of panels in different places (narrow outputs).
//! - An open panel whose modal holds the input (the gold dialog): it keeps its own input rules.
//! - Opening the inventory together with the stash, vendor, trade or cube (classic pairing) is not a layout rule and is
//!   left to the host.
use serde_json::Value;

use crate::assets::Assets;
use crate::jsonc::{self, LRect, Profile};
use crate::ui::LAYOUT_HEIGHT;

#[path = "panel_borders.rs"]
pub mod borders;

pub const LEFT_SLOT: &str = "$LeftPanelRect";
pub const RIGHT_SLOT: &str = "$RightPanelRect";

/// The gameplay side panels this module places.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelKind {
    Character,
    AdvancedStats,
    QuestLog,
    Inventory,
    Hireling,
    Waypoints,
    SkillTree,
    Stash,
    Cube,
    Vendor,
    Trade,
    Party,
}

impl PanelKind {
    pub const ALL: [PanelKind; 12] = [
        PanelKind::Character,
        PanelKind::AdvancedStats,
        PanelKind::QuestLog,
        PanelKind::Inventory,
        PanelKind::Hireling,
        PanelKind::Waypoints,
        PanelKind::SkillTree,
        PanelKind::Stash,
        PanelKind::Cube,
        PanelKind::Vendor,
        PanelKind::Trade,
        PanelKind::Party,
    ];

    /// The installed layout that places the panel (the expansion variants are `basedOn` these and keep their place).
    pub fn layout_file(self) -> &'static str {
        match self {
            PanelKind::Character => "characterstatspanelhd.json",
            PanelKind::AdvancedStats => "advancedstatspanelhd.json",
            PanelKind::QuestLog => "questlogpaneloriginalhd.json",
            PanelKind::Inventory => "playerinventoryoriginallayouthd.json",
            PanelKind::Hireling => "hirelinginventorypanelhd.json",
            PanelKind::Waypoints => "waypointspaneloriginalhd.json",
            PanelKind::SkillTree => "skillstreepanelhd.json",
            PanelKind::Stash => "bankoriginallayouthd.json",
            PanelKind::Cube => "horadriccubelayouthd.json",
            PanelKind::Vendor => "vendorpanellayouthd.json",
            PanelKind::Trade => "tradelayouthd.json",
            PanelKind::Party => "partypanelhd.json",
        }
    }

    /// The panel this one belongs to (SOURCE: the character panel's `ToggleAdvancedStats` button and the companion's
    /// rect at the left slot's right edge).
    pub fn companion_of(self) -> Option<PanelKind> {
        match self {
            PanelKind::AdvancedStats => Some(PanelKind::Character),
            _ => None,
        }
    }
}

/// A named slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Left,
    Right,
}

/// Where a panel's layout puts it.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelPlace {
    pub kind: PanelKind,
    /// the root `rect` when it is a profile variable (`$LeftPanelRect`, ...)
    pub rect_var: Option<String>,
    pub anchor: [f32; 2],
    /// resolved; a missing width is taken from the `ClickCatcher`
    pub rect: LRect,
    pub priority: Option<i64>,
}

impl PanelPlace {
    /// `tree` = the panel's layout (raw, so the slot variable names survive).
    pub fn from_tree(kind: PanelKind, tree: &Value, profile: &Profile) -> Result<Self, String> {
        let file = kind.layout_file();
        let raw = tree.get("fields").ok_or_else(|| format!("{file}: no root fields"))?;
        let root = profile.resolve(raw);
        let rect_var = raw.get("rect").and_then(Value::as_str).filter(|s| s.starts_with('$')).map(str::to_string);
        let mut rect = jsonc::rect_of(root.get("rect"));
        if rect.w <= 0. {
            rect.w = jsonc::fields(tree, profile, "ClickCatcher").map(|f| jsonc::rect_of(f.get("rect")).w).unwrap_or(0.);
        }
        if rect.w <= 0. {
            return Err(format!("{file}: no panel width"));
        }
        Ok(PanelPlace { kind, rect_var, anchor: jsonc::xy_of(root.get("anchor")), rect, priority: jsonc::num(root.get("priority")).map(|p| p as i64) })
    }

    pub fn slot(&self) -> Option<Slot> {
        match self.rect_var.as_deref() {
            Some(LEFT_SLOT) => Some(Slot::Left),
            Some(RIGHT_SLOT) => Some(Slot::Right),
            _ => None,
        }
    }

    /// Left and right edge in layout units for an output `layout_width` units wide.
    pub fn span(&self, layout_width: f32) -> [f32; 2] {
        let x = self.anchor[0] * layout_width + self.rect.x;
        [x, x + self.rect.w]
    }

    pub fn overlaps(&self, other: &PanelPlace, layout_width: f32) -> bool {
        let (a, b) = (self.span(layout_width), other.span(layout_width));
        a[0] < b[1] && b[0] < a[1]
    }
}

/// The output width in layout units (the layout is 2160 units high, [`crate::ui::Ui::scale`]).
pub fn layout_width(output_w: f32, output_h: f32) -> f32 {
    if output_h > 0. { output_w * LAYOUT_HEIGHT / output_h } else { 0. }
}

/// An open panel as the host knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenPanel {
    pub kind: PanelKind,
    /// the panel's own modal (the gold dialog) holds the input
    pub modal: bool,
}

/// Why a panel stays open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepReason {
    /// a companion and its owner
    Companion,
    /// different places that do not overlap at this width
    Separate,
}

/// Why no rule applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unresolved {
    /// a layout was not read
    NotLoaded,
    /// the open panel's modal holds the input
    ModalHoldsInput,
    /// the open panel is a companion of another panel than the one opening
    CompanionFollowsOwner,
    /// same slot, and either panel has a `priority`
    Stacked { opening: Option<i64>, open: Option<i64> },
    /// different places that overlap at this width
    Overlap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// same slot, no priority on either side (HYPOTHESIS, module note)
    Close,
    Keep(KeepReason),
    Unresolved(Unresolved),
}

/// The installed places of [`PanelKind::ALL`].
#[derive(Clone, Debug, Default)]
pub struct PanelSlots {
    places: Vec<PanelPlace>,
}

impl PanelSlots {
    /// Reads every layout; a panel whose layout cannot be read is left out (its decisions are `NotLoaded`) and named in
    /// the returned list.
    pub fn load(assets: &Assets) -> (Self, Vec<String>) {
        let mut places = Vec::new();
        let mut missing = Vec::new();
        for kind in PanelKind::ALL {
            match PanelPlace::from_tree(kind, &crate::inventory_layout::merged(assets, kind.layout_file(), 0), &assets.profile) {
                Ok(p) => places.push(p),
                Err(e) => missing.push(e),
            }
        }
        (PanelSlots { places }, missing)
    }

    pub fn from_places(places: Vec<PanelPlace>) -> Self {
        PanelSlots { places }
    }

    pub fn place(&self, kind: PanelKind) -> Option<&PanelPlace> {
        self.places.iter().find(|p| p.kind == kind)
    }

    /// The decision for one open panel when `opening` opens.
    pub fn decide_one(&self, opening: PanelKind, open: OpenPanel, layout_width: f32) -> Decision {
        let (Some(a), Some(b)) = (self.place(opening), self.place(open.kind)) else {
            return Decision::Unresolved(Unresolved::NotLoaded);
        };
        if open.modal {
            return Decision::Unresolved(Unresolved::ModalHoldsInput);
        }
        if opening.companion_of() == Some(open.kind) || open.kind.companion_of() == Some(opening) {
            return Decision::Keep(KeepReason::Companion);
        }
        if open.kind.companion_of().is_some() {
            return Decision::Unresolved(Unresolved::CompanionFollowsOwner);
        }
        match (a.slot(), b.slot()) {
            (Some(x), Some(y)) if x == y => {
                if a.priority.is_none() && b.priority.is_none() {
                    Decision::Close
                } else {
                    Decision::Unresolved(Unresolved::Stacked { opening: a.priority, open: b.priority })
                }
            }
            _ if a.overlaps(b, layout_width) => Decision::Unresolved(Unresolved::Overlap),
            _ => Decision::Keep(KeepReason::Separate),
        }
    }

    /// The decision for every other open panel when `opening` opens (the opening panel itself is skipped).
    pub fn decide(&self, opening: PanelKind, open: &[OpenPanel], layout_width: f32) -> Vec<(PanelKind, Decision)> {
        open.iter().filter(|o| o.kind != opening).map(|o| (o.kind, self.decide_one(opening, *o, layout_width))).collect()
    }

    /// Only the panels to close.
    pub fn to_close(&self, opening: PanelKind, open: &[OpenPanel], layout_width: f32) -> Vec<PanelKind> {
        self.decide(opening, open, layout_width).into_iter().filter(|(_, d)| *d == Decision::Close).map(|(k, _)| k).collect()
    }
}

#[cfg(test)]
mod tests;
