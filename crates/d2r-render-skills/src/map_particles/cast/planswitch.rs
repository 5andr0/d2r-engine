//! prep planswitch: cast entry key tokens for the plan switches that are read on every call.
//!
//! The cast entry key (`CastSorc::params`) names the skill list and many switch tokens. A few switches read
//! during planning are named by no token, yet they change which plans (and so which bundles) the entry packs:
//!
//! - `D2R_MONFX_CASTOVERLAY=0`: no monster cast overlay plans. `castoverlay::pack_plans` runs for every
//!   entry, whatever the skill list.
//! - `D2R_MONFX_ENCHANT=0`: no unique-monster enchant plans (`enchant::enchant_plans`, every entry).
//! - `D2R_MONFX_CURSE=0`: no curse umod overlays. They are packed inside the enchant plans, so the switch
//!   changes the plans only while the enchant plans are on.
//! - `D2R_STORM_STRIKE_PACK=0`: Thunder Storm's (57) strike plan is packed under the default EffectFlight host
//!   instead of `StrikeFall` (`casteronly::pack_host`). This changes the job only when 57 is in the list.
//! - `D2R_DIABCLIP=0` / `D2R_DIABOBJFX=0` / `D2R_DIABCONNECT=0`: the clip-event sub-plans of the
//!   Diablo skills that call `diabclip::plan_clip` ([`CLIP_SKILLS`]). This changes plans only when one
//!   of those skills is in the list. With clips off, the event switches change nothing.
//!
//! Without a token, two conversions with different plan sets get one key, and the second replays the first's
//! bundles. Each token below comes from the plans the preparer actually selects: the family runs for this skill list
//! (always for the monster families; for the listed skills otherwise), and the switch accessor the planner itself
//! calls decides its state. The token names the plan family that is left out, not the environment text.
//!
//! P17 (plan-key generation 2, [`PLAN_KEY_GENERATION`]): every build before planswitch keyed the entry without
//! these tokens, so an entry it packed with a family off sits under the same identity as one it packed with every
//! family on. The entry metadata does not tell them apart for the viewer's skill list:
//! - ENTRY.json records kind, version, the params sha256, the inputs read and the outputs. Its params sha256 is the
//!   identity (equal for both), and its input and output lists can only be compared with a fresh plan.
//! - `cast-report.json` names one row per packed program by plan key. The monster families have their own key
//!   ranges (`CASTOVERLAY_KEY_BASE`, `ENCHANT_KEY_BASE`, `CURSE_KEY_BASE`), so their rows show whether
//!   they were packed. The Thunder Storm strike host (EffectFlight or `StrikeFall`) is not recorded, and the Diablo
//!   clip, object-effect and connected sub-plans are rows under the skill's own key with no clip marker.
//!
//! `admitted()` holds Thunder Storm and the Diablo clip skills, so no viewer entry of that shared identity can be
//! proven to be a default-state entry. The default state therefore names itself with [`DEFAULT_STATE_TOKEN`]
//! (in place of an empty string), and its key never equals a key an earlier build wrote:
//! - Old entries stay where they are. Older executables keep finding their own entries, and published folders are
//!   never rewritten. No purge is needed: this build never looks up the shared identity.
//! - A key with a family off keeps the planswitch token it had (9cc2325bc): those entries were keyed
//!   correctly, so they are identifiable and are reused.
//! - Only the configurations whose key equalled a pre-planswitch key move: the default viewer (it had moved
//!   already by ` wrist-tracks2`), `D2R_WRIST_CAPACITY=0`, `D2R_MONSTER_MISSILES=0`, and builds without
//!   map-viewer. Each converts once; `link` hard-links every bundle whose bytes are unchanged.
//!
//! Already keyed elsewhere, so not repeated here:
//! - `D2R_MONFX_IMPACT` and `D2R_MONFX_CLIP` (`monfx::params` through `params`);
//! - `D2R_SHATTER` (`shatter::params` through `atlas_sa_params`);
//! - per-skill off switches (they remove the skill from the admitted list, so the list differs).
//!
//! Read at start only, not at pack time, so not keyed:
//! - `D2R_MONFX_MODELMISSILE` (`start_rows`, the launch drain);
//! - the HOST TEST switches `D2R_MONFX_CASTOVERLAY_TEST`, `D2R_MONFX_ENCHANT_TEST` and
//!   `D2R_MONFX_MODELMISSILE_TEST`.

