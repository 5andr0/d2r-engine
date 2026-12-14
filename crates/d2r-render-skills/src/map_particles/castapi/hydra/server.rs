//! Hydra heads driven by the game server's hydra units (connected client).
//!
//! SOURCE (D2MOO 2eef3a65, public legacy code reconstruction of 1.14d; D2R parity is a HYPOTHESIS):
//! - `SKILLS_SrvDo144_Hydra` (`D2Game/src/SKILLS/SkillSor.cpp` 1116-1188): three pets, monstats rows skills.txt
//!   `summon` + i (hydra1, hydra2, hydra3), at the subtile offsets (-1, -1), (0, 0), (1, -1) from the target (the
//!   viewer's [`super::OFFSETS`]). Each pet reaches the client as its own `0xAC`. Their life end is kept in
//!   `dwAiParam[0]` on the server.
//! - `AITHINK_Fn086_Hydra` (`AI/AiThink.cpp` 13634-13644): an attack is `AITACTICS_UseSkill` with monstats
//!   `Skill1`. `MONSTERMSG_SendMonsterModeUpdate` (`MONSTER/MonsterMsg.cpp` 167-183) then sends `0x4C` (skill on a
//!   unit) when the target is in the client's rooms, otherwise `0x4D` at the path's first point. The bolt is made on
//!   the server at the attack's action frame. There is no missile packet (`GAME/SCmd.cpp` 676 skips missiles), so
//!   the client draws the bolt from the attack.
//! - At the end of its life the server puts the pet into DEATH (`0x69`), and later removes it (`0x0A`).
//!
//! Host (this module; server mode, [`set_server`]):
//! - The local cast still lays out the three heads, with the same offsets ([`super::spawn`]). Its live AI does
//!   not think in server mode. The heads wait for their server units ([`offer`]).
//! - A server hydra unit binds the nearest unbound head of its species within [`BIND_SUBTILES`] (AUTHORED).
//!   The head keeps the local layout position. The server position is logged next to it; moving a head onto a
//!   server spot that differs is UNRESOLVED.
//! - An attack of a bound unit starts `attack1` now. The head turns to the aim, and its muzzle and bolt follow at
//!   the species' muzzle and release times (the live AI's attack path, `LiveAi::server_attack`).
//! - Death and removal unbind the unit, and the head's life ends then (live run 15: the server's DEATH came 10.3 to
//!   11.3 s after the binding, while the local life is 10 s). The ticker records the head age of that game frame.
//!   The death clip, the layer 8 hide, the head fire's dead `__a_MonsterState` and the retire (life + the death
//!   timeline) follow from there. An unbound head keeps the local life (skills.txt Param1). A bound head without a
//!   DEATH ends at [`super::SERVER_LIFE_CAP`] local lives (AUTHORED). `D2R_HYDRA_SERVER_DEATH=0`: the local
//!   life, as before.
//! - Not drawn (UNRESOLVED): another player's Hydra heads, and a server hydra with no near local head.

use super::HeadTrack;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

/// AUTHORED: a server hydra binds a local head of its species at most this many subtiles away. The layouts share
/// the source offsets, so a free spot lands on the same subtile.
pub const BIND_SUBTILES: f32 = 3.0;
/// The target id of a server attack (the bolt flies at the server's aim point; `pos_of` finds no unit with it).
pub const SERVER_TARGET: u64 = u64::MAX;

static ON: AtomicBool = AtomicBool::new(false);

/// The connected client host sets it at its open: the server's hydra units drive the heads.
pub fn set_server(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// One server fact about a hydra unit, in plan HD world (y unused).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ServerHydra {
    /// `0xAC` of a hydra species (0 = hydra1, 1 = hydra2, 2 = hydra3) at the server position.
    Spawn { id: u32, species: usize, at: [f32; 3] },
    /// `0x4C` / `0x4D` of the unit; `aim` = the target's or point's position (None: unknown target).
    Attack { id: u32, aim: Option<[f32; 3]> },
    /// DEATH (`death`) or removal (`0x0A`).
    End { id: u32, death: bool },
}

