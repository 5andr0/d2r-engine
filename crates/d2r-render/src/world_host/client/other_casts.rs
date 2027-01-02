//! The cast effects of other players' casts (0x4C on a unit, 0x4D at a point) on their drawn units.
//!
//! - A cast pose (`OtherPlayerPose::Cast`, clientmove) with a new `serial` starts the skill's effect once, as soon
//!   as the drawn unit plays that serial's clip (`Others::cast_anchor`: the same serial, skill and clip).
//! - The effect goes through `cast::attach_other` from the unit's actor, its model-to-world transform and the
//!   pose clip (`Caster::other`): the caster overlay now, the missiles at the pose clip's release time.
//! - Origin: the unit's drawn ground point. Target: the pose's target point (0x4D: the packet point; 0x4C: the target
//!   unit's drawn point), its height from the floor map.
//! - The server owns the other player's hits and damage: the drawn missiles are presentation only.
//! - A cast whose clip does not play within [`WAIT_S`] (look still loading, no clip of the skill) is withheld with
//!   one line. A cast without a target point (0x4C on a unit that is not drawn) is withheld with one line.
//! - Off switch: `D2R_OTHER_CASTS=0`.
//!
//! The local hero of every class without the Avatars avatar (equip draws it through the other player path)
//! uses the same entry ([`OtherCasts::local`], NET.client-local-hero-class-fx for barb / assassin):
//! a sent cast starts its skill clip on the drawn unit (`Others::action`), then the caster overlay now and the
//! missiles, rings and plans of `cast` (`STATE.plans` by skill id) at the clip's release time. The server still
//! owns hits and damage. Off switch: `D2R_LOCAL_CASTS=0` (the clip only, as before).

use crate::map_avatar::{AvatarId, PendingCast};
use crate::map_particles::cast::{attach_other, player_caster::{PeerCastFrame, RootPublisher, release_due_other_with_peers}, Caster};
use crate::world_frame::{OtherPlayer, OtherPlayerPose};
use std::collections::BTreeMap;

/// Whether other players' casts draw their effects (`D2R_OTHER_CASTS=0` turns them off).
pub fn on() -> bool {
    std::env::var("D2R_OTHER_CASTS").map_or(true, |v| v != "0")
}

/// Whether the local hero drawn by the other player path presents its casts' effects (`D2R_LOCAL_CASTS=0` off).
pub fn local_on() -> bool {
    std::env::var("D2R_LOCAL_CASTS").map_or(true, |v| v.trim() != "0")
}

/// How long a new cast waits for its unit's pose clip before its effect is withheld (s, AUTHORED).
pub const WAIT_S: f32 = 2.0;

/// The serials handled per drawn unit.
#[derive(Default)]
pub struct OtherCasts {
    roots: RootPublisher,
    // Own the wait before a clip exists. Preserve the last handled serial across gaps.
    shot_serials: BTreeMap<u32, (u32, Option<u32>)>,
    /// Unit id -> the last serial whose effect started or was withheld.
    done: BTreeMap<u32, u32>,
    /// Unit id -> (serial, seconds waited, drawn clip blocked by missing aim).
    waiting: BTreeMap<u32, (u32, f32, bool)>,
    /// The local hero's unit id while its effects run (its root follows like an other player's).
    local: Option<u32>,
    pub(super) strikes: super::warlock::strikes::Tracks,
}

/// What to do with one unit's pose this frame.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Nothing new (no cast pose, or its serial is handled).
    Idle,
    /// The serial waits for its clip.
    Wait,
    /// The serial waited too long: withhold it.
    Withhold,
    /// Start its effect now.
    Start,
}

// Missing clips may only wait or time out. A real clip still has to qualify for release.
fn track_amazon_shot(skill: u32, clip: Option<&str>) -> bool {
    match clip {
        None => Caster::cold_arrow(skill) || matches!(skill, 15 | 20 | 25 | 35),
        Some(name) => Caster::amazon_shot(skill, name),
    }
}

#[test]
fn cold_arrow_admission_does_not_replay_a_lost_peer_action() {
    let mut host = OtherCasts::default();
    assert_eq!(host.shot_step(52, 1, 11, false, 0.04), Step::Wait);
    assert_eq!(host.shot_step(52, 1, 11, true, 0.04), Step::Start);
    host.done.clear();
    host.waiting.clear();
    assert_eq!(host.shot_step(52, 1, 11, true, 0.04), Step::Idle);
    assert_eq!(host.shot_step(52, 1, 12, true, 0.04), Step::Start);
    assert_eq!(host.shot_step(52, 1, 11, true, 0.04), Step::Idle);
    assert_eq!(host.shot_step(52, 2, 12, true, 0.04), Step::Start);
    assert_eq!(host.shot_step(53, 1, 12, true, 0.04), Step::Start);
}

#[test]
fn late_throw_after_reassignment_cannot_reopen_an_expired_serial() {
    for skill in [15, 20, 25, 35] {
        assert!(track_amazon_shot(skill, None));
        assert!(track_amazon_shot(skill, Some("1ht_throw")));
        assert!(!track_amazon_shot(skill, Some("1ht_attack1")));
        for previous in [false, true] {
            let mut host = OtherCasts::default();
            if previous {
                assert_eq!(host.shot_step(52, 1, 1, true, 0.), Step::Start);
            }
            // No clip yet. The assignment owns the wait from the first sample.
            assert_eq!(host.shot_step(52, 2, 2, false, WAIT_S), Step::Wait);
            assert_eq!(host.shot_step(52, 2, 2, false, WAIT_S), Step::Withhold);
            assert_eq!(host.shot_step(52, 2, 2, true, 0.), Step::Idle);
            host.done.clear(); // The peer can disappear before its actor returns.
            assert_eq!(host.shot_step(52, 2, 2, true, 0.), Step::Idle);
            assert_eq!(host.shot_step(52, 2, 3, true, 0.), Step::Start);
            assert_eq!(host.shot_step(52, 2, 3, true, 0.), Step::Idle);
            assert_eq!(host.shot_step(52, 3, 3, true, 0.), Step::Start);
        }
    }
    let mut host = OtherCasts::default();
    assert_eq!(host.shot_step(52, 1, 1, false, WAIT_S), Step::Wait);
    assert_eq!(host.shot_step(52, 2, 1, false, WAIT_S), Step::Wait);
    assert_eq!(host.shot_step(52, 2, 1, true, 0.), Step::Start);
}

