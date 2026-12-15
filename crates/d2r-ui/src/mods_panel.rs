//! Modular mod manager overlay panel in the dark-gold Diablo II UI style.
//!
//! Pure layout, hit-testing, scroll clamping, and keyboard navigation live in CPU-testable types
//! ([`ModsPanelLayout`], [`ModsPanel`], [`ModsPanelData`]), while [`ModsPanel::draw`] renders
//! onto [`Ui`] using the installed window frame, checkboxes, scrollbars, dividers, buttons, and
//! typography.

use crate::assets::Face;
use crate::draw::Rect;
use crate::style;
use crate::text::{HAlign, Style, VAlign};
use crate::ui::{id, Frames, ScrollParts, Ui, LAYOUT_HEIGHT};

/// Pause menu button message that opens the Mods panel.
pub const OPEN_MESSAGE: &str = "PausePanelMessage:OpenMods";

/// Subtitle notice explaining live hook toggles versus world-reload asset patches.
pub const RELOAD_NOTICE: &str =
    "Asset & table patches apply on next game/world reload; live runtime hooks toggle immediately.";

const WINDOW_W: f32 = 1950.0;
const WINDOW_H: f32 = 1906.0;
const WINDOW_OFFSET: [f32; 2] = [-975.0, -953.0];
const ROW_HEIGHT_LU: f32 = 148.0;
const CHECKBOX_SIZE_LU: f32 = 68.0;
const SCROLLBAR_W_LU: f32 = 42.0;

const CLOSE_BUTTON_SHEET: &str = r"PANEL\closebtn_4x";
const CHECKBOX_SHEET: &str = r"Lobby\CreateGame\CreateGame_AdvancedCheckbox";
const BUTTON_MED_SHEET: &str = r"FrontEnd\HD\Final\FrontEnd_ButtonMed";
const DIVIDER_SHEET: &str = r"PauseMenu\Divider";
const SCROLL_UP_SHEET: &str = r"FrontEnd\HD\Final\FrontEnd_ScrollUpBtn";
const SCROLL_DOWN_SHEET: &str = r"FrontEnd\HD\Final\FrontEnd_ScrollDownBtn";
const SCROLL_THUMB_SHEET: &str = r"FrontEnd\HD\Final\FrontEnd_ScrollIndicator";

// Dark-gold Diablo II palette accents.
const BACKDROP_RGBA: [f32; 4] = [0.0, 0.0, 0.0, 0.72];
const PANE_BG_RGBA: [f32; 4] = [0.055, 0.045, 0.038, 0.90];
const PANE_HEADER_BG_RGBA: [f32; 4] = [0.10, 0.082, 0.058, 0.95];
const PANE_BORDER_RGBA: [f32; 4] = [0.46, 0.36, 0.20, 0.88];
const RULE_GOLD_RGBA: [f32; 4] = [0.52, 0.41, 0.22, 0.72];

const ROW_EVEN_RGBA: [f32; 4] = [0.068, 0.056, 0.048, 0.80];
const ROW_ODD_RGBA: [f32; 4] = [0.092, 0.077, 0.064, 0.80];
const ROW_HOVER_RGBA: [f32; 4] = [0.165, 0.132, 0.082, 0.86];
const ROW_SELECTED_RGBA: [f32; 4] = [0.235, 0.178, 0.088, 0.92];
const ROW_SELECTED_BORDER_RGBA: [f32; 4] = [0.84, 0.67, 0.33, 0.96];

const TEXT_GOLD: [f32; 4] = [0.89, 0.76, 0.49, 1.0];
const TEXT_LIGHT_GOLD: [f32; 4] = [0.98, 0.92, 0.78, 1.0];
const TEXT_PARCHMENT: [f32; 4] = [0.86, 0.82, 0.74, 1.0];
const TEXT_MUTED: [f32; 4] = [0.64, 0.59, 0.52, 1.0];
const TEXT_SUBTITLE: [f32; 4] = [0.78, 0.70, 0.54, 1.0];

const STATUS_ACTIVE: [f32; 4] = [0.36, 0.86, 0.48, 1.0];
const STATUS_DISABLED: [f32; 4] = [0.58, 0.56, 0.54, 1.0];
const STATUS_WARN: [f32; 4] = [0.96, 0.68, 0.24, 1.0];
const STATUS_ERROR: [f32; 4] = [0.96, 0.34, 0.30, 1.0];

const BADGE_DATA_BG: [f32; 4] = [0.27, 0.19, 0.06, 0.96];
const BADGE_DATA_BORDER: [f32; 4] = [0.80, 0.62, 0.24, 1.0];
const BADGE_DATA_TEXT: [f32; 4] = [0.98, 0.88, 0.58, 1.0];

const BADGE_WASM_BG: [f32; 4] = [0.08, 0.16, 0.27, 0.96];
const BADGE_WASM_BORDER: [f32; 4] = [0.36, 0.62, 0.92, 1.0];
const BADGE_WASM_TEXT: [f32; 4] = [0.76, 0.90, 1.0, 1.0];

const BADGE_RUST_BG: [f32; 4] = [0.28, 0.11, 0.08, 0.96];
const BADGE_RUST_BORDER: [f32; 4] = [0.86, 0.44, 0.28, 1.0];
const BADGE_RUST_TEXT: [f32; 4] = [1.0, 0.78, 0.64, 1.0];

const MERGED_BG: [f32; 4] = [0.06, 0.16, 0.12, 0.92];
const MERGED_ACCENT: [f32; 4] = [0.34, 0.82, 0.56, 1.0];
const OVERRIDE_BG: [f32; 4] = [0.24, 0.11, 0.07, 0.92];
const OVERRIDE_ACCENT: [f32; 4] = [0.95, 0.44, 0.26, 1.0];

const DROP_SHADOW: Option<([f32; 4], [f32; 2])> = Some(([0.0, 0.0, 0.0, 0.85], [2.0, 2.0]));

/// Mod implementation tiers present in a mod package.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModKindFlags {
    pub data: bool,
    pub wasm: bool,
    pub rust: bool,
}

impl ModKindFlags {
    /// Returns active tier badge labels in display order (`DATA`, `WASM`, `RUST`).
    pub fn labels(self) -> Vec<&'static str> {
        let mut out = Vec::with_capacity(3);
        if self.data {
            out.push("DATA");
        }
        if self.wasm {
            out.push("WASM");
        }
        if self.rust {
            out.push("RUST");
        }
        out
    }
}

/// Runtime / dependency validation state of a discovered mod.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModEntryStatus {
    Active,
    Disabled,
    MissingDependency(String),
    Conflict(String),
    Error(String),
}

impl ModEntryStatus {
    /// Short badge label rendered on the mod list row.
    pub fn short_label(&self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::Disabled => "Disabled",
            Self::MissingDependency(_) => "Missing Dep",
            Self::Conflict(_) => "Conflict",
            Self::Error(_) => "Error",
        }
    }

    /// Accent color for the status indicator dot and label.
    pub fn color(&self) -> [f32; 4] {
        match self {
            Self::Active => STATUS_ACTIVE,
            Self::Disabled => STATUS_DISABLED,
            Self::MissingDependency(_) => STATUS_WARN,
            Self::Conflict(_) | Self::Error(_) => STATUS_ERROR,
        }
    }

    /// Optional explanatory detail shown in the inspector status banner.
    pub fn detail_message(&self) -> Option<String> {
        match self {
            Self::Active | Self::Disabled => None,
            Self::MissingDependency(dep) => Some(format!("Missing dependency: {dep}")),
            Self::Conflict(other) => Some(format!("Conflicts with active mod: {other}")),
            Self::Error(err) => Some(format!("Load error: {err}")),
        }
    }
}

/// Classification of two mods writing the same table cell or JSON target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchOverlapKind {
    /// Clean additive, multiplicative, or append composition.
    Composed,
    /// Later mod replaced an earlier mod's value on the same cell.
    Override,
}

/// One provenance entry surfaced in the Detail & Conflict Inspector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchOverlapEntry {
    pub target: String,
    pub previous_mod: String,
    pub current_mod: String,
    pub kind: PatchOverlapKind,
    pub previous_value: String,
    pub new_value: String,
}

/// Display view model for one discovered mod.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModEntryView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub load_order: i32,
    /// 1-based resolved activation position when active.
    pub resolved_rank: Option<usize>,
    pub enabled: bool,
    pub kinds: ModKindFlags,
    pub status: ModEntryStatus,
    pub description: String,
    pub author: Option<String>,
    pub source_label: String,
    pub dependencies: Vec<String>,
    pub conflicts: Vec<String>,
    pub layer_summary: String,
}

/// Immutable snapshot of all mod state displayed by [`ModsPanel`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModsPanelData {
    pub mods_dir: Option<String>,
    pub mods_disabled_by_flag: bool,
    pub entries: Vec<ModEntryView>,
    pub patch_overlaps: Vec<PatchOverlapEntry>,
}

