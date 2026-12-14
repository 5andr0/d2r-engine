//! User seed -> Act I world index and level plans, in memory.
//!
//! One entry point for "load the map of seed N": the user seed goes through seed's
//! pairing ([`drlg_seed_from_user_seed`], so `UserSeed::CommandLine(3101)` means the same as
//! the game's `D2R.exe -seed 3101`), the Act I link builder places every level
//! ([`act_create`]), and the official generators turn one level into a validated
//! [`MapPlan`] ([`generate_level`] for outdoor levels, [`generate_preset_level`] for the town
//! and the preset levels, + [`LevelLayout::to_map_plan`]). Nothing is written to disk.
//!
//! Act I outdoor levels (Levels.txt `DrlgType` 3 of act 0), Act I preset levels
//! (`DrlgType` 2 of act 0: Rogue Encampment, Monastery Gate, Outer Cloister, Tristram, ...),
//! Act I maze levels (`DrlgType` 1 of act 0: caves, crypts, Barracks, Jail, Catacombs;
//! [`generate_maze_level`]) and the outdoor levels of Acts II-V (`DrlgType` 3 of acts 1-4:
//! desert, jungles and Kurast, Mesa and Chaos Sanctuary, Siege and Barricade; the act they
//! belong to is built with [`act_create`]) are generated. Asking for a preset or maze level
//! of Acts II-V is an error that names the level and its kind; there is no fallback.
//!
//! Level origins ([`SeedLevel::origin_source`]): the link builder places the outdoor levels,
//! the town and Monastery Gate on the act's outdoor grid; every other Act I level, maze levels
//! included, takes `LevelSetPosition` (OffsetX/OffsetY from its Depend level, warps.md § C4)
//! and is not on that grid; the Barracks (28) sets its own rect to its rooms' bounding box
//! placed against Outer Cloister (maze.md § G2).
//!
//! The public API takes the user seed, not the stepped DRLG seed: the map seed it yields is
//! the pre-step value (`3101`); [`act_create`] does `Init(map seed)` and one `Step` itself,
//! giving the DRLG start seed (`0x6747A4EB` for 3101, live memory read by seed).
//!
//! ModelVariation: [`PlanOptions::variation`] carries a [`VariationDrawSource`] factory to the
//! assembly unchanged (default `None`: components stay omitted, as today). The plan does not
//! depend on it; the consumer installs it on each [`DefinitionReader`] with
//! [`SeedPlan::install_variation`]. No draw source is provided here.
use std::path::Path;
use std::sync::Arc;

use d2r_assets::source::AssetSource;
use serde::Serialize;
use serde_json::{json, Value};

use super::assembly::{DefinitionReader, Roots, VariationDrawSource};
use super::maze::{generate_maze_level, maze_window};
use super::acts::act_create;
use super::outdoor_official::{generate_level, generate_preset_level, level_rect, Act, GenError, LevelLayout, Tables};
use super::warps::{level_warps, LevelWarps};
use super::seed_pairing::{drlg_seed_from_user_seed, Grade, SeedPairingError, UserSeed};
use crate::placement::MapPlan;

/// Errors of the seed entry point. Each names what failed; none falls back.
#[derive(Debug, thiserror::Error)]
pub enum SeedWorldError {
    #[error("game data roots under {root}: {msg}")]
    Roots { root: String, msg: String },
    #[error("user seed: {0:?}")]
    Seed(SeedPairingError),
    #[error("difficulty {0} (0 normal, 1 nightmare, 2 hell)")]
    Difficulty(usize),
    #[error("generator: {0}")]
    Gen(#[from] GenError),
    #[error("level {0} is not in levels.txt")]
    UnknownLevel(i32),
    #[error("level {level} ({name}) is not placed by its act's link builder for map seed {map_seed}")]
    NotPlaced { level: i32, name: String, map_seed: u32 },
    #[error("level {level} ({name}) kind {kind}: its seed-driven generator is not implemented yet (no fallback)")]
    NotGenerated { level: i32, name: String, kind: LevelKind },
    #[error("level {level} ({name}): MapPlan::validate: {msg}")]
    Plan { level: i32, name: String, msg: String },
    #[error("joined plan {levels:?}: {msg}")]
    Join { levels: Vec<i32>, msg: String },
}

pub type Result<T> = std::result::Result<T, SeedWorldError>;

/// Level generator kind from Levels.txt `DrlgType` (and the act).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LevelKind {
    /// `DrlgType` 3 in Act I: generated here.
    Act1Outdoor,
    /// `DrlgType` 3 in Acts II-V: generated here.
    Outdoor,
    /// `DrlgType` 1 (caves, dungeons); generated here in Act I.
    Maze,
    /// `DrlgType` 2 (towns and fixed preset levels); generated here in Act I.
    Preset,
    /// Any other `DrlgType`.
    Other(i32),
}

impl std::fmt::Display for LevelKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LevelKind::Act1Outdoor => f.write_str("Act I outdoor"),
            LevelKind::Outdoor => f.write_str("outdoor (Acts II-V)"),
            LevelKind::Maze => f.write_str("maze"),
            LevelKind::Preset => f.write_str("preset/town"),
            LevelKind::Other(d) => write!(f, "DrlgType {d}"),
        }
    }
}

/// One Act I level with its rect (act tiles): placed by the link builder, or for a preset
/// level not placed by it, `LevelSetPosition` (OffsetX/OffsetY from its Depend level).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedLevel {
    pub level: i32,
    pub name: String,
    pub kind: LevelKind,
    pub origin_tiles: [i32; 2],
    pub size_tiles: [i32; 2],
    /// `act1_level_plan` can generate this level.
    pub generated: bool,
    /// Where the rect comes from: `link-builder` (the act's outdoor grid),
    /// `level-set-position` (OffsetX/OffsetY from the Depend level, off that grid) or
    /// `maze-rooms-bbox` (levels 28 and 107: their rooms' bounding box after the Barracks or
    /// River of Flame placement).
    pub origin_source: &'static str,
}

/// Where the map seed came from and how well its pairing is established.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeedFacts {
    /// `command-line`, `map-file` or `legacy-d2s`.
    pub user_seed_source: &'static str,
    /// Classic map seed (pre-step; the value `-seed N` passes verbatim).
    pub map_seed: u32,
    /// DRLG start seed: `Step(Init(map seed)).low` (the act's level seed base).
    pub drlg_seed: u32,
    pub grade: Grade,
    pub difficulty: usize,
}

impl SeedFacts {
    /// Receipt facts: `{"userSeedSource", "mapSeed", "drlgSeed", "seedGrade", "difficulty"}`.
    pub fn to_json(&self) -> Value {
        json!({
            "userSeedSource": self.user_seed_source,
            "mapSeed": self.map_seed,
            "drlgSeed": format!("0x{:08X}", self.drlg_seed),
            "seedGrade": grade_label(self.grade),
            "difficulty": self.difficulty,
        })
    }
}

/// Lower-case label of a pairing grade (receipts, logs).
pub fn grade_label(g: Grade) -> &'static str {
    match g {
        Grade::Proven => "proven",
        Grade::SlotHypothesis => "slot-hypothesis",
        Grade::ClassicSource => "classic-source",
    }
}

/// Every level the Act I link builder placed for one map seed.
#[derive(Clone, Debug)]
pub struct SeedWorld {
    pub facts: SeedFacts,
    /// Ordered by level id.
    pub levels: Vec<SeedLevel>,
}

impl SeedWorld {
    pub fn level(&self, id: i32) -> Option<&SeedLevel> {
        self.levels.iter().find(|l| l.level == id)
    }
}

/// Builds a fresh [`VariationDrawSource`] for each assembly reader.
pub type VariationFactory = Arc<dyn Fn() -> Box<dyn VariationDrawSource> + Send + Sync>;

/// Options of [`SeedGenerator::act1_level_plan`].
#[derive(Clone, Default)]
pub struct PlanOptions {
    /// ModelVariation draw source for the assembly (default `None`: components omitted).
    pub variation: Option<VariationFactory>,
}

impl std::fmt::Debug for PlanOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlanOptions").field("variation", &self.variation.as_ref().map(|_| "set")).finish()
    }
}

/// A generated, validated level plan with its provenance.
#[derive(Clone)]
pub struct SeedPlan {
    pub plan: MapPlan,
    /// The generator's full record (rect, grids, rooms, seeds) for overviews and checks.
    pub layout: LevelLayout,
    pub level: SeedLevel,
    pub facts: SeedFacts,
    /// From [`PlanOptions::variation`], unchanged.
    pub variation: Option<VariationFactory>,
}

impl SeedPlan {
    /// Set the plan's ModelVariation draw source on an assembly reader (no-op when none).
    pub fn install_variation(&self, reader: &mut DefinitionReader<'_>) {
        if let Some(f) = &self.variation {
            reader.set_variation_draw_source(f());
        }
    }
    /// Receipt facts: [`SeedFacts::to_json`] plus `level`, `levelName`, `originTiles`,
    /// `sizeTiles` and `variationDrawSource` (`omitted` or `set`).
    pub fn facts_json(&self) -> Value {
        let mut v = self.facts.to_json();
        let m = v.as_object_mut().expect("object");
        m.insert("level".into(), json!(self.level.level));
        m.insert("levelName".into(), json!(self.level.name));
        m.insert("originTiles".into(), json!(self.level.origin_tiles));
        m.insert("sizeTiles".into(), json!(self.level.size_tiles));
        m.insert("originSource".into(), json!(self.level.origin_source));
        m.insert("variationDrawSource".into(), json!(if self.variation.is_some() { "set" } else { "omitted" }));
        v
    }
}

