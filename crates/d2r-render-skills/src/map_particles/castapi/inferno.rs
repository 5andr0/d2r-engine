//! Inferno (skills.txt 41) as a castapi skill: a port from native channel and packet studies.
//!
//! Ported work (wiki/Skills/Sorceress/041-Inferno, wiki/Technical/Inferno source channel and packets):
//! - Flame missile: `srvmissilea` infernoflame1 (60; the unit RNG picks 60 or 61, both map through the native alias
//!   `infernoflameN -> infernoflame_N` to `flamethrower` / `flamethrower_2`). For source skill Inferno
//!   both select the default-filter entity `entity_vfx` = `vfx_flamethrower.particles`, offset (0, 4, 0), with
//!   TrackReleasePoint; so the RNG pick changes no visual.
//! - Creation range: `calc1` = `ln12/2` = (Param1 + (lvl - 1) * Param2) / 2, min 1 (native caller formula binding,
//!   levels 0/1/2/3/6/20/60/99 -> 1/17/19/20/25/46/106/164); the creator writes total = remaining = 17 frames at
//!   level 1 (680 ms timer) and overrides the row Range 30.
//! - Motion: the row's Vel 12 (native path velocity 2304, max 3072, acceleration 0), basic missile toward the target.
//! - Channel sequence (native sequence control): the release event at sequence point 10 makes the first request; while the
//!   channel is HELD the sequence rewinds to point 8 (one request per two sequence units); at sequence speed 256
//!   the next request is due two game-counter units later.
//! - Channel repeat ([`InfernoTicker`], tick + held): the first flame at the release (the table chain);
//!   then, while `TickCtx::held`, one more flame every 2 game frames from the release (k = 2, 4, ...); the
//!   ticker ends at the first frame the button is up. Without an input side (`input_present` false: headless
//!   without "rmb_held", hook not installed) one press = one flame (as before).
//!
//! Host policies and open differences (first-cast console line):
//! - game counter = the 25 Hz game frame (HYPOTHESIS, as cast); sequence speed 256 (control input);
//! - repeat flames start at the caster's current root plus the release-bone offset of the cast (turned with the aim);
//! - held aim: each flame request
//!   aims at the CURRENT cursor ground point the input side reports ([`set_cast_aim`]). SOURCE classic: every
//!   repeat is a new cast to coords (D2MOO `PLRMODE_StartXY_AttackCastThrowKickSpecialSequence` ->
//!   `PathSetTargetPos`), and `SKILLS_DoInferno` aims at the unit's current target position. The caster turns to
//!   it ([`take_face`], HYPOTHESIS: D2 path-direction convention; the direction code is not in the pinned
//!   subset). Without a report the cast facing is kept. Off: `D2R_INFERNO_AIM=0` (the fixed cast facing);
//! - the channel runs only for a skills.txt row with `repeat` = 1 (the held-skill column; generic: Arctic Blast 230
//!   has the same column and handlers);
//! - the server refresh +7 / start +20 expiry are not run (the button state ends the channel);
//! - flame heading: the cast facing toward the target, from the release bone with the entity TrackReleasePoint
//!   (as the table missiles); the host-axis dependency of two packet layers is UNRESOLVED;
//! - 25 Hz missile clock (cast); light: missiles.txt Light 5 through light1124 (as the table missiles);
//! - skill level 1 (AUTHORED); no damage, no sound (sound).
use super::super::cast::{caster_plan, hd_missile, int, json_of, tsv_rows, missile_unit_plan, Creation, MissilePlan, Read, MISSILES_JSON, MISSILES_TXT, SKILLS_TXT, SKILL_LEVEL};
use super::{CastInput, CastSkill, CastTicker, TickCtx, TickOut, EffectUnit};
use std::collections::BTreeMap;

pub const INFERNO: u32 = 41;
pub const OFF_ENV_INFERNO: &str = "D2R_INFERNO";

pub const INFERNO_SOURCES: &[&str] = &[
    "Inferno (native seconds / level-one range)",
    "Inferno source channel and packets (native range and component progress)",
    "original behaviour (creator inputs: 17 / 680 / 17 at level 1)",
    "host timing control in seconds and render manifest for the 17-frame packet (4K)",
    "isolated packet component recording (HD)",
];

/// `ln12/2` with (Param1, Param2) at level `lvl`, min 1.
pub fn inferno_range(lvl: i32, p1: i32, p2: i32) -> i32 {
    let ln12 = if lvl <= 0 { 0 } else { p1 + (lvl - 1) * p2 };
    (ln12 / 2).max(1)
}

