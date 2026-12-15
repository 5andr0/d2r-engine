//! sound CPU tests. Generator controls are outputs of the original generators; the table tests read the installed
//! game (CASC).
use super::*;

/// (n, seed low, seed high, result, next low, next high): group-selection controls.
const LCG_CONTROLS: [(i64, u32, u32, i64, u32, u32); 72] = [
        (0, 0, 0, 0, 0, 0),
        (0, 0, 7, 0, 0, 7),
        (0, 0, 4294967295, 0, 0, 4294967295),
        (0, 1, 0, 0, 1, 0),
        (0, 1, 7, 0, 1, 7),
        (0, 1, 4294967295, 0, 1, 4294967295),
        (0, 123456789, 0, 0, 123456789, 0),
        (0, 123456789, 7, 0, 123456789, 7),
        (0, 123456789, 4294967295, 0, 123456789, 4294967295),
        (0, 4294967295, 0, 0, 4294967295, 0),
        (0, 4294967295, 7, 0, 4294967295, 7),
        (0, 4294967295, 4294967295, 0, 4294967295, 4294967295),
        (1, 0, 0, 0, 0, 0),
        (1, 0, 7, 0, 7, 0),
        (1, 0, 4294967295, 0, 4294967295, 0),
        (1, 1, 0, 0, 1791398085, 0),
        (1, 1, 7, 0, 1791398092, 0),
        (1, 1, 4294967295, 0, 1791398084, 1),
        (1, 123456789, 0, 0, 2638127401, 51492884),
        (1, 123456789, 7, 0, 2638127408, 51492884),
        (1, 123456789, 4294967295, 0, 2638127400, 51492885),
        (1, 4294967295, 0, 0, 2503569211, 1791398084),
        (1, 4294967295, 7, 0, 2503569218, 1791398084),
        (1, 4294967295, 4294967295, 0, 2503569210, 1791398085),
        (3, 0, 0, 0, 0, 0),
        (3, 0, 7, 1, 7, 0),
        (3, 0, 4294967295, 0, 4294967295, 0),
        (3, 1, 0, 0, 1791398085, 0),
        (3, 1, 7, 1, 1791398092, 0),
        (3, 1, 4294967295, 2, 1791398084, 1),
        (3, 123456789, 0, 1, 2638127401, 51492884),
        (3, 123456789, 7, 2, 2638127408, 51492884),
        (3, 123456789, 4294967295, 0, 2638127400, 51492885),
        (3, 4294967295, 0, 1, 2503569211, 1791398084),
        (3, 4294967295, 7, 2, 2503569218, 1791398084),
        (3, 4294967295, 4294967295, 0, 2503569210, 1791398085),
        (4, 0, 0, 0, 0, 0),
        (4, 0, 7, 3, 7, 0),
        (4, 0, 4294967295, 3, 4294967295, 0),
        (4, 1, 0, 1, 1791398085, 0),
        (4, 1, 7, 0, 1791398092, 0),
        (4, 1, 4294967295, 0, 1791398084, 1),
        (4, 123456789, 0, 1, 2638127401, 51492884),
        (4, 123456789, 7, 0, 2638127408, 51492884),
        (4, 123456789, 4294967295, 0, 2638127400, 51492885),
        (4, 4294967295, 0, 3, 2503569211, 1791398084),
        (4, 4294967295, 7, 2, 2503569218, 1791398084),
        (4, 4294967295, 4294967295, 2, 2503569210, 1791398085),
        (20, 0, 0, 0, 0, 0),
        (20, 0, 7, 7, 7, 0),
        (20, 0, 4294967295, 15, 4294967295, 0),
        (20, 1, 0, 5, 1791398085, 0),
        (20, 1, 7, 12, 1791398092, 0),
        (20, 1, 4294967295, 4, 1791398084, 1),
        (20, 123456789, 0, 1, 2638127401, 51492884),
        (20, 123456789, 7, 8, 2638127408, 51492884),
        (20, 123456789, 4294967295, 0, 2638127400, 51492885),
        (20, 4294967295, 0, 11, 2503569211, 1791398084),
        (20, 4294967295, 7, 18, 2503569218, 1791398084),
        (20, 4294967295, 4294967295, 10, 2503569210, 1791398085),
        (55, 0, 0, 0, 0, 0),
        (55, 0, 7, 7, 7, 0),
        (55, 0, 4294967295, 25, 4294967295, 0),
        (55, 1, 0, 15, 1791398085, 0),
        (55, 1, 7, 22, 1791398092, 0),
        (55, 1, 4294967295, 14, 1791398084, 1),
        (55, 123456789, 0, 41, 2638127401, 51492884),
        (55, 123456789, 7, 48, 2638127408, 51492884),
        (55, 123456789, 4294967295, 40, 2638127400, 51492885),
        (55, 4294967295, 0, 11, 2503569211, 1791398084),
        (55, 4294967295, 7, 18, 2503569218, 1791398084),
        (55, 4294967295, 4294967295, 10, 2503569210, 1791398085)
];

#[test]
fn lcg_matches_reference_controls() {
    for (n, lo, hi, res, nlo, nhi) in LCG_CONTROLS {
        let mut g = Lcg { low: lo, high: hi };
        assert_eq!(g.bounded(n), res, "n {n} seed {lo},{hi}");
        assert_eq!((g.low, g.high), (nlo, nhi), "n {n} seed {lo},{hi}");
    }
}

#[test]
fn weighted_generator_matches_audio_reference() {
    // Reproduce the project's weighted generator controls with std::mt19937(seed == 0 ? 1 : seed).
    // For each seed take raw outputs 1, 2, 3, 624, 625 and 1300 (one-based).
    let cases: [(u32, [u32; 3], u32, u32, u32); 4] = [
        (1, [1791095845, 4282876139, 3093770124], 2006116153, 1104314680, 2604647584),
        (0, [1791095845, 4282876139, 3093770124], 2006116153, 1104314680, 2604647584),
        (12345, [3992670690, 3823185381, 1358822685], 2940097750, 3957348375, 2845143676),
        (2638127401, [3399091248, 1878407678, 516082643], 1271149583, 2838512815, 2117284254),
    ];
    for (seed, first, w623, w624, w1299) in cases {
        let mut w = Weighted::new(seed);
        let v: Vec<u32> = (0..1300).map(|_| w.next()).collect();
        assert_eq!(&v[..3], &first, "seed {seed}");
        assert_eq!((v[623], v[624], v[1299]), (w623, w624, w1299), "seed {seed}");
    }
}

#[test]
fn ambient_schedule_matches_audio_reference() {
    // SourceAmbientScheduler with the bounded generator at (160, 0), event_wild_day_1, raw delay 250.
    let want: Vec<(u32, [i64; 2], u32)> = vec![(234, [-478, -78], 175), (409, [633, -8], 230), (639, [-477, 16], 250), (889, [-643, -2], 323), (1212, [-487, -63], 188), (1400, [617, -36], 313)];
    let (mut rng, mut s, mut got) = (Lcg { low: 160, high: 0 }, AmbientSchedule::default(), Vec::new());
    for c in 0..1500u32 {
        if s.due(c, Some("event_wild_day_1"), 250, &mut rng) {
            let p = s.accepted(c, 250, &mut rng);
            got.push((c, p, s.deadline().1));
        }
    }
    assert_eq!(got, want);
    for (_, _, d) in got {
        assert!((167..=333).contains(&d));
    }
}

