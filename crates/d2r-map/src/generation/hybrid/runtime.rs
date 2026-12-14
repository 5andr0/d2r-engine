use super::{Catalogue, Cell, Journal, Side, Spec, Variant, source};
use crate::generation::{
    assembly, collision::PieceGate, outdoor_official, stream_source::WindowKey, world::PieceRecord,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Bounds the coordinates exposed to one frame's local f32 renderer.
pub const MAX_RENDER_CELL: i64 = 12_000;
pub const PIECE_HD: i64 = 640;
/// Keep absolute input accurate to within 1/512 HD before subtracting the origin.
/// Bound it on a cell edge so every accepted spawn cell has a representable centre.
pub const MAX_LOGICAL_HD: i64 = ((1_i64 << 43) / PIECE_HD) * PIECE_HD;
// Preserve the central view; elsewhere nine pieces keep both ring periods.
const CENTRAL_ORIGIN_CELLS: u64 = 64;
const ORIGIN_PERIOD_CELLS: i64 = 9;
const MAX_ADVANCES: usize = 4;

/// A cell-aligned render frame. The journal and planner use logical cells.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct RenderFrame {
    origin: Cell,
}

impl RenderFrame {
    pub fn for_spawn(spawn: Cell) -> Result<Self, String> {
        let max = MAX_LOGICAL_HD / PIECE_HD;
        if spawn.0.into_iter().any(|axis| !(-max..max).contains(&axis)) {
            return Err(format!("hybrid spawn {spawn:?} exceeds the logical HD input range"));
        }
        Ok(Self {
            origin: Cell(spawn.0.map(|axis| {
                if axis.unsigned_abs() <= CENTRAL_ORIGIN_CELLS {
                    0
                } else {
                    (axis + ORIGIN_PERIOD_CELLS / 2).div_euclid(ORIGIN_PERIOD_CELLS) * ORIGIN_PERIOD_CELLS
                }
            })),
        })
    }

    pub fn logical_cell(point: [f64; 2]) -> Result<Cell, String> {
        if point.into_iter().any(|axis| !axis.is_finite() || axis.abs() >= MAX_LOGICAL_HD as f64) {
            return Err("hybrid logical point exceeds the finite HD input range".to_owned());
        }
        // Floor in HD first so division cannot round a point across a signed seam.
        Ok(Cell(point.map(|axis| (axis.floor() as i64).div_euclid(PIECE_HD))))
    }

    pub fn origin(self) -> Cell {
        self.origin
    }

    /// Recenter independently per axis. The minimum trigger leaves a return
    /// band on both sides of the midpoint between neighbouring origins.
    pub fn handoff(self, position: [f32; 2], trigger_hd: f32) -> Result<Option<Self>, String> {
        let stride = ORIGIN_PERIOD_CELLS * PIECE_HD;
        let trigger_hd = trigger_hd.max(stride as f32 / 2. + 160.);
        let mut origin = self.origin.0;
        for (axis, local) in position.into_iter().enumerate() {
            if local.abs() >= trigger_hd {
                let hops = (f64::from(local) / stride as f64).round() as i64;
                origin[axis] += hops * ORIGIN_PERIOD_CELLS;
            }
        }
        if origin == self.origin.0 {
            return Ok(None);
        }
        let next = Self { origin: Cell(origin) };
        Self::logical_cell(next.logical_hd([0.; 2]))?;
        Ok(Some(next))
    }

    /// Translate directly between render bases, preserving the local fraction
    /// without adding and subtracting a much larger absolute HD coordinate.
    pub fn offset_to(self, destination: Self) -> [f32; 2] {
        std::array::from_fn(|i| ((self.origin.0[i] - destination.origin.0[i]) * PIECE_HD) as f32)
    }

    pub fn to_local(self, logical: Cell) -> Result<Cell, String> {
        Ok(Cell([
            logical.0[0].checked_sub(self.origin.0[0]).ok_or("local cell X overflow")?,
            logical.0[1].checked_sub(self.origin.0[1]).ok_or("local cell Z overflow")?,
        ]))
    }