pub fn inferno_plan(read: Read, skill: u32, name: &str) -> std::result::Result<(MissilePlan, BTreeMap<String, String>), String> {
    let skills = tsv_rows(&read(SKILLS_TXT)?);
    let s = skills.iter().find(|r| int(r, "*Id") == Some(skill as i32)).ok_or(format!("skills.txt has no row {skill}"))?.clone();
    if int(&s, "srvdofunc") != Some(19) {
        return Err(format!("{name} srvdofunc {:?} (only 19 ported)", int(&s, "srvdofunc")));
    }
    let calc = s.get("calc1").map(|c| c.replace(' ', "")).unwrap_or_default();
    if calc != "ln12/2" {
        return Err(format!("{name} calc1 {calc:?} (ln12/2 ported)"));
    }
    let range = inferno_range(SKILL_LEVEL, int(&s, "Param1").unwrap_or(0), int(&s, "Param2").unwrap_or(0));
    let flame = s.get("srvmissilea").filter(|v| !v.is_empty()).ok_or(format!("{name} srvmissilea"))?.clone();
    let missiles = tsv_rows(&read(MISSILES_TXT)?);
    let m = missiles.iter().find(|r| r.get("Missile") == Some(&flame)).ok_or(format!("missiles.txt has no row {flame}"))?;
    let map = json_of(read, MISSILES_JSON)?;
    hd_missile(&map, &flame).ok_or(format!("{MISSILES_JSON}: no entry for {flame}"))?;
    let mut plan = missile_unit_plan(read, &map, m, skill, name, Creation::Single, 0)?;
    plan.range_frames = range as f32;
    Ok((plan, s))
}

/// Game frames between two flame requests while held (native sequence controls: two units at speed 256).
pub const REPEAT_FRAMES: u32 = 2;

/// The held repeat of one cast: game frame `frame`, button state -> (request a flame, done).
#[derive(Clone, Debug)]
pub struct Channel {
    pub release_frame: u32,
}
impl Channel {
    pub fn frame(&self, frame: u32, held: bool, input_present: bool) -> (bool, bool) {
        if !input_present {
            return (false, true);
        }
        if frame < self.release_frame {
            // Released before the first request: that request still comes from the cast (table chain).
            return (false, !held);
        }
        if !held {
            return (false, true);
        }
        let k = frame - self.release_frame;
        (k > 0 && k % REPEAT_FRAMES == 0, false)
    }
}

/// The live aim point (cursor ground point, world floor space) the input side reports every viewer
/// frame while the cast button is held (`None` = no point, e.g. the cursor is off the ground).
static AIM: std::sync::Mutex<Option<[f32; 3]>> = std::sync::Mutex::new(None);
/// The aim point of the last flame request, for the caster's facing (taken once by the host).
static FACE: std::sync::Mutex<Option<[f32; 3]>> = std::sync::Mutex::new(None);
/// skills.txt `repeat` of the plan read (the held-skill column).
static REPEAT: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);
pub const OFF_ENV_AIM: &str = "D2R_INFERNO_AIM";

/// The cursor's ground
/// point while the cast button is held, else `None`.
pub fn set_cast_aim(aim: Option<[f32; 3]>) {
    if let Ok(mut g) = AIM.lock() {
        *g = aim;
    }
}
/// The last [`set_cast_aim`] report.
pub fn cast_aim() -> Option<[f32; 3]> {
    AIM.lock().ok().and_then(|g| *g)
}
/// The point the caster turns to after a held flame request (`actor.face`), once.
pub fn take_face() -> Option<[f32; 3]> {
    FACE.lock().ok().and_then(|mut g| g.take())
}
/// Another held stream (DiabLight 193) hands the point its caster turns to, taken by the
/// same host line as the Inferno flames ([`take_face`]).
pub fn set_face(a: [f32; 3]) {
    if let Ok(mut g) = FACE.lock() {
        *g = Some(a);
    }
}
/// The live aim is on unless `D2R_INFERNO_AIM=0`.
pub fn aim_on() -> bool {
    std::env::var(OFF_ENV_AIM).map_or(true, |v| v != "0")
}
/// Flight direction from `from` to `aim` on the floor plane (y 0, unit length); `fallback` when they coincide.
pub fn aim_dir(from: [f32; 3], aim: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let (dx, dz) = (aim[0] - from[0], aim[2] - from[2]);
    let l = (dx * dx + dz * dz).sqrt();
    if l < 1e-4 {
        fallback
    } else {
        [dx / l, 0.0, dz / l]
    }
}
/// `v` turned about +Y by the angle from floor direction `from` to floor direction `to` (the release offset turns
/// with the caster).
pub fn turn_y(v: [f32; 3], from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    let (c, s) = (from[0] * to[0] + from[2] * to[2], from[2] * to[0] - from[0] * to[2]);
    [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c]
}

