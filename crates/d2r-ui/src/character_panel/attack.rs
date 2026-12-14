//! The character sheet's two attack rows (left and right mouse skill): which rows a skill draws, the string key of the
//! row title and the order of a two-line damage readout. Nothing here computes damage or attack rating; the publisher
//! of the values (gameplay model) supplies them and this module only says how the sheet shows them.
//!
//! Sources:
//! - installed `data/global/excel/skilldesc.txt` (`descdam`, `descatt`, `str name`, `str alt`) joined through
//!   `data/global/excel/skills.txt` (`*Id`, `skilldesc`), read by [`AttackTable::parse`]; host 3.3.93847.
//! - legacy code reconstruction (diablo2-web b6d768c, 1.13c client: `src/client/ui/character-sheet.ts`,
//!   `src/client/ui-model/combat-stats.ts`, `kb/ui/oracle-client-display-113c.md` §5 and §8; facts only). D2R parity
//!   of every rule below is a HYPOTHESIS.
//!
//! Rules (classic):
//! - The skill block always draws the skill's `str alt` name (falling back to `str name`), upper-cased:
//!   [`AttackDesc::title_key`] returns the key, the
//!   sheet upper-cases the text (`character_panel::sheet_caption`).
//! - Damage row: drawn only when the `descdam` handler exists (classic table: 1..=24) and produces a value. With the
//!   row, the "Damage" label (`strchrskm`) follows the name. Buff, aura and curse skills (`descdam` 0) draw no row.
//!   A handler that produces nothing (both outputs 0) also draws no row: Throw / Left Hand Throw / Left Hand Swing
//!   without the item they use, Smite without a shield. That case is the publisher's: it sets the row to
//!   `Some(false)`.
//! - Attack rating value: drawn only when the `descatt` handler exists (classic table: 1..=5). Classic always draws
//!   the label; D2R leaves the whole rating box empty without a handler.
//! - Damage text `min-max`; attack rating a plain number.
//! - Two-line damage readout ([`DamageLines`]): one range per weapon for dual wield (`descdam` 1, 13, 19, 20), or the
//!   weapon hit and the skill's attached elemental damage (`descdam` 6, 17, 22, 23). The elemental part is on top for
//!   `descdam` 17 (Charged Strike, Lightning Strike) and below for 6, 22 and 23.
//! - Dual wield shows two attack ratings except for the skills in [`SINGLE_RATING_DUAL_WIELD`].
//!
//! D2R differences found in the installed table (host 3.3.93847):
//! - `descdam` reaches 28. Holy Fire / Holy Freeze / Holy Shock / Sanctuary use 25, Leap Attack 26 (classic 5 and
//!   7), and new skills use 27 / 28 (Abyss, Flame Wave, Miasma Bolt / Chains, Echoing Strike).
//! - Those handlers are not in the classic table, so whether they draw a damage row is UNRESOLVED: [`damage_row`]
//!   returns `None` and the sheet shows the blank value.
//! - `descatt` stays within 0..=5.
//!
//! UNRESOLVED: value colours (classic: blue / red for a boosted value, `damblue` / `damred` / `attblue` / `attred`
//! states); whether D2R hides the attack rating label with its value; the `Tooltip` focus of a hidden row.

use std::collections::BTreeMap;

use super::Measured;

pub const SKILLS: &str = "data/global/excel/skills.txt";
pub const SKILLDESC: &str = "data/global/excel/skilldesc.txt";

/// Dual-wield skills that show one attack rating (skills.txt `*Id`: 151 Whirlwind, 233 Maul; legacy code
/// reconstruction `usesDualArBox`).
pub const SINGLE_RATING_DUAL_WIELD: [u16; 2] = [151, 233];

/// Whether the damage row draws for a `descdam` value: `Some(false)` for 0 (no handler), `Some(true)` for the classic
/// handlers 1..=24 (the handler may still produce nothing; module note), `None` for values outside the classic table.
pub fn damage_row(descdam: u8) -> Option<bool> {
    match descdam {
        0 => Some(false),
        1..=24 => Some(true),
        _ => None,
    }
}