/// Reader over the installed game (CASC).
fn install() -> impl Fn(&str) -> Result<Vec<u8>, String> {
    let c = d2r_assets::casc::CascSource::locate().unwrap_or_else(|e| panic!("the installed game: {}", e.0));
    let c = std::cell::RefCell::new(c);
    move |rel: &str| c.borrow_mut().read_raw(rel).map_err(|e| e.0)
}

struct Tables {
    bank: Bank,
    skills: Tsv,
    missiles: Tsv,
    levels: Tsv,
    envs: Tsv,
}
fn tables() -> Tables {
    let read = install();
    Tables {
        bank: Bank::load(&read).unwrap(),
        skills: Tsv::parse(&read(SKILLS_TXT).unwrap()),
        missiles: Tsv::parse(&read(MISSILES_TXT).unwrap()),
        levels: Tsv::parse(&read(LEVELS_TXT).unwrap()),
        envs: Tsv::parse(&read(SOUNDENVIRON_TXT).unwrap()),
    }
}

#[test]
fn skill_events_per_skill() {
    let t = tables();
    // skill, stsound, missile, TravelSound, HitSound
    let want = [
        (36, "sorceress_cast_fire", "firebolt", Some("sorceress_firebolt_1"), Some("sorceress_firebolt_impact_1")),
        (39, "sorceress_cast_cold", "icebolt", Some("sorceress_icebolt_1"), Some("impact_cold_1")),
        (44, "sorceress_cast_cold", "frostnova", Some("sorceress_frostnova"), None),
        (45, "sorceress_cast_cold", "iceblast", Some("sorceress_icebolt_1"), Some("sorceress_iceblast_impact_1")),
        (47, "sorceress_cast_fire", "fireball", Some("sorceress_fireball_1"), Some("sorceress_fireball_impact_1")),
    ];
    for (id, st, m, travel, hit) in want {
        let s = skill_sounds(&t.skills, &t.missiles, id).unwrap();
        assert_eq!(s.start.as_deref(), Some(st), "{id}");
        assert_eq!(s.missile.as_deref(), Some(m), "{id}");
        assert_eq!(s.travel.as_deref(), travel, "{id}");
        assert_eq!(s.hit.as_deref(), hit, "{id}");
        assert!(s.unwired.is_empty() && s.start_class.is_empty() && s.start_delay == 0, "{id}: {s:?}");
        for name in [s.start.as_deref(), s.travel.as_deref(), s.hit.as_deref()].into_iter().flatten() {
            let r = t.bank.resolve(name).unwrap();
            assert!(r.chain.len() >= 2, "{name}: every admitted event redirects to an HD row: {r:?}");
        }
    }
    let r = t.bank.resolve("sorceress_firebolt_1").unwrap();
    let row = &t.bank.rows[r.base];
    assert_eq!((row.sound.as_str(), row.index, r.count, row.looped, row.fade_out, row.block1), ("sorceress_firebolt_hd_1", 7320, 3, true, 16, 62000));
    assert!(row.paths()[0].starts_with("data/hd/global/sfx/") && row.paths()[0].ends_with(".flac"), "{:?}", row.paths());
}

#[test]
fn area_events_per_level() {
    let t = tables();
    for (level, name, env, delay, event) in [(1, "Act 1 - Town", 1, 500, "event_town1_day_hd3"), (2, "Act 1 - Wilderness 1", 2, 250, "event_wild_day_1"), (3, "Act 1 - Wilderness 2", 2, 250, "event_wild_day_1")] {
        assert_eq!(level_id_by_name(&t.levels, name), Some(level));
        let a = area_ambience(&t.levels, &t.envs, level, Phase::Day).unwrap();
        assert_eq!((a.env, a.event_delay, a.ambience.as_deref(), a.event.as_deref()), (env, delay, Some("scene_wilderness_day"), Some(event)), "{level}");
        assert_eq!(a.material1, 1, "{level}: soundenviron HD Material 1 (dirt)");
        let bed = &t.bank.rows[t.bank.resolve("scene_wilderness_day").unwrap().base];
        assert!(bed.looped && bed.stream && bed.is_2d && bed.fade_in == 12 && bed.fade_out == 12, "{bed:?}");
    }
}

#[test]
fn channel_gain_chain() {
    let t = tables();
    for (ch, g) in [("sfx/player-skills_hd", 0.264901), ("sfx/combat/impacts_hd", 0.210252), ("sfx/ambient/scene-2d_hd", 0.333754), ("sfx/ambient/event-3d_hd", 0.374627)] {
        let (gain, chain) = t.bank.channel_gain(ch).unwrap();
        assert!((gain - g).abs() < 1e-5, "{ch}: {gain} {chain:?}");
    }
}

