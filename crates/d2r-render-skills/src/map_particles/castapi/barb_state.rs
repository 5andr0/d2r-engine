//! State durations of the Barbarian state skills that the `lnXY` reader of [`super::duration_frames`]
//! refuses (Whirlwind 151, Berserk 152).
//!
//! - Whirlwind (`srvstfunc` 38, empty `auralencalc`): SOURCE redivivus D2Game SkillBar.cpp (legacy code
//!   reconstruction, 1.14d) `SKILLS_SrvSt38_Whirlwind` applies the aurastate with the duration of the empty formula and
//!   the remove callback `SKILLS_CurseStateCallback_Whirlwind`; `SKILLS_SrvDo076_Whirlwind` toggles the state off when
//!   the whirl ends. The state therefore lasts for the action, not for a table duration. The connected client ends
//!   the overlay at the server's state Off (`state_fx`); the server-less viewer holds it
//!   [`NO_EXPIRY_FRAMES`](super::NO_EXPIRY_FRAMES) (HOST POLICY).
//! - Berserk (`srvstfunc` 39): `SKILLS_SrvSt39_Berserk` sets the state after the hit for `calc2` frames (minimum 10);
//!   on host 3.3.93847 `calc2` equals `auralencalc`. The formula is evaluated here with integer arithmetic (the
//!   classic calc engine divides integers, public documentation) at the viewer level; other skills' levels are 0
//!   (AUTHORED, as the lnXY reader).
//!
//! Only rows with these two server start functions (the Barbarian Whirlwind and Berserk functions) use this reader,
//! so other skills keep their current verdicts. The `charclass` column is not consulted: the cast catalogue's
//! borrowed rows did not carry it in the 2026-12-04 batch.
use std::collections::BTreeMap;

/// `D2R_BARB_STATE=0` turns the reader off (the lnXY reader then withholds 151 / 152 as before).
pub(crate) fn on() -> bool {
    std::env::var("D2R_BARB_STATE").map_or(true, |v| v != "0")
}

/// The prepared cast entry stores the state plan verdicts (`cast-report.json`), so the reader is part of its key:
/// an entry packed before it holds the old 151 / 152 refusals.
pub(crate) fn params() -> &'static str {
    if on() { " barb-state1204-v1" } else { "" }
}

pub(super) const WHIRLWIND_SRVST: i32 = 38;
pub(super) const BERSERK_SRVST: i32 = 39;

fn int_of(r: &BTreeMap<String, String>, k: &str) -> Option<i32> {
    r.get(k).filter(|v| !v.trim().is_empty()).and_then(|v| v.trim().parse().ok())
}

/// The frames and the formula label of a Barbarian state row the lnXY reader refuses; None for other rows.
pub(super) fn duration(s: &BTreeMap<String, String>, level: i32) -> Option<Result<(i32, String), String>> {
    if !on() {
        return None;
    }
    let srvst = int_of(s, "srvstfunc");
    let len = s.get("auralencalc").map(|v| v.trim().trim_matches('"').to_string()).unwrap_or_default();
    if srvst == Some(WHIRLWIND_SRVST) && len.is_empty() {
        return Some(Ok((super::NO_EXPIRY_FRAMES, format!(
            "(empty: SOURCE SKILLS_SrvSt38_Whirlwind sets the state for the action, SKILLS_SrvDo076_Whirlwind ends it; connected: server state Off; viewer holds {} s, HOST POLICY)",
            super::NO_EXPIRY_FRAMES / 25))));
    }
    if srvst == Some(BERSERK_SRVST) {
        let calc2 = s.get("calc2").map(|v| v.trim().trim_matches('"').to_string()).unwrap_or_default();
        return Some(eval(&calc2, s, level).map(|frames| {
            let frames = frames.max(10);
            (frames, format!("calc2 {calc2} = {frames} frames at level {level} (SOURCE SKILLS_SrvSt39_Berserk: after the hit, minimum 10)"))
        }));
    }
    None
}

/// Integer evaluation of a skills.txt calc formula with `+ - * /`, parentheses, `min(a,b)`, `max(a,b)`, `parN`,
/// `lvl` and `skill('Name'.blvl)` (0).
pub(crate) fn eval(formula: &str, s: &BTreeMap<String, String>, level: i32) -> Result<i32, String> {
    let mut p = Parser { src: formula.as_bytes(), at: 0, row: s, level };
    let v = p.sum()?;
    p.ws();
    if p.at != p.src.len() {
        return Err(format!("calc {formula:?}: unparsed tail at {}", p.at));
    }
    Ok(v)
}