impl ModsPanelData {
    /// Number of currently active mods.
    pub fn enabled_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| matches!(e.status, ModEntryStatus::Active))
            .count()
    }

    /// Header summary label (`N enabled / M discovered`, or `--no-mods` notice).
    pub fn summary_text(&self) -> String {
        if self.mods_disabled_by_flag {
            return "Mods disabled (--no-mods)".to_owned();
        }
        format!(
            "{} enabled / {} discovered",
            self.enabled_count(),
            self.entries.len()
        )
    }

    /// Patch overlaps involving `mod_id` (as either the earlier or later writer).
    pub fn overlaps_for<'a>(&'a self, mod_id: &str) -> Vec<&'a PatchOverlapEntry> {
        self.patch_overlaps
            .iter()
            .filter(|p| p.previous_mod == mod_id || p.current_mod == mod_id)
            .collect()
    }
}

/// Action emitted by [`ModsPanel`] back to the host client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModsPanelAction {
    ToggleMod { id: String, enable: bool },
    Reload,
    Close,
}

/// Logical navigation/command keys handled by [`ModsPanel::handle_key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModsKey {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Toggle,
    Reload,
    Escape,
}

/// Pure hit-test result within the mod list viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListHit {
    RowSelect(usize),
    RowToggle(usize),
}

/// Pure output-pixel geometry of the Mods panel for a given screen size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModsPanelLayout {
    pub scale: f32,
    pub window: Rect,
    pub title: Rect,
    pub close_btn_at: [f32; 2],
    pub header_band: Rect,
    pub divider_y: f32,
    pub list_pane: Rect,
    pub list_header: Rect,
    pub list_view: Rect,
    pub list_scrollbar: Rect,
    pub detail_pane: Rect,
    pub detail_header: Rect,
    pub detail_view: Rect,
    pub detail_scrollbar: Rect,
    pub status_band: Rect,
    pub buttons_bar: Rect,
    pub button_rects: [Rect; 3],
    pub row_height: f32,
}

impl ModsPanelLayout {
    /// Computes responsive panel geometry anchored identically to the D2R Options window.
    pub fn compute(screen_w: f32, screen_h: f32) -> Self {
        let scale = (screen_h / LAYOUT_HEIGHT).max(0.1);
        let px = |u: f32| u * scale;
        let ax = screen_w * 0.5 + WINDOW_OFFSET[0] * scale;
        let ay = screen_h * 0.5 + WINDOW_OFFSET[1] * scale;
        let rect = |x: f32, y: f32, w: f32, h: f32| Rect::new(ax + px(x), ay + px(y), px(w), px(h));

        let window = rect(0.0, 0.0, WINDOW_W, WINDOW_H);
        let title = rect(0.0, 45.0, WINDOW_W, 103.0);
        let close_btn_at = [ax + px(1868.0), ay + px(8.0)];
        let header_band = rect(100.0, 166.0, 1750.0, 112.0);
        let divider_y = ay + px(286.0);

        let list_pane = rect(100.0, 306.0, 916.0, 1212.0);
        let list_header = rect(100.0, 306.0, 916.0, 56.0);
        let list_view = rect(102.0, 366.0, 864.0, 1148.0);
        let list_scrollbar = rect(970.0, 366.0, SCROLLBAR_W_LU, 1148.0);

        let detail_pane = rect(1038.0, 306.0, 812.0, 1212.0);
        let detail_header = rect(1038.0, 306.0, 812.0, 56.0);
        let detail_view = rect(1056.0, 374.0, 738.0, 1132.0);
        let detail_scrollbar = rect(1802.0, 374.0, SCROLLBAR_W_LU, 1132.0);

        let status_band = rect(100.0, 1528.0, 1750.0, 48.0);
        let buttons_bar = rect(225.0, 1673.0, 1500.0, 120.0);
        let col_w = px(500.0);
        let button_rects = [
            Rect::new(buttons_bar.x, buttons_bar.y, col_w, buttons_bar.h),
            Rect::new(buttons_bar.x + col_w, buttons_bar.y, col_w, buttons_bar.h),
            Rect::new(buttons_bar.x + col_w * 2.0, buttons_bar.y, col_w, buttons_bar.h),
        ];

        Self {
            scale,
            window,
            title,
            close_btn_at,
            header_band,
            divider_y,
            list_pane,
            list_header,
            list_view,
            list_scrollbar,
            detail_pane,
            detail_header,
            detail_view,
            detail_scrollbar,
            status_band,
            buttons_bar,
            button_rects,
            row_height: px(ROW_HEIGHT_LU),
        }
    }

    /// Output-pixel rect of list row `index` given `scroll_offset`.
    pub fn row_rect(&self, index: usize, scroll_offset: f32) -> Rect {
        Rect::new(
            self.list_view.x,
            self.list_view.y + index as f32 * self.row_height - scroll_offset,
            self.list_view.w,
            self.row_height,
        )
    }

    /// Checkbox hit rect within a list row.
    pub fn checkbox_rect(&self, row: Rect) -> Rect {
        let sz = CHECKBOX_SIZE_LU * self.scale;
        Rect::new(
            row.x + 16.0 * self.scale,
            row.y + (row.h - sz) * 0.5,
            sz,
            sz,
        )
    }

