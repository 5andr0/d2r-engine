//! Item tooltip property lines from the decoded stat lists of an identified ordinary item
//! (`d2_items::item_stats`), worded with the installed `itemstatcost.txt` description columns and
//! `item-modifiers.json` strings. Formatting only: values the tables cannot word exactly stay [`StatLine::Unknown`]
//! with their raw id, param and value, and an incomplete stat list ends with [`StatLine::Incomplete`].
//!
//! Input: one [`StatValue`] per decoded stat, `value` in save units (`d2_items::item_stats::ItemStat::value`,
//! the client's `HoverStat::value`: the wire value minus `Save Add`, before `ValShift`, so `maxhp` is whole life
//! points; HYPOTHESIS: the tooltip shows the value as the item writer saves it). The caller passes the lists it shows
//! together (base and runeword lists); equal `(id, param)` pairs are summed and a sum of 0 gives no line (a stat list
//! keeps no zero stat, `STATLIST_SetStat` reconstruction; the item writer never writes 0).
//!
//! The hover path ([`property_lines`]) keeps the sources of unknown values apart:
//! - a stat the tables cannot word: [`StatLine::Unknown`] with its [`Why`] (drawn as its `Stat` name and value);
//! - the installed tables were not read: every stat [`StatLine::Unknown`] with [`Why::NoTables`] (drawn as
//!   `stat <id>` and value);
//! - decoding stopped inside a list: [`StatLine::Incomplete`] last (drawn `...`);
//! - the item has stat lists that were not decoded: [`StatLine::NotDecoded`] alone (drawn `?`).
//!
//! SOURCE (installed host tables, read locally 2026-11-27):
//! - `itemstatcost.txt` columns `Stat`, `*ID`, `Save Param Bits`, `op`, `descpriority`, `descfunc`,
//!   `descstrpos`, `descstrneg`, `descstr2`, `dgrp`, `dgrpfunc`, `dgrpstrpos`, `dgrpstrneg`, `dgrpstr2`. Installed
//!   descfuncs: 19 (165 rows), 17 / 18 (by time), 15 (6 procs), 29, 22, 12, 5, 11, 13, 14, 16, 23, 24, 27, 28.
//! - `charstats.txt` `StrAllSkills`, `StrSkillTab1..3`, `StrClassOnly` (keys into `item-modifiers.json`);
//!   `skills.txt` `*Id`, `charclass`, `skilldesc`; `skilldesc.txt` `str name` (keys into `skills.json`);
//!   `playerclass.txt` `Code` (class id order, [`crate::skill_tree_panel::class_index`]).
//! - `properties.txt`: `hit-skill` / `att-skill` / `gethit-skill` / `kill-skill` / `death-skill` / `levelup-skill`
//!   use property func 11, `charged` func 19, `skilltab` func 10, `skill` / `oskill` / `aura` func 22.
//!
//! SOURCE (D2MOO 2eef3a65 and its public `D2Common/src/Items/ItemMods.cpp`):
//! - property func 11 (procs): param = `(level & 63) + (skill << 6)`, value = the chance.
//! - property func 19 / `ITEMMODS_UpdateItemWithSkillCharges` (charges, D2Skills.cpp 1768, Skills.cpp 1145-1170):
//!   param = `(level & 63) + (skill << 6)`, value = `(max << 8) + current`.
//! - property func 10 (skill tab): param = `tab % 3 + 8 * (tab / 3)`; D2Skills.cpp 2013 reads it as
//!   `SkillPage + 8 * class - 1`, so class = param / 8 and `StrSkillTab{param % 8 + 1}`.
//! - `item_singleskill` / `item_nonclassskill` / `item_aura` param = skill id (D2Skills.cpp 2017-2054,
//!   Skills.cpp 2878, the aura value is its level); `item_addclassskills` param = class (D2Skills.cpp 2004).
//!
//! Public documentation (D2R Data Guide, corrected community edition, locbones.github.io/D2R_DataGuide,
//! `#ItemStatCost`, marked work in progress): descfunc 0 = not shown; 19 = sprintf of `descstrpos` (`descstrneg` for a
//! negative value) with `descstr2` added when not empty; 29 = the same with the absolute value; 13 = `StrAllSkills`;
//! 14 = `StrSkillTab#`; 15 = skill name, level and chance; 16 = skill name with the value as level; 24 = skill, level,
//! max and current charges; 27 = skill name + `StrClassOnly`, value as level; 28 = skill name; `descpriority` higher
//! sorts first, ties keep file order; `dgrp`: when every stat of the group is on the unit the group line replaces
//! the single lines.
//!
//! Rules here:
//! - Worded: descfunc 19 and 29 (through the existing [`format_value`]), 13 and 14 (charstats template +
//!   [`format_value`]), 15, 16, 24, 27, 28 ([`sprintf`], `%d` / `%+d` / `%u` / `%s` in order, every value used).
//! - Order: `descpriority` descending, then stat id ascending (= file order); a group line takes the highest member
//!   priority and the lowest member id (HYPOTHESIS: where the group line stands). Rows of one stat with several
//!   params run in descending param order: retail screenshot 08 of 2026-12-11 (item-tooltips 1212) lists Bloodletter's
//!   `item_singleskill` rows Whirlwind (151), Axe Mastery (128), Blade Mastery (127), while a 1.14d server writes the
//!   list in ascending (stat, param) order. Evidence covers `item_singleskill`; other stats follow the same rule
//!   (HYPOTHESIS).
//! - Group lines: only when every member is present with param 0 and the same value (HYPOTHESIS: one value fits the
//!   group string); otherwise the single lines.
//! - Not displayed: descfunc blank or 0 (e.g. `coldlength`, `poisonlength`, `item_levelreq`).
//! - items, by character level (`op` 2..5 with `op base` `level`): the shown value is
//!   `(value * level) >> op param`, worded by the row's own descfunc (installed: 19 with `descstr2` =
//!   "(Based on Character Level)"). `level` is the [`Viewer`]'s; without it, without an `op param` or with another
//!   `op base` the row stays [`Why::ByLevel`].
//!   - SOURCE (legacy code reconstruction, D2MOO `D2Common/src/D2StatList.cpp`, the op cases 2 to 5): the bonus
//!     is `(base >> ValShift) * value >> nOpParam` with base = the owner's `op base` stat.
//!   - Retail reference (Enigma): "+68 to
//!     Strength (Based on Character Level)" and "91% Better Chance of Getting Magic Items (Based on Character
//!     Level)". Enigma's rune word values are 6 and 8 in eighths per level; both lines fit level 91 and no other
//!     level (6 * 91 >> 3 = 68, 8 * 91 >> 3 = 91).
//!   - HYPOTHESIS: the percent ops 3 and 5 show the same shifted value (not on the reference); a result of 0
//!     keeps its line; a hireling's equipment takes the hireling's level (the host's choice of [`Viewer`]).
//!
//! UNRESOLVED (kept as [`StatLine::Unknown`], never guessed):
//! - A complete positive equal 17/18 pair uses the installed `strModEnhancedDamage` template.
//!   Blizzard's classic Insight listing documents a single Enhanced Damage modifier for this pair.
//! - Other damage pairs with both members present (including unequal 17/18): the installed
//!   `strModEnhancedDamage` / `strMod*DamageRange` strings exist but their selection rules are hardcoded in the client
//!   and not traced, so neither single line is printed. Poison damage (57, 58, 59) always: its values are frame-scaled
//!   and the length conversion is not traced.
//! - `op` 6 / 7 (by time, descfunc 17 / 18).
//! - descfunc 19 rows with param bits (including item_elemskill), and negative rows with distinct
//!   templates whose signed behavior is still untraced. The hpregen sign is evidenced by Blizzard's Honor
//!   and Malice listings and the installed ModStr2l / ModStr2w formats.
//! - descfunc 22 (monster type).
//! - descfunc 24 argument order current / maximum (HYPOTHESIS: the classic "(current/max Charges)").
//! - `descstr2` is joined with one space (HYPOTHESIS).
//! - With an incomplete list, every group or pair member becomes `ListIncomplete` (its partner may follow).
//! - Line colours of [`tooltip_lines`]: worded lines `MagicColor` (HYPOTHESIS: the classic blue properties); the
//!   visible markers for unknown values are the itemstatcost `Stat` name with param and value in red, not game text.
use std::collections::{BTreeMap, HashMap};

use crate::advanced_stats_panel::{ITEM_MODIFIERS, ITEMSTATCOST, format_value, strings_en};
use crate::item_tooltip::{Line, Tint};
use crate::skill_tree_panel::class_index;

pub const SKILLS: &str = "data/global/excel/skills.txt";
pub const SKILLDESC: &str = "data/global/excel/skilldesc.txt";
pub const PLAYERCLASS: &str = "data/global/excel/playerclass.txt";
pub const CHARSTATS: &str = "data/global/excel/charstats.txt";
pub const SKILL_STRINGS: &str = "data/local/lng/strings/skills.json";

/// Damage stat pairs whose combined wording is not traced (module note).
pub const DAMAGE_PAIRS: [(u16, u16); 7] = [(17, 18), (21, 22), (23, 24), (48, 49), (50, 51), (52, 53), (54, 55)];
/// Poison damage stats (module note).
pub const POISON: [u16; 3] = [57, 58, 59];
const STAT_LEVEL: u16 = 12;

/// The description columns of one `itemstatcost.txt` row with their `item-modifiers.json` strings. A string is
/// `None` when its key is blank or not installed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatTextRow {
    pub stat: String,
    /// `descpriority` (blank = 0)
    pub priority: i32,
    pub func: Option<u8>,
    pub desc_val: Option<u8>,
    pub op: Option<u8>,
    /// items: `op param` (`None`: no such column or a blank cell)
    pub op_param: Option<u8>,
    /// items: `op base` (`None`: no such column or a blank cell)
    pub op_base: Option<String>,
    pub param_bits: u8,
    pub pos_key: String,
    pub neg_key: String,
    pub str2_key: String,
    pub pos: Option<String>,
    pub neg: Option<String>,
    pub str2: Option<String>,
    pub group: Option<u16>,
    pub group_func: Option<u8>,
    pub group_pos_key: String,
    pub group_neg_key: String,
    pub group_str2_key: String,
    pub group_pos: Option<String>,
    pub group_neg: Option<String>,
    pub group_str2: Option<String>,
}

/// `itemstatcost.txt` description rows by stat id (`*ID`, the row index without that column).
#[derive(Clone, Debug, Default)]
pub struct StatText {
    rows: BTreeMap<u16, StatTextRow>,
    stat_id_by_name: HashMap<String, u16>,
    enhanced_damage: Option<String>,
    socket_damage: HashMap<&'static str, String>,
    /// `ModStre9u` ("Repairs 1 durability in %d seconds") for `descfunc 11` when value < 100.
    repair_in_seconds: Option<String>,
}

const COLUMNS: [&str; 14] = [
    "Stat",
    "Save Param Bits",
    "op",
    "descpriority",
    "descfunc",
    "descstrpos",
    "descstrneg",
    "descstr2",
    "dgrp",
    "dgrpfunc",
    "dgrpstrpos",
    "dgrpstrneg",
    "dgrpstr2",
    "*ID",
];

fn header(text: &str) -> (Vec<&str>, impl Iterator<Item = Vec<&str>>) {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let head: Vec<&str> = lines.next().unwrap_or("").split('\t').map(str::trim).collect();
    let rows = lines.filter(|l| !l.trim().is_empty()).map(|l| l.split('\t').map(str::trim).collect());
    (head, rows)
}

fn cell<'a>(row: &[&'a str], col: usize) -> &'a str {
    row.get(col).copied().unwrap_or("")
}

