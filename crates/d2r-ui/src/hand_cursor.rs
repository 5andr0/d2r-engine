//! The original HD hand cursor: its art (`data/hd/global/ui/cursor/*.sprite`) and its animation. Moved unchanged
//! from `map-viewer/win32/hand_cursor.rs`, so the viewer's Win32 cursor and the connected
//! client's winit cursor run the same sequence; each host keeps its own cursor handles.
//!
//! The four clips ([`NAMES`]): 0 `protate` the pointer, 1 `ohand` the hand opening (played backwards when the pointer
//! wakes), 2 `orotate` the open hand idling, 3 `ppress` a button press. 16 frames each, 138 x 128 at 2160 lines.
//! The player confirmed the states and the idle delay; the frame cadence is provisional (`UI.cursor-hands`).
use crate::assets::{Files, GameReader, Sheet};
use std::time::{Duration, Instant};

pub const IDLE: Duration = Duration::from_secs(5);
// The player confirmed the states and idle delay. Frame cadence is provisional.
pub const FRAME: Duration = Duration::from_micros(83_333);
pub const FRAMES: usize = 16;
pub const NAMES: [&str; 4] = ["protate", "ohand", "orotate", "ppress"];

/// One clip's sheet and its hotspot (two little-endian 16-bit coordinates in the sprite header: x low, y high).
pub struct Art {
    pub sheet: Sheet,
    pub hotspot: u32,
}

/// The four clips from the installed game files.
pub fn load() -> Result<Vec<Art>, String> {
    let reader = GameReader::new()?;
    NAMES.iter().map(|name| {
        let path = format!("data/hd/global/ui/cursor/{name}.sprite");
        let bytes = reader.read(&path)?;
        let sheet = Sheet::decode(&path, &bytes)?;
        if (sheet.frame_w, sheet.h, sheet.frames) != (138, 128, FRAMES as u32) {
            return Err(format!("unexpected hand cursor dimensions in {path}"));
        }
        // Two little-endian 16-bit coordinates in the cursor sprite header.
        let hotspot = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
        if hotspot & 0xffff >= sheet.frame_w || hotspot >> 16 >= sheet.h {
            return Err(format!("invalid hotspot in {path}"));
        }
        Ok(Art { sheet, hotspot })
    }).collect()
}

/// The cursor height at a client height: 128 lines at 2160, rounded, 16..=256.
pub fn height_at(client_h: i32) -> i32 {
    ((client_h * 128 + 1080) / 2160).clamp(16, 256)
}

pub struct Animation {
    pub activity: Instant,
    pub point_since: Instant,
    pub closing: Option<(Instant, usize)>,
    pub pressed: Option<Instant>,
    pub buttons: usize,
}

impl Animation {
    pub fn new(now: Instant) -> Self {
        Self { activity: now, point_since: now, closing: None, pressed: None, buttons: 0 }
    }

    pub fn ticks(now: Instant, start: Instant) -> usize {
        (now.saturating_duration_since(start).as_micros() / FRAME.as_micros()) as usize
    }

    /// The (clip, frame) shown at `now`.
    pub fn pose(&self, now: Instant) -> (usize, usize) {
        if let Some(start) = self.pressed {
            let i = Self::ticks(now, start);
            if self.buttons != 0 || i < FRAMES {
                return (3, i.min(FRAMES - 1));
            }
        }
        if let Some((start, frame)) = self.closing {
            let i = Self::ticks(now, start);
            if i <= frame { return (1, frame - i); }
        }
        let idle = self.activity + IDLE;
        if now >= idle {
            let i = Self::ticks(now, idle);
            return if i < FRAMES { (1, i) } else { (2, (i - FRAMES) % FRAMES) };
        }
        (0, Self::ticks(now, self.point_since) % FRAMES)
    }

    pub fn wake(&mut self, now: Instant) {
        if now >= self.activity + IDLE && self.buttons == 0 {
            let frame = Self::ticks(now, self.activity + IDLE).min(FRAMES - 1);
            self.closing = Some((now, frame));
            self.point_since = now + FRAME * (frame as u32 + 1);
        }
        self.activity = now;
    }

    pub fn button(&mut self, now: Instant, bit: usize, down: bool) {
        self.wake(now);
        if down {
            self.buttons |= bit;
            self.closing = None;
            self.pressed = Some(now);
        } else {
            self.buttons &= !bit;
            if self.buttons == 0 && let Some(start) = self.pressed {
                self.point_since = now.max(start + FRAME * FRAMES as u32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_finishes_press_before_returning_to_pointer_frame_zero() {
        let now = Instant::now();
        let mut a = Animation::new(now);
        a.button(now, 1, true);
        a.button(now + Duration::from_millis(8), 1, false);
        a.wake(now + FRAME * 2);
        for i in 0..FRAMES {
            assert_eq!(a.pose(now + FRAME * i as u32), (3, i));
        }
        assert_eq!(a.pose(now + FRAME * FRAMES as u32), (0, 0));
    }

    #[test]
    fn movement_idle_wake_and_press_follow_the_original_hand_sequence() {
        let start = Instant::now();
        let mut a = Animation::new(start);
        a.wake(start + FRAME * 3);
        assert_eq!(a.pose(start + FRAME * 4), (0, 4)); // motion does not restart the pointer
        let idle = start + FRAME * 3 + IDLE;
        assert_eq!(a.pose(idle - Duration::from_millis(1)).0, 0);
        assert_eq!(a.pose(idle), (1, 0));
        assert_eq!(a.pose(idle + FRAME * 15), (1, 15));
        assert_eq!(a.pose(idle + FRAME * 32), (2, 0));
        let wake = idle + FRAME * 35;
        a.wake(wake);
        a.wake(wake + FRAME); // another movement must not restart the rewind
        assert_eq!(a.pose(wake + FRAME), (1, 14));
        assert_eq!(a.pose(wake + FRAME * 16), (0, 0));
        let press = wake + FRAME * 20;
        a.button(press, 1, true);
        assert_eq!(a.pose(press + FRAME * 2), (3, 2));
        assert_eq!(a.pose(press + IDLE), (3, 15));
        a.button(press + IDLE, 1, false);
        assert_eq!(a.pose(press + IDLE).0, 0);
        let partial = press + IDLE + IDLE + FRAME * 5;
        a.wake(partial);
        assert_eq!(a.pose(partial), (1, 5));
        assert_eq!(a.pose(partial + FRAME * 6), (0, 0));
    }

    #[test]
    fn height_follows_the_client_lines() {
        assert_eq!((height_at(2160), height_at(1080), height_at(100), height_at(8000)), (128, 64, 16, 256));
    }
}
