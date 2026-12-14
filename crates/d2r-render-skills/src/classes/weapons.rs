//! Resolve installed equipment and weapon family bindings for hero skills.

use super::{excel_rows, skill_clip, AssetSource, BTreeMap, HeroClass, HeroEquipment};
use crate::weaponcast::WEAPONS_TXT;
use std::collections::BTreeSet;
use serde_json::Value;

const ITEMS_TYPES: &str = "data/global/excel/itemtypes.txt";
const ARMOR: &str = "data/global/excel/armor.txt";

#[derive(Debug, PartialEq)]
pub(super) struct WeaponPreview {
    pub(super) name: String,
    pub(super) code: String,
    pub(super) family: String,
    pub(super) offhand: Option<(String, String)>,
}

#[derive(Default)]
pub(super) struct WeaponPreviews {
    pub(super) by_type: BTreeMap<String, WeaponPreview>,
    pub(super) sequences: BTreeMap<u32, WeaponPreview>,
    pub(super) equipped: BTreeMap<u32, HeroEquipment>,
}

type Row = BTreeMap<String, String>;
type Equivalences = BTreeMap<String, [String; 2]>;

fn text<'a>(row: &'a Row, column: &str) -> &'a str {
    row.get(column).map(|v| v.trim()).unwrap_or("")
}

pub(super) fn required_type(skill: &Row) -> Option<&str> {
    if !matches!(text(skill, "anim"), "A1" | "TH") {
        return None;
    }
    if ["itypea2", "itypea3", "itypeb1", "itypeb2", "itypeb3", "etypea1", "etypea2"].into_iter().any(|column| !text(skill, column).is_empty()) {
        return None;
    }
    let required = text(skill, "itypea1");
    matches!(required, "miss" | "jave" | "h2h" | "h2h2" | "mele" | "knif" | "spea").then_some(required)
}

fn inherits<'a>(mut candidate: Vec<&'a str>, requested: &str, types: &'a Equivalences) -> bool {
    let mut checked = BTreeSet::new();
    while let Some(t) = candidate.pop() {
        if t == requested {
            return true;
        }
        if !t.is_empty() && checked.insert(t) {
            if let Some(equivalent) = types.get(t) {
                candidate.extend(equivalent.iter().map(String::as_str));
            }
        }
    }
    false
}

fn matches_type(weapon: &Row, requested: &str, types: &Equivalences) -> bool {
    inherits(vec![text(weapon, "type"), text(weapon, "type2")], requested, types)
}

fn level_one(weapon: &Row) -> bool {
    text(weapon, "spawnable") == "1"
        && text(weapon, "levelreq").parse::<u32>().is_ok_and(|level| level <= 1)
}

fn equipable(item: &Row, stats: &Row) -> bool {
    level_one(item) && !text(item, "code").is_empty()
        && [("reqstr", "str"), ("reqdex", "dex")].iter().all(|(field, stat)| {
            let minimum = text(item, field);
            minimum.is_empty() || minimum.parse::<u32>().ok()
                .zip(text(stats, stat).parse::<u32>().ok())
                .is_some_and(|(required, base)| required <= base)
        })
}

pub(super) fn equipped_type(skill: &Row) -> Option<&str> {
    let kind = text(skill, "itypea1");
    if text(skill, "passive") == "1" || ["itypea2", "itypea3", "itypeb1", "itypeb2", "itypeb3",
        "etypea1", "etypea2", "etypeb1", "etypeb2"].iter().any(|column| !text(skill, column).is_empty()) {
        return None;
    }
    match (text(skill, "charclass"), text(skill, "anim"), kind) {
        ("ama", "A1", "miss" | "spea") | ("ama", "TH", "jave") | ("ama", "SQ", "spea")
        | ("pal", "S1" | "SC", "shld") => Some(kind),
        ("nec", "A1", "knif") if text(skill, "*Id") == "73" => Some(kind),
        _ => None,
    }
}

fn paladin_hammer(skill: &Row) -> bool {
    text(skill, "*Id") == "112" && text(skill, "charclass") == "pal"
        && text(skill, "anim") == "SC" && text(skill, "leftskill") == "1"
}

fn starter<'a>(items: &'a [&Row], stats: &Row, slot: &str) -> Option<&'a Row> {
    for i in 1..=10 {
        if text(stats, &format!("item{i}loc")) == slot {
            let code = text(stats, &format!("item{i}"));
            return items.iter().copied().find(|item| text(item, "code") == code);
        }
    }
    None
}

