//! Instance names and descriptor lines from the `0xAC` unique section: the champion name, the
//! random unique name, the fixed boss and Blood Raven names, and the descriptor line under the name.
//!
//! SOURCE, public reconstructions of the 1.14d client:
//! - Redivivus `D2Client/Unit/MonUnique.cpp` `MONUNIQUE_ApplyModifierEffects`: nothing runs when the unit's modifier
//!   list is empty; every handler gets `bApply` = monster type bit 0x08 (the wire `unique` flag). The handlers run for
//!   the base modifiers 1..=4, then for each of the 9 list slots. `DefineSuperMonster` is the handler of modifiers
//!   1 (`rndname`), 12 (`bloodraven`), 16 (`champion`) and 36..=39 (`ghostly`, `fanatic`, `possessed`, `berserk`), so
//!   the name comes from the last such modifier in the list, else from 1 ([`name_modifier`]).
//! - `DefineSuperMonster` (nothing when `bApply` is clear):
//!   - type bit 0x02 (wire `superunique`): the superuniques.txt row's `Name` (string 0x1506 when the row has none; no
//!     row: the name is not changed). The catalog's [`super::SuperUniqueEntry`] holds that row; [`InstanceName`]
//!     only says that this branch is taken.
//!   - type bit 0x04 (wire `champion`), checked before the unique branch: `strChampionFormatXp` with (title, class
//!     `NameStr`). The title pairs (16 `Champion`, 36 `champghostlyX`, 37 `champfanaticX`, 38 `champpossessedX`);
//!     any other modifier takes the fifth entry, `champberserkX`.
//!   - otherwise the seed is (low = `name_seed`, high = 666). Modifier 12 gives `Bloodraven`. Classes 156, 211, 242,
//!     243, 256, 333, 544 and 704..=709 get a fixed name (the monstats `Id`s in [`BOSS_NAMES`]). Every other unit
//!     rolls a suffix, then a prefix, and formats `Monster1Format` (prefix, suffix); then a roll modulo 100 below 50
//!     rolls an appellation, a suffix and a prefix again and formats `Monster2Format` (prefix, suffix,
//!     appellation).
//! - Redivivus `D2Common/DataTbls/MonsterTbls.cpp`: uniqueprefix / uniquesuffix / uniqueappellation are compiled
//!   from their `Name` column (string key -> id); the roll is over the table's row count; a row without a string, or
//!   an empty table, gives the default (empty) string. `RANDOM_RandomNumberSelector` and D2MOO `D2Seed.h`
//!   `SEED_RollLimitedRandomNumber` / `SEED_RollRandomNumber`: [`NameSeed`].
//! - Redivivus `D2Client/Unit/Monster.cpp` `MONSTER_BuildUniqueName`, called by `UI/ui.cpp` `UI_GetUniqueMonsterName`
//!   only for a unit with the unique or the minion bit, with a 0x100 buffer and the type word: a minion gets
//!   "<type><space>Minion" (`space` = string 0xf9b) or "Minion"; any other unit the type word, then the string of
//!   each listed modifier that has one ([`DESCRIPTOR_STRINGS`]), separated by one space, while the text stays under
//!   255 UTF-16 units. Classes 704..=709 list no modifier.
//! - D2MOO `Monsters.cpp` `MONSTERS_IsDemon` / `MONSTERS_IsUndead` and `MonsterTbls.cpp`: monstats `demon`, and
//!   `lUndead` or `hUndead` (bit fields, any non-zero cell). The type word is `DemonID` for a demon, else
//!   `UndeadDescriptX` for an undead (the caller's order, HYPOTHESIS: read from the call site, not a table).
//! - Installed strings (bestiaryreuse title3 / title4 probes): every classic string id used here is the
//!   installed `id` of exactly one entry, with the same meaning (enUS "%0 %1", "Champion", "Berserker", " ",
//!   "Minion", "Undead", "Demon", ...). The fixed strings are looked up by that id. The affix keys are looked up by
//!   key, [`TITLE_STRING_FILES`] first: every installed key is in `item-nameaffixes.json`, none has a second value
//!   in a searched file (`chinese-overlay.json` has another `KillerUM` and is not searched, as for class names).
//!
//! HYPOTHESIS / UNRESOLVED / not applied, kept explicit:
//! - HYPOTHESIS: D2R builds these texts like the 1.14d client, over the installed tables and string ids.
//! - UNRESOLVED: grammar markup. Other languages carry gender / case markers (deDE `a0n1:%0 %1`, `[ms]...`,
//!   `Champion -`). How D2R resolves them is not read, so a name or descriptor whose strings carry a marker is
//!   [`InstanceName::Unresolved`] / no line, never the raw text.
//! - Not applied: the classic descriptor's 480-pixel width budget (font 6, `DRAW_text0`); HD text has no classic
//!   width. The text colour (unique gold, champion blue) is the caller's rank.
//! - Not built: a plain unit's monstats `DescStr` line (not wire data).

use std::collections::{HashMap, HashSet};

use super::{MonsterCatalog, MonsterClassId, Tsv};

pub const UNIQUE_PREFIX: &str = "data/global/excel/uniqueprefix.txt";
pub const UNIQUE_SUFFIX: &str = "data/global/excel/uniquesuffix.txt";
pub const UNIQUE_APPELLATION: &str = "data/global/excel/uniqueappellation.txt";
/// String files searched for title strings in addition to [`super::STRING_FILES`] (affix keys: these first).
pub const TITLE_STRING_FILES: [&str; 2] = ["data/local/lng/strings/item-nameaffixes.json", "data/local/lng/strings/keybinds.json"];

