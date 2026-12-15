//! The Credits roll: `creditsmodalhd.json` `CreditsWidget` over the looping `creditsloop.webm`.
//!
//! SOURCE (installed 3.3.93847, `creditsmodalhd.json`):
//! - `CreditsWidget` `Credits`: `rect` {x 1080, width 250}, `anchor` {x -0.5, y 0}, `filename` `CreditsROTW.txt`
//!   (installed as `data/local/ui/<language>/creditsrotw.txt`, UTF-8, CRLF), `normalScrollPerSecond` 165,
//!   `fastScrollPerSecond` 500, `maxScrollPerSecond` 2000, `accelerationPercentPerSecond` 0.3, `onFinishMessage`
//!   `CreditsModalMessage:Finish`, `titleLineHeight` 144, `normalLineHeight` 72, `endOfnormalLinesHeight` 54,
//!   `blankLineHeight` 72; templates `TitleTemplate` (250 x 90, BlizzardGlobal `$LargeFontSize` white, centred,
//!   bottom), `LeftTemplate` (100 x 72 gold, right-aligned), `RightTemplate` (x 150, 100 x 72 gold, left-aligned),
//!   `CenterTemplate` (x 75, 100 x 72 gold, centred);
//! - `ExitButton` (`FrontEnd_ButtonMed`, `@strExit`, `CreditsModalMessage:Finish`, anchor {1, 1}, rect {-766, -245}).
//! - The text file: a line starting with `*` is a title (the `*` is not shown); `-autosplit:true` / `-autosplit:false`
//!   lines switch a flag and are not shown; an empty line is a blank line; every other line is a normal line.
//!
//! MEASURED (user reference 07, 2000 x 1125 capture of the current retail game): the titles are centred on x = 540 px
//! of 1920 (= rect.x 1080 at the 2160-line layout scale; the anchor -0.5 shifts by half the widget width, so the
//! widget's centre lies on rect.x), and two titles separated by one blank line are 216 layout units (108 px at 1080p)
//! apart, = titleLineHeight 144 + blankLineHeight 72.
//!
//! HYPOTHESIS: each line takes its line height and its template rect sits at the bottom of that slot; the last normal
//! line before a blank line or a title takes `endOfnormalLinesHeight` instead of `normalLineHeight`; a line with a tab
//! between two texts uses the Left and Right templates (no installed line has one); the roll starts below the bottom
//! edge, scrolls up at `normalScrollPerSecond` and finishes (`CreditsModalMessage:Finish`, the modal closes) when the
//! last line has left the top edge; the x origin is the left screen edge at any aspect.
//! UNRESOLVED: what `-autosplit` does (no installed line needs it under any reading checked: with autosplit on, only
//! one name line holds a comma, a name with a suffix, so it is not a comma split); what input selects `fastScrollPerSecond` and how
//! `accelerationPercentPerSecond` and `maxScrollPerSecond` apply (HYPOTHESIS here: holding the left mouse button or the
//! Down arrow scrolls fast, accelerating by 30 % per second up to the maximum; released: normal speed); whether Esc
//! finishes the credits (HYPOTHESIS: it does, as the Exit button). Not unresolved: the jukebox plays over the
//! credits, as with the `Options Music` default on (STATIC), unless `D2R_CINEMA_JUKEBOX=0`.
//!
//! Music (SOURCE `creditsmodalhd.json` `jukeboxManaged: true`, sounds.txt `jukebox_music_group1`; STATIC): the credits
//! movie has no sound; the front end's jukebox keeps playing over the roll ([`crate::jukebox`]).

use d2r_ui::frontend::tree::{self, Tree};
use d2r_ui::text::Style;
use d2r_ui::ui::Ui;

pub const FILE: &str = "creditsmodalhd.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Title,
    Normal,
    /// left | right
    Pair,
    Blank,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub kind: Kind,
    pub text: String,
    /// for a [`Kind::Pair`]: the right part
    pub right: String,
    /// the `-autosplit` flag in force (UNRESOLVED effect, kept)
    pub autosplit: bool,
    /// top of the line's slot from the roll's top, layout units
    pub y: f32,
    /// the slot's height, layout units
    pub h: f32,
}

/// The widget's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub title: f32,
    pub normal: f32,
    pub end_of_normal: f32,
    pub blank: f32,
    pub speed: f32,
    pub fast: f32,
    pub max: f32,
    pub accel: f32,
}

impl Default for Metrics {
    /// the installed values (used when the layout lacks one)
    fn default() -> Self {
        Self { title: 144., normal: 72., end_of_normal: 54., blank: 72., speed: 165., fast: 500., max: 2000., accel: 0.3 }
    }
}