impl StatText {
    /// `read` is any installed-file reader (`data/...` path -> bytes).
    pub fn load(read: impl Fn(&str) -> Result<Vec<u8>, String>) -> Result<Self, String> {
        let isc = read(ITEMSTATCOST).map_err(|e| format!("{ITEMSTATCOST}: {e}"))?;
        let mods = read(ITEM_MODIFIERS).map_err(|e| format!("{ITEM_MODIFIERS}: {e}"))?;
        let strings = strings_en(&String::from_utf8_lossy(&mods)).map_err(|e| format!("{ITEM_MODIFIERS}: {e}"))?;
        Self::parse(&String::from_utf8_lossy(&isc), &strings)
    }

    /// Every column of [`COLUMNS`] but `*ID` is required (a missing `op` would print by-level stats wrongly).
    pub fn parse(itemstatcost_txt: &str, strings: &HashMap<String, String>) -> Result<Self, String> {
        let (head, lines) = header(itemstatcost_txt);
        let pos = |name: &str| head.iter().position(|h| *h == name);
        let mut col = [0usize; COLUMNS.len() - 1];
        for (i, name) in COLUMNS[..COLUMNS.len() - 1].iter().enumerate() {
            col[i] = pos(name).ok_or_else(|| format!("itemstatcost.txt has no `{name}` column"))?;
        }
        let star = pos("*ID");
        let (op_param, op_base, desc_val) = (pos("op param"), pos("op base"), pos("descval"));
        let text = |k: &str| (!k.is_empty()).then(|| strings.get(k).cloned()).flatten();
        let mut rows = BTreeMap::new();
        let mut stat_id_by_name = HashMap::new();
        for (i, r) in lines.enumerate() {
            let c = |n: usize| cell(&r, col[n]);
            let id = match star.map(|s| cell(&r, s)).filter(|s| !s.is_empty()) {
                Some(s) => s.parse::<u16>().map_err(|_| format!("itemstatcost.txt row {i} has `*ID` {s}"))?,
                None => u16::try_from(i).map_err(|_| format!("itemstatcost.txt row {i}: too many rows"))?,
            };
            let stat = c(0).to_string();
            if !stat.is_empty() {
                stat_id_by_name.entry(stat.clone()).or_insert(id);
            }
            rows.insert(
                id,
                StatTextRow {
                    stat,
                    param_bits: c(1).parse().unwrap_or(0),
                    op: c(2).parse().ok(),
                    op_param: op_param.and_then(|col| cell(&r, col).parse().ok()),
                    op_base: op_base.map(|col| cell(&r, col)).filter(|s| !s.is_empty()).map(str::to_string),
                    priority: c(3).parse().unwrap_or(0),
                    func: c(4).parse().ok(),
                    desc_val: desc_val.and_then(|col| cell(&r, col).parse().ok()),
                    pos_key: c(5).to_string(),
                    neg_key: c(6).to_string(),
                    str2_key: c(7).to_string(),
                    pos: text(c(5)),
                    neg: text(c(6)),
                    str2: text(c(7)),
                    group: c(8).parse().ok().filter(|g| *g != 0),
                    group_func: c(9).parse().ok(),
                    group_pos_key: c(10).to_string(),
                    group_neg_key: c(11).to_string(),
                    group_str2_key: c(12).to_string(),
                    group_pos: text(c(10)),
                    group_neg: text(c(11)),
                    group_str2: text(c(12)),
                },
            );
        }
        let socket_damage = SOCKET_TEMPLATES.into_iter().filter_map(|key| text(key).map(|value| (key, value))).collect();
        Ok(Self { rows, stat_id_by_name, enhanced_damage: text("strModEnhancedDamage"), socket_damage, repair_in_seconds: text("ModStre9u") })
    }

    pub fn get(&self, id: u16) -> Option<&StatTextRow> {
        self.rows.get(&id)
    }

    pub fn stat_id_by_name(&self, name: &str) -> Option<u16> {
        self.stat_id_by_name.get(name).copied()
    }

    /// Formats a single scalar character stat across `descfunc` 1..=5, 12, 19, 20, 21, and 29.
    pub fn format_stat_line(&self, stat: u16, value: i32) -> Option<String> {
        if value == 0 {
            return None;
        }
        let row = self.rows.get(&stat)?;
        if matches!(row.op, Some(2..=7)) || row.param_bits > 0 {
            return None;
        }
        let tmpl = if value < 0 { row.neg.as_deref()? } else { row.pos.as_deref()? };
        let func = row.func?;
        let line = match func {
            f @ (1..=4 | 20 | 21) => return format_classic_or_printf(f, row.desc_val, tmpl, value),
            5 => {
                let pct = i32::try_from((i64::from(value) * 100) / 128).ok()?;
                format_descfunc_5(row.desc_val, tmpl, pct)?
            }
            12 => format_descfunc_12(tmpl, value)?,
            19 => format_value(tmpl, value)?,
            29 => format_value(tmpl, value.saturating_abs())?,
            _ => return None,
        };
        with_str2(&row.str2_key, row.str2.as_ref(), line).ok()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// One skill's localized name and class id (`None`: not a class skill or the class is not installed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillName {
    pub name: Option<String>,
    pub class: Option<usize>,
}

/// One class's `charstats.txt` templates (`item-modifiers.json` text).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassStrings {
    pub all_skills: Option<String>,
    /// `StrSkillTab1..3` (index = `SkillPage` - 1)
    pub tabs: [Option<String>; 3],
    pub only: Option<String>,
}

/// The names the skill descfuncs fill in. Empty (`Default`) = every skill line is unknown.
#[derive(Clone, Debug, Default)]
pub struct SkillNames {
    skills: BTreeMap<u16, SkillName>,
    classes: Vec<ClassStrings>,
    monsters: HashMap<u32, String>,
}

impl SkillNames {
    pub fn load(read: impl Fn(&str) -> Result<Vec<u8>, String>) -> Result<Self, String> {
        let text = |p: &str| read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("{p}: {e}"));
        let mut strings = strings_en(&text(ITEM_MODIFIERS)?).map_err(|e| format!("{ITEM_MODIFIERS}: {e}"))?;
        strings.extend(strings_en(&text(SKILL_STRINGS)?).map_err(|e| format!("{SKILL_STRINGS}: {e}"))?);
        // Some transformations use the runeword's string key in skilldesc.
        // Optional tables must not make unrelated skill names unavailable.
        if let Ok(runes) = text("data/local/lng/strings/item-runes.json").and_then(|s| strings_en(&s)) {
            for (key, name) in runes {
                strings.entry(key).or_insert(name);
            }
        }
        let mut names = Self::parse(&text(SKILLS)?, &text(SKILLDESC)?, &text(PLAYERCLASS)?, &text(CHARSTATS)?, &strings)?;
        if let Ok(table) = text(crate::monster_target::MONSTATS)
            && let Ok(labels) = text(crate::monster_target::MONSTER_STRINGS).and_then(|s| strings_en(&s))
        {
            let (head, rows) = header(&table);
            if let Some(id) = head.iter().position(|h| h.trim_start_matches('*') == "hcIdx")
                && let Some(key) = head.iter().position(|h| *h == "NameStr")
            {
                for row in rows {
                    if let Ok(index) = cell(&row, id).parse()
                        && let Some(label) = labels.get(cell(&row, key)).filter(|s| !s.is_empty())
                    {
                        names.monsters.insert(index, label.clone());
                    }
                }
            }
        }
        Ok(names)
    }

    /// `strings`: `item-modifiers.json` and `skills.json` text by key. charstats rows follow the playerclass order
    /// with the `Expansion` marker row skipped (HYPOTHESIS: the same marker rule as [`class_index`]).
    pub fn parse(skills_txt: &str, skilldesc_txt: &str, playerclass_txt: &str, charstats_txt: &str, strings: &HashMap<String, String>) -> Result<Self, String> {
        let text = |k: &str| (!k.is_empty()).then(|| strings.get(k).cloned()).flatten();
        let need = |head: &[&str], table: &str, name: &str| head.iter().position(|h| *h == name).ok_or_else(|| format!("{table} has no `{name}` column"));
        let (head, rows) = header(skilldesc_txt);
        let (dname, dstr) = (need(&head, "skilldesc.txt", "skilldesc")?, need(&head, "skilldesc.txt", "str name")?);
        let desc: HashMap<String, String> = rows.map(|r| (cell(&r, dname).to_string(), cell(&r, dstr).to_string())).collect();
        let (head, rows) = header(skills_txt);
        let (sid, sclass, sdesc) = (need(&head, "skills.txt", "*Id")?, need(&head, "skills.txt", "charclass")?, need(&head, "skills.txt", "skilldesc")?);
        let mut skills = BTreeMap::new();
        for r in rows {
            let Ok(id) = cell(&r, sid).parse::<u16>() else { continue };
            let class = Some(cell(&r, sclass)).filter(|c| !c.is_empty()).and_then(|c| class_index(playerclass_txt, c));
            let name = desc.get(cell(&r, sdesc)).and_then(|k| text(k));
            skills.insert(id, SkillName { name, class });
        }
        let (head, rows) = header(charstats_txt);
        let cols: Vec<usize> = ["StrAllSkills", "StrSkillTab1", "StrSkillTab2", "StrSkillTab3", "StrClassOnly"]
            .iter()
            .map(|n| need(&head, "charstats.txt", n))
            .collect::<Result<_, _>>()?;
        let classes = rows
            .filter(|r| cell(r, 0) != "Expansion")
            .map(|r| ClassStrings {
                all_skills: text(cell(&r, cols[0])),
                tabs: [text(cell(&r, cols[1])), text(cell(&r, cols[2])), text(cell(&r, cols[3]))],
                only: text(cell(&r, cols[4])),
            })
            .collect();
        Ok(Self { skills, classes, monsters: HashMap::new() })
    }

    pub fn skill(&self, id: u16) -> Option<&SkillName> {
        self.skills.get(&id)
    }

    pub fn class(&self, class: usize) -> Option<&ClassStrings> {
        self.classes.get(class)
    }
}

/// One value for [`sprintf`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg<'a> {
    Int(i64),
    Str(&'a str),
}

/// Formats an installed C format string with the given values in order: `%d` / `%i`, `%+d` / `%+i`, `%u`
/// (non-negative only), `%s` and `%%`. `None` for any other conversion, a type mismatch, or a value count that
/// differs from the conversions (not worded rather than guessed).
pub fn sprintf(template: &str, args: &[Arg<'_>]) -> Option<String> {
    let mut out = String::new();
    let mut next = args.iter();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let plus = match chars.peek() {
            Some('%') => {
                chars.next();
                out.push('%');
                continue;
            }
            Some('+') => {
                chars.next();
                true
            }
            _ => false,
        };
        match (chars.next()?, next.next()?) {
            ('d' | 'i', Arg::Int(v)) if plus => out.push_str(&format!("{v:+}")),
            ('d' | 'i', Arg::Int(v)) => out.push_str(&v.to_string()),
            ('u', Arg::Int(v)) if !plus && *v >= 0 => out.push_str(&v.to_string()),
            ('s', Arg::Str(s)) if !plus => out.push_str(s),
            _ => return None,
        }
    }
    next.next().is_none().then_some(out)
}

/// One decoded stat (module note: `value` in save units).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatValue {
    pub id: u16,
    pub param: u32,
    pub value: i64,
}

/// Why a stat is not worded (module note).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// No `itemstatcost.txt` row for the id.
    NoRow,
    /// A parameterized descfunc 19 row, or a parameter on the scalar hpregen row.
    ParamNotWorded,
    /// A negative value with a different `descstrneg` key.
    NegativeWording,
    /// A template that is missing, not installed or not formattable with the values.
    Template,
    /// A skill name, class or charstats string that is not installed.
    NoName,
    /// `op` 2..5.
    ByLevel,
    /// `op` 6 / 7.
    ByTime,
    /// Both members of a damage pair.
    DamagePair,
    Poison,
    /// A descfunc this adapter does not word.
    Func(u8),
    /// A group or pair member in an incomplete list.
    ListIncomplete,
    /// A value outside the 32-bit range of the format.
    Range,
    /// The installed tables were not read ([`property_lines`] without a [`StatText`]).
    NoTables,
}