/// Classic string ids the client uses by number (installed `id`, module notes).
pub mod sid {
    pub const MONSTER1_FORMAT: u32 = 1721;
    pub const MONSTER2_FORMAT: u32 = 1722;
    pub const CHAMPION_FORMAT: u32 = 11072;
    pub const CHAMPION: u32 = 3220;
    pub const GHOSTLY: u32 = 11084;
    pub const FANATIC: u32 = 11085;
    pub const POSSESSED: u32 = 11086;
    pub const BERSERK: u32 = 11087;
    pub const BLOODRAVEN: u32 = 3111;
    pub const SPACE: u32 = 3995;
    pub const MINION: u32 = 3221;
    pub const UNDEAD: u32 = 10077;
    pub const DEMON: u32 = 10078;
    pub const ANDARIEL: u32 = 3021;
    pub const DURIEL: u32 = 3054;
    pub const DIABLO: u32 = 3060;
    pub const BAAL: u32 = 3061;
    pub const MEPHISTO: u32 = 3062;
    pub const IZUAL: u32 = 1014;
    pub const LILITH: u32 = 11154;
}

/// monumod ids the name builder reads.
pub mod umod {
    pub const RNDNAME: u8 = 1;
    pub const BLOODRAVEN: u8 = 12;
    pub const CHAMPION: u8 = 16;
    pub const GHOSTLY: u8 = 36;
    pub const FANATIC: u8 = 37;
    pub const POSSESSED: u8 = 38;
    pub const BERSERK: u8 = 39;
}

/// Modifiers whose handler is `DefineSuperMonster`.
const NAME_MODIFIERS: [u8; 7] = [umod::RNDNAME, umod::BLOODRAVEN, umod::CHAMPION, umod::GHOSTLY, umod::FANATIC, umod::POSSESSED, umod::BERSERK];
/// `gaChampionModifierTitles`: four searched pairs, the fifth taken when none matches.
const CHAMPION_TITLES: [(u8, u32); 5] =
    [(umod::CHAMPION, sid::CHAMPION), (umod::GHOSTLY, sid::GHOSTLY), (umod::FANATIC, sid::FANATIC), (umod::POSSESSED, sid::POSSESSED), (umod::BERSERK, sid::BERSERK)];
/// Descriptor word of each modifier (`MONSTER_BuildUniqueName` table, 44 entries; 0 = none).
pub const DESCRIPTOR_STRINGS: [u32; 44] = [
    0, 0, 0, 0, 0, 3205, 3206, 3207, 3208, 3209, 0, 0, 0, 0, 0, 0, 0, 3211, 3210, 0, 0, 0, 0, 0, 3217, 3212, 3214, 3213, 3215, 3216, 3218, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0,
];
/// Classes with a fixed unique name, by monstats `Id` (classic class ids 156, 211, 242, 243, 333, 256, 544, 570, 704..=709;
/// the installed `*hcIdx` of each `Id` is the same).
pub const BOSS_NAMES: [(&str, u32); 14] = [
    ("andariel", sid::ANDARIEL),
    ("duriel", sid::DURIEL),
    ("mephisto", sid::MEPHISTO),
    ("diablo", sid::DIABLO),
    ("diabloclone", sid::DIABLO),
    ("izual", sid::IZUAL),
    ("baalcrab", sid::BAAL),
    ("baalclone", sid::BAAL),
    ("ubermephisto", sid::MEPHISTO),
    ("uberdiablo", sid::DIABLO),
    ("uberizual", sid::IZUAL),
    ("uberandariel", sid::LILITH),
    ("uberduriel", sid::DURIEL),
    ("uberbaal", sid::BAAL),
];
/// Classes 704..=709, whose descriptor lists no modifier.
pub const NO_MODIFIER_WORDS: [&str; 6] = ["ubermephisto", "uberdiablo", "uberizual", "uberandariel", "uberduriel", "uberbaal"];
/// `MONSTER_BuildUniqueName` buffer size (the caller's 0x100).
pub const DESCRIPTOR_BUFFER: usize = 0x100;

/// Every classic string id this module reads.
pub(super) const WANTED_IDS: [u32; 34] = [
    sid::MONSTER1_FORMAT,
    sid::MONSTER2_FORMAT,
    sid::CHAMPION_FORMAT,
    sid::CHAMPION,
    sid::GHOSTLY,
    sid::FANATIC,
    sid::POSSESSED,
    sid::BERSERK,
    sid::BLOODRAVEN,
    sid::SPACE,
    sid::MINION,
    sid::UNDEAD,
    sid::DEMON,
    sid::ANDARIEL,
    sid::DURIEL,
    sid::DIABLO,
    sid::BAAL,
    sid::MEPHISTO,
    sid::IZUAL,
    sid::LILITH,
    3205,
    3206,
    3207,
    3208,
    3209,
    3210,
    3211,
    3212,
    3213,
    3214,
    3215,
    3216,
    3217,
    3218,
];

