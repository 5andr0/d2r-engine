//! In-game chat window.
//!
//! SOURCE (installed layouts and strings, 3.3.93847 frozen host):
//! - `chatpanelhd.json` `ChatPanel` (40, 835), drawn when the window is open:
//!   - `BackgroundBox` (the second one): the channel bar (0, 0, 1200x65), 0.7 black with the `$TooltipBorderColor`
//!     outline. The first one (0, 844, 1200x90) is the input row's.
//!   - `ChannelsDropdown`:
//!     - `ChannelName` (10, 2) shows the filter in `$FontColorLightGold`.
//!     - `ChannelDropDownButton` (`Lobby\Final\LobbyDropdown`, untoggled frames 0 / 1 / 2, toggled 2, toggled
//!       pressed 1).
//!     - `ListBackground` (`PANEL\Chat\ChatDropdownFrame`) holds the `ChannelList` rows: `ChannelNameContainer`
//!       50 high, the `PANEL\Chat\ChatDropdownSlots` image, gold text, hovered white.
//!   - Beside the input: `ChannelName` (120, 854) shows "[channel]" for the channel typed lines go to; `InputBox`
//!     (220, 854) holds the typed text.
//!   - `FriendsListButton` (0, 844) `Lobby\Final\Friends_Button` toggles the friends panel
//!     (`PanelManager:TogglePanel:FriendsListPanel`).
//! - `hudmessagepanelhd.json` `GlobalChatListContainer` (40, 910, 1200x770, `growsBottomUp`): the lines, the newest
//!   at the bottom. `ChatEntryTemplate` x 10 and width 1100. `MessageText` is `fontType` "Chat", so the lines use
//!   the Chat Font Size (`globaldatahd.json` `chatFontSizes`, see [`super::chat`]). `MessageBackground` is
//!   0.7 black.
//! - Strings: `@ChatHistory` "All", `@GameChat` "Game", `@TradeChat` "Trade".
//!
//! STATIC (font metrics): a row is the template height (50) or the chat face's line height, whichever is larger
//! (BlizzardGlobal at 34 pt: 77 layout units). Ref 32 rows are 76.7 apart and ref 31 rows 77 apart.
//!
//! MEASURED on the reference captures, where the layouts are silent (user approval 2026-11-28, layout positions only):
//! - Ref 32: the history backdrop spans the panel width from the bar's bottom (y 900) to the input row's top
//!   (y 1679). It is `MessageBackground`'s 0.7 black and has no outline.
//! - Ref 32: the `$TooltipBorderColor` outline of both `BackgroundBox`es is 1 layout unit wide.
//! - Ref 32: the scroll arrows sit at x 1210 and span y 916 to 1664. They are drawn in their disabled frame while
//!   every line fits (`GlobalChatScrollBar` has a zero rect and no sprites in the layout). The arrow sprites are
//!   the realm lists' `FrontEnd_Scroll*` (HYPOTHESIS: the widget's defaults are not in the layout).
//! - Ref 32: "[Game]" beside the input is drawn at the Chat Font Size. The caret, a 3 unit grey bar over the
//!   `InputBox` height, starts one space after the label's pen end (x 327 after the label's ink end at 310, refs 32
//!   and 33). HYPOTHESIS: typed text starts there too, and the caret follows the typed text.
//! - Refs 32 and 33: the filter header ("All") is drawn at the Chat Font Size.
//! - Refs 31, 32 and 36: in the "All" view, a line of a listed channel starts with "[channel] " in the
//!   `MessageText` colour. Lines without a channel (game events) and lines of a channel the filter no longer lists
//!   (the lobby channel's "You have joined channel: Lobby") carry no prefix. A channel view (ref 36, "Game") shows
//!   that channel's lines and the channel-less lines, without a prefix.
//! - Ref 33: the chosen filter row is not highlighted (all rows gold).
//! - Ref 31: with the window closed, the recent lines are drawn as in the "All" view (prefix included), without the
//!   backdrop.
//!
//! HYPOTHESIS: a channel view keeps the channel-less lines (ref 36 shows game events and ally lines under "Game",
//! but it has no line of another channel to show that those are left out).

