use super::{drop_look, f, fit, id, pick_dropdown_details, st, stat_selectors, tooltip, EliteAppearanceChoice, Pick, Rect, Ui};
use crate::text::{HAlign, VAlign};
use d2r_bestiary::modifiers::{profile, ModifierId, ModifierProfile, Rank, MAX_MODIFIER_SLOTS};
use d2r_bestiary::{Info, Tables};

const RANKS: [Rank; 3] = [Rank::Normal, Rank::Champion, Rank::Unique];
const SLOT_NAMES: [&str; MAX_MODIFIER_SLOTS] = ["Modifier 1", "Modifier 2", "Modifier 3", "Modifier 4", "Modifier 5"];
const SLOT_IDS: [&str; MAX_MODIFIER_SLOTS] = ["bestiary/modifier-1", "bestiary/modifier-2", "bestiary/modifier-3", "bestiary/modifier-4", "bestiary/modifier-5"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Options {
    pub rank: Rank,
    pub slots: [Option<ModifierId>; MAX_MODIFIER_SLOTS],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Coloring {
    #[default]
    Hidden,
    Difficulty,
    Swatches,
}

#[derive(Default)]
pub(super) struct Controls {
    scope: Option<(usize, usize)>,
    profile: Option<ModifierProfile>,
    pub coloring: Coloring,
    visual_scope: Option<(usize, usize)>,
    pub visual_difficulty: usize,
    pub visual_rank: Rank,
    pub ghostly: bool,
    ghostly_available: bool,
    visual_allowed: [bool; 3],
    menus: [Option<(Options, SlotMenu)>; MAX_MODIFIER_SLOTS],
    pub options: Options,
    appearances: Appearances,
}

#[derive(Default)]
struct Appearances {
    choices: Vec<EliteAppearanceChoice>,
    default_selector: Option<u8>,
    selected: Option<u8>,
    resolved: Option<u8>,
}

impl Controls {
    pub fn refresh(&mut self, tables: &Tables, info: &Info, entry: usize, difficulty: usize) -> bool {
        let stats_changed = self.scope != Some((entry, difficulty));
        if stats_changed {
            let model = profile(tables, &info.entry, difficulty);
            if self.scope.is_none_or(|(previous, _)| previous != entry) {
                self.options = Options { rank: model.default_rank, ..Options::default() };
            }
            normalize(&model, &mut self.options);
            self.menus = Default::default();
            self.profile = Some(model);
            self.scope = Some((entry, difficulty));
        }
        let visual_scope = (entry, self.visual_difficulty);
        if self.visual_scope != Some(visual_scope) {
            let other = (self.visual_difficulty != difficulty).then(|| profile(tables, &info.entry, self.visual_difficulty));
            let model = other.as_ref().or(self.profile.as_ref()).expect("stats profile initialized above");
            let same_entry = self.visual_scope.is_some_and(|(previous, _)| previous == entry);
            let previous_rank = self.visual_rank;
            self.visual_rank = if same_entry { model.resolve(previous_rank, &[]).rank } else { model.default_rank };
            self.visual_allowed = allowed_ranks(model);
            self.ghostly_available = model.allow_champion && model.candidates(Rank::Champion, &[]).iter()
                .any(|c| c.modifier.id == ModifierId::GHOSTLY && c.unavailable.is_none());
            self.ghostly &= same_entry && self.visual_rank == Rank::Champion && self.ghostly_available;
            let selected = self.appearances.selected.filter(|_| same_entry && previous_rank == self.visual_rank);
            self.appearances = Appearances { selected, ..Appearances::default() };
            self.coloring = if info.entry.npc {
                Coloring::Hidden
            } else {
                match d2r_bestiary::palette::difficulty_coloring(tables, &info.entry, self.visual_rank) {
                    Some(true) => Coloring::Difficulty,
                    None if model.allow_champion || model.allow_unique => Coloring::Swatches,
                    _ => Coloring::Hidden,
                }
            };
            self.visual_scope = Some(visual_scope);
        }
        stats_changed
    }

    pub fn height(&self, ui: &Ui) -> f32 {
        self.stats_height(ui, false)
    }

    pub fn stats_height(&self, ui: &Ui, coloring_on_rail: bool) -> f32 {
        self.profile.as_ref().map_or(0., |profile| {
            if coloring_on_rail && self.options.rank == Rank::Normal {
                return if model_has_rank_choice(profile) { ui.px(58.) } else { 0. };
            }
            if coloring_on_rail && self.options.rank == Rank::Champion { return ui.px(116.); }
            let base = if profile.fixed.is_empty() { 168. } else { 220. };
            let appearance = if coloring_on_rail || self.appearances.choices.is_empty() { 0. } else { 58. };
            ui.px(base + appearance)
        })
    }

    pub fn set_appearances(&mut self, choices: &[EliteAppearanceChoice], default_selector: Option<u8>) {
        if choices.is_empty() || default_selector.is_none() || self.visual_rank == Rank::Normal {
            self.appearances.choices.clear();
            self.appearances.default_selector = None;
            self.appearances.selected = None;
            return;
        }
        if self.appearances.choices != choices {
            self.appearances.choices = choices.to_vec();
            self.appearances.selected = self.appearances.selected.filter(|&selector| {
                choices.iter().any(|choice| choice.selector == selector)
            });
        }
        self.appearances.default_selector = default_selector;
    }

    pub fn selected_appearance(&self) -> Option<u8> {
        self.appearances.selected.filter(|selector| self.appearances.choices.iter().any(|choice| choice.selector == *selector))
    }

    pub fn set_resolved_palette(&mut self, selector: Option<u8>) {
        self.appearances.resolved = selector;
    }

    pub fn draw_coloring(&mut self, ui: &mut Ui, [heading, rank, subtype, row]: [Rect; 4],
        named: bool) {
        if self.visual_scope.is_none() { return; }
        let mut parts = stat_selectors(ui, &f(ui, "DifficultyPlayers"));
        let style = st(&f(ui, "AnimTitle"), "style").align(HAlign::Left, VAlign::Center);
        // The carousel arrows have eight layout units of vertical inset at the bottom.
        // Align their visible edge with the ordinary palette readout.
        let (heading, row) = if self.coloring == Coloring::Difficulty {
            let lower = |r: Rect| Rect { y: r.y + ui.px(8.), ..r };
            (lower(subtype), lower(row))
        } else {
            (heading, row)
        };
        let header = st(&f(ui, "InfoText"), "headStyle").align(HAlign::Left, VAlign::Center);
        ui.text("Coloring", &header, heading);
        if let Some(divider) = ui.sheet(r"PauseMenu\Divider") {
            let h = heading.w * divider.h as f32 / divider.frame_w as f32;
            ui.image_in(&divider, 0, Rect::new(heading.x, heading.bottom() - h, heading.w, h), [1.; 4]);
        }

        let label_w = ui.text_width("Champion type", &style).min(rank.w * 0.43);
        let gap = ui.px(12.);
        let value = |row: Rect| Rect::new(row.x + label_w + gap, row.y, row.w - label_w - gap, row.h);
        let arrows = ui.sheet_px(&parts.left)[0] + ui.sheet_px(&parts.right)[0];
        let value_w = value(row).w - arrows;
        let unlocked = ui.st.open_dropdown.is_none();
        if self.coloring == Coloring::Difficulty {
            let labels = super::difficulty_labels(ui);
            for label in &labels {
                parts.style = super::rail_text_style(ui, label, parts.style, value_w);
            }
            ui.text("Difficulty", &super::rail_text_style(ui, "Difficulty", style, label_w), row);
            ui.selector("bestiary/rail-difficulty", &parts, value(row), &mut self.visual_difficulty, &labels, false, unlocked);
            return;
        }

        let row_style = super::rail_text_style(ui, "Monster type", style, label_w);
        ui.text("Monster type", &row_style, rank);
        parts.style = super::rail_text_style(ui, "Super Unique", parts.style, value_w);
        if !named && self.visual_allowed[0] && (self.visual_allowed[1] || self.visual_allowed[2]) {
            if rank_picker(ui, "bestiary/rail-rank", &parts, value(rank), self.visual_allowed, &mut self.visual_rank) {
                self.ghostly = false;
                let selected = self.appearances.selected.filter(|_| self.visual_rank != Rank::Normal);
                self.appearances = Appearances { selected, ..Appearances::default() };
            }
        } else {
            let label = if named { "Super Unique" } else if self.visual_rank == Rank::Unique { "Unique" } else { "Normal" };
            ui.selector("bestiary/rail-rank", &parts, value(rank), &mut 0, &[label.into()], false, false);
        }
        let available = self.visual_rank == Rank::Champion && self.ghostly_available;
        let side = ui.px(70. * super::CHECKBOX_SCALE);
        let check = Rect::new(value(subtype).center()[0] - side * 0.5, subtype.y, side, subtype.h);
        let label = Rect::new(subtype.x, subtype.y, label_w, subtype.h);
        let enabled = unlocked && available;
        ui.scaled_checkbox("bestiary/rail-ghostly", super::swatches::FRAME_SHEET, check,
            &mut self.ghostly, enabled, None, super::CHECKBOX_SCALE);
        if ui.interact(id(&["bestiary/rail-ghostly-label"]), label, enabled).clicked {
            self.ghostly = !self.ghostly;
        }
        let mut ghost_style = row_style;
        if !available { ghost_style.color = crate::style::color(ui.assets, "FontColorLightGray"); }
        ui.text("Ghostly", &ghost_style, label);

        let current = self.selected_appearance().or(self.appearances.default_selector);
        let choices = &self.appearances.choices;
        let (picked, hover) = super::swatches::draw(ui, row, choices, current, unlocked);
        let choice = choices.iter().find(|c| Some(c.selector) == hover.or(picked).or(current));
        let name = match choice.map(|c| c.selector) {
            Some(2) => "Palette Default".to_owned(),
            Some(n) => format!("Palette {n}"),
            None => self.appearances.resolved.map_or_else(|| "Palette".to_owned(), |n| format!("Palette {n}")),
        };
        let title = Rect::new(row.x, row.y, row.w, super::swatches::cell(row, 0).y - row.y - ui.px(16.));
        let mut caption = row_style;
        if let Some(choice) = choice {
            let odds = super::swatches::roll_chance(choice.roll_weight);
            let width = ui.text_width(&name, &caption) + ui.text_width(&odds, &caption);
            let available = title.w - ui.px(20.);
            if width > available {
                // Tighten the advances of the two labels equally, keeping the glyph size.
                caption.kerning *= available / width;
            }
            ui.text(&odds, &caption.align(HAlign::Right, VAlign::Center), title);
        }
        ui.text(&name, &caption, title);
        if let Some(selector) = picked { self.appearances.selected = Some(selector); }
    }

    pub fn draw(&mut self, ui: &mut Ui, region: Rect) {
        self.draw_stats(ui, region, false);
    }

    pub fn draw_stats(&mut self, ui: &mut Ui, region: Rect, coloring_on_rail: bool) {
        let Some(model) = &self.profile else { return };
        if coloring_on_rail && self.options.rank == Rank::Normal && !model_has_rank_choice(model) { return; }
        let parts = stat_selectors(ui, &f(ui, "DifficultyPlayers"));
        let (title_rect, rank_rect, slots) = rects(ui, region, &parts);
        let field = f(ui, "InfoText");
        let style = st(&field, "headStyle");
        ui.text("Monster type", &style, title_rect);
        if rank_picker(ui, "bestiary/rank", &parts, rank_rect, allowed_ranks(model), &mut self.options.rank) {
            self.options.slots.fill(None);
            normalize(model, &mut self.options);
        }
        if hovered(ui, rank_rect) {
            let explanation = match self.options.rank {
                Rank::Normal if !model.allow_champion && !model.allow_unique => "This entry has no configurable rank. Its authored monster stats are shown.",
                Rank::Normal => "Normal rank has no rolled modifiers. Use the arrows to choose a different eligible rank.",
                Rank::Champion => "Choose one champion type. Changing the rank clears rolled modifiers.",
                Rank::Unique => "Choose from the eligible unique modifiers. Locked traits are authored for this monster.",
            };
            tooltip(ui, rank_rect, explanation, &field, 900.);
        }

        let look = drop_look(ui, &f(ui, "FilterDropdown"));
        let gap = ui.px(12.);
        let budget = model.roll_budget(self.options.rank);
        for (i, (wid, slot)) in SLOT_IDS.into_iter().zip(slots).enumerate() {
            if i < budget {
                let slot = if coloring_on_rail && self.options.rank == Rank::Champion {
                    ui.text("Champion type", &st(&field, "style"), slot);
                    slots[1]
                } else { slot };
                let menu = SlotMenu::cached(&mut self.menus[i], model, self.options, i);
                let mut index = menu.index;
                let result = pick_dropdown_details(ui, wid, &look, slot, &mut index, &menu.picks, &menu.tips);
                if let Some(picked) = result.picked {
                    self.options.slots[i] = menu.ids[picked];
                    normalize(model, &mut self.options);
                }
            } else if !coloring_on_rail || self.options.rank == Rank::Unique {
                let description = match self.options.rank {
                    Rank::Normal => "Normal rank has no rolled modifiers.",
                    Rank::Champion => "A champion has one champion type.",
                    Rank::Unique => "This slot is outside the monster’s roll budget for the selected difficulty.",
                };
                disabled(ui, &look, slot, "Unavailable", description);
            }
        }
        for (i, fixed) in model.fixed.iter().enumerate() {
            let slot = Rect::new(slots[0].x + (slots[0].w + gap) * i as f32, slots[3].bottom() + gap, slots[0].w, slots[0].h);
            disabled(ui, &look, slot, &format!("{} (locked)", fixed.label), &fixed.tip);
        }
        if !coloring_on_rail && !self.appearances.choices.is_empty() {
            let y = slots[3].bottom() + gap + if model.fixed.is_empty() { 0. } else { slots[0].h + gap };
            draw_appearance(ui, &parts, &mut self.appearances, Rect::new(region.x, y, region.w, title_rect.h), &field);
        }
    }
}

fn model_has_rank_choice(model: &ModifierProfile) -> bool {
    model.default_rank == Rank::Normal && (model.allow_champion || model.allow_unique)
}

struct SlotMenu {
    picks: Vec<Pick>,
    tips: Vec<String>,
    ids: Vec<Option<ModifierId>>,
    index: usize,
}

impl SlotMenu {
    fn cached<'a>(cache: &'a mut Option<(Options, Self)>, model: &ModifierProfile, options: Options, slot: usize) -> &'a Self {
        if cache.as_ref().is_some_and(|(key, _)| *key != options) {
            *cache = None;
        }
        &cache.get_or_insert_with(|| (options, Self::new(model, &options, slot))).1
    }

    fn new(model: &ModifierProfile, options: &Options, slot: usize) -> Self {
        let occupied: Vec<_> = options.slots.iter().enumerate().filter(|(j, _)| *j != slot)
            .filter_map(|(_, &id)| id).collect();
        let mut menu = Self { picks: Vec::new(), tips: Vec::new(), ids: Vec::new(), index: 0 };
        if options.rank != Rank::Champion {
            menu.picks.push(Pick::item(SLOT_NAMES[slot].into(), "none".into()));
            menu.tips.push("Empty slot. Pick a modifier or select this entry to clear the slot.".into());
            menu.ids.push(None);
        }
        for candidate in model.candidates(options.rank, &occupied) {
            let modifier = candidate.modifier;
            let (pick, tip) = match candidate.unavailable {
                Some(reason) => (Pick::divider(&modifier.label), format!("{reason}\n\n{}", modifier.tip)),
                None => (Pick::item(modifier.label, modifier.id.0.to_string()), modifier.tip),
            };
            menu.picks.push(pick);
            menu.tips.push(tip);
            menu.ids.push(Some(modifier.id));
        }
        menu.index = menu.ids.iter().position(|id| *id == options.slots[slot]).unwrap_or(0);
        menu
    }
}

