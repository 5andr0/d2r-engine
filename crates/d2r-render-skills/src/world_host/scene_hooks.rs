//! world step 5c (monster): the Scene core's product calls through one host hook table. The d2r-es viewer
//! installs its functions at start (progress, monsters, bestiary_stage / bestiary_stone, classes,
//! audio); every call site, argument and order in the scene is unchanged. With no table installed (a host without
//! those products) each hook does nothing: no actor programs, no stage filter or specular, no sounds, and a start
//! wait joins its thread directly.
//! The item effect hooks (torch flame) run the engine copy (`item_fx`) in a hostless scene that opted
//! in (the connected client); without the opt-in they stay inert.

use crate::map_particles::{Catalogue, ParticleDraw, ParticleStreamer};
use crate::standard_rock_component::AuthoredFrame;
use std::path::Path;
use std::sync::OnceLock;

/// A stage floor specular light of this frame, applied to one terrain bank.
pub type StageSpecular = Box<dyn Fn(&mut [u8]) + Send + Sync>;

/// The host's functions (the viewer's in brackets).
pub struct SceneHooks {
    /// start: one wait round while a start thread runs (progress::wait_tick: the window keeps answering).
    pub wait_tick: fn(&str),
    /// Actor effect programs added to the particle catalogue (monsters::extend_catalogue_torch).
    pub extend_catalogue_actors: fn(&mut Catalogue, &Path),
    /// bestiary slice 6b: particle draws of this frame filtered (bestiary_stage::flames_off).
    pub filter_particle_draws: fn(&ParticleStreamer, &mut Vec<ParticleDraw>),
    /// classes: the avatars were loaded (classes::start: class list + start class load).
    pub avatars_loaded: fn(&Path, &wgpu::Limits),
    /// The stage floor specular light of this frame from the key light (called lazily) and the frame
    /// (bestiary_stage::reflection_anchor + bestiary_stone::floor_specular_light / preserve_specular_light).
    pub stage_specular: fn(&dyn Fn() -> Option<[f32; 3]>, &AuthoredFrame) -> Option<StageSpecular>,
    /// sound oloop: an EnvEffect object's mode (audio::object_mode).
    #[cfg(feature = "map-audio")]
    pub object_mode: fn(&str, u32),
    /// sound emitters: audio emitters of the resident pieces (audio::emitters).
    #[cfg(feature = "map-audio")]
    pub emitters: fn(&[i64], &dyn Fn(i64) -> Result<Option<std::sync::Arc<d2r_map::generation::assembled::AssembledPiece>>, String>, [f64; 3]),
    /// step 5d-1, load: the monster load of the scene (monsters::load_cows).
    pub load_cows: fn(&Path) -> Option<crate::map_cows::Cows>,
    /// step 5d-1, sr: the one NGX owner per device is on (live::ngx_owner_on).
    pub ngx_owner_on: fn() -> bool,
    /// step 5d-1, sr: DLSS SR evaluations keep failing; the run leaves SR (live::sr_failed).
    pub sr_failed: fn(&str, u32),
    /// step 5d-2, Scene::new: the frame watchdog found a hung frame (viewer: settle the stdout relay, exit 3).
    pub frame_hang: fn(),
    /// step 5d-2, Scene::new: the start orb set's map seed, the Sanctuary area seed (viewer: scene/reset.rs).
    pub orb_seed: fn() -> Option<u64>,
    /// step 5d-2, set_player: item effects of this step (monsters::item_fx_frame: torch flames).
    pub item_fx_frame: fn(&mut ParticleStreamer, &Path),
    /// step 5d-2, set_player: sound clock + level ambience (audio::tick).
    #[cfg(feature = "map-audio")]
    pub sound_tick: fn([f32; 3], f32),
    /// step 5d-2, set_player: footsteps of the run under a cast (audio::steps_layer).
    #[cfg(feature = "map-audio")]
    pub steps_layer: fn(&crate::map_avatar::Avatars, Option<(String, f32, f32)>),
    /// step 5d-2, set_player: skill sounds of a cast (audio::cast).
    #[cfg(feature = "map-audio")]
    pub sound_cast: fn(&crate::map_avatar::Avatars, &crate::map_avatar::PendingCast),
    /// step 5d-2, set_player: missile travel / wall hit sounds of this tick's casts (audio::cast_units).
    #[cfg(feature = "map-audio")]
    pub sound_cast_units: fn(),
}

