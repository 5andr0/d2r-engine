//! cinema: the front end's Cinematics menu with movie playback, and the Credits roll, drawn from the installed
//! D2R layouts, strings, sprites, movies, sounds and credits text (nothing is bundled).
//!
//! The character select screen's left panel opens them (`mainmenupanelhd.json` buttons Cinematics and Credits; the
//! realm host owns that screen): [`open_cinematics`] and [`open_credits`] return a [`CinemaScreen`] that the host
//! draws each frame over (menu) or instead of (movie, credits) its own screen until it reports [`CinemaEvent::Closed`].
//! The host draws the movie picture under the UI with [`gpu::MoviePass`] (feature `gpu`) from [`CinemaScreen::movie`].
//!
//! Screens: [`menu`] (SOURCE layout, MEASURED tint), [`credits`] (SOURCE layout and text, MEASURED placement,
//! HYPOTHESIS line rules), [`movie`] (open-source VP8 decoding), [`sound`] (FLAC on the default device, on the
//! installed `cinematics` channel), [`jukebox`] (the front end's music, `jukebox_music_group1`, which also plays over
//! the credits: `creditsmodalhd.json` marks its movie player `jukeboxManaged`), [`audio`] (buses and the options
//! volumes).
//!
//! Music ownership: [`CinemaScreen::jukebox`] holds the front end's jukebox while the screen is open (the host may put
//! its own in and take it back; the credits create one when the host gave none). It is ticked every frame with
//! [`CinemaScreen::jukebox_wanted`]: false while a cinematic plays (its player is not `jukeboxManaged`, so the original
//! stops the jukebox song when the movie starts and lets it play again when the movie ends).
//!
//! Playback (HYPOTHESIS, the classic game's behaviour; the D2R movie player's input handling was not traced):
//! Esc, Space, Enter or a left click skips a playing cinematic; after it ends or is skipped the menu shows again.
//! The movie and its sound start together once the first picture is decoded and the sound is open (at most
//! [`SOUND_WAIT_S`] s; then silent). The picture fits the window (logo `contain`); black outside it.

pub mod audio;
pub mod catalog;
pub mod credits;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod jukebox;
pub mod menu;
pub mod movie;
pub mod sound;
pub mod source;

use d2r_ui::assets::Assets;
use d2r_ui::frontend::tree::Tree;
use d2r_ui::ui::Ui;
use movie::{Frame, Movie};

/// The longest wait for the sound before a movie starts silent (AUTHORED).
pub const SOUND_WAIT_S: f32 = 5.;
/// Maximum per-frame step applied to the real-time movie clock so a window drag or hitch never leaps ahead.
pub const MAX_REALTIME_DT_S: f32 = 0.25;
/// A/V drift inside this deadband (ms) is left untouched to avoid frame jitter.
pub const AV_DEADBAND_MS: f64 = 20.0;
/// A/V drift at or above this threshold (ms) snaps video directly to the audio clock.
pub const AV_SNAP_MS: f64 = 250.0;
/// Gentle convergence factor (per second) used between [`AV_DEADBAND_MS`] and [`AV_SNAP_MS`].
pub const AV_SLEW_PER_S: f64 = 4.0;

/// Advance the video presentation clock by `dt_s` seconds and guard against drift relative to the
/// live audio clock `audio_ms`. Never rewinds backwards and ignores non-finite inputs.
pub fn sync_video_clock_ms(clock_ms: f64, audio_ms: f64, dt_s: f64) -> f64 {
    let dt_s = if dt_s.is_finite() && dt_s > 0.0 { dt_s } else { 0.0 };
    let next = clock_ms + dt_s * 1000.0;
    if !audio_ms.is_finite() || audio_ms < 0.0 {
        return next;
    }
    let drift = audio_ms - next;
    if drift.abs() >= AV_SNAP_MS {
        audio_ms.max(clock_ms)
    } else if drift.abs() > AV_DEADBAND_MS {
        let blend = (dt_s * AV_SLEW_PER_S).clamp(0.0, 1.0);
        (next + drift * blend).max(clock_ms)
    } else {
        next
    }
}
/// The UI language of the credits file (English for now).
pub const LANGUAGE: &str = "enus";
/// The string tables' column of [`LANGUAGE`].
pub const STRING_COLUMN: &str = "enUS";

/// What the host passes each frame besides the pointer (`ui.input`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub escape: bool,
    pub enter: bool,
    pub space: bool,
    /// the Down arrow is held (credits fast scroll, HYPOTHESIS)
    pub down_held: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CinemaEvent {
    /// the screen closed: the host shows its own screen again
    Closed,
    /// a file could not be played (the host may show it in its message modal)
    Error(String),
}

/// The movie picture to draw this frame: under the UI, in `dst` (pixels).
pub struct MovieView<'a> {
    pub frame: &'a Frame,
    /// changes whenever a new picture is shown (upload then)
    pub serial: u64,
    pub dst: [f32; 4],
}

