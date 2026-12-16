//! Clean-room client-side presentation ragdoll and world physics solver.
//!
//! Inspired by **4Spartah**'s original **D2R Ragdoll Physics Mod**
//! (<https://www.nexusmods.com/diablo2resurrected/mods/1402>).
//!
//! Operates strictly on visual presentation transforms (monster skeleton bone palettes,
//! living hit-lean recoil, and non-structural world prop matrices) without altering server
//! simulation, wire traffic, or server-authoritative corpse tiles.
//!
//! When disabled (default), [`is_enabled`] short-circuits via a single relaxed atomic load
//! so unmodded runs incur zero overhead and zero visual change.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use d2r_animation::{Matrix, multiply};
pub use d2r_animation::Pose;
use d2r_assets::skeleton::Skeleton;
use glam::{Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Global fast-path toggle for presentation ragdoll and world physics.
static PHYSICS_ENABLED: AtomicBool = AtomicBool::new(false);

/// Process-wide presentation physics world shared between the mod runtime and renderer hooks.
static GLOBAL_WORLD: OnceLock<Mutex<PhysicsWorld>> = OnceLock::new();

fn global_mutex() -> &'static Mutex<PhysicsWorld> {
    GLOBAL_WORLD.get_or_init(|| Mutex::new(PhysicsWorld::new(PhysicsConfig::default())))
}

/// Returns `true` when presentation ragdoll and world physics are active.
///
/// Single relaxed atomic load on the hot path so disabled runs pay zero locking or allocation cost.
#[inline]
pub fn is_enabled() -> bool {
    PHYSICS_ENABLED.load(Ordering::Relaxed)
}

/// Enables or disables global presentation physics.
///
/// Turning physics off immediately resets all transient ragdolls, hit recoils, force fields,
/// and prop offsets so normal animations and static scenery restore cleanly on the next frame.
pub fn set_enabled(enabled: bool) {
    PHYSICS_ENABLED.store(enabled, Ordering::Relaxed);
    if !enabled {
        reset_global();
    }
}

/// Resets all simulation bodies, impulses, vortices, and prop offsets in the global world
/// while preserving the active [`PhysicsConfig`].
pub fn reset_global() {
    if let Ok(mut world) = global_mutex().lock() {
        world.clear_scene();
    }
}

/// Runs `f` with read access to the global [`PhysicsWorld`].
pub fn with_global_world<R>(f: impl FnOnce(&PhysicsWorld) -> R) -> R {
    let guard = global_mutex().lock().unwrap_or_else(|e| e.into_inner());
    f(&guard)
}

/// Runs `f` with mutable access to the global [`PhysicsWorld`].
pub fn with_global_world_mut<R>(f: impl FnOnce(&mut PhysicsWorld) -> R) -> R {
    let mut guard = global_mutex().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

/// Replaces the active [`PhysicsConfig`] on the global [`PhysicsWorld`].
pub fn set_global_config(config: PhysicsConfig) {
    with_global_world_mut(|w| w.set_config(config.sanitized()));
}

/// Returns a copy of the active [`PhysicsConfig`].
pub fn global_config() -> PhysicsConfig {
    with_global_world(|w| w.config().clone())
}

/// Pushes an [`ImpulseEvent`] onto the global force-field bus (ignored if physics is disabled).
pub fn push_global_impulse(event: ImpulseEvent) {
    if !is_enabled() {
        return;
    }
    with_global_world_mut(|w| w.push_impulse(event));
}

/// Spawns or refreshes a [`VortexField`] on the global force-field bus (ignored if disabled).
pub fn push_global_vortex(field: VortexField) {
    if !is_enabled() {
        return;
    }
    with_global_world_mut(|w| w.push_vortex(field));
}

/// Emits skill blast/vortex force fields for a cast onto the global bus (no-op if disabled).
pub fn emit_global_skill_cast(
    skill_id: u32,
    caster_pos: [f32; 3],
    target_pos: [f32; 3],
    caster_unit: Option<u32>,
) {
    if !is_enabled() {
        return;
    }
    with_global_world_mut(|w| w.emit_skill_cast(skill_id, caster_pos, target_pos, caster_unit));
}

/// Emits skill blast/vortex force fields onto the global bus with an optional explicit impact
/// delay override in seconds (e.g. FCR-scaled cast action frame or leap fallback timer).
pub fn emit_global_skill_cast_with_delay(
    skill_id: u32,
    caster_pos: [f32; 3],
    target_pos: [f32; 3],
    caster_unit: Option<u32>,
    delay_override_s: Option<f32>,
) {
    if !is_enabled() {
        return;
    }
    with_global_world_mut(|w| {
        w.emit_skill_cast_with_delay(skill_id, caster_pos, target_pos, caster_unit, delay_override_s)
    });
}

/// Triggers a Leap (`132`) or Leap Attack (`143`) touchdown stomp radial blast at `landing_pos`
/// on the global bus and cancels any pending fallback timer for the same caster.
pub fn trigger_global_leap_landing(
    skill_id: u32,
    landing_pos: [f32; 3],
    caster_unit: Option<u32>,
) {
    if !is_enabled() {
        return;
    }
    with_global_world_mut(|w| w.trigger_leap_landing(skill_id, landing_pos, caster_unit));
}

/// Synchronizes all active sustained caster-anchored vortices (Hurricane state `144`, Whirlwind
/// state `174` / active channel) on the global bus for this frame.
pub fn sync_global_sustained_vortices(active: &[(u32, u32, [f32; 3])]) {
    if !is_enabled() {
        return;
    }
    with_global_world_mut(|w| w.sync_active_sustained_vortices(active));
}

/// Immediately clears a sustained caster-anchored vortex `(owner_unit, skill_id)` on the global bus.
pub fn clear_global_sustained_vortex(owner_unit: u32, skill_id: u32) {
    if !is_enabled() {
        return;
    }
    with_global_world_mut(|w| w.clear_sustained_vortex(owner_unit, skill_id));
}

/// Records a living monster hit event on the global bus (no-op if disabled).
pub fn record_global_unit_hit(
    unit_id: u64,
    unit_pos: [f32; 3],
    unit_facing: f32,
    attacker_pos: Option<[f32; 3]>,
    strength: f32,
) {
    if !is_enabled() {
        return;
    }
    with_global_world_mut(|w| w.record_unit_hit(unit_id, unit_pos, unit_facing, attacker_pos, strength));
}

/// Updates hero position for footstep/proximity push on the global bus (no-op if disabled).
pub fn update_global_hero_motion(pos: [f32; 3], dt: f32) {
    if !is_enabled() {
        return;
    }
    with_global_world_mut(|w| w.update_hero_motion(pos, dt));
}

/// Advances the global [`PhysicsWorld`] by one frame against `terrain` (no-op if disabled).
pub fn step_global_world(dt: f32, terrain: &dyn TerrainQuery) {
    if !is_enabled() {
        return;
    }
    with_global_world_mut(|w| w.step(dt, terrain));
}

/// Returns lightweight diagnostic counters for the global [`PhysicsWorld`].
pub fn global_stats() -> PhysicsStats {
    with_global_world(|w| w.stats())
}

/// Returns `true` while a simulated ragdoll corpse is airborne or actively swirled in flight
/// so client hover/pick ignores it until touch-down or server landing confirmation.
#[inline]
pub fn is_corpse_airborne(unit_id: u64) -> bool {
    if !is_enabled() {
        return false;
    }
    with_global_world(|w| w.is_corpse_airborne(unit_id))
}

/// Marks a ragdoll corpse airborne from an authoritative server transport notice
/// (`impulse_kind`: `1 = Whirlwind`, `2 = Tornado`, `3 = Blast`; `flight_ticks` in 25 Hz ticks).
pub fn mark_corpse_airborne(unit_id: u64, impulse_kind: u8, flight_ticks: u16) -> bool {
    if !is_enabled() {
        return false;
    }
    with_global_world_mut(|w| w.mark_corpse_airborne(unit_id, impulse_kind, flight_ticks))
}

/// Smoothly converges a ragdoll corpse onto the server's authoritative landing ground coordinates
/// `(world_x, world_y)` (mapped to the world XZ ground plane) and marks it grounded and targetable.
pub fn apply_server_corpse_landing(unit_id: u64, world_x: f32, world_y: f32) -> bool {
    if !is_enabled() {
        return false;
    }
    with_global_world_mut(|w| w.apply_server_corpse_landing(unit_id, world_x, world_y))
}

/// Alias for [`PhysicsWorld`] for callers referring to the presentation ragdoll world.
pub type RagdollWorld = PhysicsWorld;

/// Builds the bind/rest [`Pose`] for `skeleton` directly from its bone local transforms.
pub fn build_rest_pose(skeleton: &Skeleton) -> Pose {
    let parents: Vec<i32> = skeleton.bones.iter().map(|b| b.parent).collect();
    let inverses: Vec<Matrix> = skeleton.bones.iter().map(|b| b.inverse).collect();
    let locals: Vec<Matrix> = skeleton
        .bones
        .iter()
        .map(|b| d2r_animation::compose(&b.local).unwrap_or_else(|_| d2r_animation::identity()))
        .collect();
    d2r_animation::build_pose(&parents, &inverses, &locals).unwrap_or_else(|_| Pose {
        local: locals.clone(),
        world: locals,
        skin: vec![d2r_animation::identity(); skeleton.bones.len()],
    })
}

// ---------------------------------------------------------------------------
// Configuration & Force-Field Bus Types
// ---------------------------------------------------------------------------

/// Tunable parameters for the client presentation physics solver.
///
/// Units follow D2R HD world coordinates (`+Y` up, 2.0 HD units per subtile).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhysicsConfig {
    /// Downward gravitational acceleration in HD units/s^2 (negative Y).
    pub gravity: f32,
    /// Global multiplier for killing-blow, blast, and vortex impulses.
    pub impulse_scale: f32,
    /// Velocity retention per 60 Hz equivalent step in air (`0.90..=0.999`).
    pub air_damping: f32,
    /// Bounce coefficient when bones strike the ground (`0.0..=0.8`).
    pub ground_restitution: f32,
    /// Tangential velocity damping on ground contact (`0.0..=1.0`).
    pub ground_friction: f32,
    /// Horizontal reflection bounce coefficient against unwalkable walls (`0.0..=0.9`).
    pub wall_restitution: f32,
    /// Maximum horizontal visual drift of a ragdoll corpse from its server anchor (HD units).
    /// Keeps corpses visually dynamic while preserving Necromancer/Barbarian corpse targeting.
    pub max_corpse_drift_hd: f32,
    /// Kinetic energy threshold below which a ragdoll begins its sleep settle countdown.
    pub sleep_energy_threshold: f32,
    /// Continuous seconds below `sleep_energy_threshold` before a ragdoll sleeps.
    pub sleep_delay_s: f32,
    /// Maximum number of simultaneously simulated ragdoll corpses (oldest sleeping evicted first).
    pub max_active_ragdolls: usize,
    /// Multiplier for living monster hit-lean spring recoil.
    pub hit_recoil_scale: f32,
    /// Multiplier for reactive world scenery/prop sway, tilt, and scatter.
    pub prop_reaction_scale: f32,
    /// Environmental wind gust strength for swayable foliage and hanging props.
    pub wind_strength: f32,
    /// Integration substeps per frame (`1..=6`).
    pub substeps: u32,
    /// Bone distance-constraint solver iterations per substep (`1..=24`).
    pub constraint_iterations: u32,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            gravity: -34.0,
            impulse_scale: 1.0,
            air_damping: 0.985,
            ground_restitution: 0.28,
            ground_friction: 0.72,
            wall_restitution: 0.55,
            max_corpse_drift_hd: 10.0,
            sleep_energy_threshold: 0.35,
            sleep_delay_s: 0.35,
            max_active_ragdolls: 96,
            hit_recoil_scale: 1.0,
            prop_reaction_scale: 1.0,
            wind_strength: 1.0,
            substeps: 3,
            constraint_iterations: 10,
        }
    }
}

impl PhysicsConfig {
    /// Clamps all numeric fields to safe, finite simulation bounds.
    pub fn sanitized(mut self) -> Self {
        let def = Self::default();
        let finite_or = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        self.gravity = finite_or(self.gravity, def.gravity).clamp(-120.0, -1.0);
        self.impulse_scale = finite_or(self.impulse_scale, def.impulse_scale).clamp(0.0, 4.0);
        self.air_damping = finite_or(self.air_damping, def.air_damping).clamp(0.80, 0.999);
        self.ground_restitution =
            finite_or(self.ground_restitution, def.ground_restitution).clamp(0.0, 0.85);
        self.ground_friction = finite_or(self.ground_friction, def.ground_friction).clamp(0.0, 1.0);
        self.wall_restitution =
            finite_or(self.wall_restitution, def.wall_restitution).clamp(0.0, 0.9);
        self.max_corpse_drift_hd =
            finite_or(self.max_corpse_drift_hd, def.max_corpse_drift_hd).clamp(1.0, 32.0);
        self.sleep_energy_threshold =
            finite_or(self.sleep_energy_threshold, def.sleep_energy_threshold).clamp(0.01, 10.0);
        self.sleep_delay_s = finite_or(self.sleep_delay_s, def.sleep_delay_s).clamp(0.05, 5.0);
        self.max_active_ragdolls = self.max_active_ragdolls.clamp(8, 256);
        self.hit_recoil_scale =
            finite_or(self.hit_recoil_scale, def.hit_recoil_scale).clamp(0.0, 3.0);
        self.prop_reaction_scale =
            finite_or(self.prop_reaction_scale, def.prop_reaction_scale).clamp(0.0, 3.0);
        self.wind_strength = finite_or(self.wind_strength, def.wind_strength).clamp(0.0, 3.0);
        self.substeps = self.substeps.clamp(1, 6);
        self.constraint_iterations = self.constraint_iterations.clamp(1, 24);
        self
    }
}

/// Radial or directional impulse event emitted onto the presentation physics bus.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImpulseEvent {
    /// World-space blast epicenter `[x, y, z]`.
    pub origin: [f32; 3],
    /// Optional directional bias vector (e.g. killing blow, wave, or cone push).
    #[serde(default)]
    pub direction: Option<[f32; 3]>,
    /// Effective falloff radius in HD world units.
    pub radius: f32,
    /// Peak linear velocity kick in HD units/s at the epicenter.
    pub strength: f32,
    /// Peak upward velocity kick (+Y) in HD units/s.
    #[serde(default)]
    pub upward_lift: f32,
    /// Rotational tumble torque / angular velocity scale.
    #[serde(default)]
    pub torque: f32,
    /// Remaining lifetime in seconds (`<= 0.0` means single-frame instantaneous pulse).
    #[serde(default)]
    pub ttl_s: f32,
}

impl ImpulseEvent {
    /// Creates an instantaneous radial explosion impulse.
    pub fn radial(origin: [f32; 3], radius: f32, strength: f32, upward_lift: f32) -> Self {
        Self {
            origin,
            direction: None,
            radius: radius.max(0.5),
            strength,
            upward_lift,
            torque: strength * 0.45,
            ttl_s: 0.0,
        }
    }

    /// Creates a directional shockwave or killing-blow blast impulse.
    pub fn directional(
        origin: [f32; 3],
        direction: [f32; 3],
        radius: f32,
        strength: f32,
        upward_lift: f32,
    ) -> Self {
        Self {
            origin,
            direction: Some(direction),
            radius: radius.max(0.5),
            strength,
            upward_lift,
            torque: strength * 0.5,
            ttl_s: 0.0,
        }
    }

    fn is_valid(&self) -> bool {
        self.origin.iter().all(|v| v.is_finite())
            && self.radius.is_finite()
            && self.radius > 0.0
            && self.strength.is_finite()
            && self.upward_lift.is_finite()
            && self.torque.is_finite()
            && self.ttl_s.is_finite()
            && self
                .direction
                .is_none_or(|d| d.iter().all(|v| v.is_finite()))
    }
}

/// Continuous tangential swirl + inward pull + upward lift vortex field
/// (Whirlwind, Hurricane, Tornado, Twister, Abyss, Blessed Hammer).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VortexField {
    /// Stable field ID (0 auto-assigns a fresh ID on push).
    #[serde(default)]
    pub id: u64,
    /// Current world-space center `[x, y, z]`.
    pub origin: [f32; 3],
    /// Travelling velocity in HD units/s (e.g. moving Tornado or Twister).
    #[serde(default)]
    pub velocity: [f32; 3],
    /// Effective radius in HD world units.
    pub radius: f32,
    /// Tangential swirl acceleration in HD units/s^2 (positive = counter-clockwise around +Y).
    pub swirl_strength: f32,
    /// Radial inward suction acceleration in HD units/s^2 (negative pushes outward).
    #[serde(default)]
    pub inward_pull: f32,
    /// Upward lift acceleration in HD units/s^2.
    #[serde(default)]
    pub upward_lift: f32,
    /// Remaining duration in seconds.
    pub remaining_s: f32,
    /// Optional owning player/caster unit ID so caster-centered vortices follow the caster.
    #[serde(default)]
    pub owner_unit: Option<u32>,
    /// Optional originating D2 skill ID (`151` Whirlwind, `250` Hurricane, etc.) for sustained refresh.
    #[serde(default)]
    pub skill_id: Option<u32>,
}

impl VortexField {
    fn is_valid(&self) -> bool {
        self.origin.iter().all(|v| v.is_finite())
            && self.velocity.iter().all(|v| v.is_finite())
            && self.radius.is_finite()
            && self.radius > 0.0
            && self.swirl_strength.is_finite()
            && self.inward_pull.is_finite()
            && self.upward_lift.is_finite()
            && self.remaining_s.is_finite()
            && self.remaining_s > 0.0
    }
}

/// Summary counters for testing and diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysicsStats {
    pub active_ragdolls: usize,
    pub sleeping_ragdolls: usize,
    pub active_recoils: usize,
    pub active_vortices: usize,
    pub queued_impulses: usize,
    pub tracked_props: usize,
}

/// Terrain height and walkability query interface used by the solver.
pub trait TerrainQuery {
    /// Ground floor height Y at world `(x, z)` in HD units.
    fn ground_y(&self, x: f32, z: f32) -> f32;

    /// Returns `true` when world `(x, z)` is walkable (false = solid wall / barrier).
    fn is_walkable(&self, x: f32, z: f32) -> bool {
        let _ = (x, z);
        true
    }

    /// Estimates the terrain surface unit normal at `(x, z)` via central differences.
    fn ground_normal(&self, x: f32, z: f32) -> Vec3 {
        let eps = 0.5;
        let hx0 = self.ground_y(x - eps, z);
        let hx1 = self.ground_y(x + eps, z);
        let hz0 = self.ground_y(x, z - eps);
        let hz1 = self.ground_y(x, z + eps);
        let dx = hx1 - hx0;
        let dz = hz1 - hz0;
        let n = Vec3::new(-dx, 2.0 * eps, -dz);
        if n.length_squared() > 1e-8 && n.is_finite() {
            n.normalize()
        } else {
            Vec3::Y
        }
    }
}

/// Simple flat ground plane terrain for deterministic tests and fallbacks.
#[derive(Clone, Copy, Debug)]
pub struct FlatTerrain {
    pub floor_y: f32,
}

impl Default for FlatTerrain {
    fn default() -> Self {
        Self { floor_y: 0.0 }
    }
}

impl TerrainQuery for FlatTerrain {
    fn ground_y(&self, _x: f32, _z: f32) -> f32 {
        self.floor_y
    }
}

/// Closure-backed [`TerrainQuery`] adapter for live world-host floor & collision grids.
pub struct ClosureTerrain<F, W> {
    pub height_fn: F,
    pub walkable_fn: W,
}

impl<F, W> TerrainQuery for ClosureTerrain<F, W>
where
    F: Fn(f32, f32) -> f32,
    W: Fn(f32, f32) -> bool,
{
    fn ground_y(&self, x: f32, z: f32) -> f32 {
        let y = (self.height_fn)(x, z);
        if y.is_finite() { y } else { 0.0 }
    }

    fn is_walkable(&self, x: f32, z: f32) -> bool {
        (self.walkable_fn)(x, z)
    }
}

// ---------------------------------------------------------------------------
// Row-Vector / glam Matrix Helpers
// ---------------------------------------------------------------------------

/// Converts a row-vector `d2r_animation::Matrix` into an equivalent column-vector `glam::Mat4`.
///
/// Row-vector `p * M` equals column-vector `Mat4::from_cols_array(&M) * p`, so composing
/// `d2r_animation::multiply(&a, &b)` equals `(mat4_from_row(&b) * mat4_from_row(&a)).to_cols_array()`.
#[inline]
pub(crate) fn mat4_from_row(m: &Matrix) -> Mat4 {
    Mat4::from_cols_array(m)
}

#[inline]
pub(crate) fn row_from_mat4(m: Mat4) -> Matrix {
    m.to_cols_array()
}

