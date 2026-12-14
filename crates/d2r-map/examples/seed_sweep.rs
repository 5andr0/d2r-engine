//! Map-seed sweep over the Act I window stage: no DS1 reads, no rooms.
//!
//!   seed_sweep bench [--n 20000] [--level 3]
//!       per-seed cost of act1_create alone and of act1_create + the level's window stage.
//!   seed_sweep window --seed N [--difficulty D] [--level 3]
//!       the level's rect, cells, vis and placed presets (def:file@cell) as JSON lines.
//!   seed_sweep sweep --fp FILE [--from 0] [--to 4294967296] [--threads T] [--difficulty D]
//!       every seed whose Cold Plains window matches the fingerprint FILE (JSON, see
//!       `Fingerprint`), written as JSON lines to stdout; progress on stderr.
//!
//! Game data is read from the extraction under `D2R_ROOT` (default: the repo root).
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use d2r_map::generation::assembly::Roots;
use d2r_map::generation::outdoor_official::{act1_create, Item, Outdoor, Tables};
use serde::Deserialize;
use serde_json::json;

/// A window-stage fingerprint read from screenshots. Every listed feature must hold.
#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct Fingerprint {
    /// Level whose window is checked (default 3, Cold Plains).
    #[serde(default = "cold_plains")]
    level: i32,
    /// Required level size in tiles [w, h] (None: any).
    size: Option<[i32; 2]>,
    /// Presets that must be placed: [def, file or -1, dx, dy] relative to the first entry's
    /// cell (the first entry's own dx, dy are ignored). An empty list matches any layout.
    #[serde(default)]
    pieces: Vec<[i32; 4]>,
    /// Position of a preset Def relative to another level's rect, act tiles:
    /// [def, otherLevel, dx, dy, tolerance] with d = piece centre - other level origin.
    #[serde(default)]
    relative: Vec<[i32; 5]>,
}

fn cold_plains() -> i32 {
    3
}

fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter()
        .position(|a| a == k)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn presets(o: &Outdoor) -> Vec<(i32, u32, [i32; 2])> {
    o.items()
        .into_iter()
        .filter_map(|i| match i {
            Item::Preset {
                cell, def, file, ..
            } => Some((def, file, cell)),
            _ => None,
        })
        .collect()
}