    pub fn to_logical(self, local: Cell) -> Result<Cell, String> {
        Ok(Cell([
            local.0[0].checked_add(self.origin.0[0]).ok_or("logical cell X overflow")?,
            local.0[1].checked_add(self.origin.0[1]).ok_or("logical cell Z overflow")?,
        ]))
    }

    /// Subtract the exact tile-aligned offset while the coordinate is still f64.
    pub fn project_hd(self, point: [f64; 2]) -> Result<[f32; 2], String> {
        let local = self.to_local(Self::logical_cell(point)?)?;
        local.tile_origin()?;
        Ok(std::array::from_fn(|i| {
            let low = (local.0[i] * PIECE_HD) as f32;
            let high = ((local.0[i] + 1) * PIECE_HD) as f32;
            let projected = (point[i] - (self.origin.0[i] * PIECE_HD) as f64) as f32;
            projected.clamp(low, high.next_down())
        }))
    }

    pub fn logical_hd(self, local: [f32; 2]) -> [f64; 2] {
        std::array::from_fn(|i| (self.origin.0[i] * PIECE_HD) as f64 + f64::from(local[i]))
    }
}

impl Cell {
    pub fn for_tile(x: i64, z: i64) -> Self {
        Self([x.div_euclid(64), z.div_euclid(64)])
    }

    pub fn for_window(key: WindowKey) -> Self {
        Self::for_tile(key.x, key.z)
    }

    pub fn tile_origin(self) -> Result<[i64; 2], String> {
        if self
            .0
            .iter()
            .any(|n| n.unsigned_abs() > MAX_RENDER_CELL as u64)
        {
            return Err(format!(
                "piece {self:?} is outside this launch's local render frame (±{MAX_RENDER_CELL} cells)"
            ));
        }
        Ok(self.0.map(|n| n * 64))
    }

    pub fn engine_index(self) -> Result<i64, String> {
        let [x, z] = self.0;
        let x = i32::try_from(x).map_err(|err| err.to_string())?;
        let z = i32::try_from(z).map_err(|err| err.to_string())?;
        Ok((i64::from(x) << 32) | i64::from(z as u32))
    }

    pub fn from_engine_index(index: i64) -> Self {
        Self([index >> 32, i64::from(index as i32)])
    }
}

struct NativePiece {
    layout: Value,
    gate: Arc<PieceGate>,
    hash: String,
}

struct Work {
    generation: u64,
    cell: Option<Cell>,
    pending: bool,
    stop: bool,
    error: Option<String>,
}

/// The world has one journal and planner even while two render frames query it.
struct World {
    journal: Arc<Journal>,
    spawn: Cell,
    sources: BTreeMap<String, NativePiece>,
    queue: Arc<(Mutex<Work>, Condvar)>,
    worker: Option<JoinHandle<()>>,
    occupied: Mutex<VecDeque<(Cell, Option<u8>, u64)>>,
    neighbouring: Mutex<VecDeque<(RenderFrame, Cell, u16, u64)>>,
}

/// Immutable render view of the shared logical world, safe to pin in a job.
pub struct Runtime {
    world: Arc<World>,
    frame: RenderFrame,
}

impl Runtime {
    pub fn open(root: &Path, spec: &Spec, path: &Path) -> Result<Self, String> {
        Self::open_at(root, spec, path, None)
    }

