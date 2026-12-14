//! Original-curve consumer. Decoding/evaluation belongs exclusively to animation/assets.
use crate::{BlendedPose, Error, Joint, MotionRig, PAIRS, Phase, Result, require};
use d2r_animation::{Animation, Skeleton, sample_locals};
use std::collections::{BTreeMap, BTreeSet};

/// Construct once from original decoded source; sample both independent clocks per frame.
/// No combined game animation is baked, and no external program is started.
pub struct OriginalMotion {
    skeleton: Skeleton,
    clips: BTreeMap<String, Animation>,
    rig: MotionRig,
}
impl OriginalMotion {
    pub fn initialize(skeleton: Skeleton, clips: BTreeMap<String, Animation>) -> Result<Self> {
        let rig = MotionRig::sorceress(
            skeleton
                .bones
                .iter()
                .map(|bone| Joint {
                    parent: bone.parent,
                    inverse_bind: bone.inverse,
                })
                .collect(),
        )?;
        let expected: BTreeSet<_> = PAIRS.iter().flat_map(|(a, b)| [*a, *b]).collect();
        require(
            clips.len() == expected.len(),
            "exactly ten original source clips required",
        )?;
        for (name, clip) in &clips {
            require(
                expected.contains(name.as_str()) && clip.name == *name,
                "original clip key/name differs from checked profile",
            )?;
            require(
                clip.duration.is_finite() && clip.duration > 0.,
                "invalid original clip duration",
            )?;
            // Eagerly validate source bindings rather than silently failing on first action.
            for time in [0., clip.duration] {
                let locals = sample_locals(&skeleton, clip, time).map_err(animation_error)?;
                rig.blend_local_matrices(&locals, &locals, 0.)?;
            }
        }
        Ok(Self {
            skeleton,
            clips,
            rig,
        })
    }
    pub fn rig(&self) -> &MotionRig {
        &self.rig
    }
    pub fn action_duration(&self, pair: usize) -> Result<f64> {
        require(pair < PAIRS.len(), "unknown original source pair")?;
        Ok(self.clips[PAIRS[pair].1].duration as f64)
    }
    pub fn sample(&self, pair: usize, phase: Phase) -> Result<BlendedPose> {
        require(pair < PAIRS.len(), "unknown original source pair")?;
        require(
            phase.locomotion_seconds.is_finite()
                && phase.locomotion_seconds >= 0.
                && phase.action_seconds.is_finite()
                && phase.action_seconds >= 0.,
            "invalid original sample phase",
        )?;
        let (run, action) = PAIRS[pair];
        // Looping is explicitly this approved prototype's locomotion policy.
        let run_time = (phase.locomotion_seconds % self.clips[run].duration as f64) as f32;
        let action_time = phase.action_seconds.min(self.clips[action].duration as f64) as f32;
        let run_local =
            sample_locals(&self.skeleton, &self.clips[run], run_time).map_err(animation_error)?;
        let action_local = sample_locals(&self.skeleton, &self.clips[action], action_time)
            .map_err(animation_error)?;
        self.rig
            .blend_local_matrices(&run_local, &action_local, phase.upper_weight)
    }
}
fn animation_error(error: d2r_animation::Error) -> Error {
    Error::Invalid(format!("original animation: {error}"))
}
