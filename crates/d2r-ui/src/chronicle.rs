//! Chronicle browser and the realm's confirmed collection state.
mod browser;
pub mod catalog;
mod dates;
pub mod model;
mod rewards;
mod tooltip;

pub use browser::ChroniclePanel;
#[cfg(test)]
#[path = "chronicle/draw_frames.rs"]
mod draw;
#[cfg(test)]
mod screenshot;
#[cfg(all(test, feature = "gpu"))]
#[path = "chronicle/gpu_regression.rs"]
mod gpu;

#[cfg(test)]
mod atlas_tests;