/// Extracts world-space translation, orthonormal rotation, and column scales from an affine `Mat4`.
fn decompose_affine(m: Mat4) -> (Vec3, Quat, Vec3) {
    let pos = m.w_axis.truncate();
    let cx = m.x_axis.truncate();
    let cy = m.y_axis.truncate();
    let cz = m.z_axis.truncate();
    let mut sx = cx.length();
    let mut sy = cy.length();
    let mut sz = cz.length();
    if !sx.is_finite() || sx < 1e-5 {
        sx = 1.0;
    }
    if !sy.is_finite() || sy < 1e-5 {
        sy = 1.0;
    }
    if !sz.is_finite() || sz < 1e-5 {
        sz = 1.0;
    }
    let mut rx = cx / sx;
    let mut ry = cy / sy;
    let rz = cz / sz;
    if !rx.is_finite() || !ry.is_finite() || !rz.is_finite() {
        return (if pos.is_finite() { pos } else { Vec3::ZERO }, Quat::IDENTITY, Vec3::ONE);
    }
    // Preserve right-handed basis for quaternion extraction if mirrored.
    let det = rx.cross(ry).dot(rz);
    if det < 0.0 {
        sz = -sz;
    }
    // Gram-Schmidt re-orthonormalization for clean rotation extraction.
    rx = rx.normalize_or_zero();
    ry = (ry - rx * ry.dot(rx)).normalize_or_zero();
    let rz = rx.cross(ry).normalize_or_zero();
    if rx.length_squared() < 0.5 || ry.length_squared() < 0.5 || rz.length_squared() < 0.5 {
        return (if pos.is_finite() { pos } else { Vec3::ZERO }, Quat::IDENTITY, Vec3::new(sx, sy, sz));
    }
    let rot = Quat::from_mat3(&Mat3::from_cols(rx, ry, rz)).normalize();
    (
        if pos.is_finite() { pos } else { Vec3::ZERO },
        if rot.is_finite() { rot } else { Quat::IDENTITY },
        Vec3::new(sx, sy, sz),
    )
}

fn compose_affine(pos: Vec3, rot: Quat, scale: Vec3) -> Mat4 {
    let r = Mat3::from_quat(if rot.is_finite() && rot.length_squared() > 1e-6 {
        rot.normalize()
    } else {
        Quat::IDENTITY
    });
    let x = r.x_axis * scale.x;
    let y = r.y_axis * scale.y;
    let z = r.z_axis * scale.z;
    Mat4::from_cols(
        x.extend(0.0),
        y.extend(0.0),
        z.extend(0.0),
        pos.extend(1.0),
    )
}

fn safe_normalize_xz(v: Vec3, fallback: Vec3) -> Vec3 {
    let flat = Vec3::new(v.x, 0.0, v.z);
    if flat.length_squared() > 1e-6 && flat.is_finite() {
        flat.normalize()
    } else {
        fallback
    }
}

/// Safe rotation arc from `from` to `to` (handles anti-parallel vectors without NaN).
fn safe_rotation_arc(from: Vec3, to: Vec3) -> Quat {
    let a = from.normalize_or_zero();
    let b = to.normalize_or_zero();
    if a.length_squared() < 0.5 || b.length_squared() < 0.5 {
        return Quat::IDENTITY;
    }
    let d = a.dot(b).clamp(-1.0, 1.0);
    if d > 0.9999 {
        return Quat::IDENTITY;
    }
    if d < -0.9999 {
        let perp = if a.x.abs() < 0.8 {
            Vec3::X.cross(a)
        } else {
            Vec3::Y.cross(a)
        }
        .normalize_or_zero();
        if perp.length_squared() > 0.5 {
            return Quat::from_axis_angle(perp, std::f32::consts::PI);
        }
        return Quat::IDENTITY;
    }
    Quat::from_rotation_arc(a, b)
}

// ---------------------------------------------------------------------------
// Articulated Skeleton Death Ragdoll Solver
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct VerletBone {
    parent: i32,
    /// True when this bone has meaningful length and participates in Verlet integration.
    simulated: bool,
    /// Current world-space joint position.
    pos: Vec3,
    /// Previous world-space joint position (for Verlet velocity).
    prev: Vec3,
    /// Initial bone world rotation captured on the death frame.
    init_rot: Quat,
    /// Initial bone world scale captured on the death frame.
    init_scale: Vec3,
    /// Initial local offset from parent in parent's initial world rotation frame (for rigid attachments).
    rigid_local_offset: Vec3,
    /// Initial local rotation relative to parent's initial world rotation.
    rigid_local_rot: Quat,
    /// Primary child bone index used to align bone orientation during reconstruction.
    primary_child: Option<usize>,
    /// Unit direction to primary child (or from parent for leaf bones) captured at init.
    init_dir: Vec3,
    /// Inverse mass (`0.0` = immovable; lower = heavier torso/pelvis).
    inv_mass: f32,
    /// Ground/wall collision sphere radius in HD units.
    radius: f32,
}

#[derive(Clone, Debug)]
struct DistanceConstraint {
    a: usize,
    b: usize,
    rest_len: f32,
    stiffness: f32,
}

/// 6-DOF rigid-body tumble fallback for bosses and skeletons with very few structural bones.
#[derive(Clone, Debug)]
struct RigidTumbleState {
    com: Vec3,
    vel: Vec3,
    rot: Quat,
    ang_vel: Vec3,
    radius: f32,
    /// Per-bone initial offset from `com` in initial world space.
    bone_offsets: Vec<Vec3>,
    /// Per-bone initial rotation in world space.
    bone_init_rots: Vec<Quat>,
    /// Per-bone initial scale.
    bone_init_scales: Vec<Vec3>,
    /// Secondary joint flex angle and velocity for 2..3 bone rigs.
    flex_angle: f32,
    flex_vel: f32,
}

/// Articulated skeleton ragdoll or few-bone rigid-tumble corpse body.
#[derive(Clone, Debug)]
pub struct SkeletonRagdoll {
    server_anchor: Vec3,
    bones: Vec<VerletBone>,
    constraints: Vec<DistanceConstraint>,
    /// Indices of primary parent-child bone constraints (`stiffness >= 0.9`) ordered parent-before-child.
    primary_order: Vec<usize>,
    rigid_fallback: Option<RigidTumbleState>,
    sleeping: bool,
    airborne: bool,
    airborne_hold_s: f32,
    landing_target: Option<[f32; 2]>,
    low_energy_time: f32,
    age_s: f32,
    last_seen_frame: u64,
    bound_radius: f32,
}

impl SkeletonRagdoll {
    /// Initializes a ragdoll from the live animated skeleton pose on the death frame so there is zero pop.
    ///
    /// `initial_pose_world` holds actor-local bone world matrices (`Pose::world`), and `actor_world`
    /// is the monster's row-vector world matrix (`actor_world(root_rot, facing, pos)`).
    pub fn from_death_pose(
        skeleton: &Skeleton,
        initial_pose_world: &[Matrix],
        actor_world: &Matrix,
        launch_dir: Vec3,
        launch_speed: f32,
        launch_lift: f32,
        launch_spin: f32,
        floor_y: f32,
    ) -> Self {
        let actor_m = mat4_from_row(actor_world);
        let server_anchor = actor_m.w_axis.truncate();
        let n = skeleton.bones.len().min(initial_pose_world.len());

        let mut init_pos = Vec::with_capacity(n);
        let mut init_rot = Vec::with_capacity(n);
        let mut init_scale = Vec::with_capacity(n);
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];

        for i in 0..n {
            let bw = actor_m * mat4_from_row(&initial_pose_world[i]);
            let (p, r, s) = decompose_affine(bw);
            init_pos.push(p);
            init_rot.push(r);
            init_scale.push(s);
            let parent = skeleton.bones[i].parent;
            if parent >= 0 && (parent as usize) < n {
                children[parent as usize].push(i);
            }
        }

        // Measure overall skeleton vertical extent to size collision radii proportionally.
        let (mut min_y, mut max_y) = (f32::MAX, f32::MIN);
        for p in &init_pos {
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
        let height_span = if n > 0 && max_y > min_y {
            (max_y - min_y).clamp(0.6, 12.0)
        } else {
            2.5
        };
        let base_radius = (height_span * 0.06).clamp(0.12, 0.38);

        // Classify structural simulated bones vs tiny helper/socket/finger bones.
        const MIN_BONE_LEN: f32 = 0.04;
        let mut bones = Vec::with_capacity(n);
        let mut simulated_count = 0usize;

        for i in 0..n {
            let b = &skeleton.bones[i];
            let p_idx = if b.parent >= 0 && (b.parent as usize) < n {
                Some(b.parent as usize)
            } else {
                None
            };
            let dist_to_parent = p_idx
                .map(|pi| init_pos[i].distance(init_pos[pi]))
                .unwrap_or(0.0);
            let is_tiny_detail = is_detail_bone_name(&b.name);
            let simulated = if p_idx.is_none() {
                true
            } else {
                dist_to_parent >= MIN_BONE_LEN && !is_tiny_detail
            };
            if simulated {
                simulated_count += 1;
            }

            let primary_child = children[i]
                .iter()
                .copied()
                .filter(|&c| {
                    init_pos[c].distance(init_pos[i]) >= MIN_BONE_LEN
                        && !is_detail_bone_name(&skeleton.bones[c].name)
                })
                .max_by(|&a, &b| {
                    let da = init_pos[a].distance_squared(init_pos[i]);
                    let db = init_pos[b].distance_squared(init_pos[i]);
                    da.total_cmp(&db)
                });

            let init_dir = if let Some(ci) = primary_child {
                (init_pos[ci] - init_pos[i]).normalize_or_zero()
            } else if let Some(pi) = p_idx {
                (init_pos[i] - init_pos[pi]).normalize_or_zero()
            } else {
                Vec3::Y
            };

            let (rigid_local_offset, rigid_local_rot) = if let Some(pi) = p_idx {
                let parent_inv = init_rot[pi].inverse();
                let off = parent_inv * (init_pos[i] - init_pos[pi]);
                let rot = (parent_inv * init_rot[i]).normalize();
                (off, rot)
            } else {
                (Vec3::ZERO, Quat::IDENTITY)
            };

            let mass = classify_bone_mass(&b.name, p_idx.is_none());
            let radius = if p_idx.is_none() || is_torso_bone_name(&b.name) {
                base_radius * 1.25
            } else {
                base_radius
            };

            bones.push(VerletBone {
                parent: b.parent,
                simulated,
                pos: init_pos[i],
                prev: init_pos[i],
                init_rot: init_rot[i],
                init_scale: init_scale[i],
                rigid_local_offset,
                rigid_local_rot,
                primary_child,
                init_dir,
                inv_mass: 1.0 / mass,
                radius,
            });
        }

        // Build primary parent-child bone-length constraints + soft anti-collapse sibling bracing.
        let mut constraints = Vec::new();
        for i in 0..n {
            if !bones[i].simulated {
                continue;
            }
            let mut ancestor = bones[i].parent;
            while ancestor >= 0 && (ancestor as usize) < n && !bones[ancestor as usize].simulated {
                ancestor = bones[ancestor as usize].parent;
            }
            if ancestor >= 0 && (ancestor as usize) < n {
                let ai = ancestor as usize;
                let rest = bones[i].pos.distance(bones[ai].pos);
                if rest >= MIN_BONE_LEN {
                    constraints.push(DistanceConstraint {
                        a: ai,
                        b: i,
                        rest_len: rest,
                        stiffness: 1.0,
                    });
                }
            }
        }
        // Order primary parent-child constraints topologically (root -> limbs) by bone depth so
        // hierarchical length clamping always anchors ancestors before descendants.
        let mut bone_depth = vec![0u32; n];
        for i in 0..n {
            let mut d = 0u32;
            let mut cur = bones[i].parent;
            let mut guard = 0usize;
            while cur >= 0 && (cur as usize) < n && guard < n {
                d += 1;
                cur = bones[cur as usize].parent;
                guard += 1;
            }
            bone_depth[i] = d;
        }
        let mut primary_order: Vec<usize> = (0..constraints.len()).collect();
        primary_order.sort_by_key(|&idx| (bone_depth[constraints[idx].a], bone_depth[constraints[idx].b], idx));
        // Soft structural bracing between children of core torso/pelvis bones so torsos hold volume.
        for (pi, kids) in children.iter().enumerate() {
            let sim_kids: Vec<usize> = kids
                .iter()
                .copied()
                .filter(|&c| bones[c].simulated)
                .take(4)
                .collect();
            for a_idx in 0..sim_kids.len() {
                for b_idx in (a_idx + 1)..sim_kids.len() {
                    let a = sim_kids[a_idx];
                    let b = sim_kids[b_idx];
                    let rest = bones[a].pos.distance(bones[b].pos);
                    if rest >= MIN_BONE_LEN * 2.0 && (pi == 0 || is_torso_bone_name(&skeleton.bones[pi].name)) {
                        constraints.push(DistanceConstraint {
                            a,
                            b,
                            rest_len: rest,
                            stiffness: 0.35,
                        });
                    }
                }
            }
        }

        // Compute center of mass for initial angular tumble velocity & few-bone fallback.
        let com = if n > 0 {
            let sum: Vec3 = init_pos.iter().copied().sum();
            sum / (n as f32)
        } else {
            server_anchor
        };
        let mut bound_radius = base_radius * 2.0;
        for p in &init_pos {
            bound_radius = bound_radius.max(p.distance(com));
        }
        bound_radius = bound_radius.clamp(0.5, 8.0);

        let dir = safe_normalize_xz(launch_dir, Vec3::X);
        let speed = launch_speed.clamp(0.0, 45.0);
        let lift = launch_lift.clamp(0.0, 28.0);
        let base_vel = dir * speed + Vec3::Y * lift;
        let spin_axis = Vec3::Y.cross(dir).normalize_or_zero();
        let spin_vec = if spin_axis.length_squared() > 0.5 {
            spin_axis * launch_spin.clamp(-14.0, 14.0)
        } else {
            Vec3::X * launch_spin.clamp(-14.0, 14.0)
        };

        // Few-bone / rigid boss fallback when skeleton has < 4 structural bones.
        let rigid_fallback = if simulated_count < 4 {
            let bone_offsets = init_pos.iter().map(|&p| p - com).collect();
            Some(RigidTumbleState {
                com,
                vel: base_vel,
                rot: Quat::IDENTITY,
                ang_vel: spin_vec + Vec3::Y * (launch_spin * 0.25),
                radius: (height_span * 0.35).clamp(0.35, 2.2),
                bone_offsets,
                bone_init_rots: init_rot,
                bone_init_scales: init_scale,
                flex_angle: 0.0,
                flex_vel: launch_spin * 0.6,
            })
        } else {
            // Seed Verlet previous positions using nominal 1/60s step so bone velocities begin
            // smoothly on the death frame with rotational tumble around the torso COM.
            let seed_dt = 1.0 / 60.0;
            for bone in &mut bones {
                if !bone.simulated {
                    continue;
                }
                let rel = bone.pos - com;
                // Slightly stronger knockback on upper bones produces realistic backward flip.
                let height_bias = ((bone.pos.y - floor_y) / height_span).clamp(0.0, 1.5);
                let bone_vel = base_vel * (0.75 + 0.35 * height_bias) + spin_vec.cross(rel);
                bone.prev = bone.pos - bone_vel * seed_dt;
            }
            None
        };

        let airborne = speed > 2.5 || lift > 1.5;

        let mut ragdoll = Self {
            server_anchor,
            bones,
            constraints,
            primary_order,
            rigid_fallback,
            sleeping: false,
            airborne,
            airborne_hold_s: 0.0,
            landing_target: None,
            low_energy_time: 0.0,
            age_s: 0.0,
            last_seen_frame: 0,
            bound_radius,
        };
        if ragdoll.rigid_fallback.is_none() {
            ragdoll.clamp_connected_bone_velocities();
        }
        ragdoll
    }

    /// Returns `true` if this ragdoll uses the few-bone rigid-tumble fallback.
    pub fn is_rigid_fallback(&self) -> bool {
        self.rigid_fallback.is_some()
    }

    /// Returns `true` when the ragdoll has settled and is sleeping at near-zero CPU cost.
    pub fn is_sleeping(&self) -> bool {
        self.sleeping
    }

    /// Returns `true` while the corpse is airborne or actively swept by a vortex.
    pub fn is_airborne(&self) -> bool {
        self.airborne
    }

    /// Marks the corpse airborne in response to an authoritative server transport event
    /// (`impulse_kind`: `1 = Whirlwind`, `2 = Tornado`, `3 = Blast`; `flight_ticks` in 25 Hz ticks).
    pub fn mark_airborne(&mut self, impulse_kind: u8, flight_ticks: u16) {
        self.airborne = true;
        self.airborne_hold_s = (f32::from(flight_ticks) * 0.04).clamp(0.08, 6.0);
        self.landing_target = None;
        self.sleeping = false;
        self.low_energy_time = 0.0;

        // Give a clean visual lift/swirl kick matching the server impulse kind if currently resting.
        let (lift, spin) = match impulse_kind {
            1 => (7.5, 9.0),  // Whirlwind swirl
            2 => (12.0, 11.0), // Tornado lift
            3 => (9.0, 6.5),  // Radial blast
            _ => (6.0, 4.0),
        };
        let dt = 1.0 / 60.0;
        if let Some(rigid) = &mut self.rigid_fallback {
            rigid.vel.y = rigid.vel.y.max(lift);
            rigid.ang_vel += Vec3::Y * spin;
        } else {
            let com = self.center_of_mass();
            for b in &mut self.bones {
                if !b.simulated {
                    continue;
                }
                let rel = b.pos - com;
                let swirl = Vec3::new(-rel.z, 0.0, rel.x) * (spin * 0.5);
                let kick = Vec3::Y * lift + swirl;
                b.prev -= kick * dt;
            }
            self.clamp_connected_bone_velocities();
        }
    }

    /// Updates the authoritative corpse landing coordinates `(world_x, world_y)` (XZ ground plane),
    /// initiates smooth bone-preserving convergence onto the landing tile, and marks the corpse
    /// grounded and targetable immediately.
    pub fn apply_server_landing(&mut self, world_x: f32, world_y: f32) {
        if !world_x.is_finite() || !world_y.is_finite() {
            return;
        }
        self.server_anchor.x = world_x;
        self.server_anchor.z = world_y;
        self.landing_target = Some([world_x, world_y]);
        self.airborne = false;
        self.airborne_hold_s = 0.0;
        self.sleeping = false;
        self.low_energy_time = 0.0;
    }

    /// Returns the world-space center of mass of the ragdoll.
    pub fn center_of_mass(&self) -> Vec3 {
        if let Some(rigid) = &self.rigid_fallback {
            return rigid.com;
        }
        let mut sum = Vec3::ZERO;
        let mut count = 0u32;
        for b in &self.bones {
            if b.simulated {
                sum += b.pos;
                count += 1;
            }
        }
        if count > 0 {
            sum / (count as f32)
        } else {
            self.server_anchor
        }
    }

    /// Returns the server-authoritative corpse anchor in world space.
    pub fn server_anchor(&self) -> Vec3 {
        self.server_anchor
    }

    /// Returns current world-space positions of all bones (useful for diagnostics and tests).
    pub fn bone_positions(&self) -> Vec<Vec3> {
        if let Some(rigid) = &self.rigid_fallback {
            return rigid
                .bone_offsets
                .iter()
                .map(|&off| rigid.com + rigid.rot * off)
                .collect();
        }
        self.bones.iter().map(|b| b.pos).collect()
    }

    /// Returns maximum absolute constraint length error across all primary bone constraints.
    pub fn max_bone_length_error(&self) -> f32 {
        if self.rigid_fallback.is_some() {
            return 0.0;
        }
        let mut max_err = 0.0f32;
        for &idx in &self.primary_order {
            let c = &self.constraints[idx];
            let d = self.bones[c.a].pos.distance(self.bones[c.b].pos);
            max_err = max_err.max((d - c.rest_len).abs());
        }
        max_err
    }

    /// Returns maximum relative strain (`|length - rest_len| / rest_len`) across all primary bones.
    pub fn max_bone_strain_ratio(&self) -> f32 {
        if self.rigid_fallback.is_some() {
            return 0.0;
        }
        let mut max_strain = 0.0f32;
        for &idx in &self.primary_order {
            let c = &self.constraints[idx];
            if c.rest_len <= 1e-5 {
                continue;
            }
            let d = self.bones[c.a].pos.distance(self.bones[c.b].pos);
            max_strain = max_strain.max((d - c.rest_len).abs() / c.rest_len);
        }
        max_strain
    }