use super::chat::{chat_style, wrap, Row};
use super::text_input::TextInput;
use super::tree::{self, Tree};
use super::{input_style, scroll_parts, walk};
use crate::draw::Rect;
use crate::text::{HAlign, Style, VAlign};
use crate::ui::{id, ScrollParts, Ui};

pub const FILE: &str = "chatpanelhd.json";
pub const LOG_FILE: &str = "hudmessagepanelhd.json";
const SCROLL: &str = "frontend/game_chat/history";
const CHANNELS_SCROLL: &str = "frontend/game_chat/channels";

/// Measured on ref 32: the history backdrop, from the bar's bottom to the input row's top (panel units).
const BACKDROP_Y: [f32; 2] = [65., 844.];
/// Measured on ref 32: the scroll arrows' column x and their span y (panel units).
const SCROLL_X: f32 = 1170.;
const SCROLL_Y: [f32; 2] = [81., 829.];
/// Measured on ref 32: the outline width of the `BackgroundBox`es (layout units).
const BORDER: f32 = 1.;
/// Measured on refs 32 and 33: the caret is a 3 unit wide bar over the `InputBox`'s full height (y 1689 to 1758),
/// starting one space after the "[Game]" label's pen end (x 327 to 329 after the label's ink end at 310), opaque grey
/// (85, 86, 85) in both captures. The blink is this crate's text field HYPOTHESIS (0.5 s on, 0.5 s off).
const CARET_W: f32 = 3.;
const CARET_COLOR: [f32; 4] = [85. / 255., 86. / 255., 85. / 255., 1.];
/// The arrows of the realm lists (module HYPOTHESIS).
const UP: &str = "FrontEnd\\HD\\Final\\FrontEnd_ScrollUpBtn";
const DOWN: &str = "FrontEnd\\HD\\Final\\FrontEnd_ScrollDownBtn";
const THUMB: &str = "FrontEnd\\HD\\Final\\FrontEnd_ScrollIndicator";

/// One message line: its coloured runs (as the host formats them) and its channel (an index into
/// [`GameChatView::channels`]), None for a game event or a channel the filter does not list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameLine {
    pub runs: Vec<(String, [f32; 4])>,
    pub channel: Option<usize>,
}

/// What the host shows this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct GameChatView<'a> {
    /// oldest first
    pub lines: &'a [GameLine],
    /// the channel names the filter lists ("Game", "Trade"), in their dropdown order
    pub channels: &'a [String],
    /// the channel typed lines go to (shown as "[name]" beside the input)
    pub send: usize,
    /// the typed text
    pub input: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameChatAction {
    ToggleFriends,
}

#[derive(Debug)]
pub struct GameChat {
    /// the history filter: None "All", Some(i) channel i
    pub filter: Option<usize>,
    pub channels_open: bool,
    /// the history follows new lines until the user scrolls up
    stick: bool,
    input: TextInput,
    blink: f32,
    /// Optional explicit caret position (in chars) and selection range `(start, end)` from the host.
    caret: Option<usize>,
    selection: Option<(usize, usize)>,
    /// Horizontal scroll offset (pixels) to keep the caret visible inside `InputBox`.
    input_scroll: f32,
    last_input: String,
    last_caret: usize,
}

impl Default for GameChat {
    fn default() -> Self {
        Self {
            filter: None,
            channels_open: false,
            stick: true,
            input: TextInput::new(256, false),
            blink: 0.,
            caret: None,
            selection: None,
            input_scroll: 0.,
            last_input: String::new(),
            last_caret: 0,
        }
    }
}