/// Decodes the installed text: UTF-8 (with or without BOM), else Latin-1 (`credits.txt` of the classic game).
pub fn decode(bytes: &[u8]) -> String {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

/// Lays out the credits text.
pub fn parse(text: &str, m: &Metrics) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut autosplit = true;
    for raw in text.lines() {
        let l = raw.trim_end_matches(['\r', '\t', ' ']);
        if let Some(v) = l.strip_prefix("-autosplit:") {
            autosplit = v.trim().eq_ignore_ascii_case("true");
            continue;
        }
        let (kind, text, right) = if l.trim().is_empty() {
            (Kind::Blank, String::new(), String::new())
        } else if let Some(t) = l.strip_prefix('*') {
            (Kind::Title, t.trim().to_string(), String::new())
        } else if let Some((a, b)) = l.split_once('\t') {
            (Kind::Pair, a.trim().to_string(), b.trim().to_string())
        } else {
            (Kind::Normal, l.trim().to_string(), String::new())
        };
        out.push(Line { kind, text, right, autosplit, y: 0., h: 0. });
    }
    let mut y = 0.;
    for i in 0..out.len() {
        let normal = matches!(out[i].kind, Kind::Normal | Kind::Pair);
        let last_normal = normal && out.get(i + 1).is_none_or(|n| matches!(n.kind, Kind::Blank | Kind::Title));
        let h = match out[i].kind {
            Kind::Title => m.title,
            Kind::Blank => m.blank,
            _ if last_normal => m.end_of_normal,
            _ => m.normal,
        };
        out[i].y = y;
        out[i].h = h;
        y += h;
    }
    out
}

/// Total height of the roll in layout units.
pub fn height(lines: &[Line]) -> f32 {
    lines.last().map_or(0., |l| l.y + l.h)
}

/// The scroll state.
#[derive(Clone, Debug, PartialEq)]
pub struct Roll {
    pub lines: Vec<Line>,
    pub m: Metrics,
    /// layout units scrolled so far
    pub scrolled: f32,
    pub speed: f32,
}

impl Roll {
    pub fn new(lines: Vec<Line>, m: Metrics) -> Self {
        Self { lines, speed: m.speed, m, scrolled: 0. }
    }
    /// Advances by `dt` seconds; `fast` while the fast input is held.
    pub fn step(&mut self, dt: f32, fast: bool) {
        let dt = if dt.is_finite() && dt > 0. { dt } else { 0. };
        self.speed = if fast { (self.speed.max(self.m.fast) * (1. + self.m.accel * dt)).min(self.m.max) } else { self.m.speed };
        self.scrolled += self.speed * dt;
    }
    /// Top of the roll in layout units from the screen top (`screen_h` layout units tall: 2160).
    pub fn top(&self, screen_h: f32) -> f32 {
        screen_h - self.scrolled
    }
    /// The last line has left the top edge.
    pub fn finished(&self, screen_h: f32) -> bool {
        self.top(screen_h) + height(&self.lines) < 0.
    }
}

/// The templates of the installed widget.
pub struct Templates {
    /// the widget's left edge in layout units (rect.x + anchor.x * width)
    pub x: f32,
    pub title: (f32, f32, f32, f32, Style),
    pub left: (f32, f32, f32, f32, Style),
    pub right: (f32, f32, f32, f32, Style),
    pub center: (f32, f32, f32, f32, Style),
}

impl Templates {
    pub fn of(tree: &Tree) -> Option<(Self, Metrics)> {
        let w = tree.get("Credits")?;
        let width = w.size[0];
        let rect_x = w.fields.get("rect").and_then(|r| r.get("x")).and_then(serde_json::Value::as_f64).unwrap_or(0.) as f32;
        let anchor_x = w.fields.get("anchor").and_then(|a| a.get("x")).and_then(serde_json::Value::as_f64).unwrap_or(0.) as f32;
        let t = |name: &str| -> Option<(f32, f32, f32, f32, Style)> {
            let n = tree.get(name)?;
            let r = n.fields.get("rect");
            let g = |k: &str| r.and_then(|r| r.get(k)).and_then(serde_json::Value::as_f64).unwrap_or(0.) as f32;
            Some((g("x"), g("y"), g("width"), g("height"), n.style("style")))
        };
        let d = Metrics::default();
        let num = |k: &str, v: f32| w.num(k).unwrap_or(v);
        let m = Metrics {
            title: num("titleLineHeight", d.title),
            normal: num("normalLineHeight", d.normal),
            end_of_normal: num("endOfnormalLinesHeight", d.end_of_normal),
            blank: num("blankLineHeight", d.blank),
            speed: num("normalScrollPerSecond", d.speed),
            fast: num("fastScrollPerSecond", d.fast),
            max: num("maxScrollPerSecond", d.max),
            accel: num("accelerationPercentPerSecond", d.accel),
        };
        Some((Self { x: rect_x + anchor_x * width, title: t("TitleTemplate")?, left: t("LeftTemplate")?, right: t("RightTemplate")?, center: t("CenterTemplate")? }, m))
    }

