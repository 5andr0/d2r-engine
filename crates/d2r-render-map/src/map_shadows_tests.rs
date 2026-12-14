use super::*;

fn ident() -> M4 {
    std::array::from_fn(|i| if i % 5 == 0 { 1. } else { 0. })
}
fn slice(tex_scale: f32) -> SliceView {
    let mut t = ident();
    t[0] = tex_scale;
    SliceView { clip: ident(), texture: t, inverse_projection: ident(), pcss: [1., 2., 3.] }
}

#[test]
fn shadow_quality_option_is_the_filter_mode() {
    assert_eq!(filter_mode(SHADOW_QUALITY_DEFAULT).unwrap(), 3);
    assert!(filter_mode(0).is_err() && filter_mode(5).is_err());
}

/// The viewer defaults to mode 3 unless D2R_SHADOW_QUALITY selects 1 through 4.
/// Live changes accept the same range. Mode 4 PCSS remains unresolved.
#[test]
fn shadow_quality_very_high_and_live_seam() {
    let start = std::env::var("D2R_SHADOW_QUALITY").ok().and_then(|v| v.trim().parse::<u32>().ok()).filter(|q| (1..=4).contains(q));
    assert_eq!(shadow_quality(), start.unwrap_or(SHADOW_QUALITY_DEFAULT));
    assert!(set_shadow_quality(0).is_err() && set_shadow_quality(5).is_err());
    set_shadow_quality(2).unwrap();
    assert_eq!(shadow_quality(), 2);
    set_shadow_quality(SHADOW_QUALITY_VERY_HIGH).unwrap();
    assert_eq!(filter_mode(shadow_quality()).unwrap(), 4);
}

#[test]
fn receiver_rows_land_in_ps_b10_and_require_the_slice0_selector() {
    let view = ident();
    let rows = ReceiverRows::new(&view, &slice(0.5), &slice(0.25), 3, 0.8, 0.).unwrap();
    let mut bank = vec![0u8; BANK_BYTES];
    rows.patch_terrain_bank(&mut bank).unwrap();
    let f = |row: usize, c: usize| f32::from_le_bytes(bank[24 * 1536 + row * 16 + c * 4..24 * 1536 + row * 16 + c * 4 + 4].try_into().unwrap());
    let u = |row: usize, c: usize| u32::from_le_bytes(bank[24 * 1536 + row * 16 + c * 4..24 * 1536 + row * 16 + c * 4 + 4].try_into().unwrap());
    // iv = inverse(I * reflectZ) = reflectZ, so row14 = reflectZ row0 * tex.
    assert_eq!(f(14, 0), 0.5);
    assert_eq!(f(16, 2), -1.);
    assert_eq!(f(18, 0), 0.25);
    assert_eq!((u(31, 3), u(33, 3)), (3, 3));
    assert_eq!((f(30, 0), f(30, 2)), (4096., 1. / 4096.));
    assert_eq!((f(48, 0), f(48, 1), f(48, 2), f(48, 3)), (0.005859375, 0.001953125, 0.0029296875, 0.0009765625));
    assert_eq!(f(49, 0), 0.8);
    // Only PS b10 bytes change.
    assert!(bank[..24 * 1536].iter().all(|b| *b == 0) && bank[25 * 1536..].iter().all(|b| *b == 0));
    // A key light not selecting slice0*slice1 is refused.
    bank[15 * 1536 + 44] = 1;
    assert!(rows.patch_terrain_bank(&mut bank).is_err());
}

#[test]
fn clip_culling_is_conservative() {
    let clip = ident();
    assert!(box_in_clip(&[[-0.5, -0.5, 0.2], [0.5, 0.5, 0.4]], &clip));
    assert!(box_in_clip(&[[0.9, 0.9, 0.5], [3., 3., 0.6]], &clip));
    assert!(!box_in_clip(&[[1.1, -0.5, 0.2], [2., 0.5, 0.4]], &clip));
    assert!(!box_in_clip(&[[-0.5, -0.5, -2.], [0.5, 0.5, -0.1]], &clip));
}

#[test]
fn raw20_position_decode_is_xyz_times_two_pow_13w() {
    let mut v = [0u8; 20];
    for (i, x) in [16384i16, -32767, 0, 2520].iter().enumerate() {
        v[i * 2..i * 2 + 2].copy_from_slice(&x.to_le_bytes());
    }
    let p = decode_position(&v);
    let k = (13. * (2520. / 32767f32)).exp2();
    assert!((p[0] - 16384. / 32767. * k).abs() < 1e-5 && (p[1] + k).abs() < 1e-5 && p[2] == 0.);
}

