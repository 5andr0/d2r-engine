//! The packaging skull rules ([`PackOptions`]) against the recorded 149/168 skull bundles
//! `artifacts/oblivion-knight-effects149/bundles/fx-149f5000000{0..3}` (finalize_birth + restore_birth +
//! soft_birth over the native 168 captures). The cache simulates with live owner poses (probe_host skull_capture,
//! rows `None`): the recorded history rows are game-derived and stay out of the cache, so per-frame payloads
//! (samples, per-frame sidecar rows, effect bounds) differ from frame ~10 on (grass
//! `live_skull_pose_rows_difference`). Gate: every STATIC byte (shaders, material words, samplers,
//! textures, billboard-source, source-soft11, vertex-colors, sidecar headers, asset.d12, effect records) and
//! the per-frame payload lengths.
use super::packaging::{self, SimulationHost, PackOptions, EffectSimulation, EffectSpec};
use d2r_assets::prepared::{Entry, Inputs, InstalledGame, Outputs, Preparer};
use d2r_particles::pvm::probe_host::{self, ProbeHost};
use d2r_particles::pvm::{EffectInstance, EffectProgram};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const RECORDED: &str = "artifacts/oblivion-knight-effects149";
const NAMES: [&str; 4] = ["ice", "fire", "poison", "unholy"];

/// probe_host skull_capture with live owner poses (the same calls as grass `Capture`).
struct LiveSkull;
impl EffectSimulation for LiveSkull {
    fn instance(&self, program: Arc<EffectProgram>) -> Result<EffectInstance, String> {
        EffectInstance::new_probe_host(program, probe_host::skull_capture_config(), ProbeHost::skull_capture(None)).map_err(|e| format!("{e:?}"))
    }
    fn before_frame(&self, inst: &mut EffectInstance, frame: usize) {
        inst.set_owner_pose(probe_host::skull_capture_owner_t(frame as u64), [0.0, 0.0, 0.0, 1.0]);
    }
    fn label(&self) -> String {
        "host skull live poses, owner 22 u/s +Z".into()
    }
}
fn options() -> PackOptions {
    PackOptions { host: Some(SimulationHost(Arc::new(LiveSkull))), default_billboard_mode2: true, painted_meshes: true, omit_standard_mesh: true, soft_all_records: true, axial_quads: false, default_mesh_adapter: false, variant_seeds: 0, ..Default::default() }
}
fn specs() -> Vec<EffectSpec> {
    NAMES
        .iter()
        .enumerate()
        .map(|(n, c)| EffectSpec {
            key: format!("149f5000000{n}"),
            source: format!("data/hd/vfx/particles/missiles/skull_{c}/vfx_skull_{c}.particles"),
            frames: 180,
            sim: probe_host::skull_capture_config(),
            soft_ps: true,
            atlas_screen_aligned: false,
            lit: false,
            withhold_capsule_quads: false,
        })
        .collect()
}
struct SkullsTest;
impl Preparer for SkullsTest {
    fn kind(&self) -> String {
        "prep-test-skulls".into()
    }
    fn version(&self) -> u32 {
        1
    }
    fn label(&self) -> String {
        "skull bundles (test)".into()
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let s = packaging::Session::new(input, "knight")?;
        let opt = options();
        for spec in specs() {
            let n = packaging::pack_with(&s, &spec, &opt, out)?;
            eprintln!("{}: {n} drawn records", spec.key);
        }
        s.write_textures(out)
    }
}

fn u32_at(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
}
fn strings(b: &[u8], mut at: usize, n: usize) -> (Vec<String>, usize) {
    let mut v = Vec::new();
    for _ in 0..n {
        let k = u32_at(b, at);
        v.push(String::from_utf8_lossy(&b[at + 4..at + 4 + k]).replace('\\', "/"));
        at += 4 + k;
    }
    (v, at)
}
/// mesh-preview.d12 static prefix: magic, frames, fps, VS, PS, 29 material words.
fn preview_static(b: &[u8]) -> usize {
    let vs = u32_at(b, 16);
    let ps = u32_at(b, 20 + vs);
    24 + vs + ps + 116
}
/// Static header length of a per-frame sidecar (None = static file).
fn sidecar_header(name: &str) -> Option<usize> {
    match name {
        "screen-aligned.d12" | "axis-camera.d12" | "vertex-displacement.d12" | "source-plane5.d12" => Some(12),
        "atlas.d12" => Some(32),
        _ => None,
    }
}

