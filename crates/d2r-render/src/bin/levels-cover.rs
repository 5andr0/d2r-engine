//! clientload level coverage: every level of every act planned from one map seed and its windows produced
//! through the connected client's generated source (`generated::runtime_producer`, as `WorldScene::open`),
//! without a scene, a window or the particle catalogue. One launch for all levels; a level's refusal or panic is
//! recorded and the next level follows (`generated::close_plan` between levels, as a reopen).
//!
//!     levels-cover --root <repo> --out <file.json> [--seed N] [--difficulty normal] [--levels 1,2,40-46|all]
//!                      [--windows N|all] [--groups] [--groups-only]
//!
//! `--windows`: how many stamped windows to produce per level, nearest to the plan start first (default 4, the
//! client's seed set). `--groups`: each level is replaced by its open-border group plan
//! (`WorldOpenOptions::plan_level`, `a+b+...`) and each distinct plan runs once (the client's group open). `--groups-only`: print the plans and exit (CPU only, no device).
//! The terrain compute of a produced window runs on the GPU, so run it through gpu_run.py.
//! Output: one JSON row per level (plan ms, stamped/void window counts, produced/empty/failed windows, the first
//! refusal text) and a summary by refusal class on stdout. Exit 0 always when the JSON was written.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    std::process::exit(match imp::run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("levels-cover: {e}");
            1
        }
    })
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("levels-cover needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::collections::BTreeMap;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::PathBuf;
    use std::time::Instant;

    use d2r_render::world_host::generated::{self, PlanArg};
    use serde_json::{Value, json};

    /// As `client::GENERATED_PIECES`.
    const PIECES: usize = 8;

    fn levels(spec: &str) -> Result<Vec<u32>, String> {
        if spec == "all" {
            return Ok((1..=136).collect());
        }
        let mut out = Vec::new();
        for part in spec.split(',').filter(|p| !p.is_empty()) {
            let (a, b) = part.split_once('-').unwrap_or((part, part));
            let (a, b) = (a.trim().parse::<u32>().map_err(|e| format!("{part}: {e}"))?, b.trim().parse::<u32>().map_err(|e| format!("{part}: {e}"))?);
            out.extend(a..=b);
        }
        Ok(out)
    }

    fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
        p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "panic".into())
    }

    /// The refusal class: the text up to the first digit run or quote, so rooms, tiles and windows group.
    fn class(e: &str) -> String {
        let mut s: String = e.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect();
        if let Some(i) = s.find(" (") {
            s.truncate(i);
        }
        s.chars().take(160).collect()
    }

    pub fn run() -> Result<(), String> {
        let mut root = PathBuf::from(".");
        let mut out = PathBuf::from("levels-cover.json");
        let (mut seed, mut difficulty, mut spec, mut windows) = (1_234_179_226u32, "normal".to_owned(), "all".to_owned(), Some(4usize));
        let mut groups = false;
        let mut it = std::env::args().skip(1);
        while let Some(a) = it.next() {
            let mut v = || it.next().ok_or(format!("{a} needs a value"));
            match a.as_str() {
                "--root" => root = PathBuf::from(v()?),
                "--out" => out = PathBuf::from(v()?),
                "--seed" => {
                    let s = v()?;
                    seed = s.strip_prefix("0x").map_or_else(|| s.parse::<u32>().map_err(|e| e.to_string()), |h| u32::from_str_radix(h, 16).map_err(|e| e.to_string()))?
                }
                "--difficulty" => difficulty = v()?,
                "--groups" => groups = true,
                "--groups-only" => {
                    groups = true;
                    windows = Some(usize::MAX - 1);
                }
                "--levels" => spec = v()?,
                "--windows" => windows = match v()?.as_str() {
                    "all" => None,
                    n => Some(n.parse::<usize>().map_err(|e| e.to_string())?),
                },
                other => return Err(format!("unknown argument {other}")),
            }
        }
        let diff = d2r_map::generation::seed_world::difficulty_ref(&difficulty).ok_or("difficulty")?;
        d2r_assets::gamefiles::init_from_env().map_err(|e| e.0)?;
        let mut rows = Vec::new();
        let mut classes: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        let mut plans: Vec<(u32, String)> = Vec::new();
        for level in levels(&spec)? {
            let name = if groups {
                let o = d2r_render::world_frame::WorldOpenOptions {
                    root: root.clone(), extent: [1920, 1080], backend: "dx12".into(), seed, level: level.to_string(), difficulty: difficulty.clone(),
                };
                o.plan_level()
            } else {
                level.to_string()
            };
            if !plans.iter().any(|(_, p)| *p == name) {
                plans.push((level, name));
            }
        }
        println!("LEVELS plans [{}]: {}", plans.len(), plans.iter().map(|(l, p)| format!("{l}:{p}")).collect::<Vec<_>>().join(" "));
        if windows == Some(usize::MAX - 1) {
            return Ok(());
        }
        for (level, name) in plans {
            let t0 = Instant::now();
            let plan = PlanArg::Seed { seed, difficulty: diff, level: name.clone() };
            let mut row = json!({"level": level, "plan": name});
            let r = catch_unwind(AssertUnwindSafe(|| -> Result<Value, String> {
                let (producer, _pieces, _facts) = generated::runtime_producer(&root, PIECES, Some(&plan), None).map_err(|e| e.to_string())?;
                let plan_ms = t0.elapsed().as_secs_f64() * 1e3;
                let near = generated::plan_start().unwrap_or([0., 0.]);
                let (stamped, void) = generated::stamped_windows(near).map_err(|e| e.to_string())?;
                let (mut produced, mut empty, mut failed, mut first) = (0usize, 0usize, 0usize, None::<String>);
                let t1 = Instant::now();
                for k in stamped.iter().take(windows.unwrap_or(usize::MAX)) {
                    match catch_unwind(AssertUnwindSafe(|| producer(*k))) {
                        Ok(Ok(Some(_))) => produced += 1,
                        Ok(Ok(None)) => empty += 1,
                        Ok(Err(e)) => {
                            failed += 1;
                            first.get_or_insert(format!("window {k}: {e}"));
                        }
                        Err(p) => {
                            failed += 1;
                            first.get_or_insert(format!("window {k}: PANIC {}", panic_text(p)));
                        }
                    }
                }
                Ok(json!({"plan_ms": plan_ms, "start": near, "stamped": stamped.len(), "void": void.len(), "produced": produced,
                    "empty": empty, "failed": failed, "produce_ms": t1.elapsed().as_secs_f64() * 1e3, "refusal": first}))
            }));
            match r {
                Ok(Ok(v)) => {
                    if let Some(e) = v["refusal"].as_str() {
                        classes.entry(class(e.split_once(": ").map_or(e, |x| x.1))).or_default().push(level);
                    }
                    row.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
                }
                Ok(Err(e)) => {
                    classes.entry(class(&e)).or_default().push(level);
                    row["refusal"] = json!(format!("plan: {e}"));
                }
                Err(p) => {
                    let e = format!("PANIC {}", panic_text(p));
                    classes.entry(class(&e)).or_default().push(level);
                    row["refusal"] = json!(format!("plan: {e}"));
                }
            }
            if let Err(e) = generated::close_plan() {
                row["close"] = json!(e);
            }
            row["ms"] = json!(t0.elapsed().as_secs_f64() * 1e3);
            println!("LEVELS {}", row);
            rows.push(row);
            std::fs::write(&out, serde_json::to_string_pretty(&json!({"seed": seed, "difficulty": difficulty, "levels": rows})).unwrap())
                .map_err(|e| e.to_string())?;
        }
        let ok = rows.iter().filter(|r| r["refusal"].is_null()).count();
        println!("LEVELS summary: {ok} of {} levels without a refusal", rows.len());
        for (c, ls) in &classes {
            println!("LEVELS class [{}] {:?}: {c}", ls.len(), ls);
        }
        Ok(())
    }
}
