//! duriel models Duriel as a monster unit.
//! The module split follows Andariel (`crate::andariel`).
//!
//! path owns his AI routine (`Duriel`), the Charge / Jab / Smite dispatch and the MonHolyFreeze aura.
//! This file owns the unit side:
//! - the kind row seam (monster `APPROVED_KINDS`) and his off switch;
//! - the scripted test spawn (HOST POLICY, as Andariel's);
//! - the source facts the CPU tests check (monstats, monseq, HD state machine clips).
//!
//! Until path's seam exists his four skills are not played (monster plays only ported srvdofuncs). He walks,
//! attacks with the plain A1 / A2 modes, is hit and dies. His original placement (Duriel's Lair, `Duriel.ds1` type-1
//! preset id 19 at subtile (135, 218)) is not in the viewer plan.
//!
//! Labels: SOURCE = installed tables / HD files; HOST POLICY = viewer choices; nothing tuned. Open questions are
//! in the wiki page `Technical/Duriel`.

pub const DURIEL_ID: &str = "duriel";
pub const DURIEL_ENTITY: &str = "data/hd/character/enemy/duriel.json";
/// SOURCE monstats Skill1..4 with their Sk*mode cells.
pub const DURIEL_SKILLS: [(&str, &str); 4] = [("Charge", "seq_durielcharge"), ("Jab", "seq_durieljab"), ("Smite", "seq_durielsmite"), ("MonHolyFreeze", "NU")];

/// Off switch of the scripted spawn: `D2R_DURIEL=0`. The kind itself is off with `D2R_MONSTER_KIND_DURIEL=0`
/// (monster's per-kind switch).
pub const ENV_DURIEL: &str = "D2R_DURIEL";
pub fn duriel_enabled() -> bool {
    std::env::var(ENV_DURIEL).map_or(true, |v| v.trim() != "0")
}
/// HOST POLICY test spawn: `D2R_DURIEL_SPAWN=<seconds>[@<distance HD>]` (the syntax of
/// `crate::andariel::SPAWN_ENV`). Unset: no scripted spawn.
pub const SPAWN_ENV_DURIEL: &str = "D2R_DURIEL_SPAWN";
pub fn duriel_scripted_spawn() -> Option<(f32, f32)> {
    crate::andariel::parse_spawn(&std::env::var(SPAWN_ENV_DURIEL).ok()?)
}

static SPAWN_CLOCK_DURIEL: std::sync::Mutex<crate::andariel::SpawnClock> = std::sync::Mutex::new(crate::andariel::SpawnClock { t: 0., done: false });
/// The viewer's hook (monster `tick_on`, one call per frame, beside Andariel's).
/// `plan`: the bosses the generated plan places (`crate::andariel::PlanBosses`); Duriel's preset (Duriel's
/// Lair, lvlprest 481) skips this spawn.
pub fn duriel_spawn_hook<G: d2r_game::path::PathGrid + ?Sized>(r: &mut crate::map_units::UnitRegistry, grid: &G, player: [f32; 3], dt: f32, floor: &dyn Fn(f32, f32) -> Option<f32>, plan: crate::andariel::PlanBosses) {
    static SPAWN: std::sync::OnceLock<Option<(f32, f32)>> = std::sync::OnceLock::new();
    let spawn = *SPAWN.get_or_init(duriel_scripted_spawn);
    if spawn.is_none() {
        return;
    }
    if let Ok(mut c) = SPAWN_CLOCK_DURIEL.lock() {
        crate::andariel::spawn_kind_plan_step(&mut c, spawn, duriel_enabled(), plan.duriel, DURIEL_ID, SPAWN_ENV_DURIEL, r, grid, player, dt, floor);
    }
}

/// SOURCE `duriel_state_machine.json` `animationBindings.hth`: the skill states bind plain clips (Charge -> walk,
/// Jab -> jab, Smite -> attack2, HolyFreeze -> attack2), and Run binds walk.
pub const DURIEL_SKILL_CLIPS: [(i64, &str); 4] = [(107, "walk"), (10, "jab"), (97, "attack2"), (365, "attack2")];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::andariel::{facts, mode_clips, sequence};

    fn installed() -> &'static d2r_assets::gamefiles::GameFiles {
        d2r_assets::gamefiles::require()
    }
    fn excel(game: &d2r_assets::gamefiles::GameFiles, name: &str) -> String {
        let rel = format!("data/global/excel/{name}");
        String::from_utf8(game.read(&rel).unwrap_or_else(|e| panic!("{rel}: {}", e.0))).unwrap()
    }

    #[test]
    fn spawn_env_parses_like_andariel() {
        assert_eq!(crate::andariel::parse_spawn("3@40"), Some((3., 40.)));
        assert_ne!(SPAWN_ENV_DURIEL, crate::andariel::SPAWN_ENV);
    }

    #[test]
    #[ignore = "reads the installed tables; run with --include-ignored"]
    fn installed_duriel_rows() {
        let root = installed();
        let (ms, ms2) = (excel(root, "monstats.txt"), excel(root, "monstats2.txt"));
        let f = facts(&ms, &ms2, DURIEL_ID).unwrap();
        println!("duriel facts: {f:?}");
        assert_eq!((f.velocity, f.run, f.size), (10, 15, [3, 3]));
        assert_eq!(f.aidel, [15, 15, 15]);
        assert!(f.boss);
        let skills: Vec<(&str, &str)> = f.skills.iter().map(|(_, s, m, _)| (s.as_str(), m.as_str())).collect();
        assert_eq!(skills, DURIEL_SKILLS.to_vec());
        let monseq = excel(root, "monseq.txt");
        let charge = sequence(&monseq, "seq_durielcharge").unwrap();
        println!("seq_durielcharge {charge:?}");
        let jab = sequence(&monseq, "seq_durieljab").unwrap();
        println!("seq_durieljab {jab:?}");
        // music's taunt rule: a monstats boss row (not the Summoner's hcIdx 250).
        for difficulty in 0..3 {
            let row = crate::map_monster_ai::ai_row(&ms, &ms2, DURIEL_ID, difficulty).unwrap();
            assert!(row.boss && row.hc_idx != 250 && row.ai == "Duriel");
        }
    }

    /// The installed HD state machine.
    #[test]
    #[ignore = "reads the installed game files; run with --include-ignored"]
    fn duriel_state_machine_clips() {
        let text = String::from_utf8(installed().read("data/hd/character/enemy/duriel/duriel_state_machine.json").unwrap()).unwrap();
        let sm: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap();
        let clips = mode_clips(&sm);
        println!("{clips:?}");
        for (token, clip) in [("NU", "neutral"), ("WL", "walk"), ("A1", "attack1"), ("A2", "attack2"), ("DT", "death"), ("RN", "walk")] {
            assert!(clips.iter().any(|(t, _, c)| t == token && c == clip), "{token} -> {clip}");
        }
        for (skill, clip) in DURIEL_SKILL_CLIPS {
            assert!(clips.iter().any(|(t, _, c)| t == &format!("skill {skill}") && c == clip), "skill {skill} -> {clip}");
        }
    }
}
