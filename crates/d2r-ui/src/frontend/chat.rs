//! The lobby chat (plan step 6): `lobbychatpanelhd.json` on the lobby's left side.
//!
//! SOURCE (installed layout and strings, 3.3.93847 frozen host):
//! - LobbyChatPanel at `$LeftLobbyRect` / `$LobbyAnchor`; the ListContainer (`ChatListWidget`, 1100 x 1225,
//!   `growsBottomUp`) with a ChatEntryTemplate of 1085 x 50 and its MessageText `text/style` (white,
//!   `$MediumFontSize`, line wrap); the ChatHistoryScrollBar; the InputBox (`AutocompleteInputTextBoxWidget`); the
//!   SendMessageButton (`@LobbySendMessageButton`); the FriendsListButton (`PanelManager:TogglePanel:FriendsListPanel`);
//!   the ChannelsDropdown (the channel's name in light gold, ChannelDropDownButton, the ListBackground with the
//!   ChannelList rows `LobbyDropdownSlots`, gold, hovered white, and ChannelsScrollController).
//! - Strings: `chatmsg1` " whispers: ", `strwhisperworked` "You whispered to %s: %s", `JoinChannelAlert`
//!   "You have joined channel: %s".
//! - SID_CHATCOMMAND carries at most 223 characters plus the NUL (BNETDocs, public documentation); the layout's
//!   `maxStringLength` 256 is D2R's own limit.
//!
//! - The friends panel opens at FriendsListAnchor ([`friends_anchor`]).
//! - The AutoSuggestContainer (382 x 250, black 0.7) lists the matching command words while the input holds a `/`
//!   and no space yet: AutoSuggestTemplate rows (54 units, `Lobby\ContextMenuSlots`, gold, hovered white). Tab or a
//!   click puts `/word ` into the field. The words are the installed `commands.json` `D2Commands*` strings of the
//!   commands the realm (realmd, open-source server code) or the client handles: [`COMMAND_KEYS`].
//!   Reference capture 10 lists "away, channel, d2notify, dnd, friends": the retail list also offers commands the realm
//!   does not answer (`d2notify`); the retail selection rule is UNRESOLVED.
//! - The ChannelName beside the input names the channel a line goes to: "[channel]" (reference captures 08 and 10;
//!   no installed format string: HYPOTHESIS). The typed text starts after it.
//! - The ChannelsDropdown is the history filter of reference capture 17: `@ChatHistory` "All" and the joined
//!   channels numbered "1. Lobby" (no installed format string: HYPOTHESIS). Battle.net holds one channel at a time,
//!   so the list has one numbered row; the channel row shows the lines since the channel was joined, All shows the
//!   whole history. Other channels are joined with `/join` or `/channel` ([`channel_command`]).
//!
//! - Chat Font Size (SOURCE: `gameplayoptionspanelhd.json` `Row ChatFontSize`, carousel states Small / Medium /
//!   Large / ExtraLarge, `OptionsPanelMessage:SetChatFontSize`; `globaldatahd.json` `chatFontSizes` `$MediumFontSize`,
//!   `$XMediumLargeFontSize`, `$LargeFontSize`, `$ExtraLargeFontSize`): the history lines, the ChannelName beside the
//!   input and the InputBox (`fontType` "Chat") take the chosen size in place of their `$MediumFontSize`
//!   ([`chat_point_size`]; HYPOTHESIS which widgets follow it, the layouts name only the InputBox's font type).
//!   The ChannelsDropdown's ChannelName and its ChannelList rows name no `pointSize`. Measured on ref 17, both show
//!   the same text size as the history (the "1. Lobby" row is 1.33 times the 26-point width), so they take the Chat
//!   Font Size too.
//!   The value is the option store's [`CHAT_FONT_SIZE`] (0..3). Without a stored value: 1, Medium (HOST SETTINGS: the
//!   root host's D2R `Settings.json` holds `"Chat Font Size": 1`, and reference captures 08 and 10 show the chat
//!   text 1.31-1.35 times the 26-point width = 34 / 26; the game's own default is UNRESOLVED).
//!
//! HYPOTHESIS (not in the layouts):
//! - Talk lines read "<name> text" with the name in `$FontColorGold`; emotes "<name text>" in gold (the classic
//!   Battle.net chat convention). Whispers are `$FontColorLightGray`, info lines `$FontColorYellow`, errors
//!   `$FontColorRed`, broadcasts `$FontColorLightBlue`. The `ÿc` codes of `strwhisperworked` are dropped.
//! - REFERENCE-MEASURED (no installed token matches; source UNRESOLVED): the joined-channel line is
//!   (124, 193, 255) and the chat gem lines `@Gem Activated` / `@Gem Deactivated` (169, 0, 255), the dominant text
//!   colours of reference capture 10.
//! - A realm user name "Character*Account" shows as the character; "*Account" as the account.
//! - Each wrapped line takes the template's 50 units; the newest line sits at the bottom, and the list stays at the
//!   bottom until the user scrolls up.
//! - A click on the input focuses it; Enter sends, Escape leaves the field. Tab completes a user name.

