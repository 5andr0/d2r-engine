//! Resident per-level ring records (coldplains, memory B3): the per-tile inputs of the
//! 18x18 terrain ring for any ring position, kept for every loaded level instead of being
//! rebuilt per window.
//!
//! A tile query returns the tile's room biome (none outside every room), its four floor mask
//! words (none outside rooms) and its candidate stamps: indices into the plan's [`StampSet`] in
//! set order, uncapped. [`PlanRingRecords::ring_block`] writes the stamp record block of an
//! 18x18 ring at any tile origin from these lists: per tile the first two candidates that pass
//! the ring's window query.
//!
//! The written stamps depend on the ring position, not only on the tile (CPU, seed 3101 ring
//! [39, 3] tile [55, 18]): the ported kernel overlap rejects by `|d|^2 > |ha|^2 + |hb|^2`
//! before the separating-axis test, which is stricter than geometric overlap, so a stamp that
//! overlaps a tile near a ring corner can fail that ring's 180x180 query. Hence the resident
//! lists keep every candidate and the cap is applied per ring.
//!
//! The default biome is applied once per ring at assembly time.
//! The game keeps one global default biome and writes it into all 324 ring cells.
//! Rooms then overwrite their own cells. When a ring straddles two levels, every
//! non-room cell still receives the current default, whichever level the cell belongs to.
//! The caller passes that default to `ring_block`.
//!
//! Coordinates are plan tiles (the window-key coordinates of [`StampSet`] and
//! [`super::window_producer::PieceData`]).
//!
//! Evidence grades:
//! * A level's candidate default ([`LevelRingRecords::default_biome`]) comes from the
//!   generated-room biome table indexed by the levels.txt Act
//!   ([`crate::environment::generated_room_biome`], exe STATIC). Whether the current default
//!   is set from the level or from the act is HYPOTHESIS (the name lookup is not traced); for
//!   the Act I outdoor levels both readings give `act1_outdoors` (93 of 93 Act I
//!   town/outdoors/graveyard presets name it, installed data).
//! * Maze (indoor) levels and other `DrlgType`s: the default is UNRESOLVED (`None`).
//! * Whether the stamp selector matches stamps against the default biome of non-room cells is
//!   HYPOTHESIS (the selector is not traced): `ring_block(origin, None)` gives today's window
//!   producer bytes (room tiles only), `ring_block(origin, Some(default))` the effective-biome
//!   reading.
use super::floors::biome_key;
use super::seed_world::{JoinedPlan, LevelKind, SeedWorld};
use super::stamps::{StampSet, TileLists};
use super::terrain_cache::FloorLookup;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug)]
pub struct RingError(pub String);
impl std::fmt::Display for RingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for RingError {}
pub type Result<T> = std::result::Result<T, RingError>;

/// Per-tile ring inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileInputs<'a> {
    /// The level whose rect holds the tile; `None` outside every level.
    pub level: Option<i32>,
    /// The biome of the room that covers the tile; `None` outside every room (the ring
    /// assembly gives such a cell the current default biome).
    pub biome: Option<&'a str>,
    /// Four floor mask words; `None` outside rooms (the cleared record).
    pub floor: Option<[u32; 4]>,
    /// Room tiles: candidate indices into [`PlanRingRecords::stamps`], set order, uncapped (the
    /// ring applies its query and the cap of two). Non-room tiles: always empty here; see
    /// [`PlanRingRecords::default_stamps`].
    pub stamps: &'a [u32],
}

/// One level of a plan as the ring sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RingLevel {
    pub level: i32,
    /// levels.txt Act (0 = Act I).
    pub act: u32,
    pub kind: LevelKind,
    /// Plan tiles: x, z, width, height.
    pub rect: [i64; 4],
}

impl RingLevel {
    /// The levels of a joined plan, with their kind from the act world.
    pub fn of_joined(joined: &JoinedPlan, world: &SeedWorld) -> Result<Vec<Self>> {
        joined
            .levels
            .iter()
            .map(|l| {
                let kind = world.level(l.level).map(|s| s.kind).ok_or_else(|| RingError(format!("level {} not in the act world", l.level)))?;
                Ok(RingLevel {
                    level: l.level,
                    act: joined.plan.act as u32,
                    kind,
                    rect: [l.offset_tiles[0] as i64, l.offset_tiles[1] as i64, l.size_tiles[0] as i64, l.size_tiles[1] as i64],
                })
            })
            .collect()
    }

    pub fn contains(&self, t: [i64; 2]) -> bool {
        let [x, z, w, h] = self.rect;
        t[0] >= x && t[0] < x + w && t[1] >= z && t[1] < z + h
    }

