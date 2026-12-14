//! Terror zones ("desecrated" levels) from `data/hd/global/excel/desecratedzones.json`.
//!
//! DATA: per game version (`expansion`, `rotw`) and difficulty, `defaults.bound_incl_min` /
//! `bound_incl_max` (the monster level bounds of a terrorized level), `boost_level`,
//! `boost_experience_percent`; the zone list (`zones[].levels[].level_id`, plus `manual_zones`).
//! `difficulty_scale` (the player count floor of a terrorized monster).
//!
//! STATIC:
//! - level = max(base, bound_incl_min, min(reference + boost_level, bound_incl_max)), reference = the
//!   level of the first player in the game, frozen when the zone is installed; base = the level the
//!   monster has without terror (area level on Nightmare / Hell unless `noRatio` / `boss`, else
//!   monstats `Level`). The page slider stands for the zone term `min(reference + boost_level, max)`
//!   clamped to the bounds of the difficulty: [`DiffRule::monster_level`].
//! - experience: monstats `Exp` + `Exp * boost_experience_percent / 100` (kept as a 16-bit value), then
//!   the monlvl XP ratio at the terror level ([`crate::stats`]).
//! - champion +2 levels (experience x3), unique / super unique / herald +3 (x5) after the terror level,
//!   no clamp, without re-deriving life / defense / damage (STATIC, second pass); minions UNRESOLVED.
//! - a zone without `difficulty_scale` takes the defaults value, else 1 (STATIC); heralds: the tier
//!   applies last (life on the final max life, damage percent added), STATIC.
//! - resistances and block: the difficulty's columns, unchanged (STATIC).
//! - only monsters with monstats `CannotDesecrate` unset and `Align` 0 are terrorized (STATIC).
//! UNRESOLVED: a per-class record that forces difficulty index 0; treasure classes.
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct DiffRule {
    pub min: i32,
    pub max: i32,
    pub boost_level: i32,
    pub boost_experience_percent: i32,
    /// `difficulty_scale`: the player count floor for life / experience scaling (None = not in the file).
    pub difficulty_scale: Option<i32>,
}

/// Classic player count scaling (STATIC per cleanup): life % and experience % for `n` players:
/// 1 player 0 %, 2 players 50 % .. 8 players 350 % (index 0 also 0); 9 and more -> life (n-2)*50,
/// experience (n+26)*10.
pub fn player_bonus(n: i32) -> (i32, i32) {
    if n <= 8 {
        let p = [0, 0, 50, 100, 150, 200, 250, 300, 350][n.max(0) as usize];
        (p, p)
    } else {
        ((n - 2) * 50, (n + 26) * 10)
    }
}

