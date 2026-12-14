//! 904 exp-orb scenario on `pvm::set::InstanceSet`: four doomknight3 ambient orbs spawned at H = 4.5, moved
//! every frame, a same-frame colour swap and a despawn. Writes, for every instance segment, the probe
//! live lines it received (`<out>/seg-<handle>-<key>.script`) and its captureFrame lines (`.jsonl`) so each
//! segment can be compared byte-for-byte with a fresh probe run fed the same lines; prints the cost report.
//! Usage: pvm-orbs <doomknight3 dir> <out dir> [frames=900] [swap=300] [despawn=450]
use d2r_particles::pvm::capture;
use d2r_particles::pvm::set::{InstanceSet, ProgramCache, SpawnParams, root_word_policy};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(&a[1]);
    let out = std::path::PathBuf::from(&a[2]);
    std::fs::create_dir_all(&out).unwrap();
    let frames: usize = a.get(3).map(|v| v.parse().unwrap()).unwrap_or(900);
    let swap_at: usize = a.get(4).map(|v| v.parse().unwrap()).unwrap_or(300);
    let despawn_at: usize = a.get(5).map(|v| v.parse().unwrap()).unwrap_or(450);
    let keys = ["col", "fir", "pos", "unh"];
    let mut cache = ProgramCache::default();
    let mut plans = BTreeMap::new();
    let t0 = std::time::Instant::now();
    for k in keys {
        let bytes = std::fs::read(dir.join(format!("vfx_doomknight3_ambient_{k}.particles"))).unwrap();
        let p = cache.load(k, &bytes).unwrap();
        plans.insert(k, capture::plan(&p).unwrap());
    }
    let bind_ms = t0.elapsed().as_secs_f64() * 1e3;
    let mut set = InstanceSet::default();
    let f32r = |x: f64| x as f32;
    // owner path of orb i at frame f (H = 4.5 above a floor at y = 0, small bob, lateral wander)
    let pose = |i: usize, f: usize| -> ([f32; 3], [f32; 4], [f32; 3]) {
        let t = f as f64 / 60.0;
        let x0 = -24.0 + 7.0 * i as f64;
        let p = [f32r(x0 + 1.5 * (0.6 * t + i as f64).sin()), f32r(4.5 + 0.2 * (1.7 * t + i as f64).sin()), f32r(7.0 + 0.8 * t)];
        let v = [f32r(0.9 * (0.6 * t + i as f64).cos()), f32r(0.34 * (1.7 * t + i as f64).cos()), 0.8];
        (p, [0.0, 0.0, 0.0, 1.0], v)
    };
    let params = |key: &str, serial: u64, (t, q, v): ([f32; 3], [f32; 4], [f32; 3])| SpawnParams { root_word: root_word_policy(key, serial), t, q, velocity: v, color_variant: None, allow_reference_stubs: true };
    let mut handles: Vec<Option<(u64, &str)>> = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        let h = set.spawn(k, cache.programs[*k].clone(), &params(k, i as u64, pose(i, 0))).unwrap();
        handles.push(Some((h, k)));
    }
    let mut scripts: BTreeMap<u64, (String, String, String)> = BTreeMap::new(); // handle -> (key, script, jsonl)
    let mut swap_us = 0.0;
    let mut frame_ms = Vec::with_capacity(frames);
    for f in 0..frames {
        if f == swap_at {
            // same-frame colour swap: orb 0 (col) becomes fir at its current pose
            let (old, _) = handles[0].unwrap();
            let t = std::time::Instant::now();
            let h = set.swap(old, "fir", cache.programs["fir"].clone(), &params("fir", 100, pose(0, f))).unwrap();
            swap_us = t.elapsed().as_secs_f64() * 1e6;
            handles[0] = Some((h, "fir"));
        }
        if f == despawn_at {
            if let Some((h, _)) = handles[3].take() {
                set.despawn(h);
            }
        }
        for (i, hk) in handles.iter().enumerate() {
            let Some((h, k)) = hk else { continue };
            let (t, q, v) = pose(i, f);
            set.set_pose(*h, t, q, v);
            let e = scripts.entry(*h).or_insert_with(|| (k.to_string(), String::new(), String::new()));
            let fm = |xs: &[f32]| xs.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join(" ");
            writeln!(e.1, "tick 0.0166666675 pose {} {} vel {}", fm(&t), fm(&q), fm(&v)).unwrap();
        }
        let t = std::time::Instant::now();
        let failed = set.advance(1.0 / 60.0);
        frame_ms.push(t.elapsed().as_secs_f64() * 1e3);
        assert!(failed.is_empty(), "{failed:?}");
        for hk in handles.iter().flatten() {
            let (h, k) = *hk;
            let inst = set.get(h).unwrap();
            let e = scripts.get_mut(&h).unwrap();
            e.2.push_str(&inst.frame_json(&plans[k], inst.frame - 1, 256));
            e.2.push('\n');
        }
    }
    for (h, (k, s, j)) in &scripts {
        std::fs::write(out.join(format!("seg-{h}-{k}.script")), s).unwrap();
        std::fs::write(out.join(format!("seg-{h}-{k}.jsonl")), j).unwrap();
    }
    let mut sorted = frame_ms.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |p: f64| sorted[((sorted.len() - 1) as f64 * p) as usize];
    let mut costs = set.cost_report();
    costs.extend(set.despawned.iter().cloned());
    costs.sort_by_key(|c| c.handle);
    let report = serde_json::json!({
        "bind_ms_4_programs": bind_ms, "frames": frames, "swap_frame": swap_at, "swap_us": swap_us, "despawn_frame": despawn_at,
        "frame_ms": {"mean": frame_ms.iter().sum::<f64>() / frames as f64, "p50": pct(0.5), "p95": pct(0.95), "p99": pct(0.99), "max": pct(1.0)},
        "instances": costs,
    });
    let mut s = String::new();
    write!(s, "{}", serde_json::to_string_pretty(&report).unwrap()).unwrap();
    std::fs::write(out.join("cost.json"), &s).unwrap();
    std::io::stdout().write_all(s.as_bytes()).unwrap();
}
