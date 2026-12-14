//! Check collision around a Blood Moor hut on the joined camp and moor plan with objects stamped.
//! Each hero position must be open for both the centre cell and the player footprint. Interpolated
//! monster aim points are diagnostic only. The text map shows both sets of points in act sub-tiles.
use d2r_game::objcol;
use d2r_game::path;
use d2r_game::walkability::CollisionGrid;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_packets::RingOutputs;
use d2r_map::generation::window_producer::TerrainCompute;
use d2r_map::generation::window_producer::{variation_factory, EngineConfig, ProducerInputs, WindowEngine};
use d2r_map::generation::world::WorldConfig;
use std::path::PathBuf;
use std::sync::Arc;

const SEED: u32 = 0x5cb5_9a39;

/// Player positions around the hut in act sub-tiles.
const HERO: &[[i32; 2]] = &[
    [4734, 5678], [4735, 5679], [4735, 5682], [4736, 5679], [4738, 5682], [4742, 5670], [4742, 5673], [4743, 5667],
    [4744, 5672], [4744, 5673], [4744, 5674], [4744, 5675], [4744, 5676], [4745, 5640], [4745, 5674], [4746, 5647],
    [4746, 5649], [4747, 5665], [4747, 5666], [4747, 5667], [4747, 5668], [4747, 5669], [4747, 5670], [4747, 5671],
    [4747, 5672], [4748, 5649], [4748, 5666], [4748, 5669], [4749, 5654], [4749, 5655], [4749, 5669], [4749, 5670],
    [4751, 5659], [4752, 5651], [4753, 5652], [4753, 5661], [4757, 5660], [4762, 5665], [4768, 5664], [4747, 5655],
];

/// Interpolated monster aim points in act sub-tiles.
const MONSTER: &[[i32; 2]] = &[
    [4734, 5680], [4741, 5663], [4741, 5671], [4742, 5670], [4742, 5672], [4743, 5660], [4743, 5663], [4743, 5666],
    [4743, 5668], [4743, 5669], [4743, 5672], [4744, 5673], [4746, 5672], [4747, 5668], [4747, 5669], [4747, 5670],
    [4749, 5658], [4750, 5654], [4744, 5637],
];

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

struct NoTerrain;
impl TerrainCompute for NoTerrain {
    fn compute(&self, _packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        Err(d2r_map::generation::window_producer::ProducerError::Unresolved("moor hut collision test: no terrain compute".into()))
    }
    fn label(&self) -> String {
        "moor hut collision test: none".into()
    }
}