/// The filter rows: `@ChatHistory`, then "1. Game", "2. Trade", ...
pub fn filter_rows(ui: &Ui<'_>, channels: &[String]) -> Vec<String> {
    let mut rows = vec![ui.assets.text("@ChatHistory")];
    rows.extend(channels.iter().enumerate().map(|(i, c)| format!("{}. {c}", i + 1)));
    rows
}

/// The lines a filter shows, with the "[channel] " prefix in the "All" view (see the module).
pub fn shown(lines: &[GameLine], channels: &[String], filter: Option<usize>, text: [f32; 4]) -> Vec<Vec<(String, [f32; 4])>> {
    lines
        .iter()
        .filter(|l| filter.is_none() || l.channel.is_none() || l.channel == filter)
        .map(|l| {
            let mut runs = Vec::with_capacity(l.runs.len() + 1);
            if let (None, Some(name)) = (filter, l.channel.and_then(|c| channels.get(c))) {
                runs.push((format!("[{name}] "), text));
            }
            runs.extend(l.runs.iter().cloned());
            runs
        })
        .collect()
}

/// The `MessageText` style at the Chat Font Size and the entry's x offset and width in layout units.
fn entry(ui: &Ui<'_>, log: &Tree) -> (Style, f32, f32, f32) {
    let list = log.get("GlobalChatListContainer");
    let tpl = log.get("ChatEntryTemplate");
    let st = log.get("MessageText").map_or_else(|| Style::new(crate::assets::Face::BlizzardGlobal, 26., [1.; 4]), |n| n.style("text/style"));
    let st = chat_style(ui, st);
    let (x, w, h) = match (list, tpl) {
        (Some(l), Some(t)) => (t.at[0] - l.at[0], t.size[0], t.size[1]),
        _ => (10., 1100., 50.),
    };
    (st, x, w, h)
}

/// The row height in pixels: the template's or the face's line height, whichever is larger (module STATIC).
fn row_height(ui: &Ui<'_>, st: &Style, template: f32) -> f32 {
    ui.line_h(st).max(ui.px(template))
}

/// Draws wrapped rows bottom up in `view` from `top`.
fn draw_rows(ui: &mut Ui<'_>, rows: &[Row], st: &Style, x: f32, top: f32, row_h: f32, view: Rect) {
    ui.push_clip(view);
    for (r, row) in rows.iter().enumerate() {
        let y = top + row_h * r as f32;
        if y + row_h < view.y || y > view.bottom() {
            continue;
        }
        let mut cx = x;
        for (text, color) in row {
            let s = st.clone().color(*color);
            let w = ui.text_width(text, &s);
            ui.text(text, &s, Rect::new(cx, y, w + ui.px(4.), row_h));
            cx += w;
        }
    }
    ui.pop_clip();
}

/// The closed window's recent lines (ref 31): the "All" view without the backdrop, bottom up in
/// `GlobalChatListContainer`; the host passes the lines still shown.
pub fn draw_closed(ui: &mut Ui<'_>, log: &Tree, lines: &[GameLine], channels: &[String]) {
    let Some(list) = log.get("GlobalChatListContainer") else { return };
    let view = tree::rect(ui, list, [0., 0.]);
    let (st, x, w, h) = entry(ui, log);
    let row_h = row_height(ui, &st, h);
    let rows: Vec<Row> = shown(lines, channels, None, st.color).iter().flat_map(|r| wrap(ui, r, &st, ui.px(w))).collect();
    let fit = (view.h / row_h).floor().max(0.) as usize;
    let rows = &rows[rows.len().saturating_sub(fit)..];
    let top = view.bottom() - row_h * rows.len() as f32;
    draw_rows(ui, rows, &st, view.x + ui.px(x), top, row_h, view);
}

/// Computes the clamped `(start, end)` visible row slice for an expanded message log scrolled up
/// by `scroll_rows` visual rows from the newest line.
pub fn expanded_scroll_slice(total_rows: usize, fit: usize, scroll_rows: &mut usize) -> (usize, usize) {
    let max_scroll = total_rows.saturating_sub(fit);
    *scroll_rows = (*scroll_rows).min(max_scroll);
    let end = total_rows.saturating_sub(*scroll_rows);
    let start = end.saturating_sub(fit);
    (start, end)
}

