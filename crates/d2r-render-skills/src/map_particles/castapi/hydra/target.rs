//! Hydra heads against live monsters (user order 2026-11-20 ~11:50): each head runs the
//! D2 pet AI on the monster registry every 25 Hz game frame (tick ticker) instead of the accepted
//! fixture schedule. With no monster in range the heads fire nothing.
//!
//! SOURCE (D2MOO 2eef3a65, MIT, `.local/research/d2moo`):
//! - Target (`AiThink.cpp` AI table: Hydra = target selection mode 2 -> `AIUTIL_FindAiTarget`, AiUtil.cpp:689):
//!   a non-evil unit (the Sorceress' pet) scans with `AIUTIL_TargetCallback_SelectHostileTarget`
//!   (AiUtil.cpp:186) with `nMaxDistance` 35: live, attackable, hostile units; distance
//!   `AIUTIL_GetDistanceToCoordinates_FullUnitSize(target, head)` (AiUtil.cpp:48/65: per axis
//!   |abs(d) - target SizeX|, then (min + 2 max) / 2, integer subtiles); a candidate replaces the current one
//!   only when strictly nearer ([`select_target`]).
//! - Think (`AITHINK_Fn086_Hydra`, AiThink.cpp:13631): a target with distance < 25 and `AI_RollPercentage` < 60
//!   -> `AITACTICS_UseSkill` (monstats Skill1 `HydraMissile`, Sk1mode A1) on the target; else idle in neutral
//!   for 10 frames. The roll is drawn only when a target is in range (`&&` order).
//! - Bolt: skills.txt `HydraMissile` srvmissile `hydra`; missiles.txt `hydra` Vel 16, Range 30: classic
//!   conversion 16 -> 0.75 subtiles per frame, x 30 frames = 22.5 subtiles = 45 HD units (2 HD per subtile).
//!
//! STATED (user, The Amazon Basin wiki "Hydra"): bolt range about 14 2/3 yards, awareness slightly larger. At
//! 2/3 yard per subtile (community convention, HYPOTHESIS) 14 2/3 yards = 22 subtiles (SOURCE: 22.5) and the
//! 25-subtile fire distance = 16 2/3 yards: a head fires at a monster up to 2.5 subtiles beyond its bolt's
//! reach, so the bolt hits it as it walks in. Between 25 and 35 the head has a target but only idles.
//!
//! PORT of the accepted scheduler (`hydra_scene.h`): first think at ceil((born + skill2) * 25); an attack takes
//! ceil(attack1 * 25 - 1e-4) frames; the bolt leaves at the attack1 release point, only before the end of life;
//! the D2Seed recurrence per head.
//!
//! Host policies (HOSPOLICY / HYPOTHESIS, printed with the first cast):
//! - the head turns to the target at the attack start, at once (D2 sets the unit direction for the skill;
//!   the HD turn speed is UNRESOLVED);
//! - the bolt flies toward the target's position at the release frame (its last live position if it died),
//!   straight, for its full Range; collide's unit path ends it at a unit contact (hit effect + hit sound
//!   there). No wall test (open difference);
//! - candidates are scanned in registry order (the D2 room unit lists: UNRESOLVED); line of sight
//!   (`bCheckTargetCollision`) and monstats `threat` (cows: 10, a normal target) are not applied.
use super::{seed_step, Head, ATTACK_CHANCE, IDLE_TICKS, SUBTILE_WORLD, THINK_RANGE};
use crate::map_particles::diablo::CLASSIC_HZ;

/// `AIUTIL_FindAiTarget` scan limit of a non-evil unit (SOURCE, AiUtil.cpp `arg.nMaxDistance = 35`).
pub const AWARE_RANGE: i32 = 35;
/// `AITHINK_Fn086_Hydra` fire distance (SOURCE, `nTargetDistance < 25`).
pub const FIRE_RANGE: i32 = THINK_RANGE as i32;

/// One monster as the AI sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cand {
    pub id: u64,
    /// Ground position (HD world, y = floor).
    pub pos: [f32; 3],
    /// monstats2 SizeX (subtiles).
    pub size_x: i32,
    pub live: bool,
}