#[test]
fn blood_moor_hut_player_positions_are_walkable() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(NoTerrain))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(SEED), 0, &[1, 2], &opts)?;
    let p = j.plan.clone();
    let origin = [p.origin_tiles[0] * 5, p.origin_tiles[1] * 5];
    println!("seed {SEED:#010x} ({SEED}): joined plan 1+2 origin {:?} act tiles = {origin:?} act sub-tiles", p.origin_tiles);
    for l in &j.levels {
        println!(
            "  level {} {}: act tiles origin {:?} size {:?}; plan offset {:?}; pieces {:?}, wild rooms {:?}",
            l.level, l.name, l.origin_tiles, l.size_tiles, l.offset_tiles, l.pieces, l.wild_rooms
        );
    }
    let moor = j.levels.iter().find(|l| l.level == 2).ok_or("no Blood Moor in the joined plan")?;
    for i in moor.pieces.clone() {
        let pc = &p.pieces[i];
        let t0 = pc.origin_tiles.unwrap_or([pc.cell[0] * 8, pc.cell[1] * 8]);
        let size = pc.size_tiles.unwrap_or([0, 0]);
        let s0 = [origin[0] + t0[0] * 5, origin[1] + t0[1] * 5];
        println!(
            "  moor piece {i}: lvlprest {} file {} cell {:?} tile origin {t0:?} size {size:?} -> act sub-tiles {s0:?}..{:?}",
            pc.def,
            pc.file,
            pc.cell,
            [s0[0] + size[0] * 5, s0[1] + size[1] * 5]
        );
    }
    for u in p.preset_units.iter().filter(|u| moor.pieces.contains(&(u.piece as usize))) {
        println!(
            "  moor preset unit: piece {} type {} id {} {:?} at act sub-tile {:?}",
            u.piece,
            u.unit_type,
            u.id,
            u.name,
            [origin[0] + u.subtile[0], origin[1] + u.subtile[1]]
        );
    }

    let engine = WindowEngine::new(inputs.with_plan(j.plan)?, EngineConfig::default());
    let gate = engine.piece_gate(0)?;
    assert_eq!(gate.origin, [0, 0], "plan collision origin");
    let mut grid = CollisionGrid::from_bmcol(&gate.to_bmcol())?;
    let read = |rel: &str| -> Result<Vec<u8>, String> { files.read(rel).map_err(|e| format!("{rel}: {}", e.0)) };
    let presets = p.preset_units.iter().filter(|u| u.unit_type == 2).filter_map(|u| u.objects_record.map(|r| (r, u.subtile)));
    let o = d2r_map::generation::world::ORIGIN_TILE;
    let wild = p.wild.units.iter().filter(|u| u.unit_type == 2).map(|u| {
        (u.id, [(u.room[0] as i64 - o[0]) * 5 + u.subtile[0] as i64, (u.room[1] as i64 - o[1]) * 5 + u.subtile[1] as i64])
    });
    let (pr, wr) = objcol::stamp_plan_objects(
        &mut grid,
        &read("data/global/excel/objects.txt")?,
        &read("data/global/excel/objpreset.txt")?,
        p.act as u32,
        presets,
        wild,
    )?;
    println!("objects stamped: presets {} blocking, wild {} blocking", pr.blocked, wr.blocked);

    let plan = |a: [i32; 2]| [a[0] - origin[0], a[1] - origin[1]];
    let cell_blocked = |a: [i32; 2]| {
        let c = plan(a);
        !grid.player_walkable_cell(c[0] as i64, c[1] as i64)
    };
    let foot_blocked = |a: [i32; 2]| path::blocked(&grid, plan(a), path::PLAYER_SIZE, path::mask::PLAYER_PATH);
    let mut hero_hits = Vec::new();
    for &h in HERO {
        if cell_blocked(h) || foot_blocked(h) {
            hero_hits.push((h, cell_blocked(h), foot_blocked(h)));
        }
    }
    let mut mon_hits = Vec::new();
    for &m in MONSTER {
        if cell_blocked(m) {
            mon_hits.push(m);
        }
    }
    println!("hero positions on blocked cells (cell, player footprint): {}/{}: {hero_hits:?}", hero_hits.len(), HERO.len());
    println!("monster aim points on blocked cells: {}/{}: {mon_hits:?}", mon_hits.len(), MONSTER.len());

    // ASCII window: '#' blocked for the player, '.' open, 'H' hero point, 'M' monster point (uppercase on a
    // blocked cell: 'X' hero, 'W' monster).
    let (x0, x1, y0, y1) = (4700, 4800, 5615, 5700);
    let mut out = String::new();
    out.push_str(&format!("window x {x0}..{x1}, y {y0}..{y1} (act sub-tiles, x right, y down)\n"));
    for y in y0..y1 {
        out.push_str(&format!("{y} "));
        for x in x0..x1 {
            let a = [x, y];
            let b = cell_blocked(a);
            let ch = if HERO.contains(&a) {
                if b { 'X' } else { 'H' }
            } else if MONSTER.contains(&a) {
                if b { 'W' } else { 'M' }
            } else if b {
                '#'
            } else {
                '.'
            };
            out.push(ch);
        }
        out.push('\n');
    }
    println!("{out}");
    if let Ok(dir) = std::env::var("REALM_LIVE_OUT") {
        std::fs::write(PathBuf::from(dir).join("moor_hut_window.txt"), &out)?;
    }
    assert!(hero_hits.is_empty(), "blocked hero positions near the hut: {hero_hits:?}");
    Ok(())
}
