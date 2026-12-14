//! DiabCold (skills.txt 194, Diablo's cold touch) as a castapi skill (diablo, diabskills).
//!
//! SOURCE: skills.txt 194 `srvdofunc 100` = `SKILLS_SrvDo100_DiabCold` (D2MOO 2eef3a65 SkillMonst.cpp:1470): cold
//! damage with freeze length to the target unit and `srvoverlay` on it; the row has no missile and no overlay,
//! and `stsound diablo_cold_cast`. monstats.txt `diablo` binds it to mode S2 = clip `skill2` (1.9 s).
//!
//! What is drawn: the `skill2` clip's SpawnVFX `vfx_diablo_skill2_fx` on `hand_middle_01_R_JNT` from the cast start
//! ([`super::diabclip`]). The clip's SpawnObjectEffect (`vfx_diablo_skill2_objfx` on unit part rhand) is WITHHELD
//! (unit-part mesh effect, UNRESOLVED). No target damage / freeze (no damage in the viewer).
//!
//! Release: AnimData DIS2HTH event frame 6 (flag 1, attack) at speed 256 = 0.24 s ([`super::diabskills`]); it
//! times only the (not drawn) hit.
use super::super::cast::{int, tsv_rows, MissilePlan, Read, SKILLS_TXT};
use super::diabclip::{clip_plan, clip_units, plan_clip, TIMELINES};
use super::diabskills::{diablo_release_from_tables, remember_release};
use super::{CastInput, CastSkill, EffectUnit};

pub const DIAB_COLD: u32 = 194;
pub const DIAB_COLD_NAME: &str = "DiabCold";
pub const OFF_ENV: &str = "D2R_DIABCOLD";
/// monstats S2 -> state machine clip (map_avatar skill_clip).
pub const CLIP: &str = "skill2";

pub const DIAB_COLD_SOURCES: &[&str] = &[
    "DiabCold (source-indexed, no render acceptance)",
    "Avatars and casts",
    "D2MOO 2eef3a65 (MIT) SkillMonst.cpp SKILLS_SrvDo100_DiabCold",
    "data/hd/character/enemy/diablo/animation/combined.timelines skill2 (SpawnVFX / SpawnObjectEffect)",
    "data/global/animdata.d2 DIS2HTH (release), data/global/excel/monstats.txt diablo",
];

pub struct DiabCold;
pub static DIAB_COLD_SKILL: DiabCold = DiabCold;

impl CastSkill for DiabCold {
    fn id(&self) -> u32 {
        DIAB_COLD
    }
    fn sources(&self) -> &'static [&'static str] {
        DIAB_COLD_SOURCES
    }
    fn off_switch(&self) -> Option<(&'static str, &'static str)> {
        Some((OFF_ENV, "turned off by D2R_DIABCOLD=0"))
    }
    fn plan(&self, read: Read) -> std::result::Result<MissilePlan, String> {
        let skills = tsv_rows(&read(SKILLS_TXT)?);
        let s = skills.iter().find(|r| int(r, "*Id") == Some(DIAB_COLD as i32)).ok_or("skills.txt has no row 194")?;
        if int(s, "srvdofunc") != Some(100) {
            return Err(format!("DiabCold srvdofunc {:?} (only 100 ported)", int(s, "srvdofunc")));
        }
        let (release, _, note) = diablo_release_from_tables(read, DIAB_COLD_NAME)?;
        remember_release(DIAB_COLD, release, note);
        let tl = super::super::cast::json_of(read, TIMELINES)?;
        let (fx, dur) = super::diabclip::clip_fx(&tl, CLIP)?;
        let first = fx.iter().find(|f| f.played()).ok_or(format!("{CLIP}: no playable clip effect"))?;
        // The skill's own program is the clip effect (no missile): the top plan names it, so it packs.
        let mut plan = clip_plan(DIAB_COLD, DIAB_COLD_NAME, &first.program, dur);
        plan_clip(read, &mut plan, CLIP)?;
        Ok(plan)
    }
    fn spawn(&self, plan: &MissilePlan, cast: &CastInput) -> Option<std::result::Result<Vec<EffectUnit>, String>> {
        let (mut units, policies) = clip_units(plan, cast);
        if units.is_empty() {
            return Some(Err(format!("DiabCold: no clip effect to play ({})", policies.join("; "))));
        }
        let mut p = policies;
        p.push(format!("SrvDo100 target damage / freeze / srvoverlay: not drawn (no target damage in the viewer); release {} s = AnimData DIS2HTH (times the hit only); {OFF_ENV}=0 turns the skill off", cast.release.time));
        units[0].policies = p;
        Some(Ok(units))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The DiabCold spawn plays its clip's SpawnVFX with the event's translation offset (diabclip clip units).
    #[test]
    fn spawn_applies_the_clip_translation_offset() {
        use super::super::diabclip::{assert_fixture_offsets, offset_fixture, OFFSET_FIXTURE_LOCK};
        let _g = OFFSET_FIXTURE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (plan, cast) = offset_fixture(0x1210_0194, CLIP);
        let units = DIAB_COLD_SKILL.spawn(&plan, &cast).unwrap().unwrap();
        assert_fixture_offsets(&units);
    }

    fn root() -> std::path::PathBuf {
        std::env::var("D2R_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
    }
    fn read(rel: &str) -> std::result::Result<Vec<u8>, String> {
        d2r_assets::gamefiles::require().read_io(rel).map_err(|e| format!("{rel}: {e}"))
    }

    #[test]
    #[ignore = "reads the installed tables (.local/extracted with data/global/animdata.d2)"]
    fn diab_cold_plan_from_the_tables() {
        let p = DIAB_COLD_SKILL.plan(&read).unwrap();
        // The played skill2 programs (objfx: the hand SpawnObjectEffect plays too, unless turned off).
        let d = "data/hd/vfx/particles/character/enemy/diablo/";
        let mut all: Vec<String> = p.all().into_iter().map(|x| x.program.clone()).collect();
        all.sort();
        let mut want = vec![format!("{d}vfx_diablo_skill2_fx.particles")];
        if super::super::diabclip::objfx_on() {
            want.push(format!("{d}vfx_diablo_skill2_objfx.particles"));
        }
        want.sort();
        assert_eq!(all, want);
        assert!(p.all().iter().any(|x| x.program.ends_with("vfx_diablo_skill2_fx.particles") && (x.range_s() - 1.9).abs() < 1e-5), "skill2_fx lasts the 1.9 s clip");
        let r = super::super::diabskills::diablo_release(crate::map_avatar::AvatarId::Diablo, DIAB_COLD).unwrap();
        assert_eq!(r.0.time, 0.24);
        let pf = super::super::primefirewall::PRIME_FIREWALL_SKILL.plan(&read).unwrap();
        let mut subs: Vec<String> = pf.subs.iter().map(|s| s.plan.program.clone()).collect();
        subs.sort();
        let mut want = vec![format!("{d}vfx_diablo_skill3_fx.particles")];
        if super::super::diabclip::objfx_on() {
            want.extend([format!("{d}vfx_diablo_skill3_lhand_objfx.particles"), format!("{d}vfx_diablo_skill3_rhand_objfx.particles")]);
        }
        want.sort();
        assert_eq!(subs, want, "PrimeFirewall: the skill3 hand programs");
    }
}