    /// Clamps relative Verlet step velocities across every primary connected bone pair while
    /// conserving linear momentum, preventing extreme impulses or contact bounces from injecting
    /// divergent per-bone velocities that transiently stretch limbs.
    fn clamp_connected_bone_velocities(&mut self) {
        if self.rigid_fallback.is_some() || self.primary_order.is_empty() {
            return;
        }
        const MAX_AXIAL_STRAIN_PER_STEP: f32 = 0.025;
        const MAX_SHEAR_STRAIN_PER_STEP: f32 = 0.22;

        for _pass in 0..3 {
            for &idx in &self.primary_order {
                let c = &self.constraints[idx];
                let pa = self.bones[c.a].pos;
                let pb = self.bones[c.b].pos;
                let wa = self.bones[c.a].inv_mass;
                let wb = self.bones[c.b].inv_mass;
                let w_sum = wa + wb;
                if w_sum <= 0.0 || c.rest_len <= 1e-5 {
                    continue;
                }
                let va = pa - self.bones[c.a].prev;
                let vb = pb - self.bones[c.b].prev;
                let rel_v = vb - va;
                if !rel_v.is_finite() {
                    continue;
                }
                let delta = pb - pa;
                let dir = delta.normalize_or_zero();
                let mut clamped_rel = if dir.length_squared() > 0.5 {
                    let v_axial = rel_v.dot(dir);
                    let max_axial = c.rest_len * MAX_AXIAL_STRAIN_PER_STEP;
                    let clamped_axial = v_axial.clamp(-max_axial, max_axial);
                    let v_perp = rel_v - dir * v_axial;
                    let max_perp = c.rest_len * MAX_SHEAR_STRAIN_PER_STEP;
                    let perp_len = v_perp.length();
                    let clamped_perp = if perp_len > max_perp && perp_len.is_finite() {
                        v_perp * (max_perp / perp_len)
                    } else {
                        v_perp
                    };
                    dir * clamped_axial + clamped_perp
                } else {
                    let max_total = c.rest_len * MAX_SHEAR_STRAIN_PER_STEP;
                    let len = rel_v.length();
                    if len > max_total && len.is_finite() {
                        rel_v * (max_total / len)
                    } else {
                        rel_v
                    }
                };
                if !clamped_rel.is_finite() {
                    clamped_rel = Vec3::ZERO;
                }
                let excess = rel_v - clamped_rel;
                if excess.length_squared() <= 1e-10 {
                    continue;
                }
                // Shift `va` and `vb` toward their momentum-preserving pair velocity.
                let va_new = va + excess * (wa / w_sum);
                let vb_new = vb - excess * (wb / w_sum);
                self.bones[c.a].prev = pa - va_new;
                self.bones[c.b].prev = pb - vb_new;
            }
        }
    }

    /// Final primary-only Gauss-Seidel polish plus strict floor-aware parent-to-child bone-length
    /// clamp so connected bones never visibly over-stretch even under extreme impulses.
    fn enforce_hard_bone_lengths(&mut self, terrain: &dyn TerrainQuery) {
        if self.rigid_fallback.is_some() || self.primary_order.is_empty() {
            return;
        }
        // Pass 1: stiff primary-only mass-weighted projection without soft sibling interference.
        for _ in 0..4 {
            for &idx in &self.primary_order {
                let c = &self.constraints[idx];
                let pa = self.bones[c.a].pos;
                let pb = self.bones[c.b].pos;
                let delta = pb - pa;
                let len = delta.length();
                if !len.is_finite() || len < 1e-6 {
                    continue;
                }
                let wa = self.bones[c.a].inv_mass;
                let wb = self.bones[c.b].inv_mass;
                let w_sum = wa + wb;
                if w_sum <= 0.0 {
                    continue;
                }
                let corr = delta * (((len - c.rest_len) / len) / w_sum);
                self.bones[c.a].pos += corr * wa;
                self.bones[c.b].pos -= corr * wb;
            }
            for bone in &mut self.bones {
                if !bone.simulated {
                    continue;
                }
                let floor_y = terrain.ground_y(bone.pos.x, bone.pos.z) + bone.radius;
                if bone.pos.y < floor_y {
                    let dy = floor_y - bone.pos.y;
                    bone.pos.y = floor_y;
                    bone.prev.y += dy;
                }
            }
        }

        // Pass 2: exact hierarchical bone-length clamp in parent-before-child order, preserving
        // ground clearance and wall walkability simultaneously.
        const MIN_LEN_RATIO: f32 = 0.99;
        const MAX_LEN_RATIO: f32 = 1.01;
        for &idx in &self.primary_order {
            let c = &self.constraints[idx];
            let pa = self.bones[c.a].pos;
            let pb = self.bones[c.b].pos;
            let delta = pb - pa;
            let len = delta.length();
            let min_len = c.rest_len * MIN_LEN_RATIO;
            let max_len = c.rest_len * MAX_LEN_RATIO;
            if len.is_finite() && len >= min_len && len <= max_len {
                continue;
            }
            let dir = if len.is_finite() && len > 1e-6 {
                delta / len
            } else {
                let fb = self.bones[c.b].init_dir;
                if fb.length_squared() > 0.5 && fb.is_finite() {
                    fb.normalize()
                } else {
                    Vec3::Y
                }
            };
            let target_len = if len.is_finite() {
                len.clamp(min_len, max_len)
            } else {
                c.rest_len
            };
            let mut new_pb = pa + dir * target_len;
            let floor_y = terrain.ground_y(new_pb.x, new_pb.z) + self.bones[c.b].radius;
            if new_pb.y < floor_y {
                let vy = floor_y - pa.y;
                if vy.abs() <= target_len {
                    let horiz_len = (target_len * target_len - vy * vy).max(0.0).sqrt();
                    let hdir = safe_normalize_xz(delta, Vec3::X);
                    new_pb = Vec3::new(pa.x + hdir.x * horiz_len, floor_y, pa.z + hdir.z * horiz_len);
                } else {
                    new_pb.y = floor_y;
                }
            }
            // Avoid pushing a walkable child across an unwalkable wall; pull parent instead if safe.
            if !terrain.is_walkable(new_pb.x, new_pb.z) && terrain.is_walkable(pb.x, pb.z) {
                let mut new_pa = pb - dir * target_len;
                let pa_floor = terrain.ground_y(new_pa.x, new_pa.z) + self.bones[c.a].radius;
                if new_pa.y < pa_floor {
                    let vy = pa_floor - pb.y;
                    if vy.abs() <= target_len {
                        let horiz_len = (target_len * target_len - vy * vy).max(0.0).sqrt();
                        let hdir = safe_normalize_xz(-delta, Vec3::X);
                        new_pa = Vec3::new(pb.x + hdir.x * horiz_len, pa_floor, pb.z + hdir.z * horiz_len);
                    } else {
                        new_pa.y = pa_floor;
                    }
                }
                if terrain.is_walkable(new_pa.x, new_pa.z) {
                    let shift = new_pa - pa;
                    self.bones[c.a].pos = new_pa;
                    self.bones[c.a].prev += shift;
                    continue;
                }
            }
            let shift = new_pb - pb;
            self.bones[c.b].pos = new_pb;
            // Carry `prev` with the hard clamp so positional projection never injects rebound velocity.
            self.bones[c.b].prev += shift;
        }
    }

    /// Wakes the ragdoll immediately and applies an instant velocity/spin kick.
    pub fn apply_impulse(&mut self, event: &ImpulseEvent, impulse_scale: f32, nominal_dt: f32) {
        if !event.is_valid() || impulse_scale <= 0.0 {
            return;
        }
        let origin = Vec3::from(event.origin);
        let com = self.center_of_mass();
        let dist = com.distance(origin);
        if dist > event.radius + self.bound_radius {
            return;
        }

        let falloff = (1.0 - (dist / (event.radius + self.bound_radius)).clamp(0.0, 1.0)).powf(1.25);
        if falloff <= 1e-3 {
            return;
        }

        self.sleeping = false;
        self.low_energy_time = 0.0;
        if event.upward_lift * falloff * impulse_scale > 1.5
            || event.strength * falloff * impulse_scale > 4.0
        {
            self.airborne = true;
            self.landing_target = None;
        }

        let radial_dir = safe_normalize_xz(com - origin, Vec3::X);
        let push_dir = match event.direction {
            Some(d) => {
                let dv = safe_normalize_xz(Vec3::from(d), radial_dir);
                (dv * 0.65 + radial_dir * 0.35).normalize_or_zero()
            }
            None => radial_dir,
        };
        let push_dir = if push_dir.length_squared() > 0.5 {
            push_dir
        } else {
            radial_dir
        };

        let mut dv = (push_dir * (event.strength * falloff) + Vec3::Y * (event.upward_lift * falloff))
            * impulse_scale;
        let dv_len = dv.length();
        const MAX_IMPULSE_DV: f32 = 52.0;
        if dv_len > MAX_IMPULSE_DV && dv_len.is_finite() {
            dv *= MAX_IMPULSE_DV / dv_len;
        }
        let spin_axis = Vec3::Y.cross(push_dir).normalize_or_zero();
        let spin_mag = (event.torque * falloff * impulse_scale * 0.45).clamp(-14.0, 14.0);
        let spin = spin_axis * spin_mag;

        if let Some(rigid) = &mut self.rigid_fallback {
            rigid.vel += dv;
            rigid.ang_vel += spin;
            rigid.flex_vel += event.torque * falloff * 0.4;
            return;
        }

        let dt = nominal_dt.clamp(1.0 / 360.0, 1.0 / 30.0);
        for bone in &mut self.bones {
            if !bone.simulated {
                continue;
            }
            let rel = bone.pos - com;
            let bone_dv = dv + spin.cross(rel);
            // Shifting `prev` backward injects exact instantaneous velocity in Verlet form.
            bone.prev -= bone_dv * dt;
        }
        self.clamp_connected_bone_velocities();
    }

    /// Advances the ragdoll by `dt` seconds against terrain, active vortices, and hero footstep push.
    pub fn step(
        &mut self,
        dt: f32,
        terrain: &dyn TerrainQuery,
        vortices: &[VortexField],
        hero_push: Option<(Vec3, Vec3)>,
        config: &PhysicsConfig,
    ) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.05);
        self.age_s += dt;

        // Check wake triggers for sleeping ragdolls so idle corpses stay zero-cost.
        if self.sleeping {
            let com = self.center_of_mass();
            let vortex_hits = vortices.iter().any(|v| {
                v.remaining_s > 0.0 && com.distance(Vec3::from(v.origin)) <= v.radius + self.bound_radius
            });
            let hero_hits = hero_push.is_some_and(|(hpos, hvel)| {
                hvel.length_squared() > 1.0
                    && Vec3::new(com.x - hpos.x, 0.0, com.z - hpos.z).length()
                        <= 2.2 + self.bound_radius * 0.6
            });
            if !vortex_hits && !hero_hits {
                return;
            }
            self.sleeping = false;
            self.low_energy_time = 0.0;
        }

        let substeps = config.substeps.max(1);
        let sub_dt = dt / (substeps as f32);

        if self.rigid_fallback.is_some() {
            for _ in 0..substeps {
                self.step_rigid_substep(sub_dt, terrain, vortices, hero_push, config);
            }
            self.update_landing_and_airborne(dt, sub_dt, terrain, vortices);
            return;
        }

        let damp = config.air_damping.powf(sub_dt * 60.0);
        let gravity = Vec3::new(0.0, config.gravity, 0.0);
        let bone_count = self.bones.len();
        let mut pre_vel = vec![Vec3::ZERO; bone_count];
        let mut floor_hit = vec![false; bone_count];
        let mut wall_hit: Vec<Option<Vec3>> = vec![None; bone_count];

        for _ in 0..substeps {
            let com = self.center_of_mass();
            // 1. Velocity Verlet integration with gravity, vortices, and hero footstep push.
            for (idx, bone) in self.bones.iter_mut().enumerate() {
                floor_hit[idx] = false;
                wall_hit[idx] = None;
                if !bone.simulated {
                    pre_vel[idx] = Vec3::ZERO;
                    continue;
                }
                let mut vel = (bone.pos - bone.prev) * damp;
                let mut accel = gravity;

                for v in vortices {
                    accel += eval_vortex_accel(bone.pos, v) * config.impulse_scale;
                }
                if let Some((hpos, hvel)) = hero_push {
                    accel += eval_hero_push_accel(bone.pos, hpos, hvel) * config.impulse_scale;
                }

                // Clamp runaway speed to keep numerical stability under extreme stacked explosions.
                let max_step_disp = 60.0 * sub_dt;
                let disp = vel + accel * (sub_dt * sub_dt);
                let disp_len = disp.length();
                let clamped_disp = if disp_len > max_step_disp && disp_len.is_finite() {
                    disp * (max_step_disp / disp_len)
                } else if disp.is_finite() {
                    disp
                } else {
                    Vec3::ZERO
                };

                bone.prev = bone.pos;
                bone.pos += clamped_disp;
                vel = bone.pos - bone.prev;
                if !vel.is_finite() {
                    bone.pos = com;
                    bone.prev = com;
                    vel = Vec3::ZERO;
                }
                pre_vel[idx] = vel;
            }

            // 2. Iterative bone-length distance constraints + positional ground/wall projection.
            for _iter in 0..config.constraint_iterations.max(1) {
                for c in &self.constraints {
                    let pa = self.bones[c.a].pos;
                    let pb = self.bones[c.b].pos;
                    let delta = pb - pa;
                    let len = delta.length();
                    if !len.is_finite() || len < 1e-6 {
                        continue;
                    }
                    let wa = self.bones[c.a].inv_mass;
                    let wb = self.bones[c.b].inv_mass;
                    let w_sum = wa + wb;
                    if w_sum <= 0.0 {
                        continue;
                    }
                    let corr = delta * (((len - c.rest_len) / len) * c.stiffness / w_sum);
                    self.bones[c.a].pos += corr * wa;
                    self.bones[c.b].pos -= corr * wb;
                }

                for (idx, bone) in self.bones.iter_mut().enumerate() {
                    if !bone.simulated {
                        continue;
                    }
                    project_bone_terrain_and_walls(bone, terrain, &mut floor_hit[idx], &mut wall_hit[idx]);
                }
            }

            // 2a. Final primary bone-length polish and exact hierarchical clamp so limbs never
            //     visibly over-stretch after terrain/wall projection or high-intensity blasts.
            self.enforce_hard_bone_lengths(terrain);

            // 2b. Apply floor friction/bounce and wall ricochet once per substep using pre-projection velocity.
            for (idx, bone) in self.bones.iter_mut().enumerate() {
                if !bone.simulated {
                    continue;
                }
                apply_bone_contact_response(
                    bone,
                    pre_vel[idx],
                    floor_hit[idx],
                    wall_hit[idx],
                    terrain,
                    config,
                );
            }
            self.clamp_connected_bone_velocities();

            // 3. Clamp maximum horizontal drift from the server-authoritative corpse tile
            //    uniformly across all bones so bone lengths stay exact.
            self.clamp_visual_drift(config.max_corpse_drift_hd);
        }

        // 4. Synchronize rigid helper/socket/finger bones to their simulated parent positions.
        self.sync_rigid_detail_positions();

        // 4b. Apply smooth authoritative landing convergence (when present) and update airborne flag.
        self.update_landing_and_airborne(dt, sub_dt, terrain, vortices);

        // 5. Evaluate kinetic energy for sleep settling.
        let mut ke = 0.0f32;
        let inv_dt = 1.0 / sub_dt.max(1e-4);
        for bone in &self.bones {
            if !bone.simulated {
                continue;
            }
            let v = (bone.pos - bone.prev) * inv_dt;
            let mass = 1.0 / bone.inv_mass.max(1e-3);
            ke += 0.5 * mass * v.length_squared();
        }
        let avg_ke = ke / (self.bones.len().max(1) as f32);
        if avg_ke < config.sleep_energy_threshold && self.landing_target.is_none() {
            self.low_energy_time += dt;
            if self.low_energy_time >= config.sleep_delay_s {
                self.sleeping = true;
                self.airborne = false;
                for bone in &mut self.bones {
                    bone.prev = bone.pos;
                }
            }
        } else {
            self.low_energy_time = 0.0;
        }
    }

    fn update_landing_and_airborne(
        &mut self,
        dt: f32,
        sub_dt: f32,
        terrain: &dyn TerrainQuery,
        vortices: &[VortexField],
    ) {
        // Smoothly converge onto the server's authoritative landing coordinates (bone-length preserving).
        if let Some([tx, tz]) = self.landing_target {
            let com = self.center_of_mass();
            let alpha = (1.0 - (-12.0 * dt).exp()).clamp(0.0, 1.0);
            let h_damp = (1.0 - 8.0 * dt).clamp(0.0, 1.0);
            let dx = tx - com.x;
            let dz = tz - com.z;
            let dist_xz = dx.hypot(dz);
            let step_x = dx * alpha;
            let step_z = dz * alpha;
            let target_floor = terrain.ground_y(tx, tz);
            let mut settled_h = true;

            if let Some(rigid) = &mut self.rigid_fallback {
                rigid.com.x += step_x;
                rigid.com.z += step_z;
                let rest_y = target_floor + rigid.radius;
                if rigid.com.y > rest_y {
                    rigid.com.y += (rest_y - rigid.com.y) * alpha;
                }
                rigid.vel *= (1.0 - 6.0 * dt).clamp(0.0, 1.0);
            } else {
                let mut min_clear = f32::INFINITY;
                for bone in &self.bones {
                    if bone.simulated {
                        let floor_y = terrain.ground_y(bone.pos.x, bone.pos.z) + bone.radius;
                        min_clear = min_clear.min((bone.pos.y - floor_y).max(0.0));
                    }
                }
                if !min_clear.is_finite() {
                    min_clear = 0.0;
                }
                let step_y = -min_clear * alpha;
                let shift = Vec3::new(step_x, step_y, step_z);
                let inv_sub_dt = 1.0 / sub_dt.max(1e-4);
                let mut max_h_speed = 0.0f32;
                let mut max_v_speed = 0.0f32;
                let mut touched_floor = false;
                for bone in &mut self.bones {
                    let vx = (bone.pos.x - bone.prev.x) * h_damp;
                    let vy = (bone.pos.y - bone.prev.y) * h_damp;
                    let vz = (bone.pos.z - bone.prev.z) * h_damp;
                    bone.pos += shift;
                    bone.prev.x = bone.pos.x - vx;
                    bone.prev.y = bone.pos.y - vy;
                    bone.prev.z = bone.pos.z - vz;
                    if bone.simulated {
                        max_h_speed = max_h_speed.max(vx.hypot(vz) * inv_sub_dt);
                        max_v_speed = max_v_speed.max(vy.abs() * inv_sub_dt);
                    }
                    let floor_y = terrain.ground_y(bone.pos.x, bone.pos.z) + bone.radius;
                    if bone.pos.y < floor_y {
                        bone.pos.y = floor_y;
                        bone.prev.y = floor_y;
                        touched_floor = true;
                    }
                }
                if touched_floor {
                    self.enforce_hard_bone_lengths(terrain);
                }
                let post_clear = (min_clear + step_y).max(0.0);
                settled_h = max_h_speed < 0.8 && max_v_speed < 1.2 && post_clear <= 0.12;
            }
            self.airborne = false;
            if dist_xz < 0.06 && settled_h {
                // Final snap of tiny sub-millimeter residual once smoothly converged and damped.
                let final_dx = tx - self.center_of_mass().x;
                let final_dz = tz - self.center_of_mass().z;
                if let Some(rigid) = &mut self.rigid_fallback {
                    rigid.com.x += final_dx;
                    rigid.com.z += final_dz;
                    rigid.vel = Vec3::ZERO;
                } else {
                    let shift = Vec3::new(final_dx, 0.0, final_dz);
                    for bone in &mut self.bones {
                        bone.pos += shift;
                        bone.prev = bone.pos;
                    }
                }
                self.landing_target = None;
            }
            return;
        }

        // Unmodded / in-flight airborne tracking from vortex overlap, height clearance, and velocity.
        if self.airborne_hold_s > 0.0 {
            self.airborne_hold_s = (self.airborne_hold_s - dt).max(0.0);
            self.airborne = true;
            return;
        }
        let com = self.center_of_mass();
        let vortex_lifting = vortices.iter().any(|v| {
            v.remaining_s > 0.0
                && v.upward_lift > 1.0
                && com.distance(Vec3::from(v.origin)) <= v.radius + self.bound_radius
        });
        if vortex_lifting {
            self.airborne = true;
            return;
        }
        if let Some(rigid) = &self.rigid_fallback {
            let floor_y = terrain.ground_y(rigid.com.x, rigid.com.z) + rigid.radius;
            let clearance = rigid.com.y - floor_y;
            let speed_h = rigid.vel.x.hypot(rigid.vel.z);
            if clearance > 0.35 || rigid.vel.y > 1.8 {
                self.airborne = true;
            } else if clearance <= 0.2 && rigid.vel.y.abs() < 1.2 && speed_h < 2.2 {
                self.airborne = false;
            }
            return;
        }
        let mut min_clearance = f32::MAX;
        let mut max_speed_sq = 0.0f32;
        let inv_dt = 1.0 / (dt / 3.0).max(1e-4);
        for b in &self.bones {
            if !b.simulated {
                continue;
            }
            let floor_y = terrain.ground_y(b.pos.x, b.pos.z) + b.radius;
            min_clearance = min_clearance.min(b.pos.y - floor_y);
            let v = (b.pos - b.prev) * inv_dt;
            max_speed_sq = max_speed_sq.max(v.length_squared());
        }
        if min_clearance > 0.45 {
            self.airborne = true;
        } else if min_clearance <= 0.2 && max_speed_sq < 6.0 {
            self.airborne = false;
        }
    }

    fn step_rigid_substep(
        &mut self,
        dt: f32,
        terrain: &dyn TerrainQuery,
        vortices: &[VortexField],
        hero_push: Option<(Vec3, Vec3)>,
        config: &PhysicsConfig,
    ) {
        let Some(rigid) = &mut self.rigid_fallback else {
            return;
        };
        let damp = config.air_damping.powf(dt * 60.0);
        let mut accel = Vec3::new(0.0, config.gravity, 0.0);
        let mut torque = Vec3::ZERO;
        for v in vortices {
            let va = eval_vortex_accel(rigid.com, v) * config.impulse_scale;
            accel += va;
            if va.length_squared() > 1e-4 {
                torque += Vec3::Y * (v.swirl_strength * 0.06);
            }
        }
        if let Some((hpos, hvel)) = hero_push {
            accel += eval_hero_push_accel(rigid.com, hpos, hvel) * config.impulse_scale;
        }

        let prev_com = rigid.com;
        rigid.vel = (rigid.vel + accel * dt) * damp;
        rigid.com += rigid.vel * dt;
        rigid.ang_vel = (rigid.ang_vel + torque * dt) * damp;

        // Ground collision with slope normal bounce and friction.
        let floor_y = terrain.ground_y(rigid.com.x, rigid.com.z) + rigid.radius;
        if rigid.com.y < floor_y {
            let n = terrain.ground_normal(rigid.com.x, rigid.com.z);
            rigid.com.y = floor_y;
            let vn = rigid.vel.dot(n);
            if vn < 0.0 {
                let vt = rigid.vel - n * vn;
                let bounce = if -vn > 1.2 {
                    -vn * config.ground_restitution
                } else {
                    0.0
                };
                rigid.vel = vt * (1.0 - config.ground_friction).clamp(0.0, 1.0) + n * bounce;
                rigid.ang_vel *= (1.0 - config.ground_friction * 0.5).clamp(0.1, 1.0);
                // Roll torque from tangential ground velocity.
                let roll = n.cross(vt) * 0.15;
                rigid.ang_vel += roll * dt * 10.0;
            }
        }

        // Wall collision & ricochet.
        if !terrain.is_walkable(rigid.com.x, rigid.com.z) && terrain.is_walkable(prev_com.x, prev_com.z) {
            let wall_n = estimate_wall_normal(prev_com, rigid.com, terrain);
            rigid.com.x = prev_com.x;
            rigid.com.z = prev_com.z;
            let vn = rigid.vel.x * wall_n.x + rigid.vel.z * wall_n.z;
            if vn < 0.0 {
                let reflect = (1.0 + config.wall_restitution) * vn;
                rigid.vel.x -= reflect * wall_n.x;
                rigid.vel.z -= reflect * wall_n.z;
                rigid.ang_vel += Vec3::Y * (vn.abs() * 0.35);
            }
        }

        // Clamp horizontal drift from server anchor.
        let delta_xz = Vec3::new(
            rigid.com.x - self.server_anchor.x,
            0.0,
            rigid.com.z - self.server_anchor.z,
        );
        let dist_xz = delta_xz.length();
        if dist_xz > config.max_corpse_drift_hd && dist_xz.is_finite() {
            let clamped = delta_xz * (config.max_corpse_drift_hd / dist_xz);
            rigid.com.x = self.server_anchor.x + clamped.x;
            rigid.com.z = self.server_anchor.z + clamped.z;
            let out_n = delta_xz / dist_xz;
            let v_out = rigid.vel.dot(out_n);
            if v_out > 0.0 {
                rigid.vel -= out_n * v_out;
            }
        }

        // Integrate rigid rotation & child joint flex spring.
        let ang_speed = rigid.ang_vel.length();
        if ang_speed > 1e-5 && ang_speed.is_finite() {
            let dq = Quat::from_axis_angle(rigid.ang_vel / ang_speed, ang_speed * dt);
            rigid.rot = (dq * rigid.rot).normalize();
        }
        let flex_accel = -140.0 * rigid.flex_angle - 14.0 * rigid.flex_vel;
        rigid.flex_vel += flex_accel * dt;
        rigid.flex_angle = (rigid.flex_angle + rigid.flex_vel * dt).clamp(-0.45, 0.45);

        let energy = 0.5 * rigid.vel.length_squared() + 0.25 * rigid.ang_vel.length_squared();
        if energy < config.sleep_energy_threshold {
            self.low_energy_time += dt;
            if self.low_energy_time >= config.sleep_delay_s {
                self.sleeping = true;
                rigid.vel = Vec3::ZERO;
                rigid.ang_vel = Vec3::ZERO;
                rigid.flex_vel = 0.0;
            }
        } else {
            self.low_energy_time = 0.0;
        }
    }

    fn clamp_visual_drift(&mut self, max_drift: f32) {
        let com = self.center_of_mass();
        let dx = com.x - self.server_anchor.x;
        let dz = com.z - self.server_anchor.z;
        let dist = dx.hypot(dz);
        if dist > max_drift && dist.is_finite() {
            let pull = (dist - max_drift) / dist;
            let shift = Vec3::new(-dx * pull, 0.0, -dz * pull);
            for bone in &mut self.bones {
                bone.pos += shift;
                bone.prev += shift * 0.5;
            }
        }
    }

    fn sync_rigid_detail_positions(&mut self) {
        let n = self.bones.len();
        for i in 0..n {
            if self.bones[i].simulated {
                continue;
            }
            let p = self.bones[i].parent;
            if p >= 0 && (p as usize) < n {
                let pi = p as usize;
                let parent_pos = self.bones[pi].pos;
                self.bones[i].pos = parent_pos + self.bones[i].rigid_local_offset;
                self.bones[i].prev = self.bones[i].pos;
            }
        }
    }

    /// Reconstructs an actor-local `d2r_animation::Pose` (`world` + `skin` matrices)
    /// compatible with both GPU key-4 palette skinning and CPU vertex skinning.
    pub fn build_pose(&self, skeleton: &Skeleton, actor_world: &Matrix) -> Pose {
        let actor_m = mat4_from_row(actor_world);
        let actor_inv = if actor_m.determinant().abs() > 1e-8 {
            actor_m.inverse()
        } else {
            Mat4::IDENTITY
        };
        let n = skeleton.bones.len().min(self.bones.len());
        let mut world_mats = Vec::with_capacity(n);
        let mut skin_mats = Vec::with_capacity(n);
        let mut world_rots = vec![Quat::IDENTITY; n];
        let mut world_positions = vec![Vec3::ZERO; n];

        if let Some(rigid) = &self.rigid_fallback {
            for i in 0..n {
                let flex_q = if i > 0 {
                    Quat::from_rotation_x(rigid.flex_angle)
                } else {
                    Quat::IDENTITY
                };
                let bone_rot = (rigid.rot * flex_q * rigid.bone_init_rots[i]).normalize();
                let bone_pos = rigid.com + rigid.rot * rigid.bone_offsets[i];
                let bone_world = compose_affine(bone_pos, bone_rot, rigid.bone_init_scales[i]);
                let local_world = row_from_mat4(actor_inv * bone_world);
                let skin = multiply(&skeleton.bones[i].inverse, &local_world);
                world_mats.push(local_world);
                skin_mats.push(skin);
            }
            return Pose {
                local: world_mats.clone(),
                world: world_mats,
                skin: skin_mats,
            };
        }

        // Articulated bone orientation reconstruction (parent-first order).
        for i in 0..n {
            let b = &self.bones[i];
            let (pos, rot) = if b.simulated {
                let target_rot = if let Some(ci) = b.primary_child {
                    let cur_dir = (self.bones[ci].pos - b.pos).normalize_or_zero();
                    let delta = safe_rotation_arc(b.init_dir, cur_dir);
                    (delta * b.init_rot).normalize()
                } else if b.parent >= 0 && (b.parent as usize) < n {
                    let pi = b.parent as usize;
                    let cur_dir = (b.pos - world_positions[pi]).normalize_or_zero();
                    let delta = safe_rotation_arc(b.init_dir, cur_dir);
                    let aligned = (delta * b.init_rot).normalize();
                    let parent_driven = (world_rots[pi] * b.rigid_local_rot).normalize();
                    parent_driven.slerp(aligned, 0.7).normalize()
                } else {
                    b.init_rot
                };
                (b.pos, target_rot)
            } else if b.parent >= 0 && (b.parent as usize) < n {
                let pi = b.parent as usize;
                let rot = (world_rots[pi] * b.rigid_local_rot).normalize();
                let pos = world_positions[pi] + world_rots[pi] * b.rigid_local_offset;
                (pos, rot)
            } else {
                (b.pos, b.init_rot)
            };

            world_positions[i] = if pos.is_finite() { pos } else { self.server_anchor };
            world_rots[i] = if rot.is_finite() { rot } else { Quat::IDENTITY };

            let bone_world = compose_affine(world_positions[i], world_rots[i], b.init_scale);
            let local_world = row_from_mat4(actor_inv * bone_world);
            let skin = multiply(&skeleton.bones[i].inverse, &local_world);
            world_mats.push(local_world);
            skin_mats.push(skin);
        }

        Pose {
            local: world_mats.clone(),
            world: world_mats,
            skin: skin_mats,
        }
    }
}

