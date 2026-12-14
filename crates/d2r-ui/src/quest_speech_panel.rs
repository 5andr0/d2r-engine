//! panels: the Quest Log's dialogue replay ("Play Quest Dialogue") from the installed HD layout. The quest log
//! panel (`quest_log_panel`) draws the `Speech` button; the host starts the quest's installed voice line and this
//! module draws its automatically scrolling subtitle over the description area.
//!
//! SOURCE (installed, frozen host 3.3.93847, read locally from the CASC storage; wiki page
//! `Technical/Connected client panels`):
//! - `questlogspeechpanelhd.json` `QuestLogSpeechPanel` (fitToParent: the quest log panel, drawTint false):
//!   - `SpeechClickCatcher` (fitToParent);
//!   - `ScrollingSpeechParent` rect `$QuestLogScrollingSpeechParentRect` = (198, 1015) 770 x 254, in the quest log's
//!     layout units (its `LongDescription` is at (220, 1012));
//!   - `ScrollSpeechWidget` (`ScrollingSpeechWidget`, fitToParent): `onSpeechOverMessage`
//!     `QuestLogPanelMessage:DialogueFinished`, `scrollRate` -0.6, `scrollControllerName` `ScrollController`;
//!   - `ScrollingText`: (0, 205) 770 x 2000, Formal, `$MediumPanelFontSize` (26), left, line wrap, newlineHandling
//!     standard, `$FontColorWhite`;
//!   - `ScrollBarBackground` (0, 20) with anchor x 1 holds `ScrollController` (0, 0) 26 x 332: the front-end
//!     arrows, `PauseMenu\VerticalIndicator`, wheel 50, buttons 100, `isFullscreenScroll`.
//! - The SD file `questlogspeechpanel.json` has `scrollRate` -0.243; the NPC speech panels -0.23 (SD) and
//!   `$ScrollSpeechSpeed` -0.575 (HD). The SD/HD ratio is 2.47 / 2.5, the layout-unit ratio of the two profiles.
//! - `vo.json`: a leading ASCII number on a line's text is that line's scroll rate (866 of 1802 lines; per
//!   language: `A1Q1InitAkara` enUS 43, deDE 52).
//!
//! AUTOMATIC SCROLL (HYPOTHESIS from installed values and the classic rule):
//! - Classic D2Client `UI/Text.cpp` (`TEXT_ParseMultilineString`, `TEXT_DrawScrollingTextBox`; legacy code
//!   reconstruction, redivivus): offset = (elapsed ms >> 2) x rate / 1024 px, rate = the leading number, default 8.
//!   One unit of rate is 250 / 1024 = 0.244 px/s, which is the SD `scrollRate` 0.243.
//! - So the port reads `|scrollRate|` as layout units per second per unit of line rate:
//!   offset = (ms >> 2) x rate x |scrollRate| / 250 ([`auto_offset`]).
//! - Check (CPU, installed, `installed_scroll_end_matches_the_voice`): over every quest speech line with a unique
//!   voice, the scroll that moves the whole text out of the view top ends with its voice (wiki page, fit values).
//! - The dialogue is finished (`DialogueFinished`) when the text has left the view top: offset >= 205 + text height.
//! - Line pitch: 1.3 em, measured on ref 30 (approved) (43 px between baselines; x-height 16.5 px against
//!   the Formal font's 0.498 em gives a 33 px em). The font's own ascent - descent is 1.206 em with no line gap.
//! - Fit (installed check above, 52 quest speech lines): the voice length x rate x 0.6 = 198.7 + 48.9 x lines
//!   (r 0.993, lines wrapped by this crate at 770 units). The intercept is the 205-unit lead-in; the slope is
//!   1.41 em per wrapped line against the measured 1.3 em, so the text ends a little before the voice (median
//!   scroll / voice 0.947, p10 0.896, p90 1.047).
//!
//! HYPOTHESIS (not checked in the game):
//! - The replay hides the long description while it plays (both share the lower box; reference capture 30).
//! - The user's wheel, arrows and thumb move the text by a lasting delta; the automatic scroll keeps running.
//! - The scroll thumb treats the whole run (lead-in, text, run-out) as the content.
//!
//! UNRESOLVED (not applied): `isFullscreenScroll`; what `SpeechClickCatcher` does with a click (skip, stop or
//! nothing: it only catches here).

use serde_json::Value;

use crate::assets::Assets;
use crate::draw::Rect;
use crate::jsonc::{self, num, rect_of, LRect, Profile};
use crate::style::style_of;
use crate::text::{Style, VAlign, PX_PER_POINT};
use crate::ui::{id, ScrollParts, Ui};

