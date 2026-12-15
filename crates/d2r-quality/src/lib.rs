//! quality: the original graphics quality rows and the resources they select (pure CPU).
//!
//! Each rule is a port of the original client's static behaviour. The wiki page
//! "Technical/Options quality tiers" has the description. Status words as in the wiki: STATIC (read in the original
//! code), DATA (read in an installed file), HYPOTHESIS, UNRESOLVED.
//!
//! - [`settings`]: menu words -> stored values -> engine values, `Settings.json` keys and `D2R_*` variables.
//! - [`texture`]: the Texture Quality top-mip skip at load and its path predicate.
//! - [`lod`]: the installed model LOD table `data/hd/model_lod_desc.bin` and the model path resolver.
//! - [`terrain`]: the Environment Detail `terrainData*` block and the foliage alpha-threshold scale.
//! - [`transparency`]: the Transparency Quality resolution levels of the transparent particle passes.
//! - [`vfx`]: the Vfx Quality particle budget and the LOD bias it gives the authored effects.
//! - [`vfx_lighting`]: the VFX Lighting Quality per-class particle light admission budgets.
//!
//! Nothing here reads a file by itself: callers pass bytes read from the installed game. With no setting given,
//! every function returns the top-tier result, which is what the viewer loads today.
pub mod lod;
pub mod settings;
pub mod terrain;
pub mod texture;
pub mod transparency;
pub mod vfx;
pub mod vfx_lighting;

pub use settings::{QualitySettings, Row};
