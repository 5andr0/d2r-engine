//! Explicit scene membership over an authenticated Grid26 resource template.
//! This is CPU data validation, never evidence that a waypoint exists or is absent
//! in a World. The renderer must retain its private current scene/frame owner.
use crate::{ShaderError, water_mixed::SourceWitness};
use std::sync::Arc;

pub const REVISION: &str = "grid26-source-template-explicit-scene-membership-v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridEmitterSelection {
    RetainedWaypointPairAndUnit,
    UnitOnlyNoWaypointObject,
}

/// No Deserialize/default or current-scene permit. Retains the SAME source owner;
/// the old controlled fixture remains waypoint-enabled source provenance.
pub struct SelectedSource {
    source: Arc<SourceWitness>,
    selection: GridEmitterSelection,
}
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("Grid26 scene membership: {s}"))
}
impl SelectedSource {
    pub fn seal(
        source: Arc<SourceWitness>,
        selection: GridEmitterSelection,
    ) -> Result<Self, ShaderError> {
        let f = source.controlled_frame();
        let n = source.source_frame_index(f.seconds_bits)?;
        if source.point_world_records(n)?.len() != 96 || source.unit_world_record().len() != 64 {
            return Err(bad("authenticated retained pair and unit template"));
        }
        Ok(Self { source, selection })
    }
    pub fn source(&self) -> &Arc<SourceWitness> {
        &self.source
    }
    pub fn selection(&self) -> GridEmitterSelection {
        self.selection
    }
    pub fn point_world_records(&self, frame: usize) -> Result<&[u8], ShaderError> {
        let original = self.source.point_world_records(frame)?;
        Ok(match self.selection {
            GridEmitterSelection::RetainedWaypointPairAndUnit => original,
            GridEmitterSelection::UnitOnlyNoWaypointObject => &original[..0],
        })
    }
    pub fn unit_world_record(&self) -> &[u8] {
        self.source.unit_world_record()
    }
    /// One-cell packing algebra under the named HOST-f32 transport policy.
    /// `view` is the controlled camera view BEFORE the source diag(1,1,-1,1).
    /// The packed resource stays allocated at 160 B, not at the 64 B constructor size.
    pub fn expected_packed(
        &self,
        seconds_bits: u32,
        view: &[f32; 16],
    ) -> Result<[Vec<u8>; 3], ShaderError> {
        let f = self.source.controlled_frame();
        if seconds_bits != f.seconds_bits || view.map(f32::to_bits) != f.view_row_major_f32_bits {
            return Err(bad("same authenticated controlled frame/view required"));
        }
        let frame = self.source.source_frame_index(seconds_bits)?;
        pack(
            self.point_world_records(frame)?,
            self.unit_world_record(),
            view,
        )
    }
    pub fn validate_packed(
        &self,
        seconds_bits: u32,
        view: &[f32; 16],
        actual: [&[u8]; 3],
    ) -> Result<(), ShaderError> {
        for (a, e) in actual
            .into_iter()
            .zip(self.expected_packed(seconds_bits, view)?)
        {
            if a != e {
                return Err(bad(
                    "actual selected4/1024/160 source-packed payloads required",
                ));
            }
        }
        Ok(())
    }
}

fn pack(points: &[u8], unit: &[u8], view: &[f32; 16]) -> Result<[Vec<u8>; 3], ShaderError> {
    if points.len() % 48 != 0 || points.len() > 96 || unit.len() != 64 {
        return Err(bad("whole original point48/unit64 records"));
    }
    let mut diag = [0.; 16];
    for i in 0..4 {
        diag[i * 4 + i] = if i == 2 { -1. } else { 1. };
    }
    let mut vr = [0.; 16];
    for row in 0..4 {
        for col in 0..4 {
            for k in 0..4 {
                vr[row * 4 + col] += view[row * 4 + k] * diag[k * 4 + col];
            }
        }
    }
    let transform = |data: &mut [u8], at: usize| -> Result<(), ShaderError> {
        let read =
            |c: usize| f32::from_le_bytes(data[at + c * 4..at + c * 4 + 4].try_into().unwrap());
        let v = [read(0), read(1), read(2), 1.];
        let p: [f32; 4] = std::array::from_fn(|c| {
            ((v[0] * vr[c] + v[1] * vr[4 + c]) + v[2] * vr[8 + c]) + v[3] * vr[12 + c]
        });
        if p.iter().any(|v| !v.is_finite()) || p[3] == 0. {
            return Err(bad("finite HOST-f32 homogeneous source position"));
        }
        for c in 0..3 {
            data[at + c * 4..at + c * 4 + 4]
                .copy_from_slice(&(p[c] / p[3]).to_bits().to_le_bytes());
        }
        Ok(())
    };
    let n = points.len() / 48;
    let mut data = vec![0; 160];
    data[..points.len()].copy_from_slice(points);
    let mut indices = vec![0; 1024];
    for i in 0..n {
        transform(&mut data, i * 48)?;
        indices[i * 4..i * 4 + 4].copy_from_slice(&((i * 3) as u32).to_le_bytes());
    }
    let at = n * 48;
    data[at..at + 64].copy_from_slice(unit);
    transform(&mut data, at)?;
    transform(&mut data, at + 32)?;
    indices[n * 4..n * 4 + 4].copy_from_slice(&((n * 3) as u32).to_le_bytes());
    let count = ((n as u32) << 6) | (1 << 24);
    Ok([count.to_le_bytes().to_vec(), indices, data])
}

#[cfg(test)]
#[path = "light_grid_selection_tests.rs"]
mod tests;
