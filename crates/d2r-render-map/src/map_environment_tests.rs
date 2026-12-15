use super::*;
use crate::map_terrain as t;

fn root() -> std::path::PathBuf {
    std::env::var("D2R_ROOT").map(Into::into).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
}
/// First terrain bank of a streamed native-host17 BMMP2101 packet.
const STREAMED_PACKET: &str = "artifacts/blood-moor-endless151/service52/native-host17/actual02/store/packets/bank-b6ae9beb48e227dee3c79016-1/thin.bin";
fn streamed_bank() -> Vec<u8> {
    let b = std::fs::read(root().join(STREAMED_PACKET)).unwrap();
    assert_eq!(&b[..8], b"BMMP2101");
    b[28..28 + BANK_BYTES].to_vec()
}
fn frame(focus: [f32; 2]) -> AuthoredFrame {
    // 878b: the contract camera path is a run input (D2R_CONTRACT_CAMERA), not embedded.
    let cam = t::OriginalCamera::from_contract(&std::fs::read(std::env::var("D2R_CONTRACT_CAMERA").unwrap()).unwrap()).unwrap();
    cam.frame([focus[0], 2., focus[1]], 1.0)
}
fn differing(a: &[u8], b: &[u8]) -> Vec<usize> {
    a.iter().zip(b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| i).collect()
}
fn dir(b: &[u8]) -> Vec<f32> {
    b[DIRECTION_AT..DIRECTION_AT + 16].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
}

#[test]
fn view_direction_matches_setter_basis() {
    let mut f = AuthoredFrame { width: 1920, height: 1080, seconds: 0., view: d2r_animation::identity(), projection: d2r_animation::identity() };
    assert_eq!(view_direction([0.25, -0.5, 0.75], &f), [0.25, -0.5, -0.75, 0.]);
    f.view[12] = 100.; // translation must not move a direction (w = 0)
    assert_eq!(view_direction([0.25, -0.5, 0.75], &f), [0.25, -0.5, -0.75, 0.]);
}

