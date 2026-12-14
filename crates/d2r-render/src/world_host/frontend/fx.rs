//! The particle programs the front-end stage presets place, packed by the camp rules.
//!
//! `data/hd/env/preset/ui/charactercreate.json` places five VFX programs (the campfire, clouds, ground fog, gusts and
//! snow). The generated window reports them as `unresolved_effects` because no catalogue holds them. This module
//! packs them into their own prepared entry with the camp options (packaging: soft records, painted meshes, axial
//! and capsule quads; the FastLit/FullLit variant per renderer when lit) and adds them to the particle catalogue
//! while the front-end stage is open ([`enable`]; `D2R_FRONTEND_FX=0` keeps them out). The map catalogue and
//! the camp entries are unchanged.
//!
//! The chosen create heroes' clip effect programs ([`super::hero_fx`], set by [`set_hero_programs`] before the
//! catalogue is built) pack into the same entry under the cast pack rules of the monster clip effects (monfx:
//! `diabclip::clip_plan`, `cast::missile_pack_spec` / `missile_pack_options`, the cast base
//! options), one bundle per program.
//!
//! The campfire's particle Light layers join the camp fire lights ([`is_fire_program`], camp HOOK) under the
//! camp rule: HYPOTHESIS that they reach the map light grid although `Light.IncludeInLightGrid` is 0.
use crate::map_particles::{Catalogue, ParticleEffect};
use crate::prepared::packaging;
use d2r_assets::prepared::{self, Inputs, Outputs, Preparer};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// (installed program, bundle key). All are environment placements of the create preset (no object owner).
pub const PROGRAMS: [(&str, &str); 5] = [
    ("data/hd/vfx/particles/env/ui/vfx_character_create_fire.particles", "1300createfire"),
    ("data/hd/vfx/particles/env/ui/fx_uicharactercreate_clouds.particles", "1300createclouds"),
    ("data/hd/vfx/particles/env/ui/fx_uicharactercreate_fog_10x10.particles", "1300createfog"),
    ("data/hd/vfx/particles/env/ui/fx_uicharactercreate_gusts_30x30.particles", "1300creategusts"),
    ("data/hd/vfx/particles/env/ui/fx_uicharactercreate_snow_30x30.particles", "1300createsnow"),
];
/// (installed program, bundle key) of the character select act preset (`frontendact2.json`): its VFX rows outside
/// [`PROGRAMS`] and the camp set (`fx_ambienthaze_low_10x10` and `vfx_tikitorch1_opened` come from the camp
/// programs; SOURCE: installed preset, CPU test `installed_presets_need_no_map_particles`). Packed with the create
/// programs' environment rule (HOST POLICY); a stage loads only the programs its preset places.
pub const ACT_PROGRAMS: [(&str, &str); 26] = [
    ("data/hd/vfx/particles/env/common/generic/fx_ambienthaze_30x30.particles", "1300act_ambienthaze_30x30"),
    ("data/hd/vfx/particles/env/common/generic/fx_floorhaze_20x20.particles", "1300act_floorhaze_20x20"),
    ("data/hd/vfx/particles/env/common/generic/vfx_candle_light_lrg.particles", "1300act_candle_light_lrg"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact1_clouds.particles", "1300act_act1_clouds"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact1_leaves_30x30.particles", "1300act_act1_leaves_30x30"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact1_motes_30x30.particles", "1300act_act1_motes_30x30"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact2_birds_30x30.particles", "1300act_act2_birds_30x30"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact2_clouds.particles", "1300act_act2_clouds"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact2_fog_10x10.particles", "1300act_act2_fog_10x10"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact2_gusts_30x30.particles", "1300act_act2_gusts_30x30"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact2_haze_10x10.particles", "1300act_act2_haze_10x10"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact2_motes_30x30.particles", "1300act_act2_motes_30x30"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact2_sand_30x30.particles", "1300act_act2_sand_30x30"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact3_clouds.particles", "1300act_act3_clouds"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact3_fog.particles", "1300act_act3_fog"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact3_gnats.particles", "1300act_act3_gnats"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact3_mist.particles", "1300act_act3_mist"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact3_motes.particles", "1300act_act3_motes"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact4_clouds.particles", "1300act_act4_clouds"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact4_haze.particles", "1300act_act4_haze"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact4_lava.particles", "1300act_act4_lava"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact4_motes.particles", "1300act_act4_motes"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact5_clouds.particles", "1300act_act5_clouds"),
    ("data/hd/vfx/particles/env/ui/fx_uifrontendact5_motes.particles", "1300act_act5_motes"),
    ("data/hd/vfx/particles/env/ui/vfx_character_select_act1_fire.particles", "1300act_character_select_act1_fire"),
    ("data/hd/vfx/particles/objects/braziers/sewer_torch/vfx_sewertorch_neutral.particles", "1300act_sewertorch_neutral"),
];
/// The program whose Light layers light the stage.
pub const FIRE: &str = "data/hd/vfx/particles/env/ui/vfx_character_create_fire.particles";
const REPORT: &str = "frontend-fx-report.json";
type PackReport = BTreeMap<String, Result<usize, String>>;

