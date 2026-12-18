//! The expanded (popped) lower-bar belt: the rows above the HUD's bottom belt row, drawn from the installed HD layout
//! and the original belt slot artwork. Shared by the offline host and the live client; the product owns every item.
//!
//! - Layout (SOURCE installed `hudpanelhd.json`, host 3.3.93847): `HUDPanel` anchor + rect; `BeltPopupArrow`
//!   (`PANEL/HUD_02/Belt_UpArrow`, rect 1695, 253); `Belt` BeltWidget (rect 1704, 278; `poppedRowFilename`
//!   `PANEL/HUD_02/belt_popped_row`; `poppedCapFilename` `PANEL/HUD_02/belt_popped_cap`; `cellOffsetInRow` 12, 6;
//!   `itemOffsetInCell` 1, 1; `cellPadding` 27, 15; `cellSize` `$ItemCellSize` from the profile).
//! - Artwork sizes (STATIC, installed sprites): `belt_popped_row` 493 x 113, `belt_popped_cap` 514 x 16,
//!   `Belt_UpArrow` 514 x 28. One popped row is `cellSize.y + cellPadding.y` = 98 + 15 = 113 high, and four cells
//!   (`cellOffsetInRow.x` 12 + 4 x 98 + 3 x 27 = 485) fit the 493 wide row.
//! - Belt size (SOURCE D2MOO 2eef3a65, legacy code reconstruction; D2R parity is a hypothesis):
//!   `INVENTORY_GetFreeBeltSlot` (D2Inventory.cpp 1785) takes the equipped belt's armor.txt `belt` column as the
//!   belts.txt row (`UNITS_GetBeltType`, Units.cpp 2240) and belt type 2 (`default`, 4 boxes) without a belt; slot ids
//!   run column + 4 x row (`nId += 4`). Only the 640x480 block of belts.txt is read (`DATATBLS_GetBeltsTxtRecord`
//!   with `bHigherRes` 0; the block ends at the `Expansion` marker row).
//! - Installed belts.txt `numboxes`: belt 12, sash 8, default 4, girdle 16, light belt 8, heavy belt 12, uber belt 16.
//! - Known original limitations kept here: only the bottom row (slots 0..3) has hotkeys (`CfgBelt1`..`CfgBelt4`, see
//!   [`hotkey_slot`]); a belt never has more than 4 columns; slots at or beyond the belt's box count are not shown;
//!   only beltable items (itemtypes `Beltable`) and 1 x 1 items go into the belt, which the product checks
//!   (`INVENTORY_PlaceItemInBeltSlot`, D2Inventory.cpp 1739); using an item and the shift of the column above it are
//!   server work (`INVENTORY_GetUseableItemFromBeltSlot`, 1884). This panel never moves an item.
//! - The bottom row and the arrow stay drawn by the lower HUD (`playtest_hud::lower`); this panel draws rows 1.. only.
//!   The arrow click (`HudEvents::belt_arrow`) and the `CfgBeltShow` command call [`BeltPanel::toggle`].
//! - STATIC (installed art compared pixel by pixel, host 3.3.93847; test
//!   `installed_popped_art_repeats_the_hud_row_and_the_arrow_rim`):
//!   - `belt_popped_row` is the HUD's own bottom belt row: it equals the `Overlay` art (`PANEL/HUD_02/front_panel`,
//!     rect x 34) at layout (1705, 278), mean RGB difference 0.4 over 55 709 opaque pixels (about 6 one pixel to
//!     either side, about 7 one pixel lower). The row stacks without overlap: every pixel row is opaque, 113 high.
//!   - `belt_popped_cap` is the arrow's rim without the arrow: its rows 0..15 equal `Belt_UpArrow` rows 12..27 at the
//!     same x (difference 0.0 over 2 930 opaque pixels, the centre 100 columns with the tip left out), i.e. the arrow
//!     is the cap plus a 12 pixel tip above it.
//! - Geometry (HYPOTHESIS for the engine's placement; no retail capture of the open belt was found, internet image
//!   search 2026-11-27):
//!   - popped row k (1 = the row above the bottom row) is drawn at the Belt rect moved up by k x 113 layout units, so
//!     each popped row repeats the bottom row's art one row higher. Its cells use `cellOffsetInRow` /
//!     `itemOffsetInCell` inside the row like the bottom row.
//!   - the cap (corrected 2026-11-27, was "right above the top row", which left the rim floating 3 units over the
//!     top row's frame): it rests on the top popped row the way the layout rests the arrow on the bottom row. The
//!     layout puts the arrow at `BeltPopupArrow.y - Belt.y` = -25 with its 28 rows, so its rim ends 3 units below the
//!     row's top edge; the cap, which is the arrow's lower 16 rows, is drawn at the arrow's x with its bottom at the
//!     same 3 units below the top popped row's top edge (top row y - 13 with the installed values,
//!     [`BeltLayout::cap_origin`]). With one row it coincides with the arrow's rim.
//!   - MEASURED (retail, closed belt only): in 4K retail screenshots (supplied
//!     downscaled to 2000 px, 1 layout unit = 0.52 px) the HUD bottom row matches `belt_popped_row` and `Belt_UpArrow`
//!     sits at (-10.1, -25.0 +- 0.5) layout units from it, the installed layout's (1695, 253) against the row art at
//!     (1705, 278). The rim-on-row relation the cap rule copies therefore holds as drawn by retail. No supplied image or
//!     clip shows the belt open, so the cap and popped-row placement stay a HYPOTHESIS.
//! - Game mode: the belt geometry has no Classic / Expansion switch. `hudpanelhd.json` has no mode keys (unlike the
//!   inventory and stash layouts), and both belts.txt blocks carry the same `numboxes` (STATIC installed files);
//!   armor.txt maps every exceptional and elite belt to type 6 (`uber belt`, 16 boxes). The Shift hireling use is an
//!   Expansion server rule (`belt_input` module note), not geometry.
//! - Keys: `CfgBelt1`..`CfgBelt4` use the bottom row and `CfgBeltShow` toggles; the defaults 1..4 and `~` come from
//!   public D2R control guides (gamenguides.com, magicgameworld.com; community documentation) and are bound in the
//!   client's `belt_input`.
//! - UNRESOLVED, not done (needs a live view of the retail game):
//!   - whether the arrow stays drawn while the belt is open. This panel draws over it, so only its end knobs stay
//!     visible at the joint of the bottom row and row 1 (they sit there in the closed state too);
//!   - the popped row's x: the layout Belt rect (1704, used) or the bottom row's art position (1705, one unit right);
//!     and the cap's 13 units above the top row's top edge. Deciding these needs an open-belt capture at native 4K
//!     as a lossless PNG (one unit is one pixel there); the downscaled captures cannot resolve one unit;
//!   - any automatic opening or closing (on hovering a bottom-row slot, as a community wiki snippet in an internet
//!     search claimed for the classic game but no page that could be read confirmed, on pick-up, on opening another
//!     panel), hover highlight and tooltips, item quantity text, hotkey labels on the popped rows (the lower HUD
//!     draws `HotkeyLabelTemplate` on the bottom row only);
//!   - the controller layout (`controller/hudpanelhd.json` BeltWidget rect 1591, 263, `cellPadding` 32, 15, no popped
//!     sprites named).

