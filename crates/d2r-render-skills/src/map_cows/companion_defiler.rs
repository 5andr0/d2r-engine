use super::*;

#[derive(Debug, Clone, Copy)]
pub struct Link {
    pub percent: i32,
    pub cap: usize,
    pub count: usize,
    pub radius: i32,
    pub frames: u64,
}
impl Link {
    pub fn read(skills: &Tsv, level: i32) -> Option<Self> {
        let row = skills
            .rows
            .iter()
            .find(|r| skills.get(r, "skill") == "Health Link")?;
        let s = |key| skills.get(row, key);
        if s("srvstfunc") != "70"
            || s("srvdofunc") != "162"
            || s("aurafilter") != "33027"
            || s("auraevent1") != "absorbdamage"
            || s("auraeventfunc1") != "38"
        {
            return None;
        }
        let param = |key| s(key).parse::<i32>().ok();
        let pct =
            |a, b| Some((110 * level * (param(b)? - param(a)?)) / (100 * (level + 6)) + param(a)?);
        Some(Self {
            percent: pct("Param1", "Param2")?,
            cap: usize::try_from(pct("Param3", "Param4")?).ok()?,
            count: (level + 1).min(5) as usize,
            radius: param("aurarangecalc")?,
            frames: s("auralencalc").parse().ok()?,
        })
    }
}
