//! Unbounded piece world and background producer (908).
//!
//! AUTHORED endless policy (see wiki `Technical/Endless map generator`):
//! piece `i` (any i64) is one original Act I outdoor level instance under the
//! from_window_sources two-neighbour topology, joined by translation `640*i` HD units.
//! Its seed is `stable_seed(world_seed, i, attempt)` for the first attempt the
//! original generator completes with the W/E port pair. from_window_sources stopped after
//! 16 attempts; 908 continues (bounded by `max_attempts`) so every index has a
//! piece. Indices 0..4 equal from_window_sources region-5.
//! Original: the generator functions, tables and HD definitions themselves.
use super::assembly::{AssembledPiece, AssemblyInputs, DefinitionReader, assemble_typed, join_piece};
use super::layout::{LayoutTables, generate_piece};
use super::piece::{stable_seed, validate_ports};
use d2r_assets::source::AssetSource;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// HD units per piece along x (64 tiles x 10).
pub const PIECE_HD: i64 = 640;
/// Tiles per piece edge.
pub const PIECE_TILES: i64 = 64;
/// Tiles per streamed window edge.
pub const WINDOW_TILES: i64 = 16;
/// Origin tile used by from_window_sources assembly (`assemble(layout, [1024,1024])`).
pub const ORIGIN_TILE: [i64; 2] = [1024, 1024];

#[derive(Clone, Copy, Debug)]
pub struct WorldConfig {
    pub world_seed: u64,
    /// Upper bound on seed attempts per piece (from_window_sources used 16).
    pub max_attempts: u32,
    /// Pieces kept in memory (LRU).
    pub max_pieces: usize,
}
impl Default for WorldConfig {
    fn default() -> Self {
        Self { world_seed: 151, max_attempts: 4096, max_pieces: 6 }
    }
}

