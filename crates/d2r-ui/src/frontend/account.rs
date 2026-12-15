//! The account screens of the realm window, after the 1.14d D2Launch menus (Redivivus
//! `D2Launch/Src/MainMenus.cpp`, legacy code reconstruction). D2R installs no layout for them; the placement is
//! authored (`layouts/accounthd.json`) from the sign-in screen's widgets ([`super::login`]), and every text is an
//! installed key. The 1.14d menus fetch the same strings by index; the installed `ui.json` `id` of each key is that
//! index (for example 0x2b2b `strChangePassword2`, 0x2b5f `strAccountRecoverMessage`, 0x13ee `strOk`).
//!
//! - **Account Settings** (`strAccountSettings` with the three help texts): Change Password, Get New Password, Change
//!   Email, Cancel. The sign-in screen opens it; Cancel goes back there.
//! - **Change Password**: Account Name, Current Password, New Password, Verify New Password. Checked on OK as 1.14d
//!   does (`MAINMENU_HandlePasswordChange`), each failure a message box: the account name 2 to 15 characters
//!   (`stratleasttwochars`, `strnomorethantwenty`), new and verify equal ignoring case (`strpassnotmatch`), the new
//!   password 2 to 20 characters (`strpassmorethantwochars`, `strpassnomorethantwentychars`).
//! - **Get New Password** (`strAccountRecoverMessage`): Account Name and Email Address. OK shows while the account
//!   name is typed and the address is valid (`MAINMENU_ShowDisconnectMessage`).
//! - **Change Email** (`strRebindMessage`): Account Name, Old, New and Verify New Email Address. OK shows while the
//!   account name has more than two characters and all three addresses are valid (`MAINMENU_ShowDisconnectMessage2`);
//!   on OK the new ones must match (`strRebindEmailMismatch`) and differ from the old (`strRebindEmailNoChange`).
//! - **The e-mail address request** after a sign-in (`UIMENU_EnterEmailAddress`): Email Address and Verify Email
//!   Address. REGISTER shows while either box holds text (`MAINMENU_EnterEmailCleanup`); on REGISTER the two must be
//!   equal (`strAccountBindEmailMismatch`) and valid (`strAccountBindInvalidEmailMsg`). DON'T REGISTER asks
//!   `strAccountBindAreYouSureDontBind` with CONTINUE and CANCEL (`MAINMENU_OnPressConfirmSkipEmailPopup`).
//! - The address rule is the 1.14d `MAINMENU_IsValidEmailAddress` ([`valid_email`]).
//!
//! Message boxes are the confirmation modal ([`super::modal`]). HYPOTHESIS: the invalid-address box's title
//! (`strAccountBindInvalidEmailTitle`) is left out, as the modal has no title row.
//! HYPOTHESIS: Escape is Cancel (DON'T REGISTER on the address request); the 1.14d key handling of these menus was
//! not read. Cancel on Change Password goes back to Account Settings as the other two forms do (their 1.14d Cancel).
//! UNRESOLVED: the boxes take the sign-in screen's limits (account 15, passwords 63); the 1.14d boxes take 0x10 and
//! 0xd (`D2WINEDITBOX_SetMaxLength`), and the address boxes set none (255 here).
//!
//! Passwords stay in the boxes until the host takes the [`Request`]; neither the form's nor the request's `Debug`
//! prints them.

use super::login::Message;
use super::modal::{self, Modal};
use super::text_input::{TextEvent, TextInput, TextKey};
use super::tree::{self, Tree};
use crate::assets::Assets;
use crate::bestiary::trial;
use crate::text::PX_PER_POINT;
use crate::ui::Ui;

pub const FILE: &str = "account_hd.json";
const TEXT: &str = include_str!("../../layouts/accounthd.json");
const REQUIRED_EMAIL_DESCRIPTION: &str = "This realm requires registering an e-mail address with your account before you can sign in. Enter and verify your e-mail address below, or select Cancel to return to sign-in.";

/// The authored layout (module note) with the installed profile's variables resolved.
pub fn layout(assets: &Assets) -> Result<Tree, String> {
    let v = crate::jsonc::parse(TEXT).map_err(|e| format!("{FILE}: {e}"))?;
    Ok(Tree::from_value(FILE, &v, &assets.profile))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Menu,
    CreateAccount,
    ChangePassword,
    GetNewPassword,
    ChangeEmail,
    BindEmail,
}

impl Form {
    /// The layout group of the form.
    pub fn group(self) -> &'static str {
        match self {
            Form::Menu => "Menu",
            Form::CreateAccount => "CreateAccount",
            Form::ChangePassword => "ChangePassword",
            Form::GetNewPassword => "GetNewPassword",
            Form::ChangeEmail => "ChangeEmail",
            Form::BindEmail => "BindEmail",
        }
    }
}

