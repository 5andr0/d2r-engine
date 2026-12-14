//! ui: layout text styles (`"style"`, `"text/style"`, `$Style...` of `_profilehd.json`) -> [`Style`].
use crate::assets::{Assets, Face};
use crate::jsonc::{color_of, num, xy_of};
use crate::text::{HAlign, Style, VAlign};
use crate::ui::Ui;
use serde_json::Value;

pub const WHITE: [f32; 4] = [240. / 255., 240. / 255., 240. / 255., 1.];

/// Reads a resolved style object. Missing members: face Exocet, size 26 (`MediumFontSize`),
/// colour `FontColorWhite`, no shadow, kerning 1 (`DefaultSpacing`), left / center.
pub fn style_of(v: &Value) -> Style {
    let mut s = Style::new(Face::of(v.get("fontFace").and_then(Value::as_str)), num(v.get("pointSize")).unwrap_or(26.), color_of(v.get("fontColor")).unwrap_or(WHITE));
    if let Some(sh) = v.get("dropShadow").filter(|x| x.is_object()) {
        let c = color_of(sh.get("shadowColor")).unwrap_or([0., 0., 0., 200. / 255.]);
        s.shadow = Some((c, xy_of(sh.get("offset"))));
    }
    if let Some(k) = num(v.get("spacing").and_then(|x| x.get("kerning"))) {
        s.kerning = k;
    }
    if let Some(l) = num(v.get("spacing").and_then(|x| x.get("leading"))).filter(|l| *l > 0.) {
        s.leading = l;
    }
    s.wrap = v.get("options").and_then(|o| o.get("lineWrap")).and_then(Value::as_bool) == Some(true);
    if let Some(a) = v.get("alignment") {
        s.h = match a.get("h").and_then(Value::as_str) {
            Some("center") => HAlign::Center,
            Some("right") => HAlign::Right,
            _ => HAlign::Left,
        };
        s.v = match a.get("v").and_then(Value::as_str) {
            Some("top") => VAlign::Top,
            Some("bottom") => VAlign::Bottom,
            _ => VAlign::Center,
        };
    }
    s
}

/// Default layout labels can reflow line breaks from a localized string when the whole label fits.
/// Explicit newline handling, literal layout text, paragraph breaks and composed text keep their lines.
pub(crate) fn layout_text(ui: &Ui<'_>, source: &str, fields: &Value, style: &Style, width: f32) -> String {
    let text = ui.assets.text(source);
    if !source.trim_start_matches(' ').starts_with('@')
        || fields.pointer("/style/options/newlineHandling").is_some()
        || !text.contains('\n')
        || text.contains('\r')
        || text.split('\n').any(|line| line.trim().is_empty())
    {
        return text;
    }
    let single = text.replace('\n', " ");
    if ui.text_width(&single, style) <= width { single } else { text }
}

/// Button label style: `text/style` plus the button's own `textColor` / `pointSize` overrides.
pub fn button_text(f: &Value) -> Style {
    let mut s = style_of(f.get("text/style").unwrap_or(&Value::Null));
    if let Some(c) = color_of(f.get("textColor")) {
        s.color = c;
    }
    if let Some(p) = num(f.get("pointSize")) {
        s.size = p;
    }
    s
}

/// A profile style by name, e.g. `StyleSettingsText`.
pub fn named(a: &Assets, name: &str) -> Style {
    style_of(&a.var(name))
}

