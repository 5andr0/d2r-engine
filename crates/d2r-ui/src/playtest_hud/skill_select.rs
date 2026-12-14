//! The installed skill selection panel over the lower HUD's left and right skill buttons, drawn with the shared Ui.
//!
//! PORT of the offline viewer's skillpick (d2r-es `map-viewer/skillpick.rs`, the right button only,
//! checked against the user's capture 2026-11-20 23:18, all 26 tiles): the same layout fields, rows, placement, border
//! and open / close rules, without its GPU pass. Its HYPOTHESIS labels carry over unchanged:
//! - category `classN` = skilldesc `SkillPage` 4-N ([`category`]); classless skills of a class avatar -> `common`,
//!   skills of another class and of a monster avatar -> `otherClass`; passives are not listed (the caller drops them).
//! - Columns: descending skill id inside a row; empty rows dropped; the lowest row ends at `rect.y` above the bottom.
//! - Right panel: rows left-aligned from the screen centre + `centerMirrorGapWidth` / 2, pitch icon + `skillPadding`.
//! - The gold border marks the hovered tile, else the selected skill.
//! - A click on the HUD button toggles the panel; a tile click selects and closes; any other click or Esc closes.
//!
//! SOURCE: installed `skillselecthd.json` (SkillSelectPanel `SkillSelect`): anchor (0.5, 1), rect.y -320,
//! `displayGroups`, `centerMirrorSkills` true, `centerMirrorGapWidth` 146, `skillPadding` (4, 4), `SelectionBorder`
//! (`PANEL/SkillSelect/Selected` frame 1, rect (-3, -4)), `ButtonTemplate` `HotkeyText` / `QuantityText` (profile
//! `$SkillHotkeyText*` / `$SkillQuantityText*`), `SkillBindText` (rect y 35, `@SkillSelectSkillBindingHelpText`
//! "Press ÿc4%s-%sÿc0 to bind a skill", centre aligned, highlight black alpha 175).
//!
//! NEW HYPOTHESIS (this port): the left panel is the right panel mirrored about the screen centre
//! (`centerMirrorSkills`): rows right-aligned to the centre - gap / 2, the first column nearest the centre.
//! The bind help draws its `ÿc` runs in the item text colours (`ÿc4` gold: retail video of 2026-12-10, "Press F1-F8 to
//! bind a skill" white with "F1-F8" gold).
//! UNRESOLVED (not drawn): row titles (`displayGroups[].name` / `classNames`, `titlePadding`), the help highlight's
//! exact padding, controller focus (`defaultWidget`).

use serde_json::Value;

use super::lower::Icon;
use crate::{
    draw::Rect,
    inventory::WeaponSet,
    jsonc,
    style::style_of,
    text::Style,
    ui::{Ui, id},
};

pub const SKILL_SELECT: &str = "skillselecthd.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// One skill the panel may show (the caller filters: the side's usable skills, passives left out).
#[derive(Clone, Copy, Debug)]
pub struct Choice<'a> {
    pub id: u16,
    /// The GUID of the item granting this skill, when the tile is item-owned.
    pub source: Option<u32>,
    pub icon: Icon<'a>,
    /// A `displayGroups` category: `class1..3`, `common`, `otherClass`, `charged`, `scroll` ([`category`]).
    pub category: &'a str,
    pub hotkey: Option<&'a str>,
    /// charges or scrolls left (`QuantityText`)
    pub quantity: Option<u32>,
    /// Red-tinted when unusable (town rule, mana, weapon/ammo restriction).
    pub unusable: bool,
}

impl Choice<'_> {
    fn key(&self) -> (u16, Option<u32>) {
        (self.id, self.source)
    }
}

/// The panel category of a skill: `class` = the hero's skills.txt `charclass` (None for a monster avatar),
/// `charclass` / `page` = the skill's skills.txt `charclass` and skilldesc `SkillPage` (skillpick HYPOTHESIS).
pub fn category(class: Option<&str>, charclass: &str, page: u32) -> &'static str {
    match class {
        Some(c) if charclass == c && (1..=3).contains(&page) => ["class3", "class2", "class1"][page as usize - 1],
        Some(_) if charclass.is_empty() => "common",
        _ => "otherClass",
    }
}

