//! Test-only reference for the synthetic Charged Bolt cast. No production helpers or tables.
//!
//! Classic path and seed rules follow D2MOO 2eef3a65 (MIT, The Phrozen Keep community,
//! see NOTICE.md): PathMisc.cpp, Path.cpp, SkillSor.cpp and D2Seed.h/.cpp. The movement
//! checks below exercise this port's stepping and display assumptions separately.

type Cell = [i32; 2];
// Origin, target, lane, distance, class, bearing, rolls, waypoints, final low/high words.
type PathCase = (
    Cell,
    Cell,
    u32,
    u32,
    usize,
    usize,
    Vec<u32>,
    Vec<Cell>,
    [u32; 2],
);
// Lane, local owner, then outer call, Q16 coordinates and next waypoint.
type TraceCase = (u32, bool, Vec<(u32, i64, i64, usize)>);

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cases {
    pub offsets: [i32; 32],
    pub directions: [Cell; 8],
    pub paths: Vec<PathCase>,
    pub origin: [i64; 2],
    pub traces: Vec<TraceCase>,
    pub motion: Vec<(u32, u32, f64, f64)>,
}

const START: Cell = [128, 96];
// For these five deltas, the direction classifier reduces (dx, dy) to (2,0), (2,2), (0,2),
// (-2,-1) and (0,-2). Class = 12 + 5*x + y. Bearings use column 0 of the Toward direction table.
const AIMS: [(Cell, usize, usize); 5] = [
    ([148, 96], 22, 0),
    ([148, 116], 24, 1),
    ([128, 116], 14, 2),
    ([121, 93], 1, 4),
    ([128, 76], 10, 6),
];

fn centre(cell: Cell) -> [i64; 2] {
    cell.map(|v| i64::from(v) * 65536 + 32768)
}

pub(super) fn reference() -> Cases {
    let mut cases = Cases {
        // getChargedBoltDirOffset skips the final zero. gatDirectionToOffset starts east.
        offsets: std::array::from_fn(|i| if i == 31 { 1 } else { (i % 3) as i32 - 1 }),
        directions: [
            [1, 0],
            [1, 1],
            [0, 1],
            [-1, 1],
            [-1, 0],
            [-1, -1],
            [0, -1],
            [1, -1],
        ],
        paths: Vec::new(),
        origin: centre(START),
        traces: Vec::new(),
        motion: Vec::new(),
    };
    for (target, class, bearing) in AIMS {
        for lane in 0..6 {
            for distance in [20, 77] {
                // SKILLS_MissileInit_ChargedBolt seeds from target X plus lane.
                // Treat the state as a base-2^32 number with a carry digit.
                const BASE: u64 = 1 << 32;
                let mut state = 666 * BASE + u64::from(target[0] as u32 + lane);
                let mut rolls = Vec::new();
                let mut points = vec![START];
                for _ in 0..distance / 2 {
                    state = 0x6ac690c5 * (state % BASE) + state / BASE;
                    let roll = (state % 32) as usize;
                    rolls.push(roll as u32);
                    let dir = (bearing as i32 + 8 + cases.offsets[roll]) as usize % 8;
                    let [dx, dy] = cases.directions[dir];
                    let [x, y] = *points.last().unwrap();
                    points.push([x + dx * 2, y + dy * 2]);
                }
                if target == AIMS[0].0 && lane < 3 && distance == 77 {
                    cases.add_motion(lane, &points);
                }
                let seed = [(state % BASE) as u32, (state / BASE) as u32];
                cases.paths.push((
                    START, target, lane, distance, class, bearing, rolls, points, seed,
                ));
            }
        }
    }
    cases
}

impl Cases {
    fn add_motion(&mut self, lane: u32, points: &[Cell]) {
        // Update one consumes the origin. Compute each subsequent position from the
        // segment's start and elapsed ticks, discarding excess travel at the endpoint.
        let mut updates = vec![(self.origin, 1)];
        for (i, pair) in points.windows(2).enumerate() {
            let from = centre(pair[0]);
            let to = centre(pair[1]);
            let diagonal = from[0] != to[0] && from[1] != to[1];
            // Vel 12 scaled by 75% (D2MOO Missiles.cpp) gives 9. Each segment
            // spans two Q16 cells per moving component, with a Q12 direction.
            let stride: i64 = 9 * if diagonal { 2896 } else { 4096 };
            let span = 2 * 65536;
            for tick in 1..=(span + stride - 1) / stride {
                let travel = (tick * stride).min(span);
                let pos = std::array::from_fn(|j| from[j] + (to[j] - from[j]).signum() * travel);
                updates.push((pos, i + 1 + usize::from(travel == span)));
            }
        }
        // The local owner also takes the first moving step on call one.
        for local in [false, true] {
            let mut rows = Vec::new();
            for (i, &([x, y], next)) in updates[usize::from(local)..77].iter().enumerate() {
                let call = i as u32 + 1;
                rows.push((call, x, y, next));
                if local {
                    // Two HD units per cell. Rotate +X into actor forward +Z and keep
                    // ten significant decimal digits at the comparison centre.
                    let hd = |v: i64| v as f64 / 32768.0;
                    let decimal = |v: f64| format!("{v:.9e}").parse::<f64>().unwrap();
                    let lateral = decimal(-hd(y - self.origin[1]));
                    let forward = decimal(hd(x - self.origin[0]));
                    self.motion.push((lane, call, lateral, forward));
                }
            }
            self.traces.push((lane, local, rows));
        }
    }
}
