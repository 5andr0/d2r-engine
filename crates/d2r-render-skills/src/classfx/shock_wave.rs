//! The installed bear Shock Wave fan (SrvDo008) and physical/stun payload (SrvDmg07).
use super::*;
use crate::map_particles::cast::{Creation, Release, MISSILES_JSON, MISSILES_TXT, SKILL_LEVEL};
use crate::map_particles::castapi::Straight;
use crate::map_particles::castapi::diabskills::{read_animdata, event_tick, ANIMDATA};
use crate::map_units::level_bonus;
use d2r_game::missile_collision::{cell_of, world_to_q16, MissileRow};
use d2r_game::missile_unit_hit::eval_skill_calc;

pub(super) const ID: u32 = 243;
const MISSILE: &str = "shockwave";
const MISSILE_ID: i32 = 511;
const CLASSIC_HZ: f32 = 25.0;

pub(super) static SKILL: ShockWave = ShockWave;
static SOURCE: Mutex<Option<Source>> = Mutex::new(None);

struct Source {
    row: MissileRow,
    count: i64,
    base_damage: [i32; 2],
    damage_tiers: [[i32; 5]; 2],
    shift: u32,
    stun_formula: String,
    params: [i32; 8],
    release: (Release, String),
}

impl Source {
    fn hit(&self, level: i32) -> Option<([i32; 2], i32)> {
        if level < 1 {
            return None;
        }
        let range = std::array::from_fn(|i| (self.base_damage[i] + level_bonus(level, self.damage_tiers[i])) << self.shift);
        let stun = if self.row.d_param1 > 0 {
            self.row.d_param1
        } else {
            eval_skill_calc(&self.stun_formula, &self.params, level, &|_| None).ok()?
        };
        Some((range, stun))
    }
}

fn text<'a>(row: &'a BTreeMap<String, String>, column: &str) -> &'a str {
    row.get(column).map(|s| s.trim()).unwrap_or("")
}

fn bear_release(read: Read) -> Result<(Release, String), String> {
    const TIMELINES: &str = "data/hd/character/enemy/bear/animation/combined.timelines";
    if let Ok(timeline) = json_of(read, TIMELINES) {
        if let Ok(point) = cast::clip_release(&timeline, "cast") {
            let source = format!("bear cast AnimationReleasePoint at {:.3} s ({TIMELINES})", point.time);
            return Ok((point, source));
        }
    }
    const MONSTATS: &str = "data/global/excel/monstats.txt";
    const STATES: &str = "data/global/excel/states.txt";
    let states = tsv_rows(&read(STATES)?);
    let bear = states.iter().find(|row| text(row, "state") == "bear" && text(row, "gfxtype") == "1")
        .ok_or("states.txt has no monster bear transform")?;
    let gfxclass = text(bear, "gfxclass");
    let monstats = tsv_rows(&read(MONSTATS)?);
    let token = monstats.iter().find(|row| text(row, "*hcIdx") == gfxclass)
        .map(|row| text(row, "Code")).filter(|code| code.len() == 2).ok_or("bear monstats Code unresolved")?;
    let cof = format!("{token}SCHTH");
    let record = read_animdata(&read(ANIMDATA)?, &cof)?;
    let actions: Vec<_> = record.events.iter().filter(|&&(frame, flag)| frame < record.frames && matches!(flag, 1 | 2)).collect();
    let [action] = actions.as_slice() else { return Err(format!("{cof} has no unique action marker")) };
    let (frame, flag) = **action;
    let time = event_tick(frame, record.speed).ok_or("bear AnimData speed is zero")? as f32 / CLASSIC_HZ;
    Ok((Release { time, bone: String::new(), offset: [0.; 3] },
        format!("AnimData {cof} action frame {frame} flag {flag} at {time:.3} s, HD alignment unverified")))
}