use crate::map_particles::castapi::{
    castoverlay, casteronly, curse, diabclip, diabcold::DIAB_COLD, diablight::DIAB_LIGHT, diabprison::DIAB_PRISON,
    diabwall::DIAB_WALL, enchant, primefirewall::PRIME_FIREWALL,
};

/// The Diablo skills whose plans add clip-event sub-plans (`diabclip::plan_clip` callers).
pub const CLIP_SKILLS: [u32; 5] = [PRIME_FIREWALL, DIAB_LIGHT, DIAB_COLD, DIAB_WALL, DIAB_PRISON];
/// Thunder Storm (`casteronly`: the strike pack host is chosen for skill 57).
pub const THUNDER_STORM: u32 = 57;

/// The state of the plan switches, as the planners read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanSwitches {
    pub castoverlay: bool,
    pub enchant: bool,
    pub curse: bool,
    pub storm_strike_pack: bool,
    pub diab_clip: bool,
    pub diab_objfx: bool,
    pub diab_connect: bool,
}

impl PlanSwitches {
    /// Every switch on: the default configuration.
    pub const DEFAULT: Self = Self { castoverlay: true, enchant: true, curse: true, storm_strike_pack: true, diab_clip: true, diab_objfx: true, diab_connect: true };

    /// The values the planners use now: each owner's own accessor, read the way the planner reads it.
    pub fn effective() -> Self {
        Self {
            castoverlay: castoverlay::castoverlay_on(),
            enchant: enchant::enchant_on(),
            curse: curse::curse_on(),
            storm_strike_pack: casteronly::strike_pack_on(),
            diab_clip: diabclip::clip_on(),
            diab_objfx: diabclip::objfx_on(),
            diab_connect: diabclip::connected_on(),
        }
    }

    /// The key tokens for the skill list `skills`: one per plan family that this list packs and that is turned off.
    /// Empty in the default configuration.
    pub fn params(&self, skills: &[u32]) -> String {
        let mut off: Vec<&str> = Vec::new();
        if !self.castoverlay {
            off.push("monfx-castoverlay");
        }
        if !self.enchant {
            off.push("monfx-enchant");
        } else if !self.curse {
            off.push("monfx-curse");
        }
        if !self.storm_strike_pack && skills.contains(&THUNDER_STORM) {
            off.push("storm-strike-pack");
        }
        if skills.iter().any(|s| CLIP_SKILLS.contains(s)) {
            if !self.diab_clip {
                off.push("diabclip");
            } else {
                if !self.diab_objfx {
                    off.push("diabobjfx");
                }
                if !self.diab_connect {
                    off.push("diabconnect");
                }
            }
        }
        off.iter().map(|f| format!(" plan-off:{f}")).collect()
    }
}

/// Plan-key generation of the cast entry. 1: no plan tokens (every build before planswitch), so an entry packed
/// with a family off shares the default key. 2: the families left out are named (planswitch), and so is the
/// default state ([`DEFAULT_STATE_TOKEN`]). Raise it only if a token's meaning changes.
pub const PLAN_KEY_GENERATION: u32 = 2;
/// The key token of the default state (no family left out for this list). It keeps the default key apart from the
/// generation-1 key, which pre-planswitch builds also used for entries packed with a family off.
pub const DEFAULT_STATE_TOKEN: &str = " plan-switches2";

/// The cast entry tokens of switch state `s` for `skills`: the families left out, or [`DEFAULT_STATE_TOKEN`]
/// when the list packs every family it has.
pub fn keyed(s: &PlanSwitches, skills: &[u32]) -> String {
    let off = s.params(skills);
    if off.is_empty() { DEFAULT_STATE_TOKEN.to_string() } else { off }
}