/// The Act I outdoor levels of the regular map, with their command-line names (the set the
/// `--level act1` world export generates).
pub const ACT1_OUTDOOR: [(i32, &str); 7] = [
    (2, "blood-moor"),
    (3, "cold-plains"),
    (4, "stony-field"),
    (5, "dark-wood"),
    (6, "black-marsh"),
    (7, "tamoe-highland"),
    (17, "burial-grounds"),
];

/// Command-line names: [`ACT1_OUTDOOR`] and the secret Act I outdoor level.
const NAMES: [(i32, &str); 8] = [
    (2, "blood-moor"),
    (3, "cold-plains"),
    (4, "stony-field"),
    (5, "dark-wood"),
    (6, "black-marsh"),
    (7, "tamoe-highland"),
    (17, "burial-grounds"),
    (39, "moo-moo-farm"),
];

/// Command-line names of the outdoor levels of Acts II-V (Levels.txt `LevelName`, kebab-case).
pub const ACTS2TO5_OUTDOOR: [(i32, &str); 22] = [
    (41, "rocky-waste"),
    (42, "dry-hills"),
    (43, "far-oasis"),
    (44, "lost-city"),
    (45, "valley-of-snakes"),
    (46, "canyon-of-the-magi"),
    (76, "spider-forest"),
    (77, "great-marsh"),
    (78, "flayer-jungle"),
    (79, "lower-kurast"),
    (80, "kurast-bazaar"),
    (81, "upper-kurast"),
    (82, "kurast-causeway"),
    (83, "travincal"),
    (104, "outer-steppes"),
    (105, "plains-of-despair"),
    (106, "city-of-the-damned"),
    (108, "chaos-sanctuary"),
    (110, "bloody-foothills"),
    (111, "frigid-highlands"),
    (112, "arreat-plateau"),
    (117, "frozen-tundra"),
];

/// Command-line names of the Acts II-V preset levels (Levels.txt `LevelName`, kebab-case;
/// `act3-sewers-level-2` and `uber-tristram` avoid the Act II and Act I names).
pub const ACTS2TO5_PRESET: [(i32, &str); 23] = [
    (40, "lut-gholein"),
    (50, "harem-level-1"),
    (73, "duriels-lair"),
    (75, "kurast-docktown"),
    (90, "swampy-pit-level-3"),
    (91, "flayer-dungeon-level-3"),
    (93, "act3-sewers-level-2"),
    (94, "ruined-temple"),
    (95, "disused-fane"),
    (96, "forgotten-reliquary"),
    (97, "forgotten-temple"),
    (98, "ruined-fane"),
    (99, "disused-reliquary"),
    (102, "durance-of-hate-level-3"),
    (103, "pandemonium-fortress"),
    (109, "harrogath"),
    (120, "rocky-summit"),
    (121, "nihlathaks-temple"),
    (124, "halls-of-vaught"),
    (131, "throne-of-destruction"),
    (132, "worldstone-chamber"),
    (136, "uber-tristram"),
    (137, "colossal-summit"),
];

/// Command-line names of the Acts II-V maze levels (Levels.txt `LevelName`, kebab-case;
/// `act3-sewers-level-1` avoids the Act II name, the seven Tal Rasha tombs are numbered by id).
pub const ACTS2TO5_MAZE: [(i32, &str); 52] = [
    (47, "sewers-level-1"),
    (48, "sewers-level-2"),
    (49, "sewers-level-3"),
    (51, "harem-level-2"),
    (52, "palace-cellar-level-1"),
    (53, "palace-cellar-level-2"),
    (54, "palace-cellar-level-3"),
    (55, "stony-tomb-level-1"),
    (56, "halls-of-the-dead-level-1"),
    (57, "halls-of-the-dead-level-2"),
    (58, "claw-viper-temple-level-1"),
    (59, "stony-tomb-level-2"),
    (60, "halls-of-the-dead-level-3"),
    (61, "claw-viper-temple-level-2"),
    (62, "maggot-lair-level-1"),
    (63, "maggot-lair-level-2"),
    (64, "maggot-lair-level-3"),
    (65, "ancient-tunnels"),
    (66, "tal-rashas-tomb-66"),
    (67, "tal-rashas-tomb-67"),
    (68, "tal-rashas-tomb-68"),
    (69, "tal-rashas-tomb-69"),
    (70, "tal-rashas-tomb-70"),
    (71, "tal-rashas-tomb-71"),
    (72, "tal-rashas-tomb-72"),
    (74, "arcane-sanctuary"),
    (84, "spider-cave"),
    (85, "spider-cavern"),
    (86, "swampy-pit-level-1"),
    (87, "swampy-pit-level-2"),
    (88, "flayer-dungeon-level-1"),
    (89, "flayer-dungeon-level-2"),
    (92, "act3-sewers-level-1"),
    (100, "durance-of-hate-level-1"),
    (101, "durance-of-hate-level-2"),
    (107, "river-of-flame"),
    (113, "crystalized-cavern-level-1"),
    (114, "cellar-of-pity"),
    (115, "crystalized-cavern-level-2"),
    (116, "echo-chamber"),
    (118, "glacial-caves-level-1"),
    (119, "glacial-caves-level-2"),
    (122, "halls-of-anguish"),
    (123, "halls-of-deaths-calling"),
    (125, "hell-1"),
    (126, "hell-2"),
    (127, "hell-3"),
    (128, "worldstone-keep-level-1"),
    (129, "worldstone-keep-level-2"),
    (130, "worldstone-keep-level-3"),
    (133, "pandemonium-run-1"),
    (135, "pandemonium-run-3"),
];

/// Command-line names of the Act I maze levels (Levels.txt `LevelName`, kebab-case).
pub const ACT1_MAZE: [(i32, &str); 18] = [
    (8, "den-of-evil"),
    (9, "cave-level-1"),
    (10, "underground-passage-level-1"),
    (11, "hole-level-1"),
    (12, "pit-level-1"),
    (18, "crypt"),
    (19, "mausoleum"),
    (21, "tower-cellar-level-1"),
    (22, "tower-cellar-level-2"),
    (23, "tower-cellar-level-3"),
    (24, "tower-cellar-level-4"),
    (28, "barracks"),
    (29, "jail-level-1"),
    (30, "jail-level-2"),
    (31, "jail-level-3"),
    (34, "catacombs-level-1"),
    (35, "catacombs-level-2"),
    (36, "catacombs-level-3"),
];

/// Command-line names of the Act I preset levels (Levels.txt `LevelName`, kebab-case).
pub const ACT1_PRESET: [(i32, &str); 13] = [
    (1, "rogue-encampment"),
    (13, "cave-level-2"),
    (14, "underground-passage-level-2"),
    (15, "hole-level-2"),
    (16, "pit-level-2"),
    (20, "forgotten-tower"),
    (25, "tower-cellar-level-5"),
    (26, "monastery-gate"),
    (27, "outer-cloister"),
    (32, "inner-cloister"),
    (33, "cathedral"),
    (37, "catacombs-level-4"),
    (38, "tristram"),
];

/// Level reference: an Act I outdoor, preset or maze level name, an Acts II-V outdoor level
/// name (`cold-plains`, `moo-moo-farm`, `rogue-encampment`, `den-of-evil`, `far-oasis`, ...)
/// or a levels.txt id.
pub fn level_ref(s: &str) -> Option<i32> {
    let s = s.trim();
    NAMES
        .iter()
        .chain(ACT1_PRESET.iter())
        .chain(ACT1_MAZE.iter())
        .chain(ACTS2TO5_OUTDOOR.iter())
        .chain(ACTS2TO5_PRESET.iter())
        .chain(ACTS2TO5_MAZE.iter())
        .find(|(_, n)| n.eq_ignore_ascii_case(s))
        .map(|&(id, _)| id)
        .or_else(|| s.parse().ok().filter(|&id: &i32| id > 0))
}

/// Joined level reference: level references separated by `+` (`rogue-encampment+blood-moor`,
/// `1+2`). Every part must resolve; one part is a plain [`level_ref`].
pub fn level_refs(s: &str) -> Option<Vec<i32>> {
    s.split('+').map(level_ref).collect::<Option<Vec<_>>>().filter(|v| !v.is_empty())
}

/// Command-line name of a level [`level_ref`] knows by name (None for others).
pub fn level_slug(id: i32) -> Option<&'static str> {
    NAMES.iter().chain(ACT1_PRESET.iter()).chain(ACT1_MAZE.iter()).chain(ACTS2TO5_OUTDOOR.iter()).chain(ACTS2TO5_PRESET.iter()).chain(ACTS2TO5_MAZE.iter()).find(|&&(l, _)| l == id).map(|&(_, n)| n)
}

/// Difficulty reference: `normal` / `nightmare` / `hell` or `0..=2`.
pub fn difficulty_ref(s: &str) -> Option<usize> {
    match s.trim().to_ascii_lowercase().as_str() {
        "normal" => Some(0),
        "nightmare" => Some(1),
        "hell" => Some(2),
        v => v.parse().ok().filter(|&d: &usize| d < 3),
    }
}

/// Game tables and the data roots, loaded once (reused process-wide across area warps when
/// `D2R_PRODUCER_INPUTS_CACHE != 0`).
pub struct SeedGenerator {
    src: Roots,
    tables: std::sync::Arc<Tables>,
}

fn seed_tables_cache() -> &'static std::sync::Mutex<std::collections::HashMap<(std::path::PathBuf, Option<std::path::PathBuf>), std::sync::Arc<Tables>>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<(std::path::PathBuf, Option<std::path::PathBuf>), std::sync::Arc<Tables>>>> = std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

