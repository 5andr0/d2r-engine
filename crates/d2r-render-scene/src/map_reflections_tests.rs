use super::*;

const WINDOW_CAMERA_PACKET: &str = "artifacts/blood-moor-endless151/service52/native-host17/actual02/store/packets/bank-b6ae9beb48e227dee3c79016-1/thin.bin";

fn root() -> std::path::PathBuf {
    std::env::var("D2R_ROOT").expect("D2R_ROOT").into()
}
fn bank() -> Vec<u8> {
    let b = std::fs::read(root().join(WINDOW_CAMERA_PACKET)).unwrap();
    assert_eq!(&b[..8], b"BMMP2101");
    b[28..28 + 28 * 1536].to_vec()
}
fn f(b: &[u8], row: usize, c: usize) -> f32 {
    get(b, row)[c]
}

/// 878d: a forward-depth bank camera is refused (the original linearize needs reversed depth;
/// the former d' = 1 - d adapter is gone). Only the documented rows differ from the bank roots.
#[test]
#[ignore = "needs the pinned streamed window bank (D2R_ROOT)"]
fn forward_bank_camera_is_refused() {
    let b = bank();
    let e = frame_rows(&b, &rp::collect(std::iter::empty(), |_| true).unwrap()).unwrap_err().to_string();
    assert!(e.contains("reversed-Z bank camera"), "{e}");
}

/// 878d reversed-Z host: the same bank camera with its projection in the reversed infinite-far
/// form (same near). The original linearize reads the device depth directly (CB3[37] = (near, 0)),
/// CB10[53] = the gameplay camera linear-depth range (910 item 2), and the rebuild still returns the world points.
#[test]
#[ignore = "needs the pinned streamed window bank (D2R_ROOT)"]
fn derived_rows_rebuild_world_points_under_reversed_z() {
    let mut b = bank();
    let cb3 = 17 * 1536;
    let iv = rows(&b, cb3 + 9 * 16);
    let vp = rows(&b, cb3 + 21 * 16);
    let p: M4 = { let (a, c) = (iv.map(f64::from), vp.map(f64::from)); std::array::from_fn(|i| (0..4).map(|k| a[(i / 4) * 4 + k] * c[k * 4 + i % 4]).sum::<f64>() as f32) };
    // w = -z space: forward d = -P22 + P32 / z_l, near where d = 0 -> z_l = P32 / P22.
    let near = p[14] / p[10];
    let mut pr = p;
    pr[10] = 0.;
    pr[14] = near;
    let vr = inverse(&iv).unwrap();
    let vp2: M4 = { let (a, c) = (vr.map(f64::from), pr.map(f64::from)); std::array::from_fn(|i| (0..4).map(|k| a[(i / 4) * 4 + k] * c[k * 4 + i % 4]).sum::<f64>() as f32) };
    for r in 0..4 {
        put(&mut b[cb3..], 21 + r, [vp2[r * 4], vp2[r * 4 + 1], vp2[r * 4 + 2], vp2[r * 4 + 3]]);
    }
    let r = frame_rows(&b, &rp::collect(std::iter::empty(), |_| true).unwrap()).unwrap();
    assert!((f(&r.cb3, 37, 0) - near).abs() < 1e-4 && f(&r.cb3, 37, 1).abs() < 1e-6, "CB3[37] = (near, 0)");
    assert_eq!(r.near_far, [550., 1060.]);
    assert_eq!([f(&r.cb10, 53, 0), f(&r.cb10, 53, 1), f(&r.cb10, 53, 2), f(&r.cb10, 53, 3)], [510., 1. / 510., 550., 0.]);
    assert!((near - 1.).abs() < 1e-3, "window camera near 1: {near}");
    // Only the documented rows differ from the bank's PS CB3/CB10 roots.
    let cb3b = &b[cb3..cb3 + CB3_BYTES];
    let changed: Vec<usize> = (0..38).filter(|i| cb3b[i * 16..i * 16 + 16] != r.cb3[i * 16..i * 16 + 16]).collect();
    assert_eq!(changed, vec![3, 17, 18, 19, 20, 37]);
    let cb10 = &b[24 * 1536..24 * 1536 + CB10_BYTES];
    let changed: Vec<usize> = (0..54).filter(|i| cb10[i * 16..i * 16 + 16] != r.cb10[i * 16..i * 16 + 16]).collect();
    assert_eq!(changed, vec![1, 53]);
    for g in [[440f32, 0., 360.], [470., 0.15, 330.], [400., 3., 420.], [455., -1., 371.]] {
        let clip: [f32; 4] = std::array::from_fn(|c| g[0] * vp2[c] + g[1] * vp2[4 + c] + g[2] * vp2[8 + c] + vp2[12 + c]);
        let (nx, ny, d) = (clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]);
        assert!(nx.abs() < 1. && ny.abs() < 1. && d > 0. && d <= 1., "{g:?} on screen, reversed depth {d}");
        let uv = [nx * 0.5 + 0.5, 0.5 - 0.5 * ny];
        let lin = f(&r.cb3, 37, 0) / (d - f(&r.cb3, 37, 1)).max(1e-14);
        let t38 = (lin - f(&r.cb10, 53, 2)) * f(&r.cb10, 53, 1);
        // 910 item 2: no saturate; t < 0 in front of 550 (target-format clamping UNRESOLVED).
        assert!(t38.is_finite() && t38 < 1., "{g:?} t {t38}");
        let l2 = t38 * f(&r.cb10, 53, 0) + f(&r.cb10, 53, 2);
        let n = [(uv[0] - f(&r.cb3, 2, 2)) * f(&r.cb3, 3, 2) * 2. - 1., (uv[1] - f(&r.cb3, 2, 3)) * f(&r.cb3, 3, 3) * 2. - 1.];
        let v = [n[0] * f(&r.cb3, 17, 0) * l2, n[1] * -f(&r.cb3, 18, 1) * l2, -l2];
        let w: [f32; 3] = std::array::from_fn(|c| v[0] * f(&r.cb3, 9, c) + v[1] * f(&r.cb3, 10, c) + v[2] * f(&r.cb3, 11, c) + f(&r.cb3, 12, c));
        let e = (0..3).map(|c| (w[c] - g[c]).abs()).fold(0f32, f32::max);
        assert!(e < 0.05, "{g:?} -> {w:?} (err {e})");
    }
    // Background (cleared reversed depth 0) normalises to >= 1 (sky).
    let lin = f(&r.cb3, 37, 0) / (0f32 - f(&r.cb3, 37, 1)).max(1e-14);
    assert!((lin - f(&r.cb10, 53, 2)) * f(&r.cb10, 53, 1) >= 1.);
}

