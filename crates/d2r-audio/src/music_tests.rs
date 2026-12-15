//! music CPU tests. Table tests read the installed game (CASC); the mixer tests use synthetic clips (no game data).
use super::*;
use crate::mix::{Class, Clip, Mixer, Source, Stream, VoiceSpec};
use crate::tables::{Bank, Tsv, LEVELS_TXT, SOUNDENVIRON_TXT};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

fn install() -> (impl Fn(&str) -> Result<Vec<u8>, String>, BTreeMap<String, u64>) {
    let mut c = d2r_assets::casc::CascSource::locate().unwrap_or_else(|e| panic!("the installed game: {}", e.0));
    let files = c.list().unwrap_or_else(|e| panic!("the installed file list: {}", e.0)).into_iter().map(|e| (e.path, e.size)).collect();
    let c = std::cell::RefCell::new(c);
    (move |rel: &str| c.borrow_mut().read_raw(rel).map_err(|e| e.0), files)
}

/// Every levels.txt id gets its environment's song; every song resolves to a streamed, looping 2D
/// music row on `music_hd` with fades 125 / 125 and an installed file. Known cells of the wiki table
/// are checked by name; the act sets are printed for the page.
#[test]
fn every_level_selects_its_environment_song() {
    let (read, files) = install();
    let levels = Tsv::parse(&read(LEVELS_TXT).unwrap());
    let envs = Tsv::parse(&read(SOUNDENVIRON_TXT).unwrap());
    let bank = Bank::load(&read).unwrap();
    let ids = level_ids(&levels);
    assert!(ids.len() > 100, "{} level ids", ids.len());
    let mut song_acts: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    let mut silent = Vec::new();
    for &id in &ids {
        let s = level_song(&levels, &envs, id, None).unwrap_or_else(|e| panic!("level {id}: {e}"));
        assert!((1..=5).contains(&s.act), "level {id} act {}", s.act);
        assert_eq!(s.inherited, None);
        let Some(song) = &s.song else {
            silent.push((id, s.level_name.clone(), s.env));
            continue;
        };
        song_acts.entry(song.clone()).or_default().insert(s.act);
        let t = track(&bank, song).unwrap_or_else(|e| panic!("level {id} {song}: {e}"));
        let r = &t.row;
        assert!(r.sound.ends_with("_hd"), "level {id} {song}: played row {} is not the HD redirect", r.sound);
        assert!(r.is_music && r.looped && r.stream && r.is_2d, "level {id} {song} -> {}: music {} loop {} stream {} 2d {}", r.sound, r.is_music, r.looped, r.stream, r.is_2d);
        assert_eq!(r.channel, "music_hd", "level {id} {song}");
        assert_eq!((r.fade_in, r.fade_out), (125, 125), "level {id} {song}");
        assert!(t.volume > 0 && t.volume <= 255, "level {id} {song} volume {}", t.volume);
        assert_eq!(t.pitch_percent, 100, "level {id} {song}");
        let [hd, _] = r.paths();
        assert!(hd.ends_with(".flac") && files.contains_key(&hd), "level {id} {song}: no installed {hd}");
        assert!(bank.channel_gain(&r.channel).is_ok());
    }
    let name = |id: i64| level_song(&levels, &envs, id, None).unwrap();
    let song = |id: i64| name(id).song.unwrap_or_default();
    // Act 1 town and its first two wilderness levels (the levels the viewer walks).
    assert_eq!((song(1).as_str(), name(1).act), ("music_town_1", 1));
    assert_eq!(song(2), "music_wilderness");
    assert_eq!(song(3), "music_wilderness");
    // Lut Gholein and the Act 2 desert.
    assert_eq!((song(40).as_str(), name(40).act), ("music_town_2", 2));
    assert_eq!(song(41), "music_desert");
    // Town songs belong to one act each (the user's "only played in A2 Lut Gholein").
    for (s, act) in [("music_town_1", 1), ("music_town_2", 2), ("music_town_3", 3), ("music_town_4", 4), ("music_xtown", 5)] {
        assert_eq!(song_acts.get(s).map(|a| a.iter().copied().collect::<Vec<_>>()), Some(vec![act]), "{s}");
    }
    for (s, acts) in &song_acts {
        eprintln!("music song {s} acts {acts:?}");
    }
    eprintln!("music {} level ids, {} songs, silent levels {silent:?}", ids.len(), song_acts.len());
}

/// The Terror Zone environment (75, `InheritEnvrionment`) overrides the level's song when laid on top;
/// a non-inheriting environment is refused as an overlay.
#[test]
fn inheriting_overlay_replaces_the_song() {
    let (read, _) = install();
    let levels = Tsv::parse(&read(LEVELS_TXT).unwrap());
    let envs = Tsv::parse(&read(SOUNDENVIRON_TXT).unwrap());
    let s = level_song(&levels, &envs, 2, Some(75)).unwrap();
    assert_eq!((s.song.as_deref(), s.inherited, s.env), (Some("music_desecrated"), Some(75), 2));
    assert!(level_song(&levels, &envs, 2, Some(2)).is_err());
    // No level names an inheriting environment as its own.
    for id in level_ids(&levels) {
        let s = level_song(&levels, &envs, id, None).unwrap();
        let row = envs.rows.iter().find(|r| envs.int(r, "Index") == s.env).unwrap();
        assert!(envs.get(row, "InheritEnvrionment").is_empty(), "level {id} env {}", s.env);
    }
}