fn allowed_ranks(model: &ModifierProfile) -> [bool; 3] {
    [model.default_rank == Rank::Normal, model.allow_champion, model.allow_unique]
}

fn rank_picker(ui: &mut Ui, key: &str, parts: &crate::ui::SelectorParts, area: Rect, allowed: [bool; 3],
    rank: &mut Rank) -> bool {
    let labels = ["Normal", "Champion", "Unique"].map(str::to_owned);
    let mut index = RANKS.iter().position(|candidate| candidate == rank).unwrap_or(0);
    if ui.carousel(key, parts, area, &mut index, &labels, &allowed, false, ui.st.open_dropdown.is_none()) {
        *rank = RANKS[index];
        return true;
    }
    false
}

impl Appearances {
    fn labels(&self) -> Vec<String> {
        let mut labels: Vec<_> = self.choices.iter().map(|choice| choice.label.clone()).collect();
        // The renderer can deduplicate the rolled selector against another look.
        if !self.choices.iter().any(|c| Some(c.selector) == self.default_selector) {
            labels.push("Encounter default".into());
        }
        labels
    }

    fn picker(&mut self, ui: &mut Ui, key: &str, parts: &crate::ui::SelectorParts, area: Rect, labels: &[String]) {
        let selector = self.selected.or(self.default_selector);
        let mut index = self.choices.iter().position(|c| Some(c.selector) == selector).unwrap_or(self.choices.len());
        if ui.carousel(key, parts, area, &mut index, labels, &vec![true; labels.len()], true, ui.st.open_dropdown.is_none()) {
            self.selected = self.choices.get(index).map(|c| c.selector);
        }
    }
}

