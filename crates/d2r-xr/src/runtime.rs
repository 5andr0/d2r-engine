//! The frame loop both runtimes share (the live OpenXR session and the headless replay).

use crate::Result;
use crate::input::XrInputFrame;
use crate::pacing::FrameTiming;

/// The start of one frame: its timing and the input predicted for its display time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameStart {
    pub timing: FrameTiming,
    pub input: XrInputFrame,
}

/// A VR runtime: begin a frame, render both eyes with its input, end it.
pub trait XrRuntime {
    /// The runtime and the system, for the log.
    fn name(&self) -> String;
    /// The display refresh rate.
    fn rate_hz(&self) -> f32;
    /// The size of one eye image in pixels (both eyes render at this size).
    fn eye_extent(&self) -> [u32; 2];
    /// Waits for and begins the next frame (live: `xrWaitFrame` and `xrBeginFrame`; replay: the simulated clock).
    /// None: the session ended (the user quit, the stream ran out).
    fn begin_frame(&mut self) -> Result<Option<FrameStart>>;
    /// Ends the frame begun last; `cost_ns` is its measured cost (both eyes, the replay paces with it).
    fn end_frame(&mut self, cost_ns: i64) -> Result<()>;
}
