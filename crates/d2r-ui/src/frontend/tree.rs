//! A flattened installed layout for the realm screens: every widget with its resolved fields, its
//! accumulated anchor and its offset in layout units.
//!
//! Placement rule (the one the other ui panels use, here applied to whole trees):
//! - a widget's `rect.x/y` is relative to its parent; the offsets add up from the root;
//! - a widget's `anchor` (0..1 of the output size) adds to its parent's anchor (`charactercreatepanelhd.json`: the root
//!   anchor x 0.5 plus `LeftAnchor` x -0.5 puts `ToMainMenu` at the left edge);
//! - the pixel origin is `anchor x output size + offset x scale` ([`Ui::anchored`]), the scale being height / 2160.
//! - `fitToParent` and `fitToScreen` widgets take the parent's or the screen's size.
//!
//! HYPOTHESIS: anchors add up (not tested against the retail frontend; it matches every installed realm layout read).

use crate::assets::Assets;
use crate::draw::Rect;
use crate::jsonc::{self, Profile};
use crate::style::{button_text, style_of};
use crate::text::{HAlign, Style, VAlign};
use crate::ui::{id, Frames, Ui};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: String,
    pub name: String,
    /// resolved `fields` (profile variables expanded)
    pub fields: Value,
    /// accumulated anchor
    pub anchor: [f32; 2],
    /// accumulated offset in layout units
    pub at: [f32; 2],
    /// `rect.width/height` in layout units; 0 when the layout leaves them out
    pub size: [f32; 2],
    pub parent: Option<usize>,
    pub depth: usize,
}

impl Node {
    pub fn str(&self, key: &str) -> Option<&str> {
        self.fields.get(key).and_then(Value::as_str)
    }
    pub fn num(&self, key: &str) -> Option<f32> {
        jsonc::num(self.fields.get(key))
    }
    pub fn style(&self, key: &str) -> Style {
        style_of(self.fields.get(key).unwrap_or(&Value::Null))
    }
    pub fn frames(&self) -> Frames {
        let f = |k: &str, d: u32| self.num(k).map_or(d, |v| v as u32);
        Frames { normal: f("normalFrame", 0), pressed: f("pressedFrame", 1), disabled: f("disabledFrame", 2), hovered: f("hoveredFrame", 3) }
    }
}

#[derive(Clone, Debug)]
pub struct Tree {
    pub file: String,
    pub nodes: Vec<Node>,
}

impl Tree {
    /// Reads an installed layout with its `basedOn` chain merged ([`crate::inventory_layout::merged`]: the
    /// `deletecharactermodalhd.json` widgets take their rects and sprites from `ConfirmationModalHD.json`).
    pub fn load(assets: &Assets, file: &str) -> Result<Self, String> {
        let v = crate::inventory_layout::merged(assets, file, 0);
        if v.get("type").is_none() {
            return Err(format!("{file}: not installed or not a layout"));
        }
        Ok(Self::from_value(file, &v, &assets.profile))
    }

    pub fn from_value(file: &str, v: &Value, profile: &Profile) -> Self {
        let mut t = Tree { file: file.into(), nodes: Vec::new() };
        t.add(v, profile, None, [0., 0.], [0., 0.], 0);
        t
    }

    fn add(&mut self, v: &Value, profile: &Profile, parent: Option<usize>, anchor: [f32; 2], at: [f32; 2], depth: usize) {
        let fields = profile.resolve(v.get("fields").unwrap_or(&Value::Null));
        let own_anchor = fields.get("anchor").map(|a| jsonc::xy_of(Some(a))).unwrap_or([0., 0.]);
        let r = jsonc::rect_of(fields.get("rect"));
        let anchor = [anchor[0] + own_anchor[0], anchor[1] + own_anchor[1]];
        let at = [at[0] + r.x, at[1] + r.y];
        let mut size = [r.w, r.h];
        if fields.get("fitToParent").and_then(Value::as_bool) == Some(true) {
            if let Some(p) = parent {
                size = self.nodes[p].size;
            }
        }
        let index = self.nodes.len();
        self.nodes.push(Node {
            kind: v.get("type").and_then(Value::as_str).unwrap_or("").into(),
            name: v.get("name").and_then(Value::as_str).unwrap_or("").into(),
            fields,
            anchor,
            at,
            size,
            parent,
            depth,
        });
        if let Some(children) = v.get("children").and_then(Value::as_array) {
            for c in children {
                self.add(c, profile, Some(index), anchor, at, depth + 1);
            }
        }
    }

