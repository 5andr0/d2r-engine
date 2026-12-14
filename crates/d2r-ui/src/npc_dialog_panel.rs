//! ui: the town NPC dialog from the installed HD layouts. The host's presenter (`d2r-client`
//! `presentation::npc_menu`) owns the rows, the clicks and the requests; this module only reads the layouts and
//! draws.
//!
//! SOURCE (installed, frozen host 3.3.93847; read locally from the CASC storage; wiki page
//! `Technical/NPC dialog panel`):
//! - `npcdialogpanelhd.json` `NpcDialogPanel` (the interaction menu and the Talk submenu):
//!   - `rect` (400, 400) with width and height 0 (sized to its content), `verticalOffset` 20, `priority` 20;
//!   - `padding` 32 / 24 / 32 / 24, `listEntryPadding` (0, 10);
//!   - `listStyle`: white, `$StyleNPCDialogueSize` (= `$MediumFontSize`), centred, no line wrap;
//!   - children:
//!     - `ClickCatcher`;
//!     - `DialogBorder`: `NineTileImageWidget` `PANEL/TooltipBorder/TooltipBorder`, background black 0.70, tile
//!       scale 1;
//!     - `Templates`:
//!       - `TextTemplate`: `$FontColorGoldYellow`, centred;
//!       - `ButtonTemplate` (`PANEL\Modals\Modal_Button`, `@ok`);
//!       - `ListTemplate`: a hover list with `DialogMessage:ListItemClicked` and `selectionChangedSound`
//!         `cursor_pass`; `ItemTemplate` with base `$FontColorWhite` and hovered `$FontColorBlue`.
//! - `scrollspeechpanelhd.json` `ScrollSpeechPanel` (a said line):
//!   - anchor (0.5, 0), `rect` (`$ScrollSpeechOffset` -400, 50) 800 x 325, `scrollStartOffset` -80, `priority` 101;
//!   - `DialogBorder`: the same nine-tile, 800 (`$ScrollSpeechBorderWidth`) x 345;
//!   - `ScrollSpeechWidget` at (50, 8), 700 (`$ScrollSpeechWidth`) x 330:
//!     - `onSpeechOverMessage` `DialogMessage:ScrollingTextEnd`, `scrollRate` `$ScrollSpeechSpeed` (-0.575);
//!     - `ScrollingText` at (0, 330), 700 wide, `$StyleScrollingSpeech` (Formal, white, `$MediumFontSize`, left,
//!       line wrap);
//!   - `ScrollController` at (-33, 28) from the border's right edge, 26 x 290: the front-end arrows,
//!     `PauseMenu\VerticalIndicator`, wheel 30, buttons 150.
//!
//! HYPOTHESIS:
//! - Rows are stacked with `listEntryPadding.y` between them.
//! - The title is drawn with `TextTemplate`.
//! - Disabled rows keep the base colour and are not highlighted.
//! - The nine-tile background fills the rect inset by 12 layout units, the crate preview's rule.
//! - `scrollStartOffset` is the initial scroll, so the text starts 80 units above its rect y.
//! - The arrows repeat every 100 ms, the crate's fallback.
//!
//! UNRESOLVED (not applied):
//! - where the dialog sits at run time: the installed rect, `verticalOffset` and the NPC's screen position. The
//!   presenter keeps its own AUTHORED anchor.
//! - how `$ScrollSpeechSpeed` relates to the classic per-line rate (classic D2Client `Text.cpp`: a leading number on
//!   the string, offset = (ms / 4) x rate / 1024 px, default 8; legacy code reconstruction). The panel scrolls upward
//!   at `(-scrollRate) * 60` layout units/s until the text leaves the view top (`DialogMessage:ScrollingTextEnd`),
//!   unless the user scrolls manually with the wheel or scroll bar.
//! - `isFullscreenScroll`, the disabled-row colour, `ButtonTemplate` use.

use serde_json::Value;

use crate::assets::Assets;
use crate::draw::Rect;
use crate::jsonc::{self, color_of, num, rect_of, xy_of, LRect, Profile};
use crate::style::style_of;
use crate::text::{HAlign, Style, VAlign};
use crate::ui::{id, ScrollParts, Ui};

