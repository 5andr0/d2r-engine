//! Cinematic Bestiary layout and input. The scene occupies the full output
//! even when the controls cover its edges.
use super::*;
use crate::cinematic_chrome::{self, ARROW_SIZE, ArrowState, FRAME_INSET};

#[path = "bestiary_cinematic_controls.rs"]
mod camera_controls;
pub use camera_controls::{CINEMATIC_DOLLY_STEP_HD, CinematicCameraMode, CinematicLensSettings, CinematicZoomSettings};

const HIDE_UI_KEY: usize = 0x7a; // F11
const HIDE_BUTTON: &str = "bestiary/cinematic-hide";
const STATS_TITLE: &str = "Monster Stats";
const STAGES: [(CinematicBackdrop, &str); 7] = [
    (CinematicBackdrop::Stone, "Stone"),
    (CinematicBackdrop::Chaos, "Chaos Sanctuary"),
    (CinematicBackdrop::Act(CinematicAct::I), "Act I"),
    (CinematicBackdrop::Act(CinematicAct::II), "Act II"),
    (CinematicBackdrop::Act(CinematicAct::III), "Act III"),
    (CinematicBackdrop::Act(CinematicAct::IV), "Act IV"),
    (CinematicBackdrop::Act(CinematicAct::V), "Act V"),
];

#[derive(Clone, Copy, Debug)]
pub(super) struct State {
    pub backdrop: CinematicBackdrop,
    /// Menu entry is fullscreen. Older scripted captures can still use the Compact-to-Act path.
    pub unified: bool,
    pub hidden: bool,
    pub stats: bool,
    pub yaw: f32,
    pub tilt_deg: f32,
    pub zoom: f32,
    pub capture: bool,
    pub(super) camera: [CinematicCameraMode; 5],
    pub(super) fit_epoch: u64,
    pub(super) volume_focus: Option<usize>,
    /// The focus frame shows only for Tab focus; a pointer press keeps arrow-key control without a frame.
    pub(super) volume_focus_visible: bool,
}

impl Default for State {
    fn default() -> Self {
        Self { backdrop: CinematicBackdrop::Act(CinematicAct::I), unified: false,
            hidden: false, stats: false, yaw: 0., tilt_deg: 0., zoom: 1.,
            capture: false, camera: Default::default(), fit_epoch: 0, volume_focus: None,
            volume_focus_visible: false }
    }
}

pub(super) struct Layout {
    canvas: Rect,
    left: Rect,
    right: Rect,
    inset: f32,
    scale: f32,
    /// Fullscreen header / search layout ([`super::trial`]).
    trial: super::trial::Trial,
    /// Output pixels the rail content moves down below a taller header (0 for the title strip).
    shift: f32,
    /// The header art's bottom edge, crystal included (output pixels): the search entry hangs below it.
    anchor: f32,
    /// The header's straight bottom border beside the face, used to position the search rim.
    border: f32,
    /// The search art's visible rows (fractions of its height, alpha crop of A2151).
    entry_visible: [f32; 2],
}

impl Layout {
    pub(super) fn new([w, h]: [f32; 2]) -> Self {
        let scale = h / LAYOUT_HEIGHT;
        let width = (803. * scale).min(w * 0.275);
        Self {
            canvas: Rect::new(0., 0., w, h),
            left: Rect::new(0., 0., width, h),
            right: Rect::new(w - width, 0., width, h),
            inset: (FRAME_INSET * scale).min(width * 0.15),
            scale,
            trial: super::trial::Trial::LEGACY,
            shift: 0.,
            anchor: 0.,
            border: 0.,
            entry_visible: [0., 1.],
        }
        .anchored()
    }

    fn anchored(mut self) -> Self {
        self.anchor = self.title_strip(self.left).bottom();
        self.border = self.anchor;
        self
    }

    /// The layout with a header / search choice: a header taller than the title strip moves both rails' content down
    /// by the difference (the bottom-anchored controls stay); the results rows hang below the header.
    pub(super) fn with(size: [f32; 2], trial: super::trial::Trial, assets: &Assets) -> Self {
        let mut layout = Self::new(size);
        layout.trial = trial;
        if let Some(sheet) = assets.sheet(super::trial::NAME_ENTRY)
            && let Some(bounds) = super::trial::entry_rim(&sheet) {
            layout.entry_visible = bounds;
        }
        if let Some(art) = super::trial::header_art(assets, trial.header, layout.left, layout.scale) {
            let strip = layout.title_strip(layout.left);
            layout.shift = (art.dst.bottom() + layout.px(10.) - strip.bottom()).max(0.);
            layout.anchor = art.dst.bottom();
            layout.border = art.border;
        }
        layout
    }

    fn px(&self, size: f32) -> f32 {
        size * self.scale
    }

    fn rail_gutter(&self) -> f32 {
        self.px(42.)
    }

    fn inner(&self, side: Rect) -> Rect {
        let vertical = self.inset + self.px(14.);
        // The plate spans the opening between the two painted gold edges.
        // The frame artwork stretches with the rail width independently of UI scale.
        let opening = cinematic_chrome::lower_plate(side);
        let gutter = self.rail_gutter();
        Rect::new(opening.x + gutter, side.y + vertical + self.shift, (opening.w - 2. * gutter).max(0.),
            (side.h - 2. * vertical - self.shift).max(0.))
    }

    fn inset_panel(&self, side: Rect, pad: f32) -> Rect {
        Rect::new(
            side.x + pad,
            side.y + pad,
            (side.w - 2. * pad).max(0.),
            (side.h - 2. * pad).max(0.),
        )
    }

    fn center(&self) -> Rect {
        Rect::new(
            self.left.right(),
            0.,
            (self.right.x - self.left.right()).max(0.),
            self.canvas.h,
        )
    }

    fn stats(&self) -> Rect {
        let center = self.center();
        let width = self.px(1880.).min((center.w - self.px(32.)).max(0.));
        Rect::new(
            center.x,
            self.px(140.),
            width,
            (center.h - self.px(280.)).max(0.),
        )
    }

    fn overview(&self, unified: bool) -> Rect {
        let bounds = self.stats();
        if !unified { return bounds; }
        let scale = (bounds.w / 1950.).min(bounds.h / 1635.);
        let height = 1635. * scale;
        Rect::new(bounds.x, (self.canvas.h - height) * 0.5, 1950. * scale, height)
    }

    fn stats_body(&self, frame: Rect, unified: bool) -> (Rect, Rect) {
        let (inset, top, gutter) = if unified {
            let art_scale = frame.h / 1635.;
            ((80. * art_scale).max(self.px(28.)), 168. * art_scale, self.px(40.))
        } else {
            (self.px(20.), self.px(70.), 0.)
        };
        let pad = inset + gutter;
        let gap = self.px(6.) + gutter;
        let bar_w = self.px(27.);
        let content = Rect::new(frame.x + pad, frame.y + top + gutter,
            (frame.w - 2. * pad - gap - bar_w - self.px(3.)).max(0.),
            (frame.h - top - gutter - pad).max(0.));
        let bar = Rect::new(content.right() + gap, content.y, bar_w, content.h);
        (content, bar)
    }

    pub(super) fn stats_background(&self, point: [f32; 2], unified: bool) -> bool {
        self.center().contains(point) && !self.overview(unified).contains(point)
    }

    pub(super) fn pointer_area(&self, stats: bool, unified: bool) -> Rect {
        let center = self.center();
        if stats {
            let left = self.overview(unified).right();
            Rect::new(left, center.y, (center.right() - left).max(0.), center.h)
        } else {
            center
        }
    }

    fn status_area(&self, stats: bool, unified: bool) -> Rect {
        let side = self.pointer_area(stats, unified);
        if unified && stats && side.w < self.px(400.) {
            let center = self.pointer_area(false, true);
            let top = self.overview(true).bottom() + self.px(12.);
            Rect::new(center.x, top, center.w, (center.bottom() - top).max(0.))
        } else {
            side
        }
    }

    pub(super) fn search(&self) -> Rect {
        self.catalogue("SearchInput")
    }

    fn catalogue(&self, key: &str) -> Rect {
        use super::trial::{Search, COG_SIZE, NAME_RIM_X, NAME_SIZE};
        let inner = self.inner(self.left);
        let [x, y, width] = [inner.x, inner.y, inner.w];
        let row = |top, height| Rect::new(x, y + self.px(top), width, self.px(height));
        let bar = self.px(27.);
        let gap = self.px(8.);
        let [list_left, list_right] = match self.trial.search {
            Search::Dropdown => [x, inner.right() - bar - gap],
            Search::Results => NAME_RIM_X.map(|edge| x + width * edge / NAME_SIZE[0]),
        };
        let (title, input, filter, count, list_top) = match self.trial.search {
            Search::Dropdown => (row(80., 44.), row(128., 48.), row(186., 48.), row(235., 32.), y + self.px(254.)),
            Search::Results => {
                let h = width * NAME_SIZE[1] / NAME_SIZE[0];
                let [rim_top, rim_bottom] = self.entry_visible.map(|fraction| h * fraction);
                let (input_y, gap_below) = match self.trial.header {
                    // Measured on the 2160-high reference: y=205..256 above the
                    // solid search rim, and y=338..379 between the rim and cog.
                    super::trial::Header::Tab(_) => (self.border + self.px(51.) - rim_top, self.px(41.)),
                    _ => {
                        let y = self.anchor + self.px(100.) - h * 0.5;
                        (y, (y + rim_top - self.border).max(0.))
                    }
                };
                let input = Rect::new(x, input_y, width, h);
                let cog_h = self.px(44.);
                let cog_w = cog_h * COG_SIZE[0] / COG_SIZE[1];
                let cog = Rect::new(list_right - cog_w, input_y + rim_bottom + gap_below, cog_w, cog_h);
                let count = Rect::new(list_left, cog.center()[1] - self.px(20.), (cog.x - self.px(12.) - list_left).max(0.), self.px(40.));
                (Rect::new(x, input.y, 0., 0.), input, cog, count, cog.bottom() + self.px(6. - 20.))
            }
        };
        let list_height = (inner.bottom() - list_top).max(0.);
        match key {
            "SearchTitle" => title,
            "SearchInput" => input,
            "FilterDropdown" | "FilterCog" => filter,
            "CountText" => count,
            "MonsterList" => Rect::new(
                list_left,
                list_top + self.px(20.),
                (list_right - list_left).max(0.),
                (list_height - self.px(20.)).max(0.),
            ),
            "MonsterListScrollBar" => Rect::new(
                list_right + gap,
                list_top + self.px(20.),
                bar,
                (list_height - self.px(20.)).max(0.),
            ),
            _ => unreachable!("unknown cinematic list field {key}"),
        }
    }

    fn arrow(&self) -> Rect {
        let w = self.px(ARROW_SIZE[0]).min(self.inset);
        let h = self.px(ARROW_SIZE[1]);
        // the Stats socket's gold tips on the rail border's centreline; the click target is the drawn arrow
        Rect::new(
            cinematic_chrome::info_arrow_center_x(self.left, w / ARROW_SIZE[0]) - w * 0.5,
            self.left.y + (self.left.h - h) * 0.5,
            w,
            h,
        )
    }

    fn control(&self, field: &Value) -> Rect {
        let r = rect_of(field.get("rect"));
        let inner = self.inner(self.right);
        let x = inner.x + (r.x - 1450.) * self.scale;
        let width = if r.w == 70. {
            self.px(70.)
        } else {
            (inner.right() - x).max(0.)
        };
        Rect::new(x, inner.y + self.px(r.y - 125.), width, self.px(r.h))
    }

    fn act_picker(&self) -> (Rect, Rect) {
        let right = self.inner(self.right);
        let label = Rect::new(right.x, right.y + self.px(64.), right.w, self.px(42.));
        let picker = Rect::new(right.x, label.bottom(), right.w, self.px(54.));
        (label, picker)
    }

    fn navigation(&self) -> (Rect, Rect) {
        let right = self.inner(self.right);
        let hide = Rect::new(
            right.x,
            right.bottom() - self.px(224.),
            right.w,
            self.px(94.),
        );
        let back = Rect::new(hide.x, hide.bottom() + self.px(14.), hide.w, hide.h);
        (hide, back)
    }

    pub(super) fn fullscreen_hide(&self) -> Rect {
        let close = self.fullscreen_close();
        Rect::new(close.x, close.y - close.h, close.w, close.h)
    }

    fn fullscreen_close(&self) -> Rect {
        cinematic_chrome::lower_plate(self.left)
    }

    fn title_strip(&self, side: Rect) -> Rect {
        let inner = self.inner(side);
        Rect::new(inner.x, inner.y - self.shift - self.px(14.), inner.w, self.px(78.))
    }

    fn camera_area(&self, after: Rect) -> Rect {
        let right = self.inner(self.right);
        Rect::new(right.x, after.bottom() + self.px(22.), right.w, self.px(70.))
    }

    fn rail_cell(&self, row: usize, column: usize) -> Rect {
        let inner = self.inner(self.right);
        let gutter = self.px(22.);
        let w = (inner.w - gutter) * 0.5;
        let x = inner.x + column as f32 * (w + gutter);
        let top = inner.y + self.px(489.);
        if row == 0 {
            return Rect::new(x, top, w, self.px(66.));
        }
        Rect::new(x, top + self.px(76. + (row - 1) as f32 * 208.), w, self.px(138.))
    }

    fn coloring_rows(&self, boss: bool) -> [Rect; 4] {
        let inner = self.inner(self.right);
        let h = self.px(54.);
        let bottom = cinematic_chrome::opening_bottom(self.right) - self.rail_gutter();
        if boss {
            return std::array::from_fn(|i| Rect::new(inner.x, bottom - (4 - i) as f32 * h, inner.w, h));
        }
        let side = inner.w / 12.;
        let pitch = (inner.w - side) / 10.;
        let palette = Rect::new(inner.x, bottom - side - pitch - self.px(60.), inner.w, side + pitch + self.px(60.));
        let row_height = self.px(54.);
        let pitch = row_height + self.px(9.);
        let above = |n: f32| Rect::new(inner.x, palette.y - n * pitch, inner.w, row_height);
        [above(3.), above(2.), above(1.), palette]
    }

    fn fullscreen_catalogue(&self, key: &str) -> Rect {
        let mut rect = self.catalogue(key);
        if matches!(key, "MonsterList" | "MonsterListScrollBar") {
            rect.h = (self.fullscreen_hide().y - self.px(24.) - rect.y).max(0.);
        }
        rect
    }

    fn fullscreen_control(&self, assets: &Assets, key: &str) -> Rect {
        let (row, col) = match key {
            "NrToggle" | "NrTitle" => (0, 0),
            "NrStabilizationToggle" | "NrStabilizationTitle" => (0, 1),
            "NrProfileSlider" => (1, 0),
            "NrStyleSlider" => (1, 1),
            "MonsterLightBrightness" => (2, 0),
            "MonsterLightDistance" => (2, 1),
            "MapLightBrightness" => (3, 0),
            "MapLightReflections" => (3, 1),
            _ => {
                let mut rect = self.control(&assets.fields(LAYOUT, key));
                rect.y -= self.px(match key {
                    "WeaponTitle" | "WeaponDropdown" => 14.,
                    "SoundsTitle" | "SoundsDropdown" => 28.,
                    _ => 0.,
                });
                return rect;
            }
        };
        let cell = self.rail_cell(row, col);
        if row != 0 { return cell; }
        let w = self.px(70.);
        if key.ends_with("Toggle") {
            Rect::new(cell.x, cell.y, w, cell.h)
        } else {
            let offset = w + self.px(6.);
            Rect::new(cell.x + offset, cell.y, cell.w - offset, cell.h)
        }
    }

    fn volume_areas(&self) -> [Rect; 2] {
        [self.rail_cell(4, 0), self.rail_cell(4, 1)]
    }

}

fn button(ui: &mut Ui, key: &str, area: Rect, label: &str, enabled: bool) -> bool {
    let sheet = "PauseMenu\\PauseButton";
    let Some(sprite) = ui.sheet(sheet) else {
        return false;
    };
    let scale = (area.w / sprite.frame_w as f32)
        .min(area.h / sprite.h as f32)
        .min(ui.scale);
    let point = [
        area.right() - sprite.frame_w as f32 * scale,
        area.y + (area.h - sprite.h as f32 * scale) * 0.5,
    ];
    let style = st(&f(ui, "AnimTitle"), "style");
    let full_scale = std::mem::replace(&mut ui.scale, scale);
    let result = ui
        .button(
            key,
            sheet,
            Frames {
                normal: 0,
                pressed: 1,
                disabled: 2,
                hovered: 3,
            },
            point,
            label,
            &style,
            enabled,
            false,
            None,
        )
        .clicked;
    ui.scale = full_scale;
    result
}

/// The size factor [`draw_fitted_title`] applies: the label shrinks to fit `area`, never grows, and stays at or below
/// `cap` output pixels per em when given.
fn fitted_title_factor(ui: &Ui, label: &str, area: Rect, style: &Style, cap: Option<f32>) -> f32 {
    let width = ui.text_width(label, style).max(1.);
    let height = crate::text::em_px(style.size, ui.scale);
    let fit = ((area.w - ui.px(10.)) / width).min((area.h - ui.px(6.)) / height).clamp(0., 1.);
    cap.map_or(fit, |cap| fit.min((cap / height).max(0.)))
}

fn draw_fitted_title(ui: &mut Ui, label: &str, area: Rect, style: Style, cap: Option<f32>) {
    let mut style = style.align(HAlign::Center, VAlign::Center);
    let factor = fitted_title_factor(ui, label, area, &style, cap);
    style.size *= factor;
    style.kerning *= factor;
    ui.push_clip(area);
    ui.text(label, &style, area);
    ui.pop_clip();
}

/// AUTHORED: 2 px southeast shadow at the 328 px opening (retail Character title example); colour SOURCE
/// `DefaultDropShadow` (black, alpha 200).
const TRIAL_TITLE_SHADOW: f32 = 2.;

/// Title cap (human order 2026-11-26): the rail and section titles on both sides of the Bestiary are drawn no larger
/// than the Monster Stats title as it is actually drawn (output pixels per em); long titles still shrink to fit.
fn stats_title_em(ui: &Ui, layout: &Layout, unified: bool) -> f32 {
    let frame = layout.overview(unified);
    if unified {
        let title = f(ui, "Title");
        let style = st(&title, "style");
        let area = stats_title_area(&title, frame);
        crate::text::em_px(style.size, ui.scale) * fitted_title_factor(ui, STATS_TITLE, area, &style, None)
    } else {
        crate::text::em_px(st(&f(ui, "InfoText"), "headStyle").size, ui.scale)
    }
}

/// Where the fullscreen Monster Stats title goes on the overview frame art.
fn stats_title_area(title: &Value, frame: Rect) -> Rect {
    let source = rect_of(title.get("rect"));
    let art_scale = frame.h / 1635.;
    let margin = 148. * art_scale;
    Rect::new(frame.x + margin, frame.y + source.y * art_scale, (frame.w - 2. * margin).max(0.), source.h * art_scale)
}

/// The rail header: the shipping title strip, or the layout's trial art with the title on its face.
/// `cap` limits the title's output pixels per em ([`stats_title_em`]).
fn draw_header(ui: &mut Ui, layout: &Layout, side: Rect, label: &str, crystal_pink: Option<&mut bool>, cap: f32) {
    match super::trial::header_art(ui.assets, layout.trial.header, side, layout.scale) {
        Some(art) => {
            ui.image_part(&art.sheet, art.frame, art.src, art.dst, [1.; 4]);
            if layout.trial.header == super::trial::Header::Tab(0)
                && let Some(pink) = crystal_pink
                && let Some(overlay) = ui.assets.bestiary_crystal.clone()
            {
                let [x, y] = ui.input.cursor;
                let inside = ui.st.open_dropdown.is_none() && crate::title_crystal::hit(&overlay, art.dst, x, y);
                if ui.interact(id(&["bestiary/title-crystal"]), art.dst, inside).clicked {
                    *pink = !*pink;
                    ui.sounds.push("cursor_lobby_gem_hd".into());
                }
                if *pink { ui.image_in(&overlay, 0, art.dst, [1.; 4]); }
            }
            let fields = ui.assets.fields("characterstatspanelhd.json", "StatsPanelTitle");
            let k = cinematic_chrome::opening(side).w / super::trial::TITLE_OPENING;
            draw_trial_title(ui, label, art.text, art.em.min(cap), k, st(&fields, "style"));
        }
        None => draw_character_title(ui, label, layout.title_strip(side), cap),
    }
}

/// Where a header title goes: pixels per em after fitting, its ink box and pen (baseline origin), the shadow offset.
#[derive(Clone, Copy, Debug)]
pub(super) struct TitleFit {
    pub em: f32,
    /// Ink bounds `[x0, y0, x1, y1]` in output pixels at the placed pen.
    pub ink: [f32; 4],
    pub pen: [f32; 2],
    pub shadow: f32,
}

/// The header title on `face`: `em` pixels per em unless the measured ink plus the southeast shadow exceeds the face,
/// then shrunk until it fits (the whole name stays visible); centred by its ink, raised [`super::trial::TITLE_RAISE`].
/// `k` = the opening against the 328 px reference.
pub(super) fn title_fit(fonts: &crate::text::Fonts, label: &str, face: Rect, em: f32, k: f32, style: &Style) -> Option<TitleFit> {
    let shadow = TRIAL_TITLE_SHADOW * k;
    let max_px = em.floor() as u32;
    let fits = |ink: [f32; 4]| ink[2] - ink[0] + shadow <= face.w && ink[3] - ink[1] + shadow <= face.h;
    let measure = |px: u32| fonts.ink(style.face, px as f32, style.kerning, label);
    if max_px == 0 {
        return None;
    }
    let full_ink = measure(max_px)?;
    let (px, ink) = if fits(full_ink) {
        (max_px, full_ink)
    } else {
        let mut best = None;
        let (mut low, mut high) = (1, max_px - 1);
        while low <= high {
            let mid = low + (high - low) / 2;
            let bounds = measure(mid)?;
            if fits(bounds) {
                best = Some((mid, bounds));
                low = mid + 1;
            } else {
                high = mid - 1;
            }
        }
        best?
    };
    let em = px as f32;
    let [cx, cy] = face.center();
    let pen = [cx - (ink[0] + ink[2]) * 0.5, cy - (ink[1] + ink[3]) * 0.5 - super::trial::TITLE_RAISE * k];
    Some(TitleFit { em, ink: [pen[0] + ink[0], pen[1] + ink[1], pen[0] + ink[2], pen[1] + ink[3]], pen, shadow })
}

/// Header title: gold over a dark southeast shadow ([`title_fit`]). Returns the drawn em.
fn draw_trial_title(ui: &mut Ui, label: &str, face: Rect, em: f32, k: f32, style: Style) -> f32 {
    let Some(fit) = title_fit(&*ui.fonts, label, face, em, k, &style) else { return 0. };
    let (ascent, descent) = ui.fonts.metrics(style.face, fit.em);
    let mut style = style.align(HAlign::Left, VAlign::Top);
    let scale = ui.scale.max(f32::EPSILON);
    style.size = fit.em / (scale * crate::text::PX_PER_POINT);
    let shadow = fit.shadow / scale;
    style.shadow = Some(([0., 0., 0., 200. / 255.], [shadow, shadow]));
    ui.text(label, &style, Rect::new(fit.pen[0], fit.pen[1] - ascent, fit.ink[2] - fit.pen[0] + 1., ascent - descent));
    fit.em
}

fn draw_character_title(ui: &mut Ui, label: &str, strip: Rect, cap: f32) {
    let fields = ui.assets.fields("characterstatspanelhd.json", "StatsPanelTitle");
    let area = cinematic_chrome::draw_character_title_strip(ui, strip);
    draw_fitted_title(ui, label, area, st(&fields, "style"), Some(cap));
}

fn paint_fullscreen_button(ui: &mut Ui, area: Rect, label: &str, enabled: bool, response: crate::ui::Resp) {
    let field = ui.assets.fields("characterselectpanelhd.json", "CreateCharacter");
    let Some(sheet) = field["filename"].as_str().and_then(|name| ui.sheet(name)) else { return };
    let frame = if !enabled { 2 } else if response.held { 1 } else if response.hovered { 3 } else { 0 };
    cinematic_chrome::draw_plate(ui, area);
    let area = cinematic_chrome::button_face(area);
    ui.image_in(&sheet, frame, area, [1.; 4]);
    ui.text(label, &style::button_text(&field).align(HAlign::Center, VAlign::Center), area);
    if response.clicked && let Some(sound) = field["sound"].as_str() {
        ui.sounds.push(sound.to_owned());
    }
}