pub const LAYOUT: &str = "questlogspeechpanelhd.json";
/// The classic default rate of a line without a leading number (module note).
pub const DEFAULT_LINE_RATE: u16 = 8;
/// Arrow repeat when the layout names none (the crate's fallback, HYPOTHESIS), seconds.
const BUTTON_DELAY_S: f32 = 0.1;

/// The installed `QuestLogSpeechPanel` (module note), in the quest log's layout units.
#[derive(Clone, Debug)]
pub struct QuestSpeechLayout {
    /// `ScrollingSpeechParent` (the view), relative to the quest log origin.
    pub parent: LRect,
    /// `ScrollingText` rect y and width, relative to the view.
    pub text_y: f32,
    pub text_w: f32,
    pub style: Style,
    /// `scrollRate` (signed as installed).
    pub scroll_rate: f32,
    /// `onSpeechOverMessage`.
    pub finished_message: String,
    /// `ScrollController`, relative to the view's top right corner (`ScrollBarBackground` anchor x 1).
    pub controller: LRect,
    pub parts: ScrollParts,
}

fn widget<'a>(tree: &'a Value, name: &str) -> Result<&'a Value, String> {
    jsonc::find(tree, name).ok_or_else(|| format!("{LAYOUT}: widget {name} missing"))
}

fn fields(tree: &Value, profile: &Profile, name: &str) -> Result<Value, String> {
    widget(tree, name)?;
    Ok(jsonc::fields(tree, profile, name).unwrap_or(Value::Null))
}

impl QuestSpeechLayout {
    pub fn load(assets: &Assets) -> Result<Self, String> {
        Self::from_tree(&assets.layout(LAYOUT), &assets.profile)
    }

