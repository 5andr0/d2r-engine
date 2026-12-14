//! Retained conditional/171 arithmetic. Not a general world/DSP binding.
use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub enum Rounding {
    Unspecified,
    NearestEven,
    TowardNegative,
    TowardPositive,
    TowardZero,
}

/// Integer implementation: never reads/changes the caller's floating-point mode.
pub fn integer_float_bits(value: i32, mode: Rounding) -> Result<u32, Error> {
    let sign = (value as u32) >> 31;
    let magnitude = if sign != 0 {
        0u32.wrapping_sub(value as u32)
    } else {
        value as u32
    };
    if magnitude == 0 {
        return Ok(0);
    }
    let mut exponent = 31 - magnitude.leading_zeros();
    let mut significant;
    if exponent <= 23 {
        significant = magnitude << (23 - exponent)
    } else {
        let shift = exponent - 23;
        significant = magnitude >> shift;
        let remainder = magnitude & ((1 << shift) - 1);
        if remainder != 0 {
            let increment = match mode {
                Rounding::Unspecified => {
                    return Err(Error::Input(
                        "inexact conversion requires explicit rounding",
                    ))
                }
                Rounding::NearestEven => {
                    let half = 1 << (shift - 1);
                    remainder > half || (remainder == half && significant & 1 != 0)
                }
                Rounding::TowardNegative => sign != 0,
                Rounding::TowardPositive => sign == 0,
                Rounding::TowardZero => false,
            };
            if increment {
                significant += 1;
                if significant == 0x1000000 {
                    significant >>= 1;
                    exponent += 1;
                }
            }
        }
    }
    Ok((sign << 31) | ((exponent + 127) << 23) | (significant & 0x7fffff))
}
pub fn listener_plane(raw: [u32; 2]) -> [i32; 2] {
    let a = (raw[0] >> 11) as i32;
    let b = (raw[1] >> 11) as i32;
    [(a - b) >> 1, (a + b) >> 2]
}
fn half_truncate(bits: u32) -> Result<i32, Error> {
    let exponent = (bits >> 23) & 255;
    let sign = bits >> 31;
    if exponent == 255 {
        return Err(Error::Input("nonfinite emitter"));
    }
    if exponent <= 127 {
        return Ok(0);
    }
    if exponent > 159 {
        return Err(Error::Input("emitter conversion range"));
    }
    let significant = (0x800000 | (bits & 0x7fffff)) as u64;
    let magnitude = if exponent <= 151 {
        significant >> (151 - exponent)
    } else {
        significant << (exponent - 151)
    };
    if magnitude > if sign != 0 { 2147483648 } else { 2147483647 } {
        return Err(Error::Input("emitter conversion range"));
    }
    Ok(if sign != 0 {
        0u32.wrapping_sub(magnitude as u32)
    } else {
        magnitude as u32
    } as i32)
}
pub fn emitter_plane(world_xz_bits: [u32; 2]) -> Result<[i32; 2], Error> {
    let a = half_truncate(world_xz_bits[0])? as u32;
    let b = half_truncate(world_xz_bits[1])? as u32;
    Ok([
        a.wrapping_sub(b).wrapping_shl(4) as i32,
        a.wrapping_add(b).wrapping_shl(3) as i32,
    ])
}
pub fn relative(emitter: [i32; 2], listener: [i32; 2], mode: Rounding) -> Result<[f32; 3], Error> {
    Ok([
        f32::from_bits(integer_float_bits(
            emitter[0].wrapping_sub(listener[0]),
            mode,
        )?),
        f32::from_bits(integer_float_bits(
            emitter[1].wrapping_sub(listener[1]),
            mode,
        )?),
        0.0,
    ])
}
/// Only the explicitly supplied flat/no-offset host frame. Not a terrain or
/// current-map coordinate producer. New host rebase is exact-only after171.
pub fn flat_region_position(raw: [u32; 2], mode: Rounding) -> Result<[f32; 3], Error> {
    let mut result = [0.0; 3];
    for (i, dst) in [(0, 0), (1, 2)] {
        let hd = flat_source_hd(raw[i], mode)?;
        let region = hd as f64 - 10240.0;
        if (region as f32) as f64 != region {
            return Err(Error::Input("host rebase requires exact actor view"));
        }
        result[dst] = region as f32;
    }
    Ok(result)
}
/// Retained signed conversion then exact 2^-15 scaling. Flat/no offsets only;
/// this unrebased quantity is not interchangeable with a region matrix.
pub fn flat_source_hd(raw: u32, mode: Rounding) -> Result<f32, Error> {
    let bits = integer_float_bits(raw as i32, mode)?;
    Ok(f32::from_bits(if bits & 0x7fffffff == 0 {
        bits
    } else {
        bits - (15 << 23)
    }))
}
/// Profile inputs must be explicit; only the retained conditional branch is supported.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct Profile {
    pub layout_mode: u32,
    pub blend: f32,
    pub listener_offset: [f32; 3],
    pub minimum: f32,
    pub rolloff: f32,
    pub spread_degrees: f32,
    pub ieee_nearest_host: bool,
}
impl Profile {
    pub fn validate(&self) -> Result<(), Error> {
        if self.layout_mode != 2
            || self.blend != 1.0
            || self.listener_offset != [0.0, 280.0, 0.0]
            || self.rolloff != 8.0
            || !self.ieee_nearest_host
            || !self.minimum.is_finite()
            || self.minimum <= 0.0
            || !self.spread_degrees.is_finite()
            || !(0.0..=360.0).contains(&self.spread_degrees)
        {
            return Err(Error::Input("unsupported spatial profile; no defaults"));
        }
        Ok(())
    }
    pub fn matrix(&self, relative: [f32; 3], channels: usize) -> Result<[f32; 4], Error> {
        self.validate()?;
        if ![1, 2].contains(&channels) || !relative.iter().all(|v| v.is_finite()) {
            return Err(Error::Input("spatial channels/finite position"));
        }
        let [x, y, z] = relative;
        let dy = y - 280.0;
        let distance = (x * x + dy * dy + z * z).sqrt();
        if !distance.is_finite() || distance == 0.0 {
            return Err(Error::Input("unsupported zero/nonfinite direction"));
        }
        let attenuation = attenuation(distance, self.minimum, self.rolloff)?;
        Ok(mode2_matrix(
            [x / distance, (280.0 - y) / distance],
            self.spread_degrees,
            channels,
        )?
        .map(|v| v * attenuation))
    }
}
/// The original rejection factor: a 3D source farther than `REJECT_FACTOR` x its falloff class minimum is
/// rejected (SOURCE: the D2R AudioEmitter rejection predicate, `distance > 3.5 * minimum`; no other bound).
pub const REJECT_FACTOR: f32 = 3.5;
/// The original rejection distance of a falloff class minimum, in audio-plane pixels: [`REJECT_FACTOR`] x
/// `minimum`. soundsettings.json `maxaudibledistance` does not bound it (the
/// source predicate reads only the minimum; whether the audio backend uses `maxaudibledistance` is UNRESOLVED).
pub fn reject_distance(minimum: f32) -> f32 {
    minimum * REJECT_FACTOR
}
/// Separate original rejection predicate, not full source admission.
pub fn within_distance(relative: [f32; 3], minimum: f32) -> bool {
    let [x, y, z] = relative;
    let d = (x * x + y * y + z * z).sqrt();
    minimum.is_finite() && minimum > 0.0 && d.is_finite() && d <= reject_distance(minimum)
}
pub fn attenuation(distance: f32, minimum: f32, rolloff: f32) -> Result<f32, Error> {
    if !distance.is_finite()
        || distance < 0.0
        || !minimum.is_finite()
        || minimum <= 0.0
        || !rolloff.is_finite()
        || rolloff <= 0.0
    {
        return Err(Error::Input("falloff input"));
    }
    Ok(if distance <= minimum {
        1.0
    } else {
        minimum / (minimum + (distance - minimum) * rolloff)
    })
}
/// Full source-channel separation for known mode2 pair; no stereo downmix.
pub fn mode2_matrix(direction: [f32; 2], spread: f32, channels: usize) -> Result<[f32; 4], Error> {
    if ![1, 2].contains(&channels)
        || !spread.is_finite()
        || !(0.0..=360.0).contains(&spread)
        || !direction.iter().all(|v| v.is_finite())
        || direction[0] * direction[0] + direction[1] * direction[1] > 1.000002
    {
        return Err(Error::Input("unsupported mode2 direction"));
    }
    let virtual_channels = if channels == 1 && spread != 0.0 {
        2
    } else {
        channels
    };
    let radians = (spread * f32::from_bits(0x40490fdb)) / 180.0;
    let mut out = [0.0; 4];
    for i in 0..virtual_channels {
        let mut side = direction[0];
        if spread != 0.0 && virtual_channels != 1 {
            let angle = (((2.0 * i as f32 / (virtual_channels - 1) as f32) - 1.0) * -0.5) * radians;
            side = (angle as f64).cos() as f32 * direction[0]
                - (angle as f64).sin() as f32 * direction[1];
        }
        let root = (2.0 - side * side).sqrt();
        out[i * 2] = (root - side) * 0.5;
        out[i * 2 + 1] = (root + side) * 0.5;
    }
    if channels == 1 && virtual_channels == 2 {
        out[0] = (out[0] + out[2]) * 0.5;
        out[1] = (out[1] + out[3]) * 0.5;
        out[2] = 0.0;
        out[3] = 0.0;
    }
    if !out.iter().all(|v| v.is_finite()) {
        return Err(Error::Input("nonfinite matrix"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listener_is_not_emitter_truncation() {
        assert_eq!(listener_plane([69632, 65536]), [1, 16]);
        assert_eq!(
            emitter_plane([2.125f32.to_bits(), 2f32.to_bits()]).unwrap(),
            [0, 16]
        );
    }
    #[test]
    fn explicit_rounding_and_ranges() {
        assert!(integer_float_bits(16777217, Rounding::Unspecified).is_err());
        assert_eq!(
            f32::from_bits(integer_float_bits(16777217, Rounding::TowardPositive).unwrap()),
            16777218.0
        );
        assert_eq!(emitter_plane([(-2.5f32).to_bits(), 0]).unwrap(), [-16, -8]);
        assert!(emitter_plane([f32::INFINITY.to_bits(), 0]).is_err());
        assert!(emitter_plane([f32::MAX.to_bits(), 0]).is_err());
    }
    #[test]
    fn channel_separation_and_gating() {
        let m = mode2_matrix([0.0, 1.0], 60.0, 2).unwrap();
        assert_ne!(m[0], m[2]);
        assert_eq!(m[0], m[3]);
        assert!(within_distance([1575.0, 0.0, 0.0], 450.0));
        assert!(!within_distance([1575.125, 0.0, 0.0], 450.0));
    }
}
