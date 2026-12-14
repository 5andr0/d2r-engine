//! 1209 CPU census (needs D2R_GAME_FILES): which installed particle programs call a camera function
//! (`view.direction`, `view.position`, `view.axis*`), per stage, and a count per directory.
//! Usage: view_census [path-prefix ...] (default: every `.particles` under `data/hd/vfx/particles/`).
//! Output: one `VIEW\t<path>\t<symbols>\t<layer:stage list>` line per program that reads the camera, then
//! `DIR\t<directory>\t<reading>\t<total>` per two-level directory below `particles/`, then `BIND` failures.
use d2r_particles::pvm::EffectProgram;
use std::collections::{BTreeMap, BTreeSet};

fn main() {
    let gf = d2r_assets::gamefiles::require();
    // `--defs <substring> [<prefix>]`: the HD definitions (default prefix `data/hd/objects/`; the map presets are under
    // `data/hd/env/preset/`) whose VFX components name a program containing <substring>.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--defs") {
        let needle = args.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
        let prefix = args.get(2).map_or("data/hd/objects/".to_string(), |s| s.to_ascii_lowercase());
        let mut defs: Vec<String> = gf.paths().map(|p| p.replace('\\', "/").to_ascii_lowercase()).filter(|p| p.starts_with(prefix.as_str()) && p.ends_with(".json")).collect();
        defs.sort();
        defs.dedup();
        for d in defs {
            let Some(v) = gf.read(&d).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { continue };
            for e in v["entities"].as_array().into_iter().flatten() {
                for c in e["components"].as_array().into_iter().flatten() {
                    let f = c["filename"].as_str().unwrap_or("").to_ascii_lowercase();
                    if c["type"] == "VfxDefinitionComponent" && f.contains(&needle) {
                        println!("DEF\t{d}\t{}\t{f}", e["name"].as_str().unwrap_or(""));
                    }
                }
            }
        }
        return;
    }
    let prefixes: Vec<String> = {
        let a: Vec<String> = std::env::args().skip(1).map(|s| s.to_ascii_lowercase()).collect();
        if a.is_empty() { vec!["data/hd/vfx/particles/".to_string()] } else { a }
    };
    let mut paths: Vec<String> = gf
        .paths()
        .map(|p| p.replace('\\', "/").to_ascii_lowercase())
        .filter(|p| p.ends_with(".particles") && prefixes.iter().any(|x| p.starts_with(x.as_str())))
        .collect();
    paths.sort();
    paths.dedup();
    let mut dirs: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut failed = 0usize;
    for p in &paths {
        let dir = p.trim_start_matches("data/hd/vfx/particles/").split('/').take(2).collect::<Vec<_>>().join("/");
        let e = dirs.entry(dir).or_default();
        e.1 += 1;
        let program = match gf.read(p).map_err(|e| e.to_string()).and_then(|b| EffectProgram::bind(&b).map_err(|e| format!("{e:?}"))) {
            Ok(program) => program,
            Err(err) => {
                failed += 1;
                println!("BIND\t{p}\t{err}");
                continue;
            }
        };
        let mut symbols = BTreeSet::new();
        let mut where_ = Vec::new();
        for (li, l) in program.layers.iter().enumerate() {
            for (stage, s) in [("init", &l.init), ("physics", &l.physics), ("fixed", &l.time_fixed), ("varying", &l.time_varying)] {
                let v: Vec<&str> = s.functions.iter().map(|f| f.symbol.as_str()).filter(|f| f.starts_with("view.")).collect();
                if !v.is_empty() {
                    where_.push(format!("{li}:{stage}"));
                    symbols.extend(v.into_iter().map(|f| f.split('_').next().unwrap_or(f).to_string()));
                }
            }
        }
        if !symbols.is_empty() {
            e.0 += 1;
            println!("VIEW\t{p}\t{}\t{}", symbols.into_iter().collect::<Vec<_>>().join(","), where_.join(" "));
        }
    }
    for (d, (r, t)) in &dirs {
        println!("DIR\t{d}\t{r}\t{t}");
    }
    let reading: usize = dirs.values().map(|v| v.0).sum();
    println!("TOTAL\t{} programs, {reading} read the camera, {failed} did not bind", paths.len());
}
