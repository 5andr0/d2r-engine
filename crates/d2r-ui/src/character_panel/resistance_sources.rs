//! Completeness-aware reducer from the client's stat sources to the resistance totals of
//! [`super::resistance::ResistanceTotal`]. It never yields a partial total: an unknown source blanks every box, and an
//! unknown contribution to one element blanks that element.
//!
//! Sources of a player's resistance and maximum-resistance stats (fire 39 / 40, lightning 41 / 42, cold 43 / 44,
//! poison 45 / 46), and what the client receives for each (legacy code reconstruction, D2MOO 2eef3a65, unless noted):
//! - **Base** ([`Sources::base`]): the player's own stat list. charstats.txt has no resistance column (installed,
//!   host 3.3.93847). At join the server sends the base value of every modified stat as 0x1D / 0x1E / 0x1F
//!   (`D2Common_10513`, `Clients.cpp`). In an Expansion game it then sends Anya's reward
//!   (`ACT5Q3_ApplyResistanceReward`: 10 per difficulty whose Prison of Ice `QFLAG_CUSTOM3` is set) as the same
//!   attribute messages for 39 / 41 / 43 / 45. The client's attribute value of these stats is therefore this layer.
//!   An absent attribute is 0, but only once the join burst is over. UNRESOLVED: the message that marks its end.
//! - **Items** ([`Sources::items`]): stat lists of the items merged into the player. These are the equipped items
//!   (`STATLIST_MergeStatLists`; broken items are skipped, `ItemMode.cpp`) and inventory charms. Socket fillers count
//!   through their parent: gems and runes get their `gems.txt` mods by the parent's apply type
//!   (`ITEMMODS_AssignProperty`). Set lists count by the number of set items worn (`ITEMS_UpdateSets`); runewords
//!   carry their own list. The item packet carries the lists for identified items. They are not decoded yet
//!   (`d2_items::items::StatLists`).
//!   HYPOTHESIS: unmet requirements and the inactive weapon set disable an item's stats; the client's rule is not in
//!   the reconstruction.
//! - **States** ([`Sources::states`]): the stat lists of the player's states, received as 0xAA at unit add and as
//!   0xA8 / 0xA7 / 0xA9 later (`d2_gs::unit_states`). This includes passive skill states, whose
//!   `passivestat*` lists the server builds (`SKILLS_RefreshSkill`, D2Common): Resist Fire / Cold / Lightning
//!   `passive_resist*`, barbarian Natural Resistance `naturalresistance`. It also includes auras (`resistfire`,
//!   `resistall`, `conviction`), curses (`lowerresist`) and potion states (`thawing`, `antidote`). No such state has
//!   `nosend` set in the installed states.txt.
//! - **Op stats**: itemstatcost.txt `op` rows whose `op stat1..3` is a resistance. The installed table has
//!   `item_resist_*_perlevel` (op 2, `op param` 3, `op base` level) and `item_resist_*_bytime` (op 6). Op 2 adds
//!   `(level >> ValShift(level)) * sum(op stat) >> op param` when the shifted level is above 0 (`D2StatList.cpp`, op
//!   case 2, applied for player and monster owners). Any other op is not evaluated, so its element stays unknown.
//!
//! What a newly joined character is known to have: the attribute values above, its level (attribute 12), its
//! confirmed difficulty and Expansion flag. Its item stat lists and its state stat lists are on the wire but not yet
//! decoded or routed in the client. Until they are, every total stays unknown, and so does every box.
//!
//! The same rule gives any stat's total for the Advanced Stats panel ([`Sources::reduce_stats`] with
//! [`OpRules::parse_for`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::resistance::{Element, ResistanceTotal};

/// One stat of a stat list as a decoder yields it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct StatValue {
    pub stat: u16,
    pub param: u32,
    pub value: i32,
}

/// One source: all of its stats, or why they are not known.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Layer {
    Known(Vec<StatValue>),
    Unknown(String),
}

impl Layer {
    pub fn unknown(reason: impl Into<String>) -> Self {
        Layer::Unknown(reason.into())
    }
}

/// The client's sources for one player (module note).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sources {
    pub base: Layer,
    /// Every merged item stat, set and socket stats included, already filtered to active items.
    pub items: Layer,
    pub states: Layer,
    /// Character level (stat 12), for op 2 stats; `None` = unknown.
    pub level: Option<i32>,
}