use serde_json::Value;

use crate::assets::Sheet;
use crate::draw::Rect;
use crate::jsonc::{self, Profile};
use crate::ui::{Ui, id};

/// Installed HUD layout holding `HUDPanel`, `BeltPopupArrow` and `Belt`.
pub const HUD_PANEL: &str = "hudpanelhd.json";
/// Belt columns (SOURCE slot id = column + 4 x row).
pub const COLUMNS: u8 = 4;
/// belts.txt row used without an equipped belt (SOURCE `nBeltType = 2`).
pub const NO_BELT_TYPE: usize = 2;

/// The 640x480 block of the installed belts.txt (`numboxes` per belt type).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BeltTable {
    boxes: Vec<u8>,
}

impl BeltTable {
    /// Reads `name` / `numboxes` until the `Expansion` marker row (start of the 800x600 block).
    pub fn parse(belts_txt: &str) -> Result<Self, String> {
        let mut lines = belts_txt.lines();
        let head: Vec<&str> = lines.next().ok_or("belts.txt is empty")?.split('\t').collect();
        let col = |n: &str| head.iter().position(|h| h.trim().eq_ignore_ascii_case(n)).ok_or(format!("belts.txt has no `{n}` column"));
        let (name, numboxes) = (col("name")?, col("numboxes")?);
        let mut boxes = Vec::new();
        for line in lines {
            let cells: Vec<&str> = line.split('\t').collect();
            let cell = |i: usize| cells.get(i).map_or("", |s| s.trim());
            if cell(name).eq_ignore_ascii_case("expansion") {
                break;
            }
            if cell(name).is_empty() {
                continue;
            }
            boxes.push(cell(numboxes).parse::<u8>().map_err(|e| format!("belts.txt `{}` numboxes: {e}", cell(name)))?);
        }
        Ok(BeltTable { boxes })
    }

