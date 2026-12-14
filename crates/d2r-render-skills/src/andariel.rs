//! andariel (scope: boss audio, animations, skills, cooldowns, stats and full monster AI): Andariel as a monster unit.
//!
//! Split with path (root addendum 05:31): path owns her AI routine (`AITHINK_Fn034_Andariel`), the
//! AndrialSpray / AndyPoisonBolt missiles, her A1 poison and the poison state on the character, behind its cast queue
//! (`skill_played`, `take_skill_casts`, the per-frame spray call). This file owns the unit side:
//! - the source facts of her rows (monstats, monstats2, monseq, monsounds, AnimData) as one checked record,
//! - her modes and HD clips (state machine `andariel_state_machine.json`),
//! - the spray event schedule: which monseq frames fire, and when inside the HD `cast` clip,
//! - her sounds per mode (monsounds row + the HD clip timeline sound events),
//! - the spawn seam (kind row for monster plus a scripted spawn for tests).
//!
//! Labels: SOURCE = read from the installed tables / HD files; HYPOTHESIS = the proportional HD clip time of a
//! classic frame (the same rule as monster `UnitKind::cast_action_seconds`); HOST POLICY = viewer choices.
//! Nothing here is tuned; a value the tables do not give stays UNRESOLVED with its question in the wiki page
//! `Technical/Andariel`.

use std::collections::HashMap;

/// monstats `Id` / HD unit (`data/hd/character/enemy/andariel.json`).
pub const ANDARIEL_ID: &str = "andariel";
pub const ANDARIEL_ENTITY: &str = "data/hd/character/enemy/andariel.json";
/// The two skills path casts for her (monstats Skill1 / Skill2).
pub const SPRAY: &str = "AndrialSpray";
pub const BOLT: &str = "AndyPoisonBolt";
/// monstats Sk1mode of the spray.
pub const SPRAY_SEQ: &str = "seq_andarielspray";

/// Off switch of the whole unit (kind row and scripted spawn): `D2R_ANDARIEL=0`.
pub const ENV: &str = "D2R_ANDARIEL";
pub fn enabled() -> bool {
    std::env::var(ENV).map_or(true, |v| v.trim() != "0")
}
/// HOST POLICY test spawn: `D2R_ANDARIEL_SPAWN=<seconds>[@<distance HD>]` spawns one Andariel that many seconds
/// after the play start, `distance` HD (default [`SPAWN_DISTANCE`]) in front of the character. Unset: no scripted
/// spawn (she is still a kind of monster's "all supported kinds" mix). Her original placement (the Catacombs
/// level 4 boss room preset) is not in the viewer plan: UNRESOLVED.
pub const SPAWN_ENV: &str = "D2R_ANDARIEL_SPAWN";
pub const SPAWN_DISTANCE: f32 = 30.0;
pub fn scripted_spawn() -> Option<(f32, f32)> {
    parse_spawn(&std::env::var(SPAWN_ENV).ok()?)
}
pub fn parse_spawn(v: &str) -> Option<(f32, f32)> {
    let mut it = v.trim().splitn(2, '@');
    let t = it.next()?.trim().parse::<f32>().ok().filter(|t| t.is_finite() && *t >= 0.)?;
    let d = match it.next() {
        Some(d) => d.trim().parse::<f32>().ok().filter(|d| d.is_finite() && *d > 0.)?,
        None => SPAWN_DISTANCE,
    };
    Some((t, d))
}
/// The scripted spawn is due on the frame whose clock crosses its time ((t0, t1]).
pub fn spawn_due(at: f32, t0: f32, t1: f32) -> bool {
    (t0 < at && at <= t1) || (t0 == 0. && at == 0. && t1 >= 0.)
}

