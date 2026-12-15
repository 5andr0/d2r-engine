//! Source palette selection shared by the Bestiary preview and its Coloring controls.
use crate::{modifiers::Rank, Entry, EntryKind, Tables};

const BASE_SELECTOR: u8 = 2;
const RANDOM_START: u8 = 9;
const SELECTOR_LIMIT: u8 = 30;
/// Raw faces of the elite color roll: `% 30` starting at RANDOM_START.
pub const RAW_FACES: u8 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub selector: u8,
    /// Only encounters whose palette comes from the random branch can expose a picker.
    pub random_default: Option<u8>,
}

#[derive(Clone, Copy)]
struct Input {
    class_id: u32,
    trans_lvl: u8,
    elite: bool,
    no_unique_shift: bool,
    class_override: u8,
    named_override: u8,
}

/// Some base catalogue entries represent the named encounter itself.
pub(crate) fn dedicated_superunique(t: &Tables, row: usize) -> Option<usize> {
    let id = t.monstats.get(row, "Id");
    let dedicated = matches!(id, "griswold" | "radament" | "nihlathakboss")
        || t.monstats.get(row, "BaseId") == "ancientbarb1";
    if dedicated { t.superuniques.find("Class", id) } else { None }
}

pub fn select_encounter(
    tables: &Tables,
    monster: &str,
    rank: Rank,
    difficulty: usize,
    named_row: Option<usize>,
    requested: Option<u8>,
) -> Option<Selection> {
    let ms = &tables.monstats;
    let row = ms.find("Id", monster)?;
    let class_id = ms.get(row, "*hcIdx").parse().ok()?;
    let column = ["Utrans", "Utrans(N)", "Utrans(H)"][difficulty.min(2)];
    let ms2 = &tables.monstats2;
    let ex = ms.get(row, "MonStatsEx");
    let extra = ms2.find("Id", if ex.is_empty() { ms.get(row, "Id") } else { ex })?;
    let su = &tables.superuniques;
    let named = named_row
        .filter(|&i| su.get(i, "Class").eq_ignore_ascii_case(monster))
        .or_else(|| if rank == Rank::Unique { dedicated_superunique(tables, row) } else { None });
    choose(
        Input {
            class_id,
            trans_lvl: ms.get(row, "TransLvl").parse().unwrap_or_default(),
            elite: matches!(rank, Rank::Champion | Rank::Unique),
            no_unique_shift: ms2.flag(extra, "noUniqueShift"),
            class_override: ms2.get(extra, column).parse().unwrap_or_default(),
            named_override: named
                .and_then(|i| su.get(i, column).parse().ok())
                .unwrap_or_default(),
        },
        requested,
    )
}

fn choose(input: Input, requested: Option<u8>) -> Option<Selection> {
    let fixed = if input.named_override != 0 {
        input.named_override
    } else {
        input.class_override
    };
    if fixed != 0 {
        // A class-level 255 uses the original relation-dependent summon path. These
        // spawn-time relations are outside a Bestiary preview. Named 255 is a normal
        // exceeding-range value and reaches the normal clamping step.
        if (input.named_override == 0 && fixed == 255)
            || (fixed == 1 && !matches!(input.class_id, 363 | 364))
        {
            return None;
        }
        return Some(Selection {
            selector: clamped(fixed),
            random_default: None,
        });
    }
    if input.elite && !input.no_unique_shift {
        // A Bestiary model has neither an encounter unit ID nor a network name seed.
        // Use the stable installed class ID as its preview ID, with preview seed 0.
        // Every offered choice is reachable by the original spawn calculation.
        let default = rolled_selector(input.class_id, 0);
        let selector = requested
            .filter(|selector| is_random_choice(*selector))
            .unwrap_or(default);
        return Some(Selection {
            selector,
            random_default: Some(default),
        });
    }
    let selector = if input.trans_lvl < 8 {
        BASE_SELECTOR + input.trans_lvl
    } else {
        BASE_SELECTOR
    };
    Some(Selection {
        selector,
        random_default: None,
    })
}

fn clamped(selector: u8) -> u8 {
    if selector < SELECTOR_LIMIT {
        selector
    } else {
        BASE_SELECTOR
    }
}

fn rolled_selector(unit_id: u32, seed: u16) -> u8 {
    let advanced = unit_id
        .wrapping_add(u32::from(seed))
        .wrapping_mul(0x6ac6_90c5)
        .wrapping_add(666);
    clamped((advanced % u32::from(RAW_FACES)) as u8 + RANDOM_START)
}

