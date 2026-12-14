//! Fire Bolt (skills.txt 36): the worked example of a castapi skill file.
//!
//! Fire Bolt is fully covered by the table chain, so this file only names the skill and its sources; every
//! other [`CastSkill`] method keeps its default:
//! - `plan`: `plan` -> skills.txt row 36 (no srvdofunc = classic default creation, one missile toward the
//!   target), missiles.txt `firebolt` (pSrvDoFunc 1, Vel, Range), missiles.json -> `firebolt` entity ->
//!   `vfx_firebolt_trail` program + TrackReleasePoint, skills.txt castoverlay `fire_cast_1`.
//! - `pack_host`: `EffectFlight` (the program flies along +Z at the missile speed up to its Range while packed).
//! - `spawn`: the table chain (straight missile from the release point, TrackReleasePoint blend, caster overlay).
//!
//! A skill whose motion is not the table chain overrides `spawn` (and `plan` for extra programs). Sketch of a
//! stationary ground effect at the target that emits for its Range (as a new skill file would write it):
//!
//! ```ignore
//! fn plan(&self, read: Read) -> Result<MissilePlan, String> {
//!     let mut p = cast::plan(read, self.id())?;             // or build rows with cast::missile_unit_plan
//!     p.subs.push(castapi::unit_sub(ground_row_plan));     // extra program: packed + bound at start
//!     Ok(p)
//! }
//! fn spawn(&self, plan: &MissilePlan, cast: &CastInput) -> Option<Result<Vec<EffectUnit>, String>> {
//!     let ground = &plan.subs[0].plan;
//!     let mut u = EffectUnit::ground(ground, cast, cast.target, 0.0, ground.range_s());
//!     u.policies.push("placement: at the target point (SOURCE: skill definition)".into());
//!     Some(Ok(vec![u]))
//! }
//! ```
use super::CastSkill;

pub struct FireBolt;

/// Fire Bolt documentation and reference checks listed in the cast report.
pub const FIRE_BOLT_SOURCES: &[&str] = &[
    "Fire Bolt",
    "Missile movement and effect termination",
    "Timing and skill levels",
    "Weapon pose families",
    "Fire Ball flight and impact (TrackReleasePoint blend)",
    "Skill casts",
    "Fire projectile cast stage (axis0 and axis0-owner sequences)",
    "Missile speed comparison",
    "Fire Bolt verification results",
];

pub static FIRE_BOLT: FireBolt = FireBolt;

impl CastSkill for FireBolt {
    fn id(&self) -> u32 {
        36
    }
    fn sources(&self) -> &'static [&'static str] {
        FIRE_BOLT_SOURCES
    }
}