/// What the binder needs of a head (the tests bind plain stand-ins).
pub trait Head {
    fn species(&self) -> usize;
    fn position(&self) -> [f32; 3];
    fn life(&self) -> f32;
    /// A server unit bound the head.
    fn bound(&self) {}
    /// The bound unit died or left: the head's life ends ([`super::End`]).
    fn ended(&self) {}
    /// Whether the head's life follows the server's death.
    fn follows(&self) -> bool {
        false
    }
}
impl Head for HeadTrack {
    fn species(&self) -> usize {
        self.head.species
    }
    fn position(&self) -> [f32; 3] {
        self.head.position
    }
    fn life(&self) -> f32 {
        self.life_s
    }
    fn bound(&self) {
        self.bind();
    }
    fn ended(&self) {
        self.signal_end();
    }
    fn follows(&self) -> bool {
        self.end_state().server
    }
}

struct Bound<T> {
    id: u32,
    track: Weak<T>,
    at: Instant,
}

/// The bindings of server hydra units to local heads.
pub struct Binder<T> {
    unbound: Vec<Weak<T>>,
    bound: Vec<Bound<T>>,
    /// Server attacks of bound units, for the tickers: (unit, aim).
    attacks: Vec<(u32, Option<[f32; 3]>)>,
}
impl<T> Default for Binder<T> {
    fn default() -> Self {
        Self { unbound: Vec::new(), bound: Vec::new(), attacks: Vec::new() }
    }
}

impl<T: Head> Binder<T> {
    pub fn offer(&mut self, tracks: &[Arc<T>]) {
        self.unbound.retain(|w| w.strong_count() > 0);
        self.unbound.extend(tracks.iter().map(Arc::downgrade));
    }

    pub fn apply(&mut self, e: ServerHydra) -> Option<String> {
        self.unbound.retain(|w| w.strong_count() > 0);
        self.bound.retain(|b| b.track.strong_count() > 0);
        match e {
            ServerHydra::Spawn { id, species, at } => {
                if self.bound.iter().any(|b| b.id == id) {
                    return None;
                }
                let reach = BIND_SUBTILES * super::SUBTILE_WORLD;
                let best = self
                    .unbound
                    .iter()
                    .enumerate()
                    .filter_map(|(i, w)| w.upgrade().map(|t| (i, t)))
                    .filter(|(_, t)| t.species() == species)
                    .map(|(i, t)| {
                        let p = t.position();
                        (i, (p[0] - at[0]).hypot(p[2] - at[2]), p)
                    })
                    .filter(|(_, d, _)| *d <= reach)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                match best {
                    Some((i, d, p)) => {
                        let w = self.unbound.remove(i);
                        if let Some(t) = w.upgrade() {
                            t.bound();
                        }
                        self.bound.push(Bound { id, track: w, at: Instant::now() });
                        Some(format!(
                            "906 skill Hydra server unit {id} (hydra{}) bound to its head: server [{:.1}, {:.1}], head [{:.1}, {:.1}], {d:.2} HD apart",
                            species + 1,
                            at[0],
                            at[2],
                            p[0],
                            p[2]
                        ))
                    }
                    None => Some(format!(
                        "906 skill Hydra server unit {id} (hydra{}) at [{:.1}, {:.1}] NOT DRAWN: no unbound local head of its species within {BIND_SUBTILES} subtiles (another player's cast, or the cast was not presented; UNRESOLVED)",
                        species + 1,
                        at[0],
                        at[2]
                    )),
                }
            }
            ServerHydra::Attack { id, aim } => {
                if self.bound.iter().any(|b| b.id == id) {
                    self.attacks.push((id, aim));
                }
                None
            }
            ServerHydra::End { id, death } => {
                let i = self.bound.iter().position(|b| b.id == id)?;
                let b = self.bound.remove(i);
                let t = b.track.upgrade()?;
                t.ended();
                Some(format!(
                    "906 skill Hydra server unit {id} {} {:.2} s after its binding (local head life {:.2} s from its birth; {})",
                    if death { "died" } else { "was removed" },
                    b.at.elapsed().as_secs_f32(),
                    t.life(),
                    if t.follows() { "the head dies with it" } else { "the head keeps the local life" }
                ))
            }
        }
    }