/// tick ticker of one Inferno cast.
pub struct InfernoTicker {
    pub channel: Channel,
    pub flames: usize,
}
impl CastTicker for InfernoTicker {
    fn frame(&mut self, frame: u32, ctx: &TickCtx) -> TickOut {
        let (fire, done) = self.channel.frame(frame, ctx.held, ctx.input_present);
        // From the release, each held game frame is one start request (gate, charge,
        // state); a refused request pauses the flames while held, a get-hit or the button up ends the channel.
        let (fire, done) = if frame >= self.channel.release_frame || done {
            crate::classfx::inferno::frame(ctx.held, fire, done)
        } else {
            (fire, done)
        };
        let mut out = TickOut { units: Vec::new(), done };
        if fire {
            let (plan, cast) = (ctx.plan, ctx.cast);
            let aim = if aim_on() { cast_aim() } else { None };
            let dir = aim.map_or(cast.facing, |a| aim_dir(ctx.caster_pos, a, cast.facing));
            let rel = turn_y(cast.release_rel.unwrap_or([0.0; 3]), cast.facing, dir);
            if let (Some(a), Ok(mut g)) = (aim, FACE.lock()) {
                *g = Some(a);
            }
            let mut u = EffectUnit::missile(plan, cast, ctx.caster_pos, dir, 0.0);
            u.delay_s = 0.0;
            u.track = plan.track_transition.map(|tt| (tt, rel));
            u.label = "Inferno flame (held)".into();
            if self.flames == 0 {
                u.policies = vec![
                    format!("held channel: one more {} every {REPEAT_FRAMES} game frames from the release while the cast button is held (PORT native rewind to point 8, two units at speed 256; game counter = 25 Hz frame HYPOTHESIS); ends when the button is up (held)", plan.missile),
                    if aim_on() { "repeat flames: aimed at the cursor ground point of this request (SOURCE classic: each repeat is a cast to coords, DoInferno aims at the current target; heldaim), from the caster's current root + the release-bone offset turned with the aim; the caster turns to it (HYPOTHESIS); no report = the cast facing".into() } else { "repeat flames: along the cast facing (D2R_INFERNO_AIM=0)".into() },
                    "refresh +7 / start +20 expiry not run (the button state ends the channel); mana per request not applied (no mana pool)".into(),
                ];
                // The start gate, frame charge, interrupt and state window line.
                if let Some(line) = crate::classfx::inferno::policy() {
                    u.policies[2] = line;
                }
            }
            self.flames += 1;
            out.units.push(u);
        }
        out
    }
}

pub struct Inferno;
pub static INFERNO_SKILL: Inferno = Inferno;

