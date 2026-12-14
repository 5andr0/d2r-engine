//! Joined-plan facts available before terrain surface import (Act I; every act with loadperf).
use super::{fail, stamps, PieceData, PieceProvider, Result, StampSet, WindowEngine, WindowKey, ORIGIN_TILE};
use super::super::collision::{PieceGate, SUBTILES_PER_TILE};
use super::super::world::WINDOW_TILES;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanCoverage {
    Stamped,
    ZeroStampRoom,
    Roomless,
    NoStamps,
}
impl PlanCoverage {
    pub fn catalogued(self) -> bool {
        matches!(self, Self::Stamped | Self::ZeroStampRoom)
    }
}

/// Static source facts for a single immutable placement plan. Surface import, resident
/// draws, floor height, object blockers and dynamic collision have separate owners.
pub struct OpeningPlan {
    tiles: [i64; 2],
    piece: Arc<PieceData>,
    stamps: Arc<StampSet>,
    allow_zero: bool,
    /// Act I plans tell room-less zero-stamp windows apart; other acts build every zero-stamp window
    /// (the rule of the renderer's `stamped_windows`).
    act1: bool,
}

/// Plans of every act take the opening path, which
/// classifies windows from piece 0 and its joined stamps without building the neighbourhood's window
/// scene first (1.6 s for the Pandemonium Fortress plan 103-106, serial before the first seed window).
/// A plan's neighbourhood is piece 0 alone, and its stamp set is built from the same document with the
/// same arguments, so the classification is unchanged. `D2R_OPENING_ALL_ACTS=0`: Act I only, as before.
pub const OPENING_ALL_ACTS_ENV: &str = "D2R_OPENING_ALL_ACTS";

pub fn opening_all_acts() -> bool {
    opening_all_acts_from(std::env::var(OPENING_ALL_ACTS_ENV).ok().as_deref())
}

/// loadperf Report 74: use zero-alloc early-exit `StampSet::has_any_stamp_biomes` in
/// `OpeningPlan::coverage` (`D2R_OPENING_FAST_COVERAGE=0`: build full 77 KiB block per window).
pub const OPENING_FAST_COVERAGE_ENV: &str = "D2R_OPENING_FAST_COVERAGE";
fn opening_fast_coverage_on() -> bool {
    std::env::var(OPENING_FAST_COVERAGE_ENV).map_or(true, |v| v.trim() != "0")
}

fn opening_all_acts_from(value: Option<&str>) -> bool {
    value.map_or(true, |v| v.trim() != "0")
}

impl PieceData {
    pub(super) fn joined_stamps(&self, anchor: [f32; 3]) -> std::result::Result<Arc<StampSet>, String> {
        self.plan_stamps.get_or_init(|| {
            let doc = self.record.assembly.as_deref().ok_or_else(|| format!("piece {} not assembled", self.record.index))?;
            StampSet::from_pieces(&[doc], ORIGIN_TILE, anchor, 0).map(Arc::new).map_err(|e| e.to_string())
        }).clone()
    }
}

fn inside(tiles: [i64; 2], key: WindowKey) -> bool {
    key.x >= 0 && key.z >= 0 && key.x < tiles[0] && key.z < tiles[1]
        && key.x % WINDOW_TILES == 0 && key.z % WINDOW_TILES == 0
}

impl WindowEngine {
    /// Resolve plan layout (Act I only with `D2R_OPENING_ALL_ACTS=0`). Missing source data propagates
    /// its original error.
    pub fn opening_plan(&self) -> Result<Option<OpeningPlan>> {
        let PieceProvider::Plan(plan) = &self.inputs.pieces else { return Ok(None) };
        let act = plan.plan.act;
        if act != 0 && !opening_all_acts() { return Ok(None); }
        let t0 = std::time::Instant::now();
        let piece = self.piece(0)?;
        let t1 = std::time::Instant::now();
        let stamps = piece.joined_stamps(self.inputs.anchor).map_err(fail)?;
        eprintln!(
            "906 opening_plan: piece {:.0} ms, stamps {:.0} ms ({} stamps)",
            (t1 - t0).as_secs_f64() * 1e3,
            t1.elapsed().as_secs_f64() * 1e3,
            stamps.stamps.len()
        );
        Ok(Some(OpeningPlan { tiles: plan.tiles, piece, stamps, allow_zero: super::zero_stamp_windows(act), act1: act == 0 }))
    }