/// Whether the attack rating value draws for a `descatt` value: 0 none, 1..=5 the classic handlers, others unknown.
pub fn rating_row(descatt: u8) -> Option<bool> {
    match descatt {
        0 => Some(false),
        1..=5 => Some(true),
        _ => None,
    }
}

/// How a skill's damage row splits into two lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamageLines {
    /// One range per weapon: the first weapon on top, the other below (`descdam` 1, 13, 19, 20).
    DualWield,
    /// The weapon hit and the skill's attached elemental damage (`descdam` 6, 17, 22, 23).
    Attached { elemental_first: bool },
}

impl DamageLines {
    pub fn of(descdam: u8) -> Option<Self> {
        match descdam {
            1 | 13 | 19 | 20 => Some(Self::DualWield),
            17 => Some(Self::Attached { elemental_first: true }),
            6 | 22 | 23 => Some(Self::Attached { elemental_first: false }),
            _ => None,
        }
    }

    /// The top / bottom pair. `a` is the first weapon (dual wield) or the weapon hit (attached), `b` the other weapon
    /// or the attached elemental range.
    pub fn order(self, a: [u32; 2], b: [u32; 2]) -> Measured<[u32; 2]> {
        match self {
            Self::Attached { elemental_first: true } => Measured::Two(b, a),
            _ => Measured::Two(a, b),
        }
    }
}

/// The skilldesc.txt columns of one skill that the attack rows read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttackDesc {
    pub descdam: u8,
    pub descatt: u8,
    /// `str name` / `str alt`: string keys (installed `skills.json`)
    pub str_name: String,
    pub str_alt: String,
}

impl AttackDesc {
    pub fn damage_row(&self) -> Option<bool> {
        damage_row(self.descdam)
    }

    pub fn rating_row(&self) -> Option<bool> {
        rating_row(self.descatt)
    }

    pub fn damage_lines(&self) -> Option<DamageLines> {
        DamageLines::of(self.descdam)
    }

    /// The string key of the skill block's name: `str alt`, else `str name`; `None` when both are empty.
    pub fn title_key(&self) -> Option<&str> {
        [self.str_alt.as_str(), self.str_name.as_str()].into_iter().find(|k| !k.is_empty())
    }
}

/// skills.txt `*Id` -> the attack columns of its skilldesc.txt row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttackTable {
    pub skills: BTreeMap<u16, AttackDesc>,
}

impl AttackTable {
    /// Joins skills.txt `skilldesc` to skilldesc.txt; a skill without a skilldesc row is left out (its rows stay
    /// unknown). An empty number cell reads as 0, as the game's table loader does.
    pub fn parse(skills_txt: &str, skilldesc_txt: &str) -> Result<Self, String> {
        let mut desc_lines = skilldesc_txt.lines();
        let dcol = columns(desc_lines.next().ok_or("skilldesc.txt is empty")?);
        let need = |c: Option<usize>, n: &str| c.ok_or(format!("missing column `{n}`"));
        let (dname, ddam, datt, dstr, dalt) = (
            need(dcol("skilldesc"), "skilldesc")?,
            need(dcol("descdam"), "descdam")?,
            need(dcol("descatt"), "descatt")?,
            need(dcol("str name"), "str name")?,
            need(dcol("str alt"), "str alt")?,
        );
        let mut descs = BTreeMap::new();
        for line in desc_lines {
            let c: Vec<&str> = line.split('\t').map(str::trim).collect();
            let name = cell(&c, dname);
            if name.is_empty() {
                continue;
            }
            let n = |i: usize| cell(&c, i).parse::<u8>().unwrap_or(0);
            let desc = AttackDesc { descdam: n(ddam), descatt: n(datt), str_name: cell(&c, dstr).to_string(), str_alt: cell(&c, dalt).to_string() };
            descs.entry(name.to_string()).or_insert(desc);
        }
        let mut lines = skills_txt.lines();
        let scol = columns(lines.next().ok_or("skills.txt is empty")?);
        let (sid, sdesc) = (need(scol("*Id"), "*Id")?, need(scol("skilldesc"), "skilldesc")?);
        let mut skills = BTreeMap::new();
        for line in lines {
            let c: Vec<&str> = line.split('\t').map(str::trim).collect();
            if let (Ok(id), Some(desc)) = (cell(&c, sid).parse::<u16>(), descs.get(cell(&c, sdesc))) {
                skills.entry(id).or_insert_with(|| desc.clone());
            }
        }
        Ok(Self { skills })
    }