/// Integer subtile of a world position (x -> x, z -> y).
pub fn cell(p: [f32; 3]) -> [i32; 2] {
    [(p[0] / SUBTILE_WORLD).floor() as i32, (p[2] / SUBTILE_WORLD).floor() as i32]
}

/// `AIUTIL_GetDistanceToCoordinatesWithSize(target, x, y, size)` (SOURCE, AiUtil.cpp:48).
pub fn ai_distance(target: [i32; 2], at: [i32; 2], size: i32) -> i32 {
    let x = ((target[0] - at[0]).abs() - size).abs();
    let y = ((target[1] - at[1]).abs() - size).abs();
    if x <= y { (x + 2 * y) / 2 } else { (y + 2 * x) / 2 }
}

/// `AIUTIL_FindAiTarget` -> `SelectHostileTarget` for a head at `head`: (index into `cands`, distance).
pub fn select_target(head: [f32; 3], cands: &[Cand]) -> Option<(usize, i32)> {
    let at = cell(head);
    let mut best: Option<(usize, i32)> = None;
    for (i, c) in cands.iter().enumerate() {
        if !c.live {
            continue;
        }
        let d = ai_distance(cell(c.pos), at, c.size_x);
        if d > AWARE_RANGE || best.is_some_and(|(_, b)| d >= b) {
            continue;
        }
        best = Some((i, d));
    }
    best
}

/// One head's think clock (accepted scheduler loop with Fn086 on a live target).
#[derive(Clone, Debug)]
pub struct Brain {
    pub next_tick: i32,
    pub end_tick: i32,
    pub rng: u64,
    pub attack_ticks: i32,
}

/// An attack decided at think `tick` on `cands[target]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Think {
    pub tick: i32,
    pub target: usize,
    pub distance: i32,
}

impl Brain {
    pub fn new(h: &Head, life_s: f32) -> Self {
        Self {
            next_tick: ((h.born + h.skill2) * CLASSIC_HZ).ceil() as i32,
            end_tick: ((h.born + life_s) * CLASSIC_HZ).floor() as i32,
            rng: h.seed,
            attack_ticks: (h.attack1 * CLASSIC_HZ - 1e-4).ceil() as i32,
        }
    }
    /// Every think due at or before game frame `frame` against the snapshot `cands`.
    pub fn run(&mut self, frame: i32, head: [f32; 3], cands: &[Cand]) -> Vec<Think> {
        let mut out = Vec::new();
        while self.next_tick <= frame && self.next_tick < self.end_tick {
            let tick = self.next_tick;
            let fire = match select_target(head, cands) {
                Some((i, d)) if d < FIRE_RANGE => {
                    self.rng = seed_step(self.rng);
                    ((self.rng as u32) % 100 < ATTACK_CHANCE).then_some((i, d))
                }
                _ => None,
            };
            match fire {
                Some((target, distance)) => {
                    out.push(Think { tick, target, distance });
                    self.next_tick += self.attack_ticks;
                }
                None => self.next_tick += IDLE_TICKS,
            }
        }
        out
    }
    pub fn done(&self) -> bool {
        self.next_tick >= self.end_tick
    }
}

/// What the live AI asks the host to do this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// attack1 starts at `at_s` (cast clock); the head turns to `yaw` (atan2(dx, dz)).
    Attack { head: usize, at_s: f32, yaw: f32, target: u64, distance: i32 },
    /// The muzzle flash of an attack, head age `age0`.
    Muzzle { head: usize, age0: f32 },
    /// A bolt from the head along the floor direction `dir`.
    Shot { head: usize, from: [f32; 3], dir: [f32; 3], target: u64 },
}

#[derive(Clone, Debug)]
enum Pend {
    Muzzle { head: usize, age0: f32 },
    Shot { head: usize, target: u64, aim: [f32; 3], yaw: f32 },
}

/// The live AI of one cast's heads.
#[derive(Clone, Debug)]
pub struct LiveAi {
    pub heads: Vec<Head>,
    pub brains: Vec<Brain>,
    /// attack1 release point (s) per head.
    pub release_s: Vec<f32>,
    /// attack1 SpawnVFX time (s) per head.
    pub muzzle_s: Vec<f32>,
    pub life_s: f32,
    /// The game server's hydra units decide the attacks
    /// ([`super::server`]); the brains do not think, [`LiveAi::server_attack`] queues each attack.
    pub server: bool,
    pending: Vec<(u32, Pend)>,
}