    /// The level's candidate default biome key. Outdoor and preset levels: the act's
    /// generated-room biome (HYPOTHESIS: level vs act source). Maze and other levels:
    /// `Err` UNRESOLVED.
    pub fn default_biome(&self) -> Result<Arc<str>> {
        match self.kind {
            LevelKind::Act1Outdoor | LevelKind::Outdoor | LevelKind::Preset => {
                let path = crate::environment::generated_room_biome(self.act, self.level as u32)
                    .map_err(|e| RingError(format!("level {}: {e}", self.level)))?;
                Ok(biome_key(path))
            }
            k => Err(RingError(format!("UNRESOLVED: default ring biome of level {} ({k}) is not traced", self.level))),
        }
    }
}

/// Resident records of one level.
#[derive(Clone, Debug)]
pub struct LevelRingRecords {
    pub info: RingLevel,
    /// Candidate current default while the player is in this level (HYPOTHESIS); `None` when
    /// UNRESOLVED (maze and other levels).
    pub default_biome: Option<Arc<str>>,
    /// Room tiles of this level: biome key.
    pub biomes: HashMap<[i64; 2], Arc<str>>,
    /// Room tiles of this level: floor mask words.
    pub floors: FloorLookup,
    /// Room tiles of this level with at least one candidate stamp.
    pub hits: TileLists,
}

/// Resident records of every level of a plan; the stamp indices refer to one plan-wide set.
#[derive(Clone, Debug)]
pub struct PlanRingRecords {
    pub stamps: Arc<StampSet>,
    pub levels: Vec<LevelRingRecords>,
    /// Stamp lists of non-room tiles (any tile, in or outside a level) under a given current
    /// default biome (HYPOTHESIS reading), precomputed for every level's candidate default.
    pub default_hits: HashMap<Arc<str>, TileLists>,
}

impl PlanRingRecords {
    /// Splits the whole-plan tile biomes and floors (`PieceData::biomes`, `PieceData::floors`)
    /// by level, builds every room tile's stamp list once, and the non-room lists for every
    /// level's candidate default. A room tile outside every level rect is an error.
    pub fn build(
        levels: &[RingLevel],
        biomes: &HashMap<[i64; 2], Arc<str>>,
        floors: &FloorLookup,
        stamps: Arc<StampSet>,
    ) -> Result<Self> {
        let mut out: Vec<LevelRingRecords> = levels
            .iter()
            .map(|l| LevelRingRecords {
                info: l.clone(),
                default_biome: l.default_biome().ok(),
                biomes: HashMap::new(),
                floors: HashMap::new(),
                hits: TileLists::default(),
            })
            .collect();
        let level_of = |t: [i64; 2]| levels.iter().position(|l| l.contains(t));
        for (t, b) in biomes {
            let i = level_of(*t).ok_or_else(|| RingError(format!("room tile {t:?} lies outside every level rect")))?;
            out[i].biomes.insert(*t, b.clone());
        }
        for (t, f) in floors {
            let i = level_of(*t).ok_or_else(|| RingError(format!("floor tile {t:?} lies outside every level rect")))?;
            out[i].floors.insert(*t, *f);
        }
        let mut per_level: Vec<Vec<([i64; 2], Vec<u32>)>> = vec![Vec::new(); levels.len()];
        for (t, h) in stamps.tile_hits(|t| biomes.get(&t).map(|b| &**b)) {
            let i = level_of(t).ok_or_else(|| RingError(format!("stamped tile {t:?} lies outside every level rect")))?;
            per_level[i].push((t, h));
        }
        for (l, h) in out.iter_mut().zip(per_level) {
            l.hits = TileLists::from_map(h);
        }
        let mut r = PlanRingRecords { stamps, levels: out, default_hits: HashMap::new() };
        let defaults: Vec<Arc<str>> = r.levels.iter().filter_map(|l| l.default_biome.clone()).collect();
        for d in defaults {
            r.add_default(d, biomes);
        }
        Ok(r)
    }

    /// Precomputes the non-room stamp lists under current default `default`.
    pub fn add_default(&mut self, default: Arc<str>, biomes: &HashMap<[i64; 2], Arc<str>>) {
        if self.default_hits.contains_key(&default) {
            return;
        }
        let d: &str = &default;
        let hits = self.stamps.tile_hits(|t| (!biomes.contains_key(&t)).then_some(d));
        self.default_hits.insert(default, TileLists::from_map(hits));
    }

    pub fn level(&self, level: i32) -> Option<&LevelRingRecords> {
        self.levels.iter().find(|l| l.info.level == level)
    }

    /// The level whose rect holds plan tile `t`.
    pub fn level_at(&self, t: [i64; 2]) -> Option<&LevelRingRecords> {
        self.levels.iter().find(|l| l.info.contains(t))
    }

