//! Selectable monster ranks and modifiers for the Bestiary overview.
//! Installed tables supply the choices and coefficients. Callback behavior uses the local D2R
//! rank evidence and the classic reconstruction where retail behavior remains unverified.
use crate::stats::Stats;
use crate::{Entry, Tables};

pub const MAX_MODIFIER_SLOTS: usize = 5;

const STRONG: u16 = 5;
const FAST: u16 = 6;
const CURSED: u16 = 7;
const RESISTANT: u16 = 8;
const FIRE: u16 = 9;
const CHAMPION: u16 = 16;
const LIGHTNING: u16 = 17;
const COLD: u16 = 18;
const POISON: u16 = 23;
const THIEF: u16 = 24;
const MANA_BURN: u16 = 25;
const TELEPORT: u16 = 26;
const SPECTRAL_HIT: u16 = 27;
const STONE_SKIN: u16 = 28;
const MULTISHOT: u16 = 29;
const AURA: u16 = 30;
const GHOSTLY: u16 = 36;
const FANATIC: u16 = 37;
const POSSESSED: u16 = 38;
const BERSERKER: u16 = 39;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rank {
    #[default]
    Normal,
    Champion,
    Unique,
}

/// The installed monumod `id`, also used by superuniques `Mod1` through `Mod3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModifierId(pub u16);

