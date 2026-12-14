//! sorclight (root 2026-11-21 01:36, user zip -21: "energy shield, thunderstorm, telekinesis cast effect ball
//! over head is wrong effect"): the small star flare in the core of the light_cast_2 cast overlay.
//!
//! - SOURCE / PORT (wiki Skills/Sorceress/043-Telekinesis "Continuation - original flare plane and source
//!   exposure"; accepted packager
//!   `artifacts/synchronous-sorc101/tele126_prepare.py`, used for the accepted caster129): the two layer 7
//!   PlaneAligned flash draws (renderer 0 T_FX_Flash_Center2, renderer 1 the flare ring) have Axis0 = (0, 0, 0)
//!   and Axis1 = (0, 0, 3) or (0, 0, 1.8), rotation 0. The original mode 5 coordinate-enum-0 path (scalar and SIMD
//!   corners verified natively) gives right = -Y and up = Axis1.z * X, renderer-local (no axis remap); the axis
//!   magnitude is applied once (the accepted packet: scale (2 size, 2 size Axis1.z, 1), quaternion -90 degrees
//!   about Z).
//! - The live exporter (`export_frame_at`) builds the source-plane5 basis from cross(Axis0, Axis1), which is
//!   zero here: the frame export failed ("source-plane5 axes span no plane") and both flash draws were dropped,
//!   so the cast core showed only the glow halo and no star.
//! - star (GPU hold flare26: "24 degenerate plane draws withheld"): the program writes Axis1 as
//!   Axis1.z x the camera forward (MEASURED on the CPU with the hold camera: (-1.838, -1.498, -1.838) =
//!   3 x normalize(anchor - eye)); (0, 0, z) only appears under the identity probe camera of the first gate. The
//!   exact (0, 0, z > 0) test therefore refused every live frame. Replaced by a PORT of the original fallback
//!   branch itself: for n = Axis1, v = (dot(U, n) + 0.01) V -
//!   dot(V, n) U with U = +X, V = +Z, width = normalize(cross(n, v)), height = cross(n, width). It gives the
//!   accepted -Y / Axis1.z X for (0, 0, z), the native +X / -Z for the Ice +Y case and no primitive for the
//!   DiabFire Axis1 = 0 case. Coordinate enum 0 is the recorded mode, as for the accepted packet; the enum the
//!   fully initialized game chooses is not established (wiki). Rounding: f32 normalize instead of the
//!   original SIMD rsqrt.
//! - Off switch: `D2R_FLARE_PLANE=0` (the two draws are dropped again, zip -21 state).

pub const ENV: &str = "D2R_FLARE_PLANE";

/// ON unless `D2R_FLARE_PLANE=0`.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var(ENV).map_or(true, |v| v.trim() != "0"))
}

/// (right, up) before the rotation and the size from the original
/// fallback branch when the primary width fails; `None` = the generic basis (cross(Axis0, Axis1), cross(Axis1, right)).
pub fn zero_axis(axis0: [f32; 3], axis1: [f32; 3]) -> Option<([f32; 3], [f32; 3])> {
    zero_axis_with(on(), axis0, axis1)
}

/// A live frame whose original fallback width is valid is drawn.
pub fn kept(f: &super::ParticleFrame) -> bool {
    let Some(p) = f.side.get("source-plane5.d12") else { return false };
    let Ok(a) = super::floats::<7>(p, 0) else { return false };
    zero_axis([a[0], a[1], a[2]], [a[3], a[4], a[5]]).is_some()
}

/// Original selector-0 constant (`floatBits(0x3c23d70a)`).
const FALLBACK_BIAS: f32 = f32::from_bits(0x3c23_d70a);