    /// Pure hit-test against the scrollable mod list viewport.
    pub fn hit_test_list(
        &self,
        scroll_offset: f32,
        item_count: usize,
        cursor: [f32; 2],
    ) -> Option<ListHit> {
        if item_count == 0 || !self.list_view.contains(cursor) || self.row_height <= 0.0 {
            return None;
        }
        let rel_y = cursor[1] - self.list_view.y + scroll_offset;
        if rel_y < 0.0 {
            return None;
        }
        let idx = (rel_y / self.row_height).floor() as usize;
        if idx >= item_count {
            return None;
        }
        let row = self.row_rect(idx, scroll_offset);
        if self.checkbox_rect(row).contains(cursor) {
            Some(ListHit::RowToggle(idx))
        } else {
            Some(ListHit::RowSelect(idx))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StatusBanner {
    text: String,
    is_error: bool,
}

/// Stateful UI controller for the Mods overlay panel.
#[derive(Clone, Debug, Default)]
pub struct ModsPanel {
    open: bool,
    selected_id: Option<String>,
    list_scroll: f32,
    detail_scroll: f32,
    status: Option<StatusBanner>,
}

impl ModsPanel {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn selected_id(&self) -> Option<&str> {
        self.selected_id.as_deref()
    }

    pub fn list_scroll(&self) -> f32 {
        self.list_scroll
    }

    pub fn detail_scroll(&self) -> f32 {
        self.detail_scroll
    }

    pub fn status_text(&self) -> Option<(&str, bool)> {
        self.status.as_ref().map(|s| (s.text.as_str(), s.is_error))
    }

    pub fn set_status_info(&mut self, text: impl Into<String>) {
        self.status = Some(StatusBanner {
            text: text.into(),
            is_error: false,
        });
    }

    pub fn set_status_error(&mut self, text: impl Into<String>) {
        self.status = Some(StatusBanner {
            text: text.into(),
            is_error: true,
        });
    }

    pub fn clear_status(&mut self) {
        self.status = None;
    }

    /// Returns the index of the currently selected mod in `data.entries`.
    pub fn selected_index(&self, data: &ModsPanelData) -> Option<usize> {
        if data.entries.is_empty() {
            return None;
        }
        if let Some(id) = &self.selected_id {
            if let Some(pos) = data.entries.iter().position(|e| e.id == *id) {
                return Some(pos);
            }
        }
        Some(0)
    }

    /// Reconciles `selected_id` after `data` changes (e.g. after Reload).
    pub fn reconcile_selection(&mut self, data: &ModsPanelData) {
        if let Some(idx) = self.selected_index(data) {
            self.selected_id = Some(data.entries[idx].id.clone());
        } else {
            self.selected_id = None;
            self.list_scroll = 0.0;
            self.detail_scroll = 0.0;
        }
    }

    /// Selects a mod by index and resets the detail pane scroll offset.
    pub fn select_index(&mut self, data: &ModsPanelData, index: usize) -> bool {
        let Some(entry) = data.entries.get(index) else {
            return false;
        };
        let changed = self.selected_id.as_deref() != Some(entry.id.as_str());
        self.selected_id = Some(entry.id.clone());
        if changed {
            self.detail_scroll = 0.0;
        }
        changed
    }

    /// Selects a mod by ID if present in `data.entries`.
    pub fn select_id(&mut self, data: &ModsPanelData, id: &str) -> bool {
        let Some(idx) = data.entries.iter().position(|e| e.id == id) else {
            return false;
        };
        self.select_index(data, idx)
    }

    /// Clamps `list_scroll` to the valid scroll range for `item_count` rows.
    pub fn clamp_list_scroll(&mut self, item_count: usize, view_h: f32, row_h: f32) -> f32 {
        let max_scroll = (item_count as f32 * row_h - view_h).max(0.0);
        self.list_scroll = self.list_scroll.clamp(0.0, max_scroll);
        self.list_scroll
    }

    /// Adjusts `list_scroll` by `delta` pixels and clamps to bounds.
    pub fn scroll_list_by(&mut self, delta: f32, item_count: usize, view_h: f32, row_h: f32) -> f32 {
        self.list_scroll += delta;
        self.clamp_list_scroll(item_count, view_h, row_h)
    }

    /// Ensures the currently selected row lies completely inside the list viewport.
    pub fn ensure_selected_visible(&mut self, data: &ModsPanelData, view_h: f32, row_h: f32) {
        let Some(idx) = self.selected_index(data) else {
            self.list_scroll = 0.0;
            return;
        };
        let top = idx as f32 * row_h;
        let bottom = top + row_h;
        if top < self.list_scroll {
            self.list_scroll = top;
        } else if bottom > self.list_scroll + view_h {
            self.list_scroll = (bottom - view_h).max(0.0);
        }
        self.clamp_list_scroll(data.entries.len(), view_h, row_h);
    }

    /// Processes a keyboard command against `data` and updates selection/scroll deterministically.
    pub fn handle_key(
        &mut self,
        key: ModsKey,
        data: &ModsPanelData,
        viewport: [u32; 2],
    ) -> Option<ModsPanelAction> {
        if !self.open {
            return None;
        }
        let layout = ModsPanelLayout::compute(viewport[0] as f32, viewport[1] as f32);
        self.reconcile_selection(data);

        match key {
            ModsKey::Escape => {
                self.close();
                return Some(ModsPanelAction::Close);
            }
            ModsKey::Reload => {
                if !data.mods_disabled_by_flag {
                    return Some(ModsPanelAction::Reload);
                }
                return None;
            }
            ModsKey::Toggle => {
                if data.mods_disabled_by_flag {
                    return None;
                }
                let idx = self.selected_index(data)?;
                let entry = &data.entries[idx];
                return Some(ModsPanelAction::ToggleMod {
                    id: entry.id.clone(),
                    enable: !entry.enabled,
                });
            }
            ModsKey::Up | ModsKey::Down | ModsKey::PageUp | ModsKey::PageDown | ModsKey::Home | ModsKey::End => {
                let len = data.entries.len();
                if len == 0 {
                    return None;
                }
                let current = self.selected_index(data).unwrap_or(0);
                let page_rows = ((layout.list_view.h / layout.row_height).floor() as usize).max(1);
                let next = match key {
                    ModsKey::Up => current.saturating_sub(1),
                    ModsKey::Down => (current + 1).min(len - 1),
                    ModsKey::PageUp => current.saturating_sub(page_rows),
                    ModsKey::PageDown => (current + page_rows).min(len - 1),
                    ModsKey::Home => 0,
                    ModsKey::End => len - 1,
                    _ => current,
                };
                self.select_index(data, next);
                self.ensure_selected_visible(data, layout.list_view.h, layout.row_height);
            }
        }
        None
    }

    /// Draws the complete Mods overlay panel and returns any action triggered this frame.
    pub fn draw(&mut self, ui: &mut Ui<'_>, data: &ModsPanelData) -> Option<ModsPanelAction> {
        if !self.open {
            return None;
        }
        self.reconcile_selection(data);
        let layout = ModsPanelLayout::compute(ui.w, ui.h);

        // Full-screen dimming backdrop and authentic D2R dark-gold window frame.
        ui.fill(Rect::new(0.0, 0.0, ui.w, ui.h), BACKDROP_RGBA);
        ui.window([layout.window.x, layout.window.y]);

        // Title bar ("MODS") and top-right close button.
        let title_style = style::named(ui.assets, "StyleTitleBlock")
            .align(HAlign::Center, VAlign::Center);
        ui.text("MODS", &title_style, layout.title);

        let mut action = None;
        if ui
            .button(
                "mods/close-x",
                CLOSE_BUTTON_SHEET,
                Frames::default(),
                layout.close_btn_at,
                "",
                &label_style(Face::Exocet, 24.0, TEXT_LIGHT_GOLD),
                true,
                false,
                Some("cursor_close_window_hd"),
            )
            .clicked
        {
            self.close();
            return Some(ModsPanelAction::Close);
        }

        // Header summary band: enabled/discovered count, mods directory hint, and reload notice.
        draw_header_band(ui, &layout, data);
        draw_horizontal_divider(ui, &layout);

        // Left pane: scrollable list of discovered mods in resolved load order.
        if let Some(list_action) = self.draw_mod_list(ui, &layout, data) {
            action = Some(list_action);
        }

        // Right pane: selected mod detail & PatchLog conflict/merge inspector.
        self.draw_detail_inspector(ui, &layout, data);

        // Status banner feedback line.
        if let Some(status) = &self.status {
            let color = if status.is_error {
                STATUS_ERROR
            } else {
                TEXT_LIGHT_GOLD
            };
            let st = label_style(Face::Formal, 23.0, color).align(HAlign::Center, VAlign::Center);
            ui.text(&status.text, &st, layout.status_band);
        }

        // Bottom action buttons: Toggle Enable/Disable, Reload Mods, Close.
        if let Some(btn_action) = self.draw_action_buttons(ui, &layout, data) {
            action = Some(btn_action);
        }

        if matches!(action, Some(ModsPanelAction::Close)) {
            self.close();
        }
        action
    }

    fn draw_mod_list(
        &mut self,
        ui: &mut Ui<'_>,
        layout: &ModsPanelLayout,
        data: &ModsPanelData,
    ) -> Option<ModsPanelAction> {
        draw_framed_box(ui, layout.list_pane, PANE_BG_RGBA, PANE_BORDER_RGBA, layout.scale);
        ui.fill(layout.list_header, PANE_HEADER_BG_RGBA);
        ui.fill(
            Rect::new(
                layout.list_header.x,
                layout.list_header.bottom() - (2.0 * layout.scale).max(1.0),
                layout.list_header.w,
                (2.0 * layout.scale).max(1.0),
            ),
            RULE_GOLD_RGBA,
        );

        let hdr_style = label_style(Face::Exocet, 24.0, TEXT_GOLD).align(HAlign::Left, VAlign::Center);
        let pad = 20.0 * layout.scale;
        ui.text(
            "LOAD ORDER & MODS",
            &hdr_style,
            Rect::new(
                layout.list_header.x + pad,
                layout.list_header.y,
                layout.list_header.w * 0.65,
                layout.list_header.h,
            ),
        );
        ui.text(
            "STATUS",
            &hdr_style.align(HAlign::Right, VAlign::Center),
            Rect::new(
                layout.list_header.x,
                layout.list_header.y,
                layout.list_header.w - pad - layout.list_scrollbar.w,
                layout.list_header.h,
            ),
        );

        let count = data.entries.len();
        let content_h = count as f32 * layout.row_height;
        let parts = scroll_parts();
        let list_scroll_key = id(&["mods/list"]);

        // Keep UiState scroll in sync with keyboard navigation changes.
        self.clamp_list_scroll(count, layout.list_view.h, layout.row_height);
        ui.st.scroll.insert(list_scroll_key, self.list_scroll);

        let offset = if content_h > layout.list_view.h {
            let off = ui.scroll("mods/list", &parts, layout.list_view, content_h, layout.list_scrollbar);
            self.list_scroll = off;
            off
        } else {
            ui.st.scroll.remove(&list_scroll_key);
            if ui.st.active == Some(id(&["mods/list", "thumb"])) {
                ui.st.active = None;
                ui.st.grab = 0.0;
            }
            draw_disabled_scroll_arrows(ui, &parts, layout.list_scrollbar);
            self.list_scroll = 0.0;
            0.0
        };

        let selected_idx = self.selected_index(data);
        let mut action = None;

        ui.push_clip(layout.list_view);
        if count == 0 {
            let empty_title = label_style(Face::Exocet, 28.0, TEXT_GOLD)
                .align(HAlign::Center, VAlign::Center);
            let mut empty_hint = label_style(Face::Formal, 23.0, TEXT_MUTED)
                .align(HAlign::Center, VAlign::Top);
            empty_hint.wrap = true;
            empty_hint.leading = 1.15;
            let cx = layout.list_view.x + 48.0 * layout.scale;
            let cw = (layout.list_view.w - 96.0 * layout.scale).max(40.0);
            let cy = layout.list_view.y + layout.list_view.h * 0.36;
            ui.text(
                "No Mods Discovered",
                &empty_title,
                Rect::new(cx, cy, cw, 52.0 * layout.scale),
            );
            ui.text(
                "Place mod folders containing mod.toml in the mods directory and click Reload Mods.",
                &empty_hint,
                Rect::new(cx, cy + 66.0 * layout.scale, cw, 160.0 * layout.scale),
            );
        } else {
            let first = (offset / layout.row_height).floor().max(0.0) as usize;
            for (idx, entry) in data.entries.iter().enumerate().skip(first) {
                let row = layout.row_rect(idx, offset);
                if row.y >= layout.list_view.bottom() {
                    break;
                }
                let is_selected = selected_idx == Some(idx);
                let checkbox_rect = layout.checkbox_rect(row);
                let row_inner = Rect::new(
                    row.x + 4.0 * layout.scale,
                    row.y + 4.0 * layout.scale,
                    row.w - 8.0 * layout.scale,
                    row.h - 8.0 * layout.scale,
                );
                let row_resp = ui.interact(
                    id(&["mods/row", &entry.id]),
                    row_inner,
                    !checkbox_rect.contains(ui.input.cursor),
                );
                if row_resp.clicked {
                    self.select_index(data, idx);
                }

                let bg = if is_selected {
                    ROW_SELECTED_RGBA
                } else if row_resp.hovered {
                    ROW_HOVER_RGBA
                } else if idx % 2 == 0 {
                    ROW_EVEN_RGBA
                } else {
                    ROW_ODD_RGBA
                };
                ui.fill(row_inner, bg);

                if is_selected {
                    draw_rect_outline(ui, row_inner, ROW_SELECTED_BORDER_RGBA, (2.0 * layout.scale).max(1.0));
                    ui.fill(
                        Rect::new(row_inner.x, row_inner.y, (6.0 * layout.scale).max(2.0), row_inner.h),
                        ROW_SELECTED_BORDER_RGBA,
                    );
                } else {
                    ui.fill(
                        Rect::new(
                            row_inner.x,
                            row_inner.bottom() - (1.0 * layout.scale).max(1.0),
                            row_inner.w,
                            (1.0 * layout.scale).max(1.0),
                        ),
                        [0.24, 0.19, 0.12, 0.55],
                    );
                }

                // Enable/disable checkbox.
                let mut checked = entry.enabled;
                let cb_enabled = !data.mods_disabled_by_flag;
                if ui.checkbox(
                    &format!("mods/toggle/{}", entry.id),
                    CHECKBOX_SHEET,
                    checkbox_rect,
                    &mut checked,
                    cb_enabled,
                    Some("select"),
                ) {
                    self.select_index(data, idx);
                    action = Some(ModsPanelAction::ToggleMod {
                        id: entry.id.clone(),
                        enable: checked,
                    });
                }

                // Load order pill (#10).
                let order_rect = Rect::new(
                    checkbox_rect.right() + 10.0 * layout.scale,
                    row.y + (row.h - 46.0 * layout.scale) * 0.5,
                    76.0 * layout.scale,
                    46.0 * layout.scale,
                );
                draw_framed_box(
                    ui,
                    order_rect,
                    [0.05, 0.04, 0.035, 0.92],
                    if entry.enabled { RULE_GOLD_RGBA } else { [0.30, 0.27, 0.24, 0.7] },
                    layout.scale,
                );
                let order_label = format!("#{}", entry.load_order);
                ui.text(
                    &order_label,
                    &label_style(
                        Face::Formal,
                        20.0,
                        if entry.enabled { TEXT_GOLD } else { TEXT_MUTED },
                    )
                    .align(HAlign::Center, VAlign::Center),
                    order_rect,
                );

                // Name + Version on top line; ID + Kind Badges on bottom line.
                let text_x = order_rect.right() + 16.0 * layout.scale;
                let status_w = 186.0 * layout.scale;
                let text_w = (row_inner.right() - status_w - text_x - 12.0 * layout.scale).max(80.0);

                let name_color = if is_selected {
                    TEXT_LIGHT_GOLD
                } else if entry.enabled {
                    TEXT_PARCHMENT
                } else {
                    TEXT_MUTED
                };
                let name_style = label_style(Face::Exocet, 26.0, name_color);
                let ver_text = format!("v{}", entry.version);
                let ver_style = label_style(Face::Formal, 20.0, TEXT_MUTED);
                let ver_w = ui.text_width(&ver_text, &ver_style) + 12.0 * layout.scale;
                let max_name_w = (text_w - ver_w).max(60.0);
                let name_shown = truncate_text(ui, &entry.name, &name_style, max_name_w);
                let name_w = ui.text_width(&name_shown, &name_style);
                let top_y = row_inner.y + 16.0 * layout.scale;
                let top_h = 46.0 * layout.scale;
                ui.text(&name_shown, &name_style, Rect::new(text_x, top_y, max_name_w, top_h));
                ui.text(
                    &ver_text,
                    &ver_style,
                    Rect::new(text_x + name_w + 12.0 * layout.scale, top_y + 4.0 * layout.scale, ver_w, top_h),
                );

                // Bottom line: kind badges + mod id.
                let bot_y = row_inner.y + 78.0 * layout.scale;
                let bot_h = 40.0 * layout.scale;
                let mut cursor_x = text_x;
                for kind in entry.kinds.labels() {
                    let chip_w = draw_kind_badge(ui, kind, cursor_x, bot_y + 3.0 * layout.scale, 34.0 * layout.scale, layout.scale);
                    cursor_x += chip_w + 8.0 * layout.scale;
                }
                let id_avail = (text_x + text_w - cursor_x).max(40.0);
                let id_style = label_style(Face::Formal, 20.0, TEXT_MUTED);
                let id_shown = truncate_text(ui, &entry.id, &id_style, id_avail);
                ui.text(&id_shown, &id_style, Rect::new(cursor_x + 4.0 * layout.scale, bot_y, id_avail, bot_h));

                // Status indicator (color dot + label) on right side of row.
                let status_x = row_inner.right() - status_w - 10.0 * layout.scale;
                let status_color = entry.status.color();
                let dot_sz = 14.0 * layout.scale;
                let dot_y = row_inner.center()[1] - dot_sz * 0.5;
                ui.fill(Rect::new(status_x, dot_y, dot_sz, dot_sz), status_color);
                ui.text(
                    entry.status.short_label(),
                    &label_style(Face::Formal, 21.0, status_color).align(HAlign::Left, VAlign::Center),
                    Rect::new(
                        status_x + dot_sz + 10.0 * layout.scale,
                        row_inner.y,
                        status_w - dot_sz - 10.0 * layout.scale,
                        row_inner.h,
                    ),
                );
            }
        }
        ui.pop_clip();

        action
    }

    fn draw_detail_inspector(
        &mut self,
        ui: &mut Ui<'_>,
        layout: &ModsPanelLayout,
        data: &ModsPanelData,
    ) {
        draw_framed_box(ui, layout.detail_pane, PANE_BG_RGBA, PANE_BORDER_RGBA, layout.scale);
        ui.fill(layout.detail_header, PANE_HEADER_BG_RGBA);
        ui.fill(
            Rect::new(
                layout.detail_header.x,
                layout.detail_header.bottom() - (2.0 * layout.scale).max(1.0),
                layout.detail_header.w,
                (2.0 * layout.scale).max(1.0),
            ),
            RULE_GOLD_RGBA,
        );

        let hdr_style = label_style(Face::Exocet, 24.0, TEXT_GOLD).align(HAlign::Left, VAlign::Center);
        ui.text(
            "DETAILS & PATCH INSPECTOR",
            &hdr_style,
            Rect::new(
                layout.detail_header.x + 20.0 * layout.scale,
                layout.detail_header.y,
                layout.detail_header.w - 40.0 * layout.scale,
                layout.detail_header.h,
            ),
        );

        let Some(entry) = self.selected_index(data).and_then(|i| data.entries.get(i)) else {
            draw_disabled_scroll_arrows(ui, &scroll_parts(), layout.detail_scrollbar);
            let empty_style = label_style(Face::Formal, 24.0, TEXT_MUTED)
                .align(HAlign::Center, VAlign::Center);
            ui.text("Select a mod to inspect metadata, dependencies, and PatchLog merges.", &empty_style, layout.detail_view);
            return;
        };

        let s = layout.scale;
        let view = layout.detail_view;
        let overlaps = data.overlaps_for(&entry.id);

        // Measure total vertical height up front so the scrollbar range is exact.
        let desc_text = if entry.description.trim().is_empty() {
            "No description provided in mod.toml."
        } else {
            entry.description.as_str()
        };
        let mut body_style = label_style(Face::Formal, 23.0, TEXT_PARCHMENT).align(HAlign::Left, VAlign::Top);
        body_style.wrap = true;
        body_style.leading = 1.15;
        let desc_h = measure_wrapped_height(ui, desc_text, &body_style, view.w - 8.0 * s);

        let status_banner_h = if entry.status.detail_message().is_some() {
            76.0 * s
        } else {
            0.0
        };

        let deps_count = entry.dependencies.len().max(1);
        let conflicts_count = entry.conflicts.len().max(1);
        let meta_block_h = 96.0 * s // Name + meta line
            + status_banner_h
            + 20.0 * s
            + desc_h
            + 24.0 * s
            + 42.0 * s // Author
            + 48.0 * s // Kind badges + layer summary
            + 40.0 * s // Source
            + 24.0 * s // Rule
            + 38.0 * s + deps_count as f32 * 36.0 * s // Dependencies
            + 18.0 * s
            + 38.0 * s + conflicts_count as f32 * 36.0 * s // Conflicts
            + 28.0 * s // Rule
            + 44.0 * s; // PatchLog header

        let overlap_card_h = 132.0 * s;
        let patch_block_h = if overlaps.is_empty() {
            88.0 * s
        } else {
            overlaps.len() as f32 * (overlap_card_h + 14.0 * s) + 16.0 * s
        };
        let total_content_h = meta_block_h + patch_block_h + 24.0 * s;

        let parts = scroll_parts();
        let detail_scroll_key = id(&["mods/detail"]);
        let max_scroll = (total_content_h - view.h).max(0.0);
        self.detail_scroll = self.detail_scroll.clamp(0.0, max_scroll);
        ui.st.scroll.insert(detail_scroll_key, self.detail_scroll);

        let offset = if total_content_h > view.h {
            let off = ui.scroll("mods/detail", &parts, view, total_content_h, layout.detail_scrollbar);
            self.detail_scroll = off;
            off
        } else {
            ui.st.scroll.remove(&detail_scroll_key);
            if ui.st.active == Some(id(&["mods/detail", "thumb"])) {
                ui.st.active = None;
                ui.st.grab = 0.0;
            }
            draw_disabled_scroll_arrows(ui, &parts, layout.detail_scrollbar);
            self.detail_scroll = 0.0;
            0.0
        };

        ui.push_clip(view);
        let mut y = view.y - offset;
        let x = view.x;
        let w = view.w - 8.0 * s;

        // 1. Mod title & metadata line.
        let name_st = label_style(Face::Exocet, 32.0, TEXT_LIGHT_GOLD);
        ui.text(&entry.name, &name_st, Rect::new(x, y, w, 46.0 * s));
        y += 48.0 * s;

        let rank_str = entry
            .resolved_rank
            .map(|r| format!("  |  Active #{r}"))
            .unwrap_or_default();
        let meta_line = format!(
            "ID: {}  |  v{}  |  Order {}{}",
            entry.id, entry.version, entry.load_order, rank_str
        );
        ui.text(
            &meta_line,
            &label_style(Face::Formal, 20.0, TEXT_GOLD),
            Rect::new(x, y, w, 34.0 * s),
        );
        y += 44.0 * s;

        // 2. Status warning/error callout banner if applicable.
        if let Some(detail_msg) = entry.status.detail_message() {
            let accent = entry.status.color();
            let banner = Rect::new(x, y, w, 62.0 * s);
            ui.fill(banner, [accent[0] * 0.22, accent[1] * 0.14, accent[2] * 0.12, 0.92]);
            ui.fill(Rect::new(banner.x, banner.y, (6.0 * s).max(2.0), banner.h), accent);
            draw_rect_outline(ui, banner, accent, (1.5 * s).max(1.0));
            ui.text(
                &detail_msg,
                &label_style(Face::Formal, 21.0, TEXT_LIGHT_GOLD),
                Rect::new(banner.x + 16.0 * s, banner.y, banner.w - 24.0 * s, banner.h),
            );
            y += 76.0 * s;
        }

        // 3. Description.
        y += 8.0 * s;
        ui.text(desc_text, &body_style, Rect::new(x, y, w, desc_h));
        y += desc_h + 22.0 * s;

        // 4. Author / Layers / Source metadata rows.
        let author = entry.author.as_deref().unwrap_or("Unspecified");
        draw_meta_row(ui, x, y, w, s, "Author:", author, TEXT_PARCHMENT);
        y += 40.0 * s;

        // Kind badges + layer summary.
        let lbl_st = label_style(Face::Exocet, 21.0, TEXT_GOLD);
        ui.text("Layers:", &lbl_st, Rect::new(x, y, 130.0 * s, 38.0 * s));
        let mut bx = x + 136.0 * s;
        for kind in entry.kinds.labels() {
            let bw = draw_kind_badge(ui, kind, bx, y + 2.0 * s, 34.0 * s, s);
            bx += bw + 8.0 * s;
        }
        if !entry.layer_summary.is_empty() {
            let rem_w = (x + w - bx - 6.0 * s).max(40.0);
            let sum_st = label_style(Face::Formal, 20.0, TEXT_MUTED);
            let shown = truncate_text(ui, &entry.layer_summary, &sum_st, rem_w);
            ui.text(&shown, &sum_st, Rect::new(bx + 6.0 * s, y, rem_w, 38.0 * s));
        }
        y += 46.0 * s;

        draw_meta_row(ui, x, y, w, s, "Source:", &entry.source_label, TEXT_MUTED);
        y += 46.0 * s;

        // Subtle gold rule.
        ui.fill(Rect::new(x, y, w, (1.5 * s).max(1.0)), RULE_GOLD_RGBA);
        y += 18.0 * s;

        // 5. Dependencies & Conflicts.
        ui.text(
            "DEPENDENCIES",
            &label_style(Face::Exocet, 22.0, TEXT_GOLD),
            Rect::new(x, y, w, 34.0 * s),
        );
        y += 36.0 * s;
        if entry.dependencies.is_empty() {
            ui.text(
                "None",
                &label_style(Face::Formal, 21.0, TEXT_MUTED),
                Rect::new(x + 12.0 * s, y, w - 12.0 * s, 32.0 * s),
            );
            y += 34.0 * s;
        } else {
            for dep in &entry.dependencies {
                let dep_active = data
                    .entries
                    .iter()
                    .any(|m| m.id == *dep && matches!(m.status, ModEntryStatus::Active));
                let (tag, col) = if dep_active {
                    ("[OK]", STATUS_ACTIVE)
                } else {
                    ("[MISSING]", STATUS_WARN)
                };
                ui.text(
                    &format!("{tag}  {dep}"),
                    &label_style(Face::Formal, 21.0, col),
                    Rect::new(x + 12.0 * s, y, w - 12.0 * s, 32.0 * s),
                );
                y += 34.0 * s;
            }
        }
        y += 14.0 * s;

        ui.text(
            "DECLARED CONFLICTS",
            &label_style(Face::Exocet, 22.0, TEXT_GOLD),
            Rect::new(x, y, w, 34.0 * s),
        );
        y += 36.0 * s;
        if entry.conflicts.is_empty() {
            ui.text(
                "None",
                &label_style(Face::Formal, 21.0, TEXT_MUTED),
                Rect::new(x + 12.0 * s, y, w - 12.0 * s, 32.0 * s),
            );
            y += 34.0 * s;
        } else {
            for conf in &entry.conflicts {
                let active_clash = data
                    .entries
                    .iter()
                    .any(|m| m.id == *conf && matches!(m.status, ModEntryStatus::Active));
                let (tag, col) = if active_clash {
                    ("[ACTIVE CONFLICT]", STATUS_ERROR)
                } else {
                    ("[INACTIVE]", TEXT_MUTED)
                };
                ui.text(
                    &format!("{tag}  {conf}"),
                    &label_style(Face::Formal, 21.0, col),
                    Rect::new(x + 12.0 * s, y, w - 12.0 * s, 32.0 * s),
                );
                y += 34.0 * s;
            }
        }
        y += 18.0 * s;

        // Subtle gold rule before PatchLog section.
        ui.fill(Rect::new(x, y, w, (1.5 * s).max(1.0)), RULE_GOLD_RGBA);
        y += 18.0 * s;

        // 6. PatchLog conflicts & compositions.
        let override_count = overlaps
            .iter()
            .filter(|p| p.kind == PatchOverlapKind::Override)
            .count();
        let merge_count = overlaps
            .iter()
            .filter(|p| p.kind == PatchOverlapKind::Composed)
            .count();
        let patch_hdr = if overlaps.is_empty() {
            "PATCH LOG (MERGES & CONFLICTS)".to_owned()
        } else {
            format!("PATCH LOG  ({merge_count} merged, {override_count} override)")
        };
        ui.text(
            &patch_hdr,
            &label_style(Face::Exocet, 22.0, TEXT_GOLD),
            Rect::new(x, y, w, 36.0 * s),
        );
        y += 42.0 * s;

        if overlaps.is_empty() {
            let mut note_st = label_style(Face::Formal, 21.0, TEXT_MUTED).align(HAlign::Left, VAlign::Top);
            note_st.wrap = true;
            note_st.leading = 1.15;
            ui.text(
                "No same-cell overlaps recorded for this mod (clean isolation or tables not yet loaded).",
                &note_st,
                Rect::new(x + 8.0 * s, y, w - 12.0 * s, 80.0 * s),
            );
        } else {
            for overlap in overlaps {
                draw_patch_overlap_card(ui, Rect::new(x, y, w, overlap_card_h), overlap, s);
                y += overlap_card_h + 14.0 * s;
            }
        }

        ui.pop_clip();
    }

    fn draw_action_buttons(
        &mut self,
        ui: &mut Ui<'_>,
        layout: &ModsPanelLayout,
        data: &ModsPanelData,
    ) -> Option<ModsPanelAction> {
        let selected_entry = self.selected_index(data).and_then(|i| data.entries.get(i));
        let toggle_label = match selected_entry {
            Some(e) if e.enabled => "DISABLE",
            _ => "ENABLE",
        };
        let can_toggle = selected_entry.is_some() && !data.mods_disabled_by_flag;
        let can_reload = !data.mods_disabled_by_flag;

        let btn_style = style::named(ui.assets, "StyleFEButtonText")
            .align(HAlign::Center, VAlign::Center);
        let btn_size = ui.sheet_px(BUTTON_MED_SHEET);
        let buttons = [
            ("mods/btn-toggle", toggle_label, can_toggle),
            ("mods/btn-reload", "RELOAD MODS", can_reload),
            ("mods/btn-close", "CLOSE", true),
        ];

        let mut action = None;
        for (i, (wid, label, enabled)) in buttons.into_iter().enumerate() {
            let cell = layout.button_rects[i];
            let at = [
                cell.x + (cell.w - btn_size[0]) * 0.5,
                cell.y + (cell.h - btn_size[1]) * 0.5,
            ];
            let clicked = ui
                .button(
                    wid,
                    BUTTON_MED_SHEET,
                    Frames::default(),
                    at,
                    label,
                    &btn_style,
                    enabled,
                    false,
                    Some("select"),
                )
                .clicked;
            if clicked {
                match i {
                    0 => {
                        if let Some(entry) = selected_entry {
                            action = Some(ModsPanelAction::ToggleMod {
                                id: entry.id.clone(),
                                enable: !entry.enabled,
                            });
                        }
                    }
                    1 => action = Some(ModsPanelAction::Reload),
                    2 => action = Some(ModsPanelAction::Close),
                    _ => {}
                }
            }
        }
        action
    }
}

fn draw_header_band(ui: &mut Ui<'_>, layout: &ModsPanelLayout, data: &ModsPanelData) {
    let s = layout.scale;
    let band = layout.header_band;
    let summary_color = if data.mods_disabled_by_flag {
        STATUS_WARN
    } else {
        TEXT_LIGHT_GOLD
    };
    let summary_st = label_style(Face::Exocet, 27.0, summary_color);
    ui.text(
        &data.summary_text(),
        &summary_st,
        Rect::new(band.x, band.y, band.w * 0.44, 48.0 * s),
    );

    let path_raw = data
        .mods_dir
        .as_deref()
        .map(|p| format!("Mods folder: {p}"))
        .unwrap_or_else(|| "Mods folder: (none)".to_owned());
    let path_st = label_style(Face::Formal, 21.0, TEXT_MUTED).align(HAlign::Right, VAlign::Center);
    let path_avail = band.w * 0.54;
    let path_shown = truncate_middle(ui, &path_raw, &path_st, path_avail);
    ui.text(
        &path_shown,
        &path_st,
        Rect::new(band.right() - path_avail, band.y + 4.0 * s, path_avail, 44.0 * s),
    );

    let sub_st = label_style(Face::Formal, 22.0, TEXT_SUBTITLE).align(HAlign::Left, VAlign::Center);
    ui.text(
        RELOAD_NOTICE,
        &sub_st,
        Rect::new(band.x, band.y + 56.0 * s, band.w, 46.0 * s),
    );
}

fn draw_horizontal_divider(ui: &mut Ui<'_>, layout: &ModsPanelLayout) {
    if let Some(div) = ui.sheet(DIVIDER_SHEET) {
        let w = layout.header_band.w;
        let h = ui.px(div.h as f32).max(2.0);
        ui.image_in(
            &div,
            0,
            Rect::new(layout.header_band.x, layout.divider_y, w, h),
            [1.0; 4],
        );
    } else {
        ui.fill(
            Rect::new(
                layout.header_band.x,
                layout.divider_y,
                layout.header_band.w,
                (2.0 * layout.scale).max(1.0),
            ),
            RULE_GOLD_RGBA,
        );
    }
}

fn draw_meta_row(
    ui: &mut Ui<'_>,
    x: f32,
    y: f32,
    w: f32,
    scale: f32,
    label: &str,
    value: &str,
    value_color: [f32; 4],
) {
    let lbl_w = 130.0 * scale;
    let h = 36.0 * scale;
    ui.text(label, &label_style(Face::Exocet, 21.0, TEXT_GOLD), Rect::new(x, y, lbl_w, h));
    let val_st = label_style(Face::Formal, 21.0, value_color);
    let shown = truncate_middle(ui, value, &val_st, (w - lbl_w - 8.0 * scale).max(40.0));
    ui.text(&shown, &val_st, Rect::new(x + lbl_w + 6.0 * scale, y, w - lbl_w - 8.0 * scale, h));
}

fn draw_kind_badge(
    ui: &mut Ui<'_>,
    kind: &str,
    x: f32,
    y: f32,
    h: f32,
    scale: f32,
) -> f32 {
    let (bg, border, fg) = match kind {
        "DATA" => (BADGE_DATA_BG, BADGE_DATA_BORDER, BADGE_DATA_TEXT),
        "WASM" => (BADGE_WASM_BG, BADGE_WASM_BORDER, BADGE_WASM_TEXT),
        "RUST" => (BADGE_RUST_BG, BADGE_RUST_BORDER, BADGE_RUST_TEXT),
        _ => (PANE_HEADER_BG_RGBA, PANE_BORDER_RGBA, TEXT_PARCHMENT),
    };
    let st = label_style(Face::Exocet, 18.0, fg).align(HAlign::Center, VAlign::Center);
    let w = (ui.text_width(kind, &st) + 22.0 * scale).max(66.0 * scale);
    let r = Rect::new(x, y, w, h);
    ui.fill(r, bg);
    draw_rect_outline(ui, r, border, (1.5 * scale).max(1.0));
    ui.text(kind, &st, r);
    w
}

fn draw_patch_overlap_card(ui: &mut Ui<'_>, r: Rect, entry: &PatchOverlapEntry, scale: f32) {
    let (bg, accent, badge_label) = match entry.kind {
        PatchOverlapKind::Composed => (MERGED_BG, MERGED_ACCENT, "MERGED"),
        PatchOverlapKind::Override => (OVERRIDE_BG, OVERRIDE_ACCENT, "OVERRIDE"),
    };
    ui.fill(r, bg);
    draw_rect_outline(ui, r, [accent[0], accent[1], accent[2], 0.72], (1.5 * scale).max(1.0));
    ui.fill(Rect::new(r.x, r.y, (6.0 * scale).max(2.0), r.h), accent);

    let pad_x = r.x + 18.0 * scale;
    let badge_st = label_style(Face::Exocet, 18.0, accent).align(HAlign::Center, VAlign::Center);
    let badge_w = (ui.text_width(badge_label, &badge_st) + 22.0 * scale).max(114.0 * scale);
    let badge_r = Rect::new(pad_x, r.y + 12.0 * scale, badge_w, 32.0 * scale);
    ui.fill(badge_r, [0.04, 0.04, 0.04, 0.75]);
    draw_rect_outline(ui, badge_r, accent, (1.2 * scale).max(1.0));
    ui.text(badge_label, &badge_st, badge_r);

    let target_x = badge_r.right() + 14.0 * scale;
    let target_w = (r.right() - target_x - 14.0 * scale).max(60.0);
    let target_st = label_style(Face::Formal, 21.0, TEXT_LIGHT_GOLD);
    let target_shown = truncate_middle(ui, &entry.target, &target_st, target_w);
    ui.text(&target_shown, &target_st, Rect::new(target_x, r.y + 10.0 * scale, target_w, 36.0 * scale));

    let flow_line = format!(
        "{} ({})  ->  {} ({})",
        entry.previous_mod, entry.previous_value, entry.current_mod, entry.new_value
    );
    let mut flow_st = label_style(Face::Formal, 20.0, TEXT_PARCHMENT).align(HAlign::Left, VAlign::Top);
    flow_st.wrap = true;
    flow_st.leading = 1.12;
    ui.text(
        &flow_line,
        &flow_st,
        Rect::new(pad_x, r.y + 52.0 * scale, r.w - 32.0 * scale, 72.0 * scale),
    );
}

fn draw_framed_box(ui: &mut Ui<'_>, r: Rect, fill: [f32; 4], border: [f32; 4], scale: f32) {
    ui.fill(r, fill);
    draw_rect_outline(ui, r, border, (2.0 * scale).max(1.0));
}

fn draw_rect_outline(ui: &mut Ui<'_>, r: Rect, color: [f32; 4], thickness: f32) {
    let t = thickness.max(1.0);
    ui.fill(Rect::new(r.x, r.y, r.w, t), color);
    ui.fill(Rect::new(r.x, r.bottom() - t, r.w, t), color);
    ui.fill(Rect::new(r.x, r.y, t, r.h), color);
    ui.fill(Rect::new(r.right() - t, r.y, t, r.h), color);
}

fn draw_disabled_scroll_arrows(ui: &mut Ui<'_>, parts: &ScrollParts, bar: Rect) {
    let disabled = Frames::default().disabled;
    ui.image(&parts.up, disabled, [bar.x, bar.y], [1.0; 4]);
    let down_h = ui.sheet_px(&parts.down)[1];
    ui.image(&parts.down, disabled, [bar.x, bar.bottom() - down_h], [1.0; 4]);
}

fn scroll_parts() -> ScrollParts {
    ScrollParts {
        background: String::new(),
        up: SCROLL_UP_SHEET.to_owned(),
        down: SCROLL_DOWN_SHEET.to_owned(),
        thumb: SCROLL_THUMB_SHEET.to_owned(),
        wheel_amount: ROW_HEIGHT_LU,
        button_amount: ROW_HEIGHT_LU,
        button_delay_s: 0.1,
        wheel_sound: None,
        button_sound: None,
    }
}

fn label_style(face: Face, size: f32, color: [f32; 4]) -> Style {
    let mut s = Style::new(face, size, color);
    s.shadow = DROP_SHADOW;
    s
}

fn measure_wrapped_height(ui: &Ui<'_>, text: &str, style: &Style, max_w: f32) -> f32 {
    let line_h = ui.line_h(style) * style.leading;
    let lines = ui
        .wrap_lines(text, style, max_w)
        .map_or(1, |v| v.len().max(1));
    line_h * lines as f32
}

fn truncate_text(ui: &Ui<'_>, text: &str, style: &Style, max_w: f32) -> String {
    if ui.text_width(text, style) <= max_w {
        return text.to_owned();
    }
    let ellipsis = "...";
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>() + ellipsis;
        if ui.text_width(&candidate, style) <= max_w {
            return candidate;
        }
    }
    ellipsis.to_owned()
}

fn truncate_middle(ui: &Ui<'_>, text: &str, style: &Style, max_w: f32) -> String {
    if ui.text_width(text, style) <= max_w {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 5 {
        return truncate_text(ui, text, style, max_w);
    }
    let mut keep = chars.len() - 1;
    while keep >= 4 {
        let head = keep / 2;
        let tail = keep - head;
        let mut candidate = String::with_capacity(keep + 3);
        for c in &chars[..head] {
            candidate.push(*c);
        }
        candidate.push_str("...");
        for c in &chars[chars.len() - tail..] {
            candidate.push(*c);
        }
        if ui.text_width(&candidate, style) <= max_w {
            return candidate;
        }
        keep -= 1;
    }
    "...".to_owned()
}

/// Pure character-count middle truncation used by unit tests without requiring font assets.
pub fn shorten_middle_chars(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars || max_chars < 5 {
        return text.to_owned();
    }
    let keep = max_chars - 3;
    let head = keep / 2;
    let tail = keep - head;
    let mut out = String::with_capacity(max_chars);
    for c in &chars[..head] {
        out.push(*c);
    }
    out.push_str("...");
    for c in &chars[chars.len() - tail..] {
        out.push(*c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_data() -> ModsPanelData {
        ModsPanelData {
            mods_dir: Some(r"C:\Users\Player\AppData\Roaming\d2r-client\mods".to_owned()),
            mods_disabled_by_flag: false,
            entries: vec![
                ModEntryView {
                    id: "hand-axe-boost".to_owned(),
                    name: "Hand Axe Balance".to_owned(),
                    version: "1.2.0".to_owned(),
                    load_order: 10,
                    resolved_rank: Some(1),
                    enabled: true,
                    kinds: ModKindFlags {
                        data: true,
                        wasm: false,
                        rust: false,
                    },
                    status: ModEntryStatus::Active,
                    description: "Raises early-game throwing and hand axe maximum damage and adjusts starter string labels cleanly via keyed TSV cell patches.".to_owned(),
                    author: Some("Sanctuary Balance Team".to_owned()),
                    source_label: r"mods\hand-axe-boost\mod.toml".to_owned(),
                    dependencies: vec![],
                    conflicts: vec!["classic-strict".to_owned()],
                    layer_summary: "2 table patches, 1 string patch".to_owned(),
                },
                ModEntryView {
                    id: "arcane-loot-wasm".to_owned(),
                    name: "Arcane Loot Highlighter".to_owned(),
                    version: "0.9.4".to_owned(),
                    load_order: 20,
                    resolved_rank: Some(2),
                    enabled: true,
                    kinds: ModKindFlags {
                        data: true,
                        wasm: true,
                        rust: false,
                    },
                    status: ModEntryStatus::Active,
                    description: "Combines a sandboxed WebAssembly loot evaluator with additive weapon damage tuning so multiple balance mods compose without clobbering.".to_owned(),
                    author: Some("Horadric Forge".to_owned()),
                    source_label: r"mods\arcane-loot-wasm\mod.toml".to_owned(),
                    dependencies: vec!["hand-axe-boost".to_owned()],
                    conflicts: vec![],
                    layer_summary: "1 table patch, loot.wasm".to_owned(),
                },
                ModEntryView {
                    id: "realm-telemetry-rust".to_owned(),
                    name: "Combat Log Telemetry".to_owned(),
                    version: "2.0.1".to_owned(),
                    load_order: 30,
                    resolved_rank: Some(3),
                    enabled: true,
                    kinds: ModKindFlags {
                        data: false,
                        wasm: false,
                        rust: true,
                    },
                    status: ModEntryStatus::Active,
                    description: "Native Rust plugin subscribing to lifecycle and item tooltip hooks with zero serialization overhead.".to_owned(),
                    author: Some("Core Engine".to_owned()),
                    source_label: "Built-in Rust Plugin".to_owned(),
                    dependencies: vec![],
                    conflicts: vec![],
                    layer_summary: "native ModPlugin".to_owned(),
                },
                ModEntryView {
                    id: "classic-strict".to_owned(),
                    name: "Classic 1.14d Strict".to_owned(),
                    version: "1.0.0".to_owned(),
                    load_order: 40,
                    resolved_rank: None,
                    enabled: false,
                    kinds: ModKindFlags {
                        data: true,
                        wasm: false,
                        rust: false,
                    },
                    status: ModEntryStatus::Conflict("hand-axe-boost".to_owned()),
                    description: "Restores exact unadjusted classic tables; incompatible with Hand Axe Balance.".to_owned(),
                    author: Some("Purist Guild".to_owned()),
                    source_label: r"mods\classic-strict\mod.toml".to_owned(),
                    dependencies: vec![],
                    conflicts: vec!["hand-axe-boost".to_owned()],
                    layer_summary: "4 table patches".to_owned(),
                },
                ModEntryView {
                    id: "frost-aura-shader".to_owned(),
                    name: "Frost Aura WGSL".to_owned(),
                    version: "0.4.0".to_owned(),
                    load_order: 50,
                    resolved_rank: None,
                    enabled: false,
                    kinds: ModKindFlags {
                        data: true,
                        wasm: false,
                        rust: false,
                    },
                    status: ModEntryStatus::MissingDependency("shader-core".to_owned()),
                    description: "Custom WGSL tint override for Paladin cold auras.".to_owned(),
                    author: None,
                    source_label: r"mods\frost-aura-shader\mod.toml".to_owned(),
                    dependencies: vec!["shader-core".to_owned()],
                    conflicts: vec![],
                    layer_summary: "1 shader override".to_owned(),
                },
                ModEntryView {
                    id: "minimal-hud-tweak".to_owned(),
                    name: "Minimal HUD Spacing".to_owned(),
                    version: "1.0.0".to_owned(),
                    load_order: 60,
                    resolved_rank: None,
                    enabled: false,
                    kinds: ModKindFlags {
                        data: true,
                        wasm: false,
                        rust: false,
                    },
                    status: ModEntryStatus::Disabled,
                    description: "Subtle JSON layout spacing adjustments for wide displays.".to_owned(),
                    author: Some("UI Crafter".to_owned()),
                    source_label: r"mods\minimal-hud-tweak\mod.toml".to_owned(),
                    dependencies: vec![],
                    conflicts: vec![],
                    layer_summary: "2 JSON patches".to_owned(),
                },
            ],
            patch_overlaps: vec![
                PatchOverlapEntry {
                    target: "data/global/excel/weapons.txt [hax].maxdam".to_owned(),
                    previous_mod: "hand-axe-boost".to_owned(),
                    current_mod: "arcane-loot-wasm".to_owned(),
                    kind: PatchOverlapKind::Composed,
                    previous_value: "10".to_owned(),
                    new_value: "13".to_owned(),
                },
                PatchOverlapEntry {
                    target: "data/local/lng/strings/item-names.json [hax].enUS".to_owned(),
                    previous_mod: "hand-axe-boost".to_owned(),
                    current_mod: "arcane-loot-wasm".to_owned(),
                    kind: PatchOverlapKind::Override,
                    previous_value: "Heavy Hand Axe".to_owned(),
                    new_value: "Arcane Hand Axe".to_owned(),
                },
            ],
        }
    }

    #[test]
    fn layout_panes_fit_within_window_without_overlap_across_resolutions() {
        for [w, h] in [[1280.0, 720.0], [1920.0, 1080.0], [2560.0, 1440.0], [3840.0, 2160.0]] {
            let l = ModsPanelLayout::compute(w, h);
            assert!(l.window.x >= 0.0 && l.window.y >= 0.0, "{w}x{h}: {:?}", l.window);
            assert!(l.window.right() <= w + 0.5 && l.window.bottom() <= h + 0.5, "{w}x{h}: {:?}", l.window);
            assert!(l.list_pane.right() < l.detail_pane.x, "split panes must not overlap");
            assert!(l.list_view.right() < l.list_scrollbar.x, "list scrollbar must sit beside viewport");
            assert!(l.detail_view.right() < l.detail_scrollbar.x, "detail scrollbar must sit beside viewport");
            assert!(l.header_band.bottom() <= l.divider_y + 0.5);
            assert!(l.divider_y < l.list_pane.y);
            assert!(l.list_pane.bottom() < l.status_band.y);
            assert!(l.status_band.bottom() < l.buttons_bar.y);
            assert!(l.buttons_bar.bottom() <= l.window.bottom());
            assert!(l.button_rects[0].right() <= l.button_rects[1].x + 0.5);
            assert!(l.button_rects[1].right() <= l.button_rects[2].x + 0.5);
        }
    }

    #[test]
    fn hit_test_distinguishes_checkbox_toggle_from_row_select_and_respects_scroll() {
        let l = ModsPanelLayout::compute(1920.0, 1080.0);
        // Outside viewport returns None.
        assert_eq!(l.hit_test_list(0.0, 6, [l.list_view.x - 5.0, l.list_view.y + 10.0]), None);
        assert_eq!(l.hit_test_list(0.0, 0, l.list_view.center()), None);

        // Row 0 checkbox vs body.
        let r0 = l.row_rect(0, 0.0);
        let cb0 = l.checkbox_rect(r0);
        assert_eq!(l.hit_test_list(0.0, 6, cb0.center()), Some(ListHit::RowToggle(0)));
        assert_eq!(
            l.hit_test_list(0.0, 6, [cb0.right() + 50.0, r0.center()[1]]),
            Some(ListHit::RowSelect(0))
        );

        // Scrolled down by 2 rows: top of viewport hits row 2.
        let scroll = l.row_height * 2.0;
        let r2 = l.row_rect(2, scroll);
        assert_eq!(
            l.hit_test_list(scroll, 6, [l.list_view.x + 200.0, r2.center()[1]]),
            Some(ListHit::RowSelect(2))
        );
        assert_eq!(
            l.hit_test_list(scroll, 6, l.checkbox_rect(r2).center()),
            Some(ListHit::RowToggle(2))
        );
    }

    #[test]
    fn keyboard_navigation_auto_scrolls_and_emits_toggle_reload_and_close() {
        let mut data = sample_data();
        // Add enough mods to require scrolling at 1920x1080.
        for i in 0..10 {
            data.entries.push(ModEntryView {
                id: format!("extra-mod-{i}"),
                name: format!("Extra Mod {i}"),
                version: "1.0.0".to_owned(),
                load_order: 100 + i as i32,
                resolved_rank: None,
                enabled: false,
                kinds: ModKindFlags { data: true, wasm: false, rust: false },
                status: ModEntryStatus::Disabled,
                description: String::new(),
                author: None,
                source_label: "test".to_owned(),
                dependencies: vec![],
                conflicts: vec![],
                layer_summary: String::new(),
            });
        }

        let mut panel = ModsPanel::default();
        panel.open();
        let vp = [1920, 1080];

        assert_eq!(panel.handle_key(ModsKey::Down, &data, vp), None);
        assert_eq!(panel.selected_id(), Some("arcane-loot-wasm"));
        assert_eq!(
            panel.handle_key(ModsKey::Toggle, &data, vp),
            Some(ModsPanelAction::ToggleMod {
                id: "arcane-loot-wasm".to_owned(),
                enable: false,
            })
        );

        // End jumps to the last mod and scrolls list down.
        assert_eq!(panel.handle_key(ModsKey::End, &data, vp), None);
        assert_eq!(panel.selected_id(), Some("extra-mod-9"));
        assert!(panel.list_scroll() > 0.0, "expected list to scroll to bottom");

        // Home returns to first mod and scrolls back to 0.
        assert_eq!(panel.handle_key(ModsKey::Home, &data, vp), None);
        assert_eq!(panel.selected_id(), Some("hand-axe-boost"));
        assert_eq!(panel.list_scroll(), 0.0);

        // Reload emits Reload action.
        assert_eq!(panel.handle_key(ModsKey::Reload, &data, vp), Some(ModsPanelAction::Reload));

        // Escape closes panel and emits Close.
        assert_eq!(panel.handle_key(ModsKey::Escape, &data, vp), Some(ModsPanelAction::Close));
        assert!(!panel.is_open());
    }

    #[test]
    fn no_mods_flag_disables_toggle_and_reload_and_formats_summary() {
        let mut data = sample_data();
        data.mods_disabled_by_flag = true;
        assert_eq!(data.summary_text(), "Mods disabled (--no-mods)");

        let mut panel = ModsPanel::default();
        panel.open();
        assert_eq!(panel.handle_key(ModsKey::Toggle, &data, [1920, 1080]), None);
        assert_eq!(panel.handle_key(ModsKey::Reload, &data, [1920, 1080]), None);
        assert_eq!(
            panel.handle_key(ModsKey::Escape, &data, [1920, 1080]),
            Some(ModsPanelAction::Close)
        );
    }

    #[test]
    fn reconcile_selection_and_scroll_clamp_handle_removed_mods_cleanly() {
        let mut data = sample_data();
        let mut panel = ModsPanel::default();
        panel.open();
        panel.select_id(&data, "minimal-hud-tweak");
        assert_eq!(panel.selected_id(), Some("minimal-hud-tweak"));

        // Simulate reload where the selected mod was deleted from disk.
        data.entries.retain(|e| e.id != "minimal-hud-tweak");
        panel.reconcile_selection(&data);
        assert_eq!(panel.selected_id(), Some("hand-axe-boost"));

        // Scroll clamp never returns negative or exceeds content - view.
        let clamped = panel.scroll_list_by(5000.0, 2, 600.0, 74.0);
        assert_eq!(clamped, 0.0);

        // Empty list clears selection cleanly.
        data.entries.clear();
        panel.reconcile_selection(&data);
        assert_eq!(panel.selected_id(), None);
    }

    #[test]
    fn status_labels_kind_badges_and_middle_truncation() {
        let data = sample_data();
        assert_eq!(data.enabled_count(), 3);
        assert_eq!(data.summary_text(), "3 enabled / 6 discovered");
        assert_eq!(data.overlaps_for("arcane-loot-wasm").len(), 2);
        assert_eq!(data.overlaps_for("realm-telemetry-rust").len(), 0);

        assert_eq!(
            ModKindFlags { data: true, wasm: true, rust: true }.labels(),
            vec!["DATA", "WASM", "RUST"]
        );
        assert_eq!(ModEntryStatus::Active.short_label(), "Active");
        assert_eq!(ModEntryStatus::Disabled.short_label(), "Disabled");
        assert_eq!(ModEntryStatus::MissingDependency("core".into()).short_label(), "Missing Dep");
        assert_eq!(ModEntryStatus::Conflict("a".into()).short_label(), "Conflict");
        assert_eq!(ModEntryStatus::Error("bad toml".into()).short_label(), "Error");

        let short = shorten_middle_chars("C:/very/long/path/to/diablo/mods/folder", 20);
        assert_eq!(short.chars().count(), 20);
        assert!(short.contains("..."));
    }

    #[cfg(feature = "gpu")]
    #[test]
    #[ignore = "installed game files and a hardware GPU under gpu_run, writes D2R_UI_DUMP_DIR"]
    fn mods_panel_preview_gpu() {
        use crate::assets::{Assets, GameReader};
        use crate::gpu::Renderer;
        use crate::text::Fonts;
        use crate::ui::{Input, Ui, UiState};

        let dir = std::path::PathBuf::from(
            std::env::var_os("D2R_UI_DUMP_DIR").expect("set D2R_UI_DUMP_DIR"),
        );
        std::fs::create_dir_all(&dir).unwrap();
        d2r_assets::gamefiles::require();
        let assets = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();

        let data = sample_data();
        let mut panel = ModsPanel::default();
        panel.open();
        panel.select_id(&data, "arcane-loot-wasm");
        panel.set_status_info("Loaded 3 active mods (1 clean merge, 1 same-cell override).");

        let (w, h) = (1920u32, 1080u32);
        let input = Input::default();
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, w, h);
        let action = panel.draw(&mut ui, &data);
        assert_eq!(action, None);
        let (list, _, _) = ui.finish();
        assert!(!list.quads.is_empty(), "mods panel emitted zero quads");

        // Headless DX12 device & readback.
        fn block_on<F: std::future::Future>(future: F) -> F::Output {
            use std::task::{Context, Poll, Wake, Waker};
            struct Unpark(std::thread::Thread);
            impl Wake for Unpark {
                fn wake(self: std::sync::Arc<Self>) {
                    self.0.unpark();
                }
            }
            let waker = Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
            let mut cx = Context::from_waker(&waker);
            let mut future = std::pin::pin!(future);
            loop {
                if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
                    return value;
                }
                std::thread::park();
            }
        }

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .expect("headless graphics adapter");
        let info = adapter.get_info();
        eprintln!("mods_panel_preview_gpu: {} {:?} {}", info.name, info.backend, info.driver_info);
        assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
        let (device, queue) = block_on(adapter.request_device(&Default::default())).unwrap();
        let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
        let backdrop = [24u8, 22, 20, 255].repeat((w * h) as usize);
        let rgba = renderer
            .composite_rgba(&device, &queue, &backdrop, w, h, &list, &fonts.atlas)
            .expect("mods panel GPU readback");

        let out_path = dir.join("mods-panel-preview.png");
        let file = std::fs::File::create(&out_path).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
        writer.finish().unwrap();
        assert!(rgba.chunks_exact(4).any(|p| p[0] > 100), "dark preview frame");
        eprintln!("wrote {}", out_path.display());
    }
}