/// What the host sends.
#[derive(Clone, PartialEq, Eq)]
pub enum Request {
    /// SID_CREATEACCOUNT2 (or NLS create) followed by logon and SID_SETEMAIL with the validated email
    CreateAccount { account: String, password: String, email: String },
    /// SID_CHANGEPASSWORD (or the NLS change) before a logon
    ChangePassword { account: String, old_password: String, new_password: String },
    /// SID_RESETPASSWORD
    GetNewPassword { account: String, email: String },
    /// SID_CHANGEEMAIL
    ChangeEmail { account: String, old_email: String, new_email: String },
    /// SID_SETEMAIL with the address
    Register(String),
    /// DON'T REGISTER, confirmed: SID_SETEMAIL with an empty address (Redivivus `MAINMENU_OnPressSkipEmailAddress`)
    Skip,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Request::CreateAccount { account, email, .. } => write!(f, "CreateAccount {{ account: {account:?}, password: masked, email: {email:?} }}"),
            Request::ChangePassword { account, .. } => write!(f, "ChangePassword {{ account: {account:?}, passwords: masked }}"),
            Request::GetNewPassword { account, email } => write!(f, "GetNewPassword {{ account: {account:?}, email: {email:?} }}"),
            Request::ChangeEmail { account, old_email, new_email } => write!(f, "ChangeEmail {{ account: {account:?}, old_email: {old_email:?}, new_email: {new_email:?} }}"),
            Request::Register(e) => write!(f, "Register({e:?})"),
            Request::Skip => write!(f, "Skip"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountEvent {
    Submit(Request),
    /// Cancel on Account Settings: back to the sign-in screen
    Close,
}

/// What a message box's buttons do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    /// OK: back to the form
    Dismiss,
    /// OK: the form closes (the host's answer after a request)
    Close,
    /// CONTINUE: the address request is skipped; CANCEL: back to it
    Skip,
}

/// Client-side e-mail address check: non-empty, no whitespace, exactly one `@` with a non-empty local part
/// and a dot-separated domain whose labels are all non-empty (stricter superset of the 1.14d rule).
pub fn valid_email(s: &str) -> bool {
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = s.split_once('@') else { return false };
    if local.is_empty() || domain.contains('@') || !domain.contains('.') {
        return false;
    }
    domain.split('.').all(|label| !label.is_empty())
}

pub struct Account {
    tree: Tree,
    confirm: Tree,
    pub form: Form,
    inputs: Vec<TextInput>,
    pub focus: usize,
    /// a request is under way: the buttons and Enter wait
    pub busy: bool,
    /// enforce e-mail registration on `Form::BindEmail` by omitting "DON'T REGISTER" and refusing skip
    pub require_email: bool,
    pub message: Option<Message>,
    popup: Option<(Modal, Then)>,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown: Vec<String> = self.inputs.iter().map(TextInput::shown).collect();
        f.debug_struct("Account")
            .field("form", &self.form)
            .field("inputs", &shown)
            .field("focus", &self.focus)
            .field("busy", &self.busy)
            .field("require_email", &self.require_email)
            .field("message", &self.message)
            .field("popup", &self.popup.as_ref().map(|(m, _)| m.prompt.clone()))
            .finish()
    }
}

impl Account {
    /// No layout (hosts' tests without the game archives): the forms have no boxes and draw nothing.
    pub fn empty() -> Self {
        let none = || Tree { file: String::new(), nodes: Vec::new() };
        Self { tree: none(), confirm: none(), form: Form::Menu, inputs: Vec::new(), focus: 0, busy: false, require_email: false, message: None, popup: None }
    }

    pub fn new(assets: &Assets, form: Form, account: &str) -> Result<Self, String> {
        let mut a = Self { tree: layout(assets)?, confirm: Tree::load(assets, modal::CONFIRM_FILE)?, form, inputs: Vec::new(), focus: 0, busy: false, require_email: false, message: None, popup: None };
        a.open(form, account);
        Ok(a)
    }

    /// Enforce or allow skipping e-mail registration on `Form::BindEmail`.
    pub fn with_require_email(mut self, required: bool) -> Self {
        self.require_email = required;
        self
    }

