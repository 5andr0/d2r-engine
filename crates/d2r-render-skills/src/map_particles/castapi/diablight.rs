//! DiabLight (skills.txt 193, Diablo's "Red Lightning Hose") as a castapi skill (diablo,
//! diabskills).
//!
//! Port of the classic server chain (D2MOO 2eef3a65, MIT, SkillMonst.cpp):
//! - `srvstfunc 53` = `SKILLS_SrvSt53_MonInferno` (:936): Param1 = cast frame + max(1, calc2) with calc2 = `par1` =
//!   40 (SOURCE skills.txt 193), state inferno on.
//! - `srvdofunc 152` = `SKILLS_SrvDo152_DiabLight` (:1125), first at the mode's event frame (AnimData DISCHTH frame 9
//!   at speed 256 = game frame 9 = 0.36 s, [`super::diabskills`]): one `srvmissilea` = `diablight` from Diablo's
//!   position toward the target (velocity Vel + lvl * VelLev / 8); then, while the game frame < Param1, the next mode
//!   change after max(1, calc3) = 2 frames runs it again; otherwise the mode ends InfernoLen frames later
//!   (monstats2 `diablo` InfernoLen 6, SOURCE). Missiles at frames 9, 11, .., 41 (17), mode end at frame 47.
//! - `diablight` (missiles.txt 172): pSrvDoFunc 1 straight, Vel 20, Range 30 = 1.2 s, Pierce; HD entity
//!   diablo_lightning -> `DiabloLightning_missile.particles`, entity offset y 6, hardKillOnDestroy true (the program is
//!   hidden at the missile end, PORT of the entity flag).
//!
//! Open differences (first-cast policy lines):
//! - the clip: SC = `cast_start` then `cast_loop`; the loop count to frame 47 is the avatar sequence's
//!   (UNRESOLVED there); the clips' SpawnVFXConnected hand lightning (elbow -> wrist, `__a_TargetBone`) plays
//!   through [`super::diabclip`] with its hypotheses listed there;
//! - the classic frame of SrvSt53 = the cast frame and the HD clip phase (UNRESOLVED, as every Diablo release);
//! - live aim: each repeat missile aims at the target of its own Do event.
//!   SOURCE: SrvDo152 reads the target XY again on every call (`D2GAME_GetXAndYFromTargetUnit`) and creates one
//!   straight `diablight` (pSrvDoFunc 1) from Diablo's position; a created missile keeps its own heading, so older
//!   segments keep flying the old way while new ones leave toward the new target (the bend visible in reference
//!   frame 2). HOST POLICY: the player's target is the cursor ground point the input side reports while the cast
//!   button is held (`inferno::cast_aim`, the Inferno seam); after release the last aim stays the target
//!   (classic: the target stays set). Diablo turns to it (`inferno::set_face`, HYPOTHESIS as Inferno).
//!   The first missile at the event frame keeps the cast target (it is planned at the press). Off:
//!   `D2R_DIABLIGHT_AIM=0` (every missile toward the cast target, as before);
//! - velocity jitter: the client chain that draws the missiles (cltdofunc 56)
//!   gives each missile velocity Vel + one of {-1, -3, -2, -1, 0}, picked by the unit RNG (D2 seed step, second roll of
//!   the creation; the first roll's flag pick is not ported); the missile creator then applies the 75 % scale
//!   (D2MOO Missiles.cpp, params velocity with flag 4). SOURCE. The unit RNG state is HOST POLICY (seeded from the cast
//!   geometry). Off: `D2R_DIABLIGHT_JITTER=0` (every missile at Vel, the server value);
//! - no target unit tracking (HOST POLICY);
//! - UnitRoot `rotationOverride` (0, 0.3827, 0, 0.9239) of diablo_lightning.json is stored with
//!   `doNotInheritRotation` false, which selects the unit-heading branch: the override is not applied and the missile
//!   keeps the heading of its travel toward the cast target (wiki Technical/Unit root rotation and missile heading:
//!   the override branch only with the flag set; PORT of that source rule, [`root_override`]);
//! - missile height = cast origin floor + entity offset (the cast rule, HD missile height UNRESOLVED);
//! - no damage, no hit effect (pCltHitFunc 10 not ported); sounds by sound (TravelSound diablo_laser).
use super::super::cast::{int, json_of, tsv_rows, missile_unit_plan, Creation, MissilePlan, Read, MISSILES_JSON, MISSILES_TXT, SKILLS_TXT};
use super::super::diablo::CLASSIC_HZ;
use super::diabclip::{clip_units, plan_clip};
use super::diabskills::{diablo_release_from_tables, remember_release};
use super::{CastInput, CastSkill, CastTicker, TickCtx, TickOut, EffectUnit};
use std::sync::Mutex;

