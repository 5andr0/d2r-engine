//! VR hands, fingers and arms on the installed hero rigs (phases 1 and 2 of the VR plan).
//!
//! Pure CPU, no OpenXR dependency. The OpenXR session, the controllers and the stereo frame loop (phases 3 and 4)
//! consume this crate later; d2r-client and d2r-es both reach it through the engine.
//!
//! Matrices: the installed rigs use row-vector matrices (`d2r_animation::Matrix`, translation in 12..15,
//! `world = local x parent_world`). `glam::Mat4::from_cols_array` of such an array is the column-vector form of the
//! same transform (`world = parent_world * local`), which this crate uses internally.

pub mod census;
pub mod data;
pub mod first_person; // vrphase3 1212: head joint, hidden head, eye point, controller grip target
pub mod hand;
pub mod ik;
pub mod layer;
pub mod rig;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
}
pub type Result<T> = std::result::Result<T, Error>;
pub(crate) fn need(ok: bool, message: impl FnOnce() -> String) -> Result<()> {
    if ok { Ok(()) } else { Err(Error::Invalid(message())) }
}
