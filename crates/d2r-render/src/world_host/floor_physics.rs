//! The static floor fixtures (bridge decks, raised floors) of the resident generated pieces in the
//! world host's floor map. A capture from the int test shows the character below the
//! Rogue Encampment bridge deck while crossing it. The floor sample must account for the
//! deck height as well as the terrain.
//!
//! - SOURCE: the bridge deck is a visible mesh with an ordinary material, so the terrain packets (the host's floor
//!   fields) do not hold it. The preset declares a static `floor` physics body whose triangles put the deck at Y=4
//!   (wiki Blood Moor endless map assembly, "Original automap integration and bridge floor correction").
//! - HOST POLICY (qualified; the BMGND ground rule): the highest floor
//!   triangle wins, so [`FloorMap::sample`]'s maximum over fields puts a unit on the deck.
//! - The fixtures are taken UNSHEARED ([`ground::planar_floor_physics`]): the host samples the terrain at planar x/z
//!   and draws units there, so the deck is sampled the same way. drharro: the client host draws units
//!   on the original oblique unit ray ([`ground::UNIT_GROUND_SHEAR`], [`crate::unit_ray`]); a reopened world
//!   (new assembly lookup) reads its pieces anew.
//! - Live check: the adoption line `piece N: K floor triangles, y [lo, hi]` (the camp's deck reaches Y=4); no CPU
//!   test reads the installed camp piece (its producer needs the terrain compute device).
//! - Each new resident piece is read once on a worker thread (mesh cache shared); its field is keyed
//!   `physics:<piece>` and removed when the piece leaves. `D2R_FLOOR_PHYSICS=0` turns it off.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex, OnceLock};

use d2r_map::generation::assembled::AssembledPiece;
use d2r_map::generation::ground::{self, GroundShared};
use d2r_map::generation::model_import::ModelRoots;

use crate::map_viewer::{FloorMap, HeightField};

/// The piece source's assembly lookup (`PieceSource::assembly`).
pub type Lookup = Arc<dyn Fn(i64) -> Result<Option<Arc<AssembledPiece>>, String> + Send + Sync>;
type Done = (u64, i64, Result<Option<(HeightField, [f32; 3])>, String>);

/// The highest point of every adopted field (piece, [x, y, z] plan HD), for the live and GPU checks.
static HIGHEST: Mutex<Vec<(i64, [f32; 3])>> = Mutex::new(Vec::new());

/// The highest adopted floor-fixture point ([x, y, z] plan HD), for the GPU check (a hero placed there stands on it).
pub fn highest_point() -> Option<[f32; 3]> {
    HIGHEST.lock().ok()?.iter().map(|h| h.1).max_by(|a, b| a[1].total_cmp(&b[1]))
}

/// The highest surface point of a field on a 2 HD grid.
fn highest(h: &HeightField) -> [f32; 3] {
    let b = h.bounds;
    let mut best = [b[0], f32::NEG_INFINITY, b[1]];
    let mut x = b[0];
    while x <= b[2] {
        let mut z = b[1];
        while z <= b[3] {
            if let Some(y) = h.sample(x, z).filter(|y| *y > best[1]) {
                best = [x, y, z];
            }
            z += 2.;
        }
        x += 2.;
    }
    best
}

const KEY: &str = "physics:";

pub fn key(piece: i64) -> String {
    format!("{KEY}{piece}")
}

/// The adopted floor-fixture fields of a floor map. The client's terrain frame adds them to its drawn windows, so the
/// cursor ray stops at the first floor along the view ray (a deck before the ground below it) and the drawn ground
/// takes the highest floor, the same rule as [`FloorMap::sample`].
pub fn fields(source: &FloorMap) -> impl Iterator<Item = Arc<HeightField>> + '_ {
    source.fields.range(KEY.to_owned()..).take_while(|(k, _)| k.starts_with(KEY)).map(|(_, f)| f.clone())
}

