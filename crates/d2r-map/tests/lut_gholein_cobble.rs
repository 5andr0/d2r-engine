//! lut_gholein_cobble: Lut Gholein cobble floors against the sand. Prints the floor mask
//! records of the Act II town plan (seed 688935003) as a grid, and the unresolved floor entries,
//! so the edge tiles (`act2/town/ground.dt1` sequences 18..25, 33..36 -> masks 47..58) can be
//! checked. Reads the installed game storage: run alone with `D2R_GAME_FILES` (`--ignored`).
use d2r_map::generation::assembly::Roots;
use d2r_map::generation::floors::{FloorReader, FloorTables, piece_floors};
use d2r_map::generation::layout::LayoutTables;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

#[test]
#[ignore = "report only; needs D2R_GAME_FILES"]
fn lut_gholein_floor_records_report() {
    d2r_assets::gamefiles::require();
    let r = root();
    let mut g = SeedGenerator::open(&r).expect("layout roots");
    let mut roots = Roots::from_window_sources(&r).expect("roots");
    let tables = FloorTables::load(&mut roots).expect("floor tables");
    let layout_tables = LayoutTables::load(&mut Roots::layout(&r).unwrap()).unwrap();
    let mut reader = FloorReader::new(&mut roots);
    let seed: u32 = std::env::var("COBBLE_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(688935003);
    let lid: i32 = std::env::var("COBBLE_LEVEL").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
    let sp = g.level_plan(UserSeed::CommandLine(seed), 0, lid, &PlanOptions::default()).unwrap_or_else(|e| panic!("level {lid}: {e}"));
    let layout = serde_json::to_value(sp.plan.to_layout(&layout_tables).unwrap()).unwrap();
    eprintln!("layout keys: {:?}", layout.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()));
    eprintln!("tiles: {}", serde_json::to_string(&layout["tiles"]).unwrap().chars().take(600).collect::<String>());
    let f = piece_floors(&layout, 0, [1024, 1024], &tables, &mut reader).expect("floors");
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    for u in &f.unresolved {
        *reasons.entry(u["reason"].as_str().unwrap_or("?").chars().take(90).collect()).or_default() += 1;
    }
    eprintln!("combined {} records, unresolved {} by reason {reasons:#?}", f.combined.len(), f.unresolved.len());
    let mut masks: BTreeMap<u32, usize> = BTreeMap::new();
    for c in &f.combined {
        *masks.entry(c.record[1] * 100 + c.record[2]).or_default() += 1;
    }
    eprintln!("mask*100+role counts: {masks:?}");
    let at: HashMap<[i64; 2], [u32; 4]> = f.combined.iter().map(|c| (c.tile, c.record)).collect();
    let unres: HashMap<[i64; 2], String> = f
        .unresolved
        .iter()
        .filter_map(|u| {
            let c = u["cell"].as_array()?;
            let t = u["tile"].as_array()?;
            Some(([c[0].as_i64()? * 8 + t[0].as_i64()?, c[1].as_i64()? * 8 + t[1].as_i64()?], u.to_string()))
        })
        .collect();
    for (i, (k, v)) in unres.iter().enumerate().take(12) {
        eprintln!("unresolved {k:?}: {}", v.chars().take(400).collect::<String>());
        let _ = i;
    }
    let (x0, x1) = (at.keys().map(|k| k[0]).min().unwrap_or(0), at.keys().map(|k| k[0]).max().unwrap_or(0));
    let (z0, z1) = (at.keys().map(|k| k[1]).min().unwrap_or(0), at.keys().map(|k| k[1]).max().unwrap_or(0));
    eprintln!("grid x {x0}..={x1} z {z0}..={z1} ('..' none, '##' mask 1, 'uu' unresolved, else mask id)");
    for z in z0..=z1 {
        let mut s = format!("{z:4} ");
        for x in x0..=x1 {
            s += &match (at.get(&[x, z]), unres.contains_key(&[x, z])) {
                (Some(r), _) if r[0] == 1 && r[1] == 1 => "##".into(),
                (Some(r), _) if r[0] == 1 => format!("{:02}", r[1] % 100),
                (Some(_), true) => "u0".into(),
                (None, true) => "uu".into(),
                (Some(_), false) => "00".into(),
                _ => "..".into(),
            };
        }
        eprintln!("{s}");
    }
}
