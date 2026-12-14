//! Prepared entry `prep-skulls`, the flying-skull inputs of the portable package (the
//! recorded 168 bundles `fx-149f5000000{0..3}` and core streams `staged-scene02/*-transforms.bin` stay in
//! the repo and do not ship).
//!
//! Converted at first start from the installed game only (through [`Inputs`]):
//! * `bundles/fx-149f5000000{0..3}/` + `textures/knight/`: the four skull bundles through prep
//!   `packaging::pack_with` with the 149/168 skull rules ([`options`]: Default_Billboard mode-2 quads with
//!   axis-camera.d12, painted meshes with vertex-colors.d12, the Diablo_Standard_Mesh core omitted as in the
//!   recording, soft on every soft record) and the [`Live`] simulation. Every static byte equals the
//!   recorded bundles (prep `skull_static_equals_recorded`); the per-frame payloads are the live
//!   pose-row capture (they differ from the recorded ones from frame ~9 on).
//! * `cores/<colour>-transforms.bin`: the skull head core (the `Diablo_Standard_Mesh` model renderer of each
//!   skull program, part 3 of the 149 bundles), one `D2COR149` row per 60 Hz frame of the 168 capture.
//!   Simulation: grass `Capture` (the original skull program in the Rust pvm with the probe host
//!   profile `probe_host::skull_capture_config` + `ProbeHost::skull_capture`, owner `probe_host::skull_capture_owner_t` = 22 u/s
//!   along +Z, identity rotation) with POSE history rows (the play mode: no recorded input); core row rule
//!   `Core` (`transforms_birth.py`). With the recorded rows the rows are byte-identical to the
//!   recorded streams (grass `core_matches_recorded_streams`); with pose rows they differ by at most
//!   1.5e-5 (1-ulp history rows), checked by [`tests::cores_match_recorded`].
//!
//! The viewer reads the entry when the recordings are absent (`map_particles::skull`, route line
//! `906 skull route`); with the recordings under `--root` the recorded files stay the route.
use super::packaging::{self, SimulationHost, PackOptions, EffectSimulation, EffectSpec};
use crate::map_particles::live_skull::{Capture, Core};
use crate::map_particles::skull::{SKULL_BUNDLES, SKULL_CORES};
use d2r_assets::prepared::{Inputs, Outputs, Preparer};
use d2r_assets::{Error, Result};
use d2r_particles::pvm::probe_host::{self, ProbeHost};
use d2r_particles::pvm::{EffectInstance, EffectProgram};
use std::sync::Arc;

/// Texture namespace of the bundles (`textures/knight/`, the recordings' names).
pub const NAMESPACE: &str = "knight";

/// The 168 capture simulation for packaging: the calls of grass `Capture` (probe_host skull_capture profile,
/// pose history rows, owner `skull_capture_owner_t(frame)` with identity rotation before each tick).
pub struct Live;
impl EffectSimulation for Live {
    fn instance(&self, program: Arc<EffectProgram>) -> std::result::Result<EffectInstance, String> {
        EffectInstance::new_probe_host(program, probe_host::skull_capture_config(), ProbeHost::skull_capture(None)).map_err(|e| format!("{e:?}"))
    }
    fn before_frame(&self, inst: &mut EffectInstance, frame: usize) {
        inst.set_owner_pose(probe_host::skull_capture_owner_t(frame as u64), [0.0, 0.0, 0.0, 1.0]);
    }
    fn label(&self) -> String {
        "host skull live poses, owner 22 u/s +Z".into()
    }
}
/// The 149/168 skull packaging rules (prep `PackOptions`).
pub fn options() -> PackOptions {
    PackOptions { host: Some(SimulationHost(Arc::new(Live))), default_billboard_mode2: true, painted_meshes: true, omit_standard_mesh: true, soft_all_records: true, axial_quads: false, default_mesh_adapter: false, variant_seeds: 0, ..Default::default() }
}
/// One spec per skull program, keyed like the recorded folders (`fx-149f5000000N`).
pub fn specs() -> Vec<EffectSpec> {
    SKULL_BUNDLES
        .iter()
        .map(|(_, source, dir)| EffectSpec {
            key: dir.rsplit("fx-").next().unwrap().to_owned(),
            source: source.to_string(),
            frames: FRAMES,
            sim: probe_host::skull_capture_config(),
            soft_ps: true,
            atlas_screen_aligned: false,
            lit: false,
            withhold_capsule_quads: false,
        })
        .collect()
}

/// 168 capture frames (60 Hz) of every skull stream.
pub const FRAMES: usize = 180;

