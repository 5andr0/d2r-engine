//! Simulation of the two decal-bearing skill 74 missiles. The cast owns their spawn,
//! motion, orientation, lifetime and clock. Geometry is supplied by the world scene.
use d2r_particles::pvm::{capture, set::root_word_policy, EffectInstance, EffectProgram};
use crate::{
    classfx::corpse_explosion,
    corpse::CorpseHandle,
    map_particle_decals as pd,
    map_particles::{cast, castapi::EffectUnit, diablo::heading_quat, mat, translate},
};
use std::{collections::BTreeMap, path::Path, sync::{mpsc::Receiver, Arc}};

pub struct Source {
    program: Arc<EffectProgram>,
    plans: Vec<capture::LayerPlan>,
    pub renderers: Vec<pd::DecalRenderer>,
}

impl Source {
    pub fn load(extracted: &Path, path: &str) -> Result<Self, String> {
        let bytes = d2r_assets::gamefiles::read_under(extracted, path).map_err(|e| e.to_string())?;
        let program = Arc::new(EffectProgram::bind(&bytes).map_err(|e| e.to_string())?);
        if !program.unresolved_functions.is_empty() {
            return Err(format!("unresolved particle functions {:?}", program.unresolved_functions));
        }
        let plans = capture::plan(&program).map_err(|e| e.to_string())?;
        let renderers = pd::decal_renderers(&program, &plans)?;
        if renderers.is_empty() { return Err("program has no source decal renderer".into()); }
        Ok(Self { program, plans, renderers })
    }
}

struct Missile {
    source: Arc<Source>,
    death: CorpseHandle,
    serial: u64,
    unit: EffectUnit,
    instance: EffectInstance,
    start: f64,
    ticks: usize,
    deadline: f64,
    traced: usize,
}

impl Missile {
    fn new(source: Arc<Source>, unit: EffectUnit, release: f64, serial: u64, death: CorpseHandle) -> Result<Self, String> {
        let (frames, hz) = unit.missile_frames.ok_or("missing blood missile clock")?;
        if hz != crate::map_particles::diablo::CLASSIC_HZ || !unit.hide_at_end || unit.track.is_some() || !unit.host_ints.is_empty() {
            return Err("unsupported blood missile lifetime or owner inputs".into());
        }
        let seed = unit.seed.unwrap_or_else(|| root_word_policy(&unit.program, serial));
        let mut cfg = cast::missile_instance_config(seed, serial, frames);
        // The droplet layer queries contacts. Its events do not drive the projected pool.
        cfg.no_scene_hit = true;
        // Client do 2 owns the renewal while visible. These two installed graphs read
        // effect.isRunning and have no missile-frame attributes.
        if source.program.layers.iter().any(|l| ["__a_MissileFrames", "__a_MissileSlowFactor", "__a_MissileCurrentFrame"]
            .iter().any(|name| l.binding(name).is_some())) {
            return Err("unqualified missile attributes for view-renewed blood".into());
        }
        cfg.missile_frames = None;
        let instance = cast::new_instance(source.program.clone(), cfg).map_err(|e| e.0)?;
        let start = release + f64::from(unit.delay_s);
        let deadline = start + f64::from(unit.life_s);
        Ok(Self { source, death, serial, unit, instance, start, ticks: 0, deadline, traced: 0 })
    }

    fn advance(&mut self, now: f64, view: &pd::M4, projection: &pd::M4, height: u32) -> Result<bool, String> {
        let elapsed = (now - self.start) as f32;
        if elapsed < 0. { return Ok(true); }
        let (motion, _) = self.unit.motion.path(elapsed);
        let owner = std::array::from_fn(|i| self.unit.anchor[i] + motion[i]);
        if now > self.deadline { return Ok(false); }
        if owner_in_view(owner, view, projection, height) {
            self.deadline = now + f64::from(self.unit.life_s);
        }
        self.instance.set_view(d2r_particles::pvm::runtime::ViewInput { view: mat(&translate(self.unit.anchor), view) });
        let (due, _) = cast::ticks_due(elapsed, self.ticks);
        for tick in self.ticks..due {
            let age = tick as f32 / 60.;
            let (offset, dir) = self.unit.motion.path(age);
            let rotation = self.unit.motion.rotation_at(age).unwrap_or_else(|| heading_quat(dir));
            self.instance.set_owner_pose(std::array::from_fn(|i| offset[i] + self.unit.offset[i]), rotation);
            self.instance.set_owner_velocity(dir.map(|v| v * self.unit.motion.speed_at(age)));
            self.instance.tick_frame(1. / 60.).map_err(|e| e.0)?;
        }
        self.ticks = due;
        Ok(true)
    }
}

