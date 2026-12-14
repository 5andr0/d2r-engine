//! Retail skill-hover display math of the viewer (presentation only).
//!
//! The Sorceress skill hover damage lines (installed skilldesc line 75 endpoint expressions) computed from the viewer's
//! retail damage tables and practice masteries. Display only: nothing here changes a unit, a hit or a resource.
//! Compiled only with the `retail-display` feature (and in this crate's tests): retail combat stays
//! out of ES builds, and the connected client computes its own display ranges in `d2r-client`
//! (`presentation/skill_hover_damage.rs`, `character_damage.rs`). Moved unchanged from `sorceress_mastery.rs`.
//! Boundary audit: `wiki/Technical/Retail combat boundary.md`.
use super::{DamageRule, UnitRegistry};
use std::collections::HashMap;

/// Installed Sorceress skilldesc line 75 endpoint expressions supported by the skill hover.
#[derive(Clone, Copy, Debug)]
pub enum SpellDamageDisplay {
    Impact,
    PerSecond(i32),
    MeteorFire,
}

impl SpellDamageDisplay {
    pub fn lines(desc: &d2r_game::skills::Tsv, row: &[String], labels: &HashMap<String, String>) -> Vec<(Self, String)> {
        (1..=6).filter_map(|i| {
            let get = |field: &str| desc.get(row, &format!("{field}{i}"));
            let formula = Self::from_columns(get("descline"), get("desccalca"), get("desccalcb"))?;
            Some((formula, labels.get(get("desctexta"))?.clone()))
        }).collect()
    }

    fn from_columns(line: &str, min: &str, max: &str) -> Option<Self> {
        if line != "75" { return None; }
        match (min, max) {
            ("enma", "exma") => Some(Self::Impact),
            ("enms*12/256", "exms*12/256") => Some(Self::PerSecond(12)),
            ("enms*25*3/256", "exms*25*3/256") => Some(Self::PerSecond(25 * 3)),
            ("m1eo*25*3*(mael+100)/100/256", "m1ey*25*3*(mael+100)/100/256") => Some(Self::MeteorFire),
            _ => None,
        }
    }

    pub fn text(self, reg: &UnitRegistry, skill: &str, missile1: &str, format: &str) -> Option<String> {
        let tables = reg.damage_tables()?;
        let row = tables.skill(skill)?;
        if !row.sorceress { return None; }
        let masteries = reg.masteries_for(skill);
        let scaled = match self {
            Self::MeteorFire => {
                let missile = tables.missile(missile1)?;
                if missile.etype != "fire" || !missile.apply_mastery { return None; }
                let base = missile.elem_range256(tables.level).map(|v| v * 25 * 3);
                masteries.damage_range(2, base)
            }
            // CL1.skill-52: Enchant's enma / exma carry the Warmth synergy (practice rank) before the mastery, as its state does.
            Self::Impact if skill == super::enchant::SKILL => reg.enchant_range256(super::enchant::warmth_rank())?.0,
            _ => {
                let DamageRule::Table { range256, .. } = tables.rule_with_masteries(skill, None, masteries) else { return None };
                let factor = if let Self::PerSecond(n) = self { n } else { 1 };
                range256.map(|v| v * factor)
            }
        };
        let [min, max] = scaled.map(|v| (v / 256).to_string());
        Some(format.replacen("%d", &min, 1).replacen("%d", &max, 1))
    }
}
