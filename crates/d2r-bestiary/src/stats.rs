//! Monster stats at a difficulty and level.
//!
//! SOURCE (classic reference D2MOO 2eef3a65, D2Common MonsterTbls.cpp 566-607
//! `DATATBLS_CalculateMonsterStatsByLevel`, 2487-2524 the monlvl columns; ported in
//! map_monsters::monster_hp and map_monster_missile for hp and the El columns): each
//! monstats value of the difficulty (`minHP`/`maxHP`, `AC`, `Exp`, `A1MinD` .., `A1TH` .., `El*MinD/MaxD`)
//! times the monlvl column of the difficulty (`HP`, `AC`, `XP`, `DM`, `TH`) at the level / 100 with the
//! classic integer helper [`apply_ratio`] (argument order of the original: monlvl value, monstats value);
//! `noRatio` keeps the table values, and its element damage is 0 (SOURCE quirk: the noRatio branch writes the
//! El table values into the S1 fields; HYPOTHESIS for D2R, as on the monster missiles page).
//! Column family (STATIC, cleanup second pass):
//! the D2R server takes the `L-` columns (column + 3) when the game type byte or the ladder flag is set; offline
//! and ladder games take them, online non-ladder is HYPOTHESIS. The page uses `l_columns` true and shows the
//! plain family beside it; monster's hp in the running viewer uses the plain columns (difference).
//! Resistances, block, drain and cold effect are the difficulty's columns (not level scaled).
//! Level: monstats `Level` / `Level(N)` / `Level(H)`; on Nightmare and Hell (expansion game) the area's
//! levels.txt `MonLvlEx(N)` / `MonLvlEx(H)` replaces it unless `boss` or `noRatio` is set (data guide;
//! the same condition as monster_hp) — the caller passes the level it wants.
use crate::tables::Tables;

/// SOURCE (classic `DATATBLS_ApplyRatio`, D2Common MonsterTbls.cpp 943-969), the same body as
/// `d2r_render::map_units::apply_ratio`: `value * mult / div` in the original's integer branches.
pub fn apply_ratio(value: i32, mult: i32, div: i32) -> i32 {
    if div == 0 {
        return 0;
    }
    if value <= 0x10_0000 {
        if mult <= 0x1_0000 {
            return ((mult as u32).wrapping_mul(value as u32) as i32).wrapping_div(div);
        }
        if div <= (mult >> 4) {
            return (value as u32).wrapping_mul(mult.wrapping_div(div) as u32) as i32;
        }
    } else if div <= (value >> 4) {
        return (mult as u32).wrapping_mul(value.wrapping_div(div) as u32) as i32;
    }
    (mult as i64 * value as i64 / div as i64) as i32
}

pub const DIFFICULTY_NAMES: [&str; 3] = ["Normal", "Nightmare", "Hell"];
pub const SFX: [&str; 3] = ["", "(N)", "(H)"];
/// Resistance columns in display order: physical, magic, fire, lightning, cold, poison.
pub const RES_COLS: [&str; 6] = ["ResDm", "ResMa", "ResFi", "ResLi", "ResCo", "ResPo"];
pub const RES_NAMES: [&str; 6] = ["Physical", "Magic", "Fire", "Lightning", "Cold", "Poison"];

#[derive(Clone, Debug, PartialEq)]
pub struct Attack {
    /// Mode token: A1, A2, S1.
    pub mode: &'static str,
    pub min: i32,
    pub max: i32,
    pub to_hit: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Elemental {
    pub slot: u8,
    /// monstats `El<n>Mode` (mode token the element rides on).
    pub mode: String,
    /// monstats `El<n>Type` (fire, ltng, mag, cold, pois, life, mana, stam, stun, rand, burn, frze).
    pub etype: String,
    pub pct: i32,
    pub min: i32,
    pub max: i32,
    /// Raw frames (25 per second).
    pub dur: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub difficulty: usize,
    pub level: i32,
    pub no_ratio: bool,
    pub l_columns: bool,
    pub hp: [i32; 2],
    pub defense: i32,
    pub experience: i32,
    /// Terror zone experience bonus % added to monstats `Exp` before the monlvl ratio (0 = none).
    pub exp_boost_percent: i32,
    pub attacks: Vec<Attack>,
    pub elementals: Vec<Elemental>,
    pub resist: [i32; 6],
    pub block: i32,
    pub drain: i32,
    pub cold_effect: i32,
    /// monlvl column values used (HP, AC, XP, DM, TH), for the page's source line.
    pub monlvl: [Option<i32>; 5],
}

impl Tables {
    /// monstats `Level` of the difficulty (DATA).
    pub fn base_level(&self, row: usize, d: usize) -> i32 {
        self.monstats.int(row, &format!("Level{}", SFX[d.min(2)]))
    }

    /// Does the area level replace the monster level on this difficulty (expansion game)?
    pub fn uses_area_level(&self, row: usize, d: usize) -> bool {
        d > 0 && !self.monstats.flag(row, "noRatio") && !self.monstats.flag(row, "boss")
    }

