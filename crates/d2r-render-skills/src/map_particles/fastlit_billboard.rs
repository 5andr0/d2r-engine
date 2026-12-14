//! FastLit normal/tangent output for original axis-aligned and view-position billboards.

use super::{ExportCamera, ParticleFrame, ParticleRecord, floats, inverse, norm, record_mode, u32_at};
use crate::{Result, need};
use d2r_particles::normal_bend::{CORNERS, Corner, MAX_FACTOR};

pub(crate) const VIEWPOS_NORMALS: &str = "source-fastlit-viewpos1.d12";
pub(crate) const VIEWPOS_NORMALS_MAGIC: &[u8; 8] = b"D2LVP101";
pub(crate) const AXIAL_NORMALS: &str = "source-fastlit-axis2.d12";
pub(crate) const AXIAL_NORMALS_MAGIC: &[u8; 8] = b"D2LAX201";

// The source mode-2 writer uses normalized Axis0 for up and the particle-to-eye
// vector for the base normal. The plane's geometric normal can differ when Axis0 tilts.
fn bend_vectors(right: [f32; 3], up: [f32; 3], to_eye: [f32; 3], factor: f32) -> [Corner; 4] {
    let bend = factor.min(MAX_FACTOR);
    let base = 1.0 - bend;
    let k = 1.0 / (2.0 * bend * bend + base * base).sqrt();
    CORNERS.map(|(u, v)| {
        let normal = std::array::from_fn(|i| k * (base * to_eye[i] + bend * (u * right[i] + v * up[i])));
        let tangent: [f32; 3] = std::array::from_fn(|i| k * (base * right[i] - bend * (u * v * up[i] + u * to_eye[i])));
        Corner { normal, tangent: [tangent[0], tangent[1], tangent[2], 1.0] }
    })
}

pub(super) fn oriented_corners(rec: &ParticleRecord, frame: &ParticleFrame, camera: &mut ExportCamera, stream: &[u8]) -> Result<Option<[Corner; 4]>> {
    let viewpos = if let Some(marker) = rec.files.get(VIEWPOS_NORMALS) {
        need(marker.as_ref() == VIEWPOS_NORMALS_MAGIC && record_mode(&rec.files)? == Some(1), "FastLit view-position billboard marker")?;
        true
    } else if let Some(marker) = rec.files.get(AXIAL_NORMALS) {
        need(marker.as_ref() == AXIAL_NORMALS_MAGIC && record_mode(&rec.files)? == Some(2), "FastLit axial billboard marker")?;
        false
    } else {
        return Ok(None);
    };
    let lit = rec.files.get("source-lit.d12").ok_or_else(|| super::bad("FastLit axial material"))?;
    need(lit.len() == 24 && &lit[..8] == b"D2LIT001", "FastLit axial material words")?;
    let factor = if u32_at(lit, 16)? != 0 { floats::<1>(lit, 20)?[0] } else { 0.0 };
    need(factor.is_finite(), "finite FastLit axial NormalBend")?;

    // Use the same quad transform and eye as the position exporter. The source
    // writer's normals are effect-space vectors, so reverse the quad basis before
    // passing them to the original shader, whose model-view includes that basis.
    let camera = camera.inverse()?;
    let mut quad = floats::<16>(stream, 0)?;
    let to_eye = norm(std::array::from_fn(|i| camera[12 + i] - quad[12 + i]))?;
    let [width, height] = floats::<2>(&frame.sample[..], 16)?;
    let (right, up) = if viewpos {
        // The original mode-1 writer bends the rotated basis using the same approximate
        // sin/cos as its positions. Removing the signed extents retains that basis exactly.
        need(width != 0. && height != 0., "FastLit view-position billboard extents")?;
        ([quad[0], quad[1], quad[2]].map(|v| v / width),
         [quad[4], quad[5], quad[6]].map(|v| v / height))
    } else {
        (norm([quad[0], quad[1], quad[2]].map(|v| v * width.signum()))?,
         norm([quad[4], quad[5], quad[6]])?)
    };
    quad[12..15].fill(0.0);
    let inv = inverse(&quad)?;
    let local = |v: [f32; 3]| -> [f32; 3] {
        std::array::from_fn(|j| (0..3).map(|i| v[i] as f64 * inv[4 * i + j] as f64).sum::<f64>() as f32)
    };
    Ok(Some(bend_vectors(right, up, to_eye, factor).map(|corner| {
        let t = local([corner.tangent[0], corner.tangent[1], corner.tangent[2]]);
        Corner { normal: local(corner.normal), tangent: [t[0], t[1], t[2], corner.tangent[3]] }
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fastlit_viewpos_corners_match_original_rotated_billboard() {
        // Original mode-1 scalar writer with unequal half-extents, rotation .4 and bend .25.
        let eye = [-3., 2., 1.];
        let center = [2., -1., 8.];
        let (right, up) = super::super::viewpos(center, [0.5, 1.7], 0.4, eye).unwrap();
        let corners = bend_vectors(right, up.map(|v| v / 3.4),
            norm(std::array::from_fn(|i| eye[i] - center[i])).unwrap(), 0.25);
        let normals = [
            [-0.44072151, -0.07498890, -0.89457947], [-0.84862375, 0.14552051, -0.50871670],
            [-0.55213362, 0.67070192, -0.49541765], [-0.14423135, 0.45019251, -0.88128042],
        ];
        let tangents = [
            [-0.92557436, 0.16745892, 0.34047854], [-0.29813248, 0.49406931, 0.81710994],
            [-0.59462267, -0.03111210, 0.80381095], [-0.62908417, 0.69264030, 0.35377756],
        ];
        for (i, corner) in corners.iter().enumerate() {
            for j in 0..3 {
                assert!((corner.normal[j] - normals[i][j]).abs() < 2e-6);
                assert!((corner.tangent[j] - tangents[i][j]).abs() < 2e-6);
            }
            assert_eq!(corner.tangent[3], 1.);
        }
    }


    #[test]
    fn fastlit_axial_corners_match_original_tilted_billboard() {
        // Original scalar writer with P=(3,1,7), E=(1,5,-6), Axis0=(.36,2,-.4), bend=1.
        let right = norm(super::super::cross([2., -4., 13.], [0.36, 2., -0.4])).unwrap();
        let up = norm([0.36, 2., -0.4]).unwrap();
        let eye = norm([-2., 4., -13.]).unwrap();
        let flat = bend_vectors(right, up, eye, 0.0);
        assert_eq!(flat[0].normal, eye);
        let bent = bend_vectors(right, up, eye, 1.0);
        for (corner, normal, tangent) in [
            (bent[0], [0.550_193_7, -0.832_129_6, -0.020_492_695], [-0.232_580_29, -0.475_541_23, -0.530_551_9]),
            (bent[1], [-0.798_080_86, -0.529_320_36, 0.280_106_28], [0.218_961_37, 0.478_599_9, 0.533_588_3]),
        ] {
            for i in 0..3 {
                assert!((corner.normal[i] - normal[i]).abs() < 2e-6);
                assert!((corner.tangent[i] - tangent[i]).abs() < 2e-6);
            }
            assert_eq!(corner.tangent[3], 1.0);
        }
    }
}
