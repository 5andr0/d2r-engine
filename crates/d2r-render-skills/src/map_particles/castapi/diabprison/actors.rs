//! prison: the DiabPrison bone prison units as skinned actors: one [`ActorGpu`] per live
//! unit, posed each frame from its [`PrisonTrack`] (skill1 once, then neutral), drawn in the Standard props
//! pass with the frame's unit-light bank, as the Hydra heads (`hydra::actors`) stage theirs.
//!
//! Shared: one `ActorSet` per class (skeleton, meshes, clips) and one uploaded texture set per class for all
//! its units; per unit only the skinned vertex buffer and the bind state.
//!
//! Labelled host policies:
//! - clock: a unit's cast start is the cast clock of the frame that takes it (the frame its cast units start), its
//!   age = clock - start - born (the release), as the Hydra heads (HOST POLICY);
//! - donor window: `donor` at the unit's feet (HOST POLICY of diablo);
//! - life: the classic units stay until killed (SOURCE: no timer); they are not monster units yet, so they
//!   are removed when the character is farther than monster's despawn distance (`D2R_MONSTERS_DESPAWN_HD`,
//!   the HOST POLICY for live monsters);
//! - own bank ring of [`PRISON_RING_WINDOWS`] windows (AUTHORED size); units that do not fit are skipped and
//!   counted, never fatal; a unit whose pose or bind fails is dropped with one console line;
//! - no DLSS velocity draw (the units do not move; their skinned rise is not in the velocity pass: UNRESOLVED).
use super::{take_prisons, PrisonTrack};
use crate::map_actor::{actor_source_bank, donor, donor_inputs, payload_views, ActorGpu, TerrainWindows};
use crate::map_standard::{StandardPipeline, StandardWindow};
use crate::map_terrain::BankRing;
use crate::Result;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Bank windows per frame of the prisons' own ring: 8 casts x 4 units alive at once (AUTHORED size; 3 frames in
/// flight x 32 x 43 KiB = 4.1 MiB).
pub const PRISON_RING_WINDOWS: u32 = 32;

struct LivePrison {
    track: Arc<PrisonTrack>,
    /// Cast clock of the cast start.
    start: f64,
    gpu: Option<ActorGpu>,
    donor: Option<String>,
    staged: Option<u32>,
    /// (clip, time bits) of the vertices in the buffer (an unchanged pose is not skinned again).
    skinned: Option<(&'static str, u32)>,
    no_donor_said: bool,
}

/// Live prison units of every cast (scene hook: `stage` after the Hydra heads, `record` after theirs).
#[derive(Default)]
pub struct Prisons {
    device: Option<wgpu::Device>,
    live: Vec<LivePrison>,
    ring: Option<BankRing>,
    frame: u64,
    ring_full_said: bool,
    first_drawn_said: bool,
    /// Uploaded original textures per class (shared by every unit of the class).
    views: BTreeMap<u64, Vec<(String, wgpu::TextureView)>>,
    pub skipped_ring_full: u64,
    pub skipped_no_donor: u64,
    pub dropped: u64,
    pub removed_far: u64,
    pub drawn_last_frame: usize,
}

/// The despawn distance of the prisons: monster's live-monster rule (HD).
pub fn prison_despawn_hd() -> f32 {
    crate::map_monsters::SpawnRules::from_env().despawn_hd
}

impl Prisons {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn live(&self) -> usize {
        self.live.len()
    }

    /// Every prison unit leaves now (the far
    /// removal of `stage`; the ring and the shared textures stay). Returns how many.
    pub fn clear(&mut self) -> usize {
        let n = self.live.len();
        self.live.clear();
        n
    }

