//! Fullscreen Bestiary palette swatches. The two white alpha ramps are shared by every look.
use super::{id, EliteAppearanceChoice, Rect, Ui};
use crate::assets::{Sheet, SheetRef};
use std::sync::{Arc, LazyLock};

pub(super) const COUNT: usize = 22;
const COLUMNS: usize = 11;
pub(super) const FRAME_SHEET: &str = r"Lobby\CreateGame\CreateGame_AdvancedCheckbox";
const SELECTED_FRAME: u32 = 0;
const OTHER_FRAME: u32 = 2;

static RAMPS: LazyLock<[SheetRef; 2]> = LazyLock::new(|| {
    const N: u32 = 24;
    std::array::from_fn(|half| {
        let mut sheet = Sheet::solid(&format!("Bestiary palette ramp {half}"), N, N, 1, [255; 4]);
        for y in 0..N {
            for x in 0..N {
                let diagonal = (x + y) as f32 / (N - 1) as f32;
                let alpha = (diagonal - half as f32).clamp(0., 1.);
                sheet.rgba[((y * N + x) * 4 + 3) as usize] = (255. * alpha).round() as u8;
            }
        }
        Arc::new(sheet)
    })
});

pub(super) fn cell(area: Rect, index: usize) -> Rect {
    let side = area.w / 12.;
    let pitch = (area.w - side) / (COLUMNS - 1) as f32;
    let x = area.x + (index % COLUMNS) as f32 * pitch;
    let y = area.bottom() - side - (1 - index / COLUMNS) as f32 * pitch;
    Rect::new(x, y, side, side)
}

fn color([r, g, b]: [u8; 3]) -> [f32; 4] {
    [r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.]
}

pub(super) fn draw(ui: &mut Ui, area: Rect, choices: &[EliteAppearanceChoice],
    current: Option<u8>, unlocked: bool) -> (Option<u8>, Option<u8>) {
    let Some(sheet) = ui.sheet(FRAME_SHEET) else { return (None, None) };
    let mut picked = None;
    let mut hover = None;
    for index in 0..COUNT {
        let rect = cell(area, index);
        let choice = choices.get(index);
        let active = choice.is_some_and(|c| Some(c.selector) == current);
        ui.image_in(&sheet, if active { SELECTED_FRAME } else { OTHER_FRAME }, rect, [1.; 4]);
        let Some(choice) = choice else { continue };
        let inset = rect.w * 0.19;
        let center = Rect::new(rect.x + inset, rect.y + inset, rect.w - 2. * inset, rect.h - 2. * inset);
        let [a, b, c] = choice.colors;
        ui.list.rect(center, color(a));
        if b != a { ui.image_in(&RAMPS[0], 0, center, color(b)); }
        if c != b { ui.image_in(&RAMPS[1], 0, center, color(c)); }
        let response = ui.interact(id(&["bestiary/palette", &choice.selector.to_string()]), rect, unlocked);
        if response.clicked { picked = Some(choice.selector); }
        if response.hovered { hover = Some(choice.selector); }
    }
    (picked, hover)
}

// rnd(30) gives the chance as an exact fraction. Round only for display.
pub(super) fn roll_chance(weight: u8) -> String {
    let hundredths = (u32::from(weight) * 10_000 + 15) / 30;
    let value = format!("{}.{:02}", hundredths / 100, hundredths % 100);
    format!("{}% Roll Chance", value.trim_end_matches('0').trim_end_matches('.'))
}
