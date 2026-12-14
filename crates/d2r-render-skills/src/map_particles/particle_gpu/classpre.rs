//! hitch classpre: the OPT-IN class-aware cast preload.
//!
//! `D2R_CLASS_PRELOAD=1` turns it on. Unset or any other value leaves the start exactly as before: every
//! deferred cast effect is built on the cast builder thread.
//!
//! With it on, the deferred cast build (prep (c)) builds only the cast effects that some start class or
//! a shared path can draw. The rest is "held": its prepared pairs (already translated by the start) and its
//! records wait.
//!
//! **Classification** = the census rule (r44), from the installed plans and tables, nothing authored:
//! - **class tags:** a plan key below 0x10000 or a classfx pack key (0x1262_0000 + id) takes the skills.txt
//!   `charclass` of that id. This is the column classes builds its class skill lists from.
//! - **always kept** (every hero can meet them):
//!   - monster modules (0x1161_xxxx, 0x1160_c/d/e/fxxx);
//!   - pet companion modules (0x1160_bxxx);
//!   - shatter (0x1153_xxxx, common);
//!   - the Diablo bundles;
//!   - class-less skill rows (noclass);
//!   - unknown keys and effects no plan names (unclassified).
//! - **forced** (kept whatever their class):
//!   - effects of skills that monsters cast (monstats `Skill1..8`);
//!   - effects of hireling skills (hireling.txt `Skill1..6`).
//! - **start classes:** the Sorceress (the original hero; her swap back loads nothing) and the classes
//!   start class (`D2R_SKILLTEST`).
//!
//! **Paths that build held effects later:**
//! - **Hero change:** classes calls [`request`] when a class is asked for (key U, the picker, a script).
//!   The next particle update starts an asynchronous build of that class's held effects ([`build_deferred`]
//!   on the held pairs' own indices). classes installs the class only after [`ready`].
//! - **Any other draw of a held effect** (an item skill, a triggered or test cast of another class): built at
//!   once on the frame thread before that draw. The first cast is still drawn, with one console line.
//! - **A failed build:** its effects' draws count as withheld (as a failed cast build does today), and the
//!   class is reported ready, so a switch never hangs.
//!
//! Images that the start's cast builder created are merged into the start's shared set (on only), so a later
//! build reuses them (one GPU copy per image).
use super::*;
use std::sync::Mutex;

pub const ENV: &str = "D2R_CLASS_PRELOAD";
/// Opt-in only (`=1`); the default start is unchanged.
pub fn enabled() -> bool {
    std::env::var(ENV).is_ok_and(|v| v.trim() == "1")
}

pub const MONSTER_BASES: [(u32, u32); 5] = [(0x1161_0000, 0x1161_ffff), (0x1160_c000, 0x1160_cfff), (0x1160_d000, 0x1160_dfff), (0x1160_e000, 0x1160_efff), (0x1160_f000, 0x1160_ffff)];
pub const PACK_BASE: u32 = 0x1262_0000;
/// Tags every hero keeps.
pub const ALWAYS: [&str; 6] = ["monster", "boss", "common", "noclass", "pet", "unclassified"];

/// Class tag of one plan key. `skills`: skills.txt id -> charclass.
pub fn plan_class(id: u32, skills: &BTreeMap<u32, String>) -> String {
    let row = |s: u32| skills.get(&s).map(|c| if c.is_empty() { "noclass".to_string() } else { c.clone() });
    if id < 0x1_0000 {
        return row(id).unwrap_or_else(|| "unclassified".into());
    }
    if (PACK_BASE..PACK_BASE + 0x1_0000).contains(&id) {
        return row(id - PACK_BASE).unwrap_or_else(|| "unclassified".into());
    }
    if MONSTER_BASES.iter().any(|(a, b)| (*a..=*b).contains(&id)) {
        return "monster".into();
    }
    if (0x1153_0000..0x1154_0000).contains(&id) {
        return "common".into();
    }
    if (0x1160_b000..0x1160_c000).contains(&id) {
        return "pet".into();
    }
    "unclassified".into()
}

