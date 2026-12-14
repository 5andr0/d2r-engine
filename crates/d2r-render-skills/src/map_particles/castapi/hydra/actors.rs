//! Hydra heads as skinned actors: one [`ActorGpu`] per live head, posed each frame
//! from its [`HeadTrack`] (accepted HeadPose order), drawn in the Standard props pass with the frame's
//! unit-light bank, exactly as `ModelInstances` stages its models.
//!
//! Labelled host policies:
//! - head clock: a head's cast start is the scene time of the frame that takes it (`take_heads`), the
//!   frame its cast units start (HOST POLICY);
//! - donor window (environment images 34/35/37, donor roots 16/18/20): `donor` at the head position, as
//!   the player and the model instances (HOST POLICY of diablo);
//! - drawn while the accepted Visible() window holds (layer 8 events), retired at life + death timeline;
//! - own bank ring of [`HEAD_RING_WINDOWS`] windows (HOST POLICY, as water_materials's own ring): the host's
//!   shared model ring (32 windows) is already full when the heads stage in the camp (model windows, the
//!   player and 32 camp object instances stage before them), so on the shared ring every head was skipped
//!   (zip -13/-14 user bug "the model of the hydras isn't shown");
//! - heads that do not fit the own ring this frame are skipped and counted (one console line per episode),
//!   never fatal; a head whose pose or bind fails is dropped with one console line.
use super::{take_heads, HeadTrack};
use crate::map_actor::{actor_source_bank, donor, donor_inputs, payload_views, ActorGpu, TerrainWindows};
use crate::map_standard::{StandardPipeline, StandardWindow};
use crate::map_terrain::BankRing;
use crate::Result;
use std::collections::BTreeMap;
use std::sync::Arc;

struct LiveHead {
    track: Arc<HeadTrack>,
    /// Scene time of the cast start.
    start: f64,
    gpu: Option<ActorGpu>,
    donor: Option<String>,
    staged: Option<u32>,
    /// One console line per head without a donor window, never per frame.
    no_donor_said: bool,
    /// The head's original velocity inputs while DLSS SR runs.
    #[cfg(feature = "map-shadow")]
    velocity_slot: crate::map_velocity::InstanceVelocity,
}

/// The clock the heads run on (s): the cast clock every cast unit steps on (bolts, head fire, decal, muzzle;
/// viewer dt, skills `advance_clock`), not the scene frame clock (frame / 60) the scene hook passes. On the
/// frame clock a head outlived its units whenever the viewer ran below 60 fps (zip -18 user bug "after it finished
/// firing balls, the model keeps being rendered": at the user's 26 fps the units ended 11.2 s after the cast, the
/// model about 26 s). Headless proofs without a player keep the scene clock (clock's fallback).
pub fn heads_now(scene_now: f64) -> f64 {
    crate::map_particles::cast::clock(scene_now)
}

/// Head age (s since its birth) at clock `now` for a head taken at clock time `start`.
pub fn head_age(now: f64, start: f64, born: f32) -> f32 {
    (now - start) as f32 - born
}

/// Bank windows per frame of the heads' own ring: 16 casts x 3 heads alive at once (AUTHORED size; 3 frames
/// in flight x 48 x 43 KiB = 6.2 MiB). skills.txt petmax is not applied (UNRESOLVED), so more heads can be alive.
pub const HEAD_RING_WINDOWS: u32 = 48;

/// cast-stability 1212: the CPU skins of the visible bound heads run on the workers pool before the heads stage
/// (claim-based, the frame thread takes part). Each job runs `skin_into`, the same `skin_mesh` bytes as the former
/// per-head `skin` (CPU test `skin_into_equals_skin`); only the thread and the order change (AUTHORED host scheduling).
/// The measured cost was 1.5 ms per live head on the frame thread (13 ms with 9 heads, cast-stability hold s0).
/// `D2R_HYDRA_PRESKIN=0` restores the per-head skin on the frame thread.
pub fn preskin_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_HYDRA_PRESKIN").map_or(true, |v| v.trim() != "0"))
}