pub const DIALOG_LAYOUT: &str = "npcdialogpanelhd.json";
pub const SPEECH_LAYOUT: &str = "scrollspeechpanelhd.json";
/// Background inset under the nine-tile (module HYPOTHESIS), layout units.
const BORDER_INSET: f32 = 12.;
/// Arrow repeat when the layout names none (module HYPOTHESIS), seconds.
const BUTTON_DELAY_S: f32 = 0.1;

/// A `NineTileImageWidget` with its background colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Border {
    pub sheet: String,
    pub background: [f32; 4],
    pub tile_scale: f32,
}

impl Border {
    fn of(f: &Value) -> Option<Self> {
        Some(Border {
            sheet: f.get("filename")?.as_str()?.to_string(),
            background: color_of(f.get("backgroundColor")).unwrap_or([0.; 4]),
            tile_scale: num(f.get("tileScale")).unwrap_or(1.),
        })
    }

    /// Background (module HYPOTHESIS for the inset) and the nine tiles over `r`.
    pub fn draw(&self, ui: &mut Ui<'_>, r: Rect) {
        if self.background[3] > 0. {
            let t = ui.px(BORDER_INSET);
            ui.fill(Rect::new(r.x + t, r.y + t, (r.w - 2. * t).max(0.), (r.h - 2. * t).max(0.)), self.background);
        }
        ui.nine_tile(&self.sheet, r, self.tile_scale);
    }
}

/// The installed `NpcDialogPanel` (module note).
#[derive(Clone, Debug)]
pub struct DialogLayout {
    /// Installed rect (its run-time placement is UNRESOLVED).
    pub rect: LRect,
    pub vertical_offset: f32,
    /// left, top, right, bottom
    pub padding: [f32; 4],
    /// `listEntryPadding.y`
    pub entry_gap: f32,
    pub list: Style,
    pub base: [f32; 4],
    pub hovered: [f32; 4],
    pub title: Style,
    pub border: Border,
    pub hover_sound: Option<String>,
}

/// The installed `ScrollSpeechPanel` (module note).
#[derive(Clone, Debug)]
pub struct SpeechLayout {
    pub anchor: [f32; 2],
    pub rect: LRect,
    pub border: Border,
    /// relative to the panel
    pub border_rect: LRect,
    /// `ScrollSpeechWidget`, relative to the border
    pub view: LRect,
    /// `ScrollingText` rect y and width, relative to the view
    pub text_y: f32,
    pub text_w: f32,
    pub style: Style,
    pub scroll_start_offset: f32,
    /// Layout units per 60 Hz frame (`$ScrollSpeechSpeed`, negative = upward).
    pub scroll_rate: f32,
    /// relative to the border's right edge (`ScrollBarBackground` anchor x 1)
    pub controller: LRect,
    pub parts: ScrollParts,
}

fn widget<'a>(tree: &'a Value, name: &str) -> Result<&'a Value, String> {
    jsonc::find(tree, name).ok_or_else(|| format!("widget {name} missing"))
}

fn fields(tree: &Value, profile: &Profile, name: &str) -> Result<Value, String> {
    widget(tree, name)?;
    Ok(jsonc::fields(tree, profile, name).unwrap_or(Value::Null))
}

impl DialogLayout {
    pub fn load(assets: &Assets) -> Result<Self, String> {
        Self::from_tree(&assets.layout(DIALOG_LAYOUT), &assets.profile)
    }

    pub fn from_tree(tree: &Value, profile: &Profile) -> Result<Self, String> {
        if tree.get("type").and_then(Value::as_str) != Some("NpcDialogPanel") {
            return Err(format!("{DIALOG_LAYOUT}: not an NpcDialogPanel"));
        }
        let f = profile.resolve(tree.get("fields").unwrap_or(&Value::Null));
        let pad = f.get("padding");
        let p = |k: &str| num(pad.and_then(|p| p.get(k))).unwrap_or(0.);
        let border = Border::of(&fields(tree, profile, "DialogBorder")?).ok_or("DialogBorder has no filename")?;
        let item = fields(tree, profile, "ItemTemplate")?;
        let list = style_of(f.get("listStyle").unwrap_or(&Value::Null));
        let title = style_of(fields(tree, profile, "TextTemplate")?.get("style").unwrap_or(&Value::Null));
        let hover_sound = fields(tree, profile, "ListTemplate")?.get("selectionChangedSound").and_then(Value::as_str).map(str::to_string);
        Ok(DialogLayout {
            rect: rect_of(f.get("rect")),
            vertical_offset: num(f.get("verticalOffset")).unwrap_or(0.),
            padding: [p("left"), p("top"), p("right"), p("bottom")],
            entry_gap: xy_of(f.get("listEntryPadding"))[1],
            base: color_of(item.get("baseColor")).unwrap_or(list.color),
            hovered: color_of(item.get("hoveredColor")).unwrap_or(list.color),
            list,
            title,
            border,
            hover_sound,
        })
    }
}