/// The classes and the forced flag of one deferred cast effect.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectClass {
    pub tags: BTreeSet<String>,
    pub forced: bool,
}

/// Every deferred effect's classes. `plans`: (plan key, the program keys it draws); `forced_ids`: skill ids whose
/// effects are kept (monster casts, hirelings), matched on the plan key or its classfx pack key.
pub fn classify(plans: &[(u32, Vec<String>)], skills: &BTreeMap<u32, String>, deferred: &BTreeSet<String>, boss: &BTreeSet<String>, forced_ids: &BTreeSet<u32>) -> BTreeMap<String, EffectClass> {
    let mut out: BTreeMap<String, EffectClass> = BTreeMap::new();
    for (id, keys) in plans {
        let tag = plan_class(*id, skills);
        let skill = if (PACK_BASE..PACK_BASE + 0x1_0000).contains(id) { id - PACK_BASE } else { *id };
        let forced = forced_ids.contains(id) || (*id < 0x1_0000 || skill != *id) && forced_ids.contains(&skill);
        for k in keys.iter().filter(|k| deferred.contains(*k)) {
            let e = out.entry(k.clone()).or_default();
            e.tags.insert(tag.clone());
            e.forced |= forced;
        }
    }
    for k in boss.iter().filter(|k| deferred.contains(*k)) {
        out.entry(k.clone()).or_default().tags.insert("boss".into());
    }
    for k in deferred {
        out.entry(k.clone()).or_insert_with(|| EffectClass { tags: BTreeSet::from(["unclassified".to_string()]), forced: false });
    }
    out
}

/// Whether an effect is built at the start for `classes`.
pub fn keep(c: &EffectClass, classes: &BTreeSet<String>) -> bool {
    c.forced || c.tags.is_empty() || c.tags.iter().any(|t| classes.contains(t) || ALWAYS.contains(&t.as_str()))
}

/// The hero classes that still have held effects.
pub fn held_classes<'a>(held: impl IntoIterator<Item = &'a EffectClass>) -> BTreeSet<String> {
    held.into_iter().flat_map(|c| c.tags.iter().cloned()).collect()
}

// ---- process-wide hand-off with classes (one gameplay particle GPU at a time) ----

#[derive(Default)]
struct State {
    on: bool,
    held_classes: BTreeSet<String>,
    wanted: BTreeSet<String>,
}
static STATE: Mutex<State> = Mutex::new(State { on: false, held_classes: BTreeSet::new(), wanted: BTreeSet::new() });
fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|p| p.into_inner())
}

/// classes: the class `code` was asked for; its held cast effects start building on the next particle update.
pub fn request(code: &str) {
    let mut s = state();
    if s.on && s.held_classes.contains(code) && s.wanted.insert(code.to_string()) {
        println!("906 classpre: {code} requested; its held cast effects build before the class is installed");
    }
}

/// classes: `true` when every cast effect of class `code` is built (always `true` when the preload is off).
pub fn ready(code: &str) -> bool {
    let s = state();
    !s.on || !s.held_classes.contains(code)
}

// ---- the tables ----

struct Tables {
    skills: BTreeMap<u32, String>,
    forced: BTreeSet<u32>,
    start: BTreeSet<String>,
}