/// Persistent Message Log (`M` toggle) drawing full history over the installed
/// `MessageBackground` backdrop inside `GlobalChatListContainer`.
pub fn draw_log_expanded(ui: &mut Ui<'_>, log: &Tree, lines: &[GameLine], channels: &[String]) {
    let mut scroll = 0;
    draw_log_expanded_scrolled(ui, log, lines, channels, &mut scroll);
}

/// Persistent Message Log (`M` toggle) with visual-row scrollback (`scroll_rows` = rows above the newest).
/// Clamps `scroll_rows` so scrolling never hides lines when everything already fits in the viewport.
pub fn draw_log_expanded_scrolled(
    ui: &mut Ui<'_>,
    log: &Tree,
    lines: &[GameLine],
    channels: &[String],
    scroll_rows: &mut usize,
) {
    let Some(list) = log.get("GlobalChatListContainer") else { return };
    let view = tree::rect(ui, list, [0., 0.]);
    let bg = log.get("MessageBackground").and_then(|n| crate::jsonc::color_of(n.fields.get("color"))).unwrap_or([0., 0., 0., 0.7]);
    ui.fill(view, bg);
    if lines.is_empty() {
        *scroll_rows = 0;
        return;
    }
    let (st, x, w, h) = entry(ui, log);
    let row_h = row_height(ui, &st, h);
    let rows: Vec<Row> = shown(lines, channels, None, st.color).iter().flat_map(|r| wrap(ui, r, &st, ui.px(w))).collect();
    let fit = (view.h / row_h).floor().max(0.) as usize;
    let (start, end) = expanded_scroll_slice(rows.len(), fit, scroll_rows);
    let visible = &rows[start..end];
    let top = view.bottom() - row_h * visible.len() as f32;
    draw_rows(ui, visible, &st, view.x + ui.px(x), top, row_h, view);
}

/// A `RectangleWidget`'s fill and its 1-unit `borderColor` outline (measured on ref 32).
fn rectangle(ui: &mut Ui<'_>, n: &tree::Node) {
    let r = tree::rect(ui, n, [0., 0.]);
    if let Some(c) = crate::jsonc::color_of(n.fields.get("color")) {
        ui.fill(r, c);
    }
    if let Some(c) = crate::jsonc::color_of(n.fields.get("borderColor")) {
        let w = ui.px(BORDER).max(1.);
        for e in [Rect::new(r.x, r.y, r.w, w), Rect::new(r.x, r.bottom() - w, r.w, w), Rect::new(r.x, r.y, w, r.h), Rect::new(r.right() - w, r.y, w, r.h)] {
            ui.fill(e, c);
        }
    }
}

impl GameChat {
    /// Sets the host's explicit caret index (in characters) and optional selection range `(start, end)`.
    pub fn set_cursor(&mut self, caret: usize, selection: Option<(usize, usize)>) {
        self.caret = Some(caret);
        self.selection = selection.filter(|(a, b)| a < b);
    }

    /// Clears transient open-panel UI state (channel dropdown and horizontal input scroll) on close.
    pub fn reset_transient(&mut self) {
        self.channels_open = false;
        self.input_scroll = 0.;
        self.caret = None;
        self.selection = None;
    }

