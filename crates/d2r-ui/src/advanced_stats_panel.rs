//! The Advanced Stats panel opened by the character panel's `AdvancedStats` button, drawn from its installed HD layout.
//! Shared by the offline host and the live client. It shows only stat values the product publishes and that the
//! installed tables can word exactly; nothing is estimated.
//!
//! SOURCE (installed `data/global/ui/layouts/advancedstatspanelhd.json`, host 3.3.93847, through [`Assets::layout`] and
//! `_profilehd.json`):
//! - root `AdvancedStatsPanel`: `rect` (1398, -651) with no size, `anchor` `$LeftPanelAnchor`, `defaultWidget`
//!   `ScrollBar`, `textPadding` 16.
//! - children in drawing order: `Background` (`PANEL\AdvancedCharacterSheet\AdvancedCharacterSheet_BG`),
//!   `ClickCatcher` (875 x 1500), `ScrollBackground` (`..._ScrollBar` at (765, 150)), the `ScrollControllerWidget`
//!   `ScrollBar` ((765, 160) 36 x 1233, no arrows, bar `..._ScrollIndicator`, view `ListContainer`), `Title`
//!   (`@AdvancedStats`, `$StyleTitleBlock`), the vertical `ListWidget` `ListContainer` ((148, 212) 576 x 1231) with the
//!   row template `OptionTemplate` ((0, 10) 576 x 70) holding the `NineTileImageWidget` `TextContainer`
//!   (`..._Cell`, 576 x 0, `tileScale` 1) and the `TextBoxWidget` `StatText` ((20, 0) 516 x 50, `$FontColorWhite`,
//!   `$SmallFontSize`, centred, `lineWrap`, `pipeCharacterBehavior` `handle`), and `CloseButton`
//!   (`PANEL\closebtn_4x` at (791, 10), hovered frame 3, `PanelManager:ClosePanel:AdvancedStatsPanel`, `@strClose`,
//!   `cursor_close_window_hd`).
//! - STATIC: the root x 1398 = `$LeftPanelRect` x 236 + width 1162, so the panel sits against the right edge of the
//!   character panel, under the same anchor.
//! - The layout holds no stat list: which stats are shown, their order and their wording are not in any installed
//!   layout or `ui.json` key (searched 2026-11-27).
//!
//! Row wording and order (installed tables + a public pre-release screenshot):
//! - `itemstatcost.txt` `descfunc` 19 rows name an `item-modifiers.json` format string in `descstrpos` /
//!   `descstrneg`, e.g. `item_fastercastrate` (105) `ModStr4v` "%+d%% Faster Cast Rate". Public documentation of the
//!   D2R data format describes `descfunc` 19 as that string formatted with the stat value. Only those rows, with at
//!   most one integer conversion, are worded here; every other stat is not rendered ([`StatDescriptions::line`]).
//! - Public retail-build screenshot (BlizzConline 2021, pre-release, PureDiablo "The advanced stats screen"): its 18
//!   visible rows are exactly these strings with the value inserted (27 "Regenerate Mana 95%" .. 105 "+70% Faster
//!   Cast Rate", 118 "Half Freeze Duration", 335 "-45% to Enemy Cold Resistance") and stand in ascending stat id
//!   order, not `descpriority`. Ascending id is the order callers pass. Final-build parity is a HYPOTHESIS.
//! - A value of 0 gives no row: a statlist keeps no stat with value 0 (legacy code reconstruction,
//!   `STATLIST_SetStat`), and the panel lists the bonuses that apply (public description).
//! - The values are totals over the player's base, item and skill stat lists (public description: "a list of all
//!   the bonuses applied by your gear"). The attribute messages 0x1D / 0x1E / 0x1F carry the base value only (legacy
//!   code reconstruction, D2Common #10513), so a caller with only those values has no total to pass.
//!
//! STATIC / HYPOTHESIS:
//! - Child rects are relative to their parent (same rule as the character panel).
//! - Row pitch = `OptionTemplate` y + height (10 + 70); the cell fills the template height because its own height is
//!   0; `StatText` keeps its written rect inside the row.
//! - Scroll amounts: the layout names none; the options panel's fallbacks are used (wheel 90, button 60, 100 ms).
//! - Closing the character panel closes this panel ([`AdvancedStatsPanel::follow`]), because it is placed against it.
//!
//! UNRESOLVED: the final-build stat list (which stats are left out, e.g. the character panel's own); the row text
//! colour (screenshot: blue, installed `StatText`: `$FontColorWhite`); `lineWrap` (a line wider than `StatText` is drawn on one line);
//! `pipeCharacterBehavior` `handle`; `textPadding`; `defaultWidget` (controller focus); whether a right-side panel
//! closes it; the controller layout (`controller/advancedstatspanelhd.json`) is not read.
use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::assets::Assets;
use crate::character_panel::{PanelAction, PanelPointer};
use crate::draw::Rect;
use crate::jsonc::{self, LRect, Profile};
use crate::style::style_of;
use crate::text::Style;
use crate::ui::{Frames, ScrollParts, Ui, id};