fn production_equipment(
    skill: &Row, stats: &Row, weapons: &[&Row], armor: &[&Row], types: &Equivalences,
) -> Option<HeroEquipment> {
    let kind = if paladin_hammer(skill) { "shld" } else { equipped_type(skill)? };
    let (main, off) = if kind == "shld" {
        let main = starter(weapons, stats, "rarm").filter(|item| text(item, "2handed") != "1")?;
        let shield = starter(armor, stats, "larm").filter(|item| matches_type(item, kind, types))?;
        (main, Some(shield))
    } else {
        // The authored spear attack family is two-handed. Javelins also inherit spea
        // in itemtypes.txt, so take a direct spear row for these practice loadouts.
        let direct = if kind == "miss" { "bow" } else { kind };
        let valid = |item: &&Row| text(item, "type") == direct && matches_type(item, kind, types);
        let main = starter(weapons, stats, "rarm").filter(valid)
            .or_else(|| weapons.iter().copied().find(valid))?;
        (main, None)
    };
    let family = solo_family(main);
    (!family.is_empty()).then(|| HeroEquipment {
        main_hand: Some(text(main, "code").to_owned()),
        off_hand: off.map(|item| text(item, "code").to_owned()),
        family: family.to_owned(),
    })
}

fn preview(primary: &Row, family: &str, secondary: Option<&Row>) -> Option<WeaponPreview> {
    let code = text(primary, "code");
    if family.is_empty() || code.is_empty() {
        return None;
    }
    Some(WeaponPreview {
        name: text(primary, "name").into(),
        code: code.into(),
        family: family.into(),
        offhand: secondary.map(|item| (text(item, "name").into(), text(item, "code").into())),
    })
}

fn solo_family(weapon: &Row) -> &str {
    let column = if text(weapon, "2handed") == "1" { "2handedwclass" } else { "wclass" };
    text(weapon, column)
}

fn first_eligible(required: &str, weapons: &[Row], types: &Equivalences) -> Option<WeaponPreview> {
    weapons.iter().filter(|weapon| level_one(weapon) && matches_type(weapon, required, types))
        .find_map(|weapon| preview(weapon, solo_family(weapon), None))
}

// Legacy COMPOSIT_GetWeaponClassCode, checked against the installed HD sequence family tokens.
// The first family is from the skill's primary weapon. The animation preview needs no game inventory.
fn dual_family(class: &str, primary: &Row, secondary: &Row) -> Option<&'static str> {
    if [primary, secondary].iter().any(|item| text(item, "2handed") == "1" || text(item, "code").is_empty()) {
        return None;
    }
    match (class, text(primary, "wclass"), text(secondary, "wclass")) {
        ("bar", "1hs", "1hs") => Some("1ss"),
        ("bar", "1hs", "1ht") => Some("1js"),
        ("bar", "1ht", "1hs") => Some("1st"),
        ("bar", "1ht", "1ht") => Some("1jt"),
        ("ass", "ht1", "ht1") => Some("ht2"),
        _ => None,
    }
}