pub(super) fn load(read: Read, skill: &BTreeMap<String, String>, install: bool) -> Result<MissilePlan, String> {
    if install {
        *SOURCE.lock().map_err(|_| "Shock Wave source lock poisoned")? = None;
    }
    let params = std::array::from_fn(|i| int(skill, &format!("Param{}", i + 1)).unwrap_or(0));
    if int(skill, "*Id") != Some(ID as i32) || int(skill, "srvdofunc") != Some(8) || int(skill, "cltdofunc") != Some(17)
        || text(skill, "srvmissilea") != MISSILE || text(skill, "srvmissileb") != MISSILE
        || text(skill, "cltmissilea") != MISSILE || !["calc2", "calc3"].into_iter().all(|column| matches!(text(skill, column), "" | "0"))
        || int(skill, "SrcDam").unwrap_or(0) != 0 || !text(skill, "EType").is_empty()
    {
        return Err("Shock Wave changed its supported same-projectile, zero-activation, physical-only fan".into());
    }
    let count = text(skill, "calc1").parse::<i32>().map_err(|_| "Shock Wave fan count is not a constant")?;
    if !(1..=32).contains(&count) {
        return Err(format!("unsupported Shock Wave fan count {count}"));
    }
    let bytes = read(MISSILES_TXT)?;
    let table = d2r_game::skills::Tsv::parse(&bytes);
    let row = MissileRow::find(&table, MISSILE).ok_or("missiles.txt has no shockwave")?;
    if row.id != MISSILE_ID || row.srv_do_func != 1 || row.clt_do_func != 1 || row.srv_hit_func != 0 || row.srv_dmg_func != 7
        || row.skill != text(skill, "skill") || row.src_damage != 0 || row.to_hit || row.activate != 0 || row.accel != 0
        || row.collide_type != 3 || row.range <= 0
    {
        return Err("Shock Wave missiles.txt motion or damage callback differs from the supported source path".into());
    }
    let required = |column| int(skill, column).ok_or_else(|| format!("Shock Wave missing {column}"));
    let base_damage = [required("MinDam")?, required("MaxDam")?];
    if base_damage[0] < 0 || base_damage[0] > base_damage[1] {
        return Err("Shock Wave base physical range is invalid".into());
    }
    let shift = u32::try_from(required("HitShift")?).ok().filter(|shift| *shift <= 8).ok_or("Shock Wave HitShift")?;
    let damage_tiers = ["MinLevDam", "MaxLevDam"].map(|prefix| {
        std::array::from_fn(|i| int(skill, &format!("{prefix}{}", i + 1)).unwrap_or(0))
    });
    let release = bear_release(read)?;
    let source = Source { row, count: i64::from(count), base_damage, damage_tiers, shift,
        stun_formula: text(skill, "calc4").into(), params, release };
    if source.hit(SKILL_LEVEL).is_none() {
        return Err("Shock Wave stun formula unresolved".into());
    }
    let rows = tsv_rows(&bytes);
    let missile = rows.iter().find(|row| text(row, "Missile") == MISSILE).ok_or("Shock Wave source row missing")?;
    // Geometry uses the shared level-one planner, while impact uses DamageTables.level.
    if !matches!(text(missile, "VelLev"), "" | "0") {
        return Err("Shock Wave velocity now scales with level; the level-one plan is insufficient".into());
    }
    let plan = cast::missile_unit_plan(read, &json_of(read, MISSILES_JSON)?, missile, ID,
        text(skill, "skill"), Creation::Single, 0)?;
    if install {
        *SOURCE.lock().map_err(|_| "Shock Wave source lock poisoned")? = Some(source);
    }
    Ok(plan)
}

pub(super) fn release(clip: &str, clip_s: f32) -> Option<(Release, String)> {
    let source = SOURCE.lock().ok()?;
    let value = &source.as_ref()?.release;
    (clip == "cast" && value.0.time <= clip_s).then(|| value.clone())
}

/// Classic SrvDo008. Aim at subtile coordinates [x, z], with a short perpendicular step.
pub(super) fn fan_directions(origin: [i64; 2], target: [i64; 2], count: i64) -> Vec<[f32; 3]> {
    let mut delta = [target[0] - origin[0], target[1] - origin[1]];
    let square = |[x, z]: [i64; 2]| x * x + z * z;
    if square(delta) < 4 {
        delta = delta.map(|value| value * 4);
    }
    if square(delta) < 16 {
        delta = delta.map(|value| value * 2);
    }
    let mut step = [delta[1], -delta[0]];
    while square(step) > 3 {
        step = step.map(|value| value / 2);
    }
    (0..count).filter_map(|i| {
        let x = (target[0] - origin[0] + count * step[0] / -2 + i * step[0]) as f32;
        let z = (target[1] - origin[1] + count * step[1] / -2 + i * step[1]) as f32;
        let length = x.hypot(z);
        (length > 0.0).then(|| [x / length, 0.0, z / length])
    }).collect()
}

pub(super) struct ShockWave;

