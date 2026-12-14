//! lane lobby: the Battle.net sign-in screen of the realm window (`d2r-client realm`), a plain black screen.
//!
//! D2R installs no layout for it. The widgets come from installed layouts and sit in a viewer-authored layout
//! (`layouts/loginhd.json`, AUTHORED placement, the user's order of 2026-11-28):
//! - the account and password boxes are the Bestiary search box: `FrontEnd_CharNameEntry` art with the text in its
//!   `InputText` box ([`crate::bestiary::trial::name_text`]) at the Bestiary's text size
//!   ([`crate::bestiary::trial::SEARCH_TEXT_EM`]). The text is [`TextInput`]: the caret rule, Latin-1 and the
//!   `*` mask of the password box come from there;
//! - Log In and Create New Account are the confirmation modal's `ModalButton`;
//! - Save password is the create-game panel's `CreateGame_AdvancedCheckbox` with its label.
//!
//! Strings: `@strBattleNetLogin`, `@strEnterAccount`, `@strAccountName`, `@strPassword`, `@strCreateNewAccount`.
//! "Log In" and "Save password" have no installed key (English).
//!
//! Keys (the order): Enter logs in, Tab and Shift+Tab switch the boxes, Esc quits. A click on a box focuses it.
//!
//! The password stays in this widget until the host takes it with [`Login::take_password`]. It is never part of a
//! `Debug` print ([`Login`] prints the mask).
//!
//! UNRESOLVED: the account name's length limit is the installed `strnomorethantwenty` text ("can't be more than 15
//! characters"); the password box's limit (63) has no source.

use super::text_input::{TextEvent, TextInput, TextKey};
use super::tree::{self, Node, Tree};
use crate::assets::Assets;
use crate::bestiary::trial;
use crate::draw::Rect;
use crate::text::PX_PER_POINT;
use crate::ui::Ui;

pub const FILE: &str = "login_hd.json";
const TEXT: &str = include_str!("../../layouts/loginhd.json");

/// The viewer-authored layout (module note) with the installed profile's variables resolved.
pub fn layout(assets: &Assets) -> Result<Tree, String> {
    let v = crate::jsonc::parse(TEXT).map_err(|e| format!("{FILE}: {e}"))?;
    Ok(Tree::from_value(FILE, &v, &assets.profile))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Field {
    #[default]
    Account,
    Password,
}

/// What the screen asks the host to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginEvent {
    /// Log In (or Enter): sign in with the typed account and password
    LogIn,
    /// Create New Account: BNCS account creation with the typed account and password
    CreateAccount,
    /// Account Settings (`account`), the 1.14d login menu's button (Redivivus
    /// `MainMenus.cpp`, form 0x26 `gpCtlBNetPasswordChangeButton`)
    AccountSettings,
    /// Esc
    Quit,
}

/// The line under the buttons: a status, an error or a success reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Info(String),
    Error(String),
}

#[derive(Clone)]
pub struct Login {
    pub account: TextInput,
    password: TextInput,
    pub focus: Field,
    pub save_password: bool,
    /// a request is under way: the buttons and Enter wait
    pub busy: bool,
    pub message: Option<Message>,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("account", &self.account.text())
            .field("password", &self.password.shown())
            .field("focus", &self.focus)
            .field("save_password", &self.save_password)
            .field("busy", &self.busy)
            .field("message", &self.message)
            .finish()
    }
}

impl Default for Login {
    fn default() -> Self {
        Self { account: TextInput::new(15, false), password: TextInput::new(63, true), focus: Field::Account, save_password: false, busy: false, message: None }
    }
}

impl Login {
    /// A saved account (and password) fill the boxes; the focus goes to the first empty one.
    pub fn new(account: &str, password: Option<&str>) -> Self {
        let mut l = Self::default();
        l.account.set_text(account);
        if let Some(p) = password {
            l.password.set_text(p);
            l.save_password = true;
        }
        l.focus = if l.account.is_empty() { Field::Account } else { Field::Password };
        l
    }

    pub fn password_len(&self) -> usize {
        self.password.len()
    }