fn project_bone_terrain_and_walls(
    bone: &mut VerletBone,
    terrain: &dyn TerrainQuery,
    floor_hit: &mut bool,
    wall_hit: &mut Option<Vec3>,
) {
    let floor_y = terrain.ground_y(bone.pos.x, bone.pos.z) + bone.radius;
    if bone.pos.y < floor_y {
        // Positional depenetration shifts `prev.y` by the same lift so resting bones
        // below radius height never receive an artificial upward launch impulse.
        let dy = floor_y - bone.pos.y;
        bone.pos.y = floor_y;
        bone.prev.y += dy;
        *floor_hit = true;
    }

    if !terrain.is_walkable(bone.pos.x, bone.pos.z) && terrain.is_walkable(bone.prev.x, bone.prev.z) {
        if wall_hit.is_none() {
            *wall_hit = Some(estimate_wall_normal(bone.prev, bone.pos, terrain));
        }
        // Place the bone on the walkable side of the wall boundary without losing the step.
        let px = bone.prev.x;
        let pz = bone.prev.z;
        let cx = bone.pos.x;
        let cz = bone.pos.z;
        let mut lo = 0.0f32;
        let mut hi = 1.0f32;
        for _ in 0..6 {
            let mid = 0.5 * (lo + hi);
            if terrain.is_walkable(px + (cx - px) * mid, pz + (cz - pz) * mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        bone.pos.x = px + (cx - px) * lo;
        bone.pos.z = pz + (cz - pz) * lo;
    }
}

fn apply_bone_contact_response(
    bone: &mut VerletBone,
    pre_vel: Vec3,
    floor_hit: bool,
    wall_hit: Option<Vec3>,
    terrain: &dyn TerrainQuery,
    config: &PhysicsConfig,
) {
    if floor_hit {
        let n = terrain.ground_normal(bone.pos.x, bone.pos.z);
        let vel = bone.pos - bone.prev;
        let vn = vel.dot(n).min(pre_vel.dot(n));
        if vn < 0.0 {
            let vt = vel - n * vel.dot(n);
            let bounce = if -vn > 0.025 {
                -vn * config.ground_restitution
            } else {
                0.0
            };
            let new_vel = vt * (1.0 - config.ground_friction).clamp(0.0, 1.0) + n * bounce;
            bone.prev = bone.pos - new_vel;
        }
    }

    if let Some(wall_n) = wall_hit {
        let vn = pre_vel.x * wall_n.x + pre_vel.z * wall_n.z;
        if vn < 0.0 {
            let reflect = (1.0 + config.wall_restitution) * vn;
            let new_vx = pre_vel.x - reflect * wall_n.x;
            let new_vz = pre_vel.z - reflect * wall_n.z;
            bone.prev.x = bone.pos.x - new_vx;
            bone.prev.z = bone.pos.z - new_vz;
        }
    }
}

fn estimate_wall_normal(prev: Vec3, cur: Vec3, terrain: &dyn TerrainQuery) -> Vec3 {
    let x_blocked = !terrain.is_walkable(cur.x, prev.z);
    let z_blocked = !terrain.is_walkable(prev.x, cur.z);
    let dx = cur.x - prev.x;
    let dz = cur.z - prev.z;
    let nx = if x_blocked { -dx.signum() } else { 0.0 };
    let nz = if z_blocked { -dz.signum() } else { 0.0 };
    let n = Vec3::new(nx, 0.0, nz);
    if n.length_squared() > 0.25 {
        n.normalize()
    } else {
        safe_normalize_xz(prev - cur, Vec3::X)
    }
}

fn eval_vortex_accel(pos: Vec3, v: &VortexField) -> Vec3 {
    let origin = Vec3::from(v.origin);
    let offset = pos - origin;
    let horiz = Vec3::new(offset.x, 0.0, offset.z);
    let dist = horiz.length();
    if dist > v.radius || !dist.is_finite() {
        return Vec3::ZERO;
    }
    let falloff = (1.0 - dist / v.radius).clamp(0.0, 1.0);
    let radial = if dist > 1e-4 {
        horiz / dist
    } else {
        Vec3::X
    };
    // Tangent around +Y (counter-clockwise when swirl_strength > 0).
    let tangent = Vec3::new(-radial.z, 0.0, radial.x);
    let swirl = tangent * (v.swirl_strength * falloff);
    // Avoid collapsing everything into a singular point at the exact center.
    let pull_factor = if dist > 0.6 { falloff } else { -falloff * 0.25 };
    let pull = -radial * (v.inward_pull * pull_factor);
    // Updraft overcomes gravity inside the vortex core and tapers off with height
    // so corpses swirl smoothly inside the funnel instead of staying pinned to the floor.
    let height_above = (pos.y - origin.y).max(0.0);
    let height_taper = (1.0 - height_above / 5.5).clamp(0.0, 1.0);
    let lift = if v.upward_lift > 0.0 {
        Vec3::Y * ((34.0 + v.upward_lift) * falloff * height_taper)
    } else {
        Vec3::ZERO
    };
    swirl + pull + lift
}

fn eval_hero_push_accel(pos: Vec3, hero_pos: Vec3, hero_vel: Vec3) -> Vec3 {
    let speed = hero_vel.length();
    if speed < 0.8 {
        return Vec3::ZERO;
    }
    let offset = Vec3::new(pos.x - hero_pos.x, 0.0, pos.z - hero_pos.z);
    let dist = offset.length();
    const HERO_PUSH_RADIUS: f32 = 2.0;
    if dist >= HERO_PUSH_RADIUS || !dist.is_finite() {
        return Vec3::ZERO;
    }
    let falloff = 1.0 - dist / HERO_PUSH_RADIUS;
    let away = if dist > 1e-4 {
        offset / dist
    } else {
        safe_normalize_xz(hero_vel, Vec3::X)
    };
    let hdir = safe_normalize_xz(hero_vel, away);
    let dir = (away * 0.65 + hdir * 0.35).normalize_or_zero();
    dir * (speed * 16.0 * falloff) + Vec3::Y * (speed * 3.0 * falloff)
}

fn is_detail_bone_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("finger")
        || lower.contains("thumb")
        || lower.contains("toe")
        || lower.contains("eye")
        || lower.contains("jaw")
        || lower.contains("eyelid")
        || lower.contains("brow")
        || lower.contains("tongue")
        || lower.contains("socket")
        || lower.contains("attach")
        || lower.contains("vfx")
        || lower.contains("fx_")
        || lower.contains("fx.")
        || lower.contains("weapon_loc")
}

fn is_torso_bone_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("pelvis")
        || lower.contains("hip")
        || lower.contains("spine")
        || lower.contains("chest")
        || lower.contains("torso")
        || lower.contains("rib")
}

fn classify_bone_mass(name: &str, is_root: bool) -> f32 {
    if is_root {
        return 3.0;
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("pelvis") || lower.contains("hip") || lower.contains("spine") || lower.contains("chest") || lower.contains("torso") {
        2.5
    } else if lower.contains("head") || lower.contains("neck") || lower.contains("thigh") || lower.contains("upperarm") || lower.contains("shoulder") {
        1.4
    } else if lower.contains("hand") || lower.contains("foot") || lower.contains("tail") || lower.contains("wing") {
        0.7
    } else {
        1.0
    }
}

// ---------------------------------------------------------------------------
// Living Monster Directional Hit-Lean Recoil
// ---------------------------------------------------------------------------

/// Damped harmonic spring state driving additive upper-body lean away from incoming hits.
#[derive(Clone, Debug)]
pub struct HitRecoilState {
    /// Horizontal world-space axis to rotate upper body around (`Vec3::Y.cross(hit_dir)`).
    pub lean_axis: Vec3,
    /// Horizontal hit direction (away from attacker/blast).
    pub hit_dir: Vec3,
    /// Current lean angle in radians (`-0.55..=0.55`).
    pub angle: f32,
    /// Angular velocity in rad/s.
    pub ang_vel: f32,
    /// Subtle horizontal stagger offset in HD units.
    pub push_offset: f32,
    /// Stagger velocity in HD units/s.
    pub push_vel: f32,
}

impl Default for HitRecoilState {
    fn default() -> Self {
        Self {
            lean_axis: Vec3::X,
            hit_dir: Vec3::Z,
            angle: 0.0,
            ang_vel: 0.0,
            push_offset: 0.0,
            push_vel: 0.0,
        }
    }
}

impl HitRecoilState {
    /// Applies a directional hit impulse away from the attacker or blast.
    pub fn kick(&mut self, away_dir: Vec3, strength: f32) {
        let dir = safe_normalize_xz(away_dir, self.hit_dir);
        let axis = Vec3::Y.cross(dir).normalize_or_zero();
        let axis = if axis.length_squared() > 0.5 { axis } else { Vec3::X };
        self.hit_dir = dir;
        self.lean_axis = axis;
        let s = strength.clamp(0.1, 3.0);
        self.ang_vel = (self.ang_vel + 6.5 * s).clamp(-14.0, 14.0);
        self.push_vel = (self.push_vel + 2.6 * s).clamp(-8.0, 8.0);
    }

    /// Steps the critically/under-damped elastic recoil spring.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.05);
        // Semi-implicit Euler in 2 substeps for unconditional stability.
        let h = dt * 0.5;
        for _ in 0..2 {
            let ang_acc = -175.0 * self.angle - 18.0 * self.ang_vel;
            self.ang_vel += ang_acc * h;
            self.angle = (self.angle + self.ang_vel * h).clamp(-0.55, 0.55);

            let push_acc = -160.0 * self.push_offset - 19.0 * self.push_vel;
            self.push_vel += push_acc * h;
            self.push_offset = (self.push_offset + self.push_vel * h).clamp(-0.45, 0.45);
        }
        if !self.angle.is_finite() || !self.ang_vel.is_finite() {
            self.angle = 0.0;
            self.ang_vel = 0.0;
        }
        if !self.push_offset.is_finite() || !self.push_vel.is_finite() {
            self.push_offset = 0.0;
            self.push_vel = 0.0;
        }
    }

    /// Returns `true` while the recoil spring still has visible energy.
    pub fn is_active(&self) -> bool {
        self.angle.abs() > 1e-3
            || self.ang_vel.abs() > 1e-2
            || self.push_offset.abs() > 1e-3
            || self.push_vel.abs() > 1e-2
    }
}

/// Computes per-bone upper-body lean weights (`0.0` feet/legs -> `1.0` chest/neck/head/arms)
/// from bone names and skeletal hierarchy so every monster species recoils naturally.
pub fn classify_upper_body_weights(skeleton: &Skeleton) -> Vec<f32> {
    let n = skeleton.bones.len();
    let mut weights = vec![0.0f32; n];
    let mut named_upper = false;

    for (i, b) in skeleton.bones.iter().enumerate() {
        let lower = b.name.to_ascii_lowercase();
        let w = if lower.contains("foot")
            || lower.contains("toe")
            || lower.contains("ankle")
            || lower.contains("shin")
            || lower.contains("calf")
            || lower.contains("knee")
            || lower.contains("thigh")
            || lower.contains("leg")
        {
            0.0
        } else if lower.contains("head") || lower.contains("neck") || lower.contains("jaw") {
            named_upper = true;
            1.0
        } else if lower.contains("chest")
            || lower.contains("rib")
            || lower.contains("shoulder")
            || lower.contains("clavicle")
            || lower.contains("arm")
            || lower.contains("hand")
            || lower.contains("wing")
        {
            named_upper = true;
            0.9
        } else if lower.contains("spine2") || lower.contains("spine3") || lower.contains("upper") {
            named_upper = true;
            0.85
        } else if lower.contains("spine") || lower.contains("torso") {
            named_upper = true;
            0.65
        } else if lower.contains("pelvis") || lower.contains("hip") {
            0.35
        } else if b.parent >= 0 && (b.parent as usize) < i {
            // Inherit parent weight for unnamed children (accessories, weapons, horns).
            weights[b.parent as usize]
        } else {
            0.25
        };
        weights[i] = w;
    }

    // Fallback for non-humanoid skeletons without standard spine/chest names:
    // ramp smoothly by depth from the root bone so non-root segments flex cleanly.
    if !named_upper && n > 1 {
        let mut depth = vec![0u32; n];
        let mut max_depth = 1u32;
        for (i, b) in skeleton.bones.iter().enumerate() {
            if b.parent >= 0 && (b.parent as usize) < i {
                depth[i] = depth[b.parent as usize] + 1;
                max_depth = max_depth.max(depth[i]);
            }
        }
        for i in 0..n {
            weights[i] = if i == 0 {
                0.25
            } else {
                (0.35 + 0.65 * (depth[i] as f32 / max_depth as f32)).clamp(0.0, 1.0)
            };
        }
    }

    weights
}