    pub fn from_tree(tree: &Value, profile: &Profile) -> Result<Self, String> {
        if tree.get("type").and_then(Value::as_str) != Some("QuestLogSpeechPanel") {
            return Err(format!("{LAYOUT}: not a QuestLogSpeechPanel"));
        }
        let parent = fields(tree, profile, "ScrollingSpeechParent")?;
        let view = fields(tree, profile, "ScrollSpeechWidget")?;
        let text = fields(tree, profile, "ScrollingText")?;
        let bg = fields(tree, profile, "ScrollBarBackground")?;
        let c = fields(tree, profile, "ScrollController")?;
        let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let text_rect = rect_of(text.get("rect"));
        let bg_at = jsonc::xy_of(bg.get("rect"));
        let cr = rect_of(c.get("rect"));
        Ok(QuestSpeechLayout {
            parent: rect_of(parent.get("rect")),
            text_y: text_rect.y,
            text_w: text_rect.w,
            style: style_of(text.get("style").unwrap_or(&Value::Null)),
            scroll_rate: num(view.get("scrollRate")).unwrap_or(0.),
            finished_message: view.get("onSpeechOverMessage").and_then(Value::as_str).unwrap_or("").to_string(),
            controller: LRect { x: bg_at[0] + cr.x, y: bg_at[1] + cr.y, w: cr.w, h: cr.h },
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

/// A `vo.json` text split into its scroll rate and its body (module note): leading ASCII digits followed directly
/// by text or a line break are the rate; otherwise the rate is [`DEFAULT_LINE_RATE`] and the text is unchanged.
pub fn line_rate(raw: &str) -> (u16, &str) {
    let n = raw.bytes().take_while(u8::is_ascii_digit).count();
    let follows = raw[n..].chars().next().is_some_and(|c| c == '\n' || c == '\r' || !c.is_whitespace());
    match (n > 0 && follows).then(|| raw[..n].parse::<u16>().ok()).flatten() {
        Some(rate) if rate > 0 => (rate, &raw[n..]),
        _ => (DEFAULT_LINE_RATE, raw),
    }
}

/// Layout units the text has moved up after `ms` (module note): (ms >> 2) x rate x |scrollRate| / 250.
pub fn auto_offset(ms: u64, rate: u16, scroll_rate: f32) -> f32 {
    (ms >> 2) as f32 * f32::from(rate) * scroll_rate.abs() / 250.
}

/// Milliseconds until the automatic scroll has moved `distance` layout units (the inverse of [`auto_offset`]).
pub fn auto_ms(distance: f32, rate: u16, scroll_rate: f32) -> u64 {
    let per_tick = f32::from(rate) * scroll_rate.abs() / 250.;
    if per_tick <= 0. {
        return u64::MAX;
    }
    (distance / per_tick).ceil().max(0.) as u64 * 4
}

/// Greedy word wrap at `width` pixels; `\n` starts a new line (`newlineHandling` standard).
pub fn wrap(ui: &Ui<'_>, text: &str, st: &Style, width: f32) -> Vec<String> {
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
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

/// Line pitch of the scrolling text in em (module note: measured on ref 30 (approved), 43 px lines at a 33 px
/// em; the Formal font's own ascent - descent is 1.206 em, line gap 0). Not a table value.
pub const LINE_PITCH_EM: f32 = 1.3;

/// The line pitch of the scrolling text in layout units (`pointSize` x px per point x [`LINE_PITCH_EM`]).
pub fn line_height(l: &QuestSpeechLayout) -> f32 {
    l.style.size * PX_PER_POINT * LINE_PITCH_EM
}

/// The distance (layout units) of the whole run: the lead-in plus the wrapped text height (module note).
pub fn run_distance(l: &QuestSpeechLayout, lines: usize) -> f32 {
    l.text_y + line_height(l) * lines as f32
}

/// One playing replay (the host keeps it while the voice and the text run).
#[derive(Clone, Debug, PartialEq)]
pub struct QuestSpeech {
    /// The `vo.json` key (also the scroll state's name).
    pub key: String,
    pub rate: u16,
    pub text: String,
    /// The user's lasting scroll delta in layout units (module HYPOTHESIS).
    pub manual: f32,
}

impl QuestSpeech {
    /// A replay of `raw` (the `vo.json` text with its leading rate).
    pub fn new(key: &str, raw: &str) -> Self {
        let (rate, body) = line_rate(raw);
        QuestSpeech { key: key.to_owned(), rate, text: body.trim().to_owned(), manual: 0. }
    }
}

/// What [`draw`] drew.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeechDrawn {
    /// The view in output pixels.
    pub view: Rect,
    pub bar: Rect,
    /// The offset in layout units (automatic + manual).
    pub offset: f32,
    /// The text has left the view top (`DialogueFinished`, module note).
    pub finished: bool,
}

/// The view and scroll bar rects in output pixels for a quest log at `origin` with panel scale `s`.
pub fn rects(l: &QuestSpeechLayout, origin: [f32; 2], s: f32) -> (Rect, Rect) {
    let p = l.parent;
    let view = Rect::new(origin[0] + p.x * s, origin[1] + p.y * s, p.w * s, p.h * s);
    let c = l.controller;
    let bar = Rect::new(view.right() + c.x * s, view.y + c.y * s, c.w * s, c.h * s);
    (view, bar)
}

/// Draws `speech` after `elapsed_ms` of play in the quest log at `origin` (output pixels) with the panel's scale
/// `panel_scale` (the quest log's `ui.scale x layout.panel_scale`).
pub fn draw(ui: &mut Ui<'_>, l: &QuestSpeechLayout, origin: [f32; 2], panel_scale: f32, speech: &mut QuestSpeech, elapsed_ms: u64) -> SpeechDrawn {
    let output_scale = ui.scale;
    ui.scale = panel_scale;
    let s = panel_scale;
    let (view, bar) = rects(l, origin, s);
    let st = l.style.align(l.style.h, VAlign::Top);
    let line_h = line_height(l) * s;
    let lines = wrap(ui, &speech.text, &st, l.text_w * s);
    let distance = run_distance(l, lines.len());
    let auto = auto_offset(elapsed_ms, speech.rate, l.scroll_rate);
    // The run is the content: lead-in, text, then one view of run-out (module HYPOTHESIS).
    let content_h = (distance + l.parent.h) * s;
    let wid = format!("quest_speech/{}", speech.key);
    let sid = id(&[&wid]);
    let want = (auto + speech.manual).clamp(0., distance);
    ui.st.scroll.insert(sid, want * s);
    let off = ui.scroll(&wid, &l.parts, view, content_h, bar);
    let shown = if s > 0. { off / s } else { want };
    // the user's wheel / arrows / thumb this frame (module HYPOTHESIS)
    if (shown - want).abs() > 1e-3 {
        speech.manual += shown - want;
    }
    ui.push_clip(view);
    let top = view.y + l.text_y * s - shown * s;
    for (i, line) in lines.iter().enumerate() {
        let y = top + line_h * i as f32;
        if y + line_h >= view.y && y <= view.bottom() {
            ui.text(line, &st, Rect::new(view.x, y, l.text_w * s, line_h));
        }
    }
    ui.pop_clip();
    ui.interact(id(&["quest_speech", "click_catcher"]), view, true);
    ui.scale = output_scale;
    SpeechDrawn { view, bar, offset: shown, finished: auto + speech.manual >= distance }
}

#[cfg(test)]
mod tests;