    /// The open window (refs 32, 33 and 36): `t` is `chatpanelhd.json`, `log` is `hudmessagepanelhd.json`.
    pub fn draw(&mut self, ui: &mut Ui<'_>, t: &Tree, log: &Tree, v: &GameChatView<'_>) -> Option<GameChatAction> {
        let mut out = None;
        if self.input.text() != v.input {
            self.input.set_text(v.input);
        }
        if self.filter.is_some_and(|f| f >= v.channels.len()) {
            self.filter = None;
        }
        let panel = t.nodes.first().map_or([40., 835.], |n| n.at);
        let width = t.nodes.first().map_or(1200., |n| n.size[0]);
        let at = |ui: &Ui<'_>, x: f32, y: f32| ui.anchored([0., 0.], [panel[0] + x, panel[1] + y]);
        // the history backdrop (measured on ref 32)
        let o = at(ui, 0., BACKDROP_Y[0]);
        let bg = log.get("MessageBackground").and_then(|n| crate::jsonc::color_of(n.fields.get("color"))).unwrap_or([0., 0., 0., 0.7]);
        ui.fill(Rect::new(o[0], o[1], ui.px(width), ui.px(BACKDROP_Y[1] - BACKDROP_Y[0])), bg);
        self.history(ui, log, v, at(ui, SCROLL_X, SCROLL_Y[0]), ui.px(SCROLL_Y[1] - SCROLL_Y[0]));
        let rows = filter_rows(ui, v.channels);
        let label = v.channels.get(v.send).map(|c| format!("[{c}]")).unwrap_or_default();
        let dropdown = t.index("ChannelsDropdown");
        let mut text_x = None;
        let mut hidden = vec!["AutoSuggestContainer", "ChatInputClickCatcher", "ChatChannelsClickCatcher"];
        if !self.channels_open {
            hidden.push("ListBackground");
        }
        walk(ui, t, [0., 0.], &hidden, |ui, i, n| match n.name.as_str() {
            "BackgroundBox" => {
                rectangle(ui, n);
                true
            }
            "ChannelName" => {
                let st = chat_style(ui, n.style("style"));
                let r = tree::rect(ui, n, [0., 0.]);
                if dropdown.is_some_and(|d| t.is_within(i, d)) {
                    let shown = self.filter.and_then(|f| v.channels.get(f).cloned()).unwrap_or_else(|| rows[0].clone());
                    ui.text(&shown, &st, r);
                } else if !label.is_empty() {
                    let w = ui.text_width(&label, &st);
                    ui.text(&label, &st, Rect::new(r.x, r.y, w + ui.px(4.), r.h));
                    text_x = Some(r.x + w + ui.text_width(" ", &st));
                }
                true
            }
            "InputBox" => {
                let r = tree::rect(ui, n, [0., 0.]);
                let st = chat_style(ui, input_style(n)).align(HAlign::Left, VAlign::Center);
                let typed = v.input;
                let char_len = typed.chars().count();
                let caret = self.caret.map_or(char_len, |c| c.min(char_len));
                if typed != self.last_input || caret != self.last_caret {
                    self.blink = 0.;
                    self.last_input.clear();
                    self.last_input.push_str(typed);
                    self.last_caret = caret;
                }
                // the caret and the typed text start one space after the label (measured on refs 32 and 33)
                let x = text_x.unwrap_or(r.x);
                let area = Rect::new(x, r.y, (r.right() - x).max(1.), r.h);
                let w = ui.text_width(typed, &st);
                let caret_byte = typed.char_indices().nth(caret).map_or(typed.len(), |(b, _)| b);
                let caret_x = ui.text_width(&typed[..caret_byte], &st);
                let caret_w = ui.px(CARET_W).max(1.);
                // Keep the caret inside the visible input box when editing anywhere in a long line.
                let max_scroll = (w + caret_w - area.w).max(0.);
                self.input_scroll = self.input_scroll.clamp(0., max_scroll);
                if caret_x < self.input_scroll {
                    self.input_scroll = caret_x;
                } else if caret_x + caret_w > self.input_scroll + area.w {
                    self.input_scroll = (caret_x + caret_w - area.w).min(max_scroll);
                }
                let tx = area.x - self.input_scroll;
                ui.push_clip(Rect::new(area.x, r.y - ui.px(20.), area.w, r.h + ui.px(40.)));
                if let Some((a, b)) = self.selection {
                    let a = a.min(char_len);
                    let b = b.min(char_len);
                    if a < b {
                        let ab = typed.char_indices().nth(a).map_or(typed.len(), |(idx, _)| idx);
                        let bb = typed.char_indices().nth(b).map_or(typed.len(), |(idx, _)| idx);
                        let sx0 = tx + ui.text_width(&typed[..ab], &st);
                        let sx1 = tx + ui.text_width(&typed[..bb], &st);
                        ui.fill(Rect::new(sx0, r.y, (sx1 - sx0).max(1.), r.h), [0.30, 0.50, 0.85, 0.45]);
                    }
                }
                if !typed.is_empty() {
                    ui.text(typed, &st, Rect::new(tx, area.y, w + ui.px(4.), area.h));
                }
                if self.blink < 0.5 {
                    ui.fill(Rect::new(tx + caret_x, r.y, caret_w, r.h), CARET_COLOR);
                }
                self.blink = (self.blink + ui.input.dt).rem_euclid(1.);
                ui.pop_clip();
                true
            }
            "FriendsListButton" => {
                if tree::button(ui, "frontend/game_chat", n, [0., 0.], true) {
                    out = Some(GameChatAction::ToggleFriends);
                }
                true
            }
            "ChannelDropDownButton" => {
                if tree::toggle(ui, "frontend/game_chat", n, [0., 0.], self.channels_open, true) {
                    self.channels_open = !self.channels_open;
                }
                true
            }
            "ChannelList" => {
                if let Some(row) = self.channel_rows(ui, t, i, &rows) {
                    self.channels_open = false;
                    self.filter = row.checked_sub(1);
                    self.stick = true;
                }
                true
            }
            "ChannelsScrollController" => {
                let tpl = t.index("ChannelNameContainer").map_or(50., |x| t.nodes[x].size[1]);
                if let Some(li) = t.index("ChannelList") {
                    let view = list_view(ui, t, li);
                    let content = ui.px(tpl) * rows.len() as f32;
                    let mut parts = scroll_parts(n);
                    // ref 33: no thumb while every row fits (as the history's bar)
                    if content <= view.h {
                        parts.thumb.clear();
                    }
                    ui.scroll(CHANNELS_SCROLL, &parts, view, content, tree::rect(ui, n, [0., 0.]));
                }
                true
            }
            _ => false,
        });
        out
    }