fn qrot(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let u = [q[0], q[1], q[2]];
    let c = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let t = c(u, v).map(|x| 2. * x);
    let ut = c(u, t);
    std::array::from_fn(|i| v[i] + q[3] * t[i] + ut[i])
}
/// Compare the fitted slice matrices and PCSS parameters for all six reference cases.
#[test]
#[ignore = "requires D2R_SHADOW_EMU pointing to the six-case shadow JSON fixture"]
fn slice_fit_matches_the_reference_fixture() {
    let path = std::env::var_os("D2R_SHADOW_EMU")
        .filter(|v| !v.is_empty())
        .expect("D2R_SHADOW_EMU must name the six-case shadow JSON fixture");
    let bytes = std::fs::read(path).expect("cannot read D2R_SHADOW_EMU");
    let d: serde_json::Value = serde_json::from_slice(&bytes).expect("invalid D2R_SHADOW_EMU JSON");
    let cases = d["cases"].as_array().expect("D2R_SHADOW_EMU requires a cases array");
    assert_eq!(cases.len(), 6, "D2R_SHADOW_EMU requires exactly six cases");
    let f = |v: &serde_json::Value| v.as_f64().expect("expected a number in D2R_SHADOW_EMU");
    let m4 = |v: &serde_json::Value| -> M4 { std::array::from_fn(|i| f(&v[i / 4][i % 4]) as f32) };
    let mut checked = 0;
    for c in cases {
        let name = c["name"].as_str().expect("D2R_SHADOW_EMU case requires a name");
        let cam = &c["camera_fixture"];
        let q = [0, 1, 2, 3].map(|i| f(&cam["q"][i]));
        let pos = [0, 1, 2].map(|i| f(&cam["pos"][i]));
        let (right, up, fwd) = (qrot(q, [1., 0., 0.]), qrot(q, [0., 1., 0.]), qrot(q, [0., 0., 1.]));
        for i in 0..3 {
            assert!((fwd[i] - f(&cam["fwd"][i])).abs() < 1e-9);
        }
        let x = right.map(|v| -v);
        let dotp = |a: [f64; 3]| a[0] * pos[0] + a[1] * pos[1] + a[2] * pos[2];
        let view: M4 = [x[0], up[0], fwd[0], 0., x[1], up[1], fwd[1], 0., x[2], up[2], fwd[2], 0., -dotp(x), -dotp(up), -dotp(fwd), 1.].map(|v| v as f32);
        let ys = 1. / (f(&cam["fov"]).to_radians() * 0.5).tan();
        let xs = ys / (f(&cam["w"]) / f(&cam["h"]));
        let (n, fa) = (1., 10000.);
        let proj: M4 = [xs, 0., 0., 0., 0., ys, 0., 0., 0., 0., fa / (fa - n), 1., 0., 0., -n * fa / (fa - n), 0.].map(|v| v as f32);
        // Match the light rotation matrix by its key prefix.
        let (_, l) = c.as_object().unwrap().iter().find(|(k, _)| k.starts_with("light_rotation_"))
            .unwrap_or_else(|| panic!("{name} missing light_rotation_ matrix"));
        let lf = [0, 1, 2].map(|i| f(&l[2][i]) as f32);
        let focus = [0, 1, 2].map(|i| f(&cam["focus"][i]) as f32);
        let w = c["shadow_map_W"].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|&n| n > 0)
            .unwrap_or_else(|| panic!("{name} requires a positive shadow_map_W fitting u32"));
        let key = match c["arg6_key_light"].as_u64() {
            Some(0) => false,
            Some(1) => true,
            _ => panic!("{name} requires arg6_key_light 0 or 1"),
        };
        let s = fit_slice(lf, focus, &view, &proj, w, key).unwrap();
        let e = &c["emulated"];
        let rel = |a: &M4, b: &M4| {
            let scale = b.iter().fold(0f32, |m, v| m.max(v.abs()));
            a.iter().zip(b).fold(0f32, |m, (x, y)| m.max((x - y).abs())) / scale
        };
        assert!(rel(&s.texture, &m4(&e["VPT"])) < 2e-4, "{name} VPT {:?}", s.texture);
        assert!(rel(&s.clip, &m4(&e["VP"])) < 2e-4, "{name} VP");
        assert!(rel(&s.inverse_projection, &m4(&e["invP"])) < 2e-4, "{name} invP");
        assert!((s.pcss[0] / f(&e["f14c"]) as f32 - 1.).abs() < 2e-4 && (s.pcss[1] / f(&e["f150"]) as f32 - 1.).abs() < 2e-4, "{name} pcss");
        // f32 cancellation at world |x| ~ 1234 (slice-1 near from lifted corner points): 5e-4.
        assert!((s.pcss[2] / f(&e["f144"]) as f32 - 1.).abs() < if key { 2e-4 } else { 5e-4 }, "{name} near {} vs {}", s.pcss[2], f(&e["f144"]));
        checked += 1;
    }
    assert_eq!(checked, 6);
}