    /// The first widget named `name`.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }

    pub fn get(&self, name: &str) -> Option<&Node> {
        self.index(name).map(|i| &self.nodes[i])
    }

    /// The first widget named `name` below `ancestor`.
    pub fn index_in(&self, ancestor: usize, name: &str) -> Option<usize> {
        (ancestor + 1..self.nodes.len()).take_while(|&i| self.nodes[i].depth > self.nodes[ancestor].depth).find(|&i| self.nodes[i].name == name)
    }

    /// True when `i` lies below `ancestor` (or is it).
    pub fn is_within(&self, i: usize, ancestor: usize) -> bool {
        let mut at = Some(i);
        while let Some(x) = at {
            if x == ancestor {
                return true;
            }
            at = self.nodes[x].parent;
        }
        false
    }

    /// True when `i` or one of its ancestors has a name in `names`.
    pub fn under_any(&self, i: usize, names: &[&str]) -> bool {
        let mut at = Some(i);
        while let Some(x) = at {
            if names.contains(&self.nodes[x].name.as_str()) {
                return true;
            }
            at = self.nodes[x].parent;
        }
        false
    }

    /// True when `i` lies inside a `ListWidget` (a template the owner draws per row).
    pub fn in_list(&self, i: usize) -> bool {
        let mut at = self.nodes[i].parent;
        while let Some(x) = at {
            if self.nodes[x].kind == "ListWidget" {
                return true;
            }
            at = self.nodes[x].parent;
        }
        false
    }
}

/// Pixel origin of a node, shifted by `offset` layout units.
pub fn origin(ui: &Ui<'_>, n: &Node, offset: [f32; 2]) -> [f32; 2] {
    ui.anchored(n.anchor, [n.at[0] + offset[0], n.at[1] + offset[1]])
}

/// Pixel rect of a node; a node without a size takes its sprite's size.
pub fn rect(ui: &Ui<'_>, n: &Node, offset: [f32; 2]) -> Rect {
    let p = origin(ui, n, offset);
    let mut size = [ui.px(n.size[0]), ui.px(n.size[1])];
    if size[0] == 0. || size[1] == 0. {
        if let Some(f) = n.str("filename") {
            let s = ui.sheet_px(f);
            size = [if size[0] == 0. { s[0] } else { size[0] }, if size[1] == 0. { s[1] } else { size[1] }];
        }
    }
    if n.fields.get("fitToScreen").and_then(Value::as_bool) == Some(true) {
        return Rect::new(0., 0., ui.w, ui.h);
    }
    Rect::new(p[0], p[1], size[0], size[1])
}

