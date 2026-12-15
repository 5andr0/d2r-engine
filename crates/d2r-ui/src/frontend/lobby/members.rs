//! The lobby's channel members along the bottom (lane lobby): `lobbybackgroundpanelhd.json` Figurine1..8 slots
//! with the NameTemplate, MutedTemplate and ClickAreaTemplate, the First / Prev / Next / Last arrows, and the
//! right-click menu of reference capture 16 (`contextmenuhd.json`).
//!
//! SOURCE (installed layout and strings, 3.3.93847 frozen host):
//! - Figurine1..8 at x = -1562 + 380 * (i - 1), y 1634, 466 x 525. The templates sit inside a slot: NameTemplate
//!   (43, 450, 380 x 58, white, `$SmallFontSize`, a black 127 highlight behind the text, the alternative style when
//!   the name does not fit), MutedTemplate (70, 100, `Lobby/CharSquelchAnimation/Squelch_Flame` at 20 fps) and
//!   ClickAreaTemplate (88, 65, 290 x 450). The panel's `hardcoreCharacterNameColor` is `$FontColorRed`.
//! - LargeLeftArrow `Lobby:FirstChatParticipant`, SmallLeftArrow `Lobby:PrevChatParticipant`, SmallRightArrow
//!   `Lobby:NextChatParticipant`, LargeRightArrow `Lobby:LastChatParticipant` (hovered 2, disabled 3).
//! - Menu strings `@ContextMenuWhisper`, `@AddFriend`, `@ContextMenuShowGlobalRank`, `@ContextMenuShowClassRank`,
//!   `@Block` / `@Unblock`, `@ContextMenuReport`; titles `Sir %s` ... `Matriarch %s` (`*PlayerTitle`).
//! - Names and titles come from the members' chat statstrings (SID_CHATEVENT user text: product, "realm,character,"
//!   and the character blob; BNETDocs, public documentation). Title by completed difficulties: classic 4 / 8 / 12
//!   (Sir, Lord, Baron; hardcore Count, Duke, King), expansion 5 / 10 / 15 (Slayer, Champion, Patriarch; hardcore
//!   Destroyer, Conqueror, Guardian), female forms for the Amazon, Sorceress and Assassin (The Arreat Summit,
//!   public documentation). The squelch flag is the user flags' 0x20 (BNETDocs SID_CHATEVENT).
//! - The menu's actions are chat commands the realm answers: Whisper puts `/w *account ` into the input, Add Friend
//!   is `/f a account`, Block / Unblock `/ignore` / `/unignore` with the server's user name; Show Global / Class
//!   Rank read the overall or class ladder of the member's kind (MCP_REQUESTLADDERDATA) and print the rank as an
//!   info line.
//!
//! Not drawn here: the 3D figurines. SOURCE: the panel's `Camera3DWidget` MainCaptureCamera (capture camera, vis
//! `ui_frontend_lobby.json`) and the `PlayerLoaderWidget`s MainCharacterCapture and CharacterCapture1..8
//! (`FrontendNeutral`, `captureInView` 0..8) render into the `MainFigurine` image (-390, 384, 780 x 880, linear) and
//! the Figurine1..8 images. The strip publishes where each capture goes ([`Members::figures`], refreshed every
//! draw) with the member's statstring, for the 3D stage (realm, `world_host/frontend.rs`).
//! HYPOTHESIS: the strip shows the channel's other members in join order, eight at a time; Prev / Next move by one
//! member, First / Last to the ends. A right click on a member's click area opens the menu at the pointer.
//! HYPOTHESIS: the rank line reads "`@RankX` n" after the name; `@strPlayerUnranked` when the ladder has no entry.
//! UNRESOLVED: Report (D2R's report service; the 1.14d realm has no report message): the row is shown and does
//! nothing.

use super::super::tree::{self, Tree};
use super::super::fitting_style;
use super::super::ladder::LadderChoice;
use crate::draw::Rect;
use crate::ui::{id, Ui};

pub const SLOTS: usize = 8;
/// User flags: squelched (BNETDocs SID_CHATEVENT).
pub const FLAG_SQUELCHED: u32 = 0x20;
const ARROWS: [&str; 4] = ["LargeLeftArrow", "SmallLeftArrow", "SmallRightArrow", "LargeRightArrow"];

/// A channel member as its statstring describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LobbyMember {
    /// the name the server uses ("Character*Account" on a realm)
    pub user: String,
    pub character: String,
    pub account: String,
    /// MCP class (Amazon 0); None for a member without a character
    pub class: Option<u8>,
    pub level: u8,
    /// the character blob's flags (hardcore 0x04, died 0x08, expansion 0x20; title progression in bits 8..12)
    pub flags: u16,
    /// SID_CHATEVENT user flags
    pub user_flags: u32,
    /// the SID_CHATEVENT statstring as received (the character's appearance for its 3D figure)
    pub statstring: Vec<u8>,
}