/// The panel's layout fields (layout units).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub anchor: [f32; 2],
    pub rect_y: f32,
    /// `displayGroups[..].skillCategories`, rows top -> bottom
    pub groups: Vec<Vec<String>>,
    pub mirror: bool,
    pub gap: f32,
    pub pad: [f32; 2],
    /// `SelectionBorder`: layout sprite name, frame, rect offset to the tile
    pub border: Option<(String, u32, [f32; 2])>,
    /// `SkillBindText` rect offset from the panel origin
    pub bind_text: Option<[f32; 2]>,
}

impl Layout {
    pub fn from_layout(v: &Value) -> Option<Self> {
        let f = jsonc::find(v, "SkillSelect")?.get("fields")?;
        let n = |x: Option<&Value>| jsonc::num(x).unwrap_or(0.);
        let groups = f.get("displayGroups")?.as_array()?.iter().map(|g| match g.get("skillCategories") {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect(),
            _ => vec![],
        }).collect();
        let border = jsonc::find(v, "SelectionBorder").and_then(|b| b.get("fields")).and_then(|b| {
            Some((b.get("filename")?.as_str()?.to_owned(), b.get("frame").and_then(Value::as_u64).unwrap_or(0) as u32, jsonc::xy_of(b.get("rect"))))
        });
        let bind_text = jsonc::find(v, "SkillBindText").and_then(|t| t.get("fields")).map(|t| jsonc::xy_of(t.get("rect")));
        Some(Layout {
            anchor: [n(f.get("anchor").and_then(|a| a.get("x"))), n(f.get("anchor").and_then(|a| a.get("y")))],
            rect_y: n(f.get("rect").and_then(|r| r.get("y"))),
            groups,
            mirror: f.get("centerMirrorSkills").and_then(Value::as_bool).unwrap_or(false),
            gap: n(f.get("centerMirrorGapWidth")),
            pad: jsonc::xy_of(f.get("skillPadding")),
            border,
            bind_text,
        })
    }

    /// Rows top -> bottom of `choices` (indices): grouped by the display groups, descending id in a row, empty rows
    /// dropped; a choice whose category is in no group is not shown.
    pub fn rows(&self, choices: &[Choice<'_>]) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = vec![vec![]; self.groups.len()];
        for (i, c) in choices.iter().enumerate() {
            if let Some(g) = self.groups.iter().position(|g| g.iter().any(|x| x == c.category)) {
                out[g].push(i);
            }
        }
        for r in &mut out {
            r.sort_by(|a, b| choices[*b].id.cmp(&choices[*a].id));
        }
        out.retain(|r| !r.is_empty());
        out
    }

    /// Tile rectangles (output px, square of `tile` layout units) for `rows` on the `side` of a `w x h` output.
    pub fn place(&self, side: Side, rows: &[Vec<usize>], w: f32, h: f32, scale: f32, tile: f32) -> Vec<(usize, Rect)> {
        let (size, px, py) = (tile * scale, (tile + self.pad[0]) * scale, (tile + self.pad[1]) * scale);
        let centre = self.anchor[0] * w;
        let half_gap = if self.mirror { self.gap * 0.5 * scale } else { 0. };
        let bottom = self.anchor[1] * h + self.rect_y * scale;
        let n = rows.len();
        let mut out = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            let y = bottom - size - (n - 1 - r) as f32 * py;
            for (c, &i) in row.iter().enumerate() {
                let x = match side {
                    Side::Right => centre + half_gap + c as f32 * px,
                    Side::Left => centre - half_gap - size - c as f32 * px,
                };
                out.push((i, Rect::new(x, y, size, size)));
            }
        }
        out
    }
}

