//! path: CPU search for a map seed whose first Blood Moor spawns include a zombie1, for the
//! Zombie "hit -> run" GPU hold. No GPU, no plan geometry: only the spawn kind order.
//!
//! The viewer's monster picks the kind of each first unit by the SOURCE rarity pick over the level's candidates
//! (the region of `level_region` in its order, each registered kind with its monstats rarity, then the Hell
//! Bovine with rarity 1, HOST POLICY), on the spawn seed `D2Seed::for_unit(map seed ^ 0x1160_5BA7_0000_0000, 1)`,
//! which no other roll touches. So the kind order of the first spawns depends on the seed only; where and when they
//! spawn (the ray outside the framing) is not modelled here.
//!
//! GameFiles test (`D2R_GAME_FILES`). Prints the first kinds of each seed in `PATH_SEEDS`
//! (`from..to`, default 3101..3141) and checks the hold-4 seed 3101 against its GPU log (quillrat1, fallen1, fallen1, quillrat1, quillrat1).
use d2r_render::map_monsters::level_region;
use d2r_render::map_units::{D2Seed, rarity_pick};

/// The kinds registered in the viewer for the Blood Moor (monster APPROVED kinds) with their monstats rarity.
const REGISTERED: [(&str, i32); 3] = [("fallen1", 2), ("quillrat1", 2), ("zombie1", 2)];

fn first_kinds(levels: &str, monstats: &str, seed: u64, n: usize) -> Vec<&'static str> {
    let (_, _, _, region) = level_region(levels, monstats, "Blood Moor", seed).unwrap();
    let mut cands: Vec<(&'static str, i32)> = region.iter().filter_map(|m| REGISTERED.iter().find(|r| r.0.eq_ignore_ascii_case(m)).copied()).collect();
    cands.push(("hellbovine", 1));
    let mut s = D2Seed::for_unit(seed ^ 0x1160_5BA7_0000_0000, 1);
    (0..n).map(|_| if cands.len() == 1 { cands[0].0 } else { rarity_pick(&mut s, &cands).unwrap() }).collect()
}

#[test]
fn zombie_seed_search() {
    let game = d2r_assets::gamefiles::require();
    let text = |n: &str| {
        let rel = format!("data/global/excel/{n}");
        String::from_utf8(game.read_io(&rel).unwrap_or_else(|e| panic!("{rel}: {e}"))).unwrap_or_else(|e| panic!("{rel}: {e}"))
    };
    let (levels, monstats) = (text("levels.txt"), text("monstats.txt"));
    // Hold 4 (seed 3101, runs/ai4.log): the first units 1, 2, 5, 8, 9 were quillrat1 (unit 1, walk_to_unit),
    // fallen1 (2 with its party 3, 4), fallen1 (5 with 6, 7), quillrat1, quillrat1 (report: fallen1 first 2, quillrat1
    // first 3). The model must give that order.
    let k = first_kinds(&levels, &monstats, 3101, 5);
    println!("seed 3101: {k:?}");
    assert_eq!(k, ["quillrat1", "fallen1", "fallen1", "quillrat1", "quillrat1"], "seed 3101 against the GPU log");
    let range = std::env::var("PATH_SEEDS").unwrap_or_else(|_| "3101..3141".into());
    let (a, b) = range.split_once("..").unwrap();
    let (a, b): (u64, u64) = (a.parse().unwrap(), b.parse().unwrap());
    for seed in a..b {
        let k = first_kinds(&levels, &monstats, seed, 4);
        let mark = if k[0] == "zombie1" { "  <- zombie1 first" } else { "" };
        println!("seed {seed}: {k:?}{mark}");
    }
}
