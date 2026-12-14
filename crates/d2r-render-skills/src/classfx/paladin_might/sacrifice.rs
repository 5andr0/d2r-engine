//! Paladin Sacrifice. SrvSt29 stores one defender-specific attack. SrvDo064
//! uses its resisted physical component for the self-hit, before defender contact.
//! SrcDam 128 adds the caster's fire stats (Holy Fire) to the stored attack
//! (classic SUnitDmg.cpp 2695-2740 AllocCombat -> FillDamageValues 354-367); Do064
//! reads only dwPhysDamage, so the fire part never enters the self-hit base
//! (classic SkillPal.cpp 111-148).
use super::*;
use crate::map_player_hit::{player_life, with_player};
use crate::map_units::{apply_ratio, apply_resist};

pub(super) struct Rules {
    pub(super) sound: Option<MeleeStartSound>,
    damage: [i32; 2],
    to_hit: [i32; 2],
    self_start: i32,
    self_floor: i32,
    ranks_per_step: i32,
    redemption: i32,
    fanaticism: i32,
}

impl Rules {
    pub(super) fn read(row: &Row, weapons: &[Row]) -> Option<Self> {
        for (key, expected) in [
            ("skill", "Sacrifice"),
            ("charclass", "pal"),
            ("srvstfunc", "29"),
            ("srvdofunc", "64"),
            ("anim", "A1"),
            ("itypea1", "mele"),
            ("TargetableOnly", "1"),
            ("rightskill", "1"),
            ("mana", "0"),
            ("SrcDam", "128"),
            (
                "calc1",
                "ln12+skill('Redemption'.blvl)*par8+skill('Fanaticism'.blvl)*par7",
            ),
            ("calc2", "max(par6, par5-lvl/par3)"),
        ] {
            if row.get(key)?.trim_matches('"') != expected {
                return None;
            }
        }
        let ranks_per_step = int(row, "Param3").filter(|v| *v > 0)?;
        Some(Self {
            sound: MeleeStartSound::read(row, weapons),
            damage: [int(row, "Param1")?, int(row, "Param2")?],
            to_hit: [int(row, "ToHit")?, int(row, "LevToHit")?],
            self_start: int(row, "Param5")?,
            self_floor: int(row, "Param6")?,
            ranks_per_step,
            redemption: int(row, "Param8")?,
            fanaticism: int(row, "Param7")?,
        })
    }

    pub(super) fn bonuses(&self, rank: i32, redemption: i32, fanaticism: i32) -> (i32, i32, i32) {
        let linear = |[base, step]: [i32; 2]| base + (rank - 1) * step;
        (
            linear(self.damage) + redemption * self.redemption + fanaticism * self.fanaticism,
            linear(self.to_hit),
            self.self_floor
                .max(self.self_start - rank / self.ranks_per_step),
        )
    }
}

pub(super) struct Contact {
    raw256: i32,
    resist: i32,
    self_percent: i32,
    /// The stored fire part: its raw roll and the defender's fire resistance.
    fire: Option<(i32, i32)>,
}

impl Contact {
    pub(super) fn roll(
        combat: &mut Combat,
        reg: &UnitRegistry,
        unit: &Unit,
        weapon: &MountedWeaponStats,
    ) -> Option<Self> {
        if player_life()?.life256 <= 0 {
            return None;
        }
        let rank = reg.damage_tables()?.level;
        if rank < 1 {
            return None;
        }
        // The stock viewer has an effective skill rank and no invested skill tree.
        let (damage, to_hit, self_percent) = combat.sacrifice.as_ref()?.bonuses(rank, 0, 0);
        let hit = combat.defenses.hit(
            &mut combat.seed,
            unit,
            reg,
            combat.attack_rating,
            to_hit,
            player_level(),
        )?;
        let enhanced = combat.percent(weapon, selected_aura(), rank) + damage;
        let raw256 = if hit {
            roll_melee_pct256(
                &mut combat.seed,
                weapon.damage[0],
                weapon.damage[1],
                enhanced,
            )
        } else {
            0
        };
        let resist = reg.effective_resist(unit);
        // St29 fills the stored hit with this frame's caster stats: min + RollLimited(max - min)
        // on the attacker seed, after the physical roll (no Paladin fire mastery).
        let fire = hit
            .then(|| crate::classfx::damage_aura::caster_fire256(reg))
            .flatten()
            .map(|[min, max]| {
                let spread = if max > min { combat.seed.roll_limited(max - min) as i32 } else { 0 };
                (min + spread, resist[2])
            });
        Some(Self {
            raw256,
            resist: resist[0],
            self_percent,
            fire,
        })
    }

    pub(super) fn release(
        &self,
        reg: &mut UnitRegistry,
        strike: &Strike,
        origin: [f32; 3],
    ) -> Option<()> {
        let unit = resolve_living(reg, strike.target)?;
        if self.raw256 == 0 || in_town(reg, origin) {
            return None;
        }
        let physical = apply_resist(self.raw256, self.resist);
        let cost = apply_ratio(physical.min(unit.hp256).max(0), self.self_percent, 100);
        let [a, b] = [origin, unit.pos].map(|p| cell_of([p[0], p[2]]));
        let reaches = !in_town(reg, unit.pos)
            && in_melee_range(
                a,
                b,
                PLAYER_SIZE,
                unit.size[0],
                strike.weapon.range_adder as u32,
                1,
            );
        player_life()?;
        let alive = with_player(0, |player| {
            if cost > 0 {
                let after = player.life256.saturating_sub(cost);
                player.life256 = if after < 256 { 0 } else { after };
            }
            player.life256 > 0
        })?;
        if alive && reaches {
            match self.fire {
                // One hit event; both parts keep the resistances of the stored attack.
                Some((fire256, fire_resist)) => {
                    reg.stored_fire_strike(
                        strike.target.id,
                        "Sacrifice",
                        [self.raw256, fire256],
                        [self.resist, fire_resist],
                    );
                }
                None => {
                    reg.companion_strike_packet(
                        strike.target.id,
                        "Sacrifice",
                        self.raw256,
                        self.resist,
                        0,
                        None,
                        false,
                    );
                }
            }
        }
        Some(())
    }
}