/// What the panel did this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PickResult {
    /// A tile was clicked: side, skill id and exact item owner (if present).
    pub selected: Option<(Side, u16, Option<u32>)>,
    /// the panel closed without a choice (click elsewhere)
    pub closed: bool,
    /// Skill id and owner under the cursor.
    pub hovered: Option<(u16, Option<u32>)>,
    /// The hovered tile's screen rect (the host's skill tooltip anchor).
    pub hovered_tile: Option<Rect>,
    /// the panel took this frame's click: the world must not get it
    pub took_click: bool,
}

/// Open state, kept by the host between frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkillSelect {
    pub open: Option<Side>,
}

impl SkillSelect {
    /// The HUD button of `side` was clicked ([`super::HudEvents::left_skill`] / `right_skill`).
    pub fn toggle(&mut self, side: Side) {
        self.open = if self.open == Some(side) { None } else { Some(side) };
    }

    /// Esc: true when it closed the panel (the key is then the panel's).
    pub fn esc(&mut self) -> bool {
        self.open.take().is_some()
    }

    /// The screen rect of each tile of the open panel, by skill id and owner (the same placement as
    /// [`Self::draw`]); empty while closed.
    pub fn tile_rects(&self, ui: &mut Ui<'_>, choices: &[Choice<'_>]) -> Vec<((u16, Option<u32>), Rect)> {
        let Some(side) = self.open else { return Vec::new() };
        let lay = ui.assets.layout(SKILL_SELECT);
        let Some(layout) = Layout::from_layout(&lay) else { return Vec::new() };
        let rows = layout.rows(choices);
        let tile = choices.iter().find_map(|c| ui.sheet(super::lower::layout_name(c.icon.sheet))).map_or(130., |s| s.frame_w as f32);
        layout.place(side, &rows, ui.w, ui.h, ui.scale, tile).into_iter().map(|(i, r)| (choices[i].key(), r)).collect()
    }

    /// Draw the open panel. `choices` are the open side's skills, `selected` its current skill, `bind_keys` the first
    /// and last skill hotkey for the help line (None: no help line).
    pub fn draw(&mut self, ui: &mut Ui<'_>, choices: &[Choice<'_>], selected: Option<(u16, Option<u32>)>, weapon_set: WeaponSet, bind_keys: Option<(&str, &str)>) -> PickResult {
        let mut out = PickResult::default();
        let Some(side) = self.open else { return out };
        let set_key = match weapon_set {
            WeaponSet::One => "1",
            WeaponSet::Two => "2",
        };
        let lay = ui.assets.layout(SKILL_SELECT);
        let Some(layout) = Layout::from_layout(&lay) else { return out };
        let rows = layout.rows(choices);
        let tile = choices.iter().find_map(|c| ui.sheet(super::lower::layout_name(c.icon.sheet))).map_or(130., |s| s.frame_w as f32);
        let tiles = layout.place(side, &rows, ui.w, ui.h, ui.scale, tile);
        let profile = &ui.assets.profile;
        let template = |name: &str| jsonc::find(&lay, "ButtonTemplate").and_then(|b| jsonc::find(b, name))
            .and_then(|t| t.get("fields")).map_or(Value::Null, |f| profile.resolve(f));
        let (hotkey_f, quantity_f) = (template("HotkeyText"), template("QuantityText"));
        for &(i, r) in &tiles {
            let c = &choices[i];
            if let Some(s) = ui.sheet(super::lower::layout_name(c.icon.sheet)) {
                let tint = if c.unusable { super::lower::UNUSABLE_TINT } else { [1.; 4] };
                ui.image_in(&s, c.icon.frame, r, tint);
            }
            if let Some(key) = c.hotkey.filter(|k| !k.trim().is_empty()) {
                super::lower::text_at(ui, key, &hotkey_f, r);
            }
            if let Some(q) = c.quantity {
                super::lower::quantity_at(ui, &q.to_string(), &quantity_f, r); // ref 28: lower left
            }
            let owner_key = c.source.map_or_else(String::new, |owner| owner.to_string());
            let resp = ui.interact(id(&["skill_select", set_key, &c.id.to_string(), &owner_key]), r, true);
            if resp.hovered {
                out.hovered = Some(c.key());
                out.hovered_tile = Some(r);
            }
            if resp.clicked {
                out.selected = Some((side, c.id, c.source));
            }
        }
        let border_on = out.hovered.or(selected);
        if let (Some((file, frame, off)), Some(on)) = (&layout.border, border_on)
            && let Some(&(_, r)) = tiles.iter().find(|(i, _)| choices[*i].key() == on)
            && let Some(s) = ui.sheet(file)
        {
            let br = Rect::new(r.x + ui.px(off[0]), r.y + ui.px(off[1]), ui.px(s.frame_w as f32), ui.px(s.h as f32));
            ui.image_in(&s, *frame, br, [1.; 4]);
        }
        if let (Some((first, last)), Some(off)) = (bind_keys, layout.bind_text)
            && let Some(fmt) = ui.assets.strings.get("SkillSelectSkillBindingHelpText").cloned()
        {
            let raw = super::lower::printf(&fmt, &[first.to_owned(), last.to_owned()]);
            let text = strip_color_codes(&raw);
            let f = jsonc::find(&lay, "SkillBindText").and_then(|t| t.get("fields")).map_or(Value::Null, |f| profile.resolve(f));
            let style = style_of(f.get("style").unwrap_or(&Value::Null));
            let x = layout.anchor[0] * ui.w + ui.px(off[0]);
            let y = layout.anchor[1] * ui.h + ui.px(layout.rect_y + off[1]);
            let tw = ui.text_width(&text, &style);
            let th = crate::text::em_px(style.size, ui.scale);
            let bg = jsonc::color_of(f.get("style").and_then(|s| s.get("highlight")).and_then(|h| h.get("backgroundColor")))
                .unwrap_or([0., 0., 0., 175. / 255.]);
            ui.fill(Rect::new(x - tw * 0.5, y, tw, th), bg);
            // The `ÿc` runs in their item text colours (retail 2026-12-10: "F1-F8" gold in the white line).
            let look = crate::item_tooltip::Look::from_assets(ui.assets);
            let mut style = style;
            style.h = crate::text::HAlign::Left;
            style.v = crate::text::VAlign::Top;
            let mut at = x - tw * 0.5;
            for (part, color) in bind_runs(&raw, style.color, &look) {
                let w = ui.text_width(&part, &style);
                ui.text(&part, &Style { color, ..style }, Rect::new(at, y, w + ui.px(4.), th));
                at += w;
            }
        }
        if out.selected.is_some() {
            self.open = None;
            out.took_click = true;
        } else if ui.input.released && !ui.consumed {
            // a click outside the tiles (and not on the HUD button, which took it to toggle) closes the panel
            self.open = None;
            out.closed = true;
            out.took_click = true;
        }
        out
    }
}