/// Draws the static part of a widget: `ImageWidget` frame 0 (or `frame`), an `AnimatedImageWidget` at its `fps`
/// and a `TextBoxWidget` with a layout `text`. Other widget types are the owner's.
/// HYPOTHESIS: an `AnimatedImageWidget` loops all frames of its sprite from the screen's first frame
/// (`mainmenubuttonribbonhd.json` names only `fps` 20).
pub fn draw_static(ui: &mut Ui<'_>, n: &Node, offset: [f32; 2]) {
    match n.kind.as_str() {
        "ImageWidget" | "AnimatedImageWidget" => {
            if let Some(f) = n.str("filename") {
                let mut frame = n.num("frame").unwrap_or(0.) as u32;
                if n.kind == "AnimatedImageWidget" {
                    let fps = n.num("fps").unwrap_or(20.).max(0.) as f64;
                    let count = ui.sheet(f).map_or(1, |s| s.frames.max(1)) as u64;
                    frame = ((ui.st.time * fps) as u64 % count) as u32;
                }
                let r = rect(ui, n, offset);
                if let Some(s) = ui.sheet(f) {
                    let scale = n.fields.get("rect").and_then(|r| jsonc::num(r.get("scale"))).unwrap_or(1.);
                    let r = Rect::new(r.x, r.y, ui.px(s.frame_w as f32) * scale, ui.px(s.h as f32) * scale);
                    ui.image_in(&s, frame, r, [1.; 4]);
                }
            }
        }
        "TextBoxWidget" => {
            if let Some(t) = n.str("text") {
                let text = ui.assets.text(t);
                label(ui, n, offset, &text);
            }
        }
        _ => {}
    }
}

/// Draws `text` in a `TextBoxWidget`'s rect and style. A rect without a size spans to the right and is one line high.
pub fn label(ui: &mut Ui<'_>, n: &Node, offset: [f32; 2], text: &str) {
    if text.is_empty() {
        return;
    }
    let style = n.style("style");
    let mut r = rect(ui, n, offset);
    if r.w == 0. {
        r.w = ui.text_width(text, &style).max(ui.px(10.));
        r.x -= match style.h {
            HAlign::Center => r.w * 0.5,
            HAlign::Right => r.w,
            HAlign::Left => 0.,
        };
    }
    if r.h == 0. {
        r.h = ui.px(style.size * 1.6);
    }
    ui.text(text, &style, r);
}

/// A `ButtonWidget`: its sprite, frames, `textString` and `text/style`; a click queues its layout `sound`. Returns
/// true when clicked.
pub fn button(ui: &mut Ui<'_>, scope: &str, n: &Node, offset: [f32; 2], enabled: bool) -> bool {
    let Some(sheet) = n.str("filename") else { return false };
    let label = n.str("textString").map(|t| ui.assets.text(t)).unwrap_or_default();
    let style = button_text(&n.fields).align(HAlign::Center, VAlign::Center);
    let at = origin(ui, n, offset);
    let wid = format!("{scope}/{}", n.name);
    ui.button(&wid, sheet, n.frames(), at, &label, &style, enabled, false, n.str("sound")).clicked
}

/// A `ToggleButtonWidget` (`untoggledFrame`, `toggledFrame`, their pressed / hovered / disabled frames). Returns true
/// when clicked; the owner flips its value. A click queues `toggledSound` when it turns the toggle on and
/// `untoggledSound` when it turns it off, else the widget's `sound` (`charactercreatepanelhd.json`
/// `HardcoreCheckbox`: `cursor_hardcore_flag_hd` / `cursor_character_flag_hd`; `LadderToggle`: `sound`).
pub fn toggle(ui: &mut Ui<'_>, scope: &str, n: &Node, offset: [f32; 2], on: bool, enabled: bool) -> bool {
    let Some(sheet) = n.str("filename").and_then(|f| ui.sheet(f)) else { return false };
    let at = origin(ui, n, offset);
    let r = Rect::new(at[0], at[1], ui.px(sheet.frame_w as f32), ui.px(sheet.h as f32));
    let resp = ui.interact(id(&[scope, &n.name]), r, enabled);
    let f = |k: &str, d: f32| n.num(k).unwrap_or(d) as u32;
    let frame = match (on, enabled, resp.held, resp.hovered) {
        (_, false, _, _) => f(if on { "toggledDisabledFrame" } else { "untoggledDisabledFrame" }, 2.),
        (true, _, true, _) => f("toggledPressedFrame", 5.),
        (true, _, _, true) => f("toggledHoveredFrame", 6.),
        (true, _, _, _) => f("toggledFrame", 4.),
        (false, _, true, _) => f("untoggledPressedFrame", 1.),
        (false, _, _, true) => f("untoggledHoveredFrame", 3.),
        (false, _, _, _) => f("untoggledFrame", 0.),
    };
    ui.image_in(&sheet, frame, r, [1.; 4]);
    if resp.clicked {
        let key = if on { "untoggledSound" } else { "toggledSound" };
        if let Some(s) = n.str(key).or_else(|| n.str("sound")) {
            ui.sounds.push(s.to_string());
        }
    }
    resp.clicked
}