fn draw_volume_controls(ui: &mut Ui, b: &mut Bestiary, parts: &crate::ui::SliderParts, areas: [Rect; 2], keys: &[usize]) {
    let state = b.cinematic.as_mut().unwrap();
    let enabled = ui.st.open_dropdown.is_none();
    if ui.input.pressed {
        state.volume_focus = if enabled { areas.iter().position(|row| row.contains(ui.input.cursor)) } else { None };
        state.volume_focus_visible = false;
    }
    let before = b.preview_volumes;
    let mut volumes = [i32::from(before.effects_pct), i32::from(before.ambience_pct)];
    if enabled {
        for key in keys {
            if *key == 0x09 { // Tab
                state.volume_focus = match state.volume_focus {
                    None => Some(0),
                    Some(0) => Some(1),
                    Some(_) => None,
                };
                state.volume_focus_visible = state.volume_focus.is_some();
                b.search_focused = false;
                b.search_focused_before_press = false;
            } else if let Some(index) = state.volume_focus {
                let value = &mut volumes[index];
                *value = match *key {
                    0x25 => (*value - 1).max(0), // Left
                    0x27 => (*value + 1).min(100), // Right
                    0x24 => 0, // Home
                    0x23 => 100, // End
                    _ => *value,
                };
            }
        }
    }
    for (index, name) in ["PreviewEffectsVolume", "PreviewAmbienceVolume"].into_iter().enumerate() {
        let area = areas[index];
        sidebar_slider(ui, parts, area, name, &mut volumes[index], [0, 100], enabled, SliderLabels::AboveAndBelow, "100%", |value| format!("{value}%"));
        if enabled && state.volume_focus_visible && state.volume_focus == Some(index) {
            border(ui, area, [0.70, 0.58, 0.36, 0.85]);
        }
    }
    let after = BestiaryVolumes { effects_pct: volumes[0] as u8, ambience_pct: volumes[1] as u8 };
    if after != before {
        b.preview_volumes = after;
        b.preview_volume_edit = Some(after);
    }
}

fn enter_area(origin: [f32; 2], scale: f32) -> Rect {
    Rect::new(
        origin[0] + 1400. * scale,
        origin[1] + 42. * scale,
        392. * scale,
        96. * scale,
    )
}

pub(super) fn enter_button(ui: &mut Ui, b: &mut Bestiary, origin: [f32; 2]) {
    if !b.cinematic_available || !b.view_attached || b.hero_showcase.is_some() {
        return;
    }
    let area = enter_area(origin, ui.scale);
    let enabled = b.sel.as_ref().is_some_and(|sel| sel.info.hd_dir.is_some());
    if button(
        ui,
        "bestiary/cinematic-enter",
        area,
        "Cinematic View",
        enabled,
    ) && cinematic_chrome::preload(ui.assets)
    {
        b.cinematic = Some(State::default());
        b.cinematic_lens = None;
        b.set_cinematic_zoom_min(1.);
        b.search_focused = false;
        b.search_focused_before_press = false;
        ui.st.open_dropdown = None;
    }
}

pub(super) fn draw(ui: &mut Ui, b: &mut Bestiary, keys: &[usize]) -> Action {
    if b.cinematic_viewport.is_none() {
        cinematic_chrome::preload(ui.assets);
    }
    let state = b.cinematic.as_mut().expect("cinematic layout is active");
    let unified = state.unified;
    if keys.contains(&HIDE_UI_KEY) {
        state.hidden = !state.hidden;
        state.volume_focus = None;
        b.search_focused = false;
        b.search_focused_before_press = false;
        ui.st.open_dropdown = None;
        ui.st.active = None;
    }
    let layout = Layout::with([ui.w, ui.h], if unified { b.trial } else { super::trial::Trial::LEGACY }, ui.assets);
    ui.fill(layout.canvas, [0., 0., 0., 1.]);
    let quads_from = ui.list.quads.len();
    let mut leave = false;

    let hide = layout.fullscreen_hide();
    let hide_enabled = ui.st.open_dropdown.is_none();
    let dismissing_dropdown = !hide_enabled && ui.input.pressed;
    if state.stats && !state.hidden && hide_enabled && ui.input.pressed
        && layout.stats_background(ui.input.cursor, unified)
    {
        state.stats = false;
        ui.consumed = true;
    }
    let hide_id = id(&[HIDE_BUTTON]);
    let toggle = if unified && (!state.hidden || hide.contains(ui.input.cursor) || ui.st.active == Some(hide_id)) {
        let response = ui.interact(hide_id, hide, hide_enabled);
        if response.clicked {
            state.hidden = !state.hidden;
            state.volume_focus = None;
            b.search_focused = false;
            b.search_focused_before_press = false;
        }
        response
    } else {
        crate::ui::Resp::default()
    };
    if !state.hidden {
        for frame in [layout.left, layout.right] {
            ui.fill(layout.inset_panel(frame, ui.px(FRAME_INSET)), [0., 0., 0., 0.66]);
            cinematic_chrome::draw_panel_frame(ui, frame);
        }
        let left = layout.inner(layout.left);
        let right = layout.inner(layout.right);
        let title_cap = stats_title_em(ui, &layout, unified);
        let title = cap_style(ui, st(&f(ui, "NameText"), "style"), Some(title_cap));
        if unified {
            let name = f(ui, "Title");
            let label = ui.assets.text(name["text"].as_str().unwrap_or("Bestiary"));
            draw_header(ui, &layout, layout.left, &label, Some(&mut b.crystal_pink), title_cap);
        } else {
            ui.text("Cinematic View", &title, Rect::new(left.x, left.y, left.w, ui.px(58.)));
        }

        let look = drop_look(ui, &f(ui, "FilterDropdown"));
        if layout.trial.search == super::trial::Search::Dropdown {
            draw_filter(ui, b, &look, layout.catalogue("FilterDropdown"));
        } else {
            draw_filter_cog(ui, b, &look, layout.catalogue("FilterCog"));
        }
        draw_catalogue(ui, b, &|key| if unified { layout.fullscreen_catalogue(key) } else { layout.catalogue(key) });

        let arrow = layout.arrow();
        let overview = b.sel.is_some() && b.hero_showcase.is_none();
        let response = ui.interact(id(&["bestiary/cinematic-stats"]), arrow, overview && ui.st.open_dropdown.is_none());
        let expanded = &mut b.cinematic.as_mut().unwrap().stats;
        if response.clicked {
            *expanded = !*expanded;
        }
        cinematic_chrome::draw_info_arrow(
            ui,
            arrow,
            ArrowState {
                hovered: response.hovered,
                pressed: response.held,
                expanded: *expanded,
            },
        );

        let (act_label, act_field) = layout.act_picker();
        let stage_style = cap_style(ui, st(&f(ui, "StageTitle"), "style"), Some(title_cap));
        ui.text(if unified { "Preview Stage" } else { "Act scene" }, &stage_style, act_label);
        let stages = if unified { &STAGES[..] } else { &STAGES[2..] };
        let picks: Vec<_> = stages
            .iter()
            .map(|&(_, label)| Pick::item(label.into(), label.into()))
            .collect();
        let backdrop = b.cinematic.as_ref().unwrap().backdrop;
        let mut stage = stages.iter().position(|&(candidate, _)| candidate == backdrop).unwrap_or(0);
        if pick_dropdown(
            ui,
            "bestiary/cinematic-act",
            &look,
            act_field,
            &mut stage,
            &picks,
            true,
        ) {
            let backdrop = stages[stage].0;
            if backdrop.act().is_some() {
                b.choose_hero_showcase(None);
            }
            let state = b.cinematic.as_mut().unwrap();
            state.backdrop = backdrop;
            state.zoom = 1.;
            state.tilt_deg = 0.;
            b.cinematic_lens = None;
            b.set_cinematic_zoom_min(1.);
        }

        let assets = ui.assets;
        let area = |key: &str| {
            if unified { layout.fullscreen_control(assets, key) } else { layout.control(&assets.fields(LAYOUT, key)) }
        };
        let actor_title = draw_actor_controls(ui, b, &look, &area, Some(title_cap));
        draw_actor_titles(ui, actor_title, &area, Some(title_cap));
        let mut parts = crate::options::slider_parts(ui);
        parts.value_style.color[3] = 0.;
        let labels = if unified { SliderLabels::AboveAndBelow } else { SliderLabels::Inline };
        let was_blocked = ui.blocked;
        ui.blocked |= dismissing_dropdown || ui.st.open_dropdown.is_some();
        if unified && overview {
            refresh_modifier_controls(ui, b);
            if let Some(selected) = b.sel.as_ref().filter(|_| b.modifiers.coloring != super::modifiers::Coloring::Hidden) {
                let named = selected.info.entry.kind == data::EntryKind::SuperUnique;
                let rows = layout.coloring_rows(b.modifiers.coloring == super::modifiers::Coloring::Difficulty);
                b.modifiers.draw_coloring(ui, rows, named);
            }
        }
        if unified { parts.height_scale = 1.5; }
        draw_nr_controls(ui, b, &parts, &area, labels);
        let backdrop = b.cinematic.as_ref().unwrap().backdrop;
        let local_stage = backdrop.local_stage().is_some();
        draw_light_controls(ui, &mut b.lighting, &parts, &area, unified.then_some(local_stage), labels);
        let after = if unified { layout.volume_areas()[0] } else { area("MonsterLightDistance") };
        let controls = layout.camera_area(after);
        if local_stage {
            let row = Rect::new(controls.x, controls.bottom(), controls.w, layout.px(54.));
            draw_hero_selector(ui, b, row);
        }
        let label = b.hero_showcase.map(|hero| hero.label().to_owned()).or_else(|| {
            b.catalogue().and_then(|c| Some(c.entries.get(b.sel.as_ref()?.entry)?.label()))
        }).unwrap_or_else(|| "Select a monster".into());
        if unified {
            draw_header(ui, &layout, layout.right, &label, None, title_cap);
        } else {
            let heading = Rect::new(right.x, right.y, right.w, ui.px(58.));
            ui.text(&fit(ui, &label, &title, heading.w), &title, heading);
        }

        let serial = b.preview_serial();
        let state = b.cinematic.as_mut().unwrap();
        if !state.capture && let Some(act) = backdrop.act() {
            let readout = b.cinematic_lens.filter(|&(scene, selection, _)| {
                scene == act && selection == serial
            }).map(|(_, _, lens)| lens);
            camera_controls::draw(ui, controls, &mut state.camera[act as usize], &mut state.zoom, readout, &mut state.fit_epoch);
        } else if local_stage && camera_controls::reset_button(ui, controls, ui.st.open_dropdown.is_none()) {
            state.zoom = 1.;
            state.tilt_deg = 0.;
            state.fit_epoch = state.fit_epoch.wrapping_add(1);
        }
        if unified {
            draw_volume_controls(ui, b, &parts, layout.volume_areas(), keys);
            let close = layout.fullscreen_close();
            let enabled = ui.st.open_dropdown.is_none();
            let response = ui.interact(id(&["bestiary/cinematic-return"]), close, enabled);
            paint_fullscreen_button(ui, close, "Close", enabled, response);
            leave = response.clicked;
        } else {
            let (hide, back) = layout.navigation();
            leave = button(ui, "bestiary/cinematic-return", back, "Return to Bestiary", true);
            if button(ui, HIDE_BUTTON, hide, "Hide UI (F11)", true) {
                let state = b.cinematic.as_mut().unwrap();
                state.hidden = true;
                state.volume_focus = None;
            }
        }
        ui.blocked = was_blocked;
        let stats = b.cinematic.as_ref().unwrap().stats;
        if stats && overview && b.hero_showcase.is_none() {
            draw_stats(ui, b, &layout);
        }
        if response.hovered {
            tooltip(ui, arrow, STATS_TITLE, &f(ui, "InfoText"), 380.);
        }
    }

    let state = b.cinematic.unwrap();
    if unified && (!state.hidden || hide.contains(ui.input.cursor)) {
        let label = if state.hidden { "Show UI (F11)" } else { "Hide UI (F11)" };
        paint_fullscreen_button(ui, hide, label, hide_enabled, toggle);
    }
    let act = state.backdrop.act();
    let (_, _, mut request) =
        current_preview(ui, b, layout.canvas, layout.canvas, quads_from, act);
    if let Some(preview) = &mut request {
        preview.set_camera(state.yaw, state.tilt_deg, state.zoom);
    }
    let safe_scene = layout.center();
    b.cinematic_viewport = Some(CinematicViewport {
        backdrop: state.backdrop,
        rect: layout.canvas,
        safe_scene,
        quads_from,
        camera: act.filter(|_| !state.capture).map(|act| state.camera[act as usize]),
        camera_safe_x: safe_scene.w / layout.canvas.w.max(1.),
        fit_epoch: state.fit_epoch,
    });
    if !state.hidden {
        let center = layout.status_area(state.stats, state.unified);
        ui.push_clip(center);
        draw_preview_status(ui, b, &request, center);
        ui.pop_clip();
    }
    b.preview = request;
    if leave {
        b.cinematic = None;
        b.search_focused = false;
        ui.st.open_dropdown = None;
        if unified {
            return Action::Close;
        }
    }
    Action::None
}

