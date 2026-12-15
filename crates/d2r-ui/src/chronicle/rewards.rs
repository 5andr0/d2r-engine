//! Chronicle reward previews and server-confirmed cosmetic switches.
use super::model::{self, Entry, Kind, Progress};
use crate::draw::Rect;
use crate::jsonc::{self, num, rect_of};
use crate::style;
use crate::item_tooltip::{self, Line, Look, Tint};
use crate::ui::{self, Resp, Ui};
use serde_json::Value;

const LAYOUT: &str = "chroniclerewardspanelhd.json";
const CARDS: [(Kind, &str); 3] = [
    (Kind::Unique, "UniquesRewards"),
    (Kind::Set, "SetsRewards"),
    (Kind::Runeword, "RunewordsRewards"),
];

pub(super) fn percent(found: usize, total: usize) -> String {
    // Reserve 100% for actual completion, even for large catalogues.
    let value = (100 * found).checked_div(total).unwrap_or(0);
    format!("{value}%")
}

fn preview_name(template: &str, hero_class: u8) -> String {
    let Some(stem) = template.strip_suffix("_a") else {
        return template.to_owned(); // The portal is shared.
    };
    let suffix = ['a', 's', 'n', 'p', 'b', 'd', 'i', 'w']
        .get(usize::from(hero_class))
        .copied()
        .unwrap_or('a');
    format!("{stem}_{suffix}")
}

fn frame_at(time: f64, fps: f32, frames: u32) -> u32 {
    ((time * f64::from(fps)) as u64 % u64::from(frames.max(1))) as u32
}

fn toggle_field(unlocked: bool, checked: bool, response: Resp) -> &'static str {
    match (unlocked, checked) {
        (false, _) => "untoggledDisabledFrame",
        (true, true) if response.held => "toggledPressedFrame",
        (true, true) if response.hovered => "toggledHoveredFrame",
        (true, true) => "toggledFrame",
        (true, false) if response.held => "untoggledPressedFrame",
        (true, false) if response.hovered => "untoggledHoveredFrame",
        (true, false) => "untoggledFrame",
    }
}

fn filename(fields: &Value) -> &str {
    fields["filename"].as_str().unwrap_or_default()
}

fn bounds(ui: &Ui<'_>, parent: Rect, fields: &Value) -> Rect {
    let r = rect_of(fields.get("rect"));
    let [ax, ay] = jsonc::xy_of(fields.get("anchor"));
    Rect::new(
        parent.x + ax * parent.w + ui.px(r.x),
        parent.y + ay * parent.h + ui.px(r.y),
        ui.px(r.w),
        ui.px(r.h),
    )
}

fn title_bounds(ui: &Ui<'_>, parent: Rect, fields: &Value) -> Rect {
    let mut r = bounds(ui, parent, fields);
    // An x-centered anchor with a fixed box centers the box on the anchor line.
    if jsonc::xy_of(fields.get("anchor"))[0] == 0.5 && r.w > 0. {
        r.x -= r.w * 0.5;
    }
    r
}

fn image(ui: &mut Ui<'_>, parent: Rect, fields: &Value) -> Rect {
    let r = bounds(ui, parent, fields);
    ui.image(filename(fields), 0, [r.x, r.y], [1.; 4])
}

fn tooltip_anchor(view: Rect, card: Rect) -> Rect {
    // The table spans the scroll view. Both rectangles are already in output pixels.
    Rect::new(view.x, card.y, view.w, card.h)
}

fn tooltip(ui: &mut Ui<'_>, view: Rect, card: Rect, entry: &Value) {
    if ui.pointer_blocked() || !card.contains(ui.input.cursor) {
        return;
    }
    let lines = [
        ("tooltipTitle", Tint::Unique),
        ("tooltipItemType", Tint::Socketed),
        ("tooltipDescription", Tint::Default),
    ].map(|(key, color)| Line::new(ui.assets.text(entry[key].as_str().unwrap_or_default()), color));
    let look = Look::from_assets(ui.assets);
    item_tooltip::draw(ui, &look, tooltip_anchor(view, card), &lines);
}

