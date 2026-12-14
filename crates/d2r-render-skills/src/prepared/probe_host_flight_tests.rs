//! The default missile pack host
//! ([`packaging::EffectFlight`]) refused programs that bind probe_host functions (`EffectInstance::new`), so the lightning
//! Skeleton Mage wrist (`skmage_ltng1/vfx_skmage_ltng_wrist.particles`) was withheld at start. EffectFlight now uses
//! the live cast instance's probe_host profile ([`packaging::cast_probe_host`], cast `new_instance`, HYPOTHESIS
//! there) for those programs only.
//! One grouped installed gate on the cast pack path (companion `death_fx::plans` -> `missile_pack_spec` ->
//! `missile_pack_options`, cast pack options) for every Skeleton Mage wrist clip program:
//! * the legacy constructor (a host that calls `EffectInstance::new`) still refuses the lightning wrist with the
//!   probe_host error (the omission reproduced); the new host packs it, and the bundle loads and binds natively;
//! * the cold, fire and poison wrists (no probe_host functions) pack byte for byte as under the legacy constructor.
use super::effect_fixture::EffectFixture;
use super::packaging::{self, EffectFlight, SimulationHost, PackOptions, EffectSimulation};
use crate::map_particles::cast::{self, MissilePlan};
use crate::map_particles::native_particles::NativeEffect;
use crate::map_particles::resume::MANIFEST;
use crate::map_particles::ParticleEffect;
use d2r_assets::prepared::{Entry, Inputs, Outputs, Preparer, sha256_hex};
use d2r_particles::pvm::{self, EffectInstance, EffectProgram, InstanceConfig};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// The pack host before host_flight: EffectFlight's motion with `EffectInstance::new`.
struct Legacy(EffectFlight);
impl EffectSimulation for Legacy {
    fn instance(&self, program: Arc<EffectProgram>) -> Result<EffectInstance, String> {
        EffectInstance::new(program, self.0.sim.clone()).map_err(|e| format!("{e:?}"))
    }
    fn before_frame(&self, inst: &mut EffectInstance, frame: usize) {
        self.0.before_frame(inst, frame)
    }
    fn label(&self) -> String {
        self.0.label()
    }
    fn reseeded(&self, root_word: u32) -> Option<SimulationHost> {
        let sim = InstanceConfig { seed: pvm::SeedPolicy::Native { root_word }, ..self.0.sim.clone() };
        Some(SimulationHost(Arc::new(Legacy(EffectFlight { sim, ..self.0.clone() }))))
    }
}

#[derive(Clone, Debug)]
struct Wrist {
    key: String,
    program: String,
    /// New host: records or the refusal.
    new: Result<usize, String>,
    /// Legacy constructor: records or the refusal.
    legacy: Result<usize, String>,
    /// Both packs succeeded and wrote identical files.
    same_bytes: Option<bool>,
}

fn is_wrist(p: &MissilePlan) -> bool {
    let s = p.program.to_ascii_lowercase();
    s.contains("/skmage_") && s.ends_with("_wrist.particles")
}

struct Wrists(Arc<Mutex<Vec<Wrist>>>);
impl Preparer for Wrists {
    fn kind(&self) -> String {
        "host-flight-test".into()
    }
    fn version(&self) -> u32 {
        1
    }
    fn label(&self) -> String {
        "Skeleton Mage wrist pack hosts (test)".into()
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let read = |rel: &str| input.game(rel).map(|b| b.to_vec()).map_err(|e| e.0);
        let s = packaging::Session::new(input, "host_flight")?;
        // The cast entry's pack options (cast).
        let base = PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, default_mesh_adapter: true, variant_seeds: cast::variant_seeds(), ..Default::default() };
        // The companion plans (Skeleton Mage wrist clips 0x1160b500.., packed with the casts under map-viewer).
        for (_, plan) in crate::map_cows::companions::death_fx::plans(&read) {
            let Ok(p) = plan else { continue };
            if !is_wrist(&p) {
                continue;
            }
            let spec = cast::missile_pack_spec(&p);
            let opt = cast::missile_pack_options(&spec, &p, base.clone());
            let flight = EffectFlight { sim: spec.sim.clone(), velocity: [0.0, 0.0, p.speed_world_per_s], q: [0.0, 0.0, 0.0, 1.0], range_s: Some(p.range_s()) };
            let legacy_opt = PackOptions { host: Some(SimulationHost(Arc::new(Legacy(flight)))), ..opt.clone() };
            let mut one = Outputs::default();
            let new = packaging::pack_with(&s, &spec, &opt, &mut one).map_err(|e| e.0);
            let mut old = Outputs::default();
            let legacy = packaging::pack_with(&s, &spec, &legacy_opt, &mut old).map_err(|e| e.0);
            let new_files = one.into_files();
            let same_bytes = (new.is_ok() && legacy.is_ok()).then(|| new_files == old.into_files());
            if new.is_ok() {
                for (name, b) in new_files {
                    out.put(&name, b)?;
                }
            }
            self.0.lock().unwrap().push(Wrist { key: spec.key.clone(), program: p.program.clone(), new, legacy, same_bytes });
        }
        s.write_textures(out)
    }
}

