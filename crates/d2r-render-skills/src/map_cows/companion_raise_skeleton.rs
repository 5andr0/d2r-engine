use super::{BTreeMap, D2Seed, UnitKind};
use d2r_assets::actor::{ActorDefinition, read_actor_definition, read_actor_definition_parts};

#[cfg(test)]
#[path = "companion_raise_skeleton_tests.rs"]
mod tests;

// Do31 orders these differently from the monster's 16 component slots.
const WARRIOR_PARTS: [(usize, &str); 9] = [
    (0, "head"),
    (7, "shield"),
    (1, "torso"),
    (8, "special1"),
    (9, "special2"),
    (2, "legs"),
    (3, "rarm"),
    (4, "larm"),
    (5, "rhand"),
];
const VARIANTS: [[u8; 9]; 11] = [
    [0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 1, 0, 0, 0, 0, 0, 0, 1],
    [0, 1, 0, 0, 0, 0, 0, 1, 1],
    [1, 1, 0, 0, 0, 0, 1, 1, 2],
    [1, 1, 0, 0, 0, 0, 1, 1, 2],
    [1, 1, 1, 0, 0, 1, 1, 1, 3],
    [2, 2, 1, 0, 0, 1, 1, 1, 3],
    [2, 2, 1, 0, 0, 1, 1, 2, 4],
    [2, 3, 1, 0, 0, 1, 2, 2, 4],
    [2, 3, 1, 0, 0, 1, 2, 2, 4],
];

fn variants(mastery: u8) -> [u8; 9] {
    // Missing passive state uses one. A present state supplies modifierlist_level.
    VARIANTS[usize::from(mastery.clamp(1, 10))]
}

/// Identify the immutable body from this actor's own slots, including retired actors.
/// Shield selection is independent and remains on the individual attachment.
pub(in crate::map_cows) fn body_tier(actor: &super::units::Unit) -> u8 {
    let mage = actor.monstats == "necromage";
    if !mage && actor.monstats != "necroskeleton" { return 0; }
    [0, 2, 3, 4, 6, 7, 8, 9].into_iter().find(|&tier| {
        WARRIOR_PARTS.into_iter().zip(variants(tier))
            .all(|((slot, _), code)| slot == 7 || (mage && slot == 5) || actor.components[slot] == code)
    }).unwrap_or(0)
}

pub(in crate::map_cows) fn apply_components(
    components: &mut [u8; 16],
    mastery: u8,
    owner: &mut D2Seed,
    shield_roll: Option<u32>,
) {
    let write_shield = shield_roll.is_some_and(|chance| owner.roll_limited(100) < chance);
    for ((slot, _), variant) in WARRIOR_PARTS.into_iter().zip(variants(mastery)) {
        if slot != 7 || write_shield {
            components[slot] = variant;
        }
    }
}

pub(super) fn body_definition(
    kind: &UnitKind,
    entity: &[u8],
    mastery: u8,
) -> Result<ActorDefinition, String> {
    // Keep HD-only geometry at the actor's default. Map the Do31 body and weapon
    // components through the installed MonStats2 choices; the shield is drawn per unit.
    let default = read_actor_definition(entity, "lit").map_err(|e| e.to_string())?;
    let mut selected: BTreeMap<_, _> = default
        .models
        .iter()
        .filter(|m| !m.part.is_empty())
        .map(|m| (m.part.clone(), m.variant.clone()))
        .collect();
    selected.remove("shield");
    for ((slot, part), variant) in WARRIOR_PARTS.into_iter().zip(variants(mastery)) {
        if slot == 7 || (slot == 5 && kind.monstats == "necromage") {
            continue;
        }
        let code = kind
            .components
            .get(slot)
            .and_then(|v| v.get(usize::from(variant)))
            .ok_or_else(|| format!("missing {} MonStats2 component {part}", kind.monstats))?;
        selected.insert(part.into(), code.clone());
    }
    read_actor_definition_parts(entity, &selected).map_err(|e| e.to_string())
}

pub(super) fn apply_mage(components: &mut [u8;16], mastery: u8, owner: &mut D2Seed, preferred: Option<u8>) {
    for ((slot, _), variant) in WARRIOR_PARTS.into_iter().zip(variants(mastery)) {
        if !matches!(slot, 5 | 7) { components[slot] = variant; }
    }
    let element = preferred.unwrap_or_else(|| owner.roll_limited(4) as u8);
    components[11] = element;
    components[12] = element;
}