/// Build order of the deferred cast effects by this module's classification:
/// the start classes' effects, then the ones every hero can meet, then the rest; key order inside a group (and
/// key order alone when the tables cannot be read). Also the console wording of the order.
/// Also the group sizes [start or hero class, shared, rest]; with a known connected
/// hero (`castspawn::set_hero_class`) its playerclass.txt `Code` is the first group instead of the start
/// classes (rows without a code, the divider, do not count: the row position is the class id).
pub(super) fn order(repo: &Path, keys: &BTreeSet<String>) -> (Vec<String>, String, [usize; 3]) {
    let mut t = match tables(repo) {
        Ok(t) => t,
        Err(e) => return (keys.iter().cloned().collect(), format!("in key order (tables: {e})"), [0, keys.len(), 0]),
    };
    let mut first = "start classes";
    if let Some(id) = super::super::castspawn::hero_class() {
        match hero_code(repo, id) {
            Ok(code) => {
                t.start = BTreeSet::from([code]);
                first = "the connected hero's class";
            }
            Err(e) => println!("906 cast stream: hero class {id} not resolved ({e}); start classes first"),
        }
    }
    let plans: Vec<(u32, Vec<String>)> = super::super::cast::census::census_plans().into_iter().filter_map(|(id, _, keys)| keys.ok().map(|k| (id, k))).collect();
    let boss: BTreeSet<String> = super::super::diablo::DIABLO_BUNDLES.iter().map(|(k, _)| k.to_string()).collect();
    let classes = classify(&plans, &t.skills, keys, &boss, &t.forced);
    let rank = |k: &String| match classes.get(k) {
        Some(c) if c.tags.iter().any(|x| t.start.contains(x)) => 0,
        Some(c) if keep(c, &BTreeSet::new()) => 1,
        Some(_) => 2,
        None => 1,
    };
    let mut v: Vec<String> = keys.iter().cloned().collect();
    v.sort_by_key(|k| rank(k));
    let n = |r| v.iter().filter(|k| rank(k) == r).count();
    let why = format!("{first} {:?} first ({}), then the shared ones ({}), then the rest ({}); {} installed plans", t.start, n(0), n(1), n(2), plans.len());
    let sizes = [n(0), n(1), n(2)];
    (v, why, sizes)
}

/// Playerclass.txt `Code` of class id `id` (rows with a code, in row order).
pub(crate) fn hero_code(repo: &Path, id: u8) -> std::result::Result<String, String> {
    let legacy = repo.join(super::super::cast::EXTRACTED);
    let rel = "data/global/excel/playerclass.txt";
    let bytes = d2r_assets::gamefiles::read_under(&legacy, rel).map_err(|e| format!("{rel}: {e}"))?;
    let rows = super::super::cast::tsv_rows(&bytes);
    rows.iter().filter_map(|r| r.get("Code").map(|c| c.trim().to_string()).filter(|c| !c.is_empty())).nth(usize::from(id)).ok_or_else(|| format!("{rel}: no class {id}"))
}

fn tables(repo: &Path) -> std::result::Result<Tables, String> {
    let legacy = repo.join(super::super::cast::EXTRACTED);
    let excel = |name: &str| -> std::result::Result<super::super::shared_tsv::Rows, String> { // Shared rows
        let rel = format!("data/global/excel/{name}");
        let bytes = d2r_assets::gamefiles::read_under(&legacy, &rel).map_err(|e| format!("{rel}: {e}"))?;
        Ok(super::super::cast::tsv_rows(&bytes))
    };
    let rows = excel("skills.txt")?;
    let skills: BTreeMap<u32, String> = rows.iter().filter_map(|r| Some((r.get("*Id")?.trim().parse().ok()?, r.get("charclass").map(|c| c.trim().to_string()).unwrap_or_default()))).collect();
    let by_name: BTreeMap<String, u32> = rows.iter().filter_map(|r| Some((r.get("skill")?.trim().to_ascii_lowercase(), r.get("*Id")?.trim().parse().ok()?))).collect();
    let id_of = |s: &str| s.trim().parse::<u32>().ok().or_else(|| by_name.get(&s.trim().to_ascii_lowercase()).copied());
    let column_ids = |rows: &[BTreeMap<String, String>], n: usize| -> BTreeSet<u32> { rows.iter().flat_map(|r| (1..=n).filter_map(move |i| r.get(&format!("Skill{i}")))).filter(|s| !s.trim().is_empty()).filter_map(|s| id_of(s)).collect() };
    let mut forced = column_ids(&excel("monstats.txt")?, 8);
    forced.extend(column_ids(&excel("hireling.txt")?, 6));
    let mut start = BTreeSet::from(["sor".to_string()]);
    if crate::classes::on() {
        if let Ok(name) = std::env::var(crate::classes::START_ENV) {
            for r in excel("playerclass.txt")? {
                if r.get("Player Class").is_some_and(|n| n.trim().eq_ignore_ascii_case(name.trim())) {
                    start.extend(r.get("Code").map(|c| c.trim().to_string()).filter(|c| !c.is_empty()));
                }
            }
        }
    }
    Ok(Tables { skills, forced, start })
}

