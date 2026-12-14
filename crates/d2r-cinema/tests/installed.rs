//! Installed check (skipped without game files): every catalogue movie and sound file exists, the first cinematic
//! decodes at 1920 x 1080 from a seek point, the decoder keeps up with 30 fps on the worker threads (release builds),
//! the installed credits text and both layouts load, the jukebox group and the movie channel resolve, and the screens
//! draw. CPU previews go to
//! `$CARGO_TARGET_TMPDIR/cinema` (the CPU raster of the UI and the CPU conversion of the movie frame).
//! Run: cargo test -p d2r-cinema --release --test installed -- --nocapture

use d2r_cinema::{Keys, catalog, credits, movie, source};
use d2r_ui::assets::GameReader;
use d2r_ui::overlay::Overlay;
use d2r_ui::ui::Input;
use std::time::Instant;

#[test]
fn installed_movies_credits_and_screens() {
    d2r_assets::gamefiles::require();
    let reader = GameReader::new().expect("the installed game files");
    let out = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cinema");
    std::fs::create_dir_all(&out).unwrap();

    // every file of the catalogue (remastered and legacy) and the credits movie is installed (storage catalogue; only
    // the first cinematic and its sound are extracted below)
    let mut casc = d2r_assets::casc::CascSource::locate().unwrap();
    let listed: std::collections::HashMap<String, u64> = casc.list().unwrap().into_iter().map(|e| (e.path.to_ascii_lowercase().replace('\\', "/"), e.size)).collect();
    let size_of = |p: &str| listed.get(p).copied().or_else(|| listed.iter().find(|(l, _)| l.ends_with(p)).map(|(_, n)| *n));
    let has = |p: &str| size_of(p).is_some();
    for c in &catalog::CINEMATICS {
        for legacy in [false, true] {
            let (webm, flac) = c.files(legacy);
            assert!(has(&webm), "{webm}");
            assert!(has(&flac), "{flac}");
        }
    }
    assert!(has(catalog::CREDITS_MOVIE));
    let (webm, flac) = catalog::CINEMATICS[0].files(false);
    // the streamed read equals the whole-buffer read (a small file)
    let rel = "data/local/ui/enus/creditsrotw.txt";
    let mut streamed = Vec::new();
    assert_eq!(casc.extract_to(rel, &mut streamed).unwrap().len(), 1);
    assert_eq!(streamed, casc.read_raw(rel).unwrap());
    drop(casc);

    // the movie and its sound stream into the build-keyed cache (extracted on the first run of a build, then reused)
    let t = std::time::Instant::now();
    for f in [&webm, &flac] {
        if let Err(e) = source::locate(f) {
            panic!("{f}: {e}")
        }
        let cached = source::cached_path(f).unwrap();
        assert!(cached.starts_with(source::media_cache().join(source::build_key().unwrap())));
        assert_eq!(std::fs::metadata(&cached).unwrap().len(), size_of(f).unwrap(), "{f}");
    }
    let (peak, commit) = peak_working_set();
    eprintln!("located {webm} and {flac} in {:.1} s (cache {}); peak working set {} MiB, peak private commit {} MiB", t.elapsed().as_secs_f32(), source::media_cache().display(), peak >> 20, commit >> 20);
    // a whole-file read would hold the 534 MB movie (plus its encoded span) at once
    let largest = size_of(&webm).unwrap();
    assert!(peak > 0 && peak.max(commit) < largest, "peak working set {peak}, commit {commit} vs movie {largest}");

    // the front end's jukebox: the group behind jukebox_music_group1 and its files; the movie channel's bus
    let bank = d2r_cinema::audio::bank().unwrap();
    let r = bank.resolve(d2r_cinema::jukebox::SOUND).unwrap();
    assert_eq!(r.chain, ["jukebox_music_group1", "jukebox_music_group_hd1"]);
    assert_eq!(r.count, 8);
    for row in &bank.rows[r.base..r.base + r.count] {
        assert_eq!((row.channel.as_str(), row.fade_out, row.looped), ("music/ui_hd", 75, false), "{}", row.sound);
        assert!(has(&row.paths()[0]), "{}: {}", row.sound, row.paths()[0]);
    }
    let mut sel = d2r_audio::tables::Selector::new(1, 2);
    let song = d2r_cinema::jukebox::draw(&mut sel).unwrap();
    assert_eq!(song.volume, 112);
    let movie_bus = bank.channel_path(d2r_cinema::audio::MOVIE_CHANNEL).unwrap();
    assert_eq!(movie_bus.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["cinematics", "master"]);
    eprintln!("jukebox: {song:?}; movie channel gain {:.3}", d2r_cinema::audio::channel_gain(d2r_cinema::audio::MOVIE_CHANNEL).unwrap());

    // a seek into the first cinematic: the key frame at or before 30 s, then the frame due at 30 s
    let t = Instant::now();
    let mut m = movie::Movie::open(&webm, 30_000, false, source::locate);
    let f = m.poll(30_000, true).cloned().expect("a frame at 30 s");
    let seek_s = t.elapsed().as_secs_f32();
    assert_eq!((f.w, f.h), (1920, 1080));
    assert!(f.pts_ms <= 30_000 && f.pts_ms + 40 > 30_000, "pts {}", f.pts_ms);
    let h = m.header().expect("header");
    eprintln!("{webm}: {h:?}, frame {} ms after {seek_s:.2} s", f.pts_ms);
    let mut rgba = vec![0u8; 1920 * 1080 * 4];
    movie::paint_rgba(&f, &mut rgba, 1920, 1080, movie::fit(f.w, f.h, 1920, 1080));
    d2r_cinema::save_png(&out.join("cpu-cinematic-30s.png"), &rgba, 1920, 1080).unwrap();
    let mean = rgba.chunks(4).map(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])).sum::<u32>() as f64 / (1920. * 1080. * 3.);
    assert!(mean > 2., "the frame at 30 s is not black (mean {mean:.1})");

    // throughput: 10 s of movie decoded as fast as the workers go (no clock)
    let t = Instant::now();
    let mut m = movie::Movie::open(&webm, 0, false, source::locate);
    let mut shown = 0;
    for ms in (0..10_000).step_by(33) {
        if m.poll(ms, true).is_some() {
            shown += 1;
        }
    }
    let s = t.elapsed().as_secs_f32();
    eprintln!("decode: 10 s of movie in {s:.2} s ({:.1}x real time), {shown} polls, {} frames skipped", 10. / s, m.dropped);
    if !cfg!(debug_assertions) {
        assert!(s < 10., "the decoder does not keep up with real time: {s:.2} s for 10 s");
    }

    // the screens
    let mut overlay = Overlay::new(Box::new(reader), None).unwrap();
    overlay.assets.set_large_font(false);
    let mut menu = d2r_cinema::open_cinematics(&overlay.assets).expect("cinematics layout");
    assert!(menu.menu.labels[0].as_deref().is_some_and(|l| !l.is_empty() && l != "act1X"), "levels.json act label");
    let input = Input { cursor: [-1., -1.], dt: 1. / 30., ..Default::default() };
    let mut frame = None;
    for _ in 0..2 {
        frame = Some(overlay.custom(&input, 1920, 1080, |ui| assert!(menu.draw(ui, Keys::default()).is_none())));
    }
    let frame = frame.unwrap();
    assert!(frame.list.quads.len() > 20, "the menu draws ({} quads)", frame.list.quads.len());
    d2r_ui::frontend::write_png(&out.join("cpu-menu.png"), &frame.list, overlay.glyphs(), 1920, 1080).unwrap();
    assert!(overlay.assets.missing.borrow().is_empty(), "missing: {:?}", overlay.assets.missing.borrow());

    let text = credits::decode(&source::read("data/local/ui/enus/creditsrotw.txt").unwrap());
    let lines = credits::parse(&text, &credits::Metrics::default());
    let titles = lines.iter().filter(|l| l.kind == credits::Kind::Title).count();
    eprintln!("credits: {} lines, {titles} titles, {:.0} layout units ({:.0} s at 165/s)", lines.len(), credits::height(&lines), credits::height(&lines) / 165.);
    assert!(titles > 20 && lines.len() > 500);

    let mut roll = d2r_cinema::open_credits(&overlay.assets).expect("credits layout");
    roll.headless = true;
    let mut frame = None;
    for _ in 0..(8 * 30) {
        frame = Some(overlay.custom(&input, 1920, 1080, |ui| assert!(roll.draw(ui, Keys::default()).is_none())));
    }
    let frame = frame.unwrap();
    d2r_ui::frontend::write_png(&out.join("cpu-credits-8s.png"), &frame.list, overlay.glyphs(), 1920, 1080).unwrap();
    let scrolled = roll.credits_roll().unwrap().scrolled;
    assert!((scrolled - 8. * 165.).abs() < 2., "scrolled {scrolled}");
    let bg = roll.player().unwrap().movie.shown().map(|f| f.pts_ms);
    eprintln!("credits after 8 s: scrolled {scrolled:.0}, background frame {bg:?} ms; previews in {}", out.display());
    assert!(bg.is_some_and(|p| p > 7_000));
}

/// The process's peak working set and peak private commit in bytes (0 where unknown).
fn peak_working_set() -> (u64, u64) {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct Counters {
            cb: u32,
            page_faults: u32,
            peak_working_set: usize,
            working_set: usize,
            quota: [usize; 4],
            pagefile: usize,
            peak_pagefile: usize,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn K32GetProcessMemoryInfo(p: *mut std::ffi::c_void, c: *mut Counters, cb: u32) -> i32;
        }
        let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
        if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0 {
            return (c.peak_working_set as u64, c.peak_pagefile as u64);
        }
    }
    (0, 0)
}