/// Rows of a tab-separated table (header line first).
pub fn table_rows(text: &str) -> Vec<HashMap<String, String>> {
    let mut lines = text.lines();
    let Some(head) = lines.next() else { return Vec::new() };
    let cols: Vec<&str> = head.split('\t').collect();
    lines.filter(|l| !l.trim().is_empty()).map(|l| cols.iter().zip(l.split('\t')).map(|(c, v)| (c.to_string(), v.trim().to_string())).collect()).collect()
}
fn row_of<'a>(rows: &'a [HashMap<String, String>], key: &str, id: &str) -> Option<&'a HashMap<String, String>> {
    rows.iter().find(|r| r.get(key).is_some_and(|v| v.eq_ignore_ascii_case(id)))
}
fn num(r: &HashMap<String, String>, k: &str) -> i32 {
    r.get(k).and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// A classic AnimData record (`<code><mode><class>`): frames per direction, speed (256 = one frame per 25 Hz game
/// frame) and the frames flagged with an action event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnimData {
    pub frames: u32,
    pub speed: u32,
    pub events: Vec<u32>,
}
/// Reads every record of `animdata.d2` (256 hash buckets: count, then 160-byte records: name[8], frames u32,
/// speed u16, pad 2, event flags [144]). SOURCE layout as monster reads it.
pub fn animdata_records(bytes: &[u8]) -> HashMap<String, AnimData> {
    let mut out = HashMap::new();
    let mut p = 0usize;
    let u32_at = |p: usize| bytes.get(p..p + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    for _ in 0..256 {
        let Some(n) = u32_at(p) else { break };
        p += 4;
        for _ in 0..n {
            let Some(rec) = bytes.get(p..p + 160) else { return out };
            let name = String::from_utf8_lossy(&rec[..8]).trim_end_matches('\0').to_string();
            let frames = u32::from_le_bytes([rec[8], rec[9], rec[10], rec[11]]);
            let speed = u16::from_le_bytes([rec[12], rec[13]]) as u32;
            let events = rec[16..160].iter().enumerate().filter(|(_, f)| **f != 0).map(|(i, _)| i as u32).collect();
            out.insert(name, AnimData { frames, speed, events });
            p += 160;
        }
    }
    out
}

/// One monseq sequence: its mode token, frames in play order and the event frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sequence {
    pub mode: String,
    pub frames: Vec<u32>,
    pub events: Vec<u32>,
}
/// monseq rows of `sequence` (SOURCE). None when the table has no row of it.
pub fn sequence(monseq: &str, sequence: &str) -> Option<Sequence> {
    let rows = table_rows(monseq);
    let rows: Vec<&HashMap<String, String>> = rows.iter().filter(|r| r.get("sequence").is_some_and(|v| v.eq_ignore_ascii_case(sequence))).collect();
    let first = rows.first()?;
    let frames: Vec<u32> = rows.iter().map(|r| num(r, "frame") as u32).collect();
    let events = rows.iter().filter(|r| num(r, "event") != 0).map(|r| num(r, "frame") as u32).collect();
    Some(Sequence { mode: first.get("mode").cloned().unwrap_or_default(), frames, events })
}

/// The spray event schedule inside the HD `cast` clip: (sequence frame, seconds into the clip at 1x).
/// HYPOTHESIS (monster rule): a classic frame `f` of `n` sits at `f / n x clip seconds`. The sequence must be
/// the whole clip in order (frames 0..n-1, as `seq_andarielspray` is for AnimData ANSCHTH); else None (UNRESOLVED).
pub fn event_schedule(seq: &Sequence, animdata_frames: u32, clip_s: f32) -> Option<Vec<(u32, f32)>> {
    let whole = animdata_frames > 0 && seq.frames.len() as u32 == animdata_frames && seq.frames.iter().enumerate().all(|(i, f)| *f == i as u32);
    whole.then(|| seq.events.iter().map(|&f| (f, f as f32 / animdata_frames as f32 * clip_s)).collect())
}
/// The event frames whose time lies in (t0, t1] (one call per unit and frame: the frames the clip clock crossed,
/// each fired once with its sequence frame number, as path's spray call needs it).
pub fn frames_crossed(schedule: &[(u32, f32)], t0: f32, t1: f32) -> Vec<u32> {
    schedule.iter().filter(|(_, t)| t0 < *t && *t <= t1).map(|(f, _)| *f).collect()
}

/// Her monster modes and HD clips (SOURCE `andariel_state_machine.json`, `animationBindings.hth`): classic token,
/// state name, clip. `Sequence_Spray` (skillIndex 164 = AndrialSpray) binds the same `cast` clip as `State_Cast`.
pub fn mode_clips(state_machine: &serde_json::Value) -> Vec<(String, String, String)> {
    const TOKENS: [(&str, &str); 10] = [
        ("DT", "State_Death"),
        ("NU", "State_Neutral"),
        ("WL", "State_Walk"),
        ("GH", "State_GetHit"),
        ("A1", "State_Attack1"),
        ("A2", "State_Attack2"),
        ("SC", "State_Cast"),
        ("DD", "State_Dead"),
        ("KB", "State_Knockback"),
        ("RN", "State_Run"),
    ];
    let states = state_machine["states"].as_array().cloned().unwrap_or_default();
    let clip = |name: &str| states.iter().find(|s| s["name"].as_str() == Some(name) || s["_name"].as_str() == Some(name)).and_then(|s| s["animationBindings"]["hth"][0].as_str()).map(String::from);
    let mut out: Vec<(String, String, String)> = TOKENS.iter().filter_map(|(t, s)| clip(s).map(|c| (t.to_string(), s.to_string(), c))).collect();
    for s in &states {
        if s["skillIndex"].as_i64().is_some_and(|i| i >= 0) {
            if let Some(c) = s["animationBindings"]["hth"][0].as_str() {
                out.push((format!("skill {}", s["skillIndex"]), s["_name"].as_str().unwrap_or_default().to_string(), c.to_string()));
            }
        }
    }
    out
}