    /// The filtered lines bottom up in `GlobalChatListContainer`, with the measured scroll arrows at `bar`.
    fn history(&mut self, ui: &mut Ui<'_>, log: &Tree, v: &GameChatView<'_>, bar: [f32; 2], bar_h: f32) {
        let Some(list) = log.get("GlobalChatListContainer") else { return };
        let view = tree::rect(ui, list, [0., 0.]);
        let (st, x, w, h) = entry(ui, log);
        let row_h = row_height(ui, &st, h);
        let rows: Vec<Row> = shown(v.lines, v.channels, self.filter, st.color).iter().flat_map(|r| wrap(ui, r, &st, ui.px(w))).collect();
        let content = row_h * rows.len() as f32;
        let max = (content - view.h).max(0.);
        if self.stick {
            ui.st.scroll.insert(id(&[SCROLL]), max);
        }
        let arrow_w = ui.sheet_px(UP)[0];
        let parts = ScrollParts {
            background: String::new(),
            up: UP.into(),
            down: DOWN.into(),
            // ref 32 shows no thumb while every line fits
            thumb: if max > 0. { THUMB.into() } else { String::new() },
            wheel_amount: h,
            button_amount: h,
            button_delay_s: 0.1,
            wheel_sound: None,
            button_sound: None,
        };
        let off = ui.scroll(SCROLL, &parts, view, content, Rect::new(bar[0], bar[1], arrow_w, bar_h));
        self.stick = off >= max - 0.5;
        let top = if content < view.h { view.bottom() - content } else { view.y - off };
        draw_rows(ui, &rows, &st, view.x + ui.px(x), top, row_h, view);
    }

