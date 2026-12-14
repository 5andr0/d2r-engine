//! What the overlay hands the audio side (the music seam: `set_sound_volume`, `set_music_volume`,
//! `set_paused`).
//!
//! The viewer sends these values every frame, whether a panel is open or not. Zips -47 and -48 sent
//! them only while a panel was drawn. Closing the menu therefore never sent `paused = false`: the mixer
//! kept holding every non-music voice, so sound stayed off and only music played (user report
//! 2026-11-21 23:24).
#[derive(Debug, Default)]
pub struct AudioSeam {
    last: Option<(u8, u8, bool)>,
}

impl AudioSeam {
    /// Called once per frame with the effective Sound / Music values (0-100) and whether a panel is
    /// open. Returns the values to send when they differ from the last ones sent (the first call
    /// always sends).
    pub fn step(&mut self, sound: i32, music: i32, paused: bool) -> Option<(u8, u8, bool)> {
        let now = (sound.clamp(0, 100) as u8, music.clamp(0, 100) as u8, paused);
        if self.last == Some(now) {
            return None;
        }
        self.last = Some(now);
        Some(now)
    }

    /// The values last sent.
    pub fn last(&self) -> Option<(u8, u8, bool)> {
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_once_per_change_and_the_close() {
        let mut s = AudioSeam::default();
        assert_eq!(s.step(100, 100, false), Some((100, 100, false)));
        assert_eq!(s.step(100, 100, false), None);
        assert_eq!(s.step(100, 100, true), Some((100, 100, true)));
        assert_eq!(s.step(100, 30, true), Some((100, 30, true)));
        assert_eq!(s.step(100, 30, false), Some((100, 30, false)));
        assert_eq!(s.step(250, -4, false), Some((100, 0, false)));
    }
}