/// cast-stability 1212: the preskin runs on the stage pool (`workers::steal_stage`) unless
/// `D2R_HYDRA_STAGEPOOL=0` (the main pool, which the particle chain's cast steps also take).
fn stage_pool_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_HYDRA_STAGEPOOL").map_or(true, |v| v.trim() != "0"))
}

/// One preskinned head: clip, time bits, raw20 arrays (mesh order).
type Preskin = (&'static str, u32, Vec<Vec<u8>>);

/// The (clip, time) `stage_one` poses head `h` at `age`.
fn pose_key(h: &LiveHead, age: f32) -> Result<(&'static str, f32)> {
    let (clip, t) = h.track.pose_at(age);
    Ok((clip, t.clamp(0.0, h.track.set.duration(clip)?)))
}

/// cast-stability 1212: the skins of every shown head that is already bound (the heads that rewrite their vertices
/// this frame), by head index. Fewer than two such heads: nothing (the per-head path is as fast).
fn preskin_heads(live: &[LiveHead], now: f64) -> Vec<Option<Preskin>> {
    let mut out: Vec<Option<Preskin>> = (0..live.len()).map(|_| None).collect();
    let jobs: Vec<(usize, &'static str, f32)> = live
        .iter()
        .enumerate()
        .filter(|(_, h)| h.gpu.is_some())
        .filter_map(|(i, h)| {
            let age = head_age(now, h.start, h.track.head.born);
            h.track.shown(age).then(|| pose_key(h, age).ok().map(|(c, t)| (i, c, t))).flatten()
        })
        .collect();
    if jobs.len() < 2 {
        return out;
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done: std::sync::Mutex<Vec<(usize, Preskin)>> = std::sync::Mutex::new(Vec::with_capacity(jobs.len()));
    let work = || loop {
        let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(&(i, clip, t)) = jobs.get(k) else { break };
        let mut raw = Vec::new();
        if live[i].track.set.skin_into(clip, t, &mut raw).is_ok() {
            done.lock().unwrap_or_else(|p| p.into_inner()).push((i, (clip, t.to_bits(), raw)));
        }
    };
    // The stage pool: the particle chain's cast steps take the main pool at the same time (hold h1).
    let r = if stage_pool_on() {
        crate::workers::steal_stage(jobs.len().min(crate::workers::stage_capacity() + 1).max(1), &work)
    } else {
        crate::workers::steal(jobs.len().min(crate::workers::capacity() + 1).max(1), &work)
    };
    crate::frame_trace::add(crate::frame_trace::Slot::PreskinRevoked, r.revoked as u64);
    for (i, d) in done.into_inner().unwrap_or_else(|p| p.into_inner()) {
        out[i] = Some(d);
    }
    out
}

/// Live Hydra heads of every cast (scene hook: `stage` after the player, `record` after the player record).
#[derive(Default)]
pub struct Heads {
    device: Option<wgpu::Device>,
    live: Vec<LiveHead>,
    /// The heads' own bank ring (created on the first head), its frame ordinal and the ring-full episode flag.
    ring: Option<BankRing>,
    frame: u64,
    ring_full_said: bool,
    first_drawn_said: bool,
    /// Uploaded original textures per species (shared by every head of the species).
    views: BTreeMap<u64, Vec<(String, wgpu::TextureView)>>,
    pub skipped_ring_full: u64,
    pub skipped_no_donor: u64,
    pub dropped: u64,
    pub drawn_last_frame: usize,
    /// Velocity programs and meshes per species (shared by its heads, one copy).
    #[cfg(feature = "map-shadow")]
    velocity_slot: BTreeMap<u64, crate::map_velocity::SetVelocity>,
}

impl Heads {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn live(&self) -> usize {
        self.live.len()
    }

    /// Every live head leaves now (the retire
    /// removal of `stage`; the heads' ring and the shared textures stay). Returns how many.
    pub fn clear(&mut self) -> usize {
        let n = self.live.len();
        self.live.clear();
        n
    }

    /// Take new heads, retire finished ones, pose and stage the visible ones at scene time `now` (s).
    /// `_shared_ring` (the host's model ring) is not used: the heads stage into their own ring, flushed here.
    #[allow(clippy::too_many_arguments)]
    pub fn stage(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &StandardPipeline,
        _shared_ring: &mut BankRing,
        bank: &dyn Fn(&[u8]) -> Result<Vec<u8>>,
        windows: &BTreeMap<String, StandardWindow>,
        terrain: &TerrainWindows,
        now: f64,
        velocity: Option<(&crate::precise_stage::PreciseOwner, &std::path::Path)>,
    ) {
        let now = heads_now(now);
        let taken = take_heads();
        if let Some(t) = taken.first() {
            let at: Vec<String> = taken.iter().map(|t| format!("({:.1}, {:.1}, {:.1})", t.world[12], t.world[13], t.world[14])).collect();
            println!(
                "906 skill Hydra heads: {} taken at scene {now:.3} s (born {:.3} s, shown {:.3}..{:.3} s, retired {:.3} s after birth) at {}; {} live",
                taken.len(),
                t.head.born,
                t.visible.0,
                t.visible.1,
                t.retire,
                at.join(" "),
                self.live.len() + taken.len()
            );
        }
        for track in taken {
            self.live.push(LiveHead {
                track,
                start: now,
                gpu: None,
                donor: None,
                staged: None,
                no_donor_said: false,
                #[cfg(feature = "map-shadow")]
                velocity_slot: Default::default(),
            });
        }
        let before = self.live.len();
        let mut gone = None;
        self.live.retain(|h| {
            let age = head_age(now, h.start, h.track.head.born);
            let retire = h.track.retire_now(); // The server's end of the life
            let keep = age < retire;
            if !keep {
                gone = Some((age, h.track.life_now(), retire));
            }
            keep
        });
        if let Some((age, life, retire)) = gone {
            println!("906 skill Hydra heads: {} retired at scene {now:.3} s (head age {age:.3} s; life {life:.3} s (skills.txt Param1, or the server's death), retire {retire:.3} s = life + death timeline); {} live", before - self.live.len(), self.live.len());
        }
        self.drawn_last_frame = 0;
        if self.device.as_ref() != Some(device) {
            self.device = Some(device.clone());
            self.views.clear();
            self.ring = None;
            #[cfg(feature = "map-shadow")]
            self.velocity_slot.clear();
            for unit in &mut self.live {
                unit.gpu = None;
                unit.donor = None;
                unit.staged = None;
                #[cfg(feature = "map-shadow")]
                { unit.velocity_slot = Default::default(); }
            }
        }
        self.views.retain(|id, _| self.live.iter().any(|u| u.track.set.textures.id() == *id));
        #[cfg(feature = "map-shadow")]
        self.velocity_slot.retain(|id, _| self.views.contains_key(id));
        if self.live.is_empty() {
            return;
        }
        if self.ring.is_none() {
            match BankRing::new(device, 3, HEAD_RING_WINDOWS) {
                Ok(r) => self.ring = Some(r),
                Err(e) => {
                    println!("906 skill Hydra heads WITHHELD (own bank ring: {e:?})");
                    self.dropped += self.live.len() as u64;
                    self.live.clear();
                    return;
                }
            }
        }
        let Some(ring) = self.ring.as_mut() else { return };
        ring.begin_frame(self.frame);
        self.frame += 1;
        let mut ring_full = false;
        let mut drop = Vec::new();
        let mut pre = if preskin_on() { preskin_heads(&self.live, now) } else { Vec::new() };
        for (i, h) in self.live.iter_mut().enumerate() {
            h.staged = None;
            let age = head_age(now, h.start, h.track.head.born);
            if !h.track.shown(age) {
                continue;
            }
            if ring_full {
                self.skipped_ring_full += 1;
                continue;
            }
            #[cfg(feature = "map-shadow")]
            let vel = velocity.filter(|_| crate::map_velocity::enabled()).map(|(o, r)| (o, r, &mut self.velocity_slot));
            #[cfg(not(feature = "map-shadow"))]
            let vel = velocity.map(|_| ());
            let pre = pre.get_mut(i).and_then(Option::take);
            match stage_one(device, queue, pipeline, ring, bank, windows, terrain, h, age, &mut self.views, pre, vel) {
                Ok(Staged::Drawn) => {
                    self.drawn_last_frame += 1;
                    if !self.first_drawn_said {
                        self.first_drawn_said = true;
                        println!("906 skill Hydra heads: first head drawn (hydra{}, age {age:.3} s, donor {}, own ring of {HEAD_RING_WINDOWS} windows)", h.track.head.species + 1, h.donor.as_deref().unwrap_or("-"));
                    }
                }
                Ok(Staged::NoDonor) => {
                    self.skipped_no_donor += 1;
                    if !h.no_donor_said {
                        h.no_donor_said = true;
                        println!("906 skill Hydra head {i} ({}) not drawn at age {age:.3} s: no donor window", h.track.head.species + 1);
                    }
                }
                Ok(Staged::RingFull) => {
                    ring_full = true;
                    self.skipped_ring_full += 1;
                }
                Err(e) => {
                    println!("906 skill Hydra head {} ({}) dropped: {e:?}", i, h.track.head.species + 1);
                    drop.push(i);
                }
            }
        }
        ring.flush(queue);
        if ring_full && !self.ring_full_said {
            println!("906 skill Hydra heads: more than {HEAD_RING_WINDOWS} heads shown at once; the newest are not drawn while the own bank ring is full (counted)");
        }
        self.ring_full_said = ring_full;
        for i in drop.into_iter().rev() {
            self.live.remove(i);
            self.dropped += 1;
        }
    }

    /// Every staged head's original velocity draws into the open velocity pass.
    #[cfg(feature = "map-shadow")]
    pub fn record_velocity(&mut self, pass: &mut wgpu::RenderPass<'_>) -> usize {
        let sets = &self.velocity_slot;
        self.live.iter_mut().map(|h| h.velocity_slot.record(sets.get(&h.track.set.textures.id()).and_then(|s| s.get()), pass)).sum()
    }

    /// Draw every staged head in the Standard props pass (after `stage` of the same frame).
    pub fn record(&self, pass: &mut wgpu::RenderPass<'_>) {
        for h in &self.live {
            if let (Some(g), Some(off)) = (&h.gpu, h.staged) {
                g.record(pass, off);
            }
        }
    }

    pub fn receipt(&self) -> serde_json::Value {
        serde_json::json!({"live": self.live.len(), "drawn_last_frame": self.drawn_last_frame, "skipped_ring_full": self.skipped_ring_full, "skipped_no_donor": self.skipped_no_donor, "dropped": self.dropped, "ring_windows": HEAD_RING_WINDOWS})
    }
}

enum Staged {
    Drawn,
    NoDonor,
    RingFull,
}

#[allow(clippy::too_many_arguments)]
fn stage_one(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &StandardPipeline,
    ring: &mut BankRing,
    bank: &dyn Fn(&[u8]) -> Result<Vec<u8>>,
    windows: &BTreeMap<String, StandardWindow>,
    terrain: &TerrainWindows,
    h: &mut LiveHead,
    age: f32,
    views: &mut BTreeMap<u64, Vec<(String, wgpu::TextureView)>>,
    pre: Option<Preskin>, // cast-stability 1212 HOOK: this head's skin from the pool
    #[cfg(feature = "map-shadow")] velocity: Option<(&crate::precise_stage::PreciseOwner, &std::path::Path, &mut BTreeMap<u64, crate::map_velocity::SetVelocity>)>,
    #[cfg(not(feature = "map-shadow"))] _velocity: Option<()>,
) -> Result<Staged> {
    let set = &h.track.set;
    let (clip, t) = pose_key(h, age)?;
    let world = h.track.world_at(age);
    let Some(key) = donor([world[12], 0.0, world[14]], h.donor.as_deref(), windows, terrain) else {
        return Ok(Staged::NoDonor);
    };
    if h.gpu.is_none() || h.donor.as_deref() != Some(key.as_str()) {
        let pose = set.pose(clip, t)?;
        let (donor, images) = donor_inputs(&key, windows, terrain)?;
        let payload_id = pose.textures.id();
        if !views.contains_key(&payload_id) {
            views.insert(payload_id, payload_views(device, queue, &set.entity, &pose.textures)?);
        }
        let sb = actor_source_bank(&donor, &world)?;
        let first = bank(&sb)?;
        h.gpu = Some(ActorGpu::bind_views(device, pipeline, ring, &pose, sb, &first, &images, &views[&payload_id])?);
        h.donor = Some(key);
    } else if let Some(g) = &h.gpu {
        match pre.filter(|p| p.0 == clip && p.1 == t.to_bits()) {
            Some((.., raw)) => g.write_vertices(queue, &raw)?,
            None => g.write_vertices(queue, &set.skin(clip, t)?.0)?,
        }
    }
    let g = h.gpu.as_ref().ok_or_else(|| crate::Error::Invalid("bound hydra head".into()))?;
    let b = bank(&actor_source_bank(g.source_bank(), &world)?)?;
    crate::map_standard::standard_guards(&b)?;
    g.write_root16(queue, &b)?;
    // The head's original velocity inputs (species set shared by its heads).
    #[cfg(feature = "map-shadow")]
    if let Some((owner, root, sets)) = velocity {
        let species = h.track.head.species;
        if let Some(v) = sets.entry(set.textures.id()).or_default().ensure(&format!("Hydra head (hydra{})", species + 1), owner, root, set, views.get(&set.textures.id()).map(|v| v.as_slice())) {
            let skin = set.pose_matrices(clip, t)?.skin;
            h.velocity_slot.stage(v, device, queue, &b, &skin);
        }
    }
    match ring.stage(&b) {
        Ok(off) => {
            h.staged = Some(off);
            Ok(Staged::Drawn)
        }
        Err(_) => {
            #[cfg(feature = "map-shadow")]
            h.velocity_slot.unstage();
            Ok(Staged::RingFull)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frame of the first viewer frame at which a head taken at viewer frame `f0` is retired, with `clock(f)` the
    /// clock the heads read at viewer frame `f`.
    fn retire_frame(clock: &dyn Fn(u32) -> f64, f0: u32, born: f32, retire: f32) -> u32 {
        let start = clock(f0);
        (f0..).find(|&f| head_age(clock(f), start, born) >= retire).unwrap()
    }

    #[test]
    fn heads_retire_with_their_units_at_any_fps() {
        // Viewer at 26 fps (the user's zip -18 log: frames 22081..22136 in 2.07 s). Cast units step on the cast
        // clock (viewer dt); the scene clock is frame / 60.
        let fps = 26.0;
        let cast = |f: u32| f as f64 / fps;
        let scene = |f: u32| f as f64 / 60.0;
        let (born, retire) = (1.0 / 3.0, 10.0 + 1.233_333_3);
        let on_cast = retire_frame(&cast, 100, born, retire) - 100;
        let on_scene = retire_frame(&scene, 100, born, retire) - 100;
        let real = |frames: u32| frames as f64 / fps;
        assert!((real(on_cast) - (born + retire) as f64).abs() <= 1.0 / fps + 1e-6, "cast clock: {} s", real(on_cast));
        assert!(real(on_scene) > 25.0, "the old frame clock kept the model {} s", real(on_scene));
    }
}