// ---- the GPU side ----

struct Env {
    device: wgpu::Device,
    queue: wgpu::Queue,
    compare: wgpu::CompareFunction,
}
struct Build {
    keys: BTreeSet<String>,
    job: crate::host_jobs::Job<DeferredOut>,
    started: std::time::Instant,
    why: String,
}

/// The held cast effects of one gameplay particle GPU (default: off, empty).
#[derive(Default)]
pub(super) struct Pre {
    on: bool,
    held: BTreeMap<String, (Arc<ParticleEffect>, EffectClass)>,
    /// (record, pair index) of every held effect's records with a pair.
    jobs: BTreeMap<String, Vec<(usize, usize)>>,
    /// The start's prepared pairs only held effects use (built with the first of them).
    pairs: BTreeMap<usize, ShaderPair>,
    build: Option<Build>,
    env: Option<Env>,
}

impl Drop for Pre {
    fn drop(&mut self) {
        if self.on {
            *state() = State::default(); // the scene closed: classes no longer waits for this GPU
        }
    }
}

impl Pre {
    /// prep (c) hook: splits the deferred cast effects into the ones built now and the held ones.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn split(gameplay: bool, repo: &Path, catalogue: &Catalogue, deferred_keys: BTreeSet<String>, of_record: &BTreeMap<(String, usize), usize>, pairs: &[ShaderPair], gpus: &[Option<ShaderPairGpu>], device: &wgpu::Device, queue: &wgpu::Queue, compare: wgpu::CompareFunction) -> (BTreeSet<String>, Self) {
        if !gameplay || !enabled() {
            return (deferred_keys, Self::default());
        }
        if deferred_keys.is_empty() {
            // castbg's first start after an update converts the casts after the first frame (add_late).
            println!("906 classpre: class-aware cast preload requested ({ENV}=1) but not active: no deferred cast effects at preparation (castbg late build or no casts); every cast effect is built as before");
            return (deferred_keys, Self::default());
        }
        let off = |why: String, keys: BTreeSet<String>| {
            println!("906 classpre: class-aware cast preload requested ({ENV}=1) but not active: {why}; every cast effect is built as before");
            (keys, Self::default())
        };
        let plans: Vec<(u32, Vec<String>)> = super::super::cast::census::census_plans().into_iter().filter_map(|(id, _, keys)| keys.ok().map(|k| (id, k))).collect();
        if plans.is_empty() {
            return off("no installed cast plans".into(), deferred_keys);
        }
        let t = match tables(repo) {
            Ok(t) => t,
            Err(e) => return off(e, deferred_keys),
        };
        let boss: BTreeSet<String> = super::super::diablo::DIABLO_BUNDLES.iter().map(|(k, _)| k.to_string()).collect();
        let classes = classify(&plans, &t.skills, &deferred_keys, &boss, &t.forced);
        let (held_keys, now): (BTreeSet<String>, BTreeSet<String>) = deferred_keys.iter().cloned().partition(|k| !keep(&classes[k], &t.start));
        if held_keys.is_empty() {
            return off(format!("every cast effect is needed by the start classes {:?}", t.start), deferred_keys);
        }
        let now_pairs: BTreeSet<usize> = of_record.iter().filter(|((k, _), _)| now.contains(k)).map(|(_, &i)| i).collect();
        let mut out = Self { on: true, held: BTreeMap::new(), jobs: BTreeMap::new(), pairs: BTreeMap::new(), build: None, env: Some(Env { device: device.clone(), queue: queue.clone(), compare }) };
        for ((k, r), &i) in of_record.iter().filter(|((k, _), _)| held_keys.contains(k)) {
            out.jobs.entry(k.clone()).or_default().push((*r, i));
            if gpus[i].is_none() && !now_pairs.contains(&i) {
                out.pairs.entry(i).or_insert_with(|| pairs[i].clone());
            }
        }
        for k in &held_keys {
            out.held.insert(k.clone(), (catalogue.effects[k].clone(), classes[k].clone()));
        }
        let held_classes = held_classes(out.held.values().map(|(_, c)| c));
        let records: usize = out.jobs.values().map(Vec::len).sum();
        println!("906 classpre: class-aware cast preload ON ({ENV}=1; unset = every class at the start): start classes {:?}; {} of {} cast effects ({records} records, {} pairs only they use) held until their class is requested; held classes {:?}",
            t.start, held_keys.len(), deferred_keys.len(), out.pairs.len(), held_classes);
        *state() = State { on: true, held_classes, wanted: BTreeSet::new() };
        (now, out)
    }

    fn publish(&self) {
        let held_classes = held_classes(self.held.values().map(|(_, c)| c));
        let mut s = state();
        s.wanted.retain(|c| held_classes.contains(c));
        s.held_classes = held_classes;
    }
}