struct Parser<'a> {
    src: &'a [u8],
    at: usize,
    row: &'a BTreeMap<String, String>,
    level: i32,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.src.get(self.at).is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.src.get(self.at) == Some(&c) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn err(&self, why: &str) -> String {
        format!("calc {:?}: {why} at {}", String::from_utf8_lossy(self.src), self.at)
    }
    fn sum(&mut self) -> Result<i32, String> {
        let mut v = self.product()?;
        loop {
            if self.eat(b'+') {
                v = v.saturating_add(self.product()?);
            } else if self.eat(b'-') {
                v = v.saturating_sub(self.product()?);
            } else {
                return Ok(v);
            }
        }
    }
    fn product(&mut self) -> Result<i32, String> {
        let mut v = self.atom()?;
        loop {
            if self.eat(b'*') {
                v = v.saturating_mul(self.atom()?);
            } else if self.eat(b'/') {
                let d = self.atom()?;
                v = if d == 0 { 0 } else { v / d };
            } else {
                return Ok(v);
            }
        }
    }
    fn word(&mut self) -> String {
        self.ws();
        let start = self.at;
        while self.src.get(self.at).is_some_and(|c| c.is_ascii_alphanumeric()) {
            self.at += 1;
        }
        String::from_utf8_lossy(&self.src[start..self.at]).to_ascii_lowercase()
    }
    fn atom(&mut self) -> Result<i32, String> {
        if self.eat(b'(') {
            let v = self.sum()?;
            return if self.eat(b')') { Ok(v) } else { Err(self.err("missing )")) };
        }
        if self.eat(b'-') {
            return Ok(-self.atom()?);
        }
        let w = self.word();
        if w.is_empty() {
            return Err(self.err("expected a term"));
        }
        if let Ok(n) = w.parse::<i32>() {
            return Ok(n);
        }
        if w == "lvl" {
            return Ok(self.level);
        }
        // lnXY = ParamX + (lvl - 1) * ParamY (the skills.txt linear term).
        if let Some(d) = w.strip_prefix("ln").filter(|d| d.len() == 2 && d.bytes().all(|c| c.is_ascii_digit())) {
            let (x, y) = (&d[..1], &d[1..]);
            let px = int_of(self.row, &format!("Param{x}")).unwrap_or(0);
            let py = int_of(self.row, &format!("Param{y}")).unwrap_or(0);
            return Ok(px + (self.level - 1) * py);
        }
        if let Some(n) = w.strip_prefix("par").and_then(|n| n.parse::<u32>().ok()) {
            return Ok(int_of(self.row, &format!("Param{n}")).unwrap_or(0));
        }
        if w == "min" || w == "max" {
            if !self.eat(b'(') {
                return Err(self.err("expected ("));
            }
            let a = self.sum()?;
            if !self.eat(b',') {
                return Err(self.err("expected ,"));
            }
            let b = self.sum()?;
            if !self.eat(b')') {
                return Err(self.err("missing )"));
            }
            return Ok(if w == "min" { a.min(b) } else { a.max(b) });
        }
        if w == "skill" {
            // skill('Name'.blvl): other skills' levels are 0 in the viewer (AUTHORED).
            if !self.eat(b'(') {
                return Err(self.err("expected ("));
            }
            let close = self.src[self.at..].iter().position(|&c| c == b')').ok_or_else(|| self.err("missing )"))?;
            self.at += close + 1;
            return Ok(0);
        }
        Err(self.err(&format!("unknown term {w}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn berserk_calc2_at_level_1_is_68_frames() {
        let s = row(&[("charclass", "bar"), ("srvstfunc", "39"), ("Param3", "25"), ("Param4", "75"),
            ("calc2", "par4-min(((110*lvl)/(lvl+6)*(par4-par3)/100),(par4-par3))")]);
        // (110*1)/7 = 15; 15*50/100 = 7; 75 - min(7, 50) = 68.
        assert_eq!(duration(&s, 1).unwrap().unwrap().0, 68);
        // Level 20: 2200/26 = 84; 84*50/100 = 42; 75 - 42 = 33.
        assert_eq!(duration(&s, 20).unwrap().unwrap().0, 33);
    }

    #[test]
    fn whirlwind_empty_formula_holds_until_the_state_ends() {
        let s = row(&[("charclass", "bar"), ("srvstfunc", "38"), ("auralencalc", "")]);
        assert_eq!(duration(&s, 1).unwrap().unwrap().0, super::super::NO_EXPIRY_FRAMES);
        let other = row(&[("srvstfunc", "18"), ("auralencalc", "")]);
        assert!(duration(&other, 1).is_none());
    }

    #[test]
    fn calc_terms() {
        let s = row(&[("Param8", "5")]);
        assert_eq!(eval("lnx2", &s, 1).is_err(), true);
        // Howl cltcalc1 (Missile Velocity Adder): 0 at level 1, +2 per level.
        let howl = row(&[("Param1", "12"), ("Param2", "2")]);
        assert_eq!(eval("ln12-par1", &howl, 1).unwrap(), 0);
        assert_eq!(eval("ln12-par1", &howl, 5).unwrap(), 8);
        assert_eq!(eval("par8*2 + skill('Howl'.blvl)*10", &s, 1).unwrap(), 10);
        assert_eq!(eval("max(3,-4)", &s, 1).unwrap(), 3);
    }
}