use super::text_input::{TextEvent, TextInput, TextKey};
use super::tree::{self, Node, Tree};
use super::{input_style, scroll_parts, walk};
use crate::assets::Assets;
use crate::draw::Rect;
use crate::text::Style;
use crate::ui::{id, Ui};

pub const FILE: &str = "lobbychatpanelhd.json";
/// SID_CHATCOMMAND text without its NUL (BNETDocs).
pub const CHAT_MAX: usize = 223;
/// Lines kept in the history.
pub const HISTORY: usize = 500;
const SCROLL: &str = "frontend/chat/history";
const CHANNELS_SCROLL: &str = "frontend/chat/channels";

/// One chat history entry; `who` is the user name as the server sent it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatLine {
    Talk { who: String, text: String },
    Emote { who: String, text: String },
    WhisperFrom { who: String, text: String },
    WhisperTo { who: String, text: String },
    ChannelJoined(String),
    /// the chat gem toggled (`@Gem Activated` / `@Gem Deactivated`)
    Gem(bool),
    /// lane lobby: a member's ladder rank (MCP_REQUESTLADDERDATA), None while the ladder has no entry for it.
    /// HYPOTHESIS: "name: `@RankX` n", else `@strPlayerUnranked` (both installed strings; the line's layout is not
    /// in a reference capture).
    Rank { who: String, rank: Option<u32> },
    Info(String),
    Error(String),
    Broadcast(String),
}

/// What the host shows this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct ChatView<'a> {
    pub lines: &'a [ChatLine],
    /// the channel the account is in; empty while outside chat
    pub channel: &'a str,
    /// SID_GETCHANNELLIST
    pub channels: &'a [String],
    /// the channel's users as the server names them
    pub users: &'a [String],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatAction {
    Send(String),
    JoinChannel(String),
    ToggleFriends,
}

/// The command words offered by the autocomplete list (installed `commands.json` keys), see the module.
pub const COMMAND_KEYS: &[&str] = &[
    "@D2CommandsAway", "@D2CommandsChannel", "@D2CommandsDnd", "@D2CommandsFriends", "@D2CommandsHelp", "@D2CommandsIgnore", "@D2CommandsJoin",
    "@D2CommandsKick", "@D2CommandsReply", "@D2CommandsUnignore", "@D2CommandsWhisper", "@D2CommandsWhoIs",
];
/// REFERENCE-MEASURED colours (see the module).
pub(super) const JOINED_COLOR: [f32; 4] = [124. / 255., 193. / 255., 1., 1.];
const GEM_COLOR: [f32; 4] = [169. / 255., 0., 1., 1.];

/// The sorted command words of [`COMMAND_KEYS`].
pub fn command_words(assets: &Assets) -> Vec<String> {
    let mut w: Vec<String> = COMMAND_KEYS
        .iter()
        .map(|k| assets.text(k))
        // an unresolved key comes back as its name without '@': no command word
        .filter(|w| !w.is_empty() && !w.starts_with('@') && !COMMAND_KEYS.iter().any(|k| k[1..] == **w))
        .collect();
    w.sort();
    w.dedup();
    w
}

/// The words the input's `/prefix` matches (none once the line has a space).
pub fn suggestions<'w>(text: &str, words: &'w [String]) -> Vec<&'w str> {
    let Some(prefix) = text.strip_prefix('/') else { return Vec::new() };
    if prefix.contains(' ') {
        return Vec::new();
    }
    let prefix = prefix.to_lowercase();
    words.iter().map(String::as_str).filter(|w| w.starts_with(&prefix)).collect()
}

/// `/join name` and `/channel name` (the client's SID_JOINCHANNEL commands, `D2bnetHelp19`): the channel.
pub fn channel_command(text: &str) -> Option<&str> {
    let (cmd, rest) = text.strip_prefix('/')?.split_once(' ')?;
    let rest = rest.trim();
    (matches!(cmd.to_lowercase().as_str(), "join" | "j" | "channel") && !rest.is_empty()).then_some(rest)
}

#[derive(Debug)]
pub struct Chat {
    pub input: TextInput,
    pub focused: bool,
    pub channels_open: bool,
    /// the history filter: true "All", false the current channel's lines
    pub all: bool,
    /// the autocomplete row under the pointer or chosen with the arrow keys
    pub suggestion: usize,
    /// the history follows new lines until the user scrolls up
    stick: bool,
}

impl Default for Chat {
    fn default() -> Self {
        Self { input: TextInput::new(CHAT_MAX, false), focused: false, channels_open: false, all: false, suggestion: 0, stick: true }
    }
}