impl CastSkill for Inferno {
    fn id(&self) -> u32 {
        INFERNO
    }
    fn sources(&self) -> &'static [&'static str] {
        INFERNO_SOURCES
    }
    fn off_switch(&self) -> Option<(&'static str, &'static str)> {
        Some((OFF_ENV_INFERNO, "turned off by D2R_INFERNO=0"))
    }
    fn plan(&self, read: Read) -> std::result::Result<MissilePlan, String> {
        let (mut plan, s) = inferno_plan(read, INFERNO, "Inferno")?;
        // Ordinary Play creates at the host rank (calc1 ln12/2 at D2R_SKILL_LEVEL).
        if let Some((_, range)) = crate::classfx::inferno::rank_range(&s) {
            plan.range_frames = range as f32;
        }
        if let Ok(mut g) = REPEAT.lock() {
            *g = Some(int(&s, "repeat") == Some(1));
        }
        match caster_plan(read, &s) {
            Ok(c) => plan.caster = c,
            Err(e) => plan.caster_withheld = Some(e),
        }
        Ok(plan)
    }
    fn spawn(&self, _plan: &MissilePlan, _cast: &CastInput) -> Option<std::result::Result<Vec<EffectUnit>, String>> {
        // The start gate and charge; None = the table chain builds the first flame.
        crate::classfx::inferno::start(INFERNO)
    }
    fn ticker(&self, _plan: &MissilePlan, cast: &CastInput) -> Option<Box<dyn CastTicker>> {
        // The held channel is the skills.txt `repeat` column (1 = the button repeats the skill); without it one
        // press = one flame (the table chain).
        if REPEAT.lock().ok().and_then(|g| *g) == Some(false) {
            return None;
        }
        let release_frame = (cast.release.time.max(0.0) * super::super::diablo::CLASSIC_HZ).ceil() as u32;
        Some(Box::new(InfernoTicker { channel: Channel { release_frame }, flames: 0 }))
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

    #[test]
    fn range_matches_the_native_caller_formula() {
        let got: Vec<i32> = [0, 1, 2, 3, 6, 20, 60, 99].iter().map(|&l| inferno_range(l, 35, 3)).collect();
        assert_eq!(got, vec![1, 17, 19, 20, 25, 46, 106, 164]);
    }

    #[test]
    fn channel_repeats_every_two_frames_while_held() {
        let c = Channel { release_frame: 5 };
        // held frames 1..=10, released at 11.
        let got: Vec<(bool, bool)> = (1..=11).map(|f| c.frame(f, f <= 10, true)).collect();
        let fires: Vec<u32> = (1..=11).filter(|&f| got[f as usize - 1].0).collect();
        assert_eq!(fires, vec![7, 9]);
        assert_eq!(got[10], (false, true));
        assert!(got[..10].iter().all(|g| !g.1));
        // no input side: one flame per press, the ticker ends at once.
        assert_eq!(c.frame(1, false, false), (false, true));
        // released before the release frame: done, no repeat.
        assert_eq!(c.frame(2, false, true), (false, true));
    }

    #[test]
    fn aim_turns_the_flight_and_the_release_offset() {
        let d = aim_dir([0.0, 0.0, 0.0], [3.0, 7.0, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(d, [1.0, 0.0, 0.0]);
        assert_eq!(aim_dir([1.0, 0.0, 1.0], [1.0, 2.0, 1.0], [0.0, 0.0, 1.0]), [0.0, 0.0, 1.0], "aim on the caster keeps the facing");
        // a release offset 2 ahead along +Z, turned to +X: 2 ahead along +X (height kept).
        let r = turn_y([0.0, 4.0, 2.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        assert!((r[0] - 2.0).abs() < 1e-6 && (r[1] - 4.0).abs() < 1e-6 && r[2].abs() < 1e-6, "{r:?}");
        // the same direction: unchanged; turning back restores it.
        assert_eq!(turn_y([0.5, 1.0, 2.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]), [0.5, 1.0, 2.0]);
        let back = turn_y(r, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert!((back[2] - 2.0).abs() < 1e-6 && back[0].abs() < 1e-6, "{back:?}");
    }

    /// The held column: Inferno 41 and Arctic Blast 230 have `repeat` 1 and the same handlers 11 / 19 / 15 / 24.
    #[test]
    #[ignore = "reads the installed tables (.local/extracted)"]
    fn held_column_from_the_tables() {
        let skills = tsv_rows(&read(SKILLS_TXT).unwrap());
        let row = |id: i32| skills.iter().find(|r| int(r, "*Id") == Some(id)).unwrap();
        for id in [41, 230] {
            let r = row(id);
            assert_eq!(int(r, "repeat"), Some(1), "{id}");
            assert_eq!((int(r, "srvstfunc"), int(r, "srvdofunc"), int(r, "cltstfunc"), int(r, "cltdofunc")), (Some(11), Some(19), Some(15), Some(24)), "{id}");
        }
        assert_eq!((int(row(41), "seqnum"), int(row(41), "seqinput")), (Some(6), Some(10)));
        INFERNO_SKILL.plan(&read).unwrap();
        assert_eq!(*REPEAT.lock().unwrap(), Some(true));
    }

    #[test]
    #[ignore = "reads the installed tables (.local/extracted)"]
    fn inferno_plan_from_the_tables() {
        let (plan, _) = inferno_plan(&read, INFERNO, "Inferno").unwrap();
        assert_eq!(plan.missile, "infernoflame1");
        assert_eq!(plan.range_frames, 17.0);
        assert_eq!(plan.vel, 12);
        assert_eq!(plan.program, "data/hd/vfx/particles/missiles/flamethrower/vfx_flamethrower.particles");
        assert_eq!(plan.offset, [0.0, 4.0, 0.0]);
        assert!(INFERNO_SKILL.plan(&read).is_ok());
    }
}