static ON: AtomicBool = AtomicBool::new(false);
/// The hero clip programs and their pack clock (s): the longest clip that plays them.
static HEROES: Mutex<Vec<(String, f32)>> = Mutex::new(Vec::new());
/// Plan keys of the hero clip programs (outside the skill ids and the monfx keys).
const HERO_KEY_BASE: u32 = 0x1300_c000;

/// Called by `FrontendScene::open` / `prepare` before the catalogue is built.
pub fn set_hero_programs(programs: Vec<(String, f32)>) {
    if let Ok(mut g) = HEROES.lock() {
        *g = programs;
    }
}

fn hero_programs() -> Vec<(String, f32)> {
    HEROES.lock().map(|g| g.clone()).unwrap_or_default()
}

/// The program-only plan of hero clip program `i` (bundle key `1137clip-<name>`).
fn hero_plan(i: usize, program: &str, clip_s: f32) -> crate::map_particles::cast::MissilePlan {
    crate::map_particles::castapi::diabclip::clip_plan(HERO_KEY_BASE + i as u32, "realm hero", program, clip_s)
}

/// Called by `FrontendScene::open` before the scene builds its catalogue.
pub fn enable() {
    ON.store(std::env::var("D2R_FRONTEND_FX").map_or(true, |v| v != "0"), Ordering::Relaxed);
}

