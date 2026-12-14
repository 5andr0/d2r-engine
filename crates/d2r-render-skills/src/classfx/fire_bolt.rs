//! Sorceress Fire Bolt 36 on the ordinary cast path. The installed default missile keeps its approved
//! cast table-chain visuals. The missile is built at the Sorceress cast action's release point, and
//! the installed mana cost is charged once from the live pool there, as for the other class action
//! projectiles. `D2R_FIRE_BOLT_ACTION36=0` restores the earlier unpaid build at the press.
use super::transformed_melee::ManaCost;
use super::{int, Read};
use crate::map_units::with_units;
use d2r_game::missile_collision::MissileRow;
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::RwLock;

pub const ID: u32 = 36;
const NAME: &str = "Fire Bolt";
pub(crate) const MISSILE: &str = "firebolt";
pub(crate) const OFF_ENV: &str = "D2R_FIRE_BOLT_ACTION36";

struct Source {
    mana: ManaCost,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

/// Validate the installed Fire Bolt rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &BTreeMap<String, String>, publish: bool) -> Result<(), String> {
    let source = read_source(read, skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Fire Bolt source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_source(read: Read, skill: &BTreeMap<String, String>) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("");
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Fire Bolt *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvmissile", MISSILE), ("EType", "fire")] {
        if text(key) != value {
            return Err(format!("unsupported Fire Bolt {key}"));
        }
    }
    // The classic default missile creation: no server start or do function of its own.
    if ["srvstfunc", "srvdofunc", "srvmissilea", "srvmissileb"].into_iter().any(|key| !matches!(text(key), "" | "0")) {
        return Err("Fire Bolt no longer uses the default missile creation".into());
    }
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    let row = MissileRow::find(&missiles, MISSILE).ok_or("Fire Bolt missile missing")?;
    if !matches_row(&row) {
        return Err("Fire Bolt missile callbacks or contact rule differ from the supported source".into());
    }
    Ok(Source { mana: ManaCost::parse(skill)? })
}

/// The supported installed `firebolt` row: straight server/client movement, generic unit and wall
/// contacts, removal on the first hit and the `fireexplode` impact.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 58
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.clt_do_func, row.srv_hit_func, row.srv_dmg_func) == (1, 1, 0, 0)
        && row.collide_type == 3
        && row.collide_kill
        && row.size == 1
        && !row.to_hit
        && row.accel == 0
        && row.explosion_missile == "fireexplode"
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The release build and its payment are on (installed rows, no off switch).
pub fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn cast_rank() -> Option<i32> {
    with_units(|reg| reg.damage_tables().map(|tables| tables.level)).filter(|&rank| rank > 0)
}

/// The installed cast charge in 1/256 mana at the active skill rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = SOURCE.read().map_err(|_| "Fire Bolt source lock poisoned")?;
    let source = source.as_ref().ok_or("Fire Bolt source unavailable")?;
    Ok(source.mana.cost256(cast_rank().ok_or("Fire Bolt cast rank unavailable")?))
}

/// light1124 labels of the Fire Bolt trail program's admitted particle lights.
const LIGHT_LABEL: &str = "cast vfx_firebolt_trail.particles ";

/// Admitted Fire Bolt trail lights of one frame: (world position, scaled power, range) per record.
pub(crate) fn trail_lights(points: &[crate::map_lights::WorldPointLight]) -> Vec<([f32; 3], f32, f32)> {
    let word = |r: &[u8; crate::map_lights::POINT_RECORD], i: usize| f32::from_le_bytes([r[i * 4], r[i * 4 + 1], r[i * 4 + 2], r[i * 4 + 3]]);
    points
        .iter()
        .filter(|light| light.label.starts_with(LIGHT_LABEL))
        .map(|light| ([word(&light.record, 0), word(&light.record, 1), word(&light.record, 2)], word(&light.record, 3), word(&light.record, 7)))
        .collect()
}

