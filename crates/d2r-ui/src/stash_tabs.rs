//! panels: the Expansion stash's Shared / Gems / Materials / Runes tabs from the installed HD layout, gated by
//! a server capability. The stash panel (`stash_panel`) keeps the Personal grid; this module adds the tab choice,
//! the tab background, the shared-page navigation and the advanced stash slots.
//!
//! SOURCE (installed `bankexpansionlayouthd.json`, frozen host 3.3.93847, read locally from the CASC storage):
//! - root `backgroundFile` [`PANEL\Stash\StashPanel_BG_Personal`, `_Shared`, `AdditionalStash\PANEL_AdditionalStash_Gems`,
//!   `_Consumables`, `_Runes`], one per `BankTabs` tab (`textStrings` `@personal` `@shared` `@gems` `@materials`
//!   `@runes`, `onSwitchTabMessage` `BankPanelMessage:SelectTab`);
//! - `basicstash_container` / `SharedStashTabContainer` / `StashNavigation` (369, 1211) 420 x 93:
//!   - `StashLeftArrow` (29, 13) 64 x 64 `PANEL\Stash\Stash_LeftArrow`, frames normal 0 / hovered 1 / pressed 2 /
//!     disabled 3, `BankPanelMessage:SharedStashLeft`; `StashRightArrow` (327, 13) the same with `_RightArrow`;
//!   - `CurrentSharedStashText` (95, 13) 230 x 64, `@SharedStashPage` (enUS "Page %u / %u"), `$PanelTitleColor`,
//!     `$MediumFontSize`, centred, `$DefaultDropShadow`;
//! - `advancedstash_gems` (35), `advancedstash_materials` (23), `advancedstash_runes` (33): `AdvancedStashSlotWidget`
//!   children with a `rect` (98 x 98, some materials 98 x 196) and an `itemCode`;
//! - `advancedstash_horadriccube`: `horadriccube_grid` (431, 784) 3 x 4, `convert` (520, 1239,
//!   `PANEL\Horadric_Cube\TransmuteButton`), `horadriccube_cover` (432, 786), `withdraw_button` (398, 1381).
//!
//! HOST POLICY (the connected client's `server_caps` note): a legacy 1.14d server has none of these. The tabs
//! are drawn disabled (the installed `disabledFrames`) and cannot be chosen until the host passes a capability
//! ([`StashCaps`]); without it nothing here is drawn and the Personal grid stays as before.
//!
//! HYPOTHESIS (reference captures 20 to 23, not table values):
//! - a chosen tab replaces the panel background with its `backgroundFile` entry and hides the Personal grid;
//! - an advanced slot draws its item picture centred, dimmed when the count is 0, and the count at the bottom
//!   right in white (Exocet [`COUNT_POINTS`], placed by [`COUNT_INSET`]; size and placement measured on ref 21
//!   (approved): the layout names no count style);
//! - the Gems, Materials and Runes tabs show the Horadric Cube area with its transmute button (captures 21 to 23);
//!   `horadriccube_cover` covers the cube grid while the player has no Horadric Cube ([`StashCaps::cube`]; capture 21
//!   shows the open grid with a cube in the inventory, capture 18);
//! - the Shared tab's gold box shows the shared stash's own gold (capture 20, [`StashCaps::shared_gold`]).
//!
//! UNRESOLVED (not drawn): `PreviousSeasonToggleDisplay`, the
//! tab notification (`tabNotificationDurationSeconds`), slot tooltips.

use serde_json::Value;

use crate::draw::Rect;
use crate::inventory_layout::{ImageLayout, PanelTransform};
use crate::jsonc::{self, LRect, Profile};
use crate::style::style_of;
use crate::text::{HAlign, Style, VAlign};
use crate::ui::{id, Frames, Ui};

/// The advanced slot count's point size: the installed profile's `$MediumFontSize` (26). The layout names no count
/// style; measured on ref 21 (approved): a "2" is 19 px tall in a 91 px slot interior, 20 units drawn at 26 points.
pub const COUNT_POINTS: f32 = 26.;
/// The count's right and bottom inset from the slot rect, in layout units. Measured on ref 21 (approved): the
/// digits end flush with the slot interior's right edge and 2 px above its bottom edge.
pub const COUNT_INSET: [f32; 2] = [0., -1.];

pub const PERSONAL: usize = 0;
pub const SHARED: usize = 1;
/// The advanced tabs in `BankTabs` order and their widget names.
pub const ADVANCED: [(usize, &str); 3] = [(2, "advancedstash_gems"), (3, "advancedstash_materials"), (4, "advancedstash_runes")];

