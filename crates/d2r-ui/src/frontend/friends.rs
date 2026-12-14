//! The lobby's friends list (plan step 6): `friendslistpanelhd.json`, `addfriendmodalhd.json` and
//! `contextmenuhd.json`.
//!
//! SOURCE (installed layouts and strings, 3.3.93847 frozen host):
//! - FriendsListPanel at the chat's FriendsListAnchor (reference capture 09; `mainMenuPosition` (500, 500) without
//!   an anchor): BackgroundImage, PlayerName, CloseButton, the
//!   FriendsRecyclingListWidget with its Template (the ListToggle group header `@FriendsDropdownTitle`; ListItem with
//!   Image, OnlineStatusImage, Name and Location), ScrollBarBackground and ScrollBar, AddFriends (opens
//!   AddFriendModal).
//! - AddFriendModal: Background, Title `@AddFriend`, BackgroundBox, InputText, Confirm `@ok`, Cancel `@Back`.
//! - ContextMenu: TitleImage and Title, the OptionsList rows (`Lobby\ContextMenuSlotsWide`, gold, hovered white),
//!   `@ContextMenuWhisper`, `@ContextMenuRemoveFriend`.
//! - Strings `@OnlineButton` "Online", `@Busy`, `@Away`, `@Offline`.
//! - The list is SID_FRIENDSLIST; adding and removing are the `/f a` and `/f r` chat commands (PvPGN `command.cpp`,
//!   realmd `friendcmd.zig`, open-source server code). The 1.14d client has no friends packet of its own.
//!
//! Hidden (no realm source): PresenceGameIcon (D2R's game icons), AcceptInvite / RejectInvite (Battle.net friend
//! invitations), OnlineStatus and OnlineStatusDropdown (setting one's own status), the modal's Info line
//! (`@AddFriendInfo` asks for an e-mail address or BattleTag).
//!
//! HYPOTHESIS (not in the layouts):
//! - OnlineStatusImage frames 0 online, 1 busy, 2 away, 3 offline (the order of the status strings and of the four
//!   OnlineStatusOptions tiles).
//! - The status bits follow BNETDocs (SID_FRIENDSLIST, https://bnetdocs.org/packet/153/sid-friendslist) and PvPGN
//!   (DND 0x02, away 0x04); realmd packs DND 0x01 and away 0x02.
//! - Location reads the server's location name (the channel or game) when it sends one, else "Online"; an offline
//!   friend reads "Offline".
//! - A second group header reads `@RecentlyPlayedWith` (reference capture 09). Its rows look like the friends' rows
//!   (reference capture 35: name, status gem and Online / Offline). The host passes them in `FriendsView::recent`;
//!   their source is UNRESOLVED on the 1.14d realm (no recently-played list), so the clients pass none.
//! - A click on a friend opens the context menu at the pointer (the original's mouse button for it is not in the
//!   layouts). Whisper puts `/w *account ` into the chat input; the realm whispers accounts with a leading `*`.
//! - The account field takes 15 characters (Battle.net account names); the layout's 256 is D2R's limit.

use super::text_input::{TextEvent, TextInput, TextKey};
use super::tree::{self, Tree};
use super::{fitting_style, input_style, scroll_parts, walk};
use crate::draw::Rect;
use crate::ui::{id, Ui};

pub const FILE: &str = "friendslistpanelhd.json";
pub const ADD_FILE: &str = "addfriendmodalhd.json";
pub const MENU_FILE: &str = "contextmenuhd.json";
pub const ACCOUNT_MAX: usize = 15;
const SCROLL: &str = "frontend/friends/list";
const HIDDEN: &[&str] = &["ClickCatcher", "OnlineStatusDropdown"];
/// lane lobby: the group headers after Friends (reference capture 34 shows all four; ref 09 the first two).
/// Their entries are UNRESOLVED on the 1.14d realm (no recently-played, block or invitation lists): the groups
/// stay empty.
const LATER_GROUPS: [&str; 3] = ["@RecentlyPlayedWith", "@Blocked", "@InvitationsDropdownTitle"];
/// lane lobby: the status strings of the `OnlineStatusOptions` tiles, in the tiles' order (HYPOTHESIS, see the
/// module: the order of `FriendList_Status` frames).
pub const STATUS_STRINGS: [&str; 4] = ["@OnlineButton", "@Busy", "@Away", "@Offline"];
/// BNETDocs SID_FRIENDSLIST status bits (https://bnetdocs.org/packet/153/sid-friendslist; PvPGN sends the same).
pub const DND: u8 = 0x02;
pub const AWAY: u8 = 0x04;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FriendRow {
    pub account: String,
    /// SID_FRIENDSLIST status bits
    pub status: u8,
    /// 0 offline, 1 online, 2 in chat, 3 public game, 4 / 5 private game
    pub location: u8,
    pub location_name: String,
}