    /// Switches to `form` with fresh boxes; the account name goes into the first box of the forms that ask for it,
    /// and the focus to the first empty box (1.14d: the password box when the account is known).
    pub fn open(&mut self, form: Form, account: &str) {
        self.form = form;
        self.message = None;
        self.popup = None;
        self.inputs.clear();
        if let Some(g) = self.tree.index(form.group()) {
            for i in 0..4 {
                let Some(n) = self.tree.index_in(g, &format!("Input{i}")).map(|x| &self.tree.nodes[x]) else { break };
                let max = n.num("maxStringLength").unwrap_or(15.) as usize;
                self.inputs.push(TextInput::new(max, n.kind == "MaskedInputTextBoxWidget"));
            }
        } else {
            // Fallback input definitions when constructed with `Account::empty()` in asset-free unit tests.
            match form {
                Form::CreateAccount => {
                    self.inputs.push(TextInput::new(15, false));
                    self.inputs.push(TextInput::new(63, true));
                    self.inputs.push(TextInput::new(255, false));
                }
                Form::BindEmail => {
                    self.inputs.push(TextInput::new(255, false));
                    self.inputs.push(TextInput::new(255, false));
                }
                _ => {}
            }
        }
        if form != Form::BindEmail {
            if let Some(b) = self.inputs.first_mut() {
                b.set_text(account);
            }
        }
        self.focus = self.inputs.iter().position(TextInput::is_empty).unwrap_or(0);
    }

    /// Opens `Form::CreateAccount`, optionally carrying over any account name and password already typed on sign-in.
    pub fn open_create_account(&mut self, account: &str, password: &str) {
        self.open(Form::CreateAccount, account);
        if !password.is_empty() {
            self.set_text(1, password);
        }
        self.focus = self.inputs.iter().position(TextInput::is_empty).unwrap_or(0);
    }

    pub fn text(&self, i: usize) -> &str {
        self.inputs.get(i).map_or("", TextInput::text)
    }

    /// Types into box `i` (tests and the headless check type through the same boxes).
    pub fn set_text(&mut self, i: usize, s: &str) {
        if let Some(b) = self.inputs.get_mut(i) {
            b.set_text(s);
        }
    }

    pub fn popup_prompt(&self) -> Option<&str> {
        self.popup.as_ref().map(|(m, _)| m.prompt.as_str())
    }

    /// The form's OK (REGISTER) shows (module note).
    pub fn can_submit(&self) -> bool {
        if self.busy {
            return false;
        }
        let t = |i| self.text(i);
        match self.form {
            Form::Menu => false,
            Form::CreateAccount => true,
            Form::ChangePassword => true,
            Form::GetNewPassword => !t(0).is_empty() && valid_email(t(1)),
            Form::ChangeEmail => t(0).chars().count() > 2 && valid_email(t(1)) && valid_email(t(2)) && valid_email(t(3)),
            Form::BindEmail => !t(0).is_empty() || !t(1).is_empty(),
        }
    }

    /// OK (REGISTER): the request, or the message box of the first failed check (module note).
    pub fn submit(&mut self) -> Option<AccountEvent> {
        if !self.can_submit() {
            return None;
        }
        let t = |i: usize| self.text(i).to_string();
        let checked: Result<Request, &str> = match self.form {
            Form::Menu => return None,
            Form::CreateAccount => {
                let (account, password, email) = (t(0), t(1), t(2));
                let n = account.chars().count();
                if n < 2 {
                    self.message = Some(Message::Error("@stratleasttwochars".into()));
                    return None;
                }
                if n > 15 {
                    self.message = Some(Message::Error("@strnomorethantwenty".into()));
                    return None;
                }
                if password.is_empty() {
                    self.message = Some(Message::Error("Please enter a password.".into()));
                    return None;
                }
                if email.is_empty() {
                    self.message = Some(Message::Error("An e-mail address is required to create an account.".into()));
                    return None;
                }
                if !valid_email(&email) {
                    self.message = Some(Message::Error("Please enter a valid e-mail address (for example, name@example.com).".into()));
                    return None;
                }
                self.message = None;
                Ok(Request::CreateAccount { account, password, email })
            }
            Form::ChangePassword => {
                let (account, new, verify) = (t(0), t(2), t(3));
                let (n, p) = (account.chars().count(), new.chars().count());
                if n < 2 {
                    Err("@stratleasttwochars")
                } else if n > 15 {
                    Err("@strnomorethantwenty")
                } else if new.to_lowercase() != verify.to_lowercase() {
                    Err("@strpassnotmatch")
                } else if p < 2 {
                    Err("@strpassmorethantwochars")
                } else if p > 20 {
                    Err("@strpassnomorethantwentychars")
                } else {
                    Ok(Request::ChangePassword { account, old_password: t(1), new_password: new })
                }
            }
            Form::GetNewPassword => Ok(Request::GetNewPassword { account: t(0), email: t(1) }),
            Form::ChangeEmail => {
                if t(2) != t(3) {
                    Err("@strRebindEmailMismatch")
                } else if t(1) == t(2) {
                    Err("@strRebindEmailNoChange")
                } else {
                    Ok(Request::ChangeEmail { account: t(0), old_email: t(1), new_email: t(2) })
                }
            }
            Form::BindEmail => {
                if t(0) != t(1) {
                    Err("@strAccountBindEmailMismatch")
                } else if !valid_email(&t(0)) {
                    Err("@strAccountBindInvalidEmailMsg")
                } else {
                    Ok(Request::Register(t(0)))
                }
            }
        };
        match checked {
            Ok(r) => Some(AccountEvent::Submit(r)),
            Err(key) => {
                self.popup = Some((Modal::message(key), Then::Dismiss));
                None
            }
        }
    }