/// One itemstatcost.txt row with an op whose target is a resistance stat.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpStat {
    pub op: u8,
    pub param: u8,
    /// `op base` stat id and its `ValShift`; `None` when blank.
    pub base: Option<(u16, u8)>,
    pub targets: Vec<u16>,
}

/// itemstatcost.txt op rows that target a resistance stat, by stat id.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OpRules {
    pub stats: BTreeMap<u16, OpStat>,
}

/// Character level stat id (itemstatcost.txt `level`).
pub const LEVEL: u16 = 12;

impl OpRules {
    /// Reads `Stat`, `*ID`, `ValShift`, `op`, `op param`, `op base`, `op stat1..3` by column name: the rows whose
    /// target is a resistance stat.
    pub fn parse(itemstatcost: &str) -> Result<Self, String> {
        let resist: Vec<u16> = Element::ALL.iter().flat_map(|e| {
            let (r, m) = e.stat_ids();
            [r, m]
        }).collect();
        Self::parse_for(itemstatcost, |t| resist.contains(&t))
    }

    /// Like [`OpRules::parse`], keeping the targets `wanted` accepts (`|_| true`: every op row, for the Advanced Stats
    /// totals).
    pub fn parse_for(itemstatcost: &str, wanted: impl Fn(u16) -> bool) -> Result<Self, String> {
        let mut lines = itemstatcost.trim_start_matches('\u{feff}').lines();
        let header: Vec<&str> = lines.next().unwrap_or("").split('\t').map(str::trim).collect();
        let col = |name: &str| header.iter().position(|h| *h == name).ok_or_else(|| format!("itemstatcost.txt has no `{name}` column"));
        let (name_c, id_c, shift_c, op_c, param_c, base_c) = (col("Stat")?, col("*ID")?, col("ValShift")?, col("op")?, col("op param")?, col("op base")?);
        let target_c = [col("op stat1")?, col("op stat2")?, col("op stat3")?];
        let rows: Vec<Vec<&str>> = lines.filter(|l| !l.trim().is_empty()).map(|l| l.split('\t').map(str::trim).collect()).collect();
        fn cell<'a>(row: &[&'a str], column: usize) -> &'a str {
            row.get(column).copied().unwrap_or("")
        }
        let mut ids = HashMap::new();
        for r in &rows {
            if let Ok(id) = cell(r, id_c).parse::<u16>() {
                let shift = cell(r, shift_c).parse::<u8>().unwrap_or(0);
                ids.insert(cell(r, name_c).to_owned(), (id, shift));
            }
        }
        let mut stats = BTreeMap::new();
        for r in &rows {
            let Some(&(id, _)) = ids.get(cell(r, name_c)) else { continue };
            let targets: Vec<u16> = target_c.iter().filter_map(|&c| ids.get(cell(r, c)).map(|t| t.0)).filter(|t| wanted(*t)).collect();
            if targets.is_empty() {
                continue;
            }
            let op = cell(r, op_c).parse::<u8>().map_err(|_| format!("itemstatcost.txt `{}`: `op` is not a number", cell(r, name_c)))?;
            stats.insert(id, OpStat {
                op,
                param: cell(r, param_c).parse().unwrap_or(0),
                base: match cell(r, base_c) {
                    "" => None,
                    b => Some(*ids.get(b).ok_or_else(|| format!("itemstatcost.txt `{}`: unknown `op base` `{b}`", cell(r, name_c)))?),
                },
                targets,
            });
        }
        Ok(OpRules { stats })
    }
}

/// The totals and why any of them is unknown.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Reduction {
    pub totals: [ResistanceTotal; 4],
    pub missing: Vec<String>,
}

/// Every layer summed by stat, and the op contributions per target ([`Sources::combine`]).
struct Combined {
    sums: BTreeMap<u16, i64>,
    /// Stats that also arrived with a nonzero param: a param-free total is not defined for them.
    with_param: BTreeSet<u16>,
    /// Op contribution per target stat; `None` = not evaluated.
    added: BTreeMap<u16, Option<i64>>,
}

impl Combined {
    fn total(&self, stat: u16) -> Option<i32> {
        if self.with_param.contains(&stat) {
            return None;
        }
        let extra = self.added.get(&stat).copied().unwrap_or(Some(0))?;
        i32::try_from(self.sums.get(&stat).copied().unwrap_or(0) + extra).ok()
    }
}

