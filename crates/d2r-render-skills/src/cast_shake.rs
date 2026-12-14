//! The camera shake of a monster skill: skills.txt rows with the client do function 75 shake the camera with the
//! row's Param1..Param4 (magnitude, then the build-up, loop and fade durations in client frames;
//! [`Shake::from_skill_params`]). In the installed tables only Siege Beast Stomp uses it.
//!
//! - Per monster kind (registered with its kind load, [`register_kind`]): each monstats `SkillN` naming such a
//!   row, with its `SkNmode`. The shake starts on that mode's action frame: the animdata record
//!   `{Code}{mode}HTH`, its first event with flag 1, reached after `event_tick(frame, speed)` client frames of
//!   40 ms from the mode start. Siege Beast Stomp: A2, frame 3 at speed 104, 8 client frames = 320 ms.
//! - [`cast`] arms it when a unit of the kind (re)starts a mode with the skill (the server's `0x4C` / `0x4D`).
//! - No distance rule: every reported cast shakes. Public 1.14d reconstruction (redivivus, MIT, legacy code
//!   reconstruction: `Skills_CltDoFunc_EMon_ScreenShake`, `View::SetShake`): the do function passes Param1..4 to the
//!   view shake without a caster or distance check, for every monster the client animates (its per-frame monster
//!   animation driver, at the action frame).
//!   D2R parity is a hypothesis.
//! - UNRESOLVED: the monster attack rate's scaling of the animation speed (the animdata speed is used).
//!
//! `D2R_CAST_SHAKE=0` disables it.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::camera::shake::Shake;

/// skills.txt `cltdofunc` of the camera shake.
pub const SHAKE_DOFUNC: &str = "75";

/// The shake of one skill of one kind and its delay from the mode start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastShake {
    pub shake: Shake,
    pub delay_ms: u32,
}

/// On unless `D2R_CAST_SHAKE=0|off`.
pub fn on() -> bool {
    !matches!(std::env::var("D2R_CAST_SHAKE").map(|v| v.trim().to_ascii_lowercase()).as_deref(), Ok("0" | "off"))
}

