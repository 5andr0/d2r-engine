//! clientload resume (root 2026-11-29: "a conversion killed at the cap is lost: fix this, because a user's
//! first start after an update must not lose its work either; store incrementally"): the Sorceress cast conversion
//! (`cast::CastSorc`) journals every bundle it has written, and the next conversion of the same entry takes
//! the finished bundles instead of packing them again.
//!
//! Before: a conversion stopped by the window closing (the runner's cap, a user quitting during the first start after
//! an update) removed its temporary folder; the next start packed every job again (runs 21 and 21b: both converted
//! from the start and neither finished under the 54 s cap).
//!
//! - Journal (`d2r_assets::prepared::Outputs::journal`, `RESUME.jsonl` in the conversion's temporary folder):
//!   first line `{"base": ...}`, every input the conversion recorded before its jobs (tables, shader families, the
//!   plans' reads); then one line per written bundle, after its pack is on disk: name, size, SHA-256, record count,
//!   the job's own inputs (`JobScope` on the job's thread: reads and memo hits, as `Inputs` recorded them) and its
//!   notes (`texture:<path>`, the textures the job named). While the jobs run, a read outside a job scope ends the
//!   journal (`{"incomplete": key}`; the lines before it stay valid).
//! - Resume: a journal is used only when its base equals this conversion's base exactly. A journaled job is taken
//!   when each of its inputs, read again through this conversion's `Inputs` (so the new entry records it), has the
//!   journaled size and SHA-256 and its notes are textures only; its pack is then linked (`link_published`: same
//!   size and SHA-256, `D2R_PREPARED=full` also compares the bytes) and its textures are named in this session again.
//!   Anything else packs the job as before. The taken jobs are journaled again, so this conversion's folder is
//!   complete if it stops too.
//! - Same entry bytes: the same packs (same job, same inputs, same converter version and parameters, which the entry
//!   identity holds), the same texture set and the same report rows in job order. CPU test:
//!   `resume_stopped_conversion_resumes_to_the_same_entry` (installed data, ignored by default).
//! - Off: `D2R_PREPARED_RESUME=0` (no journal; a stopped conversion's folder is removed as before).
use d2r_assets::prepared::{Inputs, JobReads, Outputs, PublishedDonor, JOURNAL};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Cross-entry incremental reuse of unchanged cast bundles and textures from prior published
/// `cast-sorc@*` entries when a zip changes `CastSorc::params()` (e.g. adding skills). `=0` off.
pub const CAST_REUSE_ENV: &str = "D2R_CAST_REUSE";
pub const MANIFEST: &str = "cast-jobs.jsonl";
const MANIFEST_SCHEMA: u32 = 1;
const DONOR_LIMIT: usize = 8;

pub fn cast_reuse_on() -> bool {
    cast_reuse_value(std::env::var(CAST_REUSE_ENV).ok().as_deref())
}
/// [`cast_reuse_on`] for a value of the switch: only `0` turns it off.
pub fn cast_reuse_value(v: Option<&str>) -> bool {
    v.map_or(true, |v| v.trim() != "0")
}

/// One conversion's resume state.
pub struct Resume {
    /// Journaled jobs of earlier unfinished conversions with this conversion's base, by bundle name (the newest
    /// journal first).
    done: BTreeMap<String, (PathBuf, Value)>,
    /// This conversion journals its jobs.
    journal: bool,
    folders: usize,
    pub taken: usize,
    /// Journaled but packed again (an input changed, the pack is gone).
    pub repacked: usize,
    #[cfg(test)]
    recorded: usize,
}

