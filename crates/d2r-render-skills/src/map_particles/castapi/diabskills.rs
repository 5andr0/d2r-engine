//! diabskills: rules shared by the Diablo avatar's castapi skills.
//!
//! Release time. Diablo's HD clips (`skill1`, `skill2`, `skill3`, `cast_start`, `cast_loop`) carry no
//! `AnimationReleasePoint` (SOURCE: data/hd/character/enemy/diablo/animation/combined.timelines), so the cast
//! release rule (the Sorceress timeline marker) has nothing to read. The only installed release record is the legacy
//! AnimData row of the mode (`data/global/animdata.d2`, COF name `DI<mode>HTH`): frame count, speed and the event frame
//! with its flag (1 attack, 2 missile). SOURCE values (root host 3.3.93847):
//!
//! | COF | frames | speed | event |
//! |---|---|---|---|
//! | DIS1HTH | 18 | 256 | 8 flag 2 |
//! | DIS2HTH | 16 | 256 | 6 flag 1 |
//! | DIS3HTH | 16 | 208 | 9 flag 2 |
//! | DISCHTH | 17 | 256 | 9 flag 2 |
//!
//! Classic rule (D2MOO frame counter: + speed per 25 Hz game frame, frame = counter >> 8): the event frame `e` is
//! reached on game frame ceil(e * 256 / speed); release = that frame / 25 s after the cast start. The HD clip phase
//! against the classic mode start is UNRESOLVED (same open item as DiabFire, castev_b); the clip plays at rate 1
//! from the cast start.
//!
//! Skill level. Diablo's own levels are SOURCE: monstats.txt `diablo` Sk1lvl..Sk8lvl (normal difficulty), used where a
//! formula reads `lvl`.
use super::super::cast::{int, tsv_rows, Read, Release};
use std::collections::BTreeMap;
use std::sync::Mutex;

pub use crate::map_avatar::diablo_timing::{ANIMDATA, ClipAnimData, read_animdata, event_tick};

pub const MONSTATS: &str = "data/global/excel/monstats.txt";

/// COF name of a Diablo mode token (monstats `Sk*mode`: S1..S4, SC).
pub fn diablo_cof(mode: &str) -> Option<String> {
    matches!(mode, "S1" | "S2" | "S3" | "S4" | "SC" | "A1" | "A2").then(|| format!("DI{mode}HTH"))
}

/// One Diablo skill's monstats binding: mode token and SOURCE level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiabloSkill {
    pub name: String,
    pub mode: String,
    pub level: i32,
}

/// monstats.txt `diablo` Skill1..8 (name, Sk*mode, Sk*lvl).
pub fn diablo_skills(read: Read) -> std::result::Result<Vec<DiabloSkill>, String> {
    let rows = tsv_rows(&read(MONSTATS)?);
    let m = rows.iter().find(|r| r.get("Id").map(String::as_str) == Some("diablo")).ok_or("monstats.txt has no diablo row")?;
    Ok((1..=8)
        .filter_map(|k| {
            let name = m.get(&format!("Skill{k}")).filter(|v| !v.is_empty())?.clone();
            Some(DiabloSkill { name, mode: m.get(&format!("Sk{k}mode")).cloned().unwrap_or_default(), level: int(m, &format!("Sk{k}lvl")).unwrap_or(1) })
        })
        .collect())
}

/// The Diablo release of `skill_name` from the installed tables: (release, level, note).
pub fn diablo_release_from_tables(read: Read, skill_name: &str) -> std::result::Result<(Release, i32, String), String> {
    let s = diablo_skills(read)?.into_iter().find(|s| s.name == skill_name).ok_or(format!("monstats diablo has no skill {skill_name}"))?;
    let cof = diablo_cof(&s.mode).ok_or(format!("{skill_name} mode {} has no AnimData COF (sequence)", s.mode))?;
    let ad = read_animdata(&read(ANIMDATA)?, &cof)?;
    let (frame, flag) = ad.events.first().copied().ok_or(format!("{cof}: no event frame"))?;
    let tick = event_tick(frame, ad.speed).ok_or(format!("{cof}: speed 0"))?;
    let time = tick as f32 / super::super::diablo::CLASSIC_HZ;
    let note = format!("release: AnimData {cof} ({} frames, speed {}) event frame {frame} flag {flag} -> game frame {tick} = {time} s after the cast start (SOURCE data, classic frame-counter rule; Diablo's HD clips have no AnimationReleasePoint; HD clip phase UNRESOLVED)", ad.frames, ad.speed);
    Ok((Release { time, bone: String::new(), offset: [0.0; 3] }, s.level, note))
}