pub const DIAB_LIGHT: u32 = 193;
pub const DIAB_LIGHT_NAME: &str = "DiabLight";
pub const OFF_ENV: &str = "D2R_DIABLIGHT";
/// The client velocity offsets of cltdofunc 56, indexed by roll % 5.
pub const CLIENT_VEL_JITTER: [i32; 5] = [-1, -3, -2, -1, 0];
pub const OFF_ENV_JITTER: &str = "D2R_DIABLIGHT_JITTER";
pub fn jitter_on() -> bool {
    std::env::var(OFF_ENV_JITTER).map_or(true, |v| v != "0")
}
/// The classic unit seed step: (low * 0x6AC690C5 + high) as 64 bits -> (low, high).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seed {
    pub low: u32,
    pub high: u32,
}
impl Seed {
    pub fn roll(&mut self) -> u32 {
        let n = self.low as u64 * 0x6AC6_90C5 + self.high as u64;
        self.low = n as u32;
        self.high = (n >> 32) as u32;
        self.low
    }
    /// HOST POLICY: the unit RNG state of a cast, FNV-1a32 over the cast origin and target bits.
    pub fn of_cast(cast: &CastInput) -> Self {
        let mut h: u32 = 0x811C_9DC5;
        for f in cast.origin.iter().chain(cast.target.iter()) {
            for b in f.to_bits().to_le_bytes() {
                h = (h ^ b as u32).wrapping_mul(0x0100_0193);
            }
        }
        Self { low: h, high: 0 }
    }
}
/// One client creation: roll 1 (flag pick, not ported), roll 2 -> Vel + offset.
pub fn client_vel(seed: &mut Seed, vel: i32) -> i32 {
    let _flag = seed.roll();
    vel + CLIENT_VEL_JITTER[(seed.roll() % 5) as usize]
}

/// `D2R_DIABLIGHT_AIM=0` keeps every missile toward the cast target.
pub const OFF_ENV_AIM: &str = "D2R_DIABLIGHT_AIM";
pub fn aim_on() -> bool {
    std::env::var(OFF_ENV_AIM).map_or(true, |v| v != "0")
}
/// monstats SC -> state machine clip `cast_start` (then `cast_loop`).
pub const CLIP: &str = "cast_start";
/// The second step of the SC sequence, whose clip events fire on every play.
pub const LOOP_CLIP: &str = "cast_loop";
pub const MONSTATS2: &str = "data/global/excel/monstats2.txt";
/// The HD missile unit of `diablight` (missiles.txt 172 -> missiles.json).
pub const LIGHTNING_UNIT: &str = "data/hd/missiles/diablo_lightning.json";

