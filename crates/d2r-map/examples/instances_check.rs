//! Lane 933 S2 CPU test: the window instance list plus the shared assets carry every byte of
//! the pinned region-5 window packets.
//!
//! For each window: instance list from the generator scene -> encode -> decode -> resolve by
//! game path -> reference BMMP2101 (bank, foliage), D2GRASS1 and D2GRRUN1 streams hashed and
//! compared with the SHA-256 of the pinned files. Prints the per-window instance-list size and
//! the shared/unique asset bytes the windows reference.
//! Usage: instances_check [OUT.json] (D2R_WINDOW_FIXTURE_ROOT = repo; D2R_WINDOW_KEYS = keys).
use d2r_map::generation::window_packets::instance_generation::{self as i9, InstanceBase, InstancedGrassTemplate};
use d2r_map::generation::window_packets::{Family, RingOutputs, WindowInputs, WindowScene, key_text, retained_grass_input_path, retained_ring_dir};
use d2r_map::instances::WindowInstances;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn file_sha(p: &std::path::Path) -> (String, u64) {
    use std::io::Read;
    let mut f = std::fs::File::open(p).unwrap();
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 8 << 20];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf).unwrap();
        if k == 0 {
            break;
        }
        n += k as u64;
        h.update(&buf[..k]);
    }
    (hex(&h.finalize()), n)
}

fn main() {
    let r = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    let out = std::env::args().nth(1);
    let region = r.join("artifacts/blood-moor-endless151/pipeline17/region-5");
    let keys: Vec<String> = std::env::var("D2R_WINDOW_KEYS").map(|v| v.split(',').map(str::to_owned).collect()).unwrap_or_else(|_| {
        ["224-16", "224-32", "240-16", "240-32", "256-16", "256-32", "272-16", "272-32"].iter().map(|s| s.to_string()).collect()
    });
    let t = Instant::now();
    let inputs = WindowInputs::retained_region5(&r).unwrap();
    let base = InstanceBase::load(&r.join("artifacts/synchronous-water/pond19/base-packet.bin")).unwrap();
    let grass = InstancedGrassTemplate::load(&r.join(".local/extracted/data/hd/env/biome/act1_outdoors.json"), &r.join("assets/local/act1-mausoleum02-grass-material")).unwrap();
    let assembly: Value = serde_json::from_slice(&std::fs::read(region.join("assembly.json")).unwrap()).unwrap();
    let scene = WindowScene::new(inputs.catalog.clone(), &[&assembly]).unwrap();
    drop(assembly);
    eprintln!("inputs + scene in {:.1} s", t.elapsed().as_secs_f64());
    let repo_text = r.to_string_lossy().replace('/', "\\");
    let opaque = Mutex::new(HashMap::new());
    // Shared allocations referenced by the windows: identity -> bytes, and the referencing total.
    let mut shared: BTreeMap<&str, (HashMap<usize, usize>, usize)> = BTreeMap::new();
    let mut rows = Vec::new();
    let mut fails = 0;
    for k in &keys {
        let kv: Vec<i32> = k.split('-').map(|s| s.parse().unwrap()).collect();
        let key = [kv[0], kv[1]];
        let t = Instant::now();
        let built = i9::window_instances(&scene, key);
        let enc = built.encode();
        let inst = WindowInstances::decode(&enc).unwrap();
        assert_eq!(inst, built, "instance list round trip");
        let ring = RingOutputs::load(&retained_ring_dir(&r, key)).unwrap();
        let mut row = json!({"key":k,"instances":inst.instances.len(),"assets":inst.assets.len(),"instance_list_bytes":enc.len(),
            "instance_list_bytes_without_terrain":enc.len() - inst.terrain_vertices.len() * 28 - inst.terrain_indices.len() * 4,
            "terrain_triangles":inst.terrain_indices.len() / 3});
        for (fam, name, file) in [(Family::Bank, "bank", region.join(format!("terrain/draw-{k}/packet.bin"))), (Family::Foliage, "foliage", region.join(format!("terrain/foliage/draw-{k}/packet.bin")))] {
            let draws = i9::resolve(fam, &inst, &inputs.catalog, &opaque).unwrap();
            for d in &draws {
                let (va, ia) = d.allocations();
                let e = shared.entry("vertices").or_default();
                e.0.insert(va, d.vertex_bytes().len());
                e.1 += d.vertex_bytes().len();
                let e = shared.entry("indices").or_default();
                e.0.insert(ia, d.index_bytes().len());
                e.1 += d.index_bytes().len();
                for tx in &d.textures {
                    let e = shared.entry("textures").or_default();
                    e.0.insert(tx.allocation(), tx.bytes());
                    e.1 += tx.bytes();
                }
            }
            let mut h = Sha256::new();
            let mut n = 0u64;
            i9::reference_packet(fam, &inst, &draws, &base, &inputs.camera, &ring, &mut |b| {
                n += b.len() as u64;
                h.update(b)
            })
            .unwrap();
            let got = hex(&h.finalize());
            let (want, wn) = file_sha(&file);
            let ok = got == want && n == wn;
            fails += !ok as usize;
            row[name] = json!({"draws":draws.len(),"equal":ok,"sha256":got,"bytes":n,"pinned_bytes":wn});
        }
        let mut h = Sha256::new();
        let mut n = 0u64;
        grass.input(&inst, &ring, &mut |b| {
            n += b.len() as u64;
            h.update(b)
        });
        let got = hex(&h.finalize());
        let (want, wn) = file_sha(&region.join(format!("terrain/grass-height-{k}/input.d12")));
        let ok = got == want && n == wn;
        fails += !ok as usize;
        row["grass_input"] = json!({"equal":ok,"sha256":got,"bytes":n});
        let mut h = Sha256::new();
        let mut n = 0u64;
        grass.runtime(&inst, &retained_grass_input_path(&repo_text, key), &mut |b| {
            n += b.len() as u64;
            h.update(b)
        });
        let got = hex(&h.finalize());
        let (want, wn) = file_sha(&region.join(format!("terrain/grass-height-{k}/runtime-grass.d12")));
        let ok = got == want && n == wn;
        fails += !ok as usize;
        row["runtime_grass"] = json!({"equal":ok,"sha256":got,"bytes":n});
        row["seconds"] = json!(t.elapsed().as_secs_f64());
        eprintln!("{}", row);
        rows.push(row);
        let _ = key_text(key);
    }
    let shared: Value = shared.iter().map(|(k, (u, total))| (k.to_string(), json!({"unique_allocations":u.len(),"unique_bytes":u.values().sum::<usize>(),"referenced_bytes":total}))).collect::<serde_json::Map<_, _>>().into();
    let report = json!({"windows":rows,"shared_assets":shared,"failures":fails,"grass_tail_bytes":grass.tail().len()});
    println!("{}", serde_json::to_string_pretty(&report["shared_assets"]).unwrap());
    if let Some(o) = out {
        std::fs::write(o, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    println!("FAILURES {fails}");
    std::process::exit(if fails == 0 { 0 } else { 1 });
}