#[test]
#[ignore = "reads the installed game (D2R_GAME_FILES); CPU only"]
fn installed_wrist_hosts() {
    let files = d2r_assets::gamefiles::require();
    let report = Arc::new(Mutex::new(Vec::new()));
    let fixture = EffectFixture::prepare(&Wrists(report.clone())).unwrap();
    let wrists = report.lock().unwrap().clone();
    for w in &wrists {
        let legacy = w.legacy.as_ref().map_err(|e| e.chars().take(240).collect::<String>());
        eprintln!("host_flight {} {}: new {:?} legacy {legacy:?} same bytes {:?}", w.key, w.program, w.new, w.same_bytes);
    }
    let by: BTreeMap<String, &Wrist> = wrists.iter().map(|w| (w.program.to_ascii_lowercase(), w)).collect();
    assert_eq!(wrists.len(), 4, "four Skeleton Mage wrist clip programs: {:?}", by.keys().collect::<Vec<_>>());
    let mut seen_ltng = false;
    for (program, w) in &by {
        if program.contains("/skmage_ltng1/") {
            seen_ltng = true;
            assert!(w.legacy.as_ref().is_err_and(|e| e.contains("new_host")), "legacy constructor refuses the lightning wrist: {:?}", w.legacy);
            assert!(w.new.as_ref().is_ok_and(|n| *n > 0), "the lightning wrist packs: {:?}", w.new);
            let (_, fx) = fixture.load(&w.key, &w.program);
            assert_eq!(fx.records.len(), *w.new.as_ref().unwrap());
            let native = NativeEffect::load(files.mirror(), fx.clone()).unwrap();
            assert_eq!(native.configs.len(), fx.records.len());
            eprintln!("host_flight lightning wrist: {} records, {} native configs", fx.records.len(), native.configs.len());
        } else {
            assert!(w.new.as_ref().is_ok_and(|n| *n > 0), "{program}: {:?}", w.new);
            assert_eq!(w.same_bytes, Some(true), "{program}: a program without host functions packs byte for byte as before");
        }
    }
    assert!(seen_ltng);
}

/// The cast entry as b001c40a5 keyed it: converter version 31 and the parameters without this change's key tag.
/// Run with the switch off, it packs what a v31 entry holds (EffectFlight with the former constructor).
struct CastV31(cast::CastSorc);
impl Preparer for CastV31 {
    fn kind(&self) -> String {
        self.0.kind()
    }
    fn version(&self) -> u32 {
        31
    }
    fn label(&self) -> String {
        self.0.label()
    }
    fn params(&self) -> Vec<u8> {
        let p = self.0.params();
        p.strip_suffix(b" flight-host149-off".as_slice()).map(<[u8]>::to_vec).unwrap_or(p)
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        self.0.prepare(input, out)
    }
}

/// Bundle key of an entry file (`bundles/fx-<key>.pack` or `bundles/fx-<key>/...`).
fn bundle_of(file: &str) -> Option<String> {
    let rest = file.strip_prefix("bundles/fx-")?;
    Some(rest.split('/').next().unwrap().trim_end_matches(".pack").to_string())
}

const REPORT: &str = "cast-report.json";

fn checked_output(entry: &Entry, name: &str) -> Vec<u8> {
    let bytes = entry.read(name).unwrap();
    assert_eq!(entry.files[name], (bytes.len() as u64, sha256_hex(&bytes)), "{name}");
    bytes
}