    /// Resolve the existing Act I static collision gate on its own schedule, including its early-layout path.
    /// The caller owns the result and can inspect multiple windows and cross-window neighbours.
    pub fn opening_collision(&self) -> Result<Option<PlanStaticCollision>> {
        let PieceProvider::Plan(plan) = &self.inputs.pieces else { return Ok(None) };
        if plan.plan.act != 0 { return Ok(None); }
        let gate = self.piece_gate(0)?;
        let cells = (gate.width as usize).checked_mul(gate.height as usize);
        if gate.origin != [0, 0] || gate.width == 0 || gate.height == 0
            || cells != Some(gate.flags.len()) || cells != Some(gate.known.len()) {
            return Err(fail("invalid joined-plan static collision extent"));
        }
        Ok(Some(PlanStaticCollision { gate, tiles: plan.tiles }))
    }
}

impl OpeningPlan {
    pub fn stamps(&self) -> &StampSet { &self.stamps }

    /// The caller retains its original ranking and camera/frustum test.
    pub fn coverage(&self, key: WindowKey) -> Option<PlanCoverage> {
        if !inside(self.tiles, key) { return None; }
        let has_stamp = if opening_fast_coverage_on() {
            self.stamps.has_any_stamp_biomes([key.x, key.z], &self.piece.biomes)
        } else {
            let block = self.stamps.window_records_biomes([key.x, key.z], &self.piece.biomes);
            !stamps::used_ranks(&block).is_empty()
        };
        Some(if has_stamp {
            PlanCoverage::Stamped
        } else if !self.allow_zero {
            PlanCoverage::NoStamps
        } else if !self.act1 {
            PlanCoverage::ZeroStampRoom
        } else if super::window_has_room_tile(key, &self.piece.biomes) {
            PlanCoverage::ZeroStampRoom
        } else {
            PlanCoverage::Roomless
        })
    }


}

pub struct PlanStaticCollision {
    gate: PieceGate,
    tiles: [i64; 2],
}
impl PlanStaticCollision {
    pub fn gate(&self) -> &PieceGate { &self.gate }

    /// Borrow each in-grid subtile row of the core window as (flags, known).
    /// Unknown bytes remain explicit. Extended terrain rings do not expand collision ownership.
    pub fn rows(&self, key: WindowKey) -> Option<impl ExactSizeIterator<Item=(&[u8], &[u8])>> {
        if !inside(self.tiles, key) { return None; }
        let x = usize::try_from(key.x.checked_mul(SUBTILES_PER_TILE)?).ok()?;
        let z = usize::try_from(key.z.checked_mul(SUBTILES_PER_TILE)?).ok()?;
        let stride = self.gate.width as usize;
        let height = self.gate.height as usize;
        if x >= stride || z >= height { return None; }
        let span = (WINDOW_TILES * SUBTILES_PER_TILE) as usize;
        let width = span.min(stride-x);
        Some((z..z+span.min(height-z)).map(move |row| {
            let start = row*stride+x;
            (&self.gate.flags[start..start+width], &self.gate.known[start..start+width])
        }))
    }
}

#[cfg(test)]
mod opening_tests {
    #[test]
    fn every_act_takes_the_opening_path_unless_switched_off() {
        assert!(super::opening_all_acts_from(None));
        assert!(super::opening_all_acts_from(Some("1")));
        assert!(!super::opening_all_acts_from(Some("0")));
        assert!(!super::opening_all_acts_from(Some(" 0 ")));
    }
}