/// A `ButtonWidget` with its four frames.
#[derive(Clone, Debug)]
pub struct Arrow {
    pub rect: LRect,
    pub sheet: String,
    pub frames: Frames,
}

/// One `AdvancedStashSlotWidget`.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub code: String,
    pub rect: LRect,
}

/// The installed extra tab widgets (module note), in the stash panel's layout units.
#[derive(Clone, Debug)]
pub struct StashTabsLayout {
    /// `backgroundFile`, one per tab
    pub backgrounds: Vec<String>,
    /// `StashNavigation` origin
    pub nav_at: [f32; 2],
    pub left: Option<Arrow>,
    pub right: Option<Arrow>,
    pub page_text: Option<(LRect, String, Style)>,
    /// slots of tabs 2, 3, 4
    pub slots: [Vec<Slot>; 3],
    pub cube_grid: Option<([f32; 2], [u8; 2])>,
    pub cube_cover: Option<ImageLayout>,
    pub convert: Option<ImageLayout>,
}

fn arrow(f: &Value) -> Option<Arrow> {
    let n = |k: &str, d: f32| jsonc::num(f.get(k)).unwrap_or(d) as u32;
    Some(Arrow {
        rect: jsonc::rect_of(f.get("rect")),
        sheet: f.get("filename")?.as_str()?.to_string(),
        frames: Frames { normal: n("normalFrame", 0.), hovered: n("hoveredFrame", 1.), pressed: n("pressedFrame", 2.), disabled: n("disabledFrame", 3.) },
    })
}

fn image(f: Option<Value>) -> Option<ImageLayout> {
    let f = f?;
    Some(ImageLayout { at: jsonc::xy_of(f.get("rect")), sheet: f.get("filename")?.as_str()?.to_string(), frame: jsonc::num(f.get("frame")).unwrap_or(0.) as u32 })
}

impl StashTabsLayout {
    /// Reads the merged Expansion bank tree (`stash_panel::StashLayout::load`'s tree).
    pub fn from_tree(tree: &Value, profile: &Profile) -> Result<Self, String> {
        let root = profile.resolve(tree.get("fields").unwrap_or(&Value::Null));
        let backgrounds: Vec<String> =
            root.get("backgroundFile").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        if backgrounds.is_empty() {
            return Err("no backgroundFile list (not the Expansion bank layout)".into());
        }
        let f = |name: &str| jsonc::fields(tree, profile, name);
        let nav_at = f("StashNavigation").map(|n| jsonc::xy_of(n.get("rect"))).unwrap_or([0.; 2]);
        let page_text = f("CurrentSharedStashText").map(|t| {
            let style = style_of(t.get("style").unwrap_or(&Value::Null)).align(HAlign::Center, VAlign::Center);
            (jsonc::rect_of(t.get("rect")), t.get("text").and_then(Value::as_str).unwrap_or("").to_string(), style)
        });
        let slots = ADVANCED.map(|(_, name)| {
            jsonc::find(tree, name)
                .and_then(|w| w.get("children"))
                .and_then(Value::as_array)
                .map(|kids| {
                    kids.iter()
                        .filter(|k| k.get("type").and_then(Value::as_str) == Some("AdvancedStashSlotWidget"))
                        .filter_map(|k| {
                            let kf = profile.resolve(k.get("fields")?);
                            Some(Slot { code: kf.get("itemCode")?.as_str()?.to_string(), rect: jsonc::rect_of(kf.get("rect")) })
                        })
                        .collect()
                })
                .unwrap_or_default()
        });
        let cube_grid = f("horadriccube_grid").map(|g| {
            let c = jsonc::xy_of(g.get("cellCount"));
            (jsonc::xy_of(g.get("rect")), [c[0] as u8, c[1] as u8])
        });
        Ok(StashTabsLayout {
            backgrounds,
            nav_at,
            left: f("StashLeftArrow").as_ref().and_then(arrow),
            right: f("StashRightArrow").as_ref().and_then(arrow),
            page_text,
            slots,
            cube_grid,
            cube_cover: image(f("horadriccube_cover")),
            convert: image(f("convert")),
        })
    }

    pub fn slots(&self, tab: usize) -> &[Slot] {
        ADVANCED.iter().position(|(t, _)| *t == tab).map_or(&[], |i| &self.slots[i])
    }