/// The bind help's coloured runs: `ÿc` codes in the item text colours of `look`, the rest in `base`.
pub fn bind_runs(raw: &str, base: [f32; 4], look: &crate::item_tooltip::Look) -> Vec<(String, [f32; 4])> {
    let mut unresolved = Vec::new();
    crate::item_tooltip::runs(raw, base, look, &mut unresolved)
}

/// `ÿcN` colour codes removed.
pub fn strip_color_codes(s: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    const SELECT: &str = r#"{
        "type": "SkillSelectPanel", "name": "SkillSelect",
        "fields": { "anchor": { "x": 0.5, "y": 1 }, "rect": { "y": -320 },
            "displayGroups": [ { "skillCategories": [ "otherClass", "charged", "scroll" ] }, { "skillCategories": "class1" },
                { "skillCategories": "class2" }, { "skillCategories": "class3" }, { "skillCategories": "common" } ],
            "centerMirrorSkills": true, "centerMirrorGapWidth": 146, "skillPadding": { "x": 4, "y": 4 } },
        "children": [ { "type": "Widget", "name": "SelectionTray", "children": [ { "type": "Widget", "name": "SelectionHighlight", "children": [
            { "type": "ImageWidget", "name": "SelectionBorder", "fields": { "rect": { "x": -3, "y": -4 }, "filename": "PANEL/SkillSelect/Selected", "frame": 1 } } ] } ] },
            { "type": "TextBoxWidget", "name": "SkillBindText", "fields": { "rect": { "x": 0, "y": 35 } } } ]
    }"#;

    fn choice(id: u16, category: &'static str) -> Choice<'static> {
        Choice { id, source: None, icon: Icon { sheet: "Spells/Sorceress/SoSkillicon", frame: 0 }, category, hotkey: None, quantity: None, unusable: false }
    }

    #[test]
    fn layout_rows_and_both_sides_follow_the_installed_panel() {
        let l = Layout::from_layout(&jsonc::parse(SELECT).unwrap()).unwrap();
        assert_eq!((l.anchor, l.rect_y, l.mirror, l.gap, l.pad), ([0.5, 1.], -320., true, 146., [4., 4.]));
        assert_eq!(l.border, Some(("PANEL/SkillSelect/Selected".into(), 1, [-3., -4.])));
        assert_eq!(l.bind_text, Some([0., 35.]));
        let choices = [choice(36, "class3"), choice(0, "common"), choice(42, "class3"), choice(54, "class1"), choice(9, "unknown")];
        let rows = l.rows(&choices);
        // class1 row first, then class3 (descending id), then common; the unknown category is not shown
        assert_eq!(rows, vec![vec![3], vec![2, 0], vec![1]]);
        // 4K: one pixel per unit
        let right = l.place(Side::Right, &rows, 3840., 2160., 1., 130.);
        assert_eq!(right[0].1, Rect::new(1920. + 73., 2160. - 320. - 130. - 2. * 134., 130., 130.));
        let common = right.iter().find(|(i, _)| *i == 1).unwrap().1;
        assert_eq!((common.x, common.bottom()), (1993., 2160. - 320.), "the lowest row ends at rect.y");
        let second = right.iter().find(|(i, _)| *i == 0).unwrap().1;
        assert_eq!(second.x - 1993., 134., "pitch = icon + skillPadding");
        // the left panel mirrors the right one about the centre (HYPOTHESIS)
        let left = l.place(Side::Left, &rows, 3840., 2160., 1., 130.);
        for ((li, lr), (ri, rr)) in left.iter().zip(&right) {
            assert_eq!(li, ri);
            assert_eq!((lr.y, lr.right()), (rr.y, 3840. - rr.x));
        }
    }

    #[test]
    fn categories_follow_the_viewer_port() {
        assert_eq!(category(Some("sor"), "sor", 3), "class1");
        assert_eq!(category(Some("sor"), "sor", 1), "class3");
        assert_eq!(category(Some("sor"), "", 0), "common");
        assert_eq!(category(Some("sor"), "pal", 2), "otherClass");
        assert_eq!(category(None, "", 0), "otherClass");
    }

    #[test]
    fn toggle_and_escape() {
        let mut s = SkillSelect::default();
        s.toggle(Side::Right);
        assert_eq!(s.open, Some(Side::Right));
        s.toggle(Side::Left);
        assert_eq!(s.open, Some(Side::Left), "the other button switches sides");
        s.toggle(Side::Left);
        assert_eq!(s.open, None);
        s.toggle(Side::Right);
        assert!(s.esc());
        assert!(!s.esc());
        assert_eq!(strip_color_codes("Press ÿc41-8ÿc0 to bind a skill"), "Press 1-8 to bind a skill");
    }

    /// Installed panel: a release on a tile selects it and closes; a release elsewhere closes; a frame with the HUD's
    /// own click (consumed) keeps it open.
    #[test]
    fn installed_panel_selects_and_closes() {
        use crate::{assets::{Assets, GameReader}, text::Fonts, ui::{Input, UiState}};
        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut st = UiState::default();
        let icon = Icon { sheet: "data/hd/global/ui/spells/sorceress/soskillicon.sprite", frame: 0 };
        let choices = [
            Choice { id: 36, source: None, icon, category: "class3", hotkey: Some("1"), quantity: None, unusable: false },
            Choice { id: 0, source: None, icon: Icon { sheet: "data/hd/global/ui/spells/submenu/skillicon.sprite", frame: 0 }, category: "common", hotkey: None, quantity: None, unusable: false },
            Choice { id: 36, source: Some(0x1234), icon, category: "charged", hotkey: None, quantity: Some(2), unusable: false },
            Choice { id: 36, source: Some(0x1235), icon, category: "charged", hotkey: None, quantity: Some(8), unusable: false },
        ];
        let layout = Layout::from_layout(&assets.layout(SKILL_SELECT)).expect("installed skillselecthd.json");
        let tiles = layout.place(Side::Left, &layout.rows(&choices), 1920., 1080., 0.5, 130.);
        let mut sel = SkillSelect { open: Some(Side::Left) };
        let mut frame = |sel: &mut SkillSelect, input: Input, set: WeaponSet| {
            let mut ui = Ui::new(&assets, &mut fonts, &input, &mut st, 1920, 1080);
            let r = sel.draw(&mut ui, &choices, Some((0, None)), set, Some(("1", "8")));
            (r, ui.finish().0)
        };
        let tile = |index| tiles.iter().find(|(i, _)| *i == index).unwrap().1.center();
        let at = tile(3);
        let (hover, list) = frame(&mut sel, Input { cursor: at, ..Default::default() }, WeaponSet::One);
        assert_eq!((hover.hovered, hover.selected, sel.open), (Some((36, Some(0x1235))), None, Some(Side::Left)));
        assert!(list.quads.len() >= 4, "skill tiles, border and help line");
        // Pressing one item and releasing over another with the same skill id must never select it.
        frame(&mut sel, Input { cursor: tile(2), pressed: true, down: true, ..Default::default() }, WeaponSet::One);
        let (crossed, _) = frame(&mut sel, Input { cursor: at, released: true, ..Default::default() }, WeaponSet::One);
        assert_eq!(crossed.selected, None);
        sel.open = Some(Side::Left);
        frame(&mut sel, Input { cursor: at, pressed: true, down: true, ..Default::default() }, WeaponSet::One);
        let (pick, _) = frame(&mut sel, Input { cursor: at, released: true, ..Default::default() }, WeaponSet::One);
        assert_eq!((pick.selected, pick.took_click, sel.open), (Some((Side::Left, 36, Some(0x1235))), true, None));
        sel.toggle(Side::Left);
        let (away, _) = frame(&mut sel, Input { cursor: [5., 5.], released: true, ..Default::default() }, WeaponSet::One);
        assert_eq!((away.closed, away.took_click, sel.open), (true, true, None));
        let missing = assets.missing.borrow().clone();
        assert!(missing.iter().all(|m| !m.contains("skillselect") && !m.contains("SkillSelect")), "{missing:?}");
        sel.open = Some(Side::Left);
        frame(&mut sel, Input { cursor: at, pressed: true, down: true, ..Default::default() }, WeaponSet::One);
        let (after_swap, _) = frame(&mut sel, Input { cursor: at, released: true, ..Default::default() }, WeaponSet::Two);
        assert_eq!(after_swap.selected, None, "a press on set I cannot select in set II");
        // D2R_SKILL_SELECT_DUMP=<file.png>: the lower HUD with the left panel open, cursor on the first tile (evidence)
        if let Ok(out) = std::env::var("D2R_SKILL_SELECT_DUMP") {
            let input = Input { cursor: at, ..Default::default() };
            let mut sel = SkillSelect { open: Some(Side::Left) };
            let mut ui = Ui::new(&assets, &mut fonts, &input, &mut st, 1920, 1080);
            let left = super::super::SkillSlot { icon: Some(choices[1].icon), hotkey: None, quantity: None, unusable: false };
            super::super::draw_lower(&mut ui, &super::super::LowerHud { left_skill: left, ..Default::default() });
            sel.draw(&mut ui, &choices, Some((0, None)), WeaponSet::One, Some(("1", "8")));
            let list = ui.finish().0;
            let mut px = [64u8, 64, 64, 255].repeat(1920 * 1080);
            crate::draw::raster(&list, &fonts.atlas, &mut px, 1920, 1080);
            let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&out).unwrap()), 1920, 1080);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&px).unwrap();
        }
    }
}