    /// Tile query, plan-wide (a ring crosses level rects at their borders).
    pub fn tile(&self, t: [i64; 2]) -> TileInputs<'_> {
        match self.level_at(t) {
            None => TileInputs { level: None, biome: None, floor: None, stamps: &[] },
            Some(l) => TileInputs {
                level: Some(l.info.level),
                biome: l.biomes.get(&t).map(|b| &**b),
                floor: l.floors.get(&t).copied(),
                stamps: l.hits.get(&t).unwrap_or(&[]),
            },
        }
    }

    /// Stamp indices of non-room tile `t` under current default `default` (HYPOTHESIS
    /// reading); `None` when that default was not precomputed ([`Self::add_default`]).
    pub fn default_stamps(&self, t: [i64; 2], default: &str) -> Option<&[u32]> {
        Some(self.default_hits.get(default)?.get(&t).unwrap_or(&[]))
    }

    /// Stamp record block of the 18x18 ring whose first tile is `origin` (any tile, not only
    /// 16-aligned window keys), in the [`StampSet::window_records_with`] layout. `default`:
    /// the current default biome for non-room cells' stamps (HYPOTHESIS reading), `None` =
    /// room tiles only (today's `window_records_biomes`). Err when `default` was not
    /// precomputed.
    pub fn ring_block(&self, origin: [i64; 2], default: Option<&str>) -> Result<Vec<u8>> {
        let dh = match default {
            None => None,
            Some(d) => Some(self.default_hits.get(d).ok_or_else(|| RingError(format!("default biome {d} not precomputed")))?),
        };
        Ok(self.stamps.records_from_hits(origin, |t| {
            let room = self.tile(t);
            match (room.biome, dh) {
                (Some(_), _) => Some(room.stamps),
                (None, Some(h)) => h.get(&t),
                (None, None) => None,
            }
            .filter(|s| !s.is_empty())
        }))
    }

    /// Bytes held: biome/floor/stamp entries and the stamp set (estimate, excluding hash
    /// table slack).
    pub fn approx_bytes(&self) -> usize {
        let per = |l: &LevelRingRecords| l.biomes.len() * (16 + 16) + l.floors.len() * (16 + 16) + l.hits.approx_bytes();
        self.levels.iter().map(per).sum::<usize>()
            + self.default_hits.values().map(TileLists::approx_bytes).sum::<usize>()
            + self.stamps.stamps.len() * std::mem::size_of::<super::stamps::Stamp>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(level: i32, kind: LevelKind, rect: [i64; 4]) -> RingLevel {
        RingLevel { level, act: 0, kind, rect }
    }

    #[test]
    fn default_biome_by_kind() {
        assert_eq!(&*level(2, LevelKind::Act1Outdoor, [0, 0, 8, 8]).default_biome().unwrap(), "act1_outdoors");
        assert_eq!(&*level(1, LevelKind::Preset, [0, 0, 8, 8]).default_biome().unwrap(), "act1_outdoors");
        let e = level(8, LevelKind::Maze, [0, 0, 8, 8]).default_biome().unwrap_err();
        assert!(e.0.starts_with("UNRESOLVED"), "{e}");
        let mut l = level(117, LevelKind::Outdoor, [0, 0, 8, 8]);
        l.act = 4;
        assert_eq!(&*l.default_biome().unwrap(), "expansion_ruins_snow");
    }

    #[test]
    fn tile_query_room_outside_rooms_and_outside_levels() {
        let levels = [
            level(1, LevelKind::Preset, [0, 0, 8, 8]),
            level(2, LevelKind::Act1Outdoor, [8, 0, 8, 8]),
            level(8, LevelKind::Maze, [16, 0, 8, 8]),
        ];
        let caves: Arc<str> = Arc::from("act1_caves");
        let biomes: HashMap<_, _> = [([1, 1], caves.clone()), ([9, 2], caves)].into();
        let floors: FloorLookup = [([1, 1], [1, 2, 3, 4])].into();
        let r = PlanRingRecords::build(&levels, &biomes, &floors, Arc::new(StampSet::default())).unwrap();
        let t = r.tile([1, 1]);
        assert_eq!((t.level, t.biome, t.floor, t.stamps.len()), (Some(1), Some("act1_caves"), Some([1, 2, 3, 4]), 0));
        let t = r.tile([10, 3]);
        assert_eq!((t.level, t.biome, t.floor), (Some(2), None, None));
        assert_eq!(r.tile([30, 0]).level, None);
        assert_eq!(r.level(8).unwrap().default_biome, None);
        assert_eq!(r.default_hits.len(), 1);
        assert!(r.ring_block([0, 0], None).unwrap().iter().all(|&b| b == 0));
        assert!(r.ring_block([0, 0], Some("act1_outdoors")).unwrap().iter().all(|&b| b == 0));
        assert!(r.ring_block([0, 0], Some("act2_outdoors")).is_err());
        let outside: HashMap<_, _> = [([40, 40], Arc::from("act1_outdoors"))].into();
        assert!(PlanRingRecords::build(&levels, &outside, &FloorLookup::new(), Arc::new(StampSet::default())).is_err());
    }
}