pub(super) fn draw(
    ui: &mut Ui<'_>,
    origin: [f32; 2],
    entries: &[Entry],
    progress: &Progress,
    pending: bool,
    hero_class: u8,
) -> Option<(Kind, bool)> {
    let assets = ui.assets;
    let layout = assets.layout(LAYOUT);
    let fields = |name| assets.fields(LAYOUT, name);
    let bg = ui.image(filename(&fields("RewardsBg")), 0, origin.map(|v| ui.px(v)), [1.; 4]);
    let title = fields("TitleText");
    let title_text = assets.text(title["text"].as_str().unwrap_or_default());
    ui.text(&title_text, &style::style_of(&title["style"]), title_bounds(ui, bg, &title));
    // Both rows fit the scroll view. Only the track is visible.
    image(ui, bg, &fields("RewardScrollBarBackground"));
    let view = bounds(ui, bg, &fields("RewardScrollView"));
    let table = fields("RewardsTable");
    let column = num(table.pointer("/columns/0/width")).unwrap_or_default();
    let row = num(table.get("rowHeight")).unwrap_or_default();
    let padding = num(table.pointer("/cellPadding/top")).unwrap_or_default();
    let mut request = None;

    for (index, (kind, name)) in CARDS.into_iter().enumerate() {
        let Some(node) = jsonc::find(&layout, name) else { continue };
        let child = |key| jsonc::fields(node, &assets.profile, key).unwrap_or_default();
        let entry = child(name);
        let mut card = bounds(ui, view, &entry);
        card.x += ui.px(column * (index % 2) as f32);
        card.y += ui.px(padding + row * (index / 2) as f32);
        let (found, total) = model::count(entries, progress, kind);
        image(ui, card, &child("EntryProgressBg"));
        let label = child("EntryCompletionText");
        let center = bounds(ui, card, &label);
        let style = style::style_of(&label["style"]);
        let text = percent(found, total);
        let w = ui.text_width(&text, &style);
        let h = ui.line_h(&style);
        ui.text(&text, &style, Rect::new(center.x - w * 0.5, center.y - h * 0.5, w, h));
        image(ui, card, &child("EntryCompletionFillBg"));
        let fill = child("EntryCompletionProgressBar");
        if found > 0 && total > 0 && let Some(sheet) = ui.sheet(filename(&fill)) {
            let at = bounds(ui, card, &fill);
            let ratio = (found as f32 / total as f32).clamp(0., 1.);
            let width = sheet.frame_w as f32 * ratio;
            let height = sheet.h as f32;
            let dst = Rect::new(at.x, at.y, ui.px(width), ui.px(height));
            ui.image_part(&sheet, 0, [0., 0., width, height], dst, [1.; 4]);
        }

        let slot = image(ui, card, &child("EntrySlot"));
        let animation = child("RewardAnimation");
        let sprite = preview_name(filename(&animation), hero_class);
        if let Some(sheet) = ui.sheet(&sprite) {
            let fps = num(animation.get("fps")).unwrap_or_default();
            let frame = frame_at(ui.st.time, fps, sheet.frames);
            ui.image_in(&sheet, frame, bounds(ui, slot, &animation), [1.; 4]);
        }

        let toggle = child("ToggleSkillCheck");
        let area = bounds(ui, card, &toggle);
        let unlocked = total > 0 && found == total;
        let checked = progress.enabled[kind.index()];
        let response = ui.interact(ui::id(&["ChronicleRewards", name]), area, unlocked && !pending);
        let field = toggle_field(unlocked, checked, response);
        let frame = toggle[field].as_u64().unwrap_or_default() as u32;
        ui.image(filename(&toggle), frame, [area.x, area.y], [1.; 4]);
        if response.clicked {
            request = Some((kind, !checked));
            if let Some(sound) = toggle["sound"].as_str() {
                ui.sounds.push(sound.to_owned());
            }
        }
        tooltip(ui, view, card, &entry);
    }
    request
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{Assets, GameReader};
    use crate::draw::Tex;
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};

    #[test]
    fn centered_rewards_title_aligns_to_panel_center() {
        let assets = Assets::load(Box::new(GameReader::new().expect("installed files"))).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let input = Input::default();
        let ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
        let bg = Rect::new(100., 60., 400., 800.);
        let title = assets.fields(LAYOUT, "TitleText");
        let rect = title_bounds(&ui, bg, &title);
        assert_eq!(rect.x + rect.w * 0.5, bg.x + bg.w * 0.5);
    }

    #[test]
    fn tooltips_share_table_center_but_follow_the_hovered_row() {
        for scale in [0.5, 1.0] {
            let rect = |x: f32, y: f32, w: f32, h: f32| {
                Rect::new(x * scale, y * scale, w * scale, h * scale)
            };
            let view = rect(160., 275., 760., 1500.);
            let size = [840. * scale, 180. * scale];
            for (x, y) in [(200., 290.), (580., 290.), (200., 840.)] {
                let card = rect(x, y, 300., 550.);
                let anchor = tooltip_anchor(view, card);
                let tip = item_tooltip::place_box(anchor, size, 1920., 1080.);
                assert_eq!(tip.x + tip.w * 0.5, view.x + view.w * 0.5);
                assert_eq!(tip.y + tip.h, card.y);
                let narrow = item_tooltip::place_box(anchor, size, 900. * scale, 1080.);
                assert_eq!(narrow.x + narrow.w, 900. * scale);
            }
        }
    }

    #[test]
    fn completion_does_not_round_up_to_unlocked() {
        assert_eq!(percent(0, 0), "0%");
        assert_eq!(percent(19, 99), "19%");
        assert_eq!(percent(396, 397), "99%");
        assert_eq!(percent(136, 136), "100%");
    }

    #[test]
    fn class_previews_loop_and_portal_is_shared() {
        for (class, suffix) in "asnpbdiw".chars().enumerate() {
            for stem in ["Aura", "Footsteps"] {
                assert_eq!(
                    preview_name(&format!("{stem}_a"), class as u8),
                    format!("{stem}_{suffix}")
                );
            }
            assert_eq!(preview_name("Portal", class as u8), "Portal");
        }
        assert_eq!(frame_at(0.5, 30., 16), 15);
        assert_eq!(frame_at(1., 30., 16), 14);
        assert_eq!(frame_at(1., 30., 1), 0);
    }

    #[test]
    fn installed_cards_show_progress_and_request_only_confirmed_unlocks() {
        let assets = Assets::load(Box::new(GameReader::new().expect("installed files"))).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let entries = CARDS.map(|(kind, _)| Entry {
            key: model::Key { kind, id: 1 },
            ..Entry::default()
        });
        let mut progress = Progress::default();
        progress.found.insert(entries[1].key, model::Found::default());
        let origin: [f32; 2] = [100., 125.];
        // Layout coordinates inside the three toggles at half scale.
        let mut click = |progress: &Progress, pending: bool, x: f32, y: f32| {
            let input = Input {
                cursor: [(origin[0] + x) * 0.5, (origin[1] + y) * 0.5],
                pressed: true,
                released: true,
                ..Input::default()
            };
            let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
            let result = draw(&mut ui, origin, &entries, progress, pending, 7);
            assert!(!ui.top.quads.is_empty(), "hover should show a tooltip");
            let sheets = ui.list.quads.iter().filter_map(|q| match &q.tex {
                Tex::Sheet(s) => Some(s.name.as_str()),
                _ => None,
            }).collect::<Vec<_>>();
            for suffix in ["aura_w", "footsteps_w", "portal"] {
                let name = format!("chroniclereward_{suffix}.sprite");
                assert!(sheets.iter().any(|s| s.ends_with(&name)), "{name}");
            }
            assert_eq!(sheets.iter().filter(|s| s.ends_with("progressbar_small_1.sprite")).count(), 3);
            assert_eq!(sheets.iter().filter(|s| s.ends_with("progressbar_small_1_fill.sprite")).count(), 1);
            assert_eq!(ui.sounds.len(), usize::from(result.is_some()));
            result
        };
        assert_eq!(click(&progress, false, 340., 640.), None);
        assert_eq!(click(&progress, false, 340., 1190.), None);
        for (kind, x, y) in [
            (Kind::Unique, 340., 640.),
            (Kind::Set, 720., 640.),
            (Kind::Runeword, 340., 1190.),
        ] {
            progress.found.clear();
            progress.found.insert(entries[kind.index()].key, model::Found::default());
            progress.enabled = [false; 3];
            assert_eq!(click(&progress, true, x, y), None);
            assert_eq!(click(&progress, false, x, y), Some((kind, true)));
            assert_eq!(progress.enabled, [false; 3]);
            progress.enabled[kind.index()] = true;
            assert_eq!(click(&progress, true, x, y), None);
            assert_eq!(click(&progress, false, x, y), Some((kind, false)));
            assert!(progress.enabled[kind.index()]);
        }
    }
}