fn draw_stats(ui: &mut Ui, b: &mut Bestiary, layout: &Layout) {
    let unified = b.cinematic.is_some_and(|state| state.unified);
    let frame = layout.overview(unified);
    let field = f(ui, "InfoText");
    if unified {
        cinematic_chrome::draw_overview_frame(ui, frame);
        let title = f(ui, "Title");
        let title_area = stats_title_area(&title, frame);
        draw_fitted_title(ui, STATS_TITLE, title_area, st(&title, "style"), None);
    } else {
        ui.fill(frame, [0.02, 0.02, 0.02, 0.96]);
        border(ui, frame, [0.55, 0.47, 0.32, 1.]);
        let pad = ui.px(20.);
        let head = Rect::new(frame.x + pad, frame.y + pad, frame.w - 2. * pad, ui.px(50.));
        ui.text(STATS_TITLE, &st(&field, "headStyle"), head);
    }
    let (content, bar) = layout.stats_body(frame, unified);
    let (range, tiers, selection) = refresh_stats_lines(ui, b);
    let herald_h = if tiers > 0 { 56. } else { 0. };
    let controls_height = ui.px(206. + herald_h);
    let modifier_height = b.modifiers.stats_height(ui, unified);
    let height = controls_height + modifier_height;
    let page = layout_page(ui, &field, content.w, height, &b.lines.as_ref().unwrap().1);
    let scroll = "bestiary/cinematic-info";
    let mark = id(&["bestiary/cinematic-info-selection"]);
    if ui.st.scroll.get(&mark).copied() != Some(selection as f32) {
        ui.st.scroll.insert(mark, selection as f32);
        ui.st.scroll.remove(&id(&[scroll]));
    }
    let parts = scroll_parts(&f(ui, "ContentScrollBar"));
    let blocked = ui.blocked;
    ui.blocked |= ui.st.open_dropdown.is_some();
    let offset = ui.scroll(scroll, &parts, content, page.height, bar);
    let y = content.y - offset;
    ui.push_clip(content);
    if let Some(top) = page.stats_y {
        let origin = y + top;
        let unit = ui.scale;
        let width = content.w;
        let row = |x, y, w, h| Rect::new(content.x + x, origin + y * unit, w, h * unit);
        draw_stat_controls(ui, b, range, tiers, &|key| match key {
            "DifficultyPlayers" => row(0., 0., width, 68.),
            "HeraldSelector" => row(0., 70., width, 54.),
            "TerrorToggle" => row(0., 70. + herald_h, 70. * unit, 62.),
            "TerrorTitle" => row(80. * unit, 70. + herald_h, (width - 80. * unit).max(0.), 62.),
            "TerrorSlider" => row(0., 134. + herald_h, width, 64.),
            _ => unreachable!("unknown cinematic stats field {key}"),
        });
        ui.blocked = blocked;
        b.modifiers.draw_stats(ui, Rect::new(content.x, origin + controls_height, width, modifier_height), unified);
    }
    ui.blocked = blocked;
    paint_page(ui, &field, content.x, y, content, &page);
    ui.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        assets::GameReader,
        draw::DrawList,
        overlay::{Overlay, Screen},
        ui::Input,
    };

    /// Opens the page in its windowed state. Since 68c7b175f (the shipped client tree 9ebf6f92)
    /// `Overlay::open(Screen::Bestiary)` enters the unified fullscreen Stone page for every
    /// opener, as the pause menu did before. The checks that call this measure the windowed page
    /// and its cinematic entry, so they leave the fullscreen state the open created, before the
    /// catalogue load can select the opening actor.
    fn open_windowed(overlay: &mut Overlay) {
        overlay.open(Screen::Bestiary);
        assert!(overlay.bestiary.cinematic.is_some_and(|state| state.unified), "a direct open enters the unified fullscreen page");
        overlay.bestiary.cinematic = None;
    }

    fn click(overlay: &mut Overlay, at: [f32; 2], [w, h]: [u32; 2]) -> DrawList {
        overlay.frame(
            &Input {
                cursor: at,
                down: true,
                pressed: true,
                ..Default::default()
            },
            w,
            h,
        );
        overlay
            .frame(
                &Input {
                    cursor: at,
                    released: true,
                    ..Default::default()
                },
                w,
                h,
            )
            .list
    }

    fn proof(overlay: &Overlay, list: &DrawList, name: &str) {
        proof_at(overlay, list, name, [1920, 1080]);
    }

    fn proof_at(overlay: &Overlay, list: &DrawList, name: &str, [width, height]: [u32; 2]) {
        let Some(dir) = std::env::var_os("D2R_CINEMATIC_UI_PROOF") else {
            return;
        };
        let path = std::path::PathBuf::from(dir).join(name);
        let mut rgba = vec![255; (width * height * 4) as usize];
        for pixel in rgba.chunks_exact_mut(4) {
            pixel[..3].fill(38);
        }
        crate::draw::raster(list, overlay.glyphs(), &mut rgba, width, height);
        let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgba)
            .unwrap();
    }

    fn verify_paired_rail(overlay: &mut Overlay, layout: &Layout, [w, h]: [u32; 2]) {
        let size = [w, h];
        overlay.bestiary.set_nr_controls(true, 0, 0, true, true);
        overlay.bestiary.set_nr_stabilization(true, None);
        let idle = Input { cursor: [-1., -1.], ..Default::default() };
        let frame = overlay.frame(&idle, w, h).list;
        proof_at(overlay, &frame, &format!("paired-rail-{w}x{h}.png"), size);
        let mut last_value_bottom = [None; 2];
        for (index, (heading, value)) in [
            ("NR Profile", "Default"), ("NR Style", "A"),
            ("Monster Brightness", "100%"), ("Light Distance", "16 HD"),
            ("Map Brightness", "100%"), ("Map Reflections", "100%"),
            ("Effects Volume", "100%"), ("Ambience Volume", "35%"),
        ].into_iter().enumerate() {
            let cell = layout.rail_cell(1 + index / 2, index % 2);
            let (title, _, readout) = SliderLabels::AboveAndBelow.bands(cell);
            for (band, label) in [(title, heading), (readout, value)] {
                let glyphs: Vec<_> = frame.quads.iter().filter(|q| {
                    matches!(q.tex, crate::draw::Tex::Glyphs) && q.tint[0] > 0.
                        && band.contains([q.dst[0] + q.dst[2] * 0.5, q.dst[1] + q.dst[3] * 0.5])
                }).collect();
                assert_eq!(glyphs.len(), label.chars().filter(|c| !c.is_whitespace()).count(), "{w} {label}");
                let left = glyphs.first().unwrap().dst[0];
                let last = glyphs.last().unwrap().dst;
                let right = last[0] + last[2];
                assert!(left >= cell.x - 1. && right <= cell.right() + 1., "{w} {label}: {left}..{right} in {cell:?}");
                if band == readout {
                    assert!(right > cell.right() - 5., "{label} right edge");
                    last_value_bottom[index % 2] = glyphs.iter().map(|q| q.dst[1] + q.dst[3]).reduce(f32::max);
                } else if let Some(bottom) = last_value_bottom[index % 2] {
                    let top = glyphs.iter().map(|q| q.dst[1]).reduce(f32::min).unwrap();
                    assert!(top - bottom >= layout.px(80.), "{w} {label}: gap {}", top - bottom);
                }
            }
        }
        let controls = |name| layout.fullscreen_control(&overlay.assets, name).center();
        let checks = [("NrToggle", NrEdit::Enabled(false)), ("NrTitle", NrEdit::Enabled(false)),
            ("NrStabilizationToggle", NrEdit::Stabilization(false)), ("NrStabilizationTitle", NrEdit::Stabilization(false))]
            .map(|(key, edit)| (controls(key), edit));
        for (point, edit) in checks {
            click(overlay, point, size);
            assert_eq!(overlay.bestiary.take_nr_edit(), Some(edit));
        }
        // Address stops by the actual travel of the thumb in each rendered control.
        let indicator = overlay.assets.sheet(r"PauseMenu\HorizontalIndicator").unwrap();
        let centers = |draw: &DrawList| [0, 1].map(|column| {
            let cell = layout.rail_cell(1, column);
            draw.quads.iter().find_map(|q| {
                let at = [q.dst[0] + q.dst[2] * 0.5, q.dst[1] + q.dst[3] * 0.5];
                (matches!(&q.tex, crate::draw::Tex::Sheet(s) if Arc::ptr_eq(s, &indicator))
                    && cell.contains(at)).then_some(at)
            }).expect("NR slider thumb")
        });
        let minimum = centers(&frame);
        overlay.bestiary.set_nr_controls(true, 7, 2, true, true);
        let maximum = centers(&overlay.frame(&idle, w, h).list);
        overlay.bestiary.set_nr_controls(true, 0, 0, true, true);
        for (column, (fraction, edit)) in [(4. / 7., NrEdit::Profile(4)), (0.5, NrEdit::Style(1))].into_iter().enumerate() {
            let [x, y] = minimum[column];
            assert!(maximum[column][0] > x);
            click(overlay, [x + (maximum[column][0] - x) * fraction, y], size);
            assert_eq!(overlay.bestiary.take_nr_edit(), Some(edit));
        }
        let original_light = overlay.bestiary.lighting;
        for column in 0..2 {
            click(overlay, layout.rail_cell(2, column).center(), size);
        }
        assert_ne!(overlay.bestiary.lighting.monster_brightness_pct, original_light.monster_brightness_pct);
        assert_ne!(overlay.bestiary.lighting.monster_distance_hd, original_light.monster_distance_hd);
        overlay.bestiary.lighting = original_light;

        let field = overlay.assets.fields("characterselectpanelhd.json", "ConvertCharacter");
        let icon = overlay.assets.sheet(field["filename"].as_str().unwrap()).unwrap();
        assert!(icon.name.ends_with("/frontend_convert.sprite"));
        assert_eq!((icon.frame_w, icon.h, icon.frames, icon.stride), (93, 88, 4, 93));
        let quad = |list: &DrawList| list.quads.iter().find(|q| matches!(&q.tex,
            crate::draw::Tex::Sheet(s) if Arc::ptr_eq(s, &icon))).map(|q| (q.src, q.dst)).unwrap();
        let (source, [x, y, iw, ih]) = quad(&frame);
        assert_eq!(source, icon.frame_rect(0).map(|n| n as f32));
        assert_eq!(x, layout.inner(layout.right).x);
        let icon_point = [x + iw * 0.5, y + ih * 0.5];
        let label_point = [x + iw + layout.px(20.), icon_point[1]];
        let epoch = overlay.bestiary.cinematic.unwrap().fit_epoch;
        let hovered = overlay.frame(&Input { cursor: label_point, ..Default::default() }, w, h).list;
        assert_eq!(quad(&hovered).0, icon.frame_rect(2).map(|v| v as f32));
        let held = overlay.frame(&Input { cursor: icon_point, pressed: true, down: true, ..Default::default() }, w, h).list;
        assert_eq!(quad(&held).0, icon.frame_rect(1).map(|v| v as f32));
        overlay.frame(&Input { cursor: label_point, released: true, ..Default::default() }, w, h);
        click(overlay, label_point, size);
        assert_eq!(overlay.bestiary.cinematic.unwrap().fit_epoch, epoch + 2);
        click(overlay, layout.act_picker().1.center(), size);
        let disabled = overlay.frame(&idle, w, h).list;
        assert_eq!(quad(&disabled).0, icon.frame_rect(3).map(|v| v as f32));
        if w == 1920 {
            let mut strip = DrawList::new();
            for (i, state) in [&frame, &held, &hovered, &disabled].into_iter().enumerate() {
                let [fw, fh] = icon.size();
                strip.quad(crate::draw::Tex::Sheet(icon.clone()), quad(state).0,
                    [fw * i as f32, 0., fw, fh], [1.; 4]);
            }
            proof_at(overlay, &strip, "a2159-normal-pressed-hover-disabled.png", [icon.frame_w * 4, icon.h]);
        }
        click(overlay, icon_point, size);
        assert_eq!(overlay.bestiary.cinematic.unwrap().fit_epoch, epoch + 2);
    }

    /// Once the start-up prefetch has finished, the Bestiary's first frame reads no sheet on the frame
    /// thread (each first read of an installed file took 7 to 17 ms: 131 ms in the opening frame).
    #[test]
    fn installed_opening_frame_reads_only_prefetched_sheets() {
        use crate::assets::Files;
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        use std::sync::Mutex;
        struct Recorder(GameReader, Arc<Mutex<Vec<String>>>, Arc<AtomicBool>);
        impl Files for Recorder {
            fn reads_game_files(&self) -> bool {
                self.0.reads_game_files()
            }
            fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
                if self.2.load(Relaxed) && rel.ends_with(".sprite") {
                    self.1.lock().unwrap().push(rel.to_string());
                }
                self.0.read(rel)
            }
        }
        d2r_assets::gamefiles::require();
        let reader = GameReader::new().expect("the installed game files");
        let (reads, on) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let mut overlay = Overlay::new(Box::new(Recorder(reader, reads.clone(), on.clone())), None).unwrap();
        if let Some(helper) = overlay.assets.prefetch_sheets(crate::bestiary::PREFETCH_SHEETS) {
            helper.join().unwrap();
        }
        let ([w, h], idle) = ([1920u32, 1080u32], Input { cursor: [-1., -1.], ..Default::default() });
        overlay.open(Screen::Pause);
        overlay.frame(&idle, w, h);
        on.store(true, Relaxed);
        click(&mut overlay, [w as f32 * 0.5, h as f32 * 633. / 1080.], [w, h]);
        overlay.frame(&idle, w, h);
        assert!(overlay.screen == Screen::Bestiary);
        let read = reads.lock().unwrap().clone();
        assert!(read.is_empty(), "the first Bestiary frames read {read:?} on the frame thread: add them to PREFETCH_SHEETS");
    }

    #[test]
    fn installed_fullscreen_roster_appearance_in_act_iii() {
        let reader = GameReader::new().expect("the installed game files");
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        // these checks measure the previous layout, still selectable (D2R_BESTIARY_*_TRIAL=strip / dropdown)
        overlay.bestiary.trial = super::super::trial::Trial::LEGACY;
        overlay.bestiary.wait_loaded().unwrap();
        let idle = Input { cursor: [-1., -1.], ..Default::default() };
        for [w, h] in [[1920, 1080], [960, 720]] {
            let size = [w, h];
            let layout = Layout::new(size.map(|n| n as f32));
            let [heading, rank, subtype, palette] = layout.coloring_rows(false);
            let list = layout.fullscreen_catalogue("MonsterList");
            assert!(list.bottom() + layout.px(20.) <= layout.fullscreen_hide().y);
            assert!(rank.x > layout.center().right() && heading.bottom() <= rank.y && subtype.bottom() <= palette.y);
            let camera_bottom = layout.camera_area(layout.volume_areas()[0]).y + layout.px(92.);
            let opening = cinematic_chrome::lower_plate(layout.right);
            let bottom_gap = cinematic_chrome::opening_bottom(layout.right) - palette.bottom();
            assert!((bottom_gap - (palette.x - opening.x)).abs() < 0.01);
            assert!((bottom_gap - (opening.right() - palette.right())).abs() < 0.01);
            assert!(camera_bottom < heading.y, "{w}x{h} Act IV camera stops at {camera_bottom}, Coloring starts at {}", heading.y);
            let draw = |ov: &mut Overlay| ov.frame(&idle, w, h).list;
            overlay.open(Screen::Pause);
            draw(&mut overlay); // the button-up frame that ends the Round 65 switch swallow
            click(&mut overlay, [w as f32 * 0.5, h as f32 * 633. / 1080.], size);
            draw(&mut overlay);
            assert_eq!(overlay.bestiary.view().unwrap().monstats_id, "tyrael1");
            let stage = layout.act_picker().1;
            click(&mut overlay, stage.center(), size);
            click(&mut overlay, [stage.center()[0], stage.bottom() + layout.px(43. * 4.5)], size);
            let (left, right) = {
                let mut fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
                let mut state = crate::ui::UiState::default();
                let ui = Ui::new(&overlay.assets, &mut fonts, &idle, &mut state, w, h);
                let style = st(&f(&ui, "AnimTitle"), "style");
                let label_width = ui.text_width("Champion type", &style).min(rank.w * 0.43);
                let style = super::rail_text_style(&ui, "Monster type", style, label_width);
                let name = ui.text_width("Palette Default", &style);
                let odds = ui.text_width("30% Roll Chance", &style);
                eprintln!("Palette measurement {w}x{h}: {name:.2} + {odds:.2} + {:.2} gap in {:.2}px", ui.px(8.), palette.w);
                let selectors = stat_selectors(&ui, &f(&ui, "DifficultyPlayers"));
                (ui.sheet(&selectors.left).unwrap(), ui.sheet(&selectors.right).unwrap())
            };
            let swatch = |index| super::swatches::cell(palette, index).center();
            let arrow = |frame: &DrawList, area: Rect, sheet: &Arc<crate::assets::Sheet>| {
                frame.quads.iter().find_map(|q| {
                    let [x, y, width, height] = q.dst;
                    let point = [x + width * 0.5, y + height * 0.5];
                    (area.contains(point) && matches!(&q.tex, crate::draw::Tex::Sheet(s) if Arc::ptr_eq(s, sheet))).then_some(point)
                })
            };
            let choices: Vec<_> = std::iter::once(2).chain(9..30).enumerate().map(|(i, selector)| EliteAppearanceChoice {
                selector, label: format!("Appearance {}", i + 1), colors: [[selector * 7, 160, 70]; 3], roll_weight: if selector == 2 { 9 } else { 1 },
            }).collect();
            for monster in ["zombie1", "zombie3"] {
                click(&mut overlay, layout.search().center(), size);
                assert!(overlay.key(VK_DELETE));
                for c in monster.to_ascii_uppercase().bytes() { assert!(overlay.key(c as usize)); }
                draw(&mut overlay);
                click(&mut overlay, [list.center()[0], list.y + layout.px(27.)], size);
                let normal = overlay.bestiary.view().unwrap().clone();
                assert_eq!((normal.monstats_id.as_str(), normal.rank, normal.superunique_row), (monster, Rank::Normal, None));
                assert_eq!(normal.cinematic_scene, Some(CinematicAct::III));
                let frame = draw(&mut overlay);
                let next = arrow(&frame, rank, &right).unwrap();
                let previous = arrow(&frame, rank, &left).unwrap();
                // The Ghostly checkbox sits at the centre of the subtype field, under the middle of the rank selector.
                let ghostly_at = [(next[0] + previous[0]) * 0.5, subtype.center()[1]];
                // The rail's visual rank, Ghostly and appearance never touch the Monster Stats options.
                let stats_options = overlay.bestiary.modifiers.options;
                assert_eq!(stats_options.rank, Rank::Normal);
                click(&mut overlay, swatch(21), size);
                assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, None);
                proof_at(&overlay, &frame, &format!("{monster}-normal-{w}x{h}.png"), size);
                for (expected_rank, expected_subtype) in [(Rank::Champion, None), (Rank::Unique, None)] {
                    click(&mut overlay, next, size);
                    let encounter = overlay.bestiary.view().unwrap().clone();
                    assert_eq!((encounter.rank, encounter.champion_subtype), (expected_rank, expected_subtype));
                    assert_eq!(overlay.bestiary.modifiers.visual_rank, expected_rank);
                    assert!(!overlay.bestiary.modifiers.ghostly);
                    assert_eq!(overlay.bestiary.modifiers.options, stats_options);
                    // Exercise the renderer publication boundary separately from the installed rank profile.
                    overlay.bestiary.set_elite_appearances(&encounter, &[], None);
                    draw(&mut overlay);
                    click(&mut overlay, swatch(21), size);
                    assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, None);
                    overlay.bestiary.set_elite_appearances(&normal, &choices, Some(28));
                    draw(&mut overlay);
                    click(&mut overlay, swatch(21), size);
                    assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, None, "stale normal reply");
                    overlay.bestiary.set_elite_appearances(&encounter, &choices, Some(28));
                    draw(&mut overlay);
                    click(&mut overlay, swatch(21), size);
                    let view = overlay.bestiary.view().unwrap();
                    assert_eq!((view.rank, view.champion_subtype, view.elite_appearance), (expected_rank, expected_subtype, Some(29)));
                    assert_eq!(view.serial, normal.serial);
                    assert!(!overlay.bestiary.cinematic.unwrap().stats);
                    if expected_rank == Rank::Champion {
                        let frame = draw(&mut overlay);
                        // The subtype row holds the Ghostly checkbox, not champion-type arrows.
                        assert!(arrow(&frame, subtype, &right).is_none());
                        assert!(arrow(&frame, subtype, &left).is_none());
                        let sheet = overlay.assets.sheet(super::swatches::FRAME_SHEET).unwrap();
                        let check = Rect::new(ghostly_at[0] - layout.px(20.), subtype.y, layout.px(40.), subtype.h);
                        let ghostly = arrow(&frame, check, &sheet).expect("Ghostly checkbox at the subtype field centre");
                        assert!((ghostly[0] - ghostly_at[0]).abs() < 1.);
                        click(&mut overlay, ghostly_at, size);
                        assert!(overlay.bestiary.modifiers.ghostly);
                        let view = overlay.bestiary.view().unwrap();
                        assert_eq!((view.rank, view.champion_subtype), (Rank::Champion, Some(ModifierId::GHOSTLY)));
                        assert_eq!(view.elite_appearance, Some(29), "Ghostly keeps the chosen appearance");
                        assert_eq!(overlay.bestiary.modifiers.options, stats_options);
                        let default_hover = overlay.frame(&Input { cursor: swatch(0), ..Default::default() }, w, h).list;
                        proof_at(&overlay, &default_hover, &format!("{monster}-palette-default-{w}x{h}.png"), size);
                        let ghost = draw(&mut overlay);
                        proof_at(&overlay, &ghost, &format!("{monster}-ghostly-{w}x{h}.png"), size);
                        // The label toggles the same checkbox.
                        click(&mut overlay, [subtype.x + layout.px(20.), subtype.center()[1]], size);
                        assert!(!overlay.bestiary.modifiers.ghostly);
                        assert_eq!(overlay.bestiary.view().unwrap().champion_subtype, None);
                        click(&mut overlay, ghostly_at, size);
                        assert_eq!(overlay.bestiary.view().unwrap().champion_subtype, Some(ModifierId::GHOSTLY));
                        for (i, choice) in choices.iter().enumerate() {
                            click(&mut overlay, swatch(i), size);
                            assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, Some(choice.selector));
                        }
                        assert_eq!(overlay.bestiary.modifiers.options, stats_options);
                    } else {
                        // A rank change clears Ghostly, and the checkbox is disabled outside Champion.
                        click(&mut overlay, ghostly_at, size);
                        assert!(!overlay.bestiary.modifiers.ghostly);
                        assert_eq!(overlay.bestiary.view().unwrap().champion_subtype, None);
                    }
                    if monster == "zombie3" && expected_rank == Rank::Champion {
                        let frame = draw(&mut overlay);
                        proof_at(&overlay, &frame, &format!("ghoul-appearance-{w}x{h}.png"), size);
                    }
                }
                click(&mut overlay, previous, size);
                click(&mut overlay, previous, size);
                let restored = overlay.bestiary.view().unwrap();
                assert_eq!((restored.rank, restored.champion_subtype, restored.elite_appearance), (Rank::Normal, None, None));
                if monster == "zombie1" {
                    let toggle = layout.arrow().center();
                    click(&mut overlay, toggle, size);
                    let body = layout.stats_body(layout.overview(true), true).0;
                    let rank_column = {
                        let mut state = crate::ui::UiState::default();
                        let ui = Ui::new(&overlay.assets, &mut overlay.fonts, &idle, &mut state, w, h);
                        let parts = stat_selectors(&ui, &f(&ui, "DifficultyPlayers"));
                        let (_, control, _) = modifiers::rects(&ui, body, &parts);
                        let x = control.right() - ui.sheet_px(&parts.left)[0] * 0.5;
                        Rect::new(x - 1., body.y, 2., body.h)
                    };
                    let mut stats = draw(&mut overlay);
                    for _ in 0..16 {
                        if arrow(&stats, rank_column, &right).is_some() { break; }
                        stats = overlay.frame(&Input { cursor: body.center(), wheel: -1, ..Default::default() }, w, h).list;
                    }
                    let stats_next = arrow(&stats, rank_column, &right).expect("Monster type in fullscreen Stats on Normal");
                    let visual = |overlay: &Overlay| {
                        let view = overlay.bestiary.view().unwrap();
                        (view.rank, view.champion_subtype, view.difficulty)
                    };
                    let normal_preview = (Rank::Normal, None, 0);
                    assert_eq!(visual(&overlay), normal_preview);
                    // Stats rank and modifiers change the stats key only; the preview keeps the rail's visual state.
                    click(&mut overlay, stats_next, size);
                    draw(&mut overlay);
                    assert_eq!(overlay.bestiary.modifiers.options.rank, Rank::Champion);
                    assert_eq!(overlay.bestiary.modifiers.visual_rank, Rank::Normal);
                    assert_eq!(visual(&overlay), normal_preview);
                    // The Stats champion-type drop-down is covered by verify_modifiers; set its option here.
                    overlay.bestiary.modifiers.options.slots[0] = Some(ModifierId::GHOSTLY);
                    draw(&mut overlay);
                    let (key, lines) = overlay.bestiary.lines.as_ref().unwrap();
                    assert_eq!(key.modifiers.slots[0], Some(ModifierId::GHOSTLY));
                    assert!(lines.iter().any(|line| matches!(line, Line::Table(t)
                        if t.title == "Resistances" && t.rows[0].0[0] == "80 %")));
                    assert!(!overlay.bestiary.modifiers.ghostly);
                    assert_eq!(visual(&overlay), normal_preview);
                    click(&mut overlay, stats_next, size);
                    draw(&mut overlay);
                    let options = overlay.bestiary.modifiers.options;
                    assert_eq!((options.rank, options.slots[0]), (Rank::Unique, None));
                    assert_eq!(overlay.bestiary.lines.as_ref().unwrap().0.modifiers, options);
                    assert_eq!(visual(&overlay), normal_preview);
                    // The other direction: rail rank and Ghostly with Stats closed leave the Stats options alone.
                    click(&mut overlay, toggle, size);
                    let rail = draw(&mut overlay);
                    click(&mut overlay, arrow(&rail, rank, &right).unwrap(), size);
                    click(&mut overlay, ghostly_at, size);
                    assert_eq!(visual(&overlay), (Rank::Champion, Some(ModifierId::GHOSTLY), 0));
                    assert_eq!(overlay.bestiary.modifiers.options, options);
                    click(&mut overlay, toggle, size);
                    draw(&mut overlay);
                    assert_eq!(overlay.bestiary.lines.as_ref().unwrap().0.modifiers, options);
                    assert_eq!(visual(&overlay), (Rank::Champion, Some(ModifierId::GHOSTLY), 0));
                    click(&mut overlay, toggle, size);
                }
            }
            // The Coloring difficulty drives the preview encounter and the Stats difficulty drives the
            // stats key, independently in both directions. Stats remains available for ordinary
            // monsters when the Coloring difficulty selector is absent.
            for monster in ["andariel", "baalthrone", "Corpsefire", "Baal Subject 1", "Baal Subject 2", "zombie3"] {
                click(&mut overlay, layout.search().center(), size);
                assert!(overlay.key(VK_DELETE));
                for c in monster.to_ascii_uppercase().bytes() { assert!(overlay.key(c as usize)); }
                draw(&mut overlay);
                assert!(overlay.bestiary.select_by_name(monster));
                let normal = draw(&mut overlay);
                if monster == "zombie3" {
                    click(&mut overlay, arrow(&normal, rank, &right).unwrap(), size);
                    let encounter = overlay.bestiary.view().unwrap().clone();
                    overlay.bestiary.set_elite_appearances(&encounter, &choices, Some(28));
                    draw(&mut overlay);
                    click(&mut overlay, swatch(21), size);
                    assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, Some(29));
                }
                let boss_difficulty = layout.coloring_rows(true)[3];
                let boss = matches!(monster, "andariel" | "baalthrone");
                assert_eq!(overlay.bestiary.difficulty, 0);
                let visual = if boss {
                    assert!(arrow(&normal, rank, &right).is_none());
                    assert!(arrow(&normal, subtype, &right).is_none());
                    let rail_step = arrow(&normal, boss_difficulty, &right).unwrap();
                    click(&mut overlay, rail_step, size);
                    draw(&mut overlay);
                    assert_eq!(overlay.bestiary.view().unwrap().difficulty, 1);
                    assert_eq!(overlay.bestiary.modifiers.visual_difficulty, 1);
                    assert_eq!(overlay.bestiary.difficulty, 0, "the Coloring difficulty leaves Stats alone");
                    1
                } else { 0 };
                assert_eq!(overlay.bestiary.view().unwrap().difficulty, visual);
                if matches!(monster, "Corpsefire" | "Baal Subject 1" | "Baal Subject 2") {
                    assert_eq!(overlay.bestiary.modifiers.coloring, crate::bestiary::modifiers::Coloring::Hidden);
                    assert!(arrow(&normal, boss_difficulty, &right).is_none());
                }
                let toggle = layout.arrow().center();
                let body = layout.stats_body(layout.overview(true), true).0;
                click(&mut overlay, toggle, size);
                let stats = draw(&mut overlay);
                let previous = arrow(&stats, body, &left).unwrap();
                let next = arrow(&stats, body, &right).unwrap();
                eprintln!("{w}x{h} {monster} Stats toggle {toggle:?}, difficulty arrows {previous:?}/{next:?}");
                // Stats opens on its own difficulty, not on the rail's.
                assert_eq!(overlay.bestiary.lines.as_ref().unwrap().0.difficulty, 0);
                let preview = overlay.bestiary.view().unwrap().clone();
                for (expected, point) in [(1, next), (2, next), (1, previous), (0, previous)] {
                    click(&mut overlay, point, size);
                    draw(&mut overlay);
                    assert_eq!(overlay.bestiary.lines.as_ref().unwrap().0.difficulty, expected);
                    assert_eq!(overlay.bestiary.difficulty, expected);
                    let encounter = overlay.bestiary.view().unwrap().clone();
                    assert_eq!(overlay.bestiary.modifiers.visual_difficulty, visual);
                    assert_eq!(encounter.difficulty, visual, "the Stats difficulty leaves the preview alone");
                    assert_eq!((encounter.rank, encounter.champion_subtype, encounter.elite_appearance),
                        (preview.rank, preview.champion_subtype, preview.elite_appearance));
                    if monster == "zombie3" {
                        assert_eq!(encounter.rank, Rank::Champion);
                        assert_eq!(encounter.elite_appearance, Some(29), "the preview encounter is unchanged");
                    }
                    if expected == 2 {
                        let settled = draw(&mut overlay);
                        proof_at(&overlay, &settled, &format!("{monster}-hell-stats-{w}x{h}.png"), size);
                        click(&mut overlay, toggle, size);
                        let closed = draw(&mut overlay);
                        assert!(!overlay.bestiary.cinematic.unwrap().stats);
                        assert_eq!(overlay.bestiary.view().unwrap().difficulty, visual);
                        proof_at(&overlay, &closed, &format!("{monster}-hell-stats-closed-{w}x{h}.png"), size);
                        click(&mut overlay, toggle, size);
                        draw(&mut overlay);
                        assert_eq!(overlay.bestiary.lines.as_ref().unwrap().0.difficulty, 2);
                    }
                }
                click(&mut overlay, toggle, size);
                if boss {
                    // The rail difficulty steps the preview encounter and its palette; Stats stays on Normal.
                    let rail = draw(&mut overlay);
                    let rail_next = arrow(&rail, boss_difficulty, &right).unwrap();
                    let rail_previous = arrow(&rail, boss_difficulty, &left).unwrap();
                    for (expected, point) in [(2, rail_next), (1, rail_previous), (0, rail_previous)] {
                        click(&mut overlay, point, size);
                        draw(&mut overlay);
                        let encounter = overlay.bestiary.view().unwrap().clone();
                        assert_eq!(encounter.difficulty, expected);
                        assert_eq!(overlay.bestiary.modifiers.visual_difficulty, expected);
                        assert_eq!(overlay.bestiary.difficulty, 0, "the Coloring difficulty leaves Stats alone");
                        if monster == "andariel" {
                            let catalog = overlay.bestiary.catalogue().unwrap();
                            let ms = &catalog.tables.monstats;
                            let family = ms.get(ms.find("Id", monster).unwrap(), "MonStatsEx");
                            let ms2 = &catalog.tables.monstats2;
                            let selector = ms2.int(ms2.find("Id", family).unwrap(), ["Utrans", "Utrans(N)", "Utrans(H)"][expected]);
                            assert_eq!(selector, [2, 3, 4][expected]);
                            overlay.bestiary.set_resolved_palette(&encounter, Some(selector as u8));
                        }
                        if expected == 2 {
                            let coloring = draw(&mut overlay);
                            proof_at(&overlay, &coloring, &format!("{monster}-hell-coloring-{w}x{h}.png"), size);
                            click(&mut overlay, toggle, size);
                            draw(&mut overlay);
                            assert_eq!(overlay.bestiary.lines.as_ref().unwrap().0.difficulty, 0);
                            click(&mut overlay, toggle, size);
                        }
                    }
                }
                if monster == "zombie3" {
                    // A newly fixed source policy rejects a previously valid manual choice.
                    let encounter = overlay.bestiary.view().unwrap().clone();
                    overlay.bestiary.set_elite_appearances(&encounter, &[], None);
                    draw(&mut overlay);
                    assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, None);
                }
            }
            for monster in ["Swamp Ghost", "Akara"] {
                assert!(overlay.bestiary.select_by_name(monster));
                for difficulty in 0..3 {
                    overlay.bestiary.difficulty = difficulty;
                    overlay.bestiary.modifiers.visual_difficulty = difficulty;
                    let frame = draw(&mut overlay);
                    let entry = &overlay.bestiary.sel.as_ref().unwrap().info.entry;
                    assert_eq!(entry.npc, monster == "Akara");
                    assert_eq!(overlay.bestiary.modifiers.coloring, crate::bestiary::modifiers::Coloring::Hidden);
                    assert!(arrow(&frame, rank, &right).is_none());
                    assert!(arrow(&frame, layout.coloring_rows(true)[3], &right).is_none());
                }
            }
            overlay.bestiary.difficulty = 0;
            for (monster, fixed_rank) in [("Rakanishu", Rank::Unique), ("putriddefiler3", Rank::Normal)] {
                // A Hell preview with Normal stats: the fixed rank comes from the visual difficulty's profile.
                overlay.bestiary.modifiers.visual_difficulty = 2;
                assert!(overlay.bestiary.select_by_name(monster));
                assert_eq!(overlay.bestiary.modifiers.visual_difficulty, 0);
                overlay.bestiary.modifiers.visual_difficulty = 2;
                assert!(overlay.bestiary.select_by_name(monster)); // reselecting the same row preserves Hell
                let frame = draw(&mut overlay);
                let [_, rank_row, _, difficulty_row] = layout.coloring_rows(true);
                assert!(arrow(&frame, rank_row, &right).is_none());
                let view = overlay.bestiary.view().unwrap().clone();
                assert_eq!((view.rank, view.difficulty, view.superunique_row.is_some()), (fixed_rank, 2, monster == "Rakanishu"));
                overlay.bestiary.set_elite_appearances(&view, &[], None);
                let fixed_selector = if let Some(row) = view.superunique_row {
                    overlay.bestiary.catalogue().unwrap().tables.superuniques.int(row, "Utrans(H)") as u8
                } else { 4 };
                overlay.bestiary.set_resolved_palette(&view, Some(fixed_selector));
                let fixed = draw(&mut overlay);
                proof_at(&overlay, &fixed, &format!("{monster}-fixed-{w}x{h}.png"), size);
                assert!(arrow(&fixed, difficulty_row, &left).is_none());
                assert_eq!(overlay.bestiary.view().unwrap().difficulty, 2);
                assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, None);
                assert_eq!(overlay.bestiary.difficulty, 0);
            }
            overlay.bestiary.difficulty = 0;
            overlay.bestiary.modifiers.visual_difficulty = 0;
            click(&mut overlay, layout.fullscreen_close().center(), size);
        }
    }

    #[test]
    fn installed_fullscreen_titles_stats_and_hover_toggle_at_both_sizes() {
        let reader = GameReader::new().expect("the installed game files");
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        // these checks measure the previous layout, still selectable (D2R_BESTIARY_*_TRIAL=strip / dropdown)
        overlay.bestiary.trial = super::super::trial::Trial::LEGACY;
        let character = overlay.assets.sheet(cinematic_chrome::TITLE_SHEET).unwrap();
        let window = overlay.assets.sheet(crate::ui::WINDOW_SHEET).unwrap();
        let button_field = overlay.assets.fields("characterselectpanelhd.json", "CreateCharacter");
        let button = overlay.assets.sheet(button_field["filename"].as_str().unwrap()).unwrap();
        assert_eq!(button.size(), [470., 118.]);
        assert_eq!(button.frames, 4);
        assert_eq!(window.size(), [1950., 1635.]);
        let title = overlay.assets.fields("characterstatspanelhd.json", "StatsPanelTitle");
        assert_eq!(title["text"].as_str(), Some("@minipanelchar"));
        let title_parts = |list: &DrawList, layout: &Layout| list.quads.iter().filter(|q| {
            matches!(&q.tex, crate::draw::Tex::Sheet(sprite) if Arc::ptr_eq(sprite, &character))
                && q.dst[1] < layout.title_strip(layout.right).bottom()
        }).count();
        let window_parts = |list: &DrawList| list.quads.iter().filter(|q| {
            matches!(&q.tex, crate::draw::Tex::Sheet(sprite) if Arc::ptr_eq(sprite, &window))
        }).count();
        let button_parts = |list: &DrawList| list.quads.iter().filter(|q| {
            matches!(&q.tex, crate::draw::Tex::Sheet(sprite) if Arc::ptr_eq(sprite, &button))
        }).map(|q| q.dst).collect::<Vec<_>>();
        overlay.bestiary.wait_loaded().unwrap();
        let catalogue = overlay.bestiary.catalogue().unwrap();
        let long = catalogue.entries.iter().enumerate().filter(|(_, entry)| entry.name.as_ref().is_some_and(|name| name.is_ascii()))
            .max_by_key(|(_, entry)| entry.label().len()).unwrap().0;
        let long_name = catalogue.entries[long].label();
        assert!(long_name.len() > 20);

        for [w, h] in [[1920, 1080], [960, 720]] {
            let size = [w, h];
            let px = size.map(|axis| axis as f32);
            let layout = Layout::new(px);
            let draw = |overlay: &mut Overlay| overlay.frame(&Input::default(), w, h).list;
            overlay.open(Screen::Pause);
            draw(&mut overlay); // the button-up frame that ends the Round 65 switch swallow
            click(&mut overlay, [px[0] * 0.5, px[1] * (633. / 1080.)], size);
            assert!(overlay.bestiary.select_by_name("fallen1"));
            let regular = draw(&mut overlay);
            assert_eq!(title_parts(&regular, &layout), 2);
            proof_at(&overlay, &regular, &format!("fullscreen-{w}-normal-title.png"), size);

            verify_paired_rail(&mut overlay, &layout, size);
            overlay.bestiary.select(long);
            let left_strip = layout.title_strip(layout.left);
            let right_strip = layout.title_strip(layout.right);
            let selected = draw(&mut overlay);
            for (index, strip) in [left_strip, right_strip].into_iter().enumerate() {
                let parts: Vec<_> = selected.quads.iter().filter(|q| {
                    matches!(&q.tex, crate::draw::Tex::Sheet(sprite) if Arc::ptr_eq(sprite, &character))
                        && strip.contains([q.dst[0] + q.dst[2] * 0.5, q.dst[1] + q.dst[3] * 0.5])
                }).collect();
                assert_eq!(parts.len(), 1);
                assert_eq!(parts[0].src, character.frame_rect(0).map(|v| v as f32));
                let [x, y, width, height] = parts[0].dst;
                assert!((width / character.size()[0] - height / character.size()[1]).abs() < 0.0001);
                let plate = Rect::new(x, y, width, height);
                assert!(x >= strip.x - 0.001 && plate.right() <= strip.right() + 0.001);
                let glyphs: Vec<_> = selected.quads.iter().filter(|q| matches!(q.tex, crate::draw::Tex::Glyphs)
                    && strip.contains([q.dst[0], q.dst[1]])).collect();
                let label = if index == 0 { "Bestiary" } else { &long_name };
                assert!(glyphs.len() >= label.bytes().filter(|byte| !byte.is_ascii_whitespace()).count(), "{w}: {label}");
                assert!(glyphs.iter().all(|q| q.dst[0] >= plate.x && q.dst[0] + q.dst[2] <= plate.right() + 0.01));
            }
            proof_at(&overlay, &selected, &format!("fullscreen-{w}-long-closed.png"), size);

            click(&mut overlay, layout.arrow().center(), size);
            let overview = draw(&mut overlay);
            let frame = layout.overview(true);
            let (content, scrollbar) = layout.stats_body(frame, true);
            let art_scale = frame.h / 1635.;
            let painted_inset = (80. * art_scale).max(layout.px(28.));
            let gutters = [
                content.x - frame.x - painted_inset,
                content.y - frame.y - 168. * art_scale,
                frame.bottom() - content.bottom() - painted_inset,
                frame.right() - scrollbar.right() - painted_inset - layout.px(3.),
                scrollbar.x - content.right() - layout.px(6.),
            ];
            assert!(gutters.into_iter().all(|gutter| (gutter - layout.px(40.)).abs() < 0.001));
            let hide = layout.fullscreen_hide();
            let close = layout.fullscreen_close();
            assert_eq!(window_parts(&overview), 1);
            assert!((frame.w / 1950. - frame.h / 1635.).abs() < 0.0001);
            assert!(overview.quads.iter().any(|q| q.dst == [frame.x, frame.y, frame.w, frame.h] && q.tint[3] == 1.));
            assert_eq!(frame.center()[1], px[1] * 0.5);
            assert_eq!(close, cinematic_chrome::lower_plate(layout.left));
            assert_eq!((hide.x, hide.w), (close.x, close.w));
            assert!((hide.bottom() - close.y).abs() < 0.001);
            let buttons = button_parts(&overview);
            assert_eq!(buttons.len(), 2);
            for button_rect in [hide, close] {
                assert!(buttons.iter().any(|dst| dst.iter().zip(cinematic_chrome::button_face(button_rect).arr())
                    .all(|(&actual, expected)| (actual - expected).abs() < 0.001)));
                let hovered = overlay.frame(&Input { cursor: button_rect.center(), ..Default::default() }, w, h).list;
                assert!(hovered.quads.iter().any(|q| {
                    matches!(&q.tex, crate::draw::Tex::Sheet(sprite) if Arc::ptr_eq(sprite, &button))
                        && q.src == button.frame_rect(3).map(|v| v as f32)
                }));
            }
            let status = layout.status_area(true, true);
            assert!(status.y >= frame.bottom() && status.w > layout.px(400.) && status.bottom() <= px[1]);
            assert!(!overlay.bestiary.preview_pointer_rect(px, layout.canvas).contains(hide.center()));
            proof_at(&overlay, &overview, &format!("fullscreen-{w}-long-overview.png"), size);
            if w == 1920 {
                // The difficulty selector belongs to the Stats panel. The preview keeps the
                // Coloring rail's visual difficulty.
                let visual = overlay.bestiary.modifiers.visual_difficulty;
                let next = [694., 336.];
                let previous = [471., 336.];
                click(&mut overlay, next, size);
                assert_eq!(overlay.bestiary.difficulty, 1);
                let nightmare = draw(&mut overlay);
                assert_eq!(overlay.bestiary.lines.as_ref().unwrap().0.difficulty, 1);
                assert_eq!(overlay.bestiary.modifiers.visual_difficulty, visual);
                assert_eq!(overlay.bestiary.view().unwrap().difficulty, visual);
                proof_at(&overlay, &nightmare, "fullscreen-1920-nightmare-stats.png", size);
                click(&mut overlay, next, size);
                assert_eq!(overlay.bestiary.difficulty, 2);
                draw(&mut overlay);
                assert_eq!(overlay.bestiary.view().unwrap().difficulty, visual);
                click(&mut overlay, previous, size);
                click(&mut overlay, previous, size);
                assert_eq!(overlay.bestiary.difficulty, 0);
                assert_eq!(overlay.bestiary.modifiers.visual_difficulty, visual);
            }
            click(&mut overlay, layout.act_picker().1.center(), size);
            click(&mut overlay, hide.center(), size);
            assert!(!overlay.bestiary.cinematic.unwrap().hidden, "open popup takes the first outside press");

            let first_hidden = click(&mut overlay, hide.center(), size);
            assert_eq!((title_parts(&first_hidden, &layout), window_parts(&first_hidden)), (0, 0));
            let only_toggle = vec![cinematic_chrome::button_face(hide).arr()];
            assert_eq!(button_parts(&first_hidden), only_toggle);
            assert!(overlay.bestiary.hidden_preview_button_at(px, hide.center()));
            assert!(!overlay.bestiary.hidden_preview_button_at(px, close.center()));
            assert!(!overlay.bestiary.hidden_preview_button_at(px, layout.center().center()));
            if w == 1920 { proof_at(&overlay, &first_hidden, "fullscreen-1920-first-hidden-hover.png", size); }
            let hidden = draw(&mut overlay);
            assert_eq!((title_parts(&hidden, &layout), window_parts(&hidden)), (0, 0));
            assert!(button_parts(&hidden).is_empty());
            assert!(overlay.bestiary.preview_pointer_rect(px, layout.canvas).contains(hide.center()));
            let hidden_close = click(&mut overlay, close.center(), size);
            assert!(button_parts(&hidden_close).is_empty());
            assert_eq!(overlay.screen, Screen::Bestiary);
            let rehover = overlay.frame(&Input { cursor: hide.center(), ..Default::default() }, w, h).list;
            assert_eq!(button_parts(&rehover), only_toggle);
            if w == 1920 {
                proof_at(&overlay, &hidden, "fullscreen-1920-hidden-clear.png", size);
                proof_at(&overlay, &rehover, "fullscreen-1920-hidden-rehover.png", size);
            }
            let restored_by_click = click(&mut overlay, hide.center(), size);
            assert_eq!(title_parts(&restored_by_click, &layout), 2);
            assert_eq!(window_parts(&restored_by_click), 1);
            assert!(!overlay.bestiary.hidden_preview_button_at(px, hide.center()));
            click(&mut overlay, hide.center(), size);
            assert!(overlay.key(HIDE_UI_KEY));
            let restored = draw(&mut overlay);
            assert_eq!((title_parts(&restored, &layout), window_parts(&restored)), (2, 1));
            assert_eq!(button_parts(&restored).len(), 2);
            proof_at(&overlay, &restored, &format!("fullscreen-{w}-f11-first-frame.png"), size);
            click(&mut overlay, close.center(), size);
            assert_eq!(overlay.screen, Screen::Pause);
            eprintln!("Fullscreen chrome {w}x{h}: {long_name}, Hide {:?}, Close {:?}", hide.center(), close.center());
        }
    }

    #[test]
    fn installed_ancients_coloring_and_stats_scene_click() {
        use super::super::modifiers::Coloring;
        let reader = GameReader::new().expect("the installed game files");
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        let size = [1920, 1080];
        let px = [1920., 1080.];
        overlay.open(Screen::Pause);
        click(&mut overlay, [960., 633.], size);
        overlay.bestiary.wait_loaded().unwrap();
        let catalogue = overlay.bestiary.catalogue().unwrap();
        let ancients: Vec<_> = catalogue.entries.iter().enumerate().filter_map(|(i, entry)| {
            let family = catalogue.tables.monstats.get(entry.row, "BaseId");
            matches!(family, "ancientbarb1" | "ancientstatue1").then_some(i)
        }).collect();
        assert_eq!(ancients.len(), 9); // three statues, three base combat rows, three named encounters
        for i in ancients {
            overlay.bestiary.select(i);
            // Coloring follows the rail's visual difficulty; the Stats difficulty is set alongside.
            for d in 0..3 {
                overlay.bestiary.difficulty = d;
                overlay.bestiary.modifiers.visual_difficulty = d;
                overlay.frame(&Input::default(), size[0], size[1]);
                assert_eq!(overlay.bestiary.modifiers.coloring, Coloring::Hidden);
            }
        }
        overlay.bestiary.difficulty = 0;
        overlay.bestiary.modifiers.visual_difficulty = 0;
        for (name, expected) in [("Andariel", Coloring::Difficulty), ("zombie1", Coloring::Swatches)] {
            assert!(overlay.bestiary.select_by_name(name));
            overlay.frame(&Input::default(), size[0], size[1]);
            assert_eq!(overlay.bestiary.modifiers.coloring, expected);
        }
        let layout = Layout::new(px);
        let panel = layout.overview(true);
        for outside in [[panel.center()[0], panel.y - 2.], [panel.right() + 2., panel.center()[1]],
                [panel.center()[0], panel.bottom() + 2.]] {
            click(&mut overlay, layout.arrow().center(), size);
            for inside in [panel.center(), [layout.right.center()[0], 25.], [layout.left.center()[0], 25.]] {
                assert!(!overlay.bestiary.stats_background_press(px, inside));
                click(&mut overlay, inside, size);
                assert!(overlay.bestiary.cinematic.unwrap().stats);
            }
            assert!(overlay.bestiary.stats_background_press(px, outside));
            click(&mut overlay, outside, size);
            assert!(!overlay.bestiary.cinematic.unwrap().stats);
            assert!(!overlay.bestiary.stats_background_press(px, outside));
            assert_eq!(overlay.screen, Screen::Bestiary);
        }
    }

    #[test]
    fn installed_catalogue_scroll_shows_full_rows() {
        let reader = GameReader::new().expect("the installed game files");
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        overlay.open(Screen::Pause);
        click(&mut overlay, [960., 633.], [1920, 1080]);
        overlay.bestiary.wait_loaded().unwrap();
        for size in [[1920, 1080], [3840, 2160]] {
            check_full_catalogue_page(&mut overlay, size);
        }
    }

    fn check_full_catalogue_page(overlay: &mut Overlay, size: [u32; 2]) {
        overlay.bestiary.search.clear();
        overlay.bestiary.refresh_shown();
        let layout = Layout::with(size.map(|n| n as f32), overlay.bestiary.trial, &overlay.assets);
        let list = layout.fullscreen_catalogue("MonsterList");
        let bar = layout.fullscreen_catalogue("MonsterListScrollBar");
        let input = overlay.assets.sheet(super::super::trial::NAME_ENTRY).unwrap();
        let row = overlay.assets.sheet("Lobby/JoinGame/JoinGame_Slats").unwrap();
        let down = overlay.assets.sheet(&scroll_parts(&overlay.assets.fields(LAYOUT, "MonsterListScrollBar")).down).unwrap();
        let row_height = layout.px(54.);
        let capacity = (list.h / row_height).floor() as usize;
        let check = |frame: &DrawList, count: usize| {
            let field = frame.quads.iter().find(|q| matches!(&q.tex, crate::draw::Tex::Sheet(s)
                if std::sync::Arc::ptr_eq(s, &input))).expect("visible A2151 search field");
            // Measured metal edges in the 882 px original, excluding the side ornaments.
            let [left, right] = [49., 832.].map(|x| field.dst[0] + field.dst[2] * x / 882.);
            let rows: Vec<_> = frame.quads.iter().filter(|q| matches!(&q.tex, crate::draw::Tex::Sheet(s)
                if std::sync::Arc::ptr_eq(s, &row)) && q.dst[0] < size[0] as f32 * 0.5).collect();
            assert_eq!(rows.len(), capacity.min(count));
            for (i, q) in rows.iter().enumerate() {
                assert!((q.dst[0] - left).abs() <= 1., "left row edge at {size:?}");
                assert!((q.dst[0] + q.dst[2] - right).abs() <= 1., "right row edge at {size:?}");
                assert!((q.dst[1] - (list.y + i as f32 * row_height)).abs() < 0.01);
                assert!((q.dst[3] - row_height).abs() < 0.01);
            }
            let arrow = frame.quads.iter().find(|q| matches!(&q.tex, crate::draw::Tex::Sheet(s)
                if std::sync::Arc::ptr_eq(s, &down)) && (q.dst[0] - bar.x).abs() < 0.1);
            assert_eq!(arrow.is_some(), count > capacity);
            if let Some(q) = arrow {
                assert!((q.dst[1] + q.dst[3] - (list.y + capacity as f32 * row_height)).abs() < 0.01);
            }
        };
        let total = overlay.bestiary.shown.len();
        let idle = Input::default();
        check(&overlay.frame(&idle, size[0], size[1]).list, total);
        click(overlay, [bar.center()[0], bar.y + bar.h * 0.415], size);
        check(&overlay.frame(&idle, size[0], size[1]).list, total);
        let end = Input { cursor: list.center(), wheel: -1000, ..Default::default() };
        let last = overlay.frame(&end, size[0], size[1]).list;
        check(&last, total);
        let proof = if size[1] == 1080 { "whole-rows-last-page.png" } else { "whole-rows-last-page-4k.png" };
        proof_at(overlay, &last, proof, size);
        click(overlay, [list.center()[0], list.y + (capacity as f32 - 0.5) * row_height], size);
        assert_eq!(overlay.bestiary.sel.as_ref().unwrap().entry, *overlay.bestiary.shown.last().unwrap());
        for query in ["Ancient Kaa", "no matching monster at all"] {
            overlay.bestiary.search = query.into();
            overlay.bestiary.refresh_shown();
            let count = overlay.bestiary.shown.len();
            assert!(count < capacity);
            check(&overlay.frame(&idle, size[0], size[1]).list, count);
        }
    }

    #[test]
    fn installed_title_crystal_toggles_only_on_a_masked_click() {
        let reader = GameReader::new().expect("the installed game files");
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        overlay.bestiary.trial = super::super::trial::Trial::default();
        overlay.open(Screen::Pause);
        click(&mut overlay, [960., 633.], [1920, 1080]);
        let layout = Layout::with([1920., 1080.], overlay.bestiary.trial, &overlay.assets);
        let art = super::super::trial::header_art(&overlay.assets, layout.trial.header, layout.left, layout.scale).unwrap();
        let point = |x, y| [art.dst.x + x * art.dst.w / 310., art.dst.y + y * art.dst.h / 80.];
        let gem = point(155.5, 62.5);
        let metal = point(155.5, 71.5);
        for (press, release, expected, clicks) in [
            (metal, metal, false, 0), (metal, gem, false, 0), (gem, metal, false, 0),
            (gem, gem, true, 1), (metal, metal, true, 0), (gem, gem, false, 1),
        ] {
            let down = overlay.frame(&Input { cursor: press, pressed: true, down: true, ..Input::default() }, 1920, 1080);
            assert!(!down.sounds.iter().any(|s| s == "cursor_lobby_gem_hd"));
            let up = overlay.frame(&Input { cursor: release, released: true, ..Input::default() }, 1920, 1080);
            assert_eq!(up.sounds.iter().filter(|s| s.as_str() == "cursor_lobby_gem_hd").count(), clicks);
            assert_eq!(overlay.bestiary.crystal_pink, expected);
            assert_eq!(up.list.quads.iter().any(|q| matches!(&q.tex, crate::draw::Tex::Sheet(s) if s.name == "Bestiary/TitleCrystalPink")), expected);
        }
    }

    #[test]
    fn installed_search_rows_and_stats_socket() {
        let reader = GameReader::new().expect("the installed game files");
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        // these checks measure the previous layout, still selectable (D2R_BESTIARY_*_TRIAL=strip / dropdown)
        overlay.bestiary.trial = super::super::trial::Trial::LEGACY;
        overlay.open(Screen::Pause);
        click(&mut overlay, [960., 633.], [1920, 1080]);
        overlay.bestiary.wait_loaded().unwrap();
        overlay.frame(&Input::default(), 1920, 1080);
        let cases: &[(&str, &[EncounterIcon])] = &[
            ("akara", &[TOWN_NPC]),
            ("zombie1", &[]), ("Corpsefire", &[SUPER_UNIQUE_FLAG]), ("radament", &[BOSS_FLAG]),
            ("baalthrone", &[INVULNERABLE_BAAL]), ("baalcrabstairs", &[INVULNERABLE_BAAL]),
            ("baalclone", &[CLONE_FLAG]), ("baalcrab", &[PERFECT_SKULL, BOSS_FLAG]),
            ("diablo", &[PERFECT_SKULL, BOSS_FLAG]), ("diabloclone", &[ANNIHILUS, BOSS_FLAG]),
            ("uberandariel", &[DIABLO_HORN, BOSS_FLAG]), ("uberduriel", &[BAAL_EYE, BOSS_FLAG]),
            ("uberizual", &[MEPHISTO_BRAIN, BOSS_FLAG]), ("ubermephisto", &[TROPHY, BOSS_FLAG]),
            ("uberdiablo", &[TROPHY, BOSS_FLAG]), ("uberbaal", &[TROPHY, BOSS_FLAG]),
        ];
        let catalogue = overlay.bestiary.catalogue().unwrap();
        for (id, expected) in [("charsi", true), ("nihlathakboss", false), ("tyrael1", false), ("camel", false)] {
            let entry = catalogue.entries.iter().find(|e| e.id == id).unwrap();
            assert_eq!(encounter_icons(entry).contains(&TOWN_NPC), expected, "{id}");
        }
        overlay.bestiary.shown = cases.iter()
            .map(|(id, _)| catalogue.entries.iter().position(|entry| entry.id == *id).unwrap()).collect();
        let sheets: Vec<_> = [TOWN_NPC, SUPER_UNIQUE_FLAG, INVULNERABLE_BAAL, BOSS_FLAG, PERFECT_SKULL, TROPHY, ANNIHILUS, DIABLO_HORN, BAAL_EYE, MEPHISTO_BRAIN]
            .into_iter().map(|(name, _)| (name, overlay.assets.sheet(name).unwrap())).collect();
        for [w, h] in [[1920, 1080], [960, 720]] {
            let layout = Layout::new([w as f32, h as f32]);
            let bounds = layout.fullscreen_catalogue("MonsterList");
            let row = layout.px(54.);
            let frame = overlay.frame(&Input::default(), w, h).list;
            for (index, (id, expected)) in cases.iter().enumerate() {
                let mut icons = Vec::new();
                for quad in &frame.quads {
                    let center_y = quad.dst[1] + quad.dst[3] * 0.5;
                    if ((center_y - bounds.y) / row).floor() as isize != index as isize { continue; }
                    if let Some((name, sheet)) = sheets.iter().find(|(_, sheet)| matches!(&quad.tex,
                        crate::draw::Tex::Sheet(s) if Arc::ptr_eq(s, sheet))) {
                        let center_x = quad.src[0] + quad.src[2] * 0.5;
                        let index = (center_x / sheet.stride as f32).floor() as u32;
                        assert!(index < sheet.frames, "{id}: invalid sprite frame {index}");
                        icons.push((quad.dst, (*name, index)));
                    }
                }
                icons.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
                assert_eq!(icons.iter().map(|(_, name)| *name).collect::<Vec<_>>(), *expected, "{id}");
                if let Some((dst, _)) = icons.last() {
                    assert!((dst[0] + dst[2] - (bounds.right() - layout.px(8.))).abs() < 0.01, "{id}");
                }
            }
            // the cut, turned Stats socket (not the background rectangle): its tips' midpoint on the rail border axis,
            // the click target centred on the drawn arrow half a socket pixel right of it
            let arrow = layout.arrow();
            let s = arrow.w / ARROW_SIZE[0];
            let axis = cinematic_chrome::info_arrow_center_x(layout.left, s) - 0.5 * s;
            let sockets: Vec<_> = frame.quads.iter().filter(|q| matches!(&q.tex,
                crate::draw::Tex::Sheet(sheet) if sheet.name == "bestiary/advanced-stats-socket")).collect();
            assert_eq!(sockets.len(), 1, "{w}x{h}: one Stats socket");
            assert!(!frame.quads.iter().any(|q| q.src == [1103., 668., 59., 147.]), "{w}x{h}: no background rectangle");
            let q = sockets[0];
            assert!((q.dst[0] + q.dst[2] * 0.5 - axis).abs() < 1e-3, "{w}x{h}: socket {:?} vs axis {axis}", q.dst);
            assert!((arrow.center()[0] - (axis + 0.5 * s)).abs() < 1e-3, "{w}x{h}: click target {arrow:?}");
            eprintln!("BESTIARY SOCKET {w}x{h}: rail {:?}, axis {axis:.3}, socket {:?}, click {arrow:?}", layout.left, q.dst);
            proof_at(&overlay, &frame, &format!("boss-flags-and-ornaments-{w}x{h}.png"), [w, h]);
            if w == 1920 && let Some(dir) = std::env::var_os("D2R_CINEMATIC_UI_PROOF") {
                // the approved mockup's detail box (123 x 124 px around the socket, 3x nearest) on the full Bestiary
                let mut rgba = vec![255u8; (w * h * 4) as usize];
                rgba.chunks_exact_mut(4).for_each(|p| p[..3].fill(38));
                crate::draw::raster(&frame, overlay.glyphs(), &mut rgba, w, h);
                let [x0, y0] = [(axis - 46.8).round() as usize, (arrow.center()[1] - 62.).round() as usize];
                let mut crop = vec![0u8; 369 * 372 * 4];
                for y in 0..372 {
                    for x in 0..369 {
                        let o = ((y0 + y / 3) * w as usize + x0 + x / 3) * 4;
                        crop[(y * 369 + x) * 4..][..4].copy_from_slice(&rgba[o..o + 4]);
                    }
                }
                let path = std::path::PathBuf::from(dir).join("bestiary-stats-socket-detail-1080p.png");
                let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), 369, 372);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder.write_header().unwrap().write_image_data(&crop).unwrap();
            }
        }
    }

    #[test]
    fn installed_pause_opens_fullscreen_stone_and_routes_all_preview_stages() {
        let reader = GameReader::new().expect("the installed game files");
        let size = [1920, 1080];
        let layout = Layout::new(size.map(|n| n as f32));
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        // these checks measure the previous layout, still selectable (D2R_BESTIARY_*_TRIAL=strip / dropdown)
        overlay.bestiary.trial = super::super::trial::Trial::LEGACY;
        let draw = |overlay: &mut Overlay| overlay.frame(&Input::default(), size[0], size[1]).list;
        let viewport = |overlay: &Overlay| overlay.bestiary.cinematic_viewport().unwrap();
        overlay.open(Screen::Pause);
        click(&mut overlay, [960., 633.], size);
        assert_eq!(overlay.screen, Screen::Bestiary);
        overlay.bestiary.wait_loaded().unwrap();
        draw(&mut overlay);
        assert_eq!(viewport(&overlay).backdrop, CinematicBackdrop::Stone);
        assert_eq!(viewport(&overlay).rect, layout.canvas);
        assert_eq!(viewport(&overlay).safe_scene, layout.center());
        let opening = overlay.bestiary.view().expect("the Pause route previews Tyrael");
        assert_eq!((opening.monstats_id.as_str(), opening.mode.as_str()), ("tyrael1", "NU"));
        let world_audio = overlay.audio_state();
        assert_eq!(overlay.bestiary.preview_volumes, BestiaryVolumes::default());
        assert_eq!(overlay.bestiary.take_preview_volume_edit(), None);
        for key in [0x09, 0x24, 0x09, 0x27] { assert!(overlay.key(key)); }
        draw(&mut overlay);
        let scaled = BestiaryVolumes { effects_pct: 0, ambience_pct: 36 };
        overlay.bestiary.set_preview_volumes(BestiaryVolumes::default());
        assert_eq!(overlay.bestiary.take_preview_volume_edit(), Some(scaled));
        assert_eq!(overlay.bestiary.preview_volumes, scaled);
        assert_eq!(overlay.audio_state(), world_audio);

        let field = |name| layout.fullscreen_control(&overlay.assets, name);
        let animation = field("AnimDropdown");
        let sound = field("SoundsDropdown");
        let stage = layout.act_picker().1;
        let map = [field("MapLightBrightness"), field("MapLightReflections")];
        let auto = layout.camera_area(layout.volume_areas()[0]);
        let (item_h, map_points, volume_points) = {
            let mut fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
            let mut state = crate::ui::UiState::default();
            let input = Input::default();
            let ui = Ui::new(&overlay.assets, &mut fonts, &input, &mut state, size[0], size[1]);
            let parts = crate::options::slider_parts(&ui);
            let positions = |row| {
                let (_, track) = sidebar_slider_track(&ui, &parts, SliderLabels::AboveAndBelow.bands(row).1);
                [
                    [track.x + track.w * 0.25, track.center()[1]],
                    [track.x + track.w * 0.75, track.center()[1]],
                ]
            };
            (ui.px(drop_look(&ui, &f(&ui, "FilterDropdown")).parts.item_h), map.map(positions), layout.volume_areas().map(positions))
        };
        let item = |rect: Rect, index| [rect.center()[0], rect.bottom() + item_h * (index as f32 + 0.5)];
        let choose = |overlay: &mut Overlay, rect: Rect, index| {
            click(overlay, rect.center(), size);
            click(overlay, item(rect, index), size);
        };
        let lights = |overlay: &Overlay| {
            let light = overlay.bestiary.lighting;
            [light.map_brightness_pct, light.map_reflections_pct]
        };

        click(&mut overlay, layout.search().center(), size);
        for key in b"FALLEN1" { assert!(overlay.key(*key as usize)); }
        draw(&mut overlay);
        assert_eq!(overlay.bestiary.search, "fallen1");
        let list = layout.catalogue("MonsterList");
        let fallen = [list.center()[0], list.y + layout.px(27.)];
        click(&mut overlay, fallen, size);
        assert_eq!(overlay.bestiary.view().unwrap().monstats_id, "fallen1");
        let filter = layout.catalogue("FilterDropdown");
        let all = data::Filter::choices().iter().position(|(kind, _)| *kind == data::catalog::FilterKind::All).unwrap();
        choose(&mut overlay, filter, all);
        assert_eq!(overlay.bestiary.filter, all);
        let selected = overlay.bestiary.sel.as_ref().unwrap();
        let walk = selected.anims.iter().position(|p| p.key.as_deref() == Some("WL")).unwrap();
        let audition = selected.sounds.iter().position(|p| p.key.is_some()).unwrap();
        let sound_key = selected.sounds[audition].key.clone();
        choose(&mut overlay, animation, walk);
        assert_eq!(overlay.bestiary.view().unwrap().mode, "WL");
        choose(&mut overlay, sound, audition);
        assert_eq!(overlay.bestiary.take_audition(), sound_key);
        click(&mut overlay, item(sound, audition), size);
        assert_eq!(overlay.bestiary.take_audition(), sound_key); // same row replays without reopening
        click(&mut overlay, sound.center(), size); // dismiss the open Sounds list
        click(&mut overlay, layout.arrow().center(), size);
        assert!(overlay.bestiary.lines.as_ref().is_some());
        assert!(overlay.bestiary.cinematic.unwrap().stats);
        assert!(overlay.key(0x1b));
        assert_eq!(overlay.screen, Screen::Bestiary);
        assert!(!overlay.bestiary.cinematic.unwrap().stats);
        let serial = overlay.bestiary.preview_serial();

        click(&mut overlay, map_points[0][0], size);
        click(&mut overlay, map_points[1][1], size);
        let stone_lights = lights(&overlay);
        assert!(stone_lights[0] < 100 && stone_lights[1] > 100);
        // Start on the open track. Its first quarter can now fall on the full-width thumb at zero.
        let [quarter, three_quarters] = volume_points[0];
        let indicator = overlay.assets.sheet(r"PauseMenu\HorizontalIndicator").unwrap();
        let drawn = draw(&mut overlay);
        let thumb = drawn.quads.iter().find(|q|
            matches!(&q.tex, crate::draw::Tex::Sheet(s) if std::sync::Arc::ptr_eq(s, &indicator))
            && q.dst[0] >= layout.volume_areas()[0].x
            && q.dst[0] < quarter[0] && quarter[1] >= q.dst[1] && quarter[1] < q.dst[1] + q.dst[3]
        ).expect("effects volume thumb");
        click(&mut overlay, [thumb.dst[0] + thumb.dst[2] / 2., quarter[1]], size);
        assert_eq!(overlay.bestiary.preview_volumes.effects_pct, 0);
        let at = [(quarter[0] + three_quarters[0]) * 0.5, quarter[1]];
        overlay.frame(&Input { cursor: at, pressed: true, down: true, ..Default::default() }, size[0], size[1]);
        assert!(overlay.bestiary.preview_volumes.effects_pct > 0);
        let past_end = [layout.right.right() + 8., at[1]];
        overlay.frame(&Input { cursor: past_end, down: true, ..Default::default() }, size[0], size[1]);
        overlay.frame(&Input { cursor: past_end, released: true, ..Default::default() }, size[0], size[1]);
        assert_eq!(overlay.bestiary.take_preview_volume_edit(), Some(BestiaryVolumes { effects_pct: 100, ambience_pct: 36 }));
        assert!(overlay.bestiary.drag_preview(54., 72.));
        overlay.bestiary.zoom_preview(2_f32.ln());
        assert_eq!(overlay.bestiary.view().unwrap().zoom, 2.);
        click(&mut overlay, [auto.x + layout.px(32.), auto.center()[1]], size);
        assert_eq!(viewport(&overlay).fit_epoch, 1);
        assert_eq!((overlay.bestiary.view().unwrap().zoom, overlay.bestiary.view().unwrap().tilt_deg), (1., 0.));
        click(&mut overlay, [auto.x + layout.px(94.), auto.center()[1]], size);
        assert_eq!(viewport(&overlay).fit_epoch, 2);

        choose(&mut overlay, stage, 1);
        assert_eq!(viewport(&overlay).backdrop, CinematicBackdrop::Chaos);
        assert_eq!(overlay.bestiary.view().unwrap().stage, PreviewStage::Chaos);
        assert_eq!(lights(&overlay), stone_lights);
        click(&mut overlay, volume_points[1][1], size);
        let ambience = overlay.bestiary.take_preview_volume_edit().unwrap();
        assert_eq!(ambience.effects_pct, 100);
        assert!(ambience.ambience_pct > 36);
        click(&mut overlay, map_points[0][1], size);
        click(&mut overlay, map_points[1][0], size);
        let edited = lights(&overlay);
        assert!(edited[0] > stone_lights[0] && edited[1] < stone_lights[1]);

        for (index, &(backdrop, _)) in STAGES.iter().enumerate().skip(2) {
            choose(&mut overlay, stage, index);
            let view = overlay.bestiary.view().unwrap();
            assert_eq!((view.cinematic_scene, view.serial, view.mode.as_str()), (backdrop.act(), serial, "WL"));
            assert_eq!(viewport(&overlay).backdrop, backdrop);
            assert_eq!(viewport(&overlay).camera, Some(CinematicCameraMode::Auto));
            if backdrop.act() == Some(CinematicAct::IV) {
                overlay.bestiary.set_cinematic_lens(CinematicAct::IV, serial, CinematicLensSettings {
                    dolly_ticks: 48, maximum_ticks: 65, added_pitch_deg: 0.6,
                });
                let frame = draw(&mut overlay);
                proof(&overlay, &frame, "paired-rail-act-iv-1920x1080.png");
                let narrow_act = overlay.frame(&Input::default(), 960, 720).list;
                proof_at(&overlay, &narrow_act, "paired-rail-act-iv-960x720.png", [960, 720]);
                let actions_y = auto.y + layout.px(46.);
                click(&mut overlay, [auto.x + auto.w * 0.75, actions_y], size);
                assert_eq!(viewport(&overlay).camera, Some(CinematicCameraMode::Auto));
                let epoch = viewport(&overlay).fit_epoch;
                click(&mut overlay, [auto.x + layout.px(20.), actions_y], size);
                assert_eq!(viewport(&overlay).camera, Some(CinematicCameraMode::Auto));
                assert_eq!(viewport(&overlay).fit_epoch, epoch + 1);
            }
            for at in [map_points[0][0], map_points[1][1]] {
                click(&mut overlay, at, size);
                for key in [0x25, 0x27, 0x24, 0x23, 0x0d, 0x20] { assert!(overlay.key(key)); }
                overlay.frame(&Input { cursor: at, wheel: 1, ..Default::default() }, size[0], size[1]);
                assert_eq!(lights(&overlay), edited);
            }
            for key in [0x09, 0x25] { assert!(overlay.key(key)); }
            let old_volume = overlay.bestiary.preview_volumes;
            draw(&mut overlay);
            assert_eq!(overlay.bestiary.take_preview_volume_edit(), Some(BestiaryVolumes {
                effects_pct: old_volume.effects_pct - 1, ambience_pct: ambience.ambience_pct,
            }));
            click(&mut overlay, volume_points[1][0], size);
            let adjusted = overlay.bestiary.take_preview_volume_edit().unwrap();
            assert!(adjusted.ambience_pct < ambience.ambience_pct);
            assert_eq!(adjusted.effects_pct, old_volume.effects_pct - 1);
            click(&mut overlay, volume_points[1][1], size);
            assert_eq!(overlay.bestiary.take_preview_volume_edit().unwrap().ambience_pct, ambience.ambience_pct);
            assert_eq!(overlay.audio_state(), world_audio);
        }
        let disabled = draw(&mut overlay);
        choose(&mut overlay, stage, 0);
        let enabled = draw(&mut overlay);
        let label_alpha = |list: &DrawList, row: Rect| {
            list.quads.iter().filter(|q| matches!(q.tex, crate::draw::Tex::Glyphs)
                && row.contains([q.dst[0], q.dst[1]]))
                .map(|q| q.tint[3]).reduce(f32::max).unwrap()
        };
        for row in map { assert!(label_alpha(&disabled, row) < label_alpha(&enabled, row)); }
        assert_eq!(viewport(&overlay).backdrop, CinematicBackdrop::Stone);
        assert_eq!(lights(&overlay), edited);

        assert!(overlay.key(HIDE_UI_KEY));
        draw(&mut overlay);
        assert!(overlay.bestiary.cinematic.unwrap().hidden);
        assert_eq!(viewport(&overlay).safe_scene, layout.center());
        assert!(overlay.key(0x1b));
        assert!(!overlay.bestiary.cinematic.unwrap().hidden);
        assert!(overlay.key(0x1b));
        assert_eq!(overlay.screen, Screen::Pause);
        assert!(overlay.bestiary.preview_request().is_none());

        let narrow = [960, 720];
        let narrow_layout = Layout::new(narrow.map(|n| n as f32));
        // Leaving the Bestiary drops the pointer state until a frame with the button up (Round 65 clean close).
        // Each click after a screen switch comes after that frame, as real input does.
        overlay.frame(&Input::default(), narrow[0], narrow[1]);
        click(&mut overlay, [480., 422.], narrow);
        overlay.frame(&Input::default(), narrow[0], narrow[1]);
        assert_eq!(viewport(&overlay).backdrop, CinematicBackdrop::Stone);
        assert_eq!(viewport(&overlay).safe_scene, narrow_layout.center());
        let after = narrow_layout.volume_areas()[0];
        let last_camera_y = narrow_layout.camera_area(after).y + narrow_layout.px(92.);
        assert!(last_camera_y < narrow_layout.coloring_rows(false)[0].y);
        click(&mut overlay, narrow_layout.fullscreen_close().center(), narrow);
        assert_eq!(overlay.screen, Screen::Pause);
        draw(&mut overlay);
        click(&mut overlay, [960., 633.], size);
        draw(&mut overlay);
        let reopened = overlay.bestiary.view().unwrap();
        assert_eq!((reopened.monstats_id.as_str(), reopened.mode.as_str()), ("tyrael1", "NU"));
        eprintln!("Fullscreen 1080p: stage {:?}, rows {:?}, search {:?}, Fallen {fallen:?}, animation {:?}/{:?}, map {map_points:?}, volumes {volume_points:?}, Auto {:?}, Overview {:?}, Close {:?}",
            stage.center(), (0..STAGES.len()).map(|index| item(stage, index)).collect::<Vec<_>>(), layout.search().center(),
            animation.center(), item(animation, walk), [auto.x + layout.px(32.), auto.center()[1]], layout.arrow().center(), layout.fullscreen_close().center());
    }

    #[test]
    fn installed_selection_and_animation_restore_default_preview_framing() {
        let reader = GameReader::new().expect("the installed game files");
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        // these checks measure the previous layout, still selectable (D2R_BESTIARY_*_TRIAL=strip / dropdown)
        overlay.bestiary.trial = super::super::trial::Trial::LEGACY;
        open_windowed(&mut overlay);
        overlay.bestiary.wait_loaded().unwrap();
        overlay.bestiary.view_attached = true;
        overlay.bestiary.enable_cinematic_preview();
        assert!(overlay.bestiary.select_by_name("fallen1"));

        let size = [1920, 1080];
        let idle = Input::default();
        let draw = |overlay: &mut Overlay| { overlay.frame(&idle, size[0], size[1]); };
        draw(&mut overlay);
        let layout = Layout::new(size.map(|axis| axis as f32));
        let window = origin(&overlay.assets, [1920., 1080.], 0.5);
        let enter = enter_area(window, 0.5).center();
        let act = layout.act_picker().1;
        let (item_h, row_h, search, list, animation, regular_animation) = {
            let mut fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
            let mut state = crate::ui::UiState::default();
            let ui = Ui::new(&overlay.assets, &mut fonts, &idle, &mut state, size[0], size[1]);
            let animation = f(&ui, "AnimDropdown");
            (ui.px(drop_look(&ui, &f(&ui, "FilterDropdown")).parts.item_h),
             ui.px(num(f(&ui, "MonsterList").get("rowHeight")).unwrap()),
             rect(&ui, window, &f(&ui, "SearchInput")), rect(&ui, window, &f(&ui, "MonsterList")),
             layout.control(&animation), rect(&ui, window, &animation))
        };
        let option = |field: Rect, index: usize| [field.center()[0], field.bottom() + item_h * (index as f32 + 0.5)];
        let dropdown = |overlay: &mut Overlay, field: Rect, index| {
            click(overlay, field.center(), size);
            click(overlay, option(field, index), size);
        };
        let search_for = |overlay: &mut Overlay, search: Rect, query: &[u8]| {
            click(overlay, search.center(), size);
            assert!(overlay.key(VK_DELETE));
            for &key in query { assert!(overlay.key(key as usize)); }
            draw(overlay);
        };
        let select = |overlay: &mut Overlay, search: Rect, list: Rect, query: &[u8]| {
            search_for(overlay, search, query);
            let catalogue = overlay.bestiary.catalogue().unwrap();
            let row = overlay.bestiary.shown.iter().position(|&index| {
                catalogue.entries[index].id == overlay.bestiary.search
            }).unwrap();
            assert!((row as f32 + 1.) * row_h < list.h);
            let point = [list.center()[0], list.y + row_h * (row as f32 + 0.5)];
            click(overlay, point, size);
            point
        };
        let lens = |overlay: &mut Overlay, scene, maximum_ticks| {
            let serial = overlay.bestiary.preview_serial();
            overlay.bestiary.set_cinematic_lens(scene, serial, CinematicLensSettings {
                dolly_ticks: 0, maximum_ticks, added_pitch_deg: 0.,
            });
        };
        let mode = |overlay: &Overlay| overlay.bestiary.cinematic_viewport().unwrap().camera;
        let zoom = |overlay: &Overlay| overlay.bestiary.view().unwrap().zoom;
        let auto = Some(CinematicCameraMode::Auto);
        let light = &overlay.assets.fields(LAYOUT, "MonsterLightDistance");
        let right = layout.inner(layout.right);
        let original = [right.x + right.w * 0.75, layout.control(light).bottom() + layout.px(22. + 46.)];

        click(&mut overlay, enter, size);
        draw(&mut overlay);
        assert_eq!(mode(&overlay), auto);
        lens(&mut overlay, CinematicAct::I, 64);
        click(&mut overlay, original, size);
        assert_eq!(mode(&overlay), auto);
        dropdown(&mut overlay, act, CinematicAct::II as usize);
        assert_eq!(overlay.bestiary.cinematic_viewport().unwrap().backdrop, CinematicBackdrop::Act(CinematicAct::II));
        lens(&mut overlay, CinematicAct::II, 0);
        click(&mut overlay, original, size);
        overlay.bestiary.zoom_preview(2_f32.ln());
        assert!(overlay.bestiary.drag_preview(72., 0.));
        let yaw = overlay.bestiary.view().unwrap().yaw;
        assert_ne!(yaw, 0.);
        assert_eq!(zoom(&overlay), 2.);
        assert_eq!(mode(&overlay), auto);
        overlay.bestiary.lighting.monster_brightness_pct = 85;
        let baal = select(&mut overlay, layout.search(), layout.catalogue("MonsterList"), b"BAALCRAB");
        let view = overlay.bestiary.view().unwrap();
        assert_eq!(view.monstats_id, "baalcrab");
        assert_eq!(view.cinematic_scene, Some(CinematicAct::II));
        assert_eq!((view.yaw, view.zoom, view.lighting.monster_brightness_pct), (yaw, 1., 85));
        assert_eq!(mode(&overlay), auto);

        dropdown(&mut overlay, act, CinematicAct::I as usize);
        assert_eq!(mode(&overlay), auto, "the previous actor's Act I mode resurfaced");
        lens(&mut overlay, CinematicAct::I, 64);
        for movement in [-0.25, 1., 2_f32.ln()] { overlay.bestiary.zoom_preview(movement); }
        draw(&mut overlay);
        assert_eq!(mode(&overlay), Some(CinematicCameraMode::Manual(0)));
        assert_eq!(zoom(&overlay), 2.);
        let pick = |overlay: &Overlay, key| data::page::pick_index(&overlay.bestiary.sel.as_ref().unwrap().anims, key).unwrap();
        let attack = pick(&overlay, "A1");
        dropdown(&mut overlay, animation, attack);
        assert_eq!(overlay.bestiary.view().unwrap().mode, "A1");
        assert_eq!((mode(&overlay), zoom(&overlay)), (auto, 1.));
        assert_eq!(overlay.bestiary.view().unwrap().yaw, yaw);

        click(&mut overlay, layout.navigation().1.center(), size);
        draw(&mut overlay);
        overlay.bestiary.zoom_preview(2_f32.ln());
        let fallen = select(&mut overlay, search, list, b"FALLEN1");
        assert_eq!(overlay.bestiary.view().unwrap().monstats_id, "fallen1");
        assert_eq!(zoom(&overlay), 1.);
        overlay.bestiary.zoom_preview(2_f32.ln());
        let walk = pick(&overlay, "WL");
        dropdown(&mut overlay, regular_animation, walk);
        assert_eq!(overlay.bestiary.view().unwrap().mode, "WL");
        assert_eq!(zoom(&overlay), 1.);

        click(&mut overlay, enter, size);
        draw(&mut overlay);
        assert_eq!((mode(&overlay), zoom(&overlay)), (auto, 1.), "fresh Auto framing");
        lens(&mut overlay, CinematicAct::I, 64);
        overlay.bestiary.zoom_preview(2_f32.ln());
        assert!(overlay.bestiary.pick_anim("WL"));
        assert_eq!(zoom(&overlay), 2., "reselecting the same animation must preserve framing");
        assert!(overlay.bestiary.pick_anim("NU"));
        draw(&mut overlay);
        assert_eq!(zoom(&overlay), 1.);
        lens(&mut overlay, CinematicAct::I, 64);
        overlay.bestiary.zoom_preview(2_f32.ln());
        assert!(overlay.bestiary.select_by_name("baalcrab"));
        draw(&mut overlay);
        let reset = overlay.bestiary.view().unwrap().clone();
        click(&mut overlay, layout.navigation().1.center(), size);
        draw(&mut overlay);
        click(&mut overlay, enter, size);
        draw(&mut overlay);
        let fresh = overlay.bestiary.view().unwrap();
        assert_eq!((mode(&overlay), fresh.zoom), (auto, 1.));
        assert_eq!((&reset.monstats_id, &reset.mode, reset.cinematic_scene, reset.tilt_deg, reset.zoom),
            (&fresh.monstats_id, &fresh.mode, fresh.cinematic_scene, fresh.tilt_deg, fresh.zoom));

        search_for(&mut overlay, layout.search(), b"FALLEN");
        assert!(overlay.bestiary.select_by_name("fallen1"));
        draw(&mut overlay);
        let current = overlay.bestiary.sel.as_ref().unwrap().entry;
        let next = *overlay.bestiary.shown.iter().skip_while(|&&row| row != current).nth(1).unwrap();
        lens(&mut overlay, CinematicAct::I, 64);
        overlay.bestiary.zoom_preview(2_f32.ln());
        assert!(overlay.key(VK_DOWN));
        draw(&mut overlay);
        assert_eq!(overlay.bestiary.sel.as_ref().unwrap().entry, next);
        assert_eq!((mode(&overlay), zoom(&overlay)), (auto, 1.));
        eprintln!("Framing inputs: cinematic search {:?}, Baal {baal:?}, Act picker {:?}, Act IV {:?}, animation {:?}, Baal A1 {:?}; regular search {:?}, Fallen {fallen:?}, animation {:?}, Fallen WL {:?}",
            layout.search().center(), act.center(), option(act, CinematicAct::IV as usize), animation.center(),
            option(animation, attack), search.center(), regular_animation.center(), option(regular_animation, walk));
    }

    #[test]
    fn installed_preview_keeps_elite_selection_across_modes_and_resets_on_new_entry() {
        let reader = GameReader::new().expect("the installed game files");
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        // these checks measure the previous layout, still selectable (D2R_BESTIARY_*_TRIAL=strip / dropdown)
        overlay.bestiary.trial = super::super::trial::Trial::LEGACY;
        open_windowed(&mut overlay);
        overlay.bestiary.wait_loaded().unwrap();
        overlay.bestiary.view_attached = true;
        overlay.bestiary.enable_cinematic_preview();
        assert!(overlay.bestiary.select_by_name("wraith1"));
        let size = [1920, 1080];
        let idle = Input::default();
        overlay.frame(&idle, size[0], size[1]);
        let serial = overlay.bestiary.preview_serial();
        let rank_of = |overlay: &Overlay| {
            let view = overlay.bestiary.view().unwrap();
            (view.rank, view.champion_subtype)
        };
        assert_eq!(rank_of(&overlay), (Rank::Normal, None));

        let layout = Layout::new([1920., 1080.]);
        let entry = enter_area(origin(&overlay.assets, [1920., 1080.], 0.5), 0.5);
        click(&mut overlay, entry.center(), size);
        click(&mut overlay, layout.arrow().center(), size);
        let choices = [(2, "Appearance 1"), (9, "Appearance 2"), (29, "Appearance 22")]
            .map(|(selector, label)| EliteAppearanceChoice { selector, label: label.to_owned(), colors: [[0; 3]; 3], roll_weight: 1 });
        let labels = choices.clone().map(|choice| choice.label);
        let (left, right, subtype, option, item_h, appearance_right) = {
            let mut fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
            let mut state = crate::ui::UiState::default();
            let ui = Ui::new(&overlay.assets, &mut fonts, &idle, &mut state, 1920, 1080);
            let frame = layout.stats();
            let selected = overlay.bestiary.sel.as_ref().unwrap();
            let catalogue = overlay.bestiary.catalogue().unwrap();
            let model = data::modifiers::profile(&catalogue.tables, &selected.info.entry, 0);
            let field = f(&ui, "InfoText");
            let width = frame.w - ui.px(76.);
            let controls = ui.px(206.);
            let height = overlay.bestiary.modifiers.height(&ui);
            let page = layout_page(&ui, &field, width, controls + height, &overlay.bestiary.lines.as_ref().unwrap().1);
            let y = frame.y + ui.px(70.) + page.stats_y.unwrap() + controls;
            let region = Rect::new(frame.x + ui.px(20.), y, width, height);
            let parts = stat_selectors(&ui, &f(&ui, "DifficultyPlayers"));
            let (_, rank, slots) = modifiers::rects(&ui, region, &parts);
            let slot = slots[0];
            let mid_y = rank.center()[1];
            let arrow = ui.sheet_px(&parts.left)[0] * 0.5;
            let candidate = model.candidates(Rank::Champion, &[]).iter()
                .position(|c| c.modifier.id == ModifierId(36))
                .expect("Ghostly Champion is in the installed slot list");
            let item_h = ui.px(drop_look(&ui, &f(&ui, "FilterDropdown")).parts.item_h);
            let appearance_row = Rect::new(region.x, slots[3].bottom() + ui.px(12.), width, rank.h);
            let (_, appearance) = modifiers::appearance_rects(&ui, &parts, appearance_row, &labels);
            ([rank.x + arrow, mid_y], [rank.right() - arrow, mid_y], slot.center(),
                [slot.center()[0], slot.bottom() + item_h * (candidate as f32 + 0.5)], item_h,
                [appearance.right() - arrow, appearance.center()[1]])
        };
        // The Stats rank and champion type set the stats key only; the preview keeps its visual rank.
        let stats_of = |overlay: &mut Overlay| {
            // One more frame refreshes the stats key after a click.
            overlay.frame(&idle, size[0], size[1]);
            let options = overlay.bestiary.modifiers.options;
            assert_eq!(overlay.bestiary.lines.as_ref().unwrap().0.modifiers, options);
            (options.rank, options.slots[0])
        };
        click(&mut overlay, right, size);
        assert_eq!(stats_of(&mut overlay), (Rank::Champion, Some(ModifierId(16))));
        assert_eq!(rank_of(&overlay), (Rank::Normal, None));
        click(&mut overlay, subtype, size);
        click(&mut overlay, option, size);
        assert_eq!(stats_of(&mut overlay), (Rank::Champion, Some(ModifierId::GHOSTLY)));
        assert_eq!(rank_of(&overlay), (Rank::Normal, None));
        assert!(!overlay.bestiary.modifiers.ghostly);
        assert_eq!(overlay.bestiary.view().unwrap().serial, serial);
        // This Cinematic page has no Coloring rail (its clicks are covered by the Act III test):
        // set the visual Champion and Ghostly directly.
        overlay.bestiary.modifiers.visual_rank = Rank::Champion;
        overlay.bestiary.modifiers.ghostly = true;
        overlay.frame(&idle, size[0], size[1]);
        assert_eq!(rank_of(&overlay), (Rank::Champion, Some(ModifierId::GHOSTLY)));
        assert_eq!(stats_of(&mut overlay), (Rank::Champion, Some(ModifierId::GHOSTLY)));
        assert_eq!(overlay.bestiary.view().unwrap().serial, serial);
        let ghostly = overlay.bestiary.view().unwrap().clone();
        overlay.bestiary.set_elite_appearances(&ghostly, &choices, Some(9));
        click(&mut overlay, appearance_right, size);
        assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, Some(29));
        // The Stats champion type changes stats mechanics only; the visual Ghostly and the chosen
        // authored appearance stay.
        click(&mut overlay, subtype, size);
        click(&mut overlay, [option[0], option[1] - item_h], size);
        assert_eq!(stats_of(&mut overlay), (Rank::Champion, Some(ModifierId(16))));
        assert_eq!(rank_of(&overlay), (Rank::Champion, Some(ModifierId::GHOSTLY)));
        assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, Some(29));
        // Ghostly off and on keeps the appearance and the Stats champion type.
        overlay.bestiary.modifiers.ghostly = false;
        overlay.frame(&idle, size[0], size[1]);
        assert_eq!(rank_of(&overlay), (Rank::Champion, None));
        assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, Some(29));
        assert_eq!(stats_of(&mut overlay), (Rank::Champion, Some(ModifierId(16))));
        overlay.bestiary.modifiers.ghostly = true;
        click(&mut overlay, subtype, size);
        click(&mut overlay, option, size);
        assert_eq!(stats_of(&mut overlay), (Rank::Champion, Some(ModifierId::GHOSTLY)));
        assert_eq!(rank_of(&overlay), (Rank::Champion, Some(ModifierId::GHOSTLY)));
        assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, Some(29));
        assert_eq!(overlay.bestiary.view().unwrap().serial, serial);
        assert!(overlay.bestiary.drag_preview(30., 0.));
        assert!(overlay.bestiary.pick_anim("WL"));
        overlay.frame(&idle, size[0], size[1]);
        assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, Some(29));
        assert!(overlay.bestiary.pick_anim("NU"));
        let serial = overlay.bestiary.preview_serial();

        click(&mut overlay, layout.arrow().center(), size);
        assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, Some(29));
        let (_, back) = layout.navigation();
        click(&mut overlay, back.center(), size);
        overlay.frame(&idle, size[0], size[1]);
        let regular = overlay.bestiary.view().unwrap();
        assert_eq!((regular.monstats_id.as_str(), regular.serial, regular.cinematic_scene), ("wraith1", serial, None));
        assert_eq!(rank_of(&overlay), (Rank::Champion, Some(ModifierId(36))));
        assert_eq!(regular.elite_appearance, Some(29));

        let wheel_at = [1000., 620.];
        let ticks = 6;
        overlay.frame(&Input { cursor: wheel_at, wheel: -ticks, ..Default::default() }, size[0], size[1]);
        let (regular_rank, regular_subtype, regular_ghostly, regular_appearance) = {
            let mut fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
            let mut state = crate::ui::UiState::default();
            let ui = Ui::new(&overlay.assets, &mut fonts, &idle, &mut state, 1920, 1080);
            let at = origin(&overlay.assets, [1920., 1080.], ui.scale);
            let field = f(&ui, "InfoText");
            let info = rect(&ui, at, &field);
            let inputs = rect(&ui, at, &f(&ui, "StatsInputs"));
            let height = overlay.bestiary.modifiers.height(&ui);
            let page = layout_page(&ui, &field, info.w, inputs.h + height, &overlay.bestiary.lines.as_ref().unwrap().1);
            let offset = ui.px(scroll_parts(&f(&ui, "ContentScrollBar")).wheel_amount) * ticks as f32;
            let y = info.y - offset + page.stats_y.unwrap() + inputs.h;
            let region = Rect::new(info.x, y, info.w, height);
            let parts = stat_selectors(&ui, &f(&ui, "DifficultyPlayers"));
            let (_, rank, slots) = modifiers::rects(&ui, region, &parts);
            let row = Rect::new(info.x, slots[3].bottom() + ui.px(12.), info.w, rank.h);
            let (_, picker) = modifiers::appearance_rects(&ui, &parts, row, &labels);
            let arrow = ui.sheet_px(&parts.left)[0] * 0.5;
            // Ghostly follows the ordinary Champion in the installed list.
            let item_h = ui.px(drop_look(&ui, &f(&ui, "FilterDropdown")).parts.item_h);
            let at = slots[0].center();
            ([[rank.x + arrow, rank.center()[1]], [rank.right() - arrow, rank.center()[1]]],
             at, [at[0], slots[0].bottom() + item_h * 1.5],
             [[picker.x + arrow, picker.center()[1]], [picker.right() - arrow, picker.center()[1]]])
        };
        click(&mut overlay, regular_appearance[0], size);
        assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, Some(9));
        // The regular page's Stats rank leaves the visual Champion, Ghostly and appearance alone.
        click(&mut overlay, regular_rank[0], size);
        assert_eq!(stats_of(&mut overlay), (Rank::Normal, None));
        assert_eq!(rank_of(&overlay), (Rank::Champion, Some(ModifierId::GHOSTLY)));
        assert_eq!(overlay.bestiary.view().unwrap().serial, serial);
        assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, Some(9));

        overlay.frame(&Input { cursor: wheel_at, wheel: ticks, ..Default::default() }, size[0], size[1]);
        click(&mut overlay, entry.center(), size);
        // Hell stats with a Nightmare preview: each difficulty reaches only its own consumer.
        overlay.bestiary.difficulty = 2;
        assert!(overlay.bestiary.select_by_name("Rakanishu"));
        assert_eq!(overlay.bestiary.modifiers.visual_difficulty, 0);
        assert_eq!(overlay.bestiary.difficulty, 2);
        overlay.bestiary.modifiers.visual_difficulty = 1;
        overlay.frame(&idle, size[0], size[1]);
        let named = overlay.bestiary.view().unwrap();
        let row = named.superunique_row.expect("exact superunique row");
        let catalogue = overlay.bestiary.catalogue().unwrap();
        assert_eq!(catalogue.tables.superuniques.get(row, "Superunique"), "Rakanishu");
        assert_eq!(named.difficulty, 1);
        assert_eq!((named.rank, named.champion_subtype), (Rank::Unique, None));
        assert_eq!(named.monstats_id, "fallen2");
        assert_eq!(overlay.bestiary.difficulty, 2);

        // A new entry resets the visual rank, Ghostly, appearance and the coloring
        // difficulty (8e52dde0c: each new monster starts with its Normal palette) to the entry's defaults.
        assert!(overlay.bestiary.select_by_name("fallen2"));
        overlay.frame(&idle, size[0], size[1]);
        let carver = overlay.bestiary.view().unwrap();
        assert_eq!((carver.monstats_id.as_str(), carver.superunique_row), ("fallen2", None));
        assert_eq!((carver.rank, carver.champion_subtype, carver.difficulty), (Rank::Normal, None, 0));
        assert!(!overlay.bestiary.modifiers.ghostly);
        assert_eq!(overlay.bestiary.difficulty, 2);
        overlay.bestiary.set_elite_appearances(&ghostly, &choices, Some(9));
        overlay.frame(&idle, size[0], size[1]);
        assert_eq!(overlay.bestiary.view().unwrap().elite_appearance, None);
        eprintln!("Elite Cinematic controls: enter {:?}, overview {:?}, rank {left:?}/{right:?}, subtype {subtype:?}, Ghostly {option:?}, appearance right {appearance_right:?}",
            entry.center(), layout.arrow().center());
        eprintln!("Elite regular controls after {ticks} downward wheel ticks at {wheel_at:?}: rank {regular_rank:?}, subtype {regular_subtype:?}, Ghostly {regular_ghostly:?}, appearance {regular_appearance:?}");
    }

    fn verify_difficulty_and_players(overlay: &mut Overlay) -> f32 {
        let size = [1920, 1080];
        let mut fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
        let mut state = crate::ui::UiState::default();
        let input = Input::default();
        let measure = |overlay: &Overlay, fonts: &mut crate::text::Fonts, state: &mut crate::ui::UiState, w| {
            let ui = Ui::new(&overlay.assets, fonts, &input, state, w, 1080);
            let frame = Layout::new([w as f32, 1080.]).stats();
            let field = f(&ui, "DifficultyPlayers");
            let selector = stat_selectors(&ui, &field);
            let labels = difficulty_labels(&ui);
            let info = f(&ui, "InfoText");
            let width = frame.w - ui.px(76.);
            let lines = &overlay.bestiary.lines.as_ref().unwrap().1;
            let page = layout_page(&ui, &info, width, 0., lines);
            let row = Rect::new(frame.x + ui.px(20.), frame.y + ui.px(70.) + page.stats_y.unwrap(), width, ui.px(68.));
            let (difficulty, players, slider) = difficulty_players_rects(&ui, row, &selector, &labels);
            let [aw, ah] = ui.sheet_px(&selector.left);
            let parts = crate::options::slider_parts(&ui);
            let thumb = ui.sheet_px(&parts.thumb)[0];
            let [back, track, forward] = ui.slider_row_parts(&parts, slider).unwrap();
            let nightmare = ui.text_width(&labels[1], &selector.style).ceil();
            assert_eq!(difficulty.w - 2. * aw - ui.px(16.), nightmare);
            assert!(difficulty.right() < players.x && players.right() < slider.x);
            assert!(slider.right() <= row.right() && track.w >= thumb + 7.);
            assert!(slider.x < back.x && back.right() < track.x);
            assert!(track.right() < forward.x && forward.right() < slider.right());
            let y = row.center()[1] - ah * 0.5;
            let left = Rect::new(difficulty.x, y, aw, ah);
            let right = Rect::new(difficulty.right() - aw, y, aw, ah);
            eprintln!("Difficulty/players {w}x1080 arrows {:?} {:?}, text {players:?}, slider arrows {:?} {:?}, track {track:?}, thumb {thumb}",
                left.center(), right.center(), back.center(), forward.center());
            (left, right, back, track, forward, thumb)
        };
        for w in [1280, 1440, 2560] {
            measure(overlay, &mut fonts, &mut state, w);
        }
        let (left, right, back, track, forward, thumb) = measure(overlay, &mut fonts, &mut state, size[0]);
        let draw = |overlay: &mut Overlay, cursor| {
            overlay.frame(&Input { cursor, ..Default::default() }, size[0], size[1]).list
        };
        let arrow_frame = |list: &DrawList, rect: Rect| {
            list.quads.iter().find(|quad| quad.dst == rect.arr() && matches!(quad.tex, crate::draw::Tex::Sheet(_))).unwrap().src[0]
        };
        let idle = draw(overlay, [-1., -1.]);
        let hover = draw(overlay, right.center());
        assert_ne!(arrow_frame(&idle, right), arrow_frame(&hover, right));
        for (arrow, expected) in [(right, 1), (right, 2), (left, 1), (left, 0)] {
            click(overlay, arrow.center(), size);
            let result = draw(overlay, [-1., -1.]);
            assert_eq!(overlay.bestiary.difficulty, expected);
            assert_eq!(overlay.bestiary.lines.as_ref().unwrap().0.difficulty, expected);
            arrow_frame(&result, left);
            arrow_frame(&result, right);
            if expected == 1 {
                proof(overlay, &result, "nightmare-one-player.png");
            }
        }

        let at = |i: usize| [track.x + thumb * 0.5 + (track.w - thumb) * i as f32 / 7., track.center()[1]];
        let hover = draw(overlay, at(0));
        assert!(hover.quads.iter().any(|q| q.dst[0] == track.x && q.dst[2] == thumb && q.tint == [1.25, 1.2, 1.1, 1.]));
        let idle = draw(overlay, [-1., -1.]);
        let hover = draw(overlay, forward.center());
        assert_ne!(arrow_frame(&idle, forward), arrow_frame(&hover, forward));
        for (arrow, expected) in [(back, 0), (forward, 1), (back, 0)] {
            click(overlay, arrow.center(), size);
            assert_eq!(overlay.bestiary.players, expected);
        }
        for i in 0..PLAYER_COUNTS.len() {
            click(overlay, at(i), size);
            assert_eq!(overlay.bestiary.players, i);
            assert_eq!(overlay.bestiary.lines.as_ref().unwrap().0.players, i);
        }
        let eight = draw(overlay, [-1., -1.]);
        let experience = |overlay: &Overlay| {
            overlay.bestiary.lines.as_ref().unwrap().1.iter().find_map(|line| match line {
                Line::Table(table) if table.title == "Life and experience" => table.cell("Normal", "Experience").map(str::to_owned),
                _ => None,
            }).unwrap()
        };
        assert_eq!(experience(overlay), "81");
        proof(overlay, &eight, "normal-eight-players.png");
        assert!(eight.quads.iter().any(|q| q.dst[0] + q.dst[2] == track.right() && q.dst[1] >= track.y && q.dst[2] == thumb));

        let drag = |overlay: &mut Overlay, cursor, pressed, down| {
            let input = Input { cursor, pressed, down, released: !down, ..Default::default() };
            overlay.frame(&input, size[0], size[1]).list
        };
        drag(overlay, at(7), true, true);
        for i in (0..7).rev() {
            drag(overlay, at(i), false, true);
            assert_eq!(overlay.bestiary.players, i);
        }
        drag(overlay, [track.x - 4., track.center()[1]], false, false);
        draw(overlay, [-1., -1.]);
        assert_eq!(overlay.bestiary.players, 0);
        assert_eq!(experience(overlay), "18");
        track.center()[1] - 17.
    }

    fn verify_modifiers(overlay: &mut Overlay, origin: f32) {
        use data::modifiers::{profile, ModifierId, Rank};
        let size = [1920, 1080];
        let neutral = [-1., -1.];
        let draw = |overlay: &mut Overlay, cursor| overlay.frame(&Input { cursor, ..Default::default() }, size[0], size[1]).list;
        let (arrows, slots, item_h) = {
            let mut fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
            let mut state = crate::ui::UiState::default();
            let input = Input::default();
            let mut result = None;
            for width in [1280, 1440, 2560, 1920] {
                let ui = Ui::new(&overlay.assets, &mut fonts, &input, &mut state, width, size[1]);
                let frame = Layout::new([width as f32, 1080.]).stats();
                let parts = stat_selectors(&ui, &f(&ui, "DifficultyPlayers"));
                let region = Rect::new(frame.x + 10., origin + 103., frame.w - 38., overlay.bestiary.modifiers.height(&ui));
                let (_, rank, slots) = modifiers::rects(&ui, region, &parts);
                assert!(slots.iter().all(|r| r.right() <= region.right() + 0.01 && r.bottom() < region.bottom()));
                assert!(rank.right() <= region.right());
                let arrow = ui.sheet_px(&parts.left)[0] * 0.5;
                let y = rank.center()[1];
                let item_h = ui.px(drop_look(&ui, &f(&ui, "FilterDropdown")).parts.item_h);
                result = Some(([[rank.x + arrow, y], [rank.right() - arrow, y]], slots, item_h));
            }
            result.unwrap()
        };
        let choice = |overlay: &Overlay, rank, id, slot: Rect| {
            let model = profile(&overlay.bestiary.catalogue().unwrap().tables, &overlay.bestiary.sel.as_ref().unwrap().info.entry, overlay.bestiary.difficulty);
            let candidate = model.candidates(rank, &[]).iter().position(|c| c.modifier.id == id).unwrap();
            let item = candidate + usize::from(rank != Rank::Champion);
            [slot.center()[0], slot.bottom() + item_h * (item as f32 + 0.5)]
        };
        let has_tip = |list: &DrawList| list.quads.iter().any(|q| q.tint == [0.024, 0.020, 0.015, 0.98]
            && matches!(q.tex, crate::draw::Tex::White));

        assert_eq!(overlay.bestiary.modifiers.options.rank, Rank::Normal);
        assert!(has_tip(&draw(overlay, slots[0].center())));
        click(overlay, slots[0].center(), size);
        assert_eq!(overlay.bestiary.modifiers.options.slots, [None; 5]);
        click(overlay, arrows[1], size);
        assert_eq!(overlay.bestiary.modifiers.options.rank, Rank::Champion);
        let possessed = ModifierId(38);
        let possessed_at = choice(overlay, Rank::Champion, possessed, slots[0]);
        click(overlay, slots[0].center(), size);
        assert!(has_tip(&draw(overlay, possessed_at)));
        click(overlay, possessed_at, size);
        let result = draw(overlay, slots[0].center());
        assert!(has_tip(&result));
        assert_eq!(overlay.bestiary.modifiers.options.slots, [Some(possessed), None, None, None, None]);
        proof(overlay, &result, "fallen-possessed-hover.png");

        click(overlay, arrows[1], size);
        assert_eq!(overlay.bestiary.modifiers.options.rank, Rank::Unique);
        assert_eq!(overlay.bestiary.modifiers.options.slots, [None; 5]);
        let stone = ModifierId(28);
        let stone_at = choice(overlay, Rank::Unique, stone, slots[0]);
        click(overlay, slots[0].center(), size);
        click(overlay, stone_at, size);
        let result = draw(overlay, neutral);
        assert_eq!(overlay.bestiary.modifiers.options.slots, [Some(stone), None, None, None, None]);
        proof(overlay, &result, "fallen-stone-skin.png");
        let physical = overlay.bestiary.lines.as_ref().unwrap().1.iter().find_map(|line| match line {
            Line::Table(t) if t.title == "Resistances" => Some(&t.rows[0].0[0]),
            _ => None,
        }).unwrap();
        assert_eq!(physical, "50 %");
        assert!(has_tip(&draw(overlay, slots[1].center())));
        click(overlay, slots[1].center(), size);
        assert_eq!(overlay.bestiary.modifiers.options.slots, [Some(stone), None, None, None, None]);

        let difficulty_right = [550., origin + 17.];
        let difficulty_left = [425., origin + 17.];
        click(overlay, difficulty_right, size);
        draw(overlay, neutral);
        assert_eq!(overlay.bestiary.difficulty, 1);
        assert_eq!(overlay.bestiary.modifiers.options.slots, [Some(stone), None, None, None, None]);
        let duplicate = choice(overlay, Rank::Unique, stone, slots[1]);
        let fire = choice(overlay, Rank::Unique, ModifierId(9), slots[1]);
        click(overlay, slots[1].center(), size);
        let hovered = draw(overlay, duplicate);
        assert!(has_tip(&hovered));
        proof(overlay, &hovered, "nightmare-disabled-duplicate.png");
        click(overlay, duplicate, size);
        assert_eq!(overlay.bestiary.modifiers.options.slots[1], None);
        click(overlay, fire, size);
        assert_eq!(overlay.bestiary.modifiers.options.slots[1], Some(ModifierId(9)));
        let result = draw(overlay, neutral);
        proof(overlay, &result, "nightmare-two-unique-modifiers.png");
        click(overlay, difficulty_left, size);
        draw(overlay, neutral);
        assert_eq!(overlay.bestiary.difficulty, 0);
        assert_eq!(overlay.bestiary.modifiers.options.slots, [Some(stone), None, None, None, None]);
        eprintln!("Combat capture Fallen rank {arrows:?}, slots {:?}, Possessed {possessed_at:?}, Stone Skin {stone_at:?}, item height {item_h}",
            slots.map(|r| r.center()));
        eprintln!("Combat capture Fallen Nightmare duplicate Stone Skin {duplicate:?}, Fire Enchanted {fire:?}");
        click(overlay, arrows[0], size);
        click(overlay, arrows[0], size);
        assert_eq!(overlay.bestiary.modifiers.options.rank, Rank::Normal);
        assert_eq!(overlay.bestiary.modifiers.options.slots, [None; 5]);
    }

    fn verify_named_damage_and_traits(overlay: &mut Overlay) {
        use data::modifiers::Rank;
        let size = [1920, 1080];
        let frame = Layout::new([1920., 1080.]).stats();
        let x = frame.x + 65.;
        let draw = |overlay: &mut Overlay, cursor, wheel| overlay.frame(&Input { cursor, wheel, ..Default::default() }, size[0], size[1]).list;
        let anchors = |overlay: &Overlay, table_name: &str, row_id: usize| {
            let mut fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
            let mut state = crate::ui::UiState::default();
            let input = Input::default();
            let ui = Ui::new(&overlay.assets, &mut fonts, &input, &mut state, size[0], size[1]);
            let field = f(&ui, "InfoText");
            let lines = &overlay.bestiary.lines.as_ref().unwrap().1;
            let tiers = overlay.bestiary.catalogue().unwrap().tables.terror.as_ref().unwrap().herald_set(overlay.bestiary.difficulty).map_or(0, |h| h.tiers.len());
            let controls = ui.px(206. + if tiers > 0 { 56. } else { 0. });
            let height = controls + overlay.bestiary.modifiers.height(&ui);
            let width = frame.w - ui.px(76.);
            let page = layout_page(&ui, &field, width, height, lines);
            let origin = frame.y + 35.;
            let table_index = lines.iter().filter_map(|line| match line {
                Line::Table(table) => Some(&table.title), _ => None,
            }).position(|name| name == table_name).unwrap();
            let (table_y, rows) = page.pieces.iter().filter_map(|piece| match piece {
                Piece::Table { y, rows, .. } => Some((*y, rows)), _ => None,
            }).nth(table_index).unwrap();
            let target_y = origin + table_y + rows[..row_id + 1].iter().map(|row| row.height).sum::<f32>() + rows[row_id + 1].height * 0.5;
            [origin + page.stats_y.unwrap(), target_y, page.height, controls]
        };

        assert!(overlay.bestiary.select_by_name("Blood Raven"));
        let normal = draw(overlay, [-1., -1.], 0);
        assert_eq!(overlay.bestiary.modifiers.options.rank, Rank::Normal);
        proof(overlay, &normal, "blood-raven-normal.png");
        let [origin, attack_y, _, _] = anchors(overlay, "Attacks", 0);
        for d in [1, 2] {
            click(overlay, [550., origin + 17.], size);
            draw(overlay, [-1., -1.], 0);
            assert_eq!(overlay.bestiary.difficulty, d);
        }
        let [_origin, missile_y, height, _] = anchors(overlay, "Skills", 2);
        let notch = 54.;
        let wheel = (missile_y - 710.).max(0.).div_euclid(notch) as i32 + 1;
        let visible_height = frame.h - 45.;
        let offset = (wheel as f32 * notch).min((height - visible_height).max(0.));
        draw(overlay, [x, 710.], -wheel);
        let aim = [x, missile_y - offset];
        let tooltip = draw(overlay, aim, 0);
        assert!(tooltip.quads.iter().any(|q| q.tint == [0.024, 0.020, 0.015, 0.98]
            && matches!(q.tex, crate::draw::Tex::White)));
        proof(overlay, &tooltip, "blood-raven-hell-missile-hover.png");
        eprintln!("Combat capture Blood Raven difficulty [[425, {}], [550, {}]], Normal attack hover [{x}, {attack_y}], Hell Fire Arrow wheel {wheel} at [{x}, 710], hover {aim:?}", origin + 17., origin + 17.);

        assert!(overlay.bestiary.select_by_name("Corpsefire"));
        let named = draw(overlay, [-1., -1.], 0);
        assert_eq!(overlay.bestiary.modifiers.options.rank, Rank::Unique);
        assert_eq!(overlay.bestiary.modifiers.options.slots, [None; 5]);
        proof(overlay, &named, "corpsefire-hell-locked.png");
        let [origin, _, _, controls] = anchors(overlay, "Life and experience", 0);
        let fixed = [560., origin + controls + 98.5];
        let locked = draw(overlay, fixed, 0);
        assert!(locked.quads.iter().any(|q| q.tint == [0.024, 0.020, 0.015, 0.98]
            && matches!(q.tex, crate::draw::Tex::White)));
        click(overlay, fixed, size);
        assert_eq!(overlay.bestiary.modifiers.options.slots, [None; 5]);
        proof(overlay, &locked, "corpsefire-locked-hover.png");
        eprintln!("Combat capture Corpsefire locked hover {fixed:?}; overview origin {origin}");

        assert!(overlay.bestiary.select_by_name("fallen1"));
        overlay.bestiary.difficulty = 0;
        draw(overlay, [-1., -1.], 0);
        assert_eq!(overlay.bestiary.modifiers.options.rank, Rank::Normal);
    }

    #[test]
    fn cinematic_picker_keeps_the_actor_and_routes_fullscreen_chrome() {
        let reader = GameReader::new().expect("the installed game files");
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        // these checks measure the previous layout, still selectable (D2R_BESTIARY_*_TRIAL=strip / dropdown)
        overlay.bestiary.trial = super::super::trial::Trial::LEGACY;
        open_windowed(&mut overlay);
        overlay.bestiary.wait_loaded().unwrap();
        overlay.bestiary.view_attached = true;
        overlay.bestiary.enable_stone_preview();
        overlay.bestiary.enable_cinematic_preview();
        overlay.bestiary.set_nr_controls(false, 0, 0, true, true);
        overlay.bestiary.set_nr_stabilization(true, None);
        assert!(overlay.bestiary.select_by_name("zombie1"));
        assert!(overlay.bestiary.pick_anim("WL"));
        overlay.frame(&Input::default(), 1920, 1080);
        overlay.bestiary.set_preview_yaw(0.5);
        let opening = overlay.frame(&Input::default(), 1920, 1080).list;
        proof(&overlay, &opening, "regular-ui.png");
        let regular = overlay.bestiary.view().unwrap().clone();
        let start = enter_area(origin(&overlay.assets, [1920., 1080.], 0.5), 0.5);
        eprintln!("Overview capture entry {:?}", start.center());
        click(&mut overlay, start.center(), [1920, 1080]);
        let visible = overlay.frame(&Input::default(), 1920, 1080).list;
        let full = Rect::new(0., 0., 1920., 1080.);
        let view = overlay.bestiary.view().unwrap();
        assert_eq!(
            (view.rect, view.visible, view.cinematic_scene),
            (full, full, Some(CinematicAct::I))
        );
        assert_eq!(
            (&view.monstats_id, &view.mode, view.serial, view.stage),
            (
                &regular.monstats_id,
                &regular.mode,
                regular.serial,
                regular.stage
            )
        );
        assert!(visible.quads.len() > view.quads_from);
        assert_eq!(view.yaw, 0.);
        proof(&overlay, &visible, "cinematic-ui.png");

        let layout = Layout::new([1920., 1080.]);
        let settings = overlay.bestiary.lighting;
        let map_light = layout.control(&overlay.assets.fields(LAYOUT, "MapLightBrightness"));
        click(&mut overlay, [map_light.x + 5., map_light.center()[1]], [1920, 1080]);
        assert_eq!(overlay.bestiary.lighting.map_brightness_pct, settings.map_brightness_pct);
        let map_reflections = layout.control(&overlay.assets.fields(LAYOUT, "MapLightReflections"));
        click(&mut overlay, [map_reflections.x + 5., map_reflections.center()[1]], [1920, 1080]);
        assert_eq!(overlay.bestiary.lighting.map_reflections_pct, settings.map_reflections_pct);
        assert!(
            !overlay
                .bestiary
                .preview_pointer_rect([1920., 1080.], full)
                .contains(layout.search().center())
        );
        let (_, field) = layout.act_picker();
        let row_height = num(overlay
            .assets
            .fields(LAYOUT, "FilterDropdown")
            .get("itemHeight"))
        .unwrap_or(43.)
            * 0.5;
        for (index, &(backdrop, _)) in STAGES[2..].iter().enumerate() {
            let act = backdrop.act().unwrap();
            click(&mut overlay, field.center(), [1920, 1080]);
            click(
                &mut overlay,
                [
                    field.center()[0],
                    field.bottom() + row_height * (index as f32 + 0.5),
                ],
                [1920, 1080],
            );
            assert_eq!(overlay.bestiary.view().unwrap().cinematic_scene, Some(act));
            assert_eq!(overlay.bestiary.view().unwrap().serial, regular.serial);
        }
        let anim = layout.control(&overlay.assets.fields(LAYOUT, "AnimDropdown"));
        let neutral = overlay
            .bestiary
            .sel
            .as_ref()
            .unwrap()
            .anims
            .iter()
            .position(|pick| pick.key.as_deref() == Some("NU"))
            .unwrap();
        click(&mut overlay, anim.center(), [1920, 1080]);
        click(
            &mut overlay,
            [
                anim.center()[0],
                anim.bottom() + row_height * (neutral as f32 + 0.5),
            ],
            [1920, 1080],
        );
        assert_eq!(overlay.bestiary.view().unwrap().mode, "NU");

        let nr = layout.control(&overlay.assets.fields(LAYOUT, "NrToggle"));
        click(&mut overlay, nr.center(), [1920, 1080]);
        assert!(matches!(
            overlay.bestiary.take_nr_edit(),
            Some(NrEdit::Enabled(true))
        ));
        let stabilization = layout.control(&overlay.assets.fields(LAYOUT, "NrStabilizationToggle"));
        click(&mut overlay, stabilization.center(), [1920, 1080]);
        assert_eq!(overlay.bestiary.take_nr_edit(), None);
        overlay.bestiary.set_nr_controls(true, 0, 0, true, true);
        let list = click(&mut overlay, stabilization.center(), [1920, 1080]);
        assert_eq!(overlay.bestiary.take_nr_edit(), Some(NrEdit::Stabilization(false)));
        proof(&overlay, &list, "cinematic-stabilization.png");
        overlay.bestiary.set_nr_stabilization(false, None);
        let narrow_size = [960, 720];
        let narrow = Layout::new(narrow_size.map(|v| v as f32));
        let field = |key| narrow.control(&overlay.assets.fields(LAYOUT, key));
        let label = field("NrStabilizationTitle");
        assert!(label.x >= field("NrStabilizationToggle").right());
        assert!(label.right() <= narrow.inner(narrow.right).right());
        assert!(field("NrToggle").bottom() < label.y);
        assert!(label.bottom() < field("NrProfileSlider").y);
        let camera_bottom = field("MonsterLightDistance").bottom() + narrow.px(22. + 3. * 92.);
        assert!(camera_bottom < narrow.navigation().0.y);
        click(&mut overlay, label.center(), narrow_size);
        assert_eq!(overlay.bestiary.take_nr_edit(), Some(NrEdit::Stabilization(true)));
        overlay.bestiary.set_nr_stabilization(true, None);
        eprintln!("Bestiary stabilization Cinematic checkbox {:?}", stabilization.center());
        click(&mut overlay, layout.search().center(), [1920, 1080]);
        assert!(overlay.bestiary.search_focused());
        for key in b"FALLEN" {
            overlay.key(*key as usize);
        }
        overlay.frame(&Input::default(), 1920, 1080);
        assert_eq!(overlay.bestiary.search.to_ascii_lowercase(), "fallen");
        let first = layout.catalogue("MonsterList");
        click(
            &mut overlay,
            [first.center()[0], first.y + 10.],
            [1920, 1080],
        );
        assert_eq!(overlay.bestiary.view().unwrap().monstats_id, "fallen1");
        let draw = |overlay: &mut Overlay, cursor| {
            overlay.frame(&Input { cursor, ..Default::default() }, 1920, 1080).list
        };
        let has_tip = |list: &DrawList| {
            list.quads.iter().any(|q| q.tint == [0.024, 0.020, 0.015, 0.98]
                && matches!(q.tex, crate::draw::Tex::White))
        };
        let layout = Layout::new([1920., 1080.]);
        let arrow = layout.arrow();
        assert_eq!(arrow.center()[1], 540.);
        let hover = draw(&mut overlay, arrow.center());
        assert!(has_tip(&hover));
        proof(&overlay, &hover, "advanced-pointer-hover.png");
        assert!(!has_tip(&draw(&mut overlay, [arrow.x - 1., arrow.center()[1]])));
        let expected_fill = layout.inset_panel(layout.left, FRAME_INSET * 0.5);
        assert!(hover.quads.iter().any(|q| q.dst == expected_fill.arr() && q.tint == [0., 0., 0., 0.66]));
        let stats = click(&mut overlay, layout.arrow().center(), [1920, 1080]);
        proof(&overlay, &stats, "advanced-stats-ui.png");
        assert!(overlay.bestiary.cinematic.unwrap().stats);
        assert_eq!(
            overlay.bestiary.lines.as_ref().unwrap().0.entry,
            overlay.bestiary.sel.as_ref().unwrap().entry
        );
        assert!(
            !overlay
                .bestiary
                .preview_pointer_rect([1920., 1080.], full)
                .contains(layout.stats().center())
        );
        assert!(layout.stats().w >= 900.);
        let origin = verify_difficulty_and_players(&mut overlay);
        verify_modifiers(&mut overlay, origin);
        verify_named_damage_and_traits(&mut overlay);
        let page_top = layout.stats().y + 35.;
        let toggle = [layout.stats().x + 27.5, origin + 50.5];
        let mut fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
        let mut state = crate::ui::UiState::default();
        let input = Input::default();
        let ui = Ui::new(&overlay.assets, &mut fonts, &input, &mut state, 1920, 1080);
        let parts = crate::options::slider_parts(&ui);
        let row = Rect::new(layout.stats().x + 10., origin + 67., layout.stats().w - 38., 32.);
        let [back, track, forward] = ui.slider_row_parts(&parts, row).unwrap();
        let thumb = ui.sheet_px(&parts.thumb)[0];
        let slide = |x| [x, track.center()[1]];
        let ends = [track.x + thumb * 0.5, track.right() - thumb * 0.5];
        eprintln!("Overview capture arrow {:?}, TZ toggle {toggle:?}, TZ arrows {:?} {:?}, track {track:?}, thumb {thumb}",
            arrow.center(), back.center(), forward.center());
        drop(ui);
        let t = draw(&mut overlay, toggle);
        assert!(has_tip(&t));
        proof(&overlay, &t, "terror-control-hover.png");
        let old = overlay.bestiary.terror_level;
        click(&mut overlay, forward.center(), [1920, 1080]);
        assert_eq!(overlay.bestiary.terror_level, old);
        click(&mut overlay, toggle, [1920, 1080]);
        assert!(overlay.bestiary.terror);
        click(&mut overlay, forward.center(), [1920, 1080]);
        assert_eq!(overlay.bestiary.terror_level, old + 1);
        click(&mut overlay, back.center(), [1920, 1080]);
        assert_eq!(overlay.bestiary.terror_level, old);
        click(&mut overlay, slide(ends[0]), [1920, 1080]);
        let min = overlay.bestiary.terror_level;
        click(&mut overlay, back.center(), [1920, 1080]);
        assert_eq!(overlay.bestiary.terror_level, min);
        click(&mut overlay, slide(ends[1]), [1920, 1080]);
        let max = overlay.bestiary.terror_level;
        assert!(max > old);
        click(&mut overlay, forward.center(), [1920, 1080]);
        assert_eq!(overlay.bestiary.terror_level, max);
        for (cursor, pressed, down, expected) in [
            (slide(ends[1]), true, true, max),
            (slide(back.x - 2.), false, true, min),
            (slide(forward.right() + 2.), false, true, max),
            (slide(forward.right() + 2.), false, false, max),
        ] {
            overlay.frame(&Input { cursor, pressed, down, released: !down, ..Default::default() }, 1920, 1080);
            assert_eq!(overlay.bestiary.terror_level, expected);
        }
        assert_eq!((overlay.bestiary.difficulty, overlay.bestiary.players), (0, 0));
        let ui = Ui::new(&overlay.assets, &mut fonts, &input, &mut state, 1920, 1080);
        let lines = &overlay.bestiary.lines.as_ref().unwrap().1;
        let height = ui.px(206.) + overlay.bestiary.modifiers.height(&ui);
        let page = layout_page(&ui, &f(&ui, "InfoText"), row.w, height, lines);
        let first_table_header = page.pieces.iter().find_map(|piece| match piece {
            Piece::Table { y, rows, .. } => Some(y + rows[0].height * 0.5),
            _ => None,
        }).unwrap();
        let rank = [layout.stats().x + 65., page_top + first_table_header];
        let t = draw(&mut overlay, rank);
        // the computed point against the first table header as drawn (paint_page fills it with tableHeadColor)
        let head_bg = {
            let ui = Ui::new(&overlay.assets, &mut fonts, &input, &mut state, 1920, 1080);
            color(f(&ui, "InfoText").get("tableHeadColor"), [0.17, 0.14, 0.09, 0.95])
        };
        let head = t.quads.iter().find(|q| matches!(q.tex, crate::draw::Tex::White) && q.tint == head_bg
            && layout.stats().contains([q.dst[0] + 1., q.dst[1] + 1.])).map(|q| Rect::new(q.dst[0], q.dst[1], q.dst[2], q.dst[3]))
            .expect("first stats table header drawn");
        eprintln!("Rank hover {rank:?}: drawn first table header {head:?}");
        assert!(head.contains(rank), "rank hover {rank:?} outside the drawn header row {head:?}");
        assert!(has_tip(&t));
        proof(&overlay, &t, "rank-hover.png");
        let sound = layout.control(&overlay.assets.fields(LAYOUT, "SoundsDropdown"));
        let pick = overlay.bestiary.sel.as_ref().unwrap().sounds.iter().position(|s| s.key.is_some()).unwrap();
        let item = [sound.center()[0], sound.bottom() + row_height * (pick as f32 + 0.5)];
        assert!(!has_tip(&draw(&mut overlay, sound.center())));
        click(&mut overlay, sound.center(), [1920, 1080]);
        assert!(has_tip(&draw(&mut overlay, item)));
        click(&mut overlay, item, [1920, 1080]);
        assert_eq!(overlay.bestiary.sound, pick);
        // 8b195dd34: the Sounds list stays open after a pick (its header tip waits while a list is open); dismiss it
        assert!(!has_tip(&draw(&mut overlay, sound.center())));
        click(&mut overlay, sound.center(), [1920, 1080]);
        let t = draw(&mut overlay, sound.center());
        assert!(has_tip(&t));
        proof(&overlay, &t, "selected-sound-hover.png");
        eprintln!("Overview capture sound {:?}, first item {item:?}, rank {rank:?}", sound.center());

        assert!(overlay.bestiary.select_by_name("diablo"));
        draw(&mut overlay, [-1., -1.]);
        let unknown = overlay.bestiary.sel.as_ref().unwrap().sound_tips.iter()
            .position(|tip| tip == "Trigger: unknown").unwrap();
        let item = [sound.center()[0], sound.bottom() + row_height * (unknown as f32 + 0.5)];
        click(&mut overlay, sound.center(), [1920, 1080]);
        click(&mut overlay, item, [1920, 1080]);
        assert_eq!(overlay.bestiary.sound, unknown);
        click(&mut overlay, sound.center(), [1920, 1080]); // dismiss the Sounds list kept open after the pick
        let t = draw(&mut overlay, sound.center());
        assert!(has_tip(&t));
        proof(&overlay, &t, "unknown-sound-hover.png");
        eprintln!("Overview capture unknown sound item {item:?}");
        assert!(overlay.bestiary.select_by_name("fallen1"));

        for width in [1280, 1440, 1920, 2560] {
            let size = [width, 1080];
            let layout = Layout::new([width as f32, 1080.]);
            let input = Input { cursor: [-1., -1.], ..Default::default() };
            let output = overlay.frame(&input, size[0], size[1]);
            assert!(output.list.quads.iter().all(|q| q.dst[0] + q.dst[2] <= width as f32 + 0.01));
            assert!(layout.stats().right() <= layout.right.x);
        }

        overlay.key(HIDE_UI_KEY);
        let hidden = overlay.frame(&Input::default(), 1920, 1080).list;
        let view = overlay.bestiary.view().unwrap();
        assert_eq!(
            (view.rect, view.visible, view.cinematic_scene),
            (full, full, Some(CinematicAct::V))
        );
        assert_eq!(hidden.quads.len(), view.quads_from);
        assert_eq!(
            overlay.bestiary.preview_pointer_rect([1920., 1080.], full),
            full
        );
        assert!(!overlay.bestiary.search_focused());
        assert!(overlay.bestiary.drag_preview(100., 50.));
        assert!(overlay.bestiary.view().unwrap().yaw > 0.);
        assert_eq!(overlay.bestiary.view().unwrap().tilt_deg, 0.);
        overlay.key(HIDE_UI_KEY);
        overlay.frame(&Input::default(), 1280, 720);
        let resized = overlay.bestiary.view().unwrap();
        assert_eq!(resized.rect, Rect::new(0., 0., 1280., 720.));
        assert!(!overlay.bestiary.cinematic.unwrap().hidden);
        assert_eq!(resized.monstats_id, "fallen1");
        let (_, back) = Layout::new([1280., 720.]).navigation();
        click(&mut overlay, back.center(), [1280, 720]);
        overlay.frame(&Input::default(), 1280, 720);
        let restored = overlay.bestiary.view().unwrap();
        assert_eq!(restored.monstats_id, "fallen1");
        assert_eq!(restored.cinematic_scene, None);
        assert_eq!(restored.stage, regular.stage);
        // Selecting Fallen reset the regular camera before the cinematic drag.
        assert_eq!(restored.yaw, 0.);
    }
    /// Bestiary header / search layouts (user's final choice 2026-11-25), one launch: the default (A2209 frame 1 + results
    /// header) and the alternatives drawn from the installed art at 1920x1080, 960x720 and 1280x1024 (width-clamped
    /// rails), with the cog / search input routes, the raised ink-centred titles, every installed name's measured fit,
    /// the reference ratios at 1080p and a screenshot each; the legacy layout stays selectable.
    #[test]
    fn installed_bestiary_layout_trials_draw_and_input() {
        use super::super::trial::{self, Header, Search, Trial};
        use crate::draw::Tex;
        let reader = GameReader::new().expect("the installed game files");
        let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
        if std::env::var_os(trial::HEADER_ENV).is_none() && std::env::var_os(trial::SEARCH_ENV).is_none() {
            assert_eq!(overlay.bestiary.trial, Trial { header: Header::Tab(0), search: Search::Results }, "no env switch: the new default");
        }
        let sheet = |overlay: &Overlay, name| overlay.assets.sheet(name).unwrap();
        let tabs = sheet(&overlay, trial::TABS);
        let new_char = sheet(&overlay, trial::NEW_CHAR);
        let entry = sheet(&overlay, trial::NAME_ENTRY);
        let cog = sheet(&overlay, trial::COG);
        assert_eq!((tabs.size(), tabs.frames), ([332., 83.], 3));
        assert_eq!((new_char.size(), new_char.frames), ([670., 155.], 2));
        assert_eq!(entry.size(), trial::NAME_SIZE);
        assert_eq!((cog.size(), cog.frames), (trial::COG_SIZE, 4));
        let title = overlay.assets.bestiary_title.as_ref().unwrap();
        assert_eq!((title.size(), title.frames), ([310., 80.], 1));
        // FNV-1a of the player-approved 310 x 80 RGBA preview, including transparent pixels.
        let hash = title.rgba.iter().fold(0xcbf29ce484222325u64, |h, &v| (h ^ u64::from(v)).wrapping_mul(0x100000001b3));
        assert_eq!(hash, 0x04f26c9607852f1f, "centered title must match the approved source pixels");
        let crops: Vec<_> = (0..3).map(|frame| trial::tab_face(frame).unwrap()).collect();
        for (frame, crop) in crops.iter().enumerate() {
            eprintln!("A2209 frame {} crop {:?} body {}", frame + 1, crop.src, crop.body_h);
            let expected = if frame == 0 { [0., 0., 310., 80.] } else { [5., 5., 322., 66.] };
            assert_eq!(crop.src, expected, "frame {} must exclude the original outer rim", frame + 1);
        }
        assert!(crops[0].src[3] > crops[0].body_h + 4., "frame 1 keeps the blue gem below its body");
        eprintln!("A2255 frame 0 crop {:?}", trial::tab_crop(&new_char, 0).unwrap().src);
        let sheet_quads = |list: &DrawList, sheet: &crate::assets::SheetRef| -> Vec<crate::draw::Quad> {
            list.quads.iter().filter(|q| matches!(&q.tex, Tex::Sheet(s) if Arc::ptr_eq(s, sheet))).cloned().collect()
        };
        let near = |a: f32, b: f32, tolerance: f32| (a - b).abs() <= tolerance;
        let ink_box = |quads: &[&crate::draw::Quad]| quads.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| {
            [b[0].min(q.dst[0]), b[1].min(q.dst[1]), b[2].max(q.dst[0] + q.dst[2]), b[3].max(q.dst[1] + q.dst[3])]
        });
        let bosses = data::Filter::choices().iter().position(|(kind, _)| *kind == data::catalog::FilterKind::Bosses).unwrap();
        let fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
        let title_style = st(&overlay.assets.fields("characterstatspanelhd.json", "StatsPanelTitle"), "style");
        let input_field = overlay.assets.fields(LAYOUT, "SearchInput");
        let hint = input_field["hintText"].as_str().unwrap_or("").to_owned();
        let input_style = st(&input_field, "style");

        overlay.bestiary.wait_loaded().unwrap();
        let catalogue = overlay.bestiary.catalogue().unwrap();
        let long = catalogue.entries.iter().enumerate().filter(|(_, entry)| entry.name.as_ref().is_some_and(|name| name.is_ascii()))
            .max_by_key(|(_, entry)| entry.label().len()).unwrap().0;
        let long_name = catalogue.entries[long].label();
        let names: Vec<(usize, String)> = catalogue.entries.iter().enumerate().map(|(index, entry)| (index, entry.label())).collect();
        let results = |header| Trial { header, search: Search::Results };
        let trials = [results(Header::Tab(0)), results(Header::Tab(1)), results(Header::Tab(2)), results(Header::NewChar), Trial::LEGACY];
        let mut shots = Vec::new();
        overlay.bestiary.trial = Trial::default();
        overlay.open(Screen::Pause);
        click(&mut overlay, [960., 633.], [1920, 1080]);

        for [w, h] in [[1920, 1080], [960, 720], [1280, 1024]] {
            let size = [w, h];
            let px = size.map(|axis| axis as f32);
            overlay.bestiary.trial = Trial::default();
            assert_eq!(overlay.screen, Screen::Bestiary);
            assert!(overlay.bestiary.cinematic.unwrap().unified);
            let (item_h, tile_name) = {
                let mut fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
                let mut state = crate::ui::UiState::default();
                let input = Input::default();
                let ui = Ui::new(&overlay.assets, &mut fonts, &input, &mut state, w, h);
                let look = drop_look(&ui, &f(&ui, "FilterDropdown"));
                (ui.px(look.parts.item_h), look.parts.center.clone())
            };
            let tile = overlay.assets.sheet(&tile_name).unwrap();
            let base = Layout::new(px);
            let idle = Input { cursor: [-1., -1.], ..Default::default() };
            for trial in trials {
                let header = trial.header;
                let tag = format!("{}-{w}x{h}", trial.label());
                overlay.bestiary.trial = trial;
                assert!(overlay.bestiary.select_by_name("fallen1"));
                let layout = Layout::with(px, trial, &overlay.assets);
                if trial == Trial::LEGACY {
                    for key in ["SearchTitle", "SearchInput", "FilterDropdown", "CountText", "MonsterList"] {
                        assert_eq!(layout.fullscreen_catalogue(key), base.fullscreen_catalogue(key), "{tag} {key}");
                    }
                    assert_eq!(layout.title_strip(layout.right), base.title_strip(base.right));
                    assert_eq!(layout.rail_cell(0, 0), base.rail_cell(0, 0));
                }
                let frame = overlay.frame(&idle, w, h).list;
                if header == Header::Tab(0) && trial.search == Search::Results {
                    let rail_sliders = sheet_quads(&frame, &sheet(&overlay, r"PauseMenu\HorizontalScroll"));
                    let pieces: Vec<_> = rail_sliders.iter().filter(|q| q.dst[0] >= layout.right.x).collect();
                    assert!(!pieces.is_empty() && pieces.len() % 3 == 0);
                    for triple in pieces.chunks_exact(3) {
                        for part in [triple[0], triple[2]] {
                            assert_eq!(part.src[2], 124.);
                            assert!(near(part.dst[2], part.src[2] * part.dst[3] / part.src[3], 0.501));
                        }
                        for pair in triple.windows(2) {
                            let join = pair[1].dst[0];
                            assert_eq!(join.fract(), 0., "{tag}: track pieces share a pixel edge");
                            assert!(near(pair[0].dst[0] + pair[0].dst[2], join, 0.001));
                        }
                        assert_eq!(triple[1].src[2], 371.);
                        assert!(triple[1].dst[2] / 371. < triple[1].dst[3] / 61.);
                    }
                    for name in [r"PauseMenu\LeftArrow", r"PauseMenu\RightArrow", r"PauseMenu\HorizontalIndicator"] {
                        let widget = sheet(&overlay, name);
                        let quads = sheet_quads(&frame, &widget);
                        let right_rail: Vec<_> = quads.iter().filter(|q| q.dst[0] >= layout.right.x).collect();
                        assert!(!right_rail.is_empty());
                        for q in right_rail {
                            assert!(near(q.dst[2] / q.src[2], q.dst[3] / q.src[3], 0.001), "{tag} {name}");
                        }
                    }
                }
                let label = names[overlay.bestiary.sel.as_ref().unwrap().entry].1.clone();
                for (side, text) in [(layout.left, "Bestiary".to_string()), (layout.right, label.clone())] {
                    verify_trial_header(&overlay, &frame, &layout, &fonts, title_style, side, &text, &tag, size);
                }
                // the content clears a taller header on both rails; the bottom-anchored controls stay
                if let Some(art) = trial::header_art(&overlay.assets, header, layout.left, layout.scale) {
                    assert!(layout.shift > 0., "{tag}");
                    assert_eq!(layout.anchor, art.dst.bottom(), "{tag}");
                    assert!(layout.catalogue("SearchInput").y >= art.dst.bottom(), "{tag}");
                    assert!(layout.act_picker().0.y >= art.dst.bottom(), "{tag}");
                    assert_eq!(layout.coloring_rows(false), base.coloring_rows(false), "{tag}");
                    assert_eq!(layout.fullscreen_hide(), base.fullscreen_hide(), "{tag}");
                }
                let list = layout.fullscreen_catalogue("MonsterList");
                assert!(list.h > layout.px(400.), "{tag}: list {list:?}");
                assert!(layout.catalogue("CountText").bottom() <= list.y + layout.px(1.), "{tag}");
                if trial.search == Search::Results {
                    let inner = layout.inner(layout.left);
                    let input = layout.catalogue("SearchInput");
                    let cog_r = layout.catalogue("FilterCog");
                    let count_r = layout.catalogue("CountText");
                    let bar = layout.fullscreen_catalogue("MonsterListScrollBar");
                    let entries = sheet_quads(&frame, &entry);
                    assert_eq!(entries.len(), 1, "{tag}");
                    assert_eq!(entries[0].dst, input.arr(), "{tag}");
                    assert!(near(input.w / input.h, 882. / 143., 0.01) && near(input.w, inner.w, 0.01), "{tag}: entry");
                    let [rim_l, rim_r] = [49., 832.].map(|edge| input.x + input.w * edge / 882.);
                    assert!(near(list.x, rim_l, 0.01) && near(list.right(), rim_r, 0.01), "{tag}: search rim");
                    assert!(near(count_r.x, list.x, 0.01) && near(bar.x, list.right() + layout.px(8.), 0.01), "{tag}: result gutter");
                    assert!(near(cog_r.right(), list.right(), 0.01) && cog_r.right() < bar.x, "{tag}: cog before the scroll bar");
                    assert!(near(cog_r.h, layout.px(44.), 0.01) && near(cog_r.w / cog_r.h, 92. / 88., 0.001), "{tag}: cog {cog_r:?}");
                    assert!(cog_r.bottom() <= list.y && list.y - cog_r.bottom() <= layout.px(8.), "{tag}: cog just above the list");
                    // balanced clearances, measured on the drawn quads: the header's straight bottom border (not the
                    // crystal tip) -> visible search art top equals visible search art bottom -> results header (cog) top
                    let left_art = trial::header_art(&overlay.assets, header, layout.left, layout.scale);
                    let header_bottom = left_art.as_ref().map_or(layout.title_strip(layout.left).bottom(), |art| art.border);
                    if let (Some(art), Header::Tab(frame_index)) = (&left_art, header) {
                        // the border row on the source art: an off-centre column (10 % in from the cropped left edge)
                        // is solid metal down to body_h and clear right below it; the crystal hangs lower in the middle
                        let crop = trial::tab_face(frame_index).unwrap();
                        let [fx, _, _, _] = art.sheet.frame_rect(art.frame);
                        let column = fx + crop.src[0] as u32 + (crop.src[2] as u32) / 10;
                        let alpha = |y: f32| art.sheet.rgba[(((crop.src[1] + y) as u32 * art.sheet.strip_w + column) * 4 + 3) as usize];
                        assert!(alpha(crop.body_h - 1.) >= 128 && alpha(crop.body_h) < 128, "{tag}: straight border row on the source");
                        if frame_index == 0 {
                            assert!(crop.src[3] > crop.body_h, "{tag}: the crystal hangs below the border");
                            assert!(art.border < art.dst.bottom() - 1., "{tag}: border above the crystal tip");
                        } else {
                            // The approved alternate crops retain five transparent rows below the trim.
                            let tail = art.dst.h * 5. / 66.;
                            assert!((art.dst.bottom() - art.border - tail).abs() < 0.01, "{tag}: alternate tab trim");
                        }
                        if w == 1920 && frame_index == 0 {
                            // and on the rendered raster at the same column (the default frame 1, whose bottom metal is
                            // bright there; frames 2 and 3 are near black at that column): metal above the border, the
                            // panel below
                            let mut rgba = vec![255u8; (w * h * 4) as usize];
                            for pixel in rgba.chunks_exact_mut(4) {
                                pixel[..3].fill(38);
                            }
                            crate::draw::raster(&frame, overlay.glyphs(), &mut rgba, w, h);
                            let x = (art.dst.x + art.dst.w * 0.1).round() as u32;
                            let luma = |y: f32| {
                                let o = ((y.round() as u32 * w + x) * 4) as usize;
                                0.299 * rgba[o] as f32 + 0.587 * rgba[o + 1] as f32 + 0.114 * rgba[o + 2] as f32
                            };
                            let (above, below) = (luma(art.border - 2.), luma(art.border + 2.));
                            eprintln!("RASTER {tag}: column x {x}: luma {above:.0} at border - 2, {below:.0} at border + 2 (border y {:.1}, crystal tip {:.1})",
                                art.border, art.dst.bottom());
                            assert!(above > below + 8., "{tag}: the border row on the raster");
                        }
                    }
                    let crop = trial::tab_crop(&entry, 0).unwrap();
                    let drawn = entries[0].dst;
                    let visible_top = drawn[1] + drawn[3] * crop.src[1] / 143.;
                    // A2151's solid rim ends at row 133, followed by nine rows of shadow.
                    let visible_bottom = drawn[1] + drawn[3] * 134. / 143.;
                    let cog_top = sheet_quads(&frame, &cog)[0].dst[1];
                    let (above, below) = (visible_top - header_bottom, cog_top - visible_bottom);
                    eprintln!("CLEARANCE {tag}: header border {header_bottom:.1} -> search art {visible_top:.1}..{visible_bottom:.1} \
                        -> cog top {cog_top:.1}: {above:.1} px above, {below:.1} px below");
                    if matches!(header, Header::Tab(_)) {
                        assert!(near(above, layout.px(51.), 0.5) && near(below, layout.px(41.), 0.5),
                            "{tag}: reference clearances {above} / {below}");
                    } else {
                        assert!(above > 0. && near(above, below, 0.5), "{tag}: clearances {above} / {below}");
                    }
                    assert!(count_r.right() < cog_r.x && near(count_r.center()[1], cog_r.center()[1], layout.px(6.)), "{tag}: one header row");
                    // the hint fills the black field from the source text inset; the count is the enlarged live line
                    let text_box = trial::name_text(input);
                    let hint_glyphs: Vec<_> = frame.quads.iter().filter(|q| matches!(q.tex, Tex::Glyphs) && q.tint[..3] != [0.; 3]
                        && text_box.contains([q.dst[0] + q.dst[2] * 0.5, q.dst[1] + q.dst[3] * 0.5])).collect();
                    let hint_ink = ink_box(&hint_glyphs);
                    let count_glyphs: Vec<_> = frame.quads.iter().filter(|q| matches!(q.tex, Tex::Glyphs) && q.tint[..3] != [0.; 3]
                        && count_r.contains([q.dst[0] + q.dst[2] * 0.5, q.dst[1] + q.dst[3] * 0.5])).collect();
                    let count_ink = ink_box(&count_glyphs);
                    let k = cinematic_chrome::opening(layout.left).w / trial::TITLE_OPENING;
                    let hint_em = trial::SEARCH_TEXT_EM * layout.scale;
                    if !hint.is_empty() {
                        let full = fonts.ink(input_style.face, hint_em, input_style.kerning, &hint).unwrap();
                        assert!(near(hint_ink[3] - hint_ink[1], full[3] - full[1], 2.), "{tag}: hint {hint_ink:?} vs {full:?}");
                        assert!(near(hint_ink[0], text_box.x, 2. + 2. * k), "{tag}: hint inset");
                    }
                    assert!(near(count_ink[0], count_r.x, 3.) && near((count_ink[1] + count_ink[3]) * 0.5, count_r.center()[1], 3.), "{tag}: count");
                    if header == Header::NewChar && w == 1920 {
                        // the user / root reference, 1080p (328 px opening): header 56..342 x 44..88, hint ink from x 86
                        // centred at y 138 (~18 px em), count from x 59 centred at y 212 (~17 px), cog 303..325 x
                        // 202..224, first list row at y 227; rows below the header follow the A2255 crop's height
                        let art = trial::header_art(&overlay.assets, header, layout.left, layout.scale).unwrap();
                        let down = art.dst.bottom() - 88.;
                        eprintln!("REFERENCE 1080p: header {:?} (ref 56..342 x 44..88, rows shifted {down:+.1}), hint ink {:?} (ref x 86, cy 138), \
                            count ink {:?} (ref x 59, cy 212), cog {:?} (ref 303..325 x 202..224), list y {:.1} (ref 227)",
                            art.dst.arr().map(|v| v.round()), hint_ink.map(|v| v.round()), count_ink.map(|v| v.round()),
                            cog_r.arr().map(|v| v.round()), list.y);
                        assert!(near(art.dst.x, 56., 3.) && near(art.dst.right(), 342., 3.) && near(art.dst.y, 44., 3.), "{tag}: header");
                        if !hint.is_empty() {
                            assert!(near(hint_ink[0], 86., 3.) && near((hint_ink[1] + hint_ink[3]) * 0.5, 138. + down, 3.), "{tag}: hint");
                        }
                        assert!(near(count_ink[0], rim_l, 3.), "{tag}: count");
                        assert!(near(cog_r.right(), rim_r, 0.01) && near(cog_r.h, 22., 0.5), "{tag}: cog");
                    }
                    let cog_frame = |list: &DrawList| {
                        let quads = sheet_quads(list, &cog);
                        assert_eq!(quads.len(), 1, "{tag}");
                        assert_eq!(quads[0].dst, cog_r.arr(), "{tag}");
                        (0..cog.frames).find(|&i| quads[0].src == cog.frame_rect(i).map(|v| v as f32)).unwrap()
                    };
                    assert_eq!(cog_frame(&frame), 0, "{tag}: normal");
                    let hovered = overlay.frame(&Input { cursor: cog_r.center(), ..Default::default() }, w, h).list;
                    assert_eq!(cog_frame(&hovered), 2, "{tag}: hover");
                    let held = overlay.frame(&Input { cursor: cog_r.center(), down: true, pressed: true, ..Default::default() }, w, h).list;
                    assert_eq!(cog_frame(&held), 1, "{tag}: held");
                    let items = data::Filter::choices().len();
                    let under_cog = |list: &DrawList| sheet_quads(list, &tile).iter().filter(|q| q.dst[1] >= cog_r.bottom() - 0.5
                        && q.dst[1] + q.dst[3] <= cog_r.bottom() + item_h * items as f32 + 0.5
                        && q.dst[0] + q.dst[2] <= cog_r.right() + 0.5 && q.dst[0] >= -0.5).count();
                    let closed = under_cog(&held);
                    overlay.frame(&Input { cursor: cog_r.center(), released: true, ..Default::default() }, w, h);
                    let pick = [cog_r.center()[0], cog_r.bottom() + item_h * (bosses as f32 + 0.5)];
                    let chooser = overlay.frame(&Input { cursor: pick, ..Default::default() }, w, h).list;
                    assert!(under_cog(&chooser) >= closed + items, "{tag}: the cog opens the chooser right-aligned under it");
                    if matches!(header, Header::Tab(0) | Header::NewChar) {
                        proof_at(&overlay, &chooser, &format!("trial-{tag}-chooser.png"), size);
                        shots.push(format!("trial-{tag}-chooser.png"));
                    }
                    let all = overlay.bestiary.shown.len();
                    click(&mut overlay, pick, size);
                    assert_eq!(overlay.bestiary.filter, bosses, "{tag}: Bosses picked");
                    assert!(overlay.bestiary.shown.len() < all, "{tag}");
                    assert_eq!(under_cog(&overlay.frame(&idle, w, h).list), closed, "{tag}: the chooser closed");
                    overlay.bestiary.filter = 0;
                    overlay.bestiary.refresh_shown();
                    // the name entry is the real search input; typed text and caret use the hint's inset
                    click(&mut overlay, text_box.center(), size);
                    assert!(overlay.bestiary.search_focused(), "{tag}: search focus");
                    for key in b"FALLEN" {
                        overlay.key(*key as usize);
                    }
                    let typed = overlay.frame(&idle, w, h).list;
                    assert_eq!(overlay.bestiary.search.to_ascii_lowercase(), "fallen", "{tag}");
                    assert!(!overlay.bestiary.shown.is_empty() && overlay.bestiary.shown.len() < all, "{tag}");
                    let typed_glyphs: Vec<_> = typed.quads.iter().filter(|q| matches!(q.tex, Tex::Glyphs) && q.tint[..3] != [0.; 3]
                        && text_box.contains([q.dst[0] + q.dst[2] * 0.5, q.dst[1] + q.dst[3] * 0.5])).collect();
                    assert_eq!(typed_glyphs.len(), 6, "{tag}: typed text in the entry");
                    let typed_ink = ink_box(&typed_glyphs);
                    assert!(near(typed_ink[0], text_box.x, 2. + 2. * k), "{tag}: typed text inset {typed_ink:?} {text_box:?}");
                    if header == Header::Tab(0) {
                        proof_at(&overlay, &typed, &format!("trial-{tag}-search.png"), size);
                        shots.push(format!("trial-{tag}-search.png"));
                    }
                    overlay.bestiary.search.clear();
                    overlay.bestiary.search_focused = false;
                    overlay.bestiary.refresh_shown();
                }
                let shot = overlay.frame(&idle, w, h).list;
                proof_at(&overlay, &shot, &format!("trial-{tag}.png"), size);
                shots.push(format!("trial-{tag}.png"));
                // every installed name measured with the UI text engine on this header; the longest and the widest drawn
                if let Some(art) = trial::header_art(&overlay.assets, header, layout.right, layout.scale) {
                    let k = cinematic_chrome::opening(layout.right).w / trial::TITLE_OPENING;
                    let mut shrunk = 0;
                    let whole_px = art.em.floor();
                    let mut widest = (0usize, 0f32, whole_px);
                    let mut smallest = (0usize, whole_px);
                    for (index, name) in &names {
                        let fit = title_fit(&fonts, name, art.text, art.em, k, &title_style).unwrap();
                        assert!(fit.em >= 1. && fit.em.fract() == 0. && fit.em <= whole_px, "{tag}: {name} at {} px: whole pixels, rounded down", fit.em);
                        if w == 1920 && header == Header::Tab(0) && name.starts_with("Ancient Kaa") {
                            assert_eq!(fit.em, 22., "{tag}: {name} at 1080p");
                            eprintln!("NAMES {tag}: '{name}' fits at {} px", fit.em);
                        }
                        let width = fit.ink[2] - fit.ink[0];
                        assert!(width + fit.shadow <= art.text.w + 0.01 && fit.ink[3] - fit.ink[1] + fit.shadow <= art.text.h + 0.01,
                            "{tag}: {name} ink {:?} + shadow exceeds the face {:?}", fit.ink, art.text);
                        assert!(fit.ink[0] >= art.dst.x && fit.ink[2] + fit.shadow <= art.dst.right() && fit.ink[1] >= art.dst.y,
                            "{tag}: {name} not wholly on the header");
                        let full = fonts.ink(title_style.face, whole_px, title_style.kerning, name).unwrap();
                        if full[2] - full[0] + fit.shadow > art.text.w || full[3] - full[1] + fit.shadow > art.text.h {
                            shrunk += 1;
                            // the largest whole size that fits: one pixel more would not
                            let next = fonts.ink(title_style.face, fit.em + 1., title_style.kerning, name).unwrap();
                            assert!(next[2] - next[0] + fit.shadow > art.text.w || next[3] - next[1] + fit.shadow > art.text.h,
                                "{tag}: {name} could be {} px", fit.em + 1.);
                        } else {
                            assert_eq!(fit.em, whole_px, "{tag}: {name} shrank although it fits");
                        }
                        let unfitted = full[2] - full[0];
                        if unfitted > widest.1 {
                            widest = (*index, unfitted, fit.em);
                        }
                        if fit.em < smallest.1 {
                            smallest = (*index, fit.em);
                        }
                    }
                    eprintln!("NAMES {tag}: {} names on a {:.1} x {:.1} face, em {:.2} -> {whole_px} px, {shrunk} shrink; widest '{}' (ink {:.1} at full em) \
                        fits at {:.2} px; smallest fit '{}' {:.2} px; longest '{long_name}'",
                        names.len(), art.text.w, art.text.h, art.em, names[widest.0].1, widest.1, widest.2, names[smallest.0].1, smallest.1);
                    for (pick, what) in [(long, "long"), (widest.0, "widest")] {
                        overlay.bestiary.select(pick);
                        let frame = overlay.frame(&idle, w, h).list;
                        verify_trial_header(&overlay, &frame, &layout, &fonts, title_style, layout.right, &names[pick].1, what, size);
                        let name = format!("trial-{}-{what}-{w}x{h}.png", trial.label());
                        proof_at(&overlay, &frame, &name, size);
                        shots.push(name);
                    }
                }
            }
            overlay.bestiary.trial = Trial::default();
        }
        eprintln!("Bestiary layout trials: {} screenshots ({long_name}): {}", shots.len(), shots.join(" "));
    }

    /// One rail header: the art where the layout puts it, the title's gold glyphs on its face (ink-centred at the
    /// header's em unless width-fitted) over a 2 px southeast shadow drawn first.
    #[allow(clippy::too_many_arguments)]
    fn verify_trial_header(overlay: &Overlay, frame: &DrawList, layout: &Layout, fonts: &crate::text::Fonts, style: Style,
        side: Rect, label: &str, tag: &str, size: [u32; 2]) {
        use super::super::trial::{self, Header};
        use crate::draw::Tex;
        let Some(art) = trial::header_art(&overlay.assets, layout.trial.header, side, layout.scale) else {
            assert_eq!(layout.trial.header, Header::Strip, "{tag}");
            return;
        };
        let opening = cinematic_chrome::opening(side);
        let sheet = match layout.trial.header {
            Header::Tab(0) => overlay.assets.bestiary_title.clone().unwrap(),
            Header::Tab(_) => overlay.assets.sheet(trial::TABS).unwrap(),
            Header::NewChar => overlay.assets.sheet(trial::NEW_CHAR).unwrap(),
            Header::Strip => unreachable!(),
        };
        let quads: Vec<_> = frame.quads.iter().filter(|q| matches!(&q.tex, Tex::Sheet(s) if Arc::ptr_eq(s, &sheet))
            && side.contains([q.dst[0] + q.dst[2] * 0.5, q.dst[1] + q.dst[3] * 0.5])).collect();
        assert_eq!(quads.len(), 1, "{tag} {label}");
        assert_eq!(quads[0].dst, art.dst.arr(), "{tag} {label}");
        let f = sheet.frame_rect(art.frame).map(|v| v as f32);
        assert_eq!(quads[0].src, [f[0] + art.src[0], f[1] + art.src[1], art.src[2], art.src[3]], "{tag}");
        let k = opening.w / trial::TITLE_OPENING;
        match layout.trial.header {
            Header::Tab(_) => {
                // the cropped face reaches the rail opening on the left, right and top
                assert!((art.dst.x - opening.x).abs() < 0.01 && (art.dst.right() - opening.right()).abs() < 0.01
                    && (art.dst.y - opening.y).abs() < 0.01, "{tag}: {:?} vs opening {opening:?}", art.dst);
                assert!((art.em - trial::TAB_TITLE_EM * k).abs() < 0.001, "{tag}");
            }
            _ => {
                assert!(art.dst.x > opening.x + layout.px(40.) && art.dst.right() < opening.right() - layout.px(40.)
                    && art.dst.y > opening.y, "{tag}: inset");
                assert!((art.em - trial::NEW_CHAR_TITLE_EM * k).abs() < 0.001, "{tag}");
            }
        }
        let inside = |q: &&crate::draw::Quad| matches!(q.tex, Tex::Glyphs)
            && art.dst.contains([q.dst[0] + q.dst[2] * 0.5, q.dst[1] + q.dst[3] * 0.5]);
        let gold: Vec<_> = frame.quads.iter().enumerate().filter(|(_, q)| inside(q) && q.tint[0] > 0.3).collect();
        let shadow: Vec<_> = frame.quads.iter().enumerate().filter(|(_, q)| inside(q) && q.tint[..3] == [0.; 3]).collect();
        let glyphs = label.chars().filter(|c| !c.is_whitespace()).count();
        assert_eq!((gold.len(), shadow.len()), (glyphs, glyphs), "{tag} {label}");
        let bounds = gold.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, (_, q)| {
            [b[0].min(q.dst[0]), b[1].min(q.dst[1]), b[2].max(q.dst[0] + q.dst[2]), b[3].max(q.dst[1] + q.dst[3])]
        });
        let text = art.text;
        // d3b6dcd66 title cap: the header draws at no more than the Monster Stats title's em (rail headers exist
        // only on the unified page), the same value `draw_header` receives
        let cap = {
            let mut cap_fonts = crate::text::Fonts::new(&overlay.assets).unwrap();
            let mut cap_state = crate::ui::UiState::default();
            let input = Input::default();
            let ui = Ui::new(&overlay.assets, &mut cap_fonts, &input, &mut cap_state, size[0], size[1]);
            stats_title_em(&ui, layout, true)
        };
        let em = art.em.min(cap);
        let fit = title_fit(fonts, label, text, em, k, &style).unwrap();
        // the drawn glyphs are where the fit put the ink (glyph bitmaps snap to whole pixels)
        assert!(bounds.iter().zip(fit.ink).all(|(drawn, fitted)| (drawn - fitted).abs() <= 1.5), "{tag} {label}: {bounds:?} vs {:?}", fit.ink);
        // whole name visible: inside the header art, the shadow inside the face sides and above the crystal / lower edge
        assert!(bounds[0] >= art.dst.x && bounds[2] + fit.shadow <= art.dst.right() + 1. && bounds[1] >= art.dst.y - 1.,
            "{tag} {label}: ink {bounds:?} off the header {:?}", art.dst);
        assert!(bounds[0] >= text.x - 1. && bounds[2] + fit.shadow <= text.right() + 1. && bounds[3] + fit.shadow <= text.bottom() + 1.,
            "{tag} {label}: ink {bounds:?} + shadow outside the face {text:?}");
        let [cx, cy] = text.center();
        let raise = trial::TITLE_RAISE * k;
        assert!(((fit.ink[0] + fit.ink[2]) * 0.5 - cx).abs() <= 0.01 && ((fit.ink[1] + fit.ink[3]) * 0.5 - (cy - raise)).abs() <= 0.01,
            "{tag} {label}: ink {:?} not centred {raise} px above the centre of {text:?}", fit.ink);
        assert!(fit.em >= 1. && fit.em.fract() == 0. && fit.em <= em.floor(), "{tag} {label}: {} px: whole pixels, rounded down", fit.em);
        let full = fonts.ink(style.face, em.floor(), style.kerning, label).unwrap();
        let fits = full[2] - full[0] + fit.shadow <= text.w && full[3] - full[1] + fit.shadow <= text.h;
        assert_eq!(fits, fit.em == em.floor(), "{tag} {label}: shrinks only when ink plus shadow exceeds the face");
        if fits {
            // drawn at the full size: the quads' ink height matches the header's em
            assert!(((bounds[3] - bounds[1]) - (full[3] - full[1])).abs() <= 2., "{tag} {label}: {bounds:?} vs {full:?}");
        }
        let offset = fit.shadow;
        for ((gi, g), (si, s)) in gold.iter().zip(&shadow) {
            assert!(si < gi, "{tag}: shadow first, gold on top");
            assert_eq!(g.src, s.src, "{tag}");
            assert!((s.dst[0] - g.dst[0] - offset).abs() <= 1. && (s.dst[1] - g.dst[1] - offset).abs() <= 1.
                && s.dst[0] > g.dst[0] && s.dst[1] > g.dst[1], "{tag}: southeast shadow {:?} {:?}", s.dst, g.dst);
        }
        let tint = gold[0].1.tint;
        assert!(tint[0] > tint[2] && tint[1] > tint[2], "{tag}: gold title {tint:?}");
        eprintln!("{tag} {label}: em {:.2} of {:.2} (cap {cap:.2}, fits {fits}), ink {:?} face {:?}", fit.em, art.em, bounds.map(|v| v.round()), text.arr());
    }
}