#[test]
fn selection_sequence_matches_audio_reference() {
    let t = tables();
    // Project SourceSoundSelection controls. Start once with (low, high) = (160, 0) and use
    // the installed sound bank in the listed order, retaining RNG and variant history across calls.
    // Record the zero-based variant, HD name, pitch percent, volume and post-selection LCG words.
    let want: [(&str, usize, &str, u32, u32, (u32, u32)); 25] = [
        ("impact_cold_1", 1, "impact_cold_hd_2", 98, 232, (1710183396, 1365789370)),
        ("impact_cold_1", 0, "impact_cold_hd_1", 100, 215, (2348662869, 256144995)),
        ("impact_cold_1", 2, "impact_cold_hd_3", 102, 228, (1786027842, 1281469086)),
        ("impact_cold_1", 2, "impact_cold_hd_3", 108, 219, (3829462688, 1146124324)),
        ("impact_cold_1", 0, "impact_cold_hd_1", 94, 241, (4090751210, 668288435)),
        ("impact_cold_1", 1, "impact_cold_hd_2", 93, 205, (2094166804, 371105434)),
        ("sorceress_cast_fire", 1, "sorceress_cast_fire_hd_2", 109, 195, (134357573, 1598818006)),
        ("sorceress_cast_fire", 3, "sorceress_cast_fire_hd_4", 99, 251, (1972174925, 646244789)),
        ("sorceress_cast_fire", 2, "sorceress_cast_fire_hd_3", 108, 162, (19571539, 1269497620)),
        ("sorceress_cast_fire", 1, "sorceress_cast_fire_hd_2", 100, 190, (139580868, 290581301)),
        ("sorceress_firebolt_1", 2, "sorceress_firebolt_hd_3", 98, 169, (1575693289, 182564999)),
        ("sorceress_firebolt_1", 1, "sorceress_firebolt_hd_2", 101, 173, (3996843573, 668857539)),
        ("sorceress_firebolt_impact_1", 1, "sorceress_firebolt_impact_hd2", 114, 142, (258707543, 400598687)),
        ("sorceress_firebolt_impact_1", 5, "sorceress_firebolt_impact_hd6", 120, 184, (1252269320, 224844907)),
        ("sorceress_firebolt_impact_1", 4, "sorceress_firebolt_impact_hd5", 115, 163, (2569648456, 1023124626)),
        ("sorceress_firebolt_impact_1", 5, "sorceress_firebolt_impact_hd6", 124, 199, (487853052, 1231578600)),
        ("event_wild_day_1", 2, "event_wild_day_hd_2", 107, 35, (1766297778, 793360570)),
        ("event_wild_day_1", 8, "event_wild_day_hd_9", 107, 23, (2826327811, 324318887)),
        ("event_wild_day_1", 0, "event_wild_day_hd_5", 99, 18, (189962229, 1028576130)),
        ("event_wild_day_1", 3, "event_wild_day_hd_3", 109, 44, (1978787213, 883762664)),
        ("event_wild_day_1", 11, "event_wild_day_hd_12", 97, 35, (2804483067, 419197412)),
        ("sorceress_frostnova", 3, "sorceress_frostnova_hd4", 100, 221, (482399837, 1454955929)),
        ("sorceress_frostnova", 4, "sorceress_frostnova_hd5", 99, 253, (578606461, 431233860)),
        ("scene_wilderness_day", 0, "wilderness_day_2_hd", 100, 50, (3163075701, 241332339)),
        ("event_town1_day_hd3", 0, "event_town1_day_hd3", 106, 60, (2406550654, 95045539)),
    ];
    let mut s = Selector::new(160, 0);
    for (i, (name, variant, sound, pitch, volume, seed)) in want.into_iter().enumerate() {
        let c = s.select(&t.bank, name).unwrap();
        assert_eq!((c.variant, c.sound.as_str(), c.pitch_percent, c.volume, (s.lcg.low, s.lcg.high)), (variant, sound, pitch, volume, seed), "step {i} {name}");
    }
}


/// Every registered cast (Sorceress and Diablo skills of the viewer bars).
const CAST_SKILLS: [u32; 29] = [36, 38, 39, 40, 42, 43, 44, 45, 47, 48, 49, 50, 53, 54, 55, 57, 58, 59, 60, 62, 64, 188, 193, 194, 195, 196, 197, 198, 199];

/// The missiles a skill's chain names: skills.txt srv/clt missile columns, then each row's explosion,
/// sub-missile and hit sub-missile columns (breadth first, each once).
fn missile_chain(t: &Tables, skill: u32) -> Vec<String> {
    let s = t.skills.rows.iter().find(|r| t.skills.int(r, "*Id") == skill as i64).unwrap();
    let mut todo: std::collections::VecDeque<String> = ["srvmissile", "srvmissilea", "srvmissileb", "srvmissilec", "cltmissile", "cltmissilea", "cltmissileb", "cltmissilec", "cltmissiled"]
        .iter()
        .map(|c| t.skills.get(s, c).to_owned())
        .filter(|m| !m.is_empty())
        .collect();
    let kids = ["ExplosionMissile", "SubMissile1", "SubMissile2", "SubMissile3", "HitSubMissile1", "HitSubMissile2", "HitSubMissile3", "HitSubMissile4", "CltSubMissile1", "CltSubMissile2", "CltSubMissile3", "CltHitSubMissile1", "CltHitSubMissile2", "CltHitSubMissile3", "CltHitSubMissile4"];
    let mut out = Vec::new();
    while let Some(m) = todo.pop_front() {
        if out.contains(&m) {
            continue;
        }
        if let Some(r) = t.missiles.rows.iter().find(|r| t.missiles.get(r, "Missile") == m) {
            todo.extend(kids.iter().map(|c| t.missiles.get(r, c).to_owned()).filter(|x| !x.is_empty()));
        }
        out.push(m);
    }
    out
}

/// Every sound the tables name for the registered casts resolves through sounds.txt to an HD row with a
/// channel gain and an installed file (a name that fails here is silent in the viewer).
#[test]
fn every_cast_sound_resolves_to_an_installed_file() {
    let t = tables();
    let read = install();
    let mut named = 0;
    for id in CAST_SKILLS {
        let s = skill_sounds(&t.skills, &t.missiles, id).unwrap();
        let mut names: Vec<(String, String)> = [("stsound", &s.start), ("dosound", &s.do_sound)].into_iter().filter_map(|(c, v)| v.clone().map(|v| (c.to_string(), v))).collect();
        for m in missile_chain(&t, id) {
            let ms = missile_sounds(&t.missiles, &m).unwrap();
            for (c, v) in [("TravelSound", &ms.travel), ("HitSound", &ms.hit), ("OnDiedSound", &ms.on_died), ("ProgSound", &ms.prog)] {
                if let Some(v) = v {
                    names.push((format!("{m}.{c}"), v.clone()));
                }
            }
        }
        for (col, name) in &names {
            let r = t.bank.resolve(name).unwrap_or_else(|e| panic!("{id} {col} {name}: {e}"));
            let row = &t.bank.rows[r.base];
            let (g, _) = t.bank.channel_gain(&row.channel).unwrap_or_else(|e| panic!("{id} {col} {name} -> {}: {e}", row.sound));
            assert!(g > 0.0, "{id} {col} {name}: channel {} gain {g}", row.channel);
            assert!(row.paths().iter().any(|p| read(p).is_ok()), "{id} {col} {name} -> {}: no installed file {:?}", row.sound, row.paths());
            eprintln!("cast sound {id} {} | {col} | {name} -> {} | channel {} gain {g:.4} | loop {} fade out {}", s.skill_name, r.chain.join(" -> "), row.channel, row.looped as u8, row.fade_out);
            named += 1;
        }
    }
    assert!(named >= 40, "{named}");
    // The user's two reports: Frozen Orb flight = its bolts' TravelSound; DiabFire = its ring missile's loop.
    assert_eq!(missile_sounds(&t.missiles, "frozenorb").unwrap().travel, None);
    assert_eq!(missile_sounds(&t.missiles, "frozenorbbolt").unwrap().travel.as_deref(), Some("sorceress_glacialspike_1"));
    assert_eq!(missile_sounds(&t.missiles, "frozenorbnova").unwrap().travel, None);
    let d = skill_sounds(&t.skills, &t.missiles, 195).unwrap();
    assert_eq!((d.start.as_deref(), d.missile.as_deref(), d.travel.as_deref()), (Some("diablo_fire_cast"), Some("diabfire"), Some("diablo_firecircle")));
    assert_eq!(missile_sounds(&t.missiles, "diabfire").unwrap().range_frames, Some(50));
    assert_eq!(skill_sounds(&t.skills, &t.missiles, 40).unwrap().do_sound.as_deref(), Some("sorceress_frozenarmor"));
    // druid prgsound: client start function 15 rows carry their prgsound (Arctic Blast 230).
    assert_eq!(skill_sounds(&t.skills, &t.missiles, 230).unwrap().client_start_sound.as_deref(), Some("druid_windcast"));
    assert!(t.bank.resolve("druid_windcast").is_ok(), "druid_windcast is a sounds.txt row");
    let fs = missile_sounds(&t.missiles, "firesmall").unwrap();
    assert_eq!((fs.range_frames, fs.range_cell.as_str()), (Some(90), "90 +  (lvl *  25)"));
}