impl SeedGenerator {
    /// Load the generator tables from the extraction under `root` (the repo root; see
    /// [`Roots::layout`]).
    pub fn open(root: &Path) -> Result<Self> {
        let mut src = Roots::layout(root).map_err(|e| SeedWorldError::Roots { root: root.display().to_string(), msg: e.to_string() })?;
        if super::window_producer::producer_inputs_cache_on() {
            let key = (
                std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()),
                d2r_assets::gamefiles::active().map(|g| g.mirror().to_path_buf()),
            );
            if let Some(tables) = seed_tables_cache().lock().unwrap_or_else(|p| p.into_inner()).get(&key).cloned() {
                return Ok(Self { src, tables });
            }
            let tables = std::sync::Arc::new(Tables::load(&mut src)?);
            seed_tables_cache().lock().unwrap_or_else(|p| p.into_inner()).insert(key, tables.clone());
            return Ok(Self { src, tables });
        }
        let tables = std::sync::Arc::new(Tables::load(&mut src)?);
        Ok(Self { src, tables })
    }

    pub fn tables(&self) -> &Tables {
        &self.tables
    }

    /// Run `f` with the seed's act and the data source (overviews that read DS1s while holding
    /// the act).
    pub fn with_act1<T>(&mut self, seed: UserSeed<'_>, difficulty: usize, f: impl FnOnce(&Act<'_>, &mut dyn AssetSource) -> T) -> Result<T> {
        let (act, _) = act1_for(&self.tables, seed, difficulty)?;
        Ok(f(&act, &mut self.src))
    }

    /// The user seed's map seed and the act it builds (link builder only).
    pub fn act1(&self, seed: UserSeed<'_>, difficulty: usize) -> Result<(Act<'_>, SeedFacts)> {
        act1_for(&self.tables, seed, difficulty)
    }

    /// Every level the Act I link builder places for this seed, plus the Act I preset and
    /// maze levels it does not place (their `LevelSetPosition` rect; level 28 its rooms'
    /// bounding box, one maze window). No level is generated.
    pub fn act1_world(&self, seed: UserSeed<'_>, difficulty: usize) -> Result<SeedWorld> {
        let (act, facts) = self.act1(seed, difficulty)?;
        let mut ids: Vec<i32> = act.rect.keys().copied().collect();
        ids.extend(
            self.tables
                .levels
                .values()
                .filter(|r| r.act == 0 && (r.drlg == 2 || (r.drlg == 1 && self.tables.lvlmaze.contains_key(&r.id))) && !act.rect.contains_key(&r.id))
                .map(|r| r.id),
        );
        let mut levels = ids.into_iter().map(|lid| seed_level(&self.tables, &act, lid)).collect::<Result<Vec<_>>>()?;
        levels.sort_by_key(|l| l.level);
        Ok(SeedWorld { facts, levels })
    }

    /// The generated, validated plan of one level: an Act I outdoor, preset or maze level, or an
    /// outdoor level of Acts II-V (built in its own act). The name is kept for its callers.
    pub fn act1_level_plan(&mut self, seed: UserSeed<'_>, difficulty: usize, level: i32, opts: &PlanOptions) -> Result<SeedPlan> {
        self.level_plan(seed, difficulty, level, opts)
    }

    /// The generated, validated plan of one level, in the act it belongs to (see
    /// [`act1_level_plan`](Self::act1_level_plan)).
    pub fn level_plan(&mut self, seed: UserSeed<'_>, difficulty: usize, level: i32, opts: &PlanOptions) -> Result<SeedPlan> {
        let row = self.tables.levels.get(&level).ok_or(SeedWorldError::UnknownLevel(level))?;
        let kind = level_kind(row.drlg, row.act);
        let (act, facts) = act_for(&self.tables, seed, difficulty, act_index(row.act, level)?)?;
        if !generated(kind, row.act) {
            return Err(SeedWorldError::NotGenerated { level, name: row.name.clone(), kind });
        }
        let lv = seed_level(&self.tables, &act, level)?;
        let layout = match kind {
            LevelKind::Preset => generate_preset_level(&mut self.src, &act, level)?,
            LevelKind::Maze => generate_maze_level(&mut self.src, &act, level)?.0,
            _ => generate_level(&mut self.src, &act, level)?,
        };
        let mut plan = layout.to_map_plan();
        plan.validate(&*self.tables).map_err(|e| SeedWorldError::Plan { level, name: lv.name.clone(), msg: e.to_string() })?;
        plan.preset_units = super::outdoor_official::plan_preset_units(&mut self.src, &self.tables, &plan)?;
        plan.level_points = super::outdoor_official::plan_level_points(&mut self.src, &self.tables, &plan)?;
        Ok(SeedPlan { plan, layout, level: lv, facts, variation: opts.variation.clone() })
    }

    /// The warp-slot and waypoint flags of each room, the warp-slot cells, the level points and
    /// the warp points of a level this generator built for the same seed and difficulty
    /// (`warps.md` § D1, E1; [`super::warps`]).
    pub fn act1_level_warps(&mut self, seed: UserSeed<'_>, difficulty: usize, layout: &LevelLayout) -> Result<LevelWarps> {
        let row = self.tables.levels.get(&layout.level).ok_or(SeedWorldError::UnknownLevel(layout.level))?;
        let (act, _) = act_for(&self.tables, seed, difficulty, act_index(row.act, layout.level)?)?;
        Ok(level_warps(&mut self.src, &act, layout)?)
    }

    /// The levels one world plan holds for `level`, ascending ids, and why the group
    /// is what it is.
    ///
    /// Walking across an open border keeps the player in the same world. SOURCE:
    /// - levels.txt `Warp<k> = -1` names a neighbour `Vis<k>` with no warp. `DRLGROOM_LinkNearRoomsByWarp` puts
    ///   every room of such a neighbour within the gap test into the rooms near ([`super::automap`] module
    ///   note). A real warp adds only its single target room.
    /// - The act link builder's own vis / warp arrays are used (`Act::vis`, `Act::warp`), so seed-chosen links
    ///   count as they were drawn.
    ///
    /// The group is the connected set over those open borders within the act, restricted to generated, placed
    /// levels. join ([`join_tiles`], on by default): an edge between two outdoor levels (out rooms on
    /// 8-tile cells) needs one 8-tile cell class; an edge with a maze or preset level joins at any tile offset
    /// ([`join_plans`] moves their pieces by tiles). SOURCE: the original has one act-wide tile space; the room
    /// gap test of `DRLGROOM_LinkNearRoomsByWarp` and the room add 0x07 (absolute room tile x / y) know no cell
    /// alignment, so the original keeps one world across Tamoe Highland / Monastery Gate, Outer Cloister /
    /// Barracks and Inner Cloister / Cathedral as across any open border. Off (`D2R_JOIN_TILES=0`): every
    /// edge needs one cell class, as before. A component whose outdoor levels hold more than one class falls back
    /// to that rule. A neighbour left out is named in the reason; crossing to it reopens. Two overlapping rects
    /// give `[level]` alone.
    ///
    /// The original loads across a border room by room (rooms near). One plan per group is this engine's
    /// approximation of that; the per-room streaming order is not claimed.
    pub fn border_group(&mut self, seed: UserSeed<'_>, difficulty: usize, level: i32) -> Result<(Vec<i32>, String)> {
        let row = self.tables.levels.get(&level).ok_or(SeedWorldError::UnknownLevel(level))?;
        let act_no = row.act;
        let (act, _) = act_for(&self.tables, seed, difficulty, act_index(row.act, level)?)?;
        // A level that is generated and placed: its rect; else None (it joins no group).
        // A level that is generated and placed: its rect and whether it has out rooms (outdoor); else None.
        let rect = |l: i32| -> Option<([i32; 2], [i32; 2], bool)> {
            let r = self.tables.levels.get(&l)?;
            let kind = level_kind(r.drlg, r.act);
            if r.act != act_no || !generated(kind, r.act) {
                return None;
            }
            let outdoor = matches!(kind, LevelKind::Act1Outdoor | LevelKind::Outdoor);
            seed_level(&self.tables, &act, l).ok().map(|s| (s.origin_tiles, s.size_tiles, outdoor))
        };
        let Some(own) = rect(level) else {
            return Ok((vec![level], "the level itself is not generated or not placed".into()));
        };
        let class = |o: [i32; 2]| [o[0].rem_euclid(8), o[1].rem_euclid(8)];
        // The open-border graph restricted to joinable edges. Both rules are symmetric per edge, so the components
        // partition the levels and every level of a group computes the same group.
        let component = |tiles: bool| {
            let mut group = vec![(level, own)];
            let mut skipped: Vec<i32> = Vec::new();
            let mut i = 0;
            while i < group.len() {
                let (from, vis, warp) = (group[i].1, act.vis(group[i].0), act.warp(group[i].0));
                for k in 0..8 {
                    let n = vis[k];
                    if n <= 0 || warp[k] != -1 || group.iter().any(|g| g.0 == n) || skipped.contains(&n) {
                        continue;
                    }
                    match rect(n) {
                        Some(r) if class(r.0) == class(from.0) || (tiles && !(r.2 && from.2)) => group.push((n, r)),
                        _ => skipped.push(n),
                    }
                }
                i += 1;
            }
            (group, skipped)
        };
        type Member = (i32, ([i32; 2], [i32; 2], bool));
        // The first pair of overlapping rects in a group, if any.
        let overlap = |group: &[Member]| {
            group.iter().enumerate().find_map(|(a, ra)| {
                group[a + 1..]
                    .iter()
                    .find(|rb| (0..2).all(|x| ra.1 .0[x] < rb.1 .0[x] + rb.1 .1[x] && rb.1 .0[x] < ra.1 .0[x] + ra.1 .1[x]))
                    .map(|rb| (ra.0.min(rb.0), ra.0.max(rb.0)))
            })
        };
        let (mut group, mut skipped) = component(join_tiles());
        let mut fell_back = None;
        let outdoor: Vec<[i32; 2]> = group.iter().filter(|g| g.1 .2).map(|g| class(g.1 .0)).collect();
        if outdoor.iter().any(|c| *c != outdoor[0]) {
            (group, skipped) = component(false);
            fell_back = Some("outdoor levels of several classes".to_owned());
        } else if let (true, Some((a, b))) = (join_tiles(), overlap(&group)) {
            // A joined component whose rects overlap falls back to the one-class rule,
            // never to the level alone (live run, map seed 2025993473: levels 7 and 28 overlap). Whether the
            // original's rects of these levels overlap or this engine's placement of the preset level differs
            // is UNRESOLVED.
            (group, skipped) = component(false);
            fell_back = Some(format!("the rects of levels {a} and {b} overlap"));
        }
        group.sort_unstable_by_key(|g| g.0);
        let ids: Vec<i32> = group.iter().map(|g| g.0).collect();
        if let Some((a, b)) = overlap(&group) {
            return Ok((vec![level], format!("open-border group {ids:?}: the rects of levels {a} and {b} overlap")));
        }
        skipped.sort_unstable();
        let why = match (ids.len(), skipped.is_empty()) {
            (1, true) => "no open border".to_owned(),
            (_, true) => "open borders (levels.txt Warp -1, act link arrays)".to_owned(),
            (_, false) => format!("open borders (levels.txt Warp -1, act link arrays); open-border neighbours {skipped:?} left out (off this 8-tile cell class, not generated or not placed: a reopen)"),
        };
        let why = match fell_back {
            Some(cause) => format!("{why}; join fell back to one cell class ({cause})"),
            None => why,
        };
        Ok((ids, why))
    }

    /// The rects (`[x, y, width, height]` in act tiles, [`SeedLevel`]) of `levels`, which are of one
    /// act. Act creation and the link builder only: no level is generated. A level without a rect is an error.
    pub fn level_rects(&self, seed: UserSeed<'_>, difficulty: usize, levels: &[i32]) -> Result<Vec<(i32, [i32; 4])>> {
        let Some(&first) = levels.first() else { return Ok(Vec::new()) };
        let act_no = self.tables.levels.get(&first).ok_or(SeedWorldError::UnknownLevel(first))?.act;
        let (act, _) = act_for(&self.tables, seed, difficulty, act_index(act_no, first)?)?;
        levels
            .iter()
            .map(|&l| {
                let row = self.tables.levels.get(&l).ok_or(SeedWorldError::UnknownLevel(l))?;
                if row.act != act_no {
                    return Err(SeedWorldError::Gen(GenError::Data(format!("levels {first} and {l} are of different acts"))));
                }
                let s = seed_level(&self.tables, &act, l)?;
                Ok((l, [s.origin_tiles[0], s.origin_tiles[1], s.size_tiles[0], s.size_tiles[1]]))
            })
            .collect()
    }
}

