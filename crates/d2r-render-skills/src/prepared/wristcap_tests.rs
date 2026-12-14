//! prep wristcap (root 2026-11-26; player-companions note `FROM-player-companions-mage80-ltng-wrist-records`):
//! the cast pack sizes a non-ribbon layer's slots by the most live particles of a static simulation (clip plans have
//! `vel 0`; the EffectFlight host has no owner motion). The companion wrists follow the animated weapon-attach bones
//! at run time, and the saved c1 run logged 2 live Sparks against 1 packed record (lightning layer 13), with the same
//! guard pattern on the poison (layer 9) and cold (layer 17) wrists. `PackOptions::capacity_hosts` adds
//! simulations under a source pose track ([`packaging::FollowTrack`]) whose most-live counts raise those slots.
//! Handed over compile-only (no binary or test launches).
use super::packaging::{self, follow_poses, EffectFlight, FollowTrack, SimulationHost, PackOptions, EffectSimulation};
use crate::map_particles::cast::{self, MissilePlan};
use d2r_assets::prepared::{Inputs, Outputs, Preparer};
use d2r_particles::pvm::{self, InstanceConfig};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[test]
fn follow_poses_match_the_live_follow() {
    // Row-vector affine worlds: rows 0..2 rotation (scaled), row 3 translation.
    let mut a = [0f32; 16];
    a[0] = 2.;
    a[5] = 2.;
    a[10] = 2.;
    a[15] = 1.;
    a[12..15].copy_from_slice(&[6., 3., 12.]);
    let mut b = a;
    b[12..15].copy_from_slice(&[6.5, 3., 11.]);
    let rot = |w: &[f32; 16]| [w[12], 0., 0., 1.]; // stand-in: proves the caller's rotation is applied per world
    let poses = follow_poses(&[a, b], &rot);
    assert_eq!(poses, vec![([0., 0., 0.], [6., 0., 0., 1.]), ([0.5, 0., -1.], [6.5, 0., 0., 1.])], "translation relative to the first world (companion wrists Follow::path)");
    assert!(follow_poses(&[], &rot).is_empty());
    let host = |poses: Vec<([f32; 3], [f32; 4])>| FollowTrack { sim: InstanceConfig::default(), poses: poses.into(), source: "test".into() };
    let (h1, h2) = (host(poses.clone()), host(poses[..1].to_vec()));
    assert_ne!(h1.digest(), h2.digest(), "the label names the exact track");
    assert_eq!(h1.digest(), host(poses.clone()).digest());
    assert!(pvm::SeedPolicy::Native { root_word: 7 } != h1.sim.seed);
    let r = h1.reseeded(7).unwrap();
    assert!(r.0.label().contains(&h1.digest()), "a reseeded host keeps the track");
    assert!(PackOptions::default().capacity_hosts.is_empty(), "off unless a caller supplies hosts");
    if std::env::var_os(packaging::WRIST_CAPACITY_ENV).is_none() {
        assert_eq!(packaging::wrist_capacity_params(), " wrist-capacity");
    }
}

