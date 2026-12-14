//! The lobby's Ladder tab (plan step 6): `ladderpanelhd.json`.
//!
//! SOURCE (installed layout and strings, 3.3.93847 frozen host):
//! - LadderPanel (1140 x 1225 at (455, 240), anchor x 0.5, `numLadderEntriesPerPage` 12,
//!   `deceasedCharacterNameColor` gray, `defaultCharacterNameColor` white); the MainLadderList Template
//!   (Rank, Name, Class, Level, Experience) under the titles `@RankX`, `@strName`, `@strClass`, `@strchrlvl`,
//!   `@strchrexp`; the PlayerSlat with its PersonalRankList and `@LadderNoPersonalRankings`; the TypeDropdown and the
//!   ClassExpansionDropdown / ClassClassicDropdown `states`; the PaginationBackground with its arrows and PageNumber.
//! - Class column strings `@LadderAmazon` ... `@LadderAssassin` ("ama", "sor", ...).
//! - Ladders: the tab names the ladder as a [`LadderChoice`] (realm kind and MCP class); the host maps it to the MCP
//!   ladder type (d2r-client: d2-proto `d2_bnet::mcp_client::ladder_type`; BNETDocs MCP_REQUESTLADDERDATA,
//!   https://bnetdocs.org/packet/99/mcp-requestladderdata). The engine carries no realm protocol. realmd ignores the
//!   type and ranks every character (`d2cs.zig` `onLadderData`).
//! - Rank = the list's rank base + the entry's index + 1 (realmd sends base 0 for the first rank; PvPGN sends the
//!   start position).
//!
//! Hidden (no realm source): SeasonTitle and SeasonDropdown, ClassGardenDropdown and the Reign of the Warlock types
//! (`@RotW`, `@LadderHardcoreRotWAbbreviated`), LadderCountdown (the season countdown), the controller focus images.
//!
//! HYPOTHESIS (not in the layouts):
//! - The dropdowns name no art; they are drawn with the `PANEL/DropdownButton_Large_*` pieces that the character
//!   create version dropdown names. The retail widget default is UNRESOLVED.
//! - PageNumber reads "page / pages". The list asks for more entries (start = entries held) when a page needs them;
//!   a reply that adds no rank ends the list.
//! - The personal rows are the entries with the chosen character's name (case-blind), at most the slat's 3 rows.

use super::tree::{self, Node, Tree};
use super::walk;
use crate::draw::Rect;
use crate::ui::Ui;
use serde_json::{json, Value};

pub const FILE: &str = "ladderpanelhd.json";
/// TypeDropdown states 0..4 (Expansion, Exp. Hardcore, Classic, Cla. Hardcore) as (expansion, hardcore).
pub const KINDS: [(bool, bool); 4] = [(true, false), (true, true), (false, false), (false, true)];
/// ClassExpansionDropdown states after "All": ama, ass, nec, bar, pal, sor, dru as MCP classes.
const EXPANSION_CLASSES: [u8; 7] = [0, 6, 2, 4, 3, 1, 5];
/// ClassClassicDropdown states after "All": ama, nec, bar, pal, sor.
const CLASSIC_CLASSES: [u8; 5] = [0, 2, 4, 3, 1];
const CLASS_KEYS: [&str; 7] = ["@LadderAmazon", "@LadderSorceress", "@LadderNecromancer", "@LadderPaladin", "@LadderBarbarian", "@LadderDruid", "@LadderAssassin"];
const HIDDEN: &[&str] = &["SeasonTitle", "SeasonDropdown", "ClassGardenDropdown", "LadderCountdown"];
const PER_PAGE_DEFAULT: usize = 12;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LadderRow {
    pub rank: u32,
    pub name: String,
    /// MCP class, Amazon = 0
    pub class: u8,
    pub level: u8,
    pub experience: u64,
    pub died: bool,
}

/// A ladder: the realm kind and the MCP class, None for the overall ladder of the kind. The host maps it to the MCP
/// ladder type of MCP_REQUESTLADDERDATA.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LadderChoice {
    pub expansion: bool,
    pub hardcore: bool,
    /// MCP class (Amazon 0)
    pub class: Option<u8>,
}