    /// The server attacks of these heads since the last call, as (head index, aim). Attacks of units bound to other
    /// casts' heads stay for their tickers.
    pub fn take_attacks(&mut self, tracks: &[Arc<T>]) -> Vec<(usize, Option<[f32; 3]>)> {
        let bound = &self.bound;
        let head_of = |id: u32| {
            let b = bound.iter().find(|b| b.id == id)?;
            let t = b.track.upgrade()?;
            tracks.iter().position(|x| Arc::ptr_eq(x, &t))
        };
        let mut out = Vec::new();
        let mut keep = Vec::new();
        for (id, aim) in std::mem::take(&mut self.attacks) {
            match head_of(id) {
                Some(h) => out.push((h, aim)),
                None if bound.iter().any(|b| b.id == id && b.track.strong_count() > 0) => keep.push((id, aim)),
                None => {}
            }
        }
        self.attacks = keep;
        out
    }
}

static STATE: Mutex<Option<Binder<HeadTrack>>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Binder<HeadTrack>) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|p| p.into_inner());
    f(g.get_or_insert_with(Binder::default))
}

/// Server mode: the heads of a new local cast wait for their server units.
pub(super) fn offer(tracks: &[Arc<HeadTrack>]) {
    with(|s| s.offer(tracks));
}

/// Applies one server fact. Returns a console line for the facts worth one.
pub fn server(e: ServerHydra) -> Option<String> {
    with(|s| s.apply(e))
}

/// Ticker side: the server attacks of these heads since the last call, as (head index, aim).
pub(super) fn take_attacks(tracks: &[Arc<HeadTrack>]) -> Vec<(usize, Option<[f32; 3]>)> {
    with(|s| s.take_attacks(tracks))
}