    /// Take new units, remove far ones, pose and stage the shown ones at scene time `now` (s); `player` = the
    /// character's feet (None: nothing removed by distance).
    #[allow(clippy::too_many_arguments)]
    pub fn stage(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &StandardPipeline,
        bank: &dyn Fn(&[u8]) -> Result<Vec<u8>>,
        windows: &BTreeMap<String, StandardWindow>,
        terrain: &TerrainWindows,
        now: f64,
        player: Option<[f32; 3]>,
    ) {
        let now = crate::map_particles::cast::clock(now);
        let taken = take_prisons();
        if let Some(t) = taken.first() {
            let at: Vec<String> = taken.iter().map(|t| format!("{} ({:.1}, {:.1}, {:.1})", t.monstats, t.at[0], t.at[1], t.at[2])).collect();
            println!("906 skill DiabPrison prisons: {} taken at clock {now:.3} s around unit {} (spawn {:.3} s after the cast, skill1 {:.3} s): {}; {} live", taken.len(), t.target, t.born, t.skill1_s, at.join(" "), self.live.len() + taken.len());
        }
        for track in taken {
            self.live.push(LivePrison { track, start: now, gpu: None, donor: None, staged: None, skinned: None, no_donor_said: false });
        }
        if let Some(p) = player {
            let far = prison_despawn_hd();
            let before = self.live.len();
            self.live.retain(|u| ((u.track.at[0] - p[0]).powi(2) + (u.track.at[2] - p[2]).powi(2)).sqrt() <= far);
            let gone = before - self.live.len();
            if gone > 0 {
                self.removed_far += gone as u64;
                println!("906 skill DiabPrison prisons: {gone} removed (character farther than {far} HD, monster despawn rule); {} live", self.live.len());
            }
        }
        self.stage_live(device, queue, pipeline, bank, windows, terrain, 1,
            |unit| (now - unit.start) as f32 - unit.track.born);
    }

