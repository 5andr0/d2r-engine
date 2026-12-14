//! Optional Necromancer trophy for confirmed offline Select rows.
//! The header stores a shared graphic in component 10. Normal hand decoding
//! leaves no unit there for the worn-item substitution pass to replace.

use crate::frontend_hero::{FrontendHero, HeldItem, attachment, gfx::Items, slot_socket};
use d2r_assets::source::{AssetSource, ExtractedFolder};

fn trophy_unit(items: &Items, gfx: &[u8; 11], worn: &[(String, String)]) -> Option<String> {
    if matches!(gfx[10], 0 | 0xff) || !matches!(gfx[6], 0 | 0xff) || !matches!(gfx[7], 0 | 0xff) {
        return None;
    }
    let mut left = worn.iter().filter(|(_, location)| location == "larm");
    let (code, _) = left.next()?;
    if code != "nea" || left.next().is_some() {
        return None;
    }
    let base = items.row(code).ok()?;
    if base.type_code != "head" || base.component != Some(10) || items.component_index(code).ok()? != gfx[10] {
        return None;
    }
    items.unit_path(code).ok()
}

// The save component and the item's player animation attachment have
// different indices. Require the authored left-hand row before using it.
fn left_attachment(data: &[u8]) -> Result<(), String> {
    let root: serde_json::Value = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    let mut rows = root["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entity| entity["components"].as_array().into_iter().flatten())
        .filter(|c| c["type"] == "PlayerAttachedItemAnimationComponent")
        .flat_map(|c| c["stateMachineTable"].as_array().into_iter().flatten())
        .filter(|row| row["playerClass"] == 2 && row["attachLocation"] == 6 && row["attachLocationParam"] == 0);
    let Some(row) = rows.next() else {
        return Err("missing left-hand animation".into());
    };
    if rows.next().is_some() || !row["stateMachineFilename"].as_str().is_some_and(|p| !p.is_empty()) {
        return Err("invalid left-hand animation".into());
    }
    Ok(())
}

fn resolve_trophy(
    source: &mut ExtractedFolder,
    unit: String,
    hero: &FrontendHero,
) -> Result<HeldItem, String> {
    let data = source.read(&unit).map_err(|e| e.to_string())?;
    left_attachment(data.bytes())?;
    let models = crate::map_cows::item_models(data.bytes())?;
    let entity = source.read(&hero.entity).map_err(|e| e.to_string())?;
    let defaults = crate::weaponcast::default_transforms(entity.bytes())?;
    let slot = 6;
    let socket = slot_socket(slot)?;
    let (local, placement) = attachment(&defaults, data.bytes(), slot, hero.class_id)?;
    Ok(HeldItem {
        slot,
        unit,
        socket,
        models,
        local,
        placement,
    })
}

/// Call after applying the header colors. The caller supplies only confirmed
/// active equipment belonging to this row. Preserve all existing items on error.
pub(super) fn select_trophy(
    source: &mut ExtractedFolder,
    items: &Items,
    gfx: &[u8; 11],
    worn: &[(String, String)],
    hero: &mut FrontendHero,
) {
    if hero.class_id != 2 || hero.items.iter().any(|i| matches!(i.slot, 6 | 7)) {
        return;
    }
    let Some(unit) = trophy_unit(items, gfx, worn) else {
        return;
    };
    match resolve_trophy(source, unit, hero) {
        Ok(item) => {
            println!(
                "FRONTEND select Necromancer trophy {} at {}",
                item.unit, item.socket
            );
            hero.colors[6] = hero.colors[10];
            hero.items.push(item);
        }
        Err(e) => eprintln!("FRONTEND select Necromancer trophy omitted: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worn() -> [(String, String); 1] {
        [("nea".into(), "larm".into())]
    }

    #[test]
    fn component_ten_alone_cannot_identify_a_trophy() {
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
        let mut gfx = [0xff; 11];
        gfx[10] = items.component_index("nea").unwrap();
        assert_eq!(items.component_code(gfx[10]).unwrap(), Some("ne2"));
        assert_ne!(items.unit_path("nea").unwrap(), items.unit_path("ne2").unwrap());
        assert_eq!(
            trophy_unit(&items, &gfx, &worn()),
            Some(items.unit_path("nea").unwrap())
        );
        for (index, value) in [(6, 5), (7, 5), (10, 0xff), (10, 0), (10, 1)] {
            let mut conflict = gfx;
            conflict[index] = value;
            assert!(trophy_unit(&items, &conflict, &worn()).is_none());
        }
        for other in [
            vec![],
            vec![("ne2".into(), "larm".into())],
            vec![("nea".into(), "rarm".into())],
            [worn().to_vec(), worn().to_vec()].concat(),
        ] {
            assert!(trophy_unit(&items, &gfx, &other).is_none());
        }
        items.assets.remove("nea");
        assert!(trophy_unit(&items, &gfx, &worn()).is_none());
    }

    #[test]
    fn only_a_unique_left_hand_animation_is_accepted() {
        use serde_json::json;
        let row =
            json!({"playerClass":2,"attachLocation":6,"attachLocationParam":0,"stateMachineFilename":"test.json"});
        let accepts = |rows: Vec<serde_json::Value>| {
            let data = json!({"entities":[{"components":[{"type":"PlayerAttachedItemAnimationComponent","stateMachineTable":rows}]}]});
            left_attachment(&serde_json::to_vec(&data).unwrap()).is_ok()
        };
        assert!(accepts(vec![row.clone()]));
        assert!(!accepts(vec![row.clone(), row.clone()]));
        for (key, value) in [
            ("playerClass", json!(1)),
            ("attachLocation", json!(7)),
            ("attachLocationParam", json!(1)),
            ("stateMachineFilename", json!("")),
        ] {
            let mut invalid = row.clone();
            invalid[key] = value;
            assert!(!accepts(vec![invalid]));
        }
    }

    #[test]
    #[ignore = "requires installed game files including the Necromancer trophy rig"]
    fn installed_trophy_and_wand_share_the_select_pose() {
        use crate::frontend_hero::gfx::{decode_appearance, spec_from_appearance};
        use crate::frontend_hero::resolve_heroes;
        let game = d2r_assets::gamefiles::require();
        let mut src = ExtractedFolder::new(game.mirror()).unwrap();
        let items = Items::load(&mut src).unwrap();
        let mut gfx = [0xff; 11];
        gfx[5] = items.component_index("9bw").unwrap();
        gfx[10] = items.component_index("nea").unwrap();
        assert_eq!(gfx[10], 0x60);
        let appearance = decode_appearance(&items, "Necromancer", &gfx).unwrap();
        let spec = spec_from_appearance("Necromancer", &appearance);
        let mut hero = resolve_heroes(&mut src, &[spec]).unwrap().remove(0);
        hero.colors[10] = 0x4d;
        let base = hero.items.len();
        let mut other = hero.clone();
        other.class_id = 1;
        select_trophy(&mut src, &items, &gfx, &worn(), &mut other);
        assert_eq!(other.items.len(), base);
        select_trophy(&mut src, &items, &gfx, &worn(), &mut hero);
        select_trophy(&mut src, &items, &gfx, &worn(), &mut hero);
        assert_eq!(hero.items.len(), base + 1);
        assert!(
            hero.items
                .iter()
                .any(|i| i.slot == 5 && i.unit.ends_with("/bone_wand.json"))
        );
        let item = hero.items.iter().find(|i| i.slot == 6).unwrap();
        assert_eq!(item.unit, "data/hd/items/armor/voodoo_head/demon_head.json");
        assert_eq!(item.socket, "L_weapon_attach");
        assert_eq!(hero.colors[6], 0x4d);
        let (_, rigs) = crate::equip::skinned_item(
            &mut src,
            &item.unit,
            &item.models,
            &hero.family,
            item.slot,
            hero.class_id,
        )
        .unwrap()
        .expect("skinned trophy");
        let posed =
            crate::equip::skinned_rows(&rigs, &hero.states, &hero.family, hero.state_id, &hero.clip, 0.0)
                .unwrap();
        assert!(
            posed
                .iter()
                .any(|(_, rows)| rows.iter().any(|(_, bytes)| !bytes.is_empty()))
        );
    }
}