/// The option store id of Chat Font Size (the carousel's state 0..3; see the module).
pub const CHAT_FONT_SIZE: &str = "gameplay.chat_font_size";
/// Chat Font Size without a stored value (see the module).
pub const CHAT_FONT_SIZE_DEFAULT: usize = 1;

/// The chosen Chat Font Size state: the installed option store's value, else [`CHAT_FONT_SIZE_DEFAULT`].
pub fn chat_font_size() -> usize {
    d2r_options::global()
        .and_then(|s| s.read().ok().and_then(|s| s.get(CHAT_FONT_SIZE).as_u64()))
        .map_or(CHAT_FONT_SIZE_DEFAULT, |v| (v as usize).min(3))
}

/// The point size of Chat Font Size state `index` from `globaldatahd.json` `chatFontSizes` in the active profile.
pub fn chat_point_size(assets: &Assets, index: usize) -> Option<f32> {
    chat_point_size_in(assets, &assets.profile, index)
}

/// [`chat_point_size`] resolved through `profile` (e.g. [`Assets::hd_profile`]).
pub fn chat_point_size_in(assets: &Assets, profile: &crate::jsonc::Profile, index: usize) -> Option<f32> {
    let v = assets.layout("globaldatahd.json");
    let sizes = v.get("fields")?.get("chatFontSizes")?.as_array()?;
    let v = profile.resolve(sizes.get(index.min(sizes.len().saturating_sub(1)))?);
    v.as_f64().map(|n| n as f32)
}

/// `st` at the chosen Chat Font Size.
pub(super) fn chat_style(ui: &Ui<'_>, mut st: Style) -> Style {
    if let Some(size) = chat_point_size(ui.assets, chat_font_size()) {
        st.size = size;
    }
    st
}

/// The name a realm user shows as: the character of "Character*Account", the account of "*Account".
pub fn display_name(who: &str) -> &str {
    match who.split_once('*') {
        Some(("", account)) => account,
        Some((character, _)) => character,
        None => who,
    }
}

/// `ÿc` colour codes removed.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == 'ÿ' && it.peek() == Some(&'c') {
            it.next();
            it.next();
        } else {
            out.push(c);
        }
    }
    out
}

fn fill(fmt: &str, args: &[&str]) -> String {
    let mut s = plain(fmt);
    for a in args {
        s = s.replacen("%s", a, 1);
    }
    s
}

/// The coloured runs of a line (`text` is the MessageText colour). The user and realm text of a line keeps its
/// `ÿc` and PvPGN `|cAARRGGBB` / `|r` colour codes as colours, never as text
/// ([`crate::item_tooltip::chat_runs`], realm-color-codes).
pub fn runs(assets: &Assets, line: &ChatLine, text: [f32; 4]) -> Vec<(String, [f32; 4])> {
    let c = |name: &str| crate::style::color(assets, name);
    let look = std::cell::OnceCell::new();
    let coded = |t: &str, base: [f32; 4]| -> Vec<(String, [f32; 4])> {
        if !t.contains('\u{ff}') && !t.contains('|') {
            return if t.is_empty() { Vec::new() } else { vec![(t.to_string(), base)] };
        }
        let look = look.get_or_init(|| crate::item_tooltip::Look::from_assets(assets));
        crate::item_tooltip::chat_runs(t, base, look, &mut Vec::new())
    };
    let joined = |mut head: Vec<(String, [f32; 4])>, tail: Vec<(String, [f32; 4])>| {
        head.extend(tail);
        head
    };
    match line {
        ChatLine::Talk { who, text: t } => joined(vec![(format!("<{}> ", display_name(who)), c("FontColorGold"))], coded(t, text)),
        ChatLine::Emote { who, text: t } => {
            let gold = c("FontColorGold");
            let head = joined(vec![(format!("<{} ", display_name(who)), gold)], coded(t, gold));
            joined(head, vec![(">".to_string(), gold)])
        }
        ChatLine::WhisperFrom { who, text: t } => {
            let gray = c("FontColorLightGray");
            joined(vec![(format!("{}{}", display_name(who), assets.text("@chatmsg1")), gray)], coded(t, gray))
        }
        ChatLine::WhisperTo { who, text: t } => coded(&fill(&assets.text("@strwhisperworked"), &[display_name(who), t]), c("FontColorLightGray")),
        ChatLine::ChannelJoined(ch) => vec![(fill(&assets.text("@JoinChannelAlert"), &[ch]), JOINED_COLOR)],
        ChatLine::Gem(on) => vec![(assets.text(if *on { "@Gem Activated" } else { "@Gem Deactivated" }), GEM_COLOR)],
        ChatLine::Rank { who, rank: Some(n) } => vec![(format!("{who}: {} {n}", assets.text("@RankX")), c("FontColorYellow"))],
        ChatLine::Rank { rank: None, .. } => vec![(assets.text("@strPlayerUnranked"), c("FontColorYellow"))],
        ChatLine::Info(t) => coded(t, c("FontColorYellow")),
        ChatLine::Error(t) => coded(t, c("FontColorRed")),
        ChatLine::Broadcast(t) => coded(t, c("FontColorLightBlue")),
    }
}

