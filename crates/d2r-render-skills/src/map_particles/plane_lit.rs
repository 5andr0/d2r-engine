//! campfire: vertex normal and tangent of a LIT plane-aligned quad (BillboardingMode 5, `source-plane5.d12`).
//!
//! Finding (CPU, 2026-11-22): the lit PS reads the quad's VFX76 normal (16) and tangent (28). Lit mode-0 quads get
//! the native NormalBend corners (`record_normal_bend`). A lit mode-5 quad kept the packed quad vertex: normal
//! (0, 0, -1) and an all-zero tangent (w = 0). The Rogue Encampment bonfire's two smoke cards (layers 6 and 10,
//! FastLit, NormalWrap 0.931, NormalBend 0.571) are the only lit records of that program.
//!
//! cleanup (STATIC) derived the following rule from the original
//! mode-5 vertex writer:
//! P = raw Axis1, A = normalize(sign (Axis0 x P)) (fallback `zero_axis`), B = sign (P x A), R = cA - sB,
//! U = cB + sA, r^ = normalize(R), u^ = normalize(U), sign = +1 (the image's table value).
//! - factor 0: N = P on all corners, T = (R, 1).
//! - factor f: t = min(f, 0.99), s' = 1 - t, k = 1 / sqrt(2 t^2 + s'^2);
//!   N(u,v) = k (s' P + t (u r^ + v u^)), T(u,v) = (k (s' r^ - t (u v u^ + u P)), 1). No rotation after.
//! Corners (u, v) in `normal_bend::CORNERS` order (the same order as mode 0). The effect-space vectors go into quad
//! space through the inverse of the exporter's basis rows. UNRESOLVED: the runtime writer of the sign index (+1
//! taken), the three other writer variants (read by constants only).
//! `D2R_PLANE_LIT=0` keeps the former vertex (off switch).
use super::*;
use d2r_particles::normal_bend::{Corner, CORNERS, MAX_FACTOR};

/// `D2R_DIAG=1`: console lines for the lit plane5 records of the bonfire program (selection, export, bend);
/// the first 3 and every 120th per (stage, record). Off by default.
pub fn diag(key: &str, record: usize, stage: &str, msg: impl FnOnce() -> String) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static SEEN: std::sync::Mutex<BTreeMap<(String, usize), usize>> = std::sync::Mutex::new(BTreeMap::new());
    if !*ON.get_or_init(|| std::env::var("D2R_DIAG").is_ok_and(|v| v == "1")) || !key.contains("rogue_bonfire") {
        return;
    }
    let n = {
        let mut m = SEEN.lock().unwrap();
        let c = m.entry((stage.to_string(), record)).or_insert(0);
        *c += 1;
        *c
    };
    if n <= 3 || n % 120 == 0 {
        println!("906 diag {stage} record {record} #{n}: {}", msg());
    }
}