// A cached action can still have an anchor while its floor is unavailable.
// Do not consume a late strike target against the last drawn assignment.
fn human_cast_anchor(
    others: &crate::world_host::others::Others, player: &OtherPlayer, skill: u32, serial: Option<u32>,
) -> Option<crate::world_host::others::OtherCastAnchor> {
    let serial = serial?;
    if (player.class == 7 || skill == crate::classfx::warlock_blades::MIRRORED_BLADES)
        && crate::classfx::warlock_peer_needs_aim(skill)
        && (player.generation == 0 || player.corpse_of.is_some()
            || others.unit_overlay_pose(player.id, player.generation).is_none())
    {
        return None;
    }
    others.cast_anchor(player.id).filter(|a| {
        a.cast.as_ref().is_some_and(|c| c.serial == serial && c.skill == skill)
    })
}

#[test]
#[ignore = "installed GameFiles and full Warlock action clips, CPU only"]
fn installed_adjacent_peer_aim_requires_a_drawn_assignment() {
    use crate::locomotion::{HeroMotion, Locomotion};
    use crate::world_host::others::Others;
    use std::time::{Duration, Instant};

    let _game = d2r_assets::gamefiles::require();
    let mut actors = Others::new(std::path::PathBuf::new());
    let mut player = OtherPlayer {
        id: 9,
        generation: 3,
        class: 7,
        ground_hd: [20., 24.],
        corpse_of: None,
        pose: OtherPlayerPose::Loco(HeroMotion {
            mode: Locomotion::Neutral,
            rate: 1.,
        }),
        worn: vec![("dgr".into(), "rarm".into())],
    };
    actors.prewarm(player.class, &player.worn);
    let start = Instant::now();
    while !actors.actions_settled() {
        assert!(start.elapsed() < Duration::from_secs(600), "look not ready");
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut failures = Vec::new();
    for skill in [388, 390, 395, 399, 402] {
        player.id = skill;
        player.pose = OtherPlayerPose::Loco(HeroMotion {
            mode: Locomotion::Neutral,
            rate: 1.,
        });
        actors.sample(std::slice::from_ref(&player), &|_, _| Some(3.), 0.);
        let mut host = OtherCasts::default();
        let mut sample = |actors: &mut Others,
                          p: &mut OtherPlayer,
                          serial,
                          floor: Option<f32>,
                          target_hd,
                          dt| {
            p.pose = OtherPlayerPose::Cast {
                skill,
                serial,
                level: Some(15),
                target_hd,
                rates: None,
                stand: HeroMotion {
                    mode: Locomotion::Neutral,
                    rate: 1.,
                },
            };
            actors.sample(std::slice::from_ref(p), &|_, _| floor, dt);
            let drawn = human_cast_anchor(actors, p, skill, Some(serial)).is_some();
            let ready = peer_cast_ready(skill, target_hd, drawn);
            host.peer_step(p.id, Some(serial), ready, drawn, dt)
        };
        let point = Some([28., 24.]);
        let floor = Some(3.);
        assert_eq!(
            sample(&mut actors, &mut player, 1, floor, None, 0.01),
            (Step::Wait, false)
        );

        let before = actors.cast_anchor(player.id).unwrap().cast.unwrap();
        assert_eq!((before.skill, before.clip.as_str()), (skill, "1ht_cast"));
        let gap = sample(&mut actors, &mut player, 1, None, point, 0.01);
        assert!(
            actors
                .unit_overlay_pose(player.id, player.generation)
                .is_none()
        );
        assert_eq!(actors.cast_anchor(player.id).unwrap().cast, Some(before));
        let returned = sample(&mut actors, &mut player, 1, floor, point, 0.01);
        let repeated = sample(&mut actors, &mut player, 1, floor, point, 0.01);
        if gap != (Step::Wait, false)
            || returned != (Step::Start, true)
            || repeated != (Step::Idle, false)
        {
            failures.push((skill, gap, returned, repeated));
        }
    }
    assert!(
        failures.is_empty(),
        "gap, returned and replay effects by skill: {failures:?}"
    );
}

#[test]
#[ignore = "installed GameFiles and full Warlock action clips, CPU only"]
fn installed_mirrored_peer_aim_requires_a_drawn_assignment() {
    use crate::classfx::warlock_blades::MIRRORED_BLADES;
    use crate::locomotion::{HeroMotion, Locomotion};
    use crate::world_host::others::Others;
    use std::time::{Duration, Instant};

    let _game = d2r_assets::gamefiles::require();
    let mut actors = Others::new(std::path::PathBuf::new());
    let mut player = OtherPlayer {
        id: 9, generation: 3, class: 7, ground_hd: [20., 24.], corpse_of: None,
        pose: OtherPlayerPose::Loco(HeroMotion { mode: Locomotion::Neutral, rate: 1. }),
        worn: vec![("sbw".into(), "rarm".into())],
    };
    actors.prewarm(player.class, &player.worn);
    let start = Instant::now();
    while !actors.actions_settled() {
        assert!(start.elapsed() < Duration::from_secs(600), "look not ready");
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut host = OtherCasts::default();
    let mut sample = |actors: &mut Others, p: &mut OtherPlayer, serial, floor: Option<f32>, target_hd, dt| {
        p.pose = OtherPlayerPose::Cast {
            skill: MIRRORED_BLADES, serial, level: Some(15), target_hd, rates: None,
            stand: HeroMotion { mode: Locomotion::Neutral, rate: 1. },
        };
        actors.sample(std::slice::from_ref(p), &|_, _| floor, dt);
        let drawn = human_cast_anchor(actors, p, MIRRORED_BLADES, Some(serial)).is_some();
        let ready = peer_cast_ready(MIRRORED_BLADES, target_hd, drawn);
        host.peer_step(p.id, Some(serial), ready, drawn, dt)
    };
    let point = Some([28., 24.]);
    let floor = Some(3.);
    assert_eq!(sample(&mut actors, &mut player, 1, floor, None, 0.01), (Step::Wait, false));
    let before = actors.cast_anchor(player.id).unwrap().cast.unwrap();
    assert_eq!((before.serial, before.clip.as_str()), (1, "bow_skill3_A1"));
    assert!(human_cast_anchor(&actors, &player, MIRRORED_BLADES, Some(2)).is_none());
    assert_eq!(sample(&mut actors, &mut player, 1, None, point, 0.01), (Step::Wait, false));
    assert_eq!(actors.cast_anchor(player.id).unwrap().cast, Some(before));
    assert_eq!(sample(&mut actors, &mut player, 1, floor, point, 0.01), (Step::Start, true));
    assert_eq!(sample(&mut actors, &mut player, 1, floor, point, 0.01), (Step::Idle, false));
    player.generation += 1;
    assert!(human_cast_anchor(&actors, &player, MIRRORED_BLADES, Some(1)).is_none());

    // A valid floor and assignment cannot revive an expired action.
    assert_eq!(sample(&mut actors, &mut player, 2, floor, None, 0.01), (Step::Wait, false));
    let duration = actors.cast_anchor(player.id).unwrap().cast.unwrap().duration;
    assert!(duration > 0. && duration < WAIT_S - 0.02);
    assert_eq!(sample(&mut actors, &mut player, 2, floor, point, duration), (Step::Wait, false));
    assert!(actors.unit_overlay_pose(player.id, player.generation).is_some());
    assert!(actors.cast_anchor(player.id).unwrap().cast.is_none());
    assert_eq!(sample(&mut actors, &mut player, 2, floor, point, WAIT_S), (Step::Withhold, false));
    assert_eq!(sample(&mut actors, &mut player, 3, floor, point, 0.01), (Step::Start, false));
}

// An unresolved unit target can acquire its point while the clip is playing.
// Ground effects must not inherit the caster's position while that point is missing.
fn peer_cast_ready(skill: u32, target_hd: Option<[f32; 2]>, playing: bool) -> bool {
    playing && (target_hd.is_some() || !crate::classfx::warlock_peer_needs_aim(skill))
}

impl OtherCasts {
    /// Invalidate outstanding motion targets on a world change within this host.
    pub(super) fn reset_tracked_roots(&mut self) {
        self.roots = RootPublisher::default();
        self.shot_serials.clear();
    }

    fn shot_step(&mut self, id: u32, generation: u32, serial: u32, ready: bool, dt: f32) -> Step {
        if let Some(&(owner, previous)) = self.shot_serials.get(&id) {
            if owner == generation && previous.is_some_and(|last| serial <= last) {
                return Step::Idle;
            }
            if owner != generation {
                self.done.remove(&id);
                self.waiting.remove(&id);
                self.shot_serials.remove(&id);
            }
        }
        self.shot_serials.entry(id).or_insert((generation, None));
        let step = self.step(id, Some(serial), ready, dt);
        if matches!(step, Step::Start | Step::Withhold) {
            self.shot_serials.insert(id, (generation, Some(serial)));
        }
        step
    }

    fn peer_step(&mut self, id: u32, serial: Option<u32>, ready: bool, drawn: bool, dt: f32) -> (Step, bool) {
        let waited = ready && self.waiting.get(&id).is_some_and(|&(s, _, held)| Some(s) == serial && held);
        let step = self.step(id, serial, ready, dt);
        if step == Step::Wait && drawn && let Some(w) = self.waiting.get_mut(&id) {
            w.2 = true;
        }
        (step, waited)
    }

    /// The rule for unit `id` with cast `serial` (None: no cast pose) whose clip plays now (`playing`).
    pub fn step(&mut self, id: u32, serial: Option<u32>, playing: bool, dt: f32) -> Step {
        let Some(serial) = serial else {
            self.waiting.remove(&id);
            return Step::Idle;
        };
        if self.done.get(&id) == Some(&serial) {
            return Step::Idle;
        }
        if playing {
            self.done.insert(id, serial);
            self.waiting.remove(&id);
            return Step::Start;
        }
        let w = self.waiting.entry(id).or_insert((serial, 0., false));
        if w.0 != serial {
            *w = (serial, 0., false);
        }
        w.1 += dt;
        if w.1 > WAIT_S {
            self.done.insert(id, serial);
            self.waiting.remove(&id);
            return Step::Withhold;
        }
        Step::Wait
    }

    /// This frame's other players (plan HD, after `Scene::sample_others`).
    pub fn frame(&mut self, scene: &mut crate::world_host::scene::Scene, players: &[OtherPlayer], floor: &dyn Fn(f32, f32) -> Option<f32>, dt: f32) {
        self.frame_with_warlock(scene, players, floor, dt, None);
    }

    pub(super) fn frame_with_warlock(
        &mut self, scene: &mut crate::world_host::scene::Scene, players: &[OtherPlayer],
        floor: &dyn Fn(f32, f32) -> Option<f32>, dt: f32, warlock_local: Option<u32>,
    ) {
        use crate::map_particles::castapi::druid_state as ds;
        let remote_on = on();
        // Confirmed local events can arrive without a sent cast or any remote casters.
        let warlock_local = warlock_local.filter(|_| local_on());
        if !remote_on && !ds::connected() && warlock_local.is_none() {
            self.roots.publish(std::iter::empty());
            return;
        }
        self.done.retain(|id, _| players.iter().any(|p| p.id == *id));
        self.waiting.retain(|id, _| players.iter().any(|p| p.id == *id));
        crate::classfx::double_throw::retain_other_worn(|id| players.iter().any(|p| p.id == id));
        let root = scene.args.root.clone();
        let cows = scene.cows.as_ref();
        let cows_clip_s = |monstats: &str, clip: &str| {
            cows.and_then(|c| c.clip_seconds(monstats, clip))
        };
        let Some(others) = scene.others.as_mut() else {
            self.roots.publish(std::iter::empty());
            return;
        };
        let streamer = &mut scene.p_streamer;
        // The drawn units' roots and transforms of this frame: their caster overlays and tickers follow them (the local
        // hero and shape-shifted players too).
        let local = self.local.filter(|id| others.actor(*id).is_some() || crate::shapeshift::is_shaped(*id));
        let local_ids = [local, warlock_local, ds::local().filter(|_| ds::connected())];
        // Connected local actors have generation zero. The peer rows still include
        // players whose human look was replaced with a shape for this frame.
        let assigned = players.iter().map(|p| (p.id, p.generation))
            .chain(local_ids.into_iter().flatten().map(|id| (id, 0)));
        let shaped = crate::shapeshift::shaped_roots().into_iter().map(|(id, at, world)| {
            let generation = players.iter().find(|p| p.id == id).map(|p| p.generation)
                .or_else(|| local_ids.contains(&Some(id)).then_some(0));
            (id, generation, at, world)
        });
        self.roots.publish(assigned.filter_map(|(id, generation)| human_root(others, id, generation)).chain(shaped));
        // The feed can lead the actor snapshot by a frame. Wait for the matching
        // assignment and its drawn root, including a shaped or stationary player.
        for (id, skill, generation) in ds::owners() {
            let current = match generation {
                Some(g) => remote_on && players.iter().any(|p| p.id == id && p.generation == g && p.corpse_of.is_none()
                    && !matches!(p.pose, OtherPlayerPose::Dead | OtherPlayerPose::Death)),
                None => local_on() && ds::local() == Some(id),
            };
            if current {
                crate::map_particles::cast::bind_druid_in_scene(streamer, id, skill);
            } else {
                let _ = crate::map_particles::cast::end_druid(streamer, id, skill);
            }
        }
        if !remote_on {
            return;
        }
        for p in players {
            let (skill, serial, target_hd, level) = match p.pose {
                OtherPlayerPose::Cast { skill, serial, target_hd, level, .. } => (skill, Some(serial), target_hd, level),
                _ => (0, None, None, None),
            };
            // Use this assignment's own serial. A later cast may already be queued on the feed.
            let mirrored = level.filter(|_| skill == crate::classfx::warlock_blades::MIRRORED_BLADES
                && p.generation != 0 && p.corpse_of.is_none());
            let is_ring = crate::classfx::war_cry_presentation::local_ring_skill(skill);
            let is_landing = crate::classfx::war_cry_presentation::landing_ring_skill(skill);
            let confirmed_state = crate::classfx::barbarian_warcries::confirmed_cast(skill);
            let serial = serial.filter(|_| {
                (is_ring || is_landing || !confirmed_state)
                    && !crate::classfx::barbarian_warcries::other_state_cast(skill) // State 174 draws it
                    && skill != crate::map_particles::castapi::druid::CYCLONE_ARMOR // State 151 HOLDS draws Cyclone Armor
            });
            let anchor = human_cast_anchor(others, p, skill, serial);
            let play = anchor.as_ref().and_then(|a| a.cast.clone());
            let shaped = if play.is_none() && serial.is_some() && crate::shapeshift::is_shaped(p.id) {
                crate::shapeshift::other_shaped_cast_anchor(p.id, skill, target_hd, &cows_clip_s, floor)
            } else {
                None
            };
            let serial_n = serial.unwrap_or(0);
            // A shaped actor has no serial-bound action clock. Preserve its
            // original admission and never transfer a waiting human Bolt to it.
            let shaped_bolt = skill == crate::classfx::MIASMA_BOLT && shaped.is_some();
            let ready = shaped_bolt || peer_cast_ready(skill, target_hd, play.is_some() || shaped.is_some());
            let shot = p.class == 0 && p.generation != 0 && shaped.is_none() && serial.is_some()
                && track_amazon_shot(skill, play.as_ref().map(|a| a.clip.as_str()));
            if shot && p.corpse_of.is_some() {
                continue;
            }
            let (step, waited) = if shot {
                let drawn = play.is_some() && others.unit_overlay_pose(p.id, p.generation).is_some();
                (self.shot_step(p.id, p.generation, serial_n, drawn, dt), false)
            } else {
                self.peer_step(p.id, serial, ready, play.is_some(), dt)
            };
            match step {
                Step::Idle | Step::Wait => continue,
                Step::Withhold => {
                    others.expire_staged_throw(p);
                    println!("world other player {} cast serial {serial_n}: skill {skill} effect WITHHELD (clip or required aim unavailable within {WAIT_S} s)", p.id);
                    continue;
                }
                Step::Start => {}
            }
            if shaped_bolt && waited {
                continue;
            }
            if let Some((clip, origin, facing, clip_s)) = shaped {
                let t = target_hd.unwrap_or([origin[0], origin[2]]);
                let target = crate::unit_ray::feet(t, floor(t[0], t[1]).unwrap_or(origin[1]));
                let (s, c_cos) = facing.sin_cos();
                let world = [
                    -s, 0.0, c_cos, 0.0,
                    0.0, 1.0, 0.0, 0.0,
                    c_cos, 0.0, s, 0.0,
                    origin[0], origin[1], origin[2], 1.0,
                ];
                let c = PendingCast { avatar: AvatarId::Sorceress, skill, origin, target, release_delay_s: 0. };
                println!("world other shaped player {} cast serial {serial_n}: skill {skill} effect from {origin:?} to {target:?} (clip {clip} {clip_s:.3} s)", p.id);
                attach_other(streamer, &root, &Caster::shaped(p.id, world, &clip, clip_s, facing, skill).with_mirrored_level(mirrored), &c);
                continue;
            }
            let (Some(a), Some(play)) = (anchor, play) else { continue };
            // Self-targeted / untargeted AoE & buff casts (e.g. Nova, Holy Shield, Warcries, Hurricane,
            // Cloak of Shadows, Poison Nova) default target to the remote caster's own feet instead of withholding.
            let t = target_hd.unwrap_or([a.at[0], a.at[2]]);
            let fire_ball = skill == crate::classfx::fire_ball::ID && crate::classfx::fire_ball::on();
            let target = if (fire_ball || shot) && target_hd.is_none() {
                // Already projected. Only the opening uses this placeholder.
                a.at
            } else {
                crate::unit_ray::feet(t, floor(t[0], t[1]).unwrap_or(a.at[1]))
            };
            if is_ring {
                let queued = crate::classfx::war_cry_presentation::release_other(skill, u64::from(serial_n), a.at);
                println!("world other player {} cast serial {serial_n}: warcry ring skill {skill} at {:?} (queued={queued})", p.id, a.at);
                // Shout / BO / BC recipient overlays stay owned by `warcry_recipients`; Howl / Battle Cry / War Cry
                // keep the ring release (and War Cry 154 also attaches its caster shockwave overlay below).
                if skill != 154 {
                    continue;
                }
            } else if is_landing {
                let queued = crate::classfx::war_cry_presentation::release_other(skill, u64::from(serial_n), target);
                println!("world other player {} cast serial {serial_n}: leap landing ring skill {skill} at {:?} (queued={queued})", p.id, target);
            }
            if confirmed_state {
                continue;
            }
            let Some(actor) = others.actor(p.id) else { continue };
            self.strikes.remote(p, skill, serial_n, actor.action_stamp());
            // `avatar` only selects Diablo's own rules in cast; another player is never Diablo.
            let c = PendingCast { avatar: AvatarId::Sorceress, skill, origin: a.at, target, release_delay_s: 0. };
            println!("world other player {} cast serial {serial_n}: skill {skill} effect from {:?} to {:?} (pose clip {} at {:.3} of {:.3} s; the release follows the drawn clip time)", p.id, a.at, target, play.clip, play.t, play.duration);
            crate::classfx::double_throw::set_other_worn(p.id, &p.worn);
            let caster = Caster::other(p.id, actor, a.world, &play.clip, skill).with_mirrored_level(mirrored);
            let caster = if waited { caster.joined_after_aim(play.t) } else { caster.joined_at(play.t) };
            let caster = if shot {
                caster.with_peer_aim(skill, p.generation, serial_n, target_hd.map(|_| target))
            } else if fire_ball {
                caster.with_peer_fire_ball(p.generation, serial_n, target_hd.map(|_| target))
            } else {
                caster
            };
            attach_other(streamer, &root, &caster, &c);
        }
        self.local = local;
        let others = &*others;
        // Due releases build their missiles from the unit root of this tick (while the unit still plays the clip).
        release_due_other_with_peers(streamer, &root, |id, needs_peer| {
            let actor = others.actor(id)?;
            let a = others.cast_anchor(id)?;
            let frame = if needs_peer {
                let peer = players.iter().find(|p| p.id == id)?;
                others.unit_overlay_pose(id, peer.generation)?;
                let play = a.cast.as_ref()?;
                Some(PeerCastFrame { peer, skill: play.skill, serial: play.serial })
            } else {
                None
            };
            Some(((actor, a.world, actor.action().map(str::to_string), a.cast.map(|k| k.t)), frame))
        }, |t| {
            floor(t[0], t[1]).map(|y| crate::unit_ray::feet(t, y))
        });
    }
    /// A sent cast of the local hero `id` drawn by the other player path, right after `Others::action`
    /// started its clip: the caster overlay now, the missiles at the clip's release time (wall clock from the clip
    /// start; the release closure of [`Self::frame`] serves it like an other player's). `target_xz` is plan HD, `y` its
    /// floor height (None: the hero's height). One line; None when off or the unit is not drawn.
    pub fn local(
        &mut self,
        scene: &mut crate::world_host::scene::Scene,
        id: u32,
        skill: u32,
        target_xz: [f32; 2],
        y: Option<f32>,
        release_delay_s: f32,
    ) -> Option<String> {
        if !local_on() || crate::classfx::barbarian_warcries::confirmed_cast(skill)
            || skill == crate::map_particles::castapi::druid::CYCLONE_ARMOR
        {
            return None;
        }
        // Howl and Battle Cry draw their client ring through the local warcry release instead.
        if crate::classfx::war_cry_presentation::local_ring_skill(skill) && skill != 154 {
            return None;
        }
        let root = scene.args.root.clone();
        let others = scene.others.as_ref()?;
        let a = others.cast_anchor(id)?;
        let actor = others.actor(id)?;
        let clip = actor.action()?.to_string();
        self.strikes.local(id, skill, actor.action_stamp());
        let t = actor.action_time().unwrap_or(0.);
        let target = crate::unit_ray::feet(target_xz, y.unwrap_or(a.at[1]));
        let c = PendingCast { avatar: AvatarId::Sorceress, skill, origin: a.at, target, release_delay_s };
        crate::classfx::double_throw::set_local(id); // The local hero's own thrown weapons and their TravelSound
        attach_other(&mut scene.p_streamer, &root, &Caster::other(id, actor, a.world, &clip, skill).local_player().joined_at(t), &c);
        self.local = Some(id);
        Some(format!("local hero {id}: skill {skill} effect from {:?} to {:?} (clip {clip} at {t:.3} s)", a.at, target))
    }

    /// A sent cast of the local hero `id` while drawn in a shape-shifted form (`shapeshift`, `Cows`):
    /// attaches `cast` effects (Shock Wave 243, Armageddon 249, Hurricane 250, Werewolf/Werebear undo 223/228, ...)
    /// using the shaped unit's position, facing, and monster clip duration.
    #[allow(clippy::too_many_arguments)]
    pub fn local_shaped(
        &mut self,
        scene: &mut crate::world_host::scene::Scene,
        id: u32,
        skill: u32,
        origin: [f32; 3],
        facing: f32,
        clip: &str,
        clip_s: f32,
        target_xz: [f32; 2],
        y: Option<f32>,
    ) -> Option<String> {
        if !local_on() || crate::classfx::barbarian_warcries::confirmed_cast(skill)
            || skill == crate::map_particles::castapi::druid::CYCLONE_ARMOR
        {
            return None;
        }
        let root = scene.args.root.clone();
        let target = crate::unit_ray::feet(target_xz, y.unwrap_or(origin[1]));
        let (s, c_cos) = facing.sin_cos();
        let world = [
            -s, 0.0, c_cos, 0.0,
            0.0, 1.0, 0.0, 0.0,
            c_cos, 0.0, s, 0.0,
            origin[0], origin[1], origin[2], 1.0,
        ];
        let c = PendingCast { avatar: AvatarId::Sorceress, skill, origin, target, release_delay_s: 0. };
        attach_other(&mut scene.p_streamer, &root, &Caster::shaped(id, world, clip, clip_s, facing, skill).local_player(), &c);
        self.local = Some(id);
        Some(format!("local shaped hero {id}: skill {skill} effect from {origin:?} to {target:?} (clip {clip} {clip_s:.3} s)"))
    }

    /// An item-effect cast of `owner`: attaches the skill's effect from `origin` to `target` without a cast clip.
    pub fn item_cast(
        &mut self,
        scene: &mut crate::world_host::scene::Scene,
        owner: crate::world_frame::unit_overlay::StagedOverlayOwner,
        skill: u32,
        level: u32,
        origin: [f32; 3],
        target: [f32; 3],
    ) -> Result<(), String> {
        let root = scene.args.root.clone();
        let dx = target[0] - origin[0];
        let dz = target[2] - origin[2];
        let facing = if dx * dx + dz * dz > 1e-6 { dx.atan2(dz) } else { 0.0 };
        let (s, c_cos) = facing.sin_cos();
        let world = [
            -s, 0.0, c_cos, 0.0,
            0.0, 1.0, 0.0, 0.0,
            c_cos, 0.0, s, 0.0,
            origin[0], origin[1], origin[2], 1.0,
        ];
        let (id, local) = match owner {
            crate::world_frame::unit_overlay::StagedOverlayOwner::Local(id) => (id, true),
            crate::world_frame::unit_overlay::StagedOverlayOwner::Other { id, .. } => (id, false),
            crate::world_frame::unit_overlay::StagedOverlayOwner::Monster { .. } => return Err("monster item effects require a monster owner".into()),
        };
        let mut caster = Caster::item(id, world, facing, skill, level);
        if local {
            caster = caster.local_player();
        }
        let c = PendingCast { avatar: AvatarId::Sorceress, skill, origin, target, release_delay_s: 0.0 };
        crate::map_particles::cast::attach_item(&mut scene.p_streamer, &root, &caster, &c)
            .map_err(|e| format!("item skill {skill} level {level}: {e}"))
    }

}

// An actor can stay cached while it has no floor. Preserve its transform for
// ordinary overlays and break tether continuity until the assignment is drawn again.
fn human_root(
    others: &crate::world_host::others::Others, id: u32, generation: u32,
) -> Option<(u32, Option<u32>, [f32; 3], [f32; 16])> {
    let assigned = others.unit_overlay_pose(id, generation).map(|_| generation);
    others.cast_anchor(id).map(|a| (id, assigned, a.at, a.world))
}

#[test]
#[ignore = "installed GameFiles and full connected actor looks, CPU only"]
fn installed_chains_root_requires_the_current_ready_assignment() {
    use crate::locomotion::{HeroMotion, Locomotion};
    use crate::world_host::others::Others;
    use std::time::{Duration, Instant};

    let _game = d2r_assets::gamefiles::require();
    let mut actors = Others::new(std::path::PathBuf::new());
    let mut player = OtherPlayer {
        id: 9, generation: 3, class: 7, ground_hd: [20., 24.], corpse_of: None,
        pose: OtherPlayerPose::Loco(HeroMotion { mode: Locomotion::Neutral, rate: 1. }),
        worn: vec![("ssd".into(), "rarm".into())],
    };
    actors.prewarm(player.class, &player.worn);
    let start = Instant::now();
    while !actors.actions_settled() {
        assert!(start.elapsed() < Duration::from_secs(600), "look not ready");
        std::thread::sleep(Duration::from_millis(50));
    }
    let generation = |actors: &Others, expected| human_root(actors, 9, expected).and_then(|row| row.1);
    let floor = |_: f32, _: f32| Some(3.);
    actors.sample(std::slice::from_ref(&player), &floor, 0.);
    assert_eq!(generation(&actors, 3), Some(3));
    actors.sample(std::slice::from_ref(&player), &|_, _| None, 0.);
    assert!(actors.cast_anchor(9).is_some());
    assert!(actors.unit_overlay_pose(9, 3).is_none());
    let absent = generation(&actors, 3);
    actors.sample(std::slice::from_ref(&player), &floor, 0.);
    assert_eq!(generation(&actors, 3), Some(3));
    player.generation = 4;
    actors.sample(std::slice::from_ref(&player), &floor, 0.);
    assert_eq!(generation(&actors, 4), Some(4));
    let stale = generation(&actors, 3);
    assert_eq!((absent, stale), (None, None));
}

#[test]
fn mirrored_peer_strikes_wait_for_the_cast_target() {
    use crate::classfx::warlock_blades::MIRRORED_BLADES;
    let mut host = OtherCasts::default();
    let mut sample = |serial, target, playing, dt| {
        let ready = peer_cast_ready(MIRRORED_BLADES, target, playing);
        host.peer_step(9, serial, ready, playing, dt)
    };
    let aim = Some([28., 24.]);
    assert_eq!(sample(Some(1), None, true, 0.01), (Step::Wait, false));
    assert_eq!(sample(Some(1), aim, true, 0.01), (Step::Start, true));
    assert_eq!(sample(Some(1), aim, true, 0.01), (Step::Idle, false));
    assert_eq!(sample(Some(2), None, true, 0.01), (Step::Wait, false));
    assert_eq!(sample(None, None, false, 0.01), (Step::Idle, false));
    assert_eq!(sample(Some(3), aim, true, 0.01), (Step::Start, false));
    assert_eq!(sample(Some(4), None, true, WAIT_S + 0.01), (Step::Withhold, false));
    assert_eq!(sample(Some(4), aim, true, 0.01), (Step::Idle, false));
}

#[test]
fn peer_blade_warp_waits_for_its_aim_without_consuming_the_serial() {
    use crate::classfx::warlock_blades::BLADE_WARP;
    let mut host = OtherCasts::default();
    let step = |host: &mut OtherCasts, serial, target, playing, dt| {
        host.step(9, Some(serial), peer_cast_ready(BLADE_WARP, target, playing), dt)
    };
    let aim = Some([16., 22.]);
    assert!(peer_cast_ready(48, None, true)); // A self-centred Nova needs no aim.
    assert_eq!(step(&mut host, 1, None, true, 0.01), Step::Wait);
    assert_eq!(step(&mut host, 1, aim, true, 0.01), Step::Start);
    assert_eq!(step(&mut host, 1, aim, true, 0.01), Step::Idle);
    assert_eq!(step(&mut host, 2, None, true, WAIT_S + 0.01), Step::Withhold);
    assert_eq!(step(&mut host, 2, aim, true, 0.01), Step::Idle);
    assert_eq!(step(&mut host, 3, aim, false, 0.01), Step::Wait);
    assert_eq!(step(&mut host, 4, aim, true, 0.01), Step::Start);
}

#[test]
fn peer_abyss_and_chains_wait_for_an_aim_before_release() {
    use crate::classfx::warlock_eldritch::{ABYSS, MIASMA_CHAINS};
    for skill in [ABYSS, MIASMA_CHAINS] {
        let mut host = OtherCasts::default();
        let mut step = |serial, target, playing, dt| {
            host.step(9, Some(serial), peer_cast_ready(skill, target, playing), dt)
        };
        let point = Some([16., 22.]);
        assert_eq!(step(1, None, true, 0.01), Step::Wait, "skill {skill}");
        assert_eq!(step(1, point, true, 0.01), Step::Start);
        assert_eq!(step(1, point, true, 0.01), Step::Idle);
        assert_eq!(step(2, None, true, WAIT_S + 0.01), Step::Withhold);
        assert_eq!(step(2, point, true, 0.01), Step::Idle);
        assert_eq!(step(3, None, true, 0.01), Step::Wait);
        assert_eq!(step(4, point, false, 0.01), Step::Wait);
        assert_eq!(step(4, point, true, 0.01), Step::Start);
    }
}

#[test]
fn delayed_peer_aim_only_joins_its_own_playing_clip() {
    use crate::classfx::warlock_blades::BLADE_WARP;
    let mut host = OtherCasts::default();
    let mut sample = |serial, target, drawn| {
        let ready = peer_cast_ready(BLADE_WARP, target, drawn);
        host.peer_step(9, serial, ready, drawn, 0.01)
    };
    let point = Some([16., 22.]);
    assert_eq!(sample(Some(1), point, true), (Step::Start, false));
    assert_eq!(sample(Some(2), point, false), (Step::Wait, false));
    assert_eq!(sample(Some(2), point, true), (Step::Start, false));
    assert_eq!(sample(Some(3), None, true), (Step::Wait, false));
    assert_eq!(sample(Some(3), point, true), (Step::Start, true));
    assert_eq!(sample(Some(3), point, true), (Step::Idle, false));
    assert_eq!(sample(Some(4), None, true), (Step::Wait, false));
    assert_eq!(sample(Some(5), point, true), (Step::Start, false));
    assert_eq!(sample(Some(6), None, true), (Step::Wait, false));
    assert_eq!(sample(Some(6), point, false), (Step::Wait, false));
    assert_eq!(sample(None, point, false), (Step::Idle, false));
    assert_eq!(sample(Some(7), point, true), (Step::Start, false));
}

#[test]
fn echo_peer_consumes_only_an_aimed_release() {
    use crate::classfx::warlock_blades::ECHOING_STRIKE;
    let mut host = OtherCasts::default();
    let mut frame = |skill, serial, target, dt| {
        let ready = peer_cast_ready(skill, target, true);
        host.peer_step(9, Some(serial), ready, true, dt)
    };
    let aim = Some([28., 24.]);
    let late = [
        frame(ECHOING_STRIKE, 11, None, 0.01),
        frame(ECHOING_STRIKE, 11, aim, 0.01),
        frame(ECHOING_STRIKE, 11, aim, 0.01),
    ];
    let lost = [
        frame(ECHOING_STRIKE, 12, None, WAIT_S + 0.01),
        frame(ECHOING_STRIKE, 12, aim, 0.01),
        frame(ECHOING_STRIKE, 13, aim, 0.01),
    ];
    // Nova is centered on its caster and needs no target.
    assert_eq!(frame(48, 14, None, 0.01), (Step::Start, false));
    assert_eq!(
        (late, lost),
        (
            [
                (Step::Wait, false),
                (Step::Start, true),
                (Step::Idle, false)
            ],
            [
                (Step::Withhold, false),
                (Step::Idle, false),
                (Step::Start, false)
            ],
        )
    );
}

#[test]
fn bolt_aim_does_not_transfer_to_another_action() {
    let mut host = OtherCasts::default();
    let mut sample = |skill, serial, target, drawn| {
        let ready = peer_cast_ready(skill, target, drawn);
        host.peer_step(9, serial, ready, drawn, 0.04)
    };
    let point = Some([20., 24.]);
    let first = sample(395, Some(1), None, true);
    let cancel = sample(0, None, None, false);
    let next = sample(395, Some(2), point, true);
    let waiting = sample(395, Some(3), None, true);
    let superseded = sample(394, Some(4), None, true);
    let fresh = sample(395, Some(5), point, true);
    assert_eq!((cancel, next), ((Step::Idle, false), (Step::Start, false)));
    assert_eq!((superseded, fresh), ((Step::Start, false), (Step::Start, false)));
    assert_eq!((first, waiting), ((Step::Wait, false), (Step::Wait, false)));
}

#[test]
#[ignore = "installed Warlock dagger and action clips, CPU only"]
fn installed_peer_bolt_faces_once_without_restarting_the_clip() {
    use crate::locomotion::{HeroMotion, Locomotion};
    use crate::world_host::others::Others;
    use std::time::{Duration, Instant};
    let _game = d2r_assets::gamefiles::require();
    let mut actors = Others::new(std::path::PathBuf::new());
    let stand = HeroMotion { mode: Locomotion::Neutral, rate: 1. };
    let mut p = OtherPlayer {
        id: 9, generation: 1, class: 7, ground_hd: [20., 24.], corpse_of: None,
        pose: OtherPlayerPose::Loco(stand), worn: vec![("dgr".into(), "rarm".into())],
    };
    actors.prewarm(7, &p.worn);
    let start = Instant::now();
    while !actors.actions_settled() {
        assert!(start.elapsed() < Duration::from_secs(600));
        std::thread::sleep(Duration::from_millis(50));
    }
    actors.sample(std::slice::from_ref(&p), &|_, _| Some(0.), 0.);
    let sample = |actors: &mut Others, p: &mut OtherPlayer, serial, target_hd| {
        p.pose = OtherPlayerPose::Cast { skill: 395, serial, target_hd, rates: None, level: Some(1), stand };
        actors.sample(std::slice::from_ref(p), &|_, _| Some(0.), 0.04);
        let a = human_cast_anchor(actors, p, 395, Some(serial)).unwrap();
        let play = a.cast.unwrap();
        assert_eq!(play.clip, "1ht_cast");
        (a.yaw, actors.actor(p.id).unwrap().action_stamp().unwrap(), play.t)
    };
    let right = Some([28., 24.]);
    let left = Some([12., 24.]);
    let direct = sample(&mut actors, &mut p, 1, right);
    let away = sample(&mut actors, &mut p, 2, left);
    assert!((away.0 - direct.0).abs() > 0.1);
    let same = sample(&mut actors, &mut p, 3, Some([20., 24.]));
    assert_eq!(same.0, away.0);
    let before = sample(&mut actors, &mut p, 4, None);
    let late = sample(&mut actors, &mut p, 4, right);
    let held = sample(&mut actors, &mut p, 4, right);
    assert_eq!((late.1, held.1), (before.1, before.1));
    assert!(before.2 < late.2 && late.2 < held.2);
    assert_eq!((late.0, held.0), (direct.0, direct.0));
}

#[test]
#[ignore = "installed Miasma Bolt plan, CPU only"]
fn installed_peer_bolt_needs_direction_before_spending_the_serial() {
    use crate::map_particles::cast::{plan, Creation};
    let game = d2r_assets::gamefiles::require();
    let read = |path: &str| game.read(path).map_err(|e| e.to_string());
    let bolt = plan(&read, 395).unwrap();
    assert_eq!(bolt.creation, Creation::Single);
    assert_eq!(bolt.missile, "miasmabolt");
    assert_eq!(bolt.entity, "miasma_bolt_missile");
    assert!(bolt.program.ends_with("/vfx_chaos_miasma_bolt_missile.particles"));
    assert_eq!((bolt.vel, bolt.range_frames), (20, 50.));
    assert!(bolt.explosion.is_none() && bolt.subs.is_empty());
    let mut host = OtherCasts::default();
    let mut frame = |serial, target, dt| {
        let ready = peer_cast_ready(395, target, true);
        host.peer_step(9, Some(serial), ready, true, dt).0
    };
    let aim = Some([18., 28.]);
    let replacement = Some([7., 40.]);
    assert_eq!(frame(1, aim, 0.04), Step::Start);
    assert_eq!(frame(1, aim, 0.04), Step::Idle);
    let late = [frame(2, None, 0.04), frame(2, aim, 0.04), frame(2, aim, 0.04)];
    let lost = [frame(3, None, 0.04), frame(3, None, WAIT_S), frame(3, replacement, 0.04)];
    let fresh = [frame(4, replacement, 0.04), frame(4, replacement, 0.04)];
    assert_eq!(fresh, [Step::Start, Step::Idle]);
    assert_eq!((late, lost), (
        [Step::Wait, Step::Start, Step::Idle],
        [Step::Wait, Step::Withhold, Step::Idle],
    ));
}