impl SpeechLayout {
    pub fn load(assets: &Assets) -> Result<Self, String> {
        Self::from_tree(&assets.layout(SPEECH_LAYOUT), &assets.profile)
    }

    pub fn from_tree(tree: &Value, profile: &Profile) -> Result<Self, String> {
        if tree.get("type").and_then(Value::as_str) != Some("ScrollSpeechPanel") {
            return Err(format!("{SPEECH_LAYOUT}: not a ScrollSpeechPanel"));
        }
        let f = profile.resolve(tree.get("fields").unwrap_or(&Value::Null));
        let b = fields(tree, profile, "DialogBorder")?;
        let border = Border::of(&b).ok_or("DialogBorder has no filename")?;
        let view = fields(tree, profile, "ScrollSpeechWidget")?;
        let text = fields(tree, profile, "ScrollingText")?;
        let c = fields(tree, profile, "ScrollController")?;
        let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let text_rect = rect_of(text.get("rect"));
        Ok(SpeechLayout {
            anchor: xy_of(f.get("anchor")),
            rect: rect_of(f.get("rect")),
            border,
            border_rect: rect_of(b.get("rect")),
            view: rect_of(view.get("rect")),
            text_y: text_rect.y,
            text_w: text_rect.w,
            style: style_of(text.get("style").unwrap_or(&Value::Null)),
            scroll_start_offset: num(f.get("scrollStartOffset")).unwrap_or(0.),
            scroll_rate: num(view.get("scrollRate")).unwrap_or(0.),
            controller: rect_of(c.get("rect")),
            parts: ScrollParts {
                background: String::new(),
                up: s("upArrowFilepath"),
                down: s("downArrowFilepath"),
                thumb: s("barFilepath"),
                wheel_amount: num(c.get("wheelScrollAmount")).unwrap_or(0.),
                button_amount: num(c.get("buttonScrollAmount")).unwrap_or(0.),
                button_delay_s: num(c.get("buttonScrollDelayMS")).map_or(BUTTON_DELAY_S, |ms| ms / 1000.),
                wheel_sound: c.get("wheelScrollSound").and_then(Value::as_str).map(str::to_string),
                button_sound: c.get("buttonScrollSound").and_then(Value::as_str).map(str::to_string),
            },
        })
    }
}

/// One row of the dialog list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogRow<'a> {
    pub text: &'a str,
    /// Clickable (highlighted when hovered); a disabled row is drawn in the base colour.
    pub enabled: bool,
}

/// The dialog box size in pixels for rows of the given widths (module note): the padding around the widest row,
/// `rows` lines with `gap` between them.
pub fn dialog_size(widest: f32, rows: usize, line_h: f32, gap: f32, pad: [f32; 4]) -> [f32; 2] {
    let n = rows as f32;
    [widest + pad[0] + pad[2], pad[1] + pad[3] + n * line_h + (n - 1.).max(0.) * gap]
}

/// The box centred on `anchor` x with its bottom at `anchor` y, inside the output (the presenter's AUTHORED anchor).
pub fn place_over(anchor: [f32; 2], size: [f32; 2], out: [f32; 2]) -> Rect {
    let x = (anchor[0] - size[0] * 0.5).clamp(0., (out[0] - size[0]).max(0.));
    let y = (anchor[1] - size[1]).clamp(0., (out[1] - size[1]).max(0.));
    Rect::new(x, y, size[0], size[1])
}

/// The row band under `y` (each band is a line plus the gap below it); None above the first row or past the last.
pub fn row_at(y: f32, first_top: f32, line_h: f32, gap: f32, rows: usize) -> Option<usize> {
    let band = line_h + gap;
    if y < first_top || band <= 0. {
        return None;
    }
    let i = ((y - first_top) / band).floor() as usize;
    (i < rows).then_some(i)
}

/// The dialog's hover state between frames (the hover sound plays on a change).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DialogState {
    hovered: Option<usize>,
}

