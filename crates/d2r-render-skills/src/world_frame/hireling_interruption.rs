//! CPU checks at the supplier boundary. Sample both clocks before a one-shot could finish.

use super::WorldUnitCommand::{HirelingJab, Remove, Spawn, Update};
use super::external_units::{ExternalUnits, UnitFade, external_id};
use super::{KindReady, UnitHeld, WorldUnit, WorldUnitCommand, WorldUnits, tests};
use crate::map_units::UnitMode as Mode;

// Exact binary fractions of a second, independent of the supplier's opaque tokens.
const STEP: f64 = 1. / 128.;

fn time(step: u8) -> f64 {
    1. + f64::from(step) * STEP
}

fn hire(kind: &str, monmode: u8) -> WorldUnit {
    WorldUnit {
        monstats: kind.into(),
        entity_path: format!("data/hd/character/enemy/{kind}.json"),
        facing: Some(0.5),
        monmode,
        mode_token: 41,
        ..tests::unit(1, 2)
    }
}

fn jab(actor: &WorldUnit, revision: Option<u64>) -> WorldUnitCommand {
    HirelingJab { server_id: actor.server_id, generation: actor.generation, revision }
}

#[derive(Default)]
struct Scene {
    world: WorldUnits,
    store: ExternalUnits,
}

impl Scene {
    fn apply(&mut self, at: u8, commands: Vec<WorldUnitCommand>) {
        let feed = self.world.apply(commands, time(at));
        assert!(feed.refused.is_empty(), "{feed:?}");
    }

    fn sample(&mut self, at: u8, actor: &WorldUnit, mode: Mode, start: u8) -> Option<UnitFade> {
        let key = actor.key().unwrap();
        let tracked = &self.world.units[&key];
        assert_eq!(&tracked.unit, actor);
        assert_eq!(tracked.mode_since, time(start), "{actor:?}");
        self.world.stage(time(at), &|_, _| KindReady::Ready, &|_, _| Some(0.), &mut self.store);
        let pose = self.store.get(key).unwrap();
        assert_eq!((pose.mode, pose.clip_t), (mode, f32::from(at - start) * STEP as f32), "{actor:?}");
        self.store.fades().get(&external_id(key).unwrap()).copied()
    }
}

fn fade(from: Mode, age: u8, elapsed: u8) -> UnitFade {
    UnitFade { from, from_t: f32::from(age) * STEP as f32, elapsed: f32::from(elapsed) * STEP as f32, from_clip: None }
}

#[test]
fn identical_starts_and_retargeting_keep_the_entry_and_running_fade() {
    for (kind, row, mode) in [
        ("roguehire", 4, Mode::Attack1),
        ("act2hire", 4, Mode::Attack1),
        ("act3hire", 7, Mode::Cast),
        ("act5hire1", 5, Mode::Attack2),
        ("act5hire2", 8, Mode::Skill1),
        ("act5hire2", 9, Mode::Skill2),
        ("act5hire2", 10, Mode::Skill3),
    ] {
        let mut scene = Scene::default();
        let actor = hire(kind, row);
        let key = actor.key().unwrap();
        scene.apply(0, vec![Spawn(hire(kind, 1))]);
        scene.apply(2, vec![Update(actor.clone()), Update(actor.clone())]);
        assert_eq!(scene.sample(3, &actor, mode, 2), Some(fade(Mode::Neutral, 3, 1)));
        let aimed = WorldUnit { facing: Some(1.), ..actor };
        scene.apply(4, vec![Update(aimed.clone())]);
        assert_eq!(scene.sample(5, &aimed, mode, 2), Some(fade(Mode::Neutral, 5, 3)));
        let tracked = &scene.world.units[&key];
        assert_eq!(tracked.facing, aimed.facing);
        assert_eq!(tracked.held.len(), 1, "only the neutral was left");
        let reentered = WorldUnit { mode_token: 42, ..aimed };
        scene.apply(6, vec![Update(reentered.clone())]);
        assert_eq!(scene.sample(7, &reentered, mode, 6), Some(fade(mode, 5, 1)));
    }
}

#[test]
fn neutral_between_attacks_restarts_even_when_only_the_final_update_arrives() {
    for coalesced in [true, false] {
        let mut scene = Scene::default();
        let first = hire("roguehire", 4);
        let next = WorldUnit { mode_token: 42, ..first.clone() };
        scene.apply(0, vec![Spawn(first)]);
        let mut batch = Vec::new();
        if !coalesced {
            batch.extend([Update(hire("roguehire", 4)), Update(hire("roguehire", 1))]);
        }
        batch.extend([Update(next.clone()), Update(next.clone())]);
        scene.apply(3, batch);
        // An explicit NU starts at the same instant as the second A1. With one
        // coalesced update the only outgoing pose the renderer knows is A1.
        let outgoing = if coalesced { fade(Mode::Attack1, 4, 1) } else { fade(Mode::Neutral, 1, 1) };
        assert_eq!(scene.sample(4, &next, Mode::Attack1, 3), Some(outgoing));
    }
}

