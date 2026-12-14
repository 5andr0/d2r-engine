//! Adversarial player schedules over the installed dry outdoor catalogue.
//! Each move publishes one planner proposal. All other proposals are speculative.
use super::{AuthoredPiece, Catalogue, Cell, Journal, Mode, Planner, Side, Spec, Start};
use d2r_map::generation::hybrid::{Advance, Frontier, Placement, Variant};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type World<'a> = BTreeMap<Cell, &'a Variant>;

#[derive(Clone, Copy, Debug)]
enum Schedule {
    Cycle,
    Random,
    Opposite,
    Starve,
}

impl Schedule {
    fn select(self, step: usize, steps: usize, fronts: &[Advance], random: u64) -> usize {
        if matches!(self, Self::Random) {
            return (random % fronts.len() as u64) as usize;
        }
        let side = match self {
            Self::Cycle => step % 4,
            Self::Opposite => [0, 2, 1, 3][step % 4],
            // Follow one descendant for most of the walk. Then go back to each
            // of the other three original gates and actually grow it.
            Self::Starve if step < steps * 3 / 4 => 0,
            Self::Starve => (step - steps * 3 / 4 + 1) % 4,
            Self::Random => unreachable!(),
        };
        let eligible = fronts
            .iter()
            .enumerate()
            .filter(|(_, a)| a.from.forward == Side::ALL[side]);
        if matches!(self, Self::Starve) {
            return eligible
                .max_by_key(|(_, a)| a.from.next.0[side % 2].abs_diff(0))
                .unwrap()
                .0;
        }
        let count = eligible.clone().count();
        eligible
            .into_iter()
            .nth((random % count as u64) as usize)
            .unwrap()
            .0
    }
}

// Independently validate a complete hypothetical transaction, including lateral
// contacts with unrelated paths. Empty borders must have exactly their advertised exit.
fn fits<'a>(
    catalogue: &'a Catalogue,
    world: &World<'a>,
    placements: impl Iterator<Item = &'a Placement>,
) -> Result<(), String> {
    let mut staged = BTreeMap::new();
    let mut exits = BTreeSet::new();
    for p in placements {
        let variant = catalogue.variant(&p.variant).ok_or("unknown variant")?;
        if world.contains_key(&p.cell) || staged.insert(p.cell, (variant, &p.exit)).is_some() {
            return Err(format!("overlap at {:?}", p.cell));
        }
        if let Some(exit) = &p.exit {
            if exit.next != p.cell.neighbour(exit.forward)?
                || variant.edges[exit.forward as usize].walking.is_empty()
                || !exits.insert(exit.next)
            {
                return Err(format!("invalid or competing exit at {:?}", exit.next));
            }
        }
    }
    for (&cell, &(variant, exit)) in &staged {
        for side in Side::ALL {
            let next = cell.neighbour(side)?;
            let neighbour = staged
                .get(&next)
                .map(|v| v.0)
                .or_else(|| world.get(&next).copied());
            let edge = &variant.edges[side as usize];
            if let Some(other) = neighbour {
                if edge != &other.edges[side.opposite() as usize] {
                    return Err(format!("seam mismatch at {cell:?} {side:?} with {next:?}"));
                }
                if exit.as_ref().is_some_and(|f| f.forward == side) {
                    return Err(format!("occupied exit at {next:?}"));
                }
            } else if !edge.walking.is_empty() != exit.as_ref().is_some_and(|f| f.forward == side) {
                return Err(format!("unaccounted border at {cell:?} {side:?}"));
            }
        }
    }
    Ok(())
}

fn cap(catalogue: &Catalogue, from: &Frontier) -> Result<Placement, String> {
    let incoming = from.forward.opposite().bit();
    let id = catalogue
        .variants_for(incoming)
        .first()
        .ok_or("no matching installed dead end")?;
    Ok(Placement {
        cell: from.next,
        variant: id.clone(),
        exit: None,
    })
}

#[derive(Default, Debug)]
struct Counts {
    runs: usize,
    moves: usize,
    frontier_probes: usize,
    three_cap_trials: usize,
    forks: usize,
    bends: usize,
    max_fronts: usize,
}

