//! Special tiles of a level's preset DS1s (coldplains, CPU): every wall-layer cell whose
//! orientation is 10 or 11, with its style (main index, `packed >> 20 & 63`), sequence (sub
//! index, `packed >> 8 & 255`), DS1 cell and plan-local HD centre `(tile origin + cell) * 10 + 5`.
//!
//! Then the plan's level points and each level's start (`JoinedPlan::level_start_hd`).
//!
//! Usage: camp_start [--seed 3101] [--level rogue-encampment+blood-moor]
//! Env: D2R_WINDOW_FIXTURE_ROOT, D2R_GAME_FILES.
use d2r_map::generation::outdoor_official::load_preset_ds1;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    d2r_assets::gamefiles::init_from_env()?;
    let seed: u32 = arg("--seed").unwrap_or("3101".into()).parse()?;
    let levels = level_refs(&arg("--level").unwrap_or("rogue-encampment+blood-moor".into())).ok_or("unknown level")?;
    let user = UserSeed::CommandLine(seed);
    let mut g = SeedGenerator::open(&root)?;
    let j = g.joined_plan(user, 0, &levels, &PlanOptions::default())?;
    let mut files = Vec::new();
    for (k, p) in j.plan.pieces.iter().enumerate() {
        let row = g.tables().prest(p.def as i32)?;
        if let Some(f) = row.file.get(p.file as usize).filter(|f| !f.is_empty() && f.as_str() != "0") {
            let f = f.replace('\\', "/").to_ascii_lowercase();
            files.push((k, p.def, p.file, p.tile_origin(), f.strip_prefix("data/global/tiles/").unwrap_or(&f).to_owned()));
        }
    }
    let mut total = 0;
    for (k, def, file, o, name) in files {
        let d = g.with_act1(user, 0, |_, src| load_preset_ds1(src, &name))??;
        let w = d.width as usize;
        for (layer, (wall, orient)) in d.walls.iter().enumerate() {
            for (i, (&v, &or)) in wall.iter().zip(orient.iter()).enumerate() {
                let o8 = or & 255;
                if o8 != 10 && o8 != 11 {
                    continue;
                }
                let (cx, cy) = ((i % w) as i32, (i / w) as i32);
                let hd = [(o[0] + cx) * 10 + 5, (o[1] + cy) * 10 + 5];
                println!(
                    "piece {k} def {def} file {file} {name}: wall layer {layer} cell ({cx}, {cy}) orientation {o8} packed 0x{v:08X} main {} sub {} empty {} -> plan HD {hd:?}",
                    v >> 20 & 63,
                    v >> 8 & 255,
                    v & 255 == 0
                );
                total += 1;
            }
        }
    }
    println!("{total} special-orientation wall cells");
    // The plan's level points (styles 30..33 of pieces whose LvlPrest record has Scan set) and
    // each level's start: its one type-0 point (JoinedPlan::level_start_hd).
    for q in &j.plan.level_points {
        println!("level point: piece {} type {} main {} sub {} DS1 tile {:?} plan tile {:?} HD {:?}", q.piece, q.kind, q.main, q.sub, q.ds1_tile, q.tile, q.hd);
    }
    for l in &j.levels {
        println!("level {} {}: start HD {:?} (centre tiles {:?})", l.level, l.name, j.level_start_hd(l.level), j.level_centre_tiles(l.level));
    }
    Ok(())
}