/// Applies additive living hit-lean recoil to an animated [`Pose`] without overriding the
/// underlying walk, attack, or hit-recovery clip.
pub fn apply_hit_recoil(
    skeleton: &Skeleton,
    base_pose: &Pose,
    actor_world: &Matrix,
    recoil: &HitRecoilState,
) -> Pose {
    if !recoil.is_active() {
        return base_pose.clone();
    }
    let actor_m = mat4_from_row(actor_world);
    let actor_inv = if actor_m.determinant().abs() > 1e-8 {
        actor_m.inverse()
    } else {
        Mat4::IDENTITY
    };
    let n = skeleton.bones.len().min(base_pose.world.len());
    let weights = classify_upper_body_weights(skeleton);
    let anchor = actor_m.w_axis.truncate();

    // Pivot slightly above ground (pelvis height) so feet stay planted while torso snaps back.
    let pivot = anchor + Vec3::Y * 1.4;
    let axis = if recoil.lean_axis.length_squared() > 0.5 && recoil.lean_axis.is_finite() {
        recoil.lean_axis.normalize()
    } else {
        Vec3::X
    };
    let push_vec = safe_normalize_xz(recoil.hit_dir, Vec3::Z) * recoil.push_offset;

    let mut world = Vec::with_capacity(n);
    let mut skin = Vec::with_capacity(n);

    for i in 0..n {
        let w = weights[i];
        if w <= 1e-4 {
            world.push(base_pose.world[i]);
            skin.push(base_pose.skin[i]);
            continue;
        }
        let bw = actor_m * mat4_from_row(&base_pose.world[i]);
        let (pos, rot, scale) = decompose_affine(bw);
        let q = Quat::from_axis_angle(axis, recoil.angle * w);
        let new_pos = pivot + q * (pos - pivot) + push_vec * w;
        let new_rot = (q * rot).normalize();
        let new_bw = compose_affine(new_pos, new_rot, scale);
        let local_world = row_from_mat4(actor_inv * new_bw);
        let bone_skin = multiply(&skeleton.bones[i].inverse, &local_world);
        world.push(local_world);
        skin.push(bone_skin);
    }

    Pose {
        local: base_pose.local.clone(),
        world,
        skin,
    }
}

// ---------------------------------------------------------------------------
// Reactive World Scenery & Props
// ---------------------------------------------------------------------------

/// Reaction category for placed world props and clutter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropClass {
    /// Structural walls, buildings, doors, waypoints, shrines, portals, stashes (never displaced).
    Static,
    /// Foliage, bushes, banners, flags, hanging chains/lanterns, cloth (wind sway + blast bend).
    Swayable,
    /// Barrels, urns, crates, jars, pots, baskets, bone piles, clutter (tilt, topple, and scatter).
    Scatterable,
}

/// Classifies a placed model path into its reactive scenery category.
///
/// Animated interactive objects (`is_animated == true`, e.g. doors, levers, chests) are always
/// treated as [`PropClass::Static`] so click targets and door animations stay exact.
pub fn classify_prop_path(path: &str, is_animated: bool) -> PropClass {
    if is_animated {
        return PropClass::Static;
    }
    let lower = path.to_ascii_lowercase();

    // Structural, architectural, and interactive gameplay fixtures must never move.
    const STATIC_KEYWORDS: &[&str] = &[
        "door", "gate", "wall", "pillar", "column", "arch", "bridge", "stair", "floor",
        "ground", "roof", "house", "building", "tower", "shrine", "waypoint", "portal",
        "stash", "well", "altar", "forge", "anvil", "statue", "obelisk", "monolith",
        "cliff", "ramp", "dock", "pier", "fort", "keep", "palace", "temple", "cathedral",
        "tomb", "crypt", "cellar", "sewer", "cairn", "gibbet_base", "fence_stone", "ledge",
    ];
    if STATIC_KEYWORDS.iter().any(|k| lower.contains(k)) {
        return PropClass::Static;
    }

    const SCATTER_KEYWORDS: &[&str] = &[
        "barrel", "urn", "crate", "box", "jar", "pot", "vase", "jug", "basket", "keg",
        "cask", "sack", "bag", "bucket", "pail", "stool", "chair", "bench", "bonepile",
        "skullpile", "bones", "skull", "rubble", "debris", "woodpile", "log", "plank",
        "casket", "coffin", "rack", "stand", "table", "cart", "wheel", "candle", "chest_small",
        "pottery", "amphora", "breakable", "clutter",
    ];
    if SCATTER_KEYWORDS.iter().any(|k| lower.contains(k)) {
        return PropClass::Scatterable;
    }

    const SWAY_KEYWORDS: &[&str] = &[
        "bush", "shrub", "fern", "plant", "flower", "weed", "grass", "reed", "cattail",
        "ivy", "vine", "foliage", "leaf", "leaves", "branch", "sapling", "banner", "flag",
        "pennant", "cloth", "curtain", "tapest", "tent", "awning", "hanging", "chain",
        "lantern", "sign", "cage", "rope", "web", "cobweb", "torch", "brazier", "tree_small",
    ];
    if SWAY_KEYWORDS.iter().any(|k| lower.contains(k)) {
        return PropClass::Swayable;
    }

    PropClass::Static
}

/// Per-prop presentation reaction state (sway, tilt, topple, and scatter offset).
#[derive(Clone, Debug)]
pub struct PropBody {
    pub class: PropClass,
    pub base_pos: Vec3,
    /// Tilt angles `(pitch_x, roll_z)` in radians around the prop's base pivot.
    pub tilt_xz: [f32; 2],
    /// Angular velocities `(vel_x, vel_z)` in rad/s.
    pub tilt_vel: [f32; 2],
    /// Horizontal + vertical scatter displacement from `base_pos` (used by `Scatterable`).
    pub offset: Vec3,
    /// Linear scatter velocity in HD units/s.
    pub vel: Vec3,
    /// True once a strong blast/vortex has toppled this scatterable prop onto its side.
    pub toppled: bool,
    /// Rest tilt target when toppled (`pitch_x, roll_z`).
    pub rest_tilt_xz: [f32; 2],
    last_seen_frame: u64,
}

impl PropBody {
    pub fn new(class: PropClass, base_pos: Vec3) -> Self {
        Self {
            class,
            base_pos,
            tilt_xz: [0.0, 0.0],
            tilt_vel: [0.0, 0.0],
            offset: Vec3::ZERO,
            vel: Vec3::ZERO,
            toppled: false,
            rest_tilt_xz: [0.0, 0.0],
            last_seen_frame: 0,
        }
    }

    /// Applies an [`ImpulseEvent`] onto this prop (sway bend or scatter/topple).
    pub fn apply_impulse(&mut self, event: &ImpulseEvent, scale: f32) {
        if self.class == PropClass::Static || !event.is_valid() || scale <= 0.0 {
            return;
        }
        let origin = Vec3::from(event.origin);
        let pos = self.base_pos + self.offset;
        let dist = pos.distance(origin);
        if dist > event.radius {
            return;
        }
        let falloff = (1.0 - dist / event.radius).clamp(0.0, 1.0);
        let radial = safe_normalize_xz(pos - origin, Vec3::X);
        let dir = match event.direction {
            Some(d) => (safe_normalize_xz(Vec3::from(d), radial) * 0.6 + radial * 0.4).normalize_or_zero(),
            None => radial,
        };
        let dir = if dir.length_squared() > 0.5 { dir } else { radial };
        let force = event.strength * falloff * scale;

        // Tilt away from blast (`+Z` push pitches around `+X`, `+X` push rolls around `-Z`).
        self.tilt_vel[0] = (self.tilt_vel[0] + dir.z * force * 0.45).clamp(-12.0, 12.0);
        self.tilt_vel[1] = (self.tilt_vel[1] - dir.x * force * 0.45).clamp(-12.0, 12.0);

        if self.class == PropClass::Scatterable && force > 3.5 {
            self.vel += dir * (force * 0.35) + Vec3::Y * ((event.upward_lift * 0.25 + 1.5) * falloff * scale);
            if force > 7.5 {
                self.toppled = true;
                // Settle onto its side (~78 degrees) along the blast direction.
                let angle = 1.36;
                self.rest_tilt_xz = [dir.z * angle, -dir.x * angle];
            }
        }
    }

    /// Steps wind sway, hero brush-aside, vortex force, and damped spring / topple recovery.
    pub fn step(
        &mut self,
        dt: f32,
        time_s: f32,
        vortices: &[VortexField],
        hero_push: Option<(Vec3, Vec3)>,
        config: &PhysicsConfig,
    ) {
        if self.class == PropClass::Static || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.05);
        let scale = config.prop_reaction_scale;
        let pos = self.base_pos + self.offset;

        // Environmental wind gust target for swayable foliage/cloth/hanging props.
        let mut target_tilt = if self.toppled {
            self.rest_tilt_xz
        } else {
            [0.0, 0.0]
        };
        if self.class == PropClass::Swayable && config.wind_strength > 0.0 {
            let phase = time_s * 1.85 + self.base_pos.x * 0.19 + self.base_pos.z * 0.13;
            let gust = 0.55 + 0.45 * (time_s * 0.65 + self.base_pos.x * 0.05).sin();
            let amp = 0.065 * config.wind_strength * scale * gust;
            target_tilt[0] += phase.sin() * amp;
            target_tilt[1] += (phase * 0.83 + 1.1).cos() * amp * 0.8;
        }

        // Active vortices bend swayables and jostle/scatter clutter.
        for v in vortices {
            let va = eval_vortex_accel(pos, v) * scale;
            if va.length_squared() > 1e-4 {
                self.tilt_vel[0] += va.z * 0.06 * dt;
                self.tilt_vel[1] -= va.x * 0.06 * dt;
                if self.class == PropClass::Scatterable {
                    self.vel += Vec3::new(va.x * 0.18, va.y * 0.12, va.z * 0.18) * dt;
                }
            }
        }

        // Hero proximity brush/push.
        if let Some((hpos, hvel)) = hero_push {
            let hspeed = hvel.length();
            if hspeed > 0.6 {
                let d = Vec3::new(pos.x - hpos.x, 0.0, pos.z - hpos.z);
                let dist = d.length();
                if dist < 2.2 && dist.is_finite() {
                    let falloff = 1.0 - dist / 2.2;
                    let away = if dist > 1e-4 {
                        d / dist
                    } else {
                        safe_normalize_xz(hvel, Vec3::X)
                    };
                    let kick = hspeed * falloff * scale;
                    self.tilt_vel[0] += away.z * kick * 1.4 * dt;
                    self.tilt_vel[1] -= away.x * kick * 1.4 * dt;
                    if self.class == PropClass::Scatterable && kick > 2.5 {
                        self.vel += away * (kick * 0.35 * dt);
                    }
                }
            }
        }

        // Damped spring integration for tilt.
        let (stiff, damp, max_tilt) = match self.class {
            PropClass::Swayable => (32.0, 5.2, 0.68),
            PropClass::Scatterable => (58.0, 7.5, 1.45),
            PropClass::Static => return,
        };
        for axis in 0..2 {
            let acc = -stiff * (self.tilt_xz[axis] - target_tilt[axis]) - damp * self.tilt_vel[axis];
            self.tilt_vel[axis] = (self.tilt_vel[axis] + acc * dt).clamp(-14.0, 14.0);
            self.tilt_xz[axis] = (self.tilt_xz[axis] + self.tilt_vel[axis] * dt).clamp(-max_tilt, max_tilt);
            if !self.tilt_xz[axis].is_finite() || !self.tilt_vel[axis].is_finite() {
                self.tilt_xz[axis] = 0.0;
                self.tilt_vel[axis] = 0.0;
            }
        }

        // Linear scatter physics for Scatterable props (gravity + ground bounce + clamped radius).
        if self.class == PropClass::Scatterable {
            if self.offset.y > 0.0 || self.vel.length_squared() > 1e-5 {
                self.vel.y += config.gravity * 0.85 * dt;
                self.offset += self.vel * dt;
                if self.offset.y <= 0.0 {
                    self.offset.y = 0.0;
                    if self.vel.y < -0.8 {
                        self.vel.y = -self.vel.y * (config.ground_restitution * 0.8);
                    } else {
                        self.vel.y = 0.0;
                    }
                    let fric = (1.0 - config.ground_friction * 4.0 * dt).clamp(0.0, 1.0);
                    self.vel.x *= fric;
                    self.vel.z *= fric;
                }
                const MAX_SCATTER_HD: f32 = 2.4;
                let hlen = self.offset.x.hypot(self.offset.z);
                if hlen > MAX_SCATTER_HD && hlen.is_finite() {
                    let s = MAX_SCATTER_HD / hlen;
                    self.offset.x *= s;
                    self.offset.z *= s;
                    self.vel.x *= 0.2;
                    self.vel.z *= 0.2;
                }
            }
        }
    }

    /// Applies the prop's tilt and scatter displacement to its base row-vector world matrix.
    pub fn apply_to_matrix(&self, base_world: &Matrix) -> Matrix {
        if self.class == PropClass::Static {
            return *base_world;
        }
        if self.tilt_xz[0].abs() < 1e-4
            && self.tilt_xz[1].abs() < 1e-4
            && self.offset.length_squared() < 1e-6
        {
            return *base_world;
        }
        let m = mat4_from_row(base_world);
        let (pos, rot, scale) = decompose_affine(m);
        let tilt = Quat::from_rotation_x(self.tilt_xz[0]) * Quat::from_rotation_z(self.tilt_xz[1]);
        let new_rot = (tilt * rot).normalize();
        let new_pos = pos + self.offset;
        row_from_mat4(compose_affine(new_pos, new_rot, scale))
    }
}

// ---------------------------------------------------------------------------
// Skill-to-Force-Field Mapping (Classic D2 + Warlock)
// ---------------------------------------------------------------------------

/// Presentation force-field descriptor for a D2 / Warlock skill cast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SkillPhysicsSpec {
    /// Radial blast centered at the target or caster (`at_caster = true` for Nova/Warcries).
    RadialBlast {
        radius: f32,
        strength: f32,
        upward_lift: f32,
        at_caster: bool,
    },
    /// Directional shockwave or knockback cone from caster toward target.
    DirectionalBlast {
        radius: f32,
        strength: f32,
        upward_lift: f32,
    },
    /// Spinning tangential vortex field (caster-anchored or travelling toward target).
    Vortex {
        radius: f32,
        swirl_strength: f32,
        inward_pull: f32,
        upward_lift: f32,
        duration_s: f32,
        travel_speed: f32,
    },
}

/// Maps classic Diablo II and Warlock skill IDs to presentation blast and vortex specs.
pub fn skill_physics_spec(skill_id: u32) -> Option<SkillPhysicsSpec> {
    use SkillPhysicsSpec::*;
    match skill_id {
        // Amazon: Exploding Arrow, Immolation Arrow, Lightning Fury, Plague Javelin
        16 => Some(RadialBlast { radius: 6.5, strength: 13.0, upward_lift: 7.0, at_caster: false }),
        27 => Some(RadialBlast { radius: 7.5, strength: 15.0, upward_lift: 8.5, at_caster: false }),
        35 => Some(RadialBlast { radius: 9.0, strength: 16.0, upward_lift: 7.5, at_caster: false }),
        25 => Some(RadialBlast { radius: 6.0, strength: 10.0, upward_lift: 4.5, at_caster: false }),

        // Sorceress: Telekinesis, Frost Nova, Fire Ball, Nova, Glacial Spike, Meteor, Blizzard, Frozen Orb
        43 => Some(DirectionalBlast { radius: 5.5, strength: 14.0, upward_lift: 5.5 }),
        44 => Some(RadialBlast { radius: 9.0, strength: 14.0, upward_lift: 6.5, at_caster: true }),
        47 => Some(RadialBlast { radius: 7.5, strength: 18.0, upward_lift: 9.5, at_caster: false }),
        48 => Some(RadialBlast { radius: 9.5, strength: 16.5, upward_lift: 7.5, at_caster: true }),
        55 => Some(RadialBlast { radius: 6.0, strength: 14.5, upward_lift: 7.0, at_caster: false }),
        56 => Some(RadialBlast { radius: 11.0, strength: 26.0, upward_lift: 14.0, at_caster: false }),
        59 => Some(RadialBlast { radius: 10.0, strength: 15.0, upward_lift: 6.0, at_caster: false }),
        64 => Some(RadialBlast { radius: 8.0, strength: 13.5, upward_lift: 6.5, at_caster: false }),

        // Necromancer: Corpse Explosion, Bone Spear, Poison Nova, Bone Spirit
        74 => Some(RadialBlast { radius: 12.5, strength: 28.0, upward_lift: 15.0, at_caster: false }),
        84 => Some(DirectionalBlast { radius: 7.0, strength: 12.0, upward_lift: 4.5 }),
        92 => Some(RadialBlast { radius: 10.0, strength: 13.0, upward_lift: 5.5, at_caster: true }),
        93 => Some(RadialBlast { radius: 6.5, strength: 17.0, upward_lift: 9.0, at_caster: false }),

        // Paladin: Smite, Charge, Blessed Hammer, Fist of the Heavens
        97 => Some(DirectionalBlast { radius: 4.5, strength: 15.0, upward_lift: 6.0 }),
        107 => Some(DirectionalBlast { radius: 6.5, strength: 22.0, upward_lift: 9.5 }),
        112 => Some(Vortex {
            radius: 7.5,
            swirl_strength: 24.0,
            inward_pull: -6.0,
            upward_lift: 10.0,
            duration_s: 1.4,
            travel_speed: 0.0,
        }),
        121 => Some(RadialBlast { radius: 9.5, strength: 19.0, upward_lift: 10.0, at_caster: false }),

        // Barbarian: Bash, Howl, Leap, Shout, Stun, Leap Attack, Battle Cry, Battle Orders, Whirlwind, War Cry, Battle Command
        126 => Some(DirectionalBlast { radius: 5.0, strength: 16.5, upward_lift: 7.0 }),
        130 | 138 | 146 | 149 | 155 => {
            Some(RadialBlast { radius: 9.0, strength: 12.0, upward_lift: 4.5, at_caster: true })
        }
        132 => Some(RadialBlast { radius: 8.5, strength: 18.0, upward_lift: 9.5, at_caster: false }),
        139 => Some(DirectionalBlast { radius: 5.0, strength: 13.0, upward_lift: 5.0 }),
        143 => Some(RadialBlast { radius: 10.5, strength: 24.0, upward_lift: 13.0, at_caster: false }),
        151 => Some(Vortex {
            radius: 7.5,
            swirl_strength: 42.0,
            inward_pull: 14.0,
            upward_lift: 22.0,
            duration_s: 0.85,
            travel_speed: 0.0,
        }),
        154 => Some(RadialBlast { radius: 10.5, strength: 22.0, upward_lift: 11.0, at_caster: true }),

        // Druid: Firestorm, Molten Boulder, Fissure, Twister, Shock Wave, Volcano, Tornado, Armageddon, Hurricane
        225 => Some(DirectionalBlast { radius: 7.0, strength: 13.0, upward_lift: 6.0 }),
        229 => Some(DirectionalBlast { radius: 8.0, strength: 23.0, upward_lift: 11.5 }),
        234 => Some(RadialBlast { radius: 9.5, strength: 17.5, upward_lift: 12.0, at_caster: false }),
        240 => Some(Vortex {
            radius: 5.5,
            swirl_strength: 34.0,
            inward_pull: 12.0,
            upward_lift: 26.0,
            duration_s: 1.6,
            travel_speed: 13.0,
        }),
        243 => Some(DirectionalBlast { radius: 9.0, strength: 19.0, upward_lift: 8.0 }),
        244 => Some(RadialBlast { radius: 9.5, strength: 21.0, upward_lift: 15.0, at_caster: false }),
        245 => Some(Vortex {
            radius: 7.0,
            swirl_strength: 46.0,
            inward_pull: 18.0,
            upward_lift: 34.0,
            duration_s: 2.2,
            travel_speed: 15.0,
        }),
        249 => Some(RadialBlast { radius: 10.0, strength: 20.0, upward_lift: 11.0, at_caster: false }),
        250 => Some(Vortex {
            radius: 10.5,
            swirl_strength: 32.0,
            inward_pull: 10.0,
            upward_lift: 18.0,
            duration_s: 2.5,
            travel_speed: 0.0,
        }),

        // Assassin: Fire Blast, Psychic Hammer, Dragon Talon, Traps, Mind Blast, Death Sentry, Phoenix Strike
        251 => Some(RadialBlast { radius: 6.5, strength: 16.0, upward_lift: 9.0, at_caster: false }),
        253 => Some(DirectionalBlast { radius: 5.5, strength: 14.0, upward_lift: 5.0 }),
        255 => Some(DirectionalBlast { radius: 5.0, strength: 16.0, upward_lift: 6.5 }),
        261 | 262 | 271 | 272 => {
            Some(RadialBlast { radius: 6.5, strength: 13.0, upward_lift: 6.0, at_caster: false })
        }
        273 => Some(RadialBlast { radius: 8.5, strength: 19.5, upward_lift: 9.0, at_caster: false }),
        275 => Some(RadialBlast { radius: 7.0, strength: 17.0, upward_lift: 8.5, at_caster: false }),
        276 => Some(RadialBlast { radius: 12.0, strength: 26.0, upward_lift: 14.0, at_caster: false }),
        280 => Some(RadialBlast { radius: 9.0, strength: 19.0, upward_lift: 10.0, at_caster: false }),

        // Warlock: Blood Boil, Ring of Fire, Sigils, Flame Wave, Miasma Chains, Apocalypse, Abyss, Blade Warp/Cleave
        380 => Some(RadialBlast { radius: 10.0, strength: 24.0, upward_lift: 13.0, at_caster: false }),
        388 | 390 | 391 | 392 => {
            Some(DirectionalBlast { radius: 6.5, strength: 15.0, upward_lift: 6.5 })
        }
        393 | 396 | 400 => {
            Some(RadialBlast { radius: 8.5, strength: 18.5, upward_lift: 10.0, at_caster: false })
        }
        394 => Some(RadialBlast { radius: 9.5, strength: 20.0, upward_lift: 10.5, at_caster: true }),
        398 => Some(DirectionalBlast { radius: 9.0, strength: 19.0, upward_lift: 8.5 }),
        399 => Some(RadialBlast { radius: 8.0, strength: 16.5, upward_lift: 8.0, at_caster: false }),
        401 => Some(RadialBlast { radius: 13.0, strength: 29.0, upward_lift: 15.5, at_caster: false }),
        402 => Some(Vortex {
            radius: 10.0,
            swirl_strength: 38.0,
            inward_pull: 28.0,
            upward_lift: 20.0,
            duration_s: 2.2,
            travel_speed: 0.0,
        }),

        _ => None,
    }
}