fn num(r: &BTreeMap<String, String>, k: &str) -> i32 {
    r.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

/// The shakes of every monstats row with a shake skill (by lower-case `Id`, then skill id), from skills.txt,
/// monstats.txt and animdata.d2.
pub fn shakes(skills: &[u8], monstats: &[u8], animdata: &[u8]) -> BTreeMap<String, BTreeMap<u16, CastShake>> {
    use crate::map_particles::cast::tsv_rows;
    let skills = tsv_rows(skills);
    let shakes: BTreeMap<&str, (u16, Shake)> = skills
        .iter()
        .filter(|r| r.get("cltdofunc").map(|v| v.trim()) == Some(SHAKE_DOFUNC))
        .filter_map(|r| {
            let id = u16::try_from(num(r, "*Id")).ok()?;
            let shake = Shake::from_skill_params(num(r, "Param1"), num(r, "Param2"), num(r, "Param3"), num(r, "Param4"));
            Some((r.get("skill")?.as_str(), (id, shake)))
        })
        .collect();
    let mut out = BTreeMap::new();
    if shakes.is_empty() {
        return out;
    }
    for row in tsv_rows(monstats).iter() {
        let Some(kind) = row.get("Id") else { continue };
        let code = row.get("Code").map(|c| c.trim().to_ascii_uppercase()).unwrap_or_default();
        for n in 1..=8 {
            let (Some(name), Some(mode)) = (row.get(&format!("Skill{n}")), row.get(&format!("Sk{n}mode"))) else { continue };
            let Some((id, shake)) = shakes.get(name.trim()) else { continue };
            let key = format!("{code}{}HTH", mode.trim().to_ascii_uppercase());
            let delay_ms = crate::map_avatar::diablo_timing::read_animdata(animdata, &key)
                .ok()
                .and_then(|a| {
                    let frame = a.events.iter().find(|(_, f)| *f == 1)?.0;
                    crate::map_avatar::diablo_timing::event_tick(frame, a.speed)
                })
                .map_or(0, |tick| tick * 40);
            out.entry(kind.trim().to_ascii_lowercase()).or_insert_with(BTreeMap::new).insert(*id, CastShake { shake: *shake, delay_ms });
        }
    }
    out
}

static ALL: OnceLock<BTreeMap<String, BTreeMap<u16, CastShake>>> = OnceLock::new();

/// The shake table from the installed tables, read with the first kind load.
pub fn register_kind(read: &dyn Fn(&str) -> Result<Vec<u8>, String>, kind: &str) {
    let all = ALL.get_or_init(|| {
        let tables = (read("data/global/excel/skills.txt"), read("data/global/excel/monstats.txt"), read(crate::map_avatar::diablo_timing::ANIMDATA));
        let (Ok(skills), Ok(monstats), Ok(animdata)) = tables else {
            println!("cast_shake: tables unavailable, no skill shake");
            return BTreeMap::new();
        };
        shakes(&skills, &monstats, &animdata)
    });
    if let Some(s) = all.get(&kind.to_ascii_lowercase()) {
        println!("cast_shake {kind}: {s:?}");
    }
}

/// The shake of `skill` used by a unit of `kind` (after the first kind load).
pub fn shake_of(kind: &str, skill: u16) -> Option<CastShake> {
    ALL.get()?.get(&kind.to_ascii_lowercase())?.get(&skill).copied()
}

/// A unit of `kind` (re)started a mode with `skill`; arms its shake, if any.
pub fn cast(kind: &str, skill: u16) -> Option<CastShake> {
    let s = shake_of(kind, skill).filter(|_| on())?;
    crate::camera::shake::viewer::arm(s.shake, s.delay_ms);
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn animdata(name: &str, frames: u32, speed: u32, event: (usize, u8)) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(1u32.to_le_bytes());
        let mut rec = [0u8; 160];
        rec[..name.len()].copy_from_slice(name.as_bytes());
        rec[8..12].copy_from_slice(&frames.to_le_bytes());
        rec[12..16].copy_from_slice(&speed.to_le_bytes());
        rec[16 + event.0] = event.1;
        b.extend(rec);
        b.extend(vec![0u8; 255 * 4]);
        b
    }

    #[test]
    fn stomp_shakes_on_the_a2_action_frame() {
        let skills = b"skill\t*Id\tcltdofunc\tParam1\tParam2\tParam3\tParam4\n\
Charge\t107\t\t\t\t\t\n\
Siege Beast Stomp\t301\t75\t8\t5\t20\t15\n";
        let monstats = b"Id\tCode\tSkill1\tSk1mode\tSkill2\tSk2mode\n\
siegebeast1\tox\tSiege Beast Stomp\tA2\tCharge\tseq_siegebeastcharge\n\
fallen1\tfa\tCharge\tA1\t\t\n";
        let anim = animdata("OXA2HTH", 9, 104, (3, 1));
        let s = shakes(skills, monstats, &anim);
        assert_eq!(s.len(), 1, "{s:?}");
        assert_eq!(s["siegebeast1"].len(), 1, "{s:?}");
        assert_eq!(s["siegebeast1"][&301], CastShake { shake: Shake::new(8, 200, 800, 600), delay_ms: 320 });
        // No animdata record: the shake starts with the mode.
        assert_eq!(shakes(skills, monstats, &animdata("XXA2HTH", 9, 104, (3, 1)))["siegebeast1"][&301].delay_ms, 0);
    }

    /// Installed data: the five Siege Beasts, and only they, shake on Stomp with skills.txt Param1..4 =
    /// (8, 5, 20, 15) from their A2 action frame.
    #[test]
    fn installed_stomp_shake() {
        let game = d2r_assets::gamefiles::require();
        let read = |p: &str| game.read(p).map_err(|e| format!("{p}: {e}"));
        let (skills, monstats, anim) = (read("data/global/excel/skills.txt").unwrap(), read("data/global/excel/monstats.txt").unwrap(), read(crate::map_avatar::diablo_timing::ANIMDATA).unwrap());
        let all = shakes(&skills, &monstats, &anim);
        let kinds: Vec<&str> = all.keys().map(String::as_str).collect();
        assert_eq!(kinds, ["siegebeast1", "siegebeast2", "siegebeast3", "siegebeast4", "siegebeast5"]);
        for (kind, s) in &all {
            assert_eq!(s.iter().collect::<Vec<_>>(), [(&301, &CastShake { shake: crate::camera::shake::SIEGE_BEAST_STOMP, delay_ms: 320 })], "{kind}");
        }
    }
}