/// A `TabBarWidget`: `tabCount` tabs of `tabSize` plus `tabPadding`, `activeFrames` / `inactiveFrames` /
/// `disabledFrames` (-1: none), `textStrings` and the active and inactive text colours. Returns the clicked tab.
pub fn tabs(ui: &mut Ui<'_>, scope: &str, n: &Node, offset: [f32; 2], active: usize, enabled: &[bool]) -> Option<usize> {
    let sheet = n.str("filename").and_then(|f| ui.sheet(f))?;
    let count = n.num("tabCount").unwrap_or(1.) as usize;
    let size = jsonc::xy_of(n.fields.get("tabSize"));
    let pad = jsonc::xy_of(n.fields.get("tabPadding"));
    let frames = |k: &str| -> Vec<i64> { n.fields.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default() };
    let (act, inact, dis) = (frames("activeFrames"), frames("inactiveFrames"), frames("disabledFrames"));
    let texts: Vec<String> = n.fields.get("textStrings").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(|s| ui.assets.text(s)).collect()).unwrap_or_default();
    let base = n.style("textStyle");
    let color = |k: &str| jsonc::color_of(n.fields.get(k));
    let mut clicked = None;
    for i in 0..count {
        let on = enabled.get(i).copied().unwrap_or(true);
        let at = origin(ui, n, [offset[0] + i as f32 * (size[0] + pad[0]), offset[1] + i as f32 * pad[1]]);
        let r = Rect::new(at[0], at[1], ui.px(size[0]), ui.px(size[1]));
        let resp = ui.interact(id(&[scope, &n.name, &i.to_string()]), r, on && i != active);
        let frame = if !on { dis.get(i).copied().filter(|&f| f >= 0).or(inact.get(i).copied()) } else if i == active { act.get(i).copied() } else { inact.get(i).copied() };
        ui.image_in(&sheet, frame.unwrap_or(0).max(0) as u32, r, [1.; 4]);
        if let Some(t) = texts.get(i) {
            let c = if !on { color("disabledTextColor") } else if i == active { color("activeTextColor") } else { color("inactiveTextColor") };
            let mut st = base.clone().align(HAlign::Center, VAlign::Center);
            if let Some(c) = c {
                st = st.color(c);
            }
            ui.text(t, &st, r);
        }
        if resp.clicked {
            clicked = Some(i);
        }
    }
    clicked
}