/// One level inside a [`JoinedPlan`].
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinedLevel {
    pub level: i32,
    pub name: String,
    /// The level's rect origin in act tiles (as [`SeedLevel::origin_tiles`]).
    pub origin_tiles: [i32; 2],
    pub size_tiles: [i32; 2],
    /// The level's origin inside the joined plan, in plan tiles (a multiple of 8 for a level with out rooms;
    /// any tile offset for a maze or preset level with join).
    pub offset_tiles: [i32; 2],
    /// Its pieces in [`MapPlan::pieces`] and its out rooms in `wild.rooms`.
    pub pieces: std::ops::Range<usize>,
    pub wild_rooms: std::ops::Range<usize>,
}

/// Several levels of one act in one plan, at the positions the act's link builder gives them
/// (act tile coordinates; the plan origin is the levels' common top-left corner).
#[derive(Clone, Debug, Serialize)]
pub struct JoinedPlan {
    pub plan: MapPlan,
    pub levels: Vec<JoinedLevel>,
}

impl JoinedPlan {
    /// The centre of level `level` in plan tiles (a play start inside that level).
    pub fn level_centre_tiles(&self, level: i32) -> Option<[f32; 2]> {
        let l = self.levels.iter().find(|l| l.level == level)?;
        Some([l.offset_tiles[0] as f32 + l.size_tiles[0] as f32 * 0.5, l.offset_tiles[1] as f32 + l.size_tiles[1] as f32 * 0.5])
    }

    /// The level points ([`MapPlan::level_points`]) of level `level`'s pieces.
    pub fn level_points(&self, level: i32) -> impl Iterator<Item = &crate::placement::PlanLevelPoint> {
        let pieces = self.levels.iter().find(|l| l.level == level).map(|l| l.pieces.clone()).unwrap_or(0..0);
        self.plan.level_points.iter().filter(move |q| pieces.contains(&(q.piece as usize)))
    }

    /// The town start of level `level` in plan HD units: the level's one type-0 level point
    /// (DS1 style 30, sequence 0), at its tile centre.
    ///
    /// - `DRLG_PresetMapScan` appends style 30..33 cells as level points (warps.md § D1 [C]).
    ///   `LevelPointFind` reads them only for levels with `Levels.Position` set (the five
    ///   towns among them) [C].
    /// - The harness logged `LevelPointPick` with type 0 at the session start in the Act IV
    ///   town (experiments.md, run:2026-10-27-sweep-collision). That type 0 is the start of
    ///   every town is a hypothesis [I].
    /// - None when the level has no type-0 point or several (`LevelPointPick` may then draw
    ///   the level seed; not modelled). Where in the tile the game puts the player and how it
    ///   handles an occupied spot are UNRESOLVED.
    pub fn level_start_hd(&self, level: i32) -> Option<[f32; 2]> {
        let mut it = self.level_points(level).filter(|q| q.kind == 0);
        let q = it.next()?;
        it.next().is_none().then_some([q.hd[0] as f32, q.hd[1] as f32])
    }
}