pub(super) type Row = Vec<(String, [f32; 4])>;

/// Greedy word wrap of coloured runs at `width` pixels; a word wider than the line stays whole (clipped).
pub(super) fn wrap(ui: &Ui<'_>, runs: &[(String, [f32; 4])], st: &Style, width: f32) -> Vec<Row> {
    let mut rows: Vec<Row> = vec![Vec::new()];
    let mut w = 0.;
    for (text, color) in runs {
        for word in text.split_inclusive(' ') {
            let ink = ui.text_width(word.trim_end(), st);
            let row = rows.last_mut().expect("one row");
            if !row.is_empty() && w + ink > width {
                rows.push(Vec::new());
                w = 0.;
            }
            let row = rows.last_mut().expect("one row");
            match row.last_mut() {
                Some((t, c)) if c == color => t.push_str(word),
                _ => row.push((word.to_string(), *color)),
            }
            w += ui.text_width(word, st);
        }
    }
    rows
}

impl Chat {
    /// Applies this frame's keys while the input has the focus.
    pub fn keys(&mut self, keys: &[TextKey], users: &[String]) -> Option<ChatAction> {
        self.keys_with(keys, users, &[])
    }

    /// [`Chat::keys`] with the autocomplete words: while the list shows, Up / Down choose a row and Tab takes it.
    pub fn keys_with(&mut self, keys: &[TextKey], users: &[String], words: &[String]) -> Option<ChatAction> {
        if !self.focused {
            return None;
        }
        let names: Vec<&str> = users.iter().map(String::as_str).collect();
        for &k in keys {
            let list = suggestions(self.input.text(), words);
            if !list.is_empty() {
                match k {
                    TextKey::Up => {
                        self.suggestion = self.suggestion.min(list.len() - 1).saturating_sub(1);
                        continue;
                    }
                    TextKey::Down => {
                        self.suggestion = (self.suggestion + 1).min(list.len() - 1);
                        continue;
                    }
                    TextKey::Tab => {
                        let w = list[self.suggestion.min(list.len() - 1)].to_string();
                        self.input.set_text(&format!("/{w} "));
                        self.suggestion = 0;
                        continue;
                    }
                    _ => {}
                }
            }
            match self.input.apply(k, &names) {
                Some(TextEvent::Submit) => return self.take(),
                Some(TextEvent::Escape) => self.focused = false,
                _ => {}
            }
        }
        None
    }

    fn take(&mut self) -> Option<ChatAction> {
        let text = self.input.text().trim().to_string();
        self.input.clear();
        self.stick = true;
        (!text.is_empty()).then_some(ChatAction::Send(text))
    }

    pub fn draw(&mut self, ui: &mut Ui<'_>, t: &Tree, v: &ChatView<'_>, enabled: bool) -> Option<ChatAction> {
        let words = command_words(ui.assets);
        self.draw_with(ui, t, v, enabled, &words)
    }

    /// The rows of the history filter: `@ChatHistory` and "1. channel".
    pub fn filter_rows(&self, ui: &Ui<'_>, v: &ChatView<'_>) -> Vec<String> {
        let mut rows = vec![ui.assets.text("@ChatHistory")];
        if !v.channel.is_empty() {
            rows.push(format!("1. {}", v.channel));
        }
        rows
    }