    pub fn open_at(root: &Path, spec: &Spec, path: &Path, requested_start: Option<[f64; 2]>) -> Result<Self, String> {
        if requested_start.is_some_and(|p| !p.into_iter().all(f64::is_finite)) {
            return Err("hybrid --start must have finite coordinates".to_owned());
        }
        let requested_cell = requested_start.map(RenderFrame::logical_cell).transpose()?;
        let mut generator = assembly::Roots::layout(root).map_err(|err| err.to_string())?;
        let tables =
            outdoor_official::Tables::load(&mut generator).map_err(|err| err.to_string())?;
        let mut floors = assembly::Roots::from_window_sources(root).map_err(|err| err.to_string())?;
        let mut collision = assembly::Roots::from_window_sources(root).map_err(|err| err.to_string())?;
        let mut evidence = source::StaticEvidence::load(&mut floors, &mut collision)?;
        let mut variants = Vec::new();
        let mut sources = BTreeMap::new();
        for mask in 0..16u8 {
            let sides: Vec<_> = Side::ALL
                .into_iter()
                .filter(|side| mask & side.bit() != 0)
                .collect();
            for seed in [151, 3] {
                let id = format!("outdoor-{mask:x}-{seed}");
                let layout = source::outdoor_layout(&mut generator, &tables, seed, &sides)
                    .map_err(|err| format!("{id}: {err}"))?;
                let gate = evidence
                    .gate(&layout)
                    .map_err(|err| format!("{id}: {err}"))?;
                let edges =
                    source::inspect_gate(&gate, &sides).map_err(|err| format!("{id}: {err}"))?;
                let hash = assembly::python_sha256(&layout);
                variants.push(Variant {
                    id: id.clone(),
                    seed,
                    source_sha256: source::source_sha256(&layout, &gate),
                    edges,
                });
                sources.insert(
                    id,
                    NativePiece {
                        layout,
                        gate: Arc::new(gate),
                        hash,
                    },
                );
            }
        }
        let journal = Arc::new(Journal::open(
            path,
            spec,
            Arc::new(Catalogue::new(variants)?),
        )?);
        let logical_spawn = requested_cell.unwrap_or_else(|| journal.start());
        if requested_cell.is_some() && journal.lookup(logical_spawn)?.is_none() {
            return Err(format!("hybrid --start is outside the committed map at {logical_spawn:?}"));
        }
        let frame = RenderFrame::for_spawn(logical_spawn)?;
        let queue = Arc::new((
            Mutex::new(Work {
                generation: 0,
                cell: None,
                pending: false,
                stop: false,
                error: None,
            }),
            Condvar::new(),
        ));
        let q = queue.clone();
        let j = journal.clone();
        let worker = thread::Builder::new()
            .name("hybrid-map-plan".to_owned())
            .spawn(move || worker(j, q))
            .map_err(|err| err.to_string())?;
        Ok(Self {
            frame,
            world: Arc::new(World {
                journal,
                spawn: logical_spawn,
                sources,
                queue,
                worker: Some(worker),
                occupied: Mutex::default(),
                neighbouring: Mutex::default(),
            }),
        })
    }

    pub fn start(&self) -> Cell {
        self.frame.to_local(self.world.spawn).expect("validated hybrid start frame")
    }

    pub fn render_frame(&self) -> RenderFrame {
        self.frame
    }

    pub fn with_frame(&self, frame: RenderFrame) -> Self {
        Self { world: self.world.clone(), frame }
    }

    /// Replace pending player demand. Camera-only flight may look at committed
    /// pieces without moving this focus. Each new focus examines nine cells.
    pub fn demand(&self, cell: Cell) {
        let Ok(cell) = self.frame.to_logical(cell) else { return };
        let (lock, cv) = &*self.world.queue;
        if let Ok(mut state) = lock.lock() {
            if state.cell != Some(cell) {
                state.generation = state.generation.wrapping_add(1);
                state.cell = Some(cell);
                state.pending = true;
                cv.notify_one();
            }
        }
    }

    pub fn failure(&self) -> Option<String> {
        self.world.queue.0.lock().ok()?.error.clone()
    }

    pub fn revision(&self) -> u64 {
        self.world.journal.revision()
    }

    pub fn committed(&self, cell: Cell) -> Result<bool, String> {
        Ok(self.source_mask(cell)?.is_some())
    }

    fn source_mask(&self, cell: Cell) -> Result<Option<u8>, String> {
        let cell = self.frame.to_logical(cell)?;
        let rev = self.revision();
        if let Some((_, mask, _)) = self
            .world
            .occupied
            .lock()
            .unwrap()
            .iter()
            .find(|(key, mask, cached)| *key == cell && (mask.is_some() || *cached == rev))
        {
            return Ok(*mask);
        }
        let mask = self.world.journal.lookup(cell)?.map(|entry| {
            self.world.journal.catalogue().variant(&entry.variant).map(Variant::mask).ok_or("unknown hybrid source variant")
        }).transpose()?;
        let mut occupied = self.world.occupied.lock().unwrap();
        occupied.retain(|(key, _, _)| *key != cell);
        occupied.push_front((cell, mask, rev));
        occupied.truncate(256);
        Ok(mask)
    }

