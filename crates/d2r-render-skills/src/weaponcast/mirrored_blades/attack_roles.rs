//! Exercise the two connected actor entry points and the CPU side of held-item staging.
//! The actor supplies the current state and time. No mirror copy is assigned here.
use super::SKILL;
use crate::equip::{own_units, skin_key, skinned_item, skinned_rows};
use crate::frontend_hero::{
    gfx::{Items, decode_appearance, spec_from_appearance},
    resolve_hero,
};
use crate::locomotion::{HeroMotion, Locomotion};
use crate::map_particles::cast::clip_release;
use crate::world_frame::{OtherPlayer, OtherPlayerPose};
use crate::world_host::others::Others;
use serde_json::Value;
use std::time::{Duration, Instant};

fn stand() -> HeroMotion {
    HeroMotion {
        mode: Locomotion::Neutral,
        rate: 1.,
    }
}

fn player(id: u32, code: &str) -> OtherPlayer {
    OtherPlayer {
        id,
        generation: if id == 8 { 0 } else { 3 },
        class: 7,
        ground_hd: [20., 24.],
        pose: OtherPlayerPose::Loco(stand()),
        worn: vec![(code.into(), "rarm".into())],
        corpse_of: None,
    }
}

#[test]
#[ignore = "installed Warlock actors, action clips and skinned item models, serial CPU batch"]
fn installed_mirrored_blades_attack_roles_follow_the_equipped_pose() {
    let game = d2r_assets::gamefiles::require();
    let mut source = d2r_assets::source::ExtractedFolder::new(game.mirror()).unwrap();
    let items = Items::load(&mut source).unwrap();
    let classes = crate::classes::hero_classes(&mut source).unwrap();
    let timelines: Value = serde_json::from_slice(
        &game
            .read("data/hd/character/player/warlock/animation/combined.timelines")
            .unwrap(),
    )
    .unwrap();
    let root = std::env::var_os("D2R_ROOT").expect("private test root");
    let mut actors = Others::new(root.into());
    let mut players = [player(8, "sbw"), player(9, "fla")];
    for p in &players {
        actors.prewarm(p.class, &p.worn);
    }
    let started = Instant::now();
    while !actors.actions_settled() {
        assert!(
            started.elapsed().as_secs() < 600,
            "Warlock action looks did not settle"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let floor = |_: f32, _: f32| Some(3.);
    // Change the equipped family on the same IDs. Both the local action and the peer
    // serial must pick the new clip, even though both looks use body state 56.
    for serial in [41, 42] {
        if serial == 42 {
            players = [player(8, "fla"), player(9, "sbw")];
        }
        actors.sample(&players, &floor, 0.);
        actors.action_timed(8, SKILL, None, None).unwrap();
        players[1].pose = OtherPlayerPose::Cast {
            skill: SKILL,
            serial,
            target_hd: Some([28., 24.]),
            stand: stand(),
            rates: None,
        };
        actors.sample(&players, &floor, 0.);
        let stamp = |a: &Others, id| a.actor(id).unwrap().action_stamp().unwrap();
        let stamps = [stamp(&actors, 8), stamp(&actors, 9)];
        let bow_id = if serial == 41 { 8 } else { 9 };
        let bow_clip = "bow_skill3_A1";
        let point = clip_release(&timelines, bow_clip).unwrap();
        assert_eq!(point.bone, "L_weapon_attach");
        assert!((point.time - 1. / 3.).abs() < 1e-5);
        let mut crossed = false;
        for _ in 0..30 {
            let previous = actors.actor(bow_id).unwrap().action_time().unwrap();
            actors.sample(&players, &floor, 1. / 60.);
            let now = actors.actor(bow_id).unwrap().action_time().unwrap();
            if previous < point.time && point.time <= now {
                crossed = true;
                break;
            }
        }
        assert!(crossed);
        assert_eq!(stamps, [stamp(&actors, 8), stamp(&actors, 9)]);
        let peer = actors.cast_anchor(9).unwrap().cast.unwrap();
        assert_eq!((peer.skill, peer.serial), (SKILL, serial));
        for p in &players {
            let bow = p.id == bow_id;
            let (look, family, units) = actors.look(p.id).unwrap();
            let actor = actors.actor(p.id).unwrap();
            let key = actor.pose_key_now().unwrap();
            let state = actor.state_now();
            assert_eq!(state, Some(56));
            assert_eq!(Some(key.t), actor.action_time());
            assert_eq!(
                key.clip,
                if bow {
                    bow_clip
                } else {
                    "1hs_MirroredBlades_A1"
                }
            );
            if p.id == 9 {
                assert_eq!((&peer.clip, peer.t), (&key.clip, key.t));
            }

            // Recreate the CPU rig via the same loader from the current worn rows.
            // Check the connected cache key before using the public staging helper.
            let parts = items.worn_components(&p.worn).unwrap();
            let mut appearance = decode_appearance(&items, &classes[7].name, &parts).unwrap();
            let _ = own_units(&items, &p.worn, &mut appearance);
            let spec = spec_from_appearance(&classes[7].name, &appearance);
            let hero = resolve_hero(&mut source, &classes, &spec).unwrap();
            assert_eq!(hero.class_id, 7);
            assert_eq!(family, hero.family.as_str());
            let [held] = hero.items.as_slice() else {
                panic!("expected one equipped item")
            };
            assert_eq!(units, vec![held.unit.as_str()]);
            assert_eq!(held.placement, "class override");
            let scale = if bow { 1.0 } else { 0.97 };
            for i in [0, 5, 10] {
                assert!((held.local[i] - scale).abs() < 1e-5);
            }
            let skin = skin_key(&held.unit, look);
            assert!(actors.items_staged().1.contains(&skin.as_str()));
            let (_, rigs) = skinned_item(
                &mut source,
                &held.unit,
                &held.models,
                family,
                held.slot,
                hero.class_id,
            )
            .unwrap()
            .expect("loaded articulated item");
            assert!(!rigs.is_empty());
            let pose = actor.set().pose_matrices_key(&key).unwrap();
            let socket = &pose.world[actor.set().bone_index(held.socket).unwrap()];
            let attached = d2r_animation::multiply(&held.local, socket);
            assert!(attached.iter().all(|v| v.is_finite()));
            let rows = |state| {
                skinned_rows(&rigs, &hero.states, family, state, &key.clip, key.t).unwrap()
            };
            let posed = rows(state);
            if bow {
                assert_eq!(
                    (family, held.slot, held.socket),
                    ("bow", 6, point.bone.as_str())
                );
                let at = actors
                    .bone_world(p.id, &key.clip, point.time, &point.bone)
                    .unwrap();
                assert!(at.iter().all(|v| v.is_finite()));
                let start = actors
                    .bone_world(p.id, &key.clip, 0., &point.bone)
                    .unwrap();
                assert_ne!(start, at, "the release socket did not move");
                assert_eq!(posed.len(), rigs.len());
                for ((model, meshes), rig) in posed.iter().zip(&rigs) {
                    assert_eq!(model, &rig.model);
                    assert!(meshes.iter().any(|(_, bytes)| !bytes.is_empty()));
                    // Installed item state 35 is selected by the explicit step-zero body
                    // state, so missing that state must not accidentally pass this fixture.
                    assert_eq!(rig.by_state[&35].0, "bow_attack1_short_bow");
                    assert_eq!(meshes, &rig.rows("bow_attack1_short_bow", key.t).unwrap());
                }
                assert!(rows(None).is_empty());
                assert!(rows(Some(60)).is_empty());
            } else {
                assert_eq!(
                    (family, held.slot, held.socket),
                    ("1hs", 5, "R_weapon_attach")
                );
                assert!(clip_release(&timelines, &key.clip).is_err());
                let events = timelines["timelines"][key.clip.as_str()]["animationEvents"]
                    .as_array()
                    .unwrap();
                assert!(events.iter().any(|e| {
                    let start = e["eventTimestamp"].as_f64().unwrap() as f32;
                    let duration = e["duration"].as_f64().unwrap() as f32;
                    e["type"] == "AnimateMirroredAttachmentProperty"
                        && (start..start + duration).contains(&key.t)
                }));
                // The ordinary flail's state has no binding. Property zero on the
                // body timeline is not a request for location 13 or parameter 1.
                assert!(posed.is_empty());
            }
        }
    }
}
