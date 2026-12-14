//! Chronicle catalogue queries over caller-supplied progress.

use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Unique,
    Set,
    Runeword,
}

impl Kind {
    pub const fn index(self) -> usize {
        match self {
            Self::Unique => 0,
            Self::Set => 1,
            Self::Runeword => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Key {
    pub kind: Kind,
    pub id: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tier {
    #[default]
    Normal,
    Exceptional,
    Elite,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Group {
    #[default]
    Armor,
    Weapons,
    Accessories,
}

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub key: Key,
    pub name: String,
    pub base: String,
    pub icon: String,
    pub tier: Option<Tier>,
    pub group: Group,
    pub category: String,
    /// Other eligible recipe categories share the same discovery key.
    pub additional_categories: Vec<String>,
    pub tooltip: Vec<(String, u8)>,
}

impl Entry {
    pub fn categories(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.category.as_str())
            .chain(self.additional_categories.iter().map(String::as_str))
            .filter(|label| !label.is_empty())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Found {
    pub minutes: u32,
    pub source: String,
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub found: HashMap<Key, Found>,
    pub enabled: [bool; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub kind: Kind,
    /// Normal, Exceptional, Elite. Clearing all three also includes untiered entries.
    pub tiers: [bool; 3],
    pub search: String,
    pub group: Option<Group>,
    pub category: Option<String>,
    pub found: Option<bool>,
}

// Resolve duplicate rows before filtering so a later copy cannot change membership.
fn first_seen(entries: &[Entry], kind: Kind) -> impl Iterator<Item = &Entry> {
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter(move |entry| entry.key.kind == kind && seen.insert(entry.key.id))
}

pub fn matching<'a>(entries: &'a [Entry], progress: &Progress, filter: &Filter) -> Vec<&'a Entry> {
    let search = filter.search.trim().to_lowercase();
    let category = filter.category.as_deref().map(str::to_lowercase);
    let mut rows: Vec<_> = first_seen(entries, filter.kind)
        .filter(|entry| {
            (!filter.tiers.contains(&true)
                || entry.tier.is_some_and(|tier| filter.tiers[tier as usize]))
                && filter.group.is_none_or(|group| entry.group == group)
                && category
                    .as_ref()
                    .is_none_or(|c| entry.categories().any(|label| label.to_lowercase() == *c))
                && filter
                    .found
                    .is_none_or(|found| progress.found.contains_key(&entry.key) == found)
                && (search.is_empty()
                    || entry.name.to_lowercase().contains(&search)
                    || entry.base.to_lowercase().contains(&search))
        })
        .collect();
    rows.sort_by_cached_key(|entry| entry.name.to_lowercase());
    rows
}

/// Returns (found, total) for the full catalogue of this kind.
pub fn count(entries: &[Entry], progress: &Progress, kind: Kind) -> (usize, usize) {
    first_seen(entries, kind).fold((0, 0), |(found, total), entry| {
        (
            found + usize::from(progress.found.contains_key(&entry.key)),
            total + 1,
        )
    })
}

/// Completion unlocks the reward independently of its enabled toggle.
pub fn unlocked(entries: &[Entry], progress: &Progress, kind: Kind) -> bool {
    let (found, total) = count(entries, progress, kind);
    total != 0 && found == total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: Kind, id: u32, name: &str, tier: Option<Tier>) -> Entry {
        Entry {
            key: Key { kind, id },
            name: name.into(),
            tier,
            ..Entry::default()
        }
    }

    fn ids(entries: &[Entry], progress: &Progress, filter: &Filter) -> Vec<u32> {
        matching(entries, progress, filter)
            .iter()
            .map(|e| e.key.id)
            .collect()
    }

    #[test]
    fn defaults_have_no_progress_or_unlocks() {
        let p = Progress::default();
        assert!(p.found.is_empty());
        assert_eq!(p.enabled, [false; 3]);
        for (index, kind) in [Kind::Unique, Kind::Set, Kind::Runeword]
            .into_iter()
            .enumerate()
        {
            assert_eq!(kind.index(), index);
            assert_eq!(count(&[], &p, kind), (0, 0));
            assert!(!unlocked(&[], &p, kind));
        }
    }

    #[test]
    fn first_row_wins_before_search_and_sort_is_stable() {
        let rows = [
            row(Kind::Set, 1, "other", None),
            row(Kind::Unique, 1, "Beta", None),
            row(Kind::Unique, 3, "alpha", None),
            row(Kind::Unique, 1, "alternate", None),
            row(Kind::Unique, 2, "ALPHA", None),
        ];
        let p = Progress::default();
        let mut f = Filter::default();
        assert_eq!(ids(&rows, &p, &f), [3, 2, 1]);
        f.search = " AL ".into();
        assert_eq!(ids(&rows, &p, &f), [3, 2]);
        f.search = "bEt".into();
        assert!(std::ptr::eq(matching(&rows, &p, &f)[0], &rows[1]));
    }

    #[test]
    fn recipe_categories_share_one_discovery() {
        let kind = Kind::Runeword;
        let entries = [Entry {
            category: "First".into(),
            additional_categories: vec!["Second".into(), "Third".into()],
            ..row(kind, 17, "Example", None)
        }];
        let mut progress = Progress::default();
        progress.found.insert(entries[0].key, Found::default());
        let mut filter = Filter { kind, found: Some(true), ..Filter::default() };
        for label in ["first", "SECOND", "Third"] {
            filter.category = Some(label.into());
            assert_eq!(ids(&entries, &progress, &filter), [17]);
        }
        filter.category = Some("Other".into());
        assert!(ids(&entries, &progress, &filter).is_empty());
        assert_eq!(count(&entries, &progress, kind), (1, 1));
    }

    #[test]
    fn tier_choices_are_additive() {
        let rows = [
            row(Kind::Unique, 0, "a", Some(Tier::Normal)),
            row(Kind::Unique, 1, "b", Some(Tier::Exceptional)),
            row(Kind::Unique, 2, "c", Some(Tier::Elite)),
            row(Kind::Unique, 3, "d", None),
        ];
        let p = Progress::default();
        let mut f = Filter::default();
        assert_eq!(ids(&rows, &p, &f), [0, 1, 2, 3]);
        f.tiers = [true, false, true];
        assert_eq!(ids(&rows, &p, &f), [0, 2]);
        f.tiers = [false, true, false];
        assert_eq!(ids(&rows, &p, &f), [1]);
    }

    #[test]
    fn filters_intersect_and_do_not_affect_counts() {
        let rows = [
            Entry {
                base: "Écho".into(),
                group: Group::Accessories,
                category: "Rings".into(),
                ..row(Kind::Set, 7, "a", None)
            },
            row(Kind::Set, 8, "b", None),
        ];
        let mut p = Progress::default();
        p.found.insert(rows[0].key, Found::default());
        let mut f = Filter {
            kind: Kind::Set,
            group: Some(Group::Accessories),
            category: Some("RINGS".into()),
            search: "éch".into(),
            found: Some(true),
            ..Filter::default()
        };
        assert_eq!(ids(&rows, &p, &f), [7]);
        f.group = Some(Group::Weapons);
        assert!(matching(&rows, &p, &f).is_empty());
        f.group = None;
        f.category = Some("Ring".into());
        assert!(matching(&rows, &p, &f).is_empty());
        f.category = None;
        f.found = Some(false);
        assert!(matching(&rows, &p, &f).is_empty());
        f.search.clear();
        assert_eq!(ids(&rows, &p, &f), [8]);
        assert_eq!(count(&rows, &p, f.kind), (1, 2));
    }

    #[test]
    fn only_distinct_known_keys_of_the_requested_kind_unlock() {
        let rows = [
            row(Kind::Runeword, 0, "a", None),
            row(Kind::Runeword, 0, "b", None),
            row(Kind::Runeword, 1, "c", None),
            row(Kind::Unique, 1, "d", None),
        ];
        let mut p = Progress::default();
        let kind = Kind::Runeword;
        for key in [rows[0].key, rows[3].key, Key { kind, id: 99 }] {
            p.found.insert(key, Found::default());
        }
        p.enabled[kind.index()] = true;
        assert_eq!(count(&rows, &p, kind), (1, 2));
        assert!(!unlocked(&rows, &p, kind));
        assert!(unlocked(&rows, &p, Kind::Unique));
        p.enabled[kind.index()] = false;
        p.found.insert(rows[2].key, Found::default());
        assert_eq!(count(&rows, &p, kind), (2, 2));
        assert!(unlocked(&rows, &p, kind));
    }
}
