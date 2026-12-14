//! The lobby without its 3D captures: `lobbybackgroundpanelhd.json` (background, the Create Game / Join Game /
//! Ladder tabs, Exit Lobby, the character's name and level), `creategamepanelhd.json` and `joingamepanelhd.json`, and
//! the chat on the left ([`super::chat`]), the friends list ([`super::friends`]) and the Ladder tab ([`super::ladder`]).
//!
//! SOURCE (installed layouts): field lengths (`maxStringLength` 15 / 15 / 31 and 15 / 15 / 15), the difficulty buttons
//! (`CreateGame_DifficultyBTN`) with the `DifficultySelector` image, `MaxPlayersInput` 1..8 and
//! `MaxLevelDifferenceInput` 0..99 with their `scrollUpButton` / `scrollDownButton` fields, the
//! `CharacterDifferenceToggle`; the games list template (`JoinGame_Slats`, GameName, PlayerCount), the
//! `JoinGameSelector` border, the Settings / Players tabs, ElapsedTime, LevelRange, Description and the player list
//! entries; JoinButton and Refresh. MCP_CREATEGAME's level difference 0xff means unrestricted (BNETDocs, public
//! documentation; `mcp_client.rs`).
//!
//! HYPOTHESIS: a click on a game selects it, fills the name field and asks the host for its details; a click on the
//! selected game joins it (`itemSelectionMessage` JoinGame:JoinGame). The search field filters the list here
//! (case-insensitive substring). Switching to Join Game asks for a fresh list.
//! HYPOTHESIS: the level range reads "low - high" and the elapsed time H:MM:SS (no installed format).
//! HYPOTHESIS: the selector border is 2 layout units wide.
//! HYPOTHESIS: Escape leaves the lobby.
//!
//! Lane lobby (reference captures 08 to 17):
//! - The ChatGem (`Lobby\Final\ChatGem`, untoggled 0, toggled 1, `sound` `cursor_lobby_gem_hd`) toggles and puts
//!   `@Gem Activated` / `@Gem Deactivated` into the chat history ([`ChatLine::Gem`]). The Perfect Gem
//!   (`@Perfect Gem Activated`) and the gem's purpose (`@ChatGemMode`, `@OptionsMenuChatGemModeDescription`
//!   "Working as intended.") are UNRESOLVED.
//! - The channel members, their names and the right-click menu: [`members`].
//! - Join Game: the DifficultyDropdown (`difficultyLabels`, `JoinGame:FilterDifficulty`) is drawn with the ladder's
//!   dropdown art (HYPOTHESIS, the layout names none) and starts at the highest difficulty the character may enter
//!   (HYPOTHESIS, reference capture 08). It goes to MCP_GAMELIST's filter word; realmd ignores it and lists no
//!   difficulty, so the realm's game list is not filtered by it. The Settings tab shows `@LevelRestrictionAny` for an
//!   unrestricted game and `@LevelRestrictionRange` "%d to %d" otherwise, and the item spacing
//!   `@ItemDropSpacingLegacyHD` "Legacy" (HYPOTHESIS: every 1.14d game drops items the legacy way).
//! - Create Game: the Friends List Joining, Item Spacing and Terrorized check boxes are drawn and toggle; they are
//!   presentation only (MCP_CREATEGAME has no field for them). Their retail defaults are UNRESOLVED; they start
//!   checked as in reference capture 15.
//! - UNRESOLVED (hidden): the games list's DesecratedIndicator and PingIndicator and the DesecratedCheckbox (the
//!   1.14d game list carries no terror zone or latency data).

pub mod capture; // lobby: the 3D capture views and their images (ref 08)
pub mod members;

use super::chat::{channel_command, command_words, Chat, ChatAction, ChatLine, ChatView};
use members::{LobbyMember, MemberAction, Members};
use super::friends::{Friends, FriendsAction, FriendsView};
use super::ladder::{Ladder, LadderAction, LadderChoice, LadderView};
use super::modal::Modal;
use super::text_input::{TextEvent, TextInput, TextKey};
use super::tree::{self, Node, Tree};
use super::{fitting_style, hms, input_style, level_class, scroll_parts, walk, CharacterRow, Layouts};
use crate::draw::Rect;
use crate::ui::{id, NumberParts, Ui};
use serde_json::Value;

pub const FILE: &str = "lobbybackgroundpanelhd.json";
pub const CREATE_FILE: &str = "creategamepanelhd.json";
pub const JOIN_FILE: &str = "joingamepanelhd.json";

const HIDDEN_LOBBY: &[&str] = &[
    "FlatBackground", "MainCaptureCamera", "MainCharacterCapture", "MainFigurine", "CharacterCapture1", "CharacterCapture2", "CharacterCapture3",
    "CharacterCapture4", "CharacterCapture5", "CharacterCapture6", "CharacterCapture7", "CharacterCapture8", "Figurine1", "Figurine2", "Figurine3",
    "Figurine4", "Figurine5", "Figurine6", "Figurine7", "Figurine8", "NameTemplate", "MutedTemplate", "ClickAreaTemplate",
];
/// drawn by [`members::Members::draw`]
const MEMBER_ARROWS: [&str; 4] = ["LargeLeftArrow", "SmallLeftArrow", "LargeRightArrow", "SmallRightArrow"];
const CREATE_OPTIONS: [&str; 3] = ["AllowBnetFriendsJoinCheckbox", "ItemSpacingCheckbox", "DesecratedZonesCheckbox"];
const HIDDEN_CREATE: &[&str] = &[];
const HIDDEN_JOIN: &[&str] = &["GameListRedirector", "DesecratedCheckbox", "PlayerListScrollBar"];
const GAMES_SCROLL: &str = "frontend/join/games";
const PLAYERS_SCROLL: &str = "frontend/join/players";