/// Join level plans of one act and seed into one [`MapPlan`] in act coordinates.
///
/// - The plan origin is the levels' smallest x and z; each level moves by its origin minus
///   that corner, which must be a multiple of 8 tiles (out rooms are 8x8 cells; the link
///   builder places the Act I outdoor grid on 8-tile cells).
/// - join ([`join_tiles`], on by default): only levels with out rooms need whole cells. The corner
///   moves down to their cell class, and a maze or preset level moves by any tile offset: its pieces get
///   explicit tile origins (as maze rooms already have), preset units and level points move by tiles.
/// - Pieces move by whole cells (`origin_tiles` by tiles); out rooms and cells by cells;
///   substitutions and units (`room` in tiles + 1024) and path starts (tiles) by tiles.
/// - `level`, `level_type`, `seed` and `vis` come from the level with out rooms (the floor
///   writer reads the out rooms' DT1 files from `level_type`); a preset level adds only its
///   pieces. Two levels with out rooms must share `level_type` and `act`, else it is an error.
/// - Room flags keep each level's own warp-slot bits (`vis` of its own level).
/// - The joined plan must validate (no overlap).
pub fn join_plans(parts: &[SeedPlan], sizes: &dyn crate::placement::PieceSizes) -> Result<JoinedPlan> {
    let ids: Vec<i32> = parts.iter().map(|p| p.level.level).collect();
    let err = |msg: String| SeedWorldError::Join { levels: ids.clone(), msg };
    let first = parts.first().ok_or_else(|| err("no level".into()))?;
    let mut lo = [0, 1].map(|a| parts.iter().map(|p| p.level.origin_tiles[a]).min().unwrap());
    let hi = [0, 1].map(|a| parts.iter().map(|p| p.level.origin_tiles[a] + p.level.size_tiles[a]).max().unwrap());
    let has_wild = |p: &SeedPlan| !p.plan.wild.rooms.is_empty() || !p.plan.wild.cells.is_empty();
    let wild: Vec<&SeedPlan> = parts.iter().filter(|p| has_wild(p)).collect();
    let tiles = join_tiles();
    if let (true, Some(w)) = (tiles, wild.first()) {
        // join: the corner on the out-room levels' cell class, at or below every level's origin.
        lo = [0, 1].map(|a| lo[a] - (8 - (w.level.origin_tiles[a] - lo[a]).rem_euclid(8)) % 8);
    }
    let main = wild.first().copied().unwrap_or(first);
    for w in &wild {
        if w.plan.level_type != main.plan.level_type || w.plan.act != main.plan.act {
            return Err(err(format!(
                "levels {} and {} both have out rooms with different level types {:?} / {:?}",
                main.level.level, w.level.level, main.plan.level_type, w.plan.level_type
            )));
        }
    }
    if parts.iter().any(|p| p.plan.act != first.plan.act || p.plan.map_seed != first.plan.map_seed) {
        return Err(err("levels of different acts or map seeds".into()));
    }
    let mut plan = MapPlan {
        act: main.plan.act,
        level: main.plan.level,
        level_type: main.plan.level_type,
        seed: main.plan.seed,
        map_seed: main.plan.map_seed,
        difficulty: main.plan.difficulty,
        origin_tiles: lo,
        size_cells: [(hi[0] - lo[0] + 7) / 8, (hi[1] - lo[1] + 7) / 8],
        vis: main.plan.vis,
        pieces: Vec::new(),
        wild: Default::default(),
        preset_units: Vec::new(),
        level_points: Vec::new(),
    };
    let mut levels = Vec::new();
    for p in parts {
        let off = [p.level.origin_tiles[0] - lo[0], p.level.origin_tiles[1] - lo[1]];
        let on_cells = off[0] % 8 == 0 && off[1] % 8 == 0;
        if !on_cells && (!tiles || has_wild(p)) {
            return Err(err(format!("level {} lies {off:?} tiles from the plan origin, not on whole 8-tile cells", p.level.level)));
        }
        let oc = [off[0].div_euclid(8), off[1].div_euclid(8)];
        let pieces = plan.pieces.len()..plan.pieces.len() + p.plan.pieces.len();
        plan.preset_units.extend(p.plan.preset_units.iter().cloned().map(|mut u| {
            u.piece += pieces.start as u32;
            u.subtile = [u.subtile[0] + off[0] * 5, u.subtile[1] + off[1] * 5];
            u.hd = [u.subtile[0] * 2, u.subtile[1] * 2];
            u
        }));
        plan.level_points.extend(p.plan.level_points.iter().cloned().map(|mut q| {
            q.piece += pieces.start as u32;
            q.tile = [q.tile[0] + off[0], q.tile[1] + off[1]];
            q.hd = [q.tile[0] * 10 + 5, q.tile[1] * 10 + 5];
            q
        }));
        let piece_level_id = (p.plan.level != 0 && p.plan.level != plan.level).then_some(p.plan.level);
        let piece_level_type =
            (p.plan.level_type.unwrap_or(2) != plan.level_type.unwrap_or(2)).then_some(p.plan.level_type.unwrap_or(2));
        for q in &p.plan.pieces {
            let mut q = q.clone();
            if q.level_id.is_none() {
                q.level_id = piece_level_id;
            }
            if q.level_type.is_none() {
                q.level_type = piece_level_type;
            }
            if on_cells {
                q.cell = [q.cell[0] + oc[0], q.cell[1] + oc[1]];
                q.origin_tiles = q.origin_tiles.map(|o| [o[0] + off[0], o[1] + off[1]]);
            } else {
                // join: a tile offset; the explicit origin wins and `cell` is its floor (informative).
                let o = q.tile_origin();
                let o = [o[0] + off[0], o[1] + off[1]];
                q.origin_tiles = Some(o);
                q.cell = [o[0].div_euclid(8), o[1].div_euclid(8)];
            }
            plan.pieces.push(q);
        }
        let w = &p.plan.wild;
        let wild_rooms = plan.wild.rooms.len()..plan.wild.rooms.len() + w.rooms.len();
        plan.wild.rooms.extend(w.rooms.iter().cloned().map(|mut r| {
            r.x += oc[0];
            r.y += oc[1];
            r
        }));
        plan.wild.cells.extend(w.cells.iter().cloned().map(|mut c| {
            c.x += oc[0];
            c.y += oc[1];
            c
        }));
        plan.wild.substitutions.extend(w.substitutions.iter().cloned().map(|mut s| {
            s.room = [s.room[0] + off[0], s.room[1] + off[1]];
            s
        }));
        plan.wild.units.extend(w.units.iter().cloned().map(|mut u| {
            u.room = [u.room[0] + off[0], u.room[1] + off[1]];
            u
        }));
        plan.wild.path_starts.extend(w.path_starts.iter().map(|l| l.iter().map(|t| [t[0] + off[0], t[1] + off[1]]).collect()));
        if !w.rooms.is_empty() {
            let flags = if w.room_flags.is_empty() { vec![0; w.rooms.len()] } else { w.room_flags.clone() };
            plan.wild.room_flags.resize(wild_rooms.start, 0);
            plan.wild.room_flags.extend(flags);
        }
        levels.push(JoinedLevel {
            level: p.level.level,
            name: p.level.name.clone(),
            origin_tiles: p.level.origin_tiles,
            size_tiles: p.level.size_tiles,
            offset_tiles: off,
            pieces,
            wild_rooms,
        });
    }
    if plan.wild.room_flags.iter().all(|&f| f == 0) {
        plan.wild.room_flags.clear();
    }
    plan.validate(sizes).map_err(|e| err(e.to_string()))?;
    Ok(JoinedPlan { plan, levels })
}

/// True unless `D2R_JOIN_TILES=0`. Maze and preset levels join a plan at any
/// tile offset ([`join_plans`], [`SeedGenerator::border_group`]); off = every level on whole 8-tile cells.
pub fn join_tiles() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_JOIN_TILES").map_or(true, |v| v.trim() != "0"))
}

impl SeedGenerator {
    /// Levels `levels` of one act generated for the seed and joined into one plan in act
    /// coordinates ([`join_plans`]): e.g. `[1, 2]`, the Rogue Encampment and the Blood Moor,
    /// walkable from the camp through its exit into the moor with no load.
    pub fn joined_plan(&mut self, seed: UserSeed<'_>, difficulty: usize, levels: &[i32], opts: &PlanOptions) -> Result<JoinedPlan> {
        let parts = levels.iter().map(|&l| self.level_plan(seed, difficulty, l, opts)).collect::<Result<Vec<_>>>()?;
        join_plans(&parts, &*self.tables)
    }
}

fn act1_for<'t>(t: &'t Tables, seed: UserSeed<'_>, difficulty: usize) -> Result<(Act<'t>, SeedFacts)> {
    act_for(t, seed, difficulty, 0)
}

/// Levels.txt `Act` (0-based) as an act index.
fn act_index(act: i32, level: i32) -> Result<u8> {
    u8::try_from(act).ok().filter(|&a| a < 5).ok_or_else(|| SeedWorldError::Gen(GenError::Data(format!("level {level}: Levels.txt Act {act}"))))
}

/// The user seed's map seed and the act `index` (0 = Act I) it builds (act creation and link
/// builder only). Every act of a game shares the map seed and the level seed base.
fn act_for<'t>(t: &'t Tables, seed: UserSeed<'_>, difficulty: usize, index: u8) -> Result<(Act<'t>, SeedFacts)> {
    if difficulty > 2 {
        return Err(SeedWorldError::Difficulty(difficulty));
    }
    let (map_seed, grade) = drlg_seed_from_user_seed(seed).map_err(SeedWorldError::Seed)?;
    let act = act_create(t, map_seed, difficulty, index)?;
    let user_seed_source = match seed {
        UserSeed::CommandLine(_) => "command-line",
        UserSeed::MapFile(_) => "map-file",
        UserSeed::LegacyD2s(_) => "legacy-d2s",
    };
    let facts = SeedFacts { user_seed_source, map_seed, drlg_seed: act.level_seed_base, grade, difficulty };
    Ok((act, facts))
}

fn level_kind(drlg: i32, act: i32) -> LevelKind {
    match (drlg, act) {
        (3, 0) => LevelKind::Act1Outdoor,
        (3, _) => LevelKind::Outdoor,
        (1, _) => LevelKind::Maze,
        (2, _) => LevelKind::Preset,
        (d, _) => LevelKind::Other(d),
    }
}

/// Generated by [`SeedGenerator::level_plan`]: outdoor, preset and maze levels of every act.
fn generated(kind: LevelKind, _act: i32) -> bool {
    matches!(kind, LevelKind::Act1Outdoor | LevelKind::Outdoor | LevelKind::Preset | LevelKind::Maze)
}

