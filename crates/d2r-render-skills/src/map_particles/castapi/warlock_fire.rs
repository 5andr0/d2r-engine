//! Original Warlock effects for stationary missile reveals and a resolved
//! one-shot overlay. A cast alone cannot supply any of these events.
use super::super::cast::{
    MISSILES_JSON, MISSILES_TXT, MissilePlan, Read, SKILLS_TXT, explosion_plan, int, json_of,
    tsv_rows,
};
use super::super::diablo::{CLASSIC_HZ, heading_quat};
use crate::map_monster_missile::plan_key;
use crate::world_frame::unit_overlay::OverlayAsset;
use d2r_particles::pvm::EffectInstance;
use std::collections::BTreeMap;

const ABYSS: u16 = 709;
const TRAIL: u16 = 716;
const ABYSS_FRAMES: i16 = 50;
const ABYSS_SECONDS: f32 = ABYSS_FRAMES as f32 / CLASSIC_HZ;

/// The catalogue uses the declared overlay ID. A numeric cue must have
/// independently resolved to this name and definition before playback.
pub static APOCALYPSE: OverlayAsset = OverlayAsset {
    id: 296,
    name: "apocalypse",
    definition: "data/hd/overlays/common/apocalypse.json",
};

pub fn confirmed_overlay(native_warlock: bool, declared_id: u16, name: &str, path: &str) -> Option<&'static OverlayAsset> {
    (native_warlock
        && declared_id == APOCALYPSE.id
        && name.eq_ignore_ascii_case(APOCALYPSE.name)
        && path.eq_ignore_ascii_case(APOCALYPSE.definition))
    .then_some(&APOCALYPSE)
}

/// Additional 0x73 admission after the ordinary world, owner and position checks.
/// The carrier and the invisible Flame Wave fire are deliberately excluded.
pub fn stationary_reveal(native_warlock: bool, missile: u16, first: [i32; 2], remaining: i16) -> bool {
    native_warlock
        && first == [0, 0]
        && remaining > 0
        && match missile {
            ABYSS => remaining <= ABYSS_FRAMES,
            TRAIL => true,
            _ => false,
        }
}

type Row = BTreeMap<String, String>;
fn row<'a>(rows: &'a [Row], column: &str, id: u16) -> Result<&'a Row, String> {
    let mut selected = rows.iter().filter(|r| int(r, column) == Some(i32::from(id)));
    selected
        .next()
        .filter(|_| selected.next().is_none())
        .ok_or_else(|| format!("expected one {column} {id}"))
}

fn require(r: &Row, fields: &[(&str, &str)]) -> Result<(), String> {
    for &(k, v) in fields {
        if r.get(k).map(String::as_str) != Some(v) {
            return Err(format!(
                "unsupported Warlock {k} for {:?}",
                r.get("Missile").or_else(|| r.get("skill"))
            ));
        }
    }
    Ok(())
}

fn ground(read: Read, id: u16, key: u32) -> Result<MissilePlan, String> {
    let skills = tsv_rows(&read(SKILLS_TXT)?);
    let missiles = tsv_rows(&read(MISSILES_TXT)?);
    let map = json_of(read, MISSILES_JSON)?;
    let m = row(&missiles, "*ID", id)?;
    let (name, entity, frames) = match id {
        ABYSS => {
            require(
                row(&skills, "*Id", 402)?,
                &[
                    ("charclass", "war"),
                    ("cltdofunc", "28"),
                    ("cltmissilea", "abysscenter"),
                    ("srvmissilea", "abysscenter"),
                ],
            )?;
            require(m, &[("pCltDoFunc", "9"), ("pCltHitFunc", "18"), ("Range", "par2")])?;
            if int(m, "Param2") != Some(i32::from(ABYSS_FRAMES)) {
                return Err("unknown Abyss clock".into());
            }
            ("abysscenter", "abyss_meteor_target_indicator", i32::from(ABYSS_FRAMES))
        }
        TRAIL => {
            require(
                row(&skills, "*Id", 398)?,
                &[
                    ("charclass", "war"),
                    ("cltdofunc", "100"),
                    ("cltmissilea", "flamewaveunveiling"),
                ],
            )?;
            require(
                row(&missiles, "*ID", 708)?,
                &[("Missile", "flamewaveunveiling"), ("CltSubMissile1", "flamewave")],
            )?;
            require(
                row(&missiles, "*ID", 690)?,
                &[("Missile", "flamewave"), ("CltSubMissile2", "flamewavelingerfire")],
            )?;
            require(m, &[("pCltDoFunc", "6")])?;
            (
                "flamewavelingerfire",
                "flamewavelingerfire",
                int(m, "Range")
                    .filter(|&v| v > 0)
                    .ok_or("invalid Flame Wave trail range")?,
            )
        }
        _ => return Err(format!("unknown Warlock ground missile {id}")),
    };
    require(m, &[("Missile", name), ("ClientSend", "1")])?;
    if ["Vel", "VelLev", "Accel"]
        .iter()
        .any(|k| !matches!(m.get(*k).map(String::as_str), Some("" | "0")))
    {
        return Err(format!("moving ground missile {id}"));
    }
    // A view entry has no source skill filter. This helper builds a standing
    // plan with no collision or children, even for an AlwaysExplode row.
    let mut plan = explosion_plan(read, &map, &missiles, name, key, "")?;
    let def = json_of(read, &format!("data/hd/missiles/{entity}.json"))?;
    let (program, offset, hard) = super::castoverlay::overlay_program(&def, entity)?;
    if plan.entity != entity || program != plan.program || offset != [0.; 3] || plan.offset != offset || hard {
        return Err(format!("unexpected ground entity for {id}"));
    }
    plan.range_frames = frames as f32;
    plan.skill_name = format!("revealed {name}");
    Ok(plan)
}