    /// Box count of a belt type (`None` = no belt equipped); 0 for an unknown row.
    pub fn boxes(&self, belt_type: Option<usize>) -> u8 {
        self.boxes.get(belt_type.unwrap_or(NO_BELT_TYPE)).copied().unwrap_or(0)
    }

    /// Rows of a belt type: `numboxes / 4` (the bottom row included).
    pub fn rows(&self, belt_type: Option<usize>) -> u8 {
        self.boxes(belt_type) / COLUMNS
    }
}

/// armor.txt `belt` column of the item `code` (the belts.txt row of an equipped belt); `None` for an unknown code
/// or an empty cell.
pub fn belt_type_of(armor_txt: &str, code: &str) -> Option<usize> {
    let mut lines = armor_txt.lines();
    let head: Vec<&str> = lines.next()?.split('\t').collect();
    let col = |n: &str| head.iter().position(|h| h.trim() == n);
    let (c, b) = (col("code")?, col("belt")?);
    lines.map(|l| l.split('\t').collect::<Vec<_>>()).find(|r| r.get(c).is_some_and(|v| v.trim() == code))?.get(b)?.trim().parse().ok()
}

/// The belt slot a `CfgBelt1`..`CfgBelt4` hotkey uses (index 0..3): the bottom row only.
pub fn hotkey_slot(index: u8) -> Option<u8> {
    (index < COLUMNS).then_some(index)
}

/// Column and row of a slot id (row 0 = the bottom row on the HUD).
pub fn slot_cell(slot: u8) -> (u8, u8) {
    (slot % COLUMNS, slot / COLUMNS)
}

/// One published belt item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeltItem<'a> {
    pub id: u32,
    /// SOURCE slot id: column + 4 x row
    pub slot: u8,
    /// HD inventory sprite as a layout sprite name (`inventory::icon_sheet` of the d2r-assets item catalog path)
    pub icon: Option<&'a str>,
    pub label: &'a str,
}

/// One frame's published belt state (from the server).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeltState<'a> {
    /// box count of the equipped belt type ([`BeltTable::boxes`]); `None` = not known, nothing above row 0 is drawn
    pub boxes: Option<u8>,
    pub items: &'a [BeltItem<'a>],
}

impl BeltState<'_> {
    /// Rows the panel shows (the bottom row included).
    pub fn rows(&self) -> u8 {
        self.boxes.map_or(1, |b| (b / COLUMNS).max(1))
    }
    /// The item in `slot`, if the slot exists on this belt.
    pub fn item(&self, slot: u8) -> Option<&BeltItem<'_>> {
        (slot < self.rows() * COLUMNS).then(|| self.items.iter().find(|i| i.slot == slot)).flatten()
    }
}

/// What the panel asks the product to do. Nothing here has changed any item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeltEvent {
    /// A popped belt cell was clicked: the product picks the item up or places the cursor item (it checks beltable,
    /// 1 x 1 and the box count).
    Cell { slot: u8, item_id: Option<u32> },
    /// A `CfgBelt1`..`CfgBelt4` hotkey: the product uses the item in this bottom-row slot.
    Use { slot: u8, item_id: u32 },
}

/// Belt widget values in layout units (relative to the `HUDPanel` origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeltLayout {
    pub anchor: [f32; 2],
    /// `HUDPanel` rect origin
    pub panel: [f32; 2],
    pub arrow: [f32; 2],
    pub belt: [f32; 2],
    pub cell_offset: [f32; 2],
    pub item_offset: [f32; 2],
    pub cell_padding: [f32; 2],
    pub cell_size: [f32; 2],
}

fn xy(f: &Value, key: &str) -> [f32; 2] {
    jsonc::xy_of(f.get(key))
}

fn rect_xy(f: &Value) -> [f32; 2] {
    let r = jsonc::rect_of(f.get("rect"));
    [r.x, r.y]
}

impl BeltLayout {
    /// Cached `BeltLayout` from `Assets` (`D2R_UI_HUD_CACHE=0`: resolve per call).
    pub fn cached_from_assets(assets: &crate::assets::Assets) -> Option<Self> {
        if crate::playtest_hud::ui_hud_cache_on() {
            return crate::playtest_hud::LowerHudCache::get(assets).belt.as_ref().map(|(b, _)| *b);
        }
        Self::from_layout(&assets.layout(HUD_PANEL), &assets.profile)
    }