    /// The open filter list; returns the clicked row.
    fn channel_rows(&mut self, ui: &mut Ui<'_>, t: &Tree, list: usize, rows: &[String]) -> Option<usize> {
        let tpl = t.index_in(list, "ChannelNameContainer")?;
        let row_h = t.nodes[tpl].size[1];
        let view = list_view(ui, t, list);
        let scroll = ui.st.scroll.get(&id(&[CHANNELS_SCROLL])).copied().unwrap_or(0.);
        let base = crate::jsonc::color_of(t.nodes[tpl].fields.get("baseColor")).unwrap_or([1.; 4]);
        let hovered_c = crate::jsonc::color_of(t.nodes[tpl].fields.get("hoveredColor")).unwrap_or([1.; 4]);
        let mut clicked = None;
        ui.push_clip(view);
        for (r, ch) in rows.iter().enumerate() {
            let dy = row_h * r as f32 - scroll / ui.scale;
            let row = tree::rect(ui, &t.nodes[tpl], [0., dy]);
            if row.bottom() < view.y || row.y > view.bottom() {
                continue;
            }
            let resp = ui.interact(id(&["frontend/game_chat/channel", ch]), row, true);
            if resp.clicked {
                clicked = Some(r);
            }
            for i in tpl + 1..t.nodes.len() {
                let n = &t.nodes[i];
                if n.depth <= t.nodes[tpl].depth {
                    break;
                }
                match n.name.as_str() {
                    "Image" => tree::draw_static(ui, n, [0., dy]),
                    "TextBox" => {
                        // the chosen row is not highlighted (measured on ref 33)
                        let st = chat_style(ui, n.style("style")).color(if resp.hovered { hovered_c } else { base });
                        ui.text(ch, &st, tree::rect(ui, n, [0., dy]));
                    }
                    _ => {}
                }
            }
        }
        ui.pop_clip();
        clicked
    }

    /// True while the open window holds the pointer at `p` (the host keeps the click from the game then).
    pub fn covers(&self, ui: &Ui<'_>, t: &Tree, p: [f32; 2]) -> bool {
        let Some(n) = t.nodes.first() else { return false };
        let o = ui.anchored([0., 0.], n.at);
        let h = t.get("BackgroundBox").map_or(934., |b| b.at[1] - n.at[1] + b.size[1]);
        let mut r = Rect::new(o[0], o[1], ui.px(n.size[0]), ui.px(h));
        if self.channels_open {
            if let Some(lb) = t.get("ListBackground") {
                let lr = tree::rect(ui, lb, [0., 0.]);
                r = Rect::new(r.x, r.y, r.w.max(lr.right() - r.x), r.h.max(lr.bottom() - r.y));
            }
        }
        r.contains(p)
    }
}