/// Merges the images, samplers and geometry of a finished builder into `into` (existing entries win).
fn merge(into: &mut SharedResources, from: SharedResources) {
    for (k, v) in from.images {
        into.images.entry(k).or_insert(v);
    }
    for (k, v) in from.samplers {
        into.samplers.entry(k).or_insert(v);
    }
    for (k, v) in from.geometry {
        into.geometry.entry(k).or_insert(v);
    }
}

impl MapParticlesGpu {
    /// prep (c) / castbg hook: a finished builder's shared objects (kept only when the preload is on).
    pub(super) fn absorb(&mut self, shared: SharedResources) {
        if self.class.on {
            merge(&mut self.shared, shared);
        }
    }

    /// Once per update, before either draw path: takes a finished build, builds held effects drawn now, starts
    /// the build of requested classes.
    pub(super) fn class_frame(&mut self, streamer: &ParticleStreamer, draws: &[ParticleDraw]) {
        if !self.class.on {
            return;
        }
        self.class_poll(false);
        let drawn: BTreeSet<String> = draws.iter().filter_map(|d| streamer.instances.get(&d.instance)).filter(|i| self.class.held.contains_key(&i.key)).map(|i| i.key.clone()).collect();
        if !drawn.is_empty() {
            self.class_now(drawn);
        }
        let start_done = self.deferred.as_ref().is_none_or(|d| d.job.is_none());
        if self.class.build.is_none() && start_done {
            let wanted = state().wanted.clone();
            let keys: BTreeSet<String> = self.class.held.iter().filter(|(_, (_, c))| c.tags.iter().any(|t| wanted.contains(t))).map(|(k, _)| k.clone()).collect();
            if !keys.is_empty() {
                self.class_start(keys, format!("hero change to {wanted:?}"));
            }
        }
    }