/// Called after stage opening and scene work have stopped, also on an early open error.
pub(super) fn leave() {
    ON.store(false, Ordering::Release);
    HEROES.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The placed front-end programs whose installed files carry a GeometryLight renderer (`_pksi_vvAllocateLight`):
/// the create campfire, the select Act I campfire and the sewer torch (SOURCE: installed program files, CPU test
/// `light_programs_carry_light_layers`). `vfx_candle_light_lrg` carries one too but has no renderable samples, so
/// no instance spawns (light-only, UNRESOLVED here).
pub const LIGHT_PROGRAMS: [&str; 3] = [
    FIRE,
    "data/hd/vfx/particles/env/ui/vfx_character_select_act1_fire.particles",
    "data/hd/vfx/particles/objects/braziers/sewer_torch/vfx_sewertorch_neutral.particles",
];

/// Whether a live instance is a front-end fire (its Light layers become camp fire lights, the create campfire's rule;
/// GPU run 39: the select Act I campfire lit no ground without it).
pub fn is_fire_program(key: &str) -> bool {
    enabled() && LIGHT_PROGRAMS.contains(&key)
}

struct FrontendFx {
    lit: bool,
    heroes: Vec<(String, f32)>,
}

impl Preparer for FrontendFx {
    fn kind(&self) -> String {
        if self.lit { "frontend-fx-lit".into() } else { "frontend-fx".into() }
    }
    fn version(&self) -> u32 {
        6 // 6: native coordinate selector 0 for the effect axis builtins (fe_axes); 5: the original FastLit billboards of the ambient programs (fastlit); 4: the select act programs; 3: the hero clip programs; 2: the lit refusal reason in the report
    }
    fn label(&self) -> String {
        "front-end stage particles".into()
    }
    fn params(&self) -> Vec<u8> {
        let mut p = format!("{}{}", d2r_particles::pvm::bind::shape_frame_tag(), crate::prepared::packaging::pack_rev_tag()).into_bytes();
        for (program, clip_s) in &self.heroes {
            p.extend(format!(" {program}@{clip_s}").as_bytes());
        }
        p.extend(format!(" variants {}", crate::map_particles::cast::variant_seeds()).as_bytes());
        if !fastlit() {
            p.extend(b" fastlit1300-off");
        }
        if !fe_axes() {
            p.extend(b" fe-axes1300-off");
        }
        p
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
        let session = packaging::Session::new(input, "frontend")?;
        // fastlit: the preset's FastLit Uber billboards (floor haze mode 5, motes mode 2, ...) pack lit with
        // their original normals (PackOptions::cinematic_fastlit_billboards, the cinematic ambient preparer's
        // contract); without it the lit pack refused them and they drew UNLIT additive (the white floor-haze
        // stripes behind the select hero, GPU run 42).
        let options = packaging::PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, cinematic_fastlit_billboards: fastlit(), ..Default::default() };
        let mut report = PackReport::new();
        for &(source, key) in PROGRAMS.iter().chain(&ACT_PROGRAMS) {
            // The camp rule for environment programs: the reference seed, slots added as the reference adds them.
            // fe_axes: the native coordinate selector 0 (Y up) for effect.axis* / orientation builtins; the
            // reference Z-up mapping stood the floor-haze plane (axisUp as the mode-5 plane normal) on edge,
            // the residual column behind the select hero (run 44/45).
            let spec = packaging::EffectSpec {
                key: key.into(),
                source: source.into(),
                frames: 600,
                sim: InstanceConfig { seed: SeedPolicy::Reference, slot_rule: SlotRule::ReferenceAddsSlot, native_axes: fe_axes(), ..Default::default() },
                soft_ps: true,
                atlas_screen_aligned: true,
                lit: self.lit,
                withhold_capsule_quads: false,
            };
            let mut r = packaging::pack_with(&session, &spec, &options, out).map_err(|e| e.0);
            if let (Err(e), true) = (&r, self.lit) {
                report.insert(format!("{key}-lit-refused"), Err(e.clone()));
                // A program the lit pack refuses packs unlit in its own folder.
                let unlit = packaging::EffectSpec { key: format!("{key}-unlit"), lit: false, ..spec.clone() };
                r = packaging::pack_with(&session, &unlit, &options, out).map_err(|e| e.0).map_err(|e| format!("lit and unlit refused: {e}"));
                if r.is_ok() {
                    report.insert(format!("{key}-unlit"), r.clone());
                }
            }
            report.insert(key.into(), r);
            if d2r_assets::stop::requested() {
                return Err(d2r_assets::Error(d2r_assets::stop::STOPPED.into()));
            }
        }
        // The hero clip programs: the cast pack of a program-only clip plan (EffectFlight host at speed 0, the clip as
        // the missile clock), on the cast base options.
        let cast = packaging::PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, default_mesh_adapter: true, variant_seeds: crate::map_particles::cast::variant_seeds(), ..Default::default() };
        for (i, (program, clip_s)) in self.heroes.iter().enumerate() {
            let plan = hero_plan(i, program, *clip_s);
            let spec = crate::map_particles::cast::missile_pack_spec(&plan);
            let opt = crate::map_particles::cast::missile_pack_options(&spec, &plan, cast.clone());
            report.insert(spec.key.clone(), packaging::pack_with(&session, &spec, &opt, out).map_err(|e| e.0));
            if d2r_assets::stop::requested() {
                return Err(d2r_assets::Error(d2r_assets::stop::STOPPED.into()));
            }
        }
        session.write_textures(out)?;
        out.put(REPORT, serde_json::to_vec(&report).map_err(|e| d2r_assets::Error(e.to_string()))?)
    }
}

/// fastlit: the ambient programs' FastLit billboards pack lit (default on); `D2R_FE_FASTLIT=0` = the former
/// unlit fallback (its own cache entry).
pub fn fastlit() -> bool {
    std::env::var("D2R_FE_FASTLIT").map_or(true, |v| v != "0")
}