#[derive(Debug)]
pub struct PieceRecord {
    pub index: i64,
    pub layout_seed: u32,
    pub attempt: u32,
    /// (seed, reason) for attempts the original generator rejected.
    pub rejected: Vec<(u32, String)>,
    /// Generator JSON (unjoined, piece-local), as PieceSeeds prints it
    /// (PieceGenerator output plus `presetRooms`).
    pub layout: Value,
    pub layout_sha256: String,
    /// Assembly of the joined piece (`assemble(join_piece(layout, i), [1024,1024])`),
    /// in region coordinates: offsets are absolute HD units along x. Typed and
    /// `Arc`-shared (928b); [`AssembledPiece::to_json`] gives the legacy manifest.
    pub assembly: Option<Arc<AssembledPiece>>,
    pub layout_time: Duration,
    pub assembly_time: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Corridor {
    Inside(i64),
    /// z outside the authored 0..640 HD strip: not generated (unresolved 2-D policy).
    Outside,
}

/// world (monster): the plan extent packed in one word (x high, z low, each 0..=i32::MAX), or
/// [`PLAN_NONE`]. One word so [`plan_tiles`] stays a plain load on the window path and a world host can clear
/// it when it closes its world ([`clear_plan_tiles`]).
static PLAN_TILES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(PLAN_NONE);
const PLAN_NONE: u64 = u64::MAX;
fn pack_plan_tiles(t: [i64; 2]) -> Option<u64> {
    let x = u32::try_from(t[0]).ok().filter(|v| *v <= i32::MAX as u32)?;
    let z = u32::try_from(t[1]).ok().filter(|v| *v <= i32::MAX as u32)?;
    Some((u64::from(x) << 32) | u64::from(z))
}
fn unpack_plan_tiles(w: u64) -> [i64; 2] {
    [i64::from((w >> 32) as u32), i64::from(w as u32)]
}
/// arrow placement-plan mode, set once per open world by a host that drives the
/// engine from a [`crate::placement::MapPlan`] (`PieceProvider::Plan`): the whole plan
/// is engine piece 0 covering tiles `[0, w) x [0, h)`; [`window_piece`] then answers
/// `Inside(0)` for windows overlapping the plan and `Outside` elsewhere (no corridor
/// z strip). Never set by the corridor engine or its tests. A second, different extent
/// is refused until [`clear_plan_tiles`].
pub fn set_plan_tiles(tiles: [i64; 2]) -> Result<(), String> {
    let w = pack_plan_tiles(tiles).ok_or_else(|| format!("plan extent {tiles:?} out of range"))?;
    use std::sync::atomic::Ordering::{AcqRel, Acquire};
    match PLAN_TILES.compare_exchange(PLAN_NONE, w, AcqRel, Acquire) {
        Ok(_) => Ok(()),
        Err(t) if t == w => Ok(()),
        Err(t) => Err(format!("plan extent already set to {:?}", unpack_plan_tiles(t))),
    }
}
/// The plan extent in tiles when the process runs in placement-plan mode.
pub fn plan_tiles() -> Option<[i64; 2]> {
    let w = PLAN_TILES.load(std::sync::atomic::Ordering::Acquire);
    (w != PLAN_NONE).then(|| unpack_plan_tiles(w))
}
/// world (monster) level lifecycle: the world host closed its plan (its engine and
/// windows are gone), so the next confirmed level may set its own extent.
pub fn clear_plan_tiles() {
    PLAN_TILES.store(PLAN_NONE, std::sync::atomic::Ordering::Release);
}

/// Piece containing window key `X-Z` (tiles). Windows never straddle pieces
/// because 64 is a multiple of 16.
pub fn window_piece(x_tiles: i64, z_tiles: i64) -> Corridor {
    if let Some(t) = plan_tiles() {
        let inside = x_tiles < t[0] && x_tiles + WINDOW_TILES > 0 && z_tiles < t[1] && z_tiles + WINDOW_TILES > 0;
        return if inside { Corridor::Inside(0) } else { Corridor::Outside };
    }
    if !(0..PIECE_TILES).contains(&z_tiles) {
        return Corridor::Outside;
    }
    Corridor::Inside(x_tiles.div_euclid(PIECE_TILES))
}

/// Seed selection for one piece (the generator only; no assembly).
pub fn select_piece(tables: &LayoutTables, cfg: &WorldConfig, index: i64) -> Result<PieceRecord, String> {
    let t = Instant::now();
    let mut rejected = Vec::new();
    for attempt in 0..cfg.max_attempts {
        let seed = stable_seed(cfg.world_seed, index, attempt);
        match generate_piece(tables, seed, true) {
            Ok(layout) => {
                let value = serde_json::to_value(&layout).map_err(|e| e.to_string())?;
                // from_window_sources asserted the port rule after the first completed seed;
                // an index whose first completed seed lacks the pair is rejected
                // here and the attempt sequence continues (authored extension).
                if let Err(e) = validate_ports(&layout) {
                    rejected.push((seed, format!("port rule: {e:?}")));
                    continue;
                }
                // Identity hash excludes the PieceSeeds `presetRooms` extension, so it
                // equals the from_window_sources chunk layoutSHA256; floors (step F) need the field.
                let mut ident = value.clone();
                if let Some(o) = ident.as_object_mut() {
                    o.remove("presetRooms");
                }
                let sha = super::assembly::python_sha256(&ident);
                return Ok(PieceRecord {
                    index,
                    layout_seed: seed,
                    attempt,
                    rejected,
                    layout: value,
                    layout_sha256: sha,
                    assembly: None,
                    layout_time: t.elapsed(),
                    assembly_time: Duration::ZERO,
                });
            }
            Err(e) => rejected.push((seed, format!("{e}"))),
        }
    }
    Err(format!("piece {index}: no supported seed after {} attempts", cfg.max_attempts))
}

/// Inputs shared by every assembly (immutable, loaded once).
pub struct AssemblyShared {
    pub catalog: super::assembly::InstalledCatalog,
    pub presets: super::assembly::PresetFiles,
}

pub fn assemble_piece(rec: &mut PieceRecord, shared: &AssemblyShared, reader: &mut DefinitionReader) -> Result<(), String> {
    let t = Instant::now();
    let inputs = AssemblyInputs { catalog: &shared.catalog, presets: &shared.presets };
    let joined = join_piece(&rec.layout, rec.index);
    rec.assembly = Some(Arc::new(assemble_typed(&joined, ORIGIN_TILE, &inputs, reader).map_err(|e| e.to_string())?));
    rec.assembly_time = t.elapsed();
    Ok(())
}

/// Producer statistics for traversal reports.
#[derive(Clone, Debug, Default)]
pub struct ProducerStats {
    pub produced: u64,
    pub evicted: u64,
    pub layout_ms: Vec<f64>,
    pub assembly_ms: Vec<f64>,
    pub attempts: Vec<u32>,
}

/// Background producer: `workers` threads own generation (each with its own
/// definition reader). `demand` replaces the pending request (newest wins);
/// pieces are produced in the given priority order and kept in an LRU of
/// `max_pieces`. Output is deterministic per index regardless of worker count.
pub struct Producer {
    state: Arc<(Mutex<State>, Condvar)>,
    threads: Vec<std::thread::JoinHandle<()>>,
}
#[derive(Default)]
struct State {
    queue: VecDeque<i64>,
    in_flight: HashSet<i64>,
    pieces: HashMap<i64, Arc<PieceRecord>>,
    order: VecDeque<i64>,
    failed: HashMap<i64, String>,
    stats: ProducerStats,
    stop: bool,
}

impl Producer {
    pub fn start<S: AssetSource + Send + 'static>(
        tables: Arc<LayoutTables>,
        shared: Arc<AssemblyShared>,
        mut make_source: impl FnMut() -> S,
        cfg: WorldConfig,
        with_assembly: bool,
        workers: usize,
    ) -> Self {
        let state = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let threads = (0..workers.max(1))
            .map(|w| {
                let (state, tables, shared) = (Arc::clone(&state), Arc::clone(&tables), Arc::clone(&shared));
                let mut source = make_source();
                std::thread::Builder::new()
                    .name(format!("d2r-endless-producer-{w}"))
                    .spawn(move || {
                        let mut reader = DefinitionReader::new(&mut source);
                        loop {
                            let i = {
                                let (m, cv) = &*state;
                                let mut g = m.lock().unwrap();
                                loop {
                                    if g.stop {
                                        return;
                                    }
                                    if let Some(i) = g.queue.pop_front() {
                                        if g.pieces.contains_key(&i) || g.failed.contains_key(&i) || g.in_flight.contains(&i) {
                                            continue;
                                        }
                                        g.in_flight.insert(i);
                                        break i;
                                    }
                                    g = cv.wait(g).unwrap();
                                }
                            };
                            let result = select_piece(&tables, &cfg, i).and_then(|mut rec| {
                                if with_assembly {
                                    assemble_piece(&mut rec, &shared, &mut reader)?;
                                }
                                Ok(rec)
                            });
                            let (m, cv) = &*state;
                            let mut g = m.lock().unwrap();
                            g.in_flight.remove(&i);
                            match result {
                                Ok(rec) => {
                                    g.stats.produced += 1;
                                    g.stats.layout_ms.push(rec.layout_time.as_secs_f64() * 1e3);
                                    g.stats.assembly_ms.push(rec.assembly_time.as_secs_f64() * 1e3);
                                    g.stats.attempts.push(rec.attempt);
                                    g.pieces.insert(i, Arc::new(rec));
                                    g.order.push_back(i);
                                    while g.order.len() > cfg.max_pieces.max(1) {
                                        let old = g.order.pop_front().unwrap();
                                        g.pieces.remove(&old);
                                        g.stats.evicted += 1;
                                    }
                                }
                                Err(e) => {
                                    g.failed.insert(i, e);
                                }
                            }
                            cv.notify_all();
                        }
                    })
                    .expect("spawn producer")
            })
            .collect();
        Self { state, threads }
    }
    /// Replace the pending demand (priority order, nearest first).
    pub fn demand(&self, pieces: Vec<i64>) {
        let (m, cv) = &*self.state;
        let mut g = m.lock().unwrap();
        g.queue = pieces.into_iter().collect();
        cv.notify_all();
    }
    pub fn get(&self, i: i64) -> Option<Arc<PieceRecord>> {
        let mut g = self.state.0.lock().unwrap();
        let r = g.pieces.get(&i).cloned();
        if r.is_some() {
            g.order.retain(|&k| k != i);
            g.order.push_back(i);
        }
        r
    }
    pub fn failure(&self, i: i64) -> Option<String> {
        self.state.0.lock().unwrap().failed.get(&i).cloned()
    }
    pub fn stats(&self) -> ProducerStats {
        self.state.0.lock().unwrap().stats.clone()
    }
    pub fn resident(&self) -> Vec<i64> {
        self.state.0.lock().unwrap().order.iter().copied().collect()
    }
}
impl Drop for Producer {
    fn drop(&mut self) {
        {
            let (m, cv) = &*self.state;
            m.lock().unwrap().stop = true;
            cv.notify_all();
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod plan_tiles_tests {
    use super::*;

    /// world level lifecycle: an extent round-trips through the one-word slot and never reads as "no plan".
    #[test]
    fn plan_extent_packs_without_the_empty_word() {
        for t in [[0, 0], [256, 400], [i64::from(i32::MAX), i64::from(i32::MAX)]] {
            let w = pack_plan_tiles(t).unwrap();
            assert_ne!(w, PLAN_NONE);
            assert_eq!(unpack_plan_tiles(w), t);
        }
        assert_eq!(pack_plan_tiles([-1, 4]), None);
        assert_eq!(pack_plan_tiles([4, i64::from(i32::MAX) + 1]), None);
    }
}
