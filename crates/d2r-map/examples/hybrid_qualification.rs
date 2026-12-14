//! Batch source catalogue qualification. Input data stays in the local asset root.

#[path = "hybrid/four_borders.rs"]
mod four_borders;

use d2r_map::generation::{
    assembly::{
        AssemblyInputs, DefinitionReader, ExpansionCache, InstalledCatalog, PresetFiles, Roots,
        assemble_typed,
    },
    ground::{GroundShared, ground_piece},
    hybrid::{
        self, AuthoredPiece, Catalogue, Cell, Journal, Mode, OpenSocket, Planner, Side, Spec, Start,
    },
    outdoor_official,
    piece_reflections::{PiecePlanes, PlaneModels, window_placed_hybrid},
    window_producer::endless_roots,
    world::ORIGIN_TILE,
};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("pass the local source repo path")?,
    );
    let total = Instant::now();
    let mut outdoor = Roots::layout(&root)?;
    let tables = outdoor_official::Tables::load(&mut outdoor)?;
    let mut floors = Roots::from_window_sources(&root)?;
    let mut collision = Roots::from_window_sources(&root)?;
    let mut evidence = hybrid::source::StaticEvidence::load(&mut floors, &mut collision)?;
    let mut assets = endless_roots(&root)?;
    let mut mesh_assets = endless_roots(&root)?;
    let ground = GroundShared::load(&root)?;
    let catalog =
        InstalledCatalog::from_catalog_json(&std::fs::read(root.join(".local/catalog.json"))?)?;
    let presets = PresetFiles::from_lvlprest_txt(&std::fs::read_to_string(
        root.join("artifacts/blood-moor-map-worker/source/data/global/excel/lvlprest.txt"),
    )?)?;
    let input = AssemblyInputs {
        catalog: &catalog,
        presets: &presets,
    };
    let mut definitions = DefinitionReader::with_cache(&mut assets, ExpansionCache::default());
    let mut qualified = Vec::new();
    let mut ground_findings = Vec::new();
    for mask in 0..16u8 {
        let sides: Vec<_> = Side::ALL
            .into_iter()
            .filter(|side| mask & side.bit() != 0)
            .collect();
        let mut count = 0;
        let mut errors = std::collections::BTreeMap::new();
        for seed in [151, 34, 3101, 3, 298, 1122, 1, 221, 17, 902, 2, 444] {
            let candidate = hybrid::source::outdoor_layout(&mut outdoor, &tables, seed, &sides)
                .and_then(|layout| {
                    let gate = evidence.gate(&layout)?;
                    let edges = hybrid::source::inspect_gate(&gate, &sides)?;
                    let source_sha256 = hybrid::source::source_sha256(&layout, &gate);
                    Ok((layout, edges, source_sha256))
                });
            match candidate {
                Ok((layout, edges, source_sha256)) => {
                    let entry = hybrid::Variant {
                        id: format!("outdoor-{mask:x}-{seed}"),
                        seed,
                        source_sha256,
                        edges,
                    };
                    println!("qualified candidate {}", serde_json::to_string(&entry)?);
                    if mask == 5 && seed == 151 {
                        let cell = Cell([-1, -1]);
                        let signed = hybrid::translated_layout(&layout, cell)?;
                        let piece = assemble_typed(&signed, ORIGIN_TILE, &input, &mut definitions)?;
                        let models = PlaneModels::from_roots(PlaneModels::host_roots(&root));
                        let planes = PiecePlanes::from_piece(cell.engine_index()?, &piece, &models)?;
                        let spans = window_placed_hybrid([&planes], -16, -48)?;
                        println!("signed 2D source reflection query assembled {} candidate placements, selected {}", planes.placed.len(), spans.len());
                    }
                    let heights = assemble_typed(&layout, ORIGIN_TILE, &input, &mut definitions)
                        .map_err(|err| err.to_string())
                        .and_then(|assembly| {
                            ground_piece(&assembly, &ground, &mut mesh_assets)
                                .map_err(|err| err.to_string())
                        })
                        .and_then(|surface| {
                            hybrid::source::seam_heights(&surface, &entry.edges)
                        });
                    match heights {
                        Ok(heights) => {
                            println!(
                                "HD seam {} {:?}",
                                entry.id,
                                heights
                                    .iter()
                                    .map(|v| {
                                        (
                                            v.iter().copied().reduce(f32::min),
                                            v.iter().copied().reduce(f32::max),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            );
                            ground_findings.push((entry.id.clone(), heights));
                        }
                        Err(err) => println!("HD seam {} unresolved: {err}", entry.id),
                    }
                    qualified.push(entry);
                    count += 1;
                    if count == 2 {
                        break;
                    }
                }
                Err(err) => {
                    *errors.entry(err).or_insert(0u32) += 1;
                }
            }
        }
        println!("mask {mask:x} {sides:?} candidates={count}, rejected={errors:?}");
    }
    assert_eq!(qualified.len(), 32, "all pinned collision candidates must qualify");
    assert_eq!(ground_findings.len(), 32, "all pinned HD seams must have source ground");
    let catalogue = Arc::new(Catalogue::new(qualified)?);
    println!(
        "source gate batch in {:?}; straight candidates {:?}",
        total.elapsed(),
        catalogue.variants_for(5)
    );
    for side in [Side::East, Side::South] {
        let mut maximum = 0.0f32;
        let mut pairs = 0usize;
        for (_, source) in &ground_findings {
            let source = &source[side as usize];
            if source.is_empty() {
                continue;
            }
            for (_, next) in &ground_findings {
                let next = &next[side.opposite() as usize];
                if next.is_empty() {
                    continue;
                }
                assert_eq!(source.len(), next.len());
                maximum = maximum.max(
                    source
                        .iter()
                        .zip(next)
                        .map(|(a, b)| (a - b).abs())
                        .fold(0., f32::max),
                );
                pairs += 1;
            }
        }
        println!(
            "HD {side:?} join pairs={pairs}, max opposing sample height delta={maximum:.6} HD"
        );
        assert_eq!(pairs, 256);
        assert_eq!(maximum, 0.0, "{side:?} mesh seam elevations differed");
    }
    four_borders::run(&catalogue)?;
    topology(catalogue)?;
    Ok(())
}

fn piece(id: &str, mask: u8, cell: [i64; 2]) -> AuthoredPiece {
    AuthoredPiece {
        id: id.to_owned(),
        variant: format!("outdoor-{mask:x}-151"),
        cell: Cell(cell),
    }
}

fn socket(id: &str, piece: &str, side: Side) -> OpenSocket {
    OpenSocket {
        id: id.to_owned(),
        piece: piece.to_owned(),
        side,
    }
}

fn topology(catalogue: Arc<Catalogue>) -> Result<(), Box<dyn std::error::Error>> {
    use Side::*;
    let spec = Spec {
        version: 1,
        mode: Mode::Hybrid,
        seed: 1264,
        start_piece: "camp".into(),
        pieces: vec![
            piece("camp", 13, [0, 0]),
            piece("gate", 13, [1, 0]),
            piece("loop-a", 6, [0, 1]),
            piece("loop-b", 3, [1, 1]),
        ],
        open_sockets: vec![socket("west", "camp", West), socket("east", "gate", East)],
    };
    let start = Start::validate(&spec, &catalogue)?;
    let fixed = Spec {
        mode: Mode::Fixed,
        open_sockets: Vec::new(),
        pieces: vec![
            piece("camp", 12, [0, 0]),
            piece("gate", 9, [1, 0]),
            piece("loop-a", 6, [0, 1]),
            piece("loop-b", 3, [1, 1]),
        ],
        ..spec.clone()
    };
    assert_eq!(
        Start::validate(&fixed, &catalogue)?.open_sockets().count(),
        0
    );
    let close = Spec {
        pieces: vec![piece("camp", 12, [0, 0]), piece("gate", 6, [0, 1])],
        open_sockets: vec![
            socket("first", "camp", East),
            socket("second", "gate", East),
        ],
        ..spec.clone()
    };
    assert!(
        Start::validate(&close, &catalogue)
            .unwrap_err()
            .contains("two empty rows")
    );
    let inward = Spec {
        pieces: vec![
            piece("camp", 12, [0, 0]),
            piece("gate", 9, [2, 0]),
            piece("loop-a", 6, [0, 1]),
            piece("middle", 5, [1, 1]),
            piece("loop-b", 3, [2, 1]),
        ],
        open_sockets: vec![
            socket("first", "camp", East),
            socket("opposed", "gate", West),
        ],
        ..spec.clone()
    };
    assert!(
        Start::validate(&inward, &catalogue)
            .unwrap_err()
            .contains("no certified outward route")
    );
    let no_exit = Spec {
        open_sockets: Vec::new(),
        ..spec.clone()
    };
    assert!(Start::validate(&no_exit, &catalogue).is_err());
    let automatic = Spec { mode: Mode::Endless, ..no_exit.clone() };
    assert_eq!(Start::validate(&automatic, &catalogue)?.open_sockets().count(), 2);
    let separate = Spec {
        pieces: vec![piece("camp", 12, [0, 0]), piece("path-north", 10, [0, 1]), piece("path-south", 10, [0, 2]), piece("gate", 6, [0, 3])],
        open_sockets: vec![socket("first", "camp", East), socket("second", "gate", East)],
        ..spec.clone()
    };
    assert_eq!(Start::validate(&separate, &catalogue)?.open_sockets().count(), 2);
    let xy = Cell([-4, -3]);
    assert_eq!(Cell::from_engine_index(xy.engine_index()?), xy);
    let planner = Planner::new(&catalogue, spec.seed);
    let roots = planner.roots(&start)?;
    let pinned = planner.advance(&roots[0], true)?;
    assert_eq!(
        Planner::new(&catalogue, 17).advance(&roots[0], true)?,
        pinned
    );
    assert_eq!(pinned.placements[0].variant, "outdoor-5-151");
    let four = Spec {
        pieces: vec![piece("camp", 15, [0, 0])],
        open_sockets: Side::ALL
            .into_iter()
            .map(|side| socket(&format!("{side:?}"), "camp", side))
            .collect(),
        ..spec.clone()
    };
    let four_start = Start::validate(&four, &catalogue)?;

    let t = Instant::now();
    let mut active = VecDeque::from(planner.roots(&four_start)?);
    let mut seen: BTreeMap<_, _> = four
        .pieces
        .iter()
        .map(|piece| (piece.cell, piece.variant.clone()))
        .collect();
    let mut forks = 0;
    let mut turns = 0;
    let advances = 40_000;
    for _ in 0..advances {
        let head = active.pop_front().unwrap();
        let a = planner.advance(&head, false)?;
        assert!(a.placements.len() <= 4);
        let mut children = 0;
        turns += usize::from(a.placements.len() == 2);
        for p in a.placements {
            let mask = catalogue.variant(&p.variant).unwrap().mask();
            assert!(
                seen.insert(p.cell, p.variant).is_none(),
                "overlap at {:?}",
                p.cell
            );
            for side in Side::ALL {
                if let Some(near) = seen.get(&p.cell.neighbour(side)?) {
                    let other = catalogue.variant(near).unwrap().mask();
                    assert_eq!(
                        mask & side.bit() != 0,
                        other & side.opposite().bit() != 0,
                        "touch at {:?} {side:?}",
                        p.cell
                    );
                }
            }
            if let Some(child) = p.exit {
                active.push_back(child);
                children += 1;
            }
        }
        forks += usize::from(children == 2);
        assert!((1..=2).contains(&children));
    }
    assert!(forks > 10 && turns > 100);
    println!(
        "topology: {advances} advances, {} pieces, {forks} forks, {turns} bends, {} live exits in {:?}",
        seen.len(),
        active.len(),
        t.elapsed()
    );

    let temp =
        std::env::temp_dir().join(format!("hybrid-qualification-{}", std::process::id()));
    let mut journal = Journal::open(&temp, &spec, catalogue.clone())?;
    assert!(
        Journal::open(&temp, &spec, catalogue.clone()).is_err(),
        "single writer lock"
    );
    let a = journal.plan(&roots[0])?;
    assert!(!journal.commit(&a, 1, 2)?);
    assert!(journal.lookup(a.from.next)?.is_none());
    let results = std::thread::scope(|scope| {
        let first = scope.spawn(|| journal.commit(&a, 1, 1));
        let second = scope.spawn(|| journal.commit(&a, 1, 1));
        [
            first.join().unwrap().unwrap(),
            second.join().unwrap().unwrap(),
        ]
    });
    assert_ne!(results[0], results[1]);
    let journal_start = Instant::now();
    let mut saved = Vec::new();
    let mut active = VecDeque::from(roots);
    for _ in 0..140 {
        let head = active.pop_front().unwrap();
        let a = journal.plan(&head)?;
        journal.commit(&a, 4, 4)?;
        for p in a.placements {
            if let Some(child) = &p.exit {
                active.push_back(child.clone());
            }
            saved.push(p);
        }
    }
    drop(journal);
    let different_seed = Spec { seed: spec.seed + 1, ..spec.clone() };
    assert!(matches!(Journal::open(&temp, &different_seed, catalogue.clone()), Err(err) if err.contains("different spec")));
    journal = Journal::open(&temp, &spec, catalogue.clone())?;
    for p in saved.iter().rev() {
        assert_eq!(journal.lookup(p.cell)?.as_ref(), Some(p));
    }
    assert!(Journal::open(&temp, &no_exit, catalogue.clone()).is_err());
    let serialized: usize = saved
        .iter()
        .map(|p| serde_json::to_vec(p).unwrap().len())
        .sum();
    println!(
        "journal: {} revisit checks, {serialized} placement bytes before index/transaction framing, {:?}; {:?}",
        saved.len(),
        journal_start.elapsed(),
        temp
    );
    drop(journal);
    Ok(())
}