/// fe_axes: the environment programs read the effect axes in the native coordinate selector 0 (Y up: Up = owner
/// +Y, Forward = owner -Z), the only selector value the original initialises (default on);
/// `D2R_FE_AXES=0` = the former reference Z-up mapping (its own cache entry).
pub fn fe_axes() -> bool {
    std::env::var("D2R_FE_AXES").map_or(true, |v| v != "0")
}

/// A load started by [`start_preload`]: its inputs (lit, hero programs) and the loading thread.
type Preload = (bool, Vec<(String, f32)>, std::thread::JoinHandle<Result<Catalogue, String>>);

/// Owned by one StageScope, including a failed open.
#[derive(Default)]
pub(crate) struct StagePreload {
    job: Option<Preload>,
    /// Shared with the owner a running load was handed to ([`StagePreload::hand_over`]).
    panicked: std::sync::Arc<AtomicBool>,
    sealed: bool,
}

impl StagePreload {
    fn take(&mut self) -> Option<(bool, Vec<(String, f32)>, Result<Catalogue, String>)> {
        let (lit, heroes, handle) = self.job.take()?;
        let loaded = handle.join().unwrap_or_else(|_| {
            self.panicked.store(true, Ordering::Relaxed);
            Err("front-end FX preload thread panicked".into())
        });
        Some((lit, heroes, loaded))
    }

    /// The running load moves to the scene's particle start thread, which takes it into
    /// its catalogue; a panic of the load still reaches this owner's [`Self::finish`].
    pub(crate) fn hand_over(&mut self) -> StagePreload {
        StagePreload { job: self.job.take(), panicked: self.panicked.clone(), sealed: false }
    }

    pub(crate) fn finish(&mut self) -> Result<(), String> {
        self.sealed = true;
        drop(self.take());
        if self.panicked.load(Ordering::Relaxed) { Err("front-end FX preload thread panicked".into()) } else { Ok(()) }
    }
}

impl Drop for StagePreload {
    fn drop(&mut self) { drop(self.take()); }
}

/// Starts loading the front-end and hero programs on a thread (called by the stage open before the stages, the device
/// and the scene; [`extend_catalogue`] takes the result). `D2R_FE_FX_PRELOAD=0`: loaded in the catalogue.
pub(crate) fn start_preload(owner: &mut StagePreload, root: &Path, lit: bool) {
    if owner.sealed || owner.job.is_some() || !enabled() || std::env::var("D2R_FE_FX_PRELOAD").is_ok_and(|v| v == "0") {
        return;
    }
    let heroes = hero_programs();
    let (root, prep) = (root.to_path_buf(), FrontendFx { lit, heroes: heroes.clone() });
    let t = std::time::Instant::now();
    let spawned = std::thread::Builder::new().name("realm fx preload".into()).spawn(move || {
        let mut c = Catalogue { effects: BTreeMap::new() };
        let r = load(&mut c, &root, &prep).map(|()| c);
        println!("realm front-end particles preloaded in {:.1} s on a thread (D2R_FE_FX_PRELOAD=0 loads them in the catalogue)", t.elapsed().as_secs_f64());
        r
    });
    match spawned {
        Ok(h) => owner.job = Some((lit, heroes, h)),
        Err(e) => println!("realm front-end particle preload not started ({e})"),
    }
}

/// Adds the front-end programs to the start catalogue (gate off: nothing). Every failure withholds only its program.
pub fn extend_catalogue(catalogue: &mut Catalogue, root: &Path, lit: bool) {
    extend_with_preload(catalogue, root, lit, None);
}