static HOOKS: OnceLock<SceneHooks> = OnceLock::new();

/// Installs the host's table once, before the scene opens; false if one was installed.
pub fn install(hooks: SceneHooks) -> bool {
    HOOKS.set(hooks).is_ok()
}

/// One wait round; false without a host (the caller then joins its thread).
pub fn wait_tick(what: &str) -> bool {
    HOOKS.get().map(|h| (h.wait_tick)(what)).is_some()
}

pub fn extend_catalogue_actors(cat: &mut Catalogue, root: &Path) {
    if let Some(h) = HOOKS.get() {
        (h.extend_catalogue_actors)(cat, root)
    } else if super::item_fx::engine_item_fx_on() {
        super::item_fx::extend_catalogue_torch(cat, root) // Hostless (client) opt-in, engine torch flame
    }
}

pub fn filter_particle_draws(s: &ParticleStreamer, draws: &mut Vec<ParticleDraw>) {
    if let Some(h) = HOOKS.get() {
        (h.filter_particle_draws)(s, draws)
    }
}

pub fn avatars_loaded(root: &Path, limits: &wgpu::Limits) {
    if let Some(h) = HOOKS.get() {
        (h.avatars_loaded)(root, limits)
    }
}

pub fn stage_specular(key: &dyn Fn() -> Option<[f32; 3]>, frame: &AuthoredFrame) -> Option<StageSpecular> {
    HOOKS.get().and_then(|h| (h.stage_specular)(key, frame))
}

#[cfg(feature = "map-audio")]
pub fn object_mode(class: &str, mode: u32) {
    if let Some(h) = HOOKS.get() {
        (h.object_mode)(class, mode)
    }
}

#[cfg(feature = "map-audio")]
pub fn emitters(resident: &[i64], assembly: &dyn Fn(i64) -> Result<Option<std::sync::Arc<d2r_map::generation::assembled::AssembledPiece>>, String>, anchor: [f64; 3]) {
    if let Some(h) = HOOKS.get() {
        (h.emitters)(resident, assembly, anchor)
    }
}

/// The emitter sink of a scene without a host table: the connected client registers
/// its hosted sound (`audio::emitters_host`). Feature independent; a scene with a host table uses the table.
pub type HostlessEmitters = fn(&[i64], &dyn Fn(i64) -> Result<Option<std::sync::Arc<d2r_map::generation::assembled::AssembledPiece>>, String>, [f64; 3]);
static HOSTLESS_EMITTERS: OnceLock<HostlessEmitters> = OnceLock::new();

/// Registers the hostless emitter sink once; false if one was registered.
pub fn install_hostless_emitters(sink: HostlessEmitters) -> bool {
    HOSTLESS_EMITTERS.set(sink).is_ok()
}

/// The resident pieces' map emitters to the registered sink, only in a scene without a host table.
pub fn hostless_emitters(resident: &[i64], assembly: &dyn Fn(i64) -> Result<Option<std::sync::Arc<d2r_map::generation::assembled::AssembledPiece>>, String>, anchor: [f64; 3]) {
    if HOOKS.get().is_none() {
        if let Some(sink) = HOSTLESS_EMITTERS.get() {
            sink(resident, assembly, anchor)
        }
    }
}

/// EnvEffect object mode sink of a scene without a host table (bonfire / brazier loops).
pub type HostlessObjectMode = fn(&str, u32);
static HOSTLESS_OBJECT_MODE: OnceLock<HostlessObjectMode> = OnceLock::new();

/// Registers the hostless EnvEffect object mode sink once; false if one was registered.
pub fn install_hostless_object_mode(sink: HostlessObjectMode) -> bool {
    HOSTLESS_OBJECT_MODE.set(sink).is_ok()
}

/// Delivers an EnvEffect object's mode to the registered sink, only in a scene without a host table.
pub fn hostless_object_mode(class: &str, mode: u32) {
    if HOOKS.get().is_none() {
        if let Some(sink) = HOSTLESS_OBJECT_MODE.get() {
            sink(class, mode)
        }
    }
}

/// connected-client hero footstep sink of a scene without a host table (`audio::steps_host`).
pub type HostlessSteps = fn(&crate::map_actor::PlayerActor, Option<(String, f32, f32)>);
static HOSTLESS_STEPS: OnceLock<HostlessSteps> = OnceLock::new();