/// How many of the raw roll faces land on `selector` after clamping (9 for the fallback 2).
pub fn raw_faces(selector: u8) -> u8 {
    (0..RAW_FACES).filter(|roll| clamped(roll + RANDOM_START) == selector).count() as u8
}

fn is_random_choice(selector: u8) -> bool {
    selector == BASE_SELECTOR || (RANDOM_START..SELECTOR_LIMIT).contains(&selector)
}

pub fn choices() -> impl Iterator<Item = u8> {
    std::iter::once(BASE_SELECTOR).chain(RANDOM_START..SELECTOR_LIMIT)
}

/// Boss Coloring is useful only when the difficulty picker changes the preview palette.
pub fn difficulty_coloring(tables: &Tables, entry: &Entry, rank: Rank) -> Option<bool> {
    let id = tables.monstats.get(entry.row, "Id");
    if !(entry.kind == EntryKind::SuperUnique || entry.boss || entry.prime_evil || id == "baalthrone"
        || dedicated_superunique(tables, entry.row).is_some()) {
        return None;
    }
    // These three renderer encounters always bind the authored Hell variant.
    if matches!(id, "uberandariel" | "diabloclone" | "uberdiablo") {
        return Some(false);
    }
    let palettes = [0, 1, 2].map(|difficulty|
        select_encounter(tables, id, rank, difficulty, entry.su_row, None).map(|s| s.selector));
    Some(palettes[0] != palettes[1] || palettes[1] != palettes[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        Input {
            class_id: 38,
            trans_lvl: 0,
            elite: false,
            no_unique_shift: false,
            class_override: 0,
            named_override: 0,
        }
    }

    #[test]
    fn elite_selector_order_reachability_and_identity() {
        let ghost = input();
        assert_eq!(
            choose(ghost, Some(21)),
            Some(Selection {
                selector: 2,
                random_default: None
            })
        );
        let elite = Input {
            elite: true,
            ..ghost
        };
        assert_eq!(
            choose(elite, None),
            Some(Selection {
                selector: 15,
                random_default: Some(15)
            })
        );
        assert_eq!(choose(elite, Some(29)).unwrap().selector, 29);
        assert_eq!(choose(elite, Some(8)).unwrap().selector, 15);
        assert_eq!(choose(elite, Some(30)).unwrap().selector, 15);
        let defiler = Input {
            no_unique_shift: true,
            trans_lvl: 2,
            ..elite
        };
        assert_eq!(
            choose(defiler, Some(21)),
            Some(Selection {
                selector: 4,
                random_default: None
            })
        );
        let class = Input {
            class_override: 7,
            ..elite
        };
        assert_eq!(
            choose(class, Some(21)),
            Some(Selection {
                selector: 7,
                random_default: None
            })
        );
        let named = Input {
            named_override: 29,
            ..class
        };
        assert_eq!(
            choose(named, Some(21)),
            Some(Selection {
                selector: 29,
                random_default: None
            })
        );
        let named_unshifted = Input {
            named_override: 30,
            ..defiler
        };
        assert_eq!(
            choose(named_unshifted, None),
            Some(Selection {
                selector: 2,
                random_default: None
            })
        );
        let actual: std::collections::BTreeSet<_> =
            (0..=255).map(|seed| rolled_selector(38, seed)).collect();
        assert_eq!(actual, choices().collect());
        assert_eq!(raw_faces(BASE_SELECTOR), 9);
        assert!((RANDOM_START..SELECTOR_LIMIT).all(|selector| raw_faces(selector) == 1));
        assert_eq!(choices().map(|selector| u32::from(raw_faces(selector))).sum::<u32>(), u32::from(RAW_FACES));
        assert_eq!([0, 1, 3, 4, 5, 6, 7, 8].into_iter().chain(SELECTOR_LIMIT..=255).map(raw_faces).sum::<u8>(), 0);
    }

    #[test]
    fn relation_dependent_appearance_requires_retail_owner_context() {
        assert_eq!(
            choose(
                Input {
                    class_override: 255,
                    ..input()
                },
                None
            ),
            None
        );
        assert_eq!(
            choose(
                Input {
                    class_override: 255,
                    named_override: 11,
                    ..input()
                },
                None
            )
            .unwrap()
            .selector,
            11
        );
        assert_eq!(
            choose(
                Input {
                    trans_lvl: 8,
                    ..input()
                },
                None
            )
            .unwrap()
            .selector,
            2
        );
    }

}
