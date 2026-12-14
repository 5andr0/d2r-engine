//! hitch census (read-only; the census test and the opt-in classpre preload): the catalogue keys every installed
//! cast plan uses, as `build_cast_state` bound them (program paths of the plan and its sub-missiles, plus the caster
//! overlay program). Withheld plans (Err) are listed with their reason and no keys.
use super::*;

/// One installed plan: the plan key (skills.txt id, or a module key base + row), its skill name, and the
/// catalogue keys (program paths) it draws; `Err` = withheld at start with the reason.
pub type CensusPlan = (u32, String, std::result::Result<Vec<String>, String>);

pub fn census_plans() -> Vec<CensusPlan> {
    let Ok(g) = STATE.lock() else { return Vec::new() };
    let Some(s) = g.as_ref() else { return Vec::new() };
    s.plans
        .iter()
        .map(|(&id, p)| match p {
            Ok(top) => {
                let mut keys: Vec<String> = top.all().into_iter().filter(|p| !p.program.is_empty()).map(|p| p.program.clone()).collect();
                if top.caster_withheld.is_none() {
                    keys.extend(top.caster.as_ref().map(|c| c.program.clone()));
                }
                keys.sort();
                keys.dedup();
                (id, top.skill_name.clone(), Ok(keys))
            }
            Err(e) => (id, String::new(), Err(e.clone())),
        })
        .collect()
}