/// The report stays in plan order. Only a probe_host refusal may turn into a record count.
fn fixed_keys(old: &[Value], new: &[Value]) -> BTreeSet<String> {
    assert_eq!(old.len(), new.len(), "cast report row count");
    let mut keys = BTreeSet::new();
    for (before, after) in old.iter().zip(new) {
        if before["refused"].as_str().is_some_and(|e| e.contains("new_host")) {
            let key = before["key"].as_str().unwrap();
            assert!(keys.insert(key.to_owned()), "duplicate host refusal for {key}");
            assert!(after["records"].as_u64().is_some_and(|n| n > 0), "{key}: {after}");
            let mut expected = before.clone();
            expected.as_object_mut().unwrap().remove("refused");
            expected["records"] = after["records"].clone();
            assert_eq!(&expected, after, "{key}: only the refusal should change");
        } else {
            assert_eq!(before, after, "unrelated cast report row changed");
        }
    }
    assert!(keys.contains("1137clip-vfx_skmage_ltng_wrist"), "missing lightning wrist: {keys:?}");
    keys
}

fn is_digest(value: &Value) -> bool {
    value.as_str().is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Only jobs with complete signatures are journaled. Their order follows the successful report
/// rows, but a successful bundle without a signature still has to load below.
fn cast_jobs(entry: &Entry, report: &[Value]) -> (Value, BTreeMap<String, Value>) {
    let text = String::from_utf8(checked_output(entry, MANIFEST)).unwrap();
    let mut lines = text.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
    let header = lines.next().expect("missing cast job header");
    assert_eq!(header["schema"], 1);
    assert!(header["shaders"].is_object() && is_digest(&header["pack_env"]));
    let mut packed = report.iter().filter(|row| row["records"].is_u64());
    let mut jobs = BTreeMap::new();
    for job in lines {
        let name = job["name"].as_str().unwrap().to_owned();
        let key = name.strip_prefix("bundles/fx-").and_then(|s| s.strip_suffix(".pack")).unwrap();
        let row = packed.find(|r| r["key"].as_str() == Some(key))
            .unwrap_or_else(|| panic!("{name}: missing or out of order in cast report"));
        let (size, sha) = &entry.files[&name];
        assert_eq!(job["size"].as_u64(), Some(*size), "{name}");
        assert_eq!(job["sha"].as_str(), Some(sha.as_str()), "{name}");
        assert_eq!(job["records"], row["records"], "{name}");
        assert!(is_digest(&job["sig"]) && job["reads"].is_array() && job["notes"].is_array(), "{name}");
        assert!(jobs.insert(name.clone(), job).is_none(), "duplicate job for {name}");
    }
    assert!(!jobs.is_empty(), "empty cast job manifest");
    (header, jobs)
}

/// A fresh conversion with the current EffectFlight host leaves the v31 entry in place. Check the
/// complete report, output and reuse manifest deltas, then load every current bundle.
#[test]
#[ignore = "reads the installed game (D2R_GAME_FILES); CPU only; converts the viewer's cast entry twice"]
fn cast_entry_upgrade_and_census() {
    d2r_assets::gamefiles::require();
    let dir = std::env::temp_dir().join(format!("host-flight-cast-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let src = d2r_assets::prepared::InstalledGame;
    let admitted = cast::admitted();
    // 1. The existing v31 entry (b001c40a5: version 31, the former constructor).
    // SAFETY: an ignored test run alone (--test-threads 1); no other thread reads the environment meanwhile.
    unsafe { std::env::set_var(packaging::FLIGHT_HOST_ENV, "0") };
    let v31 = CastV31(cast::CastSorc(admitted.clone()));
    let off_current = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap().identity_dir(&cast::CastSorc(admitted.clone()));
    let old = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap().ensure(&v31, &src).unwrap();
    unsafe { std::env::remove_var(packaging::FLIGHT_HOST_ENV) };
    // 2. Current converter (switch on) on a fresh process cache over the same folder.
    let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
    let cur = cast::CastSorc(admitted.clone());
    let new = cache.ensure(&cur, &src).unwrap();
    eprintln!("host_flight upgrade: v31 {} ({:.1} s) -> v{} {} ({:.1} s, converted {}); off switch key {}", old.dir.display(), old.seconds, cur.version(), new.dir.display(), new.seconds, new.converted, off_current.display());
    assert!(old.converted && new.converted, "the current entry converts again over an existing v31 entry");
    assert_ne!(cache.identity_dir(&v31), cache.identity_dir(&cur), "the current version is a distinct identity");
    assert!(off_current != cache.identity_dir(&cur) && off_current != cache.identity_dir(&v31), "the off switch has its own key");
    assert!(old.dir.join("ENTRY.json").is_file(), "the v31 entry stays in place");
    // 3. Derive the expected additions independently from the former refusals.
    let old_report: Vec<Value> = serde_json::from_slice(&checked_output(&old, REPORT)).unwrap();
    let new_report: Vec<Value> = serde_json::from_slice(&checked_output(&new, REPORT)).unwrap();
    let fixed = fixed_keys(&old_report, &new_report);
    let mut changed = BTreeSet::new();
    for (name, meta) in &old.files {
        let current = new.files.get(name).unwrap_or_else(|| panic!("{name}: missing after upgrade"));
        if current != meta {
            changed.insert(name.as_str());
        }
    }
    let added: BTreeSet<_> = new.files.keys().filter(|n| !old.files.contains_key(*n)).cloned().collect();
    eprintln!("host_flight census: changed {changed:?}, {} added, fixed {fixed:?}", added.len());
    if cast::packed() {
        assert_eq!(changed, BTreeSet::from([REPORT, MANIFEST]));
        let expected: BTreeSet<_> = fixed.iter().map(|k| format!("bundles/fx-{k}.pack")).collect();
        assert_eq!(added, expected, "only former host refusals add packs");
        let (mut header, jobs) = cast_jobs(&old, &old_report);
        let (current, mut upgraded) = cast_jobs(&new, &new_report);
        assert_ne!(header["pack_env"], current["pack_env"], "host switch must invalidate reuse");
        header["pack_env"] = current["pack_env"].clone();
        assert_eq!(header, current, "only pack_env may change in the header");
        for name in &expected {
            assert!(!jobs.contains_key(name), "{name}: already journaled in v31");
            assert!(upgraded.remove(name).is_some(), "{name}: missing new job");
            checked_output(&new, name);
        }
        eprintln!("host_flight jobs: {} common, {} new", jobs.len(), expected.len());
        assert_eq!(jobs.len(), upgraded.len(), "unexpected cast job delta");
        for (name, job) in jobs {
            assert_eq!(upgraded.get(&name), Some(&job), "{name}: missing or changed job");
        }
    } else {
        // Loose bundles have multiple files per key and no reuse manifest.
        assert_eq!(changed, BTreeSet::from([REPORT]));
        let keys: BTreeSet<_> = added.iter().map(|n| bundle_of(n).unwrap_or_else(|| panic!("unexpected output {n}"))).collect();
        assert_eq!(keys, fixed, "only former host refusals add loose bundles");
    }
    // Check all bundles against the report, including jobs without a reuse signature.
    let mut records = BTreeMap::new();
    for row in &new_report {
        if let Some(count) = row["records"].as_u64() {
            let key = row["key"].as_str().unwrap();
            assert!(records.insert(key, count).is_none(), "duplicate successful bundle {key}");
        }
    }
    let mut failed = Vec::new();
    let mut bundles = BTreeSet::new();
    for n in new.files.keys() {
        if let Some(b) = bundle_of(n) {
            bundles.insert(b);
        }
    }
    for b in &bundles {
        let name = format!("fx-{b}");
        let expected = records.remove(b.as_str());
        match ParticleEffect::load(&name, &new.dir.join("bundles").join(&name), &new.dir) {
            Ok(fx) if Some(fx.records.len() as u64) == expected => {}
            Ok(fx) => failed.push(format!("{name}: loaded {} records, report {expected:?}", fx.records.len())),
            Err(x) => failed.push(format!("{name}: {x:?}")),
        }
    }
    failed.extend(records.keys().map(|key| format!("{key}: reported but no bundle")));
    eprintln!("host_flight current: {} bundles, {} fail to load {failed:?}", bundles.len(), failed.len());
    assert!(failed.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Cache follow-up (root 2026-11-26): the other prepared entries that pack with EffectFlight (bestiary_diablo_fx,
/// bestiary_effect_preview gameplay missiles, the classfx bone_armor and corpse_explosion packs) change only
/// for programs that bind probe_host functions (`flight_instance`). Census: every installed `.particles` program
/// bound once (the probe_host set), the actual plans of those entries that the library can build (class plans with
/// Bone Armor and Corpse Explosion; Diablo skills 188 / 193 / 194 / 197 / 199 via `plan_of`), and for every
/// planned probe_host program the former and the new pack side by side.
#[test]
#[ignore = "reads the installed game (D2R_GAME_FILES); CPU only"]
fn other_entries_probe_host_census() {
    let g = d2r_assets::gamefiles::require();
    let read = |rel: &str| g.read(rel).map(|b| b.to_vec()).map_err(|e| e.to_string());
    // 1. Every installed particle program.
    let mut probe_host = BTreeMap::<String, Vec<String>>::new();
    let (mut bound, mut unbound) = (0usize, 0usize);
    let all: Vec<String> = g.paths().filter(|p| p.to_ascii_lowercase().ends_with(".particles")).map(str::to_string).collect();
    for p in &all {
        match read(p).ok().and_then(|b| EffectProgram::bind(&b).ok()) {
            Some(prog) => {
                bound += 1;
                if !prog.probe_host_functions.is_empty() {
                    probe_host.insert(p.to_ascii_lowercase(), prog.probe_host_functions.clone());
                }
            }
            None => unbound += 1,
        }
    }
    eprintln!("host_flight census: {} particle programs, {bound} bound, {unbound} not bound, {} bind host functions", all.len(), probe_host.len());
    for (p, f) in &probe_host {
        eprintln!("host_flight host program {p}: {f:?}");
    }
    // 2. The actual plans the library builds for those entries.
    let mut planned = BTreeMap::<String, (String, MissilePlan)>::new();
    let mut notes = Vec::new();
    for (id, p) in crate::classfx::class_plans(&read, false) {
        let entry = if id == crate::classfx::bone_armor::ID {
            "bone_armor"
        } else if id == 74 {
            // corpse_explosion::ID (private there)
            "corpse_explosion"
        } else {
            continue;
        };
        match p {
            Ok(p) => {
                for sp in p.all() {
                    planned.entry(sp.program.to_ascii_lowercase()).or_insert((format!("{entry} ({id})"), sp.clone()));
                }
            }
            Err(e) => notes.push(format!("{entry} ({id}): plan refused: {e}")),
        }
    }
    for id in [188u32, 193, 194, 197, 199] {
        match crate::map_particles::castapi::plan_of(&read, id) {
            Ok(p) => {
                for sp in p.all() {
                    planned.entry(sp.program.to_ascii_lowercase()).or_insert((format!("bestiary_diablo_fx ({id})"), sp.clone()));
                }
            }
            Err(e) => notes.push(format!("bestiary_diablo_fx ({id}): plan refused: {e}")),
        }
    }
    for n in &notes {
        eprintln!("host_flight {n}");
    }
    for (prog, (entry, _)) in &planned {
        eprintln!("host_flight planned {entry}: {prog} host {}", probe_host.contains_key(prog));
    }
    // 3. Planned probe_host programs: the former and the new pack (cast pack options, EffectFlight motion).
    let hits: Vec<(&String, &(String, MissilePlan))> = planned.iter().filter(|(p, _)| probe_host.contains_key(*p)).collect();
    eprintln!("host_flight planned host programs: {}", hits.len());
    if !hits.is_empty() {
        let dir = std::env::temp_dir().join(format!("host-flight-others-{}", std::process::id()));
        let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
        let report = Arc::new(Mutex::new(Vec::new()));
        struct Hits(Vec<MissilePlan>, Arc<Mutex<Vec<String>>>);
        impl Preparer for Hits {
            fn kind(&self) -> String {
                "host-flight-others-test".into()
            }
            fn version(&self) -> u32 {
                1
            }
            fn prepare(&self, input: &Inputs, _out: &mut Outputs) -> d2r_assets::Result<()> {
                let s = packaging::Session::new(input, "host_flight")?;
                let base = PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, default_mesh_adapter: true, variant_seeds: cast::variant_seeds(), ..Default::default() };
                for p in &self.0 {
                    let spec = cast::missile_pack_spec(p);
                    let opt = cast::missile_pack_options(&spec, p, base.clone());
                    let flight = EffectFlight { sim: spec.sim.clone(), velocity: [0.0, 0.0, p.speed_world_per_s], q: [0.0, 0.0, 0.0, 1.0], range_s: Some(p.range_s()) };
                    let legacy = PackOptions { host: Some(SimulationHost(Arc::new(Legacy(flight)))), ..opt.clone() };
                    let new = packaging::pack_with(&s, &spec, &opt, &mut Outputs::default()).map_err(|e| e.0);
                    let old = packaging::pack_with(&s, &spec, &legacy, &mut Outputs::default()).map_err(|e| e.0);
                    self.1.lock().unwrap().push(format!("{} {}: former {:?} new {:?}", p.bundle_key(), p.program, old.map_err(|e| e.chars().take(200).collect::<String>()), new));
                }
                Ok(())
            }
        }
        cache.ensure(&Hits(hits.iter().map(|(_, (_, p))| p.clone()).collect(), report.clone()), &d2r_assets::prepared::InstalledGame).unwrap();
        for r in report.lock().unwrap().iter() {
            eprintln!("host_flight planned host pack {r}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(bound > 0);
}