    /// Stats of monstats row `row` on difficulty `d` at monster level `level`.
    pub fn stats_at(&self, row: usize, d: usize, level: i32, l_columns: bool) -> Stats {
        self.stats_with(row, d, level, l_columns, 0)
    }

    /// [`Self::stats_at`] of a terrorized monster: `Exp' = Exp + Exp * boost / 100` as a 16-bit value,
    /// then the monlvl XP ratio (STATIC, terror.rs).
    pub fn stats_with(&self, row: usize, d: usize, level: i32, l_columns: bool, exp_boost_percent: i32) -> Stats {
        let d = d.min(2);
        let ms = &self.monstats;
        let sfx = SFX[d];
        let no_ratio = ms.flag(row, "noRatio");
        let lv = |c: &str| self.monlvl(level, &format!("{}{}{}", if l_columns { "L-" } else { "" }, c, sfx));
        let (hp_p, ac_p, xp_p, dm_p, th_p) = (lv("HP"), lv("AC"), lv("XP"), lv("DM"), lv("TH"));
        let scale = |v: i32, p: Option<i32>| if no_ratio { v } else { apply_ratio(p.unwrap_or(0), v, 100) };
        // The Normal columns are spelled `minHP` / `maxHP`, the others `MinHP(N)` (matched ignoring case).
        let hp = [scale(ms.int(row, &format!("MinHP{sfx}")), hp_p), scale(ms.int(row, &format!("MaxHP{sfx}")), hp_p)];
        let mut attacks = Vec::new();
        for m in ["A1", "A2", "S1"] {
            let (mn, mx, th) = (ms.int(row, &format!("{m}MinD{sfx}")), ms.int(row, &format!("{m}MaxD{sfx}")), ms.int(row, &format!("{m}TH{sfx}")));
            if mn != 0 || mx != 0 || th != 0 {
                attacks.push(Attack { mode: m, min: scale(mn, dm_p), max: scale(mx, dm_p), to_hit: scale(th, th_p) });
            }
        }
        let mut elementals = Vec::new();
        for i in 1..=3u8 {
            let etype = ms.get(row, &format!("El{i}Type")).to_owned();
            let mode = ms.get(row, &format!("El{i}Mode")).to_owned();
            let pct = ms.int(row, &format!("El{i}Pct{sfx}"));
            let (mn, mx) = (ms.int(row, &format!("El{i}MinD{sfx}")), ms.int(row, &format!("El{i}MaxD{sfx}")));
            if etype.is_empty() || (pct == 0 && mn == 0 && mx == 0) {
                continue;
            }
            // Monster missiles "Monstats El columns": not NoRatio -> x monlvl DM / 100; NoRatio -> 0 (HYPOTHESIS for
            // D2R there; shown as the table values here and marked on the page).
            let (min, max) = if no_ratio { (0, 0) } else { (scale(mn, dm_p), scale(mx, dm_p)) };
            elementals.push(Elemental { slot: i, mode, etype, pct, min, max, dur: ms.int(row, &format!("El{i}Dur{sfx}")) });
        }
        let mut resist = [0; 6];
        for (i, c) in RES_COLS.iter().enumerate() {
            resist[i] = ms.int(row, &format!("{c}{sfx}"));
        }
        Stats {
            difficulty: d,
            level,
            no_ratio,
            l_columns,
            hp,
            defense: scale(ms.int(row, &format!("AC{sfx}")), ac_p),
            experience: {
                let e = ms.int(row, &format!("Exp{sfx}"));
                let e = if exp_boost_percent != 0 { (e + e * exp_boost_percent / 100) as u16 as i32 } else { e };
                scale(e, xp_p)
            },
            exp_boost_percent,
            attacks,
            elementals,
            resist,
            block: ms.int(row, &format!("ToBlock{sfx}")),
            drain: ms.int(row, &format!("Drain{sfx}")),
            cold_effect: ms.int(row, &format!("coldeffect{sfx}")),
            monlvl: [hp_p, ac_p, xp_p, dm_p, th_p],
        }
    }
}

impl Stats {
    /// Life range and experience for `players` (SOURCE classic Monster.cpp 229-235: value + value * bonus / 100
    /// with the same integer helper, life capped at 2^23 - 1; bonus from [`crate::terror::player_bonus`]).
    pub fn for_players(&self, players: i32) -> ([i32; 2], i32) {
        let (lp, xp) = crate::terror::player_bonus(players.max(1));
        let hp = self.hp.map(|h| (h + apply_ratio(h, lp, 100)).min((1 << 23) - 1));
        (hp, self.experience + apply_ratio(self.experience, xp, 100))
    }
}

/// Element display name of a monstats / skills `EType` token (the token itself when not one of these).
pub fn element_name(t: &str) -> &str {
    match t.to_ascii_lowercase().as_str() {
        "fire" => "Fire",
        "ltng" => "Lightning",
        "mag" => "Magic",
        "cold" => "Cold",
        "pois" => "Poison",
        "life" => "Life drain",
        "mana" => "Mana drain",
        "stam" => "Stamina drain",
        "stun" => "Stun",
        "rand" => "Random element",
        "burn" => "Burn",
        "frze" => "Freeze",
        _ => t,
    }
}