    /// A held effect drawn now: built at once (after the start's cast builder and any running class build).
    fn class_now(&mut self, drawn: BTreeSet<String>) {
        let t = std::time::Instant::now();
        if self.deferred.as_ref().is_some_and(|d| d.job.is_some()) {
            if let Some(k) = drawn.first().cloned() {
                self.poll_deferred(Some(&k));
            }
        }
        if self.class.build.is_some() {
            self.class_poll(true);
        }
        let keys: BTreeSet<String> = drawn.into_iter().filter(|k| self.class.held.contains_key(k)).collect();
        if keys.is_empty() {
            return;
        }
        let _h = d2r_assets::hitch::span(format!("classpre held cast effects drawn now {keys:?}")); // hitch span
        self.class_start(keys.clone(), "drawn before their class was requested".into());
        self.class_poll(true);
        println!("906 classpre: held cast effects {keys:?} drawn before their class was requested: built on the frame thread in {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    }

    /// Starts one build of held effects on their own thread (their pairs keep the start's indices).
    fn class_start(&mut self, keys: BTreeSet<String>, why: String) {
        let Some(env) = self.class.env.as_ref() else { return };
        let mut effects = BTreeMap::new();
        let mut jobs = Vec::new();
        let mut known = BTreeMap::new();
        let mut to_build = BTreeMap::new();
        let mut missing = Vec::new();
        for k in &keys {
            let Some((e, _)) = self.class.held.get(k) else { continue };
            effects.insert(k.clone(), e.clone());
            for &(r, i) in self.class.jobs.get(k).map(Vec::as_slice).unwrap_or(&[]) {
                jobs.push(((k.clone(), r), i));
                if let Some(g) = self.pairs.get(i).and_then(Option::as_ref) {
                    known.insert(i, (g.bindings.clone(), g.lit));
                } else if let Some(p) = self.class.pairs.remove(&i) {
                    to_build.insert(i, p);
                } else if !to_build.contains_key(&i) {
                    missing.push(i);
                }
            }
        }
        if !missing.is_empty() {
            println!("906 classpre: held cast effects {keys:?} WITHHELD (pairs {missing:?} neither built nor held); their draws count as withheld");
            for k in &keys {
                self.class.held.remove(k);
            }
            self.class.publish();
            return;
        }
        let (dev, q, compare, shared) = (env.device.clone(), env.queue.clone(), env.compare, self.shared.clone());
        match crate::host_jobs::Builder::new().name("particles-class".into()).spawn(move || build_deferred(&dev, &q, effects, jobs, to_build, known, compare, shared, AheadImages::new())) {
            Ok(job) => self.class.build = Some(Build { keys, job, started: std::time::Instant::now(), why }),
            Err(e) => {
                println!("906 classpre: held cast effects {keys:?} WITHHELD (builder thread: {e}); their draws count as withheld");
                for k in &keys {
                    self.class.held.remove(k);
                }
                self.class.publish();
            }
        }
    }

    /// Takes a finished class build (`wait`: joins a running one).
    fn class_poll(&mut self, wait: bool) {
        let Some(b) = self.class.build.as_ref() else { return };
        if !wait && !b.job.is_finished() {
            return;
        }
        let b = self.class.build.take().expect("checked above");
        let since = b.started.elapsed().as_secs_f64() * 1e3;
        match b.job.join().unwrap_or_else(|_| Err("class builder thread panic".into())) {
            Ok((built, records, images, ms, shared)) if !built.iter().any(|(_, g)| g.lit) || self.lit.is_some() => {
                let (np, nr) = (built.len(), records.len());
                for (i, g) in built {
                    if self.pairs.len() <= i {
                        self.pairs.resize_with(i + 1, || None);
                    }
                    self.pairs[i] = Some(g);
                }
                self.records.extend(records);
                merge(&mut self.shared, shared);
                println!("906 classpre: {} held cast effects ({}) built: {nr} records, {np} pipelines, {images} new images in {ms:.0} ms, taken {since:.0} ms after the start", b.keys.len(), b.why);
            }
            Ok(_) => println!("906 classpre: held cast effects ({}) WITHHELD (a lit pair, and the start prepared no lit inputs); their draws count as withheld", b.why),
            Err(e) => println!("906 classpre: held cast effects ({}) WITHHELD (their builder failed after {since:.0} ms: {e}); their draws count as withheld", b.why),
        }
        for k in &b.keys {
            self.class.held.remove(k);
        }
        self.class.publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(v: &[&str]) -> BTreeSet<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn plan_keys_classify_by_table_and_module() {
        let skills: BTreeMap<u32, String> = [(36, "sor".to_string()), (101, "pal".into()), (217, String::new())].into_iter().collect();
        assert_eq!(plan_class(36, &skills), "sor");
        assert_eq!(plan_class(PACK_BASE + 101, &skills), "pal");
        assert_eq!(plan_class(217, &skills), "noclass");
        assert_eq!(plan_class(0x1161_000d, &skills), "monster");
        assert_eq!(plan_class(0x1160_e001, &skills), "monster");
        assert_eq!(plan_class(0x1153_0002, &skills), "common");
        assert_eq!(plan_class(0x1160_b401, &skills), "pet");
        assert_eq!(plan_class(9999, &skills), "unclassified");
        assert_eq!(plan_class(0x2000_0000, &skills), "unclassified");
    }

    /// The census rule: own class, shared tags, forced skills, unknowns and the boss are kept; another class's
    /// effects are held; an effect two classes share is kept for either.
    #[test]
    fn held_effects_are_exactly_the_other_classes_own() {
        let skills: BTreeMap<u32, String> = [(36, "sor".to_string()), (101, "pal".into()), (56, "sor".into()), (229, "dru".into()), (46, "sor".into()), (70, "nec".into()), (9, "ama".into())].into_iter().collect();
        let plans = vec![
            (36, vec!["firebolt".to_string()]),
            (PACK_BASE + 101, vec!["holybolt".to_string()]),
            (0x1161_007f, vec!["firebolt".to_string()]),
            (229, vec!["firewall".to_string()]),
            (46, vec!["firewall".to_string()]),
            (0x1160_b401, vec!["thorns".to_string()]),
            (70, vec!["skeleton".to_string()]),
            (56, vec!["meteor".to_string()]),
            (9, vec!["innersight".to_string()]),
        ];
        let deferred = set(&["firebolt", "holybolt", "firewall", "thorns", "skeleton", "meteor", "innersight", "diablo", "orphan"]);
        // 56 is cast by a monster (monstats), 9 by a hireling: forced.
        let c = classify(&plans, &skills, &deferred, &set(&["diablo"]), &BTreeSet::from([56, 9]));
        let held = |classes: &[&str]| -> BTreeSet<String> { deferred.iter().filter(|k| !keep(&c[*k], &set(classes))).cloned().collect() };
        assert_eq!(held(&["sor"]), set(&["holybolt", "skeleton"]));
        assert_eq!(held(&["pal"]), set(&["firewall", "skeleton"])); // firewall is dru + sor only
        assert_eq!(held(&["sor", "pal"]), set(&["skeleton"])); // the runtime start set always contains sor
        assert_eq!(held(&["dru"]), set(&["holybolt", "skeleton"]));
        assert_eq!(c["orphan"].tags, set(&["unclassified"]));
        assert_eq!(c["diablo"].tags, set(&["boss"]));
        assert!(c["meteor"].forced && c["innersight"].forced && !c["holybolt"].forced);
        let still: Vec<&EffectClass> = held(&["sor"]).iter().map(|k| &c[k]).collect();
        assert_eq!(held_classes(still), set(&["nec", "pal"]));
    }

    #[test]
    fn requests_and_readiness_follow_the_held_classes() {
        *state() = State { on: true, held_classes: set(&["pal", "nec"]), wanted: BTreeSet::new() };
        assert!(ready("sor") && !ready("pal"));
        request("pal");
        request("sor"); // nothing held: no request
        assert_eq!(state().wanted, set(&["pal"]));
        let pre = Pre { on: true, held: BTreeMap::new(), jobs: BTreeMap::new(), pairs: BTreeMap::new(), build: None, env: None };
        pre.publish(); // nothing held any more
        assert!(ready("pal") && state().wanted.is_empty());
        drop(pre);
        assert!(!state().on && ready("nec"));
    }
}