impl Resume {
    /// Before the jobs (after the plans and the session): writes the base line and reads earlier journals. `packed`:
    /// the entry holds one pack per bundle (`D2R_CAST_PACKED`); without it nothing is journaled or taken.
    pub fn begin(input: &Inputs, out: &Outputs, packed: bool) -> Self {
        let mut r = Self { done: BTreeMap::new(), journal: false, folders: 0, taken: 0, repacked: 0, #[cfg(test)] recorded: 0 };
        if !packed {
            return r;
        }
        let base: serde_json::Map<String, Value> = input.reads_now().into_iter().map(|(k, (s, d))| (k, json!([s, d]))).collect();
        let base = Value::Object(base);
        r.journal = out.journal(&json!({ "base": base }).to_string()).unwrap_or(false);
        for dir in out.resume_dirs() {
            let Ok(text) = std::fs::read_to_string(dir.join(JOURNAL)) else { continue };
            let mut lines = text.lines();
            if lines.next().and_then(|l| serde_json::from_str::<Value>(l).ok()).is_none_or(|v| v["base"] != base) {
                continue;
            }
            r.folders += 1;
            for l in lines {
                // a torn last line (the process ended while writing it) or the end of the valid lines
                let Ok(v) = serde_json::from_str::<Value>(l) else { break };
                if v.get("incomplete").is_some() {
                    break;
                }
                if let Some(name) = v["name"].as_str() {
                    r.done.entry(name.to_string()).or_insert_with(|| (dir.clone(), v.clone()));
                }
            }
        }
        r
    }

    /// While the jobs run: whether reads outside a job scope must be watched (the journal is written).
    pub fn journaling(&self) -> bool {
        self.journal
    }

    /// The journaled job of bundle `name`, taken into this conversion (`(records, journal_row)`), or `None`: pack it.
    pub fn take(&mut self, input: &Inputs, out: &mut Outputs, s: &crate::prepared::packaging::Session<'_, '_>, name: &str) -> Option<(usize, Value)> {
        let (dir, v) = self.done.get(name)?.clone();
        let r = (|| -> Option<usize> {
            let records = usize::try_from(v["records"].as_u64()?).ok()?;
            let (size, sha) = (v["size"].as_u64()?, v["sha"].as_str()?);
            let mut textures = Vec::new();
            let mut native_textures = Vec::new();
            for n in v["notes"].as_array()? {
                let s = n.as_str()?;
                if let Some(t) = s.strip_prefix("texture:") {
                    textures.push(t);
                } else if let Some(t) = s.strip_prefix("native-texture:") {
                    native_textures.push(t);
                } else {
                    return None;
                }
            }
            for r in v["reads"].as_array()? {
                let (key, want) = (r[0].as_str()?, (r[1].as_u64()?, r[2].as_str()?.to_string()));
                if input.recorded(key).is_none() {
                    input.game_opt(key.strip_prefix("game:")?).ok()?;
                }
                if input.recorded(key)? != want {
                    return None;
                }
            }
            if !out.link_published(name, &dir.join(name), size, sha, input.full_check()).ok()? {
                return None;
            }
            for t in textures {
                let _ = s.texture(t);
            }
            for t in native_textures {
                let _ = s.native_texture_shared(t);
            }
            Some(records)
        })();
        match r {
            Some(n) => {
                self.taken += 1;
                if self.journal {
                    let _ = out.journal(&v.to_string());
                }
                Some((n, v))
            }
            None => {
                self.repacked += 1;
                None
            }
        }
    }

    /// Writes a pre-built journal line (e.g. from cross-entry reuse) so an interrupted
    /// upgrade resumes without re-checking already linked bundles.
    pub fn journal_row(&self, out: &Outputs, row: &Value) {
        if self.journal {
            let _ = out.journal(&row.to_string());
        }
    }

    /// After bundle `name` of a packed job is written: its journal line (nothing once the journal ended).
    pub fn record(&mut self, input: &Inputs, out: &Outputs, name: &str, records: usize, job: &JobReads) {
        if !self.journal {
            return;
        }
        if let Some(key) = input.unscoped() {
            let _ = out.journal(&json!({ "incomplete": key }).to_string());
            self.journal = false;
            return;
        }
        let Some((size, sha)) = out.streamed(name) else { return };
        let mut reads = Vec::with_capacity(job.reads.len());
        for k in &job.reads {
            // an input this conversion has no record of: the job is not journaled (packed again next time)
            let Some((s, d)) = input.recorded(k) else { return };
            reads.push(json!([k, s, d]));
        }
        let _ = out.journal(&json!({ "name": name, "size": size, "sha": sha, "records": records, "reads": reads, "notes": job.notes }).to_string());
        #[cfg(test)]
        {
            self.recorded += 1;
            if self.recorded >= tests::KILL_AFTER.load(std::sync::atomic::Ordering::SeqCst) {
                panic!("resume test: the process ends after {} journaled bundles", self.recorded);
            }
        }
    }

    /// The console line after the jobs.
    pub fn line(&self, jobs: usize) -> String {
        format!(
            "906 cast resume: {} of {jobs} bundles taken from {} unfinished conversion(s), {} journaled but packed again; this conversion {} (D2R_PREPARED_RESUME=0: no journal)",
            self.taken,
            self.folders,
            self.repacked,
            if self.journal { "journals its bundles" } else { "does not journal (ended or off)" }
        )
    }
}

/// Cross-entry incremental reuse of unchanged cast bundles and textures from prior
/// published `cast-sorc@*` entries.
pub struct Reuse {
    /// Prior published entries of `cast-sorc` (newest first) for texture linking.
    donors: Vec<PublishedDonor>,
    /// Candidate bundle rows keyed by `(bundle_name, job_sig)` -> `(donor_index, manifest_row)`.
    bundles: BTreeMap<(String, String), (usize, Value)>,
    /// Manifest header written into `MANIFEST` on publish.
    header: Value,
    /// Number of prior published entries whose `pack_env` and shader bins matched.
    matched_donors: usize,
    pub taken: usize,
    pub missed: usize,
    enabled: bool,
}

impl Reuse {
    /// Scans prior published entries of `kind` whose `MANIFEST` matches `pack_env` and shader bins.
    pub fn begin(input: &Inputs, out: &Outputs, kind: &str, packed: bool, pack_env: &str) -> Self {
        let shaders: serde_json::Map<String, Value> = input
            .reads_now()
            .into_iter()
            .filter(|(k, _)| k.starts_with("game:data/hd/shaders/"))
            .map(|(k, (s, d))| (k, json!([s, d])))
            .collect();
        let header = json!({ "schema": MANIFEST_SCHEMA, "pack_env": pack_env, "shaders": shaders });
        let enabled = packed && out.streaming() && cast_reuse_on();
        let mut r = Self {
            donors: Vec::new(),
            bundles: BTreeMap::new(),
            header,
            matched_donors: 0,
            taken: 0,
            missed: 0,
            enabled,
        };
        if !enabled {
            return r;
        }
        r.donors = input.published_with_meta(kind, None, DONOR_LIMIT);
        for (idx, donor) in r.donors.iter().enumerate() {
            if !donor.outputs.contains_key(MANIFEST) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(donor.dir.join(MANIFEST)) else { continue };
            let mut lines = text.lines();
            let Some(h) = lines.next().and_then(|l| serde_json::from_str::<Value>(l).ok()) else { continue };
            if h["schema"] != MANIFEST_SCHEMA || h["pack_env"].as_str() != Some(pack_env) || h["shaders"] != r.header["shaders"] {
                continue;
            }
            r.matched_donors += 1;
            for line in lines {
                let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
                let (Some(name), Some(sig)) = (v["name"].as_str(), v["sig"].as_str()) else { continue };
                if !donor.outputs.contains_key(name) {
                    continue;
                }
                r.bundles.entry((name.to_owned(), sig.to_owned())).or_insert((idx, v));
            }
        }
        r
    }