/// First game frame at or after cast-clock time `s`.
pub fn frame_at(s: f32) -> u32 {
    (s * CLASSIC_HZ - 1e-4).ceil().max(0.0) as u32
}

impl LiveAi {
    pub fn new(heads: Vec<Head>, release_s: Vec<f32>, muzzle_s: Vec<f32>, life_s: f32) -> Self {
        let brains = heads.iter().map(|h| Brain::new(h, life_s)).collect();
        Self { heads, brains, release_s, muzzle_s, life_s, server: false, pending: Vec::new() }
    }
    /// One server attack of head `head` (its unit's `0x4C` / `0x4D`) seen at cast frame
    /// `frame`. attack1 starts now, AUTHORED no earlier than the end of the head's spawn clip (born + skill2); the head
    /// turns to `aim` (None: keeps its birth yaw). The muzzle and the bolt follow at the species' times, as for a
    /// think. Nothing after the local life. Returns the Attack event.
    pub fn server_attack(&mut self, head: usize, frame: u32, aim: Option<[f32; 3]>) -> Option<Event> {
        let h = self.heads.get(head)?;
        let at_s = (frame as f32 / CLASSIC_HZ).max(h.born + h.skill2);
        if at_s >= h.born + self.life_s {
            return None;
        }
        let yaw = aim.map(|a| (a[0] - h.position[0]).atan2(a[2] - h.position[2])).unwrap_or(h.yaw);
        let aim = aim.unwrap_or([h.position[0] + yaw.sin(), h.position[1], h.position[2] + yaw.cos()]);
        let target = super::server::SERVER_TARGET;
        let m = at_s + self.muzzle_s[head];
        if m < h.born + self.life_s {
            self.pending.push((frame_at(m), Pend::Muzzle { head, age0: m - h.born }));
        }
        let release = at_s + self.release_s[head];
        if release < h.born + self.life_s {
            self.pending.push((frame_at(release), Pend::Shot { head, target, aim, yaw }));
        }
        Some(Event::Attack { head, at_s, yaw, target, distance: 0 })
    }
    /// No muzzle or bolt is pending.
    pub fn idle(&self) -> bool {
        self.pending.is_empty()
    }
    /// Game frame `frame`: thinks on the snapshot `cands`, then the muzzles and bolts due now. `pos_of(id)` =
    /// the live position of a unit (None once it died or left). Returns (events, done).
    pub fn step(&mut self, frame: u32, cands: &[Cand], pos_of: &dyn Fn(u64) -> Option<[f32; 3]>) -> (Vec<Event>, bool) {
        let mut out = Vec::new();
        for i in (0..self.heads.len()).filter(|_| !self.server) {
            let h = &self.heads[i];
            for t in self.brains[i].run(frame as i32, h.position, cands) {
                let c = &cands[t.target];
                let at_s = t.tick as f32 / CLASSIC_HZ;
                let yaw = (c.pos[0] - h.position[0]).atan2(c.pos[2] - h.position[2]);
                out.push(Event::Attack { head: i, at_s, yaw, target: c.id, distance: t.distance });
                // Nothing of an attack shows after the life (the head is in its death clip from there).
                let m = at_s + self.muzzle_s[i];
                if m < h.born + self.life_s {
                    self.pending.push((frame_at(m), Pend::Muzzle { head: i, age0: m - h.born }));
                }
                let release = at_s + self.release_s[i];
                if release < h.born + self.life_s {
                    self.pending.push((frame_at(release), Pend::Shot { head: i, target: c.id, aim: c.pos, yaw }));
                }
            }
        }
        self.pending.sort_by_key(|p| p.0);
        let due = self.pending.iter().take_while(|p| p.0 <= frame).count();
        for (_, p) in self.pending.drain(..due) {
            match p {
                Pend::Muzzle { head, age0 } => out.push(Event::Muzzle { head, age0 }),
                Pend::Shot { head, target, aim, yaw } => {
                    let from = self.heads[head].position;
                    let aim = pos_of(target).unwrap_or(aim);
                    let (dx, dz) = (aim[0] - from[0], aim[2] - from[2]);
                    let l = (dx * dx + dz * dz).sqrt();
                    let dir = if l > 1e-4 { [dx / l, 0.0, dz / l] } else { [yaw.sin(), 0.0, yaw.cos()] };
                    out.push(Event::Shot { head, from, dir, target });
                }
            }
        }
        // Server mode: the brains never run, the cast ends with the heads' lives.
        let done = self.pending.is_empty() && self.brains.iter().all(|b| if self.server { frame as i32 >= b.end_tick } else { b.done() });
        (out, done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(i: usize, x: f32, z: f32) -> Head {
        Head { species: i, position: [x, 0.0, z], born: 1.0 / 3.0, yaw: 0.0, seed: 1 + i as u64, skill2: 0.8, attack1: 0.6, attacks: Vec::new() }
    }
    fn ai(heads: Vec<Head>) -> LiveAi {
        let n = heads.len();
        LiveAi::new(heads, vec![0.4; n], vec![0.45; n], 10.0)
    }
    fn cow(id: u64, x: f32, z: f32) -> Cand {
        Cand { id, pos: [x, 0.0, z], size_x: 2, live: true }
    }
    /// Runs every game frame 1..=frames with fixed candidates; returns all events.
    fn run(a: &mut LiveAi, cands: &[Cand], frames: u32) -> Vec<Event> {
        let pos = |id: u64| cands.iter().find(|c| c.id == id && c.live).map(|c| c.pos);
        (1..=frames).flat_map(|f| a.step(f, cands, &pos).0).collect()
    }
    fn shots(ev: &[Event]) -> Vec<&Event> {
        ev.iter().filter(|e| matches!(e, Event::Shot { .. })).collect()
    }

    /// Server mode never thinks; a server attack queues the muzzle and the bolt at the species'
    /// times toward the aim, not before the spawn clip ends and not after the life; the cast ends with the lives.
    #[test]
    fn server_attacks_replace_the_brains() {
        let mut a = ai(vec![head(0, 2.0, 2.0), head(1, 4.0, 4.0)]);
        a.server = true;
        let cands = [cow(5, 4.0, 6.0)];
        assert!(run(&mut a, &cands, 60).is_empty(), "no thinks in server mode");
        // Attack at frame 60 (2.4 s) toward (2, 0, 12): +z.
        let Some(Event::Attack { at_s, yaw, target, .. }) = a.server_attack(0, 60, Some([2.0, 0.0, 12.0])) else { panic!() };
        assert!((at_s - 2.4).abs() < 1e-5 && yaw.abs() < 1e-5 && target == super::super::server::SERVER_TARGET);
        let ev: Vec<Event> = (60..=80).flat_map(|f| a.step(f, &cands, &|_| None).0).collect();
        assert!(ev.iter().any(|e| matches!(e, Event::Muzzle { head: 0, .. })), "{ev:?}");
        let Some(Event::Shot { dir, .. }) = shots(&ev).first().cloned().cloned() else { panic!("{ev:?}") };
        assert!((dir[2] - 1.0).abs() < 1e-5, "{dir:?}");
        // An attack before the spawn clip ends starts at born + skill2.
        let Some(Event::Attack { at_s, .. }) = a.server_attack(1, 1, None) else { panic!() };
        assert!((at_s - (1.0 / 3.0 + 0.8)).abs() < 1e-5, "{at_s}");
        // After the life: refused; the cast ends with the lives (born 1/3 + 10 s = frame 258.3).
        assert!(a.server_attack(0, 300, None).is_none());
        assert!(!a.step(200, &cands, &|_| None).1);
        assert!(a.step(260, &cands, &|_| None).1);
    }
    /// A cow (size `size`) at AI distance `d` from a head in cell (1, 1): cell (1 + d + size, 1 + size), so the
    /// x term is d and the y term 0 -> (0 + 2 d) / 2 = d.
    fn at_subtiles(d: i32, size: i32) -> [f32; 3] {
        [(1 + d + size) as f32 * SUBTILE_WORLD + 1.0, 0.0, (1 + size) as f32 * SUBTILE_WORLD + 1.0]
    }

    #[test]
    fn distance_is_the_d2_octagon_with_target_size() {
        assert_eq!(ai_distance([10, 0], [0, 0], 0), 10);
        assert_eq!(ai_distance([10, 10], [0, 0], 0), 15);
        assert_eq!(ai_distance([10, 4], [0, 0], 2), (2 + 2 * 8) / 2);
        assert_eq!(ai_distance([0, 0], [0, 0], 2), 3);
    }

    #[test]
    fn no_target_fires_nothing() {
        let mut a = ai(vec![head(0, 3.0, 3.0), head(1, 5.0, 3.0), head(2, 7.0, 3.0)]);
        let ev = run(&mut a, &[], 260);
        assert!(ev.is_empty(), "{ev:?}");
        // a cow beyond awareness (and a dead cow inside): nothing either.
        let mut a = ai(vec![head(0, 3.0, 3.0)]);
        let far = cow(1, 3.0 + 40.0 * 2.0, 3.0);
        let dead = Cand { live: false, ..cow(2, 9.0, 3.0) };
        assert!(run(&mut a, &[far, dead], 260).is_empty());
    }

    #[test]
    fn idles_between_fire_and_awareness_range() {
        // AI distance 30: a target (<= 35) but no attack (>= 25).
        let p = at_subtiles(30, 2);
        let c = cow(1, p[0], p[2]);
        assert_eq!(select_target([3.0, 0.0, 3.0], &[c.clone()]).map(|t| t.1), Some(30));
        let mut a = ai(vec![head(0, 3.0, 3.0)]);
        assert!(run(&mut a, &[c], 260).is_empty());
    }

    #[test]
    fn fires_at_a_target_beyond_bolt_reach_inside_fire_range() {
        // AI distance 24 (< 25 fires); the bolt reaches 22.5 subtiles = 45 HD (missiles.txt hydra Vel 16, Range 30).
        let p = at_subtiles(24, 2);
        let c = cow(7, p[0], p[2]);
        assert_eq!(select_target([3.0, 0.0, 3.0], &[c.clone()]).map(|t| t.1), Some(24));
        let mut a = ai(vec![head(0, 3.0, 3.0)]);
        let ev = run(&mut a, &[c], 260);
        let s = shots(&ev);
        assert!(!s.is_empty(), "{ev:?}");
        let bolt_reach = crate::map_particles::diablo::classic_subtiles_per_frame(16) * 30.0 * SUBTILE_WORLD;
        assert_eq!(bolt_reach, 45.0);
        assert!((p[0] - 3.0).hypot(p[2] - 3.0) > bolt_reach, "the cow stands beyond the bolt's reach");
        // the bolt unit lives its full Range and stops at 45 HD.
        let plan = bolt_plan();
        let u = shot_unit_for_test(&plan, [3.0, 0.0, 3.0], [1.0, 0.0, 0.0]);
        assert_eq!(u.life_s, 30.0 / CLASSIC_HZ);
        let end = u.motion.path(100.0).0;
        assert!((end[0] - 45.0).abs() < 1e-3, "{end:?}");
    }

    #[test]
    fn bolt_points_at_the_target() {
        let c = cow(3, 3.0 + 16.0, 3.0 + 12.0);
        let mut a = ai(vec![head(0, 3.0, 3.0)]);
        let ev = run(&mut a, &[c], 260);
        let Some(Event::Shot { dir, target, .. }) = shots(&ev).first().cloned().cloned() else { panic!("{ev:?}") };
        assert_eq!(target, 3);
        assert!((dir[0] - 0.8).abs() < 1e-5 && (dir[2] - 0.6).abs() < 1e-5, "{dir:?}");
        // the attack turned the head to the target.
        let yaw = ev.iter().find_map(|e| if let Event::Attack { yaw, .. } = e { Some(*yaw) } else { None }).unwrap();
        assert!((yaw - 16f32.atan2(12.0)).abs() < 1e-5);
        // a moving target: the bolt aims at its position at the release frame.
        let mut a = ai(vec![head(0, 3.0, 3.0)]);
        let cands = [cow(3, 3.0 + 16.0, 3.0)];
        let moved = |_: u64| Some([3.0, 0.0, 3.0 + 20.0]);
        let ev: Vec<Event> = (1..=260).flat_map(|f| a.step(f, &cands, &moved).0).collect();
        let Some(Event::Shot { dir, .. }) = shots(&ev).first().cloned().cloned() else { panic!() };
        assert!(dir[0].abs() < 1e-5 && (dir[2] - 1.0).abs() < 1e-5, "{dir:?}");
    }

    #[test]
    fn nearest_of_several_and_dead_ignored() {
        let h = [3.0, 0.0, 3.0];
        let near = cow(5, 3.0 + 12.0, 3.0);
        let far = cow(6, 3.0 + 30.0, 3.0);
        let dead = Cand { live: false, ..cow(4, 3.0 + 6.0, 3.0) };
        assert_eq!(select_target(h, &[far.clone(), dead.clone(), near.clone()]).map(|t| t.0), Some(2));
        let mut a = ai(vec![head(0, 3.0, 3.0)]);
        let ev = run(&mut a, &[far, dead, near], 260);
        assert!(!shots(&ev).is_empty());
        assert!(shots(&ev).iter().all(|e| matches!(e, Event::Shot { target: 5, .. })), "{ev:?}");
        // equal distance: the first scanned stays (strictly nearer replaces).
        let a1 = cow(8, 3.0 + 12.0, 3.0);
        let a2 = cow(9, 3.0, 3.0 + 12.0);
        assert_eq!(select_target(h, &[a1, a2]).map(|t| t.0), Some(0));
    }

    #[test]
    fn schedule_matches_the_fixture_loop_when_a_target_stays_in_range() {
        // With a target always in range the live AI makes the accepted scheduler's attacks.
        let target = [3.0 + 13.0, 0.0, 3.0];
        let mut fixed = vec![head(0, 3.0, 3.0)];
        let rules = super::super::Rules { grid: SUBTILE_WORLD, speed: 37.5, range_s: 1.2, life_s: 10.0, release_s: 0.4 };
        let _ = super::super::schedule(&mut fixed, Some(target), &rules);
        let mut a = ai(vec![head(0, 3.0, 3.0)]);
        let ev = run(&mut a, &[Cand { id: 1, pos: target, size_x: 0, live: true }], 260);
        let live: Vec<f32> = ev.iter().filter_map(|e| if let Event::Attack { at_s, .. } = e { Some(*at_s) } else { None }).collect();
        assert_eq!(live, fixed[0].attacks);
        assert!(a.step(261, &[], &|_| None).1, "done after the life");
    }

    #[test]
    fn nothing_after_the_life() {
        // A target always in fire range: attacks, muzzles and bolts all start before born + life, the AI is done
        // by the first game frame after the life (D2MOO Fn086: death once the AI param passes the game frame).
        let mut a = ai(vec![head(0, 3.0, 3.0), head(1, 5.0, 5.0), head(2, 7.0, 3.0)]);
        let target = [3.0 + 13.0, 0.0, 3.0];
        let cands = [Cand { id: 1, pos: target, size_x: 0, live: true }];
        let end = (1.0 / 3.0 + 10.0) * CLASSIC_HZ;
        let mut done_at = None;
        let mut count = 0;
        for f in 1..=400u32 {
            let (ev, done) = a.step(f, &cands, &|_| Some(target));
            for e in &ev {
                count += 1;
                match e {
                    Event::Attack { at_s, .. } => assert!(*at_s * CLASSIC_HZ < end, "attack at {at_s}"),
                    _ => assert!((f as f32) < end, "{e:?} at frame {f}"),
                }
            }
            if done && done_at.is_none() {
                done_at = Some(f);
            }
        }
        assert!(count > 20, "the heads fire while they live");
        assert!(done_at.is_some_and(|f| f as f32 <= end.floor() + 1.0), "done at {done_at:?}, life ends at frame {end}");
    }

    fn bolt_plan() -> crate::map_particles::cast::MissilePlan {
        let mut p = super::super::program_plan("hydra", "data/hd/vfx/particles/missiles/hydra_bolt.particles", [0.0; 3], 30.0, None);
        p.vel = 16;
        p.subtiles_per_frame = crate::map_particles::diablo::classic_subtiles_per_frame(16);
        p.speed_world_per_s = p.subtiles_per_frame * SUBTILE_WORLD * CLASSIC_HZ;
        p
    }
    fn shot_unit_for_test(plan: &crate::map_particles::cast::MissilePlan, from: [f32; 3], dir: [f32; 3]) -> crate::map_particles::castapi::EffectUnit {
        super::super::shot_unit(plan, from, dir, [0.0; 3], 0.0)
    }
}