/// monsounds.txt row of a kind (SOURCE): per mode the sound id, delay (25 Hz frames), probability and volume.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonSounds {
    pub attack1: String,
    pub weapon1: String,
    pub att1_del: i32,
    pub wea1_del: i32,
    pub att1_prb: i32,
    pub wea1_vol: i32,
    pub hit: String,
    pub hit_delay: i32,
    pub death: String,
    pub death_delay: i32,
    pub footstep: String,
    pub fs_cnt: i32,
    pub fs_off: i32,
    pub fs_prb: i32,
    pub taunt: String,
}
pub fn monsounds(monsounds: &str, id: &str) -> Option<MonSounds> {
    let rows = table_rows(monsounds);
    let r = row_of(&rows, "Id", id)?;
    let s = |k: &str| r.get(k).cloned().unwrap_or_default();
    Some(MonSounds {
        attack1: s("Attack1"),
        weapon1: s("Weapon1"),
        att1_del: num(r, "Att1Del"),
        wea1_del: num(r, "Wea1Del"),
        att1_prb: num(r, "Att1Prb"),
        wea1_vol: num(r, "Wea1Vol"),
        hit: s("HitSound"),
        hit_delay: num(r, "HitDelay"),
        death: s("DeathSound"),
        death_delay: num(r, "DeaDelay"),
        footstep: s("Footstep"),
        fs_cnt: num(r, "FsCnt"),
        fs_off: num(r, "FsOff"),
        fs_prb: num(r, "FsPrb"),
        taunt: s("Taunt"),
    })
}

/// The monster facts of her rows that the unit side uses (SOURCE monstats / monstats2).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub velocity: i32,
    pub run: i32,
    pub size: [i32; 2],
    pub melee_rng: i32,
    pub hit_class: i32,
    /// aidel normal / nightmare / hell (25 Hz frames).
    pub aidel: [i32; 3],
    /// aip1..aip4 x (normal, nightmare, hell).
    pub aip: [[i32; 3]; 4],
    /// (slot, skill, mode cell, level).
    pub skills: Vec<(u8, String, String, i32)>,
    pub min_hp: i32,
    pub max_hp: i32,
    pub a1: [i32; 3],
    pub light: [i32; 4],
    pub boss: bool,
}
pub fn facts(monstats: &str, monstats2: &str, id: &str) -> Option<Facts> {
    let m = table_rows(monstats);
    let m2 = table_rows(monstats2);
    let r = row_of(&m, "Id", id)?;
    let r2 = row_of(&m2, "Id", id)?;
    let diff = |k: &str| [num(r, k), num(r, &format!("{k}(N)")), num(r, &format!("{k}(H)"))];
    let skills = (1..=8u8)
        .filter_map(|n| {
            let s = r.get(&format!("Skill{n}")).filter(|v| !v.is_empty())?;
            Some((n, s.clone(), r.get(&format!("Sk{n}mode")).cloned().unwrap_or_default(), num(r, &format!("Sk{n}lvl"))))
        })
        .collect();
    Some(Facts {
        velocity: num(r, "Velocity"),
        run: num(r, "Run"),
        size: [num(r2, "SizeX"), num(r2, "SizeY")],
        melee_rng: num(r2, "MeleeRng"),
        hit_class: num(r2, "HitClass"),
        aidel: diff("aidel"),
        aip: [diff("aip1"), diff("aip2"), diff("aip3"), diff("aip4")],
        skills,
        min_hp: num(r, "minHP"),
        max_hp: num(r, "maxHP"),
        a1: [num(r, "A1MinD"), num(r, "A1MaxD"), num(r, "A1TH")],
        light: [num(r2, "Light"), num(r2, "light-r"), num(r2, "light-g"), num(r2, "light-b")],
        boss: num(r, "boss") != 0,
    })
}

// ---- Skill hooks for monster playback and path casting ----

/// The skills of hers that monster plays and path casts (opt-in `skill_played`): AndrialSpray (srvdofunc
/// 88, the SC spray sequence) and AndyPoisonBolt (no srvdofunc: path's srvmissile route at the A1 action frame).
/// False when the unit is off ([`ENV`]).
pub fn skill_played(monstats: &str, skill: &str) -> bool {
    enabled() && monstats.eq_ignore_ascii_case(ANDARIEL_ID) && (skill.eq_ignore_ascii_case(SPRAY) || skill.eq_ignore_ascii_case(BOLT))
}