/// (static differences, per-frame differences) of entry `eb` against recorded bundle `pb`.
fn compare_static(eb: &Entry, pb: &Path, key: &str, pngs: &mut BTreeSet<String>) -> (Vec<String>, Vec<String>) {
    let (mut st, mut pf) = (Vec::new(), Vec::new());
    let rd = |p: &Path| std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    fn walk(d: &Path, base: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() { walk(&p, base, out) } else { out.push(p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/")) }
        }
    }
    let (mut names, mut mine) = (Vec::new(), Vec::new());
    walk(pb, pb, &mut names);
    // Bundled entries have no physical directory. Compare the same relative file set in either mode.
    let prefix = format!("bundles/fx-{key}/");
    if eb.dir.is_dir() {
        let bundle = eb.dir.join(&prefix);
        walk(&bundle, &bundle, &mut mine);
    } else {
        mine.extend(eb.files.keys().filter_map(|name| name.strip_prefix(prefix.as_str()).map(str::to_owned)));
    }
    let used: BTreeSet<String> = serde_json::from_slice::<serde_json::Value>(&rd(&pb.join("effect.json"))).unwrap()["records"].as_array().unwrap().iter().map(|r| r["part"].to_string()).collect();
    names.retain(|n| n.split('/').next().is_none_or(|top| !n.contains('/') || top.parse::<u32>().is_err() || used.contains(top)));
    names.sort();
    mine.sort();
    if names != mine {
        st.push(format!("{key}: file sets differ: recorded-only {:?} prepared-only {:?}", names.iter().filter(|n| !mine.contains(n)).collect::<Vec<_>>(), mine.iter().filter(|n| !names.contains(n)).collect::<Vec<_>>()));
    }
    for n in names.iter().filter(|n| mine.contains(n)) {
        let (a, b) = (rd(&pb.join(n)), eb.read(&format!("{prefix}{n}")).unwrap());
        let file = n.rsplit('/').next().unwrap();
        if file == "effect.json" {
            let (ja, jb): (serde_json::Value, serde_json::Value) = (serde_json::from_slice(&a).unwrap(), serde_json::from_slice(&b).unwrap());
            let (ra, rb) = (ja["records"].as_array().unwrap(), jb["records"].as_array().unwrap());
            if ra.len() != rb.len() {
                st.push(format!("{key}/{n}: record count {} vs {}", ra.len(), rb.len()));
                continue;
            }
            for (x, y) in ra.iter().zip(rb) {
                for f in ["part", "additive", "quad", "ribbon", "layer", "renderer", "particleIndex", "atlas", "shaders", "featureSetPath", "shaderTransparencyMode", "sourceTransparencyMode", "physicalExposureFlag", "samplerAddresses", "shaderAlphaSelector", "alphaBinding"] {
                    if x[f] != y[f] {
                        st.push(format!("{key}/{n} part {}: {f} {} vs {}", x["part"], x[f], y[f]));
                    }
                }
            }
            let parts = |j: &serde_json::Value| j["omittedUnsupported149"].as_array().map(|v| v.iter().map(|o| o["part"].clone()).collect::<Vec<_>>());
            if parts(&ja) != parts(&jb) {
                st.push(format!("{key}/{n}: omittedUnsupported149 {:?} vs {:?}", parts(&ja), parts(&jb)));
            }
            if ja["notes"] != jb["notes"] {
                st.push(format!("{key}/{n}: notes {} vs {}", ja["notes"], jb["notes"]));
            }
        } else if file == "effect.d12" {
            if a[..16] != b[..16] {
                st.push(format!("{key}/{n}: header (count, duration) {:?} vs {:?}", &a[..16], &b[..16]));
                continue;
            }
            if a[16..40] != b[16..40] {
                let f = |x: &[u8]| (0..6).map(|i| f32::from_le_bytes(x[16 + 4 * i..20 + 4 * i].try_into().unwrap())).collect::<Vec<_>>();
                pf.push(format!("{key}/{n}: bounds {:?} vs {:?}", f(&a), f(&b)));
            }
            let (mut x, mut y) = (40, 40);
            for _ in 0..u32_at(&a, 8) {
                let (fa, nx) = strings(&a, x + 8, 1);
                let (fb, ny) = strings(&b, y + 8, 1);
                if a[x..x + 8] != b[y..y + 8] || !fa[0].ends_with(&fb[0]) {
                    st.push(format!("{key}/{n}: record {:?} {} vs {:?} {}", &a[x..x + 8], fa[0], &b[y..y + 8], fb[0]));
                }
                (x, y) = (nx, ny);
            }
        } else if file == "textures.d12" {
            let ((sa, _), (sb, _)) = (strings(&a, 0, 10), strings(&b, 0, 10));
            for (x, y) in sa.iter().zip(&sb) {
                if !x.ends_with(y.as_str()) {
                    st.push(format!("{key}/{n}: texture {x} vs {y}"));
                }
                pngs.insert(y.clone());
            }
        } else if file == "mesh-preview.d12" {
            let (ka, kb) = (preview_static(&a), preview_static(&b));
            if a[..ka] != b[..kb.min(b.len())] {
                let first = a.iter().zip(&b).position(|(p, q)| p != q).unwrap_or(0);
                st.push(format!("{key}/{n}: static prefix differs ({ka} vs {kb} bytes, first difference at {first})"));
            }
            if a.len() != b.len() {
                st.push(format!("{key}/{n}: length {} vs {}", a.len(), b.len()));
            } else if a != b {
                let first = a.iter().zip(&b).position(|(p, q)| p != q).unwrap();
                pf.push(format!("{key}/{n}: samples from frame {}", (first - ka) / 308));
            }
        } else if let Some(h) = sidecar_header(file) {
            if a.len() != b.len() || a[..h] != b[..h] {
                st.push(format!("{key}/{n}: header/length {} vs {} bytes", a.len(), b.len()));
            } else if a != b {
                pf.push(format!("{key}/{n}: per-frame rows differ"));
            }
        } else if a != b {
            let first = a.iter().zip(&b).position(|(p, q)| p != q).unwrap_or(a.len().min(b.len()));
            st.push(format!("{key}/{n}: {} vs {} bytes, first difference at {first}", a.len(), b.len()));
        }
    }
    (st, pf)
}

/// Compare installed skull programs with the explicitly supplied historical bundles.
#[test]
#[ignore = "requires D2R_GAME_FILES and D2R_ROOT containing the four recorded 149f5 skull bundles"]
fn skull_static_equals_recorded() {
    d2r_assets::gamefiles::require();
    let root = std::env::var_os("D2R_ROOT").filter(|p| !p.is_empty()).expect("set D2R_ROOT for the recorded skull bundles");
    let recorded = PathBuf::from(root).join(RECORDED);
    for spec in specs() {
        let manifest = recorded.join(format!("bundles/fx-{}/effect.json", spec.key));
        assert!(manifest.is_file(), "missing recorded skull bundle manifest {}", manifest.display());
    }
    let dir = std::env::temp_dir().join(format!("prep-skulls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
    let t = std::time::Instant::now();
    let e = cache.ensure(&SkullsTest, &InstalledGame).unwrap_or_else(|e| panic!("{}", e.0));
    eprintln!("skulls converted in {:.1} s, {} files", t.elapsed().as_secs_f64(), e.files.len());
    let mut pngs = BTreeSet::new();
    let (mut st, mut pf) = (Vec::new(), Vec::new());
    for spec in specs() {
        let key = format!("fx-{}", spec.key);
        let (s, p) = compare_static(&e, &recorded.join("bundles").join(&key), &spec.key, &mut pngs);
        st.extend(s);
        pf.extend(p);
    }
    for p in &pngs {
        let (a, b) = (super::texture::png_pixels(&std::fs::read(recorded.join(p)).unwrap()).unwrap(), super::texture::png_pixels(&e.read(p).unwrap()).unwrap());
        if (a.width, a.height) != (b.width, b.height) || a.pixels != b.pixels {
            st.push(format!("{p}: decoded pixels differ"));
        }
    }
    eprintln!("compared {} PNGs by decoded pixels", pngs.len());
    for d in &pf {
        eprintln!("PER-FRAME {d}");
    }
    for d in &st {
        eprintln!("STATIC {d}");
    }
    eprintln!("{} static differences, {} per-frame differences", st.len(), pf.len());
    let _ = std::fs::remove_dir_all(&dir);
    assert!(st.is_empty(), "{} static differences", st.len());
}

/// Camp pond flies use the axial mode-2 path for Diablo_Uber. The restore_birth
/// switch only applies to Default_Billboard and must leave this pack unchanged.
#[test]
#[ignore = "packs the installed pondflies program twice (D2R_GAME_FILES)"]
fn pondflies_default_pair() {
    use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
    const SOURCE: &str = "data/hd/vfx/particles/env/act1/outdoors/fx_act1outdoors_pondflies_10x20.particles";
    const FRAMES: usize = 600;
    struct Pond(bool);
    impl Preparer for Pond {
        fn kind(&self) -> String {
            format!("prep-test-pond{}", self.0 as u8)
        }
        fn version(&self) -> u32 {
            1
        }
        fn label(&self) -> String {
            "pondflies (test)".into()
        }
        fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
            let s = packaging::Session::new(input, "camp")?;
            let spec = EffectSpec {
                key: "1137pondflies".into(),
                source: SOURCE.into(),
                frames: FRAMES,
                sim: InstanceConfig { seed: SeedPolicy::Reference, slot_rule: SlotRule::ReferenceAddsSlot, native_axes: true, ..Default::default() },
                soft_ps: true,
                atlas_screen_aligned: true,
                lit: false,
                withhold_capsule_quads: false,
            };
            // Match camp_fx's unlit map pack in both arms.
            let opt = PackOptions {
                soft_all_records: true,
                painted_meshes: true,
                axial_quads: true,
                default_billboard_mode2: self.0,
                ..Default::default()
            };
            let n = packaging::pack_with(&s, &spec, &opt, out)?;
            assert!(n > 0, "{SOURCE}: no draws with default_billboard_mode2={}", self.0);
            eprintln!("pondflies default_billboard_mode2={}: {n} drawn records", self.0);
            s.write_textures(out)
        }
    }
    d2r_assets::gamefiles::require().read(SOURCE).expect("installed pondflies program");
    let dir = std::env::temp_dir().join(format!("prep-pond-{}", std::process::id()));
    if let Err(e) = std::fs::remove_dir_all(&dir) {
        assert_eq!(e.kind(), std::io::ErrorKind::NotFound, "cannot clear the pondflies cache: {e}");
    }
    let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
    let runs = [false, true].map(|on| (on, cache.ensure(&Pond(on), &InstalledGame)));
    let [off, on] = runs.map(|(on, result)| {
        let case = format!("{SOURCE} default_billboard_mode2={on}");
        let e = result.unwrap_or_else(|err| panic!("{case}: {}", err.0));
        assert!(e.converted, "{case}: expected a fresh conversion");
        let j: serde_json::Value = serde_json::from_slice(&e.read("bundles/fx-1137pondflies/effect.json").unwrap()).unwrap();
        let mut seen = 0;
        for rec in j["records"].as_array().unwrap().iter().filter(|r| r["layer"] == 3 && r["renderer"] == 0) {
            let folder = rec["folder"].as_str().unwrap();
            assert_eq!(rec["featureSetPath"], "vfx/materials/Diablo_Uber.pkma", "{case}: {folder}");
            assert_eq!(rec["quad"], true, "{case}: {folder}");
            assert_eq!(rec["ribbon"], false, "{case}: {folder}");
            let mode = e.read(&format!("{folder}/billboard-mode.d12")).unwrap();
            assert_eq!(mode.as_slice(), b"D2BMOD01\x02\0\0\0", "{case}: {folder}");
            let axis = e.read(&format!("{folder}/axis-camera.d12")).unwrap();
            assert_eq!(axis.len(), 12 + FRAMES * 12, "{case}: {folder}");
            assert_eq!(&axis[..8], b"D2BAX201", "{case}: {folder}");
            assert_eq!(u32_at(&axis, 8), FRAMES, "{case}: {folder}");
            let preview = e.read(&format!("{folder}/mesh-preview.d12")).unwrap();
            let samples = &preview[preview_static(&preview)..];
            assert_eq!(samples.len(), FRAMES * 308, "{case}: {folder}");
            assert!(samples.chunks_exact(308).any(|s| s[304..308] != [0; 4]), "{case}: {folder} never enabled");
            seen += 1;
        }
        assert!(seen > 0, "{case}: missing layer 3 renderer 0");
        e.digest()
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(off, on, "{SOURCE}: Default_Billboard mode 2 changed the Uber pack");
}
