use super::{CLASSIC_HZ, MountedWeaponStats, Row};

/// Delayed skill start scheduled when an equipped melee action is admitted.
#[derive(Clone)]
pub struct MeleeStartSound {
    pub(super) skill: u32,
    weapon: String,
    name: String,
    frames: u32,
}

impl MeleeStartSound {
    pub(super) fn read(row: &Row, weapons: &[Row]) -> Option<Self> {
        if row.get("stsounddelay")? != "1"
            || !row.get("stsoundclass")?.is_empty()
            || !matches!(row.get("stsuccessonly")?.as_str(), "" | "0")
        {
            return None;
        }
        let weapon = weapons
            .iter()
            .find(|r| r.get("code").is_some_and(|c| c == "ssd"))?;
        // Data File Guide, skills.txt stsounddelay: a one-handed large swing delays six frames.
        let frames = match weapon.get("hit class")?.as_str() {
            "1hsl" => 6,
            _ => return None,
        };
        Some(Self {
            skill: row.get("*Id")?.parse().ok()?,
            weapon: weapon.get("code")?.clone(),
            name: row.get("stsound").filter(|s| !s.is_empty())?.clone(),
            frames,
        })
    }

    pub(super) fn mounted(&self, weapon: &MountedWeaponStats) -> Option<Self> {
        (self.weapon == weapon.code).then(|| self.clone())
    }

    pub fn into_scheduled(self, press_time: f64) -> (f64, String) {
        (
            press_time + f64::from(self.frames) / f64::from(CLASSIC_HZ),
            self.name,
        )
    }
}
