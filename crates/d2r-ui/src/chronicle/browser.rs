use super::model::{self, Entry, Filter, Group, Kind, Progress};
use super::{catalog, dates, rewards};
use crate::draw::Rect;
use crate::frontend::tree::{self, Node, Tree};
use crate::item_tooltip::{self, Look, Tint};
use crate::jsonc::{color_of, xy_of};
use crate::text::{HAlign, Style, VAlign};
use crate::ui::{Ui, id};

#[derive(Default)]
pub struct ChroniclePanel {
    open: bool,
    data: Option<Result<Browser, String>>,
    controls: Controls,
}

#[derive(Default)]
struct Controls {
    filter: Filter,
    expanded: [bool; 3],
    search_focus: bool,
    rule: usize,
    rewards: bool,
    reset_rows: bool,
    reset_groups: bool,
}

impl Controls {
    fn select(&mut self, group: Group, category: Option<String>) {
        let group = (self.filter.kind == Kind::Unique).then_some(group);
        let clear = self.filter.group == group && self.filter.category == category;
        self.filter.group = if clear { None } else { group };
        self.filter.category = if clear { None } else { category };
        self.reset_rows = true;
    }

    fn tab(&mut self, kind: Kind) {
        if self.filter.kind != kind {
            self.filter.kind = kind;
            self.filter.tiers = [false; 3];
            self.filter.group = None;
            self.filter.category = None;
            self.expanded = [false; 3];
            self.reset_groups = true;
            self.reset_rows = true;
        }
    }
}

impl ChroniclePanel {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        if !self.open {
            self.open = true;
            self.controls = Controls {
                reset_rows: true,
                reset_groups: true,
                ..Default::default()
            };
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.controls = Controls::default();
    }

    pub fn text(&mut self, text: &str) {
        if !self.open {
            return;
        }
        for c in text.chars() {
            if c == '\u{1b}' {
                self.close();
                return;
            }
            if !self.controls.search_focus {
                continue;
            }
            let search = &mut self.controls.filter.search;
            match c {
                '\u{8}' => {
                    search.pop();
                }
                '\r' | '\n' => {
                    self.controls.search_focus = false;
                    continue;
                }
                c if !c.is_control() && search.chars().count() < 32 => search.push(c),
                _ => continue,
            }
            self.controls.reset_rows = true;
        }
    }
}

struct Browser {
    entries: Vec<Entry>,
    panel: Tree,
    list: Tree,
    look: Look,
}

impl Browser {
    fn load(a: &crate::assets::Assets) -> Result<Self, String> {
        Ok(Self {
            entries: catalog::load(a)?,
            panel: Tree::load(a, "chroniclepanelhd.json")?,
            list: Tree::load(a, "chroniclebaselistpanelhd.json")?,
            look: Look::from_assets(a),
        })
    }
}

const SCOPE: &str = "chronicle";
const KINDS: [Kind; 3] = [Kind::Unique, Kind::Set, Kind::Runeword];

impl ChroniclePanel {
    pub fn draw(&mut self, ui: &mut Ui<'_>, progress: &Progress, pending: bool, hero_class: u8) -> Option<(Kind, bool)> {
        if !self.open {
            return None;
        }
        let data = self.data.get_or_insert_with(|| {
            let result = Browser::load(ui.assets);
            if let Err(e) = &result {
                ui.assets.missing.borrow_mut().push(format!("Chronicle: {e}"));
            }
            result
        });
        let Ok(b) = data else {
            self.open = false;
            return None;
        };
        let c = &mut self.controls;
        if c.reset_groups && c.reset_rows && ui.st.open_dropdown == Some(id(&[SCOPE, "FilterRules"])) {
            ui.st.open_dropdown = None;
        }
        let shift = if c.rewards {
            b.panel.get("ChroniclePanel")?.num("rewardsOffset")?
        } else {
            0.
        };
        let offset = [shift, 0.];
        ui.consumed = true;
        ui.fill(
            Rect::new(0., 0., ui.w, ui.h),
            color_of(b.panel.get("Background")?.fields.get("color"))?,
        );
        for name in ["BackgroundImage", "Title", "ChronicleBackground"] {
            tree::draw_static(ui, b.panel.get(name)?, offset);
        }
        if tree::button(ui, SCOPE, b.panel.get("CloseButton")?, offset, true) {
            if ui.st.open_dropdown == Some(id(&[SCOPE, "FilterRules"])) {
                ui.st.open_dropdown = None;
            }
            self.close();
            return None;
        }
        let tabs = b.panel.get("ChronicleTabs")?;
        let width = xy_of(tabs.fields.get("tabSize"))[0] * 3. + xy_of(tabs.fields.get("tabPadding"))[0] * 2.;
        if let Some(i) = tree::tabs(
            ui,
            SCOPE,
            tabs,
            [shift + (tabs.size[0] - width) * 0.5, 0.],
            c.filter.kind.index(),
            &[true; 3],
        ) {
            if let Some(kind) = KINDS.get(i) {
                c.tab(*kind);
            }
        }
        let list = &b.list;
        let was_open = c.rewards;
        c.filters(ui, list, offset)?;
        c.categories(ui, b, offset)?;
        c.rows(ui, b, offset, progress)?;
        let (found, total) = model::count(&b.entries, progress, c.filter.kind);
        for name in ["CompletionContainer", "FillBg"] {
            tree::draw_static(ui, list.get(name)?, offset);
        }
        tree::label(ui, list.get("CompletionText")?, offset, &rewards::percent(found, total));
        if found > 0 && total > 0 {
            let bar = list.get("ChronicleCompletionProgressBar")?;
            let at = tree::origin(ui, bar, offset);
            let name = bar.str("filename")?;
            let [w, h] = ui.sheet_px(name);
            let ratio = (found as f32 / total as f32).clamp(0., 1.);
            ui.push_clip(Rect::new(at[0], at[1], w * ratio, h));
            ui.image(name, 0, at, [1.; 4]);
            ui.pop_clip();
        }
        if tree::toggle(ui, SCOPE, list.get("RewardsButton")?, offset, was_open, true) {
            c.rewards = !was_open;
            if ui.st.open_dropdown == Some(id(&[SCOPE, "FilterRules"])) {
                ui.st.open_dropdown = None;
            }
        }
        let key = if was_open {
            "@CloseRewardsButton"
        } else {
            "@ViewRewardsButton"
        };
        tree::label(ui, list.get("RewardsButtonText")?, offset, &ui.assets.text(key));
        if was_open {
            let [x, y] = tree::origin(ui, b.panel.get("BackgroundImage")?, offset);
            let rw = ui.sheet_px("PANEL/Chronicle/Chronicle_RewardsMenu_BG")[0];
            let origin = [(x - rw) / ui.scale, y / ui.scale];
            return rewards::draw(ui, origin, &b.entries, progress, pending, hero_class);
        }
        None
    }
}