fn seed_level(t: &Tables, act: &Act<'_>, lid: i32) -> Result<SeedLevel> {
    let row = t.levels.get(&lid).ok_or(SeedWorldError::UnknownLevel(lid))?;
    let kind = level_kind(row.drlg, row.act);
    let (r, origin_source) = match act.rect.get(&lid) {
        Some(r) => (*r, "link-builder"),
        // The Barracks and the River of Flame set their own rect (maze.md § G2, G3): one window, no IO.
        None if matches!(lid, 28 | 107) && kind == LevelKind::Maze => (maze_window(act, lid)?.0.rect, "maze-rooms-bbox"),
        // A preset or maze level the builder does not place: LevelSetPosition (warps.md § C4).
        None if matches!(kind, LevelKind::Preset | LevelKind::Maze) => (level_rect(act, lid)?, "level-set-position"),
        None => return Err(SeedWorldError::NotPlaced { level: lid, name: row.name.clone(), map_seed: act.map_seed }),
    };
    Ok(SeedLevel {
        level: lid,
        name: row.name.clone(),
        kind,
        origin_tiles: [r[0], r[1]],
        size_tiles: [r[2], r[3]],
        generated: generated(kind, row.act),
        origin_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn generator() -> SeedGenerator {
        let root = std::env::var("D2R_ROOT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        d2r_assets::gamefiles::require();
        SeedGenerator::open(&root).expect("open")
    }

    fn sha(plan: &MapPlan) -> String {
        Sha256::digest(serde_json::to_vec_pretty(plan).unwrap()).iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn level_and_difficulty_refs() {
        for (id, name) in NAMES {
            assert_eq!(level_ref(name), Some(id));
            assert_eq!(level_ref(&name.to_ascii_uppercase()), Some(id));
            assert_eq!(level_ref(&id.to_string()), Some(id));
            assert_eq!(level_slug(id), Some(name));
        }
        for (id, name) in ACT1_PRESET {
            assert_eq!((level_ref(name), level_slug(id)), (Some(id), Some(name)));
        }
        assert_eq!(level_ref("8"), Some(8));
        assert_eq!(level_ref("0"), None);
        assert_eq!(level_ref("moor"), None);
        assert_eq!(level_slug(8), Some("den-of-evil"));
        assert_eq!(level_ref("barracks"), Some(28));
        assert_eq!(level_slug(40), Some("lut-gholein"));
        assert_eq!(level_ref("Harrogath"), Some(109));
        for (id, name) in ACTS2TO5_PRESET {
            assert_eq!((level_ref(name), level_slug(id)), (Some(id), Some(name)));
        }
        assert_eq!(difficulty_ref("Hell"), Some(2));
        assert_eq!(difficulty_ref("1"), Some(1));
        assert_eq!(difficulty_ref("3"), None);
    }

    /// `-seed 3101` reaches the generator verbatim; the DRLG start seed matches the live read.
    #[test]
    fn user_seed_3101_drlg_vector() {
        let g = generator();
        let (act, f) = g.act1(UserSeed::CommandLine(3101), 0).unwrap();
        assert_eq!((f.map_seed, f.grade, f.user_seed_source), (3101, Grade::Proven, "command-line"));
        assert_eq!(f.drlg_seed, 0x6747_A4EB);
        assert_eq!(act.level_seed_base, 0x6747_A4EB);
        assert_eq!(f.to_json()["drlgSeed"], "0x6747A4EB");
        assert_eq!(f.to_json()["seedGrade"], "proven");
        assert!(matches!(g.act1(UserSeed::CommandLine(0), 0), Err(SeedWorldError::Seed(SeedPairingError::ZeroSeed))));
        assert!(matches!(g.act1(UserSeed::CommandLine(3101), 3), Err(SeedWorldError::Difficulty(3))));
    }

    /// The historical outdoor_official CLI plan fields are byte-for-byte unchanged
    /// (main 641740b4 / b31faabd, `serde_json::to_vec_pretty`).
    #[test]
    fn cold_plains_plans_unchanged() {
        let mut g = generator();
        for (seed, diff, want) in [
            (3101, 0, "a38e17eb0131e5393e79d49d606c3ba65d5d72e8efba41d8dfb7c55a19d736c2"),
            (12345, 2, "8788303eb8822827ee82ace536676d2c625473c2809f260ab5849edf7b256765"),
        ] {
            let p = g.act1_level_plan(UserSeed::CommandLine(seed), diff, 3, &PlanOptions::default()).unwrap();
            assert_eq!(p.plan.map_seed, Some(seed));
            assert_eq!(p.level.origin_tiles, [984, 1080]);
            assert!(p.variation.is_none());

            let mut q = p.plan;
            assert!(!q.preset_units.is_empty());
            q.preset_units.clear();
            q.level_points.clear();
            // fc1f381e4 added tileBuildSeed and dt1Mask to the exported out rooms.
            // Verify their provenance before projecting onto the historical plan schema.
            let out_rooms = p.layout.rooms.iter().filter(|room| room.piece.is_none());
            assert_eq!(q.wild.rooms.len(), out_rooms.clone().count(), "seed {seed} difficulty {diff}");
            for (room, source) in q.wild.rooms.iter_mut().zip(out_rooms) {
                let cell = [room.x, room.y];
                assert_eq!(cell, source.cell, "seed {seed} difficulty {diff}");
                let grids = source.grids.as_ref().expect("Cold Plains out room has prepared grids");
                assert_eq!(room.tile_build_seed.take(), Some(grids.seed_after), "tile build seed at {cell:?}, seed {seed} difficulty {diff}");
                assert_eq!(room.dt1_mask.take(), Some(source.dt1_mask), "DT1 mask at {cell:?}, seed {seed} difficulty {diff}");
            }
            assert_eq!(sha(&q), want, "seed {seed} difficulty {diff}");
        }
    }

    /// Every Act I outdoor and preset level the world lists generates and validates; the
    /// others name themselves in the error.
    #[test]
    fn act1_world_levels() {
        let mut g = generator();
        for seed in [3101, 12345] {
            let w = g.act1_world(UserSeed::CommandLine(seed), 0).unwrap();
            let made: Vec<i32> = w.levels.iter().filter(|l| l.generated).map(|l| l.level).collect();
            // Moo Moo Farm (39) is placed and generated too; the world export leaves it out.
            let mut want: Vec<i32> = NAMES.iter().chain(ACT1_PRESET.iter()).chain(ACT1_MAZE.iter()).map(|&(id, _)| id).collect();
            want.sort();
            assert_eq!(made, want, "seed {seed}");
            for l in &w.levels {
                let r = g.act1_level_plan(UserSeed::CommandLine(seed), 0, l.level, &PlanOptions::default());
                match r {
                    Ok(p) => {
                        assert!(l.generated);
                        assert_eq!(&p.level, l);
                        assert_eq!(p.plan.level as i32, l.level);
                        assert_eq!(p.plan.origin_tiles, l.origin_tiles, "level {}", l.level);
                    }
                    Err(SeedWorldError::NotGenerated { level, name, kind }) => {
                        assert!(!l.generated);
                        assert_eq!((level, &name, kind), (l.level, &l.name, l.kind));
                    }
                    Err(e) => panic!("seed {seed} level {}: {e}", l.level),
                }
            }
        }
        // The link builder places the town, Monastery Gate and the outdoor levels; the other
        // preset levels and the maze levels take LevelSetPosition, the Barracks its rooms' box.
        let w = g.act1_world(UserSeed::CommandLine(3101), 0).unwrap();
        let ids: Vec<i32> = w.levels.iter().map(|l| l.level).collect();
        assert_eq!(ids, (1..=39).collect::<Vec<_>>());
        let src = |id| w.level(id).map(|l| l.origin_source);
        assert_eq!((src(3), src(26), src(8), src(27), src(28)), (Some("link-builder"), Some("link-builder"), Some("level-set-position"), Some("level-set-position"), Some("maze-rooms-bbox")));
        assert_eq!(w.level(1).map(|l| l.kind), Some(LevelKind::Preset), "Rogue Encampment");
        assert_eq!(w.level(26).map(|l| l.kind), Some(LevelKind::Preset), "Monastery Gate");
        let no = PlanOptions::default();
        assert!(matches!(g.act1_level_plan(UserSeed::CommandLine(3101), 0, 9999, &no), Err(SeedWorldError::UnknownLevel(9999))));
    }

    /// Acts II-V outdoor level names.
    #[test]
    fn acts_2_to_5_outdoor_names() {
        assert_eq!(level_ref("far-oasis"), Some(43));
        assert_eq!(level_ref("Frozen-Tundra"), Some(117));
        assert_eq!(level_slug(108), Some("chaos-sanctuary"));
        for &(lid, name) in &ACTS2TO5_OUTDOOR {
            assert_eq!(level_ref(name), Some(lid));
        }
    }

    /// Every Acts II-V outdoor level's plan for map seeds 3101 and 12345, all difficulties;
    /// Rocky Waste and Valley of Snakes (3101, normal) have the logged rects (outdoor.md worked
    /// example 5). The tiles, out-room LvlSub DS1s and presets of Acts II-V are not in the
    /// extracted trees: run alone with `D2R_GAME_FILES` (`--ignored`). [plans]
    #[test]
    #[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
    fn acts_2_to_5_outdoor_plans_storage() {
        d2r_assets::gamefiles::require();
        let mut g = generator();
        let no = PlanOptions::default();
        for (lid, rect) in [(41, [1000, 920, 80, 80]), (45, [1048, 824, 32, 32])] {
            let p = g.level_plan(UserSeed::CommandLine(3101), 0, lid, &no).unwrap();
            assert_eq!(p.layout.rect, rect, "level {lid}");
            assert_eq!(p.level.kind, LevelKind::Outdoor);
            assert!(p.level.generated);
            assert_eq!(p.level.origin_source, "link-builder");
            assert!(!p.layout.rooms.is_empty());
        }
        for seed in [3101, 12345] {
            for diff in 0..3 {
                for &(lid, name) in &ACTS2TO5_OUTDOOR {
                    let p = g.level_plan(UserSeed::CommandLine(seed), diff, lid, &no).unwrap_or_else(|e| panic!("{name} seed {seed} diff {diff}: {e}"));
                    assert_eq!(p.layout.level, lid);
                }
            }
        }
    }

    /// Rogue Encampment + Blood Moor in one plan at the link builder's act positions.
    #[test]
    fn camp_and_blood_moor_join() {
        assert_eq!(level_refs("rogue-encampment+blood-moor"), Some(vec![1, 2]));
        assert_eq!(level_refs("1+2"), Some(vec![1, 2]));
        assert_eq!(level_refs("blood-moor"), Some(vec![2]));
        assert_eq!(level_refs("rogue-encampment+moor"), None);
        let mut g = generator();
        let opts = PlanOptions::default();
        let camp = g.level_plan(UserSeed::CommandLine(3101), 0, 1, &opts).unwrap();
        let moor = g.level_plan(UserSeed::CommandLine(3101), 0, 2, &opts).unwrap();
        let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts).unwrap();
        // Seed 3101: camp (1104, 1080) 56x40 above the moor (1064, 1120) 96x56.
        assert_eq!(j.plan.origin_tiles, [1064, 1080]);
        assert_eq!(j.plan.size_cells, [12, 12]);
        assert_eq!((j.levels[0].offset_tiles, j.levels[1].offset_tiles), ([40, 0], [0, 40]));
        assert_eq!((j.plan.level, j.plan.level_type, j.plan.vis), (2, moor.plan.level_type, moor.plan.vis));
        assert_eq!(j.plan.pieces.len(), camp.plan.pieces.len() + moor.plan.pieces.len());
        assert_eq!(j.plan.pieces[0].cell, [5, 0]);
        assert_eq!(j.plan.pieces[0].room_seeds, camp.plan.pieces[0].room_seeds);
        for (a, b) in j.plan.pieces[j.levels[1].pieces.clone()].iter().zip(&moor.plan.pieces) {
            assert_eq!((a.cell, a.def, a.file, &a.room_seeds, a.room_flags), ([b.cell[0], b.cell[1] + 5], b.def, b.file, &b.room_seeds, b.room_flags));
        }
        let (w, m) = (&j.plan.wild, &moor.plan.wild);
        assert_eq!((w.rooms.len(), w.room_flags.clone()), (m.rooms.len(), m.room_flags.clone()));
        assert!(w.rooms.iter().zip(&m.rooms).all(|(a, b)| (a.x, a.y, a.init_seed) == (b.x, b.y + 5, b.init_seed)));
        assert!(w.substitutions.iter().zip(&m.substitutions).all(|(a, b)| a.room == [b.room[0], b.room[1] + 40] && a.tile == b.tile));
        assert!(w.units.iter().zip(&m.units).all(|(a, b)| a.room == [b.room[0], b.room[1] + 40] && a.subtile == b.subtile));
        assert!(w.path_starts.iter().flatten().zip(m.path_starts.iter().flatten()).all(|(a, b)| *a == [b[0], b[1] + 40]));
        // The other audited seeds join too (camp south, east, east of the moor).
        for (seed, size) in [(12345, [12, 12]), (777, [19, 7]), (4242, [14, 12])] {
            let j = g.joined_plan(UserSeed::CommandLine(seed), 0, &[1, 2], &opts).unwrap();
            assert_eq!(j.plan.size_cells, size, "seed {seed}");
        }
    }

    /// clientload join: Tamoe Highland, Monastery Gate, Outer Cloister and Barracks (off the outdoor
    /// cell class on this seed) form one open-border group, and its joined plan keeps the outdoor levels on whole
    /// cells while the preset and maze levels move by tiles.
    #[test]
    fn off_class_presets_join_by_tiles() {
        let mut g = generator();
        let seed = UserSeed::CommandLine(1234179226);
        let (ids, why) = g.border_group(seed, 0, 7).unwrap();
        assert!(ids.contains(&26) && ids.contains(&27) && ids.contains(&5), "{ids:?} {why}");
        assert_eq!(g.border_group(seed, 0, 26).unwrap().0, ids, "a partition");
        let j = g.joined_plan(seed, 0, &ids, &PlanOptions::default()).unwrap();
        let mut off_class = 0;
        for l in &j.levels {
            let p = g.level_plan(seed, 0, l.level, &PlanOptions::default()).unwrap();
            assert_eq!([l.origin_tiles[0] - j.plan.origin_tiles[0], l.origin_tiles[1] - j.plan.origin_tiles[1]], l.offset_tiles);
            if !p.plan.wild.rooms.is_empty() {
                assert!(l.offset_tiles.iter().all(|o| o % 8 == 0), "outdoor level {} on cells", l.level);
            } else if l.offset_tiles.iter().any(|o| o % 8 != 0) {
                off_class += 1;
            }
            for (a, b) in j.plan.pieces[l.pieces.clone()].iter().zip(&p.plan.pieces) {
                let (ta, tb) = (a.tile_origin(), b.tile_origin());
                assert_eq!(ta, [tb[0] + l.offset_tiles[0], tb[1] + l.offset_tiles[1]], "level {} piece", l.level);
                assert_eq!((a.def, a.file, &a.room_seeds), (b.def, b.file, &b.room_seeds));
            }
        }
        assert!(off_class > 0, "seed 1234179226 has off-class preset levels in this group");
    }

    /// clientload (join), live run, map seed 2025993473: the joined Dark Wood component overlaps
    /// (levels 7 and 28); the group falls back to the one-class rule ({5, 6, 7}), not to level 5 alone.
    #[test]
    fn an_overlapping_joined_component_falls_back_to_one_class() {
        let mut g = generator();
        let seed = UserSeed::CommandLine(2025993473);
        let (ids, why) = g.border_group(seed, 0, 5).unwrap();
        eprintln!("seed 2025993473 level 5: {ids:?} ({why})");
        assert_eq!(ids, vec![5, 6, 7], "{why}");
        assert!(why.contains("fell back to one cell class (the rects of levels 7 and 28 overlap)"), "{why}");
        for l in [7, 26, 27, 28] {
            let p = g.level_plan(seed, 0, l, &PlanOptions::default()).unwrap();
            eprintln!("seed 2025993473 level {l}: origin {:?} size {:?}", p.level.origin_tiles, p.level.size_tiles);
        }
        assert_eq!(g.border_group(seed, 0, 26).unwrap().0, vec![26, 27], "{why}");
    }

    /// The camp's DS1 object layer as plan preset units (seed 3101: towns1.ds1, 42 records),
    /// carried into the joined camp + moor plan with the camp's offset.
    #[test]
    fn camp_preset_units() {
        let mut g = generator();
        let opts = PlanOptions::default();
        let camp = g.level_plan(UserSeed::CommandLine(3101), 0, 1, &opts).unwrap();
        let u = &camp.plan.preset_units;
        let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
        for x in u {
            assert_eq!(x.piece, 0);
            assert_eq!(x.subtile, x.ds1_subtile, "the camp piece sits at tile (0, 0)");
            assert_eq!(x.hd, [x.subtile[0] * 2, x.subtile[1] * 2]);
            *kinds.entry(format!("{} {} {}", x.unit_type, x.objects_record.map_or(String::new(), |r| r.to_string()), x.class.as_deref().or(x.name.as_deref()).unwrap_or("-"))).or_default() += 1;
        }
        eprintln!("camp 3101 preset units: {kinds:?}");
        assert_eq!(u.len(), 42);
        assert_eq!(u.iter().filter(|x| x.unit_type == 2).count(), 26);
        assert_eq!(u.iter().filter(|x| x.unit_type == 1).count(), 16);
        assert!(u.iter().filter(|x| x.unit_type == 2).all(|x| x.objects_record.is_some() && x.name.is_some()));
        let place = |n: &str| u.iter().filter(|x| x.unit_type == 1 && x.name.as_deref() == Some(n)).count();
        assert_eq!((place("akara"), place("charsi"), place("gheed"), place("kashya"), place("warriv1")), (1, 1, 1, 1, 1));
        assert_eq!((place("rogue1"), place("chicken"), place("cow")), (5, 4, 2));
        let rec = |r: i32| u.iter().filter(|x| x.objects_record == Some(r)).count();
        assert_eq!((rec(37), rec(39), rec(119), rec(267)), (19, 1, 1, 1));
        // JSON field names camp reads.
        let v = serde_json::to_value(&u[0]).unwrap();
        for k in ["piece", "type", "id", "ds1Subtile", "subtile", "hd"] {
            assert!(v.get(k).is_some(), "{k}");
        }
        let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts).unwrap();
        let off = j.levels[0].offset_tiles;
        let moor = g.level_plan(UserSeed::CommandLine(3101), 0, 2, &opts).unwrap();
        assert_eq!(j.plan.preset_units.len(), u.len() + moor.plan.preset_units.len());
        for (a, b) in j.plan.preset_units.iter().zip(u) {
            assert_eq!((a.piece, a.subtile, a.hd), (0, [b.subtile[0] + off[0] * 5, b.subtile[1] + off[1] * 5], [(b.subtile[0] + off[0] * 5) * 2, (b.subtile[1] + off[1] * 5) * 2]));
        }
        let first_moor = j.levels[1].pieces.start as u32;
        assert!(j.plan.preset_units[u.len()..].iter().all(|x| x.piece >= first_moor));
    }

    /// The camp's level points (towns1.ds1 wall layer 0, orientation 10: styles 30, 32, 33) and
    /// the town start (the type-0 point) in the joined camp + moor plan, seed 3101.
    #[test]
    fn camp_level_points_and_start() {
        let mut g = generator();
        let opts = PlanOptions::default();
        let camp = g.level_plan(UserSeed::CommandLine(3101), 0, 1, &opts).unwrap();
        let pts: Vec<_> = camp.plan.level_points.iter().map(|q| (q.piece, q.kind, q.main, q.sub, q.ds1_tile, q.tile)).collect();
        assert_eq!(pts, vec![(0, 0, 30, 0, [26, 24], [26, 24]), (0, 10, 32, 0, [28, 24], [28, 24]), (0, 11, 33, 0, [30, 31], [30, 31])]);
        let v = serde_json::to_value(&camp.plan.level_points[0]).unwrap();
        for k in ["piece", "type", "main", "sub", "ds1Tile", "tile", "hd"] {
            assert!(v.get(k).is_some(), "{k}");
        }
        let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts).unwrap();
        assert_eq!(j.levels[0].offset_tiles, [40, 0]);
        let camp_pts: Vec<_> = j.level_points(1).map(|q| (q.kind, q.hd)).collect();
        assert_eq!(camp_pts, vec![(0, [665, 245]), (10, [685, 245]), (11, [705, 315])]);
        assert_eq!(j.level_start_hd(1), Some([665.0, 245.0]));
        // The Blood Moor (Position 0) has no type-0 point.
        assert_eq!(j.level_start_hd(2), None);
        eprintln!("moor 3101 level points: {:?}", j.level_points(2).collect::<Vec<_>>());
    }

    /// Acts II-V maze level names: unique, round-trip, no clash with the other tables.
    #[test]
    fn acts_2_to_5_maze_names() {
        for (id, name) in ACTS2TO5_MAZE {
            assert_eq!((level_ref(name), level_slug(id)), (Some(id), Some(name)));
        }
        assert_eq!(level_ref("act3-sewers-level-1"), Some(92));
        assert_eq!(level_ref("sewers-level-1"), Some(47));
        assert_eq!(level_ref("River-of-Flame"), Some(107));
    }

    #[test]
    fn native_summit_plan_resolves_the_altar_and_statues() {
        let mut g = generator();
        let plan = |g: &mut SeedGenerator, level| {
            g.level_plan(UserSeed::CommandLine(3101), 2, level, &PlanOptions::default()).unwrap().plan
        };
        let summit = plan(&mut g, 137);
        assert!(summit.level_points.iter().any(|p| p.kind == 11 && p.tile == [10, 25]), "portal arrival");
        let objects: Vec<_> = summit.preset_units.iter().filter(|u| u.unit_type == 2)
            .map(|u| (u.id, u.objects_record, u.class.as_deref())).collect();
        assert_eq!(objects, [
            (150, Some(583), Some("ColossalAltar")),
            (151, Some(584), Some("colossal_statue_1")),
            (152, Some(585), Some("colossal_statue_2")),
            (153, Some(586), Some("colossal_statue_3")),
        ]);
        let classic = plan(&mut g, 120);
        assert!(classic.preset_units.iter().any(|u| u.objects_record == Some(546)));
        assert!(!classic.preset_units.iter().any(|u| matches!(u.objects_record, Some(583..=586))));
    }

    /// Every Acts II-V preset level's plan for map seeds 3101 and 12345, all difficulties:
    /// DrlgType 2, generated, one piece of the level's own `Def` over the level rect; Lut
    /// Gholein's file index is Rocky Waste's link side (warps.md § C1), every other index the
    /// create-time `RangeB(Files)` on `Init(base + id)` (README steps 3, 6). The DS1s are not
    /// in the extracted trees: run alone with `D2R_GAME_FILES` (`--ignored`). [plans]
    #[test]
    #[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
    fn acts_2_to_5_preset_plans_storage() {
        use super::super::outdoor_official::Rng;
        d2r_assets::gamefiles::require();
        let mut g = generator();
        let no = PlanOptions::default();
        for seed in [3101, 12345] {
            for diff in 0..3 {
                for &(lid, name) in &ACTS2TO5_PRESET {
                    let row = &g.tables().levels[&lid];
                    let (want_idx, base) = {
                        let (act, _) = act_for(g.tables(), UserSeed::CommandLine(seed), diff, act_index(row.act, lid).unwrap()).unwrap();
                        let p = g.tables().prest_by_level(lid).unwrap();
                        let create = if p.files != 0 { Rng::init(act.level_seed_base.wrapping_add(lid as u32)).range(p.files) as i32 } else { -1 };
                        let idx = if lid == 40 { act.lut_idx } else if create == -1 { 0 } else { create };
                        (idx, act.level_seed_base)
                    };
                    let p = g.level_plan(UserSeed::CommandLine(seed), diff, lid, &no).unwrap_or_else(|e| panic!("{name} seed {seed} diff {diff}: {e}"));
                    assert_eq!((p.level.kind, p.level.generated, p.layout.level), (LevelKind::Preset, true, lid), "{name}");
                    assert_eq!(p.plan.pieces.len(), 1, "{name}");
                    let piece = &p.plan.pieces[0];
                    let def = g.tables().prest_by_level(lid).unwrap().def;
                    assert_eq!((piece.def as i32, piece.file as i32), (def, want_idx), "{name} seed {seed} diff {diff} base {base:08X}");
                    assert_eq!(p.plan.origin_tiles, [p.layout.rect[0], p.layout.rect[1]], "{name}");
                    let cells = [(p.layout.rect[2] + 7) / 8, (p.layout.rect[3] + 7) / 8];
                    assert_eq!(piece.room_seeds.len() as i32, cells[0] * cells[1], "{name}");
                }
            }
        }
    }

    /// Act I preset levels (README steps 2-6, warps.md § C4) against hand-derived expectations
    /// from the spec: rect, file index, room count and the room-seed chain.
    #[test]
    fn act1_preset_levels() {
        use super::super::outdoor_official::{drop_roll_draws, load_preset_ds1, Rng};
        let mut g = generator();
        let no = PlanOptions::default();
        for (seed, diff) in [(3101, 0), (12345, 2), (21, 1)] {
            let (town_idx, idx27, base, r26) = {
                let (act, _) = g.act1(UserSeed::CommandLine(seed), diff).unwrap();
                (act.town_idx, act.idx27, act.level_seed_base, act.rect[&26])
            };
            // Rogue Encampment: Def 1, Files 0 (no draw), index = the link builder's town dir,
            // 56 x 40 -> 7 x 5 = 35 rooms (README step note 5).
            let p = g.act1_level_plan(UserSeed::CommandLine(seed), diff, 1, &no).unwrap();
            let piece = &p.plan.pieces[0];
            assert_eq!((piece.def, piece.file as i32, piece.cell), (1, town_idx, [0, 0]), "seed {seed}");
            assert_eq!((piece.size_tiles, p.plan.size_cells, piece.room_seeds.len()), (Some([56, 40]), [7, 5], 35));
            assert_eq!((piece.room_flags, p.plan.wild.rooms.len()), (0, 0));
            // Independent chain: Init(base + 1); the map scan's drop rolls (Scan 1); then per
            // room Step(L); R = Init(L.low); Step(R).
            let ds1 = g.tables().prest(1).unwrap().file[town_idx as usize].clone();
            let d = load_preset_ds1(&mut g.src, &ds1).unwrap();
            let drops = drop_roll_draws(g.tables(), &d).unwrap();
            let mut l = Rng::init(base.wrapping_add(1));
            for _ in 0..drops {
                l.step();
            }
            let want: Vec<u32> = (0..35)
                .map(|_| {
                    l.step();
                    let mut r = Rng::init(l.low);
                    r.step()
                })
                .collect();
            assert_eq!(piece.room_seeds, want);
            assert_eq!(p.layout.pieces[0].drop_draws, drops);
            // Monastery Gate: placed by the builder; Def 165 Files 1 (one draw, index 0);
            // 64 x 18 -> 8 x 3 rooms with a 2-tile last row; Scan = Pops = 0 (no drop rolls).
            let p = g.act1_level_plan(UserSeed::CommandLine(seed), diff, 26, &no).unwrap();
            let piece = &p.plan.pieces[0];
            assert_eq!((piece.def, piece.file, piece.room_seeds.len(), p.plan.size_cells), (165, 0, 24, [8, 3]));
            let mut l = Rng::init(base.wrapping_add(26));
            l.step();
            l.step();
            assert_eq!(piece.room_seeds[0], Rng::init(l.low).step());
            // Outer Cloister: LevelSetPosition from Monastery Gate (OffsetY -40); index from the
            // level-6 act draw, else the create-time RangeB(3), equal to the build Range(3).
            let p = g.act1_level_plan(UserSeed::CommandLine(seed), diff, 27, &no).unwrap();
            assert_eq!(p.plan.origin_tiles, [r26[0], r26[1] - 40]);
            let create = Rng::init(base.wrapping_add(27)).range(3);
            assert_eq!(p.plan.pieces[0].file as u32, idx27.unwrap_or(create), "seed {seed}");
            assert_eq!((p.plan.pieces[0].def, p.plan.pieces[0].room_seeds.len()), (166, 35));
            // Cathedral: Depend 32 (Inner Cloister at 4000, 1000) + (-4, -34); 28 x 34 -> 4 x 5.
            let p = g.act1_level_plan(UserSeed::CommandLine(seed), diff, 33, &no).unwrap();
            assert_eq!((p.plan.origin_tiles, p.plan.size_cells), ([3996, 966], [4, 5]));
            // Tristram: 43 x 48 at (5000, 1000) -> 6 x 6 rooms.
            let p = g.act1_level_plan(UserSeed::CommandLine(seed), diff, 38, &no).unwrap();
            assert_eq!((p.plan.origin_tiles, p.plan.size_cells, p.plan.pieces[0].room_seeds.len()), ([5000, 1000], [6, 6], 36));
        }
    }

    struct Labelled;
    impl VariationDrawSource for Labelled {
        fn label(&self) -> &str {
            "test-only"
        }
        fn draw(&mut self, _: &super::super::assembly::VariationVisit<'_>) -> Option<u32> {
            None
        }
    }

    /// The variation seam passes through unchanged and does not change the plan.
    #[test]
    fn variation_seam_passes_through() {
        let mut g = generator();
        let f: VariationFactory = Arc::new(|| Box::new(Labelled));
        let opts = PlanOptions { variation: Some(f.clone()) };
        let a = g.act1_level_plan(UserSeed::CommandLine(3101), 0, 17, &opts).unwrap();
        let b = g.act1_level_plan(UserSeed::CommandLine(3101), 0, 17, &PlanOptions::default()).unwrap();
        assert!(Arc::ptr_eq(a.variation.as_ref().unwrap(), &f));
        assert_eq!(sha(&a.plan), sha(&b.plan));
        assert_eq!(a.facts_json()["variationDrawSource"], "set");
        assert_eq!(b.facts_json()["variationDrawSource"], "omitted");
        assert_eq!(a.variation.as_ref().unwrap()().label(), "test-only");
    }
}