    pub fn get(&self, skill: u16) -> Option<&AttackDesc> {
        self.skills.get(&skill)
    }
}

fn columns<'a>(head: &'a str) -> impl Fn(&str) -> Option<usize> + 'a {
    move |name| head.split('\t').position(|h| h.trim() == name)
}

fn cell<'a>(row: &[&'a str], i: usize) -> &'a str {
    row.get(i).copied().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tables() -> (String, String) {
        let mut skills = String::from("skilldesc\t*Id\n");
        let mut descs = String::from("str alt\tdescatt\tskilldesc\tstr name\tdescdam\n");
        for (id, damage, rating) in [
            (0, "1", "2"), (1, "2", ""), (2, "3", "3"), (5, "", ""),
            (24, "17", ""), (27, "6", "1"), (102, "25", ""), (106, "7", "2"), (151, "1", "1"),
        ] {
            skills.push_str(&format!("row {id}\t{id}\n"));
            descs.push_str(&format!("short{id}\t{rating}\trow {id}\tlong{id}\t{damage}\n"));
        }
        skills.push_str("\t300\n");
        (skills, descs)
    }

    #[test]
    fn synthetic_join_keeps_empty_cells_and_unmatched_ids() {
        let (skills, descs) = tables();
        let t = AttackTable::parse(&skills, &descs).unwrap();
        assert_eq!(t.skills.len(), 9);
        assert_eq!(t.get(300), None, "no skilldesc row: unknown");
        assert_eq!(t.get(106).unwrap().title_key(), Some("short106"));
        assert_eq!(AttackDesc { str_name: "long9".into(), ..Default::default() }.title_key(), Some("long9"));
        assert_eq!(AttackDesc::default().title_key(), None);
        assert_eq!(AttackTable::parse("skill\n", &descs).unwrap_err(), "missing column `*Id`");
        check_rows(&t);
    }

    #[test]
    fn installed_columns_give_the_row_gates_title_key_and_line_order() {
        let files = d2r_assets::gamefiles::require();
        let read = |path: &str| String::from_utf8_lossy(&files.read(path).unwrap()).into_owned();
        let t = AttackTable::parse(&read(SKILLS), &read(SKILLDESC)).unwrap();
        assert_eq!(t.get(106).unwrap().title_key(), Some("skillan106"));
        check_rows(&t);
    }

    fn check_rows(t: &AttackTable) {
        let rows = |id: u16| t.get(id).map(|d| (d.damage_row(), d.rating_row()));
        assert_eq!(rows(0), Some((Some(true), Some(true))), "Attack");
        assert_eq!(rows(1), Some((Some(true), Some(false))), "Kick: damage, no attack rating");
        assert_eq!(rows(5), Some((Some(false), Some(false))), "Left Hand Swing: empty cells read as 0");
        assert_eq!(rows(102), Some((None, Some(false))), "Holy Fire: D2R descdam 25 is outside the classic table");
        assert_eq!(rows(2), Some((Some(true), Some(true))));
        assert_eq!(rows(151), Some((Some(true), Some(true))));

        let (weapon, elemental) = ([4, 9], [1, 40]);
        assert_eq!(t.get(24).unwrap().damage_lines().unwrap().order(weapon, elemental), Measured::Two(elemental, weapon), "Charged Strike: elemental on top");
        assert_eq!(t.get(27).unwrap().damage_lines().unwrap().order(weapon, elemental), Measured::Two(weapon, elemental), "Exploding Arrow: weapon on top");
        assert_eq!(t.get(0).unwrap().damage_lines(), Some(DamageLines::DualWield));
        assert_eq!(t.get(106).unwrap().damage_lines(), None, "Zeal: one line");
        assert!(SINGLE_RATING_DUAL_WIELD.contains(&151));
    }
}