/// One tooltip property line, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatLine {
    /// Worded from the stats `ids` (several for a group line).
    Text { ids: Vec<u16>, text: String },
    /// A stat the tables cannot word; its raw values are kept.
    Unknown { id: u16, param: u32, value: i64, why: Why },
    /// The stat list stopped before its end: more stats may follow (always last).
    Incomplete,
    /// The item has stat lists that were not decoded (or were read out of step): nothing of them is known.
    NotDecoded,
}

/// Where a hovered item's stats come from ([`property_lines`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatSource {
    /// The decoded stats of the lists shown together; `complete` = every list ended with its terminator.
    Lists { stats: Vec<StatValue>, complete: bool },
    /// Complete parent lists and independently qualified socket lists. Poison has a source count only when
    /// every contributor is attributable to a complete list or a fixed socket poison triplet.
    Socketed { stats: Vec<StatValue>, poison_sources: Option<usize> },
    /// The item has stat lists that were not decoded.
    NotDecoded,
}

/// items: whose values the by-character-level rows show (module note). `Default`: unknown, those rows stay
/// [`Why::ByLevel`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Viewer {
    /// the character level of the unit the item is shown for
    pub level: Option<u32>,
}

/// Unit stats available to `op` 2..=5 `op base` scaling: character level and optional full attribute map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatViewer<'a> {
    pub level: Option<u32>,
    pub attributes: Option<&'a BTreeMap<u16, u32>>,
}

impl<'a> StatViewer<'a> {
    pub fn from_level(level: Option<u32>) -> Self {
        Self { level, attributes: None }
    }

    pub fn with_attributes(level: Option<u32>, attributes: &'a BTreeMap<u16, u32>) -> Self {
        Self { level, attributes: Some(attributes) }
    }

    pub fn stat_value(&self, id: u16) -> Option<u32> {
        if id == STAT_LEVEL {
            return self.level.or_else(|| self.attributes.and_then(|attrs| attrs.get(&id).copied()));
        }
        self.attributes.and_then(|attrs| attrs.get(&id).copied())
    }
}

impl From<Viewer> for StatViewer<'static> {
    fn from(viewer: Viewer) -> Self {
        Self::from_level(viewer.level)
    }
}

/// The hover path's property lines (module note: the unknown sources stay apart). `text` `None` = the installed
/// itemstatcost.txt / item-modifiers.json were not read.
pub fn property_lines(text: Option<&StatText>, names: &SkillNames, source: &StatSource) -> Vec<StatLine> {
    property_lines_inner(text, names, source, StatViewer::default(), false)
}

/// items: [`property_lines`] for `viewer` (the by-character-level rows).
pub fn property_lines_for(text: Option<&StatText>, names: &SkillNames, source: &StatSource, viewer: Viewer) -> Vec<StatLine> {
    property_lines_inner(text, names, source, viewer.into(), false)
}

/// Property lines with confirmed character level for `op` 2..=5 per-level stats,
/// `item_elemskill` (Fire Skills), `descfunc` 11 durability repair, and `(Class Only)` on `descfunc` 14 skill tabs.
pub fn property_lines_with_level(
    text: Option<&StatText>, names: &SkillNames, source: &StatSource, char_level: Option<u32>,
) -> Vec<StatLine> {
    property_lines_inner(text, names, source, StatViewer::from_level(char_level), true)
}

/// Property lines with full viewer stats for generalized `op` 2..=5 `op base` scaling and extended descfuncs.
pub fn property_lines_with_viewer(
    text: Option<&StatText>, names: &SkillNames, source: &StatSource, viewer: StatViewer<'_>,
) -> Vec<StatLine> {
    property_lines_inner(text, names, source, viewer, true)
}

fn property_lines_inner(
    text: Option<&StatText>, names: &SkillNames, source: &StatSource, viewer: StatViewer<'_>, extended: bool,
) -> Vec<StatLine> {
    match (source, text) {
        (StatSource::NotDecoded, _) => vec![StatLine::NotDecoded],
        (StatSource::Socketed { stats, poison_sources }, Some(text)) =>
            format_stat_lines_inner(text, names, stats, true, true, *poison_sources, viewer, extended),
        (StatSource::Socketed { stats, .. }, None) =>
            merge(stats).into_iter().map(|((id, param), value)| StatLine::Unknown { id, param, value, why: Why::NoTables }).collect(),
        (StatSource::Lists { stats, complete }, Some(text)) =>
            format_stat_lines_inner(text, names, stats, *complete, false, None, viewer, extended),
        (StatSource::Lists { stats, complete }, None) => {
            let mut out: Vec<StatLine> =
                merge(stats).into_iter().map(|((id, param), value)| StatLine::Unknown { id, param, value, why: Why::NoTables }).collect();
            if !complete {
                out.push(StatLine::Incomplete);
            }
            out
        }
    }
}

/// Equal `(id, param)` pairs summed, zero sums left out (module note).
fn merge(stats: &[StatValue]) -> BTreeMap<(u16, u32), i64> {
    let mut merged: BTreeMap<(u16, u32), i64> = BTreeMap::new();
    for s in stats {
        let v = merged.entry((s.id, s.param)).or_default();
        *v = v.saturating_add(s.value);
    }
    merged.retain(|_, v| *v != 0);
    merged
}

/// The property lines of the given stats (module note). `complete` = every passed list ended with its terminator.
pub fn stat_lines(text: &StatText, names: &SkillNames, stats: &[StatValue], complete: bool) -> Vec<StatLine> {
    format_stat_lines_inner(text, names, stats, complete, false, None, StatViewer::default(), false)
}

/// items: [`stat_lines`] for `viewer` (the by-character-level rows).
pub fn stat_lines_for(text: &StatText, names: &SkillNames, stats: &[StatValue], complete: bool, viewer: Viewer) -> Vec<StatLine> {
    format_stat_lines_inner(text, names, stats, complete, false, None, viewer.into(), false)
}

/// Property lines for the given stats with full viewer attributes and extended descfunc support.
pub fn stat_lines_with_viewer(text: &StatText, names: &SkillNames, stats: &[StatValue], complete: bool, viewer: StatViewer<'_>) -> Vec<StatLine> {
    format_stat_lines_inner(text, names, stats, complete, false, None, viewer, true)
}

fn format_stat_lines_inner(
    text: &StatText, names: &SkillNames, stats: &[StatValue], complete: bool, socketed: bool,
    poison_sources: Option<usize>, viewer: StatViewer<'_>, extended: bool,
) -> Vec<StatLine> {
    let mut merged = merge(stats);
    let prio = |id: u16| text.get(id).map_or(0, |r| r.priority);
    let mut keyed: Vec<(i32, u16, StatLine)> = Vec::new();
    let unknown = |keyed: &mut Vec<(i32, u16, StatLine)>, (id, param): (u16, u32), value: i64, why: Why| {
        keyed.push((prio(id), id, StatLine::Unknown { id, param, value, why }));
    };
    for (a, b) in DAMAGE_PAIRS {
        let (va, vb) = (merged.get(&(a, 0)).copied(), merged.get(&(b, 0)).copied());
        if (a, b) == (17, 18)
            && complete
            && let (Some(max), Some(min)) = (va, vb)
            && max == min && max > 0
            && let Some(template) = text.enhanced_damage.as_deref()
            && let Some(line) = sprintf(template, &[Arg::Int(max)])
        {
            merged.remove(&(a, 0));
            merged.remove(&(b, 0));
            keyed.push((prio(a).max(prio(b)), a, StatLine::Text { ids: vec![a, b], text: line }));
            continue;
        }
        if (socketed || extended) && complete && let (Some(min), Some(max)) = (va, vb)
            && let Some(line) = socket_pair(text, a, min, max)
        {
            merged.remove(&(a, 0));
            merged.remove(&(b, 0));
            // A weapon can grant the same physical range to both grips.
            // Preserve all contributing IDs without combining their damage.
            let mut ids = vec![a, b];
            if a == 21 && merged.get(&(23, 0)) == Some(&min) && merged.get(&(24, 0)) == Some(&max) {
                merged.remove(&(23, 0));
                merged.remove(&(24, 0));
                ids.extend([23, 24]);
            }
            let priority = ids.iter().copied().map(prio).max().unwrap_or_default();
            keyed.push((priority, a, StatLine::Text { ids, text: line }));
            continue;
        }
        let why = match (va, vb) {
            (Some(_), Some(_)) => Why::DamagePair,
            (Some(_), None) | (None, Some(_)) if !complete => Why::ListIncomplete,
            _ => continue,
        };
        for (id, v) in [(a, va), (b, vb)] {
            if let Some(v) = v {
                merged.remove(&(id, 0));
                unknown(&mut keyed, (id, 0), v, why);
            }
        }
    }
    if complete && let Some(line) = poison_sources.and_then(|count| socket_poison(text, &merged, count)) {
        for id in POISON { merged.remove(&(id, 0)); }
        keyed.push((prio(57).max(prio(58)), 57, StatLine::Text { ids: POISON.to_vec(), text: line }));
    }
    for id in POISON {
        let keys: Vec<(u16, u32)> = merged.range((id, 0)..=(id, u32::MAX)).map(|(k, _)| *k).collect();
        for k in keys {
            let v = merged.remove(&k).unwrap_or(0);
            unknown(&mut keyed, k, v, Why::Poison);
        }
    }
    let mut groups: BTreeMap<u16, Vec<u16>> = BTreeMap::new();
    for (&id, row) in &text.rows {
        if let Some(g) = row.group {
            groups.entry(g).or_default().push(id);
        }
    }
    for members in groups.values() {
        let values: Vec<Option<i64>> = members.iter().map(|m| merged.get(&(*m, 0)).copied()).collect();
        if values.iter().all(Option::is_none) {
            continue;
        }
        let take = |merged: &mut BTreeMap<(u16, u32), i64>, keyed: &mut Vec<(i32, u16, StatLine)>, why: Why| {
            for m in members {
                if let Some(v) = merged.remove(&(*m, 0)) {
                    unknown(keyed, (*m, 0), v, why);
                }
            }
        };
        if !complete {
            take(&mut merged, &mut keyed, Why::ListIncomplete);
            continue;
        }
        let Some(first) = values[0] else { continue };
        if values.iter().any(|v| *v != Some(first)) {
            continue;
        }
        match group_line(text, members, first) {
            Ok(line) => {
                for m in members {
                    merged.remove(&(*m, 0));
                }
                let top = members.iter().map(|m| prio(*m)).max().unwrap_or(0);
                let low = members.iter().copied().min().unwrap_or(0);
                keyed.push((top, low, StatLine::Text { ids: members.clone(), text: line }));
            }
            Err(why) => take(&mut merged, &mut keyed, why),
        }
    }
    // One stat's params in descending order (module note); the stable sort below keeps it.
    let mut rest: Vec<((u16, u32), i64)> = merged.into_iter().collect();
    rest.sort_by(|((a, pa), _), ((b, pb), _)| a.cmp(b).then(pb.cmp(pa)));
    for ((id, param), value) in rest {
        let Some(row) = text.get(id) else {
            unknown(&mut keyed, (id, param), value, Why::NoRow);
            continue;
        };
        if row.func.is_none_or(|f| f == 0) {
            continue;
        }
        match line(text, row, names, param, value, viewer, extended) {
            Ok(t) => keyed.push((row.priority, id, StatLine::Text { ids: vec![id], text: t })),
            Err(why) => unknown(&mut keyed, (id, param), value, why),
        }
    }
    keyed.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut out: Vec<StatLine> = keyed.into_iter().map(|k| k.2).collect();
    if !complete {
        out.push(StatLine::Incomplete);
    }
    out
}

const SOCKET_TEMPLATES: [&str; 11] = [
    "strModMinDamageRange", "strModFireDamage", "strModFireDamageRange", "strModLightningDamage",
    "strModLightningDamageRange", "strModMagicDamage", "strModMagicDamageRange", "strModColdDamage",
    "strModColdDamageRange", "strModPoisonDamage", "strModPoisonDamageRange",
];