/// What [`draw_dialog`] drew.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DialogDrawn {
    pub rect: Rect,
    /// The enabled row under the cursor (an index into the rows passed).
    pub hovered: Option<usize>,
}

/// Draws `drawable` on the top layer (the provisional box's layer), restoring the layers afterwards.
fn on_top<R>(ui: &mut Ui<'_>, drawable: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    std::mem::swap(&mut ui.list, &mut ui.top);
    let r = drawable(ui);
    std::mem::swap(&mut ui.list, &mut ui.top);
    r
}

/// Draws the dialog with `title` (gold, `TextTemplate`) and `rows` (white, the enabled hovered row blue) over the
/// presenter's `anchor`. `input`: false while a modal holds the input (no hover, no sound). None when nothing is drawn.
pub fn draw_dialog(ui: &mut Ui<'_>, l: &DialogLayout, st: &mut DialogState, anchor: [f32; 2], title: Option<&str>, rows: &[DialogRow<'_>], input: bool) -> Option<DialogDrawn> {
    if rows.is_empty() && title.is_none() {
        st.hovered = None;
        return None;
    }
    let list = l.list.align(HAlign::Center, VAlign::Center);
    let head = l.title.align(HAlign::Center, VAlign::Center);
    let line_h = ui.line_h(&l.list);
    let gap = ui.px(l.entry_gap);
    let pad = l.padding.map(|p| ui.px(p));
    let widest = title
        .map(|t| ui.text_width(t, &head))
        .into_iter()
        .chain(rows.iter().map(|r| ui.text_width(r.text, &list)))
        .fold(0f32, f32::max);
    let n = rows.len() + usize::from(title.is_some());
    let b = place_over(anchor, dialog_size(widest, n, line_h, gap, pad), [ui.w, ui.h]);
    let first_row_top = b.y + pad[1] + if title.is_some() { line_h + gap } else { 0. };
    let cursor = ui.input.cursor;
    let hovered = (input && !ui.blocked && b.contains(cursor))
        .then(|| row_at(cursor[1], first_row_top, line_h, gap, rows.len()))
        .flatten()
        .filter(|&i| rows[i].enabled);
    if hovered.is_some() && hovered != st.hovered
        && let Some(s) = &l.hover_sound
    {
        ui.sounds.push(s.clone());
    }
    st.hovered = hovered;
    on_top(ui, |ui| {
        l.border.draw(ui, b);
        let inner = |y: f32| Rect::new(b.x + pad[0], y, (b.w - pad[0] - pad[2]).max(0.), line_h);
        if let Some(t) = title {
            ui.text(t, &head, inner(b.y + pad[1]));
        }
        for (i, row) in rows.iter().enumerate() {
            let color = if hovered == Some(i) { l.hovered } else { l.base };
            ui.text(row.text, &list.color(color), inner(first_row_top + i as f32 * (line_h + gap)));
        }
    });
    Some(DialogDrawn { rect: b, hovered })
}

/// The speech panel's border, view and scroll bar rects in pixels (module note).
pub fn speech_rects(l: &SpeechLayout, px: impl Fn(f32) -> f32, out: [f32; 2]) -> (Rect, Rect, Rect) {
    let origin = [out[0] * l.anchor[0] + px(l.rect.x), out[1] * l.anchor[1] + px(l.rect.y)];
    let border = Rect::new(origin[0] + px(l.border_rect.x), origin[1] + px(l.border_rect.y), px(l.border_rect.w), px(l.border_rect.h));
    let view = Rect::new(border.x + px(l.view.x), border.y + px(l.view.y), px(l.view.w), px(l.view.h));
    let bar = Rect::new(border.right() + px(l.controller.x), border.y + px(l.controller.y), px(l.controller.w), px(l.controller.h));
    (border, view, bar)
}

/// Greedy word wrap at `width` pixels; `\n` starts a new line (`newlineHandling` standard).
fn wrap(ui: &Ui<'_>, text: &str, st: &Style, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let next = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && ui.text_width(&next, st) > width {
                out.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = next;
            }
        }
        out.push(line);
    }
    out
}

/// What [`draw_speech`] drew.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeechDrawn {
    pub rect: Rect,
    /// The cursor is over the scroll bar (a click there scrolls and does not end the line).
    pub over_bar: bool,
    /// The automatic scroll moved the last line cleanly past the top of the view
    /// (`onSpeechOverMessage` / `DialogMessage:ScrollingTextEnd`). False on a fresh line, while
    /// manual scrolling holds control, or when automatic scroll is disabled.
    pub finished: bool,
}