#[test]
fn key_slice_keeps_yaw_and_replaces_pitch() {
    let day = [-0.434260965728f32, -0.737277284500, 0.517532156637];
    let f = key_slice_forward(day, DEFAULT_SHADOW_PITCH);
    assert!((f[1] + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    assert!(((f[0] / f[2]) - (day[0] / day[2])).abs() < 1e-5);
}

#[test]
fn blood_moor_outdoor_rooms_keep_the_light_coverage_gate_off() {
    // Blood Moor (level 2): outdoor grid rooms (type 1) and Outdoors presets (type 2, flag 0x80000).
    assert!(!light_coverage_gate(1, 0x80000, 2));
    assert!(!light_coverage_gate(2, 0x80000, 2));
    assert!(light_coverage_gate(2, 0, 8));
    assert!(!light_coverage_gate(2, 0, 74) && light_coverage_gate(1, 0x80000, 124));
}

/// Casters use GREATER depth writes with zero clear and bias. Cull back faces with
/// CCW fronts and disable culling for IsDoubleSided or Hair materials.
#[test]
fn caster_state_matches_the_reference_desc() {
    let d = depth_policy();
    assert_eq!(d.compare, wgpu::CompareFunction::Greater);
    assert_eq!(d.clear, 0.);
    assert_eq!(d.bias, wgpu::DepthBiasState { constant: 0, slope_scale: 0., clamp: 0. });
    let back = caster_primitive(CasterCull::Back);
    assert_eq!((back.front_face, back.cull_mode, back.polygon_mode, back.unclipped_depth), (wgpu::FrontFace::Ccw, Some(wgpu::Face::Back), wgpu::PolygonMode::Fill, false));
    assert_eq!(back.topology, wgpu::PrimitiveTopology::TriangleList);
    let none = caster_primitive(CasterCull::None);
    assert_eq!((none.front_face, none.cull_mode), (wgpu::FrontFace::Ccw, None));
}

/// Shadow mask bit 0 selects slice 0. Either bit in 0xc selects slice 1.
#[test]
fn shadow_mask_selects_the_directional_slices() {
    for (mask, s0, s1) in [(0, false, false), (1, true, false), (2, false, false), (3, true, false), (4, false, true), (8, false, true), (9, true, true), (0xc, false, true)] {
        assert_eq!((casts_into_slice(0, mask), casts_into_slice(1, mask)), (s0, s1), "shadowMask {mask}");
    }
    assert!(!casts_into_slice(2, u32::MAX));
}

/// Each streamed packet model joins to one assembly placement (shadowMask) and
/// one mesh part (cull). All region-5 Standard casters use mask 3 (slice 0).
#[test]
#[ignore = "requires D2R_ROOT with region-5 assembly, preparation receipts and extracted models in a separate process"]
fn caster_gate_joins_every_streamed_packet_model() {
    let root = std::env::var_os("D2R_ROOT").filter(|v| !v.is_empty()).expect("D2R_ROOT must name the region-5 fixture root");
    assert!(d2r_assets::gamefiles::active().is_none(), "run the region-5 fixture separately because active GameFiles bypasses its receipts");
    let g = CasterGate::load(Path::new(&root)).expect("load region-5 fixtures from D2R_ROOT");
    eprintln!("902 gate {}", g.receipt);
    assert_eq!(g.windows.len(), 9);
    let all: Vec<&CasterRule> = g.windows.values().flatten().collect();
    assert_eq!(all.len(), 1109);
    assert!(all.iter().all(|r| r.shadow_mask == 3 && casts_into_slice(0, r.shadow_mask) && !casts_into_slice(1, r.shadow_mask)));
    let det = |m: &M4| m[0] * (m[5] * m[10] - m[6] * m[9]) - m[1] * (m[4] * m[10] - m[6] * m[8]) + m[2] * (m[4] * m[9] - m[5] * m[8]);
    let mirrored: Vec<_> = all.iter().filter(|r| det(&r.world) < 0.).map(|r| r.entity.as_str()).collect();
    assert_eq!(mirrored.len(), 8, "{mirrored:?}");
    assert!(mirrored.iter().all(|e| *e == "boulder02_06" || *e == "boulder02_07"));
    // The world transform selects the front-culling variant for exactly these eight draws.
    let selected: Vec<_> = all.iter().filter(|r| crate::map_standard::mirror_selector(&r.world)).map(|r| r.entity.as_str()).collect();
    assert_eq!(selected, mirrored);
    let variants: std::collections::BTreeMap<usize, usize> = all.iter().fold(Default::default(), |mut m, r| {
        *m.entry(caster_pipeline_index(r.cull, crate::map_standard::mirror_selector(&r.world))).or_default() += 1;
        m
    });
    eprintln!("915 caster variants (0 back, 1 none, 2 mirrored front): {variants:?}");
    assert_eq!(variants.get(&2), Some(&8));
    assert_eq!(variants.values().sum::<usize>(), 1109);
}

fn diag(x: f32, y: f32, z: f32) -> M4 {
    let mut m = ident();
    m[0] = x;
    m[5] = y;
    m[10] = z;
    m
}

/// A negative determinant of the world transform selects the mirrored variant.
#[test]
fn mirror_selector_matches_the_reference_writer() {
    use crate::map_standard::{mirror_selector, tangent_sign};
    for (m, want) in [(ident(), false), (diag(-1., 1., 1.), true), (diag(-1., 1., -1.), false), (diag(1., -0.5, 1.), true), (diag(0., 1., 1.), false)] {
        assert_eq!(mirror_selector(&m), want, "{m:?}");
    }
    // Translation does not enter the 3x3 determinant.
    let mut t = diag(-1., 1., 1.);
    t[12] = 2000.;
    t[14] = -300.;
    assert!(mirror_selector(&t));
    assert_eq!((tangent_sign(true), tangent_sign(false)), (-1., 1.));
}

/// Mirrored casters always cull front faces and keep CCW winding for both base modes.
#[test]
fn mirrored_variant_forces_front_culling() {
    for cull in [CasterCull::Back, CasterCull::None] {
        let m = caster_variant(cull, true);
        assert_eq!((m.front_face, m.cull_mode, m.topology), (wgpu::FrontFace::Ccw, Some(wgpu::Face::Front), wgpu::PrimitiveTopology::TriangleList));
        assert_eq!(caster_variant(cull, false), caster_primitive(cull));
        assert_eq!(caster_pipeline_index(cull, true), 2);
    }
    assert_eq!((caster_pipeline_index(CasterCull::Back, false), caster_pipeline_index(CasterCull::None, false)), (0, 1));
    let s = crate::map_standard::standard_primitive(true);
    assert_eq!((s.front_face, s.cull_mode), (wgpu::FrontFace::Ccw, Some(wgpu::Face::Front)), "Standard main pass: FRONT over its NONE base");
    assert_eq!(crate::map_standard::standard_primitive(false).cull_mode, None);
}


/// Read characterShadowDarkness from CB10[49].x in the environment bank.
#[test]
fn character_darkness_comes_from_the_bank() {
    let mut bank = vec![0u8; BANK_BYTES];
    bank[24 * 1536 + 49 * 16..24 * 1536 + 49 * 16 + 4].copy_from_slice(&0.9f32.to_le_bytes());
    assert_eq!(character_darkness_from_bank(&bank).unwrap(), 0.9);
    assert!(character_darkness_from_bank(&bank[..100]).is_err());
}

/// The ivy wall mixes Standard stone with double-sided plants. Resolving the cull
/// mode requires a binding index so each section uses its own material.
#[test]
#[ignore = "requires D2R_GAME_FILES with the installed r_wall02_ivy01 model"]
fn mixed_bindings_refuse_without_index_and_resolve_per_binding() {
    let g = d2r_assets::gamefiles::init_from_env()
        .expect("failed to initialize D2R_GAME_FILES for the ivy wall model")
        .expect("D2R_GAME_FILES must name a game cache for the ivy wall model");
    let model = g.read("data/hd/env/model/act1/outdoors/act1_outdoors_stonewalls_staged/r_wall02_ivy01_lod0.model").unwrap();
    let mesh = "polySurface158Shape";
    let whole = mesh_cull(&model, mesh).unwrap_err().to_string();
    assert!(whole.contains("mixed IsDoubleSided/Hair"), "{whole}");
    assert!(mesh_binding_cull(&model, mesh, None).is_err());
    // Bindings in order: r_wall03_a/b/c (Standard), ferns, roots (Foliage), r_wall02_d/a/b/c (Standard).
    let culls: Vec<CasterCull> = (0..9).map(|i| mesh_binding_cull(&model, mesh, Some(i)).unwrap()).collect();
    eprintln!("{mesh} per-binding casters: {culls:?}");
    for i in [0, 1, 2, 5, 6, 7, 8] {
        assert_eq!(culls[i], CasterCull::Back, "stone binding {i}");
    }
    assert!(culls.contains(&CasterCull::None), "the mesh is mixed, so some binding is double-sided");
    assert!(mesh_binding_cull(&model, mesh, Some(9)).is_err(), "binding outside the mesh");
}

/// Free-fly camera (row-vector view, reversed infinite-far projection as in map-viewer):
/// yaw 45 deg, `pitch_deg` above the horizon, vertical FOV 60 deg (FREE_FLY_VFOV_DEG), 16:9, near 0.1.
fn fly_camera(eye: [f64; 3], pitch_deg: f64) -> (M4, M4) {
    let (p, y) = (pitch_deg.to_radians(), 45f64.to_radians());
    let fwd = [p.cos() * y.sin(), p.sin(), p.cos() * y.cos()];
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let r = cross([0., 1., 0.], fwd);
    let rl = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
    let right = r.map(|v| v / rl);
    let up = cross(fwd, right);
    let x = right.map(|v| -v);
    let dotp = |a: [f64; 3]| a[0] * eye[0] + a[1] * eye[1] + a[2] * eye[2];
    let view: M4 = [x[0], up[0], fwd[0], 0., x[1], up[1], fwd[1], 0., x[2], up[2], fwd[2], 0., -dotp(x), -dotp(up), -dotp(fwd), 1.].map(|v| v as f32);
    let ys = 1. / (60f64.to_radians() * 0.5).tan();
    let xs = ys / (16. / 9.);
    let proj: M4 = [xs, 0., 0., 0., 0., ys, 0., 0., 0., 0., 0., 1., 0., 0., 0.1, 0.].map(|v| v as f32);
    (view, proj)
}

#[test]
fn free_fly_above_the_horizon_has_no_light_volume() {
    // light1124 (B10): pitching the free-fly camera up past half the vertical FOV (30 deg) sends all four
    // corner rays upward, so every fit point is the eye (unguarded in the original). The fit
    // reports None instead of ending the frame; downward and level poses still fit.
    let key = norm([0.3, -0.8, 0.5]);
    let ground = 0f32;
    for (pitch, eye_y, fitted) in [(35., 2., false), (40., 2., false), (60., 2., false), (89., 40., false), (0., 2., true), (10., 2., true), (25., 2., true), (-45., 30., true), (-60., 900., true)] {
        let eye = [1000., eye_y, 1000.];
        let (view, proj) = fly_camera(eye, pitch);
        // map_viewer::view_focus: the ground under the eye unless the camera looks down.
        let p = (pitch as f32).to_radians();
        let fwd = [p.cos() * std::f32::consts::FRAC_1_SQRT_2, p.sin(), p.cos() * std::f32::consts::FRAC_1_SQRT_2];
        let t = if fwd[1] < -1e-3 { ((ground - eye_y as f32) / fwd[1]).clamp(0., 10000.) } else { 0. };
        let focus = [1000. + fwd[0] * t, ground, 1000. + fwd[2] * t];
        let f0 = key_slice_forward(key, DEFAULT_SHADOW_PITCH);
        for (lf, k) in [(f0, true), (key, false)] {
            let r = fit_slice_opt(lf, focus, &view, &proj, DIRECTIONAL_RESOLUTION, k).unwrap();
            assert_eq!(r.is_some(), fitted, "pitch {pitch} key {k}");
            let e = fit_slice(lf, focus, &view, &proj, DIRECTIONAL_RESOLUTION, k);
            if fitted {
                assert!(e.unwrap().clip.iter().all(|v| v.is_finite()));
            } else {
                assert!(e.err().unwrap().to_string().contains(EMPTY_LIGHT_VOLUME), "pitch {pitch} key {k}");
            }
        }
        let l = FrameLight::try_with_character_darkness(key, focus, &view, &proj, SHADOW_QUALITY_DEFAULT, 0.).unwrap();
        assert_eq!(l.is_some(), fitted, "pitch {pitch}");
        assert_eq!(FrameLight::with_character_darkness(key, focus, &view, &proj, SHADOW_QUALITY_DEFAULT, 0.).is_ok(), fitted);
    }
}