    /// Returns the advanced tab index (Gems 2, Materials 3, Runes 4) owning `code`, ignoring ASCII case and padding.
    pub fn tab_for_code(&self, code: &str) -> Option<usize> {
        let code = code.trim();
        if code.is_empty() {
            return None;
        }
        ADVANCED.iter().enumerate().find_map(|(i, &(tab, _))| {
            self.slots[i].iter().any(|slot| slot.code.trim().eq_ignore_ascii_case(code)).then_some(tab)
        })
    }
}

/// True when `tab` is one of the stackable Gems / Materials / Runes tabs.
pub fn is_advanced_tab(tab: usize) -> bool {
    matches!(tab, 2..=4)
}

/// Compact stack count label for an advanced stash slot (`0` draws nothing; `1..=9_999` draws exact digits;
/// larger stacks abbreviate to `Nk` / `NM` so digits fit inside the 98-unit slot cell).
pub fn format_stack_count(count: u32) -> Option<String> {
    match count {
        0 => None,
        1..=9_999 => Some(count.to_string()),
        10_000..=999_999 => Some(format!("{}k", count / 1_000)),
        _ => Some(format!("{}M", count / 1_000_000)),
    }
}

/// One advanced stash entry the host confirmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdvancedCount {
    pub code: String,
    pub count: u32,
    /// The item picture's layout sprite (`items/...`), resolved by the host.
    pub icon: Option<String>,
}

/// What the host's server supports (module HOST POLICY); the default (1.14d) supports nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StashCaps {
    /// Shared pages; 0: no Shared tab.
    pub shared_pages: u8,
    /// Advanced stash counts; None: no Gems / Materials / Runes tabs.
    pub advanced: Option<Vec<AdvancedCount>>,
    /// The shared stash's gold as the server confirms it; None: not drawn.
    pub shared_gold: Option<u32>,
    /// The player has a Horadric Cube (the cube area shows its grid, not `horadriccube_cover`).
    pub cube: bool,
}

impl StashCaps {
    pub fn tab_enabled(&self, tab: usize) -> bool {
        match tab {
            PERSONAL => true,
            SHARED => self.shared_pages > 0,
            2..=4 => self.advanced.is_some(),
            _ => false,
        }
    }
}

/// A left click on an installed advanced slot. The host resolves the operation against confirmed state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdvancedClick {
    pub tab: usize,
    pub code: String,
    pub ctrl: bool,
    pub shift: bool,
}

/// A request from the extra tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabsEvent {
    SelectTab(usize),
    /// Shared page (0-based) chosen with the arrows.
    SharedPage(u8),
}

/// The stash panel's tab state (kept by `StashPanel`).
#[derive(Clone, Debug, Default)]
pub struct StashTabs {
    caps: StashCaps,
    tab: usize,
    page: u8,
    layout: Option<Result<StashTabsLayout, String>>,
}

impl StashTabs {
    /// The host's capabilities for this frame (a tab that lost its capability falls back to Personal).
    pub fn set_caps(&mut self, caps: StashCaps) {
        if !caps.tab_enabled(self.tab) {
            self.tab = PERSONAL;
        }
        if caps.shared_pages == 0 || self.page >= caps.shared_pages {
            self.page = 0;
        }
        self.caps = caps;
    }

    /// Installed advanced slots include materials the player has never deposited.
    pub fn has_material_slot(&self, code: &str) -> bool {
        let code = code.trim();
        self.caps.advanced.is_some()
            && !code.is_empty()
            && matches!(&self.layout, Some(Ok(layout)) if layout.tab_for_code(code).is_some())
    }

    /// Confirmed count stored in an advanced stash slot for `code` (case-insensitive, trimmed).
    pub fn slot_count(&self, code: &str) -> u32 {
        let code = code.trim();
        if code.is_empty() {
            return 0;
        }
        self.caps
            .advanced
            .as_deref()
            .and_then(|counts| counts.iter().find(|c| c.code.trim().eq_ignore_ascii_case(code)))
            .map_or(0, |entry| entry.count)
    }

    /// Filters slots of an advanced tab (`2..=4`) by optional substring `query` and `non_empty_only`.
    /// Returns `(item_code, count)` pairs in layout order; empty outside enabled advanced tabs.
    pub fn filter_slots(&self, tab: usize, query: &str, non_empty_only: bool) -> Vec<(String, u32)> {
        if !self.caps.tab_enabled(tab) || !is_advanced_tab(tab) {
            return Vec::new();
        }
        let Some(Ok(layout)) = self.layout.as_ref() else {
            return Vec::new();
        };
        let needle = query.trim().to_ascii_lowercase();
        layout
            .slots(tab)
            .iter()
            .filter_map(|slot| {
                let count = self.slot_count(&slot.code);
                if non_empty_only && count == 0 {
                    return None;
                }
                if !needle.is_empty() && !slot.code.to_ascii_lowercase().contains(&needle) {
                    return None;
                }
                Some((slot.code.clone(), count))
            })
            .collect()
    }

