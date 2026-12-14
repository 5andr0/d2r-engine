//! Skill 69 is evaluated by the three receiving summon skills at creation.
use super::{Attack, Roster, Spec, Tsv, units};

#[cfg(test)]
#[path = "companion_skeleton_mastery_tests.rs"]
mod tests;

pub(super) struct Book {
    cast_rank: i32,
    pet_level: i32,
    level_armor: i32,
    base_attack_rating: i32,
    life_per_rank: i32,
    normal_damage_per_rank: i32,
    raise_life_percent: [i32; 2],
    armor_per_rank: [i32; 2],
    attack_per_rank: i32,
    revive_life_percent: i32,
    revive_damage_percent: i32,
}

#[derive(Clone, Copy)]
pub(super) struct Stats {
    pub(super) max_life256: i32,
    pub(super) level: i32,
    pub(super) armor_bonus: i32,
    pub(super) attack_rating: Option<i32>,
}

impl Book {
    pub(super) fn read(
        skills: &Tsv,
        monsters: &Tsv,
        levels: &Tsv,
        cast_rank: i32,
        owner_level: i32,
    ) -> Option<Self> {
        let row = |id: &str| skills.rows.iter().find(|r| skills.get(r, "*Id") == id);
        let mastery = row("69")?;
        let warrior = row("70")?;
        let mage = row("80")?;
        let revive = row("95")?;
        let matches = |row: &[String], fields: &[(&str, &str)]| {
            fields.iter().all(|&(key, expected)| {
                skills.get(row, key).trim_matches('"').replace(' ', "") == expected
            })
        };
        let raise = [
            ("srvdofunc", "31"),
            ("passivestat1", "maxhp"),
            (
                "passivecalc1",
                "skill('SkeletonMastery'.lvl)*skill('SkeletonMastery'.par1)*256",
            ),
            ("calc1", "(lvl<4)?0:(par2*(lvl-3))"),
        ];
        if cast_rank < 1
            || owner_level < 1
            || !matches(
                mastery,
                &[
                    ("charclass", "nec"),
                    ("passive", "1"),
                    ("passivestate", "skel_mastery"),
                ],
            )
            || !matches(warrior, &raise)
            || !matches(mage, &raise)
            || !matches(
                warrior,
                &[
                    ("aurastat2", "tohit"),
                    ("aurastatcalc2", "(lvl+skill('SkeletonMastery'.lvl))*par4"),
                    ("aurastat3", "armorclass"),
                    ("aurastatcalc3", "(lvl+skill('SkeletonMastery'.lvl))*par5"),
                    ("passivestat2", "item_normaldamage"),
                    (
                        "passivecalc2",
                        "skill('SkeletonMastery'.lvl)*skill('SkeletonMastery'.par2)+edmn",
                    ),
                ],
            )
            || !matches(
                mage,
                &[
                    ("aurastat1", "armorclass"),
                    ("aurastatcalc1", "(lvl+skill('SkeletonMastery'.lvl))*par5"),
                    ("sumskill1", "NecromageMissile"),
                    (
                        "sumsk1calc",
                        "max(skill('SkeletonMastery'.lvl)+((lvl<4)?0:((lvl-2)/2)),1)",
                    ),
                ],
            )
            || !matches(
                revive,
                &[
                    ("srvdofunc", "58"),
                    ("aurastat1", "damagepercent"),
                    (
                        "aurastatcalc1",
                        "skill('SkeletonMastery'.lvl)*skill('SkeletonMastery'.par4)",
                    ),
                    (
                        "calc1",
                        "par1+skill('SkeletonMastery'.lvl)*skill('SkeletonMastery'.par3)",
                    ),
                ],
            )
        {
            return None;
        }
        let param = |r: &[String], n| skills.get(r, &format!("Param{n}")).parse::<i32>().ok();
        let pet_level = (cast_rank + 3 * owner_level / 4).min(owner_level);
        let level = levels
            .rows
            .iter()
            .find(|r| levels.get(r, "Level").parse::<i32>() == Ok(pet_level))?;
        let monster = monsters
            .rows
            .iter()
            .find(|r| monsters.get(r, "Id") == skills.get(warrior, "summon"))?;
        Some(Self {
            cast_rank,
            pet_level,
            level_armor: levels.get(level, "AC").parse().ok()?,
            base_attack_rating: levels.get(level, "TH").parse::<i32>().ok()?
                + monsters.get(monster, "A1TH").parse::<i32>().ok()?,
            life_per_rank: param(mastery, 1)?,
            normal_damage_per_rank: param(mastery, 2)?,
            raise_life_percent: [param(warrior, 2)?, param(mage, 2)?],
            armor_per_rank: [param(warrior, 5)?, param(mage, 5)?],
            attack_per_rank: param(warrior, 4)?,
            revive_life_percent: param(mastery, 3)?,
            revive_damage_percent: param(mastery, 4)?,
        })
    }

    pub(super) fn train(&self, spec: &mut Spec, rank: u8, hp: i32) -> Option<Stats> {
        let rank = i32::from(rank);
        let mage = match &mut spec.attack {
            Attack::Skeleton { normal256, .. } => {
                for d in normal256 {
                    *d += (rank * self.normal_damage_per_rank) << 8;
                }
                false
            }
            Attack::Mage { .. } => {
                let cast_bonus = if self.cast_rank < 4 {
                    0
                } else {
                    (self.cast_rank - 2) / 2
                };
                for shot in &mut spec.shots {
                    shot.rank = (rank + cast_bonus).max(1);
                }
                true
            }
            _ => return None,
        };
        let index = usize::from(mage);
        let life = (hp + rank * self.life_per_rank) << 8;
        let percent = (self.cast_rank - 3).max(0) * self.raise_life_percent[index];
        Some(Stats {
            max_life256: life + units::apply_ratio(life, percent, 100),
            level: self.pet_level,
            armor_bonus: self.level_armor + (self.cast_rank + rank) * self.armor_per_rank[index],
            attack_rating: (!mage).then_some(
                self.base_attack_rating + (self.cast_rank + rank) * self.attack_per_rank,
            ),
        })
    }

    pub(super) fn train_revive(&self, spec: &mut Spec, rank: u8) -> i32 {
        let rank = i32::from(rank);
        if let Attack::Original(ranges) = &mut spec.attack {
            ranges.percent += i64::from(rank * self.revive_damage_percent);
        }
        rank * self.revive_life_percent
    }
}

impl Roster {
    /// Effective skill 69 rank on the active owner. Only future summons read it.
    pub fn set_owner_skeleton_mastery_rank(&mut self, rank: u8) {
        self.skeleton_mastery_rank = rank;
    }
}