    /// What the password box shows (one `*` per character).
    pub fn password_shown(&self) -> String {
        self.password.shown()
    }

    /// Types into the password box (tests and the headless check type through the same keys).
    pub fn set_password(&mut self, password: &str) {
        self.password.set_text(password);
    }

    /// The typed password for the request; the box keeps it until [`Login::clear_password`].
    pub fn take_password(&self) -> String {
        self.password.text().to_string()
    }

    pub fn clear_password(&mut self) {
        self.password.clear();
    }

    /// Log In and Create New Account need an account name and a password.
    pub fn can_submit(&self) -> bool {
        !self.busy && !self.account.is_empty() && !self.password.is_empty()
    }

    fn field(&mut self, f: Field) -> &mut TextInput {
        match f {
            Field::Account => &mut self.account,
            Field::Password => &mut self.password,
        }
    }

    /// One key in the window's order (module note).
    pub fn key(&mut self, k: TextKey) -> Option<LoginEvent> {
        let focus = self.focus;
        match self.field(focus).apply(k, &[])? {
            TextEvent::Next | TextEvent::Previous => {
                self.focus = if focus == Field::Account { Field::Password } else { Field::Account };
                None
            }
            TextEvent::Submit if self.can_submit() => Some(LoginEvent::LogIn),
            // Enter in the account box with no password yet moves on (HYPOTHESIS, the classic sign-in's order)
            TextEvent::Submit if focus == Field::Account && !self.busy && !self.account.is_empty() => {
                self.focus = Field::Password;
                None
            }
            TextEvent::Submit => None,
            TextEvent::Escape => Some(LoginEvent::Quit),
        }
    }

    /// Draws the screen from [`layout`]; `keys` are this frame's text keys.
    pub fn draw(&mut self, ui: &mut Ui<'_>, t: &Tree, keys: &[TextKey]) -> Option<LoginEvent> {
        let mut out = None;
        for &k in keys {
            if let Some(e) = self.key(k) {
                out = out.or(Some(e));
            }
        }
        let press = ui.input.pressed.then_some(ui.input.cursor);
        for n in &t.nodes {
            match n.name.as_str() {
                "AccountInput" | "PasswordInput" => {
                    let f = if n.name == "AccountInput" { Field::Account } else { Field::Password };
                    let entry = tree::rect(ui, n, [0., 0.]);
                    if let Some(s) = n.str("filename").and_then(|f| ui.sheet(f)) {
                        ui.image_in(&s, 0, entry, [1.; 4]);
                    }
                    if press.is_some_and(|p| entry.contains(p)) {
                        self.focus = f;
                    }
                    let style = n.style("style").size(trial::SEARCH_TEXT_EM / PX_PER_POINT);
                    let hint = n.fields.get("hintColor").and_then(|c| crate::jsonc::color_of(Some(c))).unwrap_or([0.6, 0.6, 0.6, 1.]);
                    let focused = self.focus == f;
                    self.field(f).draw(ui, trial::name_text(entry), &style, focused, hint, &[]);
                }
                "SavePasswordCheckbox" => {
                    if tree::toggle(ui, "frontend/login", n, [0., 0.], self.save_password, !self.busy) {
                        self.save_password = !self.save_password;
                    }
                }
                "LogInButton" | "CreateAccountButton" => {
                    if tree::button(ui, "frontend/login", n, [0., 0.], self.can_submit()) {
                        out = Some(if n.name == "LogInButton" { LoginEvent::LogIn } else { LoginEvent::CreateAccount });
                    }
                }
                // Account Settings
                "AccountSettingsButton" => {
                    if tree::button(ui, "frontend/login", n, [0., 0.], !self.busy) {
                        out = Some(LoginEvent::AccountSettings);
                    }
                }
                "Message" => self.draw_message(ui, n),
                // `$StyleModalDialogDescription` asks for `options.lineWrap` (installed _profilehd.json): the line
                // wraps at the rect width
                "Instructions" => {
                    if let Some(t) = n.str("text") {
                        let text = ui.assets.text(t);
                        super::wrapped_label(ui, n, [0., 0.], &text);
                    }
                }
                _ => tree::draw_static(ui, n, [0., 0.]),
            }
        }
        out
    }