pub const LAYOUT: &str = "advancedstatspanelhd.json";
pub const ITEMSTATCOST: &str = "data/global/excel/itemstatcost.txt";
pub const ITEM_MODIFIERS: &str = "data/local/lng/strings/item-modifiers.json";
/// Click message of the close button (SOURCE); the panel also closes itself.
pub const CLOSE_MESSAGE: &str = "PanelManager:ClosePanel:AdvancedStatsPanel";
/// `itemstatcost.txt` `descfunc` whose string is formatted with the value (public documentation).
pub const DESCFUNC_FORMAT: u8 = 19;

/// An `ImageWidget` of the layout.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub file: String,
    /// relative to the panel origin
    pub at: [f32; 2],
    pub frame: u32,
}

/// A `TextBoxWidget` of the layout.
#[derive(Clone, Debug)]
pub struct TextBox {
    pub rect: LRect,
    /// the layout `text` (an `@` key), if any
    pub text: Option<String>,
    pub style: Style,
}

/// The `NineTileImageWidget` row background.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub file: String,
    /// relative to the row
    pub rect: LRect,
    pub tile_scale: f32,
}

#[derive(Clone, Debug)]
pub struct CloseButton {
    pub at: [f32; 2],
    pub file: String,
    pub frames: Frames,
    pub tooltip: Option<String>,
    pub sound: Option<String>,
    pub message: Option<String>,
    pub fields: Value,
}

/// The installed panel.
#[derive(Clone, Debug)]
pub struct AdvancedStatsLayout {
    pub anchor: [f32; 2],
    /// offset from the anchor (the layout gives no size)
    pub rect: LRect,
    pub text_padding: Option<f32>,
    pub background: Option<Image>,
    pub click_catcher: LRect,
    pub scroll_background: Option<Image>,
    pub scroll_bar: LRect,
    pub scroll: ScrollParts,
    pub title: Option<TextBox>,
    /// `ListContainer`, relative to the panel
    pub list: LRect,
    /// `OptionTemplate`, relative to the list
    pub row: LRect,
    pub cell: Option<Cell>,
    /// `StatText`, relative to the row
    pub stat_text: TextBox,
    pub close: Option<CloseButton>,
}

fn image(f: &Value) -> Option<Image> {
    let file = f.get("filename").and_then(Value::as_str).filter(|s| !s.is_empty())?;
    let r = jsonc::rect_of(f.get("rect"));
    Some(Image { file: file.to_string(), at: [r.x, r.y], frame: jsonc::num(f.get("frame")).unwrap_or(0.) as u32 })
}

fn text_box(f: &Value) -> TextBox {
    TextBox {
        rect: jsonc::rect_of(f.get("rect")),
        text: f.get("text").and_then(Value::as_str).map(str::to_string),
        style: style_of(f.get("style").filter(|s| s.is_object()).unwrap_or(&Value::Null)),
    }
}

