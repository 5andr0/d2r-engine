//! Model part selection: a unit's `0xAC` component choices -> the HD entity part variants to draw.
//!
//! Pure (no file access, no renderer). Lane bestiaryreuse; the client registry computes a
//! [`PartSelection`] per unit, and the world renderer intersects it with the unit's installed entity
//! ([`declared_part_variants`], [`PartSelection::drawable`]) before it selects models
//! (`actor::read_actor_definition_parts`).
//!
//! SOURCE D2MOO 2eef3a65 `Monsters.cpp`:
//! - `D2Common_11069(monster, component, choice)`: the code is entry `choice` of the class's monstats2 list for
//!   the component (the `MonStatsEx` row, `DATATBLS_MonStats2CompositLinker` rule, see the catalog notes), and
//!   none (0) when `choice` is not below the list's count.
//! - In an Act II level, a class whose monstats `BaseId` is `skeleton1` or `sk_archer1` takes the code from
//!   fixed tables instead, for the components those tables cover ([`act2_table`]; the other components keep
//!   the list). An entry 0 there is no code. Act number as the `0x03` load act field, 0-based (Act II = 1).
//! - `D2Common_11070` is the same lookup without the Act II tables.
//!
//! Installed corroboration (bestiaryreuse parts1 probe, build 3.3.93847): the HD `skeleton1` entity
//! declares `des` variants for head, legs, arms and special1/2, the only code no monstats2 list of the class
//! has; `sk_archer1` declares `des` for head, legs and arms. The Act II tables are therefore taken as what
//! the client draws, not only the light radius (`D2Common_11063` reads #11069 too): HYPOTHESIS until a capture.
//!
//! Part names: the components in `COMPONENT_COLUMNS` order are the HD entity parts `head`, `torso`, `legs`,
//! `rarm`, `larm`, `rhand`, `lhand`, `shield`, `special1` ..= `special8` (Bestiary model part choices132
//! inventory; d2r-render `companion_raise_skeleton` `WARRIOR_PARTS` uses the same pairs). Installed codes and
//! entity variants are all lower case; they are compared exactly.
//!
//! Installed shape of the mapping (parts1 probe over every class with an entity):
//! - 185 listed codes are `nil` and 600 other listed codes have no part variant in the class's entity. Almost all
//!   of those 600 are for parts the entity does not declare at all (for example `fallen1` special2 `lit`): no
//!   geometry either way. A `nil` choice of a declared part draws nothing ([`PartDraw::hidden`]; classic: `nil`
//!   has no graphic); of the 275 entities only `zealot1` declares a `nil` variant (head), which then draws.
//! - 42 listed codes are not `nil` and not declared for a part the entity does declare (bestiaryreuse
//!   appearance parts3 probe): all classic elemental overlays (`skmage_*` special4 `pos` / `cld` / ...,
//!   `pantherwoman*` / `slinger*` special5 `bld`; the entity declares `lit` only). What the HD client draws for
//!   them is UNRESOLVED: [`PartDraw::undeclared`], never hidden by this module.
//! - 453 entity part variants are in no list of the class (the `des` sets above, `skeleton1` special3 `lit`,
//!   `sk_archer1` special1/2): HD-only geometry. When the component has no list at all, the part is
//!   [`PartDraw::unlisted`] and stays with the renderer's own policy (d2r-render keeps such parts at their
//!   default today, HOST POLICY); a listed component draws only its chosen code.
//!
//! UNRESOLVED, kept explicit:
//! - A choice outside its list ([`PartChoice::OutOfRange`]) gets no code in the original lookup; whether the
//!   client then draws nothing or a default is not read. The part is [`PartDraw::unknown`].
//! - An Act II remap class with no known act ([`PartChoice::ActUnknown`]): [`PartDraw::unknown`].
//! - A unit whose `0xAC` sends no components: not this module (the client marks it; what the original draws
//!   then is not in the sources read, `MONSTER_HasComponents` is absent from both D2MOO copies).
//! - Whether a declared variant is backed by installed models (Kaelan's legs are declared but absent) is the
//!   renderer's file check.

use std::collections::{BTreeMap, BTreeSet};

