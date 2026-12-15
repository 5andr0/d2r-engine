//! Druid Arctic Blast 230 as a castapi skill (druid, CL1.skill-230).
//!
//! Arctic Blast has the handlers of Sorceress Inferno 41 (skills.txt: srvstfunc 11, srvdofunc 19, cltstfunc 15,
//! cltdofunc 24, `repeat` 1, calc1 `ln12/2`), so it reuses the Inferno port ([`super::inferno`]): the creation
//! range `ln12/2` from its own Param1 / Param2, the row's Vel, and the held channel (one more stream missile every
//! two game frames while the button is held). Sources: installed skills.txt / missiles.txt / missiles.json;
//! D2MOO `SKILLS_SrvSt11_Inferno_ArcticBlast` / `SKILLS_SrvDo019_Inferno_ArcticBlast` (legacy code reconstruction).
//!
//! The client do function 24 creates `cltmissilea` (arcticblast1 -> `expansion_arctic_blast_ice`) or `cltmissileb`
//! (arcticblast2 -> `expansion_arctic_blast_ice_2`) by the client RNG; the pick order here is a seed step from the
//! cast (HYPOTHESIS, as the Inferno port). The first missile at the release is `srvmissilea` (the table chain).
//! Mechanics (cold damage, mana per request) belong to the ES overhaul: not run. `D2R_ARCTIC_BLAST=0` off.
use super::super::cast::{caster_plan, hd_missile, int, json_of, tsv_rows, missile_unit_plan, Creation, MissilePlan, Read, SubPlan, SubRole, MISSILES_JSON, MISSILES_TXT};
use super::inferno::{aim_dir, aim_on, cast_aim, inferno_plan, set_face, turn_y, Channel, REPEAT_FRAMES};
use super::{CastInput, CastSkill, CastTicker, TickCtx, TickOut, EffectUnit};

pub const ARCTIC_BLAST: u32 = 230;
pub const OFF_ENV_ARCTIC_BLAST: &str = "D2R_ARCTIC_BLAST";
const NAME: &str = "Arctic Blast";

pub const ARCTIC_BLAST_SOURCES: &[&str] = &[
    "skills.txt 230 (handlers 11 / 19 / 15 / 24 as Inferno 41, repeat 1, calc1 ln12/2)",
    "Inferno port (sorcfire: range, Vel, held channel)",
    "missiles.json arcticblast_1 / arcticblast_2",
];

/// The plan: `srvmissilea` with the Inferno range rule, plus `cltmissileb` as a placed unit (bound at start).
pub fn arctic_plan(read: Read) -> std::result::Result<MissilePlan, String> {
    let (mut plan, s) = inferno_plan(read, ARCTIC_BLAST, NAME)?;
    if let Some(b) = s.get("cltmissileb").filter(|v| !v.is_empty() && **v != plan.missile) {
        let missiles = tsv_rows(&read(MISSILES_TXT)?);
        let map = json_of(read, MISSILES_JSON)?;
        let m = missiles.iter().find(|r| r.get("Missile") == Some(b)).ok_or(format!("missiles.txt has no row {b}"))?;
        hd_missile(&map, b).ok_or(format!("{MISSILES_JSON}: no entry for {b}"))?;
        let mut pb = missile_unit_plan(read, &map, m, ARCTIC_BLAST, NAME, Creation::Single, 0)?;
        pb.range_frames = plan.range_frames;
        plan.subs.push(SubPlan { role: SubRole::Unit, plan: pb });
    }
    match caster_plan(read, &s) {
        Ok(c) => plan.caster = c,
        Err(e) => plan.caster_withheld = Some(e),
    }
    // Client start function 15 (redivivus D2Client
    // `Skills_CltStFunc_ApplyInfernoState`, legacy code reconstruction) adds the row's `prgoverlay` to the caster
    // (`GFX_AddOverlayToUnit(pUnit, prgoverlay, 2, ...)`) while the channel state is not set yet, so the first
    // press of a hold draws `arctic_blast_cast`. Played as the cast overlay at the cast start (HYPOTHESIS: the
    // overlay clock of mode 2 is not modelled). `D2R_ARCTIC_PRGOVERLAY=0` off.
    if plan.caster.is_none() && prgoverlay_on() {
        if let Some(c) = prgoverlay_caster(read, &s) {
            match c {
                Ok(c) => plan.caster = c,
                Err(e) => plan.caster_withheld = Some(e),
            }
        }
    }
    if int(&s, "repeat") != Some(1) {
        return Err(format!("{NAME} repeat is not 1"));
    }
    Ok(plan)
}