fn scroll_parts(f: &Value) -> ScrollParts {
    let s = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    ScrollParts {
        background: String::new(),
        up: s("upArrowFilepath"),
        down: s("downArrowFilepath"),
        thumb: s("barFilepath"),
        // HYPOTHESIS: the layout names no amounts; the options panel's fallbacks
        wheel_amount: jsonc::num(f.get("wheelScrollAmount")).unwrap_or(90.),
        button_amount: jsonc::num(f.get("buttonScrollAmount")).unwrap_or(60.),
        button_delay_s: jsonc::num(f.get("buttonScrollDelayMS")).unwrap_or(100.) / 1000.,
        wheel_sound: f.get("wheelScrollSound").and_then(Value::as_str).map(str::to_string),
        button_sound: f.get("buttonScrollSound").and_then(Value::as_str).map(str::to_string),
    }
}

impl AdvancedStatsLayout {
    pub fn load(assets: &Assets) -> Result<Self, String> {
        Self::from_tree(&assets.layout(LAYOUT), &assets.profile)
    }

    pub fn from_tree(tree: &Value, profile: &Profile) -> Result<Self, String> {
        if tree.get("type").and_then(Value::as_str) != Some("AdvancedStatsPanel") {
            return Err(format!("{LAYOUT}: no AdvancedStatsPanel"));
        }
        let root = tree.get("fields").map(|f| profile.resolve(f)).unwrap_or(Value::Null);
        let get = |name: &str| jsonc::fields(tree, profile, name);
        let need = |name: &str| get(name).ok_or_else(|| format!("{LAYOUT}: no {name}"));
        let list = need("ListContainer")?;
        let row = need("OptionTemplate")?;
        let stat_text = need("StatText")?;
        let bar = need("ScrollBar")?;
        let close = get("CloseButton").and_then(|f| {
            let file = f.get("filename").and_then(Value::as_str)?.to_string();
            let r = jsonc::rect_of(f.get("rect"));
            let d = Frames::default();
            let frame = |k: &str, v: u32| jsonc::num(f.get(k)).map_or(v, |n| n as u32);
            let s = |k: &str| f.get(k).and_then(Value::as_str).filter(|s| !s.is_empty() && *s != "none").map(str::to_string);
            Some(CloseButton {
                at: [r.x, r.y],
                file,
                frames: Frames { normal: frame("frame", d.normal), pressed: frame("pressedFrame", d.pressed), disabled: frame("disabledFrame", d.disabled), hovered: frame("hoveredFrame", d.hovered) },
                tooltip: s("tooltipString"),
                sound: s("sound"),
                message: s("onClickMessage"),
                fields: f,
            })
        });
        Ok(AdvancedStatsLayout {
            anchor: jsonc::xy_of(root.get("anchor")),
            rect: jsonc::rect_of(root.get("rect")),
            text_padding: jsonc::num(root.get("textPadding")),
            background: get("Background").as_ref().and_then(image),
            click_catcher: get("ClickCatcher").map(|f| jsonc::rect_of(f.get("rect"))).unwrap_or_default(),
            scroll_background: get("ScrollBackground").as_ref().and_then(image),
            scroll_bar: jsonc::rect_of(bar.get("rect")),
            scroll: scroll_parts(&bar),
            title: get("Title").as_ref().map(text_box),
            list: jsonc::rect_of(list.get("rect")),
            row: jsonc::rect_of(row.get("rect")),
            cell: get("TextContainer").and_then(|f| {
                let file = f.get("filename").and_then(Value::as_str)?.to_string();
                Some(Cell { file, rect: jsonc::rect_of(f.get("rect")), tile_scale: jsonc::num(f.get("tileScale")).unwrap_or(1.) })
            }),
            stat_text: text_box(&stat_text),
            close,
        })
    }

    /// Distance between two rows (HYPOTHESIS: template y + height).
    pub fn row_pitch(&self) -> f32 {
        self.row.y + self.row.h
    }
}

/// The wording columns of one `itemstatcost.txt` row with its `item-modifiers.json` strings (enUS).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatDescription {
    pub stat: String,
    pub func: Option<u8>,
    pub priority: Option<i32>,
    pub pos_key: String,
    pub neg_key: String,
    /// `None`: the key is blank or not in `item-modifiers.json`.
    pub pos: Option<String>,
    pub neg: Option<String>,
}