/// Barbarian Leap / Leap Attack horizontal flight velocity in HD units/s
/// (matches `2304 / 4096 * 25 Hz * 2.0 HD/subtile = 28.125`).
pub const LEAP_PATH_VELOCITY_HD_S: f32 = 2304.0 / 4096.0 * 25.0 * 2.0;

/// Keepalive refresh window for sustained caster-anchored vortices (Hurricane / Whirlwind).
const SUSTAINED_VORTEX_KEEPALIVE_S: f32 = 0.5;

/// Default action-frame or fallback touchdown delay in seconds for skills whose visual detonation
/// or stomp impact happens after cast start.
///
/// - Corpse Explosion (`74`): Necromancer `SC` base action frame (`8 / 25 Hz = 0.32 s`).
/// - Leap (`132`) & Leap Attack (`143`): fallback touchdown delay (`0.52 s` = `0.20 s` takeoff
///   windup + `0.32 s` minimum air time) when live distance or landing callback is absent.
pub fn default_skill_impact_delay_s(skill_id: u32) -> f32 {
    match skill_id {
        74 => 0.32,
        132 | 143 => 0.52,
        _ => 0.0,
    }
}

/// Computes the expected Leap / Leap Attack touchdown time in seconds from takeoff windup
/// (`0.20 s`) plus distance-scaled flight time (`>= 8 / 25 s = 0.32 s`).
pub fn leap_flight_land_delay_s(caster_pos: [f32; 3], target_pos: [f32; 3]) -> f32 {
    const WINDUP_S: f32 = 0.20;
    const MIN_AIR_S: f32 = 8.0 / 25.0;
    let dx = target_pos[0] - caster_pos[0];
    let dz = target_pos[2] - caster_pos[2];
    let dist = dx.hypot(dz);
    let flight = if dist.is_finite() {
        (dist / LEAP_PATH_VELOCITY_HD_S).max(MIN_AIR_S)
    } else {
        MIN_AIR_S
    };
    (WINDUP_S + flight).clamp(WINDUP_S + MIN_AIR_S, 2.0)
}

// ---------------------------------------------------------------------------
// PhysicsWorld — Unified Presentation Physics State & Force-Field Bus
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct RecentHitMemory {
    direction: Vec3,
    strength: f32,
    expires_at_s: f32,
}

/// Delayed blast impulse scheduled to fire at a skill's action frame or fallback touchdown time.
#[derive(Clone, Debug)]
struct ScheduledImpulse {
    remaining_s: f32,
    /// Optional `(caster_unit, skill_id)` tag so an exact landing callback can trigger and
    /// cancel the pending fallback timer without double-firing.
    tag: Option<(u32, u32)>,
    event: ImpulseEvent,
}

/// Unified client presentation physics world managing monster ragdolls, living hit-lean recoils,
/// reactive world scenery/props, and the reusable radial/vortex force-field bus.
pub struct PhysicsWorld {
    config: PhysicsConfig,
    time_s: f32,
    frame_index: u64,
    next_vortex_id: u64,
    ragdolls: HashMap<u64, SkeletonRagdoll>,
    recoils: HashMap<u64, HitRecoilState>,
    recent_hits: HashMap<u64, RecentHitMemory>,
    props: HashMap<u64, PropBody>,
    impulses: Vec<ImpulseEvent>,
    scheduled_impulses: Vec<ScheduledImpulse>,
    vortices: Vec<VortexField>,
    active_sustained_vortices: HashSet<(u32, u32)>,
    caster_positions: HashMap<u32, Vec3>,
    peer_cast_serials: HashMap<u32, u32>,
    hero_pos: Option<Vec3>,
    hero_vel: Vec3,
    last_cast_origin: Option<(Vec3, f32)>,
}

impl Default for PhysicsWorld {
    fn default() -> Self {
        Self::new(PhysicsConfig::default())
    }
}

impl PhysicsWorld {
    /// Creates an empty [`PhysicsWorld`] with the supplied configuration.
    pub fn new(config: PhysicsConfig) -> Self {
        Self {
            config: config.sanitized(),
            time_s: 0.0,
            frame_index: 0,
            next_vortex_id: 1,
            ragdolls: HashMap::new(),
            recoils: HashMap::new(),
            recent_hits: HashMap::new(),
            props: HashMap::new(),
            impulses: Vec::new(),
            scheduled_impulses: Vec::new(),
            vortices: Vec::new(),
            active_sustained_vortices: HashSet::new(),
            caster_positions: HashMap::new(),
            peer_cast_serials: HashMap::new(),
            hero_pos: None,
            hero_vel: Vec3::ZERO,
            last_cast_origin: None,
        }
    }

    pub fn config(&self) -> &PhysicsConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: PhysicsConfig) {
        self.config = config.sanitized();
    }

    /// Clears all transient ragdolls, recoils, props, and force fields (e.g. area transition or disable).
    pub fn clear_scene(&mut self) {
        self.ragdolls.clear();
        self.recoils.clear();
        self.recent_hits.clear();
        self.props.clear();
        self.impulses.clear();
        self.scheduled_impulses.clear();
        self.vortices.clear();
        self.active_sustained_vortices.clear();
        self.caster_positions.clear();
        self.peer_cast_serials.clear();
        self.hero_pos = None;
        self.hero_vel = Vec3::ZERO;
        self.last_cast_origin = None;
    }

    /// Diagnostic snapshot of live body and force-field counts.
    pub fn stats(&self) -> PhysicsStats {
        let sleeping_ragdolls = self.ragdolls.values().filter(|r| r.is_sleeping()).count();
        PhysicsStats {
            active_ragdolls: self.ragdolls.len().saturating_sub(sleeping_ragdolls),
            sleeping_ragdolls,
            active_recoils: self.recoils.values().filter(|r| r.is_active()).count(),
            active_vortices: self.vortices.len(),
            queued_impulses: self.impulses.len() + self.scheduled_impulses.len(),
            tracked_props: self.props.len(),
        }
    }

    /// Pushes an [`ImpulseEvent`] onto the bus.
    ///
    /// Immediately applies the impulse to all overlapping ragdolls (waking sleeping corpses),
    /// living hit-recoil springs, and reactive world props, and retains lingering impulses for `ttl_s`.
    pub fn push_impulse(&mut self, event: ImpulseEvent) {
        if !event.is_valid() {
            return;
        }
        let frame = self.frame_index;
        let scale = self.config.impulse_scale;
        for ragdoll in self.ragdolls.values_mut() {
            ragdoll.apply_impulse(&event, scale, 1.0 / 60.0);
            if !ragdoll.is_sleeping() {
                ragdoll.last_seen_frame = frame;
            }
        }
        let prop_scale = self.config.prop_reaction_scale;
        for prop in self.props.values_mut() {
            prop.apply_impulse(&event, prop_scale);
        }
        self.last_cast_origin = Some((Vec3::from(event.origin), self.time_s + 1.25));
        if event.ttl_s > 0.0 {
            self.impulses.push(event);
        }
    }

    /// Spawns or updates a [`VortexField`] on the bus.
    pub fn push_vortex(&mut self, mut field: VortexField) -> u64 {
        if !field.is_valid() {
            return 0;
        }
        if field.id == 0 {
            if let Some(owner) = field.owner_unit {
                // Refresh an existing vortex owned by the same caster and skill if one is active.
                if let Some(existing) = self
                    .vortices
                    .iter_mut()
                    .find(|v| v.owner_unit == Some(owner) && v.skill_id == field.skill_id)
                {
                    existing.origin = field.origin;
                    existing.velocity = field.velocity;
                    existing.radius = field.radius;
                    existing.swirl_strength = field.swirl_strength;
                    existing.inward_pull = field.inward_pull;
                    existing.upward_lift = field.upward_lift;
                    existing.remaining_s = existing.remaining_s.max(field.remaining_s);
                    return existing.id;
                }
            }
            field.id = self.next_vortex_id;
            self.next_vortex_id = self.next_vortex_id.wrapping_add(1).max(1);
        } else if let Some(existing) = self.vortices.iter_mut().find(|v| v.id == field.id) {
            *existing = field.clone();
            return existing.id;
        }
        let id = field.id;
        self.vortices.push(field);
        id
    }

    /// Emits radial blast or tangential vortex force fields for a cast skill using its default
    /// action-frame or touchdown delay (`Corpse Explosion 74`, `Leap 132`, `Leap Attack 143`).
    pub fn emit_skill_cast(
        &mut self,
        skill_id: u32,
        caster_pos: [f32; 3],
        target_pos: [f32; 3],
        caster_unit: Option<u32>,
    ) {
        self.emit_skill_cast_with_delay(skill_id, caster_pos, target_pos, caster_unit, None);
    }

    /// Emits radial blast or tangential vortex force fields for a cast skill with an optional
    /// explicit impact delay override in seconds.
    pub fn emit_skill_cast_with_delay(
        &mut self,
        skill_id: u32,
        caster_pos: [f32; 3],
        target_pos: [f32; 3],
        caster_unit: Option<u32>,
        delay_override_s: Option<f32>,
    ) {
        let caster = Vec3::from(caster_pos);
        let target = Vec3::from(target_pos);
        if let Some(uid) = caster_unit {
            self.caster_positions.insert(uid, caster);
        }
        self.last_cast_origin = Some((caster, self.time_s + 1.25));

        let Some(spec) = skill_physics_spec(skill_id) else {
            return;
        };
        let delay_s = delay_override_s
            .filter(|d| d.is_finite() && *d >= 0.0)
            .unwrap_or_else(|| {
                if matches!(skill_id, 132 | 143) {
                    leap_flight_land_delay_s(caster_pos, target_pos)
                } else {
                    default_skill_impact_delay_s(skill_id)
                }
            });

        match spec {
            SkillPhysicsSpec::RadialBlast {
                radius,
                strength,
                upward_lift,
                at_caster,
            } => {
                let origin = if at_caster { caster_pos } else { target_pos };
                let event = ImpulseEvent::radial(origin, radius, strength, upward_lift);
                if delay_s > 0.0 {
                    // Replace any stale leap fallback for the same caster if a new leap begins.
                    if matches!(skill_id, 132 | 143)
                        && let Some(uid) = caster_unit
                    {
                        self.scheduled_impulses
                            .retain(|s| !matches!(s.tag, Some((u, sk)) if u == uid && matches!(sk, 132 | 143)));
                    }
                    self.scheduled_impulses.push(ScheduledImpulse {
                        remaining_s: delay_s,
                        tag: caster_unit.map(|u| (u, skill_id)),
                        event,
                    });
                } else {
                    self.push_impulse(event);
                }
            }
            SkillPhysicsSpec::DirectionalBlast {
                radius,
                strength,
                upward_lift,
            } => {
                let dir = safe_normalize_xz(target - caster, Vec3::X);
                let event = ImpulseEvent::directional(
                    target_pos,
                    dir.to_array(),
                    radius,
                    strength,
                    upward_lift,
                );
                if delay_s > 0.0 {
                    self.scheduled_impulses.push(ScheduledImpulse {
                        remaining_s: delay_s,
                        tag: caster_unit.map(|u| (u, skill_id)),
                        event,
                    });
                } else {
                    self.push_impulse(event);
                }
            }
            SkillPhysicsSpec::Vortex {
                radius,
                swirl_strength,
                inward_pull,
                upward_lift,
                duration_s,
                travel_speed,
            } => {
                let dir = safe_normalize_xz(target - caster, Vec3::X);
                let vel = if travel_speed > 0.0 {
                    (dir * travel_speed).to_array()
                } else {
                    [0.0, 0.0, 0.0]
                };
                self.push_vortex(VortexField {
                    id: 0,
                    origin: caster_pos,
                    velocity: vel,
                    radius,
                    swirl_strength,
                    inward_pull,
                    upward_lift,
                    remaining_s: duration_s,
                    owner_unit: if travel_speed == 0.0 { caster_unit } else { None },
                    skill_id: Some(skill_id),
                });
            }
        }
    }

    /// Triggers a Leap (`132`) or Leap Attack (`143`) touchdown stomp radial blast at `landing_pos`
    /// and cancels any pending scheduled fallback timer for the same caster so it never double-fires.
    pub fn trigger_leap_landing(
        &mut self,
        skill_id: u32,
        landing_pos: [f32; 3],
        caster_unit: Option<u32>,
    ) {
        if !matches!(skill_id, 132 | 143) {
            return;
        }
        if let Some(uid) = caster_unit {
            self.scheduled_impulses
                .retain(|s| !matches!(s.tag, Some((u, sk)) if u == uid && matches!(sk, 132 | 143)));
        }
        let Some(SkillPhysicsSpec::RadialBlast {
            radius,
            strength,
            upward_lift,
            ..
        }) = skill_physics_spec(skill_id)
        else {
            return;
        };
        self.push_impulse(ImpulseEvent::radial(landing_pos, radius, strength, upward_lift));
    }

    /// Refreshes or spawns a sustained caster-anchored vortex for `(owner_unit, skill_id)` at `origin`.
    fn refresh_sustained_vortex(&mut self, owner_unit: u32, skill_id: u32, origin: [f32; 3]) {
        if !origin.iter().all(|v| v.is_finite()) {
            return;
        }
        if let Some(existing) = self
            .vortices
            .iter_mut()
            .find(|v| v.owner_unit == Some(owner_unit) && v.skill_id == Some(skill_id))
        {
            existing.origin = origin;
            existing.remaining_s = existing.remaining_s.max(SUSTAINED_VORTEX_KEEPALIVE_S);
            return;
        }
        let Some(SkillPhysicsSpec::Vortex {
            radius,
            swirl_strength,
            inward_pull,
            upward_lift,
            travel_speed,
            ..
        }) = skill_physics_spec(skill_id)
        else {
            return;
        };
        if travel_speed != 0.0 {
            return;
        }
        self.push_vortex(VortexField {
            id: 0,
            origin,
            velocity: [0.0, 0.0, 0.0],
            radius,
            swirl_strength,
            inward_pull,
            upward_lift,
            remaining_s: SUSTAINED_VORTEX_KEEPALIVE_S,
            owner_unit: Some(owner_unit),
            skill_id: Some(skill_id),
        });
    }

    /// Synchronizes the full set of currently active sustained caster-anchored vortices for this
    /// frame (e.g. Hurricane state `144` -> skill `250`, Whirlwind state `174` / active channel
    /// -> skill `151`).
    ///
    /// - Entries present in `active` are spawned or refreshed indefinitely while the state persists.
    /// - Any `(owner_unit, skill_id)` previously observed active that disappears from `active` is
    ///   cleared immediately so swirl forces stop the moment the buff or channel ends.
    /// - Cast-spawned vortices whose state has not yet arrived over the wire are left untouched.
    pub fn sync_active_sustained_vortices(&mut self, active: &[(u32, u32, [f32; 3])]) {
        let mut next_active = HashSet::with_capacity(active.len());
        for &(owner_unit, skill_id, origin) in active {
            next_active.insert((owner_unit, skill_id));
            self.refresh_sustained_vortex(owner_unit, skill_id, origin);
        }
        for &(owner_unit, skill_id) in &self.active_sustained_vortices {
            if !next_active.contains(&(owner_unit, skill_id)) {
                self.vortices
                    .retain(|v| !(v.owner_unit == Some(owner_unit) && v.skill_id == Some(skill_id)));
            }
        }
        self.active_sustained_vortices = next_active;
    }

    /// Synchronizes a single sustained caster-anchored vortex `(owner_unit, skill_id)` at `origin`.
    pub fn sync_sustained_vortex(
        &mut self,
        owner_unit: u32,
        skill_id: u32,
        origin: [f32; 3],
        active: bool,
    ) {
        if active {
            self.active_sustained_vortices.insert((owner_unit, skill_id));
            self.refresh_sustained_vortex(owner_unit, skill_id, origin);
        } else if self.active_sustained_vortices.remove(&(owner_unit, skill_id)) {
            self.vortices
                .retain(|v| !(v.owner_unit == Some(owner_unit) && v.skill_id == Some(skill_id)));
        }
    }

    /// Immediately removes any caster-anchored vortex matching `(owner_unit, skill_id)`.
    pub fn clear_sustained_vortex(&mut self, owner_unit: u32, skill_id: u32) {
        self.active_sustained_vortices.remove(&(owner_unit, skill_id));
        self.vortices
            .retain(|v| !(v.owner_unit == Some(owner_unit) && v.skill_id == Some(skill_id)));
    }

    /// Returns `true` when an active vortex owned by `owner_unit` for `skill_id` is present.
    pub fn has_active_vortex(&self, owner_unit: u32, skill_id: u32) -> bool {
        self.vortices
            .iter()
            .any(|v| v.owner_unit == Some(owner_unit) && v.skill_id == Some(skill_id) && v.remaining_s > 0.0)
    }

    /// Deduplicated peer cast emitter (fires once per `(caster_unit, serial)`).
    pub fn emit_peer_skill_cast(
        &mut self,
        caster_unit: u32,
        serial: u32,
        skill_id: u32,
        caster_pos: [f32; 3],
        target_pos: [f32; 3],
    ) {
        if self.peer_cast_serials.get(&caster_unit) == Some(&serial) {
            return;
        }
        self.peer_cast_serials.insert(caster_unit, serial);
        self.emit_skill_cast(skill_id, caster_pos, target_pos, Some(caster_unit));
    }

    /// Updates a caster's world position so caster-anchored vortices (Whirlwind, Hurricane) follow them.
    pub fn update_caster_position(&mut self, caster_unit: u32, pos: [f32; 3]) {
        let p = Vec3::from(pos);
        if !p.is_finite() {
            return;
        }
        self.caster_positions.insert(caster_unit, p);
        for v in &mut self.vortices {
            if v.owner_unit == Some(caster_unit) {
                v.origin = pos;
            }
        }
    }

    /// Updates the local hero position & derived velocity for proximity/footstep push impulses.
    pub fn update_hero_motion(&mut self, pos: [f32; 3], dt: f32) {
        let p = Vec3::from(pos);
        if !p.is_finite() {
            return;
        }
        if let Some(prev) = self.hero_pos {
            if dt.is_finite() && dt > 1e-4 {
                let raw_vel = (p - prev) / dt;
                // Ignore teleports / huge warps so stepping across a portal doesn't explode town props.
                if raw_vel.length() < 45.0 {
                    self.hero_vel = self.hero_vel.lerp(raw_vel, 0.55);
                } else {
                    self.hero_vel = Vec3::ZERO;
                }
            }
        }
        self.hero_pos = Some(p);
    }

    /// Records a confirmed living monster hit to drive both upper-body hit-lean recoil and
    /// incoming killing-blow launch direction if the monster dies shortly afterward.
    pub fn record_unit_hit(
        &mut self,
        unit_id: u64,
        unit_pos: [f32; 3],
        unit_facing: f32,
        attacker_pos: Option<[f32; 3]>,
        strength: f32,
    ) {
        let upos = Vec3::from(unit_pos);
        let away = self.resolve_hit_direction(upos, unit_facing, attacker_pos.map(Vec3::from));
        let scaled = strength * self.config.hit_recoil_scale;

        let recoil = self.recoils.entry(unit_id).or_default();
        recoil.kick(away, scaled);

        self.recent_hits.insert(
            unit_id,
            RecentHitMemory {
                direction: away,
                strength: strength.clamp(0.4, 3.0),
                expires_at_s: self.time_s + 1.5,
            },
        );
    }

    /// Resolves the incoming blow direction (away from attacker, recent cast/blast, hero, or monster facing).
    fn resolve_hit_direction(
        &self,
        unit_pos: Vec3,
        unit_facing: f32,
        explicit_attacker: Option<Vec3>,
    ) -> Vec3 {
        if let Some(att) = explicit_attacker {
            let d = unit_pos - att;
            if d.x.hypot(d.z) > 0.1 {
                return safe_normalize_xz(d, Vec3::X);
            }
        }
        if let Some((cast_pos, expires)) = self.last_cast_origin
            && expires >= self.time_s
        {
            let d = unit_pos - cast_pos;
            if d.x.hypot(d.z) > 0.1 && d.x.hypot(d.z) < 35.0 {
                return safe_normalize_xz(d, Vec3::X);
            }
        }
        if let Some(hpos) = self.hero_pos {
            let d = unit_pos - hpos;
            if d.x.hypot(d.z) > 0.1 && d.x.hypot(d.z) < 40.0 {
                return safe_normalize_xz(d, Vec3::X);
            }
        }
        // Fallback: opposite the unit's facing direction.
        let (s, c) = unit_facing.sin_cos();
        safe_normalize_xz(Vec3::new(-s, 0.0, -c), Vec3::X)
    }

    /// Advances all ragdolls, hit-lean recoil springs, vortices, lingering impulses, and reactive props.
    pub fn step(&mut self, dt: f32, terrain: &dyn TerrainQuery) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.05);
        self.time_s += dt;
        self.frame_index = self.frame_index.wrapping_add(1);

        // Fire scheduled action-frame or fallback landing impulses whose countdown reached zero.
        if !self.scheduled_impulses.is_empty() {
            let mut due = Vec::new();
            let mut idx = 0;
            while idx < self.scheduled_impulses.len() {
                self.scheduled_impulses[idx].remaining_s -= dt;
                if self.scheduled_impulses[idx].remaining_s <= 0.0 {
                    due.push(self.scheduled_impulses.swap_remove(idx).event);
                } else {
                    idx += 1;
                }
            }
            for event in due {
                self.push_impulse(event);
            }
        }

        // Advance lingering impulses and apply them to bodies (do not let an older
        // lingering blast wave cancel an authoritative server landing convergence).
        let scale = self.config.impulse_scale;
        let prop_scale = self.config.prop_reaction_scale;
        for imp in &mut self.impulses {
            for ragdoll in self.ragdolls.values_mut() {
                if ragdoll.landing_target.is_none() {
                    ragdoll.apply_impulse(imp, scale * dt * 10.0, dt);
                }
            }
            for prop in self.props.values_mut() {
                prop.apply_impulse(imp, prop_scale * dt * 10.0);
            }
            imp.ttl_s -= dt;
        }
        self.impulses.retain(|imp| imp.ttl_s > 0.0);

        // Advance travelling vortices and retire expired ones.
        for v in &mut self.vortices {
            if v.owner_unit.is_none() {
                v.origin[0] += v.velocity[0] * dt;
                v.origin[1] += v.velocity[1] * dt;
                v.origin[2] += v.velocity[2] * dt;
            }
            v.remaining_s -= dt;
        }
        self.vortices.retain(|v| v.remaining_s > 0.0);

        let hero_push = self.hero_pos.map(|p| (p, self.hero_vel));

        // Step ragdolls.
        for ragdoll in self.ragdolls.values_mut() {
            ragdoll.step(dt, terrain, &self.vortices, hero_push, &self.config);
        }

        // Step living hit-lean recoils and prune settled ones.
        for recoil in self.recoils.values_mut() {
            recoil.step(dt);
        }
        self.recoils.retain(|_, r| r.is_active());

        // Expire stale recent hit memories.
        let now = self.time_s;
        self.recent_hits.retain(|_, m| m.expires_at_s >= now);

        // Step tracked reactive scenery props.
        for prop in self.props.values_mut() {
            prop.step(dt, self.time_s, &self.vortices, hero_push, &self.config);
        }

        // Periodically prune long-unseen ragdolls/props so despawned units never leak memory.
        if self.frame_index % 120 == 0 {
            let cutoff = self.frame_index.saturating_sub(1800);
            self.ragdolls.retain(|_, r| r.last_seen_frame >= cutoff || r.age_s < 30.0);
            self.props.retain(|_, p| p.last_seen_frame >= cutoff);
        }
    }

    /// Starts (on first death frame) or queries the [`SkeletonRagdoll`] for `unit_id` and returns
    /// its simulated actor-local [`Pose`].
    #[allow(clippy::too_many_arguments)]
    pub fn sample_death_ragdoll(
        &mut self,
        unit_id: u64,
        skeleton: &Skeleton,
        base_pose: &Pose,
        actor_world: &Matrix,
        unit_pos: [f32; 3],
        unit_facing: f32,
    ) -> Pose {
        let frame = self.frame_index;
        if let Some(existing) = self.ragdolls.get_mut(&unit_id) {
            existing.last_seen_frame = frame;
            return existing.build_pose(skeleton, actor_world);
        }

        // Enforce cap by evicting the oldest sleeping (else oldest) ragdoll.
        if self.ragdolls.len() >= self.config.max_active_ragdolls {
            let victim = self
                .ragdolls
                .iter()
                .max_by(|(_, a), (_, b)| {
                    a.sleeping
                        .cmp(&b.sleeping)
                        .then_with(|| a.age_s.total_cmp(&b.age_s))
                })
                .map(|(&id, _)| id);
            if let Some(vid) = victim {
                self.ragdolls.remove(&vid);
            }
        }

        let upos = Vec3::from(unit_pos);
        let (launch_dir, hit_strength) = match self.recent_hits.remove(&unit_id) {
            Some(hit) => (hit.direction, hit.strength),
            None => (self.resolve_hit_direction(upos, unit_facing, None), 1.0),
        };
        let scale = self.config.impulse_scale;
        let speed = (10.5 * hit_strength * scale).clamp(3.0, 32.0);
        let lift = (5.8 * hit_strength * scale).clamp(1.5, 16.0);
        let spin = (5.5 * hit_strength * scale).clamp(1.0, 12.0);

        let mut ragdoll = SkeletonRagdoll::from_death_pose(
            skeleton,
            &base_pose.world,
            actor_world,
            launch_dir,
            speed,
            lift,
            spin,
            unit_pos[1],
        );
        ragdoll.last_seen_frame = frame;
        let pose = ragdoll.build_pose(skeleton, actor_world);
        self.ragdolls.insert(unit_id, ragdoll);
        self.recoils.remove(&unit_id);
        pose
    }

    /// Returns a read-only reference to a simulated ragdoll by unit ID (useful for tests/tooling).
    pub fn ragdoll(&self, unit_id: u64) -> Option<&SkeletonRagdoll> {
        self.ragdolls.get(&unit_id)
    }

    /// Returns `true` when `unit_id` has an active ragdoll corpse that is currently airborne
    /// or swirling in flight (so client hover/pick ignores it until touch-down or landing sync).
    pub fn is_corpse_airborne(&self, unit_id: u64) -> bool {
        if let Some(r) = self.ragdolls.get(&unit_id) {
            return r.is_airborne();
        }
        if unit_id <= u32::MAX as u64 {
            return self
                .ragdolls
                .iter()
                .any(|(&k, r)| (k & 0xFFFF_FFFF) == unit_id && r.is_airborne());
        }
        false
    }

    /// Marks `unit_id` airborne from an authoritative server transport notice
    /// (`impulse_kind`: `1 = Whirlwind`, `2 = Tornado`, `3 = Blast`; `flight_ticks` in 25 Hz ticks).
    pub fn mark_corpse_airborne(&mut self, unit_id: u64, impulse_kind: u8, flight_ticks: u16) -> bool {
        let frame = self.frame_index;
        if let Some(r) = self.ragdolls.get_mut(&unit_id) {
            r.mark_airborne(impulse_kind, flight_ticks);
            r.last_seen_frame = frame;
            return true;
        }
        if unit_id <= u32::MAX as u64 {
            let mut matched = false;
            for (&k, r) in self.ragdolls.iter_mut() {
                if (k & 0xFFFF_FFFF) == unit_id {
                    r.mark_airborne(impulse_kind, flight_ticks);
                    r.last_seen_frame = frame;
                    matched = true;
                }
            }
            return matched;
        }
        false
    }

    /// Smoothly converges an airborne or swirling ragdoll corpse onto the server's authoritative
    /// landing ground coordinates `(world_x, world_y)` (mapped to the world XZ ground plane)
    /// and marks it grounded and targetable.
    pub fn apply_server_corpse_landing(&mut self, unit_id: u64, world_x: f32, world_y: f32) -> bool {
        let frame = self.frame_index;
        if let Some(r) = self.ragdolls.get_mut(&unit_id) {
            r.apply_server_landing(world_x, world_y);
            r.last_seen_frame = frame;
            return true;
        }
        if unit_id <= u32::MAX as u64 {
            let mut matched = false;
            for (&k, r) in self.ragdolls.iter_mut() {
                if (k & 0xFFFF_FFFF) == unit_id {
                    r.apply_server_landing(world_x, world_y);
                    r.last_seen_frame = frame;
                    matched = true;
                }
            }
            return matched;
        }
        false
    }

    /// Removes a unit's ragdoll (e.g. when revived or resurrected into a living mode).
    pub fn remove_ragdoll(&mut self, unit_id: u64) {
        self.ragdolls.remove(&unit_id);
    }

    /// Returns whether `unit_id` currently has an active living hit-lean recoil spring.
    pub fn has_active_recoil(&self, unit_id: u64) -> bool {
        self.recoils.get(&unit_id).is_some_and(HitRecoilState::is_active)
    }

    /// Returns the living hit-lean recoil pose for `unit_id`, if active.
    pub fn sample_living_recoil(
        &self,
        unit_id: u64,
        skeleton: &Skeleton,
        base_pose: &Pose,
        actor_world: &Matrix,
    ) -> Option<Pose> {
        let recoil = self.recoils.get(&unit_id)?;
        if !recoil.is_active() {
            return None;
        }
        Some(apply_hit_recoil(skeleton, base_pose, actor_world, recoil))
    }

    /// Evaluates and applies reactive world scenery/prop physics for a placed prop entry.
    pub fn sample_prop_world(
        &mut self,
        prop_id: u64,
        model_path: &str,
        is_animated: bool,
        base_world: &Matrix,
    ) -> Matrix {
        let class = classify_prop_path(model_path, is_animated);
        if class == PropClass::Static {
            return *base_world;
        }
        let base_pos = Vec3::new(base_world[12], base_world[13], base_world[14]);
        let frame = self.frame_index;
        let body = self
            .props
            .entry(prop_id)
            .or_insert_with(|| PropBody::new(class, base_pos));
        body.last_seen_frame = frame;
        body.apply_to_matrix(base_world)
    }

    /// Returns a tracked prop body by ID (for unit tests and inspection).
    pub fn prop_body(&self, prop_id: u64) -> Option<&PropBody> {
        self.props.get(&prop_id)
    }

    /// Retains only ragdolls whose unit IDs are in `live_ids`.
    pub fn retain_units(&mut self, live_ids: &HashSet<u64>) {
        self.ragdolls.retain(|id, _| live_ids.contains(id));
        self.recoils.retain(|id, _| live_ids.contains(id));
    }
}

