//! Skill 89 posts the owner's passive resistance to the new summon at creation.
use super::{Attack, BTreeSet, Roster, Spec, Tsv, goat, units::Unit};
use crate::ground_item::GroundItem;

pub(super) struct Source {
    minimum: i32,
    maximum: i32,
    recipients: BTreeSet<u32>,
}

impl Source {
    pub(super) fn read(skills: &Tsv) -> Option<Self> {
        let row = skills.rows.iter().find(|r| skills.get(r, "*Id") == "89")?;
        let get = |field| skills.get(row, field);
        if get("charclass") != "nec"
            || get("passive") != "1"
            || get("passivestate") != "summonresist"
            || get("passivestat1") != "passive_summon_resist"
            || get("passivecalc1") != "dm12"
        {
            return None;
        }
        // The skeleton handler calls SetSummonResistance directly. The ordinary
        // golem, equipped golem and bound demon handlers call it after pet setup.
        let recipients = skills
            .rows
            .iter()
            .filter(|r| {
                !skills.get(r, "pettype").is_empty()
                    && matches!(skills.get(r, "srvdofunc"), "31" | "56" | "57" | "158")
            })
            .filter_map(|r| skills.get(r, "*Id").parse().ok())
            .collect();
        Some(Self {
            minimum: get("Param1").parse().ok()?,
            maximum: get("Param2").parse().ok()?,
            recipients,
        })
    }

    pub(super) fn apply(
        &self,
        unit: &mut Unit,
        spec: &Spec,
        item: Option<&GroundItem>,
        owner_rank: u8,
    ) {
        if owner_rank == 0 || !self.recipients.contains(&spec.skill) {
            return;
        }
        let bonus = goat::diminishing(self.minimum, self.maximum, i32::from(owner_rank));
        let intrinsic_fire = match spec.attack {
            Attack::FireStrike(_, _, _, d) => d.absorb_pct,
            _ => 0,
        };
        for (channel, stat, intrinsic) in [
            (2, "item_absorbfire_percent", intrinsic_fire),
            (3, "item_absorblight_percent", 0),
            (4, "item_absorbcold_percent", 0),
        ] {
            let absorb = item.and_then(|i| i.stats.get(stat)).copied().unwrap_or(0);
            if intrinsic.saturating_add(absorb) <= 0 {
                unit.resist_add[channel] = unit.resist_add[channel].saturating_add(bonus);
            }
        }
        unit.resist_add[5] = unit.resist_add[5].saturating_add(bonus);
    }
}

impl Roster {
    /// Effective skill 89 rank on this owner; class/session teardown clears it.
    /// The ordinary class runtime currently has no learned or item-granted rank supplier.
    pub fn set_owner_summon_resist_rank(&mut self, rank: u8) {
        self.summon_resist_rank = rank;
    }
}

#[cfg(test)]
#[path = "companion_summon_resist_tests.rs"]
mod tests;
