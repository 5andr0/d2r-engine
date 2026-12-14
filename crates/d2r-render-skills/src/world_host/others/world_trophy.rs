//! World equipment keeps its composit slot for colour and ethereal lookups.
//! The Demon Head's animation and socket instead use the left hand.

use super::{AssetSource, HeldItem, Items, Value};
use crate::frontend_hero::{attachment, slot_socket};

const UNIT: &str = "data/hd/items/armor/voodoo_head/demon_head.json";
const NECROMANCER: u8 = 2;
const LEFT: u32 = 6;
const SHIELD: u32 = 7;

pub(super) fn confirmed(class: u8, items: &Items, worn: &[(String, String)], held: &[(u32, String)]) -> bool {
    if class != NECROMANCER {
        return false;
    }
    let mut left = worn.iter().filter(|(_, location)| location == "larm");
    let mut offhand = held.iter().filter(|(slot, _)| matches!(*slot, LEFT | SHIELD));
    matches!(left.next(), Some((code, _)) if code == "nea")
        && left.next().is_none()
        && matches!(offhand.next(), Some((SHIELD, unit)) if unit == UNIT)
        && offhand.next().is_none()
        && items
            .row("nea")
            .is_ok_and(|r| r.type_code == "head" && r.component == Some(10))
        && items.unit_path("nea").is_ok_and(|unit| unit == UNIT)
}