    pub fn tex_donors(&self) -> &[PublishedDonor] {
        if self.enabled { &self.donors } else { &[] }
    }

    /// Tries to hard-link bundle `name` with signature `sig` from a matching prior published entry.
    pub fn take(&mut self, input: &Inputs, out: &mut Outputs, s: &crate::prepared::packaging::Session<'_, '_>, name: &str, sig: &str) -> Option<(usize, Value)> {
        if !self.enabled {
            return None;
        }
        let &(donor_idx, ref v) = self.bundles.get(&(name.to_owned(), sig.to_owned()))?;
        let v = v.clone();
        let donor = &self.donors[donor_idx];
        let r = (|| -> Option<usize> {
            let records = usize::try_from(v["records"].as_u64()?).ok()?;
            let (size, sha) = (v["size"].as_u64()?, v["sha"].as_str()?);
            if donor.outputs.get(name).is_none_or(|(s, d)| *s != size || d != sha) {
                return None;
            }
            let mut textures = Vec::new();
            let mut native_textures = Vec::new();
            for n in v["notes"].as_array()? {
                let s = n.as_str()?;
                if let Some(t) = s.strip_prefix("texture:") {
                    textures.push(t);
                } else if let Some(t) = s.strip_prefix("native-texture:") {
                    native_textures.push(t);
                } else {
                    return None;
                }
            }
            for read in v["reads"].as_array()? {
                let (key, want_sz, want_sha) = (read[0].as_str()?, read[1].as_u64()?, read[2].as_str()?);
                if !input.confirm_game(key, (want_sz, want_sha), &donor.keys).ok()? {
                    return None;
                }
            }
            if !out.link_published(name, &donor.dir.join(name), size, sha, input.full_check()).ok()? {
                return None;
            }
            for t in textures {
                let _ = s.texture(t);
            }
            for t in native_textures {
                let _ = s.native_texture_shared(t);
            }
            Some(records)
        })();
        match r {
            Some(n) => {
                self.taken += 1;
                Some((n, v))
            }
            None => {
                self.missed += 1;
                None
            }
        }
    }

