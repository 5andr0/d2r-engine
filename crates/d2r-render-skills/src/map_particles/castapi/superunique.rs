//! superunique (monfx part 3): the superunique and
//! boss rows of Act I, the umods they spawn with and what their minions inherit, so the enchant effects
//! ([`super::enchant`]) follow a monster spawn without a per-unit list.
//!
//! # SOURCE (D2MOO 2eef3a65, MIT; `.local/research/d2moo/MonsterUnique.cpp`, `MonsterRegion-full.cpp`,
//! `MonsterSpawn.cpp`, `SUnit.cpp`)
//! - Placement: a DS1 preset unit of type 1 names the act's monpreset.txt `Place`; `D2GAME_SpawnPresetMonster`
//!   maps an index at or above the monstats count to superuniques.txt (`D2GAME_SpawnSuperUnique`), and monplace
//!   index 5 (`place_bloodraven`) to the monstats row `bloodraven`.
//! - `D2GAME_SpawnSuperUnique`: once per game unless `Stacks` (boss flag list); `AutoPos` 1 finds a spawn
//!   location in the room (`MONSTERREGION_FindSpawnLocation`), else the preset subtile; the unit is unique
//!   (`MONSTERUNIQUE_SpawnUniqueMonster`: type flags 8 | 1) and superunique (2), `wBossHcIdx` = the row.
//! - Its umods: `Mod1..Mod3` in order until the first 0, `thief` (24) skipped; one rolled non-champion umod per
//!   difficulty step (none on Normal; rolls NOT ported); `questmod` (22) last for every superunique.
//! - Minions: `MinGrp..MaxGrp` (+ difficulty when both are set), class = the monstats `minion1` of the class when
//!   set, else the class itself (`MONSTERUNIQUE_SpawnMinions`); each minion gets the owner's umods whose
//!   monumod.txt `xfer` is 1 and the minion flag (0x10), not the unique flag.
//! - Blood Raven: monstats boss, not a superunique; `D2GAME_BOSSES_AssignUMod(bloodraven 12)` and `questmod` 22,
//!   unique flag set. Umod 12 has no callback in the umod table: no enchant effect.
//! - Andariel: monstats prime evil (runcast's); her umods are not superunique rows.
//!
//! # Not settled here
//! - Name tint / name plate: superuniques.txt `Utrans` / `Utrans(N)` / `Utrans(H)` are the classic palette-shift
//!   indices of the unit (SOURCE column); the HD equivalent (tint of the HD model, name plate colour) UNRESOLVED.
//! - Spawn location with `AutoPos` (the room search), the once-per-game flag and the rolled umods: monster.
//! - The D2R equivalence of the D2MOO reconstruction: UNVERIFIED.
use std::collections::BTreeMap;

use super::super::cast::tsv_rows;

pub const SUPERUNIQUES_TXT: &str = "data/global/excel/superuniques.txt";
pub const MONUMOD_TXT: &str = "data/global/excel/monumod.txt";
pub const MONSTATS_TXT: &str = "data/global/excel/monstats.txt";
/// monumod.txt ids (SOURCE).
pub const UMOD_BLOODRAVEN: u8 = 12;
pub const UMOD_QUESTMOD: u8 = 22;
pub const UMOD_THIEF: u8 = 24;

/// One superuniques.txt row (index = `hcIdx`, the row order without the `Expansion` separator).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct SuperUnique {
    pub hc_idx: u32,
    pub name: String,
    /// monstats `Id` of the unit.
    pub class: String,
    pub mods: [u8; 3],
    pub min_grp: u32,
    pub max_grp: u32,
    pub autopos: bool,
    pub stacks: bool,
    /// Classic palette shift (Normal, Nightmare, Hell).
    pub utrans: [u32; 3],
}

fn num<T: std::str::FromStr + Default>(r: &BTreeMap<String, String>, k: &str) -> T {
    r.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or_default()
}

