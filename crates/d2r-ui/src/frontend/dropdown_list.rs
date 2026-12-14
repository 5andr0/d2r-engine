//! The open list of a `DropdownListWidget` (lane lobby): the rows under the field.
//!
//! The installed layouts give the list no art or geometry (`joingamepanelhd.json` DifficultyDropdown,
//! `_profilehd.json`). The user's rule (2026-11-28): place what the layout files leave open from the reference
//! captures. Everything below is measured on ref 11 (`11-game-search-filter.png`, the open Game Difficulty list,
//! field art 52 px tall at 0.98 px per layout unit) and is scaled by the field's drawn height:
//! - The rows span the field's width and start 9 / 52 field heights below it, one row per 40 / 52 field heights.
//! - A row is a dark body with 3 one-pixel lines: the top edge at 0 / 40, a highlight at 3 / 40 and the bottom line at
//!   36 / 40. Normal row: body (13, 12, 13), lines (34, 36, 36), (52, 54, 53), (55, 56, 55). Row under the pointer:
//!   body (38, 37, 38), lines (64, 66, 66), (82, 84, 83), (85, 86, 85).
//! - The text is centred in the field's text style. The colour is `$FontColorGold`, or `$FontColorWhite` under the
//!   pointer (measured gold (195, 174, 112) and white). These are the ChannelNameContainer's `baseColor` /
//!   `hoveredColor` in `lobbychatpanelhd.json`; HYPOTHESIS: the same pair applies to this list.
//!
//! HYPOTHESIS: the Ladder TypeDropdown and the Create GameVersionDropdown (the same widget type, no open list
//! captured) use the same rows.

use crate::draw::Rect;
use crate::ui::Ui;

/// Field heights from the field's bottom to the first row (measured on ref 11).
const GAP: f32 = 9. / 52.;
/// Field heights per row (measured on ref 11).
const PITCH: f32 = 40. / 52.;
/// (offset in row pitches, normal colour, hovered colour) of the row's lines (measured on ref 11).
const LINES: [(f32, [u8; 3], [u8; 3]); 3] = [(0. / 40., [34, 36, 36], [64, 66, 66]), (3. / 40., [52, 54, 53], [82, 84, 83]), (36. / 40., [55, 56, 55], [85, 86, 85])];
const BODY: [[u8; 3]; 2] = [[13, 12, 13], [38, 37, 38]];

fn rgba(c: [u8; 3]) -> [f32; 4] {
    [c[0] as f32 / 255., c[1] as f32 / 255., c[2] as f32 / 255., 1.]
}

/// The list's rect for `rows` rows under (or above) the field `field`.
pub fn list_rect(field: Rect, rows: usize, up: bool) -> Rect {
    let (gap, pitch) = (field.h * GAP, field.h * PITCH);
    let h = gap + pitch * rows as f32;
    Rect::new(field.x, if up { field.y - h } else { field.y + field.h }, field.w, h)
}

/// Row `i` of the list under (or above) `field`.
pub fn row_rect(field: Rect, i: usize, rows: usize, up: bool) -> Rect {
    let list = list_rect(field, rows, up);
    let pitch = field.h * PITCH;
    let top = if up { list.y } else { list.y + field.h * GAP };
    Rect::new(list.x, top + pitch * i as f32, list.w, pitch)
}

/// One row's art (see the module).
pub fn draw_row(ui: &mut Ui<'_>, row: Rect, hovered: bool) {
    let k = usize::from(hovered);
    ui.fill(row, rgba(BODY[k]));
    let px = ui.px(1.).max(1.);
    for (at, normal, hov) in LINES {
        ui.fill(Rect::new(row.x, row.y + row.h * at, row.w, px), rgba(if hovered { hov } else { normal }));
    }
}

/// The text colour of a row (see the module).
pub fn text_color(ui: &Ui<'_>, hovered: bool) -> [f32; 4] {
    let name = if hovered { "FontColorWhite" } else { "FontColorGold" };
    crate::jsonc::color_of(Some(&ui.assets.var(name))).unwrap_or([1.; 4])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_follow_the_ref_11_measures() {
        // ref 11: field art 303..355, rows from 364 every 40 px
        let field = Rect::new(598., 303., 362., 52.);
        let r = row_rect(field, 0, 3, false);
        assert!((r.y - 364.).abs() < 0.01 && (r.h - 40.).abs() < 0.01 && r.w == field.w);
        assert!((row_rect(field, 2, 3, false).y - 444.).abs() < 0.01);
        let l = list_rect(field, 3, false);
        assert!((l.bottom() - 484.).abs() < 0.01);
        let up = list_rect(field, 3, true);
        assert!((up.bottom() - field.y).abs() < 0.01 && (row_rect(field, 2, 3, true).bottom() - (field.y - 9.)).abs() < 0.01);
    }
}
