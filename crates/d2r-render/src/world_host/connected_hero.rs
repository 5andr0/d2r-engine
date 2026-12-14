//! Original presentation of the locally assigned hero in the connected world.

use std::path::Path;

use d2r_assets::actor::read_actor_definition;
use d2r_assets::source::{AssetSource, ExtractedFolder};

use crate::classes::{PLRMODE_TXT, hero_classes, mode_clip};
use crate::map_actor::{ActorSet, PlayerActor};
use crate::map_avatar::excel_rows;
use crate::world_frame::LocalHero;

pub(super) mod local_overhead;

#[derive(Default)]
pub(super) struct ConnectedHero {
    // Keep the same original asset set across temporary placement gaps.
    binding: Option<(u8, Option<PlayerActor>)>,
    // Identity at creation of the cached actor. A later draw cannot relabel it.
    bound_owner: Option<(u32, u64)>,
    last_player: Option<u32>,
    ready_to_stage: bool,
    reported_player: Option<u32>,
    /// The client's locomotion of this frame (`Scene::set_hero_motion`).
    pub(super) motion: Option<crate::locomotion::HeroMotion>,
    /// This frame's accepted local ground leg for the Avatars hero (`Scene::set_hero_ground`).
    pub(super) ground: Option<crate::map_actor::AcceptedGroundLeg>,
}

fn load(root: &Path, class: u8) -> Result<PlayerActor, String> {
    let mut source = ExtractedFolder::new(root.join(".local/extracted")).map_err(|e| e.to_string())?;
    let classes = hero_classes(&mut source)?;
    let row = classes.get(usize::from(class)).ok_or_else(|| format!("installed class row {class} unavailable"))?;
    let entity = row.entity();
    let file = source.read(&entity).map_err(|e| e.to_string())?;
    let definition = read_actor_definition(file.bytes(), "lit").map_err(|e| e.to_string())?;
    let machine = source.read(&definition.state_machine).map_err(|e| e.to_string())?;
    let states = serde_json::from_slice(machine.bytes()).map_err(|e| e.to_string())?;
    let modes = excel_rows(&mut source, PLRMODE_TXT).map_err(|e| e.to_string())?;
    let (neutral_state, neutral) = mode_clip(&states, &modes, "NU")?;
    // The class's walk / run / town loops (plrmode generic states) beside its neutral.
    let (loco, mut notes) = crate::locomotion::full_clips(&states, &modes);
    let mut clips: Vec<&str> = vec![&neutral];
    clips.extend(loco.iter().map(|r| r.2.as_str()).filter(|c| *c != neutral));
    // The run-stop clips of the loaded run (locomotion::stops).
    let stops = crate::locomotion::stops(&states, &modes).map(|s| s.with_traversal(&states, crate::locomotion::Traversal::of_entity_bytes(file.bytes())));
    let stop_clips = match &stops {
        Ok(s) => crate::locomotion::present_clips(&mut source, &entity, s.clips_for(&clips)),
        Err(e) => {
            notes.push(format!("run stop withheld ({e})"));
            Vec::new()
        }
    };
    clips.extend(stop_clips.iter().map(String::as_str));
    let set = ActorSet::load(&mut source, &entity, "lit", &clips, 0).map_err(|e| e.to_string())?;
    let mut actor = PlayerActor::new(set, &neutral, &neutral).map_err(|e| e.to_string())?;
    let run_state = loco.iter().find(|r| r.0 == crate::locomotion::Locomotion::Run).map_or(neutral_state.as_str(), |r| r.1.as_str());
    actor.set_class_graph(&states, &neutral_state, run_state);
    notes.extend(actor.enable_locomotion(&loco));
    if let Ok(s) = &stops {
        notes.extend(actor.enable_stops(s));
    }
    for n in notes {
        eprintln!("world: local hero class {class} {n}");
    }
    Ok(actor)
}