/// What the host holds for the ladder.
#[derive(Clone, Copy, Debug, Default)]
pub struct LadderView<'a> {
    /// the ladder `entries` belong to
    pub ladder: Option<LadderChoice>,
    /// by rank, without gaps or repeats
    pub entries: &'a [LadderRow],
    /// the server has no more entries
    pub complete: bool,
    /// the chosen character
    pub me: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LadderAction {
    /// MCP_REQUESTLADDERDATA of the ladder from rank `start`
    Request { ladder: LadderChoice, start: u16 },
}

#[derive(Debug, Default)]
pub struct Ladder {
    /// TypeDropdown index (see [`KINDS`])
    pub kind: usize,
    /// class dropdown index; 0 = All
    pub class: usize,
    pub page: usize,
    asked: Option<(LadderChoice, u16)>,
}

impl Ladder {
    fn classes(&self) -> &'static [u8] {
        if self.kind < 2 {
            &EXPANSION_CLASSES
        } else {
            &CLASSIC_CLASSES
        }
    }

    /// The ladder of the current choices.
    pub fn choice(&self) -> LadderChoice {
        let (expansion, hardcore) = KINDS[self.kind.min(3)];
        let class = self.class.checked_sub(1).and_then(|c| self.classes().get(c)).copied();
        LadderChoice { expansion, hardcore, class }
    }

    /// Forgets the last request so the tab asks again (the tab was opened).
    pub fn reset_request(&mut self) {
        self.asked = None;
    }

    /// The request the current page needs, once per (type, start).
    fn wanted(&mut self, v: &LadderView<'_>, per_page: usize) -> Option<LadderAction> {
        let ladder = self.choice();
        let start = if v.ladder != Some(ladder) {
            0
        } else if !v.complete && v.entries.len() < (self.page + 1) * per_page {
            v.entries.len().min(u16::MAX as usize) as u16
        } else {
            return None;
        };
        if self.asked == Some((ladder, start)) {
            return None;
        }
        self.asked = Some((ladder, start));
        Some(LadderAction::Request { ladder, start })
    }

    pub fn draw(&mut self, ui: &mut Ui<'_>, t: &Tree, v: &LadderView<'_>, enabled: bool) -> Option<LadderAction> {
        let root = &t.nodes[0];
        let per_page = root.num("numLadderEntriesPerPage").map_or(PER_PAGE_DEFAULT, |n| n.max(1.) as usize);
        let dead = crate::jsonc::color_of(root.fields.get("deceasedCharacterNameColor"));
        let alive = crate::jsonc::color_of(root.fields.get("defaultCharacterNameColor"));
        let shown = v.ladder == Some(self.choice());
        let entries: &[LadderRow] = if shown { v.entries } else { &[] };
        let pages = entries.len().div_ceil(per_page).max(1);
        let more = shown && !v.complete;
        self.page = self.page.min(if more { pages } else { pages - 1 });
        let mine: Vec<&LadderRow> = entries.iter().filter(|e| e.name.eq_ignore_ascii_case(v.me)).take(3).collect();
        let class_dropdown = if self.kind < 2 { "ClassExpansionDropdown" } else { "ClassClassicDropdown" };
        let other = if self.kind < 2 { "ClassClassicDropdown" } else { "ClassExpansionDropdown" };
        let hidden: Vec<&str> = HIDDEN.iter().copied().chain([other]).collect();
        let (mut kind, mut class, mut page) = (self.kind, self.class, self.page);
        let colors = (alive, dead);
        walk(ui, t, [0., 0.], &hidden, |ui, i, n| match n.name.as_str() {
            "MainLadderList" => {
                let from = page * per_page;
                let rows = entries.iter().skip(from).take(per_page);
                rows_in(ui, t, i, rows, colors);
                true
            }
            "PersonalRankList" => {
                rows_in(ui, t, i, mine.iter().copied(), colors);
                true
            }
            "PersonalRankListEmptyMessage" => {
                if mine.is_empty() {
                    if let Some(c) = crate::jsonc::color_of(n.fields.get("color")) {
                        let r = parent_rect(ui, t, i);
                        ui.fill(r, c);
                    }
                }
                true
            }
            "PersonalRankListEmptyMessageText" => {
                if mine.is_empty() {
                    let r = parent_rect(ui, t, i);
                    let st = n.style("style");
                    let text = ui.assets.text(n.str("text").unwrap_or(""));
                    ui.text(&text, &st, r);
                }
                true
            }
            // the controller focus rects of the lists
            "LadderSelector" | "PersonalRankSelector" => true,
            "TypeDropdown" => {
                let labels: Vec<String> = states(n).iter().take(KINDS.len()).map(|s| ui.assets.text(s)).collect();
                let field = with_art(n);
                if tree::dropdown(ui, "frontend/ladder", &field, [0., 0.], &mut kind, &labels, enabled) {
                    class = 0;
                    page = 0;
                }
                true
            }
            name if name == class_dropdown => {
                let labels: Vec<String> = states(n).iter().map(|s| ui.assets.text(s)).collect();
                let field = with_art(n);
                if tree::dropdown(ui, "frontend/ladder", &field, [0., 0.], &mut class, &labels, enabled) {
                    page = 0;
                }
                true
            }
            "LeftArrowButton" => {
                if tree::button(ui, "frontend/ladder", n, [0., 0.], enabled && page > 0) {
                    page -= 1;
                }
                true
            }
            "RightArrowButton" => {
                if tree::button(ui, "frontend/ladder", n, [0., 0.], enabled && (page + 1 < pages || more)) {
                    page += 1;
                }
                true
            }
            "PageNumber" => {
                if shown {
                    tree::label(ui, n, [0., 0.], &format!("{} / {}", page + 1, pages.max(page + 1)));
                }
                true
            }
            _ => false,
        });
        (self.kind, self.class, self.page) = (kind, class, page);
        if enabled {
            self.wanted(v, per_page)
        } else {
            None
        }
    }
}