pub fn parse_superuniques(bytes: &[u8]) -> Vec<SuperUnique> {
    tsv_rows(bytes)
        .iter() // Borrowed rows
        .filter(|r| r.get("hcIdx").is_some_and(|v| !v.trim().is_empty()))
        .map(|r| SuperUnique {
            hc_idx: num(&r, "hcIdx"),
            name: r.get("Superunique").cloned().unwrap_or_default(),
            class: r.get("Class").cloned().unwrap_or_default(),
            mods: [num(&r, "Mod1"), num(&r, "Mod2"), num(&r, "Mod3")],
            min_grp: num(&r, "MinGrp"),
            max_grp: num(&r, "MaxGrp"),
            autopos: num::<u32>(&r, "AutoPos") != 0,
            stacks: num::<u32>(&r, "Stacks") != 0,
            utrans: [num(&r, "Utrans"), num(&r, "Utrans(N)"), num(&r, "Utrans(H)")],
        })
        .collect()
}

/// The umods a superunique spawns with on Normal (`Mod1..3` until 0, thief skipped, questmod last).
pub fn spawn_umods(row: &SuperUnique) -> Vec<u8> {
    let mut v: Vec<u8> = row.mods.iter().copied().take_while(|m| *m != 0).filter(|m| *m != UMOD_THIEF).collect();
    v.push(UMOD_QUESTMOD);
    v
}

/// The owner umods a minion inherits: monumod.txt `xfer` 1, in the owner's order.
pub fn minion_umods(owner: &[u8], xfer: &BTreeMap<u8, bool>) -> Vec<u8> {
    owner.iter().copied().filter(|m| xfer.get(m).copied().unwrap_or(false)).collect()
}

/// monumod.txt `id` -> `xfer`.
pub fn parse_xfer(bytes: &[u8]) -> BTreeMap<u8, bool> {
    tsv_rows(bytes).iter().filter_map(|r| Some((r.get("id")?.trim().parse().ok()?, num::<u32>(&r, "xfer") != 0))).collect()
}

/// The minion class of a superunique: monstats `minion1` of its class, else the class.
pub fn minion_class(monstats: &[BTreeMap<String, String>], class: &str) -> String {
    monstats
        .iter()
        .find(|r| r.get("Id").is_some_and(|i| i == class))
        .and_then(|r| r.get("minion1").filter(|m| !m.is_empty()).cloned())
        .unwrap_or_else(|| class.to_string())
}

/// Minion count range on difficulty `diff` (0 Normal).
pub fn minion_range(row: &SuperUnique, diff: u32) -> (u32, u32) {
    if row.min_grp != 0 && row.max_grp != 0 {
        (row.min_grp + diff, row.max_grp + diff)
    } else {
        (row.min_grp, row.max_grp)
    }
}

/// Boss rows that spawn outside superuniques.txt with fixed umods (`D2GAME_BOSSES_AssignUMod`, bUnique 1).
pub fn boss_umods(monstats: &str) -> Option<Vec<u8>> {
    match monstats {
        "bloodraven" => Some(vec![UMOD_BLOODRAVEN, UMOD_QUESTMOD]),
        _ => None,
    }
}

