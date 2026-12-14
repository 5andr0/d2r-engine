//! Ordinary single-player, Normal difficulty, single-pick equipment branch.
use super::{GroundItem, GroundItemBase, ItemKind};
use crate::map_units::D2Seed;
use d2r_assets::source::AssetSource;
use d2r_game::skills::Tsv;
use std::collections::{BTreeMap, BTreeSet};

type Row = Vec<String>;
const QUALITIES: [&str; 6] = ["Unique", "Set", "Rare", "Magic", "HiQuality", "Normal"];

#[derive(Default)]
struct Treasure {
    no_drop: i32,
    quality: [i32; 4],
    entries: Vec<(String, i32)>,
}

pub(super) struct Tables {
    monsters: BTreeMap<String, (String, i32)>,
    treasures: BTreeMap<String, Treasure>,
    gear: BTreeMap<String, (ItemKind, usize)>,
    weapons: Tsv,
    armor: Tsv,
    types: Tsv,
    type_ids: BTreeMap<String, usize>,
    ratio: Tsv,
}

fn number(t: &Tsv, r: &Row, k: &str) -> i32 {
    t.get(r, k).parse().unwrap_or(0)
}

impl Tables {
    pub(super) fn load(source: &mut dyn AssetSource) -> Result<Self, String> {
        let mut read = |name: &str| {
            let asset = source
                .read(&format!("data/global/excel/{name}.txt"))
                .map_err(|e| e.to_string())?;
            Ok::<_, String>(Tsv::parse(asset.bytes()))
        };
        let mon = read("monstats")?;
        let monsters = mon
            .rows
            .iter()
            .filter(|r| number(&mon, r, "boss") == 0 && number(&mon, r, "npc") == 0)
            .map(|r| {
                (
                    mon.get(r, "Id").to_owned(),
                    (
                        mon.get(r, "TreasureClass").to_owned(),
                        number(&mon, r, "Level"),
                    ),
                )
            })
            .collect();
        let tc = read("treasureclassex")?;
        let mut treasures = BTreeMap::new();
        for r in &tc.rows {
            if number(&tc, r, "Picks") != 1
                || !tc.get(r, "ConditionCalc").is_empty()
                || !tc.get(r, "firstLadderSeason").is_empty()
            {
                continue;
            }
            let entries = (1..=10)
                .filter_map(|i| {
                    let item = tc.get(r, &format!("Item{i}"));
                    let weight = number(&tc, r, &format!("Prob{i}"));
                    (!item.is_empty() && weight > 0).then(|| (item.to_owned(), weight))
                })
                .collect();
            treasures.insert(
                tc.get(r, "Treasure Class").to_owned(),
                Treasure {
                    entries,
                    no_drop: number(&tc, r, "NoDrop"),
                    quality: std::array::from_fn(|i| number(&tc, r, QUALITIES[i])),
                },
            );
        }
        let weapons = read("weapons")?;
        let armor = read("armor")?;
        let types = read("itemtypes")?;
        let type_ids: BTreeMap<_, _> = types
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let code = types.get(r, "Code");
                (!code.is_empty()).then(|| (code.to_owned(), i))
            })
            .collect();
        let mut gear = BTreeMap::new();
        for (kind, t) in [(ItemKind::Weapon, &weapons), (ItemKind::Armor, &armor)] {
            for (i, r) in t.rows.iter().enumerate() {
                let code = t.get(r, "code");
                let level = number(t, r, "level");
                if code.is_empty()
                    || level < 1
                    || number(t, r, "spawnable") != 1
                    || number(t, r, "quest") != 0
                {
                    continue;
                }
                let Some(&primary) = type_ids.get(t.get(r, "type")) else {
                    continue;
                };
                gear.insert(code.to_owned(), (kind, i));
                let mut ancestors = BTreeSet::new();
                let mut pending = vec![t.get(r, "type"), t.get(r, "type2")];
                while let Some(key) = pending.pop() {
                    let Some(&id) = type_ids.get(key) else {
                        continue;
                    };
                    if ancestors.insert(key) {
                        pending.extend(["Equiv1", "Equiv2"].map(|c| types.get(&types.rows[id], c)));
                    }
                }
                for key in ancestors.iter().copied() {
                    if number(&types, &types.rows[type_ids[key]], "TreasureClass") == 0
                        || (ancestors.contains("tpot") && key != "tpot")
                    {
                        continue;
                    }
                    let name = format!("{key}{}", ((level + 2) / 3) * 3);
                    let weight = number(&types, &types.rows[primary], "Rarity").max(1);
                    treasures
                        .entry(name)
                        .or_default()
                        .entries
                        .push((code.to_owned(), weight));
                }
            }
        }
        Ok(Self {
            monsters,
            treasures,
            gear,
            weapons,
            armor,
            types,
            type_ids,
            ratio: read("itemratio")?,
        })
    }

    pub(super) fn roll(
        &self,
        monster: &str,
        pos: [f32; 3],
        rng: &mut D2Seed,
    ) -> Option<GroundItem> {
        let (name, level) = self.monsters.get(monster)?;
        let mut name = name.as_str();
        let mut mods = [0; 4];
        for _ in 0..64 {
            let Some(tc) = self.treasures.get(name) else {
                return self.item(name, *level, mods, pos, rng);
            };
            let total = tc.no_drop + tc.entries.iter().map(|e| e.1).sum::<i32>();
            let mut n = rng.roll_limited(total) as i32 - tc.no_drop;
            if n < 0 {
                return None;
            }
            name = &tc
                .entries
                .iter()
                .find(|(_, weight)| {
                    n -= weight;
                    n < 0
                })?
                .0;
            for (m, q) in mods.iter_mut().zip(tc.quality) {
                *m = (*m).max(q)
            }
        }
        None
    }

    fn item(
        &self,
        code: &str,
        level: i32,
        mods: [i32; 4],
        pos: [f32; 3],
        rng: &mut D2Seed,
    ) -> Option<GroundItem> {
        let &(kind, id) = self.gear.get(code)?;
        let t = match kind {
            ItemKind::Weapon => &self.weapons,
            ItemKind::Armor => &self.armor,
        };
        let r = &t.rows[id];
        let n = |k| number(t, r, k);
        let item_type = t.get(r, "type");
        let class = &self.types.rows[*self.type_ids.get(item_type)?];
        let ty = |k| self.types.get(class, k);
        // Staff mods, auto-affixes, conditional drops, exceptional and elite bases belong to other item paths.
        if !t.get(r, "DropConditionCalc").is_empty()
            || n("auto prefix") != 0
            || !ty("StaffMods").is_empty()
            || code != t.get(r, "normcode")
            || n("unique") != 0
            || !ty("Class").is_empty()
        {
            return None;
        }
        if number(&self.types, class, "Normal") == 0 {
            let ratio = self.ratio.rows.iter().find(|q| {
                self.ratio.get(q, "Version") == "1"
                    && self.ratio.get(q, "Uber") == "0"
                    && self.ratio.get(q, "Class Specific") == "0"
            })?;
            let diff = level - n("level");
            for (i, k) in QUALITIES.iter().enumerate() {
                if i == 2 && number(&self.types, class, "Rare") == 0 {
                    continue;
                }
                if i == 3 && number(&self.types, class, "Magic") != 0 {
                    return None;
                }
                let div = number(&self.ratio, ratio, &format!("{k}Divisor"));
                let mut chance = (number(&self.ratio, ratio, k) - diff.checked_div(div)?) * 128;
                if let Some(m) = mods.get(i) {
                    chance = chance.max(number(&self.ratio, ratio, &format!("{k}Min")));
                    chance -= chance * m / 1024;
                }
                if chance <= 0 || rng.roll_limited(chance) < 128 {
                    if i != 5 {
                        return None;
                    }
                    break;
                } else if i == 5 {
                    return None;
                }
            }
        }
        let mut stats = BTreeMap::new();
        let mut put = |k: &str, v: i32| {
            if v != 0 {
                stats.insert(k.to_owned(), v);
            }
        };
        if n("stackable") != 0 {
            put(
                "quantity",
                (n("minstack") + rng.roll_limited(n("maxstack") - n("minstack")) as i32).max(1),
            );
        }
        let half = n("durability") / 2;
        put("durability", half + rng.roll_limited(half) as i32);
        put("maxdurability", n("durability"));
        match kind {
            ItemKind::Armor => {
                put(
                    "armorclass",
                    n("minac") + rng.roll_limited(n("maxac") - n("minac") + 1) as i32,
                );
                put("toblock", n("block"));
                put("velocitypercent", -n("speed"));
            }
            ItemKind::Weapon => {
                for (stat, col) in [
                    ("mindamage", "mindam"),
                    ("maxdamage", "maxdam"),
                    ("secondary_mindamage", "2handmindam"),
                    ("secondary_maxdamage", "2handmaxdam"),
                    ("item_throw_mindamage", "minmisdam"),
                    ("item_throw_maxdamage", "maxmisdam"),
                ] {
                    put(stat, n(col))
                }
                put("attackrate", -n("speed"));
            }
        }
        // Materialize plain nonethereal items only. All other outcomes keep their weight.
        let socket_col = if level <= number(&self.types, class, "MaxSocketsLevelThreshold1") {
            "MaxSockets1"
        } else if level <= number(&self.types, class, "MaxSocketsLevelThreshold2") {
            "MaxSockets2"
        } else {
            "MaxSockets3"
        };
        if n("stackable") == 0
            && n("gemsockets").min(number(&self.types, class, socket_col)) > 0
            && rng.roll_limited(100) < 33
        {
            return None;
        }
        if n("durability") > 0 && n("nodurability") == 0 && rng.roll_limited(100) < 5 {
            return None;
        }
        Some(GroundItem {
            code: code.to_owned(),
            item_type: item_type.to_owned(),
            level: level.try_into().ok()?,
            pos,
            stats,
            identified: true,
            bitfield1: n("bitfield1") as u32,
            base: GroundItemBase {
                kind,
                two_handed: n("2handed") != 0,
                body_locations: [ty("BodyLoc1").into(), ty("BodyLoc2").into()],
                weapon_class: t.get(r, "wclass").to_owned(),
            },
        })
    }
}
