//! Wall layout of one generated level: every wall tile of the placed
//! preset pieces (all DS1 wall layers) and of the out rooms (their prepared grids, stamps
//! included), the DS1 preset units, the waypoint and shrine rooms. Level-local tiles.
//! Used to compare a generated level with the in-game automap.
//!
//!   level_walls --level cold-plains --seed 3101 --difficulty 0 --out walls.json
//!
//! Game data is read from the extraction under `D2R_ROOT` (default: the repo root).
use std::path::PathBuf;

use d2r_map::generation::assembly::Roots;
use d2r_map::generation::outdoor_official::{act1_create, generate_level, load_preset_ds1, Tables};
use d2r_map::generation::seed_world::level_ref;
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| {
        args.iter()
            .position(|a| a == k)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let lid = level_ref(&arg("--level").unwrap_or("cold-plains".into())).ok_or("unknown level")?;
    let seed: u32 = arg("--seed").unwrap_or("3101".into()).parse()?;
    let diff: usize = arg("--difficulty").unwrap_or("0".into()).parse()?;
    let out = arg("--out").ok_or("--out <json>")?;
    let root = PathBuf::from(
        std::env::var("D2R_ROOT")
            .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()),
    );
    let mut src = Roots::layout(&root)?;
    let t = Tables::load(&mut src)?;
    let act = act1_create(&t, seed, diff)?;
    let lay = generate_level(&mut src, &act, lid)?;
    let mut pieces = Vec::new();
    for p in &lay.pieces {
        let (x0, y0) = (8 * p.cell[0], 8 * p.cell[1]);
        let mut walls = Vec::new();
        let mut objects = Vec::new();
        if !(p.ds1.is_empty() || p.ds1 == "0") {
            let d = load_preset_ds1(&mut src, &p.ds1)?;
            for (layer, (w, o)) in d.walls.iter().enumerate() {
                for ty in 0..p.size_tiles[1].min(d.height) {
                    for tx in 0..p.size_tiles[0].min(d.width) {
                        let i = (ty * d.width + tx) as usize;
                        let (w, o) = (
                            w.get(i).copied().unwrap_or(0),
                            o.get(i).copied().unwrap_or(0) & 0xFF,
                        );
                        if w != 0 || o != 0 {
                            walls.push(json!([x0 + tx, y0 + ty, o, w, layer]));
                        }
                    }
                }
            }
            for &(typ, id, x, y) in &d.objects {
                objects.push(json!([typ, id, x0 * 5 + x as i32, y0 * 5 + y as i32]));
            }
        }
        pieces.push(
            json!({"def": p.def, "name": p.name, "file": p.file, "ds1": p.ds1, "cell": p.cell,
            "sizeTiles": p.size_tiles, "walls": walls, "objects": objects}),
        );
    }
    let mut rooms = Vec::new();
    for r in lay.rooms.iter().filter(|r| r.piece.is_none()) {
        let (x0, y0) = (8 * r.cell[0], 8 * r.cell[1]);
        let mut walls = Vec::new();
        let mut units = Vec::new();
        if let Some(g) = &r.grids {
            for ty in 0..8 {
                for tx in 0..8 {
                    let i = (ty * 9 + tx) as usize;
                    let (w, o) = (
                        g.wall.get(i).copied().unwrap_or(0),
                        g.orient.get(i).copied().unwrap_or(0) & 0xFF,
                    );
                    if w != 0 || o != 0 {
                        walls.push(json!([x0 + tx, y0 + ty, o, w, 0]));
                    }
                }
            }
            for u in &g.units {
                units.push(json!([u[0], u[1], x0 * 5 + u[2], y0 * 5 + u[3]]));
            }
        }
        rooms.push(json!({"cell": r.cell, "flags": r.flags, "walls": walls, "units": units,
            "stamps": r.grids.as_ref().map(|g| g.stamps.iter().map(|s| json!([lay.sub_files[s[0] as usize], s[1], s[2], s[3]])).collect::<Vec<_>>())}));
    }
    let (cw, ch) = (lay.cells[0], lay.cells[1]);
    let mut waypoint = Vec::new();
    let mut shrines = Vec::new();
    for cy in 0..ch {
        for cx in 0..cw {
            let g = lay.grid0[(cy * cw + cx) as usize];
            if g & 0x30000 != 0 {
                waypoint.push([cx, cy]);
            }
            if g & 0xF000 != 0 {
                shrines.push([cx, cy]);
            }
        }
    }
    let v = json!({"level": lay.level, "name": lay.name, "mapSeed": seed, "difficulty": diff, "rect": lay.rect,
        "cells": lay.cells, "vis": lay.vis, "waypointCells": waypoint, "shrineCells": shrines,
        "pieces": pieces, "outRooms": rooms, "roads": lay.roads});
    std::fs::write(&out, serde_json::to_vec(&v)?)?;
    println!(
        "level {} seed {seed} diff {diff}: {} pieces, {} out rooms -> {out}",
        lay.level,
        lay.pieces.len(),
        rooms.len()
    );
    Ok(())
}