impl ConnectedHero {
    pub(super) fn unit_overlay_actor(&self, id: u32) -> Option<&PlayerActor> {
        (self.ready_to_stage && self.last_player == Some(id)).then_some(())?;
        self.binding.as_ref()?.1.as_ref()
    }

    pub(super) fn bound_generation(&self, current: Option<(u32, u64)>) -> Option<u64> {
        let (id, generation) = self.bound_owner?;
        (self.ready_to_stage && self.last_player == Some(id) && current == self.bound_owner)
            .then_some(generation)
    }

    pub(super) fn sample(
        &mut self,
        root: &Path,
        hero: Option<LocalHero>,
        owner: Option<(u32, u64)>,
        floor: impl FnOnce(f32, f32) -> Option<f32>,
        dt: f32,
    ) {
        self.ready_to_stage = false;
        let Some((hero, height)) = hero.and_then(|hero| floor(hero.ground_hd[0], hero.ground_hd[1]).map(|y| (hero, y))) else {
            self.last_player = None;
            self.reported_player = None;
            return;
        };
        if self.binding.as_ref().is_none_or(|(class, _)| *class != hero.class) {
            let actor = match load(root, hero.class) {
                Ok(actor) => Some(actor),
                Err(e) => {
                    eprintln!("world: local hero class {} withheld: {e}", hero.class);
                    None
                }
            };
            self.bound_owner = owner.filter(|&(id, _)| id == hero.player && actor.is_some());
            self.binding = Some((hero.class, actor));
            self.reported_player = None;
        }
        let Some((_, Some(actor))) = &mut self.binding else {
            return;
        };
        let at = crate::unit_ray::feet(hero.ground_hd, height); // Unit ray
        if self.last_player != Some(hero.player) {
            actor.jump_to(at);
        }
        // Positions and facing changes come from server observations. clientmove HOOK: the client's
        // locomotion mode (walk / run / town) and clip rate; without one the hero stands in Neutral.
        let moving = self.motion.is_some_and(|m| crate::locomotion::on() && actor.apply_hero_motion(m) && m.mode.moving());
        actor.set_player(at, moving, dt);
        self.last_player = Some(hero.player);
        self.ready_to_stage = true;
    }

    pub(super) fn actor_mut(&mut self) -> Option<&mut PlayerActor> {
        self.ready_to_stage.then_some(())?;
        self.binding.as_mut()?.1.as_mut()
    }

    pub(super) fn record(&mut self, pass: &mut wgpu::RenderPass<'_>) {
        if !self.ready_to_stage {
            return;
        }
        if let Some((class, Some(actor))) = &self.binding {
            actor.record(pass);
            if self.reported_player != self.last_player && actor.staged_on_frame() {
                eprintln!("world: local hero {} class {class} staged clip {}",
                    self.last_player.unwrap_or_default(), actor.clips().0);
                self.reported_player = self.last_player;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the original installed hero assets"]
    fn connected_original_class_rigs_and_neutral_clips_load() {
        let root = std::env::var_os("D2R_ROOT").map_or_else(|| ".".into(), std::path::PathBuf::from);
        d2r_assets::gamefiles::init_from_env().expect("installed game data");
        for class in 0..7 {
            let actor = load(&root, class).unwrap_or_else(|e| panic!("class {class}: {e}"));
            assert!(!actor.clips().0.is_empty());
            println!("connected class {class}: {}", actor.clips().0);
        }
    }

    #[test]
    fn connected_hero_is_retired_when_placement_or_floor_disappears() {
        let mut slot = ConnectedHero { ready_to_stage: true, last_player: Some(7), reported_player: Some(7), ..Default::default() };
        let hero = LocalHero { player: 7, class: 0, ground_hd: [5.0, 9.0] };
        slot.sample(Path::new("."), Some(hero), None, |_, _| None, 0.0);
        assert!(slot.actor_mut().is_none());
        assert_eq!(slot.last_player, None);
        assert_eq!(slot.reported_player, None);
    }
}
