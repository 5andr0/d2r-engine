//! Live skull trails from the installed `.particles` programs (replaces the recorded 168
//! bundles `fx-149f5000000{0..3}` as the frame source of a flying skull).
//!
//! What runs: the original skull missile programs (`skull::SKULL_BUNDLES`) in the Rust pvm
//! with the probe host profile (`d2r_particles::pvm::probe_host`, the run flags of the 168 skull
//! captures: native seed slot rule, missile 40 frames at 25 Hz, the mask-107 world-to-local history,
//! equal birth, source orientation with native axis selector 0, no scene hit, source identities).
//! Frames are packaged per scene record by the unchanged 862-builder port (`NativeEffect::frames`).
//! The static record data (geometry, textures, samplers, painted colours, softness, shader sources)
//! still comes from the 149 bundle folders through `skull::load_effect`.
//!
//! History rows (the `ChainMask11` owner history the probe feeds the world-to-local functions):
//! - `Recorded`: the D2MTX011 rows of the 168 captures (`flight-history22.bin`). With them the packaged
//!   frames are byte-identical to the recorded bundles (test `live_skull_matches_recorded_bundles`).
//! - live (`None`): rows from the instance's own previous/current owner pose (`OwnerHistory::from_poses`).
//!   Same semantics; the recorded file was rounded from f64 while the pose is f32, so the rows differ
//!   by 1 ulp in translation and the particle state diverges from frame 9 on (measured by
//!   `live_skull_pose_rows_difference`). This is the play mode (real owner motion).
//!
//! Owner motion: the caller sets the owner pose every 60 Hz frame before ticking. The 168 capture
//! owner moved `probe_host::skull_capture_owner_t` (22 u/s along +Z, identity rotation).
//!
//! Not covered (UNRESOLVED, withheld): the Standard model core (part 3, `omittedUnsupported149`), the
//! native generate recipe, the native mask-107 derivative and birth interpolation (not used by the
//! 168 captures).
use super::native_particles::NativeEffect;
use super::*;
use d2r_particles::pvm::EffectInstance;
use d2r_particles::pvm::probe_host::{self, OwnerHistory, ProbeHost};

/// The owner history rows of the 168 skull captures (repo-relative, game-derived, host only).
pub const SKULL_HISTORY: &str = "artifacts/oblivion-knight-effects149/staged-scene02/flight-history22.bin";
/// Frames of the 168 captures (60 Hz).
pub const SKULL_FRAMES: usize = 180;