fn simulate(
    catalogue: &Arc<Catalogue>,
    seed: u64,
    schedule: Schedule,
    steps: usize,
    counts: &mut Counts,
    journal: Option<&Journal>,
    spec: &Spec,
) -> Result<(), String> {
    let planner = Planner::new(catalogue, seed);
    let start = Start::validate(spec, catalogue)?;
    let mut world = World::new();
    for piece in &spec.pieces {
        world.insert(piece.cell, catalogue.variant(&piece.variant).unwrap());
    }
    let mut fronts = planner
        .roots(&start)?
        .iter()
        .map(|root| planner.advance(root, false))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(fronts.len(), 4);
    let mut rng = seed;
    let mut visits = [0; 4];
    for step in 0..=steps {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let index = schedule.select(step, steps, &fronts, rng ^ (rng >> 32));
        let keep = fronts[index].from.forward;
        let context = |e: String| {
            format!(
                "seed={seed} schedule={schedule:?} step={step} selected={:?}: {e}",
                fronts[index].from.next
            )
        };
        // Each frontier's proposal is deterministic. Recheck its cached plan
        // against the NEW occupied map on every step, including dormant forks.
        for proposal in &fronts {
            fits(catalogue, &world, proposal.placements.iter()).map_err(context)?;
        }
        fits(catalogue, &world, fronts.iter().flat_map(|a| &a.placements)).map_err(context)?;
        counts.frontier_probes += fronts.len();
        counts.max_fronts = counts.max_fronts.max(fronts.len());

        // Close one opening from each other original direction on a scratch
        // overlay. Every remaining opening must still fit its real next move.
        let mut capped = BTreeSet::new();
        let mut caps = Vec::new();
        let mut remaining = Vec::new();
        for a in &fronts {
            if a.from.forward != keep && capped.insert(a.from.forward) {
                caps.push(cap(catalogue, &a.from)?);
            } else {
                remaining.extend(&a.placements);
            }
        }
        assert_eq!(caps.len(), 3);
        fits(catalogue, &world, caps.iter()).map_err(context)?;
        fits(catalogue, &world, caps.iter().chain(remaining)).map_err(context)?;
        counts.three_cap_trials += 1;
        if step == steps {
            break;
        }

        let a = fronts.swap_remove(index);
        if let Some(log) = journal {
            let parent = a.from.next.neighbour(a.from.forward.opposite())?;
            assert!(log.frontiers(parent)?.contains(&a.from));
            assert_eq!(log.plan(&a.from)?, a);
            assert!(log.commit(&a, 1, 1)?);
            assert!(!log.commit(&a, 1, 1)?);
        }
        let mut children = 0;
        for p in &a.placements {
            assert!(
                world
                    .insert(p.cell, catalogue.variant(&p.variant).unwrap())
                    .is_none()
            );
            if let Some(exit) = &p.exit {
                assert_eq!(exit.root, a.from.root);
                assert_eq!(exit.forward, a.from.forward);
                fronts.push(planner.advance(exit, false)?);
                children += 1;
            }
        }
        assert!(
            (1..=2).contains(&children),
            "lost root at seed {seed}, step {step}"
        );
        assert!(a.placements.iter().any(|p| {
            p.cell == a.from.next
                && !catalogue.variant(&p.variant).unwrap().edges[a.from.forward.opposite() as usize]
                    .walking
                    .is_empty()
        }));
        counts.forks += usize::from(children == 2);
        counts.bends += usize::from(a.placements.len() == 2);
        counts.moves += 1;
        visits[keep as usize] += 1;
    }
    assert!(visits.into_iter().all(|n| n > 0));
    if let Some(log) = journal {
        for (cell, variant) in world {
            assert_eq!(log.lookup(cell)?.unwrap().variant, variant.id);
        }
    }
    counts.runs += 1;
    Ok(())
}

fn spec(seed: u64) -> Spec {
    // Alternate a single crossroads with a loop whose exits have distinct owners.
    let tiles: &[(&str, u8, [i64; 2])] = if seed % 2 == 0 {
        &[("center", 15, [0, 0])]
    } else {
        &[
            ("center", 13, [0, 0]),
            ("north", 11, [1, 0]),
            ("east", 7, [1, 1]),
            ("south", 14, [0, 1]),
        ]
    };
    Spec {
        version: 1,
        mode: Mode::Endless,
        seed,
        start_piece: "center".into(),
        pieces: tiles
            .iter()
            .map(|&(id, mask, cell)| AuthoredPiece {
                id: id.into(),
                variant: format!("outdoor-{mask:x}-151"),
                cell: Cell(cell),
            })
            .collect(),
        open_sockets: Vec::new(), // Discover the four real ports from the authored tile.
    }
}

fn negative_controls(catalogue: &Catalogue) -> Result<(), String> {
    let spec = spec(20);
    let roots = Planner::new(catalogue, 20).roots(&Start::validate(&spec, catalogue)?)?;
    let mut world = World::from([(Cell([0, 0]), catalogue.variant("outdoor-f-151").unwrap())]);
    let mut terminal = cap(catalogue, &roots[0])?;
    fits(catalogue, &world, std::iter::once(&terminal))?;
    assert!(
        fits(catalogue, &world, [&terminal, &terminal].into_iter())
            .unwrap_err()
            .contains("overlap")
    );
    terminal.variant = catalogue.variants_for(0)[0].clone();
    assert!(
        fits(catalogue, &world, std::iter::once(&terminal))
            .unwrap_err()
            .contains("seam mismatch")
    );
    terminal = cap(catalogue, &roots[0])?;
    // An unrelated branch points into the closed flank of this otherwise valid cap.
    let flank = if roots[0].forward == Side::West {
        Side::North
    } else {
        Side::West
    };
    world.insert(
        terminal.cell.neighbour(flank)?,
        catalogue
            .variant(&catalogue.variants_for(flank.opposite().bit())[0])
            .unwrap(),
    );
    assert!(
        fits(catalogue, &world, std::iter::once(&terminal))
            .unwrap_err()
            .contains("seam mismatch")
    );
    Ok(())
}

pub(super) fn run(catalogue: &Arc<Catalogue>) -> Result<(), String> {
    negative_controls(catalogue)?;
    let mut counts = Counts::default();
    for seed in 0..512 {
        for schedule in [
            Schedule::Cycle,
            Schedule::Random,
            Schedule::Opposite,
            Schedule::Starve,
        ] {
            simulate(
                catalogue,
                seed,
                schedule,
                512,
                &mut counts,
                None,
                &spec(seed),
            )?;
        }
    }
    // Deep imbalance allows well-separated descendant lanes to develop.
    simulate(
        catalogue,
        20,
        Schedule::Starve,
        4096,
        &mut counts,
        None,
        &spec(20),
    )?;
    let disk = std::env::temp_dir().join(format!(
        "four-borders-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let spec = spec(20);
    let log = Journal::open(&disk, &spec, catalogue.clone())?;
    simulate(
        catalogue,
        20,
        Schedule::Starve,
        128,
        &mut counts,
        Some(&log),
        &spec,
    )?;
    drop(log);
    std::fs::remove_dir_all(disk).map_err(|e| e.to_string())?;
    assert!(counts.forks > 0 && counts.bends > 0);
    println!("four-border simulation {counts:?}; 128 moves also committed to the viewer journal");
    Ok(())
}