/// A list that fits its parent (`fitToParent`): the parent image's rect.
fn list_view(ui: &Ui<'_>, t: &Tree, list: usize) -> Rect {
    let n = &t.nodes[list];
    match n.parent {
        Some(p) if n.size[0] == 0. => tree::rect(ui, &t.nodes[p], [0., 0.]),
        _ => tree::rect(ui, n, [0., 0.]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::Face;
    use crate::frontend::testing;
    use crate::text::layout_em;
    use crate::ui::UiState;

    #[test]
    fn probe_installed_chat_sprites_and_line_heights() {
        let (assets, fonts) = testing::installed();
        for pt in [26., 34., 38., 42.] {
            let em = layout_em(pt);
            eprintln!("PROBE pt {pt} layout_em {em} line_height BlizzardGlobal {}", fonts.line_height(Face::BlizzardGlobal, em));
        }
        for s in ["PANEL\\Chat\\ChatDropdownFrame", "PANEL\\Chat\\ChatDropdownSlots", "Lobby\\Final\\LobbyDropdown", "Lobby\\Final\\Friends_Button", UP, DOWN, THUMB] {
            match assets.sheet(s) {
                Some(sh) => eprintln!("PROBE sprite {s}: frame {}x{} frames {}", sh.frame_w, sh.h, sh.frames),
                None => eprintln!("PROBE sprite {s}: missing"),
            }
        }
    }

    fn line(text: &str, channel: Option<usize>) -> GameLine {
        GameLine { runs: vec![(text.into(), [1.; 4])], channel }
    }

    #[test]
    fn prefixes_only_in_the_all_view_and_channel_views_keep_events() {
        let channels = vec!["Game".to_string(), "Trade".to_string()];
        let lines = vec![line("joined Lobby", None), line("left Lobby", Some(0)), line("joined Trade", Some(1)), line("tremors", None)];
        let all = shown(&lines, &channels, None, [1.; 4]);
        let text = |r: &Vec<(String, [f32; 4])>| r.iter().map(|x| x.0.as_str()).collect::<String>();
        assert_eq!(all.iter().map(text).collect::<Vec<_>>(), ["joined Lobby", "[Game] left Lobby", "[Trade] joined Trade", "tremors"]);
        let game = shown(&lines, &channels, Some(0), [1.; 4]);
        assert_eq!(game.iter().map(text).collect::<Vec<_>>(), ["joined Lobby", "left Lobby", "tremors"]);
    }

    /// Ref 32 at native 4K: the rows 77 layout units apart; the bar, the backdrop and the input row where measured.
    #[test]
    fn open_window_matches_reference_32_geometry() {
        let (assets, mut fonts) = testing::installed();
        let t = Tree::load(&assets, FILE).expect("chatpanelhd");
        let log = Tree::load(&assets, LOG_FILE).expect("hudmessagepanelhd");
        let channels = vec![assets.text("@GameChat"), assets.text("@TradeChat")];
        let lines = vec![line("You have joined channel: Lobby", None), line("You have left channel: Lobby", Some(0))];
        let mut st = UiState::default();
        let mut chat = GameChat::default();
        let mut row_h = 0.;
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 3840, 2160, |ui, _| {
            let v = GameChatView { lines: &lines, channels: &channels, send: 0, input: "" };
            chat.draw(ui, &t, &log, &v);
            let (s, _, _, h) = entry(ui, &log);
            row_h = row_height(ui, &s, h);
        });
        assert!((row_h - 77.).abs() < 1.5, "row height {row_h}");
        let _ = testing::dump("game_chat_ref32", &list, &fonts, 3840, 2160);
        let filters = {
            let mut st = UiState::default();
            let mut rows = Vec::new();
            testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 3840, 2160, |ui, _| rows = filter_rows(ui, &channels));
            rows
        };
        assert_eq!(filters, ["All", "1. Game", "2. Trade"]);
    }

    #[test]
    fn expanded_scroll_slice_clamps_to_overflow_only() {
        let mut scroll = 5;
        assert_eq!(expanded_scroll_slice(4, 10, &mut scroll), (0, 4));
        assert_eq!(scroll, 0, "scrolling when everything fits must clamp to 0");

        let mut scroll = 99;
        assert_eq!(expanded_scroll_slice(25, 10, &mut scroll), (0, 10));
        assert_eq!(scroll, 15, "scrolling stops once oldest row reaches top");

        let mut scroll = 3;
        assert_eq!(expanded_scroll_slice(25, 10, &mut scroll), (12, 22));
        assert_eq!(scroll, 3);
    }

    #[test]
    fn game_chat_cursor_and_transient_reset() {
        let mut chat = GameChat::default();
        chat.channels_open = true;
        chat.set_cursor(3, Some((1, 4)));
        assert_eq!(chat.caret, Some(3));
        assert_eq!(chat.selection, Some((1, 4)));
        // Empty selection is normalized to None.
        chat.set_cursor(2, Some((2, 2)));
        assert_eq!(chat.selection, None);
        chat.reset_transient();
        assert!(!chat.channels_open);
        assert_eq!((chat.caret, chat.selection), (None, None));
    }
}