fn label(ui: &mut Ui<'_>, text: &str, mut style: Style, r: Rect) {
    let width = ui.text_width(text, &style);
    if width > r.w && r.w > 0. {
        style.size *= r.w / width;
    }
    ui.text(text, &style, r);
}

impl Controls {
    fn filters(&mut self, ui: &mut Ui<'_>, list: &Tree, offset: [f32; 2]) -> Option<()> {
        let bg = list.get("InputBackground")?;
        let r = tree::rect(ui, bg, offset);
        let resp = ui.interact(id(&[SCOPE, "search"]), r, true);
        if ui.input.pressed {
            self.search_focus = resp.hovered;
        }
        ui.growable(
            bg.str("leftCap/filename")?,
            bg.str("filename")?,
            bg.str("rightCap/filename")?,
            u32::from(resp.hovered || self.search_focus),
            r,
            false,
        );
        let input = list.get("SearchInput")?;
        let area = tree::rect(ui, input, offset);
        ui.push_clip(area);
        if self.filter.search.is_empty() && !self.search_focus {
            let hint = &input.fields["hint"];
            let mut style = crate::style::style_of(&hint["style"]);
            style.color[3] = hint["style"]["fontColor"]["a"].as_f64().unwrap_or(255.) as f32 / 255.;
            ui.text(&ui.assets.text(hint["text"].as_str().unwrap_or_default()), &style, area);
        } else {
            let style = input.style("fontStyle");
            let mut value = self.filter.search.clone();
            if self.search_focus {
                value.push('|');
            }
            let w = ui.text_width(&value, &style).max(area.w);
            ui.text(&value, &style, Rect::new(area.right() - w, area.y, w, area.h));
        }
        ui.pop_clip();
        if self.filter.kind != Kind::Runeword {
            let mut dx = 0.;
            let gap = list.get("QualityStack")?.num("padding")?;
            for (i, key) in ["Normal", "Exceptional", "Elite"].iter().enumerate() {
                let check = list.get(&format!("{key}QualityCheck"))?;
                let text = list.get(&format!("{key}QualityText"))?;
                let off = [offset[0] + dx - (check.at[0] - list.nodes[0].at[0]), 0.];
                let value = &mut self.filter.tiers[i];
                let title = ui.assets.text(text.str("text")?);
                let style = text.style("style");
                let w = ui.text_width(&title, &style);
                let mut area = tree::rect(ui, text, off);
                area.w = w;
                if tree::toggle(ui, SCOPE, check, off, *value, true) || ui.interact(id(&[SCOPE, key]), area, true).clicked {
                    *value = !*value;
                    self.reset_rows = true;
                }
                ui.text(&title, &style, area);
                dx += check.size[0] + 3. * gap + list.get("spacer")?.size[0] + w / ui.scale;
            }
        }
        let mut menu = list.get("FilterRules")?.clone();
        let k = menu.fields["rect"]["scale"].as_f64()? as f32;
        menu.anchor = list.nodes[0].anchor;
        menu.at[0] += list.nodes[0].size[0];
        menu.size = menu.size.map(|v| v * k);
        menu.fields["textMargin"]["right"] = serde_json::json!(menu.size[1]);
        let labels: Vec<_> = menu.fields["states"]
            .as_array()?
            .iter()
            .filter_map(|s| s.as_str())
            .map(|s| ui.assets.text(s))
            .collect();
        if tree::dropdown(ui, SCOPE, &menu, offset, &mut self.rule, &labels, true) {
            self.filter.found = match self.rule {
                1 => Some(false),
                2 | 3 => Some(true),
                _ => None,
            };
            self.reset_rows = true;
        }
        Some(())
    }
}

