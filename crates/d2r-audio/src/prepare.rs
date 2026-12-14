//! CPU preparation only. Numerical policy is explicit and never original DSP.
use crate::{
    decode::{Pcm, MAX_SAMPLES},
    Error,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PitchPolicy {
    ExactRateOnly,
    RetainedHostLinear,
}

#[derive(Debug)]
pub struct Clip {
    source: Arc<Pcm>,
    samples: Option<Arc<[f32]>>,
    pitch_percent: u32,
    policy: PitchPolicy,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retained_linear_fractional_negative_and_tail() {
        let p = Pcm::fixture(vec![0.125, -0.5, 0.25, -0.25, 0.5, 0.75, 0.0, -0.125]);
        let slow = Clip::prepare(p.clone(), 50, PitchPolicy::RetainedHostLinear).unwrap();
        assert_eq!(slow.frames(), 8);
        assert_eq!(slow.samples()[2], 0.1875);
        assert_eq!(slow.samples()[3], -0.375);
        assert_eq!(slow.samples()[15], -0.125);
        let fast = Clip::prepare(p, 200, PitchPolicy::RetainedHostLinear).unwrap();
        assert_eq!(fast.samples(), [0.125, -0.5, 0.5, 0.75]);
    }
    #[test]
    fn explicit_policy_and_bounds() {
        let p = Pcm::fixture(vec![1.0, -1.0]);
        assert!(Clip::prepare(p.clone(), 99, PitchPolicy::ExactRateOnly).is_err());
        assert!(Clip::prepare(p.clone(), 24, PitchPolicy::RetainedHostLinear).is_err());
        assert!(Clip::prepare(p.clone(), 401, PitchPolicy::RetainedHostLinear).is_err());
        assert_eq!(
            Clip::prepare(p, 25, PitchPolicy::RetainedHostLinear)
                .unwrap()
                .samples(),
            [1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0]
        );
    }
    #[test]
    fn full_original_retained_with_prepared_output() {
        let p = Pcm::fixture(vec![0.5, -0.5, 0.25, -0.25]);
        let weak = Arc::downgrade(&p);
        let c = Clip::prepare(p, 200, PitchPolicy::RetainedHostLinear).unwrap();
        assert_eq!(c.source().frames(), 2);
        assert_eq!(c.frames(), 1);
        assert!(weak.upgrade().is_some());
        drop(c);
        assert!(weak.upgrade().is_none());
    }
}
impl Clip {
    pub fn prepare(
        source: Arc<Pcm>,
        pitch_percent: u32,
        policy: PitchPolicy,
    ) -> Result<Arc<Self>, Error> {
        if !(25..=400).contains(&pitch_percent) {
            return Err(Error::Input("bounded source pitch25..400"));
        }
        let samples = match policy {
            PitchPolicy::ExactRateOnly => {
                if pitch_percent != 100 {
                    return Err(Error::Input("nonunity pitch requires explicit policy"));
                }
                None
            }
            PitchPolicy::RetainedHostLinear => {
                let ratio = f64::from(pitch_percent) / 100.0;
                let frames = (source.frames() as f64 / ratio).ceil() as usize;
                if frames > MAX_SAMPLES / source.channels() {
                    return Err(Error::Input("prepared PCM bound"));
                }
                let mut out = vec![0.0; frames * source.channels()];
                for i in 0..frames {
                    let at = i as f64 * ratio;
                    let a = (at as usize).min(source.frames() - 1);
                    let b = (a + 1).min(source.frames() - 1);
                    let f = (at - a as f64) as f32;
                    for c in 0..source.channels() {
                        let x = source.samples()[a * source.channels() + c];
                        let y = source.samples()[b * source.channels() + c];
                        out[i * source.channels() + c] = x + (y - x) * f;
                    }
                }
                Some(out.into())
            }
        };
        Ok(Arc::new(Self {
            source,
            samples,
            pitch_percent,
            policy,
        }))
    }
    pub fn source(&self) -> &Arc<Pcm> {
        &self.source
    }
    pub fn samples(&self) -> &[f32] {
        self.samples
            .as_deref()
            .unwrap_or_else(|| self.source.samples())
    }
    pub fn frames(&self) -> usize {
        self.samples().len() / self.source.channels()
    }
    pub fn channels(&self) -> usize {
        self.source.channels()
    }
    pub fn rate(&self) -> u32 {
        self.source.rate()
    }
    pub fn pitch_percent(&self) -> u32 {
        self.pitch_percent
    }
    pub fn policy(&self) -> PitchPolicy {
        self.policy
    }
}