fn socket_pair(text: &StatText, id: u16, min: i64, max: i64) -> Option<String> {
    if min <= 0 || max < min { return None; }
    let (single, range) = match id {
        21 | 23 => (None, "strModMinDamageRange"),
        48 => (Some("strModFireDamage"), "strModFireDamageRange"),
        50 => (Some("strModLightningDamage"), "strModLightningDamageRange"),
        52 => (Some("strModMagicDamage"), "strModMagicDamageRange"),
        54 => (Some("strModColdDamage"), "strModColdDamageRange"),
        _ => return None,
    };
    if min == max && let Some(single) = single {
        return sprintf(text.socket_damage.get(single)?, &[Arg::Int(min)]);
    }
    sprintf(text.socket_damage.get(range)?, &[Arg::Int(min), Arg::Int(max)])
}

fn socket_poison(text: &StatText, stats: &BTreeMap<(u16, u32), i64>, count: usize) -> Option<String> {
    // The legacy item description divides summed frames by source count before either conversion.
    let frames = stats.get(&(59, 0))?.checked_div(i64::try_from(count).ok()?)?;
    if frames < 25 { return None; }
    let damage = |id| Some(stats.get(&(id, 0))?.checked_mul(frames)?.checked_add(128)? / 256);
    let min = damage(57)?;
    let max = damage(58)?;
    if min <= 0 || max < min { return None; }
    let seconds = Arg::Int(frames / 25);
    if min == max {
        sprintf(text.socket_damage.get("strModPoisonDamage")?, &[Arg::Int(min), seconds])
    } else {
        sprintf(text.socket_damage.get("strModPoisonDamageRange")?, &[Arg::Int(min), Arg::Int(max), seconds])
    }
}

fn int(v: i64) -> Result<i32, Why> {
    i32::try_from(v).map_err(|_| Why::Range)
}

fn with_str2(key: &str, str2: Option<&String>, line: String) -> Result<String, Why> {
    if key.is_empty() {
        return Ok(line);
    }
    Ok(format!("{line} {}", str2.ok_or(Why::Template)?))
}

/// The template for `value`: `descstrpos`, or `descstrneg` for a negative value; a negative value with a different
/// negative key is allowed when the caller has an evidenced value rule for it.
fn pick<'a>(
    pos_key: &str, neg_key: &str, pos: Option<&'a String>, neg: Option<&'a String>,
    value: i64, allow_distinct_negative: bool,
) -> Result<&'a str, Why> {
    let t = if value < 0 {
        if neg_key != pos_key && !allow_distinct_negative {
            return Err(Why::NegativeWording);
        }
        neg
    } else {
        pos
    };
    t.map(String::as_str).ok_or(Why::Template)
}

fn group_line(text: &StatText, members: &[u16], value: i64) -> Result<String, Why> {
    let rows: Vec<&StatTextRow> = members.iter().filter_map(|m| text.get(*m)).collect();
    let first = rows.first().ok_or(Why::NoRow)?;
    // Compare the wording used by this value. A mod may omit the unused sign.
    if rows.iter().any(|r| {
        let same_key = if value < 0 { r.group_neg_key == first.group_neg_key } else { r.group_pos_key == first.group_pos_key };
        !same_key || r.group_func != first.group_func || r.group_str2_key != first.group_str2_key
    }) {
        return Err(Why::Template);
    }
    let abs = match first.group_func {
        Some(19) => false,
        Some(29) => true,
        Some(f) => return Err(Why::Func(f)),
        None => return Err(Why::Template),
    };
    // Signed function 19 cannot use distinct negative wording. Checking only
    // the first member would make group eligibility depend on stat ID order.
    if value < 0 && !abs && rows.iter().any(|r| r.group_neg_key != r.group_pos_key) {
        return Err(Why::NegativeWording);
    }
    let t = pick(&first.group_pos_key, &first.group_neg_key, first.group_pos.as_ref(), first.group_neg.as_ref(), value, abs)?;
    let shown = if abs { value.saturating_abs() } else { value };
    let line = format_value(t, int(shown)?).ok_or(Why::Template)?;
    with_str2(&first.group_str2_key, first.group_str2.as_ref(), line)
}

fn has_int_specifier(tmpl: &str) -> bool {
    let mut chars = tmpl.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        match chars.peek() {
            Some('%') => {
                chars.next();
            }
            Some('+') => {
                chars.next();
                if matches!(chars.next(), Some('d' | 'i')) {
                    return true;
                }
            }
            Some('d' | 'i' | 'u') => return true,
            _ => {}
        }
    }
    false
}

fn format_classic(func: u8, desc_val: Option<u8>, tmpl: &str, value: i32) -> Option<String> {
    let val = match func {
        1 => format!("{value:+}"),
        2 => format!("{value}%"),
        3 => format!("{value}"),
        4 => format!("{value:+}%"),
        20 => format!("{}%", value.saturating_neg()),
        21 => format!("{}", value.saturating_neg()),
        _ => return None,
    };
    Some(match desc_val.unwrap_or(0) {
        0 => tmpl.to_string(),
        1 => format!("{val} {tmpl}"),
        2 => format!("{tmpl} {val}"),
        _ => return None,
    })
}

fn format_classic_or_printf(func: u8, desc_val: Option<u8>, tmpl: &str, value: i32) -> Option<String> {
    if has_int_specifier(tmpl) {
        let shown = if matches!(func, 20 | 21) { value.saturating_neg() } else { value };
        format_value(tmpl, shown)
    } else {
        format_classic(func, desc_val, tmpl, value)
    }
}

fn format_descfunc_5(desc_val: Option<u8>, tmpl: &str, pct: i32) -> Option<String> {
    if has_int_specifier(tmpl) {
        format_value(tmpl, pct)
    } else {
        format_classic(2, desc_val, tmpl, pct)
    }
}

fn format_descfunc_12(tmpl: &str, value: i32) -> Option<String> {
    if has_int_specifier(tmpl) {
        format_value(tmpl, value)
    } else if value > 1 {
        Some(format!("{tmpl} +{value}"))
    } else {
        Some(tmpl.to_string())
    }
}

fn by_op_base(text: &StatText, row: &StatTextRow, value: i64, viewer: StatViewer<'_>, extended: bool) -> Result<i64, Why> {
    let (base_name, shift) = if extended {
        (row.op_base.as_deref().unwrap_or("level"), row.op_param.unwrap_or(0))
    } else {
        let (Some(shift), Some(base_name)) = (row.op_param, row.op_base.as_deref()) else {
            return Err(Why::ByLevel);
        };
        (base_name, shift)
    };
    if shift >= 32 {
        return Err(Why::ByLevel);
    }
    let base_val = if base_name == "level" {
        let level_id = text.stat_id_by_name.get("level").copied().unwrap_or(STAT_LEVEL);
        viewer.level.or_else(|| viewer.stat_value(level_id))
    } else {
        let &base_id = text.stat_id_by_name.get(base_name).ok_or(Why::ByLevel)?;
        viewer.stat_value(base_id)
    }
    .ok_or(Why::ByLevel)?;
    Ok(value.checked_mul(i64::from(base_val)).ok_or(Why::Range)? >> shift)
}

fn line(text: &StatText, row: &StatTextRow, names: &SkillNames, param: u32, value: i64, viewer: StatViewer<'_>, extended: bool) -> Result<String, Why> {
    let value = match row.op {
        Some(2..=5) => by_op_base(text, row, value, viewer, extended)?,
        Some(6 | 7) => return Err(Why::ByTime),
        _ => value,
    };
    let template = |allow_distinct_negative| {
        pick(&row.pos_key, &row.neg_key, row.pos.as_ref(), row.neg.as_ref(), value, allow_distinct_negative)
    };
    let skill = |id: u32| u16::try_from(id).ok().and_then(|id| names.skill(id));
    let skill_name = |id: u32| skill(id).and_then(|s| s.name.as_deref()).ok_or(Why::NoName);
    let class = |c: u32| usize::try_from(c).ok().and_then(|c| names.class(c)).ok_or(Why::NoName);
    let charstats = |t: Option<&String>| -> Result<String, Why> {
        format_value(t.ok_or(Why::NoName)?, int(value)?).ok_or(Why::Template)
    };
    match row.func {
        Some(f @ (1..=4 | 20 | 21)) => {
            if row.param_bits > 0 {
                return Err(Why::ParamNotWorded);
            }
            format_classic_or_printf(f, row.desc_val, template(true)?, int(value)?).ok_or(Why::Template)
        }
        Some(5) if extended => {
            let pct = int(value.checked_mul(100).ok_or(Why::Range)? / 128)?;
            let line = format_descfunc_5(row.desc_val, template(false)?, pct).ok_or(Why::Template)?;
            with_str2(&row.str2_key, row.str2.as_ref(), line)
        }
        Some(11) if extended && value > 0 => {
            // D2MOO D2Client: value < 100 prints "Repairs 1 durability in (100 / value) seconds" (`ModStre9u`),
            // value >= 100 prints "Repairs (value / 100) durability per second" (`ModStre9t` / descstrpos).
            // Installed D2R `ModStre9u` has two `%d` placeholders ("Repairs %d durability in %d seconds").
            if value < 100 {
                let secs = int(100 / value)?;
                let tmpl = text.repair_in_seconds.as_deref().unwrap_or(template(false)?);
                sprintf(tmpl, &[Arg::Int(1), Arg::Int(i64::from(secs))])
                    .or_else(|| format_value(tmpl, secs))
                    .ok_or(Why::Template)
            } else {
                let per_sec = int(value / 100)?;
                let tmpl = template(false)?;
                sprintf(tmpl, &[Arg::Int(i64::from(per_sec)), Arg::Int(1)])
                    .or_else(|| format_value(tmpl, per_sec))
                    .ok_or(Why::Template)
            }
        }
        Some(12) if extended => {
            let line = format_descfunc_12(template(false)?, int(value)?).ok_or(Why::Template)?;
            with_str2(&row.str2_key, row.str2.as_ref(), line)
        }
        Some(19) => {
            // Installed hpregen has a signed drain format. The Malice runeword is a
            // source example of the minus sign surviving the choice of negative key.
            let life_regeneration = row.stat == "hpregen";
            let fire_elem_skill = extended && row.stat == "item_elemskill" && param == 1;
            if (row.param_bits > 0 && !fire_elem_skill) || (life_regeneration && param != 0) {
                return Err(Why::ParamNotWorded);
            }
            let line = format_value(template(life_regeneration)?, int(value)?).ok_or(Why::Template)?;
            with_str2(&row.str2_key, row.str2.as_ref(), line)
        }
        Some(29) => {
            let line = format_value(template(true)?, int(value.saturating_abs())?).ok_or(Why::Template)?;
            with_str2(&row.str2_key, row.str2.as_ref(), line)
        }
        Some(13) => charstats(class(param)?.all_skills.as_ref()),
        Some(14) => {
            let tab = usize::try_from(param % 8).unwrap_or(usize::MAX);
            let cls = class(param / 8)?;
            let mut text = charstats(cls.tabs.get(tab).and_then(Option::as_ref))?;
            if extended
                && let Some(only) = cls.only.as_deref().filter(|o| !o.is_empty())
                && !text.contains(only)
            {
                text.push(' ');
                text.push_str(only);
            }
            Ok(text)
        }
        Some(15) => {
            let (id, level) = (param >> 6, i64::from(param & 63));
            sprintf(template(false)?, &[Arg::Int(value), Arg::Int(level), Arg::Str(skill_name(id)?)]).ok_or(Why::Template)
        }
        Some(16) => sprintf(template(false)?, &[Arg::Int(value), Arg::Str(skill_name(param)?)]).ok_or(Why::Template),
        Some(23) if row.stat == "item_reanimate" => {
            let monster = names.monsters.get(&param).ok_or(Why::NoName)?;
            // Moditemreanimas uses numbered arguments and an escaped percent.
            let fmt = template(false)?;
            if !fmt.contains("%0") || !fmt.contains("%1") {
                return Err(Why::Template);
            }
            Ok(fmt.replace(": %1", " %1").replace("%0", &value.to_string()).replace("%%", "%").replace("%1", monster))
        }
        Some(24) => {
            let (id, level) = (param >> 6, i64::from(param & 63));
            let (max, current) = ((value >> 8) & 0xFF, value & 0xFF);
            sprintf(template(false)?, &[Arg::Int(level), Arg::Str(skill_name(id)?), Arg::Int(current), Arg::Int(max)]).ok_or(Why::Template)
        }
        Some(27) => {
            let only = skill(param).and_then(|s| s.class).and_then(|c| names.class(c)).and_then(|c| c.only.as_deref()).ok_or(Why::NoName)?;
            sprintf(template(false)?, &[Arg::Int(value), Arg::Str(skill_name(param)?), Arg::Str(only)]).ok_or(Why::Template)
        }
        Some(28) => sprintf(template(false)?, &[Arg::Int(value), Arg::Str(skill_name(param)?)]).ok_or(Why::Template),
        Some(f) => Err(Why::Func(f)),
        None => Err(Why::Template),
    }
}