    /// Cancel (DON'T REGISTER on the address request, or abort sign-in when `require_email` is set).
    pub fn cancel(&mut self) -> Option<AccountEvent> {
        if self.busy {
            return None;
        }
        match self.form {
            Form::Menu | Form::CreateAccount => Some(AccountEvent::Close),
            Form::BindEmail if self.require_email => Some(AccountEvent::Close),
            Form::BindEmail => {
                self.popup = Some((Modal::new("@strAccountBindAreYouSureDontBind", "@strContinue", Some("@strCancel")), Then::Skip));
                None
            }
            _ => {
                let account = self.text(0).to_string();
                self.open(Form::Menu, &account);
                None
            }
        }
    }

    /// The host's answer to a request: a message box whose OK closes the form, or with None the form closes now.
    pub fn answer(&mut self, text: Option<&str>) -> Option<AccountEvent> {
        self.busy = false;
        match text {
            Some(t) => {
                self.popup = Some((Modal::message(t), Then::Close));
                None
            }
            None => Some(AccountEvent::Close),
        }
    }

    /// A message box's button: the headless check presses them through this.
    pub fn press_popup(&mut self, confirm: bool) -> Option<AccountEvent> {
        let (_, then) = self.popup.take()?;
        match (then, confirm) {
            (Then::Close, _) => Some(AccountEvent::Close),
            (Then::Skip, true) if !self.require_email => Some(AccountEvent::Submit(Request::Skip)),
            _ => None,
        }
    }

    /// One key in the window's order: Tab and Shift+Tab move between the boxes, Enter is OK, Escape is Cancel.
    pub fn key(&mut self, k: TextKey) -> Option<AccountEvent> {
        if self.popup.is_some() {
            return match k {
                TextKey::Enter => self.press_popup(true),
                TextKey::Escape => self.press_popup(false),
                _ => None,
            };
        }
        if self.busy {
            return None;
        }
        if self.inputs.is_empty() {
            return if k == TextKey::Escape { self.cancel() } else { None };
        }
        let n = self.inputs.len();
        let focus = self.focus.min(n - 1);
        match self.inputs[focus].apply(k, &[])? {
            TextEvent::Next => {
                self.focus = (focus + 1) % n;
                None
            }
            TextEvent::Previous => {
                self.focus = (focus + n - 1) % n;
                None
            }
            TextEvent::Submit => self.submit(),
            TextEvent::Escape => self.cancel(),
        }
    }