    pub fn tab(&self) -> usize {
        self.tab
    }

    /// The remembered Shared page only belongs to the Shared tab.
    pub(crate) fn target(&self) -> (usize, u8) {
        (self.tab, if self.tab == SHARED { self.page } else { 0 })
    }

    pub fn page(&self) -> u8 {
        self.page
    }

    /// The gold box of the chosen extra tab: the shared stash's confirmed gold on Shared, none elsewhere.
    pub fn gold(&self) -> Option<u32> {
        (self.tab == SHARED).then_some(self.caps.shared_gold).flatten()
    }

    /// Choose a tab (refused without its capability).
    pub fn select(&mut self, tab: usize) -> bool {
        let ok = self.caps.tab_enabled(tab);
        if ok {
            self.tab = tab;
        }
        ok
    }

    pub fn set_page(&mut self, page: u8) {
        if page < self.caps.shared_pages {
            self.page = page;
        }
    }

    /// The tab's state: the chosen tab active; a tab without its capability disabled where the layout allows it.
    pub fn state(&self, tabs: &crate::stash_panel::TabBarLayout, index: usize) -> crate::stash_panel::TabState {
        use crate::stash_panel::TabState;
        if index == self.tab {
            TabState::Active
        } else if !self.caps.tab_enabled(index) && tabs.disabled_frames.get(index).is_some_and(|&f| f >= 0) {
            TabState::Disabled
        } else {
            TabState::Inactive
        }
    }

    /// A tab click (`area` in output pixels).
    pub fn click(&mut self, ui: &mut Ui<'_>, index: usize, area: Rect) -> Option<TabsEvent> {
        let enabled = self.caps.tab_enabled(index);
        let hit = ui.interact(id(&["stash", "tab", &index.to_string()]), area, enabled);
        (hit.clicked && enabled && index != self.tab && self.select(index)).then_some(TabsEvent::SelectTab(index))
    }

    /// The background of the chosen tab, at the panel background's place.
    pub fn background(&self, base: Option<&ImageLayout>) -> Option<ImageLayout> {
        let base = base?;
        let file = self.layout.as_ref().and_then(|l| l.as_ref().ok()).and_then(|l| l.backgrounds.get(self.tab));
        Some(match (self.tab, file) {
            (PERSONAL, _) | (_, None) => base.clone(),
            (_, Some(f)) => ImageLayout { sheet: f.clone(), ..base.clone() },
        })
    }

    /// Clear cached tab layout so live Large Font Mode reloads Shared Stash text styles.
    pub fn reload_layout(&mut self) {
        self.layout = None;
    }

    /// Read the extra widgets once (Expansion only; called by the stash panel with its merged tree).
    pub fn load(&mut self, tree: impl FnOnce() -> Value, profile: &Profile) {
        if self.layout.is_none() {
            let l = StashTabsLayout::from_tree(&tree(), profile);
            if let Err(e) = &l {
                eprintln!("stash tabs: {e}; the extra tabs stay disabled");
            }
            self.layout = Some(l);
        }
    }

    /// Draws the chosen extra tab (nothing on Personal). Returns true when the Personal grid must not be drawn.
    pub fn draw(&mut self, ui: &mut Ui<'_>, transform: PanelTransform) -> (bool, Option<TabsEvent>) {
        (self.tab != PERSONAL, self.draw_slots(ui, transform, None).0)
    }

