//! VFX Lighting Quality: original per-class particle point-light admission budgets (STATIC).
//!
//! Stored option values (menu order in `videooptionspanelhd.json`):
//! - `0` = Low (view constant `2`)
//! - `1` = Medium (view constant `3`)
//! - `2` = High (view constant `4`, original descriptor default)
//! - `3` = Ultra (view constant `5`, viewer default)
//!
//! The particle light pool gather task indexes three 6-entry admission tables by `min(stored + 2, 5)`:
//! - class 0 (default / cast particle lights): `[0, 0, 0, 24, 144, 1024]`
//! - class 1 (unused by the pool writer): `[0, 0, 0, 16, 64, 1024]`
//! - class 2 (environment / object path particle lights): `[0, 0, 0, 48, 576, 1024]`
//!
//! Classes 0 and 2 share one counter. When the view constant is below 5, the original gather moves
//! overflowed lights to a compact secondary list whose consumer is UNRESOLVED. The viewer's current
//! light buffer holds up to `map_lights::MAX_POINTS` (64) point lights total, so Low (0) and Medium
//! (24 / 48) tighten particle-light admission below the host cap while High and Ultra remain bounded
//! by the host buffer capacity.

/// Selector environment variable (`low` / `medium` / `high` / `ultra`, or stored value `0..=3`).
pub const ENV: &str = "D2R_VFX_LIGHTING_QUALITY";

/// Particle light pool class from the original gather task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LightClass {
    /// Class 0: non-environment particle lights (e.g. skill casts).
    Default = 0,
    /// Class 1: unused by the particle light writer.
    Unused = 1,
    /// Class 2: environment / object path particle lights (e.g. camp fires, lanterns).
    Environment = 2,
}

const BUDGET_CLASS_0: [usize; 6] = [0, 0, 0, 24, 144, 1024];
const BUDGET_CLASS_1: [usize; 6] = [0, 0, 0, 16, 64, 1024];
const BUDGET_CLASS_2: [usize; 6] = [0, 0, 0, 48, 576, 1024];

/// One VFX Lighting Quality stored value (`0..=3`: Low, Medium, High, Ultra).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tier(pub u8);

impl Tier {
    pub const LOW: Tier = Tier(0);
    pub const MEDIUM: Tier = Tier(1);
    pub const HIGH: Tier = Tier(2);
    pub const ULTRA: Tier = Tier(3);

    /// Original descriptor default (High = 2).
    pub const ORIGINAL_DEFAULT: Tier = Tier::HIGH;
    /// Viewer default (Ultra = 3), matching top-tier behavior.
    pub const VIEWER_DEFAULT: Tier = Tier::ULTRA;

    /// Clamps a stored value to `0..=3`, matching the option descriptor.
    pub fn from_stored(stored: i64) -> Self {
        Tier(stored.clamp(0, 3) as u8)
    }

    /// Parses a menu word (`low`, `medium`, `high`, `ultra`) or stored value (`0..=3`).
    pub fn parse(s: &str) -> Option<Self> {
        let w = s.trim().to_ascii_lowercase();
        Some(match w.as_str() {
            "low" | "0" => Tier::LOW,
            "medium" | "1" => Tier::MEDIUM,
            "high" | "2" => Tier::HIGH,
            "ultra" | "3" => Tier::ULTRA,
            _ => return None,
        })
    }

    /// Reads `D2R_VFX_LIGHTING_QUALITY`, falling back to Ultra. Reports an unknown value in the second field.
    pub fn from_env() -> (Self, Option<String>) {
        match std::env::var(ENV) {
            Ok(v) => match Self::parse(&v) {
                Some(t) => (t, None),
                None => (Self::VIEWER_DEFAULT, Some(v)),
            },
            Err(_) => (Self::VIEWER_DEFAULT, None),
        }
    }

    /// Menu label word.
    pub fn word(self) -> &'static str {
        ["Low", "Medium", "High", "Ultra"][self.0.min(3) as usize]
    }

    /// Option store word (lowercase).
    pub fn option_word(self) -> &'static str {
        ["low", "medium", "high", "ultra"][self.0.min(3) as usize]
    }

    /// Per-frame view constant `min(stored + 2, 5)` (`2..=5`).
    pub fn view_constant(self) -> u8 {
        (self.0.min(3) + 2).min(5)
    }

    /// Maximum particle lights admitted for `class` under the original gather budget table.
    pub fn budget(self, class: LightClass) -> usize {
        budget_at(self.view_constant(), class)
    }
}

/// Admission budget for a view constant index (`0..=5`) and light class (STATIC).
pub fn budget_at(view_constant: u8, class: LightClass) -> usize {
    let i = view_constant.min(5) as usize;
    match class {
        LightClass::Default => BUDGET_CLASS_0[i],
        LightClass::Unused => BUDGET_CLASS_1[i],
        LightClass::Environment => BUDGET_CLASS_2[i],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_match_original_tables() {
        assert_eq!(Tier::LOW.view_constant(), 2);
        assert_eq!(Tier::MEDIUM.view_constant(), 3);
        assert_eq!(Tier::HIGH.view_constant(), 4);
        assert_eq!(Tier::ULTRA.view_constant(), 5);

        assert_eq!((Tier::LOW.budget(LightClass::Default), Tier::LOW.budget(LightClass::Environment)), (0, 0));
        assert_eq!((Tier::MEDIUM.budget(LightClass::Default), Tier::MEDIUM.budget(LightClass::Environment)), (24, 48));
        assert_eq!((Tier::HIGH.budget(LightClass::Default), Tier::HIGH.budget(LightClass::Environment)), (144, 576));
        assert_eq!((Tier::ULTRA.budget(LightClass::Default), Tier::ULTRA.budget(LightClass::Environment)), (1024, 1024));

        assert_eq!(
            (0..=5).map(|i| budget_at(i, LightClass::Unused)).collect::<Vec<_>>(),
            vec![0, 0, 0, 16, 64, 1024]
        );
    }

    #[test]
    fn parse_and_clamp() {
        for (raw, expected) in [
            ("low", Tier::LOW),
            ("MEDIUM", Tier::MEDIUM),
            ("High", Tier::HIGH),
            ("ultra", Tier::ULTRA),
            ("0", Tier::LOW),
            ("1", Tier::MEDIUM),
            ("2", Tier::HIGH),
            ("3", Tier::ULTRA),
        ] {
            assert_eq!(Tier::parse(raw), Some(expected), "{raw}");
        }
        assert_eq!(Tier::parse("very-high"), None);
        assert_eq!(Tier::parse("4"), None);
        assert_eq!(Tier::from_stored(-5), Tier::LOW);
        assert_eq!(Tier::from_stored(99), Tier::ULTRA);
        assert_eq!(Tier::HIGH.word(), "High");
        assert_eq!(Tier::ULTRA.option_word(), "ultra");
    }
}
