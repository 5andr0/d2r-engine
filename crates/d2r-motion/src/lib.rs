//! Accepted custom RUN/action mixing. Original curve decoding belongs to d2r-animation.
//! Every public matrix is a row-vector affine [f32;16], matching the source boundary.
pub mod cache;
mod clocks;
mod library;
mod original;
mod pose;

pub use clocks::{ActorClocks, Phase};
pub use library::{Library, PAIRS, SampledClip, SourceInputs};
pub use original::OriginalMotion;
pub use pose::{AffinePose, BlendedPose, Joint, Matrix, MotionRig, attachment_from_skin};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("motion: {0}")]
    Invalid(String),
    #[error("motion IO: {0}")]
    Io(#[from] std::io::Error),
}
pub type Result<T> = std::result::Result<T, Error>;
pub(crate) fn require(value: bool, message: &str) -> Result<()> {
    if value {
        Ok(())
    } else {
        Err(Error::Invalid(message.into()))
    }
}