pub const TAB_CREATE: usize = 0;
pub const TAB_JOIN: usize = 1;
pub const TAB_LADDER: usize = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameRow {
    pub name: String,
    pub players: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameDetailsRow {
    pub name: String,
    pub elapsed_s: u32,
    pub level_range: Option<(u8, u8)>,
    pub description: String,
    /// name, MCP class, level
    pub players: Vec<(String, u8, u8)>,
}

/// What the host shows this frame.
pub struct LobbyFrame<'a> {
    pub character: &'a CharacterRow,
    pub games: &'a [GameRow],
    pub details: Option<&'a GameDetailsRow>,
    /// highest difficulty the character may create (0 Normal, 1 Nightmare, 2 Hell)
    pub max_difficulty: u8,
    pub busy: bool,
    pub chat: ChatView<'a>,
    pub friends: FriendsView<'a>,
    pub ladder: LadderView<'a>,
    /// the channel's other members (statstrings), in the server's order
    pub members: &'a [LobbyMember],
    /// this frame's right click, in pixels
    pub right_click: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewGameRequest {
    pub name: String,
    pub password: String,
    pub description: String,
    pub difficulty: u8,
    pub max_players: u8,
    /// MCP_CREATEGAME level difference; 0xff unrestricted
    pub level_difference: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LobbyEvent {
    Exit,
    Refresh,
    Details(String),
    Create(NewGameRequest),
    Join { name: String, password: String },
    /// a chat line or slash command
    Chat(String),
    JoinChannel(String),
    /// the friends list opened: read it again
    Friends,
    /// `/f a account`
    AddFriend(String),
    /// `/f r account`
    RemoveFriend(String),
    /// MCP_REQUESTLADDERDATA of the ladder from rank `start` (the host maps the choice to the MCP ladder type)
    Ladder { ladder: LadderChoice, start: u16 },
    /// a line the client adds to the history itself (the chat gem)
    Note(ChatLine),
    /// a member's rank: the overall or class ladder of its kind
    Rank { member: LobbyMember, by_class: bool },
    /// the Join Game list filter: MCP_GAMELIST difficulty (0 Normal .. 2 Hell) and search text
    Filter { difficulty: u8, search: String },
    /// lane lobby: chat commands sent in order (the own status: `friends::status_commands`)
    Commands(Vec<String>),
}

#[derive(Debug)]
pub struct Lobby {
    pub tab: usize,
    pub game_name: TextInput,
    pub game_password: TextInput,
    pub description: TextInput,
    pub difficulty: u8,
    pub max_players: i32,
    pub limit_level: bool,
    pub level_difference: i32,
    pub join_name: TextInput,
    pub join_password: TextInput,
    pub search: TextInput,
    pub selected: Option<String>,
    pub details_tab: usize,
    /// focused field: index into the tab's field order
    pub focus: usize,
    pub message: Option<Modal>,
    pub chat: Chat,
    pub friends: Friends,
    pub ladder: Ladder,
    /// the chat gem's toggle
    pub gem: bool,
    pub members: Members,
    /// the Join Game difficulty filter; None: the character's highest
    pub filter_difficulty: Option<usize>,
    /// Create Game: Friends List Joining, Item Spacing, Terrorized (presentation only)
    pub create_options: [bool; 3],
}

/// The online game settings page's values (clientui `d2r_options::online`: the installed
/// `onlinegameoptionspanelhd.json` rows under `@GameCreationHD`), which seed the Create Game tab when the lobby opens:
/// `online.max_players`, `online.level_difference`, `online.max_level_difference`. A missing store or value keeps the
/// tab's own start (8 players, no level limit, 0).
pub fn online_create_settings() -> (i32, bool, i32) {
    let Some(s) = d2r_options::global().and_then(|s| s.read().ok().map(|s| [s.get("online.max_players"), s.get("online.level_difference"), s.get("online.max_level_difference")])) else {
        return (8, false, 0);
    };
    let players = s[0].as_i64().map_or(8, |v| v.clamp(1, 8) as i32);
    let limit = s[1].as_bool().unwrap_or(false);
    let diff = s[2].as_i64().map_or(0, |v| v.clamp(0, 99) as i32);
    (players, limit, diff)
}

impl Default for Lobby {
    fn default() -> Self {
        let (max_players, limit_level, level_difference) = online_create_settings();
        Self {
            tab: TAB_JOIN,
            game_name: TextInput::new(15, false),
            game_password: TextInput::new(15, true),
            description: TextInput::new(31, false),
            difficulty: 0,
            max_players,
            limit_level,
            level_difference,
            join_name: TextInput::new(15, false),
            join_password: TextInput::new(15, true),
            search: TextInput::new(15, false),
            selected: None,
            details_tab: 0,
            focus: 0,
            message: None,
            chat: Chat::default(),
            friends: Friends::default(),
            ladder: Ladder::default(),
            gem: false,
            members: Members::default(),
            filter_difficulty: None,
            create_options: [true; 3],
        }
    }
}

const CREATE_FIELDS: [&str; 3] = ["GameNameInput", "PasswordInput", "DescriptionInput"];
const JOIN_FIELDS: [&str; 3] = ["NameInput", "PasswordInput", "SearchInput"];
/// When `D2R_REALM_KEYNAV_POLISH` is on, focus slot 2 is Difficulty
/// (`Game Name -> Password -> Difficulty -> Description/Search`) on both Create and Join tabs.
const DIFFICULTY_FOCUS: usize = 2;

impl Lobby {
    /// Opens on `tab` (Play: Create Game; Lobby: Join Game, the layout's `defaultTab` 1).
    pub fn open(tab: usize) -> Self {
        Self { tab, ..Self::default() }
    }

    pub fn show_message(&mut self, text: impl Into<String>) {
        self.message = Some(Modal::message(text));
    }

    fn focus_count() -> usize {
        if super::character_select::realm_keynav_polish_on() { 4 } else { 3 }
    }

    fn field_focus_index(i: usize) -> usize {
        if super::character_select::realm_keynav_polish_on() && i == 2 { 3 } else { i }
    }

    fn field(&mut self, tab: usize, i: usize) -> &mut TextInput {
        let idx = if super::character_select::realm_keynav_polish_on() && i == 3 { 2 } else { i };
        match (tab, idx) {
            (TAB_CREATE, 0) => &mut self.game_name,
            (TAB_CREATE, 1) => &mut self.game_password,
            (TAB_CREATE, _) => &mut self.description,
            (_, 0) => &mut self.join_name,
            (_, 1) => &mut self.join_password,
            _ => &mut self.search,
        }
    }

    pub fn create_request(&self) -> Option<NewGameRequest> {
        (!self.game_name.is_empty()).then(|| NewGameRequest {
            name: self.game_name.text().into(),
            password: self.game_password.text().into(),
            description: self.description.text().into(),
            difficulty: self.difficulty,
            max_players: self.max_players.clamp(1, 8) as u8,
            level_difference: if self.limit_level { self.level_difference.clamp(0, 99) as u8 } else { 0xff },
        })
    }

    fn join_request(&self) -> Option<LobbyEvent> {
        (!self.join_name.is_empty()).then(|| LobbyEvent::Join { name: self.join_name.text().into(), password: self.join_password.text().into() })
    }

    /// The games the search field lets through.
    pub fn shown_games<'g>(&self, games: &'g [GameRow]) -> Vec<&'g GameRow> {
        let q = self.search.text().to_lowercase();
        games.iter().filter(|g| q.is_empty() || g.name.to_lowercase().contains(&q)).collect()
    }

    pub fn draw(&mut self, ui: &mut Ui<'_>, l: &Layouts, f: &LobbyFrame<'_>, keys: &[TextKey]) -> Option<LobbyEvent> {
        self.draw_with_zone_choice(ui, l, f, keys, None)
    }

    /// None preserves the standalone lobby's presentation-only checkbox.
    /// A bound preference survives switching to a locked difficulty.
    pub fn draw_with_zone_choice(
        &mut self, ui: &mut Ui<'_>, l: &Layouts, f: &LobbyFrame<'_>, keys: &[TextKey],
        zones: Option<([bool; 3], &mut bool)>,
    ) -> Option<LobbyEvent> {
        let enter = keys.contains(&TextKey::Enter);
        let escape = keys.contains(&TextKey::Escape);
        let mut out = None;
        let over_menu = self.members.menu_rect(ui, &l.context_menu).is_some_and(|r| r.contains(ui.input.cursor));
        let blocked = self.message.is_some() || over_menu || self.friends.covers(ui, &l.friends, &l.context_menu, ui.input.cursor);
        let words = command_words(ui.assets);
        self.friends.anchor = super::chat::friends_anchor(ui, &l.chat);
        ui.with_pointer_blocked(blocked, |ui| {
            out = self.draw_background(ui, &l.lobby, f);
            if let Some(a) = self.chat.draw_with(ui, &l.chat, &f.chat, !f.busy, &words) {
                out = self.chat_event(a);
            }
            let sub = match self.tab {
                TAB_CREATE => self.draw_create(ui, &l.create_game, f, zones),
                TAB_JOIN => self.draw_join(ui, &l.join_game, f),
                _ => self.ladder.draw(ui, &l.ladder, &f.ladder, !f.busy).map(|LadderAction::Request { ladder, start }| LobbyEvent::Ladder { ladder, start }),
            };
            out = sub.or(out.take());
        });
        if let Some(a) = ui.with_pointer_blocked(self.message.is_some(), |ui| self.members.draw_menu(ui, &l.context_menu)) {
            out = self.member_event(a).or(out.take());
        }
        let friend_keys: &[TextKey] = if self.friends.adding.is_some() { keys } else { &[] };
        let action = ui.with_pointer_blocked(self.message.is_some(), |ui| self.friends.draw(ui, &l.friends, &l.add_friend, &l.context_menu, &f.friends, friend_keys));
        if let Some(a) = action {
            out = self.friends_event(a).or(out.take());
        }
        if let Some(m) = &mut self.message {
            if m.draw(ui, &l.confirm, enter, escape).is_some() {
                self.message = None;
            }
            return None;
        }
        if out.is_some() {
            return out;
        }
        if self.friends.adding.is_some() {
            return None;
        }
        if self.chat.focused {
            let a = self.chat.keys_with(keys, f.chat.users, &words)?;
            return self.chat_event(a);
        }
        let tab = self.tab;
        if tab == TAB_LADDER {
            return keys.contains(&TextKey::Escape).then_some(LobbyEvent::Exit);
        }
        let n_focus = Self::focus_count();
        for &k in keys {
            let focus = self.focus % n_focus;
            if super::character_select::realm_keynav_polish_on() && focus == DIFFICULTY_FOCUS {
                match k {
                    TextKey::Tab => self.focus = (focus + 1) % n_focus,
                    TextKey::BackTab => self.focus = (focus + n_focus - 1) % n_focus,
                    TextKey::Left | TextKey::Up if !f.busy => {
                        if tab == TAB_CREATE {
                            self.difficulty = self.difficulty.min(f.max_difficulty).saturating_sub(1);
                        } else {
                            let cur = self.filter_difficulty.unwrap_or(usize::from(f.max_difficulty)).min(usize::from(f.max_difficulty));
                            let next = cur.saturating_sub(1);
                            if next != cur {
                                self.filter_difficulty = Some(next);
                                return Some(LobbyEvent::Filter { difficulty: next as u8, search: self.search.text().into() });
                            }
                        }
                    }
                    TextKey::Right | TextKey::Down if !f.busy => {
                        if tab == TAB_CREATE {
                            self.difficulty = (self.difficulty.min(f.max_difficulty) + 1).min(f.max_difficulty);
                        } else {
                            let cur = self.filter_difficulty.unwrap_or(usize::from(f.max_difficulty)).min(usize::from(f.max_difficulty));
                            let next = (cur + 1).min(usize::from(f.max_difficulty));
                            if next != cur {
                                self.filter_difficulty = Some(next);
                                return Some(LobbyEvent::Filter { difficulty: next as u8, search: self.search.text().into() });
                            }
                        }
                    }
                    TextKey::Enter if !f.busy => {
                        return if tab == TAB_CREATE { self.create_request().map(LobbyEvent::Create) } else { self.join_request() };
                    }
                    TextKey::Escape => return Some(LobbyEvent::Exit),
                    _ => {}
                }
                continue;
            }
            match self.field(tab, focus).apply(k, &[]) {
                Some(TextEvent::Next) => self.focus = (focus + 1) % n_focus,
                Some(TextEvent::Previous) => self.focus = (focus + n_focus - 1) % n_focus,
                Some(TextEvent::Submit) if !f.busy => {
                    return if tab == TAB_CREATE { self.create_request().map(LobbyEvent::Create) } else { self.join_request() };
                }
                Some(TextEvent::Escape) => return Some(LobbyEvent::Exit),
                _ => {}
            }
        }
        None
    }

    fn draw_background(&mut self, ui: &mut Ui<'_>, t: &Tree, f: &LobbyFrame<'_>) -> Option<LobbyEvent> {
        let mut out = None;
        walk(ui, t, [0., 0.], HIDDEN_LOBBY, |ui, _, n| match n.name.as_str() {
            "LobbyTabs" => {
                if let Some(tab) = tree::tabs(ui, "frontend/lobby", n, [0., 0.], self.tab, &[!f.busy, !f.busy, !f.busy]) {
                    if tab != self.tab {
                        self.tab = tab;
                        self.focus = 0;
                        if super::character_create::realm_polish_on() {
                            self.chat.focused = false;
                        }
                        if tab == TAB_JOIN {
                            out = Some(LobbyEvent::Refresh);
                        }
                        if tab == TAB_LADDER {
                            // HYPOTHESIS: the ladder is read again each time the tab opens
                            // (`LadderLeaderboardRefreshMessage` "refreshed when selecting the tab")
                            self.ladder.reset_request();
                        }
                    }
                }
                true
            }
            "ExitLobby" => {
                if tree::button(ui, "frontend/lobby", n, [0., 0.], true) {
                    out = Some(LobbyEvent::Exit);
                }
                true
            }
            "Name" => {
                let style = fitting_style(ui, n, &f.character.name);
                ui.text(&f.character.name, &style, tree::rect(ui, n, [0., 0.]));
                true
            }
            "Level&Class" => {
                let text = level_class(ui.assets, f.character.level, f.character.class);
                tree::label(ui, n, [0., 0.], &text);
                true
            }
            "ChatGem" => {
                if tree::toggle(ui, "frontend/lobby", n, [0., 0.], self.gem, !f.busy) {
                    self.gem = !self.gem;
                    if let Some(s) = n.str("sound") {
                        ui.sounds.push(s.to_string());
                    }
                    out = Some(LobbyEvent::Note(ChatLine::Gem(self.gem)));
                }
                true
            }
            name if MEMBER_ARROWS.contains(&name) => true,
            _ if n.kind == "AnimatedImageWidget" => {
                animated(ui, n);
                true
            }
            _ => false,
        });
        self.members.draw(ui, t, f.members, f.right_click, !f.busy);
        out
    }

    fn input(&mut self, ui: &mut Ui<'_>, n: &Node, tab: usize, order: &[&str], enabled: bool) {
        let Some(raw_i) = order.iter().position(|x| *x == n.name) else { return };
        let i = Self::field_focus_index(raw_i);
        let r = tree::rect(ui, n, [0., 0.]);
        if ui.interact(id(&["frontend/field", &tab.to_string(), &n.name]), r, enabled).clicked {
            self.focus = i;
            self.chat.focused = false;
        }
        let focused = self.focus == i && !self.chat.focused;
        let st = input_style(n);
        let max = n.num("maxStringLength").map(|m| m as usize);
        let field = self.field(tab, i);
        if let Some(m) = max {
            field.max_chars = m;
        }
        field.draw(ui, r, &st, focused, [st.color[0], st.color[1], st.color[2], 0.5], &[]);
    }

    fn draw_create(
        &mut self, ui: &mut Ui<'_>, t: &Tree, f: &LobbyFrame<'_>,
        mut zones: Option<([bool; 3], &mut bool)>,
    ) -> Option<LobbyEvent> {
        let mut out = None;
        let normal_at = t.get("DifficultyNormal").map(|n| n.at);
        let chosen_at = t.get(["DifficultyNormal", "DifficultyNightmare", "DifficultyHell"][self.difficulty.min(2) as usize]).map(|n| n.at);
        self.difficulty = self.difficulty.min(f.max_difficulty);
        let can_create = !f.busy && !self.game_name.is_empty();
        walk(ui, t, [0., 0.], HIDDEN_CREATE, |ui, _, n| match n.name.as_str() {
            "GameNameInput" | "PasswordInput" | "DescriptionInput" => {
                self.input(ui, n, TAB_CREATE, &CREATE_FIELDS, !f.busy);
                true
            }
            name @ ("DifficultyNormal" | "DifficultyNightmare" | "DifficultyHell") => {
                let d = ["DifficultyNormal", "DifficultyNightmare", "DifficultyHell"].iter().position(|x| *x == name).unwrap_or(0) as u8;
                if tree::button(ui, "frontend/create-game", n, [0., 0.], !f.busy && d <= f.max_difficulty) {
                    self.difficulty = d;
                    if super::character_select::realm_keynav_polish_on() {
                        self.focus = DIFFICULTY_FOCUS;
                        self.chat.focused = false;
                    }
                }
                // The keyboard focus mark on the Difficulty slot is unresolved: no retail layout node or sprite for it
                // has been found, so no invented frame is drawn (the selected radio state still shows the choice).
                true
            }
            "DifficultySelector" => {
                if let (Some(a), Some(b)) = (normal_at, chosen_at) {
                    tree::draw_static(ui, n, [b[0] - a[0], b[1] - a[1]]);
                }
                true
            }
            // the counter images are the number fields' backgrounds (drawn by them)
            "MaxPlayerCounter" | "MaxLevelCounter" => true,
            "MaxPlayersInput" => {
                let mut v = self.max_players;
                numeric(ui, "frontend/create-game/players", n, t.get("MaxPlayerCounter"), &mut v, !f.busy);
                self.max_players = v;
                true
            }
            "CharacterDifferenceToggle" => {
                if tree::toggle(ui, "frontend/create-game", n, [0., 0.], self.limit_level, !f.busy) {
                    self.limit_level = !self.limit_level;
                }
                true
            }
            "MaxLevelDifferenceInput" => {
                let mut v = self.level_difference;
                numeric(ui, "frontend/create-game/level", n, t.get("MaxLevelCounter"), &mut v, !f.busy && self.limit_level);
                self.level_difference = v;
                true
            }
            name if CREATE_OPTIONS.contains(&name) => {
                let k = CREATE_OPTIONS.iter().position(|x| *x == name).unwrap_or(0);
                let (value, allowed) = match zones.as_mut() {
                    Some((mask, preference)) if name == "DesecratedZonesCheckbox" => {
                        (&mut **preference, mask.get(usize::from(self.difficulty)) == Some(&true))
                    }
                    _ => (&mut self.create_options[k], true),
                };
                if tree::toggle(ui, "frontend/create-game", n, [0., 0.], allowed && *value, allowed && !f.busy) {
                    *value = !*value;
                }
                true
            }
            "CreateGameButton" => {
                if tree::button(ui, "frontend/create-game", n, [0., 0.], can_create) {
                    out = self.create_request().map(LobbyEvent::Create);
                }
                true
            }
            _ => false,
        });
        out
    }

    fn draw_join(&mut self, ui: &mut Ui<'_>, t: &Tree, f: &LobbyFrame<'_>) -> Option<LobbyEvent> {
        let mut out = None;
        let games = self.shown_games(f.games);
        let list_i = t.index("GamesList");
        let tpl = list_i.and_then(|li| t.index_in(li, "Template"));
        let row_h = tpl.map_or(54., |i| t.nodes[i].size[1]);
        let scroll = ui.st.scroll.get(&id(&[GAMES_SCROLL])).copied().unwrap_or(0.);
        let hidden: Vec<&str> = HIDDEN_JOIN.iter().copied().chain([if self.details_tab == 0 { "PlayerListContainer" } else { "GameDescriptionContainer" }]).collect();
        let details = f.details.filter(|d| Some(&d.name) == self.selected.as_ref());
        let can_join = !f.busy && !self.join_name.is_empty();
        let labels: Vec<String> = t
            .nodes
            .first()
            .and_then(|r| r.fields.get("difficultyLabels"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(|k| ui.assets.text(k)).collect())
            .unwrap_or_default();
        let mut difficulty = self.filter_difficulty.unwrap_or(f.max_difficulty as usize).min(labels.len().saturating_sub(1));
        walk(ui, t, [0., 0.], &hidden, |ui, i, n| match n.name.as_str() {
            "DifficultyDropdown" => {
                let field = super::ladder::with_art(n);
                if tree::dropdown(ui, "frontend/join", &field, [0., 0.], &mut difficulty, &labels, !f.busy) {
                    self.filter_difficulty = Some(difficulty);
                    out = Some(LobbyEvent::Filter { difficulty: difficulty as u8, search: self.search.text().into() });
                }
                true
            }
            "NameInput" | "PasswordInput" | "SearchInput" => {
                self.input(ui, n, TAB_JOIN, &JOIN_FIELDS, !f.busy);
                true
            }
            "GamesList" => {
                let view = tree::rect(ui, n, [0., 0.]);
                ui.push_clip(view);
                for (r, g) in games.iter().enumerate() {
                    let dy = row_h * r as f32 - scroll / ui.scale;
                    if (dy + row_h) * ui.scale < 0. || dy * ui.scale > view.h {
                        continue;
                    }
                    let row_rect = Rect::new(view.x, view.y + dy * ui.scale, view.w, ui.px(row_h));
                    if ui.interact(id(&["frontend/join/row", &g.name]), row_rect, !f.busy).clicked {
                        if super::character_create::realm_polish_on() {
                            self.chat.focused = false;
                        }
                        if self.selected.as_deref() == Some(g.name.as_str()) {
                            out = self.join_request();
                        } else {
                            self.selected = Some(g.name.clone());
                            self.join_name.set_text(&g.name);
                            if super::character_create::realm_polish_on() {
                                self.focus = 1; // Focus PasswordInput so typing password never leaks into chat
                            }
                            out = Some(LobbyEvent::Details(g.name.clone()));
                        }
                    }
                    game_row(ui, t, tpl, [0., dy], g);
                    if self.selected.as_deref() == Some(g.name.as_str()) {
                        if let Some(si) = t.index_in(i, "JoinGameSelector") {
                            border(ui, &t.nodes[si], [0., dy]);
                        }
                    }
                }
                ui.pop_clip();
                true
            }
            "GamesListScrollBar" => {
                if let Some(li) = list_i {
                    let view = tree::rect(ui, &t.nodes[li], [0., 0.]);
                    let content = ui.px(row_h) * games.len() as f32;
                    ui.scroll(GAMES_SCROLL, &scroll_parts(n), view, content, tree::rect(ui, n, [0., 0.]));
                }
                true
            }
            "DetailsTabs" => {
                if let Some(tab) = tree::tabs(ui, "frontend/join", n, [0., 0.], self.details_tab, &[true, true]) {
                    self.details_tab = tab;
                }
                true
            }
            "PlayersList" => {
                if let Some(d) = details {
                    players(ui, t, i, d);
                }
                true
            }
            "ElapsedTime" => {
                if let Some(d) = details {
                    tree::label(ui, n, [0., 0.], &hms(d.elapsed_s));
                }
                true
            }
            "LevelRange" => {
                if let Some(d) = details {
                    let text = match d.level_range {
                        Some((lo, hi)) => ui.assets.text("@LevelRestrictionRange").replacen("%d", &lo.to_string(), 1).replacen("%d", &hi.to_string(), 1),
                        None => ui.assets.text("@LevelRestrictionAny"),
                    };
                    tree::label(ui, n, [0., 0.], &text);
                }
                true
            }
            "ItemSpacing" => {
                if details.is_some() {
                    let text = ui.assets.text("@ItemDropSpacingLegacyHD");
                    tree::label(ui, n, [0., 0.], &text);
                }
                true
            }
            "Description" => {
                if let Some(d) = details {
                    let st = n.style("style");
                    ui.text(&d.description, &st, tree::rect(ui, n, [0., 0.]));
                }
                true
            }
            "JoinButton" => {
                if tree::button(ui, "frontend/join", n, [0., 0.], can_join) {
                    out = self.join_request();
                }
                true
            }
            "Refresh" => {
                if tree::button(ui, "frontend/join", n, [0., 0.], !f.busy) {
                    out = Some(LobbyEvent::Refresh);
                }
                true
            }
            _ => false,
        });
        out
    }
}

impl Lobby {
    fn chat_event(&mut self, a: ChatAction) -> Option<LobbyEvent> {
        match a {
            ChatAction::Send(text) => Some(match channel_command(&text) {
                Some(channel) => LobbyEvent::JoinChannel(channel.to_string()),
                None => LobbyEvent::Chat(text),
            }),
            ChatAction::JoinChannel(name) => Some(LobbyEvent::JoinChannel(name)),
            ChatAction::ToggleFriends => {
                self.friends.open = !self.friends.open;
                self.friends.menu = None;
                self.friends.adding = None;
                self.friends.open.then_some(LobbyEvent::Friends)
            }
        }
    }

    fn member_event(&mut self, a: MemberAction) -> Option<LobbyEvent> {
        match a {
            MemberAction::Whisper(account) => {
                self.chat.input.set_text(&format!("/w *{account} "));
                self.chat.focused = true;
                None
            }
            MemberAction::AddFriend(account) => Some(LobbyEvent::AddFriend(account)),
            MemberAction::Rank { member, by_class } => Some(LobbyEvent::Rank { member, by_class }),
            MemberAction::Block(user) => Some(LobbyEvent::Chat(format!("/ignore {user}"))),
            MemberAction::Unblock(user) => Some(LobbyEvent::Chat(format!("/unignore {user}"))),
        }
    }

    fn friends_event(&mut self, a: FriendsAction) -> Option<LobbyEvent> {
        match a {
            FriendsAction::Close => None,
            FriendsAction::Add(name) => Some(LobbyEvent::AddFriend(name)),
            FriendsAction::Remove(name) => Some(LobbyEvent::RemoveFriend(name)),
            FriendsAction::Whisper(account) => {
                self.chat.input.set_text(&format!("/w *{account} "));
                self.chat.focused = true;
                None
            }
            FriendsAction::Status(commands) => Some(LobbyEvent::Commands(commands)),
        }
    }
}

/// A NumericInputTextBoxWidget: the value in `fontStyle` (disabled: `disabledFontColor`) and the up / down buttons of
/// `scrollUpButton` / `scrollDownButton` placed by their `.../rect` overrides; `minValue` / `maxValue`; `background`:
/// the counter ImageWidget behind the field (`MaxPlayerCounter`, `MaxLevelCounter`), at its own layout place.
fn numeric(ui: &mut Ui<'_>, wid: &str, n: &Node, background: Option<&Node>, value: &mut i32, enabled: bool) {
    let button = |k: &str| -> (String, [f32; 2], f32) {
        let b = n.fields.get(k).cloned().unwrap_or(Value::Null);
        let file = b.get("filename").and_then(Value::as_str).unwrap_or("").to_string();
        let at = n.fields.get(&format!("{k}/rect")).or_else(|| b.get("rect")).map_or([0., 0.], |r| crate::jsonc::xy_of(Some(r)));
        (file, at, super::num_or(b.get("repeatDelayMS"), 100.) / 1000.)
    };
    let (up, up_off, repeat) = button("scrollUpButton");
    let (down, down_off, _) = button("scrollDownButton");
    let mut style = input_style(n);
    if !enabled {
        if let Some(c) = crate::jsonc::color_of(n.fields.get("disabledFontColor")) {
            style.color = c;
        }
    }
    let (bg, bg_off) = background.and_then(|b| Some((b.str("filename")?.to_string(), [b.at[0] - n.at[0], b.at[1] - n.at[1]]))).unwrap_or_default();
    let parts = NumberParts { background: bg, background_off: bg_off, up, up_off, down, down_off, repeat_s: repeat, style };
    let lo = n.num("minValue").unwrap_or(0.) as i32;
    let hi = n.num("maxValue").unwrap_or(99.) as i32;
    let r = tree::rect(ui, n, [0., 0.]);
    ui.number(wid, &parts, r, value, [lo, hi], enabled);
}

/// One games list row from the `Template` (slats image, GameName, PlayerCount; the indicators hidden).
fn game_row(ui: &mut Ui<'_>, t: &Tree, tpl: Option<usize>, off: [f32; 2], g: &GameRow) {
    let Some(tpl) = tpl else { return };
    for i in tpl + 1..t.nodes.len() {
        let n = &t.nodes[i];
        if n.depth <= t.nodes[tpl].depth {
            break;
        }
        match n.name.as_str() {
            "Image" => tree::draw_static(ui, n, off),
            "GameName" => {
                let st = fitting_style(ui, n, &g.name);
                ui.text(&g.name, &st, tree::rect(ui, n, off));
            }
            "PlayerCount" => {
                let st = n.style("style");
                ui.text(&g.players.to_string(), &st, tree::rect(ui, n, off));
            }
            _ => {}
        }
    }
}

/// A RectangleWidget's `borderColor` outline (HYPOTHESIS: 2 layout units).
fn border(ui: &mut Ui<'_>, n: &Node, off: [f32; 2]) {
    let Some(c) = crate::jsonc::color_of(n.fields.get("borderColor")) else { return };
    let r = tree::rect(ui, n, off);
    let w = ui.px(2.).max(1.);
    for e in [Rect::new(r.x, r.y, r.w, w), Rect::new(r.x, r.bottom() - w, r.w, w), Rect::new(r.x, r.y, w, r.h), Rect::new(r.right() - w, r.y, w, r.h)] {
        ui.fill(e, c);
    }
}

/// The Players tab: `PlayerEntry` rows (PlayerName, PlayerDescription "Level %d %s").
fn players(ui: &mut Ui<'_>, t: &Tree, list: usize, d: &GameDetailsRow) {
    let Some(tpl) = t.index_in(list, "PlayerEntry") else { return };
    let row_h = t.nodes[tpl].size[1];
    let view = tree::rect(ui, &t.nodes[list], [0., 0.]);
    let content = ui.px(row_h) * d.players.len() as f32;
    let max_scroll = (content - view.h).max(0.);
    let key = id(&[PLAYERS_SCROLL]);
    let mut scroll = ui.st.scroll.get(&key).copied().unwrap_or(0.).clamp(0., max_scroll);
    if super::character_create::realm_polish_on()
        && max_scroll > 0.
        && !ui.pointer_blocked()
        && view.contains(ui.input.cursor)
        && ui.input.wheel != 0
    {
        scroll = (scroll - ui.input.wheel as f32 * ui.px(row_h)).clamp(0., max_scroll);
    }
    ui.st.scroll.insert(key, scroll);
    ui.push_clip(view);
    for (r, (name, class, level)) in d.players.iter().enumerate() {
        let off = [0., row_h * r as f32 - scroll / ui.scale];
        if let Some(i) = t.index_in(tpl, "PlayerName") {
            tree::label(ui, &t.nodes[i], off, name);
        }
        if let Some(i) = t.index_in(tpl, "PlayerDescription") {
            let text = level_class(ui.assets, *level, *class);
            tree::label(ui, &t.nodes[i], off, &text);
        }
    }
    ui.pop_clip();
}

/// An AnimatedImageWidget: the sheet's frames at `fps` (frame from the UI clock), placed and scaled like an image.
fn animated(ui: &mut Ui<'_>, n: &Node) {
    animated_at(ui, n, [0., 0.]);
}

/// [`animated`] shifted by `off` layout units.
fn animated_at(ui: &mut Ui<'_>, n: &Node, off: [f32; 2]) {
    let Some(s) = n.str("filename").and_then(|f| ui.sheet(f)) else { return };
    let fps = n.num("fps").unwrap_or(20.).max(0.);
    let frame = if s.frames > 1 { ((ui.st.time * fps as f64) as u64 % s.frames as u64) as u32 } else { 0 };
    let scale = n.fields.get("rect").and_then(|r| crate::jsonc::num(r.get("scale"))).unwrap_or(1.);
    let p = tree::origin(ui, n, off);
    let r = Rect::new(p[0], p[1], ui.px(s.frame_w as f32) * scale, ui.px(s.h as f32) * scale);
    ui.image_in(&s, frame, r, [1.; 4]);
}

#[cfg(test)]
mod tests {
    use super::super::testing::{click, dump, frames, idle, installed};
    use super::*;
    use crate::ui::UiState;

    #[test]
    fn create_request_rules() {
        let mut l = Lobby::open(TAB_CREATE);
        assert_eq!(l.create_request(), None);
        l.game_name.set_text("cow run");
        l.max_players = 12;
        let r = l.create_request().unwrap();
        assert_eq!((r.max_players, r.level_difference), (8, 0xff));
        l.limit_level = true;
        l.level_difference = 10;
        assert_eq!(l.create_request().unwrap().level_difference, 10);
        l.search.set_text("RUN");
        let games = [GameRow { name: "cow run".into(), players: 2 }, GameRow { name: "baal".into(), players: 1 }];
        assert_eq!(l.shown_games(&games).len(), 1);
    }

    /// Installed files (skipped without them): the Join Game tab lists games, a click selects one and asks for its
    /// details, a second click joins; the Create Game tab takes a typed name, Nightmare and the Create button. Writes
    /// `lobby-join.png` and `lobby-create.png`.
    #[test]
    fn installed_lobby_draws_and_clicks() {
        let (assets, mut fonts) = installed();
        let l = Layouts::load(&assets).expect("installed realm layouts");
        let (w, h) = (1920, 1080);
        let scale = h as f32 / 2160.;
        let me = CharacterRow { name: "Vexamara".into(), class: 1, level: 24, expansion: true, ..Default::default() };
        let games = vec![GameRow { name: "cows-4".into(), players: 3 }, GameRow { name: "baal run 12".into(), players: 7 }, GameRow { name: "trade".into(), players: 1 }];
        let details = GameDetailsRow { name: "baal run 12".into(), elapsed_s: 754, level_range: Some((14, 34)), description: "fast runs".into(), players: vec![("Orvalin".into(), 3, 61), ("Mirelle".into(), 0, 40)] };
        let mut st = UiState::default();
        let mut lobby = Lobby::open(TAB_JOIN);
        let centre = |n: &tree::Node, dy: f32, size: [f32; 2]| [n.anchor[0] * w as f32 + (n.at[0] + size[0] * 0.5) * scale, n.anchor[1] * h as f32 + (n.at[1] + dy + size[1] * 0.5) * scale];
        let mut events = Vec::new();
        let mut run = |lobby: &mut Lobby, st: &mut UiState, inputs: &[crate::ui::Input], keys: &[TextKey], with_details: bool, fonts: &mut crate::text::Fonts| {
            let frame = LobbyFrame { character: &me, games: &games, details: with_details.then_some(&details), max_difficulty: 1, busy: false, chat: ChatView::default(), friends: FriendsView::default(), ladder: LadderView::default(), members: &[], right_click: None };
            frames(&assets, fonts, st, inputs, w, h, |ui, i| {
                if let Some(e) = lobby.draw(ui, &l, &frame, if i == 0 { keys } else { &[] }) {
                    events.push(e);
                }
            })
        };
        let list = l.join_game.get("GamesList").unwrap();
        let second = centre(list, 54., [597., 54.]);
        // clicking a game row while chat is focused must unfocus chat & focus PasswordInput so passwords never leak into chat.
        lobby.chat.focused = true;
        run(&mut lobby, &mut st, &click(second), &[], false, &mut fonts);
        assert_eq!(lobby.join_name.text(), "baal run 12");
        assert!(!lobby.chat.focused, "clicking a game row must unfocus chat");
        assert_eq!(lobby.focus, 1, "selecting a game row must focus PasswordInput");
        let shot = run(&mut lobby, &mut st, &[idle()], &[], true, &mut fonts);
        let join_png = dump("lobby-join.png", &shot, &fonts, w, h);
        run(&mut lobby, &mut st, &click(second), &[], true, &mut fonts);
        // the Create Game tab
        let tabs = l.lobby.get("LobbyTabs").unwrap();
        let tab_size = crate::jsonc::xy_of(tabs.fields.get("tabSize"));
        run(&mut lobby, &mut st, &click(centre(tabs, 0., tab_size)), &[], false, &mut fonts);
        assert_eq!(lobby.tab, TAB_CREATE);
        let keys: Vec<TextKey> = "cows-5".chars().map(TextKey::Char).chain([TextKey::Tab]).chain("pw".chars().map(TextKey::Char)).collect();
        run(&mut lobby, &mut st, &[idle()], &keys, false, &mut fonts);
        let nm = l.create_game.get("DifficultyNightmare").unwrap();
        let bsize = assets.sheet(nm.str("filename").unwrap()).unwrap().size();
        run(&mut lobby, &mut st, &click(centre(nm, 0., bsize)), &[], false, &mut fonts);
        let hell = l.create_game.get("DifficultyHell").unwrap();
        run(&mut lobby, &mut st, &click(centre(hell, 0., bsize)), &[], false, &mut fonts);
        assert_eq!(lobby.difficulty, 1, "Hell is above the character's limit");
        let shot = run(&mut lobby, &mut st, &[idle()], &[], false, &mut fonts);
        let create_png = dump("lobby-create.png", &shot, &fonts, w, h);
        let cb = l.create_game.get("CreateGameButton").unwrap();
        let csize = assets.sheet(cb.str("filename").unwrap()).unwrap().size();
        run(&mut lobby, &mut st, &click(centre(cb, 0., csize)), &[], false, &mut fonts);
        let want = vec![
            LobbyEvent::Details("baal run 12".into()),
            LobbyEvent::Join { name: "baal run 12".into(), password: String::new() },
            LobbyEvent::Create(NewGameRequest { name: "cows-5".into(), password: "pw".into(), description: String::new(), difficulty: 1, max_players: 8, level_difference: 0xff }),
        ];
        assert_eq!(events, want, "frames {} {}", join_png.display(), create_png.display());
        assert!(assets.missing.borrow().iter().all(|m| !m.contains("sprite")), "missing sprites: {:?}", assets.missing.borrow());
    }

    /// Installed files (lane lobby): the strip names a member with its title in the hardcore colour; a right click
    /// on its click area opens the member menu, its Show Global Rank row asks for the rank; the chat gem toggles with
    /// its layout sound and a Gem line; a Create tab option toggles. Writes `lobby-members.png`.
    #[test]
    fn installed_members_gem_and_options() {
        let (assets, mut fonts) = installed();
        let l = Layouts::load(&assets).expect("installed realm layouts");
        let (w, h) = (1920, 1080);
        let me = CharacterRow { name: "Vexamara".into(), class: 1, level: 24, expansion: true, ..Default::default() };
        let pal = LobbyMember { user: "Orvalin*acct".into(), character: "Orvalin".into(), account: "acct".into(), class: Some(3), level: 99, flags: 0x20 | 0x04 | (15 << 8), user_flags: 0, statstring: Vec::new() };
        let members = vec![pal.clone()];
        let mut st = UiState::default();
        let mut lobby = Lobby::open(TAB_JOIN);
        let mut events = Vec::new();
        let mut sounds = Vec::new();
        // pixel centres measured in a frame: the first slot's click area and the chat gem
        let (area, gem) = (std::cell::Cell::new([0f32; 2]), std::cell::Cell::new([0f32; 2]));
        let mut run = |lobby: &mut Lobby, st: &mut UiState, inputs: &[crate::ui::Input], right: Option<[f32; 2]>, fonts: &mut crate::text::Fonts| {
            let frame = LobbyFrame { character: &me, games: &[], details: None, max_difficulty: 1, busy: false, chat: ChatView::default(), friends: FriendsView::default(), ladder: LadderView::default(), members: &members, right_click: right };
            frames(&assets, fonts, st, inputs, w, h, |ui, i| {
                if let (Some(fig), Some(ca)) = (l.lobby.get("Figurine1"), l.lobby.get("ClickAreaTemplate")) {
                    let r = tree::rect(ui, ca, fig.at);
                    area.set([r.x + r.w * 0.5, r.y + r.h * 0.5]);
                }
                if let Some(n) = l.lobby.get("ChatGem") {
                    let r = tree::rect(ui, n, [0., 0.]);
                    gem.set([r.x + r.w * 0.5, r.y + r.h * 0.5]);
                }
                if let Some(e) = lobby.draw(ui, &l, &frame, &[]) {
                    events.push(e);
                }
                sounds.extend(ui.sounds.iter().cloned());
                let _ = i;
            })
        };
        let shot = run(&mut lobby, &mut st, &[idle()], None, &mut fonts);
        let title = shot.quads.len();
        assert!(title > 0);
        // the capture places: the main figure (780 x 880 units) and the member's slot 1
        let views: Vec<(usize, Option<&str>)> = lobby.members.figures.iter().map(|f| (f.view, f.user.as_deref())).collect();
        assert_eq!(views, [(0, None), (1, Some("Orvalin*acct"))]);
        let main = lobby.members.figures[0].rect;
        assert!((main.w - 390.).abs() < 1. && (main.h - 440.).abs() < 1., "MainFigurine at 1080p: {main:?}");
        let (a, g) = (area.get(), gem.get());
        run(&mut lobby, &mut st, &[idle()], Some(a), &mut fonts);
        let (_, at) = lobby.members.menu.clone().expect("a right click on the member opens its menu");
        let shot = run(&mut lobby, &mut st, &[idle()], None, &mut fonts);
        let png = dump("lobby-members.png", &shot, &fonts, w, h);
        // the menu: TitleImage, then one 54-unit template row per item; row 2 is Show Global Rank
        let menu = &l.context_menu;
        let (title_h, row_h) = (menu.get("TitleImage").map_or(54., |n| n.size[1]), menu.get("template").map_or(54., |n| n.size[1]));
        let scale = h as f32 / 2160.;
        let row2 = [(at[0] + 380.) * scale, (at[1] + title_h + row_h * 2.5) * scale];
        run(&mut lobby, &mut st, &click(row2), None, &mut fonts);
        assert!(lobby.members.menu.is_none(), "a chosen row closes the menu");
        run(&mut lobby, &mut st, &click(g), None, &mut fonts);
        assert!(lobby.gem);
        assert!(sounds.iter().any(|s| s == "cursor_lobby_gem_hd"), "the gem's layout sound: {sounds:?} ({})", png.display());
        assert_eq!(events, vec![LobbyEvent::Rank { member: pal.clone(), by_class: false }, LobbyEvent::Note(ChatLine::Gem(true))], "{}", png.display());
        // the Create tab's first option
        let mut lobby = Lobby::open(TAB_CREATE);
        let opt = l.create_game.get(CREATE_OPTIONS[0]).unwrap();
        let mut at = [0.; 2];
        let frame = LobbyFrame { character: &me, games: &[], details: None, max_difficulty: 1, busy: false, chat: ChatView::default(), friends: FriendsView::default(), ladder: LadderView::default(), members: &[], right_click: None };
        frames(&assets, &mut fonts, &mut st, &[idle()], w, h, |ui, _| {
            let r = tree::rect(ui, opt, [0., 0.]);
            at = [r.x + r.w * 0.5, r.y + r.h * 0.5];
            let _ = lobby.draw(ui, &l, &frame, &[]);
        });
        frames(&assets, &mut fonts, &mut st, &click(at), w, h, |ui, _| {
            let _ = lobby.draw(ui, &l, &frame, &[]);
        });
        assert_eq!(lobby.create_options, [false, true, true]);
    }

    #[test]
    fn lobby_tab_order_difficulty_and_notice_dismiss() {
        let (assets, mut fonts) = installed();
        let l = Layouts::load(&assets).expect("installed realm layouts");
        let me = CharacterRow { name: "Vexamara".into(), class: 1, level: 24, expansion: true, ..Default::default() };
        let mut st = UiState::default();
        let mut lobby = Lobby::open(TAB_CREATE);
        let mut step = |lobby: &mut Lobby, max_diff: u8, keys: &[TextKey]| {
            let frame = LobbyFrame {
                character: &me,
                games: &[],
                details: None,
                max_difficulty: max_diff,
                busy: false,
                chat: ChatView::default(),
                friends: FriendsView::default(),
                ladder: LadderView::default(),
                members: &[],
                right_click: None,
            };
            let mut got = None;
            frames(&assets, &mut fonts, &mut st, &[idle()], 1920, 1080, |ui, i| {
                if i == 0 {
                    got = lobby.draw(ui, &l, &frame, keys);
                }
            });
            got
        };
        // Create tab: Game Name (0) -> Tab -> Password (1) -> Tab -> Difficulty (2) -> Right -> Nightmare -> Enter!
        assert_eq!(lobby.focus, 0);
        assert_eq!(step(&mut lobby, 1, &[TextKey::Char('a'), TextKey::Tab]), None);
        assert_eq!(lobby.game_name.text(), "a");
        assert_eq!(lobby.focus, 1);
        assert_eq!(step(&mut lobby, 1, &[TextKey::Char('p'), TextKey::Tab]), None);
        assert_eq!(lobby.game_password.text(), "p");
        assert_eq!(lobby.focus, DIFFICULTY_FOCUS);
        // Right increments Normal -> Nightmare, clamped at max_difficulty=1.
        assert_eq!(step(&mut lobby, 1, &[TextKey::Right, TextKey::Right]), None);
        assert_eq!(lobby.difficulty, 1);
        // Tab moves to Description (3), BackTab returns cleanly to Difficulty (2).
        assert_eq!(step(&mut lobby, 1, &[TextKey::Tab]), None);
        assert_eq!(lobby.focus, 3);
        assert_eq!(step(&mut lobby, 1, &[TextKey::BackTab]), None);
        assert_eq!(lobby.focus, DIFFICULTY_FOCUS);
        // Notice modal dismisses cleanly on Esc and Enter without submitting or exiting.
        lobby.show_message("Failed to join game");
        assert_eq!(step(&mut lobby, 1, &[TextKey::Escape]), None);
        assert!(lobby.message.is_none());
        lobby.show_message("Game name already exists");
        assert_eq!(step(&mut lobby, 1, &[TextKey::Enter]), None);
        assert!(lobby.message.is_none());
        // Enter from Difficulty submits Create with selected difficulty.
        let ev = step(&mut lobby, 1, &[TextKey::Enter]);
        assert_eq!(
            ev,
            Some(LobbyEvent::Create(NewGameRequest {
                name: "a".into(),
                password: "p".into(),
                description: String::new(),
                difficulty: 1,
                max_players: 8,
                level_difference: 0xff,
            }))
        );
        // Join tab: Name (0) -> Tab -> Password (1) -> Tab -> Difficulty (2) -> Left filters difficulty!
        let mut join_lobby = Lobby::open(TAB_JOIN);
        assert_eq!(step(&mut join_lobby, 2, &[TextKey::Tab, TextKey::Tab]), None);
        assert_eq!(join_lobby.focus, DIFFICULTY_FOCUS);
        let filter_ev = step(&mut join_lobby, 2, &[TextKey::Left]);
        assert_eq!(filter_ev, Some(LobbyEvent::Filter { difficulty: 1, search: String::new() }));
    }
}