/// Client do 2 renews the clock inside its screen rectangle, including 64 units
/// below the bottom. Project the travelling missile origin through the live HD camera.
/// Exact correspondence of the classic rectangle with this HD viewport remains unverified.
fn owner_in_view(owner: [f32;3], view: &pd::M4, projection: &pd::M4, height: u32) -> bool {
    if height == 0 { return false; }
    let clip = glam::Mat4::from_cols_array(projection) * glam::Mat4::from_cols_array(view)
        * glam::Vec3::from_array(owner).extend(1.);
    clip.is_finite() && clip.w > 0. && clip.x.abs() <= clip.w && clip.y <= clip.w
        && clip.y >= -(1. + 128. / height as f32) * clip.w
}

struct CritterDecal {
    source: Arc<Source>,
    serial: u64,
    program: String,
    anchor: [f32; 3],
    facing: f32,
    instance: EffectInstance,
    start: f64,
    ticks: usize,
    deadline: f64,
}

impl CritterDecal {
    fn new(source: Arc<Source>, program: String, anchor: [f32; 3], facing: f32, now: f64, serial: u64) -> Result<Self, String> {
        let seed = root_word_policy(&program, serial);
        let mut cfg = cast::missile_instance_config(seed, serial, 300.0);
        cfg.no_scene_hit = true;
        cfg.missile_frames = None;
        let instance = cast::new_instance(source.program.clone(), cfg).map_err(|e| e.0)?;
        Ok(Self { source, serial, program, anchor, facing, instance, start: now, ticks: 0, deadline: now + 18.0 })
    }

    fn advance(&mut self, now: f64, view: &pd::M4) -> Result<bool, String> {
        let elapsed = (now - self.start) as f32;
        if elapsed < 0. {
            return Ok(true);
        }
        if now > self.deadline {
            return Ok(false);
        }
        self.instance.set_view(d2r_particles::pvm::runtime::ViewInput { view: mat(&translate(self.anchor), view) });
        let (due, _) = cast::ticks_due(elapsed, self.ticks);
        let dir = [self.facing.cos(), 0.0, self.facing.sin()];
        let rotation = heading_quat(dir);
        for tick in self.ticks..due {
            let age = tick as f32 / 60.;
            self.instance.set_owner_pose([0.0; 3], rotation);
            self.instance.set_owner_velocity([0.0; 3]);
            // Stop emitting new splash decals after the initial squish burst while letting existing pools stay & fade.
            if age >= 0.1 {
                self.instance.set_effect_running(false);
            }
            self.instance.tick_frame(1. / 60.).map_err(|e| e.0)?;
        }
        self.ticks = due;
        Ok(true)
    }
}

pub struct Blood {
    incoming: Receiver<(CorpseHandle, f64, Vec<EffectUnit>)>,
    sources: BTreeMap<String, Option<Arc<Source>>>,
    missiles: Vec<Missile>,
    critters: Vec<CritterDecal>,
    serial: u64,
}

impl Blood {
    pub fn new() -> Self {
        Self { incoming: corpse_explosion::subscribe_blood(), sources: BTreeMap::new(), missiles: Vec::new(), critters: Vec::new(), serial: 0 }
    }

    pub fn clear(&mut self) {
        self.incoming.try_iter().for_each(drop);
        let _ = super::ambient_critters::take_splatters();
        self.missiles.clear();
        self.critters.clear();
    }