fn child<'a>(tree: &'a Tree, parent: &str, name: &str) -> Option<&'a Node> {
    tree.nodes.get(tree.index_in(tree.index(parent)?, name)?)
}

fn scroll(
    ui: &mut Ui<'_>,
    list: &Tree,
    offset: [f32; 2],
    items: bool,
    count: usize,
    reset: &mut bool,
) -> Option<(Rect, f32, f32)> {
    let (key, view, template, bg, bar) = if items {
        (
            "chronicle/items",
            "ItemScrollViewContainer",
            "ItemSlotTemplate",
            "ItemScrollBarBackground",
            "ItemScrollController",
        )
    } else {
        (
            "chronicle/groups",
            "TabScrollViewContainer",
            "CategoryTabTemplate",
            "TypeScrollBarBackground",
            "TypeScrollController",
        )
    };
    let viewport = list.get(view)?;
    let view = tree::rect(ui, viewport, offset);
    let step = list.get(template)?.size[1];
    let bg = list.get(bg)?;
    let mut at = tree::origin(ui, bg, offset);
    if items {
        // The two right anchors are relative to the list and the scrollbar respectively.
        at[0] = ui.px(list.nodes[0].size[0] + bg.at[0] + offset[0]) + ui.w * 0.5;
    }
    let background = ui.image(bg.str("filename")?, 0, at, [1.; 4]);
    // Ui::scroll paints the thumb even at zero range. Leave the authored track
    // alone when the rows fit, including after a filter or category collapse.
    let height = step * count as f32;
    let fits = height <= viewport.size[1];
    if std::mem::take(reset) || fits {
        ui.st.scroll.remove(&id(&[key]));
    }
    if fits {
        return Some((view, step, 0.));
    }
    let controller = list.get(bar)?;
    let mut parts = crate::frontend::scroll_parts(controller);
    parts.wheel_amount = step;
    parts.button_amount = step;
    let mut track = tree::rect(ui, controller, offset);
    if items {
        track.x = background.right() + ui.px(controller.at[0] - bg.at[0]);
    }
    let dy = ui.scroll(key, &parts, view, ui.px(height), track);
    Some((view, step, dy / ui.scale))
}

impl Controls {
    fn categories(&mut self, ui: &mut Ui<'_>, b: &Browser, offset: [f32; 2]) -> Option<()> {
        let list = &b.list;
        let standalone = self.filter.kind != Kind::Unique;
        let mut seen = std::collections::HashSet::new();
        let mut rows = Vec::new();
        for (i, (group, key)) in [
            (Group::Armor, "@armo"),
            (Group::Weapons, "@weap"),
            (Group::Accessories, "@acce"),
        ]
        .into_iter()
        .enumerate()
        {
            if !standalone {
                rows.push((i, group, None, ui.assets.text(key)));
            }
            if standalone || self.expanded[i] {
                if !standalone {
                    seen.clear();
                }
                for e in &b.entries {
                    if e.key.kind == self.filter.kind && e.group == group {
                        for label in e.categories() {
                            if seen.insert(label) {
                                rows.push((i, group, Some(label), label.to_owned()));
                            }
                        }
                    }
                }
            }
        }
        let (view, step, dy) = scroll(ui, list, offset, false, rows.len(), &mut self.reset_groups)?;
        ui.push_clip(view);
        let skip = if step > 0. { (dy.max(0.) / step) as usize } else { 0 };
        for (j, (i, group, category, title)) in rows.into_iter().enumerate().skip(skip) {
            let off = [offset[0], j as f32 * step - dy];
            let scope = format!("chronicle/group/{group:?}/{category:?}");
            let parent = if standalone {
                "StandaloneCategoryContainerWidget"
            } else if category.is_some() {
                "SubCategoryContainerWidget"
            } else {
                "ParentCategoryContainerWidget"
            };
            let (Some(button), Some(text)) = (child(list, parent, "CategoryButton"), child(list, parent, "CategoryText"))
            else {
                continue;
            };
            let area = tree::rect(ui, button, off);
            if area.y >= view.bottom() {
                break;
            }
            if area.bottom() <= view.y {
                continue;
            }
            if !standalone && category.is_none()
                && let Some(toggle) = list.get("CategoryExpandButton")
                && tree::toggle(ui, &scope, toggle, off, self.expanded[i], true)
            {
                self.expanded[i] = !self.expanded[i];
            }
            let resp = ui.interact(id(&[&scope, "select"]), area, true);
            if resp.clicked {
                self.select(group, category.map(str::to_owned));
                if let Some(s) = button.str("sound") {
                    ui.sounds.push(s.to_owned());
                }
            }
            let active = (standalone || self.filter.group == Some(group)) && self.filter.category.as_deref() == category;
            if let Some(name) = button.str("filename") {
                ui.image(name, u32::from(active || resp.hovered), [area.x, area.y], [1.; 4]);
            }
            label(ui, &title, text.style("style"), tree::rect(ui, text, off));
        }
        ui.pop_clip();
        Some(())
    }