    pub fn draw_with(&mut self, ui: &mut Ui<'_>, t: &Tree, v: &ChatView<'_>, enabled: bool, words: &[String]) -> Option<ChatAction> {
        let mut out = None;
        let dropdown = t.index("ChannelsDropdown");
        let list_i = t.index("ListContainer");
        let rows = self.filter_rows(ui, v);
        let label = if v.channel.is_empty() { String::new() } else { format!("[{}]", v.channel) };
        let mut text_x = None;
        let mut hidden = vec!["FriendsListAnchor", "AutoSuggestContainer"];
        if !self.channels_open {
            hidden.push("ListBackground");
        }
        let names: Vec<&str> = v.users.iter().map(String::as_str).collect();
        walk(ui, t, [0., 0.], &hidden, |ui, i, n| match n.name.as_str() {
            "ListContainer" => {
                self.history(ui, t, i, v);
                true
            }
            "ChatHistoryScrollBar" => {
                if let Some(li) = list_i {
                    let view = tree::rect(ui, &t.nodes[li], [0., 0.]);
                    let content = ui.st.scroll.get(&id(&[SCROLL, "content"])).copied().unwrap_or(0.);
                    let max = (content - view.h).max(0.);
                    let off = ui.scroll(SCROLL, &scroll_parts(n), view, content, tree::rect(ui, n, [0., 0.]));
                    self.stick = off >= max - 0.5;
                }
                true
            }
            // in the dropdown: the history filter's row; beside the input: "[channel]"
            "ChannelName" => {
                if dropdown.is_some_and(|d| t.is_within(i, d)) {
                    let shown = if self.all { rows[0].clone() } else { v.channel.to_string() };
                    // the style names no pointSize: the Chat Font Size, measured on ref 17
                    ui.text(&shown, &chat_style(ui, n.style("style")), tree::rect(ui, n, [0., 0.]));
                } else if !label.is_empty() {
                    let st = chat_style(ui, n.style("style"));
                    let r = tree::rect(ui, n, [0., 0.]);
                    let w = ui.text_width(&label, &st);
                    ui.text(&label, &st, Rect::new(r.x, r.y, w + ui.px(4.), r.h));
                    text_x = Some(r.x + w + ui.text_width(" ", &st));
                }
                true
            }
            "InputBox" => {
                let r = tree::rect(ui, n, [0., 0.]);
                if ui.interact(id(&["frontend/chat/input"]), r, enabled).clicked {
                    self.focused = true;
                }
                let st = chat_style(ui, input_style(n));
                // the typed text follows the channel label
                let x = text_x.unwrap_or(r.x);
                let area = Rect::new(x, r.y, (r.right() - x).max(1.), r.h);
                self.input.draw(ui, area, &st, self.focused && enabled, [st.color[0], st.color[1], st.color[2], 0.5], &names);
                if self.focused && enabled {
                    if let Some(w) = self.suggest(ui, t, i, area, words) {
                        self.input.set_text(&format!("/{w} "));
                        self.suggestion = 0;
                    }
                }
                true
            }
            "SendMessageButton" => {
                if tree::button(ui, "frontend/chat", n, [0., 0.], enabled && !v.channel.is_empty() && !self.input.is_empty()) {
                    out = self.take();
                }
                true
            }
            "FriendsListButton" => {
                if tree::button(ui, "frontend/chat", n, [0., 0.], enabled) {
                    out = Some(ChatAction::ToggleFriends);
                }
                true
            }
            "ChannelDropDownButton" => {
                if tree::toggle(ui, "frontend/chat", n, [0., 0.], self.channels_open, enabled) {
                    self.channels_open = !self.channels_open;
                }
                true
            }
            "ChannelList" => {
                if let Some(row) = self.channel_rows(ui, t, i, &rows) {
                    self.channels_open = false;
                    self.all = row == 0;
                    self.stick = true;
                }
                true
            }
            "ChannelsScrollController" => {
                let tpl = t.index_in(t.index("ChannelList").unwrap_or(i), "ChannelNameContainer").map_or(54., |x| t.nodes[x].size[1]);
                if let Some(li) = t.index("ChannelList") {
                    let view = list_view(ui, t, li);
                    ui.scroll(CHANNELS_SCROLL, &scroll_parts(n), view, ui.px(tpl) * rows.len() as f32, tree::rect(ui, n, [0., 0.]));
                }
                true
            }
            _ => false,
        });
        out
    }

    /// The history, bottom up, clipped to the list.
    fn history(&mut self, ui: &mut Ui<'_>, t: &Tree, list: usize, v: &ChatView<'_>) {
        let view = tree::rect(ui, &t.nodes[list], [0., 0.]);
        let tpl = t.index_in(list, "ChatEntryTemplate");
        let (tx, tw, row_h) = tpl.map_or((0., view.w, ui.px(50.)), |i| {
            let n = &t.nodes[i];
            (ui.px(n.at[0] - t.nodes[list].at[0]), ui.px(n.size[0]), ui.px(n.size[1]))
        });
        let st = chat_style(ui, tpl.and_then(|i| t.index_in(i, "MessageText")).map_or_else(|| Style::new(crate::assets::Face::Formal, 1., [1.; 4]), |i| t.nodes[i].style("text/style")));
        let rows: Vec<Row> = shown_lines(v.lines, self.all).iter().flat_map(|l| wrap(ui, &runs(ui.assets, l, st.color), &st, tw)).collect();
        let content = row_h * rows.len() as f32;
        ui.st.scroll.insert(id(&[SCROLL, "content"]), content);
        let max = (content - view.h).max(0.);
        if self.stick {
            ui.st.scroll.insert(id(&[SCROLL]), max);
        }
        let off = ui.st.scroll.get(&id(&[SCROLL])).copied().unwrap_or(max).min(max);
        let top = if content < view.h { view.bottom() - content } else { view.y - off };
        ui.push_clip(view);
        for (r, row) in rows.iter().enumerate() {
            let y = top + row_h * r as f32;
            if y + row_h < view.y || y > view.bottom() {
                continue;
            }
            let mut x = view.x + tx;
            for (text, color) in row {
                let s = st.clone().color(*color);
                let w = ui.text_width(text, &s);
                ui.text(text, &s, Rect::new(x, y, w + ui.px(4.), row_h));
                x += w;
            }
        }
        ui.pop_clip();
    }