struct State {
    shared: Arc<GroundShared>,
    roots: ModelRoots,
    /// The world (its piece source's assembly lookup) the pieces below belong to. A reopened world (a
    /// waypoint to another act) numbers its pieces from 0 again and brings a new, empty floor map: without this the
    /// new piece 0 was never read. Logs showed no Act V fixtures after the Act I waypoint. The Barbarian
    /// stood at terrain Y -0.05 inside the Harrogath waypoint, which drew over his feet.
    world: std::sync::Weak<dyn Fn(i64) -> Result<Option<Arc<AssembledPiece>>, String> + Send + Sync>,
    /// Counts world changes; a worker's result from an earlier world is dropped.
    epoch: u64,
    /// pieces read or being read
    have: BTreeSet<i64>,
    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
}

pub(super) fn enabled() -> bool {
    std::env::var("D2R_FLOOR_PHYSICS").map_or(true, |v| v != "0")
}

pub(super) struct Roots<'a>(pub(super) &'a ModelRoots);
impl d2r_assets::source::AssetSource for Roots<'_> {
    fn read(&mut self, path: &str) -> d2r_assets::Result<d2r_assets::source::AssetBytes> {
        let b = self.0.read(path).map_err(|e| d2r_assets::Error(e.to_string()))?;
        Ok(d2r_assets::source::AssetBytes::new(path, b))
    }
}

impl State {
    /// A new world (another assembly lookup) starts with no piece read; its floor map is new and empty.
    fn follow_world(&mut self, assembly: &Lookup) {
        let now = Arc::downgrade(assembly);
        if std::sync::Weak::ptr_eq(&self.world, &now) {
            return;
        }
        if !self.have.is_empty() {
            println!("world floor physics (clientmove): new world, {} pieces of the previous world forgotten", self.have.len());
        }
        self.world = now;
        self.epoch += 1;
        self.have.clear();
        if let Ok(mut t) = HIGHEST.lock() {
            t.clear();
        }
    }
}

/// The floor field of one piece's static floor fixtures (None: the piece has none).
pub fn piece_field(a: &AssembledPiece, shared: &GroundShared, roots: &ModelRoots) -> Result<Option<HeightField>, String> {
    let s = ground::planar_floor_physics(a, shared, &mut Roots(roots)).map_err(|e| e.to_string())?;
    if s.triangles.is_empty() {
        return Ok(None);
    }
    HeightField::from_triangles(s.triangles).map(Some)
}

/// The preset anchor of the ground reader (`map_particles::assembly_anchor`, which exists with the particle feature only).
#[cfg(feature = "map-particles")]
pub(super) fn anchor(root: &Path) -> Result<[f64; 3], String> {
    crate::map_particles::assembly_anchor(root).map_err(|e| e.to_string())
}

/// Without the particle feature: the same AUTHORED GameFiles preset anchor; no repository proof-file path.
#[cfg(not(feature = "map-particles"))]
pub(super) fn anchor(_root: &Path) -> Result<[f64; 3], String> {
    match d2r_assets::gamefiles::active() {
        Some(_) => Ok(d2r_map::generation::window_packets::PRESET_ANCHOR),
        None => Err("no GameFiles source; the proof-file anchor needs the map-particles feature".into()),
    }
}

/// Select the pieces whose floor fixtures join the floor map. A character was reported to disappear
/// while crossing the Act III town bridge.
///
/// SOURCE: with a placement plan (`PieceSource::area` set, no hybrid model) the producer's piece 0 is the whole act
/// assembly, every level preset of the plan included (`generated::stamped_windows` reads `piece(0)` as the plan).
/// The resident set of the scene comes from the Blood Moor corridor rule (`map_pieces::window_needs`), which
/// names corridor pieces: around the Rogue camp that is piece 0 (the plan) by coincidence, in Kurast Docks it is
/// -1 and 1, which hold no preset floor bodies, so the Act III bridge decks never joined the floor map and the hero
/// stood at the ground under the deck. A plan therefore reads piece 0 alone while any piece is resident; the
/// corridor and hybrid sources keep their resident pieces. `D2R_FLOOR_PLAN_PIECE=0` keeps the resident set.
pub fn floor_pieces(resident: Vec<i64>, plan: bool) -> Vec<i64> {
    static ON: OnceLock<bool> = OnceLock::new();
    let on = *ON.get_or_init(|| std::env::var("D2R_FLOOR_PLAN_PIECE").map_or(true, |v| v.trim() != "0"));
    plan_pieces(resident, plan && on)
}