/// camera: andycontrol0 (missiles.txt row 307, pCltDoFunc 29) starts the camera shake at its client frame 90
/// (SOURCE; client frame = 40 ms) for CltParam2 seconds ("# of seconds to Camera Shake", installed 7): magnitude 8,
/// build-up = fade = trunc(7 / 3) s, loop = the rest (2000 / 3000 / 2000 ms).
pub const ANDYCONTROL0_CLT_PARAM2: i32 = 7;
pub const ANDYCONTROL0_SHAKE_FRAME: u32 = 90;
/// Andariel's death shake. SOURCE: the game's unique-monster mode-change callback launches
/// andycontrol0 at her position when her mode becomes death (D2MOO: the callbacks run in the set-mode routine; the
/// installed game: class 156, mode 0, missile 307), so the shake starts 90 client frames (3600 ms) after the death
/// mode starts. Here that is her `Died` event (hp 0 starts the death clip). Off with `D2R_SHAKE=0` (camera)
/// or `D2R_ANDARIEL=0`; the game's "Camera Shake" option is `camera::shake::set_option`.
pub fn death_shake<'a>(died: impl IntoIterator<Item = &'a str>) -> bool {
    use crate::camera::shake::{viewer, Shake};
    if !enabled() || !died.into_iter().any(|m| m.eq_ignore_ascii_case(ANDARIEL_ID)) {
        return false;
    }
    viewer::arm(Shake::andariel_death(ANDYCONTROL0_CLT_PARAM2), ANDYCONTROL0_SHAKE_FRAME * 40);
    true
}

/// SOURCE: her monstats2 row has no `mKB` (modes DT NU WL GH A1 SC DD SQ), so a knockback hit takes the get-hit route
/// and her HD unit has no `knockback` clip; monster's loader does not require one for her.
pub fn never_knocked_back(monstats: &str) -> bool {
    monstats.eq_ignore_ascii_case(ANDARIEL_ID)
}

/// The monseq event frames of a cast whose clip clock crossed them this frame ((t0, t1] seconds into the HD clip of
/// `clip_s`), each at `frame / frames x clip_s` (HYPOTHESIS proportional HD time, the monster rule), in order.
pub fn events_crossed(events: &[u32], frames: u32, clip_s: f32, t0: f32, t1: f32) -> Vec<u32> {
    if frames == 0 {
        return Vec::new();
    }
    let schedule: Vec<(u32, f32)> = events.iter().map(|&f| (f, f as f32 / frames as f32 * clip_s)).collect();
    frames_crossed(&schedule, t0, t1)
}

/// One event frame of a multi-event cast (the spray: once per monseq event frame with its sequence frame number).
/// path owns the cast: its `skill_seq_frame(r, unit, skill, level, target, Some(frame))` launches one
/// andarielspray per call (SOURCE SrvDo088; path_j 48942b1fe).
pub fn seq_frame(ai: &mut crate::map_monster_ai::MonsterAi, r: &crate::map_units::UnitRegistry, unit: crate::map_units::UnitId, skill: &str, level: i32, target: [f32; 3], seq_frame: i32) -> crate::map_monster_missile::SkillDo {
    ai.skill_seq_frame(r, unit, skill, level, target, Some(seq_frame))
}

