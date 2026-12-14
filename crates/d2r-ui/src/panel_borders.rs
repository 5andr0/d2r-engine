//! The gameplay screen-edge holders from the installed `panelborderspanelhd.json` (`BordersPanel`, priority -1).
//! The full-height SidePanel_L/R sheets contain the caps and corner transitions. The side windows draw their own
//! hinges above these holders. The host shows each edge only while a panel in its slot is open.

use crate::{assets::{Assets, SheetRef}, draw::Rect, jsonc, ui::{LAYOUT_HEIGHT, Ui}};

const LAYOUT: &str = "panelborderspanelhd.json";

struct Edge {
    anchor: [f32; 2],
    offset: [f32; 2],
    image_scale: f32,
    sheet: Option<SheetRef>,
    catcher: jsonc::LRect,
    catcher_scale: f32,
}

pub struct PanelBorders {
    edges: [Edge; 2],
}

impl PanelBorders {
    pub fn load(assets: &Assets) -> Option<Self> {
        let layout = assets.layout(LAYOUT);
        if layout.get("type")?.as_str()? != "BordersPanel" {
            return None;
        }
        let edge = |anchor, image, catcher| {
            let node = jsonc::find(&layout, anchor)?;
            let fields = assets.profile.resolve(node.get("fields")?);
            let image = jsonc::fields(node, &assets.profile, image)?;
            let catcher = jsonc::fields(node, &assets.profile, catcher)?;
            Some(Edge {
                anchor: jsonc::xy_of(fields.get("anchor")),
                offset: jsonc::xy_of(image.get("rect")),
                image_scale: jsonc::rect_scale(image.get("rect")),
                sheet: assets.sheet(image.get("filename")?.as_str()?),
                catcher: jsonc::rect_of(catcher.get("rect")),
                catcher_scale: jsonc::rect_scale(catcher.get("rect")),
            })
        };
        Some(Self { edges: [
            edge("LeftAnchor", "LeftBorderImage", "LeftClickCatcher")?,
            edge("RightAnchor", "RightBorderImage", "RightClickCatcher")?,
        ] })
    }

    /// Visible click catchers before drawing, in half-open output pixels.
    pub fn catchers(&self, [w, h]: [u32; 2], open: [bool; 2]) -> [Option<Rect>; 2] {
        let (w, h) = (w as f32, h as f32);
        let scale = h / LAYOUT_HEIGHT;
        let output = Rect::new(0., 0., w, h);
        std::array::from_fn(|side| {
            let edge = &self.edges[side];
            if !open[side] || edge.sheet.is_none() {
                return None;
            }
            let r = edge.catcher;
            let x = edge.anchor[0] * w + r.x * scale;
            let y = edge.anchor[1] * h + r.y * scale;
            let size_scale = scale * edge.catcher_scale;
            let hit = Rect::new(x, y, r.w * size_scale, r.h * size_scale).intersect(&output);
            (hit.w > 0. && hit.h > 0.).then_some(hit)
        })
    }

    /// Draw below the HUD and side windows. Return the visible catchers in output pixels for world picking only.
    pub fn draw(&self, ui: &mut Ui<'_>, open: [bool; 2]) -> [Option<Rect>; 2] {
        let output = Rect::new(0., 0., ui.w, ui.h);
        for (edge, open) in self.edges.iter().zip(open) {
            if !open {
                continue;
            }
            let Some(sheet) = &edge.sheet else { continue };
            let [x, y] = ui.anchored(edge.anchor, edge.offset);
            let scale = ui.scale * edge.image_scale;
            let area = Rect::new(x, y, sheet.frame_w as f32 * scale, sheet.h as f32 * scale);
            ui.push_clip(output);
            ui.image_in(sheet, 0, area, [1.; 4]);
            ui.pop_clip();
        }
        self.catchers([ui.w as u32, ui.h as u32], open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{assets::GameReader, panel_slots::{Decision, KeepReason, OpenPanel, PanelKind, PanelSlots, layout_width},
        text::Fonts, ui::{Input, UiState}};

    #[test]
    fn installed_holders_follow_open_slots_and_resize_without_covering_the_scene() {
        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let borders = PanelBorders::load(&assets).unwrap();
        let (slots, _) = PanelSlots::load(&assets);
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        for [w, h] in [[1920, 1080], [1440, 810], [2560, 1080]] {
            let width = layout_width(w as f32, h as f32);
            for (opening, already) in [(PanelKind::Character, PanelKind::Inventory), (PanelKind::Inventory, PanelKind::Character)] {
                assert_eq!(slots.decide_one(opening, OpenPanel { kind: already, modal: false }, width), Decision::Keep(KeepReason::Separate));
            }
            for open in [[false, false], [true, false], [false, true], [true, true]] {
                let input = Input { cursor: [0., 0.], pressed: true, down: true, ..Default::default() };
                let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, w, h);
                let scale = ui.scale;
                let catchers = borders.draw(&mut ui, open);
                let (list, _, consumed) = ui.finish();
                let right_x = w as f32 - 732. * scale;
                assert_eq!(catchers, [
                    open[0].then_some(Rect::new(0., 0., 954. * scale, h as f32)),
                    open[1].then_some(Rect::new(right_x, 0., 732. * scale, h as f32)),
                ]);
                assert!(catchers.into_iter().flatten().all(|r| !r.contains([w as f32 * 0.5, h as f32 * 0.5])));
                assert!(!consumed, "a holder is not an interactive window widget");
                let mut quads = list.quads.iter();
                if open[0] {
                    let q = quads.next().unwrap();
                    assert_eq!(q.dst, [0., 0., 739. * scale, h as f32]);
                    assert!(matches!(&q.tex, crate::draw::Tex::Sheet(s) if s.name.ends_with("/sidepanel_l.sprite")));
                }
                if open[1] {
                    let q = quads.next().unwrap();
                    assert_eq!(q.dst, [right_x, 0., 732. * scale, h as f32]);
                    assert!(matches!(&q.tex, crate::draw::Tex::Sheet(s) if s.name.ends_with("/sidepanel_r.sprite")));
                }
                assert!(quads.next().is_none());
            }
        }
    }
}