/// A `DropdownListWidget`: the field (`background` `filename` with its `leftCap/filename` and `rightCap/filename`
/// caps, frames `pressedFrame` / `disabledFrame` / `hoveredFrame`), the chosen label in `text/style` and `textColor`,
/// and while open the list of `labels` above the field when `expandUpwards`, below it otherwise. Returns true when
/// the choice changed.
/// The open list's rows are measured on ref 11 (the layouts name no item art): [`super::dropdown_list`]
/// (HOOK lobby).
pub fn dropdown(ui: &mut Ui<'_>, scope: &str, n: &Node, offset: [f32; 2], index: &mut usize, labels: &[String], enabled: bool) -> bool {
    let bg = n.fields.get("background").cloned().unwrap_or(Value::Null);
    let piece = |k: &str| bg.get(k).and_then(Value::as_str).map(str::to_string);
    let (Some(center), Some(left), Some(right)) = (piece("filename"), piece("leftCap/filename"), piece("rightCap/filename")) else { return false };
    let f = |k: &str, d: u32| n.num(k).map_or(d, |v| v as u32);
    let (pressed, disabled, hovered) = (f("pressedFrame", 1), f("disabledFrame", 2), f("hoveredFrame", 3));
    let r = rect(ui, n, offset);
    let did = id(&[scope, &n.name]);
    let open = ui.st.open_dropdown == Some(did);
    let resp = ui.interact(did, r, enabled);
    let frame = if !enabled { disabled } else if open || resp.held { pressed } else if resp.hovered { hovered } else { 0 };
    ui.growable(&left, &center, &right, frame, r, false);
    let mut style = button_text(&n.fields).align(HAlign::Center, VAlign::Center);
    let margin = n.fields.get("textMargin");
    let [ml, mt, mr, mb] = ["left", "top", "right", "bottom"].map(|k| ui.px(jsonc::num(margin.and_then(|v| v.get(k))).unwrap_or(0.)));
    let text_r = Rect::new(r.x + ml, r.y + mt, r.w - ml - mr, r.h - mt - mb);
    if let Some(l) = labels.get(*index) {
        ui.text(l, &style, text_r);
    }
    if resp.clicked {
        ui.st.open_dropdown = if open { None } else { Some(did) };
    }
    let old = *index;
    if open {
        let up = n.fields.get("expandUpwards").and_then(Value::as_bool) == Some(true);
        // The rows measured on ref 11 (`dropdown_list`), not the field's art per row
        let list_r = super::dropdown_list::list_rect(r, labels.len(), up);
        let mut chosen = None;
        for (i, l) in labels.iter().enumerate() {
            let ir = super::dropdown_list::row_rect(r, i, labels.len(), up);
            let hov = ir.contains(ui.input.cursor);
            std::mem::swap(&mut ui.list, &mut ui.top);
            super::dropdown_list::draw_row(ui, ir, hov);
            style = style.color(super::dropdown_list::text_color(ui, hov));
            ui.text(l, &style, Rect::new(ir.x + ml, ir.y, ir.w - ml - mr, ir.h));
            std::mem::swap(&mut ui.list, &mut ui.top);
            if hov && ui.input.pressed {
                chosen = Some(i);
            }
        }
        if ui.input.pressed {
            ui.consumed = true;
            if let Some(i) = chosen {
                *index = i;
            }
            if !r.contains(ui.input.cursor) {
                ui.st.open_dropdown = None;
            }
        }
        if list_r.contains(ui.input.cursor) {
            ui.blocked = true;
        }
    }
    *index != old
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_and_anchors_add_up() {
        let v = jsonc::parse(
            r#"{ "type": "P", "name": "Root", "fields": { "anchor": { "x": 0.5 }, "rect": "$R" },
                 "children": [
                   { "type": "Widget", "name": "Left", "fields": { "anchor": { "x": -0.5, "y": 1.0 } },
                     "children": [ { "type": "ButtonWidget", "name": "Back", "fields": { "rect": { "x": 100, "y": -220 } } } ] },
                   { "type": "ImageWidget", "name": "Bg", "fields": { "rect": { "x": 5, "y": 6, "width": 7, "height": 8 } },
                     "children": [ { "type": "ClickCatcherWidget", "fields": { "fitToParent": true } } ] } ] }"#,
        )
        .unwrap();
        let profile = Profile::from_value(serde_json::json!({ "R": { "x": 452, "y": 210 } }));
        let t = Tree::from_value("t.json", &v, &profile);
        let back = t.get("Back").unwrap();
        assert_eq!((back.anchor, back.at), ([0., 1.], [552., -10.]));
        let bg = t.index("Bg").unwrap();
        assert_eq!(t.nodes[bg].at, [457., 216.]);
        let catcher = &t.nodes[bg + 1];
        assert_eq!(catcher.size, [7., 8.]);
        assert!(t.is_within(bg + 1, bg) && !t.is_within(bg, bg + 1));
        assert_eq!(t.index_in(t.index("Left").unwrap(), "Back"), t.index("Back"));
        assert!(t.under_any(t.index("Back").unwrap(), &["Left"]));
    }
}