/// The transition tracks can raise the most-live slots with unchanged installed files, so the cast
/// entries that pack the wrist plans with capacity hosts name the track generation; a pre-transition entry (no token)
/// is not reused for them. Entries without those plans or hosts keep their key.
#[test]
fn wrist_track_generation_keys_only_the_entries_with_wrist_hosts() {
    let generation = crate::map_cows::companions::wrist_tracks_params();
    let hosts = packaging::wrist_capacity_on() && crate::map_monster_missile::on();
    assert_eq!(generation, if hosts { " wrist-tracks2" } else { "" });
    assert_eq!(packaging::wrist_tracks_params(), generation);
    let params = String::from_utf8(cast::CastSorc(vec![36]).params()).unwrap();
    assert!(params.contains(&format!("{}{generation}", packaging::wrist_capacity_params())), "{params}");
    // Traceability: the pre-transition key is these parameters without the token (same kind and version 32). With
    // the token the identity folder differs, so a warm start of this build never accepts a pre-transition entry, and
    // a pre-transition build keeps finding its own entry (published folders are never rewritten).
    let dir = std::env::temp_dir().join(format!("wristtrans-keys-{}", std::process::id()));
    let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
    let (cur, pre) = (cast::CastSorc(vec![36]), CastGen1(cast::CastSorc(vec![36])));
    assert_eq!(generation.is_empty(), cache.identity_dir(&cur) == cache.identity_dir(&pre));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The cast entry as keyed before wristtrans-int (generation 1: no track token). Only its key is used.
struct CastGen1(cast::CastSorc);
impl Preparer for CastGen1 {
    fn kind(&self) -> String {
        self.0.kind()
    }
    fn version(&self) -> u32 {
        self.0.version()
    }
    fn params(&self) -> Vec<u8> {
        let generation = crate::map_cows::companions::wrist_tracks_params();
        String::from_utf8(self.0.params()).unwrap().replacen(&generation, "", usize::from(!generation.is_empty())).into_bytes()
    }
    fn prepare(&self, _: &Inputs, _: &mut Outputs) -> d2r_assets::Result<()> {
        unreachable!("key only")
    }
}

fn is_wrist(p: &MissilePlan) -> bool {
    let s = p.program.to_ascii_lowercase();
    s.contains("/skmage_") && s.ends_with("_wrist.particles")
}

/// Records per (layer, renderer) of a packed bundle, from its effect.json.
fn records_by_layer(files: &BTreeMap<String, Vec<u8>>, key: &str) -> BTreeMap<(u64, u64), usize> {
    let json: Value = serde_json::from_slice(&files[&format!("bundles/fx-{key}/effect.json")]).unwrap();
    let mut by = BTreeMap::new();
    for r in json["records"].as_array().unwrap() {
        *by.entry((r["layer"].as_u64().unwrap(), r["renderer"].as_u64().unwrap())).or_insert(0) += 1;
    }
    by
}

#[derive(Debug, Clone)]
struct Row {
    program: String,
    former: BTreeMap<(u64, u64), usize>,
    /// The static EffectFlight host as the capacity host: must change nothing but the pack note.
    static_same: bool,
    /// A moving test track (TEST INPUT, not a pack rule): records per layer.
    moving: BTreeMap<(u64, u64), usize>,
    ribbons: Vec<(u64, u64)>,
    /// The moving pack under live LOD bias 1 equals the pack under bias 0 byte for byte (vfx fixed_scope in
    /// the capture, seed-variant and capacity threads): capacity and bytes do not depend on the Vfx Quality tier.
    bias_same: bool,
}

struct Cap(Arc<Mutex<Vec<Row>>>);
impl Preparer for Cap {
    fn kind(&self) -> String {
        "wristcap-test".into()
    }
    fn version(&self) -> u32 {
        1
    }
    fn label(&self) -> String {
        "Skeleton Mage wrist capacity hosts (test)".into()
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let read = |rel: &str| input.game(rel).map(|b| b.to_vec()).map_err(|e| e.0);
        let s = packaging::Session::new(input, "wristcap")?;
        let base = PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, default_mesh_adapter: true, variant_seeds: cast::variant_seeds(), ..Default::default() };
        for (_, plan) in crate::map_cows::companions::death_fx::plans(&read) {
            let Ok(p) = plan else { continue };
            if !is_wrist(&p) {
                continue;
            }
            let spec = cast::missile_pack_spec(&p);
            let opt = cast::missile_pack_options(&spec, &p, base.clone());
            let pack = |o: &PackOptions| -> d2r_assets::Result<BTreeMap<String, Vec<u8>>> {
                let mut one = Outputs::default();
                packaging::pack_with(&s, &spec, o, &mut one)?;
                Ok(one.into_files())
            };
            let former = pack(&opt)?;
            // (1) Preservation: the cast's own static host as the capacity host adds no slot.
            let flight = EffectFlight { sim: spec.sim.clone(), velocity: [0.0, 0.0, p.speed_world_per_s], q: [0.0, 0.0, 0.0, 1.0], range_s: Some(p.range_s()) };
            let same = pack(&PackOptions { capacity_hosts: vec![SimulationHost(Arc::new(flight))], ..opt.clone() })?;
            let strip = |f: &BTreeMap<String, Vec<u8>>| f.iter().filter(|(n, _)| !n.ends_with("effect.json")).map(|(n, b)| (n.clone(), b.clone())).collect::<BTreeMap<_, _>>();
            let static_same = strip(&former) == strip(&same) && records_by_layer(&former, &spec.key) == records_by_layer(&same, &spec.key);
            // (2) Mechanism under motion. TEST INPUT ONLY (no source claim): the attachment sweeps a 10-unit circle
            // once per second with a turning heading; the shipped track comes from installed animation (donor).
            let worlds: Vec<[f32; 16]> = (0..spec.frames)
                .map(|f| {
                    let a = f as f32 / 60.0 * std::f32::consts::TAU;
                    let (c, si) = (a.cos(), a.sin());
                    [c, 0., -si, 0., 0., 1., 0., 0., si, 0., c, 0., 10. * c, 0., 10. * si, 1.]
                })
                .collect();
            let rot = |w: &[f32; 16]| crate::map_cows::rotation_of(w);
            let follow = FollowTrack { sim: spec.sim.clone(), poses: follow_poses(&worlds, &rot).into(), source: "wristcap test circle".into() };
            let moving_opt = PackOptions { capacity_hosts: vec![SimulationHost(Arc::new(follow))], ..opt.clone() };
            let moving_files = pack(&moving_opt)?;
            // Tier independence: the process-wide live bias a selected Vfx Quality sets (vfx) must not reach the pack.
            d2r_particles::pvm::lod::set_bias(1.0);
            let biased = pack(&moving_opt);
            d2r_particles::pvm::lod::set_bias(0.0);
            let bias_same = biased? == moving_files;
            let json: Value = serde_json::from_slice(&former[&format!("bundles/fx-{}/effect.json", spec.key)]).unwrap();
            let ribbons = json["records"].as_array().unwrap().iter().filter(|r| r["ribbon"].as_bool() == Some(true))
                .map(|r| (r["layer"].as_u64().unwrap(), r["renderer"].as_u64().unwrap())).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
            self.0.lock().unwrap().push(Row { program: p.program.clone(), former: records_by_layer(&former, &spec.key), static_same, moving: records_by_layer(&moving_files, &spec.key), ribbons, bias_same });
            for (name, b) in moving_files {
                out.put(&name, b)?;
            }
        }
        s.write_textures(out)
    }
}