/// HD entity part of each component, in `COMPONENT_COLUMNS` order (module notes).
pub const COMPONENT_PARTS: [&str; 16] = [
    "head", "torso", "legs", "rarm", "larm", "rhand", "lhand", "shield", "special1", "special2", "special3", "special4",
    "special5", "special6", "special7", "special8",
];

/// `0x03` load act value of Act II (0-based).
pub const ACT_II: u8 = 1;

/// What the original lookup gives one component of one unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartChoice {
    /// The class lists no code for the component (count 0).
    Unlisted,
    /// The chosen code (`nil` included; module notes).
    Code(String),
    /// An Act II table entry 0 for an in-range choice: no code, no piece.
    Blank,
    /// The choice is not below the list's count: no code in the original lookup (UNRESOLVED draw). Also a choice
    /// inside the list but past its Act II table (`count` = the table length then), which the original reads
    /// unchecked.
    OutOfRange { choice: u8, count: u8 },
    /// The class takes the Act II tables in Act II, but the act is not known (UNRESOLVED).
    ActUnknown { choice: u8 },
}

/// One unit's choice for all 16 components.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartSelection {
    pub parts: [PartChoice; 16],
}

/// A [`PartSelection`] against what one installed entity declares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartDraw {
    /// part -> chosen code the entity declares: the selection for `actor::read_actor_definition_parts`.
    pub variants: BTreeMap<String, String>,
    /// Parts the entity declares that draw nothing for this unit: the chosen code is an undeclared `nil`, or the
    /// code is [`PartChoice::Blank`]. `None` for blank.
    pub hidden: Vec<(&'static str, Option<String>)>,
    /// Parts the entity declares whose chosen code is neither declared there nor `nil` (classic elemental
    /// overlays, module notes): what the original draws is UNRESOLVED; renderer policy.
    pub undeclared: Vec<(&'static str, String)>,
    /// Parts the entity declares for a component the class lists no code for: HD-only geometry, renderer policy.
    pub unlisted: Vec<&'static str>,
    /// Parts the entity declares whose choice is UNRESOLVED ([`PartChoice::OutOfRange`], [`PartChoice::ActUnknown`]).
    pub unknown: Vec<&'static str>,
}

impl PartSelection {
    /// `D2Common_11069` for each component (module notes). `codes` are the class's 16 monstats2 lists,
    /// `base_id` its monstats `BaseId`, `act` the 0-based act of the level, when known.
    pub fn resolve(codes: &[Vec<String>; 16], choices: &[u8; 16], base_id: &str, act: Option<u8>) -> Self {
        let table = act2_table(base_id);
        let parts = std::array::from_fn(|i| {
            let (list, choice) = (&codes[i], choices[i]);
            let at = usize::from(choice);
            if list.is_empty() {
                return PartChoice::Unlisted;
            }
            if at >= list.len() {
                return PartChoice::OutOfRange { choice, count: list.len().min(usize::from(u8::MAX)) as u8 };
            }
            match (table.and_then(|t| t[i]), act) {
                (Some(_), None) => PartChoice::ActUnknown { choice },
                (Some(fixed), Some(ACT_II)) => match fixed.get(at) {
                    Some(&"") => PartChoice::Blank,
                    Some(&code) => PartChoice::Code(code.to_owned()),
                    // The original indexes the table unchecked; no installed list is longer than its table.
                    None => PartChoice::OutOfRange { choice, count: fixed.len() as u8 },
                },
                _ => PartChoice::Code(list[at].clone()),
            }
        });
        Self { parts }
    }

    /// The chosen code of a part, when the lookup gives one.
    pub fn code(&self, part: &str) -> Option<&str> {
        let i = COMPONENT_PARTS.iter().position(|&p| p == part)?;
        match &self.parts[i] {
            PartChoice::Code(c) => Some(c),
            _ => None,
        }
    }

    /// Part -> chosen code, for every component with a code, before any entity check.
    pub fn variants(&self) -> BTreeMap<String, String> {
        COMPONENT_PARTS
            .iter()
            .zip(&self.parts)
            .filter_map(|(&p, c)| match c {
                PartChoice::Code(code) => Some((p.to_owned(), code.clone())),
                _ => None,
            })
            .collect()
    }

    /// Splits the selection by what an entity declares ([`declared_part_variants`]). Parts the entity does not
    /// declare at all appear nowhere.
    pub fn drawable(&self, declared: &BTreeSet<(String, String)>) -> PartDraw {
        let mut out = PartDraw::default();
        for (&part, choice) in COMPONENT_PARTS.iter().zip(&self.parts) {
            if !declared.iter().any(|(p, _)| p == part) {
                continue;
            }
            match choice {
                PartChoice::Code(code) if declared.contains(&(part.to_owned(), code.clone())) => {
                    out.variants.insert(part.to_owned(), code.clone());
                }
                PartChoice::Code(code) if code == "nil" => out.hidden.push((part, Some(code.clone()))),
                PartChoice::Code(code) => out.undeclared.push((part, code.clone())),
                PartChoice::Blank => out.hidden.push((part, None)),
                PartChoice::Unlisted => out.unlisted.push(part),
                PartChoice::OutOfRange { .. } | PartChoice::ActUnknown { .. } => out.unknown.push(part),
            }
        }
        out
    }
}

/// The (part, variant) pairs an HD entity JSON declares: every `UnitPartComponent` and `UnitAttachmentComponent`
/// with a `part` and a `variant` string, at any depth.
pub fn declared_part_variants(entity_json: &[u8]) -> Result<BTreeSet<(String, String)>, String> {
    let bytes = entity_json.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(entity_json);
    let root: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| format!("entity JSON: {e}"))?;
    let mut out = BTreeSet::new();
    let mut stack = vec![&root];
    while let Some(v) = stack.pop() {
        match v {
            serde_json::Value::Object(o) => {
                let kind = o.get("type").and_then(serde_json::Value::as_str);
                if matches!(kind, Some("UnitPartComponent" | "UnitAttachmentComponent")) {
                    let text = |k: &str| o.get(k).and_then(serde_json::Value::as_str).filter(|s| !s.is_empty());
                    if let (Some(part), Some(variant)) = (text("part"), text("variant")) {
                        out.insert((part.to_owned(), variant.to_owned()));
                    }
                }
                stack.extend(o.values());
            }
            serde_json::Value::Array(a) => stack.extend(a),
            _ => {}
        }
    }
    Ok(out)
}