/// The visible marker of an unknown value: the itemstatcost `Stat` name (`stat <id>` without a row or without the
/// table), the param when not 0 and the raw value (module note: not game text).
pub fn unknown_marker(text: Option<&StatText>, id: u16, param: u32, value: i64) -> String {
    let stat = text.and_then(|t| t.get(id)).map_or_else(|| format!("stat {id}"), |r| r.stat.clone());
    if param == 0 { format!("{stat} {value}") } else { format!("{stat}[{param}] {value}") }
}

/// [`crate::item_tooltip::ItemFacts::properties`] lines: worded lines in `MagicColor`; unknown values, the
/// incomplete marker (`...`) and the not-decoded marker (`?`) in red (HYPOTHESIS colours, module note).
pub fn tooltip_lines(text: Option<&StatText>, lines: &[StatLine]) -> Vec<Line<'static>> {
    lines
        .iter()
        .map(|l| match l {
            StatLine::Text { text, .. } => Line::new(text.clone(), Tint::Magic),
            StatLine::Unknown { id, param, value, .. } => Line::new(unknown_marker(text, *id, *param, *value), Tint::Red),
            StatLine::Incomplete => Line::new("...", Tint::Red),
            StatLine::NotDecoded => Line::new("?", Tint::Red),
        })
        .collect()
}