/// The HD missile and caster overlay definitions add no skill sound of their own, except the Frozen Orb
/// shatter row `frozenorbexplode` (not created by the orb's chain); overlay.txt has no sound column.
#[test]
fn hd_definitions_add_no_cast_sound_but_the_orb_shatter() {
    let t = tables();
    let read = install();
    fn audio_ids(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(o) => {
                if o.get("type").and_then(|t| t.as_str()) == Some("AudioEmitterComponent") {
                    out.push(o.get("audioId").and_then(|a| a.as_str()).unwrap_or("").to_owned());
                }
                o.values().for_each(|x| audio_ids(x, out));
            }
            serde_json::Value::Array(a) => a.iter().for_each(|x| audio_ids(x, out)),
            _ => {}
        }
    }
    let index: serde_json::Value = serde_json::from_slice(&read("data/hd/missiles/missiles.json").unwrap()).unwrap();
    let mut missiles: Vec<String> = CAST_SKILLS.iter().flat_map(|&id| missile_chain(&t, id)).collect();
    missiles.push("frozenorbexplode".into());
    let mut found = Vec::new();
    for m in &missiles {
        let Some(hd) = index[m.as_str()].as_str() else { continue };
        let Ok(b) = read(&format!("data/hd/missiles/{hd}.json")) else { continue };
        let mut ids = Vec::new();
        audio_ids(&serde_json::from_slice(&b).unwrap(), &mut ids);
        found.extend(ids.into_iter().map(|a| (m.clone(), a)));
    }
    for id in CAST_SKILLS {
        let s = t.skills.rows.iter().find(|r| t.skills.int(r, "*Id") == id as i64).unwrap();
        for c in ["castoverlay", "cltoverlaya", "cltoverlayb"] {
            let o = t.skills.get(s, c);
            if let (false, Ok(b)) = (o.is_empty(), read(&format!("data/hd/overlays/sorceress/{}.json", o.to_ascii_lowercase()))) {
                let mut ids = Vec::new();
                audio_ids(&serde_json::from_slice(&b).unwrap(), &mut ids);
                found.extend(ids.into_iter().map(|a| (o.to_owned(), a)));
            }
        }
    }
    assert_eq!(found, vec![("frozenorbexplode".to_string(), "sorceress_ice_orb_explode_hd_3".to_string())]);
    let overlay = Tsv::parse(&read("data/global/excel/overlay.txt").unwrap());
    assert!(!overlay.rows.is_empty() && !overlay.has("Sound") && !overlay.has("sound"));
}