#[test]
#[ignore = "needs the pinned streamed window bank (D2R_ROOT)"]
fn collector_visibility_keeps_on_screen_ground_planes() {
    let b = bank();
    let pond = rp::SourcePlane { position: [45.000004, 0., 44.999996], normal: [0., 1., 0.], size: [90.00001, 0., 90.00001] };
    let near = rp::PlacedPlanes { record: "near".into(), model: "m".into(), translation: [400., 0., 320.], scale: [1.; 3], planes: vec![pond] };
    let far = rp::PlacedPlanes { record: "far".into(), model: "m".into(), translation: [4000., 0., 4000.], scale: [1.; 3], planes: vec![pond] };
    let c = collect_frame(&[near, far], &b).unwrap();
    assert_eq!(c.entities, vec!["near".to_string()]);
    assert_eq!(c.records.len(), 1);
}

/// The six original programs prepare through the iridia compiler (CPU).
#[test]
#[ignore = "needs the original shader resources (D2R_ROOT)"]
fn original_ppr_programs_prepare() {
    let t0 = std::time::Instant::now();
    let p = ReflectionPrograms::prepare(&root()).unwrap();
    eprintln!("prepared in {:.1} ms: {}", t0.elapsed().as_secs_f64() * 1e3, p.receipt);
    for d in &p.decls {
        eprintln!("{:?}", d.iter().map(|x| format!("{:?}{}->g{}b{} {}B", x.class, x.register, x.group, x.binding, x.cb_bytes)).collect::<Vec<_>>());
    }
}

#[test]
fn refl_lava_fast_gate_and_visibility() {
    assert_eq!(REFL_LAVA_FAST_ENV, "D2R_REFL_LAVA_FAST");
    assert!(refl_lava_fast_on());
    let id_vp: M4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
    let plane = rp::SourcePlane { position: [0., 0., 0.5], normal: [0., 1., 0.], size: [0.5, 0., 0.5] };
    let vis = rp::PlacedPlanes { record: "vis".into(), model: "m".into(), translation: [0., 0., 0.], scale: [1.; 3], planes: vec![plane] };
    let off = rp::PlacedPlanes { record: "off".into(), model: "m".into(), translation: [10., 0., 0.], scale: [1.; 3], planes: vec![plane] };
    assert!(rectangle_visible(&id_vp, &vis));
    assert!(!rectangle_visible(&id_vp, &off));
}