/// The modifier `DefineSuperMonster` last runs for: the last listed name modifier, else `rndname` (base modifier 1).
/// Slots after the ninth are not read; an id past the handler table has no handler.
pub fn name_modifier(umods: &[u8]) -> u8 {
    umods.iter().take(9).rev().copied().find(|m| NAME_MODIFIERS.contains(m)).unwrap_or(umod::RNDNAME)
}

/// The unit seed of the name builder (`InitSeed_Param_666`), rolled as D2MOO `D2Seed.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameSeed {
    pub low: u32,
    pub high: u32,
}

impl NameSeed {
    pub fn new(name_seed: u16) -> Self {
        Self { low: u32::from(name_seed), high: 666 }
    }
    /// `SEED_RollRandomNumber`: high + 0x6AC690C5 * low, which becomes the new (low, high).
    pub fn roll(&mut self) -> u64 {
        let x = u64::from(self.high) + 0x6AC6_90C5u64 * u64::from(self.low);
        self.low = x as u32;
        self.high = (x >> 32) as u32;
        x
    }
    /// `RANDOM_RandomNumberSelector`: 0 without a roll for an empty range; a power of two masks the low word,
    /// any other count takes it modulo.
    pub fn select(&mut self, count: usize) -> usize {
        let Ok(n) = i32::try_from(count) else { return 0 };
        if n <= 0 {
            return 0;
        }
        let (n, x) = (n as u32, self.roll() as u32);
        (if n & (n - 1) != 0 { x % n } else { x & (n - 1) }) as usize
    }
}

/// Wire flags of the unique section (`d2_gs::monsters::UniqueInfo`; monster type bits 0x04, 0x08, 0x02,
/// 0x10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TitleFlags {
    pub champion: bool,
    pub unique: bool,
    pub superunique: bool,
    pub minion: bool,
}

/// What the name builder makes of one unit (module notes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceName {
    /// The builder does not run (no unique flag, or no modifiers): the class name stays. Minions take this path.
    Class,
    /// The superunique branch: the unit's exact superuniques.txt row `Name` (the caller's resolved row).
    SuperUnique,
    /// `strChampionFormatXp` (title, class name).
    Champion(String),
    /// Blood Raven's or a boss class's fixed name, or the generated prefix / suffix / appellation name.
    Unique(String),
    /// The builder runs, but a table or string it needs is missing, or carries grammar markup (why).
    Unresolved(String),
}

/// Name and descriptor line of one unit, computed once per spawn from its wire data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceText {
    pub name: InstanceName,
    /// The line under the name; `None` when there is none, or when it is unresolved (then the reason is in
    /// `unresolved`).
    pub descriptor: Option<String>,
    /// UNRESOLVED reasons (name and descriptor).
    pub unresolved: Vec<String>,
}

/// Tables of the instance texts, loaded with the catalog.
#[derive(Debug, Default)]
pub struct TitleTables {
    prefixes: Option<Vec<String>>,
    suffixes: Option<Vec<String>>,
    appellations: Option<Vec<String>>,
    strings: HashMap<u32, String>,
    demon: HashSet<MonsterClassId>,
    undead: HashSet<MonsterClassId>,
    bosses: HashMap<MonsterClassId, u32>,
    no_words: HashSet<MonsterClassId>,
}

impl TitleTables {
    /// `affixes`: (prefix, suffix, appellation) tables, `None` when unreadable. `key` looks an affix key up;
    /// `strings` holds the [`WANTED_IDS`] found.
    pub(super) fn build(
        monstats: &Tsv,
        hc_col: &str,
        affixes: [Option<Tsv>; 3],
        key: impl Fn(&str) -> Option<String>,
        strings: HashMap<u32, String>,
    ) -> Self {
        let mut t = Self { strings, ..Self::default() };
        let bit = |r: &[String], c: &str| monstats.get(r, c).trim().parse::<i64>().is_ok_and(|v| v != 0);
        for r in monstats.rows.iter().map(Vec::as_slice) {
            let Ok(hc) = monstats.get(r, hc_col).trim().parse::<u32>() else { continue };
            let class = MonsterClassId(hc);
            if bit(r, "demon") {
                t.demon.insert(class);
            }
            if bit(r, "lUndead") || bit(r, "hUndead") {
                t.undead.insert(class);
            }
            let id = monstats.get(r, "Id").to_ascii_lowercase();
            if let Some(&(_, s)) = BOSS_NAMES.iter().find(|(b, _)| *b == id) {
                t.bosses.entry(class).or_insert(s);
            }
            if NO_MODIFIER_WORDS.contains(&id.as_str()) {
                t.no_words.insert(class);
            }
        }
        let [p, s, a] = affixes.map(|tsv| tsv.map(|tsv| tsv.rows.iter().map(|r| key(tsv.get(r, "Name")).unwrap_or_default()).collect::<Vec<_>>()));
        (t.prefixes, t.suffixes, t.appellations) = (p, s, a);
        t
    }

