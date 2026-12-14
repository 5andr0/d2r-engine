//! Cinematic camera actions and per-act scroll zoom limits.
use super::{CinematicAct, f, rail_text_style, st};
use crate::{draw::Rect, text::{HAlign, VAlign}, ui::{Ui, id}};

pub const CINEMATIC_DOLLY_STEP_HD: f32 = 0.25;

// Minimum added pitch in tenths of a degree at each quarter-HD position.
// Original 1920?1080 scene lens. Every nonzero sample was checked against
// the immediately lower angle on the authored LavaMaterial's front edge.
const ACT_IV_PITCH_TENTHS: [u8; 66] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 2, 6, 11, 15, 18, 22, 26, 29,
    33, 36, 39, 42, 45, 48, 50, 53, 55, 58, 60,
];

#[derive(Clone, Copy)]
pub struct CinematicZoomSettings {
    pub maximum_ticks: i32,
    pitch_tenths: &'static [u8],
}

impl CinematicAct {
    pub fn zoom_settings(self) -> CinematicZoomSettings {
        let (maximum_ticks, pitch_tenths): (i32, &[u8]) = match self {
            Self::I => (0, &[]),     // The original lens exposes the near terrain edge on a dolly.
            Self::II => (0, &[]),    // Use the original camera and supported paving pads.
            Self::III => (20, &[]),
            Self::IV => (ACT_IV_PITCH_TENTHS.len() as i32 - 1, &ACT_IV_PITCH_TENTHS),
            Self::V => (20, &[]),
        };
        CinematicZoomSettings { maximum_ticks, pitch_tenths }
    }
}

impl CinematicZoomSettings {
    pub fn limit(self, [w, h]: [u32; 2]) -> i32 {
        if u64::from(w) * 9 == u64::from(h) * 16 { self.maximum_ticks } else { 0 }
    }

    pub fn added_pitch_deg(self, ticks: i32) -> f32 {
        self.pitch_tenths.get(ticks.clamp(0, self.maximum_ticks) as usize).map_or(0., |&tenths| f32::from(tenths) * 0.1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CinematicLensSettings {
    pub dolly_ticks: i32,
    pub maximum_ticks: i32,
    pub added_pitch_deg: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CinematicCameraMode {
    #[default]
    Auto,
    Original,
    Manual(i32),
}

impl CinematicCameraMode {
    pub fn distance(self, automatic: i32, maximum: i32) -> i32 {
        match self {
            Self::Auto => automatic,
            Self::Original => 0,
            Self::Manual(ticks) => ticks,
        }.clamp(0, maximum)
    }
}

/// The Bestiary reuses the character-select ConvertCharacter artwork for Auto Fit.
pub(super) fn reset_button(ui: &mut Ui, area: Rect, enabled: bool) -> bool {
    let field = ui.assets.fields("characterselectpanelhd.json", "ConvertCharacter");
    let Some(sheet) = field["filename"].as_str().and_then(|path| ui.sheet(path)) else { return false };
    let scale = ui.px(super::CHECKBOX_HEIGHT).min(area.h) / sheet.h as f32;
    let h = sheet.h as f32 * scale;
    let icon = Rect::new(area.x, area.y + (area.h - h) * 0.5, sheet.frame_w as f32 * scale, h);
    let gap = ui.px(8.);
    let mut style = rail_text_style(ui, "Reset", st(&f(ui, "AnimTitle"), "style"), area.w - icon.w - gap);
    let label = Rect::new(icon.right() + gap, area.y, ui.text_width("Reset", &style) + ui.px(4.), area.h);
    let hit = Rect::new(area.x, area.y, label.right() - area.x, area.h);
    let response = ui.interact(id(&["cinema/auto"]), hit, enabled);
    let frame = if !enabled {
        style.color = crate::style::color(ui.assets, "FontColorLightGray");
        field["disabledFrame"].as_u64().unwrap_or(3) as u32
    } else if response.held {
        1
    } else if response.hovered {
        field["hoveredFrame"].as_u64().unwrap_or(2) as u32
    } else {
        0
    };
    ui.image_in(&sheet, frame, icon, [1.; 4]);
    ui.text("Reset", &style.align(HAlign::Left, VAlign::Center), label);
    response.clicked
}

pub(super) fn draw(
    ui: &mut Ui, area: Rect, mode: &mut CinematicCameraMode, zoom: &mut f32,
    readout: Option<CinematicLensSettings>, fit_epoch: &mut u64,
) {
    if readout.is_none() { return; }
    let enabled = ui.st.open_dropdown.is_none();
    let actions = Rect::new(area.x, area.y, area.w, ui.px(92.));
    if reset_button(ui, actions, enabled) {
        *mode = CinematicCameraMode::Auto;
        *zoom = 1.;
        *fit_epoch = fit_epoch.wrapping_add(1);
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cinematic_controls_use_scene_limits_and_measured_pitch_steps() {
        let act = CinematicAct::IV.zoom_settings();
        assert_eq!(act.limit([1920, 1080]), 65);
        assert_eq!(CinematicCameraMode::Manual(240).distance(0, 65), 65);
        assert_eq!(act.added_pitch_deg(0), 0.);
        assert_eq!(act.added_pitch_deg(46), 0.);
        assert_eq!(act.added_pitch_deg(47), 0.2);
        assert!((act.added_pitch_deg(57) - 3.9).abs() < 1e-6);
        assert_eq!(act.added_pitch_deg(65), 6.);
        assert_eq!(act.added_pitch_deg(240), 6.);
        assert_eq!(act.limit([1920, 1200]), 0);
        assert_eq!(CinematicAct::II.zoom_settings().limit([1920, 1080]), 0);
        for ticks in 0..65 {
            assert!(act.added_pitch_deg(ticks) <= act.added_pitch_deg(ticks + 1));
        }
    }
}