/// The original reciprocal-square-root validity test of a squared length: valid only when the reciprocal is
/// finite. Zero, NaN and (HYPOTHESIS: as the approximate rsqrt instruction treats them) subnormal squares
/// are invalid.
fn rsqrt_valid(sq: f32) -> bool {
    sq.is_normal() && sq > 0.0 && (1.0 / sq.sqrt()).is_finite()
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// PORT of the original mode 5 fallback branch, coordinate enum 0: when the primary
/// width cross(Axis0, Axis1) fails the reciprocal-square-root test, the kernel takes n = Axis1, U = (1, 0, 0),
/// V = (0, 0, 1), v = (dot(U, n) + 0.01) V - dot(V, n) U, width = normalize(cross(n, v)), height = cross(n, width)
/// (the Axis1 length folded into the height once, as in the primary branch). A fallback width that fails the
/// same test is the original's NaN corners (no primitive; DiabFire layer 2 Axis1 = 0). `None` = the primary
/// branch applies (or the switch is off).
fn zero_axis_with(on: bool, axis0: [f32; 3], axis1: [f32; 3]) -> Option<([f32; 3], [f32; 3])> {
    let primary = cross(axis0, axis1);
    if !on || rsqrt_valid(dot(primary, primary)) {
        return None;
    }
    let (u, v_axis) = ([1.0f32, 0.0, 0.0], [0.0f32, 0.0, 1.0]);
    let (du, dv) = (dot(u, axis1) + FALLBACK_BIAS, dot(v_axis, axis1));
    let v = [du * v_axis[0] - dv * u[0], du * v_axis[1] - dv * u[1], du * v_axis[2] - dv * u[2]];
    let w = cross(axis1, v);
    let sq = dot(w, w);
    if !rsqrt_valid(sq) {
        return None;
    }
    let r = 1.0 / sq.sqrt();
    let width = w.map(|c| c * r);
    Some((width, cross(axis1, width)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The live basis rows (right * 2 size, up * 2 size, normal) equal the accepted packet's
    /// scale (2 size, 2 size Axis1.z, 1) x rotation(0, 0, -sqrt(.5), sqrt(.5)).
    #[test]
    fn zero_axis_plane_matches_the_accepted_packet() {
        for z in [3.0f32, 1.8] {
            let s2 = 2.0 * 0.37f32; // 2 x size
            let (rr, up) = zero_axis_with(true, [0.0; 3], [0.0, 0.0, z]).unwrap();
            let nn = super::super::norm(super::super::cross(rr, up)).unwrap();
            let live = [rr.map(|x| x * s2), up.map(|x| x * s2), nn];
            let h = 0.5f32.sqrt();
            let acc = super::super::mat(&super::super::scale([s2, s2 * z, 1.0]), &super::super::rotation([0.0, 0.0, -h, h]));
            for r in 0..3 {
                for c in 0..3 {
                    assert!((live[r][c] - acc[r * 4 + c]).abs() < 1e-6, "z {z} row {r} col {c}: live {:?} accepted {:?}", live, acc);
                }
            }
        }
    }

    /// The viewer's caster overlay inputs (`caster_fx` + `CastFx::step_at`): owner pose = the entity
    /// offset under `heading_quat(facing)`, owner velocity 0, `set_view(translate(anchor) x view)`.
    struct LiveInputs {
        name: &'static str,
        view: Option<super::super::M4>,
        anchor: [f32; 3],
        facing: [f32; 3],
    }

    fn look(anchor: [f32; 3], eye: [f32; 3], f: fn([f32; 3], [f32; 3]) -> super::super::M4) -> Option<super::super::M4> {
        let d = [anchor[0] - eye[0], anchor[1] - eye[1], anchor[2] - eye[2]];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        Some(f(eye, d.map(|c| c / l)))
    }

    /// Hold flare26: caster [481, 0, 681], camera [1023.266, 441.942, 1223.266]; a camera from
    /// the other side and a top-down one cover other forwards.
    fn hold_cameras() -> Vec<LiveInputs> {
        use crate::map_viewer::{look_to_lh, look_to_original};
        let anchor = [481.0f32, 0.0, 681.0];
        let hold = [1023.266f32, 441.942, 1223.266];
        vec![
            LiveInputs { name: "first gate (identity probe camera)", view: None, anchor, facing: [0.0, 0.0, 1.0] },
            LiveInputs { name: "hold flare26 camera (original basis)", view: look(anchor, hold, look_to_original), anchor, facing: [0.0, 0.0, 1.0] },
            LiveInputs { name: "hold flare26 camera (lh basis), facing -Z", view: look(anchor, hold, look_to_lh), anchor, facing: [-0.0, 0.0, -1.0] },
            LiveInputs { name: "camera from -X, facing +X", view: look(anchor, [-100.0, 300.0, 600.0], look_to_original), anchor, facing: [1.0, 0.0, 0.0] },
            LiveInputs { name: "top-down camera", view: look(anchor, [481.0, 500.0, 681.01], look_to_original), anchor, facing: [0.0, 0.0, 1.0] },
        ]
    }

    /// GATE star (replaces the flare gate, which ran only the identity probe camera):
    /// the live light_cast_2 caster overlay (Telekinesis cast pack; Energy Shield and Thunder Storm share the
    /// program) under the caster_fx instance profile and the viewer's inputs for several cameras. Every
    /// drawn frame of the two layer 7 PlaneAligned flash records (renderers 0 / 1) has Axis0 = 0, rotation 0
    /// and |Axis1| = 3 or 1.8 (SOURCE values, wiki Continuation). The predicate is the one
    /// `CastFx::draw` applies (`!degenerate_plane5 || kept`): every flash frame must pass it and
    /// export (`export_frame_at`) with a plane normal along Axis1, for every camera.
    /// `D2R_FLARE_PLANE=0` (zip -21 state) fails the test.
    #[test]
    #[ignore = "packs the installed Telekinesis cast entry (D2R_ROOT) and runs light_cast_2 live"]
    fn live_cast_overlay_draws_the_two_flash_planes() {
        use super::super::cast::{CastSorc, EXTRACTED};
        use super::super::native_particles::NativeEffect;
        use d2r_particles::pvm::runtime::ViewInput;
        use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
        use std::path::{Path, PathBuf};
        let repo = std::env::var("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let read = |rel: &str| d2r_assets::gamefiles::read_under(&repo.join(EXTRACTED), rel).map_err(|e| format!("{rel}: {e}"));
        let cp = super::super::castapi::plan_of(&read, 43).unwrap().caster.expect("Telekinesis castoverlay");
        assert_eq!(cp.overlay.to_ascii_lowercase(), "light_cast_2");
        let dir = std::env::temp_dir().join(format!("flare-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
        let src = d2r_assets::prepared::ExtractedRoots(vec![repo.join(EXTRACTED)]);
        let entry = cache.ensure(&CastSorc(vec![43]), &src).unwrap();
        // The player's caster overlay bundle (key `1137cast<overlay>`, caster pack spec) must exist: a missile or clip
        // plan with the same program must not replace it (reg watch 2026-11-22, monfx part 3).
        // The entry holds the bundle as a folder or, since cpack, as one in-entry pack `fx-<key>.pack`.
        let bundle = entry.dir.join("bundles").join(format!("fx-{}", cp.bundle_key()));
        let pack = entry.dir.join("bundles").join(format!("fx-{}.pack", cp.bundle_key()));
        assert!(bundle.is_dir() || pack.is_file(), "the caster overlay bundle {} (folder or .pack) is missing (the program was packed under another plan's key)", bundle.display());
        let effect = super::super::ParticleEffect::load(&cp.program, &bundle, &entry.dir).unwrap();
        let ne = NativeEffect::load(&repo.join(EXTRACTED), effect.clone()).unwrap();
        let flash: Vec<usize> = ne.configs.iter().enumerate().filter(|(_, c)| c.layer == 7 && c.renderer <= 1 && c.plane5).map(|(i, _)| i).collect();
        let renderers: std::collections::BTreeSet<u64> = flash.iter().map(|&i| ne.configs[i].renderer).collect();
        assert_eq!(renderers.len(), 2, "layer 7 renderers 0 and 1 have PlaneAligned records: {:?}", ne.configs.iter().map(|c| (c.layer, c.renderer, c.mode, c.plane5)).collect::<Vec<_>>());
        let proj = super::super::ident();
        let mut failures = Vec::new();
        for live in hold_cameras() {
            let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: d2r_particles::pvm::set::root_word_policy(&cp.program, 0) }, slot_rule: SlotRule::Native, effect_id: 1, native_axes: true, ..Default::default() };
            let mut inst = super::super::cast::new_instance(ne.program.clone(), cfg).unwrap();
            let view = live.view.unwrap_or_else(super::super::ident);
            if let Some(v) = live.view {
                inst.set_view(ViewInput { view: super::super::mat(&super::super::translate(live.anchor), &v) });
            }
            let q = super::super::diablo::heading_quat(live.facing);
            let (mut drawn, mut withheld_before, mut kept, mut exported) = (0usize, 0usize, 0usize, 0usize);
            let mut lengths = std::collections::BTreeSet::new();
            let mut sample = None;
            for k in 0..120 {
                inst.set_owner_velocity([0.0; 3]);
                inst.set_owner_pose(cp.offset, q);
                inst.set_effect_running((k as f32) / 60.0 < 0.96666676);
                inst.tick_frame(1.0 / 60.0).unwrap();
                let frames = ne.frames(&inst).unwrap();
                for &i in &flash {
                    let f = &frames[i];
                    if f.sample[304..308] == [0; 4] {
                        continue;
                    }
                    drawn += 1;
                    let a = super::super::floats::<7>(f.side.get("source-plane5.d12").unwrap(), 0).unwrap();
                    assert_eq!([a[0], a[1], a[2], a[6]], [0.0; 4], "{}: Axis0 and the rotation (frame {k}, record {i})", live.name);
                    let axis1 = [a[3], a[4], a[5]];
                    lengths.insert((dot(axis1, axis1).sqrt() * 1000.0).round() as i64);
                    sample.get_or_insert(axis1);
                    withheld_before += super::super::diablo::degenerate_plane5(f) as usize;
                    // The predicate of CastFx::draw.
                    let live_kept = !super::super::diablo::degenerate_plane5(f) || super::kept(f);
                    kept += live_kept as usize;
                    if live_kept && super::super::export_frame_at(&effect.records[i], f, &super::super::ident(), &view, &proj, [1920, 1080]).is_ok() {
                        exported += 1;
                        let (w, h) = zero_axis([a[0], a[1], a[2]], axis1).unwrap();
                        let n = cross(w, h);
                        let c = cross(n, axis1);
                        assert!(dot(c, c).sqrt() < 1e-4 * dot(n, n).sqrt() * dot(axis1, axis1).sqrt(), "{}: plane normal along Axis1 (frame {k}, record {i})", live.name);
                    }
                }
            }
            eprintln!("STAR {}: {} flash records, {drawn} drawn frames, |Axis1| x 1000 {lengths:?}, first Axis1 {sample:?}, former rule withheld {withheld_before}, kept by the live draw predicate {kept}, exported {exported}", live.name, flash.len());
            if drawn == 0 || lengths.iter().copied().collect::<Vec<_>>() != vec![1800, 3000] || withheld_before != drawn || (kept, exported) != (drawn, drawn) {
                failures.push(format!("{}: drawn {drawn}, |Axis1| {lengths:?}, withheld before {withheld_before}, kept {kept}, exported {exported}", live.name));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(failures.is_empty(), "flash frames not kept by the live draw: {failures:#?}");
    }

    #[test]
    fn original_fallback_cases() {
        let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
        // Switch off: the primary branch only.
        assert!(zero_axis_with(false, [0.0; 3], [0.0, 0.0, 3.0]).is_none());
        // A valid primary width: no fallback.
        assert!(zero_axis_with(true, [1.0, 0.0, 0.0], [0.0, 0.0, 3.0]).is_none());
        // Telekinesis Geometry (identity camera): width -Y, height Axis1.z X (the accepted packet).
        for z in [3.0f32, 1.8] {
            let (w, h) = zero_axis_with(true, [0.0; 3], [0.0, 0.0, z]).unwrap();
            assert!(close(w, [0.0, -1.0, 0.0]) && close(h, [z, 0.0, 0.0]), "z {z}: {w:?} {h:?}");
        }
        // Ice impact layers 24 / 25 (native scalar and SIMD corners): Axis1 +Y -> width +X, height -Z.
        let (w, h) = zero_axis_with(true, [0.0; 3], [0.0, 1.0, 0.0]).unwrap();
        assert!(close(w, [1.0, 0.0, 0.0]) && close(h, [0.0, 0.0, -1.0]), "{w:?} {h:?}");
        // Axis0 parallel to Axis1: the primary cross is zero as well.
        assert!(zero_axis_with(true, [0.0, 0.0, 0.1], [0.0, 0.0, 3.0]).is_some());
        // DiabFire layer 2 (Axis0 +Y, Axis1 0): the native kernel writes NaN corners: no primitive.
        assert!(zero_axis_with(true, [0.0, 1.0, 0.0], [0.0; 3]).is_none());
        // The live hold camera (CPU probe): width and height span the plane normal to Axis1, |height| = |Axis1|.
        let a1 = [-1.8379638f32, -1.4979243, -1.8379638];
        let (w, h) = zero_axis_with(true, [0.0; 3], a1).unwrap();
        assert!((dot(w, w) - 1.0).abs() < 1e-5 && dot(w, a1).abs() < 1e-5 && dot(h, a1).abs() < 1e-4 && dot(h, w).abs() < 1e-5);
        assert!((dot(h, h).sqrt() - 3.0).abs() < 1e-4, "{h:?}");
    }

    /// The native mode 5 kernels (scalar and SIMD agree; coordinate enum word 0;
    /// Orientation) on the live Axis1 values of the
    /// CPU probe (hold camera 3 and 1.8, a camera from -X, a top-down camera); position 0, size 1, rotation 0.
    /// Corner order (-,-), (+,-), (+,+), (-,+) in (width, height). The port reproduces every corner.
    #[test]
    fn native_corners_of_the_live_axis() {
        let cases: [([f32; 3], [[f32; 3]; 4]); 4] = [
            ([-1.8379638, -1.4979243, -1.8379638], [[1.7706603, 0.8628835, -2.4739027], [2.4748619, -0.86996394, -1.765849], [-1.7706603, -0.8628835, 2.4739027], [-2.4748619, 0.86996394, 1.765849]]),
            ([-1.1027783, -0.89875466, -1.1027783], [[0.922779, 0.86287546, -1.626015], [1.6256894, -0.869969, -0.9166722], [-0.922779, -0.86287546, 1.626015], [-1.6256894, 0.869969, 0.9166722]]),
            ([2.645401, -1.3659557, 0.36880806], [[0.037068635, 0.8909549, 3.0339453], [-0.8649104, -0.8897021, 2.9086697], [-0.037068635, -0.8909549, -3.0339453], [0.8649104, 0.8897021, -2.9086697]]),
            ([0.0, -3.0, -6.0058595e-5], [[1.0179993, -5.9937283e-5, 2.9939404], [-0.98196477, -6.0177746e-5, 3.005952], [-1.0179993, 5.9937283e-5, -2.9939404], [0.98196477, 6.0177746e-5, -3.005952]]),
        ];
        for (a1, native) in cases {
            let (w, h) = zero_axis_with(true, [0.0; 3], a1).unwrap();
            for (k, (sw, sh)) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
                let c: [f32; 3] = std::array::from_fn(|i| sw * w[i] + sh * h[i]);
                assert!((0..3).all(|i| (c[i] - native[k][i]).abs() < 1e-5), "Axis1 {a1:?} corner {k}: port {c:?}, native {:?}", native[k]);
            }
        }
    }

    /// CPU diagnostic: every prepared program with source-plane5 records, run live like
    /// the viewer (instance profile of `cast::new_instance`, owner at the origin, view
    /// translate(anchor) x camera) under the cameras of `hold_cameras`; per plane5 record the drawn frames whose
    /// primary cross fails (= the exporter's former "axes span no plane" drop) and whether the fallback now
    /// yields a plane. Input: `D2R_AUDIT` = TSV (program, bundle, entry dir, cache kind); `D2R_AUDIT_EXTRACTED` = another
    /// root of the installed files.
    #[test]
    #[ignore = "reads the prepared cache list D2R_AUDIT and the installed programs (D2R_ROOT or D2R_AUDIT_EXTRACTED)"]
    fn audit_live_fallback_frames() {
        use super::super::native_particles::NativeEffect;
        use d2r_particles::pvm::runtime::ViewInput;
        use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
        use std::path::{Path, PathBuf};
        let repo = std::env::var("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let list = std::fs::read_to_string(std::env::var("D2R_AUDIT").expect("D2R_AUDIT")).unwrap();
        // D2R_AUDIT_EXTRACTED: another root of the installed files (programs not in the repo extraction).
        let extracted = std::env::var("D2R_AUDIT_EXTRACTED").map(PathBuf::from).unwrap_or_else(|_| repo.join(super::super::cast::EXTRACTED));
        for line in list.lines().filter(|l| !l.trim().is_empty()) {
            let cols: Vec<&str> = line.split('\t').collect();
            let (program, bundle, entry, kind) = (cols[0], Path::new(cols[1]), Path::new(cols[2]), cols[3]);
            let ne = match super::super::ParticleEffect::load(program, bundle, entry).and_then(|e| NativeEffect::load(&extracted, e)) {
                Ok(ne) => ne,
                Err(e) => {
                    eprintln!("AUDIT {kind} {program}: not run live here: {e}");
                    continue;
                }
            };
            let plane: Vec<usize> = ne.configs.iter().enumerate().filter(|(_, c)| c.plane5).map(|(i, _)| i).collect();
            let duration = ne.effect.duration.clamp(0.5, 4.0);
            let ticks = (duration * 60.0).ceil() as usize + 60;
            for live in hold_cameras() {
                let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: d2r_particles::pvm::set::root_word_policy(program, 0) }, slot_rule: SlotRule::Native, effect_id: 1, native_axes: true, ..Default::default() };
                let mut inst = match super::super::cast::new_instance(ne.program.clone(), cfg) {
                    Ok(i) => i,
                    Err(e) => {
                        eprintln!("AUDIT {kind} {program}: instance: {e:?}");
                        break;
                    }
                };
                if let Some(v) = live.view {
                    inst.set_view(ViewInput { view: super::super::mat(&super::super::translate(live.anchor), &v) });
                }
                let q = super::super::diablo::heading_quat(live.facing);
                let mut rows: std::collections::BTreeMap<usize, (usize, usize, usize, Option<[f32; 7]>)> = Default::default();
                let mut error = None;
                for k in 0..ticks {
                    inst.set_owner_velocity([0.0; 3]);
                    inst.set_owner_pose([0.0; 3], q);
                    inst.set_effect_running((k as f32) / 60.0 < duration);
                    if let Err(e) = inst.tick_frame(1.0 / 60.0) {
                        error = Some(format!("{e:?}"));
                        break;
                    }
                    let frames = match ne.frames(&inst) {
                        Ok(f) => f,
                        Err(e) => {
                            error = Some(format!("{e:?}"));
                            break;
                        }
                    };
                    for &i in &plane {
                        let f = &frames[i];
                        if f.sample[304..308] == [0; 4] {
                            continue;
                        }
                        let Some(p) = f.side.get("source-plane5.d12") else { continue };
                        let a = super::super::floats::<7>(p, 0).unwrap();
                        let r = rows.entry(i).or_default();
                        r.0 += 1;
                        if super::super::diablo::degenerate_plane5(f) {
                            if zero_axis_with(true, [a[0], a[1], a[2]], [a[3], a[4], a[5]]).is_some() {
                                r.1 += 1;
                                r.3.get_or_insert(a);
                            } else {
                                r.2 += 1;
                            }
                        }
                    }
                }
                let hits: Vec<String> = rows
                    .iter()
                    .filter(|(_, r)| r.1 + r.2 > 0)
                    .map(|(i, r)| format!("record {i} (layer {} renderer {}): drawn {}, fallback plane {}, no plane {}, first fallback input {:?}", ne.configs[*i].layer, ne.configs[*i].renderer, r.0, r.1, r.2, r.3))
                    .collect();
                let drawn: usize = rows.values().map(|r| r.0).sum();
                let tail = if hits.is_empty() { ", none with a zero primary cross".to_string() } else { format!("; {}", hits.join("; ")) };
                eprintln!("AUDIT {kind} {program} [{}]: {} plane5 records, {drawn} drawn plane5 frames{tail}{}", live.name, plane.len(), error.map(|e| format!(" (stopped: {e})")).unwrap_or_default());
            }
        }
    }

    /// The live particle count and phase of the Ice impact
    /// plane layers 24 / 25 (fx_ice_freeze_explode_center), run like the viewer (instance profile of
    /// `cast::new_instance`, owner at the origin) under the hold flare26 camera. Per 60 Hz tick from the
    /// effect start: the enabled records of layers 24 / 25 (renderer, particle slot), their size words and position.
    /// Input: `D2R_PHASE` = TSV line (program, bundle, entry dir, cache kind) as for `D2R_AUDIT`.
    /// `D2R_PHASE_ALL=1` takes every record of the program instead of
    /// layers 24 / 25 and prints one summary line per record: first / last drawn tick, size range (the first size
    /// word), the local height range and the horizontal distance from the owner at the first and last drawn tick.
    #[test]
    #[ignore = "reads the prepared cache entry D2R_PHASE and the installed program (D2R_ROOT or D2R_AUDIT_EXTRACTED)"]
    fn phase_of_the_ice_impact_plane() {
        use super::super::native_particles::NativeEffect;
        use d2r_particles::pvm::runtime::ViewInput;
        use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
        use std::path::{Path, PathBuf};
        let repo = std::env::var("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let line = std::fs::read_to_string(std::env::var("D2R_PHASE").expect("D2R_PHASE")).unwrap();
        let cols: Vec<&str> = line.lines().next().unwrap().split('\t').collect();
        let (program, bundle, entry) = (cols[0], Path::new(cols[1]), Path::new(cols[2]));
        let extracted = std::env::var("D2R_AUDIT_EXTRACTED").map(PathBuf::from).unwrap_or_else(|_| repo.join(super::super::cast::EXTRACTED));
        let ne = super::super::ParticleEffect::load(program, bundle, entry).and_then(|e| NativeEffect::load(&extracted, e)).expect("program");
        let all = std::env::var("D2R_PHASE_ALL").is_ok_and(|v| v == "1");
        // `D2R_SMOKEFADE=<layer>` also prints, per 60 Hz tick, the mean
        // colour / alpha and the fade / exposure / remap cursors of that layer's drawn records (with D2R_PHASE_ALL=1).
        let colour_layer: Option<usize> = std::env::var("D2R_SMOKEFADE").ok().and_then(|v| v.parse().ok());
        if let Some(l) = colour_layer {
            for (i, c) in ne.configs.iter().enumerate().filter(|(_, c)| c.layer == l) {
                let r = &ne.effect.records[i];
                eprintln!("SMOKEFADE record {i} layer {l}: additive {} physical {} ps {} folder {} textures {:?}", r.additive, r.physical, r.ps.2, r.folder.display(), ne.effect.textures.get(i));
            }
        }
        let wanted: Vec<usize> = ne.configs.iter().enumerate().filter(|(_, c)| all || c.layer == 24 || c.layer == 25).map(|(i, _)| i).collect();
        // Per record (first tick, last tick, drawn ticks, size min, size max, y min, y max).
        let mut per: std::collections::BTreeMap<usize, (usize, usize, usize, f32, f32, f32, f32, f32, f32)> = Default::default();
        let slots: Vec<String> = wanted.iter().map(|&i| format!("record {i} layer {} renderer {} particle {} plane5 {}", ne.configs[i].layer, ne.configs[i].renderer, ne.configs[i].particle, ne.configs[i].plane5)).collect();
        eprintln!("PHASE {program}: duration {:.3} s; layer 24 / 25 record slots: {slots:?}", ne.effect.duration);
        assert!(!wanted.is_empty(), "no layer 24 / 25 records");
        let live = hold_cameras().into_iter().nth(1).unwrap();
        let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: d2r_particles::pvm::set::root_word_policy(program, 0) }, slot_rule: SlotRule::Native, effect_id: 1, native_axes: true, ..Default::default() };
        let mut inst = super::super::cast::new_instance(ne.program.clone(), cfg).expect("instance");
        inst.set_view(ViewInput { view: super::super::mat(&super::super::translate(live.anchor), &live.view.unwrap()) });
        let q = super::super::diablo::heading_quat(live.facing);
        let duration = ne.effect.duration.clamp(0.5, 4.0);
        let (mut first, mut last, mut most) = (None, None, 0usize);
        for k in 0..((duration * 60.0).ceil() as usize + 60) {
            inst.set_owner_velocity([0.0; 3]);
            inst.set_owner_pose([0.0; 3], q);
            inst.set_effect_running((k as f32) / 60.0 < duration);
            inst.tick_frame(1.0 / 60.0).expect("tick");
            let frames = ne.frames(&inst).expect("frames");
            let on: Vec<String> = wanted
                .iter()
                .filter(|&&i| frames[i].sample[304..308] != [0; 4])
                .map(|&i| {
                    let f = &frames[i];
                    let pos = super::super::floats::<4>(&f.sample, 0).unwrap();
                    let sc = super::super::floats::<4>(&f.sample, 16).unwrap();
                    let r = pos[0].hypot(pos[2]);
                    let e = per.entry(i).or_insert((k, k, 0, f32::MAX, f32::MIN, f32::MAX, f32::MIN, r, r));
                    *e = (e.0, k, e.2 + 1, e.3.min(sc[0]), e.4.max(sc[0]), e.5.min(pos[1]), e.6.max(pos[1]), e.7, r);
                    format!("L{} r{} p{} size [{:.3}, {:.3}] pos [{:.2}, {:.2}, {:.2}]", ne.configs[i].layer, ne.configs[i].renderer, ne.configs[i].particle, sc[0], sc[1], pos[0], pos[1], pos[2])
                })
                .collect();
            if let Some(l) = colour_layer {
                // The drawn records of layer `l` this tick, raw sample fields of live_particles FIELDS (sample offset
                // = 48 + raw): Color.Color 64, MonsterFade.Fade 152, Exposure.ExposureMultiplier 156,
                // Exposure.PhysicalIntensity 160, GradientRemap.GradientCursor 168, AlphaRemap.AlphaCursor 248.
                let f = |s: &[u8], raw: usize| f32::from_le_bytes(s[48 + raw..52 + raw].try_into().unwrap());
                let rows: Vec<[f32; 9]> = wanted
                    .iter()
                    .filter(|&&i| ne.configs[i].layer == l && frames[i].sample[304..308] != [0; 4])
                    .map(|&i| {
                        let s = &frames[i].sample;
                        [f(s, 64), f(s, 68), f(s, 72), f(s, 76), f(s, 152), f(s, 156), f(s, 160), f(s, 168), f(s, 248)]
                    })
                    .collect();
                if !rows.is_empty() {
                    let n = rows.len() as f32;
                    let mean: [f32; 9] = std::array::from_fn(|c| rows.iter().map(|r| r[c]).sum::<f32>() / n);
                    let amin = rows.iter().map(|r| r[3]).fold(f32::MAX, f32::min);
                    let amax = rows.iter().map(|r| r[3]).fold(f32::MIN, f32::max);
                    eprintln!(
                        "SMOKEFADE layer {l} tick {k} (t {:.3} s): {} drawn; mean Color.Color [{:.3}, {:.3}, {:.3}, {:.3}] (alpha min {amin:.3} max {amax:.3}); Fade {:.3}; ExposureMultiplier {:.3}; PhysicalIntensity {:.3}; GradientCursor {:.3}; AlphaCursor {:.3}",
                        (k + 1) as f32 / 60.0, rows.len(), mean[0], mean[1], mean[2], mean[3], mean[4], mean[5], mean[6], mean[7], mean[8]
                    );
                }
            }
            if !on.is_empty() {
                first.get_or_insert(k);
                last = Some(k);
                most = most.max(on.len());
                if !all {
                    eprintln!("PHASE tick {k} (t {:.3} s): {} drawn: {}", (k + 1) as f32 / 60.0, on.len(), on.join("; "));
                }
            }
        }
        for (i, (a, b, n, s0, s1, y0, y1, r0, r1)) in &per {
            let c = &ne.configs[*i];
            eprintln!(
                "PHASE record {i} layer {} renderer {} particle {} plane5 {}: drawn ticks {a}..{b} (t {:.3} .. {:.3} s, {n} ticks), size {s0:.3} .. {s1:.3}, local y {y0:.2} .. {y1:.2}, horizontal radius first {r0:.2} last {r1:.2}",
                c.layer, c.renderer, c.particle, c.plane5, (*a + 1) as f32 / 60.0, (*b + 1) as f32 / 60.0
            );
        }
        eprintln!("PHASE summary: {} drawn from tick {first:?} to {last:?}, at most {most} records at once", if all { "all records" } else { "layers 24 / 25" });
    }

    /// IB1 (root 10:17): the Ice Bolt impact's particle light (fx_ice_arrow_explode, GeometryLight) as the viewer runs
    /// the hit unit (cast `fx_of_unit`: native seed, missile clock = missiles.txt iceexplode Range 16 at 25 Hz,
    /// hitend host profile, owner pose = the entity offset (0, 5, 1.5) of ice_arrow_explode.json, draw world =
    /// translate(contact), contact at the floor). Prints per 60 Hz tick the live lights (height over the contact,
    /// power, range, steepness) and the original shading terms of the point loop (record +0C = power x 1/(4 pi),
    /// exponent = 8 x steepness, attenuation max(1 - (d/r)^e, 0)^2 / (1 + 0.09290304 d^2), N.L with an up normal) on
    /// flat ground 1 unit from the contact and under the light. The record is the original one; the height is what
    /// this probe measures.
    #[test]
    #[ignore = "reads the installed Ice Bolt impact program (D2R_ROOT/.local/extracted)"]
    fn ice_impact_light_ground_terms() {
        use super::super::diablo::{heading_quat, CLASSIC_HZ};
        use crate::map_particle_lights::{light_renderers, light_samples, M4};
        use d2r_particles::pvm::{set::root_word_policy, EffectProgram, InstanceConfig, SeedPolicy, SlotRule};
        use std::path::{Path, PathBuf};
        use std::sync::Arc;
        const P: &str = "data/hd/vfx/particles/missiles/Ice_IceArrowExplode/fx_ice_arrow_explode.particles";
        let repo = std::env::var("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let bytes = d2r_assets::gamefiles::read_under(&repo.join(".local/extracted"), P).unwrap();
        let program = Arc::new(EffectProgram::bind(&bytes).unwrap());
        let plans = d2r_particles::pvm::capture::plan(&program).unwrap();
        let renderers = light_renderers(&program, &plans).unwrap();
        eprintln!("IB1L renderers {renderers:?}");
        let mut cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: root_word_policy(P, 0) }, slot_rule: SlotRule::Native, effect_id: 1, missile_frames: Some((16.0, CLASSIC_HZ)), native_axes: true, ..Default::default() };
        super::super::hitend::impact_host(P, &mut cfg);
        let mut inst = super::super::cast::new_instance(program.clone(), cfg).unwrap();
        let contact = [100f32, 0., 50.];
        let offset = [0f32, 5., 1.5];
        let world: M4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., contact[0], contact[1], contact[2], 1.];
        let q = heading_quat([0., 0., 1.]);
        let terms = |l: &crate::map_particle_lights::LightSample, g: [f32; 3]| {
            let d = [l.position[0] - g[0], l.position[1] - g[1], l.position[2] - g[2]];
            let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let att = (1. - (dist / l.range).powf(8. * l.steepness)).max(0.).powi(2) / (1. + 0.092_903_04 * dist * dist);
            let ndl = (d[1] / dist.max(1e-6)).max(0.);
            (dist, att, ndl, l.power * f32::from_bits(0x3DA2_F983) * att * ndl)
        };
        let mut seen = 0usize;
        for k in 0..60 {
            inst.set_owner_velocity([0.; 3]);
            inst.set_owner_pose(offset, q);
            inst.tick_frame(1. / 60.).unwrap();
            let s = light_samples(&inst, &plans, &renderers, &world);
            seen = seen.max(s.len());
            for l in &s {
                let h = l.position[1] - contact[1];
                let (d1, a1, n1, e1) = terms(l, [contact[0] + 1., contact[1], contact[2]]);
                let (d0, a0, n0, e0) = terms(l, [l.position[0], contact[1], l.position[2]]);
                eprintln!(
                    "IB1L tick {k:2} L{} r{} p{} h {h:.3} dxz ({:.3},{:.3}) power {:.1} range {} steep {} rgb {:?} | 1u: d {d1:.3} att {a1:.4} ndl {n1:.4} E {e1:.2} | under: d {d0:.3} att {a0:.4} ndl {n0:.4} E {e0:.2}",
                    l.layer, l.renderer, l.particle, l.position[0] - contact[0], l.position[2] - contact[2], l.power, l.range, l.steepness, l.color
                );
            }
        }
        eprintln!("IB1L most lights at once {seen}");
        assert!(seen >= 1, "the impact program has a live particle light");
    }
}