    /// Row counts of the three affix tables (`None`: unreadable).
    pub fn affix_counts(&self) -> [Option<usize>; 3] {
        [&self.prefixes, &self.suffixes, &self.appellations].map(|t| t.as_ref().map(Vec::len))
    }
    pub fn is_demon(&self, class: MonsterClassId) -> bool {
        self.demon.contains(&class)
    }
    pub fn is_undead(&self, class: MonsterClassId) -> bool {
        self.undead.contains(&class)
    }
    /// True for fixed-name Act Boss, Uber, and Clone classes in [`BOSS_NAMES`].
    pub fn is_boss(&self, class: MonsterClassId) -> bool {
        self.bosses.contains_key(&class)
    }
    /// Localized `Demon` / `Undead` classification subtitle for a monster class, or `None` for beasts/other classes.
    pub fn type_descriptor(&self, class: MonsterClassId) -> Result<Option<&str>, String> {
        let kind = if self.is_demon(class) {
            Some(sid::DEMON)
        } else if self.is_undead(class) {
            Some(sid::UNDEAD)
        } else {
            None
        };
        match kind {
            Some(id) => self.piece(id).map(Some),
            None => Ok(None),
        }
    }
    /// The localized string of a classic id, when loaded.
    pub fn string(&self, id: u32) -> Option<&str> {
        self.strings.get(&id).map(String::as_str)
    }

    fn piece(&self, id: u32) -> Result<&str, String> {
        let s = self.string(id).ok_or_else(|| format!("UNRESOLVED: string id {id} is in no string file"))?;
        if marked(s) {
            return Err(format!("UNRESOLVED: string id {id} {s:?} carries grammar markup"));
        }
        Ok(s)
    }
    fn format(&self, id: u32) -> Result<&str, String> {
        let s = self.string(id).ok_or_else(|| format!("UNRESOLVED: string id {id} is in no string file"))?;
        if s.split('%').next().is_some_and(|head| head.contains(':')) || marked(s) {
            return Err(format!("UNRESOLVED: format id {id} {s:?} carries grammar markup"));
        }
        Ok(s)
    }

    /// The generated name of a seed (module notes).
    pub fn generated_name(&self, name_seed: u16) -> Result<String, String> {
        fn table<'a>(t: &'a Option<Vec<String>>, path: &str) -> Result<&'a [String], String> {
            t.as_deref().ok_or_else(|| format!("UNRESOLVED: {path} unreadable"))
        }
        let (p, s, a) = (table(&self.prefixes, UNIQUE_PREFIX)?, table(&self.suffixes, UNIQUE_SUFFIX)?, table(&self.appellations, UNIQUE_APPELLATION)?);
        let (f1, f2) = (self.format(sid::MONSTER1_FORMAT)?, self.format(sid::MONSTER2_FORMAT)?);
        let mut seed = NameSeed::new(name_seed);
        let suffix = pick_with(&mut seed, s);
        let prefix = pick_with(&mut seed, p);
        let mut parts = vec![prefix, suffix];
        let mut format = f1;
        if seed.select(100) < 50 {
            let appellation = pick_with(&mut seed, a);
            let suffix = pick_with(&mut seed, s);
            let prefix = pick_with(&mut seed, p);
            parts = vec![prefix, suffix, appellation];
            format = f2;
        }
        if let Some(m) = parts.iter().find(|x| marked(x)) {
            return Err(format!("UNRESOLVED: unique name part {m:?} carries grammar markup"));
        }
        Ok(fill(format, &parts))
    }

    /// The champion name of the last name modifier and the class name (module notes).
    pub fn champion_name(&self, modifier: u8, class_name: &str) -> Result<String, String> {
        let title = CHAMPION_TITLES[..4].iter().find(|(m, _)| *m == modifier).map_or(CHAMPION_TITLES[4].1, |t| t.1);
        Ok(fill(self.format(sid::CHAMPION_FORMAT)?, &[self.piece(title)?, class_name]))
    }

    /// The descriptor line (module notes); `Ok(None)` when the unit has none or it is empty.
    pub fn descriptor(&self, class: MonsterClassId, flags: TitleFlags, umods: &[u8]) -> Result<Option<String>, String> {
        if !flags.unique && !flags.minion {
            return Ok(None);
        }
        let kind = if self.is_demon(class) {
            Some(sid::DEMON)
        } else if self.is_undead(class) {
            Some(sid::UNDEAD)
        } else {
            None
        };
        if flags.minion {
            let minion = self.piece(sid::MINION)?;
            return Ok(Some(match kind {
                Some(k) => [self.piece(k)?, self.string(sid::SPACE).ok_or("UNRESOLVED: string id 3995 is in no string file")?, minion].concat(),
                None => minion.to_owned(),
            }));
        }
        let limit = DESCRIPTOR_BUFFER - 1;
        let units = |s: &str| s.encode_utf16().count();
        let mut text = match kind {
            Some(k) => self.piece(k)?.to_owned(),
            None => String::new(),
        };
        let mut len = units(&text);
        let mut words = usize::from(kind.is_some());
        if !self.no_words.contains(&class) {
            for &m in umods.iter().take(9) {
                let Some(&id) = DESCRIPTOR_STRINGS.get(usize::from(m)).filter(|&&id| id != 0) else { continue };
                if words > 0 && len + 1 < limit {
                    text.push(' ');
                    len += 1;
                }
                if len < limit {
                    let word = self.piece(id)?;
                    if units(word) + len < limit {
                        text.push_str(word);
                        len += units(word);
                        words += 1;
                    }
                }
            }
        }
        Ok((!text.is_empty()).then_some(text))
    }
}

fn pick_with<'t>(seed: &mut NameSeed, t: &'t [String]) -> &'t str {
    if t.is_empty() { "" } else { t[seed.select(t.len())].as_str() }
}