    /// From the installed HUD layout; `None` without `HUDPanel`, `Belt` or a resolved `cellSize`.
    pub fn from_layout(hud: &Value, profile: &Profile) -> Option<Self> {
        let panel = jsonc::fields(hud, profile, "HUDPanel")?;
        let belt = jsonc::fields(hud, profile, "Belt")?;
        let arrow = jsonc::fields(hud, profile, "BeltPopupArrow").unwrap_or(Value::Null);
        let cell_size = xy(&belt, "cellSize");
        if cell_size[0] <= 0. || cell_size[1] <= 0. {
            return None;
        }
        Some(BeltLayout {
            anchor: xy(&panel, "anchor"),
            panel: rect_xy(&panel),
            arrow: rect_xy(&arrow),
            belt: rect_xy(&belt),
            cell_offset: xy(&belt, "cellOffsetInRow"),
            item_offset: xy(&belt, "itemOffsetInCell"),
            cell_padding: xy(&belt, "cellPadding"),
            cell_size,
        })
    }

    /// Height of one popped row: `cellSize.y + cellPadding.y`.
    pub fn row_pitch(&self) -> f32 {
        self.cell_size[1] + self.cell_padding[1]
    }

    /// HYPOTHESIS: top-left of row `row` (0 = the HUD's bottom row) relative to the panel origin.
    pub fn row_origin(&self, row: u8) -> [f32; 2] {
        [self.belt[0], self.belt[1] - f32::from(row) * self.row_pitch()]
    }

    /// Cell rect of a slot relative to the panel origin (layout units).
    pub fn cell(&self, slot: u8) -> [f32; 4] {
        let (column, row) = slot_cell(slot);
        let o = self.row_origin(row);
        let x = o[0] + self.cell_offset[0] + f32::from(column) * (self.cell_size[0] + self.cell_padding[0]);
        [x, o[1] + self.cell_offset[1], self.cell_size[0], self.cell_size[1]]
    }

    /// Screen rectangle used for drawing and hitting both the HUD row and popped rows.
    pub fn cell_rect(&self, ui: &Ui<'_>, slot: u8) -> Rect {
        let o = origin(ui, self);
        let [x, y, w, h] = self.cell(slot);
        Rect::new(o[0] + ui.px(x), o[1] + ui.px(y), ui.px(w), ui.px(h))
    }

    /// The installed in-cell offset, with the original sprite frame's native extent.
    pub(crate) fn item_rect(&self, ui: &Ui<'_>, cell: Rect, sheet: &Sheet) -> Rect {
        Rect::new(
            cell.x + ui.px(self.item_offset[0]), cell.y + ui.px(self.item_offset[1]),
            ui.px(sheet.frame_w as f32), ui.px(sheet.h as f32),
        )
    }

    /// HYPOTHESIS (module note): top-left of the cap above `rows` belt rows. The cap rests on the top row as the
    /// arrow rests on the bottom row: at the arrow's x, its bottom edge where the arrow's bottom edge would be with
    /// the arrow moved up to the top row (`arrow_h` / `cap_h` = arrow and cap sprite heights, layout units).
    pub fn cap_origin(&self, rows: u8, arrow_h: f32, cap_h: f32) -> [f32; 2] {
        let arrow_bottom = self.arrow[1] + arrow_h - self.belt[1];
        [self.arrow[0], self.row_origin(rows.saturating_sub(1))[1] + arrow_bottom - cap_h]
    }
}

/// Local open state of the popped belt (UI only; the belt contents come from the server).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BeltPanel {
    pub open: bool,
}

impl BeltPanel {
    /// `BeltPopupArrow` click or the `CfgBeltShow` command.
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// A `CfgBelt1`..`CfgBelt4` press (index 0..3): a use request for the item in that bottom-row slot, open or not.
    pub fn hotkey(&self, state: &BeltState<'_>, index: u8) -> Option<BeltEvent> {
        let slot = hotkey_slot(index)?;
        state.item(slot).map(|i| BeltEvent::Use { slot, item_id: i.id })
    }