pub(crate) fn extend_with_preload(catalogue: &mut Catalogue, root: &Path, lit: bool, owner: Option<&mut StagePreload>) {
    if !enabled() {
        return;
    }
    let prep = FrontendFx { lit, heroes: hero_programs() };
    // The preloaded programs when their inputs match this catalogue's (else they load here).
    let t = std::time::Instant::now();
    if let Some((plit, pheroes, loaded)) = owner.and_then(StagePreload::take) {
        match loaded {
            Ok(c) if plit == lit && pheroes == prep.heroes => {
                println!("realm front-end particles from the preload ({} programs, waited {:.1} s)", c.effects.len(), t.elapsed().as_secs_f64());
                for (k, e) in c.effects {
                    catalogue.effects.entry(k).or_insert(e);
                }
                return;
            }
            Ok(_) => println!("realm front-end particle preload unused (other inputs)"),
            Err(e) => println!("realm front-end particle preload failed ({e}); loading here"),
        }
    }
    if let Err(e) = load(catalogue, root, &prep) {
        println!("realm front-end particles WITHHELD (prepared entry {}: {e})", prep.kind());
    }
}

/// Packs (or finds) the prepared entry and loads it into a scratch catalogue: the programs that load.
pub fn warm(root: &Path, lit: bool) -> Result<usize, String> {
    let mut c = Catalogue { effects: BTreeMap::new() };
    load(&mut c, root, &FrontendFx { lit, heroes: hero_programs() })?;
    Ok(c.effects.len())
}

/// Bind front-end stage & hero clip particle programs directly in memory via `direct`
/// (zero `.d12`/`.pack`/`.png` writes). Off: `D2R_FE_DIRECT_PVM=0` (or `D2R_CAST_DIRECT_PVM=0`).
pub const DIRECT_PVM_ENV: &str = "D2R_FE_DIRECT_PVM";

pub fn direct_pvm_on() -> bool {
    packaging::direct::direct_pvm_on()
        && std::env::var(DIRECT_PVM_ENV).map_or(true, |v| v.trim() != "0")
}