    /// Stage the isolated Bestiary cast's original prison tracks. The Bestiary
    /// owns this instance and its clock, so it never drains the gameplay queue.
    #[allow(clippy::too_many_arguments)]
    pub fn stage_preview(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &StandardPipeline,
        bank: &dyn Fn(&[u8]) -> Result<Vec<u8>>,
        windows: &BTreeMap<String, StandardWindow>,
        terrain: &TerrainWindows,
        tracks: &[Arc<PrisonTrack>],
        age: f32,
        directional_count: u32,
    ) {
        if self.live.len() != tracks.len() || self.live.iter().zip(tracks).any(|(unit, track)| !Arc::ptr_eq(&unit.track, track)) {
            self.live = tracks.iter().map(|track| LivePrison {
                track: track.clone(), start: 0., gpu: None, donor: None,
                staged: None, skinned: None, no_donor_said: false,
            }).collect();
        }
        self.stage_live(device, queue, pipeline, bank, windows, terrain, directional_count, |_| age);
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_live(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &StandardPipeline,
        bank: &dyn Fn(&[u8]) -> Result<Vec<u8>>,
        windows: &BTreeMap<String, StandardWindow>,
        terrain: &TerrainWindows,
        directional_count: u32,
        age: impl Fn(&LivePrison) -> f32,
    ) {
        self.drawn_last_frame = 0;
        if self.device.as_ref() != Some(device) {
            self.device = Some(device.clone());
            self.views.clear();
            self.ring = None;
            for unit in &mut self.live {
                unit.gpu = None;
                unit.donor = None;
                unit.staged = None;
                unit.skinned = None;
            }
        }
        self.views.retain(|id, _| self.live.iter().any(|u| u.track.set.textures.id() == *id));
        if self.live.is_empty() {
            return;
        }
        if self.ring.is_none() {
            match BankRing::new(device, 3, PRISON_RING_WINDOWS) {
                Ok(r) => self.ring = Some(r),
                Err(e) => {
                    println!("906 skill DiabPrison prisons WITHHELD (own bank ring: {e:?})");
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
        for (i, u) in self.live.iter_mut().enumerate() {
            u.staged = None;
            let age = age(u);
            if age < 0.0 {
                continue;
            }
            if ring_full {
                self.skipped_ring_full += 1;
                continue;
            }
            match stage_one(device, queue, pipeline, ring, bank, windows, terrain, u, age, &mut self.views, directional_count) {
                Ok(Staged::Drawn) => {
                    self.drawn_last_frame += 1;
                    if !self.first_drawn_said {
                        self.first_drawn_said = true;
                        println!("906 skill DiabPrison prisons: first unit drawn ({}, age {age:.3} s, donor {}, own ring of {PRISON_RING_WINDOWS} windows)", u.track.monstats, u.donor.as_deref().unwrap_or("-"));
                    }
                }
                Ok(Staged::NoDonor) => {
                    self.skipped_no_donor += 1;
                    if !u.no_donor_said {
                        u.no_donor_said = true;
                        println!("906 skill DiabPrison prison {i} ({}) not drawn at age {age:.3} s: no donor window", u.track.monstats);
                    }
                }
                Ok(Staged::RingFull) => {
                    ring_full = true;
                    self.skipped_ring_full += 1;
                }
                Err(e) => {
                    println!("906 skill DiabPrison prison {i} ({}) dropped: {e:?}", u.track.monstats);
                    drop.push(i);
                }
            }
        }
        ring.flush(queue);
        if ring_full && !self.ring_full_said {
            println!("906 skill DiabPrison prisons: more than {PRISON_RING_WINDOWS} units shown at once; the newest are not drawn while the own bank ring is full (counted)");
        }
        self.ring_full_said = ring_full;
        for i in drop.into_iter().rev() {
            self.live.remove(i);
            self.dropped += 1;
        }
    }

    /// Draw every staged unit in the Standard props pass (after `stage` of the same frame).
    pub fn record(&self, pass: &mut wgpu::RenderPass<'_>) {
        for u in &self.live {
            if let (Some(g), Some(off)) = (&u.gpu, u.staged) {
                g.record(pass, off);
            }
        }
    }

    pub fn receipt(&self) -> serde_json::Value {
        serde_json::json!({"live": self.live.len(), "drawn_last_frame": self.drawn_last_frame, "skipped_ring_full": self.skipped_ring_full, "skipped_no_donor": self.skipped_no_donor, "dropped": self.dropped, "removed_far": self.removed_far, "ring_windows": PRISON_RING_WINDOWS})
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
    u: &mut LivePrison,
    age: f32,
    views: &mut BTreeMap<u64, Vec<(String, wgpu::TextureView)>>,
    directional_count: u32,
) -> Result<Staged> {
    let set = &u.track.set;
    let (clip, t) = u.track.pose_at(age);
    let t = t.clamp(0.0, (set.duration(clip)? - 1e-4).max(0.0));
    let world = u.track.world;
    let Some(key) = donor(u.track.at, u.donor.as_deref(), windows, terrain) else {
        return Ok(Staged::NoDonor);
    };
    if u.gpu.is_none() || u.donor.as_deref() != Some(key.as_str()) {
        let pose = set.pose(clip, t)?;
        let (donor, images) = donor_inputs(&key, windows, terrain)?;
        let payload_id = pose.textures.id();
        if !views.contains_key(&payload_id) {
            views.insert(payload_id, payload_views(device, queue, &set.entity, &pose.textures)?);
        }
        let sb = actor_source_bank(&donor, &world)?;
        let first = bank(&sb)?;
        u.gpu = Some(ActorGpu::bind_views(device, pipeline, ring, &pose, sb, &first, &images, &views[&payload_id])?);
        u.donor = Some(key);
        u.skinned = Some((clip, t.to_bits()));
    } else if let Some(g) = &u.gpu {
        if u.skinned != Some((clip, t.to_bits())) {
            g.write_vertices(queue, &set.skin(clip, t)?.0)?;
            u.skinned = Some((clip, t.to_bits()));
        }
    }
    let g = u.gpu.as_ref().ok_or_else(|| crate::Error::Invalid("bound prison unit".into()))?;
    let b = bank(&actor_source_bank(g.source_bank(), &world)?)?;
    crate::map_standard::standard_directional_set_guards(&b, directional_count)?;
    g.write_root16(queue, &b)?;
    match ring.stage(&b) {
        Ok(off) => {
            u.staged = Some(off);
            Ok(Staged::Drawn)
        }
        Err(_) => Ok(Staged::RingFull),
    }
}