    fn matching<'a>(&self, entries: &'a [Entry], progress: &Progress) -> Vec<&'a Entry> {
        let mut rows = model::matching(entries, progress, &self.filter);
        if self.rule == 3 {
            rows.sort_by_key(|e| std::cmp::Reverse(progress.found.get(&e.key).map(|f| f.minutes)));
        }
        rows
    }

    fn rows(&mut self, ui: &mut Ui<'_>, b: &Browser, offset: [f32; 2], progress: &Progress) -> Option<()> {
        let rows = self.matching(&b.entries, progress);
        let list = &b.list;
        let (view, step, dy) = scroll(ui, list, offset, true, rows.len(), &mut self.reset_rows)?;
        let mut hovered = None;
        ui.push_clip(view);
        let skip = if step > 0. { (dy.max(0.) / step) as usize } else { 0 };
        for (i, e) in rows.into_iter().enumerate().skip(skip) {
            let off = [offset[0], i as f32 * step - dy];
            let found = progress.found.get(&e.key);
            let parent = if found.is_some() {
                "ItemSlotBackground_Unlocked"
            } else {
                "ItemSlotBackground_Locked"
            };
            let Some(bg) = list.get(parent) else { continue };
            let area = tree::rect(ui, bg, off);
            if area.y >= view.bottom() {
                break;
            }
            if area.bottom() <= view.y {
                continue;
            }
            tree::draw_static(ui, bg, off);
            if let Some(container) = child(list, parent, "ItemSpriteContainer") {
                let r = tree::rect(ui, container, off);
                let alpha = child(list, parent, "ItemSprite")
                    .and_then(|n| n.num("transparency"))
                    .unwrap_or(1.);
                if !e.icon.is_empty()
                    && let Some(s) = ui.sheet(&e.icon)
                {
                    let k = (r.w / s.frame_w as f32).min(r.h / s.h as f32);
                    let (w, h) = (k * s.frame_w as f32, k * s.h as f32);
                    let [x, y] = r.center();
                    ui.image_in(&s, 0, Rect::new(x - w * 0.5, y - h * 0.5, w, h), [1., 1., 1., alpha]);
                }
            }
            if let Some(n) = child(list, parent, "ItemSlotText") {
                label(ui, &e.name, n.style("style"), tree::rect(ui, n, off));
            }
            if let Some(f) = found {
                let timestamp = ui
                    .assets
                    .text("@ChronicleEntryFoundTimestampText")
                    .replace("%s", &dates::format(f.minutes));
                let source = ui.assets.text("@ChronicleEntryDroppedBy").replace("%s", &f.source);
                for (name, value) in [("ItemSlotTimestamp", timestamp), ("ItemSlotSpawnerName", source)] {
                    if name == "ItemSlotSpawnerName" && f.source.is_empty() {
                        continue;
                    }
                    if let Some(n) = child(list, parent, name) {
                        label(ui, &value, n.style("style"), tree::rect(ui, n, off));
                    }
                }
            }
            if !ui.pointer_blocked() && view.intersect(&area).contains(ui.input.cursor) {
                hovered = Some((area, e));
            }
        }
        ui.pop_clip();
        if let Some((area, e)) = hovered {
            hover(ui, &b.look, area, e);
        }
        Some(())
    }
}

fn spans(text: &str, initial: Tint) -> Vec<(&str, Tint)> {
    let mut parts = text.split("ÿc");
    let mut result = Vec::new();
    if let Some(first) = parts.next().filter(|s| !s.is_empty()) {
        result.push((first, initial));
    }
    for part in parts {
        let Some(code) = part.chars().next() else { continue };
        let tint = if code == 'U' {
            Tint::Substring
        } else {
            item_tooltip::code_tint(code).unwrap_or(initial)
        };
        let body = &part[code.len_utf8()..];
        if !body.is_empty() {
            result.push((body, tint));
        }
    }
    result
}

