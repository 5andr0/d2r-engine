use super::{Catalogue, Cell, Side, Start};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const SCALE: i64 = 1 << 48;
const MAX_SLOPE: i64 = SCALE / 4;
const FORK_GAP: i64 = 3;

// `origin` is a cell in the first future column. At each later column the lane
// owns the integer interval swept by both slope limits across that column and
// its predecessor, including the two centers used by a step.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Lane {
    origin: Cell,
    low: i64,
    high: i64,
}

impl Lane {
    fn depth(&self, cell: Cell, forward: Side) -> i128 {
        let axis = forward.axis();
        (i128::from(cell.0[axis]) - i128::from(self.origin.0[axis]))
            * i128::from(forward.step()[axis])
    }

    fn row(&self, slope: i64, depth: i128, forward: Side) -> Result<i64, String> {
        let shift = (i128::from(slope) * depth.max(0) + i128::from(SCALE / 2))
            .div_euclid(i128::from(SCALE));
        i64::try_from(i128::from(self.origin.0[1 - forward.axis()]) + shift)
            .map_err(|_| "outward route coordinate overflow".to_owned())
    }

    fn center(&self, cell: Cell, forward: Side) -> Result<i64, String> {
        self.row(
            self.low + (self.high - self.low) / 2,
            self.depth(cell, forward),
            forward,
        )
    }

    fn bounds(&self, cell: Cell, forward: Side) -> Result<[i64; 2], String> {
        let d = self.depth(cell, forward);
        let lo = self
            .row(self.low, d, forward)?
            .min(self.row(self.low, d - 1, forward)?);
        let hi = self
            .row(self.high, d, forward)?
            .max(self.row(self.high, d - 1, forward)?);
        Ok([lo, hi])
    }

    fn contains(&self, cell: Cell, forward: Side) -> Result<bool, String> {
        let [lo, hi] = self.bounds(cell, forward)?;
        Ok(self.depth(cell, forward) >= 0 && (lo..=hi).contains(&cell.0[1 - forward.axis()]))
    }

    fn split(&self, a: Cell, b: Cell, forward: Side) -> Result<Option<[Self; 2]>, String> {
        let d = self.depth(a, forward);
        let lo = i128::from(self.row(self.low, d, forward)?) + 2;
        let hi = i128::from(self.row(self.high, d, forward)?) - 2;
        let middle = self.low + (self.high - self.low) / 2;
        let cross = 1 - forward.axis();
        if i128::from(a.0[cross]) < lo
            || i128::from(b.0[cross]) > hi
            || middle <= self.low
            || middle >= self.high
        {
            return Ok(None);
        }
        Ok(Some([
            Self {
                origin: a,
                low: self.low,
                high: middle,
            },
            Self {
                origin: b,
                low: middle,
                high: self.high,
            },
        ]))
    }
}

/// Continuation token carried only on its owning exposed piece. A fork carries
/// two tokens on separate exit pieces. The source neighbour is already committed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Frontier {
    pub root: String,
    pub next: Cell,
    pub forward: Side,
    lane: Lane,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Placement {
    pub cell: Cell,
    pub variant: String,
    pub exit: Option<Frontier>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Advance {
    pub from: Frontier,
    pub placements: Vec<Placement>,
}

pub struct Planner<'a> {
    catalogue: &'a Catalogue,
    seed: u64,
    turns: bool,
}

impl<'a> Planner<'a> {
    pub fn new(catalogue: &'a Catalogue, seed: u64) -> Self {
        let turns = [3, 6, 9, 12]
            .into_iter()
            .all(|mask| !catalogue.variants_for(mask).is_empty());
        Self {
            catalogue,
            seed,
            turns,
        }
    }

    pub fn roots(&self, start: &Start) -> Result<Vec<Frontier>, String> {
        let mut groups = BTreeMap::<Side, Vec<_>>::new();
        for (id, cell, forward) in start.open_sockets() {
            groups.entry(forward).or_default().push((
                cell.0[1 - forward.axis()],
                id,
                cell.neighbour(forward)?,
            ));
        }
        let mut result = Vec::new();
        for (forward, group) in &mut groups {
            group.sort_unstable();
            let count = group.len() as i128;
            for (i, &(_, id, next)) in group.iter().enumerate() {
                let slope = |n: usize| {
                    if self.turns {
                        (2 * i128::from(MAX_SLOPE) * n as i128 / count) as i64 - MAX_SLOPE
                    } else {
                        0
                    }
                };
                result.push(Frontier {
                    root: id.to_owned(),
                    next,
                    forward: *forward,
                    lane: Lane {
                        origin: next,
                        low: slope(i),
                        high: slope(i + 1),
                    },
                });
            }
        }
        Ok(result)
    }