fn load_direct(catalogue: &mut Catalogue, root: &Path, prep: &FrontendFx) -> Result<(), String> {
    use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
    use packaging::direct::{DirectSession, bind_direct_effect_in};

    let t0 = std::time::Instant::now();
    let legacy = root.join(".local/extracted");
    let session = DirectSession::shared(&legacy).map_err(|e| e.0)?;
    let placed = crate::stage_policy::placed_programs();
    let options = packaging::PackOptions {
        soft_all_records: true,
        painted_meshes: true,
        axial_quads: true,
        cinematic_fastlit_billboards: fastlit(),
        ..Default::default()
    };

    let mut env_jobs: Vec<(&'static str, &'static str)> = Vec::new();
    let mut unplaced = 0usize;
    for &(source, key) in PROGRAMS.iter().chain(&ACT_PROGRAMS) {
        if !placed.is_empty() && !placed.contains(source) {
            unplaced += 1;
            continue;
        }
        env_jobs.push((source, key));
    }

    let bind_env = |source: &'static str, key: &'static str| -> (Option<String>, bool, Result<std::sync::Arc<ParticleEffect>, String>) {
        let spec = packaging::EffectSpec {
            key: key.into(),
            source: source.into(),
            frames: 600,
            sim: InstanceConfig {
                seed: SeedPolicy::Reference,
                slot_rule: SlotRule::ReferenceAddsSlot,
                native_axes: fe_axes(),
                ..Default::default()
            },
            soft_ps: true,
            atlas_screen_aligned: true,
            lit: prep.lit,
            withhold_capsule_quads: false,
        };
        let mut note = None;
        let mut unlit = false;
        let mut r = bind_direct_effect_in(&session, &spec, &options, None, "frontend").map_err(|e| e.0);
        if let (Err(e), true) = (&r, prep.lit) {
            let name = source.rsplit('/').next().unwrap_or(source);
            note = Some(format!("realm front-end particle {name} packed UNLIT (lit pack refused: {e})"));
            let unlit_spec = packaging::EffectSpec { key: format!("{key}-unlit"), lit: false, ..spec };
            r = bind_direct_effect_in(&session, &unlit_spec, &options, None, "frontend")
                .map_err(|e| format!("lit and unlit refused: {}", e.0));
            if r.is_ok() {
                unlit = true;
            }
        }
        (note, unlit, r)
    };

    let threads = if std::env::var("D2R_FE_FX_PARALLEL").is_ok_and(|v| v.trim() == "0") {
        1
    } else {
        std::thread::available_parallelism().map_or(4, |n| n.get()).min(8).min(env_jobs.len()).max(1)
    };
    let mut results: Vec<Option<(Option<String>, bool, Result<std::sync::Arc<ParticleEffect>, String>)>> =
        (0..env_jobs.len()).map(|_| None).collect();
    if threads == 1 {
        for (i, &(src, key)) in env_jobs.iter().enumerate() {
            results[i] = Some(bind_env(src, key));
        }
    } else {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut parts: Vec<(usize, _)> = std::thread::scope(|s| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    s.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(&(src, key)) = env_jobs.get(i) else { break };
                            out.push((i, bind_env(src, key)));
                        }
                        out
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|w| {
                    w.join().unwrap_or_else(|_| {
                        crate::host_jobs::record_panic("front-end particle direct bind");
                        Vec::new()
                    })
                })
                .collect()
        });
        parts.sort_by_key(|p| p.0);
        for (i, r) in parts {
            results[i] = Some(r);
        }
    }

    let mut bound_env = 0usize;
    let mut templates = 0usize;
    for (&(source, _), res) in env_jobs.iter().zip(results) {
        let name = source.rsplit('/').next().unwrap_or(source);
        match res {
            Some((note, unlit, Ok(effect))) => {
                if let Some(note) = note {
                    println!("{note}");
                }
                let lit_n = effect.records.iter().filter(|r| r.files.contains_key("source-lit.d12")).count();
                templates += effect.records.len();
                bound_env += 1;
                println!(
                    "realm front-end particle {name} loaded direct ({} templates, {lit_n} lit{}, 0 disk files)",
                    effect.records.len(),
                    if unlit { ", packed UNLIT" } else { "" },
                );
                catalogue.effects.entry(source.into()).or_insert(effect);
            }
            Some((_, _, Err(e))) => println!("realm front-end particle {name} WITHHELD (direct: {e})"),
            None => println!("realm front-end particle {name} WITHHELD (direct thread panicked)"),
        }
    }
    if unplaced > 0 {
        println!("realm front-end particles: {unplaced} programs not placed by the open stages, not bound");
    }

    let cast = packaging::PackOptions {
        soft_all_records: true,
        painted_meshes: true,
        axial_quads: true,
        default_mesh_adapter: true,
        variant_seeds: crate::map_particles::cast::variant_seeds(),
        ..Default::default()
    };
    let hero_threads = if std::env::var("D2R_FE_HERO_FX_PAR").is_ok_and(|v| v.trim() == "0") {
        1
    } else {
        std::thread::available_parallelism().map_or(4, |n| n.get()).min(8).min(prep.heroes.len()).max(1)
    };
    let bind_hero = |i: usize, program: &str, clip_s: f32| -> Result<std::sync::Arc<ParticleEffect>, String> {
        let plan = hero_plan(i, program, clip_s);
        let spec = crate::map_particles::cast::missile_pack_spec(&plan);
        let opt = crate::map_particles::cast::missile_pack_options(&spec, &plan, cast.clone());
        bind_direct_effect_in(&session, &spec, &opt, None, "frontend").map_err(|e| e.0)
    };
    let mut hero_results: Vec<Option<Result<std::sync::Arc<ParticleEffect>, String>>> =
        (0..prep.heroes.len()).map(|_| None).collect();
    if hero_threads <= 1 {
        for (i, (program, clip_s)) in prep.heroes.iter().enumerate() {
            hero_results[i] = Some(bind_hero(i, program, *clip_s));
        }
    } else {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut parts: Vec<(usize, Result<std::sync::Arc<ParticleEffect>, String>)> = std::thread::scope(|s| {
            let workers: Vec<_> = (0..hero_threads)
                .map(|_| {
                    s.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some((program, clip_s)) = prep.heroes.get(i) else { break };
                            out.push((i, bind_hero(i, program, *clip_s)));
                        }
                        out
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|w| {
                    w.join().unwrap_or_else(|_| {
                        crate::host_jobs::record_panic("front-end hero particle direct bind");
                        Vec::new()
                    })
                })
                .collect()
        });
        parts.sort_by_key(|p| p.0);
        for (i, r) in parts {
            hero_results[i] = Some(r);
        }
    }
    let mut heroes = 0usize;
    for ((program, _), res) in prep.heroes.iter().zip(hero_results) {
        let name = program.rsplit('/').next().unwrap_or(program);
        match res {
            Some(Ok(effect)) => {
                templates += effect.records.len();
                catalogue.effects.entry(program.clone()).or_insert(effect);
                heroes += 1;
            }
            Some(Err(e)) => println!("realm hero particle {name} WITHHELD (direct: {e})"),
            None => println!("realm hero particle {name} WITHHELD (direct thread panicked)"),
        }
    }
    println!(
        "realm front-end particles direct: {bound_env} env + {heroes}/{} hero programs bound ({templates} templates, 0 disk files) in {:.0} ms ({DIRECT_PVM_ENV}=0: prepared {})",
        prep.heroes.len(),
        t0.elapsed().as_secs_f64() * 1000.0,
        prep.kind(),
    );
    Ok(())
}