fn draw_appearance(ui: &mut Ui, parts: &crate::ui::SelectorParts, appearances: &mut Appearances, row: Rect, field: &serde_json::Value) {
    let labels = appearances.labels();
    let (title, picker) = appearance_rects(ui, parts, row, &labels);
    ui.text("Elite appearance", &st(field, "headStyle"), title);
    appearances.picker(ui, "bestiary/elite-appearance", parts, picker, &labels);
    if hovered(ui, picker) {
        tooltip(ui, picker, "Cycle the authored looks available for this encounter. This choice affects the preview appearance.", field, 900.);
    }
}

pub(super) fn appearance_rects(ui: &Ui, parts: &crate::ui::SelectorParts, row: Rect, labels: &[String]) -> (Rect, Rect) {
    let style = st(&f(ui, "InfoText"), "headStyle");
    let label_width = ui.text_width("Elite appearance", &style) + ui.px(26.);
    let title = Rect::new(row.x, row.y, label_width, row.h);
    let width = labels.iter().map(|label| ui.text_width(label, &parts.style)).fold(0., f32::max)
        + ui.sheet_px(&parts.left)[0] + ui.sheet_px(&parts.right)[0] + ui.px(24.);
    (title, Rect::new(title.right(), row.y, width.min((row.w - label_width).max(0.)), row.h))
}

