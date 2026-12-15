//! perfb early_particles (PF5 particle CPU, the join wait after the hair pass): the particle CPU work of a
//! frame (`particles_cpu`: set_environment + the particle update) runs on the early select worker,
//! chained to the select (`particles_select`), instead of on a second worker spawned after the unit
//! stage. The frame thread hands the worker the inputs once the terrain stage has finished them (the
//! drawn windows, their environment banks, the packed light grid); everything else the update reads
//! (camera, exposure, the selected draws, the streamer) is final when the select ends. Same functions,
//! same arguments, same order inside the particle state: the buffers written are the serial ones, only
//! the start moves earlier (beside the unit stage instead of after it).
//!
//! The Blessed Hammer Standard body reads the casts of the completed select step on the frame thread:
//! the worker sends them right after the select (`Hammer`), where the frame thread joined the
//! select before.
//!
//! Switches (ON by default): `D2R_PARTICLE_EARLY_START=0` = the bundles worker after the unit stage
//! (H14 behaviour). `D2R_PARTICLE_EARLY_START_AB=<n>`: alternating blocks of n frames, odd blocks off
//! (timing A/B in one launch). The early start needs the early select (`D2R_PARTICLE_EARLY_SELECT`) and
//! the particle overlap (`D2R_PARTICLE_OVERLAP`).
use super::*;
use std::sync::mpsc;

/// Whether this frame chains the particle work to the select worker (frame-trace epoch for the A/B).
pub fn on(epoch: u64) -> bool {
    static ON: std::sync::OnceLock<(bool, u64)> = std::sync::OnceLock::new();
    let (on, ab) = *ON.get_or_init(|| {
        let on = std::env::var_os("D2R_PARTICLE_EARLY_START").is_none_or(|v| v != "0");
        let ab = std::env::var("D2R_PARTICLE_EARLY_START_AB").ok().and_then(|v| v.parse::<u64>().ok()).filter(|n| *n > 0).unwrap_or(0);
        println!(
            "906 particles early: {} (particle CPU work chained to the select worker, inputs at the terrain stage end; D2R_PARTICLE_EARLY_START=0 = after the unit stage){}",
            if on { "ON" } else { "OFF" },
            if ab > 0 { format!("; A/B every {ab} frames (odd blocks off)") } else { String::new() }
        );
        (on, ab)
    });
    on && (ab == 0 || (epoch / ab) % 2 == 0)
}

/// The Blessed Hammer Standard bodies of the completed select step (`CastFx::hammer_body112`).
pub type Hammer = Vec<(&'static str, [f32; 16])>;
/// Pre-terrain particle payloads collected at the end of `particles_select`:
/// Standard model bodies and live `Diablo_Stencil_Mesh` mask instances.
pub type EarlyBodies = (Hammer, Vec<mp::stencil_mesh::StencilSample>);

/// The frame-thread inputs of `particles_cpu`, final at the end of the terrain stage.
pub struct Go<'s> {
    pub p_gpu: &'s mut mp::particle_gpu::MapParticlesGpu,
    pub p_lit_images: &'s mut bool,
    pub drawn: &'s [(String, u32)],
    pub frame_banks: &'s BTreeMap<String, Arc<Vec<u8>>>,
    pub light: Option<&'s crate::map_lights::LightGrid>,
}

pub type Out = Result<(Vec<mp::ParticleDraw>, mp::ParticleFrameStats, mp::particle_gpu::ParticleGpuStats), String>;

/// The chained worker: select, hand over the Hammer and stencil-mask casts, wait for the frame inputs, particle CPU work.
#[allow(clippy::too_many_arguments)]
pub fn chain<'s>(
    ps: &'s mut mp::ParticleStreamer,
    sync_stats: mp::ParticleFrameStats,
    bound: &'s BTreeMap<String, t::TerrainWindow>,
    env: &'s envm::MapEnvironment,
    root: &'s Path,
    device: &'s wgpu::Device,
    queue: &'s wgpu::Queue,
    f: &'s AuthoredFrame,
    now: f64,
    atmosphere_exposure: f32,
    unit_at: Option<[f32; 3]>,
    hammer_tx: mpsc::Sender<EarlyBodies>,
    go_rx: mpsc::Receiver<Go<'s>>,
) -> Out {
    let selected = particles_select(ps, sync_stats.clone(), env, root, f, now, unit_at);
    crate::timeline::ev("early_select_end", 0); // timing only
    let hammer: Hammer = ps.casts.iter().flat_map(mp::cast::CastFx::standard_bodies).collect();
    let stencil = mp::stencil_mesh::collect_samples(ps, root);
    let _ = hammer_tx.send((hammer, stencil));
    let Ok(go) = go_rx.recv() else {
        return Err("906 early: the frame thread left the frame before the particle inputs".into());
    };
    crate::timeline::ev("early_update_start", 0); // timing only
    let belt = crate::frame_upload::worker_belt_on(); // cast-stability 1212 HOOK: the worker's own belt
    if belt {
        crate::frame_upload::begin_worker(device, 1 << 20);
    }
    let out = particles_cpu(ps, go.p_gpu, go.p_lit_images, bound, env, root, go.drawn, go.frame_banks, go.light, device, queue, f, now, atmosphere_exposure, unit_at, &sync_stats, Some(selected)).map_err(|e| e.to_string());
    if belt {
        crate::frame_upload::pause_worker();
    }
    crate::timeline::ev("early_update_end", 0); // timing only
    out
}
