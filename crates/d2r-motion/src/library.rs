//! Compatibility initialization from previously sampled original skin palettes.
//! These uniform samples are the accepted prototype, NOT original spline timing.
use crate::{
    AffinePose, BlendedPose, Joint, Matrix, MotionRig, Phase, Result,
    cache::{CacheLocation, digest},
    clocks::{FADE_SECONDS, smooth},
    pose::{inverse, matrix},
    require,
};
use glam::{Mat3, Mat4, Quat, Vec3};
use std::collections::{BTreeMap, BTreeSet};
pub const PAIRS: [(&str, &str); 6] = [
    ("hth_run", "hth_attack1"),
    ("hth_run", "hth_cast"),
    ("1hs_run", "1hs_attack1"),
    ("2hs_run", "2hs_attack1"),
    ("1hs_run", "1hs_cast"),
    ("stf_run", "stf_cast"),
];
const REVISION: &str = "motion192-accepted173-full-stretch-binary127-v1";
#[derive(Clone, Debug)]
pub struct SampledClip {
    pub frames: u32,
    pub fps: f32,
    pub duration: f32,
    pub skin: Vec<Matrix>,
}
#[derive(Clone, Debug)]
pub struct SourceInputs {
    pub joints: Vec<Joint>,
    pub clips: BTreeMap<String, SampledClip>,
}
#[derive(Clone, Debug)]
struct Clip {
    frames: u32,
    fps: f32,
    duration: f32,
    local: Vec<AffinePose>,
}
impl Clip {
    fn at(&self, clock: f64, bone: usize, looped: bool) -> AffinePose {
        let age = if looped {
            clock.max(0.) % self.duration as f64
        } else {
            clock.clamp(0., self.duration as f64)
        };
        let f = (age as f32) * self.fps;
        let a = (f as usize).min(self.frames as usize - 1);
        let b = (a + 1).min(self.frames as usize - 1);
        self.local[a * 181 + bone].mix(&self.local[b * 181 + bone], (f - a as f32).clamp(0., 1.))
    }
}
pub struct Library {
    rig: MotionRig,
    clips: BTreeMap<String, Clip>,
    pub source_hash: [u8; 32],
    pub cache_reused: bool,
}
fn u32_bytes(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn f32_bytes(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn string_bytes(out: &mut Vec<u8>, v: &str) {
    u32_bytes(out, v.len() as u32);
    out.extend_from_slice(v.as_bytes());
}
fn source_identity(input: &SourceInputs) -> Result<[u8; 32]> {
    let expected: BTreeSet<&str> = PAIRS.iter().flat_map(|(a, b)| [*a, *b]).collect();
    require(
        input.clips.len() == expected.len(),
        "exactly ten checked source clips required",
    )?;
    let mut bytes = Vec::new();
    string_bytes(&mut bytes, REVISION);
    for j in &input.joints {
        bytes.extend_from_slice(&j.parent.to_le_bytes());
        for v in j.inverse_bind {
            f32_bytes(&mut bytes, v);
        }
    }
    for (name, c) in &input.clips {
        require(expected.contains(name.as_str()), "unsupported source clip")?;
        require(
            c.frames >= 2
                && c.frames <= 18000
                && c.fps.is_finite()
                && c.fps > 0.
                && c.duration.is_finite()
                && c.duration > 0.,
            "invalid source clip metadata",
        )?;
        require(
            c.skin.len() == c.frames as usize * 181,
            "source skin palette size mismatch",
        )?;
        require(
            (c.frames - 1) as f64 / c.fps as f64 + 1e-5 >= c.duration as f64,
            "source samples do not cover duration",
        )?;
        string_bytes(&mut bytes, name);
        u32_bytes(&mut bytes, c.frames);
        f32_bytes(&mut bytes, c.fps);
        f32_bytes(&mut bytes, c.duration);
        for m in &c.skin {
            matrix(m)?;
            for v in m {
                f32_bytes(&mut bytes, *v);
            }
        }
    }
    Ok(digest(&bytes))
}
impl Library {
    pub fn initialize(input: &SourceInputs, cache: Option<&CacheLocation>) -> Result<Self> {
        let rig = MotionRig::sorceress(input.joints.clone())?;
        let source_hash = source_identity(input)?;
        if let Some(cache) = cache {
            if let Some(payload) = cache.read(&source_hash)? {
                if let Ok(clips) = decode(&payload, input) {
                    return Ok(Self {
                        rig,
                        clips,
                        source_hash,
                        cache_reused: true,
                    });
                }
            }
        }
        let mut clips = BTreeMap::new();
        let binds: Vec<Mat4> = input
            .joints
            .iter()
            .map(|j| inverse(matrix(&j.inverse_bind)?))
            .collect::<Result<_>>()?;
        for (name, source) in &input.clips {
            let mut local = Vec::with_capacity(source.skin.len());
            for frame in 0..source.frames as usize {
                let world: Vec<Mat4> = (0..181)
                    .map(|b| Ok(matrix(&source.skin[frame * 181 + b])? * binds[b]))
                    .collect::<Result<_>>()?;
                for (b, joint) in input.joints.iter().enumerate() {
                    let local_matrix = if joint.parent < 0 {
                        world[b]
                    } else {
                        inverse(world[joint.parent as usize])? * world[b]
                    };
                    local.push(AffinePose::from_row_matrix(&local_matrix.to_cols_array())?);
                }
            }
            clips.insert(
                name.clone(),
                Clip {
                    frames: source.frames,
                    fps: source.fps,
                    duration: source.duration,
                    local,
                },
            );
        }
        let result = Self {
            rig,
            clips,
            source_hash,
            cache_reused: false,
        };
        if let Some(cache) = cache {
            cache.write(&source_hash, &result.encode())?;
        }
        Ok(result)
    }
    pub fn rig(&self) -> &MotionRig {
        &self.rig
    }
    pub fn action_duration(&self, pair: usize) -> Result<f64> {
        require(pair < 6, "unknown source pair")?;
        Ok(self.clips[PAIRS[pair].1].duration as f64)
    }
    pub fn sample(&self, pair: usize, phase: Phase) -> Result<BlendedPose> {
        require(pair < 6, "unknown source pair")?;
        require(
            phase.locomotion_seconds.is_finite()
                && phase.locomotion_seconds >= 0.
                && phase.action_seconds.is_finite()
                && phase.action_seconds >= 0.,
            "invalid sample phase",
        )?;
        let (run, action) = PAIRS[pair];
        let run: Vec<_> = (0..181)
            .map(|b| self.clips[run].at(phase.locomotion_seconds, b, true))
            .collect();
        let action: Vec<_> = (0..181)
            .map(|b| self.clips[action].at(phase.action_seconds, b, false))
            .collect();
        self.rig.blend(&run, &action, phase.upper_weight)
    }
    /// Absolute-time baseline; live changing rates should use ActorClocks instead.
    pub fn sample_fixed(
        &self,
        pair: usize,
        time: f64,
        action_start: f64,
        run_rate: f64,
        action_rate: f64,
    ) -> Result<BlendedPose> {
        require(
            time.is_finite()
                && time >= 0.
                && action_start.is_finite()
                && run_rate.is_finite()
                && run_rate > 0.
                && action_rate.is_finite()
                && action_rate > 0.,
            "invalid fixed sample parameters",
        )?;
        let age = time - action_start;
        let duration = self.action_duration(pair)? / action_rate;
        let upper_weight = if age < duration {
            smooth(age / FADE_SECONDS)
        } else {
            1. - smooth((age - duration) / FADE_SECONDS)
        };
        self.sample(
            pair,
            Phase {
                locomotion_seconds: time * run_rate,
                action_seconds: age.max(0.) * action_rate,
                upper_weight,
            },
        )
    }
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        u32_bytes(&mut out, self.clips.len() as u32);
        for (name, c) in &self.clips {
            string_bytes(&mut out, name);
            u32_bytes(&mut out, c.frames);
            f32_bytes(&mut out, c.fps);
            f32_bytes(&mut out, c.duration);
            for p in &c.local {
                for v in p.stretch.to_cols_array() {
                    f32_bytes(&mut out, v);
                }
                for v in p.translation.to_array() {
                    f32_bytes(&mut out, v);
                }
                for v in p.rotation.to_array() {
                    f32_bytes(&mut out, v);
                }
            }
        }
        out
    }
}
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        require(
            n <= self.bytes.len().saturating_sub(self.at),
            "truncated motion input",
        )?;
        let v = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(v)
    }
    pub(crate) fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub(crate) fn float(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub(crate) fn string(&mut self) -> Result<String> {
        let n = self.u32()? as usize;
        require(n <= 32768, "oversized string")?;
        String::from_utf8(self.take(n)?.to_vec())
            .map_err(|_| crate::Error::Invalid("invalid UTF8".into()))
    }
}
fn decode(bytes: &[u8], input: &SourceInputs) -> Result<BTreeMap<String, Clip>> {
    let mut r = Reader::new(bytes);
    require(
        r.u32()? as usize == input.clips.len(),
        "cache count differs",
    )?;
    let mut clips = BTreeMap::new();
    for _ in 0..input.clips.len() {
        let name = r.string()?;
        let original = input
            .clips
            .get(&name)
            .ok_or_else(|| crate::Error::Invalid("unexpected cached clip".into()))?;
        let frames = r.u32()?;
        let fps = r.float()?;
        let duration = r.float()?;
        require(
            frames == original.frames && fps == original.fps && duration == original.duration,
            "cache source metadata differs",
        )?;
        let mut local = Vec::with_capacity(frames as usize * 181);
        for _ in 0..frames as usize * 181 {
            let mut v = [0.; 16];
            for x in &mut v {
                *x = r.float()?;
            }
            require(v.iter().all(|x| x.is_finite()), "nonfinite cached pose")?;
            let rotation = Quat::from_array(v[12..16].try_into().unwrap());
            require(
                (rotation.length() - 1.).abs() < 0.001,
                "invalid cached quaternion",
            )?;
            local.push(AffinePose {
                stretch: Mat3::from_cols_array(v[..9].try_into().unwrap()),
                translation: Vec3::from_array(v[9..12].try_into().unwrap()),
                rotation,
            });
        }
        require(
            clips
                .insert(
                    name,
                    Clip {
                        frames,
                        fps,
                        duration,
                        local,
                    },
                )
                .is_none(),
            "duplicate cache clip",
        )?;
    }
    require(r.at == bytes.len(), "cache trailing bytes")?;
    Ok(clips)
}