    /// Draws the current form from [`layout`]; `keys` are this frame's text keys.
    pub fn draw(&mut self, ui: &mut Ui<'_>, keys: &[TextKey]) -> Option<AccountEvent> {
        let mut out = None;
        for &k in keys {
            if let Some(e) = self.key(k) {
                out = out.or(Some(e));
            }
        }
        let tree = std::mem::replace(&mut self.tree, Tree { file: String::new(), nodes: Vec::new() });
        let group = tree.index(self.form.group());
        let open = self.popup.is_none();
        let press = (open && ui.input.pressed).then_some(ui.input.cursor);
        for (i, n) in tree.nodes.iter().enumerate() {
            let in_form = group.is_some_and(|g| i != g && tree.is_within(i, g));
            if !in_form && n.name != "Message" {
                continue;
            }
            match n.name.as_str() {
                name if name.starts_with("Input") => {
                    let Some(b) = name[5..].parse::<usize>().ok().filter(|&b| b < self.inputs.len()) else { continue };
                    let entry = tree::rect(ui, n, [0., 0.]);
                    if let Some(s) = n.str("filename").and_then(|f| ui.sheet(f)) {
                        ui.image_in(&s, 0, entry, [1.; 4]);
                    }
                    if !self.busy && press.is_some_and(|p| entry.contains(p)) {
                        self.focus = b;
                    }
                    let style = n.style("style").size(trial::SEARCH_TEXT_EM / PX_PER_POINT);
                    let hint = n.fields.get("hintColor").and_then(|c| crate::jsonc::color_of(Some(c))).unwrap_or([0.6, 0.6, 0.6, 1.]);
                    let focused = open && !self.busy && self.focus == b;
                    self.inputs[b].draw(ui, trial::name_text(entry), &style, focused, hint, &[]);
                }
                "Ok" | "Register" => {
                    // 1.14d hides OK until the form may be sent (module note); Create Account keeps its button visible
                    // (disabled while busy) so missing or invalid inputs show an inline error on click.
                    if self.form == Form::CreateAccount {
                        if tree::button(ui, "frontend/account", n, [0., 0.], open && !self.busy) {
                            out = self.submit().or(out);
                        }
                    } else if self.can_submit() && tree::button(ui, "frontend/account", n, [0., 0.], open) {
                        out = self.submit().or(out);
                    }
                }
                "Cancel" => {
                    if (self.form != Form::BindEmail || self.require_email)
                        && tree::button(ui, "frontend/account", n, [0., 0.], open && !self.busy)
                    {
                        out = self.cancel().or(out);
                    }
                }
                "DontRegister" => {
                    if !(self.form == Form::BindEmail && self.require_email)
                        && tree::button(ui, "frontend/account", n, [0., 0.], open && !self.busy)
                    {
                        out = self.cancel().or(out);
                    }
                }
                "ChangePasswordButton" | "GetNewPasswordButton" | "ChangeEmailButton" => {
                    if tree::button(ui, "frontend/account", n, [0., 0.], open && !self.busy) {
                        let form = match n.name.as_str() {
                            "ChangePasswordButton" => Form::ChangePassword,
                            "GetNewPasswordButton" => Form::GetNewPassword,
                            _ => Form::ChangeEmail,
                        };
                        let account = self.text(0).to_string();
                        self.open(form, &account);
                    }
                }
                "Message" => {
                    let Some(m) = &self.message else { continue };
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
                    let r = tree::rect(ui, n, [0., 0.]);
                    super::wrapped_text(ui, &text, &style, r);
                }
                // long texts wrap in their boxes; the menu's help texts start right of their buttons
                name if name == "Description" || name.starts_with("Help") => {
                    let text = if name == "Description" && self.form == Form::BindEmail && self.require_email {
                        REQUIRED_EMAIL_DESCRIPTION.to_string()
                    } else {
                        n.str("text").map(|t| ui.assets.text(t)).unwrap_or_default()
                    };
                    let mut style = n.style("style");
                    if name.starts_with("Help") {
                        style = style.align(crate::text::HAlign::Left, crate::text::VAlign::Center);
                    }
                    let r = tree::rect(ui, n, [0., 0.]);
                    super::wrapped_text(ui, &text, &style, r);
                }
                _ => tree::draw_static(ui, n, [0., 0.]),
            }
        }
        self.tree = tree;
        let pressed = match self.popup.as_mut() {
            Some((m, _)) => m.draw(ui, &self.confirm, false, false),
            None => None,
        };
        if let Some(confirm) = pressed {
            out = self.press_popup(confirm).or(out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(f: Form) -> Account {
        let (assets, _) = crate::frontend::testing::installed();
        Account::new(&assets, f, "acc").expect("account layout")
    }

    #[test]
    fn the_1_14d_email_rule() {
        for ok in ["a@b.c", "me@mail.example.org", "x.y@d.co"] {
            assert!(valid_email(ok), "{ok}");
        }
        for bad in [
            "",
            "abc",
            "@b.c",
            "a@.c",
            "a@b.",
            "a@bc",
            "a.b@c",
            "a b@c.d",
            " a@b.c",
            "a@b.c ",
            "a@b .c",
            "a@b@c.d",
            "a@b..c",
            "a@b.c.",
        ] {
            assert!(!valid_email(bad), "{bad}");
        }
    }

    #[test]
    fn change_password_checks_in_the_1_14d_order() {
        let mut a = form(Form::ChangePassword);
        assert_eq!((a.text(0), a.focus), ("acc", 1));
        let popup = |a: &mut Account, vals: [&str; 4]| {
            for (i, v) in vals.iter().enumerate() {
                a.set_text(i, v);
            }
            let e = a.submit();
            let p = a.popup_prompt().map(str::to_string);
            a.press_popup(true);
            (e, p)
        };
        assert_eq!(popup(&mut a, ["a", "old", "new1", "new1"]).1.as_deref(), Some("@stratleasttwochars"));
        assert_eq!(popup(&mut a, ["acc", "old", "new1", "NEW2"]).1.as_deref(), Some("@strpassnotmatch"));
        assert_eq!(popup(&mut a, ["acc", "old", "n", "n"]).1.as_deref(), Some("@strpassmorethantwochars"));
        let (e, p) = popup(&mut a, ["acc", "old", "New1", "new1"]);
        assert_eq!(p, None);
        let Some(AccountEvent::Submit(r)) = e else { panic!("{e:?}") };
        assert_eq!(r, Request::ChangePassword { account: "acc".into(), old_password: "old".into(), new_password: "New1".into() });
        let dbg = format!("{r:?} {a:?}");
        assert!(!dbg.contains("old\"") && !dbg.contains("New1"), "{dbg}");
        // Cancel: back to Account Settings, whose Cancel closes
        assert_eq!(a.cancel(), None);
        assert_eq!(a.form, Form::Menu);
        assert_eq!(a.cancel(), Some(AccountEvent::Close));
    }

    #[test]
    fn email_forms_show_ok_only_when_valid_and_skip_asks_first() {
        let mut a = form(Form::ChangeEmail);
        a.set_text(1, "old@mail.com");
        a.set_text(2, "new@mail.com");
        assert!(!a.can_submit());
        a.set_text(3, "nex@mail.com");
        assert!(a.can_submit());
        assert_eq!(a.submit(), None);
        assert_eq!(a.popup_prompt(), Some("@strRebindEmailMismatch"));
        a.press_popup(true);
        a.set_text(2, "old@mail.com");
        a.set_text(3, "old@mail.com");
        assert_eq!(a.submit(), None);
        assert_eq!(a.popup_prompt(), Some("@strRebindEmailNoChange"));
        a.press_popup(true);
        a.set_text(0, "ac");
        assert!(!a.can_submit(), "the account name needs more than two characters");
        let mut b = form(Form::BindEmail);
        assert_eq!((b.inputs.len(), b.text(0)), (2, ""));
        assert!(!b.can_submit());
        b.set_text(0, "me@mail.com");
        assert_eq!(b.submit(), None);
        assert_eq!(b.popup_prompt(), Some("@strAccountBindEmailMismatch"));
        b.press_popup(true);
        b.set_text(1, "me@mail.com");
        assert_eq!(b.submit(), Some(AccountEvent::Submit(Request::Register("me@mail.com".into()))));
        // DON'T REGISTER: CANCEL goes back, CONTINUE skips
        assert_eq!(b.cancel(), None);
        assert_eq!(b.popup_prompt(), Some("@strAccountBindAreYouSureDontBind"));
        assert_eq!(b.key(TextKey::Escape), None);
        assert_eq!((b.popup_prompt(), b.form), (None, Form::BindEmail));
        b.cancel();
        assert_eq!(b.press_popup(true), Some(AccountEvent::Submit(Request::Skip)));
        // an answer box closes the form on OK
        let mut g = form(Form::GetNewPassword);
        g.set_text(1, "me@mail.com");
        assert!(matches!(g.submit(), Some(AccountEvent::Submit(Request::GetNewPassword { .. }))));
        g.busy = true;
        assert_eq!(g.key(TextKey::Char('x')), None);
        assert_eq!(g.text(1), "me@mail.com", "busy account form ignores text mutations");
        assert_eq!(g.answer(Some("@strAccountRecoverDone")), None);
        assert_eq!(g.key(TextKey::Enter), Some(AccountEvent::Close));
    }

    /// The authored layout names installed sprites and keys; a frame of each form is dumped.
    #[test]
    fn installed_widgets_and_frames() {
        use crate::frontend::testing;
        use crate::ui::UiState;
        let (assets, mut fonts) = testing::installed();
        let t = layout(&assets).expect("account layout");
        for n in &t.nodes {
            if let Some(f) = n.str("filename") {
                assert!(assets.sheet(f).is_some(), "{}: sprite {f} is not installed", n.name);
            }
            for key in ["text", "textString"] {
                if let Some(k) = n.str(key).and_then(|s| s.strip_prefix('@')) {
                    assert_ne!(assets.text(&format!("@{k}")), k, "{}: key {k} is not installed", n.name);
                }
            }
        }
        let (w, h) = (1920, 1080);
        let mut st = UiState::default();
        for f in [Form::Menu, Form::CreateAccount, Form::ChangePassword, Form::GetNewPassword, Form::ChangeEmail, Form::BindEmail] {
            let mut a = Account::new(&assets, f, "acc").expect("account layout");
            if f == Form::BindEmail {
                a.set_text(0, "me@mail.com");
                a.cancel();
            }
            let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], w, h, |ui, _| {
                a.draw(ui, &[]);
            });
            let _ = testing::dump(&format!("account-{}.png", f.group()), &list, &fonts, w, h);
        }
    }

    #[test]
    fn bind_email_require_email_omits_dont_register_and_refuses_skip() {
        use crate::draw::Rect;
        use crate::frontend::testing;
        use crate::ui::UiState;

        fn overlaps(a: Rect, b: Rect) -> bool {
            a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
        }

        let (assets, mut fonts) = testing::installed();
        let t = layout(&assets).expect("account layout");
        let bind_group = t.index("BindEmail").expect("BindEmail");
        let reg_node = &t.nodes[t.index_in(bind_group, "Register").expect("Register")];
        let cancel_node = &t.nodes[t.index_in(bind_group, "Cancel").expect("Cancel")];
        let msg_node = t.get("Message").expect("Message");

        // Default (require_email = false) keeps DON'T REGISTER and confirmation modal.
        let mut optional = Account::new(&assets, Form::BindEmail, "").expect("bind email");
        assert!(!optional.require_email);
        assert_eq!(optional.cancel(), None);
        assert_eq!(optional.popup_prompt(), Some("@strAccountBindAreYouSureDontBind"));
        assert_eq!(optional.press_popup(true), Some(AccountEvent::Submit(Request::Skip)));

        // Enforced (require_email = true) omits DON'T REGISTER, refuses skip, and lets Cancel/Escape close cleanly.
        let mut required = Account::new(&assets, Form::BindEmail, "")
            .expect("bind email")
            .with_require_email(true);
        assert!(required.require_email);
        assert_eq!(required.cancel(), Some(AccountEvent::Close));
        assert_eq!(required.popup_prompt(), None);
        assert_eq!(required.key(TextKey::Escape), Some(AccountEvent::Close));
        assert_eq!(required.popup_prompt(), None);

        // Even if a skip popup were ever constructed, press_popup refuses Request::Skip.
        required.popup = Some((Modal::new("@strAccountBindAreYouSureDontBind", "@strContinue", Some("@strCancel")), Then::Skip));
        assert_eq!(required.press_popup(true), None);

        // Valid email registration still submits Request::Register.
        required.set_text(0, "player@example.invalid");
        required.set_text(1, "player@example.invalid");
        assert_eq!(
            required.submit(),
            Some(AccountEvent::Submit(Request::Register("player@example.invalid".into()))),
        );

        let (w, h) = (1920, 1080);
        let mut st = UiState::default();
        let (mut reg_r, mut cancel_r, mut msg_r) = (
            Rect::new(0., 0., 0., 0.),
            Rect::new(0., 0., 0., 0.),
            Rect::new(0., 0., 0., 0.),
        );
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], w, h, |ui, _| {
            reg_r = tree::rect(ui, reg_node, [0., 0.]);
            cancel_r = tree::rect(ui, cancel_node, [0., 0.]);
            msg_r = tree::rect(ui, msg_node, [0., 0.]);
            required.draw(ui, &[]);
        });
        assert!(!overlaps(reg_r, cancel_r));
        assert!(!overlaps(reg_r, msg_r));
        assert!(!overlaps(cancel_r, msg_r));