#[test]
fn new_skill_in_the_same_cast_or_sequence_keeps_its_age() {
    // Isolate the synthetic bindings from every installed kind's shared clip table.
    let kind = "hireling-interruption-skills";
    crate::sq_state::register_skill_clips(kind, vec![(38, "cast"), (49, "sequence")]);
    for (row, mode) in [(7, Mode::Cast), (14, Mode::HirelingJab)] {
        let mut scene = Scene::default();
        let mut actor = hire(kind, row);
        let id = external_id(actor.key().unwrap()).unwrap();
        actor.skill = Some(38);
        scene.apply(0, vec![Spawn(actor.clone())]);
        assert_eq!(scene.sample(1, &actor, mode, 0), None);
        assert_eq!(scene.store.clips()[&id], "cast");
        actor.skill = Some(49);
        scene.apply(3, vec![Update(actor.clone())]);
        assert_eq!(scene.sample(4, &actor, mode, 0), None);
        assert_eq!(scene.store.clips()[&id], "sequence");
        actor.mode_token += 1;
        scene.apply(5, vec![Update(actor.clone())]);
        let outgoing = scene.sample(6, &actor, mode, 5).unwrap();
        assert_eq!(outgoing, UnitFade { from_clip: Some("sequence"), ..fade(mode, 6, 1) });
    }
}

#[test]
fn unsupported_skill_four_tracks_entries_without_drawing_a_substitute() {
    let mut scene = Scene::default();
    let mut actor = hire("act5hire2", 11);
    let key = actor.key().unwrap();
    scene.apply(0, vec![Spawn(actor.clone())]);
    scene.apply(2, vec![Update(actor.clone())]);
    assert_eq!(scene.world.units[&key].mode_since, time(0));
    actor.mode_token += 1;
    scene.apply(3, vec![Update(actor)]);
    assert_eq!(scene.world.units[&key].mode_since, time(3));
    let stage = scene.world.stage(time(4), &|_, _| KindReady::Ready, &|_, _| Some(0.), &mut scene.store);
    assert_eq!(stage.held[&UnitHeld::UnsupportedMode], 1);
    assert!(scene.store.get(key).is_none());
}

#[test]
fn jab_revisions_restart_over_walk_or_attack_and_fade_into_attack_from_the_reached_pose() {
    for (row, mode) in [(2, Mode::Walk), (4, Mode::Attack1)] {
        let mut scene = Scene::default();
        let actor = hire("act2hire", row);
        let receipt = |revision| vec![Update(actor.clone()), jab(&actor, Some(revision))];
        scene.apply(0, vec![Spawn(actor.clone()), jab(&actor, None)]);
        scene.apply(2, receipt(1));
        assert_eq!(scene.sample(3, &actor, Mode::HirelingJab, 2), Some(fade(mode, 3, 1)));
        scene.apply(4, receipt(1));
        assert_eq!(scene.sample(5, &actor, Mode::HirelingJab, 2), Some(fade(mode, 5, 3)));
        scene.apply(6, receipt(2));
        assert_eq!(scene.sample(7, &actor, Mode::HirelingJab, 6), Some(fade(Mode::HirelingJab, 5, 1)));

        // A1 may already be the underlying mode. Otherwise Update stages the
        // outgoing Jab and the following clear must preserve its clock.
        let attack = WorldUnit { monmode: 4, mode_token: if row == 4 { actor.mode_token } else { 42 }, ..actor };
        scene.apply(9, vec![Update(attack.clone()), jab(&attack, None)]);
        assert_eq!(scene.sample(10, &attack, Mode::Attack1, 9), Some(fade(Mode::HirelingJab, 4, 1)));
    }
}

#[test]
fn jab_and_stale_updates_cannot_restart_a_peer_or_replacement() {
    let mut scene = Scene::default();
    let guard = hire("act2hire", 4);
    let peer = WorldUnit { server_id: 2, ..guard.clone() };
    let replacement = WorldUnit { generation: 3, ..guard.clone() };
    scene.apply(0, vec![Spawn(guard.clone()), Spawn(peer.clone())]);
    scene.apply(2, vec![Update(guard.clone()), jab(&guard, Some(1))]);
    assert_eq!(scene.sample(3, &guard, Mode::HirelingJab, 2), Some(fade(Mode::Attack1, 3, 1)));
    assert_eq!(scene.sample(3, &peer, Mode::Attack1, 0), None);
    scene.apply(4, vec![Remove { server_id: 1, generation: 2 }, Spawn(replacement.clone())]);
    let stale = WorldUnit { mode_token: 42, ..guard.clone() };
    let feed = scene.world.apply(vec![Update(stale), jab(&guard, Some(2))], time(6));
    assert_eq!(feed.refused, [(1, 2, "update without a spawn"), (1, 2, "jab without a spawn")]);
    assert_eq!(scene.sample(7, &replacement, Mode::Attack1, 4), None);
    assert_eq!(scene.sample(7, &peer, Mode::Attack1, 0), None);
    assert!(scene.store.get(guard.key().unwrap()).is_none());
    assert!(scene.store.fades().is_empty());
}
