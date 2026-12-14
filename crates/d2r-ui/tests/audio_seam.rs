//! Regression test for sound remaining muted after a Music volume change while music keeps playing.
//! Open the pause menu and Options, lower Music from 100 to 30 with Sound at 100, then close both panels.
//! Each frame goes through the overlay, the per-frame audio seam, the music seam and the mixer.
//! The mixer settings are set the way map-viewer/music.rs `music_mixer_settings` sets them:
//! `set_class_gains(class_gains(sound, music))` and `hold_sound = paused()`.
//! - Per-frame updates clear `hold_sound` on close, restoring the sound voice at gain 1.0.
//! - Updating only while a panel is drawn leaves `hold_sound` set and the sound voice silent.
use d2r_audio::mix::{Clip, Mixer, Source, VoiceSpec};
use d2r_audio::music as mu;
use d2r_ui::assets::{Assets, GameReader};
use d2r_ui::audio::AudioSeam;
use d2r_ui::options::store::ids;
use d2r_ui::overlay::{Overlay, Screen, VK_ESCAPE};
use serde_json::Value;
use std::sync::{Arc, Mutex};

const RATE: u32 = 1000;
/// the music seam is process-wide: one test at a time
static SEAM: Mutex<()> = Mutex::new(());

fn mixer() -> (Mixer, usize) {
    let mut m = Mixer::new(RATE, [8, 40]);
    let music = m.bus(&[("music_hd".to_string(), Vec::new()), ("music".to_string(), Vec::new()), ("master".to_string(), Vec::new())]);
    // a long Sound-class voice (left) and a music voice (right)
    let clip = |l: f32, r: f32| Source::Clip(Arc::new(Clip { path: "synthetic".into(), rate: RATE, source_channels: 2, frames: vec![[l, r]; 600 * RATE as usize].into_boxed_slice() }));
    let spec = |bus| VoiceSpec { gain: 1.0, pitch_percent: 100, fade_in_ticks: 0, fade_out_ticks: 0, looped: true, loop_start: 0, is_2d: true, bus };
    m.start(clip(1.0, 0.0), spec(None)).unwrap();
    m.start(clip(0.0, 1.0), spec(Some(music))).unwrap();
    (m, music)
}

/// map-viewer/music.rs `music_mixer_settings`, as at int12-next48 111613ae.
fn mixer_settings(m: &mut Mixer) {
    let (s, g) = mu::class_gains(mu::sound_volume(), mu::music_volume());
    m.set_class_gains(s, g);
    m.hold_sound = mu::paused();
}

/// Output after the class-gain ramp: the mixer ramps over one block to a new target, so the second
/// block plays at the target.
fn hear(m: &mut Mixer) -> [f32; 2] {
    let mut out = vec![0.0; 100 * 2];
    m.render(&mut out, 2);
    m.render(&mut out, 2);
    [out[198], out[199]]
}

/// One frame of the viewer glue: the seam step (every frame, or only with a panel drawn) + the mixer tick.
fn frame(state: (i32, i32, bool), seam: &mut AudioSeam, every_frame: bool, m: &mut Mixer) -> [f32; 2] {
    if every_frame || state.2 {
        if let Some((s, g, p)) = seam.step(state.0, state.1, state.2) {
            mu::set_sound_volume(s);
            mu::set_music_volume(g);
            mu::set_paused(p);
        }
    }
    mixer_settings(m);
    hear(m)
}

fn reset_seam() {
    mu::set_sound_volume(mu::DEFAULT_VOLUME);
    mu::set_music_volume(mu::DEFAULT_VOLUME);
    mu::set_paused(false);
}

