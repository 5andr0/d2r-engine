//! Native particle program runtime (899): executes the original D2R particle programs (CBEM
//! bytecode in `.particles` PKB 2.9.5 containers) with the semantics of the reference runtime run by
//! probe_b (WhiteoutFlakes/CornFlakes BSD-3 + D2R patches; live_particles flag set + 887b host).
//!
//! - `EffectProgram` (bind): immutable, `Arc`-shared per `.particles` file.
//! - `EffectInstance` (runtime): per placed instance state; `tick_frame(dt)` advances one host frame.
//! - `frame_json` / `FrameView`: per-frame renderer inputs (verification / packaging).
//!
//! Unknown behaviour fails closed (unported functions are refused at instance creation).
pub mod asset;
pub mod bind;
pub mod capture;
pub mod context;
pub mod funcs;
pub mod probe_host;
pub mod native_host;
pub mod libm;
pub mod lod;
pub mod model;
pub mod noise;
pub mod runtime;
pub mod scene_intersect;
mod scene_view;
pub mod set;
mod schema29;
pub mod simplex;
pub mod turbulence;
pub mod turbulence_native;
pub mod typed_integer_events;
pub mod vm;
#[cfg(test)]
mod snow_tests;

pub use bind::EffectProgram;
pub use runtime::{EffectInstance, InstanceConfig, SeedPolicy, SlotRule, UpdateContext, pvm_evolve_par_on};
pub use scene_intersect::{SceneCollider, SceneHit};
