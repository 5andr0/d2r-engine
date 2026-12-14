//! world (monster): actor sets of the world frame.
//!
//! The hook points where `Scene::frame` (d2r-es viewer) handles the engine's monster renderer today, as one trait,
//! so the scene core can move into this crate with product-specific sets (camp objects, avatars, missiles,
//! bestiary previews) attached from their host instead of written into the core. The order is the viewer's:
//!
//! 1. [`WorldActors::begin`]: before the stage, with the frame camera (cows: `set_view` + `post`,
//!    so the pose jobs run on the pool while the rest stages);
//! 2. [`WorldActors::stage`]: after the Hydra heads, with the Standard pipeline, the unit bank, the bound
//!    Standard and terrain windows (unit-light donors) and the precise owner + root for hair / fur;
//! 3. [`WorldActors::record_props`]: inside the Standard props pass, after the DiabPrison bone prisons;
//! 4. [`WorldActors::encode_weighted`]: the weighted OIT pass 0x2 after the player's hair resolve.
//!
//! The trait only names existing calls; the behaviour of every implementor is its own (no pass changes).

use crate::map_actor::TerrainWindows;
use crate::map_cows::Cows;
use crate::map_standard::{StandardPipeline, StandardWindow};
use crate::map_viewer::M4;
use crate::precise_stage::PreciseOwner;
use std::collections::BTreeMap;
use std::path::Path;

/// Inputs of the stage site (the arguments `Cows::stage` takes).
pub struct StageInputs<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub pipeline: &'a StandardPipeline,
    /// The unit bank of a model's constant block (viewer: `env.bank_unit(b, f, STANDARD_UNIT_LIGHT)`).
    pub bank: &'a dyn Fn(&[u8]) -> crate::Result<Vec<u8>>,
    pub windows: &'a BTreeMap<String, StandardWindow>,
    pub terrain: &'a TerrainWindows,
    /// Precise owner and game root for hair / fur programs (None: no hair).
    pub hair: Option<(&'a PreciseOwner, &'a Path)>,
}

/// Targets of the weighted OIT site (the arguments `Cows::encode_fur_weighted` takes besides the encoder).
pub struct WeightedTargets<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub hdr: &'a wgpu::Texture,
    pub hdr_view: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    pub ao: Option<&'a wgpu::TextureView>,
}

/// One actor set of the world frame (see the module order).
pub trait WorldActors {
    /// Refusal and timing name of the set.
    fn name(&self) -> &'static str;
    fn begin(&mut self, view: &M4, projection: &M4);
    fn stage(&mut self, s: &StageInputs<'_>);
    fn record_props(&self, pass: &mut wgpu::RenderPass<'_>);
    /// Weighted draws recorded (0: none this frame).
    fn encode_weighted(&mut self, encoder: &mut wgpu::CommandEncoder, t: &WeightedTargets<'_>) -> Result<usize, String>;
}

/// The engine's monster renderer at the four sites, exactly the calls `Scene::frame` makes today.
impl WorldActors for Cows {
    fn name(&self) -> &'static str {
        "monster"
    }
    fn begin(&mut self, view: &M4, projection: &M4) {
        self.set_view(view, projection);
        self.post();
    }
    fn stage(&mut self, s: &StageInputs<'_>) {
        Cows::stage(self, s.device, s.queue, s.pipeline, s.bank, s.windows, s.terrain, s.hair);
    }
    fn record_props(&self, pass: &mut wgpu::RenderPass<'_>) {
        Cows::record(self, pass);
    }
    fn encode_weighted(&mut self, encoder: &mut wgpu::CommandEncoder, t: &WeightedTargets<'_>) -> Result<usize, String> {
        self.encode_fur_weighted(t.device, t.queue, encoder, t.hdr, t.hdr_view, t.depth, t.ao).map_err(|e| e.to_string())
    }
}