impl CastSkill for ShockWave {
    fn id(&self) -> u32 { ID }

    fn sources(&self) -> &'static [&'static str] {
        &["D2MOO SkillAma.cpp SrvDo008", "D2MOO Skills.cpp short perpendicular", "installed shockwave missile"]
    }

    fn plan(&self, read: Read) -> Result<MissilePlan, String> {
        let skills = tsv_rows(&read(SKILLS_TXT)?);
        let skill = skills.iter().find(|row| int(row, "*Id") == Some(ID as i32)).ok_or("Shock Wave skill row missing")?;
        load(read, skill, false)
    }

    fn spawn(&self, plan: &MissilePlan, cast: &CastInput) -> Option<Result<Vec<EffectUnit>, String>> {
        Some((|| {
            let source = SOURCE.lock().map_err(|_| "Shock Wave source lock poisoned")?;
            let source = source.as_ref().ok_or("Shock Wave source unavailable")?;
            let cell = |at: [f32; 3]| cell_of(world_to_q16(at[0], at[2]));
            let origin_cell = cell(cast.origin);
            let mut target_cell = cell(cast.target);
            if target_cell == origin_cell {
                let fx = cast.facing[0];
                let fz = cast.facing[2];
                let step = if fx.hypot(fz) > 1e-4 {
                    [(fx * 4.0).round() as i64, (fz * 4.0).round() as i64]
                } else {
                    [1, 1]
                };
                let step = if step == [0, 0] { [1, 1] } else { step };
                target_cell = [origin_cell[0] + step[0], origin_cell[1] + step[1]];
            }
            let dirs = fan_directions(origin_cell, target_cell, source.count);
            if dirs.is_empty() {
                return Err("Shock Wave target is on the caster's subtile".into());
            }
            let contacts: Vec<Option<d2r_game::missile_collision::Contact>> = match cast.grid.as_ref() {
                Some(grid) => cast::trace_dirs(grid, &source.row, cast.origin, &dirs)
                    .into_iter()
                    .map(Some)
                    .collect(),
                None => vec![None; dirs.len()],
            };
            Ok(dirs.into_iter().zip(contacts).map(|(dir, contact)| {
                let mut unit = EffectUnit::missile(plan, cast, cast.origin, dir, 0.0);
                unit.life_s = cast::wall_range_s(contact.as_ref(), unit.life_s);
                unit.motion = Arc::new(Straight { dir, speed: plan.speed_world_per_s, range_s: unit.life_s });
                unit.running_for_life = unit.life_s < plan.range_s();
                unit.policies.push(format!("SrvDo008 {} central source fan missiles, pSrvDmg07 physical damage and stun", source.count));
                unit
            }).collect())
        })())
    }
}

pub(super) fn hit(level: i32, skill: &str, missile: &str) -> Option<([i32; 2], i32)> {
    if skill != "Shock Wave" || missile != MISSILE {
        return None;
    }
    SOURCE.lock().ok()?.as_ref()?.hit(level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fan_spreads_about_the_source_target_subtile() {
        let dirs = fan_directions([0, 0], [0, 8], 5);
        assert_eq!(dirs.len(), 5);
        assert_eq!(dirs[2], [0.0, 0.0, 1.0]);
        assert!(dirs[0][0] < dirs[1][0] && dirs[3][0] < dirs[4][0]);
        assert_eq!(dirs[0][0], -dirs[4][0]);
        assert!(fan_directions([2, 2], [2, 2], 5).is_empty());
    }

    #[test]
    #[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
    fn installed_source_resolves_fan_art_physical_damage_and_stun() {
        let game = d2r_assets::gamefiles::require();
        let read = |path: &str| game.read(path).map(|bytes| bytes.to_vec()).map_err(|error| error.to_string());
        let skills = tsv_rows(&read(SKILLS_TXT).unwrap());
        let skill = skills.iter().find(|row| int(row, "*Id") == Some(ID as i32)).unwrap();
        let plan = load(&read, skill, true).expect("installed Shock Wave source plan");
        assert_eq!(plan.missile, MISSILE);
        assert!(plan.program.ends_with("/expansion_shockwave/shockwave.particles"));
        assert_eq!(hit(1, "Shock Wave", MISSILE), Some(([10 << 8, 20 << 8], 40)));
        assert_eq!(hit(20, "Shock Wave", MISSILE), Some(([99 << 8, 109 << 8], 325)));
        assert!(release("cast", 1.0).is_some());
    }
}