/// The tokens of the effective switch state for `skills`.
pub fn params(skills: &[u32]) -> String {
    keyed(&PlanSwitches::effective(), skills)
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: PlanSwitches = PlanSwitches::DEFAULT;

    /// The default state gives no token for any list, so default keys are unchanged.
    #[test]
    fn default_switches_add_no_token() {
        for skills in [vec![], vec![36, 47, 57], CLIP_SKILLS.to_vec(), super::super::admitted()] {
            assert_eq!(D.params(&skills), "", "{skills:?}");
        }
    }

    /// The concrete input pair. The list [36] (Fire Bolt) packs the same plans with the enchant plans on and off,
    /// except the enchant family. Before planswitch both states gave one key; now the keys differ by a token.
    #[test]
    fn plan_families_split_the_key_only_where_their_plans_are_packed() {
        let fire_bolt = [36u32];
        assert_ne!(D.params(&fire_bolt), PlanSwitches { enchant: false, ..D }.params(&fire_bolt));
        assert_eq!(PlanSwitches { enchant: false, ..D }.params(&fire_bolt), " plan-off:monfx-enchant");
        assert_eq!(PlanSwitches { castoverlay: false, ..D }.params(&fire_bolt), " plan-off:monfx-castoverlay");
        // The curse plans live inside the enchant plans: with the enchant plans off the curse switch changes nothing.
        assert_eq!(PlanSwitches { curse: false, ..D }.params(&fire_bolt), " plan-off:monfx-curse");
        assert_eq!(PlanSwitches { enchant: false, curse: false, ..D }.params(&fire_bolt), " plan-off:monfx-enchant");
        // Skill-scoped families: no token unless the list holds an affected skill.
        assert_eq!(PlanSwitches { storm_strike_pack: false, ..D }.params(&fire_bolt), "");
        assert_eq!(PlanSwitches { storm_strike_pack: false, ..D }.params(&[36, THUNDER_STORM]), " plan-off:storm-strike-pack");
        assert_eq!(PlanSwitches { diab_objfx: false, ..D }.params(&fire_bolt), "");
        assert_eq!(PlanSwitches { diab_objfx: false, diab_connect: false, ..D }.params(&[DIAB_COLD]), " plan-off:diabobjfx plan-off:diabconnect");
        // Clips off: no event sub-plans at all, so the event switches add nothing.
        assert_eq!(PlanSwitches { diab_clip: false, diab_objfx: false, ..D }.params(&[DIAB_LIGHT]), " plan-off:diabclip");
    }

    /// P17: a default-state key never equals a generation-1 key (no plan token), so this build never takes an entry
    /// a pre-planswitch build packed with a family off. Keys with a family off keep their planswitch tokens.
    #[test]
    fn default_state_is_named_and_off_states_keep_their_tokens() {
        assert_eq!(PLAN_KEY_GENERATION, 2);
        assert_eq!(DEFAULT_STATE_TOKEN, format!(" plan-switches{PLAN_KEY_GENERATION}"));
        for skills in [vec![], vec![36, 47, 57], CLIP_SKILLS.to_vec(), super::super::admitted()] {
            assert_eq!(keyed(&D, &skills), DEFAULT_STATE_TOKEN, "{skills:?}");
            assert!(!keyed(&D, &skills).is_empty());
        }
        // A switch whose family this list does not pack: the plans are the default ones, so the key is the default key.
        assert_eq!(keyed(&PlanSwitches { storm_strike_pack: false, ..D }, &[36]), DEFAULT_STATE_TOKEN);
        assert_eq!(keyed(&PlanSwitches { diab_objfx: false, ..D }, &[36]), DEFAULT_STATE_TOKEN);
        // Off states: exactly the tokens 9cc2325bc wrote, so its correctly keyed entries are reused.
        for s in [PlanSwitches { enchant: false, ..D }, PlanSwitches { castoverlay: false, curse: false, ..D }, PlanSwitches { storm_strike_pack: false, ..D }] {
            assert_eq!(keyed(&s, &[36, THUNDER_STORM]), s.params(&[36, THUNDER_STORM]));
            assert!(keyed(&s, &[36, THUNDER_STORM]).starts_with(" plan-off:"));
        }
    }
}