fn sequence_preview(skill: &Row, id: u32, states: &Value, class: &str, weapons: &[&Row], types: &Equivalences) -> Option<WeaponPreview> {
    let primary_type = text(skill, "itypea1");
    if text(skill, "anim") != "SQ" || text(skill, "passive") == "1" || primary_type.is_empty()
        || skill_clip(states, id, "SQ").is_ok()
        || ["itypea2", "itypea3", "itypeb2", "itypeb3", "etypeb1", "etypeb2"]
            .iter().any(|column| !text(skill, column).is_empty())
    {
        return None;
    }
    let mut own: Vec<_> = states["states"].as_array()?.iter()
        .filter(|state| state["skillIndex"].as_u64() == Some(u64::from(id)))
        .collect();
    own.sort_by_key(|state| state["stepIndex"].as_u64());
    if own.is_empty() || own.iter().enumerate().any(|(step, state)| state["stepIndex"].as_u64() != Some(step as u64)) {
        return None;
    }
    let complete_family = |family: &str| {
        own.iter().all(|state| {
            state["animationBindings"][family].as_array().is_some_and(|clips| {
                clips.len() == 1 && clips[0].as_str().is_some_and(|clip| !clip.is_empty())
            })
        })
    };
    let primary = weapons.iter().copied().filter(|item| {
        matches_type(item, primary_type, types)
            && !["etypea1", "etypea2"].iter().any(|column| {
                let excluded = text(skill, column);
                !excluded.is_empty() && matches_type(item, excluded, types)
            })
    });
    let secondary_type = text(skill, "itypeb1");
    match (text(skill, "weapsel"), secondary_type) {
        ("" | "0", "") => primary
            .filter(|item| complete_family(solo_family(item)))
            .find_map(|item| preview(item, solo_family(item), None)),
        ("3", kind) if !kind.is_empty() => {
            let secondary: Vec<_> = weapons.iter().copied().filter(|item| matches_type(item, kind, types)).collect();
            for first in primary {
                for second in &secondary {
                    if let Some(family) = dual_family(class, first, second).filter(|family| complete_family(family)) {
                        return preview(first, family, Some(second));
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Installed starter items or eligible level-one practice equipment.
pub(super) fn preview_weapons(
    source: &mut dyn AssetSource,
    skills: &[Row],
    class: &HeroClass,
    stats: &Row,
    states: &Value,
) -> Result<WeaponPreviews, String> {
    let class_skills: Vec<_> = skills.iter().filter(|skill| text(skill, "charclass") == class.code).collect();
    let required: BTreeSet<_> = class_skills.iter().filter_map(|skill| required_type(skill)).collect();
    let sequences = class_skills.iter().copied().filter_map(|skill| {
        let id = text(skill, "*Id").parse().ok()?;
        (text(skill, "anim") == "SQ" && !text(skill, "itypea1").is_empty()).then_some((id, skill))
    }).collect::<Vec<_>>();
    let production = class_skills.iter().copied().filter(|skill| equipped_type(skill).is_some() || paladin_hammer(skill)).collect::<Vec<_>>();
    if required.is_empty() && sequences.is_empty() && production.is_empty() {
        return Ok(WeaponPreviews::default());
    }
    let types: Equivalences = excel_rows(source, ITEMS_TYPES).map_err(|e| e.to_string())?.into_iter().filter_map(|row| {
        Some((row.get("Code")?.clone(), ["Equiv1", "Equiv2"].map(|column| text(&row, column).to_owned())))
    }).collect();
    let weapons = excel_rows(source, WEAPONS_TXT).map_err(|e| e.to_string())?;
    let by_type = required.into_iter()
        .filter_map(|required| first_eligible(required, &weapons, &types).map(|weapon| (required.to_owned(), weapon)))
        .collect();
    let equipable_weapons: Vec<_> = weapons.iter().filter(|item| equipable(item, stats)).collect();
    let armor = if production.iter().any(|skill| equipped_type(skill) == Some("shld") || paladin_hammer(skill)) {
        excel_rows(source, ARMOR).map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    let equipable_armor: Vec<_> = armor.iter().filter(|item| equipable(item, stats)).collect();
    let sequences = sequences.into_iter()
        .filter_map(|(id, skill)| sequence_preview(skill, id, states, &class.code, &equipable_weapons, &types).map(|loadout| (id, loadout)))
        .collect();
    let equipped = production.into_iter().filter_map(|skill| {
        let id = text(skill, "*Id").parse().ok()?;
        Some((id, production_equipment(skill, stats, &equipable_weapons, &equipable_armor, &types)?))
    }).collect();
    Ok(WeaponPreviews { by_type, sequences, equipped })
}

/// Keep the existing skill/state resolvers. Present the preview equipment family in their input binding slot.
pub(super) fn state_view(states: &Value, family: &str) -> Value {
    if let Some(class) = crate::weaponcast::WeaponClass::from_token(family) {
        return crate::weaponcast::view_as_hth(states, class);
    }
    let mut view = states.clone();
    if let Some(list) = view["states"].as_array_mut() {
        for state in list {
            let matching = state["animationBindings"][family].clone();
            if let Some(bindings) = state["animationBindings"].as_object_mut() {
                bindings.remove("hth");
                if matching.as_array().is_some_and(|clips| clips.len() == 1) {
                    bindings.insert("hth".to_owned(), matching);
                }
            }
        }
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(fields: &[(&str, &str)]) -> Row {
        fields.iter().map(|&(field, value)| (field.to_owned(), value.to_owned())).collect()
    }

    #[test]
    fn class_weapon_uses_installed_type_ancestry_and_preferred_family() {
        let types = BTreeMap::from([("demo-bow".into(), ["demo-missile".into(), String::new()])]);
        let weapons = [
            row(&[("spawnable", "1"), ("levelreq", "12"), ("type", "demo-bow"), ("code", "advanced")]),
            row(&[("spawnable", "1"), ("levelreq", "0"), ("type", "demo-bow"), ("2handed", "1"), ("wclass", "base"), ("2handedwclass", "other"), ("code", "test")]),
        ];
        let weapon = first_eligible("demo-missile", &weapons, &types).unwrap();
        assert_eq!((weapon.code.as_str(), weapon.family.as_str()), ("test", "other"));
    }

    #[test]
    fn dual_sequence_uses_ordered_eligible_items_and_a_complete_state_family() {
        let skill = row(&[("anim", "SQ"), ("weapsel", "3"), ("itypea1", "mele"), ("itypeb1", "mele")]);
        let swing = row(&[("code", "axe"), ("type", "mele"), ("wclass", "1hs")]);
        let thrust = row(&[("code", "dagger"), ("type", "mele"), ("wclass", "1ht")]);
        let types = BTreeMap::new();
        let mut states = json!({"states": [
            {"skillIndex": 1, "stepIndex": 0, "animationBindings": {"1ss": ["swing"], "1js": ["start"], "1st": ["reverse"]}},
            {"skillIndex": 1, "stepIndex": 1, "animationBindings": {"1js": ["follow"], "1st": ["reverse_follow"]}}
        ]});
        let loadout = sequence_preview(&skill, 1, &states, "bar", &[&swing, &thrust], &types).unwrap();
        assert_eq!(loadout.family, "1js");
        assert_eq!(loadout.code, "axe");
        assert_eq!(loadout.offhand.unwrap().1, "dagger");
        assert_eq!(dual_family("bar", &thrust, &swing), Some("1st"));
        states["states"][1]["stepIndex"] = json!(2);
        assert!(sequence_preview(&skill, 1, &states, "bar", &[&swing, &thrust], &types).is_none());
    }
}