/// The steps without game files: menu states as the overlay reports them.
fn user_steps(every_frame: bool) -> ([f32; 2], bool) {
    reset_seam();
    let (mut m, _) = mixer();
    let mut seam = AudioSeam::default();
    assert_eq!(frame((100, 100, false), &mut seam, every_frame, &mut m), [1.0, 1.0], "before the menu");
    // Esc: the menu holds every non-music voice; music plays on
    assert_eq!(frame((100, 100, true), &mut seam, every_frame, &mut m), [0.0, 1.0], "menu open");
    // Options: Music 100 -> 30, Sound stays at 100
    let open = frame((100, 30, true), &mut seam, every_frame, &mut m);
    assert!((open[1] - 0.3).abs() < 1e-6 && open[0] == 0.0, "{open:?}");
    // close the options and the menu
    let after = frame((100, 30, false), &mut seam, every_frame, &mut m);
    let again = frame((100, 30, false), &mut seam, every_frame, &mut m);
    assert_eq!(after, again);
    (after, m.hold_sound)
}

#[test]
fn closing_the_menu_after_a_music_change_brings_the_sound_back() {
    let _g = SEAM.lock().unwrap_or_else(|e| e.into_inner());
    // fixed glue: sound at full gain, Music 30
    let (after, hold) = user_steps(true);
    assert!(!hold, "hold_sound after the close");
    assert_eq!(mu::class_gains(mu::sound_volume(), mu::music_volume()).0, 1.0, "Sound-class gain");
    assert!((after[0] - 1.0).abs() < 1e-6 && (after[1] - 0.3).abs() < 1e-6, "{after:?}");
    // Panel-only updates leave sound muted while music continues.
    let (old, hold) = user_steps(false);
    assert!(hold, "old glue: hold_sound stays set");
    assert!(old[0] == 0.0 && (old[1] - 0.3).abs() < 1e-6, "{old:?}");
    reset_seam();
}

#[test]
fn opening_and_closing_the_menu_without_a_change_keeps_the_sound() {
    let _g = SEAM.lock().unwrap_or_else(|e| e.into_inner());
    reset_seam();
    let (mut m, _) = mixer();
    let mut seam = AudioSeam::default();
    for state in [(100, 100, false), (100, 100, true), (100, 100, true), (100, 100, false)] {
        frame(state, &mut seam, true, &mut m);
    }
    assert!(!m.hold_sound);
    assert_eq!(hear(&mut m), [1.0, 1.0]);
    reset_seam();
}

/// Exercise the same steps through the real overlay, options store and Esc routing. Requires installed game files.
#[test]
fn user_steps_through_the_overlay() {
    let _g = SEAM.lock().unwrap_or_else(|e| e.into_inner());
    let a = GameReader::new().and_then(|r| Assets::load(Box::new(r))).unwrap_or_else(|e| panic!("the installed game files: {e}"));
    reset_seam();
    let mut ov = Overlay::from_assets(a, None).expect("overlay");
    let (mut m, _) = mixer();
    let mut seam = AudioSeam::default();
    let mut tick = |ov: &Overlay, m: &mut Mixer| frame(ov.audio_state(), &mut seam, true, m);
    assert_eq!(tick(&ov, &mut m), [1.0, 1.0]);
    assert!(ov.key(VK_ESCAPE));
    assert_eq!(ov.screen, Screen::Pause);
    assert_eq!(tick(&ov, &mut m), [0.0, 1.0]);
    ov.open(Screen::Options);
    ov.options.store.write().unwrap().set(ids::MUSIC, Value::from(30));
    tick(&ov, &mut m);
    ov.options.apply();
    // Esc: options -> pause menu, Esc: pause menu -> game
    assert!(ov.key(VK_ESCAPE));
    assert_eq!(ov.screen, Screen::Pause);
    tick(&ov, &mut m);
    assert!(ov.key(VK_ESCAPE));
    assert_eq!(ov.screen, Screen::Closed);
    let after = tick(&ov, &mut m);
    assert!(!m.hold_sound, "hold_sound after the close");
    assert_eq!(mu::sound_volume(), 100);
    assert!((after[0] - 1.0).abs() < 1e-6 && (after[1] - 0.3).abs() < 1e-6, "{after:?}");
    reset_seam();
}