    pub fn sample(&mut self, extracted: &Path, now: f64, view: &pd::M4, projection: &pd::M4, height: u32,
        mut collect: impl FnMut(CorpseHandle, u64, u64, &str, &[pd::DecalRenderer], &[pd::DecalSample], pd::M4)) {
        for (death, release, units) in self.incoming.try_iter() {
            for unit in units {
                let source = self.sources.entry(unit.program.clone()).or_insert_with(|| {
                    Source::load(extracted, &unit.program).map(Arc::new).map_err(|e| eprintln!("906 blood decal {} withheld: {e}", unit.program)).ok()
                });
                if let Some(source) = source {
                    self.serial += 1;
                    match Missile::new(source.clone(), unit, release, self.serial, death) {
                        Ok(m) => {
                            println!("906 blood decal {} started (release {release:.3})", m.unit.program);
                            self.missiles.push(m)
                        }
                        Err(e) => eprintln!("906 blood decal {death:?} withheld: {e}"),
                    }
                }
            }
        }
        for (program, anchor, facing) in super::ambient_critters::take_splatters() {
            let source = self.sources.entry(program.clone()).or_insert_with(|| {
                Source::load(extracted, &program)
                    .map(Arc::new)
                    .map_err(|e| eprintln!("906 critter squish decal {program} withheld: {e}"))
                    .ok()
            });
            if let Some(source) = source {
                self.serial += 1;
                match CritterDecal::new(source.clone(), program.clone(), anchor, facing, now, self.serial) {
                    Ok(c) => {
                        if self.critters.len() >= 16 {
                            self.critters.remove(0);
                        }
                        println!("world critter squish decal {program} spawned at [{:.1}, {:.1}, {:.1}] (Diablo_Decal.pkma, D2R_CRITTER_SPLATTER_FX=0 off)", anchor[0], anchor[1], anchor[2]);
                        self.critters.push(c);
                    }
                    Err(e) => eprintln!("906 critter squish decal {program} withheld: {e}"),
                }
            }
        }
        self.missiles.retain_mut(|m| match m.advance(now, view, projection, height) {
            Ok(true) => {
                let samples = pd::decal_samples(&m.instance, &m.source.plans, &m.source.renderers);
                if let Some(&at) = [30, 120, 270].get(m.traced).filter(|&&at| m.ticks >= at) {
                    m.traced += 1;
                    let first = samples.first().map(|s| format!("{:?}", s.inputs));
                    println!("906 blood decal {} tick {at}: anchor {:?}, {} sample(s), first {}", m.serial, m.unit.anchor, samples.len(), first.as_deref().unwrap_or("none"));
                }
                collect(m.death, m.serial, m.instance.frame, &m.unit.program, &m.source.renderers, &samples, translate(m.unit.anchor));
                true
            }
            Ok(false) => false,
            Err(e) => { eprintln!("906 blood decal {} withheld: {e}", m.unit.program); false }
        });
        self.critters.retain_mut(|c| match c.advance(now, view) {
            Ok(true) => {
                let samples = pd::decal_samples(&c.instance, &c.source.plans, &c.source.renderers);
                collect(CorpseHandle { id: 0, death: 0 }, c.serial, c.instance.frame, &c.program, &c.source.renderers, &samples, translate(c.anchor));
                true
            }
            Ok(false) => false,
            Err(e) => { eprintln!("906 critter squish decal {} withheld: {e}", c.program); false }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diagnostic print (CPU): the layers, renderers and event slots of the Corpse Explosion blood decal program and
    /// of the guts program, and the live decal samples and liquid droplet heights of one blood missile run with and
    /// without scene hits.
    #[test]
    #[ignore = "reads the installed Corpse Explosion programs; diagnostic print"]
    fn installed_ce_blood_program_probe() {
        let Some(_gf) = d2r_assets::gamefiles::init_from_env().ok().flatten() else {
            panic!("D2R_GAME_FILES not set");
        };
        let extracted = Path::new(".");
        for path in [
            "data/hd/vfx/particles/missiles/blood_large_02/vfx_BloodLarge_2.particles",
            "data/hd/vfx/particles/missiles/corpse_explode_guts/vfx_corpse_explosion.particles",
        ] {
            let bytes = d2r_assets::gamefiles::read_under(extracted, path).unwrap();
            let program = Arc::new(EffectProgram::bind(&bytes).unwrap());
            let model = program.model();
            for (li, lp) in program.layers.iter().enumerate() {
                let classes: Vec<i32> = lp.renderers.iter().map(|r| r.class).collect();
                println!("CEPROBE {path} layer {li} uid {} renderer classes {classes:?} events {:?} kicked {:?}", lp.source_uid, lp.event_externals,
                    lp.kicked_events.iter().map(|k| k.channel.clone()).collect::<Vec<_>>());
            }
            let effect = model.objects.iter().find(|o| o.kind == "CParticleEffect").unwrap();
            let graph = effect.links("LayerGraphCompileCaches").into_iter().filter_map(|u| model.object(u))
                .find(|o| o.kind == "CLayerGraphCompileCache" && o.string("BuildVersionName") == "PC")
                .or_else(|| effect.link("LayerGraphCompileCache").and_then(|u| model.object(u)))
                .or_else(|| effect.links("LayerGraphCompileCaches").into_iter().filter_map(|u| model.object(u)).find(|o| o.kind == "CLayerGraphCompileCache"))
                .unwrap();
            let mut evs = graph.links("EventSlots");
            if evs.is_empty() { evs = graph.uints("EventSlots"); }
            for (g, u) in evs.iter().enumerate() {
                if let Some(e) = model.object(*u) {
                    println!("CEPROBE {path} event {g} {} parent {:?} layers {:?} broad {:?}", e.string("EventName"), e.int("ParentLayerSlot"), e.uints("LayerTargets"), e.uints("BroadTargets"));
                }
            }
            let plans = capture::plan(&program).unwrap();
            let renderers = pd::decal_renderers(&program, &plans).unwrap();
            println!("CEPROBE {path} decal renderers {}", renderers.len());
            let liquids: Vec<_> = crate::map_particles::liquid::liquid_renderers(&program).into_iter()
                .filter_map(|(l, r)| crate::map_particles::liquid::Renderer::bind(&plans, l, r, false, None)
                    .or_else(|_| crate::map_particles::liquid::Renderer::bind(&plans, l, r, true, None)).ok()).collect();
            for scene_hit in [false, true] {
                let mut cfg = cast::missile_instance_config(root_word_policy(path, 1), 1, 128.0);
                cfg.no_scene_hit = !scene_hit;
                cfg.missile_frames = None;
                let mut inst = cast::new_instance(program.clone(), cfg).unwrap();
                let id = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
                inst.set_view(d2r_particles::pvm::runtime::ViewInput { view: id });
                let mut rows = Vec::new();
                for tick in 1..=180 {
                    inst.set_owner_pose([0., 2., 0.], [0., 0., 0., 1.]);
                    inst.set_owner_velocity([0.; 3]);
                    inst.tick_frame(1. / 60.).unwrap();
                    if ![1, 3, 6, 10, 15, 20, 30, 45, 60, 90, 120, 180].contains(&tick) { continue; }
                    let alive: Vec<usize> = inst.pools.iter().map(|p| p.particles.iter().filter(|x| !x.is_dead()).count()).collect();
                    let samples = pd::decal_samples(&inst, &plans, &renderers);
                    let decals: Vec<String> = samples.iter().take(6).map(|s| format!("L{} p{:?} s{:?} thr{:.3}", s.layer,
                        s.inputs.position.map(|v| (v * 100.).round() / 100.), s.inputs.size.map(|v| (v * 100.).round() / 100.), s.inputs.threshold_value)).collect();
                    let mut drops = Vec::new();
                    for l in &liquids {
                        l.rows(&inst, &mut rows).unwrap();
                        let ys: Vec<f32> = rows.iter().map(|r| (r.position[1] * 100.).round() / 100.).collect();
                        drops.push(format!("L{} n{} y{:?}", l.layer, rows.len(), &ys[..ys.len().min(8)]));
                    }
                    println!("CEPROBE {path} scene_hit {scene_hit} tick {tick}: alive {alive:?}; decals {} {decals:?}; liquid {drops:?}", samples.len());
                }
            }
        }
    }

    #[test]
    #[ignore = "loads all 6 authentic CASC critter squish Diablo_Decal.pkma programs and verifies live decal emission"]
    fn installed_critter_squish_decals_emit_samples() {
        let _gf = d2r_assets::gamefiles::require();
        let extracted = Path::new(".");
        let id_m4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
        let programs = [
            "data/hd/vfx/particles/character/enemy/rat/death/vfx_critter_death_blood_squish.particles",
            "data/hd/vfx/particles/character/enemy/scorpion/death/vfx_scorpionr_death_ichor_squish_small.particles",
            "data/hd/vfx/particles/character/enemy/bug/Death/vfx_bug_deadstate_blood_squish.particles",
            "data/hd/vfx/particles/character/enemy/larva/death/vfx_critter_death_ichor_squish.particles",
            "data/hd/vfx/particles/character/enemy/maggot/death/vfx_critter_death_ichor_squish_small.particles",
            "data/hd/vfx/particles/character/enemy/snake/death/vfx_critter_deadstate_ichor_squish_small.particles",
        ];
        for (i, p) in programs.iter().enumerate() {
            let src = Arc::new(Source::load(extracted, p).unwrap_or_else(|e| panic!("{p}: {e}")));
            let mut dec = CritterDecal::new(src.clone(), (*p).into(), [0.0; 3], 0.0, 0.0, i as u64 + 1).unwrap();
            assert!(dec.advance(0.2, &id_m4).unwrap());
            let samples = pd::decal_samples(&dec.instance, &src.plans, &src.renderers);
            println!("CRITTER_DECAL {p}: renderers={} live_samples={}", src.renderers.len(), samples.len());
            assert!(!samples.is_empty(), "{p}: expected live decal samples after 0.2s");
        }
    }
}