/// One Act II table: per component, the fixed codes by choice (`""` = no code), or `None` for the list.
pub type Act2Table = [Option<&'static [&'static str]>; 16];

const SK_HD: &[&str] = &["lit", "lit", "des", "des", "hvy", "hvy", "hvy"];
const LIT_MED_HVY: &[&str] = &["lit", "med", "hvy"];
const LIT_DES_HVY: &[&str] = &["lit", "des", "hvy"];
const SK_RH: &[&str] = &["axe", "axe", "fla", "fla", "hax", "hax", "mac", "mac", "scm", "scm"];
const SK_SH: &[&str] = &["", "buc", "lrg", "kit", "sml"];
const SK_SPECIAL: &[&str] = &["", "", "", "", "", "", "", "", "", "lit", "des", "hvy"];
const ARCHER_LH: &[&str] = &["sbw", ""];
const ARCHER_SPECIAL: &[&str] = &["", "", "", "", "", "", "", "", "lit", "des", "hvy"];

/// D2MOO `D2Common_11069` Act II component tables for `skeleton1` and `sk_archer1`, the
/// four-character codes read as text; `None` = the component keeps its list.
const ACT2_SKELETON1: Act2Table = [
    Some(SK_HD),
    Some(LIT_MED_HVY),
    Some(LIT_DES_HVY),
    Some(LIT_DES_HVY),
    Some(LIT_DES_HVY),
    Some(SK_RH),
    None,
    Some(SK_SH),
    Some(SK_SPECIAL),
    Some(SK_SPECIAL),
    None,
    None,
    None,
    None,
    None,
    None,
];
const ACT2_SK_ARCHER1: Act2Table = [
    Some(LIT_DES_HVY),
    Some(LIT_MED_HVY),
    Some(LIT_DES_HVY),
    Some(LIT_DES_HVY),
    Some(LIT_DES_HVY),
    None,
    Some(ARCHER_LH),
    None,
    Some(ARCHER_SPECIAL),
    Some(ARCHER_SPECIAL),
    None,
    None,
    None,
    None,
    None,
    None,
];