/// `itemstatcost.txt` wording by stat id (`*ID`).
#[derive(Clone, Debug, Default)]
pub struct StatDescriptions {
    rows: BTreeMap<u16, StatDescription>,
    /// Also word `descfunc` 29 rows (e.g. `damageresist` "Physical Damage Received Reduced by %d%%").
    allow_descfunc_29: bool,
}

/// The enUS text of a strings table (`[{ "Key", "enUS", .. }]`).
pub fn strings_en(json: &str) -> Result<HashMap<String, String>, String> {
    let v: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let rows = v.as_array().ok_or("strings table is not an array")?;
    Ok(rows
        .iter()
        .filter_map(|r| Some((r.get("Key")?.as_str()?.to_string(), r.get("enUS")?.as_str()?.to_string())))
        .collect())
}

/// Formats an installed C format string with one integer: `%d` / `%i`, `%+d` / `%+i`, `%u` (non-negative only) and
/// `%%`. `None` for any other conversion or more than one value (not worded rather than guessed).
pub fn format_value(template: &str, value: i32) -> Option<String> {
    let mut out = String::new();
    let mut used = false;
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let plus = match chars.peek() {
            Some('%') => {
                chars.next();
                out.push('%');
                continue;
            }
            Some('+') => {
                chars.next();
                true
            }
            _ => false,
        };
        let conv = chars.next()?;
        if used {
            return None;
        }
        used = true;
        match conv {
            'd' | 'i' if plus => out.push_str(&format!("{value:+}")),
            'd' | 'i' => out.push_str(&value.to_string()),
            'u' if !plus && value >= 0 => out.push_str(&value.to_string()),
            _ => return None,
        }
    }
    Some(out)
}

impl StatDescriptions {
    /// `read` is any installed-file reader (`data/...` path -> bytes).
    pub fn load(read: impl Fn(&str) -> Result<Vec<u8>, String>) -> Result<Self, String> {
        let isc = read(ITEMSTATCOST).map_err(|e| format!("{ITEMSTATCOST}: {e}"))?;
        let mods = read(ITEM_MODIFIERS).map_err(|e| format!("{ITEM_MODIFIERS}: {e}"))?;
        let strings = strings_en(&String::from_utf8_lossy(&mods)).map_err(|e| format!("{ITEM_MODIFIERS}: {e}"))?;
        Self::parse(&String::from_utf8_lossy(&isc), &strings)
    }

    pub fn parse(itemstatcost_txt: &str, strings: &HashMap<String, String>) -> Result<Self, String> {
        Self::parse_inner(itemstatcost_txt, strings, false)
    }

    /// Parses `itemstatcost.txt` keyed by `*ID` (allowing D2R 3.x `*ID` gaps such as row 212
    /// having `*ID` 213) and enables `descfunc` 29 wording (`damageresist`).
    pub fn parse_by_id(itemstatcost_txt: &str, strings: &HashMap<String, String>) -> Result<Self, String> {
        Self::parse_inner(itemstatcost_txt, strings, true)
    }

    fn parse_inner(itemstatcost_txt: &str, strings: &HashMap<String, String>, by_id: bool) -> Result<Self, String> {
        let mut lines = itemstatcost_txt.trim_start_matches('\u{feff}').lines();
        let header: Vec<&str> = lines.next().unwrap_or("").split('\t').map(str::trim).collect();
        let col = |name: &str| header.iter().position(|h| *h == name).ok_or_else(|| format!("itemstatcost.txt has no `{name}` column"));
        let (stat, star, func, prio, pos, neg) = (col("Stat")?, col("*ID").ok(), col("descfunc")?, col("descpriority")?, col("descstrpos")?, col("descstrneg")?);
        let mut rows = BTreeMap::new();
        for (i, line) in lines.filter(|l| !l.trim().is_empty()).enumerate() {
            let r: Vec<&str> = line.split('\t').map(str::trim).collect();
            let cell = |c: usize| r.get(c).copied().unwrap_or("");
            let id = match star.map(cell).filter(|s| !s.is_empty()) {
                Some(s) => {
                    let parsed = s.parse::<u16>().map_err(|_| format!("itemstatcost.txt row {i} has `*ID` {s}"))?;
                    if !by_id && usize::from(parsed) != i {
                        return Err(format!("itemstatcost.txt row {i} has `*ID` {s}"));
                    }
                    parsed
                }
                None => u16::try_from(i).map_err(|_| format!("itemstatcost.txt row {i}: too many rows"))?,
            };
            let key = |c: usize| cell(c).to_string();
            let text = |k: &str| (!k.is_empty()).then(|| strings.get(k).cloned()).flatten();
            rows.insert(
                id,
                StatDescription {
                    stat: key(stat),
                    func: cell(func).parse().ok(),
                    priority: cell(prio).parse().ok(),
                    pos: text(cell(pos)),
                    neg: text(cell(neg)),
                    pos_key: key(pos),
                    neg_key: key(neg),
                },
            );
        }
        Ok(Self { rows, allow_descfunc_29: by_id })
    }