/// Sweep receipt: every frame with an admitted Fire Bolt trail light, and the first frame without one.
pub(crate) fn light_receipt(points: &[crate::map_lights::WorldPointLight], frame: u64) {
    static LAST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let lights = trail_lights(points);
    if LAST.swap(lights.len(), std::sync::atomic::Ordering::Relaxed) == 0 && lights.is_empty() {
        return;
    }
    println!(
        "906 classes light skill {ID} frame {frame} lights {}: {}",
        lights.len(),
        serde_json::json!(lights.iter().map(|(at, power, range)| serde_json::json!({"at": at, "power": power, "range": range})).collect::<Vec<_>>())
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_monsters as monster;
    use crate::map_particles::cast::{self, tsv_rows};
    use crate::map_particles::hitend::UnitFlight;
    use crate::map_units::{D2Seed, DamageRule, UnitKind, UnitRegistry};
    use d2r_game::walkability::CollisionGrid;
    use std::sync::Arc;

    fn installed_files() -> impl Fn(&str) -> Result<Vec<u8>, String> {
        let files = d2r_assets::gamefiles::require();
        move |path: &str| files.read(path).map_err(|error| error.to_string())
    }

    fn table(read: &dyn Fn(&str) -> Result<Vec<u8>, String>, name: &str) -> String {
        String::from_utf8_lossy(&read(&format!("data/global/excel/{name}.txt")).unwrap()).into_owned()
    }

    /// Installed rows: cost, damage at the skill-test rank and at rank 1, the skilldesc lines that show
    /// them, and the Sorceress cast action that releases the bolt.
    #[test]
    #[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
    fn installed_fire_bolt_cost_damage_description_and_action() {
        let read = installed_files();
        let (skills, missiles) = (table(&read, "skills"), table(&read, "missiles"));
        let rows = tsv_rows(skills.as_bytes());
        let row = rows.iter().find(|row| int(row, "*Id") == Some(ID as i32)).unwrap();
        install(&read, row, true).unwrap();
        assert!(installed());
        let source = SOURCE.read().unwrap();
        let mana = &source.as_ref().unwrap().mana;
        // mana 5, lvlmana 0, minmana 1, manashift 7: 2.5 mana at every rank.
        for rank in [1, 20, 60] {
            assert_eq!(mana.cost256(rank), 640, "rank {rank}");
        }
        drop(source);
        for (rank, range) in [(1, [3 * 256, 6 * 256]), (20, [11_648, 15_488])] {
            let tables = monster::damage_tables(&skills, &missiles, None, rank).unwrap();
            assert_eq!(
                tables.rule(NAME, Some(MISSILE)),
                DamageRule::Table { row: NAME.into(), elem: 2, range256: range },
                "rank {rank}"
            );
        }
        let desc = tsv_rows(table(&read, "skilldesc").as_bytes());
        let desc = desc.iter().find(|row| row.get("skilldesc").is_some_and(|name| name == "fire bolt")).unwrap();
        for (key, value) in [("descdam", "5"), ("desccalca1", "enma"), ("desccalcb1", "exma"), ("dsc2calca1", "usmc"), ("dsc2calcb1", "256")] {
            assert_eq!(desc.get(key).map(String::as_str), Some(value), "skilldesc {key}");
        }
        let timelines: serde_json::Value = serde_json::from_slice(
            &read("data/hd/character/player/sorceress/animation/combined.timelines").unwrap(),
        )
        .unwrap();
        let release = cast::clip_release(&timelines, "hth_cast").unwrap();
        assert!((release.time - 1. / 3.).abs() < 1e-6, "{release:?}");
        // A release refused for mana creates no firebolt, so no table-route TravelSound is scheduled at the press.
        if super::super::on() && on() {
            assert!(super::super::class_ring_travel_from_release(ID, MISSILE));
            assert!(!super::super::class_ring_travel_from_release(ID, "firebolt2"));
        }
    }

    /// Expiry control for the moving light: the installed trail program driven as cast drives a table
    /// missile (owner at 46.875 world/s, then still at the end point, ticked at 60 Hz). At Range (2 s, no
    /// contact) the program's own missile clock ends it; at a contact cast stops the effect.
    #[test]
    #[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
    fn installed_fire_bolt_trail_light_follows_the_flight_and_ends_with_it() {
        use crate::map_particle_lights::{light_renderers, light_samples};
        const TRAIL: &str = "data/hd/vfx/particles/missiles/firebolt/vfx_firebolt_trail.particles";
        let read = installed_files();
        let program = Arc::new(d2r_particles::pvm::EffectProgram::bind(&read(TRAIL).unwrap()).unwrap());
        let plans = d2r_particles::pvm::capture::plan(&program).unwrap();
        let renderers = light_renderers(&program, &plans).unwrap();
        assert_eq!(renderers.iter().map(|r| (r.layer, r.renderer)).collect::<Vec<_>>(), [(1, 1)]);
        let world = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
        let (speed, range_s) = (46.875f32, 2.0f32);
        // (time, lit lights, z of the first lit light) per 60 Hz tick; `contact` stops the effect there.
        let fly = |contact: Option<f32>| {
            let cfg = cast::missile_instance_config(d2r_particles::pvm::set::root_word_policy(TRAIL, 0), 0, 50.0);
            let mut inst = cast::new_instance(program.clone(), cfg).unwrap();
            let end = contact.unwrap_or(range_s);
            let mut out = Vec::new();
            for k in 0..60 * 7 {
                let t = k as f32 / 60.;
                inst.set_owner_velocity(if t < end { [0., 0., speed] } else { [0.; 3] });
                inst.set_owner_pose([0., 4., speed * t.min(end)], [0., 0., 0., 1.]);
                if contact.is_some_and(|c| t >= c) && !inst.is_stopped() {
                    inst.stop_effect();
                }
                inst.tick_frame(1. / 60.).unwrap();
                let lit: Vec<_> = light_samples(&inst, &plans, &renderers, &world).into_iter().filter(|l| l.record().is_some()).collect();
                assert!(lit.iter().all(|l| (l.range, l.steepness) == (20., 0.2) && l.power > 0. && l.power <= 5000.), "{lit:?}");
                out.push((t, lit.len(), lit.first().map(|l| l.position[2])));
            }
            out
        };
        let last_lit = |ticks: &[(f32, usize, Option<f32>)]| ticks.iter().rev().find(|x| x.1 > 0).map(|x| x.0).unwrap();

        let range = fly(None);
        let flight: Vec<_> = range.iter().filter(|x| x.0 >= 0.1 && x.0 < range_s - 0.05).collect();
        assert!(flight.iter().all(|x| x.1 == 1), "one light along the whole flight");
        // The light is a live particle of the moving owner: it stays within one Range frame of the bolt.
        assert!(flight.iter().all(|x| (x.2.unwrap() - speed * x.0).abs() < speed / 25.), "{:?}", flight.iter().map(|x| (x.0, x.2)).collect::<Vec<_>>());
        let range_end = last_lit(&range);
        eprintln!("Fire Bolt trail light at Range: last lit {range_end:.4} s (Range {range_s} s), z {:?}", range.iter().rev().find(|x| x.1 > 0).and_then(|x| x.2));
        assert!(range_end >= range_s - 0.05 && range_end < range_s + cast::AFTER_RANGE_CAP_S, "light ends with the missile, not before");

        let contact = fly(Some(0.4));
        let contact_end = last_lit(&contact);
        eprintln!("Fire Bolt trail light at a 0.4 s contact: last lit {contact_end:.4} s");
        assert!(contact_end < 0.4 + 0.125, "the light goes out within one script frame of the contact");
    }

    #[test]
    fn trail_light_receipt_reads_only_fire_bolt_trail_records() {
        use crate::map_lights::{particle_light_record, LightOwner, WorldPointLight};
        let record = particle_light_record([1., 2., 3.], [1., 0.545_724_7, 0.052_860_65], 5000., 20., 0.2).unwrap();
        let light = |label: &str| WorldPointLight { owner: LightOwner::Particle, label: label.into(), record };
        let points = [
            light("cast vfx_firebolt_trail.particles #0 layer 1 particle 0"),
            light("cast vfx_fire_cast_1.particles #1 layer 2 particle 0"),
            light("camp torch layer 0 particle 0"),
        ];
        let lights = trail_lights(&points);
        assert_eq!(lights.len(), 1);
        assert_eq!(lights[0].0, [1., 2., 3.]);
        assert_eq!(lights[0].1, 5000. * f32::from_bits(0x3DA2_F983));
        assert_eq!(lights[0].2, 20.);
    }

    /// Generic contact on the installed row: one fire packet at the skill-test rank, removal and the
    /// original impact; a target one plus-footprint beside the line is not touched.
    #[test]
    #[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
    fn installed_fire_bolt_hits_with_table_fire_and_explodes() {
        let read = installed_files();
        let (skills, missiles) = (table(&read, "skills"), table(&read, "missiles"));
        let (monstats, ext) = (table(&read, "monstats"), table(&read, "monstats2"));
        let row = Arc::new(MissileRow::find(&Tsv::parse(missiles.as_bytes()), MISSILE).unwrap());
        assert!(matches_row(&row));
        let mut reg = UnitRegistry::new();
        reg.set_damage_tables(Some(monster::damage_tables(&skills, &missiles, None, 20).unwrap()), D2Seed::for_unit(36, 0));
        let (kind, _) = monster::kind_from_tables(UnitKind::blank("quillrat1", "quillrat1"), &monstats, &ext);
        let kind = reg.add_kind(kind);
        let grid = Arc::new(CollisionGrid { width: 96, height: 32, flags: vec![0; 3072], known: vec![1; 3072], sha256: String::new() });
        let origin = [21., 0., 21.];
        let spawn = |reg: &mut UnitRegistry, at: [f32; 3]| {
            let id = reg.spawn(kind, at, 0.);
            let unit = reg.unit_mut(id).unwrap();
            (unit.hp, unit.hp_max, unit.hp256) = (100, 100, 100 * 256);
            id
        };
        let target = spawn(&mut reg, [41., 0., 21.]);
        let beside = spawn(&mut reg, [31., 0., 25.]);
        let mut flight = UnitFlight::straight(row.clone(), grid, origin, [1., 0., 0.], NAME, ID);
        let strikes = flight.advance(2., 0, &mut reg, &|_| origin);
        assert!(flight.done);
        assert_eq!(strikes.len(), 1, "{strikes:?}");
        let strike = &strikes[0];
        assert_eq!(strike.unit as u64, target);
        assert!(strike.removed && strike.damaged && strike.dealt);
        assert_eq!(strike.hit.explosion.as_ref().map(|e| e.name.as_str()), Some("fireexplode"));
        assert_eq!(strike.hit.hit_sound.as_deref(), Some("sorceress_firebolt_impact_1"));
        let left = reg.unit(target).unwrap().hp256;
        let resist = reg.unit(target).map(|u| reg.kind(u.kind).resist[2]).unwrap();
        let lost = 100 * 256 - left;
        let scale = |v: i32| v * (100 - resist) / 100;
        assert!((scale(11_648) - 256..=scale(15_488)).contains(&lost), "lost {lost} at fire resist {resist}");
        assert_eq!(reg.unit(beside).unwrap().hp256, 100 * 256);
        println!("Fire Bolt rank 20: target lost {lost}/256 at fire resist {resist}; impact fireexplode");
    }
}