/// The Act II table of a class by its monstats `BaseId` (module notes).
pub fn act2_table(base_id: &str) -> Option<&'static Act2Table> {
    if base_id.eq_ignore_ascii_case("skeleton1") {
        Some(&ACT2_SKELETON1)
    } else if base_id.eq_ignore_ascii_case("sk_archer1") {
        Some(&ACT2_SK_ARCHER1)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    //! Authored lists and entities; installed checks are in the catalog's ignored installed test.

    use super::*;

    fn lists(cells: &[(usize, &[&str])]) -> [Vec<String>; 16] {
        let mut out: [Vec<String>; 16] = Default::default();
        for &(i, codes) in cells {
            out[i] = codes.iter().map(|c| c.to_string()).collect();
        }
        out
    }

    fn choices(cells: &[(usize, u8)]) -> [u8; 16] {
        let mut out = [0u8; 16];
        for &(i, c) in cells {
            out[i] = c;
        }
        out
    }

    fn code(c: &str) -> PartChoice {
        PartChoice::Code(c.into())
    }

    #[test]
    fn choices_index_the_class_lists() {
        // fallen1-shaped lists: torso, three weapons, nil + three shields, two special1 codes.
        let l = lists(&[(1, &["lit"]), (5, &["ssd", "clb", "axe"]), (7, &["nil", "sml", "buc", "tch"]), (8, &["lit", "med"])]);
        let s = PartSelection::resolve(&l, &choices(&[(5, 2), (7, 0), (8, 1)]), "fallen1", Some(0));
        assert_eq!((&s.parts[1], &s.parts[5], &s.parts[7], &s.parts[8]), (&code("lit"), &code("axe"), &code("nil"), &code("med")));
        assert_eq!(s.parts[0], PartChoice::Unlisted);
        assert_eq!((s.code("rhand"), s.code("head"), s.code("nope")), (Some("axe"), None, None));
        let v = s.variants();
        assert_eq!(v.get("shield").map(String::as_str), Some("nil"));
        assert_eq!(v.len(), 4);
        // Out of range: no code. Act does not matter for a class without Act II tables.
        let s = PartSelection::resolve(&l, &choices(&[(5, 3), (8, 7)]), "fallen1", None);
        assert_eq!((&s.parts[5], &s.parts[8]), (&PartChoice::OutOfRange { choice: 3, count: 3 }, &PartChoice::OutOfRange { choice: 7, count: 2 }));
        assert_eq!(s.parts[1], code("lit"));
    }

    #[test]
    fn act2_tables_replace_the_lists_for_skeleton_bases() {
        // skeleton1-shaped lists (installed values).
        let l = lists(&[
            (0, &["lit", "lit", "lit", "med", "hvy", "hvy", "hvy"]),
            (1, &["lit", "med", "hvy"]),
            (5, &["axe", "fla", "hax", "hax", "hax", "mac", "mac", "mac", "scm", "scm"]),
            (7, &["nil", "buc", "lrg", "kit", "sml"]),
            (8, &["nil", "nil", "nil", "nil", "nil", "nil", "nil", "nil", "nil", "lit", "med", "hvy"]),
        ]);
        let c = choices(&[(0, 2), (1, 1), (5, 2), (7, 0), (8, 10)]);
        let act1 = PartSelection::resolve(&l, &c, "skeleton1", Some(0));
        assert_eq!([&act1.parts[0], &act1.parts[1], &act1.parts[5], &act1.parts[7], &act1.parts[8]], [&code("lit"), &code("med"), &code("hax"), &code("nil"), &code("med")]);
        let act2 = PartSelection::resolve(&l, &c, "Skeleton1", Some(ACT_II));
        assert_eq!([&act2.parts[0], &act2.parts[1], &act2.parts[5], &act2.parts[7], &act2.parts[8]], [&code("des"), &code("med"), &code("fla"), &PartChoice::Blank, &code("des")]);
        assert_eq!(act2.parts[6], PartChoice::Unlisted, "lhand: no table and no list");
        // Unknown act: every component with a table is unresolved, the rest keep the list.
        let unknown = PartSelection::resolve(&l, &c, "skeleton1", None);
        assert_eq!(unknown.parts[0], PartChoice::ActUnknown { choice: 2 });
        assert_eq!(unknown.parts[2], PartChoice::Unlisted);
        // The range check comes first.
        let past = PartSelection::resolve(&l, &choices(&[(1, 3)]), "skeleton1", Some(ACT_II));
        assert_eq!(past.parts[1], PartChoice::OutOfRange { choice: 3, count: 3 });
        // A list longer than its Act II table: past the table is unresolved too.
        let long = lists(&[(1, &["lit", "med", "hvy", "lit", "med"])]);
        let s = PartSelection::resolve(&long, &choices(&[(1, 4)]), "skeleton1", Some(ACT_II));
        assert_eq!(s.parts[1], PartChoice::OutOfRange { choice: 4, count: 3 });
        // sk_archer1: lhand from the table, rhand from the list.
        let a = lists(&[(5, &["xyz"]), (6, &["sbw"])]);
        let s = PartSelection::resolve(&a, &[0; 16], "sk_archer1", Some(ACT_II));
        assert_eq!((&s.parts[5], &s.parts[6]), (&code("xyz"), &code("sbw")));
        assert!(act2_table("skeleton2").is_none(), "keyed by BaseId, not Id");
    }

    #[test]
    fn entity_declarations_split_the_selection() {
        let entity = br#"{"entities":[
            {"name":"u","type":"Entity","components":[{"type":"UnitRootComponent"}]},
            {"name":"head_lit","type":"Entity","components":[{"type":"UnitPartComponent","part":"head","variant":"lit"},{"type":"ModelDefinitionComponent","filename":"h.model","visibleLayers":1}]},
            {"name":"head_des","type":"Entity","components":[{"type":"UnitPartComponent","part":"head","variant":"des"}]},
            {"name":"torso","type":"Entity","components":[{"type":"UnitPartComponent","part":"torso","variant":"lit"}]},
            {"name":"sh","type":"Entity","components":[{"type":"UnitAttachmentComponent","filename":"buc.json","part":"shield","variant":"buc"}]},
            {"name":"s1","type":"Entity","components":[{"type":"UnitPartComponent","part":"special1","variant":"lit"}]},
            {"name":"s3","type":"Entity","components":[{"type":"UnitPartComponent","part":"special3","variant":"lit"}]},
            {"name":"x","type":"Entity","components":[{"type":"UnitPartComponent","part":"","variant":"lit"}]}]}"#;
        let declared = declared_part_variants(entity).unwrap();
        assert_eq!(declared.len(), 6, "{declared:?}");
        assert!(declared.contains(&("shield".into(), "buc".into())), "attachments declare too");
        let l = lists(&[(0, &["lit", "med"]), (1, &["lit"]), (5, &["axe"]), (7, &["nil", "buc"]), (8, &["nil", "lit"])]);
        let s = PartSelection::resolve(&l, &choices(&[(0, 1), (7, 1), (8, 0)]), "x", Some(0));
        let d = s.drawable(&declared);
        let want: BTreeMap<String, String> = [("shield", "buc"), ("torso", "lit")].into_iter().map(|(a, b)| (a.into(), b.into())).collect();
        assert_eq!(d.variants, want);
        assert_eq!(d.hidden, vec![("special1", Some("nil".into()))]);
        assert_eq!(d.undeclared, vec![("head", "med".to_string())], "a code the entity lacks is not hidden");
        assert_eq!((d.unlisted, d.unknown), (vec!["special3"], vec![]), "rhand axe: the entity has no rhand at all");
        let past = PartSelection::resolve(&l, &choices(&[(0, 5)]), "x", Some(0)).drawable(&declared);
        assert_eq!(past.unknown, vec!["head"]);
        assert!(declared_part_variants(b"not json").is_err());
        assert_eq!(declared_part_variants(b"\xEF\xBB\xBF{}").unwrap().len(), 0);
    }
}