/// Smoothly advance the speech subtitle at D2R's installed
/// `ScrollSpeechWidget.scrollRate` while speaking. `D2R_NPC_SPEECH_SCROLL=0` disables auto-scroll.
fn npc_speech_scroll_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_NPC_SPEECH_SCROLL").map_or(true, |v| v.trim() != "0"))
}

/// Draws a said line in the installed speech panel (module note). `wid` names the line's scroll state; `fresh`:
/// the line is new this frame (the scroll starts at `scrollStartOffset`, module HYPOTHESIS).
pub fn draw_speech(ui: &mut Ui<'_>, l: &SpeechLayout, wid: &str, text: &str, fresh: bool) -> SpeechDrawn {
    let (border, view, bar) = speech_rects(l, |v| ui.px(v), [ui.w, ui.h]);
    let st = l.style.align(l.style.h, VAlign::Top);
    let line_h = ui.line_h(&l.style);
    let lines = wrap(ui, text, &st, ui.px(l.text_w));
    // Lead-in (`text_y`), wrapped text height, then one view of run-out so scrolling to the end
    // moves the last line cleanly past the top of the view (same run-out rule as `quest_speech_panel`).
    let run_distance_px = ui.px(l.text_y) + line_h * lines.len() as f32;
    let content_h = run_distance_px + view.h;
    // Keep the reading position in layout units. The shared scroll widget uses output pixels
    // for this frame's wheel, buttons and thumb geometry.
    let sid = id(&[wid]);
    let max_scroll_px = run_distance_px.max(0.);
    let max_scroll_layout = if ui.scale > 0. { max_scroll_px / ui.scale } else { 0. };
    let mut retained = if fresh {
        ui.st.speech_manual_scroll.remove(&sid);
        -l.scroll_start_offset
    } else {
        ui.st.scroll.get(&sid).copied().unwrap_or(0.)
    };
    let manual_input = (ui.input.wheel != 0 && (border.contains(ui.input.cursor) || view.contains(ui.input.cursor)))
        || (bar.contains(ui.input.cursor) && (ui.input.pressed || ui.input.down));
    if manual_input {
        ui.st.speech_manual_scroll.insert(sid);
    }
    let auto_stopped = ui.st.speech_manual_scroll.contains(&sid);
    // D2R's `ScrollSpeechWidget` uses negative `scrollStartOffset` (-80) and negative `scrollRate`
    // (`$ScrollSpeechSpeed` = -0.575 layout units per 60 Hz frame = 34.5 layout units/s upward).
    let scroll_rate_per_s = (-l.scroll_rate) * 60.;
    let auto_active = npc_speech_scroll_on()
        && !fresh
        && !auto_stopped
        && scroll_rate_per_s > 0.
        && max_scroll_layout > 0.;
    if auto_active && ui.input.dt > 0. {
        retained = (retained + scroll_rate_per_s * ui.input.dt).min(max_scroll_layout);
    }
    let before_px = ui.px(retained);
    ui.st.scroll.insert(sid, before_px);
    let off = on_top(ui, |ui| {
        l.border.draw(ui, border);
        let off = ui.scroll(wid, &l.parts, view, content_h, bar);
        ui.push_clip(view);
        let top = view.y + ui.px(l.text_y) - off;
        for (i, line) in lines.iter().enumerate() {
            let y = top + line_h * i as f32;
            if y + line_h >= view.y && y <= view.bottom() {
                ui.text(line, &st, Rect::new(view.x, y, ui.px(l.text_w), line_h));
            }
        }
        ui.pop_clip();
        off
    });
    let mut manual_override = false;
    if !fresh && (off - before_px.clamp(0., max_scroll_px)).abs() > 0.5 {
        ui.st.speech_manual_scroll.insert(sid);
        manual_override = true;
    }
    let retained = if ui.scale > 0. { off / ui.scale } else { retained };
    ui.st.scroll.insert(sid, retained);
    let finished = auto_active && !manual_override && retained >= max_scroll_layout - 1e-3;
    SpeechDrawn { rect: border, over_bar: bar.contains(ui.input.cursor), finished }
}

#[cfg(test)]
mod tests;