/// Releases of the Diablo castapi skills, recorded by their plans (one table read per viewer start).
static RELEASES: Mutex<BTreeMap<u32, (Release, String)>> = Mutex::new(BTreeMap::new());

/// Record the Diablo release of `skill` (called by the skill's `plan`).
pub fn remember_release(skill: u32, release: Release, note: String) {
    if let Ok(mut g) = RELEASES.lock() {
        g.insert(skill, (release, note));
    }
}

/// The release of a Diablo cast of `skill` when its plan recorded one (None: the cast
/// AnimationReleasePoint rule).
pub fn diablo_release(avatar: crate::map_avatar::AvatarId, skill: u32) -> Option<(Release, String)> {
    if avatar != crate::map_avatar::AvatarId::Diablo {
        return None;
    }
    RELEASES.lock().ok().and_then(|g| g.get(&skill).cloned())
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
    fn event_ticks() {
        assert_eq!(event_tick(8, 256), Some(8));
        assert_eq!(event_tick(9, 208), Some(12)); // 11 * 208 = 2288 < 2304 <= 12 * 208
        assert_eq!(event_tick(9, 256), Some(9));
        assert_eq!(event_tick(1, 0), None);
        assert_eq!(diablo_cof("S3").as_deref(), Some("DIS3HTH"));
        assert_eq!(diablo_cof("seq_diablorun"), None);
    }

    #[test]
    fn animdata_record_parse() {
        let mut b = vec![0u8; 0];
        for blk in 0..256u32 {
            if blk == 7 {
                b.extend(1u32.to_le_bytes());
                let mut rec = [0u8; 160];
                rec[..7].copy_from_slice(b"DIS3HTH");
                rec[8..12].copy_from_slice(&16u32.to_le_bytes());
                rec[12..16].copy_from_slice(&208u32.to_le_bytes());
                rec[16 + 9] = 2;
                b.extend(rec);
            } else {
                b.extend(0u32.to_le_bytes());
            }
        }
        assert_eq!(read_animdata(&b, "DIS3HTH").unwrap(), ClipAnimData { frames: 16, speed: 208, events: vec![(9, 2)] });
        assert!(read_animdata(&b, "DIS1HTH").is_err());
    }

    /// Installed data: the four Diablo cast COFs and the releases of the castapi Diablo skills.
    #[test]
    #[ignore = "reads the installed tables (.local/extracted with data/global/animdata.d2)"]
    fn diablo_releases_from_the_tables() {
        let ad = read(ANIMDATA).unwrap();
        assert_eq!(read_animdata(&ad, "DIS1HTH").unwrap(), ClipAnimData { frames: 18, speed: 256, events: vec![(8, 2)] });
        assert_eq!(read_animdata(&ad, "DIS2HTH").unwrap(), ClipAnimData { frames: 16, speed: 256, events: vec![(6, 1)] });
        assert_eq!(read_animdata(&ad, "DIS3HTH").unwrap(), ClipAnimData { frames: 16, speed: 208, events: vec![(9, 2)] });
        assert_eq!(read_animdata(&ad, "DISCHTH").unwrap(), ClipAnimData { frames: 17, speed: 256, events: vec![(9, 2)] });
        let (r, lvl, _) = diablo_release_from_tables(&read, "PrimeFirewall").unwrap();
        assert_eq!((r.time, lvl), (12.0 / 25.0, 8));
        let (r, lvl, _) = diablo_release_from_tables(&read, "DiabWall").unwrap();
        assert_eq!((r.time, lvl), (12.0 / 25.0, 3));
        let (r, _, _) = diablo_release_from_tables(&read, "DiabCold").unwrap();
        assert_eq!(r.time, 6.0 / 25.0);
        let (r, _, _) = diablo_release_from_tables(&read, "DiabLight").unwrap();
        assert_eq!(r.time, 9.0 / 25.0);
        assert!(diablo_release_from_tables(&read, "DiabRun").is_err(), "sequence mode has no COF");
    }
}