/// Where one capture is shown this frame (pixels).
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    /// `captureInView`: 0 the account's own character (MainFigurine), 1..8 the Figurine slots
    pub view: usize,
    pub rect: Rect,
    /// the member's server name; None for the main figure
    pub user: Option<String>,
}

impl LobbyMember {
    pub fn hardcore(&self) -> bool {
        self.flags & 0x04 != 0
    }
    pub fn dead(&self) -> bool {
        self.flags & 0x08 != 0
    }
    pub fn expansion(&self) -> bool {
        self.flags & 0x20 != 0
    }
    pub fn squelched(&self) -> bool {
        self.user_flags & FLAG_SQUELCHED != 0
    }
    pub fn progression(&self) -> u8 {
        ((self.flags >> 8) & 0x1f) as u8
    }
    /// The shown name: the character, else the account.
    pub fn name(&self) -> &str {
        if self.character.is_empty() { &self.account } else { &self.character }
    }
}

/// The `*PlayerTitle` key of a member (see the module), None below the first title.
pub fn title_key(m: &LobbyMember) -> Option<&'static str> {
    let class = m.class?;
    let female = matches!(class, 0 | 1 | 6);
    let step = if m.expansion() { 5 } else { 4 };
    let tier = (m.progression() / step).min(3);
    if tier == 0 {
        return None;
    }
    let t = (tier - 1) as usize;
    Some(match (m.expansion(), m.hardcore(), female) {
        (false, false, false) => ["SirPlayerTitle", "LordPlayerTitle", "BaronPlayerTitle"][t],
        (false, false, true) => ["DamePlayerTitle", "LadyPlayerTitle", "BaronessPlayerTitle"][t],
        (false, true, false) => ["CountPlayerTitle", "DukePlayerTitle", "KingPlayerTitle"][t],
        (false, true, true) => ["CountessPlayerTitle", "DuchessPlayerTitle", "QueenPlayerTitle"][t],
        (true, false, false) => ["MaleSlayerPlayerTitle", "MaleChampionPlayerTitle", "PatriarchPlayerTitle"][t],
        (true, false, true) => ["FemaleSlayerPlayerTitle", "FemaleChampionPlayerTitle", "MatriarchPlayerTitle"][t],
        (true, true, false) => ["MaleDestroyerPlayerTitle", "MaleConquerorPlayerTitle", "MaleGuardianPlayerTitle"][t],
        (true, true, true) => ["FemaleDestroyerPlayerTitle", "FemaleConquerorPlayerTitle", "FemaleGuardianPlayerTitle"][t],
    })
}

/// The name under a figurine: the title format with the name, or the name.
pub fn display(ui: &Ui<'_>, m: &LobbyMember) -> String {
    match title_key(m) {
        Some(k) => ui.assets.text(&format!("@{k}")).replacen("%s", m.name(), 1),
        None => m.name().to_string(),
    }
}

/// The ladder a rank question reads: the overall ladder of the member's kind, or with `by_class` its class ladder.
pub fn rank_ladder(m: &LobbyMember, by_class: bool) -> LadderChoice {
    LadderChoice { expansion: m.expansion(), hardcore: m.hardcore(), class: m.class.filter(|_| by_class) }
}

/// What a member menu row asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemberAction {
    Whisper(String),
    AddFriend(String),
    Rank { member: LobbyMember, by_class: bool },
    Block(String),
    Unblock(String),
}

/// The strip's state: the first shown member and the open menu (member, pointer in layout units).
#[derive(Debug, Default)]
pub struct Members {
    pub first: usize,
    pub menu: Option<(LobbyMember, [f32; 2])>,
    /// the member a left click chose (classic: the whisper target)
    pub selected: Option<String>,
    /// this frame's capture places (see the module)
    pub figures: Vec<Figure>,
    /// The draw list length when the captures come (after the panel art and the arrows, before the member names,
    /// flames and the menu): the layout lists MainFigurine and Figurine1..8 after the panels and before NameTemplate.
    /// The realm window draws the UI up to here, then the captures, then the rest (ref 08). None: no lobby drawn.
    pub capture_split: Option<usize>,
}