    /// The autocomplete list under the input's text (see the module); returns the clicked word.
    fn suggest(&mut self, ui: &mut Ui<'_>, t: &Tree, input: usize, area: Rect, words: &[String]) -> Option<String> {
        let list = suggestions(self.input.text(), words);
        if list.is_empty() {
            self.suggestion = 0;
            return None;
        }
        self.suggestion = self.suggestion.min(list.len() - 1);
        let box_i = t.index_in(input, "AutoSuggestContainer")?;
        let bn = &t.nodes[box_i];
        let tpl = t.index_in(box_i, "AutoSuggestTemplate")?;
        let tn = &t.nodes[tpl];
        let input_r = tree::rect(ui, &t.nodes[input], [0., 0.]);
        // HYPOTHESIS: below the input, at the start of the typed text (reference capture 10)
        let view = Rect::new(area.x, input_r.bottom(), ui.px(bn.size[0]), ui.px(bn.size[1]));
        let color = crate::jsonc::color_of(bn.fields.get("color")).unwrap_or([0., 0., 0., 0.7]);
        let base = crate::jsonc::color_of(tn.fields.get("baseColor")).unwrap_or([1.; 4]);
        let hovered_c = crate::jsonc::color_of(tn.fields.get("hoveredColor")).unwrap_or([1.; 4]);
        let row_h = ui.px(tn.size[1]);
        let mut clicked = None;
        std::mem::swap(&mut ui.list, &mut ui.top);
        ui.fill(Rect::new(view.x, view.y, view.w, view.h.min(row_h * list.len() as f32)), color);
        ui.push_clip(view);
        for (r, w) in list.iter().enumerate() {
            let row = Rect::new(view.x, view.y + row_h * r as f32, ui.px(tn.size[0]), row_h);
            let resp = ui.interact(id(&["frontend/chat/suggest", w]), row, true);
            if resp.hovered {
                self.suggestion = r;
            }
            if resp.clicked {
                clicked = Some(w.to_string());
            }
            let on = r == self.suggestion;
            for i in tpl + 1..t.nodes.len() {
                let n = &t.nodes[i];
                if n.depth <= tn.depth {
                    break;
                }
                match n.name.as_str() {
                    "Image" => {
                        if let Some(s) = n.str("filename").and_then(|f| ui.sheet(f)) {
                            ui.image_in(&s, 0, row, [1.; 4]);
                        }
                    }
                    "TextBox" => {
                        let r = Rect::new(row.x + ui.px(n.at[0] - tn.at[0]), row.y + ui.px(n.at[1] - tn.at[1]), ui.px(n.size[0]), ui.px(n.size[1]));
                        let st = n.style("style").color(if on { hovered_c } else { base });
                        ui.text(w, &st, r);
                    }
                    _ => {}
                }
            }
        }
        ui.pop_clip();
        std::mem::swap(&mut ui.list, &mut ui.top);
        if view.contains(ui.input.cursor) {
            ui.blocked = true;
        }
        clicked
    }

    /// The open history filter list; returns the clicked row.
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
            let row = Rect::new(view.x, view.y + ui.px(dy), ui.px(t.nodes[tpl].size[0]), ui.px(row_h));
            if row.bottom() < view.y || row.y > view.bottom() {
                continue;
            }
            let resp = ui.interact(id(&["frontend/chat/channel", ch]), row, true);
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
                        let chosen = (r == 0) == self.all;
                        // the style names no pointSize: the Chat Font Size, measured on ref 17
                        let st = chat_style(ui, n.style("style")).color(if resp.hovered || chosen { hovered_c } else { base });
                        ui.text(ch, &st, tree::rect(ui, n, [0., dy]));
                    }
                    _ => {}
                }
            }
        }
        ui.pop_clip();
        clicked
    }
}

/// The lines a filter shows: all, or those since the last joined-channel line.
pub fn shown_lines(lines: &[ChatLine], all: bool) -> &[ChatLine] {
    if all {
        return lines;
    }
    let from = lines.iter().rposition(|l| matches!(l, ChatLine::ChannelJoined(_))).unwrap_or(0);
    &lines[from..]
}

/// The friends panel's place: FriendsListAnchor in pixels.
pub fn friends_anchor(ui: &Ui<'_>, t: &Tree) -> Option<[f32; 2]> {
    t.get("FriendsListAnchor").map(|n| tree::origin(ui, n, [0., 0.]))
}