/// DIAGNOSTIC ONLY (`D2R_DIAG_GAIN=<factor>`, default off; not a look setting): multiplies the stream colour
/// rgb of the bonfire's lit plane5 records, to prove in one run whether the card reaches the colour target.
pub fn gain(key: &str, rec: &ParticleRecord, stream: &mut [u8]) {
    static GAIN: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    let Some(g) = *GAIN.get_or_init(|| std::env::var("D2R_DIAG_GAIN").ok().and_then(|v| v.parse().ok())) else { return };
    if !key.contains("rogue_bonfire") || !rec.files.contains_key("source-plane5.d12") {
        return;
    }
    for i in 0..3 {
        let at = 64 + i * 4;
        let v = f32::from_le_bytes(stream[at..at + 4].try_into().unwrap()) * g;
        stream[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_PLANE_LIT").map_or(true, |v| v != "0"))
}

/// Corners of a lit plane5 record at frame `fr`; `None` when the record is unlit, not plane5, has zero size, or the
/// switch is off. Zero-area planes are `None` too (the exporter skips their draw).
pub fn corners(rec: &ParticleRecord, fr: &ParticleFrame) -> Result<Option<[Corner; 4]>> {
    if !on() {
        return Ok(None);
    }
    let (Some(lit), Some(p)) = (rec.files.get("source-lit.d12"), fr.side.get("source-plane5.d12")) else { return Ok(None) };
    let sc: [f32; 4] = floats(&fr.sample[..], 16)?;
    let extents = match fr.side.get(PLANE5_SIZE2D) {
        Some(bytes) => floats::<2>(bytes, 0)?.map(|half_extent| 2. * half_extent),
        None => [sc[0]; 2],
    };
    corners_from_extents(lit, floats::<7>(p, 0)?, extents)
}

/// [`corners`] from its inputs with uniform square scale `sc0`.
pub fn corners_from(lit: &[u8], a: [f32; 7], sc0: f32) -> Result<Option<[Corner; 4]>> {
    corners_from_extents(lit, a, [sc0, sc0])
}

/// [`corners`] from its inputs: the `source-lit.d12` words, the `source-plane5` words
/// (`Axis0`, `Axis1`, angle), and the exported quad `[width, height]` extents.
pub fn corners_from_extents(lit: &[u8], a: [f32; 7], [width, height]: [f32; 2]) -> Result<Option<[Corner; 4]>> {
    need(lit.len() == 24 && &lit[..8] == b"D2LIT001", "source-lit sidecar")?;
    let factor = if u32_at(lit, 16)? != 0 { floats::<1>(lit, 20)?[0] } else { 0. };
    if width == 0. || height == 0. {
        return Ok(None);
    }
    // export_frame_at plane5 branch, same arithmetic (basis before the angle).
    let (rr, up) = match flare::zero_axis([a[0], a[1], a[2]], [a[3], a[4], a[5]]) {
        Some(b) => b,
        None => {
            let Ok(rr) = norm(cross([a[0], a[1], a[2]], [a[3], a[4], a[5]])) else { return Ok(None) };
            (rr, cross([a[3], a[4], a[5]], rr))
        }
    };
    let (c, s) = ((a[6] as f64).cos() as f32, (a[6] as f64).sin() as f32);
    let rr_t: [f32; 3] = std::array::from_fn(|i| (rr[i] as f64 * c as f64 - up[i] as f64 * s as f64) as f32);
    let up_t: [f32; 3] = std::array::from_fn(|i| (up[i] as f64 * c as f64 + rr[i] as f64 * s as f64) as f32);
    let Ok(nn) = norm(cross(rr_t, up_t)) else { return Ok(None) };
    // Effect-space corners: A, B unit vectors of the unrotated basis, C = A x B; the exporter's rotation turns
    // right towards -up, i.e. by -angle about C in billboard's sense.
    // The original mode-5 writer (STATIC): normal from the raw Axis1, tangent with the s' weight and no normalize.
    let p = [a[3], a[4], a[5]];
    let corners: [Corner; 4] = if factor == 0. {
        [Corner { normal: p, tangent: [rr_t[0], rr_t[1], rr_t[2], 1.] }; 4]
    } else {
        let unit = |v: [f32; 3]| norm(v).unwrap_or([0.; 3]);
        let (rh, uh) = (unit(rr_t), unit(up_t));
        let t = factor.min(MAX_FACTOR);
        let sp = 1. - t;
        let k = 1. / (2. * t * t + sp * sp).sqrt();
        CORNERS.map(|(u, v)| Corner {
            normal: std::array::from_fn(|i| k * (sp * p[i] + t * (u * rh[i] + v * uh[i]))),
            tangent: {
                let x: [f32; 3] = std::array::from_fn(|i| k * (sp * rh[i] - t * (u * v * uh[i] + u * p[i])));
                [x[0], x[1], x[2], 1.]
            },
        })
    };
    // local = effect * inverse(tr3), tr3 rows = rr_t*width, up_t*height, nn (row vectors), matching export_camera_into.
    let m: [[f64; 3]; 3] = [rr_t.map(|x| x as f64 * width as f64), up_t.map(|x| x as f64 * height as f64), nn.map(|x| x as f64)];
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if !det.is_finite() || det == 0. {
        return Ok(None);
    }
    let co = |r: usize, c: usize| {
        let (r0, r1) = ((r + 1) % 3, (r + 2) % 3);
        let (c0, c1) = ((c + 1) % 3, (c + 2) % 3);
        m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]
    };
    let local = |v: [f32; 3]| -> [f32; 3] { std::array::from_fn(|j| ((0..3).map(|i| v[i] as f64 * co(j, i)).sum::<f64>() / det) as f32) };
    Ok(Some(corners.map(|k| {
        let t = local([k.tangent[0], k.tangent[1], k.tangent[2]]);
        Corner { normal: local(k.normal), tangent: [t[0], t[1], t[2], k.tangent[3]] }
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lit(enabled: u32, factor: f32) -> Vec<u8> {
        let mut v = b"D2LIT001".to_vec();
        for w in [0.931f32.to_bits(), 3, enabled, factor.to_bits()] {
            v.extend_from_slice(&w.to_le_bytes());
        }
        v
    }
    fn apply(m: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|j| (0..3).map(|i| v[i] * m[i][j]).sum())
    }
    /// The bonfire off-smoke card (layer 10 at ObjectState 0, CPU probe): Axis0 (0,1,0), Axis1 towards the camera.
    /// Unbent: the local normal maps back to the plane normal (towards the camera) and the local tangent to the
    /// right axis; tangent w = 1 (the former vertex had a zero tangent).
    #[test]
    fn unbent_plane_maps_back_to_the_plane_basis() {
        let a = [0.0, 1.0, 0.0, 0.459_389_72, 0.0, -1.225_039_2, 0.0];
        let k = corners_from(&lit(0, 0.), a, 7.557_597).unwrap().unwrap();
        let rr = norm(cross([0., 1., 0.], [a[3], a[4], a[5]])).unwrap();
        let up = cross([a[3], a[4], a[5]], rr);
        let nn = norm(cross(rr, up)).unwrap();
        let m = [rr.map(|x| x * 7.557_597), up.map(|x| x * 7.557_597), nn];
        for c in &k {
            let n = norm(apply(m, c.normal)).unwrap();
            let t = norm(apply(m, [c.tangent[0], c.tangent[1], c.tangent[2]])).unwrap();
            let to_cam = norm([a[3], a[4], a[5]]).unwrap();
            assert!((0..3).all(|i| (n[i] - to_cam[i]).abs() < 1e-5), "normal {n:?} vs plane normal {to_cam:?}");
            assert!((0..3).all(|i| (t[i] - rr[i]).abs() < 1e-5), "tangent {t:?} vs right {rr:?}");
            assert_eq!(c.tangent[3], 1.0);
        }
    }
    /// Bent (the smoke's NormalBend 0.571): corner normals tilt outwards along their corner (u, v) and stay unit
    /// length in effect space; rotation by the angle keeps them on the rotated corners.
    #[test]
    fn bent_corners_tilt_outwards() {
        let a = [0.0, 1.0, 0.0, 0.0, 0.0, -1.0, 0.0];
        let k = corners_from(&lit(1, 0.571), a, 2.0).unwrap().unwrap();
        let rr = norm(cross([0., 1., 0.], [0., 0., -1.])).unwrap();
        let up = cross([0., 0., -1.], rr);
        let nn = norm(cross(rr, up)).unwrap();
        let m = [rr.map(|x| x * 2.0), up.map(|x| x * 2.0), nn];
        for (c, (u, v)) in k.iter().zip(d2r_particles::normal_bend::CORNERS) {
            let n = apply(m, c.normal);
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((len - 1.).abs() < 1e-4, "unit effect normal {len}");
            let dr: f32 = (0..3).map(|i| n[i] * rr[i]).sum();
            let du: f32 = (0..3).map(|i| n[i] * up[i]).sum();
            assert!(dr * u > 0. && du * v > 0., "corner ({u},{v}) normal {n:?} tilts outwards");
        }
    }
    /// Bent tangent = the mode-5 writer (cleanup, STATIC): k (s' r^ - t (u v u^ + u P)), w = 1, no normalize;
    /// 23.1 degrees from the mode-0 tangent at every corner for the bonfire smoke (t = 0.571; cleanup said "about 26").
    #[test]
    fn bent_tangent_is_the_mode5_writer() {
        let a = [0.0, 1.0, 0.0, 0.0, 0.0, -1.0, 0.0];
        let k = corners_from(&lit(1, 0.571), a, 2.0).unwrap().unwrap();
        let p = [0f32, 0., -1.];
        let rr = norm(cross([0., 1., 0.], p)).unwrap();
        let up = cross(p, rr);
        let nn = norm(cross(rr, up)).unwrap();
        let m = [rr.map(|x| x * 2.0), up.map(|x| x * 2.0), nn];
        let (t, sp) = (0.571f32, 0.429f32);
        let kk = 1. / (2. * t * t + sp * sp).sqrt();
        for (c, (u, v)) in k.iter().zip(d2r_particles::normal_bend::CORNERS) {
            let got = apply(m, [c.tangent[0], c.tangent[1], c.tangent[2]]);
            let want: [f32; 3] = std::array::from_fn(|i| kk * (sp * rr[i] - t * (u * v * up[i] + u * p[i])));
            assert!((0..3).all(|i| (got[i] - want[i]).abs() < 1e-4), "corner ({u},{v}) tangent {got:?} vs {want:?}");
            assert_eq!(c.tangent[3], 1.0);
            let m0: [f32; 3] = norm(std::array::from_fn(|i| rr[i] - t * (u * v * up[i] + u * p[i]))).unwrap();
            let dot: f32 = (0..3).map(|i| got[i] * m0[i]).sum::<f32>() / (0..3).map(|i| got[i] * got[i]).sum::<f32>().sqrt();
            let deg = dot.clamp(-1., 1.).acos().to_degrees();
            assert!((deg - 23.1).abs() < 0.3, "corner ({u},{v}): {deg} degrees from the mode-0 tangent");
        }
    }
    #[test]
    fn zero_size_and_zero_area_give_none() {
        assert!(corners_from(&lit(1, 0.5), [0., 1., 0., 0., 0., -1., 0.], 0.).unwrap().is_none());
        assert!(corners_from_extents(&lit(1, 0.5), [0., 1., 0., 0., 0., -1., 0.], [4., 0.]).unwrap().is_none());
        assert!(corners_from(&lit(1, 0.5), [0., 1., 0., f32::NAN, f32::NAN, f32::NAN, 0.], 3.).unwrap().is_none());
    }

    #[test]
    fn non_uniform_size2d_plane_recovers_exact_effect_normal_and_tangent() {
        let a = [0.0, 1.0, 0.0, 0.0, 0.0, -1.0, 0.0];
        let [w, h] = [40.0f32, 10.0f32];
        let k = corners_from_extents(&lit(1, 0.5), a, [w, h]).unwrap().unwrap();
        let rr = norm(cross([0., 1., 0.], [0., 0., -1.])).unwrap();
        let up = cross([0., 0., -1.], rr);
        let nn = norm(cross(rr, up)).unwrap();
        let m = [rr.map(|x| x * w), up.map(|x| x * h), nn];
        for (c, (u, v)) in k.iter().zip(d2r_particles::normal_bend::CORNERS) {
            let n = apply(m, c.normal);
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((len - 1.0).abs() < 1e-4, "non-uniform plane5 effect normal length {len}");
            let dr: f32 = (0..3).map(|i| n[i] * rr[i]).sum();
            let du: f32 = (0..3).map(|i| n[i] * up[i]).sum();
            assert!((dr.abs() - du.abs()).abs() < 1e-4, "corner ({u},{v}) normal tilt skewed: dr={dr} du={du}");
        }
    }

    /// Water Watcher A1 splash (`FX_tentacle_splash.particles`) uses mode-5 FastLit `Diablo_Uber`
    /// billboards on layers 1 and 3 and a mode-5 FastLit atlas billboard on layer 6. Both the
    /// direct and prepared particle packs admit it with default `cinematic_fastlit_billboards: false`,
    /// its original shader pairs translate cleanly, and live frames produce finite plane5 normals.
    #[test]
    #[cfg(feature = "map-particles")]
    fn installed_tentacle_splash_packs_translates_and_computes_plane5_normals() {
        use crate::map_particles::native_particles::NativeEffect;
        use crate::map_particles::particle_gpu::PreviewSources;
        use crate::prepared::packaging::{self, EffectSpec, PackOptions, direct::{DirectSession, bind_direct_effect_in}};
        use d2r_assets::prepared::{Inputs, InstalledGame, Outputs};
        use d2r_particles::pvm::{EffectInstance, InstanceConfig};
        use std::sync::Arc;

        const SPLASH: &str = "data/hd/vfx/particles/character/enemy/tentacle1/fx_tentacle_splash.particles";
        let game = d2r_assets::gamefiles::require();
        let mirror = game.mirror();
        let spec = EffectSpec {
            key: "tentacle-splash".into(),
            source: SPLASH.into(),
            frames: 60,
            sim: InstanceConfig::default(),
            soft_ps: true,
            atlas_screen_aligned: false,
            lit: true,
            withhold_capsule_quads: false,
        };
        let opt = PackOptions {
            axial_quads: true,
            painted_meshes: true,
            soft_all_records: true,
            default_mesh_adapter: true,
            cinematic_fastlit_billboards: false,
            ..Default::default()
        };

        // 1. Direct pack admits all 3 mode-5 FastLit renderers (layers 1, 3, 6).
        let direct_session = DirectSession::shared(mirror).unwrap();
        let direct_effect = bind_direct_effect_in(&direct_session, &spec, &opt, None, "tentacle-splash-test").unwrap();
        assert_eq!(direct_effect.records.len(), 3, "expected layers 1, 3 and 6 records");
        for rec in &direct_effect.records {
            assert!(rec.files.contains_key("source-lit.d12"), "missing source-lit.d12 on part {}", rec.part);
            assert!(rec.files.contains_key("source-soft11.d12"), "missing source-soft11.d12 on part {}", rec.part);
        }

        // 2. Prepared pack also admits the program with default options.
        struct SplashPreparer(EffectSpec, PackOptions, std::sync::Mutex<usize>);
        impl d2r_assets::prepared::Preparer for SplashPreparer {
            fn kind(&self) -> String { "test-tentacle-splash".into() }
            fn version(&self) -> u32 { 1 }
            fn label(&self) -> String { "tentacle splash (test)".into() }
            fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
                let s = packaging::Session::new(input, "tentacle-splash-test")?;
                let n = packaging::pack_with(&s, &self.0, &self.1, out)?;
                *self.2.lock().unwrap() = n;
                s.write_textures(out)
            }
        }
        let prep_dir = std::env::temp_dir().join(format!("prep-tentacle-splash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&prep_dir);
        let cache = d2r_assets::prepared::Cache::open(&prep_dir, d2r_assets::prepared::Mode::On).unwrap();
        let preparer = SplashPreparer(spec.clone(), opt.clone(), std::sync::Mutex::new(0));
        let _entry = cache.ensure(&preparer, &InstalledGame).unwrap();
        let prepared_count = *preparer.2.lock().unwrap();
        let _ = std::fs::remove_dir_all(&prep_dir);
        assert!(prepared_count > 0, "prepared pack must emit drawn records for FX_tentacle_splash");

        // 3. Original shader pairs translate cleanly through dxbc-shader-translator.
        let catalogue = Arc::new(Catalogue {
            effects: BTreeMap::from([(SPLASH.to_owned(), direct_effect.clone())]),
        });
        let sources = PreviewSources::prepare(mirror, catalogue).unwrap();
        assert!(!sources.catalogue().effects.is_empty());

        // 4. Live PVM simulation emits enabled mode-5 FastLit frames with valid finite plane_lit corners.
        let native = NativeEffect::load(mirror, direct_effect).unwrap();
        let mut inst = EffectInstance::new(native.program.clone(), InstanceConfig::default()).unwrap();
        let mut lit_corners_checked = 0usize;
        for _ in 0..45 {
            inst.tick_frame(1.0 / 60.0).unwrap();
            let frames = native.frames(&inst).unwrap();
            for (rec, frame) in native.effect.records.iter().zip(&frames) {
                if !crate::map_particles::live_skull::enabled(frame) {
                    continue;
                }
                if let Some(c) = corners(rec, frame).unwrap() {
                    for corner in c {
                        assert!(corner.normal.iter().all(|v| v.is_finite()), "non-finite plane5 normal {:?}", corner.normal);
                        assert!(corner.tangent.iter().all(|v| v.is_finite()), "non-finite plane5 tangent {:?}", corner.tangent);
                        assert_eq!(corner.tangent[3], 1.0);
                    }
                    lit_corners_checked += 1;
                }
            }
        }
        assert!(lit_corners_checked > 0, "expected live mode-5 FastLit frames with computed plane5 corners");
        println!(
            "TENTACLE SPLASH OK: direct_records=3 prepared_records={prepared_count} lit_corners_checked={lit_corners_checked}"
        );
    }
}