/// D2 `wsprintf` positional fields: `%<digit>` takes that argument; every other character is kept.
pub fn fill(format: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek().and_then(|d| d.to_digit(10))) {
            ('%', Some(d)) => {
                chars.next();
                out.push_str(args.get(d as usize).copied().unwrap_or(""));
            }
            _ => out.push(c),
        }
    }
    out
}

/// A grammar marker of another language: a `[xx]` tag, or a trailing " -" joiner (module notes).
fn marked(s: &str) -> bool {
    let b = s.as_bytes();
    s.ends_with(" -") || b.windows(4).any(|w| w[0] == b'[' && w[3] == b']' && w[1].is_ascii_lowercase() && w[2].is_ascii_lowercase())
}

impl MonsterCatalog {
    /// The title tables (module notes of [`self`]).
    pub fn titles(&self) -> &TitleTables {
        &self.titles
    }

    /// Name and descriptor of one unit of `class` from its unique section (module notes). Pure: the same wire data
    /// gives the same text, so a caller computes it once per spawn.
    pub fn instance_text(&self, class: MonsterClassId, flags: TitleFlags, umods: &[u8], name_seed: u16) -> InstanceText {
        let t = &self.titles;
        let mut unresolved = Vec::new();
        let name = if !flags.unique || umods.is_empty() {
            InstanceName::Class
        } else if flags.superunique {
            InstanceName::SuperUnique
        } else {
            let modifier = name_modifier(umods);
            let built = if flags.champion {
                match self.resolve(class).ok().and_then(|e| e.name.as_deref()) {
                    Some(n) => t.champion_name(modifier, n).map(InstanceName::Champion),
                    None => Err(format!("UNRESOLVED: champion of class {} has no localized class name", class.0)),
                }
            } else if modifier == umod::BLOODRAVEN {
                t.piece(sid::BLOODRAVEN).map(|s| InstanceName::Unique(s.to_owned()))
            } else if let Some(&id) = t.bosses.get(&class) {
                t.piece(id).map(|s| InstanceName::Unique(s.to_owned()))
            } else {
                t.generated_name(name_seed).map(InstanceName::Unique)
            };
            built.unwrap_or_else(|why| {
                unresolved.push(why.clone());
                InstanceName::Unresolved(why)
            })
        };
        let descriptor = t.descriptor(class, flags, umods).unwrap_or_else(|why| {
            unresolved.push(why);
            None
        });
        InstanceText { name, descriptor, unresolved }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DEFAULT_LANGUAGE, MONSTATS, MonsterFiles, STRING_FILES};
    use super::*;

    struct Fake(HashMap<&'static str, Vec<u8>>);
    impl MonsterFiles for Fake {
        fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
            self.0.get(rel).cloned().ok_or_else(|| format!("{rel} missing"))
        }
        fn contains(&self, _: &str) -> bool {
            false
        }
    }

    fn strs(entries: &[(u32, &str, &str)]) -> Vec<u8> {
        let v: Vec<_> = entries.iter().map(|(id, k, s)| serde_json::json!({"id": id, "Key": k, "enUS": s, "deDE": format!("[ms]{s}")})).collect();
        serde_json::to_vec(&v).unwrap()
    }

    /// Tiny authored tables in the installed shapes (the id numbers are the installed ones, the rows test values):
    /// 3 prefixes, 4 suffixes (a power of two), 3 appellations.
    fn fake() -> Fake {
        let mut f = HashMap::new();
        f.insert(
            MONSTATS,
            b"Id\t*hcIdx\tNameStr\tdemon\tlUndead\thUndead\n\
              skeleton1\t0\tSkeleton\t\t1\t\n\
              fallen1\t1\tFallen\t1\t\t\n\
              cow\t2\tCow\t\t\t\n\
              Expansion\t\t\t\t\t\n\
              andariel\t3\tAndariel\t1\t\t\n\
              uberbaal\t4\tBaal\t1\t\t\n\
              wraith1\t5\tGhost\t\t\t1\n"
                .to_vec(),
        );
        f.insert(UNIQUE_PREFIX, b"Name\r\nGloomUM\r\nGray\r\nDireUM\r\n".to_vec());
        f.insert(UNIQUE_SUFFIX, b"Name\ntouchUM\nspellUM\nfeast\nwound\n".to_vec());
        f.insert(UNIQUE_APPELLATION, b"Name\nthe Hammer\nthe Axe\nthe Sharp\n".to_vec());
        f.insert(
            STRING_FILES[0],
            strs(&[
                (1, "Skeleton", "Skeleton"),
                (2, "Fallen", "Fallen"),
                (3, "Cow", "Cow"),
                (sid::ANDARIEL, "Andariel", "Andariel"),
                (sid::BAAL, "Baal", "Baal"),
                (4, "Ghost", "Ghost"),
                (sid::GHOSTLY, "champghostlyX", "Ghostly"),
                (sid::POSSESSED, "champpossessedX", "Possessed"),
                (sid::BLOODRAVEN, "Bloodraven", "Blood Raven"),
                (sid::MINION, "minion", "Minion"),
                (sid::UNDEAD, "UndeadDescriptX", "Undead"),
                (sid::DEMON, "DemonID", "Demon"),
                (3205, "uniquextrastrong", "Extra Strong"),
                (3209, "uniquefireenchanted", "Fire Enchanted"),
                (3210, "monsteruniqueprop1", "Cold Enchanted"),
                (3211, "monsteruniqueprop2", "Lightning Enchanted"),
            ]),
        );
        f.insert(
            STRING_FILES[4],
            strs(&[(sid::MONSTER1_FORMAT, "Monster1Format", "%0 %1"), (sid::MONSTER2_FORMAT, "Monster2Format", "%0 %1 %2"), (sid::CHAMPION_FORMAT, "strChampionFormatXp", "%0 %1")]),
        );
        f.insert(
            TITLE_STRING_FILES[0],
            strs(&[
                (2702, "GloomUM", "Gloom"),
                (2703, "Gray", "Gray"),
                (2704, "DireUM", "Dire"),
                (2755, "touchUM", "Touch"),
                (2756, "spellUM", "Spell"),
                (2757, "feast", "Feast"),
                (2758, "wound", "Wound"),
                (2825, "the Hammer", "the Hammer"),
                (2826, "the Axe", "the Axe"),
                (2827, "the Sharp", "the Sharp"),
                (sid::CHAMPION, "Champion", "Champion"),
                (sid::FANATIC, "champfanaticX", "Fanatic"),
                (sid::BERSERK, "champberserkX", "Berserker"),
            ]),
        );
        f.insert(TITLE_STRING_FILES[1], strs(&[(sid::SPACE, "space", " ")]));
        Fake(f)
    }