fn load(catalogue: &mut Catalogue, root: &Path, prep: &FrontendFx) -> Result<(), String> {
    if direct_pvm_on() {
        return load_direct(catalogue, root, prep);
    }
    let cache = prepared::Cache::from_env().map_err(|e| e.0)?.ok_or("prepared cache disabled")?;
    let source = prepared::source_or(vec![root.join(".local/extracted")]);
    let entry = cache.ensure(prep, source.as_ref()).map_err(|e| e.0)?;
    let report: PackReport = serde_json::from_slice(&std::fs::read(entry.dir.join(REPORT)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    // Only the programs the open stages place (all when no stage was built, as in a bare warm).
    let placed = crate::stage_policy::placed_programs();
    let mut unplaced = 0;
    // The placed programs' bundles are read and checked side by side (0.7 s one after the
    // other in the profiled open); the catalogue takes them and the lines print in the old order.
    // D2R_FE_FX_PARALLEL=0: one after the other, as before.
    struct Job {
        source: &'static str,
        name: &'static str,
        records: usize,
        unlit: bool,
        note: Option<String>,
        bundle: std::path::PathBuf,
    }
    let mut steps: Vec<Result<Job, String>> = Vec::new();
    for &(source, key) in PROGRAMS.iter().chain(&ACT_PROGRAMS) {
        if !placed.is_empty() && !placed.contains(source) {
            unplaced += 1;
            continue;
        }
        let name = source.rsplit('/').next().unwrap_or(source);
        let records = match report.get(key) {
            Some(Ok(n)) => *n,
            Some(Err(e)) => {
                steps.push(Err(format!("realm front-end particle {name} WITHHELD (pack: {e})")));
                continue;
            }
            None => {
                steps.push(Err(format!("realm front-end particle {name} WITHHELD (no pack result)")));
                continue;
            }
        };
        let unlit = report.contains_key(&format!("{key}-unlit"));
        let note = match report.get(&format!("{key}-lit-refused")) {
            Some(Err(why)) => Some(format!("realm front-end particle {name} packed UNLIT (lit pack refused: {why})")),
            _ => None,
        };
        let bundle = entry.dir.join("bundles").join(if unlit { format!("fx-{key}-unlit") } else { format!("fx-{key}") });
        steps.push(Ok(Job { source, name, records, unlit, note, bundle }));
    }
    let load_one = |j: &Job| {
        ParticleEffect::load(j.source, &j.bundle, &entry.dir).map(|effect| {
            let refused = crate::world_host::camp::fx::refused_records(&effect, &j.bundle);
            (effect, refused)
        })
    };
    let jobs: Vec<&Job> = steps.iter().filter_map(|s| s.as_ref().ok()).collect();
    let threads = if std::env::var("D2R_FE_FX_PARALLEL").is_ok_and(|v| v.trim() == "0") { 1 } else { std::thread::available_parallelism().map_or(4, |n| n.get()).min(8).min(jobs.len()).max(1) };
    let loaded: Vec<Option<_>> = if threads == 1 {
        jobs.iter().map(|j| Some(load_one(j))).collect()
    } else {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut parts: Vec<(usize, _)> = std::thread::scope(|s| {
            let workers: Vec<_> = (0..threads).map(|_| s.spawn(|| {
                let mut out = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(j) = jobs.get(i) else { break };
                    out.push((i, load_one(j)));
                }
                out
            })).collect();
            workers.into_iter().flat_map(|w| w.join().unwrap_or_else(|_| {
                crate::host_jobs::record_panic("front-end particle bundle load");
                Vec::new()
            })).collect()
        });
        parts.sort_by_key(|p| p.0);
        let mut loaded: Vec<Option<_>> = jobs.iter().map(|_| None).collect();
        for (i, r) in parts {
            loaded[i] = Some(r);
        }
        loaded
    };
    drop(jobs);
    let mut loaded = loaded.into_iter();
    for step in steps {
        let j = match step {
            Ok(j) => j,
            Err(line) => {
                println!("{line}");
                continue;
            }
        };
        let name = j.name;
        if let Some(note) = &j.note {
            println!("{note}");
        }
        match loaded.next().flatten() {
            Some(Ok((effect, refused))) => {
                if refused.is_empty() {
                    let lit_n = effect.records.iter().filter(|r| r.files.contains_key("source-lit.d12")).count();
                    println!("realm front-end particle {name} loaded ({} records, {lit_n} lit{}, prepared {})", j.records, if j.unlit { ", packed UNLIT" } else { "" }, prep.kind());
                    catalogue.effects.entry(j.source.into()).or_insert(effect);
                } else {
                    println!("realm front-end particle {name} WITHHELD (records {} refused by the renderer: degenerate source axes)", refused.join(", "));
                }
            }
            Some(Err(e)) => println!("realm front-end particle {name} WITHHELD (bundle load: {e})"),
            None => println!("realm front-end particle {name} WITHHELD (bundle load: its thread panicked)"),
        }
    }
    if unplaced > 0 {
        println!("realm front-end particles: {unplaced} packed programs not placed by the open stages, not loaded");
    }
    let mut heroes = 0;
    for (i, (program, clip_s)) in prep.heroes.iter().enumerate() {
        let key = hero_plan(i, program, *clip_s).bundle_key();
        let name = program.rsplit('/').next().unwrap_or(program);
        match report.get(&key) {
            Some(Ok(_)) => {}
            Some(Err(e)) => {
                println!("realm hero particle {name} WITHHELD (pack: {e})");
                continue;
            }
            None => {
                println!("realm hero particle {name} WITHHELD (no pack result)");
                continue;
            }
        }
        let bundle = entry.dir.join("bundles").join(format!("fx-{key}"));
        match ParticleEffect::load(program, &bundle, &entry.dir) {
            Ok(effect) => {
                catalogue.effects.entry(program.clone()).or_insert(effect);
                heroes += 1;
            }
            Err(e) => println!("realm hero particle {name} WITHHELD (bundle load: {e})"),
        }
    }
    if !prep.heroes.is_empty() {
        println!("realm hero particles loaded: {heroes} of {} programs (prepared {})", prep.heroes.len(), prep.kind());
    }
    Ok(())
}

#[cfg(test)]
mod light_programs {
    use super::*;

    /// LIGHT_PROGRAMS is every packed front-end program whose installed file allocates a light, except the
    /// light-only candle (no renderable samples, no instance). Needs the game files.
    #[test]
    #[ignore]
    fn light_programs_carry_light_layers() {
        let root = std::env::var("D2R_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let _ = d2r_assets::gamefiles::init_from_env();
        let mut lit: Vec<&str> = PROGRAMS.iter().chain(&ACT_PROGRAMS).map(|p| p.0)
            .filter(|p| super::super::read(&root, p).expect("installed program").windows(21).any(|w| w == b"_pksi_vvAllocateLight"))
            .filter(|p| !p.ends_with("vfx_candle_light_lrg.particles"))
            .collect();
        lit.sort();
        let mut want = LIGHT_PROGRAMS.to_vec();
        want.sort();
        assert_eq!(lit, want);
    }
}