/// The UnitRoot rotation a unit definition selects: `Some(rotationOverride)` only when `doNotInheritRotation` is set
/// (override branch), None = the unit-heading branch (wiki Technical/Unit root rotation and missile heading, PORT).
/// Also returns the stored override for the policy line.
pub fn root_override(unit: &serde_json::Value) -> Option<(Option<[f32; 4]>, [f32; 4])> {
    fn find(v: &serde_json::Value) -> Option<&serde_json::Value> {
        match v {
            serde_json::Value::Object(o) if o.get("type").is_some_and(|t| t == "UnitRootComponent") => Some(v),
            serde_json::Value::Object(o) => o.values().find_map(find),
            serde_json::Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    let c = find(unit)?;
    let q = &c["rotationOverride"];
    let stored = ["x", "y", "z", "w"].map(|k| q[k].as_f64().unwrap_or(if k == "w" { 1.0 } else { 0.0 }) as f32);
    Some((c["doNotInheritRotation"].as_bool().unwrap_or(false).then_some(stored), stored))
}

pub const DIAB_LIGHT_SOURCES: &[&str] = &[
    "DiabLight (source-indexed, no render acceptance)",
    "demo skill naming (Red Lightning Hose = DiabLight 193)",
    "Avatars and casts",
    "D2MOO 2eef3a65 (MIT) SkillMonst.cpp SKILLS_SrvSt53_MonInferno / SKILLS_SrvDo152_DiabLight",
    "data/global/animdata.d2 DISCHTH (release), data/global/excel/monstats.txt + monstats2.txt diablo (level, InfernoLen)",
    "data/hd/missiles/diablo_lightning.json, combined.timelines cast_start / cast_loop",
];

/// The DiabLight schedule from the installed tables.
#[derive(Clone, Debug, PartialEq)]
pub struct Schedule {
    /// Game frame of the first missile (the mode's event frame).
    pub first: u32,
    /// calc2: frames after the cast frame while missiles repeat (Param1 - cast frame).
    pub duration: u32,
    /// calc3: frames between missiles.
    pub every: u32,
    /// monstats2 InfernoLen: mode end after the last missile.
    pub end_len: u32,
}
impl Schedule {
    /// Game frames (from the cast frame) of the missiles.
    pub fn frames(&self) -> Vec<u32> {
        let mut v = vec![self.first];
        let mut f = self.first;
        while f < self.duration {
            f += self.every.max(1);
            v.push(f);
        }
        v
    }
    pub fn mode_end(&self) -> u32 {
        self.frames().last().copied().unwrap_or(self.first) + self.end_len
    }
}

/// skills.txt calc forms ported here: an integer or `par1`..`par8`.
pub fn calc(expr: &str, row: &std::collections::BTreeMap<String, String>) -> std::result::Result<i32, String> {
    let e: String = expr.trim_matches('"').chars().filter(|c| !c.is_whitespace()).collect();
    if let Ok(n) = e.parse::<i32>() {
        return Ok(n);
    }
    if let Some(k) = e.strip_prefix("par").and_then(|k| k.parse::<u32>().ok()).filter(|k| (1..=8).contains(k)) {
        return Ok(int(row, &format!("Param{k}")).unwrap_or(0));
    }
    Err(format!("calc {expr:?}: only n and parN are ported"))
}

/// The installed chain: (schedule, missile plan).
pub fn tables(read: Read) -> std::result::Result<(Schedule, MissilePlan), String> {
    let skills = tsv_rows(&read(SKILLS_TXT)?);
    let s = skills.iter().find(|r| int(r, "*Id") == Some(DIAB_LIGHT as i32)).ok_or("skills.txt has no row 193")?;
    if int(s, "srvstfunc") != Some(53) || int(s, "srvdofunc") != Some(152) {
        return Err(format!("DiabLight srvstfunc {:?} / srvdofunc {:?} (53 / 152 ported)", int(s, "srvstfunc"), int(s, "srvdofunc")));
    }
    let (release, _, _) = diablo_release_from_tables(read, DIAB_LIGHT_NAME)?;
    let duration = calc(s.get("calc2").map(String::as_str).unwrap_or(""), s)?.max(1) as u32;
    let every = calc(s.get("calc3").map(String::as_str).unwrap_or(""), s)?.max(1) as u32;
    let m2 = tsv_rows(&read(MONSTATS2)?);
    let d = m2.iter().find(|r| r.get("Id").map(String::as_str) == Some("diablo")).ok_or("monstats2.txt has no diablo row")?;
    let end_len = int(d, "InfernoLen").unwrap_or(11).max(0) as u32;
    let missile = s.get("srvmissilea").filter(|v| !v.is_empty()).ok_or("DiabLight srvmissilea")?.clone();
    let missiles = tsv_rows(&read(MISSILES_TXT)?);
    let m = missiles.iter().find(|r| r.get("Missile") == Some(&missile)).ok_or(format!("missiles.txt has no row {missile}"))?;
    if int(m, "pSrvDoFunc").unwrap_or(0) > 1 {
        return Err(format!("{missile} pSrvDoFunc {:?} (only the basic missile ported)", int(m, "pSrvDoFunc")));
    }
    let map = json_of(read, MISSILES_JSON)?;
    let plan = missile_unit_plan(read, &map, m, DIAB_LIGHT, DIAB_LIGHT_NAME, Creation::Single, 0)?;
    let first = (release.time * CLASSIC_HZ).round() as u32;
    Ok((Schedule { first, duration, every, end_len }, plan))
}

static SCHEDULE: Mutex<Option<Schedule>> = Mutex::new(None);

pub struct DiabLight;
pub static DIAB_LIGHT_SKILL: DiabLight = DiabLight;

pub fn missile(plan: &MissilePlan, cast: &CastInput, seed: &mut Seed) -> EffectUnit {
    let mut u = EffectUnit::missile(plan, cast, cast.origin, cast.facing, 0.0);
    u.hide_at_end = true; // diablo_lightning.json hardKillOnDestroy true
    if jitter_on() {
        let v = client_vel(seed, plan.vel).max(1);
        let speed = super::super::diablo::classic_subtiles_per_frame(v) * 2.0 * CLASSIC_HZ;
        u.motion = std::sync::Arc::new(super::Straight { dir: cast.facing, speed, range_s: plan.range_s() });
    }
    u
}

impl CastSkill for DiabLight {
    fn id(&self) -> u32 {
        DIAB_LIGHT
    }
    fn sources(&self) -> &'static [&'static str] {
        DIAB_LIGHT_SOURCES
    }
    fn off_switch(&self) -> Option<(&'static str, &'static str)> {
        Some((OFF_ENV, "turned off by D2R_DIABLIGHT=0"))
    }
    fn plan(&self, read: Read) -> std::result::Result<MissilePlan, String> {
        let (sch, mut plan) = tables(read)?;
        let (release, _, note) = diablo_release_from_tables(read, DIAB_LIGHT_NAME)?;
        remember_release(DIAB_LIGHT, release, note);
        plan_clip(read, &mut plan, CLIP)?;
        plan_clip(read, &mut plan, LOOP_CLIP)?;
        if let Ok(mut g) = SCHEDULE.lock() {
            *g = Some(sch);
        }
        Ok(plan)
    }
    fn spawn(&self, plan: &MissilePlan, cast: &CastInput) -> Option<std::result::Result<Vec<EffectUnit>, String>> {
        let Some(sch) = SCHEDULE.lock().ok().and_then(|g| g.clone()) else { return Some(Err("DiabLight schedule not read".into())) };
        let mut first = missile(plan, cast, &mut Seed::of_cast(cast));
        let (clip, notes) = clip_units(plan, cast);
        let frames = sch.frames();
        first.label = format!("{} 0", plan.skill_name);
        first.policies = vec![
            format!("schedule: SKILLS_SrvSt53_MonInferno Param1 = cast frame + calc2 ({}) and SKILLS_SrvDo152_DiabLight: one {} at the event frame {} (AnimData DISCHTH, {} s), then every calc3 = {} frames while frame < Param1: {} missiles at frames {:?}, mode end at frame {} (InfernoLen {}) (D2MOO SkillMonst.cpp:936 / :1125, SOURCE / PORT)", sch.duration, plan.missile, sch.first, cast.release.time, sch.every, frames.len(), frames, sch.mode_end(), sch.end_len),
            format!("missile: {} Vel {} -> {} world/s, Range {} = {} s, straight toward the cast target, program {} entity offset {:?}, hidden at the missile end (hardKillOnDestroy true)", plan.missile, plan.vel, plan.speed_world_per_s, plan.range_frames, plan.range_s(), plan.program, plan.offset),
            if aim_on() { "aim: each repeat missile aims at the target of its own Do event (SOURCE SrvDo152 reads the target XY on every call; each straight missile keeps its heading); the target = the cursor ground point while the cast button is held (HOST POLICY, inferno seam), the last aim after release; Diablo turns to it (HYPOTHESIS as Inferno); the first missile keeps the cast target".into() } else { format!("aim: every missile toward the cast target ({OFF_ENV_AIM}=0)") },
            if jitter_on() { format!("velocity: each missile Vel {} + one of {CLIENT_VEL_JITTER:?} by the unit RNG (SOURCE client cltdofunc 56, original behaviour; 75 % creator scale as every missile), RNG state seeded from the cast geometry (HOST POLICY)", plan.vel) } else { format!("velocity: every missile at Vel {} ({OFF_ENV_JITTER}=0)", plan.vel) },
            "open: target unit tracking not ported (HOST POLICY); UnitRoot rotationOverride of diablo_lightning.json not applied: doNotInheritRotation false = unit-heading branch (source rule PORT); missile height = origin floor + entity offset (UNRESOLVED); clip loop count to the mode end = the avatar sequence's (UNRESOLVED); no damage, no hit effect".into(),
            format!("{OFF_ENV}=0 turns the skill off"),
        ];
        first.policies.extend(notes);
        let mut units = vec![first];
        units.extend(clip);
        Some(Ok(units))
    }
    fn ticker(&self, plan: &MissilePlan, cast: &CastInput) -> Option<Box<dyn CastTicker>> {
        let sch = SCHEDULE.lock().ok().and_then(|g| g.clone())?;
        let rest: Vec<u32> = sch.frames().into_iter().skip(1).collect();
        let _ = (plan, cast);
        // The first missile (spawn) took the first creation's two rolls.
        let mut seed = Seed::of_cast(cast);
        let _ = client_vel(&mut seed, 0);
        Some(Box::new(Hose { rest, n: 1, target: cast.target, seed }))
    }
}

/// The repeated missiles of one cast (frames after the first).
struct Hose {
    rest: Vec<u32>,
    n: usize,
    /// The target of the next Do event: the cast target, then the last live aim.
    target: [f32; 3],
    /// The unit RNG state after the previous creation.
    seed: Seed,
}

/// The target of one Do event: the live aim when one is reported, else the previous target.
pub fn do_target(previous: [f32; 3], live: Option<[f32; 3]>) -> [f32; 3] {
    live.unwrap_or(previous)
}
impl CastTicker for Hose {
    fn frame(&mut self, frame: u32, ctx: &TickCtx) -> TickOut {
        let mut out = TickOut::default();
        if self.rest.first() == Some(&frame) {
            self.rest.remove(0);
            let mut c = ctx.cast.clone();
            // SrvDo152 creates each missile at Diablo's current position, toward the target of this call.
            c.origin = ctx.caster_pos;
            if aim_on() {
                let live = super::inferno::cast_aim();
                self.target = do_target(self.target, live);
                if live.is_some() {
                    super::inferno::set_face(self.target);
                }
            }
            c.target = self.target;
            let (dx, dz) = (c.target[0] - c.origin[0], c.target[2] - c.origin[2]);
            let l = (dx * dx + dz * dz).sqrt();
            if l > 1e-6 {
                c.facing = [dx / l, 0.0, dz / l];
            }
            let mut u = missile(ctx.plan, &c, &mut self.seed);
            u.delay_s = 0.0;
            u.label = format!("{} {}", ctx.plan.skill_name, self.n);
            self.n += 1;
            out.units.push(u);
        }
        out.done = self.rest.is_empty();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> std::path::PathBuf {
        std::env::var("D2R_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
    }
    fn read(rel: &str) -> std::result::Result<Vec<u8>, String> {
        d2r_assets::gamefiles::require().read_io(rel).map_err(|e| format!("{rel}: {e}"))
    }

    /// diablo_lightning.json stores the 45 degree override with doNotInheritRotation false: the heading branch.
    #[test]
    fn lightning_root_takes_the_heading_branch() {
        let unit = json_of(&read, LIGHTNING_UNIT).unwrap();
        let (selected, stored) = root_override(&unit).unwrap();
        assert_eq!(selected, None, "doNotInheritRotation false: the override is not applied");
        let want = [0.0, 0.3826834, 0.0, 0.9238795];
        assert!(stored.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "stored override {stored:?}");
        let flagged = serde_json::json!({"c": [{"type": "UnitRootComponent", "doNotInheritRotation": true, "rotationOverride": {"x": 0.0, "y": 0.5, "z": 0.0, "w": 0.75}}]});
        assert_eq!(root_override(&flagged).unwrap().0, Some([0.0, 0.5, 0.0, 0.75]), "the flag selects the override");
    }

    #[test]
    fn hose_schedule() {
        let s = Schedule { first: 9, duration: 40, every: 2, end_len: 6 };
        let f = s.frames();
        assert_eq!(f.len(), 17);
        assert_eq!((f[0], f[1], *f.last().unwrap()), (9, 11, 41));
        assert_eq!(s.mode_end(), 47);
        // A first frame past Param1 gives the one missile.
        assert_eq!(Schedule { first: 50, duration: 40, every: 2, end_len: 6 }.frames(), vec![50]);
    }

    /// A Do event takes the live aim when reported, else keeps the previous target (the standing cast with
    /// no aim report stays on the cast target).
    #[test]
    fn do_events_follow_the_live_aim() {
        let cast = [0.0, 0.0, 30.0];
        let mut t = cast;
        let mut heads = Vec::new();
        for live in [None, Some([0.0, 0.0, 30.0]), Some([30.0, 0.0, 0.0]), None] {
            t = do_target(t, live);
            heads.push(t);
        }
        assert_eq!(heads, vec![cast, cast, [30.0, 0.0, 0.0], [30.0, 0.0, 0.0]], "unmoved cursor = the cast target; after release the last aim stays");
    }

    /// aim through the ticker: missiles created before a turn keep their heading, later ones leave toward the
    /// new aim; without an aim report every missile goes toward the cast target.
    #[test]
    fn hose_ticker_reaims_new_missiles_only() {
        let mut plan = super::super::diabclip::clip_plan(DIAB_LIGHT, DIAB_LIGHT_NAME, "p.particles", 1.2);
        (plan.speed_world_per_s, plan.range_frames) = (62.5, 30.0);
        let release = super::super::super::cast::Release { time: 0.36, bone: "x".into(), offset: [0.0; 3] };
        let cast = CastInput { origin: [0.0; 3], target: [0.0, 0.0, 30.0], facing: [0.0, 0.0, 1.0], release, release_rel: None, clip: "cast_start".into(), clip_s: 0.4, caster: None, grid: None };
        let mut h = Hose { rest: vec![11, 13, 15], n: 1, target: cast.target, seed: Seed { low: 1, high: 0 } };
        let ctx = |f: u32| TickCtx { plan: &plan, cast: &cast, t_s: f as f32 / 25.0, caster_pos: [0.0; 3], caster_active: true, held: true, held_s: 0.0, input_present: true };
        let dir = |u: &EffectUnit| u.motion.path(0.0).1;
        use super::super::inferno::{set_cast_aim, take_face};
        set_cast_aim(None);
        let a = h.frame(11, &ctx(11)).units;
        set_cast_aim(Some([30.0, 0.0, 0.0]));
        let b = h.frame(13, &ctx(13)).units;
        let face = take_face();
        set_cast_aim(None);
        let c = h.frame(15, &ctx(15));
        assert_eq!(dir(&a[0]), [0.0, 0.0, 1.0], "no report: the cast target");
        assert_eq!(dir(&b[0]), [1.0, 0.0, 0.0], "turned: the new aim");
        assert_eq!(face, Some([30.0, 0.0, 0.0]), "Diablo turns to the aim");
        assert_eq!(dir(&c.units[0]), [1.0, 0.0, 0.0], "released: the last aim");
        assert!(c.done);
    }

    /// The D2 seed step and the client velocity pick (Vel + table[roll % 5]).
    #[test]
    fn client_velocity_pick() {
        let mut s = Seed { low: 1, high: 0 };
        assert_eq!(s.roll(), 0x6AC6_90C5);
        assert_eq!(s, Seed { low: 0x6AC6_90C5, high: 0 });
        let mut s = Seed { low: 0xFFFF_FFFF, high: 7 };
        let n = 0xFFFF_FFFFu64 * 0x6AC6_90C5 + 7;
        s.roll();
        assert_eq!(s, Seed { low: n as u32, high: (n >> 32) as u32 });
        // roll 2 picks the offset: replay by hand.
        let mut a = Seed { low: 12345, high: 678 };
        let mut b = a;
        let v = client_vel(&mut a, 20);
        b.roll();
        assert_eq!(v, 20 + CLIENT_VEL_JITTER[(b.roll() % 5) as usize]);
        assert!((17..=20).contains(&v));
        // many casts: every offset of the table occurs, never outside it.
        let mut seen = std::collections::BTreeSet::new();
        let mut s = Seed { low: 99, high: 0 };
        for _ in 0..200 {
            seen.insert(client_vel(&mut s, 20) - 20);
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), vec![-3, -2, -1, 0]);
    }

    #[test]
    fn calc_forms() {
        let mut r = std::collections::BTreeMap::new();
        r.insert("Param1".to_string(), "40".to_string());
        assert_eq!(calc("par1", &r), Ok(40));
        assert_eq!(calc("2", &r), Ok(2));
        assert!(calc("ln12", &r).is_err());
    }

    #[test]
    #[ignore = "reads the installed tables (.local/extracted with data/global/animdata.d2)"]
    fn diab_light_plan_from_the_tables() {
        let (s, p) = tables(&read).unwrap();
        assert_eq!(s, Schedule { first: 9, duration: 40, every: 2, end_len: 6 });
        assert_eq!(p.missile, "diablight");
        assert_eq!((p.vel, p.range_frames), (20, 30.0));
        assert_eq!(p.program, "data/hd/vfx/particles/missiles/diablo_lightning/DiabloLightning_missile.particles");
        assert_eq!(p.offset, [0.0, 6.0, 0.0]);
        let plan = DIAB_LIGHT_SKILL.plan(&read).unwrap();
        // The connected hand lightning of cast_start and cast_loop: one packed unit sub-plan per program.
        let subs: Vec<&str> = plan.subs.iter().map(|s| s.plan.program.as_str()).collect();
        assert_eq!(subs.len(), 2, "{subs:?}");
        assert!(subs.iter().any(|p| p.ends_with("Diablo_lightning_hands.particles")) && subs.iter().any(|p| p.ends_with("Diablo_lightning_hands_loop.particles")), "{subs:?}");
    }
}