/// The scripted spawn's clock (one per play; [`spawn_hook`] keeps the viewer's in a static).
#[derive(Clone, Debug, Default)]
pub struct SpawnClock {
    pub t: f32,
    pub done: bool,
}
/// HOST POLICY: the cells around the character tried for the scripted spawn, in this order (east, then counter-
/// clockwise in 45 degree steps); the first one with no wall / blank and no monster footprint wins.
pub const SPAWN_DIRS: usize = 8;
/// The scripted spawn of one frame: when [`SPAWN_ENV`] is due, one Andariel at `distance` HD from the character
/// (first free direction of [`SPAWN_DIRS`]), facing the character. None when not due, off, not registered or no
/// free cell (printed once).
pub fn spawn_step<G: d2r_game::path::PathGrid + ?Sized>(clock: &mut SpawnClock, spawn: Option<(f32, f32)>, r: &mut crate::map_units::UnitRegistry, grid: &G, player: [f32; 3], dt: f32, floor: &dyn Fn(f32, f32) -> Option<f32>) -> Option<crate::map_units::UnitId> {
    spawn_kind_step(clock, spawn, enabled(), ANDARIEL_ID, SPAWN_ENV, r, grid, player, dt, floor)
}
/// [`spawn_step`] for any kind (duriel uses it with its own switch and env name).
#[allow(clippy::too_many_arguments)]
pub fn spawn_kind_step<G: d2r_game::path::PathGrid + ?Sized>(clock: &mut SpawnClock, spawn: Option<(f32, f32)>, enabled: bool, monstats: &str, env: &str, r: &mut crate::map_units::UnitRegistry, grid: &G, player: [f32; 3], dt: f32, floor: &dyn Fn(f32, f32) -> Option<f32>) -> Option<crate::map_units::UnitId> {
    spawn_kind_plan_step(clock, spawn, enabled, false, monstats, env, r, grid, player, dt, floor)
}
/// BO1: the bosses the play's generated plan already places as presets (boss `PresetPlace` classes, monster
/// 66a9d86d3: SOURCE `SpawnPresetMonster` regular branch, Catacombs 4 lvlprest 299 Andy3.ds1 `andariel`, Duriel's Lair
/// lvlprest 481 Duriel.ds1 `duriel`). A scripted test spawn of a boss the plan supplies is skipped (no second boss).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanBosses {
    pub andariel: bool,
    pub duriel: bool,
}
impl PlanBosses {
    /// From the plan's preset classes (monstats `Id`, any case).
    pub fn of<'a>(classes: impl IntoIterator<Item = &'a str>) -> Self {
        let mut p = Self::default();
        for c in classes {
            p.andariel |= c.eq_ignore_ascii_case(ANDARIEL_ID);
            p.duriel |= c.eq_ignore_ascii_case(crate::duriel::DURIEL_ID);
        }
        p
    }
}
/// [`spawn_kind_step`] with the plan check: when the step is due and `plan_has` (the generated plan places this
/// kind as a preset), the scripted spawn is skipped for the play (printed once) and nothing is made. Without a plan
/// preset (`plan_has` false: fixture maps, other levels) the step is unchanged.
#[allow(clippy::too_many_arguments)]
pub fn spawn_kind_plan_step<G: d2r_game::path::PathGrid + ?Sized>(clock: &mut SpawnClock, spawn: Option<(f32, f32)>, enabled: bool, plan_has: bool, monstats: &str, env: &str, r: &mut crate::map_units::UnitRegistry, grid: &G, player: [f32; 3], dt: f32, floor: &dyn Fn(f32, f32) -> Option<f32>) -> Option<crate::map_units::UnitId> {
    use d2r_game::path::{cell_of, mask};
    let (at, dist) = spawn?;
    let t0 = clock.t;
    clock.t += dt.max(0.);
    if clock.done || !enabled || !spawn_due(at, t0, clock.t) {
        return None;
    }
    clock.done = true;
    if plan_has {
        println!("906 runcast scripted spawn of {monstats} ({env}, HOST POLICY) at {at} s SKIPPED: the generated plan places its {monstats} preset (boss); no second {monstats}");
        return None;
    }
    let Some(kind) = r.kind_index(monstats) else {
        println!("906 runcast scripted spawn at {at} s: kind {monstats} not registered (D2R_MONSTER_KIND{}=0 or tables missing)", monstats.to_ascii_uppercase());
        return None;
    };
    for i in 0..SPAWN_DIRS {
        let a = i as f32 * std::f32::consts::TAU / SPAWN_DIRS as f32;
        let p = [player[0] + dist * a.cos(), player[2] + dist * a.sin()];
        if grid.mask(cell_of(p)) & (mask::WALL | mask::BLANK | mask::MONSTER) != 0 {
            continue;
        }
        let y = floor(p[0], p[1]).unwrap_or(player[1]);
        let facing = (player[2] - p[1]).atan2(player[0] - p[0]);
        let id = r.spawn(kind, [p[0], y, p[1]], facing);
        println!("906 runcast scripted spawn of {monstats} ({env}, HOST POLICY): unit {id} at {:.1},{:.1} ({dist} HD, direction {i} of {SPAWN_DIRS}) at {at} s", p[0], p[1]);
        return Some(id);
    }
    println!("906 runcast scripted spawn of {monstats} at {at} s: no free cell {dist} HD around the character");
    None
}
static SPAWN_CLOCK: std::sync::Mutex<SpawnClock> = std::sync::Mutex::new(SpawnClock { t: 0., done: false });
/// The viewer's hook (monster `tick_on`, one call per frame): [`spawn_step`] on the play's static clock and
/// [`scripted_spawn`].
/// `plan`: the bosses the generated plan places ([`PlanBosses`]); Andariel's preset skips this spawn.
pub fn spawn_hook<G: d2r_game::path::PathGrid + ?Sized>(r: &mut crate::map_units::UnitRegistry, grid: &G, player: [f32; 3], dt: f32, floor: &dyn Fn(f32, f32) -> Option<f32>, plan: PlanBosses) {
    static SPAWN: std::sync::OnceLock<Option<(f32, f32)>> = std::sync::OnceLock::new();
    let spawn = *SPAWN.get_or_init(scripted_spawn);
    if spawn.is_none() {
        return;
    }
    if let Ok(mut c) = SPAWN_CLOCK.lock() {
        spawn_kind_plan_step(&mut c, spawn, enabled(), plan.andariel, ANDARIEL_ID, SPAWN_ENV, r, grid, player, dt, floor);
    }
}