impl ModifierId {
    pub const GHOSTLY: Self = Self(GHOSTLY);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modifier {
    pub id: ModifierId,
    pub label: String,
    pub tip: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub modifier: Modifier,
    pub unavailable: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub rank: Rank,
    /// Roll order. Fixed modifiers are applied in their original order before this list.
    pub selected: Vec<ModifierId>,
    pub fixed: Vec<Modifier>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    pub stats: Stats,
    /// Raw velocity-percent stat added by active modifiers. AI and animation rates are separate.
    pub movement_bonus_percent: i32,
    /// Possessed immunity to curse skills. Battle Cry and Cloak of Shadows can still apply.
    pub curse_immune: bool,
    pub suppresses_regeneration: bool,
    /// Conditional behavior and unresolved values for the overview.
    pub effects: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ModifierProfile {
    pub allow_champion: bool,
    pub allow_unique: bool,
    pub default_rank: Rank,
    pub fixed: Vec<Modifier>,
    unique_budget: usize,
    options: Vec<(Rank, Candidate)>,
    velocity: i32,
    willowisp: bool,
    lord_de_seis: bool,
    damage_factor: Option<i32>,
    champion_life: Option<i32>,
    unique_life: Option<i32>,
    champion_damage: Option<i32>,
    champion_rating: Option<i32>,
    strong_damage: Option<i32>,
    strong_rating: Option<i32>,
    champion_element: [Option<i32>; 2],
    unique_element: [Option<i32>; 2],
    curse_chance: Option<i32>,
}

/// Ordinary pack eligibility comes from the difficulty's installed level lists. Named encounters
/// use their superunique row and the classic boss exceptions, independently of those lists.
pub fn profile(t: &Tables, entry: &Entry, difficulty: usize) -> ModifierProfile {
    let d = difficulty.min(2);
    let ms = &t.monstats;
    let su = &t.superuniques;
    let row = entry.row;
    let class = ms.get(row, "Id");
    let base_id = ms.get(row, "BaseId");
    // Catalogue `Entry::boss` is also set for all SuperUnique entries.
    let boss_class = ms.flag(row, "boss");
    let prime_evil_class = ms.flag(row, "primeevil");
    let rolls_on_boss = matches!(class, "griswold" | "radament" | "nihlathakboss");
    let fixed_row = entry.su_row.or_else(|| crate::palette::dedicated_superunique(t, row));
    let hostile = !class.is_empty()
        && entry.enabled
        && entry.killable
        && !entry.npc
        && ms.int(row, "Align") == 0;
    let ordinary = hostile
        && fixed_row.is_none()
        && !prime_evil_class
        && (!boss_class || base_id == "putriddefiler1")
        && in_pack_pool(t, class, d, row);
    let named = hostile && (fixed_row.is_some() || rolls_on_boss);
    let mut profile = ModifierProfile {
        allow_champion: ordinary,
        allow_unique: ordinary || named,
        default_rank: if named { Rank::Unique } else { Rank::Normal },
        fixed: Vec::new(),
        unique_budget: if ordinary {
            d + 1
        } else if named && (!boss_class || rolls_on_boss) && !prime_evil_class {
            d
        } else {
            0
        },
        options: Vec::new(),
        velocity: ms.int(row, "Velocity"),
        willowisp: ms.get(row, "MonType") == "willowisp",
        lord_de_seis: fixed_row.is_some_and(|r| su.get(r, "Superunique") == "Lord De Seis"),
        damage_factor: t
            .difficulty_levels
            .int_opt(d, "ChampionDamageBonus")
            .filter(|_| d < t.difficulty_levels.len()),
        champion_life: t.monumod_constant(d + 4),
        unique_life: t.monumod_constant(d + 7),
        champion_damage: t.monumod_constant(11),
        champion_rating: t.monumod_constant(10),
        strong_damage: t.monumod_constant(15),
        strong_rating: t.monumod_constant(13),
        champion_element: [t.monumod_constant(d + 22), t.monumod_constant(d + 25)],
        unique_element: [t.monumod_constant(d + 28), t.monumod_constant(d + 31)],
        curse_chance: t.monumod_constant(34),
    };
    let mt = t.montype_chain(ms.get(row, "MonType"));
    let ex = ms.get(row, "MonStatsEx");
    let modes = t.monstats2.find("Id", if ex.is_empty() { class } else { ex });
    let mut by_id = std::collections::HashMap::new();
    let table = &t.monumod;
    for r in 0..table.len() {
        let Ok(id @ 1..) = table.get(r, "id").parse::<u16>() else {
            continue;
        };
        by_id.entry(id).or_insert(r);
        let champion = table.flag(r, "champion");
        let rank = if champion {
            Rank::Champion
        } else {
            Rank::Unique
        };
        let weights = if champion {
            ["cpick", "cpick (N)", "cpick (H)"]
        } else {
            ["upick", "upick (N)", "upick (H)"]
        };
        if !weights.iter().any(|column| table.int(r, column) > 0) {
            continue;
        }
        let has_mode = |mode| modes.is_some_and(|r| t.monstats2.flag(r, mode));
        let unavailable = if !table.flag(r, "enabled") {
            Some("Disabled in the installed modifier table.")
        } else if table.int(r, weights[d]) <= 0 {
            Some("This modifier does not roll on this difficulty.")
        } else if ["exclude1", "exclude2"]
            .into_iter()
            .map(|column| table.get(r, column))
            .take_while(|exclude| !exclude.is_empty() && *exclude != "0")
            .any(|exclude| mt.iter().any(|kind| kind.eq_ignore_ascii_case(exclude)))
        {
            Some("This monster type is excluded by the installed modifier table.")
        } else {
            match table.int(r, "fPick") {
                0 => None,
                1 => (!has_mode("mA1")).then_some("Requires the Attack 1 mode."),
                2 => (ms.flag(row, "isMelee") || ms.flag(row, "nomultishot"))
                    .then_some("Requires a monster that supports multiple shots."),
                3 => (!has_mode("mWL")).then_some("Requires a walk mode."),
                _ => Some("This modifier's monster requirement is unresolved."),
            }
        };
        let modifier = profile.describe(t, id, table.get(r, "uniquemod"));
        profile.options.push((
            rank,
            Candidate {
                modifier,
                unavailable,
            },
        ));
    }
    if let Some(r) = fixed_row.filter(|_| named) {
        for column in ["Mod1", "Mod2", "Mod3"] {
            let Ok(id @ 1..) = su.get(r, column).parse::<u16>() else {
                continue;
            };
            let row = by_id.get(&id).copied();
            // The classic spawn path explicitly omitted Thief, which is disabled in retail data.
            if id == THIEF && row.is_none_or(|r| !table.flag(r, "enabled")) {
                continue;
            }
            let name = row.map_or("", |r| table.get(r, "uniquemod"));
            profile.fixed.push(profile.describe(t, id, name));
        }
    }
    profile
}

fn in_pack_pool(t: &Tables, class: &str, difficulty: usize, row: usize) -> bool {
    let (prefix, alternates) = if difficulty == 0 {
        ("umon", Vec::new())
    } else {
        let ms = &t.monstats;
        let eligible = |r| ms.flag(r, "isSpawn") && ms.int(r, "Rarity") > 0;
        // PlaceSpawn can substitute its linked monster after a weighted pick.
        let alternates = (0..ms.len())
            .filter(|&r| eligible(r) && ms.flag(r, "placespawn"))
            .filter(|&r| ms.get(r, "spawn").eq_ignore_ascii_case(class))
            .map(|r| ms.get(r, "Id"))
            .collect::<Vec<_>>();
        if !eligible(row) && alternates.is_empty() {
            return false;
        }
        ("nmon", alternates)
    };
    let columns: Vec<_> = (1..=25)
        .filter_map(|i| t.levels.col(&format!("{prefix}{i}")))
        .collect();
    let class_weighted =
        difficulty == 0 || (t.monstats.flag(row, "isSpawn") && t.monstats.int(row, "Rarity") > 0);
    t.levels.rows.iter().any(|row| {
        columns.iter().filter_map(|&i| row.get(i)).any(|id| {
            (class_weighted && id.eq_ignore_ascii_case(class))
                || alternates
                    .iter()
                    .any(|other| id.eq_ignore_ascii_case(other))
        })
    })
}

impl ModifierProfile {
    /// Number of editable slots, excluding the fixed entries shown in their own slots.
    pub fn roll_budget(&self, rank: Rank) -> usize {
        match rank {
            Rank::Champion if self.allow_champion => 1,
            Rank::Unique if self.allow_unique => self
                .unique_budget
                .min(MAX_MODIFIER_SLOTS.saturating_sub(self.fixed.len())),
            _ => 0,
        }
    }

    /// Pass the other controls' selected IDs to evaluate availability for a particular control.
    pub fn candidates(&self, rank: Rank, occupied: &[ModifierId]) -> Vec<Candidate> {
        self.options
            .iter()
            .filter(|(kind, _)| *kind == rank)
            .map(|(_, candidate)| {
                let mut candidate = candidate.clone();
                let id = candidate.modifier.id;
                candidate.unavailable = candidate.unavailable.or_else(|| {
                    if self.roll_budget(rank) == 0 {
                        Some("This rank has no editable modifiers here.")
                    } else if rank == Rank::Unique && self.fixed.iter().any(|fixed| fixed.id == id)
                    {
                        Some("This modifier is already fixed on the monster.")
                    } else if occupied.contains(&id) {
                        Some("This modifier is already selected.")
                    } else if occupied.len() >= self.roll_budget(rank) {
                        Some("All modifier slots for this rank are filled.")
                    } else {
                        None
                    }
                });
                candidate
            })
            .collect()
    }

    /// Retains the first eligible occurrence of each requested ID. Champion rank defaults to
    /// the ordinary Champion type when the current selection has no valid champion modifier.
    pub fn resolve(&self, rank: Rank, requested: &[ModifierId]) -> Selection {
        let rank = match rank {
            Rank::Champion if self.allow_champion => rank,
            Rank::Unique if self.allow_unique => rank,
            _ => self.default_rank,
        };
        let fixed = if rank == Rank::Unique {
            self.fixed.clone()
        } else {
            Vec::new()
        };
        let mut selected = Vec::new();
        let budget = self.roll_budget(rank);
        for &id in requested {
            if selected.len() == budget {
                break;
            }
            if self.rollable(rank, id)
                && !selected.contains(&id)
                && !fixed.iter().any(|entry| entry.id == id)
            {
                selected.push(id);
            }
        }
        if rank == Rank::Champion
            && selected.is_empty()
            && self.rollable(rank, ModifierId(CHAMPION))
        {
            selected.push(ModifierId(CHAMPION));
        }
        Selection {
            rank,
            selected,
            fixed,
        }
    }

    fn rollable(&self, rank: Rank, id: ModifierId) -> bool {
        self.options.iter().any(|(kind, candidate)| {
            *kind == rank && candidate.modifier.id == id && candidate.unavailable.is_none()
        })
    }

    /// The ordinary level offset of this rank; use `selection_level_bonus` for a chosen subtype.
    pub fn level_bonus(&self, rank: Rank) -> i32 {
        match rank {
            Rank::Champion if self.allow_champion => 2,
            Rank::Unique if self.allow_unique => 3,
            _ => 0,
        }
    }

    pub fn selection_level_bonus(&self, selection: &Selection) -> i32 {
        let selection = self.resolve(selection.rank, &selection.selected);
        self.rank_level_bonus(selection.rank, selection.selected.first().copied())
    }

    /// Rank life multiplier after player-count scaling, expressed as numerator and denominator.
    pub fn life_multiplier(&self, selection: &Selection) -> Option<(i32, i32)> {
        let selection = self.resolve(selection.rank, &selection.selected);
        let champion = if selection.rank == Rank::Champion { selection.selected.first().map(|id| id.0) } else { None };
        self.life_bonus(selection.rank, champion)
    }

    fn rank_level_bonus(&self, rank: Rank, subtype: Option<ModifierId>) -> i32 {
        if rank == Rank::Champion && subtype == Some(ModifierId(BERSERKER)) {
            3
        } else {
            self.level_bonus(rank)
        }
    }

    /// `base` uses the pre-rank level. Set its HP and XP to `Stats::for_players` first when a
    /// player-count adjustment applies. `at_rank_level` supplies the DM column for added hits.
    pub fn project(
        &self,
        selection: &Selection,
        base: &Stats,
        at_rank_level: &Stats,
    ) -> Projection {
        let selection = self.resolve(selection.rank, &selection.selected);
        let champion = if selection.rank == Rank::Champion {
            selection.selected.first().map(|id| id.0)
        } else {
            None
        };
        let elite = selection.rank != Rank::Normal;
        let mut out = Projection {
            stats: base.clone(),
            movement_bonus_percent: 0,
            curse_immune: champion == Some(POSSESSED),
            suppresses_regeneration: elite,
            effects: Vec::new(),
        };
        if !elite {
            return out;
        }

        out.stats.level +=
            self.rank_level_bonus(selection.rank, selection.selected.first().copied());
        let experience_multiplier =
            if selection.rank == Rank::Champion && champion != Some(BERSERKER) {
                3
            } else {
                5
            };
        out.stats.experience = out.stats.experience.saturating_mul(experience_multiplier);
        if let Some(bonus) = self.life_bonus(selection.rank, champion) {
            out.stats.hp = out.stats.hp.map(|hp| scaled(hp, bonus.0, bonus.1));
        } else {
            out.effects.push(
                "Rank life bonus is unresolved because its installed constant is missing.".into(),
            );
        }

        let mut damage = 0;
        let mut rating = 0;
        if selection.rank == Rank::Champion {
            let (d, ar) = self.attack_bonuses(champion.unwrap_or(CHAMPION));
            add_attack_bonuses(&mut out.effects, &mut damage, &mut rating, d, ar);
            match champion {
                Some(GHOSTLY) => {
                    out.stats.resist[0] = 80;
                    add_hit(&mut out.effects, "Cold damage on eligible hits", self.champion_element, at_rank_level, Some(150));
                }
                Some(FANATIC) => {
                    out.stats.defense = scaled(out.stats.defense, 30, 100);
                    out.movement_bonus_percent = self.fast_bonus();
                }
                Some(BERSERKER) => out.effects.push("Berserker level and experience use the classic subtype rules. D2R parity is unresolved.".into()),
                _ if self.velocity > 0 => out.movement_bonus_percent = 20,
                _ => {}
            }
            if out.curse_immune {
                out.effects
                    .push("Curse immune. Battle Cry and Cloak of Shadows can still apply.".into());
            }
        }

        let ids = selection
            .fixed
            .iter()
            .map(|modifier| modifier.id)
            .chain(selection.selected.iter().copied());
        for ModifierId(id) in ids.filter(|_| selection.rank == Rank::Unique) {
            match id {
                STRONG => {
                    let (d, ar) = self.attack_bonuses(id);
                    add_attack_bonuses(&mut out.effects, &mut damage, &mut rating, d, ar);
                }
                FAST => out.movement_bonus_percent += self.fast_bonus(),
                CURSED => out.effects.push(format!("{} chance to cast level {} Amplify Damage on eligible hits.",
                    self.curse_chance.map_or_else(|| "Unresolved".into(), |pct| format!("{pct}%")),
                    (out.stats.level / 5 + 1).max(1))),
                RESISTANT => apply_elemental_resists(&mut out.stats.resist, 100, 40),
                FIRE | COLD | LIGHTNING | POISON | MANA_BURN => {
                    let level = out.stats.level.max(1);
                    let (index, bonus, name, length, effect) = match id {
                        FIRE => (2, 75, "Fire damage on eligible hits", None, Some("Releases a fire and physical explosion on death. Exact D2R damage is unresolved.")),
                        LIGHTNING => (3, 75, "Lightning damage on eligible hits", None, Some("Releases charged bolts when struck or put into hit recovery.")),
                        COLD => (4, 75, "Cold damage on eligible hits", Some(5 * level + 100), Some("Releases a cold nova on death.")),
                        POISON => (5, 75, "Poison damage rate on eligible hits (raw)", Some(2 * (5 * level + 150)), Some("Can release a radial poison cloud.")),
                        _ => (1, 20, "Mana drain on eligible hits (before target modifiers)", None, None),
                    };
                    add_resist(&mut out.stats.resist, index, bonus);
                    add_hit(&mut out.effects, name, self.unique_element, at_rank_level, length);
                    out.effects.extend(effect.map(str::to_owned));
                }
                TELEPORT => out.effects.push("May teleport away when low on life or when a target approaches a ranged monster. Can recover some life at low health.".into()),
                SPECTRAL_HIT => {
                    apply_elemental_resists(&mut out.stats.resist, 75, 20);
                    add_hit(&mut out.effects, "One random element on eligible hits (fire, lightning, magic, cold or poison)", self.unique_element, at_rank_level, None);
                    out.effects.push("Spectral Hit adds 1.6 seconds of cold or poison duration when it rolls that element.".into());
                }
                STONE_SKIN => {
                    out.stats.defense = out.stats.defense.saturating_mul(2);
                    add_resist(&mut out.stats.resist, 0, 50);
                }
                MULTISHOT => out.effects.push("Fires three missiles when the missile supports Multiple Shots.".into()),
                AURA => out.effects.push(self.aura_effect(out.stats.level)),
                1 => out.effects.push("The fixed Random Name record affects name generation.".into()),
                _ => out.effects.push(format!("Combat effect of modifier {id} is unresolved.")),
            }
        }
        if damage != 0 && self.willowisp {
            out.effects.push("Classic Willowisp melee uses half the physical damage bonus. Missile and skill damage depend on their own damage sources.".into());
        }
        for attack in &mut out.stats.attacks {
            let physical_bonus = if self.willowisp && attack.mode == "A1" {
                damage / 2
            } else {
                damage
            };
            attack.min = scaled(attack.min, 100 + physical_bonus, 100);
            attack.max = scaled(attack.max, 100 + physical_bonus, 100);
            attack.to_hit = scaled(attack.to_hit, 100 + rating, 100);
        }
        out
    }

    fn life_bonus(&self, rank: Rank, champion: Option<u16>) -> Option<(i32, i32)> {
        let bonus = 100
            + match rank {
                Rank::Champion => self.champion_life?,
                Rank::Unique => self.unique_life?,
                Rank::Normal => 0,
            };
        Some(match champion {
            Some(POSSESSED) => (2 * bonus, 100),
            Some(BERSERKER) => (bonus, 400),
            _ => (bonus, 100),
        })
    }

    fn attack_bonuses(&self, id: u16) -> (Option<i32>, Option<i32>) {
        let scale = |value| Some(scaled(value?, self.damage_factor?, 100));
        match id {
            STRONG => (scale(self.strong_damage), scale(self.strong_rating)),
            BERSERKER => (scale(Some(300)), scale(Some(300))),
            _ => (scale(self.champion_damage), scale(self.champion_rating)),
        }
    }

    fn fast_bonus(&self) -> i32 {
        if self.velocity > 0 {
            (2048 / self.velocity - 128).clamp(10, 100)
        } else {
            0
        }
    }

    fn aura_effect(&self, level: i32) -> String {
        let aura_level = |div: i32| (level / div).clamp(1, 99);
        if self.lord_de_seis {
            return format!(
                "Fixed level {} Fanaticism aura in the classic reference.",
                aura_level(8)
            );
        }
        let mut choices = [
            ("Might", 6),
            ("Holy Fire", 6),
            ("Blessed Aim", 5),
            ("Holy Freeze", 7),
            ("Conviction", 8),
            ("Fanaticism", 8),
            ("Holy Shock", 8),
        ]
        .into_iter()
        .filter(|&(aura, _)| aura != "Holy Shock" || level >= 20)
        .map(|(aura, divisor)| format!("{aura} {}", aura_level(divisor)))
        .collect::<Vec<_>>();
        let last = choices.pop().unwrap_or_default();
        format!(
            "One aura is rolled. Possible aura levels are {}, or {last}.",
            choices.join(", ")
        )
    }

    fn describe(&self, t: &Tables, id: u16, internal: &str) -> Modifier {
        let (key, english) = match id {
            1 => ("", "Random Name"),
            STRONG => ("uniquextrastrong", "Extra Strong"),
            FAST => ("uniqueextrafast", "Extra Fast"),
            CURSED => ("uniquecursed", "Cursed"),
            RESISTANT => ("uniquemagicresistance", "Magic Resistant"),
            FIRE => ("uniquefireenchanted", "Fire Enchanted"),
            CHAMPION => ("", "Champion"),
            LIGHTNING => ("monsteruniqueprop2", "Lightning Enchanted"),
            COLD => ("monsteruniqueprop1", "Cold Enchanted"),
            POISON => ("", "Poison Enchanted"),
            THIEF => ("monsteruniqueprop8", "Thief"),
            MANA_BURN => ("monsteruniqueprop3", "Mana Burn"),
            TELEPORT => ("", "Teleportation"),
            SPECTRAL_HIT => ("monsteruniqueprop4", "Spectral Hit"),
            STONE_SKIN => ("monsteruniqueprop6", "Stone Skin"),
            MULTISHOT => ("monsteruniqueprop7", "Multiple Shots"),
            AURA => ("monsteruniqueprop9", "Aura Enchanted"),
            GHOSTLY => ("champghostlyX", "Ghostly"),
            FANATIC => ("", "Fanatic"),
            POSSESSED => ("champpossessedX", "Possessed"),
            BERSERKER => ("", "Berserker"),
            _ => ("", internal),
        };
        let name = t
            .mon_names
            .get(key)
            .filter(|name| !name.is_empty())
            .unwrap_or(english);
        let label = if name.is_empty() {
            format!("Modifier {id}")
        } else {
            name.to_owned()
        };
        let tip = match id {
            CHAMPION | GHOSTLY | FANATIC | POSSESSED | BERSERKER => self.champion_tip(id),
            1 => "Fixed name generation record.".into(),
            STRONG => attack_tip(self.attack_bonuses(id)),
            FAST => format!("Adds {} points to the velocity-percent stat for the unique and its minions.", self.fast_bonus()),
            CURSED => {
                let chance = self.curse_chance.map_or_else(|| "May cast".into(), |percent| format!("{percent}% chance to cast"));
                format!("{chance} Amplify Damage on eligible hits. Skill level is monster level divided by 5, plus 1.")
            }
            RESISTANT => "Adds 40 points each to cold, fire and lightning resistance below 100%, in that order, until two immunities are present.".into(),
            FIRE => "Adds fire damage to eligible hits and can add 75 points of fire resistance. Releases a fire and physical explosion on death.".into(),
            COLD => "Adds cold damage to eligible hits and can add 75 points of cold resistance. Releases a cold nova on death.".into(),
            LIGHTNING => "Adds lightning damage to eligible hits and can add 75 points of lightning resistance. Releases charged bolts when struck.".into(),
            POISON => "Adds poison to eligible hits and can add 75 points of poison resistance. Can release a radial poison cloud.".into(),
            MANA_BURN => "Drains mana on eligible hits and can add 20 points of magic resistance.".into(),
            TELEPORT => "May teleport away when low on life or when a target approaches a ranged monster. Can recover life at low health.".into(),
            SPECTRAL_HIT => "Adds a random element to eligible hits and can add 20 points to cold, fire and lightning resistance below 75%.".into(),
            STONE_SKIN => "Doubles base defense and can add 50 points of physical resistance.".into(),
            MULTISHOT => "Fires three missiles for attacks that support Multiple Shots.".into(),
            AURA if self.lord_de_seis => "Grants a Fanaticism aura in the classic reference. Its level depends on monster level.".into(),
            AURA => "Rolls one aura. Its type and level depend on monster level.".into(),
            _ => "This modifier's combat effect is unresolved.".into(),
        };
        Modifier {
            id: ModifierId(id),
            label,
            tip,
        }
    }

    fn champion_tip(&self, id: u16) -> String {
        let life = self.life_bonus(Rank::Champion, Some(id)).map_or_else(
            || "Life bonus unresolved".into(),
            |(n, d)| {
                let percent = f64::from(n) * 100.0 / f64::from(d);
                format!("{percent}% of base life")
            },
        );
        let (level, xp) = if id == BERSERKER { (3, 5) } else { (2, 3) };
        let detail = match id {
            GHOSTLY => " Physical resistance becomes 80%. Adds cold damage to eligible hits.",
            FANATIC => " Reduces defense by 70%.",
            POSSESSED => " Curse immune. Battle Cry and Cloak of Shadows can still apply.",
            BERSERKER => " The level and experience are from the classic reference.",
            _ => "",
        };
        let movement = match id {
            FANATIC => self.fast_bonus(),
            CHAMPION | POSSESSED if self.velocity > 0 => 20,
            _ => 0,
        };
        let movement = if movement != 0 {
            format!(" +{movement} to the velocity-percent stat.")
        } else {
            String::new()
        };
        format!(
            "{life}, +{level} levels, {xp}× experience. {}{movement}{detail}",
            attack_tip(self.attack_bonuses(id))
        )
    }
}

fn scaled(value: i32, numerator: i32, denominator: i32) -> i32 {
    let result = i64::from(value) * i64::from(numerator) / i64::from(denominator);
    result.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn attack_tip((damage, rating): (Option<i32>, Option<i32>)) -> String {
    match (damage, rating) {
        (Some(damage), Some(rating)) => {
            format!("+{damage}% attack damage and +{rating}% attack rating.")
        }
        _ => "Attack bonus constants are unresolved.".into(),
    }
}

fn add_attack_bonuses(
    effects: &mut Vec<String>,
    damage: &mut i32,
    rating: &mut i32,
    d: Option<i32>,
    ar: Option<i32>,
) {
    *damage += d.unwrap_or(0);
    *rating += ar.unwrap_or(0);
    if d.is_none() || ar.is_none() {
        effects.push("An attack bonus constant is missing from the installed tables.".into());
    }
}

fn add_hit(
    effects: &mut Vec<String>,
    name: &str,
    percent: [Option<i32>; 2],
    level: &Stats,
    frames: Option<i32>,
) {
    let amount = match (percent, level.monlvl[3]) {
        ([Some(min), Some(max)], Some(dm)) => {
            format!("{}–{}", scaled(dm, min, 100), scaled(dm, max, 100))
        }
        _ => "amount unresolved".into(),
    };
    let duration = frames.map_or_else(String::new, |frames| {
        format!(", {:.2} s duration", f64::from(frames) / 25.0)
    });
    effects.push(format!("{name}, {amount}{duration}."));
}

fn add_resist(resist: &mut [i32; 6], index: usize, bonus: i32) {
    if resist.iter().filter(|&&value| value >= 100).count() < 2 {
        resist[index] += bonus;
    }
}

fn apply_elemental_resists(resist: &mut [i32; 6], threshold: i32, bonus: i32) {
    for index in [4, 2, 3] {
        if resist[index] < threshold {
            add_resist(resist, index, bonus);
        }
    }
}

#[cfg(test)]
#[path = "modifiers_tests.rs"]
mod tests;