impl FriendRow {
    /// OnlineStatusImage frame (HYPOTHESIS, see the module).
    pub fn status_frame(&self) -> u32 {
        match self.location {
            0 => 3,
            _ if self.status & DND != 0 => 1,
            _ if self.status & AWAY != 0 => 2,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FriendsView<'a> {
    /// the signed-in account
    pub me: &'a str,
    pub friends: &'a [FriendRow],
    /// lane lobby: the `@RecentlyPlayedWith` group's rows (module: no source on the 1.14d realm)
    pub recent: &'a [FriendRow],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FriendsAction {
    Close,
    Add(String),
    Remove(String),
    /// the chat input gets `/w *account `
    Whisper(String),
    /// lane lobby: the realm commands that move the own status between two tiles ([`status_commands`])
    Status(Vec<String>),
}

/// lane lobby: the chat commands that move the own status from tile `from` to tile `to`.
/// SOURCE (open-source server code): PvPGN `command.cpp` `/dnd` and `/away` toggle their own flag each. Busy is
/// `/dnd` and Away is `/away` (the tile order HYPOTHESIS of the module). Offline has no realm command
/// (UNRESOLVED: D2R's `@D2CommandsOffline` is a Battle.net feature); it only clears the other two.
pub fn status_commands(from: u32, to: u32) -> Vec<String> {
    let flag = |s: u32| match s {
        1 => Some("/dnd"),
        2 => Some("/away"),
        _ => None,
    };
    if from == to {
        return Vec::new();
    }
    flag(from).into_iter().chain(flag(to)).map(str::to_string).collect()
}

/// lane lobby: the panel's top left in pixels in a game: `inGamePosition` (reference capture 34).
pub fn in_game_anchor(ui: &Ui<'_>, t: &Tree) -> Option<[f32; 2]> {
    let p = t.nodes.first().and_then(|n| n.fields.get("inGamePosition"))?;
    Some(ui.anchored([0., 0.], crate::jsonc::xy_of(Some(p))))
}

#[derive(Debug)]
pub struct Friends {
    pub open: bool,
    /// the group header's toggle: the list shows its friends
    pub expanded: bool,
    /// the add modal's field while it is open
    pub adding: Option<TextInput>,
    /// the context menu: friend and its place in layout units
    pub menu: Option<(String, [f32; 2])>,
    /// the panel's top left in pixels (the chat's FriendsListAnchor); None: `mainMenuPosition`
    pub anchor: Option<[f32; 2]>,
    /// the `@RecentlyPlayedWith` group header's toggle
    pub recent_expanded: bool,
    /// lane lobby: the `@Blocked` and `@InvitationsDropdownTitle` headers' toggles
    pub later_expanded: [bool; 2],
    /// lane lobby: the own status the account set here (an `OnlineStatusOptions` tile, 0 online); the realm sends
    /// no confirmation the 1.14d client reads, so it follows the choice (HYPOTHESIS)
    pub status: u32,
    /// lane lobby: the `OnlineStatusDropdown` is open
    pub status_open: bool,
}

impl Default for Friends {
    fn default() -> Self {
        Self { open: false, expanded: true, adding: None, menu: None, anchor: None, recent_expanded: true, later_expanded: [false; 2], status: 0, status_open: false }
    }
}

impl Friends {
    /// The panel's rect (the host blocks the lobby below it).
    pub fn rect(&self, ui: &Ui<'_>, t: &Tree) -> Option<Rect> {
        let at = self.position(ui, t);
        self.open.then(|| t.get("BackgroundImage").map(|n| tree::rect(ui, n, at))).flatten()
    }

    /// The panel, the open context menu and the add modal; `keys` go to the modal's field.
    pub fn draw(&mut self, ui: &mut Ui<'_>, panel: &Tree, add: &Tree, menu: &Tree, v: &FriendsView<'_>, keys: &[TextKey]) -> Option<FriendsAction> {
        if !self.open {
            return None;
        }
        let mut out = None;
        let modal = self.adding.is_some();
        let has_menu = self.menu.is_some();
        let over_menu = has_menu && self.menu_rect(ui, menu).is_some_and(|r| r.contains(ui.input.cursor));
        ui.with_pointer_blocked(modal || over_menu, |ui| {
            out = self.panel(ui, panel, v);
        });
        if let Some((name, at)) = self.menu.clone() {
            if !modal {
                match context_menu(ui, menu, at, &name) {
                    Some(Some(a)) => {
                        self.menu = None;
                        out = Some(a);
                    }
                    Some(None) => self.menu = None,
                    None => {}
                }
            }
        }
        if let Some(field) = &mut self.adding {
            let mut done = None;
            for &k in keys {
                match field.apply(k, &[]) {
                    Some(TextEvent::Submit) => done = Some(true),
                    Some(TextEvent::Escape) => done = Some(false),
                    _ => {}
                }
            }
            match add_modal(ui, add, field).or(done) {
                Some(true) => {
                    let name = field.text().trim().to_string();
                    self.adding = None;
                    if !name.is_empty() {
                        out = Some(FriendsAction::Add(name));
                    }
                }
                Some(false) => self.adding = None,
                None => {}
            }
        }
        if out == Some(FriendsAction::Close) {
            self.open = false;
            self.menu = None;
        }
        out
    }

    /// The open context menu's rect.
    pub fn menu_rect(&self, ui: &Ui<'_>, menu: &Tree) -> Option<Rect> {
        self.menu.as_ref().map(|m| menu_rect(ui, menu, m.1))
    }

    /// True while the panel, its menu or its modal holds the pointer at `p` (the host blocks the lobby then).
    pub fn covers(&self, ui: &Ui<'_>, panel: &Tree, menu: &Tree, p: [f32; 2]) -> bool {
        self.open && (self.adding.is_some() || self.rect(ui, panel).is_some_and(|r| r.contains(p)) || self.menu_rect(ui, menu).is_some_and(|r| r.contains(p)))
    }

    /// The panel's offset in layout units.
    fn position(&self, ui: &Ui<'_>, t: &Tree) -> [f32; 2] {
        match self.anchor {
            Some(p) => [p[0] / ui.scale, p[1] / ui.scale],
            None => position(t),
        }
    }

    fn panel(&mut self, ui: &mut Ui<'_>, t: &Tree, v: &FriendsView<'_>) -> Option<FriendsAction> {
        let at = self.position(ui, t);
        let mut out = None;
        let list_i = t.index("FriendsList");
        let (header_h, item_h) = row_heights(ui, t);
        let shown = if self.expanded { v.friends.len() } else { 0 } + if self.recent_expanded { v.recent.len() } else { 0 };
        let content = ui.px(header_h * (1 + LATER_GROUPS.len()) as f32 + item_h * shown as f32); // Four groups
        // the panel swallows clicks that reach no widget
        if let Some(n) = t.get("BackgroundImage") {
            let r = tree::rect(ui, n, at);
            ui.interact(id(&["frontend/friends/panel"]), r, true);
        }
        walk(ui, t, at, HIDDEN, |ui, i, n| match n.name.as_str() {
            // the FriendsRecyclingListWidget's template is drawn per row by `rows`
            _ if list_i.is_some_and(|l| i != l && t.is_within(i, l)) => true,
            "PlayerName" => {
                tree::label(ui, n, at, v.me);
                true
            }
            "CloseButton" => {
                if tree::button(ui, "frontend/friends", n, at, true) {
                    out = Some(FriendsAction::Close);
                }
                true
            }
            "FriendsList" => {
                if let Some((name, p)) = self.rows(ui, t, i, at, v, (header_h, item_h)) {
                    self.menu = Some((name, p));
                }
                true
            }
            "ScrollBar" => {
                if let Some(li) = list_i {
                    let view = tree::rect(ui, &t.nodes[li], at);
                    ui.scroll(SCROLL, &scroll_parts(n), view, content, tree::rect(ui, n, at));
                }
                true
            }
            // lane lobby: the own status button; its StatusIcon shows the chosen tile
            "OnlineStatus" => {
                if tree::button(ui, "frontend/friends", n, at, true) {
                    self.status_open = !self.status_open;
                }
                let tip = crate::options::tip_style(ui, &serde_json::Value::Null);
                let r = tree::rect(ui, n, at);
                let text = ui.assets.text(n.str("tooltipString").unwrap_or("@OnlineButton"));
                ui.tooltip(id(&["frontend/friends/status"]), r, &text, &tip);
                true
            }
            "StatusIcon" => {
                if let Some(s) = n.str("filename").and_then(|f| ui.sheet(f)) {
                    let p = tree::origin(ui, n, at);
                    ui.image_in(&s, self.status.min(s.frames.saturating_sub(1)), Rect::new(p[0], p[1], ui.px(s.frame_w as f32), ui.px(s.h as f32)), [1.; 4]);
                }
                true
            }
            "AddFriends" => {
                if tree::button(ui, "frontend/friends", n, at, true) {
                    self.adding = Some(TextInput::new(ACCOUNT_MAX, false));
                    self.menu = None;
                }
                true
            }
            _ => false,
        });
        if self.status_open {
            if let Some(a) = self.status_dropdown(ui, t, at) {
                out = Some(a);
            }
        }
        out
    }

    /// lane lobby: the open `OnlineStatusDropdown`: its frame and the four `OnlineStatusOptions` tiles (the
    /// `FriendList_StatusTiles` image, frame 1 under the pointer: HYPOTHESIS, and the tile's `OnlineStatusGem`).
    /// The hovered tile's status string shows as a tooltip (reference capture 34 shows "Offline" beside the list).
    fn status_dropdown(&mut self, ui: &mut Ui<'_>, t: &Tree, at: [f32; 2]) -> Option<FriendsAction> {
        let frame_i = t.index("OnlineStatusDropdown")?;
        tree::draw_static(ui, &t.nodes[frame_i], at);
        let tpl = t.index_in(frame_i, "OnlineStatusTemplate")?;
        let row_h = t.nodes[tpl].size[1];
        let tip = crate::options::tip_style(ui, &serde_json::Value::Null);
        let mut out = None;
        for (r, key) in STATUS_STRINGS.iter().enumerate() {
            let off = [at[0], at[1] + row_h * r as f32];
            let row = tree::rect(ui, &t.nodes[tpl], off);
            let resp = ui.interact(id(&["frontend/friends/status_tile", key]), row, true);
            for i in tpl + 1..t.nodes.len() {
                let n = &t.nodes[i];
                if n.depth <= t.nodes[tpl].depth {
                    break;
                }
                let Some(s) = n.str("filename").and_then(|f| ui.sheet(f)) else { continue };
                let frame = match n.name.as_str() {
                    "Image" => u32::from(resp.hovered).min(s.frames.saturating_sub(1)),
                    "OnlineStatusGem" => (r as u32).min(s.frames.saturating_sub(1)),
                    _ => continue,
                };
                let p = tree::origin(ui, n, off);
                ui.image_in(&s, frame, Rect::new(p[0], p[1], ui.px(s.frame_w as f32), ui.px(s.h as f32)), [1.; 4]);
            }
            let text = ui.assets.text(key);
            ui.tooltip(id(&["frontend/friends/status_tip", key]), row, &text, &tip);
            if resp.clicked {
                out = Some(FriendsAction::Status(status_commands(self.status, r as u32)));
                self.status = r as u32;
                self.status_open = false;
            }
        }
        out
    }

    /// The group header and the friends; returns the clicked friend and the pointer in layout units.
    fn rows(&mut self, ui: &mut Ui<'_>, t: &Tree, list: usize, at: [f32; 2], v: &FriendsView<'_>, (header_h, item_h): (f32, f32)) -> Option<(String, [f32; 2])> {
        let tpl = t.index_in(list, "Template")?;
        let view = tree::rect(ui, &t.nodes[list], at);
        let scroll = ui.st.scroll.get(&id(&[SCROLL])).copied().unwrap_or(0.) / ui.scale;
        let mut clicked = None;
        ui.push_clip(view);
        let base = [at[0], at[1] - scroll];
        if let Some(i) = t.index_in(tpl, "ListToggle") {
            if tree::toggle(ui, "frontend/friends/header", &t.nodes[i], base, self.expanded, true) {
                self.expanded = !self.expanded;
            }
        }
        if let Some(i) = t.index_in(tpl, "ToggleButtonText") {
            tree::draw_static(ui, &t.nodes[i], base);
        }
        let item = t.index_in(tpl, "ListItem");
        let shown = if self.expanded { v.friends.len() } else { 0 };
        // lane lobby: the rows in list order: the friends under the first header, the recent players under the
        // second (`y` is the row's offset from the list top in layout units)
        let mut rows: Vec<(f32, &FriendRow)> = v.friends.iter().take(shown).enumerate().map(|(r, f)| (header_h + item_h * r as f32, f)).collect();
        let recent = if self.recent_expanded { v.recent.len() } else { 0 };
        rows.extend(v.recent.iter().take(recent).enumerate().map(|(r, f)| (header_h * 2. + item_h * (shown + r) as f32, f)));
        // lane lobby: the later group headers (LATER_GROUPS); only the recent group has rows
        for (g, key) in LATER_GROUPS.iter().enumerate() {
            let above = shown + if g > 0 { recent } else { 0 };
            let off = [base[0], base[1] + header_h * (1 + g) as f32 + item_h * above as f32];
            let on = if g == 0 { self.recent_expanded } else { self.later_expanded[g - 1] };
            if let Some(i) = t.index_in(tpl, "ListToggle") {
                if tree::toggle(ui, &format!("frontend/friends/group{g}"), &t.nodes[i], off, on, true) {
                    match g {
                        0 => self.recent_expanded = !on,
                        _ => self.later_expanded[g - 1] = !on,
                    }
                }
            }
            if let Some(i) = t.index_in(tpl, "ToggleButtonText") {
                let text = ui.assets.text(key);
                tree::label(ui, &t.nodes[i], off, &text);
            }
        }
        for (y, f) in rows {
            let Some(item) = item else { break };
            let off = [base[0], base[1] + y];
            let row = Rect::new(view.x, view.y + ui.px(off[1] - at[1]), view.w, ui.px(item_h));
            if row.bottom() < view.y || row.y > view.bottom() {
                continue;
            }
            if ui.interact(id(&["frontend/friends/row", &f.account]), row, true).clicked {
                clicked = Some((f.account.clone(), [ui.input.cursor[0] / ui.scale, ui.input.cursor[1] / ui.scale]));
            }
            for i in item + 1..t.nodes.len() {
                let n = &t.nodes[i];
                if n.depth <= t.nodes[item].depth {
                    break;
                }
                match n.name.as_str() {
                    "Image" => tree::draw_static(ui, n, off),
                    "OnlineStatusImage" => {
                        if let Some(s) = n.str("filename").and_then(|name| ui.sheet(name)) {
                            let p = tree::origin(ui, n, off);
                            let r = Rect::new(p[0], p[1], ui.px(s.frame_w as f32), ui.px(s.h as f32));
                            ui.image_in(&s, f.status_frame().min(s.frames.saturating_sub(1)), r, [1.; 4]);
                        }
                    }
                    "Name" => {
                        let st = fitting_style(ui, n, &f.account);
                        ui.text(&f.account, &st, tree::rect(ui, n, off));
                    }
                    "Location" => {
                        let text = location(ui, f);
                        tree::label(ui, n, off, &text);
                    }
                    _ => {}
                }
            }
        }
        ui.pop_clip();
        clicked
    }
}

/// The Location line (HYPOTHESIS, see the module).
fn location(ui: &Ui<'_>, f: &FriendRow) -> String {
    let mut text = match (f.location, f.location_name.is_empty()) {
        (0, _) => return ui.assets.text("@Offline"),
        (_, false) => f.location_name.clone(),
        _ => ui.assets.text("@OnlineButton"),
    };
    let state = if f.status & DND != 0 {
        Some("@Busy")
    } else if f.status & AWAY != 0 {
        Some("@Away")
    } else {
        None
    };
    if let Some(k) = state {
        text = format!("{} - {text}", ui.assets.text(k));
    }
    text
}

/// The panel's `mainMenuPosition`.
fn position(t: &Tree) -> [f32; 2] {
    crate::jsonc::xy_of(t.nodes.first().and_then(|n| n.fields.get("mainMenuPosition")))
}

/// The header and item heights in layout units: their sprites' heights.
fn row_heights(ui: &Ui<'_>, t: &Tree) -> (f32, f32) {
    let h = |name: &str, d: f32| t.get(name).and_then(|n| n.str("filename")).and_then(|f| ui.sheet(f)).map_or(d, |s| s.h as f32);
    (h("ListToggle", 54.), t.index("ListItem").and_then(|i| t.index_in(i, "Image")).and_then(|i| t.nodes[i].str("filename")).and_then(|f| ui.sheet(f)).map_or(98., |s| s.h as f32))
}

const MENU_ITEMS: [&str; 2] = ["@ContextMenuWhisper", "@ContextMenuRemoveFriend"];

fn menu_rect(ui: &Ui<'_>, t: &Tree, at: [f32; 2]) -> Rect {
    menu_rect_rows(ui, t, at, MENU_ITEMS.len())
}

/// A context menu's rect with `rows` options under the title, `at` in layout units from the top left.
pub fn menu_rect_rows(ui: &Ui<'_>, t: &Tree, at: [f32; 2], rows: usize) -> Rect {
    let w = t.get("TitleImage").map_or(760., |n| n.size[0]);
    let row = t.get("template").map_or(54., |n| n.size[1]);
    let title = t.get("TitleImage").map_or(54., |n| n.size[1]);
    let p = ui.anchored([0., 0.], at);
    Rect::new(p[0], p[1], ui.px(w), ui.px(title + row * rows as f32))
}

/// The context menu at `at`: Some(Some(action)) on a choice, Some(None) when a click lands outside.
fn context_menu(ui: &mut Ui<'_>, t: &Tree, at: [f32; 2], name: &str) -> Option<Option<FriendsAction>> {
    let items: Vec<String> = MENU_ITEMS.iter().map(|k| ui.assets.text(k)).collect();
    menu(ui, t, "frontend/friends/menu", at, name, &items).map(|c| c.map(|k| if k == 0 { FriendsAction::Whisper(name.to_string()) } else { FriendsAction::Remove(name.to_string()) }))
}

/// `contextmenuhd.json` at `at` (layout units from the top left): the TitleImage with `title` and one OptionsList row
/// per item (`template`: Image, TextBox gold, hovered white). Some(Some(row)) on a choice, Some(None) when a click
/// lands outside, None while it stays open.
pub fn menu(ui: &mut Ui<'_>, t: &Tree, scope: &str, at: [f32; 2], title: &str, items: &[String]) -> Option<Option<usize>> {
    let r = menu_rect_rows(ui, t, at, items.len());
    let mut chosen = None;
    if let Some(n) = t.get("TitleImage") {
        tree::draw_static(ui, n, at);
        if let Some(tn) = t.get("Title") {
            let st = fitting_style(ui, tn, title);
            ui.text(title, &st, tree::rect(ui, n, at));
        }
    }
    let (Some(tpl), title_h) = (t.index("template"), t.get("TitleImage").map_or(54., |n| n.size[1])) else { return None };
    let tn = &t.nodes[tpl];
    let base = crate::jsonc::color_of(tn.fields.get("baseColor")).unwrap_or([1.; 4]);
    let hovered = crate::jsonc::color_of(tn.fields.get("hoveredColor")).unwrap_or([1.; 4]);
    for (k, text) in items.iter().enumerate() {
        let off = [at[0], at[1] + title_h + tn.size[1] * k as f32 - tn.at[1]];
        let row = tree::rect(ui, tn, off);
        let resp = ui.interact(id(&[scope, &k.to_string()]), row, true);
        for i in tpl + 1..t.nodes.len() {
            let n = &t.nodes[i];
            if n.depth <= tn.depth {
                break;
            }
            match n.name.as_str() {
                "Image" => tree::draw_static(ui, n, off),
                "TextBox" => {
                    let st = fitting_style(ui, n, text).color(if resp.hovered { hovered } else { base });
                    ui.text(text, &st, row);
                }
                _ => {}
            }
        }
        if resp.clicked {
            chosen = Some(k);
        }
    }
    if chosen.is_some() {
        return Some(chosen);
    }
    if ui.input.pressed && !r.contains(ui.input.cursor) {
        return Some(None);
    }
    if r.contains(ui.input.cursor) {
        ui.blocked = true;
    }
    None
}

/// The add modal: Some(true) on Confirm, Some(false) on Cancel.
fn add_modal(ui: &mut Ui<'_>, t: &Tree, field: &mut TextInput) -> Option<bool> {
    let mut out = None;
    for n in &t.nodes {
        match n.name.as_str() {
            "ClickCatcher" | "Info" => {}
            "InputText" => {
                let r = tree::rect(ui, n, [0., 0.]);
                let st = input_style(n);
                field.draw(ui, r, &st, true, [st.color[0], st.color[1], st.color[2], 0.5], &[]);
            }
            "Confirm" => {
                if tree::button(ui, "frontend/friends/add", n, [0., 0.], !field.text().trim().is_empty()) {
                    out = Some(true);
                }
            }
            "Cancel" => {
                if tree::button(ui, "frontend/friends/add", n, [0., 0.], true) {
                    out = Some(false);
                }
            }
            _ if n.kind == "TextBoxWidget" || n.kind == "ImageWidget" => tree::draw_static(ui, n, [0., 0.]),
            _ => {}
        }
    }
    if ui.input.pressed {
        ui.consumed = true;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::testing;
    use crate::ui::UiState;

    #[test]
    fn status_frames() {
        let f = |status, location| FriendRow { status, location, ..FriendRow::default() }.status_frame();
        assert_eq!((f(0, 0), f(0, 2), f(DND, 1), f(AWAY, 3), f(DND, 0)), (3, 0, 1, 2, 3));
    }

    #[test]
    fn installed_friends_draw() {
        let (assets, mut fonts) = testing::installed();
        let panel = Tree::load(&assets, FILE).expect("friends layout");
        let add = Tree::load(&assets, ADD_FILE).expect("add friend layout");
        let menu = Tree::load(&assets, MENU_FILE).expect("context menu layout");
        let friends = vec![
            FriendRow { account: "orvalin".into(), status: 1, location: 2, location_name: "Diablo II".into() },
            FriendRow { account: "mirelle".into(), status: AWAY, location: 1, location_name: String::new() },
            FriendRow { account: "tobrin".into(), status: DND | 1, location: 3, location_name: "cows".into() },
            FriendRow { account: "quessa".into(), status: 0, location: 0, location_name: String::new() },
        ];
        let v = FriendsView { me: "realmtest", friends: &friends, recent: &[] };
        let mut st = UiState::default();
        let mut fr = Friends { open: true, ..Friends::default() };
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
            assert_eq!(fr.draw(ui, &panel, &add, &menu, &v, &[]), None);
        });
        testing::dump("realm-friends.png", &list, &fonts, 1920, 1080);
        // a click on the first friend opens the menu; its second item removes the friend
        let scale = 1080. / 2160.;
        let li = panel.get("FriendsList").unwrap();
        let at = position(&panel);
        let p = [(at[0] + li.at[0] + 200.) * scale, (at[1] + li.at[1] + 60. + 40.) * scale];
        testing::frames(&assets, &mut fonts, &mut st, &testing::click(p), 1920, 1080, |ui, _| {
            fr.draw(ui, &panel, &add, &menu, &v, &[]);
        });
        let Some((name, m)) = fr.menu.clone() else { panic!("menu not open") };
        assert_eq!(name, "orvalin");
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
            fr.draw(ui, &panel, &add, &menu, &v, &[]);
        });
        testing::dump("realm-friends-menu.png", &list, &fonts, 1920, 1080);
        let q = [(m[0] + 100.) * scale, (m[1] + 54. + 54. + 27.) * scale];
        let mut got = None;
        testing::frames(&assets, &mut fonts, &mut st, &testing::click(q), 1920, 1080, |ui, _| {
            if let Some(a) = fr.draw(ui, &panel, &add, &menu, &v, &[]) {
                got = Some(a);
            }
        });
        assert_eq!(got, Some(FriendsAction::Remove("orvalin".into())));
        // the add modal: typing and Enter
        fr.adding = Some(TextInput::new(ACCOUNT_MAX, false));
        let keys: Vec<TextKey> = "newpal".chars().map(TextKey::Char).collect();
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
            fr.draw(ui, &panel, &add, &menu, &v, &keys);
        });
        testing::dump("realm-friends-add.png", &list, &fonts, 1920, 1080);
        let mut got = None;
        testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
            got = fr.draw(ui, &panel, &add, &menu, &v, &[TextKey::Enter]);
        });
        assert_eq!(got, Some(FriendsAction::Add("newpal".into())));
        assert!(assets.missing.borrow().iter().all(|m| !m.contains("sprite")), "missing sprites: {:?}", assets.missing.borrow());
    }
}

