//! clientload castclasses (root 2026-11-29, cross-lane start-up priority): a test / start option that builds
//! the cast plans of the named hero classes only, plus every shared plan (monster missiles, clips, enchants,
//! footprints, cast overlays, model missiles, shatter, states). Test drivers then reach their first frame without
//! building the other classes' plans.
//!
//! Why: the particle catalogue's cast/buff part is the start-up's critical path. In clientgrass mini run m2
//! (warm prepared cache, footprint plans only) it was base 5.9 s and casts/buffs 16.4 s in parallel. The live run 17
//! build phases under load were skill plans 4287 ms and class plans 20926 ms of 29792 ms. That is CPU work: every
//! skill's plan parses its tables again (tsv_rows, the 270 KB skills.txt 159 times per build). The footprint-only
//! filter (`D2R_FOOTPRINT_ONLY`) ran after those plans were built, so it could not save that time. This filter
//! runs before each class skill's plan is built.
//!
//! `D2R_CAST_CLASSES`: unset or `all` = every class, as before. Otherwise a comma or space separated list of
//! skills.txt `charclass` codes (`ama`, `sor`, `nec`, `pal`, `bar`, `dru`, `ass`, and the expansion class's code),
//! or `none` (the shared plans only). A skill of another class gets an `Err` plan that names the option, so its cast
//! is refused with that reason. Skills without a `charclass` (monster and shared skills) are always built.
//!
//! The monster cast overlay pack (castoverlay `pack_plans`) leaves out every player caster program. A skipped
//! skill has no plan, so [`skipped_casters`] leaves out its skills.txt `castoverlay` the same way: by the program
//! (cast `caster_plan`) and by the overlay.txt row (the classes whose overlay folder caster_plan does not map, for
//! example Druid `druid_fire_cast_2` and Warlock `warlock_shadow_cast_1`, found by the host check).
//!
//! Only the runtime build ([`Scope`], set by cast `build_cast_state`) is filtered. The prepared conversion still
//! packs every plan, so its cache entry is the same with and without the option. AUTHORED test / start policy, OFF
//! unless the variable is set; the viewer (d2res) and d2r-client share `build_cast_state`.

use std::collections::{BTreeMap, BTreeSet};

pub const ENV: &str = "D2R_CAST_CLASSES";

/// The classes the option keeps (`None` = every class).
/// The footprint mini scene
/// (`D2R_FOOTPRINT_ONLY=1`) keeps the footprint plans only, so no class plan is built for it either (as `none`);
/// its later filter still removes the other shared plans. `D2R_FOOTPRINT_ONLY_EARLY=0`: every class is built
/// first, as before. An explicit `D2R_CAST_CLASSES` wins.
pub fn classes() -> Option<BTreeSet<String>> {
    parse(std::env::var(ENV).ok().as_deref()).or_else(|| footprint_only().then(BTreeSet::new))
}

pub const EARLY_ENV: &str = "D2R_FOOTPRINT_ONLY_EARLY";

fn footprint_only() -> bool {
    #[cfg(feature = "map-viewer")]
    {
        crate::footprint::only() && std::env::var(EARLY_ENV).map_or(true, |v| v.trim() != "0")
    }
    #[cfg(not(feature = "map-viewer"))]
    {
        false
    }
}

fn parse(v: Option<&str>) -> Option<BTreeSet<String>> {
    let v = v?.trim().to_ascii_lowercase();
    if v.is_empty() || v == "all" {
        return None;
    }
    if v == "none" {
        return Some(BTreeSet::new());
    }
    Some(v.split(|c: char| c == ',' || c.is_whitespace()).map(str::trim).filter(|c| !c.is_empty()).map(str::to_string).collect())
}