/// Add to the native connected catalogue in both the packing and live passes.
/// A missing asset affects only its own row.
pub(crate) fn plans(read: Read) -> impl Iterator<Item = (u32, Result<MissilePlan, String>)> + '_ {
    [ABYSS, TRAIL].into_iter().map(move |id| {
        let key = plan_key(i32::from(id));
        (key, ground(read, id, key))
    })
}

/// The Abyss program reads elapsed and total time separately. The trail's
/// actual lifetime is the server countdown, including any duration override.
pub(crate) fn clock_frames(id: u16, packed: f32, remaining_s: f32) -> Option<f32> {
    if !matches!(id, ABYSS | TRAIL) {
        return super::revealed_missiles::clock_frames(id, packed, remaining_s);
    }
    let frames = remaining_s * CLASSIC_HZ;
    if !frames.is_finite() || frames <= 0. {
        return None;
    }
    if id == TRAIL {
        return Some(frames);
    }
    (packed == f32::from(ABYSS_FRAMES) && remaining_s <= ABYSS_SECONDS).then_some(packed)
}

// Use ticks_due's tolerance at 60 Hz boundaries. Leave the first
// visible tick to the normal player, including the final fractional frame.
fn prior_ticks(remaining_s: f32) -> u32 {
    let ticks = ((ABYSS_SECONDS - remaining_s) * 60. + 1e-4).floor() as u32;
    ticks.min((ABYSS_SECONDS * 60.) as u32 - 1)
}