    pub(crate) fn draw_slots(
        &mut self, ui: &mut Ui<'_>, transform: PanelTransform, modifiers: Option<(bool, bool)>,
    ) -> (Option<TabsEvent>, Option<AdvancedClick>) {
        if self.tab == PERSONAL {
            return (None, None);
        }
        let Some(Ok(l)) = self.layout.as_ref() else { return (None, None) };
        let l = l.clone();
        let mut event = None;
        if self.tab == SHARED {
            let n = self.caps.shared_pages;
            let at = |r: LRect| transform.rect(LRect { x: l.nav_at[0] + r.x, y: l.nav_at[1] + r.y, ..r });
            for (arrow, dir) in [(&l.left, -1i16), (&l.right, 1)] {
                let Some(a) = arrow else { continue };
                let next = i16::from(self.page) + dir;
                let enabled = next >= 0 && next < i16::from(n);
                let r = at(a.rect);
                let label_style = Style::new(crate::assets::Face::Exocet, 1., [0.; 4]);
                if ui.button(&format!("stash/shared/{dir}"), &a.sheet, a.frames, [r.x, r.y], "", &label_style, enabled, false, None).clicked && enabled {
                    self.page = next as u8;
                    event = Some(TabsEvent::SharedPage(self.page));
                }
            }
            if let Some((r, key, style)) = &l.page_text {
                let shown = format_pages(&ui.assets.text(key), u32::from(self.page) + 1, u32::from(n));
                ui.text(&shown, style, at(*r));
            }
            return (event, None);
        }
        let counts = self.caps.advanced.clone().unwrap_or_default();
        let count_style = Style::new(crate::assets::Face::Exocet, COUNT_POINTS, crate::style::WHITE).align(HAlign::Right, VAlign::Bottom);
        let mut click = None;
        for slot in l.slots(self.tab) {
            let area = transform.rect(slot.rect);
            if let Some((ctrl, shift)) = modifiers {
                let widget = id(&["stash", "advanced", &self.tab.to_string(), &slot.code]);
                if ui.interact(widget, area, true).clicked {
                    click = Some(AdvancedClick { tab: self.tab, code: slot.code.clone(), ctrl, shift });
                }
            }
            let entry = counts.iter().find(|c| c.code.trim().eq_ignore_ascii_case(slot.code.trim()));
            let count = entry.map_or(0, |e| e.count);
            if let Some(sheet) = entry.and_then(|e| e.icon.as_deref()).and_then(|name| ui.sheet(name)) {
                let size = [ui.px(sheet.frame_w as f32), ui.px(sheet.h as f32)];
                let at = [area.x + (area.w - size[0]) * 0.5, area.y + (area.h - size[1]) * 0.5];
                let tint = if count == 0 { [0.35, 0.35, 0.35, 0.6] } else { [1.; 4] };
                ui.image_in(&sheet, 0, Rect::new(at[0], at[1], size[0], size[1]), tint);
            }
            if let Some(label) = format_stack_count(count) {
                let inset = [ui.px(COUNT_INSET[0]), ui.px(COUNT_INSET[1])];
                ui.text(&label, &count_style, Rect::new(area.x, area.y, area.w - inset[0], area.h - inset[1]));
            }
        }
        // The cube area on every advanced tab (captures 21 and 22).
        if let Some(c) = l.cube_cover.as_ref().filter(|_| !self.caps.cube) {
            let p = transform.point(c.at);
            ui.image(&c.sheet, c.frame, p, [1.; 4]);
        }
        if let Some(c) = &l.convert {
            let p = transform.point(c.at);
            ui.image(&c.sheet, c.frame, p, [1.; 4]);
        }
        (event, click)
    }
}

/// Reasons an item cannot be placed into a Shared Stash tab
/// (D2R rules: Horadric Cube stays Personal-only; at most one of each unique charm per Shared tab).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedStashItemRefusal {
    HoradricCube,
    DuplicateUniqueCharm,
}

/// Checks whether an item (`base_code`, `is_unique`) may be placed into a
/// Shared Stash tab already containing `existing_unique_charm_codes`.
pub fn shared_stash_item_allowed(
    base_code: Option<&str>,
    is_unique: bool,
    existing_unique_charm_codes: &[&str],
) -> Result<(), SharedStashItemRefusal> {
    let Some(code) = base_code.map(str::trim) else { return Ok(()) };
    if code.eq_ignore_ascii_case("box") {
        return Err(SharedStashItemRefusal::HoradricCube);
    }
    if is_unique
        && matches!(code.to_ascii_lowercase().as_str(), "cm1" | "cm2" | "cm3")
        && existing_unique_charm_codes.iter().any(|c| c.trim().eq_ignore_ascii_case(code))
    {
        return Err(SharedStashItemRefusal::DuplicateUniqueCharm);
    }
    Ok(())
}

/// `%u` placeholders filled in order (the installed `SharedStashPage` "Page %u / %u").
pub fn format_pages(template: &str, page: u32, pages: u32) -> String {
    let mut out = String::new();
    let mut values = [page, pages].into_iter();
    let mut rest = template;
    while let Some(i) = rest.find("%u") {
        out.push_str(&rest[..i]);
        out.push_str(&values.next().map(|v| v.to_string()).unwrap_or_default());
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests;