/// The menu rows (see the module).
pub fn menu_items(ui: &Ui<'_>, m: &LobbyMember) -> Vec<String> {
    let block = if m.squelched() { "@Unblock" } else { "@Block" };
    ["@ContextMenuWhisper", "@AddFriend", "@ContextMenuShowGlobalRank", "@ContextMenuShowClassRank", block, "@ContextMenuReport"].iter().map(|k| ui.assets.text(k)).collect()
}

impl Members {
    /// Prunes stale selection and open menu entries for members who have left the channel,
    /// and keeps open menu flags synchronized with live member state.
    pub fn sync_members(&mut self, members: &[LobbyMember]) {
        if let Some(sel) = &self.selected {
            if !members.iter().any(|m| m.user.eq_ignore_ascii_case(sel)) {
                self.selected = None;
            }
        }
        if let Some((menu_member, _)) = &mut self.menu {
            match members.iter().find(|m| m.user.eq_ignore_ascii_case(&menu_member.user)) {
                Some(live) => menu_member.user_flags = live.user_flags,
                None => self.menu = None,
            }
        }
    }

    /// The arrows, names, flames and click areas; `right` is this frame's right click (pixels).
    pub fn draw(&mut self, ui: &mut Ui<'_>, t: &Tree, members: &[LobbyMember], right: Option<[f32; 2]>, enabled: bool) {
        self.sync_members(members);
        let max_first = members.len().saturating_sub(SLOTS);
        self.first = self.first.min(max_first);
        if max_first > 0 && enabled && !ui.pointer_blocked() && ui.input.wheel != 0 {
            let over_strip = (1..=SLOTS).any(|slot| {
                t.get(&format!("Figurine{slot}"))
                    .is_some_and(|fig| tree::rect(ui, fig, [0., 0.]).contains(ui.input.cursor))
            });
            if over_strip {
                let delta = ui.input.wheel;
                if delta > 0 {
                    self.first = self.first.saturating_sub(delta as usize);
                } else {
                    self.first = self.first.saturating_add(delta.unsigned_abs() as usize).min(max_first);
                }
            }
        }
        self.figures.clear();
        self.capture_split = None;
        if let Some(n) = t.get("MainFigurine") {
            self.figures.push(Figure { view: 0, rect: tree::rect(ui, n, [0., 0.]), user: None });
        }
        for (k, name) in ARROWS.iter().enumerate() {
            let Some(n) = t.get(name) else { continue };
            let on = enabled && if k < 2 { self.first > 0 } else { self.first < max_first };
            if tree::button(ui, "frontend/lobby/members", n, [0., 0.], on) {
                self.first = match k {
                    0 => 0,
                    1 => self.first.saturating_sub(1),
                    2 => (self.first + 1).min(max_first),
                    _ => max_first,
                };
            }
        }
        self.capture_split = Some(ui.list.quads.len());
        let root = t.nodes.first();
        let hardcore_c = root.and_then(|r| crate::jsonc::color_of(r.fields.get("hardcoreCharacterNameColor")));
        let (Some(name_t), Some(click_t), muted_t) = (t.get("NameTemplate"), t.get("ClickAreaTemplate"), t.get("MutedTemplate")) else { return };
        for (slot, m) in members.iter().skip(self.first).take(SLOTS).enumerate() {
            let Some(fig) = t.get(&format!("Figurine{}", slot + 1)) else { continue };
            // the template rects are relative to the slot: shift them by the slot's place
            let off = fig.at;
            self.figures.push(Figure { view: slot + 1, rect: tree::rect(ui, fig, [0., 0.]), user: Some(m.user.clone()) });
            let area = tree::rect(ui, click_t, off);
            let resp = ui.interact(id(&["frontend/lobby/member", &m.user]), area, enabled);
            if resp.clicked {
                self.selected = Some(m.user.clone());
            }
            if let Some(p) = right.filter(|p| enabled && area.contains(*p)) {
                self.menu = Some((m.clone(), [p[0] / ui.scale, p[1] / ui.scale]));
            }
            if m.squelched() {
                if let Some(mt) = muted_t {
                    super::animated_at(ui, mt, off);
                }
            }
            let text = display(ui, m);
            let mut st = fitting_style(ui, name_t, &text);
            if m.hardcore() {
                if let Some(c) = hardcore_c {
                    st = st.color(c);
                }
            }
            let r = tree::rect(ui, name_t, off);
            // the highlight: black 127 behind the text, clamped to the slot width
            let w = ui.text_width(&text, &st).min(r.w);
            let hl = crate::jsonc::color_of(name_t.fields.get("style").and_then(|s| s.get("highlight")).and_then(|h| h.get("backgroundColor")));
            if let Some(c) = hl {
                ui.fill(Rect::new(r.x + (r.w - w) * 0.5 - ui.px(4.), r.y + r.h * 0.2, w + ui.px(8.), r.h * 0.6), c);
            }
            ui.text(&text, &st, r);
        }
    }

