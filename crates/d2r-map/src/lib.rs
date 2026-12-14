//! Source-preserving map input decoding and streaming ownership.
//!
//! Input decoding does not confer source authority, durable readiness, GPU
//! residency, or loaded world membership. Those are separate transitions.
pub mod asset_cache;
pub mod authority;
pub mod bank;
pub mod bank_geometry;
pub mod bank_material;
pub mod bank_scene;
pub mod cache;
/// parts B1.2b: world AABB of a raw20 draw (shadow casters, thin bank references).
pub mod caster_bounds;
pub mod encoded;
pub mod foliage;
pub mod generation;
pub mod bank_template;
pub mod setter_rows;
pub mod grass;
pub mod grass_height;
pub mod runtime_grass;
pub mod inputs;
pub mod instances;
pub mod lease;
pub mod placement;
pub mod map_vfx;
pub mod renderer_prep;
pub mod snapshot;
pub mod source_request;
pub mod source_material;
pub mod terrain;
pub mod environment;
pub mod vis_event;
pub mod water;
pub mod reflective_planes;
pub mod grunge;
pub mod clutter;
pub mod clutter_table;
pub mod riverbank_scene;
/// Pure producers of formerly captured viewer inputs.
pub mod captured_inputs;
/// terrain_packet: terrain-cache base packet from installed files + its prepared entry.
pub mod terrain_packet;

pub mod streaming;
mod streaming_authority;
pub mod streaming_runtime;

pub mod model_detail;