/// The installed rows the enchant effects need, loaded once at plan time.
#[derive(Clone, Debug, Default)]
pub struct Tables {
    pub rows: BTreeMap<u32, SuperUnique>,
    pub xfer: BTreeMap<u8, bool>,
}
impl Tables {
    pub fn load(read: super::super::cast::Read) -> Result<Self, String> {
        let rows = parse_superuniques(&read(SUPERUNIQUES_TXT)?).into_iter().map(|r| (r.hc_idx, r)).collect();
        let xfer = parse_xfer(&read(MONUMOD_TXT)?);
        Ok(Self { rows, xfer })
    }
    /// The enchant entry of a unit by class: a superunique row's spawn umods (unique), a boss row (unique).
    pub fn enchant_of_class(&self, class: crate::map_units::UnitClass, monstats: &str) -> Option<super::enchant::Enchant> {
        use crate::map_units::UnitClass as C;
        match class {
            C::SuperUnique(i) => self.rows.get(&i).map(|r| super::enchant::Enchant { umods: spawn_umods(r), unique: true }),
            _ => boss_umods(monstats).map(|umods| super::enchant::Enchant { umods, unique: true }),
        }
    }
    /// monster helper for the minion seam: the entry of a minion of superunique `hc_idx`.
    pub fn minion_enchant(&self, hc_idx: u32) -> Option<super::enchant::Enchant> {
        let r = self.rows.get(&hc_idx)?;
        let umods = minion_umods(&spawn_umods(r), &self.xfer);
        (!umods.is_empty()).then_some(super::enchant::Enchant { umods, unique: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn su(mods: [u8; 3]) -> SuperUnique {
        SuperUnique { hc_idx: 0, name: "x".into(), class: "fallen2".into(), mods, min_grp: 8, max_grp: 8, autopos: false, stacks: false, utrans: [29; 3] }
    }

    #[test]
    fn spawn_umods_stop_at_zero_skip_thief_add_questmod() {
        assert_eq!(spawn_umods(&su([17, 6, 0])), vec![17, 6, 22]);
        assert_eq!(spawn_umods(&su([24, 9, 0])), vec![9, 22]);
        assert_eq!(spawn_umods(&su([0, 9, 18])), vec![22]);
    }

    #[test]
    fn minions_inherit_xfer_only() {
        let xfer: BTreeMap<u8, bool> = [(5, true), (6, true), (17, true), (22, false)].into_iter().collect();
        assert_eq!(minion_umods(&[17, 6, 22], &xfer), vec![17, 6]);
        assert_eq!(minion_range(&su([17, 6, 0]), 0), (8, 8));
        assert_eq!(minion_range(&su([17, 6, 0]), 2), (10, 10));
        let mut g = su([7, 0, 0]);
        g.min_grp = 0;
        g.max_grp = 0;
        assert_eq!(minion_range(&g, 2), (0, 0));
    }

    fn read_game(rel: &str) -> std::result::Result<Vec<u8>, String> {
        d2r_assets::gamefiles::require().read_io(rel).map_err(|e| format!("{rel}: {e}"))
    }

    /// Installed Act I rows: class, umods (Normal), minion class and count, enchant entries.
    #[test]
    #[ignore]
    fn installed_act1_superuniques() {
        let t = Tables::load(&read_game).unwrap();
        let ms = tsv_rows(&read_game(MONSTATS_TXT).unwrap());
        let want = [
            (0, "Bishibosh", "fallenshaman1", vec![8, 9, 22], "fallen1", (2, 2)),
            (1, "Bonebreak", "skeleton1", vec![5, 8, 22], "skeleton1", (5, 5)),
            (2, "Coldcrow", "cr_archer1", vec![18, 22], "cr_archer1", (4, 4)),
            (3, "Rakanishu", "fallen2", vec![17, 6, 22], "fallen2", (8, 8)),
            (4, "Treehead WoodFist", "brute2", vec![5, 6, 22], "brute2", (2, 2)),
            (5, "Griswold", "griswold", vec![7, 22], "griswold", (0, 0)),
            (6, "The Countess", "corruptrogue3", vec![9, 22], "corruptrogue3", (6, 6)),
            (7, "Pitspawn Fouldog", "bighead2", vec![7, 18, 22], "bighead2", (4, 4)),
            (9, "Boneash", "skmage_pois3", vec![8, 5, 18, 22], "skmage_pois3", (0, 0)),
            (20, "The Smith", "smith", vec![5, 22], "smith", (0, 0)),
            (40, "Corpsefire", "zombie1", vec![27, 22], "zombie1", (5, 5)),
        ];
        for (i, name, class, umods, minion, range) in want {
            let r = &t.rows[&i];
            assert_eq!((r.name.as_str(), r.class.as_str()), (name, class));
            assert_eq!(spawn_umods(r), umods, "{name}");
            assert_eq!(minion_class(&ms, class), minion, "{name}");
            assert_eq!(minion_range(r, 0), range, "{name}");
            println!("{i} {name} {class} umods {:?} minion {minion} x{:?} minion umods {:?} utrans {:?} autopos {}", spawn_umods(r), range, t.minion_enchant(i).map(|e| e.umods), r.utrans, r.autopos);
        }
        use crate::map_units::UnitClass as C;
        assert_eq!(t.enchant_of_class(C::SuperUnique(3), "fallen2").unwrap().umods, vec![17, 6, 22]);
        assert_eq!(t.minion_enchant(3).unwrap().umods, vec![17, 6]);
        assert!(!t.minion_enchant(3).unwrap().unique);
        assert_eq!(t.enchant_of_class(C::Unique, "bloodraven").unwrap().umods, vec![12, 22]);
        assert!(t.enchant_of_class(C::Normal, "fallen1").is_none());
        assert_eq!(t.rows[&42].name, "Siege Boss", "the Expansion separator row is not indexed");
    }
}