pub const OFF_ENV_PRGOVERLAY: &str = "D2R_ARCTIC_PRGOVERLAY";

pub fn prgoverlay_on() -> bool {
    std::env::var(OFF_ENV_PRGOVERLAY).map_or(true, |v| v != "0")
}

/// The caster overlay of a skills.txt row with client start function 15 and a `prgoverlay` (None: not such a row).
/// The overlay resolves as a `castoverlay` of the row's class (druid, then common overlay folders).
pub fn prgoverlay_caster(read: Read, s: &std::collections::BTreeMap<String, String>) -> Option<std::result::Result<Option<super::super::cast::CasterPlan>, String>> {
    if int(s, "cltstfunc") != Some(15) {
        return None;
    }
    let overlay = s.get("prgoverlay").filter(|v| !v.is_empty())?;
    let mut row = s.clone();
    row.insert("castoverlay".into(), overlay.clone());
    Some(caster_plan(read, &row))
}

/// D2 seed step (lo * 0x6AC690C5 + hi), the client pick of cltmissilea (even) or cltmissileb (odd).
fn roll(seed: &mut u64) -> u32 {
    *seed = (*seed & 0xffff_ffff) * 0x6AC6_90C5 + (*seed >> 32);
    *seed as u32
}

pub struct ArcticTicker {
    channel: Channel,
    seed: u64,
    shots: usize,
}

impl CastTicker for ArcticTicker {
    fn frame(&mut self, frame: u32, ctx: &TickCtx) -> TickOut {
        let (fire, done) = self.channel.frame(frame, ctx.held, ctx.input_present);
        let mut out = TickOut { units: Vec::new(), done };
        if fire {
            let (plan, cast) = (ctx.plan, ctx.cast);
            let pick = if roll(&mut self.seed) & 1 == 1 { plan.subs.iter().find(|s| s.role == SubRole::Unit).map(|s| &s.plan) } else { None };
            let p = pick.unwrap_or(plan);
            let aim = if aim_on() { cast_aim() } else { None };
            let dir = aim.map_or(cast.facing, |a| aim_dir(ctx.caster_pos, a, cast.facing));
            let rel = turn_y(cast.release_rel.unwrap_or([0.0; 3]), cast.facing, dir);
            if let Some(a) = aim {
                set_face(a);
            }
            let mut u = EffectUnit::missile(p, cast, ctx.caster_pos, dir, 0.0);
            u.delay_s = 0.0;
            u.track = p.track_transition.map(|tt| (tt, rel));
            u.label = format!("Arctic Blast {} (held)", p.missile);
            if self.shots == 0 {
                u.policies = vec![
                    format!("held channel as Inferno: one more stream missile every {REPEAT_FRAMES} game frames from the release while held; cltmissilea / cltmissileb by a seed step from the cast (HYPOTHESIS); no damage, no mana (ES overhaul)"),
                ];
            }
            self.shots += 1;
            out.units.push(u);
        }
        out
    }
}

pub struct ArcticBlast;
pub static ARCTIC_BLAST_SKILL: ArcticBlast = ArcticBlast;

impl CastSkill for ArcticBlast {
    fn id(&self) -> u32 {
        ARCTIC_BLAST
    }
    fn sources(&self) -> &'static [&'static str] {
        ARCTIC_BLAST_SOURCES
    }
    fn off_switch(&self) -> Option<(&'static str, &'static str)> {
        Some((OFF_ENV_ARCTIC_BLAST, "turned off by D2R_ARCTIC_BLAST=0"))
    }
    fn plan(&self, read: Read) -> std::result::Result<MissilePlan, String> {
        arctic_plan(read)
    }
    fn ticker(&self, _plan: &MissilePlan, cast: &CastInput) -> Option<Box<dyn CastTicker>> {
        let release_frame = (cast.release.time.max(0.0) * super::super::diablo::CLASSIC_HZ).ceil() as u32;
        let seed = (cast.origin[0].to_bits() as u64) ^ ((cast.origin[2].to_bits() as u64) << 32) | 1;
        Some(Box::new(ArcticTicker { channel: Channel { release_frame }, seed, shots: 0 }))
    }
}
