//! vrphase3 1212: the VR session layer of the engine (VR plan phase 3).
//!
//! - [`math`]: poses, the per-eye view and the asymmetric reverse-Z projection of an OpenXR field of view, and the
//!   [`math::Anchor`] that maps the tracking space onto the game world (the first-person eye of the hero);
//! - [`input`]: one frame of headset input ([`input::XrInputFrame`]): the two eye views, the head, both controllers
//!   (grip and aim poses, the Touch buttons and capacitive surfaces) in tracking space;
//! - [`pacing`]: the runtime frame clock (72 to 120 Hz) and the frame-cost statistics against it;
//! - [`replay`]: the recorded or AUTHORED input stream as JSON, the [`replay::Recorder`] and the headless
//!   [`replay::ReplayRuntime`] (a simulated runtime clock, no headset), so CPU tests and GPU frame dumps run offline;
//! - [`runtime`]: the frame-loop interface both runtimes share;
//! - `openxr_session` (feature `openxr_session`, Windows): the live OpenXR session on the renderer's D3D12 device.
//!
//! Nothing here renders; the engine's front end renders each eye with the view and projection given here.

pub mod input;
pub mod math;
pub mod pacing;
pub mod replay;
pub mod runtime;
#[cfg(all(windows, feature = "openxr"))]
pub mod openxr_session;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("xr: {0}")]
    Invalid(String),
    #[error("xr io {0}: {1}")]
    Io(String, std::io::Error),
    #[error("xr json: {0}")]
    Json(#[from] serde_json::Error),
    /// No OpenXR runtime, loader, headset or D3D12 support: the reason, for the log.
    #[error("xr unavailable: {0}")]
    Unavailable(String),
}
pub type Result<T> = std::result::Result<T, Error>;