    /// The open menu (drawn over everything); returns the chosen action.
    pub fn draw_menu(&mut self, ui: &mut Ui<'_>, menu_t: &Tree) -> Option<MemberAction> {
        let (m, at) = self.menu.clone()?;
        let items = menu_items(ui, &m);
        let title = m.name().to_string();
        match super::super::friends::menu(ui, menu_t, "frontend/lobby/member-menu", at, &title, &items) {
            Some(Some(k)) => {
                let account = if m.account.is_empty() { m.user.clone() } else { m.account.clone() };
                let out = match k {
                    0 => Some(MemberAction::Whisper(account)),
                    1 => Some(MemberAction::AddFriend(account)),
                    2 | 3 => Some(MemberAction::Rank { member: m.clone(), by_class: k == 3 }),
                    4 if m.squelched() => Some(MemberAction::Unblock(m.user.clone())),
                    4 => Some(MemberAction::Block(m.user.clone())),
                    // Report: UNRESOLVED (see the module); still dismiss the open menu
                    _ => None,
                };
                self.menu = None;
                out
            }
            Some(None) => {
                self.menu = None;
                None
            }
            None => None,
        }
    }

    /// The open menu's rect.
    pub fn menu_rect(&self, ui: &Ui<'_>, menu_t: &Tree) -> Option<Rect> {
        self.menu.as_ref().map(|(_, at)| super::super::friends::menu_rect_rows(ui, menu_t, *at, 6))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(class: u8, flags: u16) -> LobbyMember {
        LobbyMember { user: "Liz*acct".into(), character: "Liz".into(), account: "acct".into(), class: Some(class), level: 81, flags, user_flags: 0, statstring: Vec::new() }
    }

    #[test]
    fn titles_and_ladders() {
        // expansion (0x20), 15 difficulties completed: Matriarch for a Sorceress, Patriarch for a Paladin
        assert_eq!(title_key(&member(1, 0x20 | (15 << 8))), Some("MatriarchPlayerTitle"));
        assert_eq!(title_key(&member(3, 0x20 | (15 << 8))), Some("PatriarchPlayerTitle"));
        assert_eq!(title_key(&member(3, 0x20 | (10 << 8))), Some("MaleChampionPlayerTitle"));
        assert_eq!(title_key(&member(4, 0x20 | 0x04 | (10 << 8))), Some("MaleConquerorPlayerTitle"));
        assert_eq!(title_key(&member(0, 4 << 8)), Some("DamePlayerTitle"));
        assert_eq!(title_key(&member(0, 0x04 | (12 << 8))), Some("QueenPlayerTitle"));
        assert_eq!(title_key(&member(0, 0x20 | (4 << 8))), None);
        // the MCP ladder types of these choices are checked in d2r-client (realm_ui::ladder_type tests)
        assert_eq!(rank_ladder(&member(1, 0x20), false), LadderChoice { expansion: true, hardcore: false, class: None });
        assert_eq!(rank_ladder(&member(1, 0x20), true), LadderChoice { expansion: true, hardcore: false, class: Some(1) });
        assert_eq!(rank_ladder(&member(1, 0x04), true), LadderChoice { expansion: false, hardcore: true, class: Some(1) });
        let mut m = member(1, 0);
        assert!(!m.squelched());
        m.user_flags = FLAG_SQUELCHED;
        assert!(m.squelched());
    }

    #[test]
    fn sync_members_prunes_departed_selection_and_refreshes_menu_flags() {
        let mut strip = Members::default();
        let mut alice = member(1, 0x20);
        alice.user = "Alice*acct".into();
        let mut bob = member(3, 0x20);
        bob.user = "Bob*acct".into();

        strip.selected = Some("bob*acct".into());
        strip.menu = Some((alice.clone(), [200., 300.]));

        // Case-insensitive flag update keeps menu open with refreshed squelch bit.
        let mut alice_muted = alice.clone();
        alice_muted.user_flags = FLAG_SQUELCHED;
        strip.sync_members(&[alice_muted.clone(), bob.clone()]);
        assert_eq!(strip.selected.as_deref(), Some("bob*acct"));
        assert!(strip.menu.as_ref().is_some_and(|(m, _)| m.squelched()));

        // When Bob leaves, selected is cleared; when Alice leaves, open menu closes.
        strip.sync_members(&[alice_muted]);
        assert_eq!(strip.selected, None);
        assert!(strip.menu.is_some());

        strip.sync_members(&[]);
        assert!(strip.menu.is_none());
    }
}