    pub fn get(&self, stat: u16) -> Option<&StatDescription> {
        self.rows.get(&stat)
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row text of a published value: only `descfunc` 19 (and `descfunc` 29 when parsed with
    /// [`Self::parse_by_id`]) with an installed `descstrpos` string; `None` = not rendered.
    pub fn line(&self, stat: u16, value: i32) -> Option<String> {
        if value == 0 {
            return None;
        }
        let d = self.get(stat)?;
        if d.func == Some(DESCFUNC_FORMAT) {
            if value < 0 && d.neg_key != d.pos_key {
                return None;
            }
            return format_value(d.pos.as_ref()?, value);
        }
        if self.allow_descfunc_29 && d.func == Some(29) {
            let tmpl = if value < 0 { d.neg.as_ref()? } else { d.pos.as_ref()? };
            return format_value(tmpl, value.saturating_abs());
        }
        None
    }
}

/// A request from the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvancedStatsAction {
    Close,
}

/// Open state; the character panel's `ToggleAdvancedStats` opens and closes it ([`AdvancedStatsPanel::follow`]).
#[derive(Default)]
pub struct AdvancedStatsPanel {
    open: bool,
    pointer: PanelPointer,
}

impl AdvancedStatsPanel {
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.cancel_pointer();
            self.open = open;
        }
    }
    pub fn toggle(&mut self) {
        self.set_open(!self.open);
    }

    /// Disarm the previous gesture and hover before the next draw, while keeping the panel open.
    pub fn cancel_pointer(&mut self) {
        self.pointer.invalidate();
    }

    /// Binding to the character panel, called every frame after its `draw`: `ToggleAdvancedStats` toggles; a closed
    /// character panel closes this one (HYPOTHESIS, module note).
    pub fn follow(&mut self, character_action: Option<PanelAction>, character_open: bool) {
        if character_action == Some(PanelAction::ToggleAdvancedStats) {
            self.toggle();
        }
        if !character_open {
            self.set_open(false);
        }
    }

    /// Panel origin in output pixels: the layout anchor (fraction of the output) plus the rect offset.
    pub fn origin(ui: &Ui<'_>, layout: &AdvancedStatsLayout) -> [f32; 2] {
        ui.anchored(layout.anchor, [layout.rect.x, layout.rect.y])
    }

    /// The panel's mouse area (its `ClickCatcher`) in output pixels.
    pub fn bounds(ui: &Ui<'_>, layout: &AdvancedStatsLayout) -> Rect {
        let o = Self::origin(ui, layout);
        let c = layout.click_catcher;
        Rect::new(o[0] + ui.px(c.x), o[1] + ui.px(c.y), ui.px(c.w), ui.px(c.h))
    }

    /// Draws the open panel with the published `(stat id, value)` pairs in the given order; pairs the tables cannot
    /// word are skipped. Returns the clicked request.
    pub fn draw(&mut self, ui: &mut Ui<'_>, layout: &AdvancedStatsLayout, descs: &StatDescriptions, stats: &[(u16, i32)]) -> Option<AdvancedStatsAction> {
        let bounds = self.open.then(|| Self::bounds(ui, layout));
        let pointer_before = self.pointer.begin(ui, bounds);
        if !self.open {
            return None;
        }
        let o = Self::origin(ui, layout);
        let s = ui.scale;
        let px = |r: LRect| Rect::new(o[0] + r.x * s, o[1] + r.y * s, r.w * s, r.h * s);
        let at = |p: [f32; 2]| [o[0] + p[0] * s, o[1] + p[1] * s];
        let assets = ui.assets;
        if let Some(bg) = &layout.background {
            ui.image(&bg.file, bg.frame, at(bg.at), [1.; 4]);
        }
        ui.interact(id(&["advanced_stats", "click_catcher"]), px(layout.click_catcher), true);
        if let Some(sb) = &layout.scroll_background {
            ui.image(&sb.file, sb.frame, at(sb.at), [1.; 4]);
        }
        let lines: Vec<String> = stats.iter().filter_map(|&(stat, value)| descs.line(stat, value)).collect();
        let view = px(layout.list);
        let pitch = layout.row_pitch() * s;
        let off = ui.scroll("advanced_stats/scroll", &layout.scroll, view, pitch * lines.len() as f32, px(layout.scroll_bar));
        if let Some(t) = &layout.title {
            let shown = t.text.as_deref().map(|k| assets.text(k)).unwrap_or_default();
            ui.text(&shown, &t.style, px(t.rect));
        }
        ui.push_clip(view);
        let row = layout.row;
        let wrap_on = std::env::var("D2R_ADV_STATS_WRAP").map_or(true, |v| v.trim() != "0");
        for (i, line) in lines.iter().enumerate() {
            let y = view.y + pitch * i as f32 - off + row.y * s;
            let r = Rect::new(view.x + row.x * s, y, row.w * s, row.h * s);
            if r.bottom() < view.y || r.y > view.bottom() {
                continue;
            }
            if let Some(c) = &layout.cell {
                let h = if c.rect.h > 0. { c.rect.h } else { row.h };
                ui.nine_tile(&c.file, Rect::new(r.x + c.rect.x * s, r.y + c.rect.y * s, c.rect.w * s, h * s), c.tile_scale);
            }
            let tr = layout.stat_text.rect;
            let text_box = Rect::new(r.x + tr.x * s, r.y + tr.y * s, tr.w * s, tr.h * s);
            if wrap_on {
                let wrapped = crate::skill_tree_panel::game_wrap_lines(ui, line, &layout.stat_text.style, text_box.w);
                let line_h = ui.line_h(&layout.stat_text.style);
                let cell_h = row.h * s;
                let total_h = line_h * wrapped.len() as f32;
                let top = r.y + (cell_h - total_h) * 0.5;
                let centered = layout.stat_text.style.align(layout.stat_text.style.h, crate::text::VAlign::Center);
                for (k, part) in wrapped.iter().enumerate() {
                    ui.text(part, &centered, Rect::new(text_box.x, top + line_h * k as f32, text_box.w, line_h));
                }
            } else {
                ui.text(line, &layout.stat_text.style, text_box);
            }
        }
        ui.pop_clip();
        let mut action = None;
        if let Some(c) = &layout.close
            && let Some(sh) = ui.sheet(&c.file)
        {
            let p = at(c.at);
            let r = Rect::new(p[0], p[1], ui.px(sh.frame_w as f32), ui.px(sh.h as f32));
            let resp = ui.interact(id(&["advanced_stats", "close"]), r, true);
            let frame = if resp.held { c.frames.pressed } else if resp.hovered { c.frames.hovered } else { c.frames.normal };
            ui.image_in(&sh, frame, r, [1.; 4]);
            if resp.clicked {
                if let Some(snd) = &c.sound {
                    ui.sounds.push(snd.clone());
                }
                action = Some(AdvancedStatsAction::Close);
            }
            if let Some(t) = &c.tooltip {
                let style = crate::options::tip_style(ui, &c.fields);
                ui.tooltip(id(&["advanced_stats", "close", "tip"]), r, &assets.text(t), &style);
            }
        }
        self.pointer.finish(ui, pointer_before);
        if action == Some(AdvancedStatsAction::Close) {
            self.set_open(false);
        }
        action
    }
}

#[cfg(test)]
mod tests;