pub(super) fn rects(ui: &Ui, region: Rect, parts: &crate::ui::SelectorParts) -> (Rect, Rect, [Rect; MAX_MODIFIER_SLOTS]) {
    let title_style = st(&f(ui, "InfoText"), "headStyle");
    let title_width = ui.text_width("Monster type", &title_style) + ui.px(26.);
    let row = Rect::new(region.x, region.y, title_width, ui.px(46.));
    let w = ui.text_width("Champion", &parts.style) + ui.sheet_px(&parts.left)[0] + ui.sheet_px(&parts.right)[0] + ui.px(24.);
    let rank = Rect::new(row.right(), row.y, w, row.h);
    let gap = ui.px(12.);
    let width = (region.w - 2. * gap) / 3.;
    let slots = std::array::from_fn(|i| Rect::new(region.x + (width + gap) * (i % 3) as f32,
        row.bottom() + gap + (gap + row.h) * (i / 3) as f32, width, row.h));
    (row, rank, slots)
}

pub(super) fn dropdown_open(ui: &Ui) -> bool {
    ui.st.open_dropdown.is_some_and(|open| SLOT_IDS.iter().any(|wid| id(&[wid]) == open))
}

fn normalize(model: &ModifierProfile, options: &mut Options) {
    options.rank = model.resolve(options.rank, &[]).rank;
    let budget = model.roll_budget(options.rank);
    options.slots[budget..].fill(None);
    let requested: Vec<_> = options.slots.iter().flatten().copied().collect();
    let selected = model.resolve(options.rank, &requested);
    if options.rank == Rank::Champion {
        options.slots[0] = selected.selected.first().copied();
        return;
    }
    let mut kept = Vec::with_capacity(budget);
    for slot in &mut options.slots[..budget] {
        if let Some(id) = *slot {
            if selected.selected.contains(&id) && !kept.contains(&id) {
                kept.push(id);
            } else {
                *slot = None;
            }
        }
    }
}

fn hovered(ui: &Ui, r: Rect) -> bool {
    !ui.blocked && ui.st.open_dropdown.is_none() && !ui.input.down && r.contains(ui.input.cursor)
        && ui.list.clip().is_none_or(|clip| clip.contains(ui.input.cursor))
}

fn disabled(ui: &mut Ui, look: &super::DropLook, r: Rect, label: &str, tip: &str) {
    let parts = &look.parts;
    ui.growable(&parts.left, &parts.center, &parts.right, parts.frames.disabled, r, false);
    let style = parts.style.align(HAlign::Center, VAlign::Center).color(crate::style::color(ui.assets, "FontColorLightGray"));
    ui.text(&fit(ui, label, &style, r.w - ui.px(60.)), &style, r);
    if hovered(ui, r) {
        tooltip(ui, r, tip, &f(ui, "InfoText"), 950.);
    }
}