fn plan_pieces(resident: Vec<i64>, plan: bool) -> Vec<i64> {
    if plan && !resident.is_empty() { vec![0] } else { resident }
}

/// Once per frame: start reading new resident pieces, adopt finished fields, drop pieces that left.
pub fn sync(root: &Path, resident: &[i64], assembly: &Lookup, floor: &mut FloorMap) {
    static STATE: OnceLock<Option<Mutex<State>>> = OnceLock::new();
    let state = STATE.get_or_init(|| {
        if !enabled() {
            return None;
        }
        let anchor = anchor(root).map_err(|e| println!("world floor physics (clientmove) WITHHELD (anchor: {e})")).ok()?;
        let (tx, rx) = mpsc::channel();
        println!("world floor physics (clientmove): static floor fixtures of the resident pieces join the floor map");
        Some(Mutex::new(State { shared: Arc::new(GroundShared::new(anchor)), roots: ModelRoots::endless(root), world: Arc::downgrade(assembly), epoch: 0, have: BTreeSet::new(), tx, rx }))
    });
    let Some(state) = state else { return };
    let Ok(mut s) = state.lock() else { return };
    s.follow_world(assembly);
    let want: BTreeSet<i64> = resident.iter().copied().collect();
    // Act III bridge diagnostic: the resident pieces once per world and count change.
    {
        static SAID: Mutex<(u64, usize)> = Mutex::new((u64::MAX, usize::MAX));
        if let Ok(mut said) = SAID.lock() && *said != (s.epoch, want.len()) {
            *said = (s.epoch, want.len());
            println!("world floor physics (clientmove): world {} resident pieces {:?}", s.epoch, want);
        }
    }
    for p in s.have.iter().filter(|p| !want.contains(p)).copied().collect::<Vec<_>>() {
        s.have.remove(&p);
        floor.fields.remove(&key(p));
        if let Ok(mut t) = HIGHEST.lock() {
            t.retain(|e| e.0 != p);
        }
    }
    for &p in want.difference(&s.have.clone()) {
        s.have.insert(p);
        let (tx, shared, roots, assembly, epoch) = (s.tx.clone(), s.shared.clone(), s.roots.clone(), assembly.clone(), s.epoch);
        std::thread::Builder::new()
            .name(format!("floor-physics-{p}"))
            .spawn(move || {
                // Act III bridge diagnostic: say why a piece adds no field (no assembly, or no floor triangles).
                let r = assembly(p).and_then(|a| match a {
                    None => Err("no assembly for this piece (nothing read)".to_string()),
                    Some(a) => piece_field(&a, &shared, &roots).and_then(|h| h.ok_or_else(|| "no static floor fixture triangles".to_string())).map(Some),
                }).map(|h| h.map(|h| {
                    let top = highest(&h);
                    (h, top)
                }));
                let _ = tx.send((epoch, p, r));
            })
            .ok();
    }
    while let Ok((epoch, p, r)) = s.rx.try_recv() {
        if epoch != s.epoch || !s.have.contains(&p) {
            continue;
        }
        match r {
            Ok(Some((h, top))) => {
                println!("world floor physics (clientmove): piece {p}: {} floor triangles, y {:?}, x/z bounds {:?}, highest point {top:?}", h.triangle_count(), h.y_range, h.bounds);
                floor.fields.insert(key(p), Arc::new(h));
                if let Ok(mut t) = HIGHEST.lock() {
                    t.retain(|e| e.0 != p);
                    t.push((p, top));
                }
            }
            Ok(None) => {}
            Err(e) => println!("world floor physics (clientmove): piece {p} WITHHELD ({e})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_reads_its_whole_act_piece() {
        assert_eq!(plan_pieces(vec![-1, 1], true), vec![0]);
        assert_eq!(plan_pieces(vec![-1, 0], true), vec![0]);
        assert_eq!(plan_pieces(vec![], true), Vec::<i64>::new());
        assert_eq!(plan_pieces(vec![-1, 1], false), vec![-1, 1]);
    }

    fn field(y: f32, at: [f32; 2]) -> Arc<HeightField> {
        let [x, z] = at;
        Arc::new(HeightField::from_triangles(vec![[[x, y, z], [x + 10., y, z], [x, y, z + 10.]], [[x + 10., y, z], [x + 10., y, z + 10.], [x, y, z + 10.]]]).unwrap())
    }

    /// A reopened world (new assembly lookup, pieces numbered from 0 again) reads its pieces anew; the
    /// same world keeps what it read. Logs showed no Act V piece reads after the Act I waypoint.
    #[test]
    fn a_reopened_world_reads_its_pieces_again() {
        let (tx, rx) = mpsc::channel();
        let act1: Lookup = Arc::new(|_| Ok(None));
        let mut s = State { shared: Arc::new(GroundShared::new([0.; 3])), roots: ModelRoots::endless(Path::new(".")), world: Arc::downgrade(&act1), epoch: 0, have: [0, 1].into(), tx, rx };
        s.follow_world(&act1);
        assert_eq!((s.have.len(), s.epoch), (2, 0), "same world");
        let act5: Lookup = Arc::new(|_| Ok(None));
        s.follow_world(&act5);
        assert!(s.have.is_empty(), "the new world's piece 0 is read again");
        assert_eq!(s.epoch, 1);
        // A result of the previous world's worker carries the old epoch and is dropped by `sync`.
        drop(act1);
        s.follow_world(&act5);
        assert_eq!(s.epoch, 1);
    }

    /// The host's floor rule with a deck field: on the deck the highest surface wins, beside it the terrain.
    #[test]
    fn a_deck_field_lifts_the_floor_only_over_the_deck() {
        let mut floor = FloorMap::default();
        floor.fields.insert("0_0".into(), Arc::new(HeightField::from_triangles(vec![[[0., -4., 0.], [40., -4., 0.], [0., -4., 40.]], [[40., -4., 0.], [40., -4., 40.], [0., -4., 40.]]]).unwrap()));
        assert_eq!(floor.sample(15., 15.), Some(-4.));
        floor.fields.insert(key(7), field(4., [10., 10.]));
        assert_eq!(floor.sample(15., 15.), Some(4.), "on the deck");
        assert_eq!(floor.sample(30., 30.), Some(-4.), "beside it");
        floor.fields.remove(&key(7));
        assert_eq!(floor.sample(15., 15.), Some(-4.));
    }

    /// int follow-up (root): a cursor ray over the deck stops on the deck, not on the ground below it.
    #[cfg(feature = "map-viewer")] // terrain exists with the viewer feature only
    #[test]
    fn the_cursor_ray_stops_on_the_deck() {
        use super::super::terrain::TerrainFrame;
        let mut source = FloorMap::default();
        source.fields.insert("drawn".into(), Arc::new(HeightField::from_triangles(vec![[[0., -4., -20.], [40., -4., -20.], [0., -4., 40.]], [[40., -4., -20.], [40., -4., 40.], [0., -4., 40.]]]).unwrap()));
        let ray = ([15., 50., -8.], [0., -1., 0.5]);
        let ground = TerrainFrame::record(&source, &["drawn".to_owned()], [2., 2.], 0, true);
        assert_eq!(ground.ray_ground(ray.0, ray.1), Some([15., 19.]), "no deck: the ground");
        source.fields.insert(key(7), field(4., [10., 10.]));
        let deck = TerrainFrame::record(&source, &["drawn".to_owned()], [2., 2.], 0, true);
        assert_eq!(deck.ray_ground(ray.0, ray.1), Some([15., 15.]), "the deck first");
        assert_eq!(deck.ground(15., 15.), Some(4.));
        assert_eq!(deck.ray_ground([35., 50., 0.], [0., -1., 0.]), Some([35., 0.]), "beside the deck: the ground");
        let none = TerrainFrame::record(&source, &[], [2., 2.], 0, true);
        assert_eq!(none.ground(15., 15.), None, "no drawn window: no fixture alone");
    }

}