        // Clicking Cancel on the rendered BindEmail form closes cleanly without opening a skip modal.
        let cancel_center = [cancel_r.x + cancel_r.w * 0.5, cancel_r.y + cancel_r.h * 0.5];
        let mut events = Vec::new();
        testing::frames(&assets, &mut fonts, &mut st, &testing::click(cancel_center), w, h, |ui, _| {
            events.extend(required.draw(ui, &[]));
        });
        assert_eq!(events, [AccountEvent::Close]);
        assert_eq!(required.popup_prompt(), None);

        let _ = testing::dump("account-bind-email-required.png", &list, &fonts, w, h);
    }

    #[test]
    fn create_account_requires_valid_email_before_submitting() {
        use crate::draw::{Rect, Tex};
        use crate::frontend::testing;
        use crate::ui::UiState;

        fn overlaps(a: Rect, b: Rect) -> bool {
            a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
        }

        let (assets, mut fonts) = testing::installed();
        let mut a = Account::new(&assets, Form::Menu, "").expect("account layout");
        a.open_create_account("newplayer", "s3cretPW");
        assert_eq!(a.form, Form::CreateAccount);
        assert_eq!(a.text(0), "newplayer");
        assert_eq!(a.text(1), "s3cretPW");
        assert_eq!(a.text(2), "");
        assert_eq!(a.focus, 2, "focus lands on mandatory Email box when account and password are prefilled");

        // Missing email is rejected locally with an inline error and emits zero submit events.
        assert_eq!(a.submit(), None);
        assert_eq!(a.popup_prompt(), None, "create-account validation uses inline errors, not a blocking modal");
        assert_eq!(
            a.message,
            Some(Message::Error("An e-mail address is required to create an account.".into())),
        );

        // Invalid email formats (no @, no domain dot, whitespace, multiple @) are all rejected locally.
        for bad_email in ["notanemail", "@example.com", "user@domain", "user @example.com", "user@example .com", "a@b@c.com", "user@example."] {
            a.set_text(2, bad_email);
            assert_eq!(a.submit(), None, "must reject invalid email {bad_email:?}");
            assert!(
                matches!(a.message, Some(Message::Error(_))),
                "expected inline error for invalid email {bad_email:?}, got {:?}",
                a.message,
            );
        }

        // Short account name and empty password are also rejected locally.
        a.set_text(2, "player@example.com");
        a.set_text(0, "a");
        assert_eq!(a.submit(), None);
        assert_eq!(a.message, Some(Message::Error("@stratleasttwochars".into())));

        a.set_text(0, "newplayer");
        a.set_text(1, "");
        assert_eq!(a.submit(), None);
        assert_eq!(a.message, Some(Message::Error("Please enter a password.".into())));

        // Valid account + password + email clears inline error and emits Request::CreateAccount.
        a.set_text(1, "s3cretPW");
        let ev = a.submit();
        assert_eq!(a.message, None);
        assert_eq!(
            ev,
            Some(AccountEvent::Submit(Request::CreateAccount {
                account: "newplayer".into(),
                password: "s3cretPW".into(),
                email: "player@example.com".into(),
            })),
        );
        let dbg = format!("{ev:?} {a:?}");
        assert!(!dbg.contains("s3cretPW"), "password must stay masked in Debug: {dbg}");

        // Cancel and Escape return directly to Sign-In (AccountEvent::Close).
        assert_eq!(a.cancel(), Some(AccountEvent::Close));
        assert_eq!(a.key(TextKey::Escape), Some(AccountEvent::Close));

        // Verify CreateAccount layout widgets have no overlap and button labels stay inside rivets.
        let t = layout(&assets).expect("account layout");
        let g = t.index("CreateAccount").expect("CreateAccount");
        let ok_node = &t.nodes[t.index_in(g, "Ok").expect("Ok")];
        let cancel_node = &t.nodes[t.index_in(g, "Cancel").expect("Cancel")];
        let msg_node = t.get("Message").expect("Message");
        let input2_node = &t.nodes[t.index_in(g, "Input2").expect("Input2")];

        a.set_text(2, "");
        assert_eq!(a.submit(), None);
        let (w, h) = (1920, 1080);
        let mut st = UiState::default();
        let (mut ok_r, mut cancel_r, mut msg_r, mut in2_r) = (
            Rect::new(0., 0., 0., 0.),
            Rect::new(0., 0., 0., 0.),
            Rect::new(0., 0., 0., 0.),
            Rect::new(0., 0., 0., 0.),
        );
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], w, h, |ui, _| {
            ok_r = tree::rect(ui, ok_node, [0., 0.]);
            cancel_r = tree::rect(ui, cancel_node, [0., 0.]);
            msg_r = tree::rect(ui, msg_node, [0., 0.]);
            in2_r = tree::rect(ui, input2_node, [0., 0.]);
            a.draw(ui, &[]);
        });
        assert!(!overlaps(ok_r, cancel_r));
        assert!(!overlaps(ok_r, msg_r));
        assert!(!overlaps(cancel_r, msg_r));
        assert!(!overlaps(in2_r, ok_r));

        let inset = ok_r.w * 0.08;
        let mut ok_glyphs = 0usize;
        for q in &list.quads {
            if !matches!(q.tex, Tex::Glyphs) {
                continue;
            }
            let [qx, qy, qw, qh] = q.dst;
            let cy = qy + qh * 0.5;
            let cx = qx + qw * 0.5;
            if cy >= ok_r.y && cy <= ok_r.y + ok_r.h && cx >= ok_r.x - 20.0 && cx <= ok_r.x + ok_r.w + 20.0 {
                ok_glyphs += 1;
                assert!(
                    qx >= ok_r.x + inset && qx + qw <= ok_r.x + ok_r.w - inset,
                    "CreateAccount Ok button glyph [{qx}, {}] encroaches on rivets ({ok_r:?})",
                    qx + qw,
                );
            }
        }
        assert!(ok_glyphs >= 12, "expected Create Account button glyphs, got {ok_glyphs}");
        let _ = testing::dump("account-create-missing-email.png", &list, &fonts, w, h);
    }
}