    const UNIQUE: TitleFlags = TitleFlags { champion: false, unique: true, superunique: false, minion: false };
    const CHAMPION: TitleFlags = TitleFlags { champion: true, unique: true, superunique: false, minion: false };
    const MINION: TitleFlags = TitleFlags { champion: false, unique: false, superunique: false, minion: true };

    #[test]
    fn seed_rolls_follow_d2seed() {
        // Values from an independent reference (bestiaryreuse title5.py).
        let mut s = NameSeed::new(0x1234);
        assert_eq!((s.low, s.high), (0x1234, 666));
        assert_eq!([s.roll(), s.roll(), s.roll()], [0x797_a683_449e, 0x4573_821a_77d0_b52d, 0x31f9_5a32_a1c6_3dbb]);
        let mut s = NameSeed::new(0);
        assert_eq!(s.select(4), 666 & 3, "power of two: mask");
        let mut s = NameSeed::new(0);
        assert_eq!(s.select(100), 666 % 100);
        let before = s;
        assert_eq!((s.select(0), s), (0, before), "an empty range does not roll");
    }

    #[test]
    fn generated_names_roll_suffix_then_prefix_then_maybe_appellation() {
        let c = MonsterCatalog::load(&fake(), DEFAULT_LANGUAGE);
        assert_eq!(c.titles().affix_counts(), [Some(3), Some(4), Some(3)]);
        // title5.py reference over the same rows.
        for (seed, name) in [(0x1234, "Gloom Touch the Sharp"), (0xFFFF, "Dire Spell"), (7, "Gloom Spell"), (42, "Gray Feast the Axe"), (0, "Gloom Spell the Sharp")] {
            assert_eq!(c.titles().generated_name(seed).as_deref(), Ok(name), "seed {seed:#x}");
        }
        let text = c.instance_text(MonsterClassId(2), UNIQUE, &[umod::RNDNAME, 5], 0x1234);
        assert_eq!(text.name, InstanceName::Unique("Gloom Touch the Sharp".into()));
        assert_eq!(text.descriptor.as_deref(), Some("Extra Strong"));
        assert!(text.unresolved.is_empty());
    }

    #[test]
    fn champion_and_fixed_names_follow_the_last_name_modifier() {
        let c = MonsterCatalog::load(&fake(), DEFAULT_LANGUAGE);
        let name = |class: u32, flags, umods: &[u8]| c.instance_text(MonsterClassId(class), flags, umods, 0x1234).name;
        let champ = |s: &str| InstanceName::Champion(s.into());
        assert_eq!(name(0, CHAMPION, &[umod::CHAMPION, 5]), champ("Champion Skeleton"));
        assert_eq!(name(0, CHAMPION, &[umod::FANATIC]), champ("Fanatic Skeleton"));
        assert_eq!(name(0, CHAMPION, &[umod::GHOSTLY, 9, umod::POSSESSED]), champ("Possessed Skeleton"), "the last name modifier wins");
        assert_eq!(name(0, CHAMPION, &[5]), champ("Berserker Skeleton"), "rndname (base 1) takes the fifth title");
        assert_eq!(name(0, CHAMPION, &[umod::BERSERK]), champ("Berserker Skeleton"));
        assert_eq!(name(2, UNIQUE, &[umod::BLOODRAVEN, 5]), InstanceName::Unique("Blood Raven".into()));
        assert_eq!(name(3, UNIQUE, &[umod::RNDNAME]), InstanceName::Unique("Andariel".into()), "fixed boss name by Id");
        assert_eq!(name(4, UNIQUE, &[umod::RNDNAME]), InstanceName::Unique("Baal".into()));
        // The builder needs the unique flag and a modifier; minions and plain champions keep the class name.
        assert_eq!(name(0, TitleFlags { unique: false, ..CHAMPION }, &[umod::CHAMPION]), InstanceName::Class);
        assert_eq!(name(0, CHAMPION, &[]), InstanceName::Class);
        assert_eq!(name(1, MINION, &[5]), InstanceName::Class);
        assert_eq!(name(0, TitleFlags { superunique: true, ..UNIQUE }, &[5]), InstanceName::SuperUnique);
        assert_eq!(name(0, TitleFlags { superunique: true, unique: false, ..UNIQUE }, &[5]), InstanceName::Class);
    }