// ---------------------------------------------------------------------------
// Deterministic CPU Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use d2r_animation::Transform;
    use d2r_assets::skeleton::Bone;

    fn make_bone(name: &str, parent: i32, local_t: [f32; 3], world_pos: [f32; 3]) -> Bone {
        let mut inv = d2r_animation::identity();
        inv[12] = -world_pos[0];
        inv[13] = -world_pos[1];
        inv[14] = -world_pos[2];
        Bone {
            name: name.to_owned(),
            parent,
            local: Transform {
                flags: 1,
                translation: local_t,
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            },
            inverse: inv,
        }
    }

    /// Builds a clean 8-bone humanoid skeleton (`root -> pelvis -> spine -> chest -> head`, plus
    /// `left_arm`, `right_arm`, and `left_leg`) and its rest pose matrices.
    fn make_humanoid_skeleton() -> (Skeleton, Pose) {
        let spec = [
            ("root", -1, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            ("pelvis", 0, [0.0, 1.8, 0.0], [0.0, 1.8, 0.0]),
            ("spine", 1, [0.0, 0.8, 0.0], [0.0, 2.6, 0.0]),
            ("chest", 2, [0.0, 0.8, 0.0], [0.0, 3.4, 0.0]),
            ("head", 3, [0.0, 0.7, 0.0], [0.0, 4.1, 0.0]),
            ("left_arm", 3, [-0.9, -0.1, 0.0], [-0.9, 3.3, 0.0]),
            ("right_arm", 3, [0.9, -0.1, 0.0], [0.9, 3.3, 0.0]),
            ("left_leg", 1, [-0.4, -1.6, 0.0], [-0.4, 0.2, 0.0]),
        ];
        let bones: Vec<Bone> = spec
            .iter()
            .map(|&(name, parent, lt, wp)| make_bone(name, parent, lt, wp))
            .collect();
        let parents: Vec<i32> = bones.iter().map(|b| b.parent).collect();
        let inverses: Vec<Matrix> = bones.iter().map(|b| b.inverse).collect();
        let locals: Vec<Matrix> = bones
            .iter()
            .map(|b| d2r_animation::compose(&b.local).unwrap())
            .collect();
        let pose = d2r_animation::build_pose(&parents, &inverses, &locals).unwrap();
        let skel = Skeleton {
            name: "test_humanoid".to_owned(),
            bones,
        };
        (skel, pose)
    }

    /// Builds a 2-bone boss/construct skeleton to test the rigid-body tumble fallback.
    fn make_two_bone_skeleton() -> (Skeleton, Pose) {
        let bones = vec![
            make_bone("root", -1, [0.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            make_bone("crown", 0, [0.0, 1.5, 0.0], [0.0, 2.5, 0.0]),
        ];
        let parents: Vec<i32> = bones.iter().map(|b| b.parent).collect();
        let inverses: Vec<Matrix> = bones.iter().map(|b| b.inverse).collect();
        let locals: Vec<Matrix> = bones
            .iter()
            .map(|b| d2r_animation::compose(&b.local).unwrap())
            .collect();
        let pose = d2r_animation::build_pose(&parents, &inverses, &locals).unwrap();
        let skel = Skeleton {
            name: "test_construct".to_owned(),
            bones,
        };
        (skel, pose)
    }

    fn translated_world(pos: [f32; 3]) -> Matrix {
        let mut m = d2r_animation::identity();
        m[12..15].copy_from_slice(&pos);
        m
    }

    #[test]
    fn row_matrix_conversion_matches_d2r_animation_multiply() {
        let a = d2r_animation::compose(&Transform {
            flags: 3,
            translation: [1.5, 2.0, -3.0],
            rotation: [0.0, 0.38268343, 0.0, 0.9238795],
            scale: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        })
        .unwrap();
        let b = d2r_animation::compose(&Transform {
            flags: 3,
            translation: [-4.0, 0.5, 6.0],
            rotation: [0.25881904, 0.0, 0.0, 0.9659258],
            scale: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        })
        .unwrap();
        let expected = d2r_animation::multiply(&a, &b);
        let actual = row_from_mat4(mat4_from_row(&b) * mat4_from_row(&a));
        for (e, g) in expected.iter().zip(actual.iter()) {
            assert!((e - g).abs() < 1e-5, "matrix mismatch: expected {e}, got {g}");
        }
    }

    #[test]
    fn articulated_ragdoll_launches_preserves_bones_bounces_wall_and_settles() {
        let (skel, rest_pose) = make_humanoid_skeleton();
        let anchor = [10.0, 0.0, 10.0];
        let actor_world = translated_world(anchor);

        // Zero-pop check: on death frame 0, initial bone positions match live pose exactly.
        let mut ragdoll = SkeletonRagdoll::from_death_pose(
            &skel,
            &rest_pose.world,
            &actor_world,
            Vec3::new(1.0, 0.0, 0.0),
            16.0,
            7.0,
            6.0,
            0.0,
        );
        assert!(!ragdoll.is_rigid_fallback());
        let init_pose = ragdoll.build_pose(&skel, &actor_world);
        for (i, (orig, rebuilt)) in rest_pose.world.iter().zip(init_pose.world.iter()).enumerate() {
            for c in 0..3 {
                assert!(
                    (orig[12 + c] - rebuilt[12 + c]).abs() < 1e-4,
                    "bone {i} popped on death frame axis {c}: {} vs {}",
                    orig[12 + c],
                    rebuilt[12 + c]
                );
            }
        }

        // Solid wall at x >= 14.0 forces a wall ricochet; flat ground at y = 0.0.
        let terrain = ClosureTerrain {
            height_fn: |_x, _z| 0.0,
            walkable_fn: |x, _z| x < 14.0,
        };
        let cfg = PhysicsConfig::default();

        let mut max_x_seen = anchor[0];
        let mut bounced_back = false;
        for step in 0..240 {
            ragdoll.step(1.0 / 60.0, &terrain, &[], None, &cfg);
            let com = ragdoll.center_of_mass();
            assert!(com.is_finite(), "non-finite COM at step {step}");
            // Must stay above ground and never tunnel past the wall.
            assert!(com.y >= -0.05, "fell through ground: y={}", com.y);
            assert!(com.x <= 14.2, "tunnelled through wall: x={}", com.x);
            if com.x > max_x_seen {
                max_x_seen = com.x;
            } else if max_x_seen > 12.8 && com.x < max_x_seen - 0.15 {
                bounced_back = true;
            }
            // Bone lengths stay tightly preserved throughout impact and ricochet.
            let len_err = ragdoll.max_bone_length_error();
            assert!(
                len_err < 0.08,
                "bone stretch exceeded tolerance at step {step}: {len_err}"
            );
        }

        assert!(max_x_seen > anchor[0] + 2.0, "ragdoll did not launch along killing blow");
        assert!(bounced_back, "ragdoll did not ricochet off wall at x=14");
        assert!(ragdoll.is_sleeping(), "ragdoll should settle to sleep after 4 seconds");

        // Reconstructed skin matrices must be strictly finite for GPU palette upload.
        let final_pose = ragdoll.build_pose(&skel, &actor_world);
        assert!(final_pose.skin.iter().flatten().all(|v| v.is_finite()));
        assert!(final_pose.world.iter().flatten().all(|v| v.is_finite()));
    }

    #[test]
    fn few_bone_boss_uses_rigid_tumble_fallback_and_settles() {
        let (skel, rest_pose) = make_two_bone_skeleton();
        let actor_world = translated_world([0.0, 0.0, 0.0]);
        let mut ragdoll = SkeletonRagdoll::from_death_pose(
            &skel,
            &rest_pose.world,
            &actor_world,
            Vec3::new(0.0, 0.0, 1.0),
            12.0,
            6.5,
            5.0,
            0.0,
        );
        assert!(ragdoll.is_rigid_fallback());
        let terrain = FlatTerrain { floor_y: 0.0 };
        let cfg = PhysicsConfig::default();

        for _ in 0..240 {
            ragdoll.step(1.0 / 60.0, &terrain, &[], None, &cfg);
        }
        let com = ragdoll.center_of_mass();
        assert!(com.z > 1.5, "rigid boss body should travel along launch vector");
        assert!(com.y >= 0.3, "rigid boss body should rest above ground");
        assert!(ragdoll.is_sleeping(), "rigid boss body should sleep when settled");

        let pose = ragdoll.build_pose(&skel, &actor_world);
        assert!(pose.skin.iter().flatten().all(|v| v.is_finite()));
    }

    #[test]
    fn radial_blast_and_vortex_wake_settled_ragdoll_and_clamp_corpse_drift() {
        let (skel, rest_pose) = make_humanoid_skeleton();
        let anchor = [0.0, 0.0, 0.0];
        let actor_world = translated_world(anchor);
        let terrain = FlatTerrain { floor_y: 0.0 };

        let mut world = PhysicsWorld::new(PhysicsConfig {
            max_corpse_drift_hd: 8.0,
            ..PhysicsConfig::default()
        });
        world.record_unit_hit(42, anchor, 0.0, Some([-2.0, 0.0, 0.0]), 1.0);
        let _ = world.sample_death_ragdoll(42, &skel, &rest_pose, &actor_world, anchor, 0.0);

        for _ in 0..260 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(
            world.ragdoll(42).unwrap().is_sleeping(),
            "corpse should settle to sleep before subsequent blast"
        );
        let settled_pos = world.ragdoll(42).unwrap().center_of_mass();

        // Fire a Corpse Explosion radial blast right beside the sleeping corpse; it must wait for
        // the Necromancer cast action frame (0.32 s) before waking and launching the corpse.
        world.emit_skill_cast(
            74,
            [settled_pos.x - 1.5, 0.0, settled_pos.z],
            [settled_pos.x - 1.0, 0.0, settled_pos.z],
            Some(1),
        );
        assert!(
            world.ragdoll(42).unwrap().is_sleeping(),
            "Corpse Explosion must wait for its cast action frame before waking corpse"
        );
        for _ in 0..21 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(
            !world.ragdoll(42).unwrap().is_sleeping(),
            "radial blast must wake sleeping ragdoll corpse at detonation"
        );
        for _ in 0..40 {
            world.step(1.0 / 60.0, &terrain);
        }
        let after_blast = world.ragdoll(42).unwrap().center_of_mass();
        assert!(
            after_blast.distance(settled_pos) > 1.0,
            "corpse should displace under radial blast"
        );
        let drift_xz = after_blast.x.hypot(after_blast.z);
        assert!(
            drift_xz <= 8.2,
            "corpse visual drift must stay clamped near server tile: {drift_xz}"
        );

        // Let it sleep again, then spin up a Whirlwind vortex (skill 151) to lift & swirl it!
        for _ in 0..260 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(world.ragdoll(42).unwrap().is_sleeping());
        let pre_vortex = world.ragdoll(42).unwrap().center_of_mass();
        world.emit_skill_cast(
            151,
            [pre_vortex.x + 1.5, 0.0, pre_vortex.z],
            [pre_vortex.x, 0.0, pre_vortex.z],
            Some(1),
        );
        let mut peak_y = pre_vortex.y;
        for _ in 0..30 {
            world.step(1.0 / 60.0, &terrain);
            peak_y = peak_y.max(world.ragdoll(42).unwrap().center_of_mass().y);
        }
        assert!(
            !world.ragdoll(42).unwrap().is_sleeping(),
            "vortex must wake sleeping corpse"
        );
        assert!(
            peak_y > pre_vortex.y + 0.15,
            "vortex swirl/lift should lift corpse (pre={}, peak={peak_y})",
            pre_vortex.y
        );
    }

    #[test]
    fn living_hit_recoil_leans_away_and_elastically_recovers_without_nans() {
        let (skel, rest_pose) = make_humanoid_skeleton();
        let actor_world = translated_world([5.0, 0.0, 5.0]);
        let mut world = PhysicsWorld::default();

        // Hit from (-X) -> upper body must lean toward (+X), feet remain planted.
        world.record_unit_hit(7, [5.0, 0.0, 5.0], 0.0, Some([2.0, 0.0, 5.0]), 1.2);
        assert!(world.has_active_recoil(7));

        let terrain = FlatTerrain::default();
        let mut max_head_dx = 0.0f32;
        for _ in 0..10 {
            world.step(1.0 / 60.0, &terrain);
            if let Some(recoiled) = world.sample_living_recoil(7, &skel, &rest_pose, &actor_world) {
                assert!(recoiled.skin.iter().flatten().all(|v| v.is_finite()));
                // Head bone is index 4; left_leg bone is index 7 (weight 0.0).
                let head_dx = recoiled.world[4][12] - rest_pose.world[4][12];
                let leg_dx = (recoiled.world[7][12] - rest_pose.world[7][12]).abs();
                assert!(leg_dx < 1e-4, "planted leg bone should not shift during upper-body lean");
                max_head_dx = max_head_dx.max(head_dx);
            }
        }
        assert!(
            max_head_dx > 0.25,
            "upper body head bone should lean away from incoming hit (+X): got {max_head_dx}"
        );

        // After ~1.5s without further hits, recoil spring settles cleanly back to inactive.
        for _ in 0..90 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(
            !world.has_active_recoil(7),
            "hit-lean recoil should elastically settle back to rest"
        );
    }

    #[test]
    fn reactive_scenery_classifies_sways_topples_and_keeps_doors_static() {
        assert_eq!(classify_prop_path("data/hd/env/model/act1/barrel.model", false), PropClass::Scatterable);
        assert_eq!(classify_prop_path("data/hd/env/model/act1/bush_small.model", false), PropClass::Swayable);
        assert_eq!(classify_prop_path("data/hd/env/model/act1/cathedral_door.model", false), PropClass::Static);
        assert_eq!(classify_prop_path("data/hd/env/model/act1/barrel.model", true), PropClass::Static);
        assert_eq!(classify_prop_path("data/hd/env/model/act1/waypoint.model", false), PropClass::Static);

        let mut world = PhysicsWorld::default();
        let terrain = FlatTerrain::default();
        let barrel_base = translated_world([3.0, 0.0, 0.0]);
        let bush_base = translated_world([4.0, 0.0, 0.0]);
        let door_base = translated_world([2.0, 0.0, 0.0]);

        // Register props by sampling once.
        let _ = world.sample_prop_world(101, "act1/barrel.model", false, &barrel_base);
        let _ = world.sample_prop_world(102, "act1/bush_small.model", false, &bush_base);
        let door_out = world.sample_prop_world(103, "act1/door.model", false, &door_base);
        assert_eq!(door_out, door_base, "structural doors must never move");

        // Fireball blast beside barrel & bush!
        world.emit_skill_cast(47, [0.0, 0.0, 0.0], [2.0, 0.0, 0.0], Some(1));
        for _ in 0..30 {
            world.step(1.0 / 60.0, &terrain);
        }
        let barrel_moved = world.sample_prop_world(101, "act1/barrel.model", false, &barrel_base);
        assert!(
            barrel_moved[12] > barrel_base[12] + 0.1,
            "barrel should scatter away from Fireball blast"
        );
        assert!(
            world.prop_body(101).unwrap().toppled,
            "strong Fireball blast should topple nearby barrel"
        );

        let bush_swayed = world.sample_prop_world(102, "act1/bush_small.model", false, &bush_base);
        assert_ne!(bush_swayed, bush_base, "bush should bend under blast + wind");
        assert!(bush_swayed.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn airborne_corpse_tracking_and_server_landing_convergence() {
        let (skel, rest_pose) = make_humanoid_skeleton();
        let anchor = [0.0, 0.0, 0.0];
        let actor_world = translated_world(anchor);
        let terrain = FlatTerrain { floor_y: 0.0 };

        let mut world = PhysicsWorld::default();
        world.record_unit_hit(99, anchor, 0.0, Some([-2.0, 0.0, 0.0]), 1.6);
        let _ = world.sample_death_ragdoll(99, &skel, &rest_pose, &actor_world, anchor, 0.0);

        // Immediately after a strong killing-blow launch, corpse is airborne (untargetable).
        assert!(world.is_corpse_airborne(99), "launched corpse must report airborne");

        // Step a few frames mid-flight while still airborne, then receive authoritative server landing.
        for _ in 0..8 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(world.is_corpse_airborne(99));

        let landing_x = 12.5;
        let landing_z = -4.25;
        assert!(world.apply_server_corpse_landing(99, landing_x, landing_z));
        assert!(
            !world.is_corpse_airborne(99),
            "server corpse landing must mark corpse grounded/targetable immediately"
        );
        let updated_anchor = world.ragdoll(99).unwrap().server_anchor();
        assert!((updated_anchor.x - landing_x).abs() < 1e-4);
        assert!((updated_anchor.z - landing_z).abs() < 1e-4);

        // Converge smoothly over ~0.6s and verify bone lengths stay intact and COM lands on target.
        for _ in 0..45 {
            world.step(1.0 / 60.0, &terrain);
            assert!(
                world.ragdoll(99).unwrap().max_bone_length_error() < 0.08,
                "server landing convergence must preserve bone lengths"
            );
        }
        let landed_com = world.ragdoll(99).unwrap().center_of_mass();
        assert!(
            (landed_com.x - landing_x).abs() < 0.15 && (landed_com.z - landing_z).abs() < 0.15,
            "corpse COM should converge onto authoritative landing ({landing_x}, {landing_z}), got ({}, {})",
            landed_com.x,
            landed_com.z
        );
    }

    /// Builds a 14-bone humanoid skeleton with full 3-segment legs (`pelvis -> thigh -> shin -> foot`)
    /// matching D2R bipedal monster chains for strict high-impulse limb stretch testing.
    fn make_articulated_rogue_skeleton() -> (Skeleton, Pose) {
        let spec = [
            ("root", -1, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            ("pelvis", 0, [0.0, 1.9, 0.0], [0.0, 1.9, 0.0]),
            ("spine", 1, [0.0, 0.7, 0.0], [0.0, 2.6, 0.0]),
            ("chest", 2, [0.0, 0.7, 0.0], [0.0, 3.3, 0.0]),
            ("head", 3, [0.0, 0.65, 0.0], [0.0, 3.95, 0.0]),
            ("left_upperarm", 3, [-0.55, -0.1, 0.0], [-0.55, 3.2, 0.0]),
            ("left_hand", 5, [-0.65, -0.5, 0.0], [-1.2, 2.7, 0.0]),
            ("right_upperarm", 3, [0.55, -0.1, 0.0], [0.55, 3.2, 0.0]),
            ("right_hand", 7, [0.65, -0.5, 0.0], [1.2, 2.7, 0.0]),
            ("left_thigh", 1, [-0.35, -0.75, 0.0], [-0.35, 1.15, 0.0]),
            ("left_shin", 9, [-0.05, -0.75, 0.0], [-0.4, 0.4, 0.0]),
            ("left_foot", 10, [0.0, -0.35, 0.2], [-0.4, 0.05, 0.2]),
            ("right_thigh", 1, [0.35, -0.75, 0.0], [0.35, 1.15, 0.0]),
            ("right_shin", 12, [0.05, -0.75, 0.0], [0.4, 0.4, 0.0]),
            ("right_foot", 13, [0.0, -0.35, 0.2], [0.4, 0.05, 0.2]),
        ];
        let bones: Vec<Bone> = spec
            .iter()
            .map(|&(name, parent, lt, wp)| make_bone(name, parent, lt, wp))
            .collect();
        let parents: Vec<i32> = bones.iter().map(|b| b.parent).collect();
        let inverses: Vec<Matrix> = bones.iter().map(|b| b.inverse).collect();
        let locals: Vec<Matrix> = bones
            .iter()
            .map(|b| d2r_animation::compose(&b.local).unwrap())
            .collect();
        let pose = d2r_animation::build_pose(&parents, &inverses, &locals).unwrap();
        let skel = Skeleton {
            name: "test_articulated_rogue".to_owned(),
            bones,
        };
        (skel, pose)
    }

    #[test]
    fn corpse_explosion_detonates_at_action_frame_not_cast_start() {
        let (skel, rest_pose) = make_humanoid_skeleton();
        let anchor = [0.0, 0.0, 0.0];
        let actor_world = translated_world(anchor);
        let terrain = FlatTerrain { floor_y: 0.0 };

        let mut world = PhysicsWorld::default();
        let _ = world.sample_death_ragdoll(7, &skel, &rest_pose, &actor_world, anchor, 0.0);
        for _ in 0..240 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(world.ragdoll(7).unwrap().is_sleeping());
        let pre_pos = world.ragdoll(7).unwrap().center_of_mass();

        // Default Corpse Explosion (74) delays 0.32 s (Necromancer SC frame 8 / 25 Hz).
        world.emit_skill_cast(
            74,
            [pre_pos.x - 4.0, 0.0, pre_pos.z],
            [pre_pos.x - 1.0, 0.0, pre_pos.z],
            Some(1),
        );
        assert_eq!(world.stats().queued_impulses, 1);

        // During the first 0.25 s (15 frames at 60 Hz), the corpse must remain untouched.
        for _ in 0..15 {
            world.step(1.0 / 60.0, &terrain);
            assert!(
                world.ragdoll(7).unwrap().is_sleeping(),
                "Corpse Explosion must not detonate during cast windup"
            );
        }

        // Cross the 0.32 s action frame (total 21 frames = 0.35 s): blast detonates & launches corpse.
        for _ in 0..6 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(
            !world.ragdoll(7).unwrap().is_sleeping(),
            "Corpse Explosion must detonate at the 0.32 s action frame"
        );
        assert!(world.is_corpse_airborne(7));
        assert_eq!(world.stats().queued_impulses, 0);

        // Settle again and verify an FCR-scaled override (0.24 s = 6 / 25 Hz) detonates at 0.24 s.
        for _ in 0..260 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(world.ragdoll(7).unwrap().is_sleeping());
        let pre_fcr = world.ragdoll(7).unwrap().center_of_mass();
        world.emit_skill_cast_with_delay(
            74,
            [pre_fcr.x - 4.0, 0.0, pre_fcr.z],
            [pre_fcr.x - 1.0, 0.0, pre_fcr.z],
            Some(1),
            Some(0.24),
        );
        for _ in 0..12 {
            world.step(1.0 / 60.0, &terrain);
            assert!(world.ragdoll(7).unwrap().is_sleeping(), "FCR CE must wait until 0.24 s");
        }
        for _ in 0..4 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(
            !world.ragdoll(7).unwrap().is_sleeping(),
            "FCR CE must detonate right after 0.24 s"
        );
    }

    #[test]
    fn leap_and_leap_attack_stomp_fires_at_touchdown_with_fallback() {
        let (skel, rest_pose) = make_humanoid_skeleton();
        let anchor = [12.0, 0.0, 0.0];
        let actor_world = translated_world(anchor);
        let terrain = FlatTerrain { floor_y: 0.0 };

        let mut world = PhysicsWorld::default();
        let _ = world.sample_death_ragdoll(11, &skel, &rest_pose, &actor_world, anchor, 0.0);
        for _ in 0..240 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(world.ragdoll(11).unwrap().is_sleeping());
        let corpse_pos = world.ragdoll(11).unwrap().center_of_mass();

        // 1. Leap (132) armed with a fallback timer; must NOT fire at takeoff or mid-flight!
        world.emit_skill_cast_with_delay(
            132,
            [0.0, 0.0, 0.0],
            [corpse_pos.x - 1.0, 0.0, corpse_pos.z],
            Some(5),
            Some(0.70),
        );
        assert!(world.ragdoll(11).unwrap().is_sleeping(), "Leap must not fire at takeoff");
        for _ in 0..24 {
            world.step(1.0 / 60.0, &terrain);
            assert!(world.ragdoll(11).unwrap().is_sleeping(), "Leap must not fire mid-flight");
        }

        // Exact touchdown callback triggers the stomp immediately at landing coordinates and
        // cancels the pending fallback timer so it cannot double-fire later.
        world.trigger_leap_landing(132, [corpse_pos.x - 1.0, 0.0, corpse_pos.z], Some(5));
        assert!(
            !world.ragdoll(11).unwrap().is_sleeping(),
            "Leap touchdown callback must wake corpse immediately at landing"
        );
        assert_eq!(
            world.stats().queued_impulses,
            0,
            "Leap touchdown callback must cancel the pending fallback timer"
        );

        // 2. Leap Attack (143) without a landing callback: scheduled fallback must fire cleanly
        //    at flight touchdown (~0.52 s minimum for short hop, scaling with distance).
        for _ in 0..260 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(world.ragdoll(11).unwrap().is_sleeping());
        let settled2 = world.ragdoll(11).unwrap().center_of_mass();
        world.emit_skill_cast(
            143,
            [settled2.x - 6.0, 0.0, settled2.z],
            [settled2.x - 1.0, 0.0, settled2.z],
            Some(5),
        );
        // Must stay quiet for at least 0.45 s (27 frames).
        for _ in 0..27 {
            world.step(1.0 / 60.0, &terrain);
            assert!(
                world.ragdoll(11).unwrap().is_sleeping(),
                "Leap Attack fallback must not fire before touchdown"
            );
        }
        // By 0.60 s (9 more frames), the fallback touchdown stomp fires automatically.
        for _ in 0..9 {
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(
            !world.ragdoll(11).unwrap().is_sleeping(),
            "Leap Attack fallback must fire at touchdown when callback is not reached"
        );
        assert_eq!(world.stats().queued_impulses, 0);
    }

    #[test]
    fn hurricane_and_whirlwind_sustained_vortices_refresh_and_clear_cleanly() {
        let terrain = FlatTerrain { floor_y: 0.0 };
        let mut world = PhysicsWorld::default();

        // Cast Hurricane (250) on Druid unit 10; brief RTT frames before state 144 arrives must
        // NOT cancel the freshly cast vortex.
        world.emit_skill_cast(250, [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], Some(10));
        assert!(world.has_active_vortex(10, 250));
        world.sync_active_sustained_vortices(&[]);
        assert!(
            world.has_active_vortex(10, 250),
            "empty sustained sync before state confirmation must preserve cast vortex during RTT"
        );

        // Once state 144 is active, Hurricane vortex stays alive well past its 2.5 s cast duration
        // (step 4.0 s = 240 frames) and tracks the Druid's moving position.
        for frame in 0..240 {
            let pos = [frame as f32 * 0.05, 0.0, 0.0];
            world.sync_active_sustained_vortices(&[(10, 250, pos)]);
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(
            world.has_active_vortex(10, 250),
            "sustained Hurricane vortex must stay alive past 2.5 s while state 144 is active"
        );

        // The moment state 144 ends, Hurricane vortex clears immediately.
        world.sync_active_sustained_vortices(&[]);
        assert!(
            !world.has_active_vortex(10, 250),
            "Hurricane vortex must clear immediately when state 144 ends"
        );

        // Whirlwind (151) on Barbarian unit 20 stays alive well past its 0.85 s cast duration
        // during a long single channel (2.0 s = 120 frames) and stops cleanly when WW ends.
        world.emit_skill_cast(151, [5.0, 0.0, 5.0], [20.0, 0.0, 5.0], Some(20));
        for frame in 0..120 {
            let pos = [5.0 + frame as f32 * 0.1, 0.0, 5.0];
            world.sync_active_sustained_vortices(&[(20, 151, pos)]);
            world.step(1.0 / 60.0, &terrain);
        }
        assert!(
            world.has_active_vortex(20, 151),
            "sustained Whirlwind vortex must stay alive past 0.85 s while channeling"
        );

        world.sync_active_sustained_vortices(&[]);
        assert!(
            !world.has_active_vortex(20, 151),
            "Whirlwind vortex must stop immediately when Whirlwind ends"
        );
        assert_eq!(world.stats().active_vortices, 0);
    }

    #[test]
    fn extreme_high_intensity_blast_never_overstretches_articulated_leg_bones() {
        let (skel, rest_pose) = make_articulated_rogue_skeleton();
        let anchor = [0.0, 0.0, 0.0];
        let actor_world = translated_world(anchor);
        let terrain = FlatTerrain { floor_y: 0.0 };

        let mut world = PhysicsWorld::new(PhysicsConfig {
            impulse_scale: 2.0,
            ..PhysicsConfig::default()
        });
        let _ = world.sample_death_ragdoll(77, &skel, &rest_pose, &actor_world, anchor, 0.0);

        // Let the rogue settle onto the ground before the extreme blast.
        for step in 0..240 {
            world.step(1.0 / 60.0, &terrain);
            let strain = world.ragdoll(77).unwrap().max_bone_strain_ratio();
            assert!(
                strain <= 0.02,
                "death launch bone strain exceeded 2% at step {step}: {strain}"
            );
        }
        let settled_com = world.ragdoll(77).unwrap().center_of_mass();

        // Point-blank extreme Corpse Explosion radial blast at intensity = 2.0.
        world.push_impulse(ImpulseEvent::radial(
            [settled_com.x - 0.4, 0.0, settled_com.z],
            12.5,
            28.0,
            15.0,
        ));

        let mut max_disp = 0.0f32;
        for step in 0..120 {
            world.step(1.0 / 60.0, &terrain);
            let r = world.ragdoll(77).unwrap();
            let strain = r.max_bone_strain_ratio();
            let len_err = r.max_bone_length_error();
            assert!(
                strain <= 0.02,
                "bone over-stretched at step {step} under intensity=2.0 blast: strain={strain:.4}, err={len_err:.4}"
            );
            assert!(
                len_err <= 0.03,
                "absolute bone error exceeded 0.03 HD at step {step}: err={len_err:.4}"
            );
            let pose = r.build_pose(&skel, &actor_world);
            assert!(pose.skin.iter().flatten().all(|v| v.is_finite()));
            max_disp = max_disp.max(r.center_of_mass().distance(settled_com));
        }
        assert!(
            max_disp > 2.0,
            "corpse should still launch dramatically under intensity=2.0 blast (disp={max_disp})"
        );
    }
}
