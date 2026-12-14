//! The original client 18/30 cursecast and cursecenter presentation route.
//!
//! The caller supplies the actual skill rank, resolved cast target and the
//! center missile's seed. Server target eligibility and state are separate.

use std::collections::BTreeMap;

use d2r_game::missile_unit_hit::eval_skill_calc;

use crate::map_particles::cast::{MISSILES_TXT, Read, SKILLS_TXT, int, tsv_rows};
use crate::map_units::D2Seed;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurseClient {
    pub cast: CurseMissile,
    pub area: CurseMissile,
    pub cast_velocity: i32,
    pub server_start: Option<i32>,
    pub server_do: i32,
    pub aura_filter: u32,
    pub aura_subtiles: i32,
    emitter: CurseEmitter,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurseMissile {
    pub id: i32,
    pub name: String,
    pub lifetime_ticks: u32,
}

impl CurseClient {
    pub fn load(read: Read<'_>, skill_id: u32, rank: i32) -> Result<Self, String> {
        let skills = tsv_rows(&read(SKILLS_TXT)?);
        let skill = skills
            .iter()
            .find(|row| int(row, "*Id").and_then(|id| u32::try_from(id).ok()) == Some(skill_id))
            .ok_or_else(|| format!("skills.txt has no row {skill_id}"))?;
        let missiles = tsv_rows(&read(MISSILES_TXT)?);
        Self::from_rows(skill, &missiles, rank)
    }

    pub fn from_rows(
        skill: &BTreeMap<String, String>,
        missiles: &[BTreeMap<String, String>],
        rank: i32,
    ) -> Result<Self, String> {
        let name = column(skill, "skill");
        if rank <= 0
            || int(skill, "cltstfunc") != Some(18)
            || int(skill, "cltdofunc") != Some(30)
            || column(skill, "cltmissilec") != "cursecast"
        {
            return Err(format!(
                "{name}: expected original client curse dispatch and positive rank"
            ));
        }
        let area_name = column(skill, "cltmissilea");
        let missile = |name: &str, client_do: i32| {
            missiles
                .iter()
                .find(|row| {
                    !name.is_empty()
                        && column(row, "Missile") == name
                        && int(row, "pCltDoFunc") == Some(client_do)
                })
                .ok_or_else(|| format!("{name}: original curse missile dispatch differs"))
        };
        let cast_row = missile("cursecast", 1)?;
        let area_row = missile(area_name, 1)?;
        let center_row = missile("cursecenter", 17)?;
        if int(cast_row, "*ID") != Some(147) || int(center_row, "*ID") != Some(191) {
            return Err(format!(
                "{name}: original cast or center missile ID differs"
            ));
        }
        for row in [cast_row, area_row] {
            if ["Accel", "VelLev", "CollideType", "pCltHitFunc", "RandStart"]
                .into_iter()
                .any(|field| !matches!(column(row, field), "" | "0"))
                || ["TravelSound", "HitSound"]
                    .into_iter()
                    .any(|field| !column(row, field).is_empty())
            {
                return Err(format!(
                    "{}: unsupported curse missile movement, contact, random start or audio",
                    column(row, "Missile")
                ));
            }
        }
        let cast_velocity = int(cast_row, "Vel")
            .filter(|speed| *speed > 0)
            .ok_or("missing original cursecast velocity")?;
        if !matches!(column(area_row, "Vel"), "" | "0") {
            return Err(format!("{area_name}: expected a stationary curse drop"));
        }
        let missile_info = |row: &BTreeMap<String, String>| {
            let name = column(row, "Missile");
            let id = int(row, "*ID")
                .filter(|id| *id > 0)
                .ok_or_else(|| format!("{name}: missing missile ID"))?;
            Ok::<_, String>(CurseMissile {
                id,
                name: name.into(),
                lifetime_ticks: lifetime(row)?,
            })
        };
        let activation_ticks = int(center_row, "CltParam1")
            .and_then(|n| u32::try_from(n).ok())
            .filter(|ticks| *ticks > 0)
            .ok_or("missing original cursecenter activation ticks")?;
        if activation_ticks > lifetime(center_row)? {
            return Err("original cursecenter activation exceeds its lifetime".into());
        }
        let formula = column(skill, "aurarangecalc");
        let params =
            std::array::from_fn(|i| int(skill, &format!("Param{}", i + 1)).unwrap_or_default());
        let aura_subtiles = eval_skill_calc(formula, &params, rank, &|_| None)?;
        if aura_subtiles <= 0 {
            return Err(format!(
                "{name}: invalid original aura radius at rank {rank}"
            ));
        }
        let server_do =
            int(skill, "srvdofunc").ok_or_else(|| format!("{name}: missing server do function"))?;
        let aura_filter = column(skill, "aurafilter");
        let aura_filter = if aura_filter.is_empty() {
            0
        } else {
            aura_filter
                .parse()
                .map_err(|_| format!("{name}: invalid aura filter"))?
        };
        Ok(Self {
            cast: missile_info(cast_row)?,
            area: missile_info(area_row)?,
            cast_velocity,
            server_start: int(skill, "srvstfunc"),
            server_do,
            aura_filter,
            aura_subtiles,
            emitter: CurseEmitter {
                radius: (aura_subtiles - 3).max(2),
                activation_ticks,
            },
        })
    }

    pub fn drop_radius_subtiles(&self) -> i32 {
        self.emitter.radius
    }

    pub fn grid_stride(&self) -> usize {
        self.emitter.grid_stride()
    }

    /// Classic ticks relative to creation of cursecenter at the resolved target.
    pub fn wave_ticks(&self) -> impl Iterator<Item = u32> + use<> {
        (0..self.emitter.activation_ticks).step_by(3)
    }

    /// Offsets [X, Z] in subtiles from the resolved center (2 HD units per subtile).
    /// Pass the same mutable center seed to each successive source wave.
    pub fn drop_cells(&self, seed: &mut D2Seed) -> Vec<[i32; 2]> {
        self.emitter.drop_cells(seed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CurseEmitter {
    radius: i32,
    activation_ticks: u32,
}

impl CurseEmitter {
    fn grid_stride(&self) -> usize {
        if self.radius > 4 { 2 } else { 1 }
    }

    fn drop_cells(&self, seed: &mut D2Seed) -> Vec<[i32; 2]> {
        let r = self.radius;
        let stride = self.grid_stride();
        let radius_sq = i64::from(r).pow(2);
        let mut cells = Vec::new();
        // The client visits the integer disk in Z then X order, starting at
        // -r on both axes. An odd r in the sparse branch stays on odd cells.
        for z in (-r..=r).step_by(stride) {
            for x in (-r..=r).step_by(stride) {
                if i64::from(x).pow(2) + i64::from(z).pow(2) <= radius_sq
                    && seed.roll_limited(r / stride as i32) == 0
                {
                    cells.push([x, z]);
                }
            }
        }
        cells
    }
}

fn column<'a>(row: &'a BTreeMap<String, String>, name: &str) -> &'a str {
    row.get(name).map_or("", String::as_str)
}

fn lifetime(row: &BTreeMap<String, String>) -> Result<u32, String> {
    int(row, "Range")
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| {
            format!(
                "{}: missing original curse missile lifetime",
                column(row, "Missile")
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_disk_order_and_seed_continue_across_waves() {
        let emitter = CurseEmitter {
            radius: 2,
            activation_ticks: 7,
        };
        let mut seed = D2Seed { lo: 1, hi: 666 };
        assert_eq!(
            emitter.drop_cells(&mut seed),
            [[0, -1], [0, 0], [1, 0], [0, 1], [0, 2]]
        );
        assert_eq!(
            emitter.drop_cells(&mut seed),
            [[0, -1], [-2, 0], [0, 0], [2, 0], [0, 2]]
        );
        let mut expected = D2Seed { lo: 1, hi: 666 };
        for _ in 0..26 {
            expected.roll();
        }
        assert_eq!(seed, expected);

        let odd = CurseEmitter {
            radius: 5,
            activation_ticks: 7,
        }
        .drop_cells(&mut seed);
        assert!(!odd.is_empty());
        assert!(
            odd.iter()
                .all(|&[x, z]| x % 2 != 0 && z % 2 != 0 && x * x + z * z <= 25)
        );
        assert!(
            odd.windows(2)
                .all(|w| (w[0][1], w[0][0]) < (w[1][1], w[1][0]))
        );
    }

    #[test]
    #[ignore = "reads the installed skill and missile tables"]
    fn installed_hero_and_knight_client_routes_and_radius_boundaries() {
        let game = d2r_assets::gamefiles::require();
        let read = |p: &str| game.read(p).map_err(|e| format!("{p}: {e}"));
        for (skill, area, start, server, filter, base, growth) in [
            (66, 181, None, 30, 3, 3, 1),
            (71, 182, None, 30, 2, 4, 1),
            (72, 183, None, 30, 3, 9, 1),
            (76, 184, None, 30, 3, 7, 0),
            (77, 185, None, 30, 2, 4, 0),
            (81, 188, None, 61, 0x4082, 6, 1),
            (82, 187, None, 30, 3, 4, 1),
            (86, 186, Some(18), 59, 2, 9, 0),
            (87, 189, None, 30, 3, 6, 0),
            (91, 190, None, 30, 3, 7, 1),
            (212, 142, None, 112, 0, 3, 1),
            (309, 142, None, 30, 3, 3, 1),
            (310, 142, None, 30, 3, 3, 1),
        ] {
            for rank in [1, 2, 4, 8] {
                let plan = CurseClient::load(&read, skill, rank).unwrap();
                assert_eq!(
                    (plan.cast.id, plan.cast_velocity, plan.cast.lifetime_ticks),
                    (147, 3, 20)
                );
                assert_eq!((plan.area.id, plan.area.lifetime_ticks), (area, 20));
                assert_eq!(
                    (plan.server_start, plan.server_do, plan.aura_filter),
                    (start, server, filter)
                );
                assert_eq!(plan.aura_subtiles, base + (rank - 1) * growth);
                assert_eq!(plan.wave_ticks().collect::<Vec<_>>(), [0, 3, 6]);
            }
        }

        // Four retail captures followed by the two intermediate boundaries.
        for (skill, rank, aura, drop, stride) in [
            (77, 1, 4, 2, 1),
            (87, 1, 6, 3, 1),
            (91, 4, 10, 7, 2),
            (72, 4, 12, 9, 2),
            (66, 3, 5, 2, 1),
            (66, 4, 6, 3, 1),
            (66, 5, 7, 4, 1),
            (66, 6, 8, 5, 2),
        ] {
            let plan = CurseClient::load(&read, skill, rank).unwrap();
            assert_eq!(
                (
                    plan.aura_subtiles,
                    plan.drop_radius_subtiles(),
                    plan.grid_stride()
                ),
                (aura, drop, stride)
            );
        }
        assert!(CurseClient::load(&read, 93, 1).is_err());
        assert!(CurseClient::load(&read, 66, 0).is_err());
    }
}
