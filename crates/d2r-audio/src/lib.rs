//! Offline Rust audio slice. Loading/decoding never starts a voice or opens a device.
//! Source-linked decode and explicit host matrix lifecycle; not original spatial DSP.
#[cfg(test)]
mod alloc_probe;
pub mod advanced; // The Advanced audio sliders, shared by the viewer and the client
pub mod catalog;
#[cfg(not(target_arch = "wasm32"))]
pub mod cache;
pub mod decode;
/// items: item drop / placement / cursor / use sounds from the item tables (shared resolver).
pub mod items;
#[cfg(not(target_arch = "wasm32"))]
pub mod mix;
// Level music selection, director, volume / pause seam.
#[cfg(not(target_arch = "wasm32"))]
pub mod music;
#[cfg(feature = "device")]
pub mod device;
pub mod notice;
pub mod prepare;
// Pure arithmetic; unit voices use it directly.
pub mod spatial;
pub mod stream;
pub mod tables;
#[cfg(all(feature = "steam-audio", not(target_arch = "wasm32")))]
pub mod steam;
// steam_mixer: Steam Audio cut 1 for the mix mixer (positioned voices only).
#[cfg(all(feature = "steam-audio", not(target_arch = "wasm32")))]
pub mod steam_mixer;
#[cfg(test)]
mod tests;
pub mod voice;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid or unsupported audio input: {0}")]
    Input(&'static str),
    #[error("encoded source SHA256 mismatch")]
    Hash,
    #[error("codec: {0}")]
    Codec(String),
}