    /// Builds a manifest row for a freshly packed bundle (or `None` if `sig` is `None` or an input is missing).
    pub fn make_row(&self, input: &Inputs, out: &Outputs, name: &str, sig: Option<&str>, records: usize, job: &JobReads) -> Option<Value> {
        let sig = sig?;
        let (size, sha) = out.streamed(name)?;
        let mut reads = Vec::with_capacity(job.reads.len());
        for k in &job.reads {
            let (s, d) = input.recorded(k)?;
            reads.push(json!([k, s, d]));
        }
        Some(json!({
            "name": name,
            "sig": sig,
            "size": size,
            "sha": sha,
            "records": records,
            "reads": reads,
            "notes": job.notes,
        }))
    }

    /// Serializes `MANIFEST` (header + deterministic job rows).
    pub fn encode_manifest(&self, rows: &[Option<Value>]) -> Vec<u8> {
        let mut out = String::new();
        out.push_str(&self.header.to_string());
        out.push('\n');
        for row in rows.iter().flatten() {
            out.push_str(&row.to_string());
            out.push('\n');
        }
        out.into_bytes()
    }

    pub fn line(&self, jobs: usize, tex_linked: usize, tex_decoded: usize) -> String {
        format!(
            "906 cast reuse: {} of {jobs} bundles linked from {} prior published entry(ies) ({} missed), {} packed; textures {} linked, {} decoded ({CAST_REUSE_ENV}=0 off)",
            self.taken,
            self.matched_donors,
            self.missed,
            jobs.saturating_sub(self.taken),
            tex_linked,
            tex_decoded,
        )
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::cast::{admitted, CastSorc, EXTRACTED};
    use d2r_assets::prepared::{Cache, ExtractedRoots, Mode};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicUsize;

    /// The test's kill point: `record` panics after this many journaled bundles (a killed process: nothing cleans up).
    pub(crate) static KILL_AFTER: AtomicUsize = AtomicUsize::new(usize::MAX);

    fn repo() -> PathBuf {
        std::env::var("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
    }

    /// CPU test (installed data, `D2R_ROOT`): a cast conversion killed after 40 bundles (one worker, as a process
    /// ending mid-conversion: its folder and journal stay) resumes in the next conversion (parallel workers), which
    /// takes those 40 and publishes the same files (names, sizes, SHA-256) as an uninterrupted conversion.
    #[test]
    #[ignore = "converts the installed cast programs three times (D2R_ROOT)"]
    fn resume_stopped_conversion_resumes_to_the_same_entry() {
        const KILL: usize = 40;
        let base = std::env::temp_dir().join(format!("resume-cast-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = ExtractedRoots(vec![repo().join(EXTRACTED)]);
        let p = CastSorc(admitted());
        // 1. killed after KILL bundles (one worker: the panic leaves the job loop at once)
        let a = Cache::open(&base.join("a"), Mode::On).unwrap();
        // SAFETY: test-only; no other thread of this test binary reads it while it changes (run this test alone)
        unsafe { std::env::set_var(super::super::cast::CAST_WORKERS_ENV, "1") };
        KILL_AFTER.store(KILL, std::sync::atomic::Ordering::SeqCst);
        let t = std::time::Instant::now();
        let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| a.ensure(&p, &src)));
        eprintln!("resume test: killed conversion ran {:.1} s", t.elapsed().as_secs_f64());
        assert!(killed.is_err(), "the conversion ended at the kill point");
        KILL_AFTER.store(usize::MAX, std::sync::atomic::Ordering::SeqCst);
        unsafe { std::env::remove_var(super::super::cast::CAST_WORKERS_ENV) };
        // 2. the next start resumes
        let t = std::time::Instant::now();
        let resumed = a.ensure(&p, &src).unwrap();
        eprintln!("resume test: resumed conversion {:.1} s", t.elapsed().as_secs_f64());
        // 3. an uninterrupted conversion in its own cache
        let b = Cache::open(&base.join("b"), Mode::On).unwrap();
        let t = std::time::Instant::now();
        let straight = b.ensure(&p, &src).unwrap();
        eprintln!("resume test: uninterrupted conversion {:.1} s", t.elapsed().as_secs_f64());
        let differ: Vec<&String> = resumed.files.keys().chain(straight.files.keys()).filter(|n| resumed.files.get(*n) != straight.files.get(*n)).collect();
        assert!(differ.is_empty(), "{} files differ: {:?}", differ.len(), &differ[..differ.len().min(8)]);
        assert!(!resumed.dir.join(d2r_assets::prepared::JOURNAL).exists());
        eprintln!("resume test: {} files identical", resumed.files.len());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Off-switch parsing and `packaging::job_sig` sensitivity / incomplete-host guard.
    #[test]
    fn cast_reuse_switch_and_sig() {
        use crate::prepared::packaging::{job_sig, EffectFlight, SimulationHost, PackOptions, EffectSimulation, EffectSpec};
        use std::sync::Arc;
        assert!(super::cast_reuse_value(None));
        assert!(super::cast_reuse_value(Some("1")));
        assert!(super::cast_reuse_value(Some("")));
        assert!(!super::cast_reuse_value(Some("0")));
        assert!(!super::cast_reuse_value(Some(" 0 ")));

        let spec = EffectSpec {
            key: "test".into(),
            source: "data/hd/vfx/particles/test.particles".into(),
            frames: 600,
            sim: Default::default(),
            soft_ps: true,
            atlas_screen_aligned: false,
            lit: false,
            withhold_capsule_quads: false,
        };
        let host = SimulationHost(Arc::new(EffectFlight {
            sim: Default::default(),
            velocity: [0., 0., 10.],
            q: [0., 0., 0., 1.],
            range_s: Some(1.0),
        }));
        let opt = PackOptions { host: Some(host), axial_quads: true, variant_seeds: 32, ..Default::default() };
        let s0 = job_sig(&spec, &opt).expect("Flight has complete_label");
        let s1 = job_sig(&EffectSpec { lit: true, ..spec.clone() }, &opt).unwrap();
        let s2 = job_sig(&spec, &PackOptions { omit_liquid: true, ..opt.clone() }).unwrap();
        assert_ne!(s0, s1);
        assert_ne!(s0, s2);

        struct IncompleteHost;
        impl EffectSimulation for IncompleteHost {
            fn instance(&self, _: Arc<d2r_particles::pvm::EffectProgram>) -> Result<d2r_particles::pvm::EffectInstance, String> {
                Err("unused".into())
            }
            fn label(&self) -> String { "incomplete".into() }
        }
        let opt_inc = PackOptions { host: Some(SimulationHost(Arc::new(IncompleteHost))), ..opt };
        assert!(job_sig(&spec, &opt_inc).is_none(), "incomplete host is never eligible for cross-entry reuse");
    }

    /// loadperf CPU test (installed data): adding a skill changes `CastSorc`'s entry identity,
    /// yet cross-entry reuse links unchanged bundles & textures from the prior published entry and
    /// produces the exact same output files (names, sizes, SHA-256) as a fresh conversion.
    #[test]
    #[ignore = "packs a small installed skill subset twice (D2R_ROOT)"]
    fn reuse_cross_entry_matches_fresh_cast_entry() {
        let base = std::env::temp_dir().join(format!("reuse-cast-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = ExtractedRoots(vec![repo().join(EXTRACTED)]);
        let a = Cache::open(&base.join("a"), Mode::On).unwrap();
        let t0 = std::time::Instant::now();
        let e1 = a.ensure(&CastSorc(vec![36, 38]), &src).unwrap();
        let dt1 = t0.elapsed().as_secs_f64();
        assert!(e1.files.contains_key(super::MANIFEST));
        let t1 = std::time::Instant::now();
        let e2 = a.ensure(&CastSorc(vec![36, 38, 39]), &src).unwrap();
        let dt2 = t1.elapsed().as_secs_f64();
        assert_ne!(e1.dir, e2.dir, "added skill creates a distinct identity folder");
        let b = Cache::open(&base.join("b"), Mode::On).unwrap();
        let t2 = std::time::Instant::now();
        let fresh = b.ensure(&CastSorc(vec![36, 38, 39]), &src).unwrap();
        let dt3 = t2.elapsed().as_secs_f64();
        let differ: Vec<&String> = e2.files.keys().chain(fresh.files.keys()).filter(|n| e2.files.get(*n) != fresh.files.get(*n)).collect();
        assert!(differ.is_empty(), "{} files differ: {:?}", differ.len(), &differ[..differ.len().min(8)]);
        eprintln!("reuse test: {} files bit-identical (base {:.2} s, incremental {:.2} s vs fresh {:.2} s)", e2.files.len(), dt1, dt2, dt3);
        let _ = std::fs::remove_dir_all(&base);
    }
}