thread_local! {
    static SCOPE: std::cell::RefCell<Option<BTreeSet<String>>> = const { std::cell::RefCell::new(None) };
    static SKIPPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The runtime build on this thread filters by [`ENV`] while this lives.
pub struct Scope(Option<BTreeSet<String>>);
impl Scope {
    pub fn set() -> Self {
        let keep = classes();
        SKIPPED.with(|c| c.set(0));
        Self(SCOPE.with(|s| s.replace(keep)))
    }
    /// The one line of the build (nothing when the option is off).
    pub fn report(&self) -> Option<String> {
        let keep = SCOPE.with(|s| s.borrow().clone())?;
        let list = if keep.is_empty() { "none".to_string() } else { keep.iter().cloned().collect::<Vec<_>>().join(",") };
        let list = if std::env::var(ENV).is_err() && footprint_only() { format!("{list} (D2R_FOOTPRINT_ONLY, {EARLY_ENV}=0: build first)") } else { list };
        Some(format!(
            "906 castclasses: {ENV}={list}: {} class skills of other classes not built; the shared plans are (test / start option; unset: every class)",
            SKIPPED.with(|c| c.get())
        ))
    }
}
impl Drop for Scope {
    fn drop(&mut self) {
        let prev = self.0.take();
        SCOPE.with(|s| *s.borrow_mut() = prev);
    }
}

/// `Some(reason)` when the runtime build on this thread leaves out a skill of `class` (a skills.txt `charclass`).
pub fn skip(class: &str) -> Option<String> {
    let class = class.trim().to_ascii_lowercase();
    if class.is_empty() {
        return None;
    }
    let skip = SCOPE.with(|s| s.borrow().as_ref().is_some_and(|keep| !keep.contains(&class)));
    skip.then(|| {
        SKIPPED.with(|c| c.set(c.get() + 1));
        format!("class {class} not built ({ENV} test / start option)")
    })
}

/// skills.txt `*Id` -> `charclass` (non-empty only), for the admitted skills' filter.
pub fn charclass_of(skills: &[BTreeMap<String, String>]) -> BTreeMap<u32, String> {
    skills
        .iter()
        .filter_map(|r| {
            let id = u32::try_from(super::cast::int(r, "*Id")?).ok()?;
            let c = r.get("charclass")?.trim();
            (!c.is_empty()).then(|| (id, c.to_ascii_lowercase()))
        })
        .collect()
}

/// The caster overlay programs (lower case) of the skills.txt rows the option leaves out. The full build's monster
/// overlay pack (castoverlay `pack_plans`) leaves out every player caster program; a skipped skill has no
/// plan, so its caster program is read here (cast `caster_plan`, one overlay definition) and left out the same way.
/// Option off: empty.
/// Also returns the monster overlay plan keys (castoverlay key base + overlay.txt `*ID`) of those overlays.
pub fn skipped_casters(read: super::cast::Read, skills: &[BTreeMap<String, String>]) -> (BTreeSet<String>, BTreeSet<u32>) {
    let Some(keep) = classes() else { return Default::default() };
    let skipped: Vec<&BTreeMap<String, String>> = skills
        .iter()
        .filter(|r| r.get("charclass").map(|c| c.trim().to_ascii_lowercase()).is_some_and(|c| !c.is_empty() && !keep.contains(&c)))
        .collect();
    let programs = skipped.iter().filter_map(|r| super::cast::caster_plan(read, r).ok().flatten()).map(|c| c.program.to_ascii_lowercase()).collect();
    let names: BTreeSet<String> = skipped.iter().filter_map(|r| r.get("castoverlay")).map(|o| o.trim().to_ascii_lowercase()).filter(|o| !o.is_empty()).collect();
    let rows = read(OVERLAY_TXT).map(|b| super::cast::tsv_rows(&b)).unwrap_or_default();
    let keys = rows
        .iter()
        .filter(|o| o.get("overlay").is_some_and(|n| names.contains(&n.trim().to_ascii_lowercase())))
        .filter_map(|o| o.get("*ID")?.trim().parse::<u32>().ok())
        .map(|id| super::castapi::castoverlay::CASTOVERLAY_KEY_BASE + id)
        .collect();
    (programs, keys)
}

const OVERLAY_TXT: &str = "data/global/excel/overlay.txt";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn castclasses_parses_the_option() {
        assert_eq!(parse(None), None);
        assert_eq!(parse(Some("")), None);
        assert_eq!(parse(Some("All")), None);
        assert_eq!(parse(Some("none")), Some(BTreeSet::new()));
        assert_eq!(parse(Some("pal")), Some(BTreeSet::from(["pal".to_string()])));
        assert_eq!(parse(Some(" Pal, sor dru ")), Some(BTreeSet::from(["pal".to_string(), "sor".to_string(), "dru".to_string()])));
    }

    /// Only a build inside the scope skips; shared skills (no charclass) are never skipped; the scope ends with its guard.
    #[test]
    fn castclasses_skips_other_classes_only_inside_the_scope() {
        assert_eq!(skip("nec"), None, "no scope: the conversion packs every class");
        SCOPE.with(|s| *s.borrow_mut() = Some(BTreeSet::from(["pal".to_string()])));
        SKIPPED.with(|c| c.set(0));
        assert_eq!(skip("pal"), None);
        assert_eq!(skip(""), None);
        assert!(skip("NEC").is_some_and(|r| r.contains(ENV)));
        assert_eq!(SKIPPED.with(|c| c.get()), 1);
        SCOPE.with(|s| *s.borrow_mut() = None);
        {
            let _g = Scope(SCOPE.with(|s| s.replace(Some(BTreeSet::new()))));
            assert!(skip("pal").is_some(), "none: every class skipped");
        }
        assert_eq!(skip("nec"), None, "the guard restored no scope");
    }

    /// Host check (installed game, D2R_ROOT; warm prepared cache): the runtime build's time for every class, `pal`
    /// and `none`, and that the named class's plans equal the full build's.
    #[test]
    #[ignore = "builds the installed cast catalogue four times (D2R_ROOT); sets D2R_CAST_CLASSES"]
    fn castclasses_host_build_times() {
        let repo = std::env::var("D2R_ROOT").map(std::path::PathBuf::from).expect("D2R_ROOT");
        let full_keys = std::cell::RefCell::new(BTreeSet::<u32>::new());
        let run = |v: Option<&str>| {
            match v {
                Some(v) => unsafe { std::env::set_var(ENV, v) },
                None => unsafe { std::env::remove_var(ENV) },
            }
            let t = std::time::Instant::now();
            let mut cat = crate::map_particles::Catalogue { effects: BTreeMap::new() };
            let state = super::super::cast::Pending::build(&mut cat, &repo).expect("cast state");
            let ms = t.elapsed().as_secs_f64() * 1e3;
            let (plans, effects) = state.contents_by_key();
            let extra: Vec<u32> = plans.keys().filter(|k| !full_keys.borrow().is_empty() && !full_keys.borrow().contains(k)).copied().collect();
            if !extra.is_empty() {
                println!("castclasses host extra keys over the full build: {extra:?}");
            }
            println!("castclasses host {}={}: {ms:.0} ms, {} plans ({} castable), {} bound programs, {} catalogue programs", ENV, v.unwrap_or("(unset)"), plans.len(), plans.values().filter(|ok| **ok).count(), effects.len(), cat.effects.len());
            (ms, plans)
        };
        run(None); // warm the file and prepared caches
        let (all_ms, all) = run(None);
        *full_keys.borrow_mut() = all.keys().copied().collect();
        let (pal_ms, pal) = run(Some("pal"));
        let (none_ms, _) = run(Some("none"));
        unsafe { std::env::remove_var(ENV) };
        println!("castclasses host summary: every class {all_ms:.0} ms, pal {pal_ms:.0} ms, none {none_ms:.0} ms");
        let skills = d2r_assets::gamefiles::read_under(&repo.join(super::super::cast::EXTRACTED), super::super::cast::SKILLS_TXT).expect("skills.txt");
        let class_ids = charclass_of(&super::super::cast::tsv_rows(&skills));
        // classfx secondary packs (holy shield, sanctuary, war cry, stun overlay): key 0x1262_0000 + an id of the
        // owning class's skill.
        let class = |id: &u32| class_ids.get(id).or_else(|| id.checked_sub(0x1262_0000).filter(|s| *s < 0x1_0000).and_then(|s| class_ids.get(&s)));
        for (id, ok) in &pal {
            match class(id).map(String::as_str) {
                Some("pal") | None => assert_eq!(Some(ok), all.get(id), "skill {id}: the same plan as the full build"),
                Some(_) => assert!(!ok, "skill {id}: another class is not built"),
            }
        }
        for (id, ok) in &all {
            if matches!(class(id).map(String::as_str), Some("pal") | None) {
                assert_eq!(pal.get(id), Some(ok), "plan {id} of the full build: the same in the pal build");
            }
        }
    }

    #[test]
    fn castclasses_maps_skill_ids_to_their_class() {
        let row = |id: &str, c: &str| BTreeMap::from([("*Id".to_string(), id.to_string()), ("charclass".to_string(), c.to_string())]);
        let m = charclass_of(&[row("36", "sor"), row("101", "Pal"), row("0", "")]);
        assert_eq!(m.get(&36).map(String::as_str), Some("sor"));
        assert_eq!(m.get(&101).map(String::as_str), Some("pal"));
        assert!(!m.contains_key(&0));
    }
}