    #[test]
    fn descriptor_lines() {
        let c = MonsterCatalog::load(&fake(), DEFAULT_LANGUAGE);
        let line = |class: u32, flags, umods: &[u8]| c.instance_text(MonsterClassId(class), flags, umods, 0).descriptor;
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(line(1, MINION, &[]), some("Demon Minion"), "type, keybinds space, minion");
        assert_eq!(line(2, MINION, &[]), some("Minion"));
        assert_eq!(line(0, UNIQUE, &[umod::RNDNAME, 5, 17, 18]), some("Undead Extra Strong Lightning Enchanted Cold Enchanted"));
        assert_eq!(line(5, CHAMPION, &[umod::CHAMPION, 9]), some("Undead Fire Enchanted"), "hUndead");
        assert_eq!(line(2, UNIQUE, &[umod::RNDNAME, 9, 5]), some("Fire Enchanted Extra Strong"), "no type word, no leading space");
        assert_eq!(line(2, UNIQUE, &[umod::RNDNAME]), None, "nothing to show");
        assert_eq!(line(4, UNIQUE, &[5, 9]), some("Demon"), "uber classes list no modifier");
        assert_eq!(line(2, TitleFlags::default(), &[5]), None, "plain unit: no line");
        assert_eq!(line(1, TitleFlags { minion: true, ..UNIQUE }, &[5]), some("Demon Minion"), "the minion branch first");
    }

    #[test]
    fn missing_tables_and_markup_are_unresolved() {
        let mut f = fake();
        f.0.remove(UNIQUE_SUFFIX);
        let c = MonsterCatalog::load(&f, DEFAULT_LANGUAGE);
        let t = c.instance_text(MonsterClassId(2), UNIQUE, &[umod::RNDNAME], 1);
        assert!(matches!(&t.name, InstanceName::Unresolved(w) if w.contains("uniquesuffix")), "{t:?}");
        assert!(!t.unresolved.is_empty());
        // deDE fixture strings carry a [ms] tag: no raw markup reaches a name or a line.
        let de = MonsterCatalog::load(&fake(), "deDE");
        let t = de.instance_text(MonsterClassId(0), CHAMPION, &[umod::FANATIC, 5], 1);
        assert!(matches!(t.name, InstanceName::Unresolved(_)) && t.descriptor.is_none(), "{t:?}");
        assert_eq!(fill("%0 %1 %2", &["a", "b"]), "a b ");
        assert_eq!(fill("100% %x", &[]), "100% %x");
    }

    #[test]
    fn all_monumod_affixes_champion_titles_boss_clone_and_type_descriptors() {
        let mut f = fake();
        f.0.insert(
            MONSTATS,
            b"Id\t*hcIdx\tNameStr\tdemon\tlUndead\thUndead\n\
              skeleton1\t0\tSkeleton\t\t1\t\n\
              fallen1\t1\tFallen\t1\t\t\n\
              cow\t2\tCow\t\t\t\n\
              baalclone\t6\tBaal Crab Clone\t1\t\t\n\
              wraith1\t5\tGhost\t\t\t1\n"
                .to_vec(),
        );
        f.0.insert(
            STRING_FILES[0],
            strs(&[
                (1, "Skeleton", "Skeleton"),
                (2, "Fallen", "Fallen"),
                (3, "Cow", "Cow"),
                (4, "Ghost", "Ghost"),
                (sid::BAAL, "Baal", "Baal"),
                (sid::GHOSTLY, "champghostlyX", "Ghostly"),
                (sid::POSSESSED, "champpossessedX", "Possessed"),
                (sid::MINION, "minion", "Minion"),
                (sid::UNDEAD, "UndeadDescriptX", "Undead"),
                (sid::DEMON, "DemonID", "Demon"),
                (3205, "uniquextrastrong", "Extra Strong"),
                (3206, "uniqueextrafast", "Extra Fast"),
                (3207, "uniquecursed", "Cursed"),
                (3208, "uniquemagicresistance", "Magic Resistant"),
                (3209, "uniquefireenchanted", "Fire Enchanted"),
                (3210, "monsteruniqueprop1", "Cold Enchanted"),
                (3211, "monsteruniqueprop2", "Lightning Enchanted"),
                (3212, "monsteruniqueprop3", "Mana Burn"),
                (3213, "monsteruniqueprop4", "Spectral Hit"),
                (3214, "monsteruniqueprop5", "Teleportation"),
                (3215, "monsteruniqueprop6", "Stone Skin"),
                (3216, "monsteruniqueprop7", "Multiple Shots"),
                (3217, "monsteruniqueprop8", "Thief"),
                (3218, "monsteruniqueprop9", "Aura Enchanted"),
            ]),
        );
        let c = MonsterCatalog::load(&f, DEFAULT_LANGUAGE);
        let t = c.titles();

        // Plain classification subtitle helper covers Demon, lUndead, hUndead, and neutral beast.
        assert_eq!(t.type_descriptor(MonsterClassId(1)), Ok(Some("Demon")));
        assert_eq!(t.type_descriptor(MonsterClassId(0)), Ok(Some("Undead")));
        assert_eq!(t.type_descriptor(MonsterClassId(5)), Ok(Some("Undead")));
        assert_eq!(t.type_descriptor(MonsterClassId(2)), Ok(None));

        // Baal Clone resolves fixed boss name and is recognized as a boss class.
        assert!(t.is_boss(MonsterClassId(6)));
        assert!(!t.is_boss(MonsterClassId(1)));
        let clone_text = c.instance_text(MonsterClassId(6), UNIQUE, &[umod::RNDNAME], 0x1234);
        assert_eq!(clone_text.name, InstanceName::Unique("Baal".into()));
        assert_eq!(clone_text.descriptor.as_deref(), Some("Demon"));

        // Every visible monumod affix resolves to its D2R string.
        for (mod_id, label) in [
            (5u8, "Extra Strong"),
            (6, "Extra Fast"),
            (7, "Cursed"),
            (8, "Magic Resistant"),
            (9, "Fire Enchanted"),
            (17, "Lightning Enchanted"),
            (18, "Cold Enchanted"),
            (24, "Thief"),
            (25, "Mana Burn"),
            (26, "Teleportation"),
            (27, "Spectral Hit"),
            (28, "Stone Skin"),
            (29, "Multiple Shots"),
            (30, "Aura Enchanted"),
        ] {
            let text = c.instance_text(MonsterClassId(2), UNIQUE, &[umod::RNDNAME, mod_id], 0);
            assert_eq!(text.descriptor.as_deref(), Some(label), "monumod {mod_id}");
        }

        // All 5 Champion prefixes resolve cleanly.
        for (mod_id, expected) in [
            (umod::CHAMPION, "Champion Fallen"),
            (umod::GHOSTLY, "Ghostly Fallen"),
            (umod::FANATIC, "Fanatic Fallen"),
            (umod::POSSESSED, "Possessed Fallen"),
            (umod::BERSERK, "Berserker Fallen"),
        ] {
            let text = c.instance_text(MonsterClassId(1), CHAMPION, &[mod_id], 0);
            assert_eq!(text.name, InstanceName::Champion(expected.into()), "champion mod {mod_id}");
            assert_eq!(text.descriptor.as_deref(), Some("Demon"));
        }

        // 4-affix Hell Unique preserves order and Demon subtitle.
        let four = c.instance_text(MonsterClassId(1), UNIQUE, &[umod::RNDNAME, 5, 6, 7, 30], 0);
        assert_eq!(four.descriptor.as_deref(), Some("Demon Extra Strong Extra Fast Cursed Aura Enchanted"));
    }