/// A playing movie with its sound and clock.
pub struct Player {
    pub movie: Movie,
    pub sound: sound::MovieSound,
    /// movie time in ms once started
    pub clock_ms: f64,
    pub started: bool,
    waited: f32,
    pub start_ms: u64,
    /// headless: every poll waits for the decoder (deterministic dumps)
    pub wait: bool,
    pub sound_note: Option<String>,
}

impl Player {
    pub fn open(webm: &str, flac: Option<&str>, start_ms: u64, looped: bool) -> Self {
        let movie = Movie::open(webm, start_ms, looped, source::locate);
        let sound = match flac {
            Some(f) if start_ms == 0 => sound::MovieSound::load(f),
            Some(_) => sound::MovieSound::none("silent: started past the beginning"),
            None => sound::MovieSound::none("no sound file"),
        };
        Self { movie, sound, clock_ms: start_ms as f64, started: false, waited: 0., start_ms, wait: false, sound_note: None }
    }

    /// Advances by `dt` seconds; returns false once the movie has ended.
    pub fn step(&mut self, dt: f32) -> bool {
        let dt = if dt.is_finite() && dt > 0.0 {
            if self.wait { dt } else { dt.min(MAX_REALTIME_DT_S) }
        } else {
            0.0
        };
        if !self.started {
            self.waited += dt;
            let sound_settled = self.sound.settled() || self.waited >= SOUND_WAIT_S;
            if (self.movie.ready() || self.wait) && sound_settled {
                self.started = true;
                if let Err(e) = self.sound.start() {
                    self.sound_note = Some(e);
                }
            } else if !self.wait {
                return true;
            }
        } else if !self.wait
            && let Some(audio_ms) = self.sound.position_ms()
        {
            self.clock_ms = sync_video_clock_ms(self.clock_ms, audio_ms, f64::from(dt));
        } else {
            self.clock_ms += f64::from(dt) * 1000.;
        }
        self.sound.pump();
        let t = self.clock_ms.max(0.0) as u64;
        self.movie.poll(t, self.wait);
        !self.movie.finished(t)
    }

    /// Immediately stop the movie's audio stream (used on skip or screen close).
    pub fn stop(&mut self) {
        self.sound.stop();
    }

    pub fn view(&self, w: u32, h: u32) -> Option<MovieView<'_>> {
        let f = self.movie.shown()?;
        Some(MovieView { frame: f, serial: self.movie.serial, dst: movie::fit(f.w, f.h, w, h) })
    }
}

enum Kind {
    Menu,
    Playing(Box<Player>),
    Credits { roll: credits::Roll, templates: credits::Templates, background: Box<Player> },
}

/// The screen a front-end button opened.
pub struct CinemaScreen {
    kind: Kind,
    pub menu: menu::Menu,
    menu_tree: Option<Tree>,
    credits_tree: Option<Tree>,
    /// headless dumps: decoding is waited for
    pub headless: bool,
    /// the front end's music while this screen is open (see the crate notes)
    pub jukebox: Option<jukebox::Jukebox>,
}

/// Cinematics (`mainmenupanelhd.json` `Cinematics`): the menu over the host's screen.
pub fn open_cinematics(assets: &Assets) -> Result<CinemaScreen, String> {
    let tree = Tree::load(assets, menu::FILE)?;
    let mut m = menu::Menu::default();
    // the act labels live in levels.json (menu.rs); a missing table leaves the keys shown
    if let Ok(b) = source::read(menu::LEVELS_STRINGS) {
        m.labels = menu::levels_labels(&b, STRING_COLUMN);
    }
    Ok(CinemaScreen { kind: Kind::Menu, menu: m, menu_tree: Some(tree), credits_tree: None, headless: false, jukebox: None })
}

/// Credits (`mainmenupanelhd.json` `Credits`): the roll over the looping credits movie, full screen.
pub fn open_credits(assets: &Assets) -> Result<CinemaScreen, String> {
    let tree = Tree::load(assets, credits::FILE)?;
    let (templates, m) = credits::Templates::of(&tree).ok_or("creditsmodalhd.json: no Credits widget or templates")?;
    let file = credits::file_of(&tree, LANGUAGE);
    let text = credits::decode(&source::read(&file)?);
    let roll = credits::Roll::new(credits::parse(&text, &m), m);
    let background = Box::new(Player::open(catalog::CREDITS_MOVIE, None, 0, true));
    Ok(CinemaScreen { kind: Kind::Credits { roll, templates, background }, menu: menu::Menu::default(), menu_tree: None, credits_tree: Some(tree), headless: false, jukebox: None })
}

impl CinemaScreen {
    /// True while the screen covers the whole window (a movie or the credits): the host may skip its own screen.
    pub fn covers_screen(&self) -> bool {
        !matches!(self.kind, Kind::Menu)
    }

    /// The jukebox flag: false while a cinematic plays (its movie player is not `jukeboxManaged`).
    pub fn jukebox_wanted(&self) -> bool {
        !matches!(self.kind, Kind::Playing(_))
    }

