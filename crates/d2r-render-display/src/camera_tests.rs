use crate::camera::*;
use crate::map_viewer::{look_to_original, perspective, transform, DepthConvention, ORIGINAL_MODE1_DISTANCE};

fn close(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

/// Analytic orthographic fit. Project the support intervals of a rectangle and
/// a line segment directly onto the light axes, without inverting either view.
#[cfg(feature = "map-shadow")]
#[test]
fn camera_shadow_slice_fit_matches_the_orthographic_reference() {
    use crate::map_shadows::{DIRECTIONAL_RESOLUTION, fit_slice};
    use glam::DVec3;
    use std::f64::consts::{FRAC_1_SQRT_2 as S, SQRT_2};

    let diagonal = DVec3::new(S, 0., S);
    let right = DVec3::new(S, 0., -S);
    let forward = -diagonal * (3_f64.sqrt() / 2.) - DVec3::Y * 0.5;
    let projection = orthographic(ortho_extent(3840., 2160., MODE1_LENGTH, 1.), ORTHO_NEAR, ORTHO_FAR);
    // Mode 1 spans 50 sqrt(2) at 4:3. At 16:9 the height is unchanged.
    let height = 50. * SQRT_2 * 3. / 4.;
    let width = height * 16. / 9.;
    assert_eq!(DIRECTIONAL_RESOLUTION, 4096);

    for focus in [DVec3::new(768.125, 12.25, 384.375), DVec3::new(-96.75, -8., 42.5)] {
        let eye = focus - forward * f64::from(ORIGINAL_MODE1_DISTANCE);
        let view = look_to_original(eye.as_vec3().to_array(), forward.as_vec3().to_array());
        for yaw in [45_f32, 180., 120.] {
            // Keep the single-precision half-turn in the input, including its small x component.
            let (sin, cos) = yaw.to_radians().sin_cos();
            let (pitch_sin, pitch_cos) = 45_f32.to_radians().sin_cos();
            let light = [sin * pitch_cos, -pitch_sin, cos * pitch_cos];
            let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
            let axes = [
                DVec3::new(-cos, 0., sin),
                DVec3::new(sin * S, S, cos * S),
                DVec3::new(-sin * S, S, -cos * S),
            ];

            for key in [true, false] {
                let (bottom, top) = if key { (-55., 70.) } else { (0., 40.) };
                let mut expected = [0_f64; 16];
                expected[15] = 1.;
                for (col, axis) in axes.into_iter().enumerate() {
                    // At height h and screen ordinate v the horizontal displacement
                    // along the diagonal is h cot(30 deg) - v csc(30 deg). The lower plane
                    // spans the screen. Use only the bottom edge on the upper plane.
                    let d = axis.dot(diagonal);
                    let slope = axis.y + 3_f64.sqrt() * d;
                    let half_edge = axis.dot(right).abs() * width / 2.;
                    let radius = half_edge + height * d.abs();
                    let lower = axis.dot(focus) + bottom * slope;
                    let upper = axis.dot(focus) + top * slope + height * d;
                    let lo = (lower - radius).min(upper - half_edge);
                    let mut hi = (lower + radius).max(upper + half_edge);
                    let (span, start) = if col == 2 {
                        // Reversed depth. The key ends one unit from the snapped
                        // light eye. Character depth includes the raised footprint.
                        if key {
                            let eye = ((focus + axis * 200.) * 2048.).round() / 2048.;
                            hi = axis.dot(eye) - 1.;
                        } else {
                            hi = hi.max(lower + radius + (top - bottom) * axis.y);
                        }
                        (1., 0.)
                    } else {
                        (2., -1.)
                    };
                    let scale = span / (hi - lo);
                    for row in 0..3 {
                        expected[4 * row + col] = axis[row] * scale;
                    }
                    expected[12 + col] = start - lo * scale;
                }

                let got = fit_slice(light, focus.as_vec3().to_array(), &view, &projection, DIRECTIONAL_RESOLUTION, key)
                    .unwrap()
                    .clip;
                let norm = expected.iter().fold(0_f64, |m, x| m.max(x.abs()));
                for (i, (actual, want)) in got.into_iter().zip(expected).enumerate() {
                    let delta = (f64::from(actual) - want).abs();
                    assert!(
                        delta / norm < 2e-4 && delta < 2e-5 * want.abs().max(0.01),
                        "{focus:?} yaw {yaw} key {key} clip[{i}]: {actual} vs {want}"
                    );
                }
            }
        }
    }
}

#[cfg(feature = "map-atmosphere")] // perf feature-gate repair: terrain, atmosphere and ASSAO consumers
#[test]
fn camera_depth_consumers_accept_the_orthographic_projection() {
    use crate::map_terrain as t;
    let p = foot_projection(3840., 2160., ORIGINAL_MODE1_DISTANCE);
    assert!(is_reversed_orthographic(&p));
    // the depth test / clear of the reversed infinite perspective
    assert_eq!(t::depth_convention(&p).unwrap(), t::DepthConvention::Reversed);
    let d = transform([0., 0., 885.108, 1.], &p)[2];
    assert!(close(t::view_depth(&p, d).unwrap().unwrap(), 885.108, 0.05));
    assert_eq!(t::view_depth(&p, 0.).unwrap(), None);
    assert_eq!(t::transport_near_far(&p).unwrap(), crate::zoom_depth::range());
    assert_eq!(crate::map_atmosphere::near_far(&p).unwrap(), crate::zoom_depth::range());
    // atmosphere CB3[37] = the original orthographic row
    let cb3 = crate::map_atmosphere::cb3(&look_to_original([0., 500., 0.], [0.6, -0.5, 0.6]), &p, (3840, 2160)).unwrap();
    let row: [f32; 4] = std::array::from_fn(|i| f32::from_le_bytes(cb3[37 * 16 + i * 4..37 * 16 + i * 4 + 4].try_into().unwrap()));
    assert!(close(row[0], 10_000., 0.5) && close(row[1], 10., 1e-3) && row[3] == 1., "{row:?}");
    // ASSAO CB3[37] and the game's range
    let a = crate::map_assao::cb3(&p).unwrap();
    let row: [f32; 4] = std::array::from_fn(|i| f32::from_le_bytes(a[37 * 16 + i * 4..37 * 16 + i * 4 + 4].try_into().unwrap()));
    assert!(close(row[0], 10_000., 0.5) && close(row[1], 10., 1e-3) && row[3] == 1., "{row:?}");
    assert!(crate::map_assao::is_original_projection(&p));
    // The generate pass's orthographic branch (CB3[37].w) reconstructs view xy as
    // CB4[1].zw * uv + CB4[2].xy WITHOUT the depth factor, so CB4 packs the frame projection: the
    // full-target uv corners land on the volume corners (+-47.14, +-26.52) in view units.
    let c = crate::map_assao::cb4((3840, 2160), p[0], p[5], 4, 0, 1.0, &crate::map_assao::SHIPPED);
    let r = |row: usize, i: usize| f32::from_le_bytes(c[row * 16 + i * 4..row * 16 + i * 4 + 4].try_into().unwrap());
    let e = ortho_extent(3840., 2160., MODE1_LENGTH, 1.);
    for (u, v) in [(0f32, 0f32), (1., 1.), (0.5, 0.5)] {
        let (x, y) = (r(1, 2) * u + r(2, 0), r(1, 3) * v + r(2, 1));
        assert!(close(x, (u - 0.5) * e[0], 1e-3) && close(y, (0.5 - v) * e[1], 1e-3), "uv ({u},{v}) -> ({x},{y})");
    }
    // UNRESOLVED consumers keep today's perspective
    let l = legacy_perspective(&p);
    let q = perspective(crate::map_viewer::ORIGINAL_VFOV_DEG, DepthConvention::ReversedInfinite);
    assert!(l.iter().zip(&q).all(|(a, b)| close(*a, *b, 1e-3)), "{l:?} {q:?}");
    assert_eq!(legacy_perspective(&q), q);
}