    /// One column, at most four source placements. Fallback chooses the pinned
    /// first variant and skips optional junctions. It still keeps its lane.
    pub fn advance(&self, from: &Frontier, fallback: bool) -> Result<Advance, String> {
        let f = from.forward;
        let a = from.next;
        if !from.lane.contains(a, f)? {
            return Err(format!("invalid frontier from {} at {a:?}", from.root));
        }
        if !fallback && self.random(a, b"fork") % 11 == 0 {
            let mut sides = f.transverse();
            if self.random(a, b"fork-side") % 2 != 0 {
                sides.reverse();
            }
            for side in sides {
                if let Some(placements) = self.fork(from, side)? {
                    return Ok(Advance {
                        from: from.clone(),
                        placements,
                    });
                }
            }
        }
        let row = from.lane.center(a, f)?;
        let cross = 1 - f.axis();
        let mut b = a;
        b.0[cross] = row;
        if !from.lane.contains(b, f)? || a.0[cross].abs_diff(row) > 1 {
            return Err(format!(
                "outward route from {} exceeds its column clearance",
                from.root
            ));
        }
        let exit = Frontier {
            next: b.neighbour(f)?,
            ..from.clone()
        };
        let mut placements = Vec::with_capacity(2);
        if a == b {
            placements.push(self.place(a, f.straight(), Some(exit), fallback)?);
        } else {
            let step = f.transverse()[usize::from(row > a.0[cross])];
            placements.push(self.place(a, f.opposite().bit() | step.bit(), None, fallback)?);
            placements.push(self.place(
                b,
                f.bit() | step.opposite().bit(),
                Some(exit),
                fallback,
            )?);
        }
        Ok(Advance {
            from: from.clone(),
            placements,
        })
    }

    fn fork(&self, from: &Frontier, side: Side) -> Result<Option<Vec<Placement>>, String> {
        let f = from.forward;
        let a = from.next;
        let junction = f.straight() | side.bit();
        let turn = f.bit() | side.opposite().bit();
        if [junction, turn, side.straight()]
            .into_iter()
            .any(|mask| self.catalogue.variants_for(mask).is_empty())
        {
            return Ok(None);
        }
        let mut b = a;
        for _ in 0..FORK_GAP {
            b = b.neighbour(side)?;
        }
        if !from.lane.contains(b, f)? {
            return Ok(None);
        }
        let a_next = a.neighbour(f)?;
        let b_next = b.neighbour(f)?;
        let cross = 1 - f.axis();
        let (lower, upper) = if a_next.0[cross] < b_next.0[cross] {
            (a_next, b_next)
        } else {
            (b_next, a_next)
        };
        let Some([low, high]) = from.lane.split(lower, upper, f)? else {
            return Ok(None);
        };
        let (lane_a, lane_b) = if a_next == lower {
            (low, high)
        } else {
            (high, low)
        };
        let a_exit = Frontier {
            next: a_next,
            lane: lane_a,
            ..from.clone()
        };
        let b_exit = Frontier {
            next: b_next,
            lane: lane_b,
            ..from.clone()
        };
        let mut placements = vec![self.place(a, junction, Some(a_exit), false)?];
        let mut cell = a.neighbour(side)?;
        while cell != b {
            placements.push(self.place(cell, side.straight(), None, false)?);
            cell = cell.neighbour(side)?;
        }
        placements.push(self.place(b, turn, Some(b_exit), false)?);
        Ok(Some(placements))
    }

    fn place(
        &self,
        cell: Cell,
        mask: u8,
        exit: Option<Frontier>,
        fallback: bool,
    ) -> Result<Placement, String> {
        let variants = self.catalogue.variants_for(mask);
        if variants.is_empty() {
            return Err(format!("no qualified source group for mask {mask:x}"));
        }
        let i = if fallback {
            0
        } else {
            (self.random(cell, &[mask]) % variants.len() as u64) as usize
        };
        Ok(Placement {
            cell,
            variant: variants[i].clone(),
            exit,
        })
    }

    fn random(&self, cell: Cell, key: &[u8]) -> u64 {
        let mut h = Sha256::new();
        h.update(b"hybrid1264-layout-v1");
        h.update(self.seed.to_le_bytes());
        for value in cell.0 {
            h.update(value.to_le_bytes());
        }
        h.update(key);
        u64::from_le_bytes(h.finalize()[..8].try_into().unwrap())
    }
}