    pub fn piece_record(&self, index: i64) -> Result<PieceRecord, String> {
        let cell = self.frame.to_logical(Cell::from_engine_index(index))?;
        let entry = self
            .world
            .journal
            .lookup(cell)?
            .ok_or_else(|| format!("piece {cell:?} has not been committed"))?;
        let source = self
            .world
            .sources
            .get(&entry.variant)
            .ok_or("hybrid source not found")?;
        Ok(PieceRecord {
            index,
            layout_seed: self
                .world
                .journal
                .catalogue()
                .variant(&entry.variant)
                .unwrap()
                .seed,
            attempt: 0,
            rejected: Vec::new(),
            layout: source.layout.clone(),
            layout_sha256: source.hash.clone(),
            assembly: None,
            layout_time: Duration::ZERO,
            assembly_time: Duration::ZERO,
        })
    }

    pub fn gates_around(&self, cell: Cell) -> Result<Vec<Option<Arc<PieceGate>>>, String> {
        self.world.journal
            .lookup_neighbours(self.frame.to_logical(cell)?)?
            .into_iter()
            .map(|entry| {
                entry
                    .map(|entry| {
                        self.world.sources
                            .get(&entry.variant)
                            .map(|src| src.gate.clone())
                            .ok_or_else(|| "hybrid source gate not found".to_owned())
                    })
                    .transpose()
            })
            .collect()
    }

    pub fn neighbour_mask(&self, centre: Cell) -> Result<u16, String> {
        let rev = self.revision();
        if let Some((_, _, mask, _)) = self
            .world
            .neighbouring
            .lock()
            .unwrap()
            .iter()
            .find(|(frame, c, _, r)| *frame == self.frame && *c == centre && *r == rev)
        {
            return Ok(*mask);
        }
        let slots = self.world.journal.lookup_neighbours(self.frame.to_logical(centre)?)?;
        let mask = slots.iter().enumerate().fold(0, |bits, (i, p)| {
            let in_frame = p.as_ref().is_some_and(|entry| {
                self.frame.to_local(entry.cell).and_then(Cell::tile_origin).is_ok()
            });
            bits | (u16::from(in_frame) << i)
        });
        let mut cache = self.world.neighbouring.lock().unwrap();
        cache.retain(|(frame, key, _, _)| *frame != self.frame || *key != centre);
        cache.push_front((self.frame, centre, mask, rev));
        cache.truncate(64);
        Ok(mask)
    }

    /// A render window waits for every fixed source dependency before admission.
    pub fn window_ready(&self, key: WindowKey) -> Result<bool, String> {
        Ok(self.window_source_mask(key)?.is_some())
    }

    /// The owner's footprint, its contacted authored neighbours, and the
    /// connector-linked pieces that can contribute across a contacted edge.
    /// The dry source catalogue's terrain and stamp reach is shorter than the
    /// full window setback, including the two extra samples of the terrain ring.
    /// Closed generated edges have their own source boundary. Future unrelated
    /// placements on the other side cannot change this window's contribution set.
    pub fn window_source_mask(&self, key: WindowKey) -> Result<Option<u16>, String> {
        let cell = Cell::for_window(key);
        if cell.tile_origin().is_err() {
            return Ok(None);
        }
        let Some(source_mask) = self.source_mask(cell)? else {
            return Ok(None);
        };
        let edge = |tile: i64, low: Side, high: Side| match tile.rem_euclid(64) {
            0 => Some(low),
            48 => Some(high),
            _ => None,
        };
        let x_edge = edge(key.x, Side::West, Side::East);
        let z_edge = edge(key.z, Side::North, Side::South);
        let mut result = 1 << 4;
        let mut linked = [0; 2];
        for side in [x_edge, z_edge].into_iter().flatten() {
            let adjacent = cell.neighbour(side)?;
            let is_linked = source_mask & side.bit() != 0;
            if !is_linked && !self.world.journal.is_authored(self.frame.to_logical(adjacent)?) {
                continue;
            }
            if adjacent.tile_origin().is_err() {
                return Ok(None);
            }
            let Some(adjacent_source) = self.source_mask(adjacent)? else {
                return Ok(None);
            };
            result |= source_slot(side.step());
            if is_linked {
                linked[side.axis()] = adjacent_source;
            }
        }
        if let (Some(x), Some(z)) = (x_edge, z_edge) {
            let diagonal = cell.neighbour(x)?.neighbour(z)?;
            if linked[0] & z.bit() != 0 || linked[1] & x.bit() != 0
                || self.world.journal.is_authored(self.frame.to_logical(diagonal)?)
            {
                if diagonal.tile_origin().is_err() || !self.committed(diagonal)? {
                    return Ok(None);
                }
                result |= source_slot([x.step()[0], z.step()[1]]);
            }
        }
        Ok(Some(result))
    }
}