#[test]
#[ignore = "needs D2R_ROOT: CASC-extracted data/hd/env, streamed assembly/packet, pinned setter rows; D2R_CONTRACT_CAMERA: 843 camera"]
fn environment_banks_from_original_data() {
    let root = root();
    let original = streamed_bank();
    let pinned = MapSetterRows::load_retained(&root).unwrap();
    let f = frame([2300., 220.]);
    let canonical = t::preflight_bank(&original, &f, &pinned).unwrap();

    // Mid-day (weight 1 day): equal to the 878 canonical bank except the
    // nlerp-normalised key direction (sub-ulp level); exposure from the
    // original conversion is byte-identical to the retained capture value.
    let mut env = MapEnvironment::load(&root, ClockStart::At(TimeOfDay::Day, 0.5)).unwrap();
    eprintln!("environment load {:.0} ms", env.load_ms);
    env.update([2300., 220.], 0, 0.0).unwrap();
    let day = env.bank(&original, &f).unwrap();
    let d = differing(&day, &canonical);
    let darkness = CHARACTER_DARKNESS_AT..CHARACTER_DARKNESS_AT + 4;
    let wind_vs = WIND_VS_AT..WIND_VS_AT + 16;
    let wind_ps = WIND_PS_AT..WIND_PS_AT + 16;
    assert!(
        d.iter().all(|i| (DIRECTION_AT..DIRECTION_AT + 16).contains(i) || darkness.contains(i) || wind_vs.contains(i) || wind_ps.contains(i)),
        "mid-day differs only in the direction row, CB10[49].x, and CB10[55] wind: {d:?}"
    );
    // 910 item 5: CB10[49].x = day characterShadowDarkness 0.9 (canonical/native bank: 0).
    assert_eq!(f32::from_le_bytes(day[darkness.clone()].try_into().unwrap()), 0.9);
    assert_eq!(canonical[darkness.clone()], [0; 4]);
    // 910 item 5: with no active box every prop (mask 19) takes set 0, whose CB1 rows equal the
    // environment bank's (count 1, key light) except the nlerp direction (sub-ulp).
    assert!(env.active_box().is_none() && !env.inside_lighting() && !env.unit_light_shadow_tag());
    assert_eq!(env.instance_light_set(19, [2300., 0., 220.]), 0);
    let sets = env.directional_sets().unwrap();
    let rows = cb1_set_rows(&sets[0], &f).unwrap();
    assert_eq!(rows[..48], day[CB1_PS..CB1_PS + 48], "set 0 rows 0..2 = environment bank CB1");
    for (a, b) in rows[48..64].chunks_exact(4).zip(day[CB1_PS + 48..CB1_PS + 64].chunks_exact(4)) {
        assert!((f32::from_le_bytes(a.try_into().unwrap()) - f32::from_le_bytes(b.try_into().unwrap())).abs() < 1e-6);
    }
    assert!(rows[64..].iter().all(|b| *b == 0));
    for (a, b) in dir(&day).iter().zip(dir(&canonical)) {
        assert!((a - b).abs() < 1e-6, "{a} {b}");
    }
    eprintln!("mid-day bytes differing from 878 canonical: {}", d.len());

    // Mid-night: only environment rows change; CB1 rows 0..2 equal the native
    // source host's own night key-light packing.
    let mut night = MapEnvironment::load(&root, ClockStart::At(TimeOfDay::Night, 0.5)).unwrap();
    night.update([2300., 220.], 0, 0.0).unwrap();
    let n = night.bank(&original, &f).unwrap();
    let dn = differing(&n, &canonical);
    assert!(!dn.is_empty() && dn.iter().all(|i| ENVIRONMENT_RANGES.iter().any(|r| r.contains(i))));
    assert_eq!(n[CB1_PS..CB1_PS + 48], original[CB1_PS..CB1_PS + 48], "night CB1 rows0..2 == native host night packing");

    // Allocated clock (noon, tick 0): day 0.5 + dawn2 0.5.
    let mut start = MapEnvironment::load(&root, ClockStart::Allocated).unwrap();
    start.update([2300., 220.], 0, 0.0).unwrap();
    let bl = start.blended().unwrap().clone();
    assert!((bl.key_power - 9.25).abs() < 1e-5 && (bl.ibl_intensity - 0.4).abs() < 1e-6 && bl.exposure_value == 4.0);
    let b0 = start.bank(&original, &f).unwrap();
    let len = dir(&b0)[..3].iter().map(|v| v * v).sum::<f32>().sqrt();
    assert!((len - 1.).abs() < 1e-5);

    // m2run6 path at 60 Hz from the allocated clock: one room biome, cycle Day,
    // the crossfade moves continuously (rows rebuilt every frame).
    let path = [[2300f32, 220.], [2820., 220.], [2820., 420.], [2300., 420.], [2300., 300.]];
    let mut k = 0u64;
    let t1 = std::time::Instant::now();
    for seg in path.windows(2) {
        for i in 0..=600 {
            let s = i as f32 / 600.;
            start.update([seg[0][0] + (seg[1][0] - seg[0][0]) * s, seg[0][1] + (seg[1][1] - seg[0][1]) * s], k, 1. / 60.).unwrap();
            k += 1;
        }
    }
    let per = t1.elapsed().as_secs_f64() * 1e6 / k as f64;
    let end = start.blended().unwrap().clone();
    eprintln!("{k} updates {per:.2} us each; {} state records; key power {} -> {}", start.transitions.len(), bl.key_power, end.key_power);
    assert!(end.key_power > bl.key_power, "day weight grows after noon tick 0");
    assert!(start.transitions.iter().all(|t| t["state"]["cycle"] == "Day" && t["state"]["biome"] == "data/hd/env/biome/act1_outdoors.json"));

    // Cottage box (cott6 at cell 4,1): entering fades in over 0.5 s; with the
    // authored flags (global lights/IBL off) terrain inputs stay outdoor.
    let mut cot = MapEnvironment::load(&root, ClockStart::At(TimeOfDay::Day, 0.5)).unwrap();
    let mut out = MapEnvironment::load(&root, ClockStart::At(TimeOfDay::Day, 0.5)).unwrap();
    let b = cot.index.visual_boxes[0].clone();
    let c = [(b.min[0] + b.max[0]) / 2., (b.min[2] + b.max[2]) / 2.];
    let outside = [b.min[0] - 10., c[1]];
    cot.update(outside, 0, 0.0).unwrap();
    out.update(outside, 0, 0.0).unwrap();
    for i in 1..=40 {
        cot.update(c, i, 1. / 60.).unwrap();
        out.update(outside, i, 1. / 60.).unwrap();
    }
    assert!(cot.transitions.iter().any(|t| t["state"]["boxes"][0]["inside"] == true));
    assert_eq!(cot.blended().unwrap(), out.blended().unwrap(), "cottage box flags keep terrain inputs outdoor");
    // 910 item 5: the cottage box (inside lighting + hope shadows authored true) is active;
    // a prop inside takes set 3 (box monster lights as secondaries), one outside set 2.
    assert_eq!(cot.active_box().unwrap().entity, b.entity);
    assert!(cot.inside_lighting() && cot.unit_light_shadow_tag());
    let inside_prop = [c[0], FOCUS_Y, c[1]];
    let far_prop = [b.max[0] + 50., FOCUS_Y, c[1]];
    assert_eq!((cot.instance_light_mask(19, inside_prop), cot.instance_light_mask(19, far_prop)), (0x33, 0x1b));
    assert_eq!((cot.instance_light_set(19, inside_prop), cot.instance_light_set(19, far_prop), out.instance_light_set(19, far_prop)), (3, 2, 0));
    let s = cot.directional_sets().unwrap();
    let powers = |v: &Vec<env::SetLight>| { let mut p: Vec<f32> = v.iter().map(|l| l.power).collect(); p.sort_by(f32::total_cmp); p };
    // Key power from the outdoor blend (the clock moved 40 frames past mid-day): ~13.5.
    let near = |a: Vec<f32>, b: [f32; 3]| a.len() == 3 && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.05);
    assert!(near(powers(&s[3]), [4., 13.5, 30.]) && near(powers(&s[2]), [4., 13.5, 30.]), "{:?} {:?}", powers(&s[3]), powers(&s[2]));
    assert!(s[0].len() == 1 && (s[0][0].power - 13.5).abs() < 0.05);
    assert!(cb1_set_rows(&s[3], &f).is_ok());
    let r = cot.receipt();
    std::fs::write(std::env::temp_dir().join("ENVIRONMENT.cpu.json"), serde_json::to_vec_pretty(&r).unwrap()).unwrap();
}