fn hover(ui: &mut Ui<'_>, look: &Look, area: Rect, entry: &Entry) {
    let title = if entry.key.kind == Kind::Set {
        Tint::Set
    } else {
        Tint::Unique
    };
    let mut lines = vec![spans(&entry.name, title)];
    if !entry.base.is_empty() {
        lines.push(spans(&entry.base, title));
    }
    for (text, code) in &entry.tooltip {
        let tint = char::from_digit(*code as u32, 10)
            .and_then(item_tooltip::code_tint)
            .unwrap_or(Tint::Default);
        lines.extend(text.lines().map(|line| spans(line, tint)));
    }
    let mut font = look.font.align(HAlign::Left, VAlign::Center);
    let mut pad = look.padding.map(|v| ui.px(v));
    let measure = |style: &Style| {
        lines
            .iter()
            .map(|line| line.iter().map(|(s, _)| ui.text_width(s, style)).sum::<f32>())
            .collect::<Vec<_>>()
    };
    let mut widths = measure(&font);
    let largest = |w: &[f32]| w.iter().copied().fold(0., f32::max);
    let h = ui.line_h(&font) * lines.len() as f32 + pad[1] + pad[3];
    let w = largest(&widths) + pad[0] + pad[2];
    let fit = (ui.w / w).min(ui.h / h).min(1.);
    if fit < 1. {
        font.size *= fit;
        pad = pad.map(|v| v * fit);
        widths = measure(&font);
    }
    let line_h = ui.line_h(&font);
    let mut card = item_tooltip::place(area, largest(&widths), lines.len(), line_h, pad, ui.w, ui.h);
    if card.h > area.y && ui.h - area.bottom() > area.y {
        card.y = area.bottom().min((ui.h - card.h).max(0.));
    }
    std::mem::swap(&mut ui.list, &mut ui.top);
    ui.fill(card, look.background);
    let mut y = card.y + pad[1];
    for (line, width) in lines.into_iter().zip(widths) {
        let mut x = card.center()[0] - width * 0.5;
        for (text, tint) in line {
            let w = ui.text_width(text, &font);
            // The range marker has a separate light-blue run in the Chronicle.
            let color = if tint == Tint::Substring {
                crate::style::color(ui.assets, "FontColorLightBlue")
            } else {
                look.color(tint)
            };
            ui.text(text, &font.color(color), Rect::new(x, y, w, line_h));
            x += w;
        }
        y += line_h;
    }
    std::mem::swap(&mut ui.list, &mut ui.top);
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{Found, Key};

    #[test]
    fn search_requires_focus_and_handles_unicode_and_close() {
        let mut p = ChroniclePanel::default();
        p.open();
        p.text("ignored");
        assert!(p.controls.filter.search.is_empty());
        p.controls.search_focus = true;
        p.text("Écho界\u{8}");
        assert_eq!(p.controls.filter.search, "Écho");
        p.text(&"Q".repeat(90));
        assert_eq!(p.controls.filter.search.chars().count(), 32);
        p.text("\u{1b}");
        assert!(!p.is_open());
        p.open();
        assert!(p.controls.filter.search.is_empty() && !p.controls.search_focus);
    }

    #[test]
    fn newest_is_stable_and_standalone_categories_span_equipment_groups() {
        let mut c = Controls::default();
        c.select(Group::Armor, None);
        c.filter.tiers[2] = true;
        c.tab(Kind::Set);
        assert!(c.filter.group.is_none() && !c.filter.tiers.contains(&true));
        c.select(Group::Armor, Some("A".into()));
        let entries = [Group::Armor, Group::Weapons, Group::Armor, Group::Accessories]
            .into_iter()
            .enumerate()
            .map(|(i, group)| Entry {
                key: Key {
                    kind: Kind::Set,
                    id: i as u32,
                },
                name: i.to_string(),
                group,
                category: "A".into(),
                ..Entry::default()
            })
            .collect::<Vec<_>>();
        let mut p = Progress::default();
        for (e, minutes) in entries.iter().zip([10, 15, 15]) {
            p.found.insert(
                e.key,
                Found {
                    minutes,
                    ..Found::default()
                },
            );
        }
        c.rule = 3;
        c.filter.found = Some(true);
        assert_eq!(
            c.matching(&entries, &p).iter().map(|e| e.key.id).collect::<Vec<_>>(),
            [1, 2, 0]
        );
        c.select(Group::Weapons, Some("A".into()));
        assert!(c.filter.category.is_none());
    }

    #[test]
    fn installed_scroll_keeps_only_the_track_when_rows_fit() {
        use crate::assets::{Assets, GameReader};
        use crate::draw::Tex;
        use crate::text::Fonts;
        use crate::ui::{Input, UiState};

        d2r_assets::gamefiles::require();
        let a = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
        let list = Tree::load(&a, "chroniclebaselistpanelhd.json").unwrap();
        let mut fonts = Fonts::new(&a).unwrap();
        let mut state = UiState::default();
        for (items, key, bg, controller, view, short) in [
            (true, "chronicle/items", "ItemScrollBarBackground", "ItemScrollController", "ItemScrollViewContainer", 1),
            (false, "chronicle/groups", "TypeScrollBarBackground", "TypeScrollController", "TabScrollViewContainer", 3),
        ] {
            let track = a.sheet(list.get(bg).unwrap().str("filename").unwrap()).unwrap();
            let thumb = a.sheet(list.get(controller).unwrap().str("barFilepath").unwrap()).unwrap();
            let mut reset = false;
            let mut exact = list.clone();
            let index = exact.index(view).unwrap();
            let template = if items { "ItemSlotTemplate" } else { "CategoryTabTemplate" };
            exact.nodes[index].size[1] = list.get(template).unwrap().size[1] * 4.;
            for (list, count) in [(&list, 32), (&list, short), (&list, 32), (&list, 0), (&exact, 4), (&exact, 5)] {
                let idle = Input::default();
                let expected = {
                    let ui = Ui::new(&a, &mut fonts, &idle, &mut state, 1920, 1080);
                    tree::rect(&ui, list.get(view).unwrap(), [0.; 2])
                };
                let input = Input { cursor: expected.center(), wheel: -1, ..Input::default() };
                let mut ui = Ui::new(&a, &mut fonts, &input, &mut state, 1920, 1080);
                let (clip, step, dy) = scroll(&mut ui, list, [0.; 2], items, count, &mut reset).unwrap();
                let overflow = matches!(count, 32 | 5);
                let drawn = |sheet: &crate::assets::SheetRef| {
                    ui.list.quads.iter().any(|q| matches!(&q.tex, Tex::Sheet(s) if std::sync::Arc::ptr_eq(s, sheet)))
                };
                assert_eq!(clip, expected);
                assert!(drawn(&track));
                assert_eq!(drawn(&thumb), overflow);
                assert_eq!(dy, if overflow { step } else { 0. });
                assert_eq!(ui.st.scroll.get(&id(&[key])).copied().unwrap_or_default(), ui.px(dy));
            }
        }
    }

    #[test]
    fn installed_open_panel_redraws_last_discovery() {
        use crate::assets::{Assets, GameReader};
        use crate::draw::{Quad, Tex};
        use crate::text::Fonts;
        use crate::ui::{Input, UiState};

        fn glyphs(quads: &[Quad]) -> Vec<[[f32; 4]; 3]> {
            quads.iter().filter(|q| matches!(&q.tex, Tex::Glyphs))
                .map(|q| [q.src, q.dst, q.tint]).collect()
        }

        d2r_assets::gamefiles::require();
        let a = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
        let mut fonts = Fonts::new(&a).unwrap();
        let mut state = UiState::default();
        let input = Input::default();
        let mut panel = ChroniclePanel::default();
        panel.open();
        let browser = Browser::load(&a).unwrap();
        let mut before = Progress::default();
        let rows = panel.controls.matching(&browser.entries, &before);
        let first = rows[0].key;
        for row in rows.iter().skip(1) {
            before.found.insert(row.key, Found::default());
        }
        let discovery = Found { minutes: 29_500_000, source: catalog::source_name(3060).unwrap() };
        let mut after = before.clone();
        after.found.insert(first, discovery.clone());
        panel.data = Some(Ok(browser));

        for (progress, visible, percent) in [(&before, false, "99%"), (&after, true, "100%")] {
            let mut ui = Ui::new(&a, &mut fonts, &input, &mut state, 1920, 1080);
            assert_eq!(panel.draw(&mut ui, progress, false, 0), None);
            assert!(panel.is_open());
            let actual = glyphs(&ui.list.quads);
            let list = &panel.data.as_ref().unwrap().as_ref().unwrap().list;
            // Compare positioned glyphs so another row with the same text cannot satisfy the check.
            let check = |ui: &mut Ui<'_>, name: &str, present: bool| {
                let expected = glyphs(&ui.list.quads);
                assert!(!expected.is_empty(), "{name}");
                assert_eq!(actual.windows(expected.len()).any(|w| w == expected.as_slice()), present, "{name}");
                ui.list.quads.clear();
            };
            ui.list.quads.clear();
            tree::label(&mut ui, list.get("CompletionText").unwrap(), [0.; 2], percent);
            check(&mut ui, "CompletionText", true);
            let view = tree::rect(&ui, list.get("ItemScrollViewContainer").unwrap(), [0.; 2]);
            ui.push_clip(view);
            let time = a.text("@ChronicleEntryFoundTimestampText").replace("%s", &dates::format(discovery.minutes));
            let source = a.text("@ChronicleEntryDroppedBy").replace("%s", &discovery.source);
            for (name, value) in [("ItemSlotTimestamp", time), ("ItemSlotSpawnerName", source)] {
                let node = child(list, "ItemSlotBackground_Unlocked", name).unwrap();
                let rect = tree::rect(&ui, node, [0.; 2]);
                label(&mut ui, &value, node.style("style"), rect);
                check(&mut ui, name, visible);
            }
            ui.pop_clip();
        }
    }

    #[test]
    fn installed_95032_three_discoveries_keep_their_row_labels() {
        use crate::assets::{Assets, GameReader};
        use crate::draw::{Quad, Tex};
        use crate::text::Fonts;
        use crate::ui::{Input, UiState};

        fn glyphs(quads: &[Quad], area: Rect) -> Vec<[[f32; 4]; 3]> {
            quads.iter().filter_map(|q| {
                let [x, y, w, h] = q.dst;
                (matches!(&q.tex, Tex::Glyphs) && area.contains([x + w * 0.5, y + h * 0.5]))
                    .then_some([q.src, q.dst, q.tint])
            }).collect()
        }

        d2r_assets::gamefiles::require();
        let a = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
        let mut fonts = Fonts::new(&a).unwrap();
        let mut state = UiState::default();
        let input = Input::default();
        let mut panel = ChroniclePanel::default();
        panel.open();
        let browser = Browser::load(&a).unwrap();
        let step = browser.list.get("ItemSlotTemplate").unwrap().size[1];
        // Zero-based rows in each unfiltered English tab, independent of TXT and string IDs.
        let cases = [
            (Kind::Unique, 120, 215usize, "Nagelring", 27774),
            (Kind::Set, 29, 26, "Cathan's Seal", 27774),
            (Kind::Runeword, 20638, 82, "Stealth", 0),
        ];
        let minutes = 29_953_453;
        let mut progress = Progress::default();
        for (kind, id, _, _, source_id) in cases {
            let source = catalog::source_name(source_id).unwrap_or_default();
            assert_eq!(source, if kind == Kind::Runeword { "" } else { "???" });
            progress.found.insert(Key { kind, id }, Found { minutes, source });
        }
        assert_eq!(progress.found.len(), 3);
        panel.data = Some(Ok(browser));
        for (kind, item_id, index, name, _) in cases {
            panel.controls.tab(kind);
            let browser = panel.data.as_ref().unwrap().as_ref().unwrap();
            let rows = panel.controls.matching(&browser.entries, &progress);
            assert_eq!(rows[index].key, Key { kind, id: item_id });
            assert_eq!(rows[index].name, name);
            assert_eq!(model::count(&browser.entries, &progress, kind), (1, rows.len()));

            // Keep a locked row above the discovery to catch first-row-only rendering.
            panel.controls.reset_rows = false;
            let mut ui = Ui::new(&a, &mut fonts, &input, &mut state, 1920, 1080);
            let scroll = ui.px((index - 1) as f32 * step);
            ui.st.scroll.insert(id(&["chronicle/items"]), scroll);
            assert_eq!(panel.draw(&mut ui, &progress, false, 0), None);
            assert!(panel.is_open());
            let actual = std::mem::take(&mut ui.list.quads);
            let list = &panel.data.as_ref().unwrap().as_ref().unwrap().list;
            let time = format!("First Found: {}", dates::format(minutes));
            let source = if kind == Kind::Runeword { "" } else { "Dropped By: ???" };
            for (field, value) in [
                ("ItemSlotText", name),
                ("ItemSlotTimestamp", time.as_str()),
                ("ItemSlotSpawnerName", source),
            ] {
                let node = child(list, "ItemSlotBackground_Unlocked", field).unwrap();
                let area = tree::rect(&ui, node, [0., step]);
                let drawn = glyphs(&actual, area);
                if value.is_empty() {
                    assert!(drawn.is_empty(), "{name} has no drop source");
                    continue;
                }
                ui.list.quads.clear();
                label(&mut ui, value, node.style("style"), area);
                let expected = glyphs(&ui.list.quads, area);
                assert!(!expected.is_empty(), "{name} {field}");
                assert_eq!(drawn, expected, "{name} {field}");
            }
        }
    }

    #[test]
    fn installed_95032_stealth_uses_tal_fallback_in_both_row_states() {
        use crate::assets::{Assets, GameReader, sprite_path};
        use crate::draw::Tex;
        use crate::text::Fonts;
        use crate::ui::{Input, UiState};

        // Guard the current inventory fallback, without assuming any atlas cell order.
        d2r_assets::gamefiles::require();
        let assets = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
        let tal = assets.sheet("items/misc/rune/tal_rune").expect("Tal inventory sheet");
        let atlas = sprite_path("PANEL/Chronicle/Chronicle_Runes");
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let input = Input::default();
        let mut panel = ChroniclePanel::default();
        panel.open();
        panel.controls.tab(Kind::Runeword);
        panel.controls.filter.search = "Stealth".into();
        let key = Key { kind: Kind::Runeword, id: 20638 };
        let mut progress = Progress::default();

        for parent in ["ItemSlotBackground_Locked", "ItemSlotBackground_Unlocked"] {
            let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
            assert_eq!(panel.draw(&mut ui, &progress, false, 7), None);
            assert!(panel.is_open());
            let browser = panel.data.as_ref().unwrap().as_ref().unwrap();
            let rows = panel.controls.matching(&browser.entries, &progress);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].key, key);
            let slot = child(&browser.list, parent, "ItemSpriteContainer").unwrap();
            let area = tree::rect(&ui, slot, [0.; 2]);
            let alpha = child(&browser.list, parent, "ItemSprite").unwrap().num("transparency").unwrap_or(1.);
            let mut hits = 0;
            for q in &ui.list.quads {
                let Tex::Sheet(sheet) = &q.tex else { continue };
                assert_ne!(sheet.name, atlas, "{parent}: full atlas submitted");
                if !std::sync::Arc::ptr_eq(sheet, &tal) { continue; }
                let [x, y, w, h] = q.dst;
                let dst = Rect::new(x, y, w, h);
                assert_eq!(dst.center(), area.center(), "{parent}");
                assert_eq!(dst.intersect(&area), dst);
                assert_eq!(q.tint[3], alpha);
                let frame = tal.frame_rect(0).map(|v| v as f32);
                assert!(q.src.iter().zip(frame).all(|(a, b)| (*a - b).abs() < 0.001));
                hits += 1;
            }
            assert_eq!(hits, 1, "{parent}: expected one Tal inventory icon");
            progress.found.insert(key, Found::default());
        }
    }

    #[test]
    fn installed_browser_routes_clicks_wheel_and_hover() {
        use crate::assets::{Assets, GameReader};
        use crate::text::Fonts;
        use crate::ui::{Input, UiState};

        d2r_assets::gamefiles::require();
        let a = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
        let mut fonts = Fonts::new(&a).unwrap();
        let mut state = UiState::default();
        let mut p = ChroniclePanel::default();
        p.open();
        let progress = Progress::default();
        // Exercise the real category rows independently of the item scrollbar,
        // which uses the same thumb sheet on the opposite side of the panel.
        {
            use crate::draw::Tex;
            let list = Tree::load(&a, "chroniclebaselistpanelhd.json").unwrap();
            let sheet = |name: &str, field: &str| a.sheet(list.get(name).unwrap().str(field).unwrap()).unwrap();
            let track = sheet("TypeScrollBarBackground", "filename");
            let thumb = sheet("TypeScrollController", "barFilepath");
            let child_button = child(&list, "SubCategoryContainerWidget", "CategoryButton").unwrap();
            let row = a.sheet(child_button.str("filename").unwrap()).unwrap();
            let idle = Input::default();
            let (view, bar, toggle, step) = {
                let ui = Ui::new(&a, &mut fonts, &idle, &mut state, 1920, 1080);
                let rect = |name| tree::rect(&ui, list.get(name).unwrap(), [0.; 2]);
                (
                    rect("TabScrollViewContainer"),
                    rect("TypeScrollBarBackground"),
                    rect("CategoryExpandButton").center(),
                    rect("CategoryTabTemplate").h,
                )
            };
            let mut categories = |panel: &mut ChroniclePanel, cursor, wheel: i32| {
                let input = Input { cursor, wheel, pressed: wheel == 0, released: wheel == 0, ..Input::default() };
                let mut ui = Ui::new(&a, &mut fonts, &input, &mut state, 1920, 1080);
                assert_eq!(panel.draw(&mut ui, &progress, false, 0), None);
                let mut track_visible = false;
                let mut thumb_y = None;
                let mut clipped = false;
                for quad in &ui.list.quads {
                    let Tex::Sheet(s) = &quad.tex else { continue };
                    let [x, y, w, h] = quad.dst;
                    let dst = Rect::new(x, y, w, h);
                    if std::sync::Arc::ptr_eq(s, &track) {
                        track_visible = true;
                    } else if std::sync::Arc::ptr_eq(s, &thumb) && bar.contains(dst.center()) {
                        thumb_y = Some(y);
                    } else if std::sync::Arc::ptr_eq(s, &row) {
                        assert_eq!(dst.intersect(&view), dst, "category outside viewport");
                        clipped |= dst.bottom() == view.bottom() && h < ui.px(row.h as f32);
                    }
                }
                assert!(track_visible);
                let dy = ui.st.scroll.get(&id(&["chronicle/groups"])).copied().unwrap_or_default();
                assert_eq!(ui.st.scroll.get(&id(&["chronicle/items"])).copied().unwrap_or_default(), 0.);
                (dy, thumb_y, clipped)
            };
            assert_eq!(categories(&mut p, view.center(), -1), (0., None, false));
            categories(&mut p, toggle, 0);
            assert!(p.controls.expanded[0]);
            let (dy, top, clipped) = categories(&mut p, view.center(), 1);
            assert_eq!(dy, 0.);
            assert!(clipped, "last visible subcategory should be cut at the viewport bottom");
            let (dy, moved, _) = categories(&mut p, view.center(), -1);
            assert_eq!(dy, step);
            assert!(moved.unwrap() > top.unwrap());

            // The first child takes its parent's position after scrolling one row.
            let first = [view.center()[0], view.y + step * 0.5];
            categories(&mut p, [first[0], view.bottom() + 1.], 0);
            assert_eq!(p.controls.filter.group, None, "clipped area accepted a click");
            categories(&mut p, first, 0);
            assert_eq!(p.controls.filter.group, Some(Group::Armor));
            assert!(p.controls.filter.category.is_some());
            categories(&mut p, first, 0);
            assert_eq!(p.controls.filter.category, None);
            assert_eq!(categories(&mut p, view.center(), 1).0, 0.);
            categories(&mut p, toggle, 0);
            assert!(!p.controls.expanded[0]);
            assert_eq!(categories(&mut p, view.center(), -1), (0., None, false));
        }

        let mut frame = |p: &mut ChroniclePanel, x: f32, y: f32, wheel: i32| {
            let input = Input {
                cursor: [x, y],
                pressed: wheel == 0,
                released: wheel == 0,
                wheel,
                ..Default::default()
            };
            let mut ui = Ui::new(&a, &mut fonts, &input, &mut state, 1920, 1080);
            assert_eq!(p.draw(&mut ui, &progress, false, 0), None);
            assert!(ui.consumed);
            (
                !ui.top.quads.is_empty(),
                ui.st.scroll.get(&id(&["chronicle/items"])).copied().unwrap_or_default(),
                ui.st.open_dropdown,
            )
        };
        let (hovered, scroll, _) = frame(&mut p, 1000., 285., -1);
        assert!(hovered && scroll > 0.);
        frame(&mut p, 545., 215., 0);
        assert!(p.controls.filter.tiers[0]);
        frame(&mut p, 615., 260., 0);
        assert_eq!(p.controls.filter.group, Some(Group::Armor));
        frame(&mut p, 570., 260., 0);
        assert!(p.controls.expanded[0]);
        frame(&mut p, 1300., 215., 0);
        frame(&mut p, 1300., 280., 0);
        assert_eq!(p.controls.filter.found, Some(false));
        frame(&mut p, 1278., 166., 0);
        p.text("query");
        assert_eq!(p.controls.filter.search, "query");
        assert_eq!(frame(&mut p, 960., 171., 0).1, 0.);
        assert_eq!(p.controls.filter.kind, Kind::Set);
        frame(&mut p, 1094., 171., 0);
        assert_eq!(p.controls.filter.kind, Kind::Runeword);
        frame(&mut p, 640., 800., 0);
        assert!(p.controls.rewards);
        // Opening FilterRules then toggling Rewards must dismiss the dropdown cleanly.
        assert_eq!(frame(&mut p, 1525., 215., 0).2, Some(id(&[SCOPE, "FilterRules"])));
        frame(&mut p, 865., 800., 0);
        assert!(!p.controls.rewards);
        assert_eq!(state.open_dropdown, None);
    }

    #[test]
    fn ranges_have_no_visible_control_bytes() {
        assert_eq!(
            spans("+ÿcU(10-20)ÿc3% bonus", Tint::Magic),
            [("+", Tint::Magic), ("(10-20)", Tint::Substring), ("% bonus", Tint::Magic)]
        );
    }
}