/// Act 1..5 level -> song table by the rule (levels.txt `SoundEnv` -> soundenviron.txt `Song`), every
/// act separately: each level id resolves (to a song or to no music), each act has a town song and at least
/// one other song; the table and the levels without music go to `D2R_MUSIC_TABLE` (TSV) when set.
#[test]
fn every_act_level_song_table() {
    let (read, _) = install();
    let levels = Tsv::parse(&read(LEVELS_TXT).unwrap());
    let envs = Tsv::parse(&read(SOUNDENVIRON_TXT).unwrap());
    let bank = Bank::load(&read).unwrap();
    let mut tsv = String::from("act	level	name	SoundEnv	handle	song	played row
");
    let mut per_act: BTreeMap<i64, (usize, BTreeSet<String>, Vec<(i64, String)>)> = BTreeMap::new();
    for id in level_ids(&levels) {
        let s = level_song(&levels, &envs, id, None).unwrap_or_else(|e| panic!("level {id}: {e}"));
        let e = per_act.entry(s.act).or_default();
        e.0 += 1;
        let played = match &s.song {
            Some(song) => {
                e.1.insert(song.clone());
                track(&bank, song).unwrap_or_else(|x| panic!("level {id} {song}: {x}")).row.sound
            }
            None => {
                e.2.push((id, s.level_name.clone()));
                String::new()
            }
        };
        tsv += &format!("{}	{}	{}	{}	{}	{}	{}
", s.act, id, s.level_name, s.env, s.env_handle, s.song.clone().unwrap_or_default(), played);
    }
    for (act, (n, songs, silent)) in &per_act {
        eprintln!("music act {act}: {n} levels, songs {songs:?}, no music {silent:?}");
    }
    assert_eq!(per_act.keys().copied().collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
    for (act, town) in [(1, "music_town_1"), (2, "music_town_2"), (3, "music_town_3"), (4, "music_town_4"), (5, "music_xtown")] {
        let songs = &per_act[&act].1;
        assert!(songs.contains(town) && songs.len() >= 2, "act {act}: {songs:?}");
    }
    if let Ok(p) = std::env::var("D2R_MUSIC_TABLE") {
        std::fs::write(&p, tsv).unwrap();
    }
}

/// Terror Zone edges as the original flag: one entry sound per no -> yes change, the overlay is 75
/// while terrorized; its song resolves to the HD stream and the entry sound row exists.
#[test]
fn terror_zone_edges_and_overlay() {
    let mut z = TerrorZone::default();
    assert_eq!((z.step(false), z.overlay()), (None, None));
    assert_eq!((z.step(true), z.overlay()), (Some(TerrorEdge::Entered), Some(TERROR_ENV)));
    assert_eq!(z.step(true), None);
    assert_eq!((z.step(false), z.overlay()), (Some(TerrorEdge::Left), None));
    assert_eq!(z.step(false), None);
    let (read, _) = install();
    let levels = Tsv::parse(&read(LEVELS_TXT).unwrap());
    let envs = Tsv::parse(&read(SOUNDENVIRON_TXT).unwrap());
    let bank = Bank::load(&read).unwrap();
    let s = level_song(&levels, &envs, 3, Some(TERROR_ENV)).unwrap();
    let t = track(&bank, s.song.as_deref().unwrap()).unwrap();
    assert_eq!(t.chain, ["music_desecrated", "music_desecrated_hd"]);
    assert!(t.row.paths()[0].replace('\\', "/").ends_with("common/options_hd.flac"), "{:?}", t.row.paths());
    assert_eq!((t.row.fade_in, t.row.fade_out), (125, 125));
    assert!(bank.resolve(TERROR_ENTER_SOUND).is_ok());
}

/// Hero voice lines paired with the event stingers: every class base row is its
/// `<class>_act1_complete_andariel`; the Sorceress rows of every stinger with a hero line resolve.
#[test]
fn hero_voice_lines_resolve() {
    let (read, _) = install();
    let bank = Bank::load(&read).unwrap();
    for (class, row) in HERO_VOICE_BASE {
        assert_eq!(bank.rows[row].sound, format!("{class}_act1_complete_andariel"));
    }
    let mut table = Vec::new();
    for s in STINGERS.iter().filter(|s| s.voice.is_some()) {
        let line = hero_line(&bank, "sorceress", s).unwrap();
        assert!(line.starts_with("sorceress_act"), "{} -> {line}", s.event);
        let r = bank.resolve(line).unwrap_or_else(|e| panic!("{line}: {e}"));
        table.push((s.event, line.to_owned(), r.chain.last().unwrap().clone()));
    }
    eprintln!("music sorceress hero lines {table:?}");
    let want = [
        ("andariel", "sorceress_act1_complete_andariel"),
        ("bloodraven", "sorceress_act1_complete_burial"),
        ("den", "sorceress_act1_complete_den"),
        ("radament", "sorceress_act2_complete_radament"),
        ("tainted", "sorceress_act2_complete_tainted"),
        ("mephisto", "sorceress_act3_complete_guardian"),
        ("diablo", "sorceress_act4_kill_diablo"),
        ("shenk", "sorceress_act5_defeat_overseer"),
        ("nihlathak", "sorceress_act5_defeat_nihlathak"),
        ("baal", "sorceress_act5_defeat_baal"),
    ];
    assert_eq!(table.iter().map(|(e, l, _)| (*e, l.as_str())).collect::<Vec<_>>(), want);
    assert!(table.iter().all(|(_, l, hd)| *hd == format!("{l}_hd")), "{table:?}");
}

/// Kill seams: the three settled boss classes and the Den of Evil request their stingers; anything
/// else requests nothing.
#[test]
fn kill_seams_request_stingers() {
    let _ = take_stinger_requests();
    assert_eq!(monster_killed(156), Some("andariel"));
    assert_eq!(monster_killed(267), Some("bloodraven"));
    assert_eq!(monster_killed(243), Some("diablo"));
    assert_eq!(monster_killed(45), None); // corruptrogue3: the Countess is attached as superunique 6, not by class
    assert_eq!(superunique_killed(6), Some("tower"));
    assert_eq!(superunique_killed(3), None); // Rakanishu
    assert_eq!(superunique_killed(42), Some("shenk"));
    assert_eq!(object_operated(24), Some("tainted"));
    assert_eq!(object_operated(21), None); // Malus: a hero line only, no stinger
    assert_eq!(level_cleared(DEN_LEVEL), Some("den"));
    assert_eq!(level_cleared(9), None);
    assert!(!request_stinger("nope"));
    let got: Vec<_> = take_stinger_requests().iter().map(|s| s.event).collect();
    assert_eq!(got, ["andariel", "bloodraven", "diablo", "tower", "shenk", "tainted", "den"]);
    assert!(take_stinger_requests().is_empty());
}

/// The registry seam's monstats Ids are the installed monstats rows of the settled classes, and a
/// death by Id requests the same stinger as by class.
#[test]
fn kill_stinger_ids_match_monstats() {
    let _ = take_stinger_requests();
    assert_eq!(monster_died("Andariel"), Some("andariel"));
    assert_eq!(monster_died("bloodraven"), Some("bloodraven"));
    assert_eq!(monster_died("diablo"), Some("diablo"));
    assert_eq!(monster_died("fallen1"), None);
    assert_eq!(monster_died("corruptrogue3"), None); // the Countess goes by superunique_killed(6)
    let got: Vec<_> = take_stinger_requests().iter().map(|s| s.event).collect();
    assert_eq!(got, ["andariel", "bloodraven", "diablo"]);
    assert_eq!(KILL_STINGER_IDS.map(|(_, c)| c), KILL_STINGERS.map(|(c, _)| c));
    assert!(KILL_STINGERS.iter().chain(&SUPERUNIQUE_KILL_STINGERS).chain(&OBJECT_STINGERS).all(|(_, e)| stinger(e).is_some()));
    let _ = take_stinger_requests();
    let (read, _) = install();
    let ms = Tsv::parse(&read("data/global/excel/monstats.txt").unwrap());
    for (id, class) in KILL_STINGER_IDS {
        let row = ms.rows.iter().find(|r| ms.get(r, "Id") == id).unwrap_or_else(|| panic!("monstats {id}"));
        assert_eq!(ms.get(row, "*hcIdx").parse::<i64>().ok(), Some(class), "{id}");
    }
    // The superunique seam's key: superuniques.txt hcIdx 6 is The Countess (class corruptrogue3).
    let su = Tsv::parse(&read("data/global/excel/superuniques.txt").unwrap());
    let row = su.rows.iter().find(|r| su.get(r, "hcIdx") == "6").expect("superunique hcIdx 6");
    assert_eq!((su.get(row, "Superunique"), su.get(row, "Class")), ("The Countess", "corruptrogue3"));
    let row = su.rows.iter().find(|r| su.get(r, "hcIdx") == "42").expect("superunique hcIdx 42");
    assert_eq!((su.get(row, "Superunique"), su.get(row, "Class")), ("Siege Boss", "overseer1"));
    // The object seam's key: objects.txt OperateFn 24 is the Tainted Sun altar.
    let ob = Tsv::parse(&read("data/global/excel/objects.txt").unwrap());
    let alt: Vec<_> = ob.rows.iter().filter(|r| ob.get(r, "OperateFn") == "24").map(|r| ob.get(r, "Class")).collect();
    assert_eq!(alt, ["TaintedSunShrine"]);
}

/// ORDER-night-9 row 3: the client-side stingers. Izual's death mode requests his stinger by Id (no quest
/// state); the uber Izual does not (HYPOTHESIS); the Compelling Orb only with the Mephisto door found; quest
/// FX 3 and 14 request horadric and forge. With the install: monstats `izual` is class 256 and
/// `compellingorb` class 366, objects.txt class 386 is `MephistoDoor`.
#[test]
fn death_mode_and_quest_fx_seams() {
    let _ = take_stinger_requests();
    assert_eq!(monster_died("izual"), Some("izual"));
    assert_eq!(monster_died("uberizual"), None);
    assert_eq!(monster_died(COMPELLING_ORB_ID), None);
    assert_eq!(compelling_orb_died(false), None);
    assert_eq!(compelling_orb_died(true), Some("compelling"));
    assert_eq!(quest_fx(3), Some("horadric"));
    assert_eq!(quest_fx(14), Some("forge"));
    assert_eq!(quest_fx(0), None); // Den FX: no stinger in the FX table's music
    let got: Vec<_> = take_stinger_requests().iter().map(|s| s.event).collect();
    assert_eq!(got, ["izual", "compelling", "horadric", "forge"]);
    assert!(DEATH_MODE_STINGERS.iter().map(|(_, e)| e).chain(QUEST_FX_STINGERS.iter().map(|(_, e)| e)).all(|e| stinger(e).is_some()));
    let (read, _) = install();
    let ms = Tsv::parse(&read("data/global/excel/monstats.txt").unwrap());
    for (id, class) in [("izual", 256), (COMPELLING_ORB_ID, 366)] {
        let row = ms.rows.iter().find(|r| ms.get(r, "Id") == id).unwrap_or_else(|| panic!("monstats {id}"));
        assert_eq!(ms.get(row, "*hcIdx").parse::<i64>().ok(), Some(class), "{id}");
    }
    let ob = Tsv::parse(&read("data/global/excel/objects.txt").unwrap());
    let door = ob.rows.iter().find(|r| ob.get(r, "*ID") == "386" || ob.get(r, "Id") == "386").map(|r| ob.get(r, "Class").to_owned());
    assert_eq!(door.as_deref(), Some("MephistoDoor"));
}

#[test]
fn director_keeps_the_same_song_and_cross_fades_a_new_one() {
    let mut d = Director::default();
    // Unknown level before any song: nothing.
    assert!(d.want(None).is_none());
    // Rogue Encampment.
    let c = d.want(Some(Some("music_town_1")));
    assert_eq!(c, Change { stop: vec![], start: Some("music_town_1".into()), offset: 0, fade_in: true, stinger: None });
    d.started(Some(7), [-1; 3]);
    // Same song again (every tick): nothing.
    assert!(d.want(Some(Some("music_town_1"))).is_none());
    // Blood Moor, then Cold Plains: one change, then nothing (no restart).
    let c = d.want(Some(Some("music_wilderness")));
    assert_eq!(c, Change { stop: vec![("music_town_1".into(), 7)], start: Some("music_wilderness".into()), offset: 0, fade_in: true, stinger: None });
    d.started(Some(8), [-1; 3]);
    assert!(d.want(Some(Some("music_wilderness"))).is_none());
    // Between plan rects (level unknown): keep.
    assert!(d.want(None).is_none());
    assert_eq!((d.song(), d.voice()), (Some("music_wilderness"), Some(8)));
    // A level whose environment has no song: stop, start nothing.
    let c = d.want(Some(None));
    assert_eq!(c, Change { stop: vec![("music_wilderness".into(), 8)], start: None, offset: 0, fade_in: true, stinger: None });
    assert!(d.want(Some(None)).is_none());
    // A refused start keeps the song current (no retry storm); the next song stops nothing.
    let c = d.want(Some(Some("music_town_2")));
    assert_eq!(c.start.as_deref(), Some("music_town_2"));
    d.started(None, [-1; 3]);
    assert!(d.want(Some(Some("music_town_2"))).is_none());
    assert!(d.want(Some(Some("music_desert"))).stop.is_empty());
    d.started(Some(9), [-1; 3]);
    assert_eq!(d.clear(), Some(("music_desert".into(), 9)));
    assert_eq!(d.song(), None);
}

#[test]
fn crossfade_envelope_samples() {
    assert_eq!(fade_seconds(125), 5.0);
    assert_eq!(fade_seconds(0), 0.0);
    let samples = [(0.0, (1.0, 0.0)), (1.25, (0.75, 0.25)), (2.5, (0.5, 0.5)), (5.0, (0.0, 1.0)), (9.0, (0.0, 1.0))];
    for (t, want) in samples {
        let (a, b) = crossfade(t, 125, 125);
        assert!((a - want.0).abs() < 1e-12 && (b - want.1).abs() < 1e-12, "t {t}: {a} {b}");
    }
    // No fade: instant.
    assert_eq!(crossfade(0.0, 0, 0), (0.0, 1.0));
}

/// Live Music switch seam (Options Viewer tab): set / get; restores the start value.
#[test]
fn live_music_switch_seam() {
    let start = music_enabled();
    set_music_enabled(false);
    assert!(!music_enabled());
    set_music_enabled(true);
    assert!(music_enabled());
    set_music_enabled(start);
    assert_eq!(music_enabled(), start);
}

#[test]
fn volume_mapping_and_seam() {
    assert_eq!(slider_gain(0), 0.0);
    assert_eq!(slider_gain(24), 0.24);
    assert_eq!(slider_gain(42), 0.42);
    assert_eq!(slider_gain(100), 1.0);
    assert_eq!(slider_gain(255), 1.0);
    // Sound = master (SOURCE tooltip), Music under it.
    assert_eq!(class_gains(100, 100), (1.0, 1.0));
    assert_eq!(class_gains(0, 100), (0.0, 0.0));
    assert_eq!(class_gains(100, 0), (1.0, 0.0));
    let (s, m) = class_gains(24, 42);
    assert!((s - 0.24).abs() < 1e-6 && (m - 0.24 * 0.42).abs() < 1e-6, "{s} {m}");
    // The only test that touches the process-wide seam; it restores the defaults.
    assert_eq!((sound_volume(), music_volume(), paused()), (DEFAULT_VOLUME, DEFAULT_VOLUME, false));
    set_sound_volume(24);
    set_music_volume(142);
    set_paused(true);
    assert_eq!((sound_volume(), music_volume(), paused()), (24, 100, true));
    set_sound_volume(DEFAULT_VOLUME);
    set_music_volume(DEFAULT_VOLUME);
    set_paused(false);
}

// ---------------------------------------------------------------- mixer hooks (synthetic clips)

const RATE: u32 = 1000;

fn clip(frames: Vec<[f32; 2]>) -> Source {
    Source::Clip(Arc::new(Clip { path: "synthetic".into(), rate: RATE, source_channels: 2, frames: frames.into_boxed_slice() }))
}
fn dc(l: f32, r: f32, n: usize) -> Source {
    clip(vec![[l, r]; n])
}
fn spec(bus: Option<usize>, fade_in: i64, fade_out: i64, looped: bool) -> VoiceSpec {
    VoiceSpec { gain: 1.0, pitch_percent: 100, fade_in_ticks: fade_in, fade_out_ticks: fade_out, looped, loop_start: 0, is_2d: true, bus }
}
fn path(ids: &[&str]) -> Vec<(String, Vec<crate::mix::CompressorParams>)> {
    ids.iter().map(|i| (i.to_string(), Vec::new())).collect()
}
fn render(m: &mut Mixer, frames: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0; frames * 2];
    m.render(&mut out, 2);
    out.chunks_exact(2).map(|c| [c[0], c[1]]).collect()
}

/// Town song (left) to the next song (right) at the level change: the old one falls 1 -> 0 and the
/// new one rises 0 -> 1 over 125 ticks = 5.0 s, both from the change; the old voice is gone after.
#[test]
fn mixer_cross_fade_over_five_seconds() {
    let mut m = Mixer::new(RATE, [4, 40]);
    let music = m.bus(&path(&["music_hd", "music", "master"]));
    assert_eq!(m.class_of(Some(music)), Class::Music);
    let old = m.start(dc(1.0, 0.0, 60 * RATE as usize), spec(Some(music), 0, 125, true)).unwrap();
    let head = render(&mut m, 500);
    assert_eq!(head[499], [1.0, 0.0]);
    m.stop(old);
    let new = m.start(dc(0.0, 1.0, 60 * RATE as usize), spec(Some(music), 125, 125, true)).unwrap();
    let f = render(&mut m, 6 * RATE as usize);
    for (t, (a, b)) in [(0.0, (1.0, 0.0)), (1.25, (0.75, 0.25)), (2.5, (0.5, 0.5)), (4.0, (0.2, 0.8))] {
        let i = (t * RATE as f64) as usize;
        let (ea, eb) = crossfade(t, 125, 125);
        assert!((f[i][0] as f64 - a).abs() < 2e-3 && (f[i][1] as f64 - b).abs() < 2e-3, "t {t}: {:?}", f[i]);
        assert!((ea - a).abs() < 1e-9 && (eb - b).abs() < 1e-9);
    }
    assert_eq!(f[5 * RATE as usize + 10], [0.0, 1.0]);
    assert!(!m.playing(old) && m.playing(new));
}

/// Slider gains apply live to playing voices by class, ramped over one block; Ui follows Sound.
#[test]
fn mixer_class_gains_live() {
    let mut m = Mixer::new(RATE, [4, 40]);
    let music = m.bus(&path(&["music_hd", "music", "master"]));
    let ui = m.bus(&path(&["sfx/cursor-ui_hd", "sfx", "master"]));
    let sfx = m.bus(&path(&["sfx/skills_hd", "sfx", "master"]));
    assert_eq!((m.class_of(Some(ui)), m.class_of(Some(sfx)), m.class_of(None)), (Class::Ui, Class::Sound, Class::Sound));
    m.start(dc(0.0, 1.0, 10_000), spec(Some(music), 0, 0, true)).unwrap();
    m.start(dc(1.0, 0.0, 10_000), spec(Some(sfx), 0, 0, true)).unwrap();
    assert_eq!(render(&mut m, 10)[9], [1.0, 1.0]);
    // The user's screenshot values: Sound 24 (master), Music 42 -> sfx 0.24, music 0.24 x 0.42.
    let (gs, gm) = class_gains(24, 42);
    m.set_class_gains(gs, gm);
    let ramp = render(&mut m, 100);
    assert_eq!(ramp[0], [1.0, 1.0]);
    assert!((ramp[50][0] - (1.0 + gs) / 2.0).abs() < 1e-3 && (ramp[50][1] - (1.0 + gm) / 2.0).abs() < 1e-3, "{:?}", ramp[50]);
    let after = render(&mut m, 10);
    assert!((after[0][0] - 0.24).abs() < 1e-6 && (after[0][1] - 0.1008).abs() < 1e-6, "{:?}", after[0]);
    // Sound 0, Music 100: silence (Sound is the master, SOURCE tooltip).
    let (gs, gm) = class_gains(0, 100);
    m.set_class_gains(gs, gm);
    render(&mut m, 10);
    assert_eq!(render(&mut m, 10)[0], [0.0, 0.0]);
    // Sound 100, Music 0: everything but music.
    let (gs, gm) = class_gains(100, 0);
    m.set_class_gains(gs, gm);
    render(&mut m, 10);
    assert_eq!(render(&mut m, 10)[0], [1.0, 0.0]);
}

#[test]
fn bestiary_music_fade_keeps_other_buses_and_track_continuity() {
    use crate::mix::VoiceScope;

    let mut m = Mixer::new(RATE, [8, 40]);
    let music = m.bus(&path(&["music_hd", "music", "master"]));
    let song_sample = |frame: usize| 0.5 + frame as f32 / 20_000.0;
    let song = clip((0..10_000).map(|frame| [song_sample(frame), 0.0]).collect());
    let music_voice = m.start(song, spec(Some(music), 0, 0, true)).unwrap();
    for (id, scope, level) in [
        ("sfx/environment_hd", VoiceScope::Cinematic, 0.25),
        ("sfx/monster_hd", VoiceScope::Bestiary, 0.125),
        ("sfx/cursor-ui_hd", VoiceScope::Menu, 0.0625),
    ] {
        let bus = m.bus(&path(&[id, "sfx", "master"]));
        let voice = m.reserve_scoped(spec(Some(bus), 0, 0, true), 255, scope).unwrap();
        m.fill(voice, dc(0.0, level, 10_000), 0, None);
    }
    m.hold_sound = true;
    let (sound_gain, music_gain) = class_gains(80, 40);
    m.set_class_gains(sound_gain, music_gain);
    render(&mut m, 8);
    let check = |m: &mut Mixer, frames: usize, gain: f32, position: i32, direction: i32| {
        let first = m.clock as usize;
        for (i, [left, right]) in render(m, frames).into_iter().enumerate() {
            let progress = (position + direction * i as i32).clamp(0, 500);
            let expected = song_sample(first + i) * gain * (500 - progress) as f32 / 500.0;
            assert!((left - expected).abs() < 1e-6, "music sample {i}: {left} vs {expected}");
            assert!((right - 0.4375 * sound_gain).abs() < 1e-6, "non-music sample {i}: {right}");
        }
    };

    check(&mut m, 71, music_gain, 0, 0);
    m.set_music_ducked(true);
    check(&mut m, 151, music_gain, 0, 1);
    m.set_music_ducked(false);
    check(&mut m, 50, music_gain, 151, -1);
    m.set_music_ducked(true);
    check(&mut m, 210, music_gain, 101, 1);
    m.set_music_ducked(true);
    check(&mut m, 241, music_gain, 311, 1);
    check(&mut m, 73, music_gain, 500, 0);

    let (_, changed_music_gain) = class_gains(80, 70);
    m.set_class_gains(sound_gain, changed_music_gain);
    check(&mut m, 81, changed_music_gain, 500, 0);
    m.set_music_ducked(false);
    check(&mut m, 551, changed_music_gain, 500, -1);
    check(&mut m, 17, changed_music_gain, 0, 0);

    m.mute = true;
    m.set_music_ducked(true);
    assert_eq!(render(&mut m, 511), vec![[0.0; 2]; 511]);
    m.set_music_ducked(false);
    assert_eq!(render(&mut m, 511), vec![[0.0; 2]; 511]);
    m.mute = false;
    check(&mut m, 57, changed_music_gain, 0, 0);
    assert!(m.playing(music_voice));
}

/// Pause: Sound-class voices neither sound nor advance; music and UI play on.
#[test]
fn mixer_hold_sound_keeps_music_and_ui() {
    let mut m = Mixer::new(RATE, [8, 40]);
    let music = m.bus(&path(&["music_hd", "music", "master"]));
    let ui = m.bus(&path(&["sfx/cursor-ui_hd", "sfx", "master"]));
    let ramp: Vec<[f32; 2]> = (0..1000).map(|k| [k as f32 / 1000.0, 0.0]).collect();
    m.start(clip(ramp), spec(None, 0, 0, false)).unwrap();
    m.start(dc(0.0, 0.5, 10_000), spec(Some(music), 0, 0, true)).unwrap();
    let before = render(&mut m, 10);
    assert!((before[9][0] - 0.009).abs() < 1e-6);
    m.hold_sound = true;
    let ui_voice = m.start(dc(0.0, 0.25, 50), spec(Some(ui), 0, 0, false)).unwrap();
    let held = render(&mut m, 100);
    assert!(held.iter().all(|f| f[0] == 0.0), "held sound sounded");
    assert_eq!(held[0][1], 0.75);
    assert_eq!(held[60][1], 0.5);
    assert!(!m.playing(ui_voice));
    m.hold_sound = false;
    let after = render(&mut m, 2);
    assert!((after[0][0] - 0.010).abs() < 1e-6, "resumed at {:?}", after[0]);
}

/// Music voices are not counted against or refused by the 2D cap (a cross-fade holds two songs).
#[test]
fn mixer_music_exempt_from_voice_caps() {
    let mut m = Mixer::new(RATE, [1, 1]);
    let music = m.bus(&path(&["music_hd", "music", "master"]));
    assert!(m.start(dc(1.0, 1.0, 100), spec(None, 0, 0, true)).is_some());
    assert!(m.start(dc(1.0, 1.0, 100), spec(None, 0, 0, true)).is_none());
    assert!(m.start(dc(1.0, 1.0, 100), spec(Some(music), 0, 0, true)).is_some());
    assert!(m.start(dc(1.0, 1.0, 100), spec(Some(music), 0, 0, true)).is_some());
    assert!(m.start(dc(1.0, 1.0, 100), spec(None, 0, 0, true)).is_none());
    assert_eq!(m.active(), 3);
}

/// The decoder accepts 8 kHz and up.
const WAV_RATE: u32 = 8000;

fn wav(path: &std::path::Path, frames: &[[i16; 2]]) {
    let data = frames.len() * 4;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&((36 + data) as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&WAV_RATE.to_le_bytes());
    b.extend_from_slice(&(WAV_RATE * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data as u32).to_le_bytes());
    for f in frames {
        b.extend_from_slice(&f[0].to_le_bytes());
        b.extend_from_slice(&f[1].to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

/// A stream read from disk plays the same frames as the in-memory stream, loops by reopening the
/// file, and keeps no copy of the compressed file resident.
#[test]
fn file_stream_matches_memory_stream() {
    let dir = std::env::temp_dir().join(format!("music-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("loop.wav");
    let frames: Vec<[i16; 2]> = (0..2500).map(|k| [(k * 13 % 32000) as i16, -((k * 7 % 32000) as i16)]).collect();
    wav(&p, &frames);
    let bytes = std::fs::read(&p).unwrap();
    let mem = Stream::open("loop.wav", bytes.clone(), true).unwrap();
    let file = Stream::open_file("loop.wav", &p, true).unwrap();
    assert!(mem.bytes() >= bytes.len());
    assert_eq!(file.bytes(), mem.bytes() - bytes.len(), "the file stream keeps only its decoded window");
    let out = |s: Stream| {
        let mut m = Mixer::new(WAV_RATE, [4, 40]);
        m.start(Source::Stream(Box::new(s)), spec(None, 0, 0, true)).unwrap();
        let mut all = Vec::new();
        for _ in 0..12 {
            m.pump().unwrap();
            all.extend(render(&mut m, 500));
        }
        all
    };
    let (a, b) = (out(mem), out(file));
    assert_eq!(a.len(), 6000);
    assert_eq!(a, b);
    // Frame 2600 is frame 100 of the second pass (the loop reopened the file).
    assert!((b[2600][0] - frames[100][0] as f32 / 32768.0).abs() < 1e-6, "{:?}", b[2600]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An installed FLAC decodes the same from disk as from memory (first packets).
#[test]
fn installed_flac_file_decoder_matches_memory() {
    let (read, files) = install();
    let bank = Bank::load(&read).unwrap();
    // The smallest installed level song file of the HD tree.
    let levels = Tsv::parse(&read(LEVELS_TXT).unwrap());
    let envs = Tsv::parse(&read(SOUNDENVIRON_TXT).unwrap());
    let mut paths: Vec<(u64, String)> = level_ids(&levels)
        .into_iter()
        .filter_map(|id| level_song(&levels, &envs, id, None).ok()?.song)
        .filter_map(|s| track(&bank, &s).ok())
        .map(|t| t.row.paths()[0].clone())
        .filter_map(|p| files.get(&p).map(|&n| (n, p)))
        .collect();
    paths.sort();
    let (size, rel) = paths.first().cloned().expect("an installed song");
    let bytes = read(&rel).unwrap();
    assert_eq!(bytes.len() as u64, size);
    let dir = std::env::temp_dir().join(format!("music-flac-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("song.flac");
    std::fs::write(&p, &bytes).unwrap();
    let mut a = crate::mix::FileDecoder::open(bytes.into()).unwrap();
    let mut b = crate::mix::FileDecoder::open_file(&p).unwrap();
    assert_eq!((a.rate, a.channels, a.declared_frames), (b.rate, b.channels, b.declared_frames));
    let (mut fa, mut fb) = (Vec::new(), Vec::new());
    for _ in 0..40 {
        assert!(a.next_into(&mut fa).unwrap() && b.next_into(&mut fb).unwrap());
    }
    assert_eq!(fa, fb);
    eprintln!("music {rel}: {} Hz {} ch, {} frames compared", a.rate, a.channels, fa.len());
    drop(b);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fake mixer for the original-rules director.
#[derive(Default)]
struct FakeVoices {
    playing: BTreeSet<u64>,
    pos: BTreeMap<u64, u64>,
}
impl Voices for FakeVoices {
    fn playing(&self, v: u64) -> bool {
        self.playing.contains(&v)
    }
    fn position(&self, v: u64) -> Option<u64> {
        self.pos.get(&v).copied()
    }
}

#[test]
fn next_block_follows_the_original_comparisons() {
    // town1 HD: Block 1 only.
    let t = [6004506, -1, -1];
    assert_eq!(next_block(0, t), 6004506);
    assert_eq!(next_block(6004505, t), 6004506);
    assert_eq!(next_block(6004506, t), 0);
    assert_eq!(next_block(10_000_000, t), 0);
    // wild HD: Block 1 and 2.
    let w = [6914048, 13510656, -1];
    assert_eq!(next_block(100, w), 6914048);
    assert_eq!(next_block(6914048, w), 13510656);
    assert_eq!(next_block(13510655, w), 13510656);
    assert_eq!(next_block(13510656, w), 0);
    // Three blocks; no blocks (-1): always 0; a negative position (read failure): 0.
    let x = [10, 20, 30];
    assert_eq!((next_block(5, x), next_block(15, x), next_block(25, x), next_block(30, x)), (10, 20, 30, 0));
    assert_eq!(next_block(1234, [-1; 3]), 0);
    assert_eq!(next_block(-1, x), 0);
}

#[test]
fn original_director_debounce_fade_and_block_resume() {
    let town = [6004506, -1, -1];
    let wild = [6914048, 13510656, -1];
    let mut v = FakeVoices::default();
    let mut d = Director::default();
    // First song from silence: starts at once (no current song), offset 0, no fade-in.
    let c = d.tick(0, Some(1), Some(Some("music_town_1")), &v);
    assert_eq!((c.start.as_deref(), c.offset, c.fade_in), (Some("music_town_1"), 0, false));
    // While its file loads, no second start.
    assert!(d.tick(1, Some(1), Some(Some("music_town_1")), &v).is_none());
    d.started(Some(1), town);
    v.playing.insert(1);
    v.pos.insert(1, 44100);
    // Block sampler: after 125 ticks the resume offset becomes Block 1 (position before it).
    assert!(d.tick(125, Some(1), Some(Some("music_town_1")), &v).is_none());
    assert_eq!(d.resume("music_town_1"), 0);
    assert!(d.tick(126, Some(1), Some(Some("music_town_1")), &v).is_none());
    assert_eq!(d.resume("music_town_1"), 6004506);
    // Level change to Blood Moor at tick 200: the song is kept for 75 ticks (debounce).
    for t in 200..275 {
        assert!(d.tick(t, Some(2), Some(Some("music_wilderness")), &v).is_none(), "tick {t}");
    }
    // At 275 the wilderness song is adopted: town fades out, wild fades in (another music voice plays).
    let c = d.tick(275, Some(2), Some(Some("music_wilderness")), &v);
    assert_eq!(c.stop, vec![("music_town_1".to_owned(), 1)]);
    assert_eq!((c.start.as_deref(), c.offset, c.fade_in), (Some("music_wilderness"), 0, true));
    d.started(Some(2), wild);
    v.playing.insert(2);
    v.pos.insert(2, 7_000_000);
    // Town voice faded out; wild position past Block 1 -> resume Block 2.
    v.playing.remove(&1);
    d.tick(401, Some(2), Some(Some("music_wilderness")), &v);
    assert_eq!(d.resume("music_wilderness"), 13510656);
    // Back to town at 500: adopted at 575, town resumes at its Block 1 with a fade-in.
    for t in 500..575 {
        assert!(d.tick(t, Some(1), Some(Some("music_town_1")), &v).is_none());
    }
    let c = d.tick(575, Some(1), Some(Some("music_town_1")), &v);
    assert_eq!((c.start.as_deref(), c.offset, c.fade_in), (Some("music_town_1"), 6004506, true));
    assert_eq!(c.stop, vec![("music_wilderness".to_owned(), 2)]);
    d.started(Some(3), town);
    v.playing.insert(3);
    // A level without music: adopted after the debounce, every music voice stops, nothing starts.
    v.playing.remove(&2);
    for t in 600..675 {
        assert!(d.tick(t, Some(9), Some(None), &v).is_none());
    }
    let c = d.tick(675, Some(9), Some(None), &v);
    assert_eq!((c.stop.clone(), c.start.clone()), (vec![("music_town_1".to_owned(), 3)], None));
    v.playing.remove(&3);
    // Level unknown keeps the state.
    assert!(d.tick(700, None, None, &v).is_none());
}

#[test]
fn clear_cancels_pending_and_playing_stingers_before_the_next_area() {
    let v = FakeVoices::default();
    for started in [false, true] {
        let mut d = Director::default();
        d.request_stinger(stinger("den").unwrap(), 100, &v);
        if started {
            assert!(d.tick(100, Some(8), None, &v).stinger.is_some());
            d.stinger_started(Some(7));
        }
        d.clear();
        assert_eq!(d.stinger_active(), None);
        let change = d.tick(101, Some(2), Some(Some("music_desecrated")), &v);
        assert_eq!(change.start.as_deref(), Some("music_desecrated"));
        assert!(change.stinger.is_none());
    }
}

#[test]
fn original_director_stinger_stops_plays_and_returns_at_its_block() {
    let wild = [6914048, 13510656, -1];
    let mut v = FakeVoices::default();
    let mut d = Director::default();
    d.tick(0, Some(3), Some(Some("music_wilderness")), &v);
    d.started(Some(1), wild);
    v.playing.insert(1);
    // Den of Evil cleared at tick 1000: block 1, no delay, duration 300.
    let spec = stinger("den").expect("den stinger");
    assert_eq!((spec.sound, spec.delay, spec.duration, spec.block), (Some("music_quest_den"), 0, 300, 1));
    let c = d.request_stinger(spec, 1000, &v);
    assert_eq!(c.stop, vec![("music_wilderness".to_owned(), 1)]);
    assert_eq!(d.resume("music_wilderness"), 6914048);
    // The stinger starts on the next director tick (delay 0) ...
    let c = d.tick(1000, Some(3), Some(Some("music_wilderness")), &v);
    assert_eq!(c.stinger.as_deref(), Some("music_quest_den"));
    d.stinger_started(Some(2));
    v.playing.insert(2);
    v.playing.remove(&1);
    // ... the level logic waits (even a level change) until the end ...
    for t in 1001..1300 {
        assert!(d.tick(t, Some(4), Some(Some("music_wilderness")), &v).is_none(), "tick {t}");
    }
    // ... then the stinger fades out and the level song returns at Block 1 with a fade-in.
    let c = d.tick(1300, Some(3), Some(Some("music_wilderness")), &v);
    assert_eq!(c.stop, vec![("music_quest_den".to_owned(), 2)]);
    assert_eq!((c.start.as_deref(), c.offset, c.fade_in), (Some("music_wilderness"), 6914048, true));
    assert_eq!(d.stinger_active(), None);
    // Every original call is in the table, codes unique.
    assert_eq!(STINGERS.len(), 15);
    let codes: BTreeSet<u32> = STINGERS.iter().filter_map(|s| s.code).collect();
    assert_eq!(codes.len(), 11);
}

#[test]
fn stream_starts_at_a_file_frame_and_reports_its_position() {
    // Synthetic 16-bit mono WAV ramp (no game data): frame i holds i (scaled).
    let n = 48_000u32;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + n * 2).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&48_000u32.to_le_bytes());
    wav.extend_from_slice(&96_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(n * 2).to_le_bytes());
    for i in 0..n {
        wav.extend_from_slice(&((i % 30000) as i16).to_le_bytes());
    }
    let s = Stream::open_at("ramp.wav", wav, true, 12_345).expect("seek");
    assert_eq!(s.file_frame(0), 12_345);
    assert_eq!(s.file_frame(n as u64 - 12_345), 0, "a loop wraps to the file start");
    let mut m = Mixer::new(48_000, [4, 4]);
    let spec = VoiceSpec { gain: 1.0, pitch_percent: 100, fade_in_ticks: 0, fade_out_ticks: 0, looped: true, loop_start: 0, is_2d: true, bus: None };
    let id = m.start(Source::Stream(Box::new(s)), spec).expect("voice");
    let out = m.pull(480).expect("pull");
    // The first output sample is file frame 12345 (16-bit value 12345 / 32768).
    assert!((out[0] - 12_345.0 / 32768.0).abs() < 1e-3, "first sample {}", out[0]);
    assert_eq!(m.file_position(id), Some(12_345 + 480));
}

/// A FLAC stream started at a song's `Block 1` (seek) gives the same frames as decoding the file from
/// its start up to that frame (town1 HD, 6004506).
#[test]
fn installed_flac_seek_to_block_matches_sequential_decode() {
    let (read, _) = install();
    let bank = Bank::load(&read).unwrap();
    let t = track(&bank, "music_town_1").unwrap();
    let at = t.row.blocks[0];
    assert!(at > 0, "town1 HD Block 1 {:?}", t.row.blocks);
    let bytes = read(&t.row.paths()[0]).unwrap();
    // Sequential: decode every packet up to the block and keep 2000 frames from it.
    let mut d = crate::mix::FileDecoder::open(bytes.clone().into()).unwrap();
    let (mut done, mut want, mut buf) = (0u64, Vec::new(), Vec::new());
    while want.len() < 2000 {
        buf.clear();
        assert!(d.next_into(&mut buf).unwrap(), "file ended before the block");
        for (k, f) in buf.iter().enumerate() {
            let i = done + k as u64;
            if i >= at as u64 && want.len() < 2000 {
                want.push(*f);
            }
        }
        done += buf.len() as u64;
    }
    // Seeked stream, mixed at the file rate (step 1): the first output frames are the block's frames.
    let s = Stream::open_at("town1", bytes, true, at as u64).unwrap();
    assert_eq!(s.file_frame(0), at as u64);
    let mut m = Mixer::new(s.rate, [4, 4]);
    let id = m.start(Source::Stream(Box::new(s)), VoiceSpec { gain: 1.0, pitch_percent: 100, fade_in_ticks: 0, fade_out_ticks: 0, looped: true, loop_start: 0, is_2d: true, bus: None }).unwrap();
    let out = m.pull(2000).unwrap();
    let got: Vec<[f32; 2]> = out.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
    let err = got.iter().zip(&want).map(|(a, b)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs())).fold(0f32, f32::max);
    eprintln!("music town1 seek to Block 1 {at}: max |seek - sequential| {err:e} over 2000 frames");
    assert!(err < 1e-6, "seeked frames differ: {err}");
    assert_eq!(m.file_position(id), Some(at as u64 + 2000));
}

#[test]
fn director_tracks_level_change_during_stinger_and_clear_resets_session_state() {
    let town = [6004506, -1, -1];
    let wild = [6914048, 13510656, -1];
    let mut v = FakeVoices::default();
    let mut d = Director::default();

    // Start in Burial Grounds (level 17) with wilderness music.
    let c0 = d.tick(0, Some(17), Some(Some("music_wilderness")), &v);
    assert_eq!(c0.start.as_deref(), Some("music_wilderness"));
    d.started(Some(1), wild);
    v.playing.insert(1);
    v.pos.insert(1, 500_000);
    d.tick(126, Some(17), Some(Some("music_wilderness")), &v);
    assert_eq!(d.resume("music_wilderness"), 6914048);

    // Blood Raven stinger (delay 475, duration 800) begins at tick 200.
    let spec = stinger("bloodraven").unwrap();
    let _ = d.request_stinger(spec, 200, &v);
    v.playing.remove(&1);
    // Player portals to Rogue Encampment (level 1) at tick 400 while stinger is still active.
    assert!(d.tick(400, Some(1), Some(Some("music_town_1")), &v).is_none());
    // Stinger ends at tick 1000: level 1 has already settled for 600 ticks >= DEBOUNCE_TICKS,
    // so town music starts immediately without briefly restarting wilderness music in town.
    let end = d.tick(1000, Some(1), Some(Some("music_town_1")), &v);
    assert_eq!(end.start.as_deref(), Some("music_town_1"));
    assert_eq!(end.offset, 0);
    d.started(Some(2), town);
    v.playing.insert(2);
    v.pos.insert(2, 100_000);
    d.tick(1126, Some(1), Some(Some("music_town_1")), &v);
    assert_eq!(d.resume("music_town_1"), 6004506);

    // Leaving game back to lobby calls clear(): resume offsets and level debounce reset cleanly.
    assert_eq!(d.clear(), Some(("music_town_1".to_owned(), 2)));
    v.playing.remove(&2);
    assert_eq!(d.resume("music_town_1"), 0);
    assert_eq!(d.resume("music_wilderness"), 0);
    let fresh = d.tick(0, Some(1), Some(Some("music_town_1")), &v);
    assert_eq!((fresh.start.as_deref(), fresh.offset, fresh.fade_in), (Some("music_town_1"), 0, false));
}

#[test]
fn background_mute_and_sound_mute_combine_cleanly() {
    let saved = (sound_muted(), mute_in_background(), window_focused());
    set_sound_muted(false);
    set_mute_in_background(false);
    set_window_focused(true);
    assert!(!effectively_muted());

    set_window_focused(false);
    assert!(!effectively_muted(), "mute_in_background off stays audible unfocused");

    set_mute_in_background(true);
    assert!(effectively_muted(), "mute_in_background on mutes while unfocused");

    set_window_focused(true);
    assert!(!effectively_muted(), "regaining focus restores audio");

    set_sound_muted(true);
    assert!(effectively_muted(), "explicit sound mute always mutes even when focused");

    set_sound_muted(saved.0);
    set_mute_in_background(saved.1);
    set_window_focused(saved.2);
}