/// A plain text snapshot of the lines (tests and integration notes): worded text as is, `?<marker> (<why>)` for an
/// unknown value, `?incomplete` last for an incomplete list, `?not decoded` for lists that were not decoded.
pub fn snapshot(text: Option<&StatText>, lines: &[StatLine]) -> Vec<String> {
    lines
        .iter()
        .map(|l| match l {
            StatLine::Text { text, .. } => text.clone(),
            StatLine::Unknown { id, param, value, why } => format!("?{} ({why:?})", unknown_marker(text, *id, *param, *value)),
            StatLine::Incomplete => "?incomplete".to_string(),
            StatLine::NotDecoded => "?not decoded".to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    //! AUTHORED offline rows and strings shaped like the installed tables (no game data).
    use super::*;

    const ISC: &str = "Stat\t*ID\tSave Param Bits\top\top param\tdescpriority\tdescfunc\tdescval\tdescstrpos\tdescstrneg\tdescstr2\tdgrp\tdgrpfunc\tdgrpval\tdgrpstrpos\tdgrpstrneg\tdgrpstr2
strength\t0\t\t\t\t67\t19\t\tStr\tStr\t\t1\t19\t\tAllAttr\tAllAttr\t
energy\t1\t\t8\t\t61\t19\t\tEne\tEne\t\t1\t19\t\tAllAttr\tAllAttr\t
dexterity\t2\t\t\t\t65\t19\t\tDex\tDex\t\t1\t19\t\tAllAttr\tAllAttr\t
vitality\t3\t\t9\t\t63\t19\t\tVit\tVit\t\t1\t19\t\tAllAttr\tAllAttr\t
maxhp\t7\t\t\t\t59\t19\t\tLife\tLife\t\t\t\t\t\t\t
item_maxdamage_percent\t17\t\t13\t\t129\t19\t\tMaxPct\tMaxPct\t\t\t\t\t\t\t
item_mindamage_percent\t18\t\t13\t\t130\t19\t\tMinPct\tMinPct\t\t\t\t\t\t\t
damageresist\t36\t\t\t\t22\t29\t\tDrPos\tDrNeg\t\t\t\t\t\t\t
fireresist\t39\t\t\t\t36\t19\t\tFireRes\tFireRes\t\t2\t19\t\tAllRes\tAllRes\t
maxfireresist\t40\t\t\t\t42\t19\t\tMaxFire\tMaxFire\t\t\t\t\t\t\t
lightresist\t41\t\t\t\t38\t19\t\tLightRes\tLightRes\t\t2\t19\t\tAllRes\tAllRes\t
coldresist\t43\t\t\t\t40\t19\t\tColdRes\tColdRes\t\t2\t19\t\tAllRes\tAllRes\t
poisonresist\t45\t\t\t\t34\t19\t\tPoisRes\tPoisRes\t\t2\t19\t\tAllRes\tAllRes\t
poisonmindam\t57\t\t\t\t92\t19\t\tPoisMin\tPoisMin\t\t\t\t\t\t\t
hpregen\t74\t\t\t\t56\t19\t\tRegen\tDrain\t\t\t\t\t\t\t
item_addclassskills\t83\t3\t\t\t150\t13\t\tClassSk\tClassSk\t\t\t\t\t\t\t
item_levelreq\t92\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t
item_nonclassskill\t97\t9\t\t\t81\t28\t\tOSkill\tOSkill\t\t\t\t\t\t\t
item_singleskill\t107\t9\t\t\t81\t27\t\tSkill\tSkill\t\t\t\t\t\t\t
item_stupidity\t113\t\t\t\t\t12\t2\tBlind\tBlind\t\t\t\t\t\t\t
item_elemskill\t126\t3\t\t\t157\t19\t\tElem\tElem\t\t\t\t\t\t\t
item_aura\t151\t9\t\t\t159\t16\t0\tAura\tAura\t\t\t\t\t\t\t
item_addskill_tab\t188\t16\t\t\t151\t14\t\tTabSk\tTabSk\t\t\t\t\t\t\t
item_skillonhit\t198\t16\t\t\t160\t15\t\tOnHit\tOnHit\t\t\t\t\t\t\t
item_charged_skill\t204\t16\t\t\t1\t24\t\tCharged\tCharged\t\t\t\t\t\t\t
item_hp_perlevel\t216\t\t2\t3\t59\t19\t\tLife\tLife\tPerLvl\t\t\t\t\t\t
item_hp_bytime\t270\t\t6\t\t59\t17\t\tLife\tLife\t\t\t\t\t\t\t
";

    fn strings() -> HashMap<String, String> {
        [
            ("Str", "%+d to Strength"),
            ("Ene", "%+d to Energy"),
            ("Dex", "%+d to Dexterity"),
            ("Vit", "%+d to Vitality"),
            ("AllAttr", "%+d to all Attributes"),
            ("Life", "%+d to Life"),
            ("MaxPct", "%+d%% Enhanced Maximum Damage"),
            ("MinPct", "%+d%% Enhanced Minimum Damage"),
            ("DrPos", "Damage Reduced by %d%%"),
            ("DrNeg", "Damage Increased by %d%%"),
            ("FireRes", "Fire Resist %+d%%"),
            ("LightRes", "Lightning Resist %+d%%"),
            ("ColdRes", "Cold Resist %+d%%"),
            ("PoisRes", "Poison Resist %+d%%"),
            ("AllRes", "All Resistances %+d"),
            ("MaxFire", "%+d%% to Maximum Fire Resist"),
            ("PoisMin", "%+d to Minimum Poison Damage"),
            ("Regen", "Replenish Life %+d"),
            ("Drain", "Drain Life %d"),
            ("ClassSk", "%+d to Amazon Skill Levels"),
            ("OSkill", "%+d to %s"),
            ("Skill", "%+d to %s %s"),
            ("Blind", "Hit Blinds Target"),
            ("Elem", "%+d to Fire Skills"),
            ("Aura", "Level %d %s Aura When Equipped"),
            ("TabSk", "%+d to Javelin and Spear Skills"),
            ("OnHit", "%d%% Chance to cast level %d %s on striking"),
            ("Charged", "Level %d %s (%d/%d Charges)"),
            ("PerLvl", "(Based on Character Level)"),
            ("AmaAll", "%+d to Amazon Skill Levels"),
            ("SorAll", "%+d to Sorceress Skill Levels"),
            ("SorT1", "%+d to Fire Skills"),
            ("SorT2", "%+d to Lightning Skills"),
            ("SorOnly", "(Sorceress Only)"),
            ("AmaOnly", "(Amazon Only)"),
            ("SkFireBolt", "Fire Bolt"),
            ("SkTeleport", "Teleport"),
            ("SkMight", "Might"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    fn text() -> StatText {
        StatText::parse(ISC, &strings()).unwrap()
    }

    fn names() -> SkillNames {
        SkillNames::parse(
            "skill\t*Id\tcharclass\tskilldesc\nFire Bolt\t36\tsor\tfire bolt\nTeleport\t54\tsor\tteleport\nMight\t98\tpal\tmight\nNo Name\t99\tsor\tmissing\n",
            "skilldesc\tstr name\nfire bolt\tSkFireBolt\nteleport\tSkTeleport\nmight\tSkMight\n",
            "Player Class\tCode\nAmazon\tama\nSorceress\tsor\nExpansion\t\nDruid\tdru\n",
            "class\tStrAllSkills\tStrSkillTab1\tStrSkillTab2\tStrSkillTab3\tStrClassOnly\nAmazon\tAmaAll\t\t\t\tAmaOnly\nSorceress\tSorAll\tSorT1\tSorT2\t\tSorOnly\nExpansion\t\t\t\t\t\nDruid\t\t\t\t\t\n",
            &strings(),
        )
        .unwrap()
    }

    fn s(id: u16, param: u32, value: i64) -> StatValue {
        StatValue { id, param, value }
    }

    fn snap(stats: &[StatValue], complete: bool) -> Vec<String> {
        let t = text();
        snapshot(Some(&t), &stat_lines(&t, &names(), stats, complete))
    }

    #[test]
    fn sprintf_matches_format_value_and_refuses_mismatches() {
        for (t, v) in [("%+d%% Faster Cast Rate", 20), ("Drain Life %d", -3), ("Replenishes quantity", 1), ("%u", 7)] {
            if t.contains('%') {
                assert_eq!(sprintf(t, &[Arg::Int(v.into())]), format_value(t, v), "{t}");
            }
        }
        assert_eq!(sprintf("%+d to %s %s", &[Arg::Int(2), Arg::Str("Teleport"), Arg::Str("(Sorceress Only)")]).as_deref(), Some("+2 to Teleport (Sorceress Only)"));
        assert_eq!(sprintf("%d %s", &[Arg::Int(1)]), None, "too few values");
        assert_eq!(sprintf("%d", &[Arg::Int(1), Arg::Int(2)]), None, "a value left over");
        assert_eq!(sprintf("%s", &[Arg::Int(1)]), None, "type mismatch");
        assert_eq!(sprintf("%0%% Reanimate as: %1", &[Arg::Int(1), Arg::Str("x")]), None, "positional form");
    }

    #[test]
    fn resistances_maximum_resistances_and_unrelated_stats() {
        assert_eq!(
            snap(&[s(39, 0, 30), s(41, 0, 25), s(40, 0, 5), s(0, 0, 10), s(7, 0, 20), s(36, 0, -10), s(36, 0, 0), s(92, 0, 9)], true),
            ["+10 to Strength", "+20 to Life", "+5% to Maximum Fire Resist", "Lightning Resist +25%", "Fire Resist +30%", "Damage Increased by 10%"],
            "descpriority order, save units as given (maxhp), descfunc 29 absolute value with descstrneg, item_levelreq not shown"
        );
        assert_eq!(snap(&[s(39, 0, 10), s(39, 0, 10), s(41, 0, 4), s(41, 0, -4)], true), ["Fire Resist +20%"], "equal stats summed, a zero sum gives no line");
        assert_eq!(snap(&[s(36, 0, 15), s(39, 0, -20)], true), ["Fire Resist -20%", "Damage Reduced by 15%"]);
    }

    #[test]
    fn life_regeneration_uses_the_signed_localized_key_in_priority_order() {
        let names = names();
        let text = text();
        for (value, expected) in [(10, "Replenish Life +10"), (-5, "Drain Life -5"), (-30, "Drain Life -30")] {
            let input = StatSource::Lists { stats: vec![s(39, 0, 30), s(74, 0, value), s(7, 0, 20)], complete: true };
            let lines = property_lines(Some(&text), &names, &input);
            assert_eq!(snapshot(Some(&text), &lines), ["+20 to Life", expected, "Fire Resist +30%"]);
            let tooltip = tooltip_lines(Some(&text), &lines);
            assert_eq!((tooltip[1].text.as_ref(), tooltip[1].tint), (expected, Tint::Magic));
        }
    }

    #[test]
    fn life_regeneration_selects_the_template_after_combining_stats() {
        assert_eq!(snap(&[s(74, 0, 10), s(74, 0, -15)], true), ["Drain Life -5"]);
        assert_eq!(snap(&[s(74, 0, -5), s(74, 0, 15)], true), ["Replenish Life +10"]);
        assert!(snap(&[s(74, 0, 5), s(74, 0, -5)], true).is_empty());
        let localized = HashMap::from([("Regen".to_owned(), "%+d fixture-positive".to_owned()), ("Drain".to_owned(), "%d fixture-negative".to_owned())]);
        let alternate = StatText::parse(ISC, &localized).unwrap();
        for (value, expected) in [(10, "+10 fixture-positive"), (-5, "-5 fixture-negative")] {
            assert_eq!(snapshot(Some(&alternate), &stat_lines(&alternate, &names(), &[s(74, 0, value)], true)), [expected]);
        }
        let missing = StatText::parse(ISC, &HashMap::new()).unwrap();
        assert_eq!(stat_lines(&missing, &names(), &[s(74, 0, -5)], true),
                   [StatLine::Unknown { id: 74, param: 0, value: -5, why: Why::Template }]);
        let mut untraced = text();
        untraced.rows.get_mut(&74).unwrap().stat = "fixture_untraced".into();
        assert_eq!(stat_lines(&untraced, &names(), &[s(74, 0, -5)], true),
                   [StatLine::Unknown { id: 74, param: 0, value: -5, why: Why::NegativeWording }]);
    }

    #[test]
    fn installed_life_regeneration_wording_and_priority() {
        use crate::assets::Files;
        let reader = crate::assets::GameReader::new().expect("the installed game files");
        let text = StatText::load(|path| reader.read(path)).unwrap();
        let row = text.get(74).unwrap();
        assert_eq!((row.stat.as_str(), row.func, row.priority), ("hpregen", Some(19), 56));
        assert_eq!((row.pos_key.as_str(), row.neg_key.as_str()), ("ModStr2l", "ModStr2w"));
        for (value, expected) in [(10, "Replenish Life +10"), (-5, "Drain Life -5")] {
            let values = [s(39, 0, 30), s(74, 0, value), s(105, 0, 20)];
            let lines = stat_lines(&text, &SkillNames::default(), &values, true);
            assert_eq!(snapshot(Some(&text), &lines), ["+20% Faster Cast Rate", expected, "Fire Resist +30%"]);
        }
    }

    /// items: by-character-level rows (`op` 2..5, `op base` `level`) show `(value * level) >> op param` with the
    /// row's own wording; the values are the retail reference's (Enigma at level 91, module note). No level, no
    /// `op param`, another `op base` or a table without those columns: the row stays unknown.
    #[test]
    fn by_level_rows_take_the_viewers_level() {
        const T: &str = "Stat\t*ID\tSave Param Bits\top\top param\top base\tdescpriority\tdescfunc\tdescstrpos\tdescstrneg\tdescstr2\tdgrp\tdgrpfunc\tdgrpstrpos\tdgrpstrneg\tdgrpstr2
\
item_strength_perlevel\t220\t\t2\t3\tlevel\t66\t19\tStr\tStr\tPerLvl\t\t\t\t\t
\
item_find_magic_perlevel\t240\t\t2\t3\tlevel\t7\t19\tMf\tMf\tPerLvl\t\t\t\t\t
\
item_armorpercent_perlevel\t215\t\t5\t3\tlevel\t73\t19\tEd\tEd\tPerLvl\t\t\t\t\t
\
no_param\t300\t\t2\t\tlevel\t5\t19\tStr\tStr\tPerLvl\t\t\t\t\t
\
other_base\t301\t\t2\t3\tvitality\t4\t19\tStr\tStr\tPerLvl\t\t\t\t\t
";
        let mut strings = strings();
        strings.extend([("Mf", "%d%% Better Chance of Getting Magic Items"), ("Ed", "%+d%% Enhanced Defense")].map(|(k, v)| (k.to_string(), v.to_string())));
        let t = StatText::parse(T, &strings).unwrap();
        assert_eq!((t.get(220).unwrap().op_param, t.get(220).unwrap().op_base.as_deref()), (Some(3), Some("level")));
        let stats = [s(220, 0, 6), s(240, 0, 8), s(215, 0, 12), s(300, 0, 6), s(301, 0, 6)];
        let at = |level| snapshot(Some(&t), &stat_lines_for(&t, &names(), &stats, true, Viewer { level }));
        assert_eq!(
            at(Some(91)),
            [
                "+136% Enhanced Defense (Based on Character Level)",
                "+68 to Strength (Based on Character Level)",
                "91% Better Chance of Getting Magic Items (Based on Character Level)",
                "?no_param 6 (ByLevel)",
                "?other_base 6 (ByLevel)",
            ]
        );
        assert_eq!(at(Some(90))[1..3], ["+67 to Strength (Based on Character Level)", "90% Better Chance of Getting Magic Items (Based on Character Level)"]);
        assert_eq!(at(Some(1))[1], "+0 to Strength (Based on Character Level)", "HYPOTHESIS: a result of 0 keeps its line");
        assert_eq!(at(None)[1], "?item_strength_perlevel 6 (ByLevel)", "no level: unknown");
        assert_eq!(snapshot(Some(&t), &stat_lines(&t, &names(), &stats, true))[1], "?item_strength_perlevel 6 (ByLevel)");
        // the hover path passes the viewer on; a table without `op base` words no by-level row
        let source = StatSource::Lists { stats: stats[..2].to_vec(), complete: true };
        assert_eq!(
            snapshot(Some(&t), &property_lines_for(Some(&t), &names(), &source, Viewer { level: Some(91) })),
            ["+68 to Strength (Based on Character Level)", "91% Better Chance of Getting Magic Items (Based on Character Level)"]
        );
        let old = text();
        assert_eq!(snapshot(Some(&old), &stat_lines_for(&old, &names(), &[s(216, 0, 8)], true, Viewer { level: Some(91) })), ["?item_hp_perlevel 8 (ByLevel)"]);
    }

    /// items, installed check: every `op` 2..5 row of the installed
    /// itemstatcost.txt has `op base` `level` and an `op param`, and the installed wording of the retail
    /// reference's two lines (Enigma at level 91, module note) is exact.
    #[test]
    fn installed_by_level_rows_match_the_retail_reference() {
        use crate::assets::Files;
        let reader = crate::assets::GameReader::new().expect("the installed game files");
        let text = StatText::load(|path| reader.read(path)).unwrap();
        let by_level: Vec<&StatTextRow> = text.rows.values().filter(|r| matches!(r.op, Some(2..=5))).collect();
        assert!(!by_level.is_empty());
        for r in &by_level {
            assert_eq!((r.op_base.as_deref(), r.op_param.is_some()), (Some("level"), true), "{}", r.stat);
        }
        eprintln!("item_stat_lines by-level: {} installed rows, descfuncs {:?}", by_level.len(),
            by_level.iter().map(|r| r.func).collect::<std::collections::BTreeSet<_>>());
        let id = |stat: &str| *text.rows.iter().find(|(_, r)| r.stat == stat).unwrap_or_else(|| panic!("{stat}")).0;
        let stats = [s(id("item_strength_perlevel"), 0, 6), s(id("item_find_magic_perlevel"), 0, 8)];
        let lines = stat_lines_for(&text, &SkillNames::default(), &stats, true, Viewer { level: Some(91) });
        assert_eq!(
            snapshot(Some(&text), &lines),
            ["+68 to Strength (Based on Character Level)", "91% Better Chance of Getting Magic Items (Based on Character Level)"]
        );
    }

    #[test]
    fn group_keys_follow_the_displayed_sign_and_check_every_signed_member() {
        let ids = [39, 41, 43, 45];
        let lines = |bank: &StatText, value| {
            stat_lines(bank, &names(), &ids.map(|id| s(id, 0, value)), true)
        };
        let unknown = |bank: &StatText, value, why| {
            let got = lines(bank, value);
            assert_eq!(got.len(), ids.len(), "{got:?}");
            for id in ids {
                assert!(got.contains(&StatLine::Unknown { id, param: 0, value, why }), "{got:?}");
            }
        };
        let grouped = |bank: &StatText, value, label: &str| {
            assert_eq!(lines(bank, value), [StatLine::Text { ids: ids.to_vec(), text: label.into() }]);
        };
        grouped(&text(), -15, "All Resistances -15");
        let parsed = StatText::parse(&ISC.replacen("AllRes\tAllRes", "AllRes\t", 1), &strings()).unwrap();
        grouped(&parsed, 15, "All Resistances +15");
        unknown(&parsed, -15, Why::Template);
        for id in [39, 45] {
            let mut bank = text();
            let row = bank.rows.get_mut(&id).unwrap();
            row.group_neg_key.clear();
            row.group_neg = None;
            grouped(&bank, 15, "All Resistances +15");
            unknown(&bank, -15, Why::Template);
            for member in ids {
                bank.rows.get_mut(&member).unwrap().group_func = Some(29);
            }
            grouped(&bank, 15, "All Resistances +15");

            let mut bank = text();
            let row = bank.rows.get_mut(&id).unwrap();
            row.group_pos_key.clear();
            row.group_pos = None;
            unknown(&bank, -15, Why::NegativeWording);
            unknown(&bank, 15, Why::Template);
            for member in ids {
                let row = bank.rows.get_mut(&member).unwrap();
                row.group_func = Some(29);
                row.group_neg_key = "Penalty".into();
                row.group_neg = Some("Penalty %d".into());
            }
            grouped(&bank, -15, "Penalty 15");
        }
        let mut bank = text();
        bank.rows.get_mut(&45).unwrap().group_func = Some(29);
        unknown(&bank, 15, Why::Template);
        let mut bank = text();
        bank.rows.get_mut(&45).unwrap().group_str2_key = "suffix".into();
        unknown(&bank, 15, Why::Template);
    }

    #[test]
    fn group_lines_need_every_member_with_one_value() {
        assert_eq!(snap(&[s(39, 0, 15), s(41, 0, 15), s(43, 0, 15), s(45, 0, 15), s(40, 0, 5)], true), ["+5% to Maximum Fire Resist", "All Resistances +15"]);
        assert_eq!(
            snap(&[s(39, 0, 15), s(41, 0, 15), s(43, 0, 15), s(45, 0, 10)], true),
            ["Cold Resist +15%", "Lightning Resist +15%", "Fire Resist +15%", "Poison Resist +10%"]
        );
        assert_eq!(snap(&[s(0, 0, 5), s(1, 0, 5), s(2, 0, 5), s(3, 0, 5)], true), ["+5 to all Attributes"]);
        assert_eq!(snap(&[s(0, 0, 5), s(2, 0, 5), s(3, 0, 5)], true), ["+5 to Strength", "+5 to Dexterity", "+5 to Vitality"]);
    }

    #[test]
    fn incomplete_lists_keep_their_prefix_and_unknown_partners() {
        assert_eq!(
            snap(&[s(7, 0, 20), s(39, 0, 30), s(17, 0, 50)], false),
            ["?item_maxdamage_percent 50 (ListIncomplete)", "+20 to Life", "?fireresist 30 (ListIncomplete)", "?incomplete"]
        );
        assert_eq!(snap(&[], false), ["?incomplete"]);
    }

    /// Retail 08 (item-tooltips 1212): Bloodletter's single skills, written in ascending param order, read Whirlwind,
    /// Axe Mastery, Blade Mastery.
    #[test]
    fn one_stats_params_run_in_descending_order() {
        assert_eq!(
            snap(&[s(107, 54, 2), s(107, 98, 1)], true),
            ["?item_singleskill[98] 1 (NoName)", "+2 to Teleport (Sorceress Only)"],
            "the higher param first"
        );
    }

    #[test]
    fn skill_lines_use_the_installed_names_and_param_packing() {
        let charged = s(204, (36 << 6) | 3, (20 << 8) | 17);
        assert_eq!(
            snap(&[s(83, 1, 2), s(188, 8, 3), s(188, 9, 1), s(107, 54, 2), s(97, 54, 1), s(151, 98, 8), s(198, (54 << 6) | 7, 10), charged], true),
            [
                "10% Chance to cast level 7 Teleport on striking",
                "Level 8 Might Aura When Equipped",
                "+1 to Lightning Skills",
                "+3 to Fire Skills",
                "+2 to Sorceress Skill Levels",
                "+1 to Teleport",
                "+2 to Teleport (Sorceress Only)",
                "Level 3 Fire Bolt (17/20 Charges)",
            ]
        );
        assert_eq!(
            snap(&[s(107, 98, 1), s(97, 99, 1), s(188, 10, 1), s(83, 3, 1)], true),
            ["?item_addskill_tab[10] 1 (NoName)", "?item_addclassskills[3] 1 (NoName)", "?item_nonclassskill[99] 1 (NoName)", "?item_singleskill[98] 1 (NoName)"],
            "no class-only string for a class not installed, no skill name, no tab 3 string, no Druid templates"
        );
    }

    #[test]
    fn untraced_rules_stay_unknown() {
        assert_eq!(
            snap(&[s(17, 0, 50), s(18, 0, 50), s(57, 0, 256), s(74, 1, 5), s(126, 1, 1), s(216, 0, 8), s(270, 0, 9), s(113, 0, 1), s(300, 0, 4)], true),
            [
                "?item_elemskill[1] 1 (ParamNotWorded)",
                "?item_mindamage_percent 50 (DamagePair)",
                "?item_maxdamage_percent 50 (DamagePair)",
                "?poisonmindam 256 (Poison)",
                "?item_hp_perlevel 8 (ByLevel)",
                "?item_hp_bytime 9 (ByTime)",
                "?hpregen[1] 5 (ParamNotWorded)",
                "?item_stupidity 1 (Func(12))",
                "?stat 300 4 (NoRow)",
            ]
        );
        assert_eq!(snap(&[s(17, 0, 30)], true), ["+30% Enhanced Maximum Damage"], "a pair member alone keeps its own line");
    }

    #[test]
    fn tooltip_lines_colour_worded_and_unknown_values() {
        let t = text();
        let lines = stat_lines(&t, &names(), &[s(39, 0, 30), s(57, 0, 1)], false);
        let shown: Vec<(String, Tint)> = tooltip_lines(Some(&t), &lines).iter().map(|l| (l.text.to_string(), l.tint)).collect();
        assert_eq!(
            shown,
            [("poisonmindam 1".to_string(), Tint::Red), ("fireresist 30".to_string(), Tint::Red), ("...".to_string(), Tint::Red)],
            "in an incomplete list the group member is unknown too"
        );
        let lines = stat_lines(&t, &names(), &[s(39, 0, 30)], true);
        assert_eq!(tooltip_lines(Some(&t), &lines).iter().map(|l| (l.text.to_string(), l.tint)).collect::<Vec<_>>(), [("Fire Resist +30%".to_string(), Tint::Magic)]);
    }

    #[test]
    fn hover_sources_of_unknown_values_stay_apart() {
        let t = text();
        let n = names();
        let lists = |stats: Vec<StatValue>, complete| StatSource::Lists { stats, complete };
        let shown = |text: Option<&StatText>, source: &StatSource| snapshot(text, &property_lines(text, &n, source));
        assert_eq!(shown(Some(&t), &lists(vec![s(39, 0, 30), s(126, 1, 1)], true)), ["?item_elemskill[1] 1 (ParamNotWorded)", "Fire Resist +30%"], "wording");
        assert_eq!(shown(None, &lists(vec![s(39, 0, 30), s(39, 0, 5), s(7, 0, 0)], true)), ["?stat 39 35 (NoTables)"], "no tables: values kept");
        assert_eq!(shown(None, &lists(vec![s(7, 0, 20)], false)), ["?stat 7 20 (NoTables)", "?incomplete"]);
        assert_eq!(shown(Some(&t), &lists(vec![s(7, 0, 20)], false)), ["+20 to Life", "?incomplete"], "decoding stopped");
        assert_eq!(shown(Some(&t), &StatSource::NotDecoded), ["?not decoded"]);
        assert_eq!(shown(None, &StatSource::NotDecoded), ["?not decoded"]);
        assert!(shown(Some(&t), &lists(Vec::new(), true)).is_empty(), "no modifiers");
        assert!(shown(None, &lists(Vec::new(), true)).is_empty(), "no modifiers needs no table");
        let drawn: Vec<(String, Tint)> =
            tooltip_lines(None, &property_lines(None, &n, &lists(vec![s(39, 0, 30)], false))).iter().map(|l| (l.text.to_string(), l.tint)).collect();
        assert_eq!(drawn, [("stat 39 30".to_string(), Tint::Red), ("...".to_string(), Tint::Red)]);
        assert_eq!(tooltip_lines(Some(&t), &[StatLine::NotDecoded])[0].text, "?");
    }

    #[test]
    fn missing_columns_are_refused() {
        let no_op = ISC.lines().next().unwrap().replace("\top\t", "\tx\t");
        assert!(StatText::parse(&no_op, &strings()).unwrap_err().contains("`op`"));
        assert_eq!(text().get(36).map(|r| (r.func, r.priority)), Some((Some(29), 22)));
        assert_eq!(names().skill(98), Some(&SkillName { name: Some("Might".into()), class: None }), "pal is not in the authored playerclass");
        assert_eq!(names().class(2), Some(&ClassStrings::default()), "Druid after the Expansion marker");
    }

    #[test]
    fn per_level_elemskill_repair_and_tab_class_only() {
        let mut isc = ISC.to_string();
        isc.push_str("item_howl\t112\t\t\t\t10\t5\t\tHowl\tHowl\t\t\t\t\t\t\t\n");
        isc.push_str("item_replenish_durability\t252\t\t\t\t1\t11\t\tRepair\tRepair\t\t\t\t\t\t\t\n");
        let mut strs = strings();
        strs.insert("Howl".into(), "Hit Causes Monster to Flee %d%%".into());
        strs.insert("Repair".into(), "Repairs %d durability per second".into());
        strs.insert("ModStre9u".into(), "Repairs %d durability in %d seconds".into());
        strs.insert("strModFireDamageRange".into(), "Adds %d-%d Fire Damage".into());
        let t = StatText::parse(&isc, &strs).unwrap();
        let n = names();
        // Level 99 Shako hp_perlevel (12 * 99 >> 3 = 148), Magefist item_elemskill Fire (param 1) + Fire Damage 1-6,
        // Sorceress Fire tab (param 8) with (Sorceress Only), Sandstorm Trek 2-arg ModStre9u repair (100 / 5 = 20 s),
        // item_howl (64 * 100 / 128 = 50%), item_stupidity (1 -> plain, 3 -> +3).
        let src = StatSource::Lists {
            stats: vec![
                s(216, 0, 12),
                s(126, 1, 1),
                s(48, 0, 1),
                s(49, 0, 6),
                s(188, 8, 1),
                s(252, 0, 5),
                s(112, 0, 64),
                s(113, 0, 3),
            ],
            complete: true,
        };
        let got = snapshot(Some(&t), &property_lines_with_level(Some(&t), &n, &src, Some(99)));
        assert_eq!(
            got,
            [
                "+1 to Fire Skills",
                "+1 to Fire Skills (Sorceress Only)",
                "+148 to Life (Based on Character Level)",
                "Hit Causes Monster to Flee 50%",
                "Repairs 1 durability in 20 seconds",
                "Adds 1-6 Fire Damage",
                "Hit Blinds Target +3",
            ]
        );
        // Single-placeholder ModStre9u fallback still works
        strs.insert("ModStre9u".into(), "Repairs 1 durability in %d seconds".into());
        let t1 = StatText::parse(&isc, &strs).unwrap();
        let got1 = snapshot(Some(&t1), &property_lines_with_level(Some(&t1), &n, &StatSource::Lists { stats: vec![s(252, 0, 5), s(113, 0, 1)], complete: true }, Some(99)));
        assert_eq!(got1, ["Repairs 1 durability in 20 seconds", "Hit Blinds Target"]);
    }

    #[test]
    fn physical_damage_only_groups_matching_complete_ranges() {
        let mut t = text();
        t.socket_damage.insert("strModMinDamageRange", "Adds %d-%d damage".into());
        let lines = |max, complete| {
            let source = StatSource::Lists { stats: vec![s(21, 0, 3), s(22, 0, 3), s(23, 0, 3), s(24, 0, max)], complete };
            property_lines_with_level(Some(&t), &names(), &source, None)
        };
        assert_eq!(lines(3, true), [StatLine::Text { ids: vec![21, 22, 23, 24], text: "Adds 3-3 damage".into() }]);
        let distinct = snapshot(Some(&t), &lines(5, true));
        assert_eq!(distinct.len(), 2);
        assert!(distinct.iter().any(|s| s == "Adds 3-3 damage"));
        assert!(distinct.iter().any(|s| s == "Adds 3-5 damage"));
        assert!(!lines(3, false).iter().any(|l| matches!(l, StatLine::Text { .. })));
    }

    #[test]
    fn installed_runeword_property_lines() {
        use crate::assets::{Files, GameReader};
        let reader = GameReader::new().expect("installed files");
        let text = StatText::load(|p| reader.read(p)).unwrap();
        let names = SkillNames::load(|p| reader.read(p)).unwrap();
        let lines = |stats| {
            let source = StatSource::Lists { stats, complete: true };
            property_lines_with_level(Some(&text), &names, &source, Some(65))
        };
        let show = |stats| snapshot(Some(&text), &lines(stats));
        assert_eq!(show(vec![s(201, 22450, 1)]), ["1% Chance to cast level 50 Delirium when struck"]);
        assert_eq!(show(vec![s(155, 1, 10)]), ["10% Reanimate as Returned"]);
        assert!(matches!(lines(vec![s(155, u32::MAX, 10)]).as_slice(), [StatLine::Unknown { why: Why::NoName, .. }]));
        assert_eq!(show(vec![s(21, 0, 3), s(22, 0, 3), s(23, 0, 3), s(24, 0, 3)]), ["Adds 3-3 damage"]);
    }

    #[test]
    fn installed_special_descfunc_templates() {
        use crate::assets::{Files, GameReader};
        let reader = GameReader::new().expect("the installed game files");
        let text = StatText::load(|p| reader.read(p)).expect("installed itemstatcost/item-modifiers");
        let names = SkillNames::load(|p| reader.read(p)).expect("installed skills");
        // Audit all key special stats against the real installed D2R tables:
        // 81=knockback, 112=howl (df5), 113=stupidity (df12), 134=freeze (df12), 150=slow, 152=indestructible,
        // 195=skillonattack (df15), 198=skillonhit (df15), 201=skillongethit (df15), 204=charged_skill (df24),
        // 252=replenish_durability (df11), 253=replenish_quantity.
        let sample = [
            s(81, 0, 1),
            s(112, 0, 64),
            s(113, 0, 1),
            s(134, 0, 3),
            s(150, 0, 25),
            s(152, 0, 1),
            s(195, (36 << 6) | 5, 10),
            s(198, (36 << 6) | 10, 25),
            s(201, (54 << 6) | 3, 5),
            s(204, (54 << 6) | 1, (25 << 8) | 20),
            s(252, 0, 5),
            s(253, 0, 5),
        ];
        for st in sample {
            let row = text.get(st.id).unwrap_or_else(|| panic!("missing row {}", st.id));
            let out = snapshot(Some(&text), &property_lines_with_level(Some(&text), &names, &StatSource::Lists { stats: vec![st], complete: true }, Some(99)));
            println!("stat {} ({}, df={:?}, pos={:?}): {:?}", st.id, row.stat, row.func, row.pos, out);
            assert_eq!(out.len(), 1, "stat {} ({}): {out:?}", st.id, row.stat);
            assert!(!out[0].starts_with('?'), "stat {} ({}) fell back to unknown: {out:?}", st.id, row.stat);
            assert!(!out[0].contains("%d") && !out[0].contains("%s") && !out[0].contains("%+d"), "raw placeholder in stat {} ({}): {out:?}", st.id, row.stat);
        }
        // Also verify Sandstorm Trek repair_in_seconds text explicitly
        let trek = snapshot(Some(&text), &property_lines_with_level(Some(&text), &names, &StatSource::Lists { stats: vec![s(252, 0, 5)], complete: true }, Some(99)));
        assert_eq!(trek, ["Repairs 1 durability in 20 seconds"]);
    }

    #[test]
    fn op_base_scales_by_viewer_attributes_and_descfunc_5_plain_template_keeps_percent() {
        const TABLE: &str = "Stat\t*ID\tSave Param Bits\top\top param\top base\tdescpriority\tdescfunc\tdescval\tdescstrpos\tdescstrneg\tdescstr2\tdgrp\tdgrpfunc\tdgrpstrpos\tdgrpstrneg\tdgrpstr2
strength\t0\t\t\t\t\t67\t1\t1\tStrLabel\tStrLabel\t\t\t\t\t\t
dexterity\t2\t\t\t\t\t65\t1\t1\tDexLabel\tDexLabel\t\t\t\t\t\t
custom_pool\t350\t\t\t\t\t50\t3\t2\tPoolLabel\tPoolLabel\t\t\t\t\t\t
ar_per_dex\t351\t\t2\t8\tdexterity\t60\t2\t2\tDexBonus\tDexBonus\tPerDex\t\t\t\t\t
dmg_per_str\t352\t\t2\t8\tstrength\t59\t2\t2\tStrBonus\tStrBonus\tPerStr\t\t\t\t\t
bonus_per_pool\t353\t\t2\t8\tcustom_pool\t58\t2\t2\tPoolBonus\tPoolBonus\t\t\t\t\t\t
item_howl\t112\t\t\t\t\t10\t5\t2\tPlainFlee\tPlainFlee\t\t\t\t\t\t
";
        let strs: HashMap<String, String> = [
            ("StrLabel", "to Strength"),
            ("DexLabel", "to Dexterity"),
            ("PoolLabel", "Pool"),
            ("DexBonus", "Attack Rating Bonus"),
            ("PerDex", "(Based on Dexterity)"),
            ("StrBonus", "Damage Bonus"),
            ("PerStr", "(Based on Strength)"),
            ("PoolBonus", "Pool Scaling"),
            ("PlainFlee", "Hit Causes Monster to Flee"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let text = StatText::parse(TABLE, &strs).unwrap();
        assert_eq!(text.stat_id_by_name("dexterity"), Some(2));
        assert_eq!(text.stat_id_by_name("custom_pool"), Some(350));

        let attrs = BTreeMap::from([(0, 512), (2, 768), (350, 256)]);
        let viewer = StatViewer::with_attributes(Some(50), &attrs);
        let src = StatSource::Lists {
            stats: vec![s(351, 0, 10), s(352, 0, 12), s(353, 0, 15), s(112, 0, 64)],
            complete: true,
        };
        assert_eq!(
            snapshot(Some(&text), &property_lines_with_viewer(Some(&text), &SkillNames::default(), &src, viewer)),
            [
                "Attack Rating Bonus 30%",
                "Damage Bonus 24%",
                "Pool Scaling 15%",
                "Hit Causes Monster to Flee 50%",
            ]
        );
        let level_only = StatViewer::from_level(Some(50));
        assert_eq!(
            snapshot(Some(&text), &stat_lines_with_viewer(&text, &SkillNames::default(), &[s(351, 0, 10)], true, level_only)),
            ["?ar_per_dex 10 (ByLevel)"]
        );
        assert_eq!(
            snapshot(Some(&text), &stat_lines_with_viewer(&text, &SkillNames::default(), &[s(112, 0, i64::MAX)], true, level_only)),
            [format!("?item_howl {} (Range)", i64::MAX)]
        );
    }

    #[test]
    fn format_stat_line_supports_scalar_descfuncs_and_filters_invalid_rows() {
        const TABLE: &str = "Stat\t*ID\tSave Param Bits\top\top param\top base\tdescpriority\tdescfunc\tdescval\tdescstrpos\tdescstrneg\tdescstr2\tdgrp\tdgrpfunc\tdgrpstrpos\tdgrpstrneg\tdgrpstr2
df1_before\t1\t\t\t\t\t10\t1\t1\tToStr\tToStr\t\t\t\t\t\t
df1_zero\t2\t\t\t\t\t10\t1\t0\tNoVal\tNoVal\t\t\t\t\t\t
df2_after\t3\t\t\t\t\t10\t2\t2\tPctAfter\tPctAfter\t\t\t\t\t\t
df3_plain\t4\t\t\t\t\t10\t3\t2\tPlainAfter\tPlainAfter\t\t\t\t\t\t
df4_signed_pct\t5\t\t\t\t\t10\t4\t1\tSignedPct\tSignedPct\t\t\t\t\t\t
df5_plain\t6\t\t\t\t\t10\t5\t2\tFleePlain\tFleePlain\t\t\t\t\t\t
df5_fmt\t7\t\t\t\t\t10\t5\t2\tFleeFmt\tFleeFmt\t\t\t\t\t\t
df12_blind\t8\t\t\t\t\t10\t12\t2\tBlind\tBlind\t\t\t\t\t\t
df19_fmt\t9\t\t\t\t\t10\t19\t\tFcrFmt\tFcrFmt\t\t\t\t\t\t
df20_neg_pct\t10\t\t\t\t\t10\t20\t1\tPierce\tPierce\t\t\t\t\t\t
df21_neg_flat\t11\t\t\t\t\t10\t21\t1\tDefDrop\tDefDrop\t\t\t\t\t\t
df29_abs\t12\t\t\t\t\t10\t29\t\tDrPos\tDrNeg\t\t\t\t\t\t
missing_key\t13\t\t\t\t\t10\t19\t\tAbsent\tAbsent\t\t\t\t\t\t
op_scaled\t14\t\t2\t3\tlevel\t10\t19\t\tFcrFmt\tFcrFmt\t\t\t\t\t\t
op_bytime\t15\t\t6\t\t\t10\t19\t\tFcrFmt\tFcrFmt\t\t\t\t\t\t
param_classic\t16\t3\t\t\t\t10\t1\t1\tToStr\tToStr\t\t\t\t\t\t
lit_pct\t17\t\t\t\t\t10\t1\t1\tLitPct\tLitPct\t\t\t\t\t\t
dbl_pct\t18\t\t\t\t\t10\t5\t2\tDblPct\tDblPct\t\t\t\t\t\t
lit_pct_df12\t19\t\t\t\t\t10\t12\t2\tLitPct\tLitPct\t\t\t\t\t\t
";
        let strs: HashMap<String, String> = [
            ("ToStr", "to Strength"),
            ("NoVal", "Cannot Be Frozen"),
            ("PctAfter", "Enhanced Chance"),
            ("PlainAfter", "Damage Reduced by"),
            ("SignedPct", "Faster Cast Rate"),
            ("FleePlain", "Hit Causes Monster to Flee"),
            ("FleeFmt", "Hit Causes Monster to Flee %d%%"),
            ("Blind", "Hit Blinds Target"),
            ("FcrFmt", "%+d%% Faster Cast Rate"),
            ("Pierce", "to Enemy Fire Resistance"),
            ("DefDrop", "to Monster Defense Per Hit"),
            ("DrPos", "Damage Reduced by %d%%"),
            ("DrNeg", "Damage Increased by %d%%"),
            ("LitPct", "Damage (10% cap)"),
            ("DblPct", "100%% Chance to Flee"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let text = StatText::parse(TABLE, &strs).unwrap();

        assert_eq!(text.format_stat_line(1, 15).as_deref(), Some("+15 to Strength"));
        assert_eq!(text.format_stat_line(1, -4).as_deref(), Some("-4 to Strength"));
        assert_eq!(text.format_stat_line(2, 1).as_deref(), Some("Cannot Be Frozen"));
        assert_eq!(text.format_stat_line(3, 25).as_deref(), Some("Enhanced Chance 25%"));
        assert_eq!(text.format_stat_line(4, 12).as_deref(), Some("Damage Reduced by 12"));
        assert_eq!(text.format_stat_line(5, 20).as_deref(), Some("+20% Faster Cast Rate"));
        assert_eq!(text.format_stat_line(6, 64).as_deref(), Some("Hit Causes Monster to Flee 50%"));
        assert_eq!(text.format_stat_line(7, 64).as_deref(), Some("Hit Causes Monster to Flee 50%"));
        assert_eq!(text.format_stat_line(8, 1).as_deref(), Some("Hit Blinds Target"));
        assert_eq!(text.format_stat_line(8, 3).as_deref(), Some("Hit Blinds Target +3"));
        assert_eq!(text.format_stat_line(9, 30).as_deref(), Some("+30% Faster Cast Rate"));
        assert_eq!(text.format_stat_line(10, 15).as_deref(), Some("-15% to Enemy Fire Resistance"));
        assert_eq!(text.format_stat_line(11, 50).as_deref(), Some("-50 to Monster Defense Per Hit"));
        assert_eq!(text.format_stat_line(12, 10).as_deref(), Some("Damage Reduced by 10%"));
        assert_eq!(text.format_stat_line(12, -10).as_deref(), Some("Damage Increased by 10%"));
        assert_eq!(text.format_stat_line(17, 5).as_deref(), Some("+5 Damage (10% cap)"));
        assert_eq!(text.format_stat_line(18, 64).as_deref(), Some("100%% Chance to Flee 50%"));
        assert_eq!(text.format_stat_line(19, 2).as_deref(), Some("Damage (10% cap) +2"));
        assert_eq!(text.format_stat_line(1, 0), None);
        assert_eq!(text.format_stat_line(13, 5), None);
        assert_eq!(text.format_stat_line(14, 8), None);
        assert_eq!(text.format_stat_line(15, 8), None);
        assert_eq!(text.format_stat_line(16, 5), None);
        assert_eq!(text.format_stat_line(999, 5), None);
        assert_eq!(
            snapshot(Some(&text), &stat_lines(&text, &SkillNames::default(), &[s(16, 1, 5)], true)),
            ["?param_classic[1] 5 (ParamNotWorded)"]
        );
    }
}
