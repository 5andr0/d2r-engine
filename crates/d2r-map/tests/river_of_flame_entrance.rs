//! rof: the River of Flame (107) generated from the installed game files, its entrance
//! stairs (warp slot 0 to the City of the Damned, LvlWarp 70) and the play start beside them.
//!
//! Needs the installed game storage: `D2R_GAME_FILES=<cache>`; the tests fail without it.
//! `D2R_ROF_OUT=<file>` writes the facts as JSON.

use std::path::{Path, PathBuf};

use d2r_map::generation::assembly::Roots;
use d2r_map::generation::entrance::{arrival_hd, entrance_warps, load_lvlwarp};
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{level_ref, PlanOptions, SeedGenerator};

fn root() -> PathBuf {
    d2r_assets::gamefiles::require();
    std::env::var("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
}

#[test]
fn river_of_flame_entrance_stairs() {
    let root = root();
    let lid = level_ref("river-of-flame").expect("name");
    assert_eq!(lid, 107);
    let mut g = SeedGenerator::open(&root).expect("open");
    let mut src = Roots::layout(&root).expect("roots");
    let lvlwarp = load_lvlwarp(&mut src).expect("lvlwarp.txt");
    let w70 = &lvlwarp[&70];
    assert_eq!((w70.offset, w70.exit_walk), ([0, 0], [5, 2]), "LvlWarp 70 Act 4 Lava to Mesa");
    let mut facts = Vec::new();
    for seed in [3101u32, 12345, 1] {
        for diff in 0..3usize {
            let p = g.level_plan(UserSeed::CommandLine(seed), diff, lid, &PlanOptions::default()).unwrap_or_else(|e| panic!("seed {seed} diff {diff}: {e}"));
            assert_eq!(p.plan.vis[0], 106, "Vis0 = City of the Damned");
            let ws = entrance_warps(&mut src, g.tables(), &p.plan, 106).expect("entrance");
            assert_eq!(ws.len(), 1, "seed {seed} diff {diff}: one entrance piece, got {ws:?}");
            let w = &ws[0];
            assert_eq!((w.slot, w.warp_id), (0, 70));
            let [tw, th] = [p.plan.size_cells[0] * 8, p.plan.size_cells[1] * 8];
            let t = w.tile();
            assert!(t[0] >= 0 && t[1] >= 0 && t[0] < tw && t[1] < th, "warp tile {t:?} inside the plan {tw}x{th}");
            let a = arrival_hd(w, w70);
            facts.push(serde_json::json!({"seed": seed, "difficulty": diff, "planTiles": [tw, th], "pieces": p.plan.pieces.len(),
                "warp": w, "arrival": a}));
            eprintln!("seed {seed} diff {diff}: plan {tw}x{th} tiles, entrance def {} file {} cells {:?} -> appear {:?} walk to {:?}", w.def, w.file, w.cells, a.appear_hd, a.walk_to_hd);
        }
    }
    if let Ok(out) = std::env::var("D2R_ROF_OUT") {
        std::fs::write(out, serde_json::to_vec_pretty(&facts).unwrap()).unwrap();
    }
}

/// The Chaos Sanctuary (108) generated from the installed files has exactly one `DiabloStart`
/// preset object (objects.txt "diablo start point"): the star centre `--start-map chaos-sanctuary`
/// starts at.
#[test]
fn chaos_sanctuary_star_centre() {
    let root = root();
    let lid = level_ref("chaos-sanctuary").expect("name");
    assert_eq!(lid, 108);
    let mut g = SeedGenerator::open(&root).expect("open");
    for seed in [3101u32, 12345, 1] {
        let p = g.level_plan(UserSeed::CommandLine(seed), 0, lid, &PlanOptions::default()).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        let stars: Vec<_> = p.plan.preset_units.iter().filter(|u| u.unit_type == 2 && u.class.as_deref() == Some("DiabloStart")).collect();
        let seals = p.plan.preset_units.iter().filter(|u| u.unit_type == 2 && u.class.as_deref().is_some_and(|c| c.starts_with("DiabloSeal"))).count();
        let [tw, th] = [p.plan.size_cells[0] * 8, p.plan.size_cells[1] * 8];
        eprintln!("seed {seed}: plan {tw}x{th} tiles, {} pieces, {} preset units, DiabloStart {:?}, seals {seals}", p.plan.pieces.len(), p.plan.preset_units.len(), stars.iter().map(|u| (u.piece, u.hd, u.id, u.objects_record)).collect::<Vec<_>>());
        assert_eq!(stars.len(), 1, "seed {seed}: one DiabloStart");
        let h = stars[0].hd;
        assert!(h[0] >= 0 && h[1] >= 0 && h[0] < tw * 10 && h[1] < th * 10, "star {h:?} inside the plan");
    }
}