/// One bound live skull program with the packaging of its recorded scene records.
pub struct LiveSkull {
    pub effect: Arc<NativeEffect>,
}
impl LiveSkull {
    /// Bind the original program `effect.key` under `source_root` (installed game or the 149 source copy).
    pub fn load(source_root: &Path, effect: Arc<ParticleEffect>) -> Result<Self> {
        let ne = NativeEffect::load(source_root, effect)?;
        need(!ne.program.probe_host_functions.is_empty(), "skull program without the probe host functions")?;
        Ok(Self { effect: Arc::new(ne) })
    }
    /// A new flight. `rows`: recorded history rows (parity with the 168 bundles) or `None` (live rows
    /// from the owner poses).
    pub fn start(&self, rows: Option<Vec<OwnerHistory>>) -> Result<EffectInstance> {
        EffectInstance::new_probe_host(self.effect.program.clone(), probe_host::skull_capture_config(), ProbeHost::skull_capture(rows)).map_err(|e| bad(format!("{}: {e:?}", self.effect.effect.key)))
    }
    /// Advance one 60 Hz frame with the owner at `t` / `q` (effect space) and package every scene record.
    pub fn step(&self, inst: &mut EffectInstance, t: [f32; 3], q: [f32; 4]) -> Result<Vec<ParticleFrame>> {
        inst.set_owner_pose(t, q);
        inst.tick_frame(1.0 / 60.0).map_err(|e| bad(format!("{} frame {}: {e:?}", self.effect.effect.key, inst.frame)))?;
        self.effect.frames(inst)
    }
}
/// History row source of a live skull set.
#[derive(Clone, Debug)]
pub enum Rows {
    /// The recorded 168 rows: frames equal the recorded bundles; flights older than the rows hold their last
    /// frame (the recorded tail_hold of `skull`).
    Recorded(Vec<OwnerHistory>),
    /// Rows from the owner poses (play mode): no frame limit.
    Poses,
}
/// One flight's simulation.
struct Flight {
    key: &'static str,
    inst: EffectInstance,
    /// Packaged frames of simulation frame `inst.frame - 1`.
    frames: Vec<ParticleFrame>,
}
/// Live skull flights of the streamer (`orbfly` hook in `skull::select`).
pub struct LiveSkulls {
    pub programs: BTreeMap<&'static str, LiveSkull>,
    pub rows: Rows,
    /// Most 60 Hz frames advanced per flight and render frame (bounded catch-up, native_particles rule).
    pub catch_up: usize,
    flights: BTreeMap<u64, Flight>,
    /// Flights whose instance failed: not restarted (the caller draws their recorded frames).
    failed: BTreeSet<u64>,
    pub errors: Vec<String>,
    pub ticks: u64,
    pub tick_ms: f64,
}
impl LiveSkulls {
    /// Bind every skull program of `catalogue` (the recorded scene records give the packaging layout).
    pub fn new(source_root: &Path, catalogue: &Catalogue, rows: Rows) -> Result<Self> {
        let mut programs = BTreeMap::new();
        for key in super::skull::skull_keys() {
            if let Some(effect) = catalogue.effects.get(key) {
                programs.insert(key, LiveSkull::load(source_root, effect.clone())?);
            }
        }
        need(!programs.is_empty(), "no skull program in the catalogue")?;
        Ok(Self { programs, rows, catch_up: 120, flights: BTreeMap::new(), failed: BTreeSet::new(), errors: Vec::new(), ticks: 0, tick_ms: 0.0 })
    }
    /// Drop the flights that are not in `ids` (landed or retired skulls).
    pub fn retain(&mut self, ids: &BTreeSet<u64>) {
        self.flights.retain(|id, _| ids.contains(id));
        self.failed.retain(|id| ids.contains(id));
    }
    /// [`Self::retain`] without building an id set (frame-loop form): keeps the flights for which `keep(id)`.
    pub fn retain_by(&mut self, keep: impl Fn(u64) -> bool) {
        self.flights.retain(|id, _| keep(*id));
        self.failed.retain(|id| keep(*id));
    }
    /// Simulation frame index whose packaged frames `frames` returns for a flight of `age_frames`.
    pub fn frame_of(&self, age_frames: usize) -> usize {
        match &self.rows {
            Rows::Recorded(r) => age_frames.min(r.len().saturating_sub(1)),
            Rows::Poses => age_frames,
        }
    }
    /// The packaged frames (one per scene record) of flight `id` at `age_frames`: starts the flight on
    /// first sight, then advances it (capture owner motion `probe_host::skull_capture_owner_t`, identity rotation)
    /// up to `frame_of(age_frames)`, at most `catch_up` ticks per call. `None` after an error (reported once
    /// in `errors`; the flight is dropped and not restarted while it flies, so the caller can draw its recorded
    /// frames instead).
    pub fn frames(&mut self, id: u64, key: &'static str, age_frames: usize) -> Option<&[ParticleFrame]> {
        if self.failed.contains(&id) {
            return None;
        }
        let target = self.frame_of(age_frames) as u64;
        if self.flights.get(&id).is_some_and(|f| f.key != key) {
            self.flights.remove(&id);
        }
        if !self.flights.contains_key(&id) {
            let program = self.programs.get(key)?;
            let rows = match &self.rows {
                Rows::Recorded(r) => Some(r.clone()),
                Rows::Poses => None,
            };
            match program.start(rows) {
                Ok(inst) => drop(self.flights.insert(id, Flight { key, inst, frames: Vec::new() })),
                Err(e) => {
                    self.failed.insert(id);
                    self.error(e);
                    return None;
                }
            }
        }
        let program = &self.programs[key];
        let flight = self.flights.get_mut(&id).unwrap();
        let t0 = std::time::Instant::now();
        let mut failed = None;
        for _ in 0..self.catch_up {
            if flight.inst.frame > target {
                break;
            }
            let n = flight.inst.frame;
            match program.step(&mut flight.inst, probe_host::skull_capture_owner_t(n), [0.0, 0.0, 0.0, 1.0]) {
                Ok(f) => flight.frames = f,
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
            self.ticks += 1;
        }
        self.tick_ms += t0.elapsed().as_secs_f64() * 1e3;
        if let Some(e) = failed {
            self.flights.remove(&id);
            self.failed.insert(id);
            self.error(e);
            return None;
        }
        let f = self.flights.get(&id)?;
        (!f.frames.is_empty()).then_some(&f.frames[..])
    }
    fn error(&mut self, e: Error) {
        if self.errors.len() < 16 {
            self.errors.push(e.to_string());
        }
    }
}
/// `SAMPLE` slot enable word (bytes 304..308 nonzero), the `ParticleRecord::enabled` rule for a live frame.
pub fn enabled(f: &ParticleFrame) -> bool {
    f.sample[304..308].iter().any(|b| *b != 0)
}

/// Rows of a run that may lack the recordings (package route): the recorded rows when
/// `SKULL_HISTORY` is under `repo`, else the pose rows. The label names the choice for the console.
pub fn rows_or_poses(repo: &Path) -> (Rows, &'static str) {
    match recorded_rows(repo) {
        Ok(r) => (Rows::Recorded(r), "recorded rows"),
        Err(_) => (Rows::Poses, "pose rows (recorded rows absent)"),
    }
}

/// The 168 capture simulation of one skull program, for a Preparer that packages the skull records from
/// the installed program (the gap of `packaging`, which builds plain `EffectInstance::new` instances that
/// refuse the skull programs). One `tick` = one 60 Hz host frame with the capture owner motion
/// (`probe_host::skull_capture_owner_t`, identity rotation); after it, package `inst` like `packaging` does, with
/// the input words of [`input_words`].
pub struct Capture {
    pub inst: EffectInstance,
}
impl Capture {
    /// `rows`: recorded history rows, or `None` for the pose rows (what a host without recordings has).
    pub fn new(program: Arc<d2r_particles::pvm::EffectProgram>, rows: Option<Vec<OwnerHistory>>) -> Result<Self> {
        let inst = EffectInstance::new_probe_host(program, probe_host::skull_capture_config(), ProbeHost::skull_capture(rows)).map_err(|e| bad(format!("skull capture: {e:?}")))?;
        Ok(Self { inst })
    }
    pub fn tick(&mut self) -> Result<()> {
        let n = self.inst.frame;
        self.inst.set_owner_pose(probe_host::skull_capture_owner_t(n), [0.0, 0.0, 0.0, 1.0]);
        self.inst.tick_frame(1.0 / 60.0).map_err(|e| bad(format!("skull capture frame {n}: {e:?}")))
    }
}
/// The [`Capture`] simulation as a `packaging` caller simulation (prep `EffectSimulation`): pose rows (a host
/// without recordings), the 168 capture owner motion before every tick.
struct Sim;
impl crate::prepared::packaging::EffectSimulation for Sim {
    fn instance(&self, program: Arc<d2r_particles::pvm::EffectProgram>) -> std::result::Result<EffectInstance, String> {
        Capture::new(program, None).map(|c| c.inst).map_err(|e| e.to_string())
    }
    fn before_frame(&self, inst: &mut EffectInstance, frame: usize) {
        debug_assert_eq!(inst.frame, frame as u64);
        inst.set_owner_pose(probe_host::skull_capture_owner_t(frame as u64), [0.0, 0.0, 0.0, 1.0]);
    }
    fn label(&self) -> String {
        "host skull live poses, owner 22 u/s +Z".into()
    }
}
/// `packaging::PackOptions::host` of the skull records (prep `pack_with`).
pub fn simulation_host() -> crate::prepared::packaging::SimulationHost {
    crate::prepared::packaging::SimulationHost(Arc::new(Sim))
}
/// Input words of one renderer input of a live particle (`ext` = its external registers), with the
/// `NativeEffect::frames` precedence: slot > constant > source identity (SelfID / ParentID,
/// `pvm::capture::source_identity_words`). `None` = unresolved (the row's `resolved` = false, words 0).
pub fn input_words(inp: &d2r_particles::pvm::capture::InputPlan, ext: &[d2r_particles::pvm::vm::Rv], identity: Option<(u64, u64)>) -> Option<[u32; 4]> {
    let slot = inp.slot.filter(|s| (*s as usize) < ext.len());
    match (slot, inp.constant, d2r_particles::pvm::capture::source_identity_words(inp, identity)) {
        (Some(s), _, _) => Some(ext[s as usize].l),
        (None, Some(k), _) => Some(k),
        (None, None, w) => w,
    }
}

/// One frame of the skull core (the `Diablo_Standard_Mesh` model renderer the 149 packager omitted): the
/// `D2COR149` row of `transforms_birth.py` (44 bytes: pos3, scale3, quat xyzw, u32 enabled).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoreRow {
    pub pos: [f32; 3],
    pub scale: [f32; 3],
    pub rot: [f32; 4],
    pub enabled: bool,
}
impl CoreRow {
    pub fn to_bytes(&self) -> [u8; 44] {
        let mut b = [0u8; 44];
        for (i, v) in self.pos.iter().chain(&self.scale).chain(&self.rot).enumerate() {
            b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        b[40..44].copy_from_slice(&(self.enabled as u32).to_le_bytes());
        b
    }
}
/// The core renderer of a skull program and its input plan. The rule is the one of
/// `transforms_birth.py` (the producer of the recorded core streams): first renderer whose
/// `FeatureSetPath` ends with `Diablo_Standard_Mesh.pkma` (effect.json record `particleIndex` 0, the
/// first live particle of its layer); of that renderer's unnamed resolved inputs, semantic 0 = position,
/// 1 = scale, 14 = orientation, 2 = enable (word 0 nonzero). Absent particle or no resolved input: pos 0,
/// scale 0, rot identity, disabled.
pub struct Core {
    pub layer: usize,
    pub renderer: usize,
    inputs: Vec<d2r_particles::pvm::capture::InputPlan>,
}
impl Core {
    pub fn find(program: &d2r_particles::pvm::EffectProgram) -> Result<Self> {
        let model = program.model();
        let plans = d2r_particles::pvm::capture::plan(program).map_err(|e| bad(format!("{e:?}")))?;
        for (li, lp) in program.layers.iter().enumerate() {
            let Some(cache) = model.objects.iter().find(|o| o.uid_is(&lp.source_uid)) else { continue };
            for (ri, rid) in cache.links("Renderers").into_iter().enumerate() {
                let Some(rr) = model.object(rid) else { continue };
                if rr.string("FeatureSetPath").ends_with("Diablo_Standard_Mesh.pkma") {
                    let inputs = plans[li].inputs.iter().filter(|i| i.renderer == ri && i.name.is_empty()).cloned().collect();
                    return Ok(Self { layer: li, renderer: ri, inputs });
                }
            }
        }
        Err(bad("skull program without a Diablo_Standard_Mesh renderer"))
    }
    pub fn row(&self, inst: &EffectInstance) -> CoreRow {
        let mut row = CoreRow { pos: [0.0; 3], scale: [0.0; 3], rot: [0.0, 0.0, 0.0, 1.0], enabled: false };
        let pool = &inst.pools[self.layer];
        let ec = pool.ext_count;
        let Some(pi) = pool.particles.iter().position(|p| !p.is_dead()) else { return row };
        let ext = &pool.ext[pi * ec..(pi + 1) * ec];
        let identity = pool.particles[pi].source_identity;
        let mut any = false;
        let mut enable = None;
        let f = |w: [u32; 4]| w.map(f32::from_bits);
        for inp in &self.inputs {
            let Some(w) = input_words(inp, ext, identity) else { continue };
            any = true;
            match inp.semantic {
                0 => row.pos = [f(w)[0], f(w)[1], f(w)[2]],
                1 => row.scale = [f(w)[0], f(w)[1], f(w)[2]],
                14 => row.rot = f(w),
                2 => enable = Some(w[0] != 0),
                _ => {}
            }
        }
        row.enabled = any && enable.unwrap_or(true);
        row
    }
}

/// The recorded history rows (`SKULL_HISTORY` under `repo`).
pub fn recorded_rows(repo: &Path) -> Result<Vec<OwnerHistory>> {
    let b = std::fs::read(repo.join(SKULL_HISTORY)).map_err(|_| bad(format!("missing input: {SKULL_HISTORY}")))?;
    probe_host::parse_history_d2mtx011(&b, SKULL_FRAMES).map_err(bad)
}

#[cfg(test)]
mod tests {
    use super::super::skull::{SKULL_BUNDLES, SKULL_SOURCE, load_effect};
    use super::*;
    fn repo() -> PathBuf {
        std::env::var("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
    }
    /// (record, frame, what) of every packaged frame that differs from the recorded store.
    /// Also: (enable-word mismatches, max |position diff| over frames where both are enabled).
    fn compare(rows: Option<Vec<OwnerHistory>>, key: &str) -> (usize, Vec<(u32, usize, String)>, f32, usize, f32) {
        compare_effect(rows, load_effect(key, &repo()).unwrap())
    }
    fn compare_effect(rows: Option<Vec<OwnerHistory>>, effect: Arc<crate::map_particles::ParticleEffect>) -> (usize, Vec<(u32, usize, String)>, f32, usize, f32) {
        let live = LiveSkull::load(&repo().join(SKULL_SOURCE), effect.clone()).unwrap();
        let mut inst = live.start(rows).unwrap();
        let (mut diffs, mut max_abs, mut checked, mut enable_diff, mut max_pos) = (Vec::new(), 0f32, 0, 0, 0f32);
        for f in 0..SKULL_FRAMES {
            let frames = live.step(&mut inst, probe_host::skull_capture_owner_t(f as u64), [0.0, 0.0, 0.0, 1.0]).unwrap();
            assert_eq!(frames.len(), effect.records.len());
            for (rec, fr) in effect.records.iter().zip(&frames) {
                checked += 1;
                let old = rec.store.frame(f).unwrap();
                let (eo, en) = (old.sample[304..308] != [0; 4], fr.sample[304..308] != [0; 4]);
                if eo != en {
                    enable_diff += 1;
                } else if eo {
                    for k in 0..3 {
                        let a = f32::from_le_bytes(old.sample[k * 4..k * 4 + 4].try_into().unwrap());
                        let b = f32::from_le_bytes(fr.sample[k * 4..k * 4 + 4].try_into().unwrap());
                        max_pos = max_pos.max((a - b).abs());
                    }
                }
                if old.sample[..] != fr.sample[..] {
                    for k in 0..SAMPLE / 4 {
                        let a = f32::from_le_bytes(old.sample[k * 4..k * 4 + 4].try_into().unwrap());
                        let b = f32::from_le_bytes(fr.sample[k * 4..k * 4 + 4].try_into().unwrap());
                        if a.is_finite() && b.is_finite() {
                            max_abs = max_abs.max((a - b).abs());
                        }
                    }
                    let first = (0..SAMPLE).find(|i| old.sample[*i] != fr.sample[*i]).unwrap();
                    diffs.push((rec.part, f, format!("sample byte {first}")));
                }
                if old.side.len() != fr.side.len() {
                    diffs.push((rec.part, f, format!("sidecar set {:?} vs {:?}", old.side.keys().collect::<Vec<_>>(), fr.side.keys().collect::<Vec<_>>())));
                }
                for (name, b) in &fr.side {
                    if old.side.get(name) != Some(b) {
                        diffs.push((rec.part, f, format!("{name}")));
                    }
                }
            }
        }
        (checked, diffs, max_abs, enable_diff, max_pos)
    }
    /// Package route: the prepared skull entry (orbfly `prepared::skull::Skulls`, frames captured
    /// by packaging with the pose rows) loaded without recordings. The live frames with the pose rows must equal the
    /// entry frames; the live frames with the recorded rows are reported against them (expected: the pose-row
    /// difference of `live_skull_pose_rows_difference`).
    #[test]
    #[ignore = "host inputs (D2R_ROOT with artifacts/ and .local/extracted); builds the prepared entry"]
    fn live_skull_matches_prepared_entry() {
        use crate::map_particles::skull::{Route, route_of};
        let _guard = crate::map_particles::skull::prepared_guard();
        let scratch = |tag: &str| {
            let d = std::env::temp_dir().join(format!("grass-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            d
        };
        let cache = d2r_assets::prepared::Cache::open(&scratch("entry"), d2r_assets::prepared::Mode::On).unwrap();
        let roots = d2r_assets::prepared::ExtractedRoots(vec![repo().join(SKULL_SOURCE), repo().join(".local/extracted")]);
        let entry = cache.ensure(&crate::prepared::skull::Skulls, &roots).unwrap();
        // Same empty root as the orbfly viewer test: only the source programs (softness input).
        let empty = scratch("empty-root");
        for (_, key, _) in SKULL_BUNDLES {
            let to = empty.join(SKULL_SOURCE).join(key);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(repo().join(SKULL_SOURCE).join(key), &to).unwrap();
        }
        if d2r_assets::prepared::install(std::slice::from_ref(&entry)).is_err() {
            eprintln!("prepared entries already installed in this process: skipped");
            return;
        }
        let rows = recorded_rows(&repo()).unwrap();
        for (_, key, _) in SKULL_BUNDLES {
            let effect = load_effect(key, &empty).unwrap();
            assert_eq!(route_of(&effect), Route::Prepared, "{key}");
            let (checked, diffs, ..) = compare_effect(None, effect.clone());
            eprintln!("{key}: poses vs entry: {checked} record frames, {} differ", diffs.len());
            let (_, rdiffs, max_abs, enable_diff, max_pos) = compare_effect(Some(rows.clone()), effect);
            let first = rdiffs.iter().map(|d| d.1).min();
            eprintln!("{key}: recorded rows vs entry: {} differ, first frame {first:?}, max |sample float diff| {max_abs}, enable differs {enable_diff}, max |position diff| {max_pos}", rdiffs.len());
            assert!(diffs.is_empty(), "{key}: first differences {:?}", &diffs[..diffs.len().min(12)]);
        }
    }
    /// CPU parity: live pvm frames with the recorded history rows equal the recorded 168 bundles,
    /// every scene record, sample and per-frame sidecar, 180 frames x 4 colours.
    /// `simulation_host()` drives the same simulation as `Capture::tick` (packaging calls before_frame, then tick_frame).
    #[test]
    #[ignore = "host inputs (D2R_ROOT with artifacts/)"]
    fn simulation_host_equals_capture() {
        let (_, key, _) = SKULL_BUNDLES[1];
        let bytes = d2r_assets::gamefiles::read_under(&repo().join(SKULL_SOURCE), key).unwrap();
        let program = Arc::new(d2r_particles::pvm::EffectProgram::bind(&bytes).unwrap());
        let h = simulation_host();
        let mut a = h.0.instance(program.clone()).unwrap();
        let mut b = Capture::new(program.clone(), None).unwrap();
        let core = Core::find(&program).unwrap();
        for f in 0..SKULL_FRAMES {
            h.0.before_frame(&mut a, f);
            a.tick_frame(1.0 / 60.0).unwrap();
            b.tick().unwrap();
            assert_eq!(core.row(&a), core.row(&b.inst), "frame {f}");
            for (pa, pb) in a.pools.iter().zip(&b.inst.pools) {
                assert_eq!(pa.particles.len(), pb.particles.len(), "frame {f}");
                assert!(pa.ext.iter().zip(&pb.ext).all(|(x, y)| x.l == y.l), "frame {f}");
            }
        }
        println!("host ({}) = Capture over {SKULL_FRAMES} frames", h.0.label());
    }
    /// orbfly core: `Core` rows of the capture simulation with the recorded rows equal the recorded
    /// core streams `staged-scene02/<colour>-transforms.bin` (D2COR149) for 180 frames; with the pose rows the
    /// difference is reported.
    #[test]
    #[ignore = "host inputs (D2R_ROOT with artifacts/)"]
    fn core_matches_recorded_streams() {
        let rows = recorded_rows(&repo()).unwrap();
        for ((_, key, _), colour) in SKULL_BUNDLES.iter().zip(["ice", "fire", "poison", "unholy"]) {
            let rec = std::fs::read(repo().join(format!("artifacts/oblivion-knight-effects149/staged-scene02/{colour}-transforms.bin"))).unwrap();
            assert_eq!(&rec[..8], b"D2COR149");
            let n = u32::from_le_bytes(rec[8..12].try_into().unwrap()) as usize;
            assert_eq!(n, SKULL_FRAMES);
            let bytes = d2r_assets::gamefiles::read_under(&repo().join(SKULL_SOURCE), key).unwrap();
            let program = Arc::new(d2r_particles::pvm::EffectProgram::bind(&bytes).unwrap());
            let core = Core::find(&program).unwrap();
            for (label, r) in [("recorded", Some(rows.clone())), ("poses", None)] {
                let mut c = Capture::new(program.clone(), r).unwrap();
                let (mut differ, mut first, mut max) = (0, None, 0f32);
                for f in 0..n {
                    c.tick().unwrap();
                    let row = core.row(&c.inst);
                    let want = &rec[12 + f * 44..12 + f * 44 + 44];
                    if row.to_bytes()[..] != want[..] {
                        differ += 1;
                        first.get_or_insert(f);
                        for k in 0..10 {
                            let a = f32::from_le_bytes(want[k * 4..k * 4 + 4].try_into().unwrap());
                            let b = f32::from_le_bytes(row.to_bytes()[k * 4..k * 4 + 4].try_into().unwrap());
                            max = max.max((a - b).abs());
                        }
                    }
                }
                println!("{colour} core layer {} renderer {} {label}: {differ}/{n} frames differ (first {first:?}, max {max:e})", core.layer, core.renderer);
                if label == "recorded" {
                    assert_eq!(differ, 0, "{colour}");
                }
            }
        }
    }
    #[test]
    #[ignore = "reads the 149 skull bundles, sources and history (host only); CPU only"]
    fn live_skull_matches_recorded_bundles() {
        let rows = recorded_rows(&repo()).unwrap();
        for (_, key, _) in SKULL_BUNDLES {
            let (checked, diffs, ..) = compare(Some(rows.clone()), key);
            eprintln!("{key}: {checked} record frames, {} differ", diffs.len());
            assert!(diffs.is_empty(), "{key}: first differences {:?}", &diffs[..diffs.len().min(12)]);
        }
    }
    /// Live rows (from the f32 owner poses): measured difference to the recordings (reported, not asserted
    /// equal).
    #[test]
    #[ignore = "reads the 149 skull bundles and sources (host only); CPU only"]
    fn live_skull_pose_rows_difference() {
        for (_, key, _) in SKULL_BUNDLES {
            let (checked, diffs, max_abs, enable_diff, max_pos) = compare(None, key);
            let first = diffs.iter().map(|d| d.1).min();
            eprintln!("{key}: {checked} record frames, {} differ, first differing frame {first:?}, max |sample float diff| {max_abs}; enable word differs in {enable_diff}; max |position diff| where both drawn {max_pos}", diffs.len());
        }
    }
}