#[test]
#[ignore = "needs D2R_ROOT with the retained original sampler table"]
fn original_quality0_sampler_table_rows() {
    let t = original_quality0_sampler_table(&root()).unwrap();
    // s0 linear wrap, s1 linear clamp: 878's retained host policy equals these
    // rows except max LOD (16 here, f32::MAX there; equal for <= 16 mips).
    assert_eq!((t[0].filter, t[0].address, t[0].max_anisotropy, t[0].max_lod), (0x15, [1; 3], 1, 16.0));
    assert_eq!((t[1].filter, t[1].address, t[1].max_anisotropy, t[1].max_lod), (0x15, [3; 3], 1, 16.0));
    assert_eq!((t[3].filter, t[3].address), (0x00, [3; 3]));
    assert_eq!((t[4].filter, t[4].address, t[4].border), (0x15, [4; 3], [0.; 4]));
    assert_eq!((t[6].filter, t[6].comparison, t[7].comparison), (0x95, 5, 2));
    for r in [0usize, 1, 3, 4, 5] {
        wgpu_sampler(&t[r]).unwrap();
    }
    assert_eq!(wgpu_sampler(&t[5]).unwrap().anisotropy_clamp, 4);
    assert!(wgpu_sampler(&t[6]).is_err() && wgpu_sampler(&t[7]).is_err());
}

#[test]
#[ignore = "needs D2R_ROOT with the retained original sampler table"]
fn original_sampler_quality_selects_s0_s1_anisotropy() {
    let q0 = original_quality0_sampler_table(&root()).unwrap();
    assert_eq!(original_sampler_table_at(&root(), 0).unwrap(), q0);
    for q in 1..=MAX_SAMPLER_QUALITY {
        let t = original_sampler_table_at(&root(), q).unwrap();
        for r in 0..2 {
            assert_eq!((t[r].filter, t[r].max_anisotropy), (0x55, 1 << q));
            assert_eq!((t[r].address, t[r].min_lod, t[r].max_lod, t[r].mip_bias), (q0[r].address, q0[r].min_lod, q0[r].max_lod, q0[r].mip_bias));
            assert_eq!(wgpu_sampler(&t[r]).unwrap().anisotropy_clamp, 1 << q);
        }
        assert_eq!(&t[2..], &q0[2..], "s2..s10 do not depend on quality");
    }
    assert!(original_sampler_table_at(&root(), 5).is_err());
    assert_eq!(original_sampler_table(&root()).unwrap(), original_sampler_table_at(&root(), texture_anisotropy()).unwrap());
    assert_eq!(ORIGINAL_TEXTURE_ANISOTROPY, 4);
}