fn matches(fp: &Fingerprint, t: &Tables, seed: u32, diff: usize) -> Option<serde_json::Value> {
    let act = act1_create(t, seed, diff).ok()?;
    let rect = *act.rect.get(&fp.level)?;
    if let Some(s) = fp.size {
        if [rect[2], rect[3]] != s {
            return None;
        }
    }
    let mut o = Outdoor::new(&act, fp.level).ok()?;
    o.run().ok()?;
    let ps = presets(&o);
    if let Some(first) = fp.pieces.first() {
        let anchors: Vec<_> = ps
            .iter()
            .filter(|p| p.0 == first[0] && (first[1] < 0 || p.1 as i32 == first[1]))
            .collect();
        let ok = anchors.iter().any(|a| {
            fp.pieces[1..].iter().all(|q| {
                ps.iter().any(|p| {
                    p.0 == q[0]
                        && (q[1] < 0 || p.1 as i32 == q[1])
                        && p.2 == [a.2[0] + q[2], a.2[1] + q[3]]
                })
            })
        });
        if !ok {
            return None;
        }
    }
    for r in &fp.relative {
        let other = act.rect.get(&r[1])?;
        let sizes = |d: i32| t.prest(d).map(|p| (p.sx, p.sy)).unwrap_or((8, 8));
        let ok = ps.iter().any(|p| {
            if p.0 != r[0] {
                return false;
            }
            let (sx, sy) = sizes(p.0);
            let cx = rect[0] + 8 * p.2[0] + sx / 2 - other[0];
            let cy = rect[1] + 8 * p.2[1] + sy / 2 - other[1];
            (cx - r[2]).abs() <= r[4] && (cy - r[3]).abs() <= r[4]
        });
        if !ok {
            return None;
        }
    }
    Some(json!({"seed": seed, "difficulty": diff, "rect": rect,
        "pieces": ps.iter().map(|p| json!([p.0, p.1, p.2])).collect::<Vec<_>>()}))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).cloned().unwrap_or_default();
    let root = PathBuf::from(
        std::env::var("D2R_ROOT")
            .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()),
    );
    let mut src = Roots::layout(&root)?;
    let t = Tables::load(&mut src)?;
    let diff: usize = arg(&args, "--difficulty").unwrap_or("0".into()).parse()?;
    let level: i32 = arg(&args, "--level").unwrap_or("3".into()).parse()?;
    match mode.as_str() {
        "bench" => {
            let n: u32 = arg(&args, "--n").unwrap_or("20000".into()).parse()?;
            let s0 = Instant::now();
            let mut k = 0usize;
            for s in 1..=n {
                k += act1_create(&t, s, diff).map(|a| a.rect.len()).unwrap_or(0);
            }
            let a = s0.elapsed().as_secs_f64() * 1e6 / n as f64;
            let s1 = Instant::now();
            let mut items = 0usize;
            let mut fails = 0u32;
            for s in 1..=n {
                let Ok(act) = act1_create(&t, s, diff) else {
                    fails += 1;
                    continue;
                };
                match Outdoor::new(&act, level).and_then(|mut o| o.run().map(|_| o.items().len())) {
                    Ok(c) => items += c,
                    Err(_) => fails += 1,
                }
            }
            let b = s1.elapsed().as_secs_f64() * 1e6 / n as f64;
            println!("{n} seeds, 1 thread: act1_create {a:.1} us/seed; act1_create + level {level} window {b:.1} us/seed ({k} rects, {items} items, {fails} failures)");
        }
        "window" => {
            let seed: u32 = arg(&args, "--seed").ok_or("--seed")?.parse()?;
            let act = act1_create(&t, seed, diff)?;
            for (lid, r) in &act.rect {
                println!("{}", json!({"level": lid, "rect": r, "vis": act.vis(*lid)}));
            }
            let mut o = Outdoor::new(&act, level)?;
            o.run()?;
            println!(
                "{}",
                json!({"level": level, "cells": [o.cw, o.ch],
                "presets": presets(&o).iter().map(|p| format!("{}:{}@{},{}", p.0, p.1, p.2[0], p.2[1])).collect::<Vec<_>>()})
            );
        }
        "sweep" => {
            let fp: Fingerprint =
                serde_json::from_slice(&std::fs::read(arg(&args, "--fp").ok_or("--fp")?)?)?;
            let from: u64 = arg(&args, "--from").unwrap_or("0".into()).parse()?;
            let to: u64 = arg(&args, "--to").unwrap_or("4294967296".into()).parse()?;
            let threads: u64 = arg(&args, "--threads")
                .map(|s| s.parse())
                .transpose()?
                .unwrap_or_else(|| {
                    std::thread::available_parallelism()
                        .map(|n| n.get() as u64)
                        .unwrap_or(4)
                });
            let next = AtomicU64::new(from);
            let done = AtomicU64::new(0);
            let hits = AtomicU64::new(0);
            let start = Instant::now();
            const CHUNK: u64 = 1 << 16;
            std::thread::scope(|sc| {
                for _ in 0..threads {
                    sc.spawn(|| loop {
                        let a = next.fetch_add(CHUNK, Ordering::Relaxed);
                        if a >= to {
                            break;
                        }
                        let b = (a + CHUNK).min(to);
                        for s in a..b {
                            if let Some(v) = matches(&fp, &t, s as u32, diff) {
                                hits.fetch_add(1, Ordering::Relaxed);
                                println!("{v}");
                            }
                        }
                        let d = done.fetch_add(b - a, Ordering::Relaxed) + (b - a);
                        if d % (CHUNK * 256) < (b - a) {
                            let el = start.elapsed().as_secs_f64();
                            eprintln!(
                                "{d} seeds in {el:.0} s ({:.2} Mseed/s), {} hits, eta {:.0} min",
                                d as f64 / el / 1e6,
                                hits.load(Ordering::Relaxed),
                                (to - from - d) as f64 / (d as f64 / el) / 60.0
                            );
                        }
                    });
                }
            });
            eprintln!(
                "done: {} hits in {:.0} s",
                hits.load(Ordering::Relaxed),
                start.elapsed().as_secs_f64()
            );
        }
        _ => return Err("mode: bench | window | sweep".into()),
    }
    Ok(())
}