impl DiffRule {
    /// The terrorized monster level for zone level `zone` (the slider: `min(reference + boost_level,
    /// max)`) and the untouched level `base`: max(base, min, min(zone, max)) (STATIC).
    pub fn monster_level(&self, base: i32, zone: i32) -> i32 {
        base.max(self.min).max(zone.min(self.max))
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Zone {
    pub id: String,
    pub level_ids: Vec<i32>,
}

/// One herald tier of `defaults.herald_tiers` (DATA; the installed 3.3.93847 file has them only in the
/// `rotw` game version on Hell). How the boosts stack with the other modifiers: UNRESOLVED.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct HeraldTier {
    pub herald_health: i32,
    pub herald_damage: i32,
    pub tc_level_boost: Option<i32>,
    pub minion_health: i32,
    pub minion_damage: i32,
    pub minions: [i32; 2],
    pub unique_mods: [i32; 2],
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct HeraldSet {
    pub version: String,
    pub difficulty: usize,
    /// `max_herald_tiers` of the difficulty block.
    pub max_tiers: i32,
    pub tiers: Vec<HeraldTier>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TerrorRules {
    /// (game version key, [normal, nightmare, hell]).
    pub versions: Vec<(String, [Option<DiffRule>; 3])>,
    /// Herald tiers per game version and difficulty (only blocks that name them).
    pub heralds: Vec<HeraldSet>,
    pub zones: Vec<Zone>,
}

pub const DIFFICULTY_KEYS: [&str; 3] = ["normal", "nightmare", "hell"];
/// HOST POLICY: the viewer's game is an expansion game; the `rotw` block is kept and compared.
pub const HOST_VERSION: &str = "expansion";

impl TerrorRules {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = String::from_utf8_lossy(bytes);
        let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        let first = v.get("desecrated_zones").and_then(Value::as_array).and_then(|a| a.first()).ok_or("no desecrated_zones[0]")?;
        let mut out = TerrorRules::default();
        if let Some(gd) = first.get("game_difficulties").and_then(Value::as_object) {
            for (ver, block) in gd {
                let mut rules = [None; 3];
                for (i, k) in DIFFICULTY_KEYS.iter().enumerate() {
                    let db = block.get(*k);
                    let d = db.and_then(|d| d.get("defaults"));
                    let max_tiers = db.and_then(|b| b.get("max_herald_tiers")).and_then(Value::as_i64);
                    let tiers: Vec<HeraldTier> = d
                        .and_then(|d| d.get("herald_tiers"))
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .map(|t| {
                            let n = |f: &str| t.get(f).and_then(Value::as_i64).map(|x| x as i32);
                            HeraldTier {
                                herald_health: n("herald_health_boost_percent").unwrap_or(0),
                                herald_damage: n("herald_damage_boost_percent").unwrap_or(0),
                                tc_level_boost: n("herald_treasure_class_level_boost"),
                                minion_health: n("minion_health_boost_percent").unwrap_or(0),
                                minion_damage: n("minion_damage_boost_percent").unwrap_or(0),
                                minions: [n("min_minions").unwrap_or(0), n("max_minions").unwrap_or(0)],
                                unique_mods: [n("min_unique_mods").unwrap_or(0), n("max_unique_mods").unwrap_or(0)],
                            }
                        })
                        .collect();
                    if max_tiers.is_some() || !tiers.is_empty() {
                        out.heralds.push(HeraldSet { version: ver.clone(), difficulty: i, max_tiers: max_tiers.unwrap_or(0) as i32, tiers });
                    }
                    let n = |f: &str| d.and_then(|d| d.get(f)).and_then(Value::as_i64).map(|x| x as i32);
                    if let (Some(min), Some(max)) = (n("bound_incl_min"), n("bound_incl_max")) {
                        rules[i] = Some(DiffRule { min, max, boost_level: n("boost_level").unwrap_or(0), boost_experience_percent: n("boost_experience_percent").unwrap_or(0), difficulty_scale: n("difficulty_scale") });
                    }
                }
                out.versions.push((ver.clone(), rules));
            }
        }
        for key in ["zones", "manual_zones"] {
            for z in first.get(key).and_then(Value::as_array).into_iter().flatten() {
                let id = z.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
                let level_ids = z.get("levels").and_then(Value::as_array).into_iter().flatten().filter_map(|l| l.get("level_id").and_then(Value::as_i64)).map(|x| x as i32).collect();
                out.zones.push(Zone { id, level_ids });
            }
        }
        if out.versions.is_empty() {
            return Err("no game_difficulties".into());
        }
        Ok(out)
    }

    /// The rules of the host game version (falls back to the first version in the file).
    pub fn host(&self) -> [Option<DiffRule>; 3] {
        self.versions.iter().find(|(k, _)| k == HOST_VERSION).or(self.versions.first()).map(|(_, r)| *r).unwrap_or([None; 3])
    }

    /// Slider range: lowest min .. highest max of the host rules (3..96 in the installed file).
    pub fn slider_range(&self) -> Option<[i32; 2]> {
        let r: Vec<DiffRule> = self.host().into_iter().flatten().collect();
        Some([r.iter().map(|d| d.min).min()?, r.iter().map(|d| d.max).max()?])
    }

    /// `Some(level)` when `level` lies in the bounds of difficulty `d` (DATA); `None` outside.
    pub fn level_in(&self, d: usize, level: i32) -> Option<i32> {
        let r = self.host()[d.min(2)]?;
        (r.min..=r.max).contains(&level).then_some(level)
    }

    /// Herald tiers of difficulty `d`: the host version's when it has tiers, else the first version that has.
    pub fn herald_set(&self, d: usize) -> Option<&HeraldSet> {
        let with = |h: &&HeraldSet| h.difficulty == d && !h.tiers.is_empty();
        self.heralds.iter().filter(with).find(|h| h.version == HOST_VERSION).or_else(|| self.heralds.iter().find(with))
    }

    /// Is levels.txt `Id` a terror zone level (in any zone of the file)?
    pub fn is_zone_level(&self, level_id: i32) -> bool {
        self.zones.iter().any(|z| z.level_ids.contains(&level_id))
    }

    /// Zone id of a level, if any.
    pub fn zone_of(&self, level_id: i32) -> Option<&str> {
        self.zones.iter().find(|z| z.level_ids.contains(&level_id)).map(|z| z.id.as_str())
    }
}