/// Four wrist programs: the static capacity host changes nothing but the note; under motion every non-ribbon layer
/// keeps at least its records, ribbon records are unchanged, and the per-layer counts are printed.
#[test]
#[ignore = "reads the installed game (D2R_GAME_FILES); changes the process-wide LOD bias; CPU only (run alone)"]
fn installed_wrist_capacity() {
    d2r_assets::gamefiles::require();
    let dir = std::env::temp_dir().join(format!("wristcap-installed-{}", std::process::id()));
    let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
    let report = Arc::new(Mutex::new(Vec::new()));
    cache.ensure(&Cap(report.clone()), &d2r_assets::prepared::InstalledGame).unwrap();
    let rows = report.lock().unwrap().clone();
    assert_eq!(rows.len(), 4, "four Skeleton Mage wrist programs");
    for r in &rows {
        eprintln!("wristcap {}: former {:?} moving {:?} ribbons {:?} static same {} bias same {}", r.program, r.former, r.moving, r.ribbons, r.static_same, r.bias_same);
        assert!(r.bias_same, "{}: the moving pack depends on the live LOD bias (Vfx Quality tier)", r.program);
        assert!(r.static_same, "{}: the static capacity host adds nothing", r.program);
        for (k, n) in &r.former {
            let m = r.moving.get(k).copied().unwrap_or(0);
            if r.ribbons.contains(k) {
                assert_eq!(m, *n, "{}: ribbon {k:?} records kept", r.program);
            } else {
                assert!(m >= *n, "{}: layer {k:?} never fewer records", r.program);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