    /// Plays cinematic `i` (as its menu button does).
    pub fn play(&mut self, i: usize, start_ms: u64) {
        let Some(c) = catalog::CINEMATICS.get(i) else { return };
        let (webm, flac) = c.files(self.menu.legacy);
        let mut p = Player::open(&webm, Some(&flac), start_ms, false);
        p.wait = self.headless;
        self.kind = Kind::Playing(Box::new(p));
        if let Some(j) = &mut self.jukebox {
            j.stop();
        }
    }

    /// The movie picture of this frame, if any.
    pub fn movie(&self, w: u32, h: u32) -> Option<MovieView<'_>> {
        match &self.kind {
            Kind::Menu => None,
            Kind::Playing(p) => p.view(w, h),
            Kind::Credits { background, .. } => background.view(w, h),
        }
    }

    /// The credits roll (tests, dumps).
    pub fn credits_roll(&mut self) -> Option<&mut credits::Roll> {
        match &mut self.kind {
            Kind::Credits { roll, .. } => Some(roll),
            _ => None,
        }
    }

    /// The playing movie (tests, dumps).
    pub fn player(&mut self) -> Option<&mut Player> {
        match &mut self.kind {
            Kind::Playing(p) => Some(p),
            Kind::Credits { background, .. } => Some(background),
            Kind::Menu => None,
        }
    }

    /// One frame: draws the screen's UI into `ui` and advances it by `ui.input.dt`.
    pub fn draw(&mut self, ui: &mut Ui<'_>, keys: Keys) -> Option<CinemaEvent> {
        let dt = ui.input.dt;
        let headless = self.headless;
        if self.jukebox.is_none() && !headless && matches!(self.kind, Kind::Credits { .. }) && jukebox::enabled() {
            self.jukebox = Some(jukebox::Jukebox::new());
        }
        let wanted = self.jukebox_wanted();
        if let Some(j) = &mut self.jukebox {
            j.tick(wanted);
        }
        match &mut self.kind {
            Kind::Menu => {
                let tree = self.menu_tree.as_ref()?;
                match self.menu.draw(ui, tree, keys.escape)? {
                    menu::MenuEvent::Close => Some(CinemaEvent::Closed),
                    menu::MenuEvent::Play(i) => {
                        self.play(i, 0);
                        None
                    }
                }
            }
            Kind::Playing(p) => {
                let skip = keys.escape || keys.enter || keys.space || ui.input.pressed;
                if ui.input.pressed {
                    ui.consumed = true;
                }
                if skip {
                    p.stop();
                    self.kind = Kind::Menu;
                    return None;
                }
                let running = p.step(dt);
                let error = p.movie.error();
                if !running || error.is_some() {
                    p.stop();
                    self.kind = Kind::Menu;
                    if let Some(e) = error {
                        return Some(CinemaEvent::Error(e));
                    }
                }
                None
            }
            Kind::Credits { roll, templates, background } => {
                background.wait = headless;
                background.step(dt);
                let fast = keys.down_held || ui.input.down;
                if background.started || headless {
                    roll.step(dt, fast);
                }
                templates.draw(ui, roll);
                let exit = self.credits_tree.as_ref().is_some_and(|t| credits::exit_button(ui, t));
                if ui.input.pressed {
                    ui.consumed = true;
                }
                let px1 = ui.px(1.);
                let screen_h = if px1 > 0. { ui.h / px1 } else { 2160. };
                if exit || keys.escape || roll.finished(screen_h) {
                    return Some(CinemaEvent::Closed);
                }
                if let Some(e) = background.movie.error() {
                    return Some(CinemaEvent::Error(e));
                }
                None
            }
        }
    }
}

/// Writes an RGBA8 picture as PNG (headless dumps).
pub fn save_png(path: &std::path::Path, rgba: &[u8], w: u32, h: u32) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(|e| e.to_string())?;
    wr.write_image_data(rgba).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_video_clock_guards_drift_hitches_and_invalid_inputs() {
        // Inside the 20 ms deadband: advances purely by dt without jitter.
        let t = sync_video_clock_ms(1000.0, 1010.0, 0.016);
        assert!((t - 1016.0).abs() < 1e-6);

        // Moderate drift (audio 80 ms ahead): slews forward smoothly toward audio.
        let slewed = sync_video_clock_ms(1000.0, 1096.0, 0.016);
        assert!(slewed > 1016.0 && slewed < 1096.0, "got {slewed}");

        // Large hitch (audio 500 ms ahead): snaps directly to audio clock.
        let snapped = sync_video_clock_ms(1000.0, 1500.0, 0.016);
        assert!((snapped - 1500.0).abs() < 1e-6, "got {snapped}");

        // Video slightly ahead of audio: slows down without rewinding backwards.
        let ahead = sync_video_clock_ms(1000.0, 950.0, 0.016);
        assert!(ahead >= 1000.0 && ahead < 1016.0, "must not rewind: {ahead}");

        // Non-finite or negative inputs never corrupt the clock.
        assert_eq!(sync_video_clock_ms(500.0, f64::NAN, 0.016), 516.0);
        assert_eq!(sync_video_clock_ms(500.0, 500.0, -1.0), 500.0);
        assert_eq!(sync_video_clock_ms(500.0, 500.0, f64::NAN), 500.0);
    }
}