    /// Draws the visible lines of `roll`.
    pub fn draw(&self, ui: &mut Ui<'_>, roll: &Roll) {
        let px1 = ui.px(1.);
        if px1 <= 0. || ui.h <= 0. {
            return;
        }
        let screen_h = ui.h / px1;
        let top = roll.top(screen_h);
        for l in &roll.lines {
            let slot = top + l.y;
            if slot + l.h < -200. || slot > screen_h + 200. {
                continue;
            }
            let mut put = |t: &(f32, f32, f32, f32, Style), text: &str| {
                if text.is_empty() {
                    return;
                }
                let y = slot + l.h - t.3;
                let r = d2r_ui::draw::Rect::new(ui.px(self.x + t.0), ui.px(y), ui.px(t.2), ui.px(t.3));
                // a text wider than its template stays centred on it (the template rect is narrower than most names)
                let w = ui.text_width(text, &t.4).max(r.w);
                let raw_x = match t.4.h {
                    d2r_ui::text::HAlign::Center => r.x + r.w * 0.5 - w * 0.5,
                    d2r_ui::text::HAlign::Right => r.x + r.w - w,
                    d2r_ui::text::HAlign::Left => r.x,
                };
                let x = if w <= ui.w { raw_x.clamp(0., (ui.w - w).max(0.)) } else { raw_x };
                ui.text(text, &t.4, d2r_ui::draw::Rect::new(x, r.y, w, r.h));
            };
            match l.kind {
                Kind::Title => put(&self.title, &l.text),
                Kind::Normal => put(&self.center, &l.text),
                Kind::Pair => {
                    put(&self.left, &l.text);
                    put(&self.right, &l.right);
                }
                Kind::Blank => {}
            }
        }
    }
}

/// The installed credits file of `language` (`enus` for now).
pub fn file_of(tree: &Tree, language: &str) -> String {
    let name = tree.get("Credits").and_then(|n| n.str("filename")).unwrap_or("CreditsROTW.txt").to_ascii_lowercase();
    format!("data/local/ui/{language}/{name}")
}

/// The Exit button; true when clicked.
pub fn exit_button(ui: &mut Ui<'_>, tree: &Tree) -> bool {
    tree.get("ExitButton").is_some_and(|n| tree::button(ui, "cinema/credits", n, [0., 0.], true))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "*GAME TITLE - EXPANSION\r\n\r\n*STUDIO\r\n\r\n*DESIGN\r\n\r\nStudio Name\r\n\r\n*LEADERSHIP\t\r\n\r\n*Producer\r\nPerson One\r\n\r\n-autosplit:false\r\n*Team\r\nA, B, C\r\nD, E\r\n-autosplit:true\r\n";

    #[test]
    fn lines_and_heights() {
        let m = Metrics::default();
        let l = parse(SAMPLE, &m);
        assert_eq!(l[0].kind, Kind::Title);
        assert_eq!(l[0].text, "GAME TITLE - EXPANSION");
        // measured on the reference: two titles one blank line apart are 216 units apart
        assert_eq!(l[2].y - l[0].y, 216.);
        assert_eq!(l[4].y - l[2].y, 216.);
        assert_eq!((l[6].kind, l[6].h), (Kind::Normal, 54.), "a single normal line before a blank line");
        assert_eq!(l[8].text, "LEADERSHIP", "the trailing tab is not a pair");
        let team = l.iter().position(|x| x.text == "A, B, C").unwrap();
        assert_eq!((l[team].h, l[team + 1].h, l[team].autosplit), (72., 54., false));
        assert!(l.iter().all(|x| !x.text.starts_with('-')), "directives are not shown");
        assert_eq!(l.last().unwrap().text, "D, E");
    }

    #[test]
    fn decode_utf8_bom_and_latin1() {
        assert_eq!(decode(b"\xEF\xBB\xBFAlarc\xC3\xB3n"), "Alarcón");
        assert_eq!(decode(b"Bj\xF6rn"), "Björn");
    }

    #[test]
    fn scroll_and_finish() {
        let m = Metrics::default();
        let mut r = Roll::new(parse("*A\r\n\r\nb\r\n", &m), m);
        assert_eq!(height(&r.lines), 144. + 72. + 54.);
        r.step(1., false);
        assert_eq!(r.scrolled, 165.);
        assert!(!r.finished(2160.));
        for _ in 0..20 {
            r.step(1., false);
        }
        assert!(r.finished(2160.), "2160 + 270 units pass in 15 s");
        let mut f = Roll::new(Vec::new(), m);
        f.step(1., true);
        assert_eq!(f.speed, 650.);
        for _ in 0..10 {
            f.step(1., true);
        }
        assert_eq!(f.speed, 2000.);
        f.step(0.1, false);
        assert_eq!(f.speed, 165.);
        let before = f.scrolled;
        f.step(f32::NAN, true);
        f.step(-2.0, false);
        f.step(f32::INFINITY, true);
        assert_eq!(f.scrolled, before, "invalid dt must not corrupt credits scroll");
    }
}