impl Sources {
    /// The layers summed with the op rows; `None` when a layer or the op rows are unknown. `missing` collects why
    /// (an unknown layer, or an op contribution that is not evaluated).
    fn combine(&self, ops: Option<&OpRules>, missing: &mut Vec<String>) -> Option<Combined> {
        let Some(ops) = ops else {
            missing.push("itemstatcost.txt op rows not read".into());
            return None;
        };
        let mut all = Vec::new();
        for (name, layer) in [("base", &self.base), ("items", &self.items), ("states", &self.states)] {
            match layer {
                Layer::Known(stats) => all.extend_from_slice(stats),
                Layer::Unknown(why) => missing.push(format!("{name}: {why}")),
            }
        }
        if !missing.is_empty() {
            return None;
        }
        let mut sums: BTreeMap<u16, i64> = BTreeMap::new();
        let mut with_param = BTreeSet::new();
        for s in &all {
            *sums.entry(s.stat).or_default() += i64::from(s.value);
            if s.param != 0 {
                with_param.insert(s.stat);
            }
        }
        let mut added: BTreeMap<u16, Option<i64>> = BTreeMap::new();
        for (id, op) in &ops.stats {
            let Some(&sum) = sums.get(id).filter(|v| **v != 0) else { continue };
            let value = match (op.op, op.base, self.level) {
                (2, Some((LEVEL, shift)), Some(level)) => {
                    let base = i64::from(level) >> shift;
                    Some(if base > 0 { (base * sum) >> op.param } else { 0 })
                }
                (2, Some((LEVEL, _)), None) => {
                    missing.push(format!("stat {id}: op 2 needs the character level"));
                    None
                }
                _ => {
                    missing.push(format!("stat {id}: op {} is not evaluated", op.op));
                    None
                }
            };
            for t in &op.targets {
                let slot = added.entry(*t).or_insert(Some(0));
                *slot = slot.and_then(|a| value.map(|v| a + v));
            }
        }
        Some(Combined { sums, with_param, added })
    }

    /// The four totals ([`Element::ALL`] order); see the module note. Without the op rows (`None`) nothing is known:
    /// an op stat would otherwise be dropped silently.
    pub fn reduce(&self, ops: Option<&OpRules>) -> Reduction {
        let mut missing = Vec::new();
        let Some(c) = self.combine(ops, &mut missing) else { return Reduction { totals: Default::default(), missing } };
        let totals = Element::ALL.map(|e| {
            let (r, m) = e.stat_ids();
            ResistanceTotal { resist: c.total(r), max_bonus: c.total(m) }
        });
        Reduction { totals, missing }
    }