/// Advance only the stationary particle instance, before its first draw.
/// The outer unit still expires after the remaining server time. No gameplay,
/// sound, child or hit dispatch runs during the missing part of the clock.
pub(crate) fn prime_reveal(id: u16, remaining_s: f32, instance: &mut EffectInstance) -> Result<(), String> {
    if id != ABYSS {
        return Ok(());
    }
    if instance.frame != 0 || clock_frames(id, f32::from(ABYSS_FRAMES), remaining_s).is_none() {
        return Err("invalid Abyss reveal phase".into());
    }
    for attr in ["__a_MissileFrames", "__a_MissileCurrentFrame", "__a_MissileRadius"] {
        if instance.host_attribute_type(attr) != Some(31) {
            return Err(format!("missing float {attr}"));
        }
    }
    // Keep the program's own radius. The reveal does not carry the owner's
    // Enhanced Entropy rank. The fixed reveal host faces +Z at local zero.
    for _ in 0..prior_ticks(remaining_s) {
        instance.set_owner_velocity([0.; 3]);
        instance.set_owner_pose([0.; 3], heading_quat([0., 0., 1.]));
        instance.tick_frame(1. / 60.).map_err(|e| e.0)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{castoverlay::OVERLAY_TXT, overlay_clock::overlay_clock};
    use super::*;
    use crate::map_particles::cast::{
        Creation, entity_program, missile_instance_config, new_instance, clip_release,
        tick_distances, missile_unit_plan,
    };
    use d2r_particles::pvm::EffectProgram;

    fn bind(read: Read, program: &str) -> EffectProgram {
        EffectProgram::bind(&read(program).unwrap()).unwrap()
    }

    #[test]
    fn warlock_fire_reveal_requires_the_right_native_edge() {
        for id in [ABYSS, TRAIL] {
            assert!(stationary_reveal(true, id, [0; 2], 1));
            assert!(!stationary_reveal(false, id, [0; 2], 1));
            assert!(!stationary_reveal(true, id, [1, 0], 1));
            assert!(!stationary_reveal(true, id, [0, -1], 1));
            for frames in [-1, 0] {
                assert!(!stationary_reveal(true, id, [0; 2], frames));
            }
            for invalid in [0., -1., f32::NAN, f32::INFINITY] {
                assert_eq!(clock_frames(id, 50., invalid), None);
            }
        }
        for id in [689, 690, 695, 705, 708, 714, 715, 722, 730] {
            assert!(!stationary_reveal(true, id, [0; 2], 1));
        }
        for remaining in 1..=50u32 {
            assert_eq!(prior_ticks(remaining as f32 / CLASSIC_HZ), (50 - remaining) * 60 / 25);
        }
        assert_eq!(prior_ticks(f32::EPSILON), 119);
        assert!(stationary_reveal(true, ABYSS, [0; 2], 50));
        assert!(!stationary_reveal(true, ABYSS, [0; 2], 51));
        assert_eq!(clock_frames(ABYSS, 50., 2.01), None);
        assert_eq!(clock_frames(ABYSS, 50., 0.5), Some(50.));
        assert_eq!(clock_frames(TRAIL, 7., 0.2), Some(5.));
        assert_eq!(clock_frames(TRAIL, 7., 1.), Some(25.));
        assert_eq!(clock_frames(705, 150., 0.5), Some(12.5));
        assert_eq!(clock_frames(69, 90., 0.5), Some(90.));
    }

    #[test]
    fn warlock_fire_installed_ground_clocks_and_late_arrival() {
        let game = d2r_assets::gamefiles::require();
        let read = |path: &str| game.read(path).map_err(|e| e.to_string());
        let mut count = 0;
        for (key, result) in plans(&read) {
            let plan = result.unwrap();
            let (id, frames, source) = match plan.missile.as_str() {
                "abysscenter" => (ABYSS, 50., "/vfx_chaos_abyss_hole.particles"),
                "flamewavelingerfire" => (TRAIL, 7., "/vfx_chaos_flamewave_trail.particles"),
                other => panic!("unexpected ground {other}"),
            };
            assert_eq!(key, plan_key(i32::from(id)));
            assert_eq!(plan.skill, key);
            assert!(plan.program.ends_with(source));
            assert_eq!(plan.range_frames, frames);
            assert_eq!(plan.speed_world_per_s, 0.);
            assert!(plan.explosion.is_none() && plan.subs.is_empty() && !plan.always_explode);
            let remaining = if id == ABYSS { 0.5 } else { 0.2 };
            let clock = clock_frames(id, frames, remaining).unwrap();
            let cfg = missile_instance_config(1, 1, clock);
            let mut inst = new_instance(bind(&read, &plan.program).into(), cfg).unwrap();
            prime_reveal(id, remaining, &mut inst).unwrap();
            assert_eq!(inst.frame, if id == ABYSS { 90 } else { 0 });
            if id == ABYSS {
                assert!(prime_reveal(id, remaining, &mut inst).is_err());
            }
            inst.tick_frame(1. / 60.).unwrap();
            count += 1;
        }
        assert_eq!(count, 2);
    }

    #[test]
    fn warlock_fire_installed_cast_controls_and_release() {
        let game = d2r_assets::gamefiles::require();
        let read = |path: &str| game.read(path).map_err(|e| e.to_string());
        let skills = tsv_rows(&read(SKILLS_TXT).unwrap());
        let overlays = tsv_rows(&read(OVERLAY_TXT).unwrap());
        for (id, delay) in [(394, None), (398, Some(15)), (401, Some(45)), (402, Some(30))] {
            let s = row(&skills, "*Id", id).unwrap();
            require(
                s,
                &[
                    ("charclass", "war"),
                    ("InGame", "1"),
                    ("anim", "SC"),
                    ("leftskill", "1"),
                    ("rightskill", "1"),
                ],
            )
            .unwrap();
            assert_eq!(int(s, "localdelay"), delay);
            let caster = crate::classfx::class_caster(&read, s, &overlays)
                .unwrap()
                .unwrap();
            let (name, updates) = if id == 402 {
                ("warlock_shadow_cast_1", 37)
            } else {
                ("warlock_fire_cast_1", 34)
            };
            assert_eq!(caster.overlay, name);
            assert_eq!(overlay_clock(&read, name).unwrap().updates(60), updates);
            bind(&read, &caster.program);
        }
        let clips = json_of(&read, "data/hd/character/player/warlock/animation/combined.timelines").unwrap();
        for family in ["1hs", "1ht", "2hs", "2ht", "bow", "hth", "stf", "xbw"] {
            assert_eq!(clip_release(&clips, &format!("{family}_cast")).unwrap().time, 0.3);
        }
    }

    #[test]
    fn warlock_fire_installed_apocalypse_overlay_requires_resolved_identity() {
        let game = d2r_assets::gamefiles::require();
        let read = |path: &str| game.read(path).map_err(|e| e.to_string());
        let skills = tsv_rows(&read(SKILLS_TXT).unwrap());
        let s = row(&skills, "*Id", 401).unwrap();
        require(
            s,
            &[
                ("cltprgfunc1", "91"),
                ("cltmissilea", "apocalypse"),
                ("srvoverlay", "apocalypse"),
                ("auratargetstate", "apocalypse"),
            ],
        )
        .unwrap();
        let overlays = tsv_rows(&read(OVERLAY_TXT).unwrap());
        let a = &APOCALYPSE;
        let overlay = crate::classfx::named_overlay(&read, a.name, &overlays).unwrap();
        assert_eq!(overlay.definition, a.definition);
        assert!(overlay.program.ends_with("/apocalypse/vfx_chaos_apocalypse.particles"));
        assert!(!overlay.hard_kill_on_destroy);
        bind(&read, &overlay.program);
        assert_eq!(overlay_clock(&read, a.name).unwrap().updates(60), 34);
        let declared = row(&overlays, "*ID", a.id).unwrap();
        assert_eq!(declared["overlay"], a.name);
        let physical = &overlays[usize::from(a.id)]["overlay"];
        assert_ne!(physical, a.name);
        assert_eq!(confirmed_overlay(true, a.id, a.name, a.definition), Some(a));
        assert_eq!(confirmed_overlay(true, a.id, physical, a.definition), None);
        assert_eq!(confirmed_overlay(true, 297, a.name, a.definition), None);
        assert_eq!(confirmed_overlay(false, a.id, a.name, a.definition), None);
        assert_eq!(confirmed_overlay(true, a.id, a.name, ""), None);
        let states = tsv_rows(&read("data/global/excel/states.txt").unwrap());
        let state = row(&states, "*ID", 229).unwrap();
        assert_eq!(state["state"], a.name);
        for k in ["overlay1", "castoverlay"] {
            assert!(state.get(k).is_none_or(String::is_empty));
        }
    }

    #[test]
    fn warlock_fire_installed_travel_and_impact_assets_are_distinct() {
        let game = d2r_assets::gamefiles::require();
        let read = |path: &str| game.read(path).map_err(|e| e.to_string());
        let skills = tsv_rows(&read(SKILLS_TXT).unwrap());
        let missiles = tsv_rows(&read(MISSILES_TXT).unwrap());
        let map = json_of(&read, MISSILES_JSON).unwrap();
        let m = |id| row(&missiles, "*ID", id).unwrap();
        require(
            row(&skills, "*Id", 394).unwrap(),
            &[
                ("cltdofunc", "99"),
                ("cltmissilea", "ringoffire"),
                ("calc2", "((lvl>=10)?32:16)"),
            ],
        )
        .unwrap();
        require(
            m(689),
            &[("ExplosionMissile", "ringoffireexplode"), ("pCltHitFunc", "1")],
        )
        .unwrap();
        let ring = missile_unit_plan(&read, &map, m(689), 394, "Ring of Fire", Creation::Single, 0).unwrap();
        assert_eq!((ring.vel, ring.accel, ring.range_frames), (25, -1000, 11.));
        assert_eq!(ring.track_transition, Some(0.5));
        assert_eq!(tick_distances(&ring).len(), 12);
        assert!(ring.program.ends_with("/vfx_ringoffire_evol.particles"));
        bind(&read, &ring.program);
        require(
            m(690),
            &[
                ("CltSubMissile1", "flamewavefire"),
                ("CltSubMissile2", "flamewavelingerfire"),
            ],
        )
        .unwrap();
        for id in [695, 708] {
            let name = &m(id)["Missile"];
            assert_eq!(map[name.as_str()], "null");
            assert!(entity_program(&read, &map, name, "Flame Wave").is_err());
        }
        require(
            m(709),
            &[("CltSubMissile1", "abyss"), ("CltHitSubMissile2", "abyssexplode")],
        )
        .unwrap();
        for (id, source) in [
            (730, "/vfx_ringoffire_explode.particles"),
            (690, "/vfx_chaos_flamewave_wall.particles"),
            (715, "/vfx_chaos_abyss_explosion.particles"),
            (722, "/vfx_chaos_apocalypse_pentagram.particles"),
        ] {
            let (_, path, _, _) = entity_program(&read, &map, &m(id)["Missile"], "").unwrap();
            assert!(path.ends_with(source));
            bind(&read, &path);
        }
        let (_, dummy, _, _) = entity_program(&read, &map, &m(714)["Missile"], "").unwrap();
        assert!(
            dummy
                .to_ascii_lowercase()
                .ends_with("/vfx_chaos_abyss_meteortemp.particles")
        );
        assert_eq!(
            read(&dummy).unwrap(),
            read("data/hd/vfx/particles/missiles/vfx_empty.particles").unwrap()
        );
    }
}