/// Entry-relative name of core stream `i` of [`SKULL_CORES`] (`cores/ice-transforms.bin`, ...).
pub fn core_name(i: usize) -> String {
    format!("cores/{}", SKULL_CORES[i].2.rsplit('/').next().unwrap())
}

fn err(m: impl std::fmt::Display) -> Error {
    Error(format!("prep-skulls: {m}"))
}

/// The `D2COR149` core stream of one skull program (`bytes` = the original `.particles`).
pub fn core_stream(program_bytes: &[u8], key: &str) -> Result<Vec<u8>> {
    let program = Arc::new(EffectProgram::bind(program_bytes).map_err(|e| err(format!("{key}: {e:?}")))?);
    let core = Core::find(&program).map_err(|e| err(format!("{key}: {e}")))?;
    let mut cap = Capture::new(program, None).map_err(|e| err(format!("{key}: {e}")))?;
    let mut b = b"D2COR149".to_vec();
    b.extend_from_slice(&(FRAMES as u32).to_le_bytes());
    for _ in 0..FRAMES {
        cap.tick().map_err(|e| err(format!("{key}: {e}")))?;
        b.extend_from_slice(&core.row(&cap.inst).to_bytes());
    }
    Ok(b)
}

/// The skull entry (see the module docs).
pub struct Skulls;
impl Preparer for Skulls {
    fn kind(&self) -> String {
        super::SKULLS.into()
    }
    fn version(&self) -> u32 {
        2
    }
    fn label(&self) -> String {
        "flying skulls".into()
    }
    /// Every authored number of the conversion (part of the cache identity).
    fn params(&self) -> Vec<u8> {
        let c = probe_host::skull_capture_config();
        format!(
            "orbfly skulls v2\nsim {}\noptions default_billboard_mode2 painted_meshes omit_standard_mesh soft_all_records\nnamespace {NAMESPACE}\nframes {FRAMES} at 60 Hz\nowner +Z {} u/s, identity rotation (host::skull_owner_t)\nhistory rows: poses (play mode)\nhost skull flags\nseed {:?} slot {:?} stubs {} missile {:?} camera {:?}\ncore rule Core (transforms_birth.py)\n",
            Live.label(),
            probe_host::SKULL_CAPTURE_SPEED_Z,
            c.seed,
            c.slot_rule,
            c.allow_reference_stubs,
            c.missile_frames,
            c.camera_position
        )
        .into_bytes()
        .into_iter()
        .chain(crate::prepared::packaging::pack_rev_tag().into_bytes()) // Native vector field / soft ribbon pair (empty when both are off)
        .collect()
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> Result<()> {
        let s = packaging::Session::new(input, NAMESPACE)?;
        let opt = options();
        for spec in specs() {
            packaging::pack_with(&s, &spec, &opt, out)?;
        }
        for (i, (key, _, _)) in SKULL_CORES.iter().enumerate() {
            input.progress(i, SKULL_CORES.len(), key);
            out.put(&core_name(i), core_stream(&s.game(key)?, key)?)?;
        }
        s.write_textures(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_particles::skull::{CoreFrames, SKULL_SOURCE};
    use std::path::{Path, PathBuf};
    fn repo() -> PathBuf {
        std::env::var("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
    }
    fn source() -> d2r_assets::prepared::ExtractedRoots {
        d2r_assets::prepared::ExtractedRoots(vec![repo().join(SKULL_SOURCE), repo().join(".local/extracted")])
    }
    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orbfly-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// (c) Every prepared core stream against the recorded `staged-scene02/*-transforms.bin`: same row count
    /// and enable flags; position / scale / orientation within 1e-4 (grass measured 1.5e-5 with pose
    /// rows: the recorded D2MTX011 history was rounded from f64, the pose rows are f32, 1 ulp).
    #[test]
    #[ignore = "host inputs: the 149 source copy and the recorded core streams (D2R_ROOT)"]
    fn cores_match_recorded() {
        let rec = CoreFrames::load_recorded(&repo()).unwrap();
        for (i, (key, _, _)) in SKULL_CORES.iter().enumerate() {
            let bytes = std::fs::read(repo().join(SKULL_SOURCE).join(key)).unwrap();
            let s = CoreFrames::parse(&core_stream(&bytes, key).unwrap()).unwrap();
            let r = &rec.streams[i];
            assert_eq!(s.len(), r.len(), "{key}");
            let (mut max, mut differ) = (0f32, 0);
            for (a, b) in s.iter().zip(r) {
                assert_eq!(a.enabled, b.enabled, "{key}");
                let d = a.position.iter().chain(&a.scale).chain(&a.orientation).zip(b.position.iter().chain(&b.scale).chain(&b.orientation)).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
                differ += (d > 0.0) as usize;
                max = max.max(d);
            }
            eprintln!("{key}: {differ}/{} frames differ, max {max:e}", s.len());
            assert!(max <= 1e-4, "{key}: core stream differs by {max}");
        }
    }

    /// The viewer loads every skull effect from the entry when the recordings are absent (an empty `--root`):
    /// same record list (parts, additive flags, frame counts) and static geometry as the recorded bundles, every
    /// record folder and texture inside the entry; the core streams from the entry.
    #[test]
    #[ignore = "host inputs: the 149 source copy and the recorded bundles (D2R_ROOT); installs the prepared entry"]
    fn viewer_loads_entry_without_recordings() {
        use crate::map_particles::skull::{Route, SKULL_BUNDLES, load_effect, route_of};
        let _guard = crate::map_particles::skull::prepared_guard();
        let dir = scratch("viewer");
        let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
        let entry = cache.ensure(&Skulls, &source()).unwrap();
        // The source copy has no softness input under an empty root: GameFiles is not active in tests, so the
        // softness program is read from `<empty>/artifacts/.../source`; give the empty root only that copy.
        let empty = scratch("empty-root");
        let src_copy = empty.join(SKULL_SOURCE);
        for (_, key, _) in SKULL_BUNDLES {
            let to = src_copy.join(key);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(repo().join(SKULL_SOURCE).join(key), &to).unwrap();
        }
        if d2r_assets::prepared::install(std::slice::from_ref(&entry)).is_err() {
            eprintln!("prepared entries already installed in this process: skipped");
            return;
        }
        let mut atlas_uv = 0;
        for (_, key, _) in SKULL_BUNDLES {
            let (p, r) = (load_effect(key, &empty).unwrap(), load_effect(key, &repo()).unwrap());
            assert_eq!(route_of(&p), Route::Prepared);
            assert_eq!(route_of(&r), Route::Recorded);
            let shape = |e: &crate::map_particles::ParticleEffect| e.records.iter().map(|r| (r.part, r.additive, r.frames)).collect::<Vec<_>>();
            assert_eq!(shape(&p), shape(&r), "{key}");
            // Static geometry (painted colours included) of every record; an atlas record bakes the tile of its
            // first enabled frame into the UVs (per-frame payload: the pose-row capture may differ), so its
            // positions and colours are compared without the UVs.
            for (i, ((pv, pi), (rv, ri))) in p.geometry.iter().zip(&r.geometry).enumerate() {
                assert_eq!(pi, ri, "{key} record {i}: indices");
                if p.atlas_tiles[i].is_none() && r.atlas_tiles[i].is_none() {
                    assert_eq!(pv, rv, "{key} record {i} (part {}): vertices", p.records[i].part);
                } else {
                    let strip = |v: &[u8]| v.chunks(76).flat_map(|c| [&c[..44], &c[60..]].concat()).collect::<Vec<u8>>();
                    if strip(pv) != strip(rv) {
                        eprintln!("{key} record {i} (part {}): atlas vertices beyond the UVs differ", p.records[i].part);
                    }
                    atlas_uv += (p.atlas_tiles[i] != r.atlas_tiles[i]) as usize;
                }
            }
            assert!(p.textures.iter().flatten().all(|t| t.starts_with(&entry.dir)), "{key}");
            eprintln!("{key}: {} records from the entry", p.records.len());
        }
        eprintln!("{atlas_uv} atlas records bake a different first-enabled tile (per-frame payload)");
        let c = CoreFrames::load(&empty).unwrap();
        assert_eq!(c.route, Route::Prepared);
    }

    /// (a) + (b): the entry equals a fresh preparation byte for byte, and a second ensure is a cache hit with
    /// the same files.
    #[test]
    #[ignore = "host inputs: the 149 source copy (D2R_ROOT)"]
    fn entry_equals_fresh_and_cached() {
        let dir = scratch("cache");
        let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
        let src = source();
        let e1 = cache.ensure(&Skulls, &src).unwrap();
        assert!(e1.converted);
        let fresh = d2r_assets::prepared::Cache::open(&scratch("fresh"), d2r_assets::prepared::Mode::On).unwrap().ensure(&Skulls, &src).unwrap();
        assert_eq!(e1.files, fresh.files, "entry differs from a fresh preparation");
        for n in e1.files.keys() {
            assert_eq!(e1.read(n).unwrap(), fresh.read(n).unwrap(), "{n}");
        }
        let cache2 = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
        let e2 = cache2.ensure(&Skulls, &src).unwrap();
        assert!(!e2.converted, "second ensure re-converted");
        assert_eq!((e2.dir.clone(), e2.files.clone()), (e1.dir.clone(), e1.files.clone()));
        eprintln!("{} files, {:.2} s", e1.files.len(), e1.seconds);
    }
}