/// Registers the hostless hero footstep sink once; false if one was registered.
pub fn install_hostless_steps(sink: HostlessSteps) -> bool {
    HOSTLESS_STEPS.set(sink).is_ok()
}

/// Delivers the active hero's animation step tick to the registered sink, only in a scene without a host table.
pub fn hostless_steps(actor: &crate::map_actor::PlayerActor, layer: Option<(String, f32, f32)>) {
    if HOOKS.get().is_none() {
        if let Some(sink) = HOSTLESS_STEPS.get() {
            sink(actor, layer)
        }
    }
}

/// The animation sound sink of another player's drawn actor (`audio::peer_steps`): its player
/// unit id, actor and run layer.
pub type HostlessPeerSteps = fn(u32, &crate::map_actor::PlayerActor, Option<(String, f32, f32)>);
static HOSTLESS_PEER_STEPS: OnceLock<HostlessPeerSteps> = OnceLock::new();

/// Registers the other players' animation sound sink once; false if one was registered.
pub fn install_hostless_peer_steps(sink: HostlessPeerSteps) -> bool {
    HOSTLESS_PEER_STEPS.set(sink).is_ok()
}

/// Delivers another player's animation tick to the registered sink, only in a scene without a host table.
pub fn hostless_peer_steps(player: u32, actor: &crate::map_actor::PlayerActor, layer: Option<(String, f32, f32)>) {
    if HOOKS.get().is_none() {
        if let Some(sink) = HOSTLESS_PEER_STEPS.get() {
            sink(player, actor, layer)
        }
    }
}

/// No monsters without a host.
pub fn load_cows(root: &Path) -> Option<crate::map_cows::Cows> {
    HOOKS.get().and_then(|h| (h.load_cows)(root))
}

/// Off without a host (as a viewer built without dlss-nr).
pub fn ngx_owner_on() -> bool {
    HOOKS.get().is_some_and(|h| (h.ngx_owner_on)())
}

pub fn sr_failed(error: &str, in_a_row: u32) {
    if let Some(h) = HOOKS.get() {
        (h.sr_failed)(error, in_a_row)
    }
}

/// Without a host a hung frame ends the process with the viewer's exit code (3).
pub fn frame_hang() {
    match HOOKS.get() {
        Some(h) => (h.frame_hang)(),
        None => std::process::exit(3),
    }
}

pub fn orb_seed() -> Option<u64> {
    HOOKS.get().and_then(|h| (h.orb_seed)())
}

pub fn item_fx_frame(s: &mut ParticleStreamer, root: &Path) {
    if let Some(h) = HOOKS.get() {
        (h.item_fx_frame)(s, root)
    } else if super::item_fx::engine_item_fx_on() {
        super::item_fx::item_fx_frame(s, root) // Hostless (client) opt-in, engine torch flames
    }
}

#[cfg(feature = "map-audio")]
pub fn sound_tick(at: [f32; 3], dt: f32) {
    if let Some(h) = HOOKS.get() {
        (h.sound_tick)(at, dt)
    }
}

#[cfg(feature = "map-audio")]
pub fn steps_layer(avatars: &crate::map_avatar::Avatars, layer: Option<(String, f32, f32)>) {
    if let Some(h) = HOOKS.get() {
        (h.steps_layer)(avatars, layer)
    }
}

#[cfg(feature = "map-audio")]
pub fn sound_cast(avatars: &crate::map_avatar::Avatars, c: &crate::map_avatar::PendingCast) {
    if let Some(h) = HOOKS.get() {
        (h.sound_cast)(avatars, c)
    }
}

#[cfg(feature = "map-audio")]
pub fn sound_cast_units() {
    if let Some(h) = HOOKS.get() {
        (h.sound_cast_units)()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_host_every_hook_is_inert() {
        assert!(HOOKS.get().is_none());
        assert!(!wait_tick("start thread"));
        let mut cat = Catalogue { effects: Default::default() };
        extend_catalogue_actors(&mut cat, Path::new("."));
        assert!(cat.effects.is_empty());
        assert!(load_cows(Path::new(".")).is_none());
        assert!(!ngx_owner_on());
        assert!(orb_seed().is_none());
        sr_failed("test", 1);
        avatars_loaded(Path::new("."), &wgpu::Limits::default());
    }
}
