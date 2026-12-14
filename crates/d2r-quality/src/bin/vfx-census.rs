//! vfx-census: one launch over every installed `.particles` program (CPU, DATA).
//!
//! Vfx Quality reaches the original particle runtime only as a LOD bias on the particle medium collection
//! (STATIC). This census finds the authored data that could react to that bias:
//! - `CParticleEffect` and `CLayerCompileCache` LOD fields (`LODMetricOverride`, `LODDistanceMin`/`Max`);
//! - VM host functions whose symbol mentions LOD, quality, attenuation or budget, per scope;
//! - a histogram of every host function symbol (top entries).
//!
//! Needs `D2R_GAME_FILES` (default `%LOCALAPPDATA%/D2RVS/cache`). Writes one JSON line per program that calls
//! a LOD-like function, or carries a non-default LOD field, to the path in the first argument.
use d2r_particles::pvm::bind::EffectProgram;
use std::collections::BTreeMap;
use std::io::Write;

const SCOPES: [&str; 4] = ["init", "physics", "time_fixed", "time_varying"];

fn interesting(symbol: &str) -> bool {
    let s = symbol.to_ascii_lowercase();
    ["lod", "quality", "attenuation", "budget", "spawnrate", "detail"].iter().any(|k| s.contains(k))
}

fn main() {
    if std::env::var_os(d2r_assets::gamefiles::ENV).is_none() {
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            // SAFETY: single-threaded start, before any other thread exists.
            unsafe { std::env::set_var(d2r_assets::gamefiles::ENV, std::path::Path::new(&l).join("D2RVS/cache")) };
        }
    }
    let files = match d2r_assets::gamefiles::init_from_env() {
        Ok(Some(f)) => f,
        other => {
            eprintln!("vfx-census: GameFiles unavailable: {:?}", other.err());
            std::process::exit(2);
        }
    };
    let mut out = std::env::args().nth(1).map(|p| std::io::BufWriter::new(std::fs::File::create(p).expect("output file")));
    let paths: Vec<String> = files.paths().filter(|p| p.ends_with(".particles")).map(str::to_owned).collect();
    let (mut programs, mut failed, mut layers) = (0usize, 0usize, 0usize);
    let mut symbols: BTreeMap<String, (usize, usize)> = BTreeMap::new(); // symbol -> (programs, layer scopes)
    let mut special: BTreeMap<(String, &str), usize> = BTreeMap::new(); // (symbol, scope) -> layer count
    let mut effect_lod: BTreeMap<String, usize> = BTreeMap::new();
    let mut layer_lod: BTreeMap<String, usize> = BTreeMap::new();
    let mut programs_special = 0usize;
    for p in &paths {
        let Ok(bytes) = files.read(p) else {
            failed += 1;
            continue;
        };
        let program = match EffectProgram::bind(&bytes) {
            Ok(x) => x,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        programs += 1;
        let model = program.model();
        let lod_of = |o: &d2r_particles::pvm::asset::Object| {
            format!("override {:?} min {:?} max {:?}", o.bool_("LODMetricOverride"), o.float("LODDistanceMin"), o.float("LODDistanceMax"))
        };
        let mut record = serde_json::json!({"path": p});
        let mut notable = false;
        for o in model.objects.iter().filter(|o| o.kind == "CParticleEffect") {
            let k = lod_of(o);
            *effect_lod.entry(k.clone()).or_default() += 1;
            if o.bool_("LODMetricOverride") == Some(true) {
                notable = true;
                record["effect_lod"] = k.into();
            }
        }
        let mut seen_here = std::collections::BTreeSet::new();
        let mut calls = Vec::new();
        for (li, lp) in program.layers.iter().enumerate() {
            layers += 1;
            if let Some(c) = model.objects.iter().find(|o| o.uid_is(&lp.source_uid)) {
                let k = lod_of(c);
                *layer_lod.entry(k.clone()).or_default() += 1;
                if c.bool_("LODMetricOverride") == Some(true) {
                    notable = true;
                    calls.push(serde_json::json!({"layer": li, "layer_lod": k}));
                }
            }
            for (si, scope) in lp.scopes().iter().enumerate() {
                for f in &scope.functions {
                    let e = symbols.entry(f.symbol.clone()).or_default();
                    e.1 += 1;
                    if seen_here.insert(f.symbol.clone()) {
                        e.0 += 1;
                    }
                    if interesting(&f.symbol) {
                        notable = true;
                        *special.entry((f.symbol.clone(), SCOPES[si])).or_default() += 1;
                        calls.push(serde_json::json!({"layer": li, "scope": SCOPES[si], "symbol": f.symbol, "kind": format!("{:?}", f.kind)}));
                    }
                }
            }
        }
        if notable {
            programs_special += 1;
            record["calls"] = calls.into();
            if let Some(o) = out.as_mut() {
                writeln!(o, "{record}").unwrap();
            }
        }
    }
    println!("programs {programs} failed {failed} layers {layers}; programs with LOD-like calls or LOD overrides {programs_special}");
    println!("== CParticleEffect LOD fields (effects)");
    for (k, n) in &effect_lod {
        println!("{n:6} {k}");
    }
    println!("== CLayerCompileCache LOD fields (layers)");
    for (k, n) in &layer_lod {
        println!("{n:6} {k}");
    }
    println!("== LOD / quality / attenuation / budget functions (symbol, scope: layer count)");
    for ((s, scope), n) in &special {
        println!("{n:6} {scope:12} {s}");
    }
    println!("== all host function symbols (programs, layer scopes), top 80 by programs");
    let mut all: Vec<_> = symbols.into_iter().collect();
    all.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    for (s, (np, nl)) in all.iter().take(80) {
        println!("{np:6} {nl:7} {s}");
    }
}