    /// Installed ids, keys and tables (bestiaryreuse title3 / title4 / title5 probes).
    #[test]
    #[ignore = "requires installed D2R game files (D2R_GAME_FILES)"]
    fn installed_title_tables() {
        let game = crate::gamefiles::require();
        let c = MonsterCatalog::load(game, DEFAULT_LANGUAGE);
        assert!(c.missing().is_empty(), "{:?}", c.missing());
        let t = c.titles();
        assert_eq!(t.affix_counts(), [Some(53), Some(69), Some(25)]);
        for id in WANTED_IDS {
            assert!(t.string(id).is_some(), "string id {id}");
        }
        let s = |id| t.string(id).unwrap();
        assert_eq!((s(sid::MONSTER1_FORMAT), s(sid::MONSTER2_FORMAT), s(sid::CHAMPION_FORMAT)), ("%0 %1", "%0 %1 %2", "%0 %1"));
        assert_eq!((s(sid::CHAMPION), s(sid::BERSERK), s(sid::SPACE), s(sid::MINION), s(sid::UNDEAD), s(sid::DEMON)), ("Champion", "Berserker", " ", "Minion", "Undead", "Demon"));
        assert_eq!((s(sid::BLOODRAVEN), s(sid::LILITH), s(3214), s(3218)), ("Blood Raven", "Lilith", "Teleportation", "Aura Enchanted"));
        for (seed, name) in [(0, "Mind Maw the Slasher"), (0x1234, "Snot Wolf the Impaler"), (0xBEEF, "Moon Call the Mauler"), (0xFFFF, "Bone Flame")] {
            assert_eq!(t.generated_name(seed).as_deref(), Ok(name), "seed {seed:#x}");
        }
        for (id, class) in [("andariel", 156), ("duriel", 211), ("mephisto", 242), ("diablo", 243), ("diabloclone", 333), ("izual", 256), ("baalcrab", 544), ("ubermephisto", 704), ("uberbaal", 709)] {
            assert_eq!(c.by_id(id).unwrap().class, MonsterClassId(class), "{id}: the classic class id");
        }
        let (skel, fallen, cow) = (MonsterClassId(0), MonsterClassId(19), MonsterClassId(735));
        assert_eq!((t.is_undead(skel), t.is_demon(skel), t.is_demon(fallen), t.is_demon(cow), t.is_undead(cow)), (true, false, true, false, false));
        let champ = c.instance_text(skel, CHAMPION, &[umod::FANATIC, 6], 0);
        assert_eq!((champ.name, champ.descriptor.as_deref()), (InstanceName::Champion("Fanatic Skeleton".into()), Some("Undead Extra Fast")));
        let minion = c.instance_text(MonsterClassId(23), MINION, &[], 0);
        assert_eq!((minion.name, minion.descriptor.as_deref()), (InstanceName::Class, Some("Demon Minion")), "fallen5 (Warped One)");
    }
}
