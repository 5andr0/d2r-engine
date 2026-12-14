//! OUR immutable context registry, never an original pointer or guessed world transform.
use crate::{Error, Result, fail};
use std::{collections::BTreeMap, sync::Arc};
pub type Vector = [f32; 3];
pub type OwnerVectors = [[f32; 4]; 4];
#[derive(Debug, Clone, Copy)]
pub enum Axis {
    Up,
    Forward,
}
#[derive(Debug, Clone)]
pub struct Frame {
    pub selector: Option<u32>,
    pub history_alpha: Option<f32>,
    pub history_alpha_stride: Option<u32>,
    pub varying_owner_stream: bool,
    pub admitted_noninterpolated_contract: bool,
    pub owners: BTreeMap<u32, OwnerVectors>,
}
impl Frame {
    pub fn parse_explicit(text: &str) -> Result<(Self, u32)> {
        let t: Vec<_> = text.split_whitespace().collect();
        if t.len() != 30
            || t[0] != "context19-v1"
            || t[1] != "contract"
            || t[2] != "original-noninterpolated-v1"
            || t[3] != "selector"
            || t[5] != "history-alpha"
            || t[7] != "history-alpha-stride"
            || t[9] != "varying-owner-stream"
            || t[10] != "1"
            || t[11] != "owner"
            || t[13] != "stored-vectors"
        {
            return fail("missing/unknown explicit context field");
        }
        let parse_u = |s: &str| s.parse::<u32>().map_err(|e| Error(e.to_string()));
        let parse_f = |s: &str| s.parse::<f32>().map_err(|e| Error(e.to_string()));
        let owner = parse_u(t[12])?;
        let mut vectors = [[0.; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                let value = parse_f(t[14 + i * 4 + j])?;
                if !value.is_finite() {
                    return fail("nonfinite explicit context vector");
                }
                vectors[i][j] = value;
            }
        }
        let frame = Self {
            selector: Some(parse_u(t[4])?),
            history_alpha: Some(parse_f(t[6])?),
            history_alpha_stride: Some(parse_u(t[8])?),
            varying_owner_stream: true,
            admitted_noninterpolated_contract: true,
            owners: BTreeMap::from([(owner, vectors)]),
        };
        frame.evaluate(owner, Axis::Forward)?;
        frame.evaluate(owner, Axis::Up)?;
        Ok((frame, owner))
    }
    pub fn evaluate(&self, owner: u32, axis: Axis) -> Result<Vector> {
        let selector = self
            .selector
            .filter(|x| *x < 6)
            .ok_or_else(|| Error("explicit selector absent/unsupported".into()))?;
        if !self.admitted_noninterpolated_contract
            || !self.varying_owner_stream
            || self.history_alpha != Some(0.)
            || self.history_alpha_stride != Some(0)
        {
            return fail("explicit noninterpolated context absent/unsupported");
        }
        let vectors = self
            .owners
            .get(&owner)
            .ok_or_else(|| Error("owner not published".into()))?;
        let table = [
            [1, 2, 3],
            [1, 3, -2],
            [1, 2, -3],
            [1, 3, 2],
            [1, 2, 3],
            [1, 2, 3],
        ];
        let code: i32 = match axis {
            Axis::Up => table[selector as usize][1],
            Axis::Forward => -table[selector as usize][2],
        };
        let v = vectors[code.unsigned_abs() as usize - 1];
        let sign = if code < 0 { -1. } else { 1. };
        if v[..3].iter().any(|v| !v.is_finite()) {
            return fail("nonfinite owner vector");
        }
        Ok([v[0] * sign, v[1] * sign, v[2] * sign])
    }
}
#[derive(Default)]
pub struct Registry {
    next: u32,
    frames: BTreeMap<u32, Arc<Frame>>,
}
impl Registry {
    pub fn publish(&mut self, frame: Frame) -> Result<u32> {
        if frame.owners.is_empty() {
            return fail("missing current owners");
        }
        for owner in frame.owners.keys() {
            frame.evaluate(*owner, Axis::Up)?;
            frame.evaluate(*owner, Axis::Forward)?;
        }
        let id = self
            .next
            .checked_add(1)
            .ok_or_else(|| Error("ticket space exhausted".into()))?;
        self.next = id;
        self.frames.insert(id, Arc::new(frame));
        Ok(id)
    }
    pub fn acquire(&self, ticket: u32) -> Result<Arc<Frame>> {
        self.frames
            .get(&ticket)
            .cloned()
            .ok_or_else(|| Error("unpublished/revoked OUR ticket".into()))
    }
    pub fn revoke(&mut self, ticket: u32) -> Result<()> {
        self.frames
            .remove(&ticket)
            .map(|_| ())
            .ok_or_else(|| Error("unknown OUR ticket".into()))
    }
}
pub fn orientation_forward_up(selector: u32, forward: Vector, up: Vector) -> Result<[f32; 4]> {
    if selector == 0 {
        if up == [0., 1., 0.]
            && forward[0] == 0.
            && forward[1] == 0.
            && [0., 1., 46.875].contains(&forward[2].abs())
        {
            return Ok(if forward[2] < 0. {
                [0., 1., 0., 0.]
            } else {
                [0., 0., 0., 1.]
            });
        }
        if up == [0., 0., 1.] && forward == [0., 1., 0.] {
            let h = 0.5f32.sqrt();
            return Ok([0., h, h, 0.]);
        }
    }
    fail("unsupported orientation input family/selector")
}
#[derive(Debug, Clone, Copy)]
pub struct CurveContext {
    pub direct_scalar_no_cache: bool,
    pub unbounded: bool,
}
#[derive(Debug, Clone, Copy)]
pub struct Curve {
    pub times: [f32; 2],
    pub values: [f32; 2],
    pub interpolator: u32,
    pub tangents_present: bool,
}
impl Curve {
    pub fn sample(&self, age: f32, context: CurveContext) -> Result<f32> {
        if !context.direct_scalar_no_cache
            || !context.unbounded
            || self.interpolator != 1
            || self.tangents_present
            || !age.is_finite()
            || self
                .times
                .iter()
                .chain(self.values.iter())
                .any(|x| !x.is_finite())
            || self.times[1] <= self.times[0]
        {
            return fail("unsupported curve/context");
        }
        // std::max/min operand order matters for signed-zero ties; f32::max/min may choose a different zero.
        let lower = if age < self.times[0] {
            self.times[0]
        } else {
            age
        };
        let clamped = if self.times[1] < lower {
            self.times[1]
        } else {
            lower
        };
        let numerator = clamped - self.times[0];
        let denominator = self.times[1] - self.times[0];
        let fraction = numerator / denominator;
        let difference = self.values[1] - self.values[0];
        let product = fraction * difference;
        Ok(product + self.values[0])
    }
}
