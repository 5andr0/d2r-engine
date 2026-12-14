use super::*;
use crate::classfx::transformed_melee::{ManaCost, diminishing_stat};
use crate::map_player_hit::{can_afford_cast_mana, spend_player_mana};

pub(super) struct Rules {
    mana: ManaCost,
    duration: [i32; 2],
    chance: [i32; 2],
}

impl Rules {
    pub(super) fn read(row: &Row) -> Option<Self> {
        if ![
            ("skill", "Conversion"),
            ("srvstfunc", "32"),
            ("srvdofunc", "79"),
            ("auratargetstate", "conversion"),
            ("auralencalc", "ln12"),
            ("calc1", "dm34"),
            ("anim", "A1"),
            ("SrcDam", "128"),
            ("AttackNoMana", "1"),
        ]
        .iter()
        .all(|(k, v)| row.get(*k).is_some_and(|s| s == v))
        {
            return None;
        }
        Some(Self {
            mana: ManaCost::parse(row).ok()?,
            duration: [int(row, "Param1")?, int(row, "Param2")?],
            chance: [int(row, "Param3")?, int(row, "Param4")?],
        })
    }
    pub(super) fn affordable(&self) -> Option<bool> {
        can_afford_cast_mana(self.mana.cost256(1))
    }
}

pub(super) struct Contact {
    rank: i32,
    physical: Option<i32>,
}
impl Contact {
    pub(super) fn roll(
        combat: &mut Combat,
        reg: &UnitRegistry,
        target: &Unit,
        weapon: &MountedWeaponStats,
    ) -> Option<Self> {
        let rank = reg.damage_tables()?.level;
        let hit = combat.defenses.hit(
            &mut combat.seed,
            target,
            reg,
            combat.attack_rating,
            0,
            player_level(),
        )?;
        let percent = combat.percent(weapon, selected_aura(), rank);
        let physical = hit.then(|| {
            roll_melee_pct256(
                &mut combat.seed,
                weapon.damage[0],
                weapon.damage[1],
                percent,
            )
        });
        Some(Self { rank, physical })
    }
    pub(super) fn release(
        &self,
        combat: &mut Combat,
        strike: &Strike,
        reg: &mut UnitRegistry,
        grid: &CollisionGrid,
        at: [f32; 3],
    ) -> Option<()> {
        let target = strike.target(reg, grid, at)?;
        let level = combat.defenses.monster_level(target)?;
        let world = target.pos;
        let can_switch = reg.convertible(target);
        let rules = combat.conversion.as_ref()?;
        if !spend_player_mana(rules.mana.cost256(self.rank))?.2 {
            return None;
        }
        // St32 allocates the combat record even on a miss. Do79 checks that record.
        if can_switch
            && combat.seed.roll_limited(100) < diminishing_stat(self.rank, rules.chance) as u32
        {
            let duration = (rules.duration[0] + (self.rank - 1) * rules.duration[1]).max(1) as u64;
            if reg.convert(strike.target, duration, player_level(), level) {
                super::stun_overlay::converted(strike.target);
                // states.txt conversion (53) plays onsound on the receiver.
                crate::classfx::ring_presentation::queue_state_sound((
                    116, strike.target.id, world, "paladin_conversion",
                ));
                return Some(());
            }
        }
        if let Some(d) = self.physical {
            // Conversion has SrcDam 128: Holy Fire's caster fire stats join the strike.
            match crate::classfx::damage_aura::caster_fire256(reg) {
                Some(fire) => reg.damage_fire_strike(strike.target.id, "Conversion", [d; 2], fire),
                None => reg.damage_physical_table(strike.target.id, "Conversion", None, [d; 2]),
            };
        }
        Some(())
    }
}