    /// Screen rect covered by the open popped rows and cap (for world click routing); `None` while closed or with one
    /// row.
    pub fn bounds(&self, ui: &Ui<'_>, state: &BeltState<'_>) -> Option<Rect> {
        let rows = state.rows();
        if !self.open || rows < 2 {
            return None;
        }
        let hud = ui.assets.layout(HUD_PANEL);
        let l = BeltLayout::from_layout(&hud, &ui.assets.profile)?;
        let row = ui.sheet_px(&popped_file(&hud, &ui.assets.profile, "poppedRowFilename")?);
        let cap = ui.sheet_px(&popped_file(&hud, &ui.assets.profile, "poppedCapFilename")?);
        let arrow = ui.sheet_px(&arrow_file(&hud, &ui.assets.profile)?);
        let o = origin(ui, &l);
        let top = l.cap_origin(rows, arrow[1] / ui.scale, cap[1] / ui.scale);
        let bottom = l.row_origin(1)[1] + row[1] / ui.scale;
        let w = row[0].max(cap[0]);
        let x = o[0] + ui.px(l.belt[0].min(l.arrow[0]));
        Some(Rect::new(x, o[1] + ui.px(top[1]), w, ui.px(bottom - top[1])))
    }

    /// Draws the popped rows (1..rows) and the cap while open; a click on a popped cell is reported.
    pub fn draw(&mut self, ui: &mut Ui<'_>, state: &BeltState<'_>) -> Option<BeltEvent> {
        let rows = state.rows();
        if !self.open || rows < 2 {
            return None;
        }
        let assets = ui.assets;
        let hud = assets.layout(HUD_PANEL);
        let profile = &assets.profile;
        let l = BeltLayout::from_layout(&hud, profile)?;
        let row_sheet = popped_file(&hud, profile, "poppedRowFilename").and_then(|f| ui.sheet(&f));
        let cap_sheet = popped_file(&hud, profile, "poppedCapFilename").and_then(|f| ui.sheet(&f));
        let arrow_sheet = arrow_file(&hud, profile).and_then(|f| ui.sheet(&f));
        let o = origin(ui, &l);
        let scale = ui.scale;
        let at = |p: [f32; 2]| [o[0] + p[0] * scale, o[1] + p[1] * scale];
        let mut event = None;
        for row in 1..rows {
            if let Some(s) = &row_sheet {
                let p = at(l.row_origin(row));
                ui.image_in(s, 0, Rect::new(p[0], p[1], ui.px(s.frame_w as f32), ui.px(s.h as f32)), [1.; 4]);
            }
            for column in 0..COLUMNS {
                let slot = column + row * COLUMNS;
                let cell = l.cell_rect(ui, slot);
                let item = state.item(slot);
                let key = slot.to_string();
                if ui.interact(id(&["belt_panel", key.as_str()]), cell, true).clicked {
                    event = Some(BeltEvent::Cell { slot, item_id: item.map(|i| i.id) });
                }
                if let Some(s) = item.and_then(|i| i.icon).and_then(|n| ui.sheet(n)) {
                    ui.image_in(&s, 0, l.item_rect(ui, cell, &s), [1.; 4]);
                }
            }
        }
        // The cap's place follows the arrow sprite's height (module note); without the arrow there is no cap.
        if let (Some(s), Some(a)) = (&cap_sheet, &arrow_sheet) {
            let p = at(l.cap_origin(rows, a.h as f32, s.h as f32));
            ui.image_in(s, 0, Rect::new(p[0], p[1], ui.px(s.frame_w as f32), ui.px(s.h as f32)), [1.; 4]);
        }
        event
    }
}

/// `HUDPanel` origin in pixels.
fn origin(ui: &Ui<'_>, l: &BeltLayout) -> [f32; 2] {
    ui.anchored(l.anchor, l.panel)
}

fn popped_file(hud: &Value, profile: &Profile, key: &str) -> Option<String> {
    jsonc::fields(hud, profile, "Belt")?.get(key)?.as_str().map(str::to_owned)
}

/// The `BeltPopupArrow` sprite (its height places the cap).
fn arrow_file(hud: &Value, profile: &Profile) -> Option<String> {
    jsonc::fields(hud, profile, "BeltPopupArrow")?.get("filename")?.as_str().map(str::to_owned)
}

/// Lists every sprite sheet referenced by the popped belt panel (`poppedRowFilename`,
/// `poppedCapFilename`, `BeltPopupArrow`) so the host can prefetch them off the main thread.
pub fn sheet_files(assets: &crate::assets::Assets) -> Vec<String> {
    let hud = assets.layout(HUD_PANEL);
    let profile = &assets.profile;
    let mut out: Vec<String> = [
        popped_file(&hud, profile, "poppedRowFilename"),
        popped_file(&hud, profile, "poppedCapFilename"),
        arrow_file(&hud, profile),
    ]
    .into_iter()
    .flatten()
    .filter(|f| !f.is_empty())
    .collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[cfg(test)]
mod tests;