/// The Hell Bovine's monsounds.txt row (wiki Monsters/Hell Bovine animation and
/// sound180: attack moo_attack_1 100 %, weapon weapon_2hs_small_1 vol 190 delay 6, hit moo_hit_1
/// delay 2, death moo_death_1 delay 1, footstep medium_walk_dirt_1, neutral moo_neutral_1 150) and
/// every name it and its HD death timeline (bodyfall_heavy_hd2) use resolves to an installed file.
#[test]
fn hell_bovine_sound_row_and_files() {
    let t = tables();
    let read = install();
    let monstats = Tsv::parse(&read(MONSTATS_TXT).unwrap());
    let monsounds = Tsv::parse(&read(MONSOUNDS_TXT).unwrap());
    let s = monster_sounds(&monstats, &monsounds, "hellbovine").unwrap();
    eprintln!("hellbovine: {s:?}");
    assert_eq!(s.monsound, "hellbovine");
    assert_eq!(s.attack, [Some("moo_attack_1".into()), Some("moo_attack_1".into())]);
    assert_eq!((s.attack_delay, s.attack_prob), ([0, 0], [100, 100]));
    assert_eq!(s.weapon, [Some("weapon_2hs_small_1".into()), Some("weapon_2hs_small_1".into())]);
    assert_eq!((s.weapon_delay, s.weapon_volume), ([6, 6], [190, 190]));
    assert_eq!((s.hit.as_deref(), s.hit_delay, s.death.as_deref(), s.death_delay), (Some("moo_hit_1"), 2, Some("moo_death_1"), 1));
    assert_eq!((s.footstep.as_deref(), s.fs_prob, s.neutral.as_deref(), s.neutral_time), (Some("medium_walk_dirt_1"), 100, Some("moo_neutral_1"), 150));
    assert_eq!(s.skill, [None, None, None, None]);
    // Hydra heads (sound hydra): summoned monsters, monsounds row `hydra` for all three species.
    for head in ["hydra1", "hydra2", "hydra3"] {
        let h = monster_sounds(&monstats, &monsounds, head).unwrap();
        eprintln!("{head}: {h:?}");
        assert_eq!((h.monsound.as_str(), h.death.as_deref(), h.death_delay), ("hydra", Some("hydra_death_1"), 1));
        assert_eq!(h.skill, [None, Some("hydra_appear_1".into()), None, None]);
        assert_eq!((&h.attack, &h.weapon), (&[None, None], &[None, None]));
        assert!(h.unwired.iter().any(|(c, v)| c == "Init" && v == "object_fire_loop_brazier"), "{:?}", h.unwired);
        for name in ["hydra_appear_1", "hydra_death_1"] {
            let r = t.bank.resolve(name).unwrap_or_else(|e| panic!("{name}: {e}"));
            let row = &t.bank.rows[r.base];
            assert!(row.paths().iter().any(|p| read(p).is_ok()), "{name} -> {}", row.sound);
            eprintln!("hydra sound {name} -> {} channel {} falloff {} 2d {} loop {}", r.chain.join(" -> "), row.channel, row.falloff, row.is_2d, row.looped);
        }
    }
    let settings: serde_json::Value = serde_json::from_slice(&read(SOUNDSETTINGS_HD).unwrap()).unwrap();
    let f = Falloffs::from_settings(&settings).unwrap();
    eprintln!("falloffs {f:?}");
    assert_eq!((f.rolloff, f.listener, f.min_for(1)), (8.0, [0.0, 280.0, 0.0], Some(450.0)));
    let mut names: Vec<String> = [&s.attack[0], &s.weapon[0], &s.hit, &s.death, &s.footstep, &s.neutral].into_iter().flatten().cloned().collect();
    names.push("bodyfall_heavy_hd2".into());
    for name in names {
        let r = t.bank.resolve(&name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let row = &t.bank.rows[r.base];
        let (g, _) = t.bank.channel_gain(&row.channel).unwrap();
        assert!(g > 0.0 && row.paths().iter().any(|p| read(p).is_ok()), "{name} -> {}", row.sound);
        assert!(!row.is_2d && f.min_for(row.falloff).is_some(), "{name} -> {}: 3D row with a falloff class", row.sound);
        eprintln!("hellbovine sound {name} -> {} channel {} gain {g:.4} falloff {} spread {} tracking {}", r.chain.join(" -> "), row.channel, row.falloff, row.spread, row.tracking as u8);
    }
}

/// Unit voice gains. At the player: full level, equal sides. Screen right (game +x,
/// -y sub-tiles) is louder right; far away is attenuated by the inverse-distance law. gain: the gain distance
/// is measured from the player, without the listener offset (cleanup STATIC).
#[test]
fn unit_voice_matrix_position_and_falloff() {
    let f = Falloffs { minimum: vec![200.0, 450.0], rolloff: 8.0, listener: [0.0, 280.0, 0.0], max_audible_distance: 2500.0, hd_emitter_fade_in_ticks: 50, hd_emitter_fade_out_ticks: 13 };
    let p = [1000.0, 0.0, 1000.0];
    let (m, rel, g) = voice_matrix_hd(p, p, &f, 1, 90, 1).unwrap();
    assert_eq!((rel, g), ([0.0, 0.0, 0.0], 1.0));
    assert!((m[0] - m[1]).abs() < 1e-6 && m[0] > 0.6, "{m:?}");
    // 10 sub-tiles screen right: +10 sub-tiles x, -10 y -> 320 px right.
    let (m, rel, g) = voice_matrix_hd([1020.0, 0.0, 980.0], p, &f, 1, 90, 1).unwrap();
    assert_eq!(rel, [320.0, 0.0, 0.0]);
    assert!(m[1] > m[0], "{m:?}");
    assert_eq!(g, 1.0, "320 px from the player is inside the 450 px minimum");
    // offset distance 425 px and player distance 320 px are both inside the minimum: the retained mode-2 matrix is
    // unscaled (right 0.870, left 0.338 at this direction).
    assert!((m[1] - 0.8698).abs() < 1e-3 && (m[0] - 0.3376).abs() < 1e-3, "{m:?}");
    // +50 sub-tiles x and y: 800 px down-screen; d = 800 -> 450 / (450 + 350 * 8).
    let (m2, rel, g) = voice_matrix_hd([1100.0, 0.0, 1100.0], p, &f, 1, 90, 2).unwrap();
    assert_eq!(rel, [0.0, 800.0, 0.0]);
    assert!((g - 450.0 / (450.0 + 350.0 * 8.0)).abs() < 1e-6, "{g}");
    let (m_up, rel_up, g_up) = voice_matrix_hd([900.0, 0.0, 900.0], p, &f, 1, 90, 2).unwrap();
    assert_eq!(rel_up, [0.0, -800.0, 0.0]);
    assert_eq!(g_up, g, "up and down the screen at the same distance attenuate the same");
    assert!(m2.iter().chain(m_up.iter()).all(|v| *v <= g * 1.5 + 1e-6), "matrix scaled by the player-distance gain: {m2:?} {m_up:?}");
    // gain fire case (Falloff 6 = 300 px): 192 px beside the player plays at full row gain (was 0.49).
    let f6 = Falloffs { minimum: vec![200.0, 450.0, 500.0, 750.0, 1000.0, 150.0, 300.0], rolloff: 8.0, listener: [0.0, 280.0, 0.0], max_audible_distance: 2500.0, hd_emitter_fade_in_ticks: 50, hd_emitter_fade_out_ticks: 13 };
    let (_, rel, g) = voice_matrix_hd([1012.0, 0.0, 988.0], p, &f6, 6, 60, 2).unwrap();
    assert_eq!(rel, [192.0, 0.0, 0.0]);
    assert_eq!(g, 1.0);
    assert!(voice_matrix_hd(p, [-4.0, 0.0, 0.0], &f, 1, 90, 1).is_err());
    assert!(voice_matrix_hd(p, p, &f, 9, 90, 1).is_err());
}

/// sound: the impact / player voice ids name installed sounds.txt rows, and the table hit classes pick them (Hell
/// Bovine melee: blade swing; Charged Bolt: lightning; Blaze: fire; Fire Bolt: none).
#[test]
fn impact_and_player_voice_ids() {
    assert_eq!(impact_sounds(3, false), [Some(341), None]);
    assert_eq!(impact_sounds(0x40, false), [None, Some(368)]);
    assert_eq!(impact_sounds(0x43, false), [Some(341), Some(372)]);
    assert_eq!(impact_sounds(0x33, true), [Some(341), None]);
    assert_eq!(impact_sounds(0x30, true), [None, Some(359)]);
    assert_eq!(impact_sounds(0, false), [None, None]);
    assert!(!impact_voice_allowed(0xa3) && impact_voice_allowed(0x43));
    let t = tables();
    let read = install();
    let name = |id: u32| t.bank.row_indexed(id).map(|r| r.sound.clone()).unwrap_or_default();
    for (id, want) in [(321, "impact_punch_1"), (341, "impact_blade_swing_1"), (335, "impact_blade_thrust_1"), (329, "impact_blunt_1"), (347, "impact_arrow_1"), (325, "impact_claw_1"), (353, "impact_fire_1"), (356, "impact_fire_layer_1"), (359, "impact_cold_1"), (362, "impact_cold_layer_1"), (368, "impact_lightning_1"), (372, "impact_lightning_layer_1"), (376, "impact_poison_1"), (379, "impact_double_1"), (382, "impact_stun_1"), (391, "impact_goo_1"), (395, "impact_bash"), (2390, "paladin_thorns_hit")] {
        assert_eq!(name(id), want, "{id}");
    }
    let [(h, hd), (d, dd)] = player_voice(1).unwrap();
    assert_eq!((name(h).as_str(), hd, name(d).as_str(), dd), ("sorceress_hit_1", 2, "sorceress_death_1", 1));
    let monstats = Tsv::parse(&read(MONSTATS_TXT).unwrap());
    let monstats2 = Tsv::parse(&read(MONSTATS2_TXT).unwrap());
    assert_eq!(monster_hit_class(&monstats, &monstats2, "hellbovine").unwrap(), 3);
    for (k, c) in [("Telekinesis", Some(109)), ("Static Field", Some(0)), ("No Such Skill", None)] {
        assert_eq!(skill_hit_class(&t.skills, k), c, "{k}");
    }
    assert_eq!(impact_sounds(109, false), [None, Some(382)], "Telekinesis 0x6D: no weapon class, stun layer");
    for (m, c) in [("chargedbolt", 64), ("blaze", 32), ("frostnova", 48), ("firebolt", 0)] {
        assert_eq!(missile_sounds(&t.missiles, m).unwrap().hit_class, c, "{m}");
    }
    eprintln!("impact ids: hellbovine melee -> {}, chargedbolt -> {:?}", name(341), impact_sounds(64, false).map(|i| i.map(name)));
}

/// Classic GetHitClass element nibble (root 16:55): Blizzard shards (missile class 0, cold) take the
/// same impact as Frost Nova (0x30); the skills' elements, the cold state onsound and the Normal cold
/// divisor from the installed tables.
#[test]
fn element_hit_class_and_cold_state() {
    assert_eq!(element_hit_class(0, Some("cold")), 0x3d);
    assert_eq!(element_hit_class(48, Some("cold")), 48, "Frost Nova: element already set");
    assert_eq!(element_hit_class(109, Some("ltng")), 109, "Telekinesis 0x6D kept");
    assert_eq!(element_hit_class(0, None), 0xd);
    assert_eq!(element_hit_class(3, Some("fire")), 0x23);
    assert_eq!(impact_sounds(element_hit_class(0, Some("cold")), false), impact_sounds(48, false), "Blizzard shard = Frost Nova impact");
    assert_eq!(impact_sounds(0x3d, false), [None, Some(359)]);
    assert_eq!(impact_sounds(0xd, false), [None, None]);
    let t = tables();
    let read = install();
    let el = |k: &str| skill_element(&t.skills, k).map(|e| (e.etype, e.damage, e.len_frames));
    assert_eq!(el("Blizzard"), Some(("cold".into(), true, 100)));
    assert_eq!(el("Frost Nova"), Some(("cold".into(), true, 200)));
    assert_eq!(el("Ice Bolt"), Some(("cold".into(), true, 150)));
    assert_eq!(el("Glacial Spike"), Some(("cold".into(), true, 0)));
    assert_eq!(el("Fire Bolt"), Some(("fire".into(), true, 0)));
    assert_eq!(el("Static Field"), Some(("ltng".into(), false, 0)), "Static Field: no EMin/EMax, but its damage is built as lightning");
    assert_eq!(element_hit_class(0, Some("ltng")), 0x4d, "Static Field full class 0x4D");
    assert_eq!(impact_sounds(0x4d, false), [None, Some(368)], "Static Field -> impact_lightning_1");
    assert_eq!(el("Teleport"), None);
    let states = Tsv::parse(&read(STATES_TXT).unwrap());
    assert_eq!(state_on_sound(&states, "cold").as_deref(), Some("impact_bluemotize_1"));
    assert_eq!(state_on_sound(&states, "freeze").as_deref(), Some("impact_bluemotize_1"));
    let diff = Tsv::parse(&read(DIFFICULTYLEVELS_TXT).unwrap());
    assert_eq!(monster_cold_divisor(&diff, "Normal"), Some(1));
    assert_eq!(monster_cold_divisor(&diff, "Hell"), Some(4));
}

/// Random variants (root 16:55 item 2): a group of N > 1 variants plays more than one of them over
/// 50 triggers, and a zero-weight group of 3+ never repeats one variant three times in a row
/// (history of two, SOURCE selector).
#[test]
fn variants_vary_over_50_triggers() {
    let t = tables();
    let mut s = Selector::new(1141, 0);
    for (name, n) in [("impact_cold_1", 3), ("sorceress_blizzard_impact_1", 12), ("impact_bluemotize_1", 3), ("moo_hit_1", 4), ("sorceress_frostnova", 5)] {
        let picks: Vec<usize> = (0..50).map(|_| s.select(&t.bank, name).unwrap()).inspect(|c| assert_eq!(c.count, n, "{name} group size")).map(|c| c.variant).collect();
        let distinct: std::collections::BTreeSet<usize> = picks.iter().copied().collect();
        assert!(distinct.len() > 1, "{name}: one variant only {picks:?}");
        if name != "sorceress_frostnova" {
            assert!(picks.windows(3).all(|w| !(w[0] == w[1] && w[1] == w[2])), "{name}: three in a row {picks:?}");
        }
        eprintln!("variants {name}: {} of {n} used over 50: {picks:?}", distinct.len());
    }
}

/// Classic footstep ids (sound GAPS-1620): base + class offset + run 24, for the three class bases.
#[test]
fn classic_step_ids() {
    assert_eq!(classic_step(0xaa0, 1, true), 2744); // light_run_dirt_1
    assert_eq!(classic_step(0xaa0, 0, false), 2720); // light_walk_dirt_1
    assert_eq!(classic_step(0xad0, 1, false), 2768); // medium_walk_dirt_1
    assert_eq!(classic_step(0xad0, 6, true), 2768 + 20 + 24); // medium_run_wood_1
    assert_eq!(classic_step(0xb00, 5, false), 2816 + 16); // heavy_walk_snow_1
    assert_eq!(classic_step(1234, 3, true), 1234); // other bases as they are
    let t = tables();
    for (id, name) in [(2744, "light_run_dirt_1"), (2792, "medium_run_dirt_1"), (2832, "heavy_walk_snow_1"), (2812, "medium_run_wood_1")] {
        assert_eq!(t.bank.row_indexed(id).map(|r| r.sound.as_str()), Some(name), "{id}");
    }
}

/// A missile that ends at its Range (no contact): the client runs the hit dispatcher there only when the
/// row sets `AlwaysExplode` (EMULATED client rule, wiki Technical/Missile collision "Client side").
/// Over every registered cast chain, a row with a `HitSound` either has AlwaysExplode 0 (its Range end is
/// silent, the viewer plays nothing there) or creates a hit sub-missile, whose start plays the row's
/// HitSound (the viewer's created-unit route). Installed 3.3 tables: only blizzard1 and blizzard4 (in the chains) are of the second kind.
#[test]
fn range_end_hit_sound_rows() {
    let t = tables();
    let mut rows: Vec<String> = CAST_SKILLS.iter().flat_map(|&id| missile_chain(&t, id)).collect();
    rows.sort();
    rows.dedup();
    let mut explode_at_range = Vec::new();
    for m in &rows {
        let ms = missile_sounds(&t.missiles, m).unwrap();
        let Some(hit) = ms.hit else { continue };
        let r = t.missiles.rows.iter().find(|r| t.missiles.get(r, "Missile") == m).unwrap();
        let always = t.missiles.int(r, "AlwaysExplode") == 1;
        let created: Vec<&str> = MISSILE_HIT_COLUMNS.iter().map(|c| t.missiles.get(r, c)).filter(|x| !x.is_empty()).collect();
        eprintln!("range end {m}: HitSound {hit} AlwaysExplode {} hit-created {created:?} -> {}", always as u8, if always { "dispatcher at the Range: HitSound with the created units" } else { "no dispatcher at the Range: silent" });
        if always {
            assert!(!created.is_empty(), "{m}: AlwaysExplode with a HitSound but no hit-created missile (the viewer has no route for it)");
            explode_at_range.push(m.clone());
        }
    }
    assert_eq!(explode_at_range, ["blizzard1", "blizzard4"]);
}

/// The sound columns whose client trigger is not decoded (skills.txt `tgtsound`, `prgsound`, `dosound a`,
/// `dosound b`; missiles.txt `OnDiedSound`, `ProgSound` outside the pCltDoFunc 9 meteorcenter handler) are empty
/// for every registered cast and its whole missile chain (installed 3.3 tables): nothing there is left unplayed.
/// Meteor (56) is checked too (its meteorcenter `ProgSound` is the one the viewer plays).
#[test]
fn undecoded_sound_columns_unset_for_registered_casts() {
    let t = tables();
    let mut set = Vec::new();
    for id in CAST_SKILLS.iter().copied().chain([56]) {
        let s = t.skills.rows.iter().find(|r| t.skills.int(r, "*Id") == id as i64).unwrap();
        for c in ["tgtsound", "prgsound", "dosound a", "dosound b"] {
            if t.skills.has(c) && !t.skills.get(s, c).is_empty() {
                set.push(format!("{id} {c} {}", t.skills.get(s, c)));
            }
        }
        for m in missile_chain(&t, id) {
            let ms = missile_sounds(&t.missiles, &m).unwrap();
            if let Some(v) = &ms.on_died {
                set.push(format!("{id} {m} OnDiedSound {v}"));
            }
            if let Some(v) = &ms.prog {
                set.push(format!("{id} {m} ProgSound {v} pCltDoFunc {}", ms.clt_do_func));
            }
        }
    }
    eprintln!("undecoded sound columns set for the registered casts: {set:?}");
    assert_eq!(set, ["56 meteorcenter ProgSound sorceress_meteor_impact pCltDoFunc 9"]);
}

/// The installed Wilderness environment (soundenviron.txt Index 2) as the game's reverb producer converts it.
#[test]
fn verb_eax_descriptors_wilderness() {
    let t = tables();
    let (sfx, vox) = eax_reverb(&t.envs, 2).unwrap();
    assert_eq!(sfx, EaxReverb { environ: 17, room: -1650, room_hf: -950, decay_time: 0.25, decay_hf: 0.7, reflect: -700, reflect_delay: 0.175, reverb: -1434, rev_delay: 0.1 });
    assert_eq!(vox, EaxReverb { environ: 17, room: -2000, room_hf: -750, decay_time: 1.0, decay_hf: 0.45, reflect: -1000, reflect_delay: 0.175, reverb: -1200, rev_delay: 0.1 });
    // every environment has both descriptors
    for r in &t.envs.rows {
        let i = t.envs.int(r, "Index");
        assert!(eax_reverb(&t.envs, i).is_ok(), "env {i}");
    }
}

#[test]
fn verb_eax2_ranges_and_reverb_routing() {
    assert_eq!(eax2_environment_name(17), Some("mountains"));
    assert_eq!(eax2_environment_name(25), Some("psychotic"));
    assert_eq!(eax2_environment_name(26), None);
    assert_eq!(eax2_environment_name(-1), None);
    let t = tables();
    // installed soundenviron.txt: every descriptor lies inside the EAX 2.0 ranges except decay 0 (three rows) and the
    // empty EAX fields of the inheriting row 75 (read as 0)
    let mut outside = Vec::new();
    for r in &t.envs.rows {
        let i = t.envs.int(r, "Index");
        let (sfx, vox) = eax_reverb(&t.envs, i).unwrap();
        for (p, d) in [("SFX", sfx), ("VOX", vox)] {
            let o = d.out_of_range();
            if !o.is_empty() {
                outside.push((i, p, o));
            }
            assert!(eax2_environment_name(d.environ).is_some(), "env {i} {p} Environ {}", d.environ);
        }
    }
    let decay = vec!["DecayTime", "DecayHFRatio"];
    let want: Vec<(i64, &str, Vec<&str>)> = [14, 35, 72, 75].iter().flat_map(|&i| [(i, "SFX", decay.clone()), (i, "VOX", decay.clone())]).collect();
    assert_eq!(outside, want);
    // ESOUNDENVIRON_DISABLE_REVERB (72) and GUILD (35): room level at the floor; wilderness (2) audible
    let handle = |i: i64| t.envs.rows.iter().find(|r| t.envs.int(r, "Index") == i).map(|r| t.envs.get(r, "Handle").to_owned()).unwrap();
    assert_eq!(handle(72), "ESOUNDENVIRON_DISABLE_REVERB");
    for i in [35, 72] {
        let (sfx, vox) = eax_reverb(&t.envs, i).unwrap();
        assert!(sfx.wet_silent() && vox.wet_silent(), "env {i}");
    }
    let (sfx, vox) = eax_reverb(&t.envs, 2).unwrap();
    assert!(!sfx.wet_silent() && !vox.wet_silent());
    // HD channel routing: one reverb per chain, none for music and UI
    assert_eq!(t.bank.reverb_chain("vo/eax/dialog_hd").unwrap(), ["vo/eax"]);
    assert_eq!(t.bank.reverb_chain("sfx/monster_hd").unwrap(), ["sfx/eax"]);
    assert!(t.bank.reverb_chain("sfx/cursor-ui_hd").unwrap().is_empty());
    assert!(t.bank.reverb_chain("music").unwrap().is_empty());
    assert!(t.bank.reverb_chain("cinematics").unwrap().is_empty());
    // every sounds.txt row reaches at most one reverb node
    for row in &t.bank.rows {
        if row.channel.is_empty() {
            continue;
        }
        if let Ok(c) = t.bank.reverb_chain(&row.channel) {
            assert!(c.len() <= 1, "{} -> {} {c:?}", row.sound, row.channel);
        }
    }
}

/// `Falloffs::from_settings` parses `maxaudibledistance` and `hd-emitter-fade-in/out-seconds`,
/// `within_audible_distance_hd` enforces the 3.5x falloff rejection (no `maxaudibledistance` cap), `Selector::select_no_random`
/// deterministically selects variant 0, and `area_ambience_override` inherits base fields on `InheritEnvrionment`.
#[test]
fn falloffs_settings_and_inherit_env() {
    let t = tables();
    let read = install();
    let v: serde_json::Value = serde_json::from_slice(&read(SOUNDSETTINGS_HD).unwrap()).unwrap();
    let f = Falloffs::from_settings(&v).unwrap();
    assert!((f.max_audible_distance - 2500.0).abs() < 1e-3, "maxaudibledistance={}", f.max_audible_distance);
    assert_eq!(f.hd_emitter_fade_in_ticks, 50, "2.0s * 25 Hz");
    assert_eq!(f.hd_emitter_fade_out_ticks, 13, "round(0.5s * 25 Hz)");
    // Falloff 6 (waypoint fire): mindistance = 300 -> 3.5x = 1050 px
    let p = [1000.0, 0.0, 1000.0];
    assert!(within_audible_distance_hd(p, p, &f, 6).unwrap());
    // +30 sub-tiles screen right (+60 HD x, -60 HD z) = 960 px <= 1050 px -> in range
    assert!(within_audible_distance_hd([1060.0, 0.0, 940.0], p, &f, 6).unwrap());
    // +40 sub-tiles screen right (+80 HD x, -80 HD z) = 1280 px > 1050 px -> rejected
    assert!(!within_audible_distance_hd([1080.0, 0.0, 920.0], p, &f, 6).unwrap());
    // Falloff 4 (mindistance 1000 -> 3.5x = 3500 px) is not capped by maxaudibledistance 2500 px (approval-fixes
    // 1211, source predicate): +90 sub-tiles right (+180 HD x, -180 HD z) = 2880 px -> in range.
    assert!(within_audible_distance_hd([1180.0, 0.0, 820.0], p, &f, 4).unwrap());
    // select_no_random always picks variant 0
    let mut sel = Selector::new(1141, 0);
    for _ in 0..8 {
        let c = sel.select_no_random(&t.bank, "cursor_pass").unwrap();
        assert_eq!(c.variant, 0);
    }
    // InheritEnvrionment (ESOUNDENVIRON_INHERIT_DESECRATED) overlays its own non-empty ambience/event while
    // inheriting empty fields (such as material1) from Act I Rogue Encampment's base environment instead of erroring.
    let base = area_ambience(&t.levels, &t.envs, 1, Phase::Day).unwrap();
    let tz = area_ambience_override(&t.levels, &t.envs, 1, Some("ESOUNDENVIRON_INHERIT_DESECRATED"), Phase::Day).unwrap();
    assert_eq!(tz.ambience.as_deref(), Some("scene_mesa"));
    assert_eq!(tz.event.as_deref(), Some("event_catacombs_hd_5"));
    assert_eq!(tz.material1, base.material1);
}

/// approval-fixes 1211 (follow the source rule): the rejection distance of every 3D source is
/// 3.5 x its installed `Falloff` class minimum, without the soundsettings.json `maxaudibledistance` cap (2500 px).
/// The Lut Gholein sea emitters (`sea_noise_hd`, Falloff 3, mindistance 750) are heard to 2625 px: in range at
/// 2624 px (82 sub-tiles screen right), rejected at 2688 px (84 sub-tiles); before, the cap cut them at 2500 px.
#[test]
fn rejection_is_three_and_a_half_minima_without_the_audible_cap() {
    let t = tables();
    let read = install();
    let v: serde_json::Value = serde_json::from_slice(&read(SOUNDSETTINGS_HD).unwrap()).unwrap();
    let f = Falloffs::from_settings(&v).unwrap();
    assert!((f.max_audible_distance - 2500.0).abs() < 1e-3, "installed maxaudibledistance {}", f.max_audible_distance);
    for (class, min) in f.minimum.iter().enumerate() {
        assert_eq!(f.reject_distance(class as i64), Some(min * 3.5), "class {class}");
    }
    assert_eq!(f.reject_distance(3), Some(2625.0), "Falloff 3: 3.5 x 750");
    assert_eq!(f.reject_distance(4), Some(3500.0), "Falloff 4: 3.5 x 1000, above maxaudibledistance");
    let sea = t.bank.resolve("sea_noise_hd").unwrap();
    let row = &t.bank.rows[sea.base];
    assert_eq!((row.falloff, row.is_2d), (3, false), "sea_noise_hd row");
    let p = [1000.0, 0.0, 1000.0];
    let right = |subtiles: f32| [p[0] + 2.0 * subtiles, 0.0, p[2] - 2.0 * subtiles];
    assert_eq!(relative_plane_hd(right(82.0), p).unwrap(), [2624.0, 0.0, 0.0]);
    assert!(within_audible_distance_hd(right(78.0), p, &f, row.falloff).unwrap(), "2496 px: in range");
    assert!(within_audible_distance_hd(right(80.0), p, &f, row.falloff).unwrap(), "2560 px: beyond the old 2500 px cap, in range");
    assert!(within_audible_distance_hd(right(82.0), p, &f, row.falloff).unwrap(), "2624 px <= 2625 px: in range");
    assert!(!within_audible_distance_hd(right(84.0), p, &f, row.falloff).unwrap(), "2688 px > 2625 px: rejected");
}

/// duration ( Act II crickets): the installed looping ambient event rows carry a sounds.txt `Duration`, which
/// the mixer now applies (`Mixer::set_duration`). Without it these loops never ended and stacked per scheduled event.
#[test]
fn duration_looping_cricket_and_frog_events_have_a_duration() {
    let t = tables();
    for (name, duration) in [("event_town_2_day_hd_1", 50), ("event_wild_night_hd_1", 150), ("event_town_3_night_hd_1", 50), ("event_town_3_night_hd_3", 100)] {
        let row = &t.bank.rows[t.bank.resolve(name).unwrap().base];
        assert!(row.looped, "{name}: Loop 1");
        assert_eq!(row.duration, duration, "{name}: Duration");
        assert!(row.channel.starts_with("sfx/ambient/"), "{name}: {}", row.channel);
    }
    // Every looping row with a Duration is an ambient event (no gameplay loop is cut by this rule).
    let looped: Vec<&str> = t.bank.rows.iter().filter(|r| r.looped && r.duration > 0).map(|r| r.sound.as_str()).collect();
    assert!(looped.len() >= 7, "{looped:?}");
    assert!(t.bank.rows.iter().filter(|r| r.looped && r.duration > 0).all(|r| r.channel.starts_with("sfx/ambient/event-3d")), "{looped:?}");
    // A bed without a Duration keeps looping.
    let bed = &t.bank.rows[t.bank.resolve("scene_desert_day").unwrap().base];
    assert!(bed.looped && bed.duration == 0, "{bed:?}");
}

#[test]
fn voice_matrix_relative_handles_listener_offset_singularity_and_bounds() {
    let f = Falloffs {
        minimum: vec![300.0, 450.0],
        rolloff: 8.0,
        listener: [0.0, 280.0, 0.0],
        max_audible_distance: 2500.0,
        hd_emitter_fade_in_ticks: 50,
        hd_emitter_fade_out_ticks: 13,
    };
    // Emitter sitting directly at the listener camera offset [0, 280, 0] (distance 280 <= 300):
    // must produce a centred constant-power matrix at full gain instead of failing with zero direction.
    let (m, rel, gain) = voice_matrix_relative([0.0, 280.0, 0.0], &f, 0, 0, 1).expect("singularity handled");
    assert_eq!(rel, [0.0, 280.0, 0.0]);
    assert!((gain - 1.0).abs() < 1e-6);
    assert!((m[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5 && (m[0] - m[1]).abs() < 1e-6, "{m:?}");

    // Stereo source at the same singular point keeps valid channel separation.
    let (ms, _, _) = voice_matrix_relative([0.0, 280.0, 0.0], &f, 0, 60, 2).expect("stereo singularity handled");
    assert!(ms.iter().all(|v| v.is_finite()) && (ms[0] - ms[3]).abs() < 1e-6);

    // Symmetry: left and right emitters mirror stereo panning cleanly and monotonically roll off.
    let (ml, _, gl) = voice_matrix_relative([-600.0, 0.0, 0.0], &f, 0, 0, 1).unwrap();
    let (mr, _, gr) = voice_matrix_relative([600.0, 0.0, 0.0], &f, 0, 0, 1).unwrap();
    assert!((gl - gr).abs() < 1e-6 && gl < 1.0 && gl > 0.0);
    assert!(ml[0] > ml[1] && mr[1] > mr[0] && (ml[0] - mr[1]).abs() < 1e-5);

    // Non-finite relative coordinates are rejected cleanly.
    assert!(voice_matrix_relative([f32::NAN, 0.0, 0.0], &f, 0, 0, 1).is_err());
}