/// Forgets every binding (cast reset, world close).
pub fn reset() {
    *STATE.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{OFFSETS, SUBTILE_WORLD};

    struct Fake {
        species: usize,
        position: [f32; 3],
        end: Mutex<super::super::End>,
    }
    impl Head for Fake {
        fn species(&self) -> usize {
            self.species
        }
        fn position(&self) -> [f32; 3] {
            self.position
        }
        fn life(&self) -> f32 {
            10.0
        }
        fn bound(&self) {
            self.end.lock().unwrap().bound = true;
        }
        fn ended(&self) {
            self.end.lock().unwrap().signalled = true;
        }
        fn follows(&self) -> bool {
            self.end.lock().unwrap().server
        }
    }
    /// The three heads at the source offsets around `c`.
    fn three(c: [f32; 3]) -> Vec<Arc<Fake>> {
        OFFSETS
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let position = [c[0] + o.0 as f32 * SUBTILE_WORLD, 0.0, c[2] + o.1 as f32 * SUBTILE_WORLD];
                Arc::new(Fake { species: i, position, end: Mutex::new(super::super::End { server: true, ..Default::default() }) })
            })
            .collect()
    }

    #[test]
    fn server_units_bind_heads_by_species_and_reach() {
        let mut b = Binder::default();
        let tracks = three([10.0, 0.0, 20.0]);
        b.offer(&tracks);
        let centre = tracks[1].position;
        // hydra2 (species 1) next to the centre head: binds track 1.
        let line = b.apply(ServerHydra::Spawn { id: 7, species: 1, at: [centre[0] + 0.5, 0.0, centre[2] + 0.5] }).unwrap();
        assert!(line.contains("bound to its head"), "{line}");
        // a second unit of the same species: nothing left to bind.
        let line = b.apply(ServerHydra::Spawn { id: 8, species: 1, at: centre }).unwrap();
        assert!(line.contains("NOT DRAWN"), "{line}");
        // hydra1 four subtiles from its head.
        let p0 = tracks[0].position;
        let line = b.apply(ServerHydra::Spawn { id: 9, species: 0, at: [p0[0] + 4.0 * SUBTILE_WORLD, 0.0, p0[2]] }).unwrap();
        assert!(line.contains("NOT DRAWN"), "{line}");
        // a repeated 0xAC of a bound unit is quiet.
        assert!(b.apply(ServerHydra::Spawn { id: 7, species: 1, at: centre }).is_none());
        // attacks: only the bound unit's reach the ticker, as its head index.
        b.apply(ServerHydra::Attack { id: 7, aim: Some([30.0, 0.0, 20.0]) });
        b.apply(ServerHydra::Attack { id: 8, aim: None });
        assert_eq!(b.take_attacks(&tracks), vec![(1, Some([30.0, 0.0, 20.0]))]);
        assert!(b.take_attacks(&tracks).is_empty());
        // another cast's ticker does not take them.
        b.apply(ServerHydra::Attack { id: 7, aim: None });
        assert!(b.take_attacks(&tracks[..1]).is_empty());
        assert_eq!(b.take_attacks(&tracks), vec![(1, None)]);
        // death unbinds and ends the head's life; a later attack is dropped.
        assert!(tracks[1].end.lock().unwrap().bound && !tracks[1].end.lock().unwrap().signalled);
        let line = b.apply(ServerHydra::End { id: 7, death: true }).unwrap();
        assert!(line.contains("died") && line.contains("the head dies with it"), "{line}");
        assert!(tracks[1].end.lock().unwrap().signalled && !tracks[0].end.lock().unwrap().signalled);
        b.apply(ServerHydra::Attack { id: 7, aim: None });
        assert!(b.take_attacks(&tracks).is_empty());
        assert!(b.apply(ServerHydra::End { id: 7, death: false }).is_none());
        // a dropped cast frees its heads.
        drop(tracks);
        let line = b.apply(ServerHydra::Spawn { id: 10, species: 0, at: p0 }).unwrap();
        assert!(line.contains("NOT DRAWN"), "{line}");
    }

    /// Live run 15: the server's DEATH came 10.3 to 11.3 s after the binding; the local life is 10 s.
    #[test]
    fn the_server_death_ends_the_head_life() {
        use super::super::{End, SERVER_LIFE_CAP, STATE_ALIVE, STATE_DEAD};
        let (life, skill2, timeline) = (10.0, 0.8, 1.233_333);
        // A bound head: the life stays open past the local life until the signal, then ends at that frame's age.
        let mut e = End { server: true, bound: true, ..Default::default() };
        assert_eq!(e.life_now(life), life * SERVER_LIFE_CAP);
        assert_eq!(e.settle(10.5, life, skill2), None);
        assert_eq!(e.unit_end(timeline, 0.0), None);
        assert_eq!(e.state_at(10.5).map(|s| s.1), Some(STATE_ALIVE));
        e.signalled = true;
        assert_eq!(e.settle(10.84, life, skill2), Some(10.84));
        assert_eq!(e.settle(11.0, life, skill2), None, "recorded once");
        assert_eq!((e.life_now(life), e.ended_at(life)), (10.84, Some(10.84)));
        assert!((e.unit_end(timeline, 0.0).unwrap() - (10.84 + timeline)).abs() < 1e-5);
        assert!((e.unit_end(timeline, 2.0).unwrap() - (8.84 + timeline)).abs() < 1e-5, "a muzzle started at head age 2");
        assert_eq!(e.state_at(10.83).map(|s| s.1), Some(STATE_ALIVE));
        assert_eq!(e.state_at(10.84).map(|s| s.1), Some(STATE_DEAD));
        // A death signalled during the spawn clip ends the life at the end of the clip.
        let mut early = End { server: true, bound: true, signalled: true, at: None };
        assert_eq!(early.settle(0.3, life, skill2), Some(skill2));
        // An unbound head ends at the local life.
        let mut unbound = End { server: true, ..Default::default() };
        assert_eq!(unbound.settle(9.9, life, skill2), None);
        assert_eq!(unbound.settle(10.04, life, skill2), Some(life));
        // Outside server mode (or D2R_HYDRA_SERVER_DEATH=0): the local life, and the units keep their own.
        let mut local = End::default();
        assert_eq!((local.life_now(life), local.ended_at(life)), (life, Some(life)));
        assert_eq!(local.settle(12.0, life, skill2), None);
        assert_eq!((local.unit_end(timeline, 0.0), local.state_at(12.0)), (None, None));
    }
}