    /// The totals of `stats` (base + items + states + the op rows that target them, the same rule as
    /// [`Sources::reduce`]); `None` for a total that is not known. `ops` must hold every op row targeting `stats`
    /// ([`OpRules::parse_for`]).
    pub fn reduce_stats(&self, ops: Option<&OpRules>, stats: &[u16]) -> BTreeMap<u16, Option<i32>> {
        let c = self.combine(ops, &mut Vec::new());
        stats.iter().map(|&s| (s, c.as_ref().and_then(|c| c.total(s)))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(stat: u16, value: i32) -> StatValue {
        StatValue { stat, param: 0, value }
    }

    /// Authored rows in the installed column layout: a per-level fire stat (op 2, param 3, base level), a by-time
    /// cold stat (op 6), and a non-resistance op row that must be ignored.
    const ISC: &str = "Stat\t*ID\tValShift\top\top param\top base\top stat1\top stat2\top stat3\n\
                       level\t12\t0\t\t\t\t\t\t\n\
                       fireresist\t39\t0\t\t\t\t\t\t\n\
                       maxfireresist\t40\t0\t\t\t\t\t\t\n\
                       lightresist\t41\t0\t\t\t\t\t\t\n\
                       coldresist\t43\t0\t\t\t\t\t\t\n\
                       poisonresist\t45\t0\t\t\t\t\t\t\n\
                       armorclass\t31\t0\t\t\t\t\t\t\n\
                       item_armor_perlevel\t214\t0\t4\t3\tlevel\tarmorclass\t\t\n\
                       item_resist_fire_perlevel\t231\t0\t2\t3\tlevel\tfireresist\t\t\n\
                       item_resist_cold_bytime\t284\t0\t6\t\t\tcoldresist\t\t\n";

    fn known(base: Vec<StatValue>, items: Vec<StatValue>, states: Vec<StatValue>) -> Sources {
        Sources { base: Layer::Known(base), items: Layer::Known(items), states: Layer::Known(states), level: Some(40) }
    }

    #[test]
    fn op_rows_targeting_resistances() {
        let ops = OpRules::parse(ISC).unwrap();
        assert_eq!(ops.stats.keys().copied().collect::<Vec<_>>(), [231, 284]);
        assert_eq!(ops.stats[&231], OpStat { op: 2, param: 3, base: Some((12, 0)), targets: vec![39] });
        assert!(OpRules::parse("Stat\t*ID\n").unwrap_err().contains("ValShift"));
    }

    #[test]
    fn layers_sum_and_any_unknown_source_blanks_everything() {
        let ops = OpRules::parse(ISC).unwrap();
        // Anya 20 (base), items fire 30 + max fire 5, Resist Fire passive max 3 and Natural Resistance 40 (states)
        let src = known(vec![s(39, 20), s(41, 20), s(43, 20), s(45, 20)], vec![s(39, 30), s(40, 5)], vec![s(40, 3), s(39, 40), s(41, 40), s(43, 40), s(45, 40)]);
        let r = src.reduce(Some(&ops));
        let t = |resist, max| ResistanceTotal { resist: Some(resist), max_bonus: Some(max) };
        assert_eq!(r.totals, [t(90, 8), t(60, 0), t(60, 0), t(60, 0)]);
        assert!(r.missing.is_empty());
        for which in 0..3 {
            let mut src = src.clone();
            *[&mut src.base, &mut src.items, &mut src.states][which] = Layer::unknown("not decoded");
            let r = src.reduce(Some(&ops));
            assert_eq!(r.totals, [ResistanceTotal::default(); 4], "no partial totals");
            assert_eq!(r.missing.len(), 1);
        }
    }

    #[test]
    fn op_stats_need_their_inputs() {
        let ops = OpRules::parse(ISC).unwrap();
        // two items with per-level fire 6 and 5: summed first, (40 * 11) >> 3 = 55 (per item: 30 + 25)
        let mut src = known(vec![], vec![s(231, 6), s(231, 5)], vec![]);
        assert_eq!(src.reduce(Some(&ops)).totals[0].resist, Some(55));
        src.level = None;
        let r = src.reduce(Some(&ops));
        assert_eq!((r.totals[0].resist, r.totals[1].resist), (None, Some(0)), "only fire depends on the level");
        assert_eq!(r.missing, ["stat 231: op 2 needs the character level"]);
        // by-time cold: not evaluated, cold unknown, the others known
        let r = known(vec![], vec![s(284, 7), s(39, 10)], vec![]).reduce(Some(&ops));
        assert_eq!(r.totals.map(|t| t.resist), [Some(10), None, Some(0), Some(0)]);
        assert_eq!(r.missing, ["stat 284: op 6 is not evaluated"]);
        // without the op rows nothing is known
        let r = known(vec![s(39, 1)], vec![], vec![]).reduce(None);
        assert_eq!((r.totals, r.missing.len()), ([ResistanceTotal::default(); 4], 1));
    }

    #[test]
    fn any_stat_total_with_every_op_row() {
        let all = OpRules::parse_for(ISC, |_| true).unwrap();
        assert_eq!(all.stats.keys().copied().collect::<Vec<_>>(), [214, 231, 284]);
        // faster cast rate 20 + 15 from items and 10 from a state; per-level fire as before; armor per level (op 4)
        // is not evaluated, so armor stays unknown; a stat with a param has no param-free total
        let items = vec![s(105, 20), s(105, 15), s(231, 6), s(214, 8), StatValue { stat: 107, param: 54, value: 1 }];
        let mut src = known(vec![], items, vec![s(105, 10)]);
        let t = src.reduce_stats(Some(&all), &[105, 39, 31, 107, 80]);
        assert_eq!(t, BTreeMap::from([(105, Some(45)), (39, Some(30)), (31, None), (107, None), (80, Some(0))]));
        // an unknown layer or no op rows: nothing
        assert_eq!(src.reduce_stats(None, &[105]), BTreeMap::from([(105, None)]));
        src.states = Layer::unknown("lost");
        assert_eq!(src.reduce_stats(Some(&all), &[105]), BTreeMap::from([(105, None)]));
    }
}