pub fn color(a: &Assets, name: &str) -> [f32; 4] {
    color_of(Some(&a.var(name))).unwrap_or(WHITE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonc::{parse, Profile};
    #[test]
    fn fe_button_text_from_profile() {
        let prof = Profile::from_value(
            parse(
                r#"{ "FontColorLightGold": { "r": 255, "g": 246, "b": 227, "a": 255 }, "LightButtonTextColor": "$FontColorLightGold",
                "MediumLargeFontSize": 32, "DefaultDropShadow": { "shadowColor": { "r": 0, "g": 0, "b": 0, "a": 200 }, "offset": { "x": 3, "y": 3 } },
                "StyleFEButtonText": { "fontColor": "$LightButtonTextColor", "pointSize": "$MediumLargeFontSize", "dropShadow": "$DefaultDropShadow", "alignment": { "h": "center", "v": "center" } } }"#,
            )
            .unwrap(),
        );
        let f = prof.resolve(&parse(r#"{ "text/style": "$StyleFEButtonText", "textColor": "$LightButtonTextColor" }"#).unwrap());
        let s = button_text(&f);
        assert_eq!(s.size, 32.);
        assert_eq!(s.h, HAlign::Center);
        let (c, off) = s.shadow.unwrap();
        assert_eq!(off, [3., 3.]);
        assert!((c[3] - 200. / 255.).abs() < 1e-6);
        assert!((s.color[1] - 246. / 255.).abs() < 1e-6);
    }

    /// ui-critter: `options.lineWrap` and `spacing.leading` (installed `imbueitemspanelhd.json` `TopText`,
    /// `_profilehd.json` styles) reach the resolved style; a style without them draws one line at leading 1.
    #[test]
    fn line_wrap_and_leading_from_layout_style() {
        let s = style_of(&parse(r#"{ "alignment": { "h": "center", "v": "center" }, "pointSize": 26, "options": { "newlineHandling": "standard", "lineWrap": true } }"#).unwrap());
        assert!(s.wrap);
        assert_eq!(s.leading, 1.);
        let s = style_of(&parse(r#"{ "spacing": { "kerning": 0.87, "leading": 0.75 }, "options": { "lineWrap": false } }"#).unwrap());
        assert_eq!((s.wrap, s.leading, s.kerning), (false, 0.75, 0.87));
        assert!(!style_of(&Value::Null).wrap);
    }

    /// ui-critter: `Ui::text` wraps a `lineWrap` style's text that is wider than its area
    /// (the installed Exocet face at 1920 x 1080), keeps a fitting text and a single word on one line, and never
    /// wraps a style without the option.
    #[test]
    fn installed_line_wrap_breaks_inside_the_area() {
        use crate::assets::GameReader;
        use crate::draw::Rect;
        use crate::text::Fonts;
        use crate::ui::{Input, Ui, UiState};
        let assets = Assets::load(Box::new(GameReader::new().expect("the installed game files"))).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let (input, mut state) = (Input::default(), UiState::default());
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
        ui.scale *= 0.5; // a left panel's layout scale (`LeftPanelRect` 1162 units in about 580 px)
        let wrap = style_of(&parse(r#"{ "alignment": { "h": "center", "v": "center" }, "pointSize": 26, "options": { "lineWrap": true } }"#).unwrap());
        let text = "No Magic, Socketed, Rare, Unique, or Set Items. No Jewelry.";
        let area = Rect::new(100., 200., 601. * ui.scale, 152. * ui.scale);
        assert!(ui.text_width(text, &wrap) > area.w, "the line is wider than TopText");
        let lines = ui.wrap_lines(text, &wrap, area.w).expect("wrapped");
        assert!(lines.len() >= 2 && lines.iter().all(|l| ui.text_width(l, &wrap) <= area.w), "{lines:?}");
        assert_eq!(lines.join(" "), text);
        let ink = ui.text_bounds(text, &wrap, area).expect("ink");
        assert!(ink.x >= area.x - 1. && ink.right() <= area.right() + 1., "ink {ink:?} inside {area:?}");
        assert!(ink.h > ui.line_h(&wrap), "more than one line: {ink:?}");
        assert!(ui.wrap_lines("No Jewelry.", &wrap, area.w).is_none(), "a fitting text stays one line");
        assert!(ui.wrap_lines("Unbreakable", &wrap, 5.).is_none(), "one word stays one line");
        assert_eq!(ui.wrap_lines("A\nB", &wrap, area.w), Some(vec!["A".to_string(), "B".to_string()]), "newline breaks");
        let plain = Style { wrap: false, ..wrap };
        assert!(ui.wrap_lines(text, &plain, area.w).is_none());
        let one = ui.text_bounds(text, &plain, area).expect("ink");
        assert!(one.w > area.w && one.h < ui.line_h(&plain) * 1.5, "without lineWrap: one line {one:?}");
    }
}