/// A list that fits its parent (`fitToParent`): the parent image's rect.
fn list_view(ui: &Ui<'_>, t: &Tree, list: usize) -> Rect {
    let n: &Node = &t.nodes[list];
    match n.parent {
        Some(p) if n.size[0] == 0. => tree::rect(ui, &t.nodes[p], [0., 0.]),
        _ => tree::rect(ui, n, [0., 0.]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::testing;
    use crate::ui::UiState;

    #[test]
    fn names_and_lines() {
        assert_eq!(display_name("Vexa*acct"), "Vexa");
        assert_eq!(display_name("*acct"), "acct");
        assert_eq!(display_name("plain"), "plain");
        assert_eq!(plain("ÿc0You ÿc1x"), "You x");
        let mut c = Chat { focused: true, ..Chat::default() };
        let users = vec!["Orvalin*a".to_string()];
        let keys: Vec<TextKey> = "Or".chars().map(TextKey::Char).chain([TextKey::Tab, TextKey::Enter]).collect();
        assert_eq!(c.keys(&keys, &users), Some(ChatAction::Send("Orvalin*a".into())));
        assert!(c.input.is_empty());
        assert_eq!(c.keys(&[TextKey::Char(' '), TextKey::Enter], &users), None, "blank lines are not sent");
        c.keys(&[TextKey::Escape], &users);
        assert!(!c.focused);
    }

    fn check_sent_whisper(ui: &mut Ui<'_>, t: &Tree) {
        use crate::draw::{DrawList, Tex};

        // Only the installed @strwhisperworked template loses its classic codes.
        // The substituted body can still turn red, select a pipe colour and reset to gray.
        let line = ChatLine::WhisperTo { who: "Ivy*acct".into(), text: "ÿc1Hot |C0036A9C4ice|R mist".into() };
        let gray = [148. / 255., 148. / 255., 148. / 255., 1.];
        let red = [252. / 255., 70. / 255., 70. / 255., 1.];
        let ice = [54. / 255., 169. / 255., 196. / 255., 1.];
        let expected = vec![
            ("You whispered to Ivy: ".to_string(), gray),
            ("Hot ".to_string(), red),
            ("ice".to_string(), ice),
            (" mist".to_string(), gray),
        ];
        assert_eq!(runs(ui.assets, &line, [1.; 4]), expected);

        let list = t.index("ListContainer").unwrap();
        let chat = ChatView { lines: std::slice::from_ref(&line), ..Default::default() };
        Chat::default().history(ui, t, list, &chat);

        // Draw the plain spans in the bottom row with the installed font and clip.
        let view = tree::rect(ui, &t.nodes[list], [0.; 2]);
        let entry = t.index_in(list, "ChatEntryTemplate").unwrap();
        let mut row = tree::rect(ui, &t.nodes[entry], [0.; 2]);
        row.y = view.bottom() - row.h;
        let style = chat_style(ui, t.nodes[t.index_in(entry, "MessageText").unwrap()].style("text/style"));
        let mut reference = DrawList::new();
        reference.push_clip(view);
        for (text, tint) in expected {
            let before = reference.quads.len();
            row.x += ui.fonts.draw(&mut reference, &text, &style.color(tint), row, ui.scale);
            assert!(reference.quads.len() > before, "no reference glyphs for {text:?}");
        }
        reference.pop_clip();
        assert_eq!(ui.list.quads.len(), reference.quads.len(), "missing or extra glyphs in WhisperTo");
        for (i, (actual, expected)) in ui.list.quads.iter().zip(&reference.quads).enumerate() {
            assert!(matches!(actual.tex, Tex::Glyphs));
            assert_eq!((actual.src, actual.tint), (expected.src, expected.tint), "WhisperTo glyph {i}");
        }
    }

    #[test]
    fn installed_chat_draws() {
        let (assets, mut fonts) = testing::installed();
        let t = Tree::load(&assets, FILE).expect("chat layout");
        testing::frames(&assets, &mut fonts, &mut UiState::default(), &[testing::idle()], 1920, 1080, |ui, _| {
            check_sent_whisper(ui, &t);
        });
        let lines = vec![
            ChatLine::ChannelJoined("Diablo II".into()),
            ChatLine::Talk { who: "Orvalin*acct".into(), text: "anyone for cows? A longer line that has to wrap at the list's width so that the second row shows below it".into() },
            ChatLine::Emote { who: "Mirelle*m".into(), text: "waves".into() },
            ChatLine::WhisperFrom { who: "Orvalin*acct".into(), text: "need a tp".into() },
            ChatLine::WhisperTo { who: "Orvalin*acct".into(), text: "on my way".into() },
            ChatLine::Info("Welcome to the realm.".into()),
            ChatLine::Error("That user is not logged on.".into()),
        ];
        let assert_strings = {
            let r = runs(&assets, &lines[4], [1.; 4]);
            r[0].0.clone()
        };
        assert_eq!(assert_strings, "You whispered to Orvalin: on my way");
        // PvPGN and ÿc colour codes in talk, whispers and realm info colour the text
        let gold = crate::style::color(&assets, "FontColorGold");
        let talk = ChatLine::Talk { who: "Orvalin*acct".into(), text: "|c00FF0000red|r plain".into() };
        assert_eq!(
            runs(&assets, &talk, [1.; 4]),
            vec![("<Orvalin> ".to_string(), gold), ("red".to_string(), [1., 0., 0., 1.]), (" plain".to_string(), [1.; 4])]
        );
        let info = runs(&assets, &ChatLine::Info("|c0000CC00Version |c00FFFFFF".into()), [1.; 4]);
        assert_eq!(info, vec![("Version ".to_string(), [0., 0.8, 0., 1.])]);
        let classic = ChatLine::Talk { who: "Orvalin*acct".into(), text: "ÿc6aÿc7bÿc:cÿc;dÿc<e|rf".into() };
        let rgb = |r, g, b| [r, g, b, 255u8].map(|v| f32::from(v) / 255.);
        assert_eq!(
            runs(&assets, &classic, [1.; 4]),
            vec![
                ("<Orvalin> ".to_string(), gold),
                ("a".to_string(), rgb(0, 0, 0)),
                ("b".to_string(), rgb(208, 194, 125)),
                ("c".to_string(), rgb(0, 128, 0)),
                ("d".to_string(), rgb(174, 0, 255)),
                ("e".to_string(), rgb(0, 200, 0)),
                ("f".to_string(), [1.; 4]),
            ]
        );
        let whisper = runs(&assets, &ChatLine::WhisperFrom { who: "Orvalin*acct".into(), text: "ÿc1hot".into() }, [1.; 4]);
        assert_eq!(whisper.iter().map(|(s, _)| s.as_str()).collect::<String>(), format!("Orvalin{}hot", assets.text("@chatmsg1")));
        assert!(whisper.iter().all(|(s, _)| !s.contains('ÿ') && !s.contains('|')), "codes never show: {whisper:?}");
        let channels = vec!["Diablo II".to_string(), "Diablo II USA-1".to_string(), "Op realm".to_string()];
        let users = vec!["Orvalin*acct".to_string()];
        let v = ChatView { lines: &lines, channel: "Diablo II", channels: &channels, users: &users };
        let mut st = UiState::default();
        let mut chat = Chat::default();
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
            assert_eq!(chat.draw(ui, &t, &v, true), None);
        });
        testing::dump("realm-chat.png", &list, &fonts, 1920, 1080);
        chat.channels_open = true;
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
            chat.draw(ui, &t, &v, true);
        });
        testing::dump("realm-chat-channels.png", &list, &fonts, 1920, 1080);
        // a click on the first row ("All") switches the history filter and closes the list
        let li = t.index("ChannelList").unwrap();
        let tpl = &t.nodes[t.index_in(li, "ChannelNameContainer").unwrap()];
        let parent = &t.nodes[t.nodes[li].parent.unwrap()];
        let scale = 1080. / 2160.;
        let p = [parent.anchor[0] * 1920. + (parent.at[0] + tpl.at[0] - parent.at[0] + 100.) * scale, (parent.at[1] + tpl.size[1] * 0.5) * scale];
        let mut got = None;
        testing::frames(&assets, &mut fonts, &mut st, &testing::click(p), 1920, 1080, |ui, _| {
            if let Some(a) = chat.draw(ui, &t, &v, true) {
                got = Some(a);
            }
        });
        assert_eq!(got, None);
        assert!(chat.all && !chat.channels_open);
        // the autocomplete list: "/a" offers "away"; Tab takes it
        chat.focused = true;
        let words = command_words(&assets);
        assert!(words.iter().any(|w| w == "away") && words.iter().any(|w| w == "channel"), "{words:?}");
        chat.keys_with(&[TextKey::Char('/')], &users, &words);
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
            chat.draw(ui, &t, &v, true);
        });
        testing::dump("realm-chat-suggest.png", &list, &fonts, 1920, 1080);
        assert_eq!(suggestions(chat.input.text(), &words).first().copied(), Some("away"));
        chat.keys_with(&[TextKey::Char('a'), TextKey::Tab], &users, &words);
        assert_eq!(chat.input.text(), "/away ");
        assert_eq!(channel_command("/join Op x"), Some("Op x"));
        assert_eq!(channel_command("/channel  Diablo II "), Some("Diablo II"));
        assert_eq!(channel_command("/w x"), None);
        assert_eq!(shown_lines(&lines, false).len(), lines.len());
        let mut two = lines.clone();
        two.push(ChatLine::ChannelJoined("Op".into()));
        two.push(ChatLine::Gem(true));
        assert_eq!(shown_lines(&two, false).len(), 2);
        assert_eq!(runs(&assets, &ChatLine::Gem(true), [1.; 4])[0].0, "Gem Activated");
        assert!(assets.missing.borrow().iter().all(|m| !m.contains("sprite")), "missing sprites: {:?}", assets.missing.borrow());
    }
}