/// The start line of the unit (console, the facts it plays from).
pub fn policy_line(f: &Facts, schedule: Option<&[(u32, f32)]>) -> String {
    format!(
        "906 andariel Andariel: monstats Velocity {} Run {}, size {:?}, aidel {:?}, aip {:?}, skills {:?} (path casts them: AI routine, missiles, poison); spray event frames at {:?} (frame, s into `cast`; HYPOTHESIS proportional HD time); {ENV}=0 off, {SPAWN_ENV}=<s>[@<HD>] scripted spawn (HOST POLICY)",
        f.velocity, f.run, f.size, f.aidel, f.aip, f.skills, schedule
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_env_parse() {
        assert_eq!(parse_spawn("3"), Some((3., SPAWN_DISTANCE)));
        assert_eq!(parse_spawn(" 2.5@40 "), Some((2.5, 40.)));
        assert_eq!(parse_spawn("x"), None);
        assert_eq!(parse_spawn("3@-1"), None);
        assert!(spawn_due(3., 2.99, 3.01));
        assert!(!spawn_due(3., 3., 3.1), "fired once");
        assert!(spawn_due(0., 0., 0.016));
    }

    /// The schedule from inline rows equal to the installed ones (monseq seq_andarielspray, AnimData ANSCHTH 18
    /// frames) and the frame crossing over one clip at 60 fps: each event frame fires exactly once, in order.
    #[test]
    fn spray_schedule_fires_each_event_frame_once() {
        let mut monseq = String::from("sequence\tmode\tframe\tdir\tevent\n");
        for f in 0..18 {
            monseq.push_str(&format!("seq_andarielspray\tSC\t{f}\t\t{}\n", if (4..=12).contains(&f) { "2" } else { "" }));
        }
        let seq = sequence(&monseq, SPRAY_SEQ).unwrap();
        assert_eq!(seq.mode, "SC");
        assert_eq!(seq.events, (4..=12).collect::<Vec<u32>>());
        assert!(event_schedule(&seq, 17, 1.166667).is_none(), "not the whole clip");
        let s = event_schedule(&seq, 18, 1.166667).unwrap();
        assert_eq!(s.len(), 9);
        assert!((s[0].1 - 4. / 18. * 1.166667).abs() < 1e-6);
        let (mut fired, mut t) = (vec![], 0f32);
        while t < 1.2 {
            fired.extend(frames_crossed(&s, t, t + 1. / 60.));
            t += 1. / 60.;
        }
        assert_eq!(fired, (4..=12).collect::<Vec<u32>>());
    }

    /// The monster hook: her monstats skill rows (inline copies of the installed cells) give Skill1 the SC
    /// mode with all nine event frames and Skill2 the A1 action frame; both count as played (path casts them);
    /// the spray's dispatch frames over one cast clip are 4..12, each once.
    #[test]
    fn hook_kind_skills_spray_and_bolt() {
        use crate::map_units::{UnitKind, UnitMode};
        let monstats = "Id\tBaseId\tNextInClass\tSkill1\tSk1mode\tSk1lvl\tSkill2\tSk2mode\tSk2lvl\nandariel\tandariel\t\tAndrialSpray\tseq_andarielspray\t1\tAndyPoisonBolt\tA1\t1\n";
        let skills = "skill\t*Id\tsrvdofunc\tsrvmissilea\nAndrialSpray\t164\t88\tandarielspray\nAndyPoisonBolt\t201\t\t\n";
        let missiles = "Missile\t*ID\nandarielspray\t32\n";
        let mut monseq = String::from("sequence\tmode\tframe\tdir\tevent\n");
        for f in 0..18 {
            monseq.push_str(&format!("seq_andarielspray\tSC\t{f}\t\t{}\n", if (4..=12).contains(&f) { "2" } else { "" }));
        }
        let mut k = UnitKind::blank(ANDARIEL_ID, ANDARIEL_ID);
        k.hit_frames = vec![("attack1".into(), 9, 16), ("cast".into(), 4, 18)];
        let notes = crate::map_monsters::kind_skills(&mut k, monstats, skills, &monseq, missiles);
        println!("{notes:#?}");
        let (spray, bolt) = (&k.skills[0], &k.skills[1]);
        assert_eq!((spray.mode, spray.action, spray.events.clone()), (Some(UnitMode::Cast), Some((4, 18)), (4..=12).collect()));
        assert_eq!((spray.srvdofunc, spray.missile.as_str(), spray.note.as_str()), (88, "andarielspray", ""));
        assert_eq!((bolt.mode, bolt.action, bolt.events.len(), bolt.note.as_str()), (Some(UnitMode::Attack1), Some((9, 16)), 0, ""));
        assert!(crate::map_monsters::skill_ported(ANDARIEL_ID, spray) && crate::map_monsters::skill_ported(ANDARIEL_ID, bolt));
        assert!(!skill_played("fallenshaman1", SPRAY));
        assert_eq!((UnitMode::Cast.token(), UnitMode::Cast.clip(), UnitMode::Cast.looped()), ("SC", "cast", false));
        let (mut fired, mut t) = (vec![], 0f32);
        while t < 1.2 {
            fired.extend(events_crossed(&spray.events, 18, 1.166667, t, t + 1. / 60.));
            t += 1. / 60.;
        }
        assert_eq!(fired, (4..=12).collect::<Vec<u32>>());
    }

    fn installed() -> &'static d2r_assets::gamefiles::GameFiles {
        d2r_assets::gamefiles::require()
    }
    fn excel(game: &d2r_assets::gamefiles::GameFiles, name: &str) -> String {
        let rel = format!("data/global/excel/{name}");
        String::from_utf8(game.read(&rel).unwrap_or_else(|e| panic!("{rel}: {}", e.0))).unwrap()
    }

    /// music's pre-action taunt (boss, `map_monster_ai`): its rule is the Summoner (`*hcIdx` 250), a unique /
    /// superunique unit, or a monstats `boss` row. Andariel's installed AI row passes it by `boss` (her `*hcIdx` is
    /// not 250), so she taunts once when the character comes within 20 (their CPU test `boss_taunts_once_within_20`
    /// covers the event itself). No second event is written here.
    #[test]
    #[ignore = "reads the installed tables; run with --include-ignored"]
    fn installed_andariel_passes_the_taunt_rule() {
        let root = installed();
        let (ms, ms2) = (excel(root, "monstats.txt"), excel(root, "monstats2.txt"));
        for difficulty in 0..3 {
            let row = crate::map_monster_ai::ai_row(&ms, &ms2, ANDARIEL_ID, difficulty).unwrap();
            println!("andariel AI row difficulty {difficulty}: boss {} hcIdx {} ai {}", row.boss, row.hc_idx, row.ai);
            assert!(row.boss, "monstats boss");
            assert_ne!(row.hc_idx, 250);
            assert_eq!(row.ai, "Andariel");
        }
    }

    /// Installed rows: the facts, the spray schedule against AnimData, the modes and clip lengths, the sounds.
    /// Prints the evidence table of the wiki page (STATIC + CPU).
    #[cfg(feature = "map-shadow")]
    #[test]
    #[ignore = "reads the installed game files; run with --include-ignored"]
    fn installed_andariel_rows() {
        let root = installed();
        let f = facts(&excel(root, "monstats.txt"), &excel(root, "monstats2.txt"), ANDARIEL_ID).unwrap();
        println!("facts: {f:?}");
        assert_eq!((f.velocity, f.run, f.size), (8, 8, [3, 3]));
        assert_eq!(f.aidel, [15, 11, 9]);
        assert_eq!(f.aip, [[30, 35, 35], [10, 8, 6], [30, 32, 34], [50, 55, 60]]);
        assert_eq!(f.skills, vec![(1, SPRAY.into(), SPRAY_SEQ.into(), 1), (2, BOLT.into(), "A1".into(), 1)]);
        assert!(f.boss);
        let m2 = table_rows(&excel(root, "monstats2.txt"));
        let r2 = row_of(&m2, "Id", ANDARIEL_ID).unwrap();
        let modes: Vec<&str> = ["mDT", "mNU", "mWL", "mGH", "mA1", "mA2", "mBL", "mSC", "mS1", "mS2", "mS3", "mS4", "mDD", "mKB", "mSQ", "mRN"].into_iter().filter(|m| num(r2, m) != 0).collect();
        println!("monstats2 modes: {modes:?}");
        assert_eq!(modes, ["mDT", "mNU", "mWL", "mGH", "mA1", "mSC", "mDD", "mSQ"]);
        assert!(never_knocked_back(ANDARIEL_ID));

        let ad = animdata_records(&root.read("data/global/animdata.d2").unwrap());
        let sc = ad.get("ANSCHTH").unwrap();
        let a1 = ad.get("ANA1HTH").unwrap();
        println!("AnimData: SC {sc:?}, A1 {a1:?}; others {:?}", ["ANNUHTH", "ANWLHTH", "ANGHHTH", "ANDTHTH", "ANDDHTH"].map(|k| (k, ad.get(k).cloned())));
        assert_eq!((sc.frames, sc.speed, sc.events.clone()), (18, 256, (4..=12).collect()));
        assert_eq!((a1.frames, a1.events.clone()), (16, vec![9]));

        let seq = sequence(&excel(root, "monseq.txt"), SPRAY_SEQ).unwrap();
        assert_eq!(seq.events, sc.events, "monseq events = AnimData flags");

        let sm: serde_json::Value = serde_json::from_slice(&root.read("data/hd/character/enemy/andariel/andariel_state_machine.json").unwrap()).unwrap();
        let modes = mode_clips(&sm);
        println!("modes: {modes:?}");
        let clip_of = |t: &str| modes.iter().find(|m| m.0 == t).map(|m| m.2.clone());
        assert_eq!(clip_of("SC").as_deref(), Some("cast"));
        assert_eq!(clip_of("A1").as_deref(), Some("attack1"));
        assert!(modes.iter().any(|m| m.0 == "skill 164" && m.2 == "cast"), "Sequence_Spray binds the cast clip");

        let mut src = d2r_assets::source::ExtractedFolder::new(root.mirror()).unwrap();
        let mut seconds = vec![];
        for (t, _, c) in modes.iter().filter(|m| !m.0.starts_with("skill")) {
            match crate::map_actor::ActorSet::load(&mut src, ANDARIEL_ENTITY, "lit", &[c.as_str()], 0).and_then(|s| s.duration(c)) {
                Ok(d) => seconds.push((t.clone(), c.clone(), d)),
                Err(e) => println!("clip {t} {c}: not loaded ({e})"),
            }
        }
        println!("HD clip seconds: {seconds:?}");
        let cast_s = seconds.iter().find(|s| s.0 == "SC").map(|s| s.2).unwrap();
        let schedule = event_schedule(&seq, sc.frames, cast_s).unwrap();
        println!("spray schedule (frame, s): {schedule:?}; classic SC {:.3} s at speed {} vs HD cast {cast_s:.3} s", sc.frames as f32 / 25. * 256. / sc.speed as f32, sc.speed);
        let a1_s = seconds.iter().find(|s| s.0 == "A1").map(|s| s.2).unwrap();
        println!("bolt action (A1 frame {} of {}): {:.4} s into attack1 ({a1_s:.4} s)", a1.events[0], a1.frames, a1.events[0] as f32 / a1.frames as f32 * a1_s);

        let snd = monsounds(&excel(root, "monsounds.txt"), ANDARIEL_ID).unwrap();
        println!("monsounds: {snd:?}");
        assert_eq!(snd.attack1, "andariel_attack_1");
        assert_eq!(snd.death, "andariel_death");
        println!("{}", policy_line(&f, Some(&schedule)));
    }

    /// BO1: a boss the generated plan places (Catacombs 4 `andariel`, Duriel's Lair `duriel`) is not made a second time
    /// by its scripted test spawn; the other boss and plans without a preset (fixtures) keep the scripted spawn.
    #[test]
    fn plan_preset_skips_the_scripted_boss_spawn() {
        use d2r_game::path::{mask, PathGrid};
        struct Open;
        impl PathGrid for Open {
            fn mask(&self, c: [i32; 2]) -> u16 {
                if c[0] < 0 || c[1] < 0 || c[0] >= 400 || c[1] >= 400 { mask::BLANK | mask::WALL } else { 0 }
            }
        }
        let plan = PlanBosses::of(["fallen1", "ANDARIEL", "place_fallenshaman"]);
        assert_eq!(plan, PlanBosses { andariel: true, duriel: false });
        assert_eq!(PlanBosses::of(["duriel", "tyrael1"]), PlanBosses { andariel: false, duriel: true });
        assert_eq!(PlanBosses::of([]), PlanBosses::default());
        let floor = |_: f32, _: f32| Some(0.0);
        let player = [200.0, 0.0, 200.0];
        let mut r = crate::map_units::UnitRegistry::new();
        for id in [ANDARIEL_ID, crate::duriel::DURIEL_ID] {
            let mut k = crate::map_units::UnitKind::hell_bovine();
            k.monstats = id.to_string();
            r.add_kind(k);
        }
        let step = |r: &mut crate::map_units::UnitRegistry, plan_has: bool, id: &str| {
            let mut clock = SpawnClock::default();
            let mut made = vec![];
            for _ in 0..80 {
                made.extend(spawn_kind_plan_step(&mut clock, Some((1.0, 40.0)), true, plan_has, id, "TEST", r, &Open, player, 0.05, &floor));
            }
            (made, clock.done)
        };
        // Plan places Andariel: due, skipped once, nothing made, never retried.
        assert_eq!(step(&mut r, plan.andariel, ANDARIEL_ID), (vec![], true));
        assert!(r.units().is_empty());
        // Duriel is not in that plan: his scripted spawn is made as before.
        let (made, done) = step(&mut r, plan.duriel, crate::duriel::DURIEL_ID);
        assert!(done && made.len() == 1, "{made:?}");
        // No preset (fixture map): spawn_kind_step and the plan step without a preset are the same spawn.
        let mut a = SpawnClock::default();
        let mut b = SpawnClock::default();
        let mut ra = crate::map_units::UnitRegistry::new();
        let mut rb = crate::map_units::UnitRegistry::new();
        for reg in [&mut ra, &mut rb] {
            let mut k = crate::map_units::UnitKind::hell_bovine();
            k.monstats = ANDARIEL_ID.to_string();
            reg.add_kind(k);
        }
        for _ in 0..80 {
            let x = spawn_kind_step(&mut a, Some((1.0, 40.0)), true, ANDARIEL_ID, "TEST", &mut ra, &Open, player, 0.05, &floor);
            let y = spawn_kind_plan_step(&mut b, Some((1.0, 40.0)), true, false, ANDARIEL_ID, "TEST", &mut rb, &Open, player, 0.05, &floor);
            assert_eq!(x, y);
        }
        assert_eq!(ra.units().iter().map(|u| u.pos).collect::<Vec<_>>(), rb.units().iter().map(|u| u.pos).collect::<Vec<_>>());
        assert_eq!(ra.units().len(), 1);
    }
}