fn states(n: &Node) -> Vec<String> {
    n.fields.get("states").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

/// The dropdown with the character create dropdown's art when the layout names none (HYPOTHESIS, see the module).
pub(super) fn with_art(n: &Node) -> Node {
    let mut field = n.clone();
    if field.fields.get("background").and_then(|b| b.get("filename")).is_none() {
        if let Some(map) = field.fields.as_object_mut() {
            map.insert(
                "background".into(),
                json!({
                    "filename": "PANEL/DropdownButton_Large_Center",
                    "leftCap/filename": "PANEL/DropdownButton_Large_Left",
                    "rightCap/filename": "PANEL/DropdownButton_Large_Right",
                }),
            );
        }
    }
    field
}

/// A `fitToParent` widget's rect: its parent's.
fn parent_rect(ui: &Ui<'_>, t: &Tree, i: usize) -> Rect {
    let mut at = t.nodes[i].parent;
    while let Some(p) = at {
        let r = tree::rect(ui, &t.nodes[p], [0., 0.]);
        if r.w > 0. && r.h > 0. {
            return r;
        }
        at = t.nodes[p].parent;
    }
    Rect::new(0., 0., 0., 0.)
}

/// List rows from the list's `Template` (Rank, Name, Class, Level, Experience).
fn rows_in<'r>(ui: &mut Ui<'_>, t: &Tree, list: usize, rows: impl Iterator<Item = &'r LadderRow>, (alive, dead): (Option<[f32; 4]>, Option<[f32; 4]>)) {
    let Some(tpl) = t.index_in(list, "Template") else { return };
    let row_h = t.nodes[tpl].size[1];
    let view = tree::rect(ui, &t.nodes[list], [0., 0.]);
    ui.push_clip(view);
    for (r, e) in rows.enumerate() {
        let off = [0., row_h * r as f32];
        for i in tpl + 1..t.nodes.len() {
            let n = &t.nodes[i];
            if n.depth <= t.nodes[tpl].depth {
                break;
            }
            let text = match n.name.as_str() {
                "Rank" => e.rank.to_string(),
                "Name" => e.name.clone(),
                "Class" => CLASS_KEYS.get(e.class as usize).map_or_else(String::new, |k| ui.assets.text(k)),
                "Level" => e.level.to_string(),
                "Experience" => e.experience.to_string(),
                _ => continue,
            };
            let mut st = n.style("style");
            if n.name == "Name" {
                if let Some(c) = if e.died { dead } else { alive } {
                    st = st.color(c);
                }
            }
            ui.text(&text, &st, tree::rect(ui, n, off));
        }
    }
    ui.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::testing;
    use crate::ui::UiState;

    const EXP_ALL: LadderChoice = LadderChoice { expansion: true, hardcore: false, class: None };

    #[test]
    fn ladder_choices() {
        // the MCP ladder types of these choices are checked in d2r-client (realm_ui::ladder_type tests)
        let mut l = Ladder::default();
        assert_eq!(l.choice(), EXP_ALL);
        l.class = 2; // assassin
        assert_eq!(l.choice(), LadderChoice { expansion: true, hardcore: false, class: Some(6) });
        l.kind = 3;
        l.class = 1; // amazon
        assert_eq!(l.choice(), LadderChoice { expansion: false, hardcore: true, class: Some(0) });
        l.kind = 2;
        l.class = 0;
        assert_eq!(l.choice(), LadderChoice { expansion: false, hardcore: false, class: None });
    }

    #[test]
    fn requests_follow_the_page() {
        let mut l = Ladder::default();
        let v = LadderView::default();
        assert_eq!(l.wanted(&v, 12), Some(LadderAction::Request { ladder: EXP_ALL, start: 0 }));
        assert_eq!(l.wanted(&v, 12), None, "asked once");
        let rows: Vec<LadderRow> = (0..16).map(|r| LadderRow { rank: r + 1, ..LadderRow::default() }).collect();
        let v = LadderView { ladder: Some(EXP_ALL), entries: &rows, complete: false, me: "" };
        assert_eq!(l.wanted(&v, 12), None, "page 1 is full");
        l.page = 1;
        assert_eq!(l.wanted(&v, 12), Some(LadderAction::Request { ladder: EXP_ALL, start: 16 }));
        let v = LadderView { complete: true, ..v };
        l.page = 2;
        assert_eq!(l.wanted(&v, 12), None);
    }

    #[test]
    fn installed_ladder_draws() {
        let (assets, mut fonts) = testing::installed();
        let t = Tree::load(&assets, FILE).expect("ladder layout");
        let rows: Vec<LadderRow> = (0..14)
            .map(|r| LadderRow { rank: r + 1, name: format!("Hero{r}"), class: (r % 7) as u8, level: 99 - r as u8, experience: 3_520_485_254 - r as u64 * 1000, died: r == 2 })
            .collect();
        let v = LadderView { ladder: Some(EXP_ALL), entries: &rows, complete: true, me: "hero3" };
        let mut st = UiState::default();
        let mut l = Ladder::default();
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
            assert_eq!(l.draw(ui, &t, &v, true), None, "the shown type is held");
        });
        testing::dump("realm-ladder.png", &list, &fonts, 1920, 1080);
        // the right arrow turns the page
        let pb = t.get("PaginationBackground").unwrap();
        let ra = t.get("RightArrowButton").unwrap();
        let scale = 1080. / 2160.;
        let p = [960. + (ra.at[0] + 20.) * scale, (ra.at[1] + 20.) * scale];
        assert!(pb.anchor[0] == 0.5);
        testing::frames(&assets, &mut fonts, &mut st, &testing::click(p), 1920, 1080, |ui, _| {
            l.draw(ui, &t, &v, true);
        });
        assert_eq!(l.page, 1);
        assert!(assets.missing.borrow().iter().all(|m| !m.contains("sprite")), "missing sprites: {:?}", assets.missing.borrow());
    }
}
