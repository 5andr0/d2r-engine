//! Pink overlay for the crystal in the approved 310 x 80 Bestiary title face.
//! Draw and hit-test the same immutable sheet; an unselected texel is transparent black.
use crate::assets::Sheet;
use crate::draw::Rect;

#[derive(Clone, Copy)]
struct Color {
    hue: f32,
    high: f32,
    low: f32,
}

impl Color {
    fn from_rgb(rgb: &[u8]) -> Option<Self> {
        let r = f32::from(rgb[0]);
        let g = f32::from(rgb[1]);
        let b = f32::from(rgb[2]);
        let high = r.max(g).max(b);
        let low = r.min(g).min(b);
        let chroma = high - low;
        if chroma == 0. {
            return None;
        }
        let sector = if high == r {
            (g - b) / chroma
        } else if high == g {
            2. + (b - r) / chroma
        } else {
            4. + (r - g) / chroma
        };
        Some(Self {
            hue: (60. * sector).rem_euclid(360.),
            high,
            low,
        })
    }

    fn shifted(self, degrees: f32) -> [u8; 3] {
        let sector = (self.hue + degrees).rem_euclid(360.) / 60.;
        let mid = self.low + (self.high - self.low) * (1. - (sector % 2. - 1.).abs());
        let (hi, lo, mid) = (self.high as u8, self.low as u8, mid.round() as u8);
        match sector as u8 {
            0 => [hi, mid, lo],
            1 => [mid, hi, lo],
            2 => [lo, hi, mid],
            3 => [lo, mid, hi],
            4 => [mid, lo, hi],
            _ => [hi, lo, mid],
        }
    }
}

fn median(hues: &mut [f32]) -> Option<f32> {
    if hues.is_empty() {
        return None;
    }
    hues.sort_unstable_by(f32::total_cmp);
    Some((hues[(hues.len() - 1) / 2] + hues[hues.len() / 2]) * 0.5)
}

fn lobby_pink(lobby: &Sheet) -> Option<f32> {
    if lobby.frames < 2 {
        return None;
    }
    let [on, _, width, height] = lobby.frame_rect(1);
    let mut hues = Vec::new();
    for y in 0..height {
        let row = y as usize * lobby.strip_w as usize;
        for x in 0..width as usize {
            let off = (row + x) * 4;
            let at = (row + on as usize + x) * 4;
            let px = lobby.rgba.get(at..at + 4)?;
            if px[3] < 128 || lobby.rgba.get(off..off + 4)? == px {
                continue;
            }
            if let Some(c) = Color::from_rgb(px) {
                if (275. ..=350.).contains(&c.hue) && c.high > 51. && c.high - c.low > 0.35 * c.high
                {
                    hues.push(c.hue);
                }
            }
        }
    }
    median(&mut hues)
}

pub(crate) fn pink_overlay(title: &Sheet, lobby: &Sheet) -> Option<Sheet> {
    if title.frame_w != 310 || title.h != 80 || title.strip_w != 310 {
        return None;
    }
    let target = lobby_pink(lobby)?;
    let mut crystal = Vec::new();
    // Bounds of the inset crystal in A2209 frame 1 after the approved crop.
    // Its metal surround and the blue-grey stone elsewhere must remain inert.
    for y in 58..68 {
        for x in 150..160 {
            let at = (y * 310 + x) * 4;
            let rgba = title.rgba.get(at..at + 4)?;
            if let Some(c) = Color::from_rgb(rgba) {
                if rgba[3] != 0
                    && (173. ..=247.).contains(&c.hue)
                    && c.high - c.low >= 0.32 * c.high
                {
                    crystal.push((at, c, rgba[3]));
                }
            }
        }
    }
    let from = median(
        &mut crystal
            .iter()
            .map(|(_, color, _)| color.hue)
            .collect::<Vec<_>>(),
    )?;
    let mut overlay = Sheet::solid("Bestiary/TitleCrystalPink", 310, 80, 1, [0; 4]);
    for (at, color, alpha) in crystal {
        overlay.rgba[at..at + 3].copy_from_slice(&color.shifted(target - from));
        overlay.rgba[at + 3] = alpha;
    }
    Some(overlay)
}

pub(crate) fn hit(overlay: &Sheet, dst: Rect, x: f32, y: f32) -> bool {
    if !dst.contains([x, y]) {
        return false;
    }
    let column = ((x - dst.x) * overlay.frame_w as f32 / dst.w).floor() as usize;
    let row = ((y - dst.y) * overlay.h as f32 / dst.h).floor() as usize;
    column < overlay.frame_w as usize
        && row < overlay.h as usize
        && overlay.rgba[(row * overlay.strip_w as usize + column) * 4 + 3] != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_and_click_share_only_the_original_blue_facets() {
        let mut face = Sheet::solid("title", 310, 80, 1, [32, 32, 32, 255]);
        let at = (62 * 310 + 155) * 4;
        face.rgba[at..at + 16].copy_from_slice(&[
            10, 60, 180, 255, 25, 80, 210, 128, 0, 60, 110, 0, 154, 120, 55, 255,
        ]);
        face.rgba[0..4].copy_from_slice(&[10, 60, 180, 255]); // blue outside the crystal
        let mut lobby = Sheet::solid("chatgem", 1, 1, 2, [15, 65, 180, 255]);
        lobby.rgba[4..8].copy_from_slice(&[175, 40, 200, 255]);
        let overlay = pink_overlay(&face, &lobby).unwrap();
        let dst = Rect::new(100., 20., 465., 120.);
        for (col, masked) in [
            (154, false),
            (155, true),
            (156, true),
            (157, false),
            (158, false),
        ] {
            assert_eq!(
                hit(
                    &overlay,
                    dst,
                    100. + (col as f32 + 0.5) * 1.5,
                    20. + 62.5 * 1.5
                ),
                masked
            );
        }
        assert_eq!(overlay.rgba[3], 0);
        assert_eq!(overlay.rgba[at + 7], 128);
        assert_eq!(overlay.rgba[at..at + 3].iter().max(), Some(&180));
        assert_eq!(overlay.rgba[at..at + 3].iter().min(), Some(&10));
        assert!(overlay.rgba[at] > overlay.rgba[at + 1]);
    }
}