#[test]
#[ignore = "needs D2R_ROOT: CASC-extracted data/hd/env, streamed packet, pinned setter rows"]
fn blended_rows_at_the_capture_clock_are_the_pinned_rows() {
    let root = root();
    let original = streamed_bank();
    let pinned = MapSetterRows::load_retained(&root).unwrap();
    let f = t::OriginalCamera::gameplay([2300., 2., 220.]).unwrap().frame([2300., 2., 220.], 1.0);
    let setter = |r: &MapSetterRows| crate::standard_rock_component::patch_map_bank45(&original, &f, &r.sh, &r.day, &r.exposure, UNIT_LIGHT_FLAG).unwrap();
    let fl = |b: &[u8]| -> Vec<f32> { b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect() };
    let canonical = setter(&pinned);
    for (name, start) in [("day 0.5", ClockStart::At(TimeOfDay::Day, 0.5)), ("allocated", ClockStart::Allocated), ("night 0.5", ClockStart::At(TimeOfDay::Night, 0.5))] {
        let mut env = MapEnvironment::load(&root, start).unwrap();
        env.update([2300., 220.], 0, 0.0).unwrap();
        let r = env.rows().unwrap();
        let b = setter(r);
        eprintln!("{name}: day rows {:?}; setter output differs from the pinned rows' output in {} bytes", fl(&r.day[..64]), differing(&b, &canonical).len());
        if name == "day 0.5" {
            // At the capture's own clock the blended rows equal the pinned capture rows
            // (SH, ibl, key colour/power, exposure). Day row 4 differs (pinned: a captured
            // view-space direction; blended: 0), but the setter overwrites CB1[3] from its own
            // fixed world vector, so the setter output is byte-identical.
            // The exposure container is produced (zeros + scalar); the setter
            // reads only its exposure float, bytes 1552..1556.
            assert_eq!(r.sh, pinned.sh);
            assert_eq!(r.exposure[1552..1556], pinned.exposure[1552..1556]);
            assert_eq!(r.day[..64], pinned.day[..64]);
            assert_eq!(b, canonical);
        }
        // 1124 foliage key direction: the setter's fixed CB1[3] and the environment's
        // view_direction(key_world) are the same vector in the same (view.reflect) space at
        // day 0.5; away from it they differ, so the post-setter patch changes foliage there.
        let fixed = fl(&b[DIRECTION_AT..DIRECTION_AT + 16]);
        let keyed = view_direction(env.key_world().unwrap(), &f);
        let d = fixed.iter().zip(keyed).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        eprintln!("{name}: setter CB1[3] {fixed:?}, view_direction(key_world) {keyed:?}, max |d| {d:e}");
        if name == "day 0.5" {
            assert!(d < 1e-6, "{name}: {d}");
        } else {
            assert!(d > 1e-3, "{name}: the key direction must differ away from day 0.5 ({d})");
        }
    }
}

/// perf seam (ui): the run's Texture Anisotropy quality is fixed by the first read; the setter accepts the
/// same value afterwards and refuses another one or a value outside 0..4. CPU only, no game files.
#[test]
fn texture_anisotropy_is_fixed_for_the_run() {
    let q = texture_anisotropy();
    assert!(q <= MAX_SAMPLER_QUALITY);
    assert!(set_texture_anisotropy(q).is_ok());
    assert!(set_texture_anisotropy((q + 1) % (MAX_SAMPLER_QUALITY + 1)).is_err());
    assert!(set_texture_anisotropy(MAX_SAMPLER_QUALITY + 1).is_err());
    assert_eq!(texture_anisotropy(), q);
}

#[test]
fn parse_texture_anisotropy_accepts_indices_and_words() {
    for (raw, expected) in [
        ("0", Some(0)),
        ("1", Some(1)),
        ("2", Some(2)),
        ("3", Some(3)),
        ("4", Some(4)),
        ("1x", Some(0)),
        ("2X", Some(1)),
        (" 4x ", Some(2)),
        ("8x", Some(3)),
        ("16X", Some(4)),
        ("5", None),
        ("-1", None),
        ("32x", None),
        ("off", None),
    ] {
        assert_eq!(parse_texture_anisotropy(raw), expected, "{raw}");
    }
    let root = Path::new(".");
    for q in 0..=MAX_SAMPLER_QUALITY {
        let t = original_sampler_table_at(root, q).unwrap();
        let expected_filter = if q == 0 { 0x15 } else { 0x55 };
        for r in 0..2 {
            assert_eq!(t[r].max_anisotropy, 1 << q, "q={q} s{r}");
            assert_eq!(t[r].filter, expected_filter, "q={q} s{r}");
            assert_eq!(wgpu_sampler(&t[r]).unwrap().anisotropy_clamp, 1 << q, "q={q} s{r}");
        }
    }
}