    fn draw_message(&self, ui: &mut Ui<'_>, n: &Node) {
        let Some(m) = &self.message else { return };
        let (text, error) = match m {
            Message::Info(s) => (s, false),
            Message::Error(s) => (s, true),
        };
        let text = ui.assets.text(text);
        let mut style = n.style("style");
        if error {
            if let Some(c) = n.fields.get("errorColor").and_then(|c| crate::jsonc::color_of(Some(c))) {
                style = style.color(c);
            }
        }
        let r: Rect = tree::rect(ui, n, [0., 0.]);
        // the same wrapping description style as the instructions
        super::wrapped_text(ui, &text, &style, r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user's order of 2026-11-29 ("the widest possible" account and password boxes): the boxes take the widest
    /// installed framed text-entry art. SOURCE (installed sprites, the layouts that use them): FrontEnd_CharNameEntry
    /// 882 x 143 (character create), CreateGame_TextBoxes 769 x 375 (create game), Modals InputSlot 742 x 113 (add
    /// friend), TCP_IP_TextEntry 612 x 131 (join by address).
    /// The instructions wrap inside their rect at 1920 x 1080 (installed text and fonts).
    #[test]
    fn the_instructions_wrap_inside_their_rect() {
        use crate::frontend::testing::{frames, idle, installed};
        let (assets, mut fonts) = installed();
        let t = layout(&assets).expect("layout");
        let n = t.get("Instructions").expect("Instructions");
        let mut st = crate::ui::UiState::default();
        let (mut r, mut one_line) = (Rect::new(0., 0., 0., 0.), 0.);
        let list = frames(&assets, &mut fonts, &mut st, &[idle()], 1920, 1080, |ui, _| {
            r = tree::rect(ui, n, [0., 0.]);
            let text = ui.assets.text(n.str("text").expect("text"));
            one_line = ui.text_width(&text, &n.style("style"));
            super::super::wrapped_label(ui, n, [0., 0.], &text);
        });
        assert!(one_line > r.w, "the installed text is wider than its rect on one line ({one_line} > {})", r.w);
        assert!(!list.quads.is_empty());
        let (x0, x1) = list.quads.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.dst[0]), b.max(q.dst[0] + q.dst[2])));
        assert!(x0 >= r.x - 2. && x1 <= r.x + r.w + 2., "ink {x0}..{x1} outside {r:?}");
    }

    #[test]
    fn the_boxes_take_the_widest_installed_entry_art() {
        let (assets, _) = crate::frontend::testing::installed();
        let art = ["FrontEnd/HD/Final/FrontEnd_CharNameEntry", "Lobby/CreateGame/CreateGame_TextBoxes", "PANEL/Modals/InputSlot", "PANEL/TCP_IP/TCP_IP_TextEntry"];
        let widths: Vec<f32> = art.iter().map(|n| assets.sheet(n).map_or(0., |s| s.size()[0])).collect();
        println!("TEXTENTRY {art:?}: {widths:?}");
        assert!(widths[1..].iter().all(|w| *w < widths[0]), "{widths:?}");
        let t = layout(&assets).expect("layout");
        for box_name in ["AccountInput", "PasswordInput"] {
            let n = t.get(box_name).expect(box_name);
            assert_eq!(n.str("filename"), Some(r"FrontEnd\HD\Final\FrontEnd_CharNameEntry"), "{box_name}");
        }
    }

    fn typed(l: &mut Login, s: &str) -> Option<LoginEvent> {
        s.chars().filter_map(|c| l.key(TextKey::Char(c))).last()
    }

    #[test]
    fn password_box_shows_stars_and_debug_hides_it() {
        let mut l = Login::default();
        typed(&mut l, "account");
        assert_eq!(l.key(TextKey::Tab), None);
        assert_eq!(l.focus, Field::Password);
        typed(&mut l, "s3cret!");
        assert_eq!(l.account.text(), "account");
        assert_eq!(l.password_shown(), "*******");
        assert_eq!(l.take_password(), "s3cret!");
        let dbg = format!("{l:?}");
        assert!(!dbg.contains("s3cret"), "{dbg}");
        assert!(dbg.contains("*******"), "{dbg}");
    }

    #[test]
    fn keys_switch_submit_and_quit() {
        let mut l = Login::default();
        // Enter with nothing typed does nothing; with an account it moves to the password box
        assert_eq!(l.key(TextKey::Enter), None);
        typed(&mut l, "acc");
        assert_eq!(l.key(TextKey::Enter), None);
        assert_eq!(l.focus, Field::Password);
        typed(&mut l, "pw");
        assert_eq!(l.key(TextKey::Enter), Some(LoginEvent::LogIn));
        assert_eq!(l.key(TextKey::BackTab), None);
        assert_eq!(l.focus, Field::Account);
        assert_eq!(l.key(TextKey::Tab), None);
        assert_eq!(l.focus, Field::Password);
        // a request under way: Enter waits
        l.busy = true;
        assert_eq!(l.key(TextKey::Enter), None);
        assert_eq!(l.key(TextKey::Escape), Some(LoginEvent::Quit));
        // the account box takes at most 15 characters (strnomorethantwenty)
        let mut l = Login::default();
        typed(&mut l, "abcdefghijklmnopqrst");
        assert_eq!(l.account.len(), 15);
    }

    /// The authored layout names installed sprites and keys; a click focuses a box and Log In fires once both are
    /// typed.
    #[test]
    fn installed_widgets_and_clicks() {
        use crate::frontend::testing;
        use crate::ui::UiState;
        let (assets, mut fonts) = testing::installed();
        let t = layout(&assets).expect("login layout");
        for n in &t.nodes {
            if let Some(f) = n.str("filename") {
                let s = assets.sheet(f).unwrap_or_else(|| panic!("{}: sprite {f} is not installed", n.name));
                eprintln!("PROBE {} {f}: frame {}x{} frames {}", n.name, s.frame_w, s.h, s.frames);
            }
            for key in ["text", "textString"] {
                if let Some(k) = n.str(key).and_then(|s| s.strip_prefix('@')) {
                    assert_ne!(assets.text(&format!("@{k}")), k, "{}: key {k} is not installed", n.name);
                }
            }
        }
        let (w, h) = (1920, 1080);
        let mut st = UiState::default();
        let mut l = Login::new("acc", None);
        let mut at = |name: &str| {
            let mut c = [0.; 2];
            testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], w, h, |ui, _| {
                let r = tree::rect(ui, t.get(name).expect(name), [0., 0.]);
                c = [r.x + r.w * 0.5, r.y + r.h * 0.5];
            });
            c
        };
        let (account, login) = (at("AccountInput"), at("LogInButton"));
        let mut events = Vec::new();
        testing::frames(&assets, &mut fonts, &mut st, &testing::click(account), w, h, |ui, _| events.extend(l.draw(ui, &t, &[])));
        assert_eq!(l.focus, Field::Account);
        // no password yet: Log In is disabled
        testing::frames(&assets, &mut fonts, &mut st, &testing::click(login), w, h, |ui, _| events.extend(l.draw(ui, &t, &[])));
        assert!(events.is_empty(), "{events:?}");
        l.set_password("pw");
        testing::frames(&assets, &mut fonts, &mut st, &testing::click(login), w, h, |ui, _| events.extend(l.draw(ui, &t, &[])));
        assert_eq!(events, [LoginEvent::LogIn]);
        l.message = Some(Message::Error("@strwrongpassword".into()));
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], w, h, |ui, _| {
            l.draw(ui, &t, &[]);
        });
        let _ = testing::dump("login.png", &list, &fonts, w, h);
    }

    #[test]
    fn saved_login_fills_the_boxes() {
        let l = Login::new("acc", Some("pw"));
        assert!(l.save_password && l.can_submit());
        assert_eq!(l.password_shown(), "**");
        let l = Login::new("acc", None);
        assert_eq!((l.focus, l.save_password), (Field::Password, false));
        let l = Login::new("", None);
        assert_eq!(l.focus, Field::Account);
    }
}