fn source_slot([dx, dz]: [i64; 2]) -> u16 {
    1 << ((dz + 1) * 3 + dx + 1)
}

impl Drop for World {
    fn drop(&mut self) {
        let (lock, cv) = &*self.queue;
        if let Ok(mut state) = lock.lock() {
            state.stop = true;
            cv.notify_one();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn neighbour_at(centre: Cell, slot: u16) -> Cell {
    Cell([
        centre.0[0] + i64::from(slot % 3) - 1,
        centre.0[1] + i64::from(slot / 3) - 1,
    ])
}

fn worker(journal: Arc<Journal>, queue: Arc<(Mutex<Work>, Condvar)>) {
    let (lock, cv) = &*queue;
    loop {
        let state = lock.lock().unwrap();
        let mut state = cv
            .wait_while(state, |state| !state.stop && !state.pending)
            .unwrap();
        if state.stop {
            return;
        }
        let generation = state.generation;
        let centre = state.cell.unwrap();
        state.pending = false;
        drop(state);
        let result = (|| {
            let mut applied = 0;
            for slot in [4, 1, 3, 5, 7, 0, 2, 6, 8] {
                for frontier in journal.frontiers(neighbour_at(centre, slot))? {
                    let plan = journal.plan(&frontier)?;
                    if journal.commit_guarded(&plan, || {
                        let state = lock.lock().ok()?;
                        (!state.stop && state.generation == generation).then_some(state)
                    })? {
                        applied += 1;
                    }
                    if applied == MAX_ADVANCES {
                        let mut state = lock.lock().unwrap();
                        if !state.stop && state.generation == generation {
                            state.pending = true;
                        }
                        return Ok(());
                    }
                }
            }
            Ok::<_, String>(())
        })();
        if let Err(err) = result {
            eprintln!("hybrid continuation unavailable at logical cell {centre:?}: {err}");
            lock.lock().unwrap().error = Some(err);
        }
    }
}

/// Translate only the position-bearing fields consumed by original assembly.
/// Floor masks and collision are extracted from the unshifted source layout.
pub fn translated_layout(local: &Value, cell: Cell) -> Result<Value, String> {
    let [x, z] = cell.tile_origin()?;
    let mut moved = local.clone();
    for field in ["tiles", "cells", "interiorRooms"] {
        for row in moved[field].as_array_mut().into_iter().flatten() {
            row["x"] = json!(row["x"].as_i64().ok_or("missing source cell x")? + x / 8);
            row["y"] = json!(row["y"].as_i64().ok_or("missing source cell y")? + z / 8);
            if let Some(origin) = row.get_mut("originTiles") {
                shift_pair(origin, x, z)?;
            }
        }
    }
    for field in ["substitutions", "units"] {
        for row in moved[field].as_array_mut().into_iter().flatten() {
            shift_pair(&mut row["room"], x, z)?;
        }
    }
    for path in moved["pathStarts"].as_array_mut().into_iter().flatten() {
        for point in path.as_array_mut().into_iter().flatten() {
            shift_pair(point, x, z)?;
        }
    }
    Ok(moved)
}

fn shift_pair(value: &mut Value, x: i64, z: i64) -> Result<(), String> {
    let a = value[0].as_i64().ok_or("missing source position x")?;
    let b = value[1].as_i64().ok_or("missing source position z")?;
    value[0] = json!(a + x);
    value[1] = json!(b + z);
    Ok(())
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    #[test]
    fn live_handoff_preserves_identity_across_signed_return_band() {
        let a = RenderFrame::for_spawn(Cell([2_147_483_655, -2_147_483_655])).unwrap();
        for sign in [-1., 1.] {
            let near = [sign * 3_039.875, 283.125];
            assert_eq!(a.handoff(near, 3_040.).unwrap(), None);
            let at = [sign * 3_040.125, near[1]];
            let b = a.handoff(at, 3_040.).unwrap().unwrap();
            assert_eq!(a.origin().0[0].abs_diff(b.origin().0[0]), 9);
            let delta = a.offset_to(b);
            let translated = [at[0] + delta[0], at[1] + delta[1]];
            assert_eq!(a.logical_hd(at), b.logical_hd(translated));
            assert_eq!(b.handoff(translated, 3_040.).unwrap(), None);
            assert_eq!(b.handoff([-sign * 3_040.125, near[1]], 3_040.).unwrap(), Some(a));
        }
    }

    #[test]
    fn signed_far_spawns_preserve_window_and_ring_phase() {
        assert_eq!(RenderFrame::for_spawn(Cell([18, -18])).unwrap().origin(), Cell([0, 0]));
        for spawn in [Cell([12_000, -12_000]), Cell([-1_000_000, 1_000_000])] {
            let frame = RenderFrame::for_spawn(spawn).unwrap();
            for axis in frame.origin().0 {
                assert_eq!((axis * 64).rem_euclid(16), 0);
                assert_eq!((axis * 64).rem_euclid(18), 0);
            }
            let local = frame.to_local(spawn).unwrap();
            assert!(local.0.into_iter().all(|axis| axis.abs() <= 4));
            assert_eq!(frame.to_logical(local).unwrap(), spawn);
            let point = spawn.0.map(|axis| (axis * PIECE_HD) as f64 + 283.125);
            let projected = frame.project_hd(point).unwrap();
            assert_eq!(frame.logical_hd(projected), point);
        }
    }

    #[test]
    fn signed_fractional_points_stay_on_their_side_of_a_seam() {
        for axis in [-12_000, 12_000] {
            let frame = RenderFrame::for_spawn(Cell([axis, 0])).unwrap();
            let seam = (axis * PIECE_HD) as f64;
            let before = [seam.next_down(), 283.];
            let at = [seam, 283.];
            assert_eq!(RenderFrame::logical_cell(before).unwrap(), Cell([axis - 1, 0]));
            assert_eq!(RenderFrame::logical_cell(at).unwrap(), Cell([axis, 0]));
            let local_cell = |point| {
                let local = frame.project_hd(point).unwrap();
                Cell(local.map(|v| (v.floor() as i64).div_euclid(PIECE_HD)))
            };
            assert_eq!(frame.to_logical(local_cell(before)).unwrap(), Cell([axis - 1, 0]));
            assert_eq!(frame.to_logical(local_cell(at)).unwrap(), Cell([axis, 0]));
        }
    }

    #[test]
    fn local_steps_survive_the_absolute_f32_limit_and_bounds_remain_explicit() {
        let point = [2_f64.powi(26), -2_f64.powi(26)];
        let step = 28.125_f32 / 60.;
        assert_eq!(point[0] as f32 + step, point[0] as f32);
        let frame = RenderFrame::for_spawn(RenderFrame::logical_cell(point).unwrap()).unwrap();
        let local = frame.project_hd(point).unwrap();
        assert!(frame.logical_hd([local[0] + step, local[1]])[0] > point[0]);
        let edge = frame.logical_hd([((MAX_RENDER_CELL + 1) * PIECE_HD) as f32, 0.]);
        assert!(frame.project_hd(edge).unwrap_err().contains("this launch"));
        assert!(RenderFrame::logical_cell([MAX_LOGICAL_HD as f64, 0.]).is_err());
        assert!(RenderFrame::logical_cell([f64::NAN, 0.]).is_err());
        for sign in [-1., 1.] {
            let edge = [sign * (MAX_LOGICAL_HD - 1) as f64, 0.];
            let frame = RenderFrame::for_spawn(RenderFrame::logical_cell(edge).unwrap()).unwrap();
            assert_eq!(frame.logical_hd(frame.project_hd(edge).unwrap()), edge);
        }
    }
}