fn left_animation(data: &[u8]) -> Result<(), String> {
    let root: Value = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    let mut rows = root["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entity| entity["components"].as_array().into_iter().flatten())
        .filter(|component| component["type"] == "PlayerAttachedItemAnimationComponent")
        .flat_map(|component| component["stateMachineTable"].as_array().into_iter().flatten())
        .filter(|row| row["playerClass"] == NECROMANCER);
    let Some(row) = rows.next() else {
        return Err(format!("{UNIT}: missing Necromancer attachment"));
    };
    if rows.next().is_some()
        || row["attachLocation"] != LEFT
        || row["attachLocationParam"] != 0
        || !row["stateMachineFilename"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
    {
        return Err(format!("{UNIT}: expected a unique left-hand animation"));
    }
    Ok(())
}

pub(super) fn rig_slot(
    source: &mut dyn AssetSource,
    entity: &[u8],
    item: &mut HeldItem,
    trophy: bool,
) -> Result<u32, String> {
    if !trophy || item.slot != SHIELD || item.unit != UNIT {
        return Ok(item.slot);
    }
    let data = source.read(&item.unit).map_err(|e| e.to_string())?;
    left_animation(data.bytes())?;
    let defaults = crate::weaponcast::default_transforms(entity)?;
    let (local, placement) = attachment(&defaults, data.bytes(), LEFT, u32::from(NECROMANCER))?;
    item.socket = slot_socket(LEFT)?;
    item.local = local;
    item.placement = placement;
    Ok(LEFT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn gear(code: &str, loc: &str) -> (String, String) {
        (code.into(), loc.into())
    }

    #[test]
    fn only_confirmed_primary_demon_head_can_change_attachment() {
        let mut items = Items::from_texts(
            "Code\tEquiv1\tEquiv2\nhead\tshld\tnecr\nshld\tarmo\t\n",
            [
                "code\ttype\n",
                "code\ttype\tcomponent\talternategfx\nnea\thead\t10\tne2\nne2\thead\t10\tne2\n",
                "code\ttype\n",
            ],
            "class\tbaseWClass\nNecromancer\thth\n",
            br#"[{"nea":{"asset":"voodoo_head/demon_head"}},{"ne2":{"asset":"voodoo_head/zombie_head"}}]"#,
        )
        .unwrap();
        let held = [(5, "wand".into()), (SHIELD, UNIT.into())];
        let worn = [gear("9bw", "rarm"), gear("nea", "larm")];
        assert!(confirmed(2, &items, &worn, &held));
        assert!(!confirmed(1, &items, &worn, &held));
        for other in [
            vec![],
            vec![gear("nea", "rarm")],
            vec![gear("nea", "swl")],
            vec![gear("ne2", "larm")],
            vec![gear("ne5", "larm")],
            vec![gear("nea", "larm"), gear("buc", "larm")],
        ] {
            assert!(!confirmed(2, &items, &other, &held));
        }
        for other in [
            vec![],
            vec![(LEFT, UNIT.into())],
            vec![(SHIELD, "other".into())],
            vec![held[1].clone(), (LEFT, "occupied".into())],
            vec![held[1].clone(); 2],
        ] {
            assert!(!confirmed(2, &items, &worn, &other));
        }
        items.assets.remove("nea");
        assert!(!confirmed(2, &items, &worn, &held));
    }

    #[test]
    fn require_unique_authored_left_hand_row() {
        let row = json!({"playerClass":2,"attachLocation":6,"attachLocationParam":0,"stateMachineFilename":"a.json"});
        let accepts = |kind: &str, rows: Vec<Value>| {
            let unit = json!({"entities":[{"components":[{"type":kind,"stateMachineTable":rows}]}]});
            left_animation(&serde_json::to_vec(&unit).unwrap()).is_ok()
        };
        let kind = "PlayerAttachedItemAnimationComponent";
        assert!(accepts(kind, vec![row.clone()]));
        assert!(!accepts("other", vec![row.clone()]));
        assert!(!accepts(kind, vec![]));
        assert!(!accepts(kind, vec![row.clone(), row.clone()]));
        for (key, value) in [
            ("playerClass", json!(1)),
            ("attachLocation", json!(7)),
            ("attachLocationParam", json!(1)),
            ("attachLocationParam", Value::Null),
            ("stateMachineFilename", json!("")),
            ("stateMachineFilename", Value::Null),
        ] {
            let mut bad = row.clone();
            bad[key] = value;
            assert!(!accepts(kind, vec![bad]));
        }
    }

    #[test]
    fn left_rig_and_placement_keep_shield_colour_slot() {
        use d2r_assets::source::AssetBytes;
        struct Unit(Vec<u8>);
        impl AssetSource for Unit {
            fn read(&mut self, path: &str) -> d2r_assets::Result<AssetBytes> {
                assert_eq!(path, UNIT);
                Ok(AssetBytes::new(path, self.0.clone()))
            }
        }
        let mut item = HeldItem {
            slot: SHIELD,
            unit: UNIT.into(),
            socket: "shield_attach",
            models: vec![],
            local: [0.; 16],
            placement: "socket",
        };
        let entity = json!({"entities":[{"components":[{
            "type":"DefaultAttachmentTransformComponent",
            "defaultTransforms":{"6":{"translation":{"x":2,"y":0,"z":0},
               "rotation":{"x":0,"y":0,"z":0},"scale":{"x":1,"y":1,"z":1}}}
        }]}]});
        let entity = serde_json::to_vec(&entity).unwrap();
        let mut data = Unit(vec![]);
        assert_eq!(rig_slot(&mut data, &entity, &mut item, false).unwrap(), SHIELD);
        assert!(rig_slot(&mut data, &entity, &mut item, true).is_err());
        assert_eq!(item.socket, "shield_attach");
        assert_eq!(item.local, [0.; 16]);
        data.0 = serde_json::to_vec(&json!({"entities":[{"components":[{
            "type":"PlayerAttachedItemAnimationComponent","stateMachineTable":[
                {"playerClass":2,"attachLocation":6,"attachLocationParam":0,"stateMachineFilename":"a.json"}
            ]
        }]}]}))
        .unwrap();
        assert_eq!(rig_slot(&mut data, &entity, &mut item, true).unwrap(), LEFT);
        assert_eq!(item.slot, SHIELD);
        assert_eq!(item.socket, "L_weapon_attach");
        assert_eq!(item.placement, "slot default");
        assert_eq!(
            item.local,
            crate::weaponcast::default_transforms(&entity).unwrap()[&LEFT]
        );
    }

    #[test]
    #[ignore = "requires installed game files including the Necromancer and Demon Head rigs"]
    fn installed_world_trophy_poses_on_both_body_variants() {
        use super::super::Loader;
        let game = d2r_assets::gamefiles::require();
        let mut loader = Loader::open(game.mirror()).unwrap();
        let worn = [
            gear("uap", "head"),
            gear("9bw", "rarm"),
            gear("nea", "larm"),
            gear("utp", "tors"),
        ];
        for set in [&worn[..], &worn[..3]] {
            let (look, models) = loader.load_loco(2, set);
            let look = look.unwrap();
            assert_eq!(look.family, "1hs");
            assert!(
                look.items
                    .iter()
                    .any(|i| i.slot == 5 && i.socket == "R_weapon_attach" && i.unit.ends_with("/bone_wand.json"))
            );
            let trophy = look.items.iter().find(|i| i.unit == UNIT).unwrap();
            assert_eq!(trophy.slot, SHIELD);
            assert_eq!(trophy.socket, "L_weapon_attach");
            assert!(look.set.bone_index(trophy.socket).is_some());
            let skin = crate::equip::skin_key(UNIT, &look.key);
            let (_, result, count) = models.iter().find(|(k, _, _)| k == &skin).unwrap();
            assert!(*count > 0);
            if let Err(e) = result {
                panic!("world trophy withheld: {e}");
            }
            let (_, rigs) = loader.item_rigs.iter().find(|(k, _)| k == &skin).unwrap();
            assert!(
                rigs.iter()
                    .any(|r| r.state_machine.ends_with("/demon_head_necromancer_state_machine.json"))
            );
            for clip in ["1hs_townneutral", "1hs_walk"] {
                assert!(look.clips.loco.iter().any(|(_, _, name)| name == clip));
                let rows =
                    crate::equip::skinned_rows(rigs, &look.states, &look.family, None, clip, 0.0).unwrap();
                assert!(
                    rows.iter()
                        .any(|(_, meshes)| meshes.iter().any(|(_, bytes)| !bytes.is_empty())),
                    "{clip}"
                );
            }
            // Duplicate evidence decodes to the same units. It must not reuse the confirmed rig.
            let mut ambiguous = set.to_vec();
            ambiguous.push(gear("nea", "larm"));
            let (other, _) = loader.load_loco(2, &ambiguous);
            let other = other.unwrap();
            assert_ne!(other.key, look.key);
            assert_eq!(
                other.items.iter().find(|i| i.unit == UNIT).unwrap().socket,
                "shield_attach"
            );
            let (cached, extra) = loader.load_loco(2, set);
            assert!(std::sync::Arc::ptr_eq(&look, &cached.unwrap()) && extra.is_empty());
        }
    }
}
