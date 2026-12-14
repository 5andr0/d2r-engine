//! path: each monster kind thinks with its own AI function, as the
//! classic reference does, instead of the one Hell Bovine chase of monster. Every number comes from the installed
//! monstats / monstats2 row of the kind (`AI`, `aidel`, `aidist`, `aip1..aip8` by difficulty, `SetBoss`, `mWL`,
//! `MeleeRng`, `Skill1..3`); the code holds no per-monster constant.
//!
//! Sources (classic reference D2MOO 2eef3a65, the pinned copy in `.local/research/d2moo`):
//! - D2Game AiThink.cpp: the AI table (target selection mode 1 for every AI below), `AITHINK_ExecuteMonsterAiTick`,
//!   `AITHINK_Fn002_Skeleton`, `Fn003_Zombie`, `Fn006_Fallen`, `Fn007_Brute`, `Fn010_CorruptRogue`, `Fn014_QuillRat`,
//!   `Fn036_CorruptLancer`;
//! - D2Game AI/AiTactics.cpp: `AITACTICS_FindTargetOrIdleInNeutralMode`, `IdleInNeutralMode` / `Idle`, `SetVelocity`,
//!   `MoveToTarget` and its walk / run wrappers, `D2GAME_AICORE_Escape`, `WalkCloseToUnit`,
//!   `WalkToTargetWithRandomPathType`;
//! - D2Game AI/AiUtil.cpp: `AIUTIL_FindAiTarget`, `AIUTIL_GetDistanceToCoordinates_NoUnitSize`, hit-state test
//!   (AI state 3 or 19);
//! - D2Game AI/AiGeneral.cpp: `AIGENERAL_GetMinionOwner`, `AllocCommandsForMinions`, `CopyAiCommand`,
//!   `FreeCurrentAiCommand`; D2Game MonsterSpawn.cpp `MONSTERSPAWN_SpawnMinionParty` (the `SetBoss` owner links);
//! - D2Game MonsterMode.cpp: the think after a mode end (`MONSTERMODE_StartNeutral`: `aidel`), the walk end think,
//!   the AI state of a mode change, the velocity parameters taken by the next move (`unk0x18` / `nVelocity` /
//!   `unk0x20`, new distance 5 when unset), and D2Common Units.cpp `UNITS_UpdateRunWalkAnimRateAndVelocity`.
//!
//! Status words: SOURCE = ported rule; HOST POLICY = the viewer's own choice where it lacks the original system;
//! HYPOTHESIS = an untested reading; UNRESOLVED = not known. The status of every rule is listed in
//! wiki/Technical/Unit pathing.md ("Monster AI") and in [`MonsterAi::report`].
//!
//! `D2R_MONSTER_AI=0` turns the port off: every kind keeps the monster cow chase.

use crate::map_monsters::{in_melee_range_on, HD_PER_S_PER_VELOCITY};
use crate::map_units::{D2Seed, UnitEventKind, UnitId, UnitKind, UnitMode, UnitRegistry, HD_PER_SUBTILE};
use d2r_game::path::{self, Chaser, FrameBudget, Occupancy, PathGrid, UnitSize, WithUnits};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// Off switch of the port (`0`: the monster cow chase for every kind). ON by default.
pub const AI_ENV: &str = "D2R_MONSTER_AI";

/// The port is on unless [`AI_ENV`] is `0`.
pub fn ai_on() -> bool {
    ai_on_from(std::env::var(AI_ENV).ok().as_deref())
}
/// [`ai_on`] of a given variable value.
pub fn ai_on_from(v: Option<&str>) -> bool {
    v.map_or(true, |v| v.trim() != "0")
}

/// SOURCE (D2MOO `LEVEL_BURIALGROUNDS`, the levels.txt row `Burial Grounds` Id 17): the level where a Zombie always
/// runs (`AITHINK_Fn003_Zombie`).
pub const LEVEL_BURIALGROUNDS: i32 = 17;
/// SOURCE (`AIUTIL_FindAiTarget`): the target range when monstats `aidist` is 0.
pub const DEFAULT_AIDIST: i32 = 35;
/// SOURCE (`MONSTERMODE_StartNeutral`): the think delay when monstats `aidel` is not positive.
pub const DEFAULT_AIDEL: i32 = 15;
/// SOURCE (MonsterMode.cpp mode change, `dwNewDist`): the Toward step count of a move whose AI set none.
pub const DEFAULT_NEW_DIST: u32 = 5;
/// The base move-velocity percent of a monster in D2R (wiki/Technical/Monster spawning and AI.md, the 75 inside
/// [`HD_PER_S_PER_VELOCITY`]). HYPOTHESIS: the AI velocity percent adds to it as `STAT_VELOCITYPERCENT` adds to
/// the classic base (`UNITS_UpdateRunWalkAnimRateAndVelocity`: base + stat, at least 25).
pub const BASE_VELOCITY_PCT: i32 = 75;
/// HOST POLICY: the AI roll stream of a unit is its own seed of the map seed and the unit id with this stream tag
/// (the original continues the unit seed after spawn; the host does not keep the spawn seed, monster note).
const AI_SEED_STREAM: u64 = 0x1161_A1A1_0000_0000;

/// The classic mode numbers the AI state stores (D2MOO `MONMODE_*`).
pub fn mode_index(m: UnitMode) -> u32 {
    match m {
        UnitMode::Death => 0,
        UnitMode::Neutral => 1,
        UnitMode::Walk => 2,
        UnitMode::GetHit => 3,
        UnitMode::Attack1 => 4,
        UnitMode::Attack2 => 5,
        UnitMode::Block => 6,
        // Monmode.txt row 7 `cast` SC. A monseq cast (seq_andarielspray) is
        // SOURCE mode SQ 14 playing SC frames; the unit side plays the SC clip either way.
        UnitMode::Cast => 7,
        UnitMode::Dead => 12,
        // MONMODE_KNOCKBACK.
        UnitMode::Knockback => 13,
        // Monmode.txt row 15 `run` RN (SOURCE, installed table row order).
        UnitMode::Run => 15,
        // Monmode.txt row 8 `skill1` S1 (MONMODE_SKILL1).
        UnitMode::Skill1 => 8,
        // Monmode.txt row 9 `skill2` S2 (MONMODE_SKILL2).
        UnitMode::Skill2 => 9,
        UnitMode::Skill3 => 10, // monmode.txt, skill3 S3
        UnitMode::HirelingJab => 14, // monmode.txt, sequence SQ
    }
}

/// The AI functions ported here (the D2MOO AI table rows; monstats `AI` names the row).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AiFn {
    Skeleton,
    Zombie,
    Fallen,
    Brute,
    FallenShaman,
    Goatman,
    BloodHawk,
    FoulCrowNest,
    CorruptArcher,
    SkeletonBow,
    SkeletonMage,
    Bighead,
    Wraith,
    Fetish,
    Arach,
    Vampire,
    Andariel,
    BloodRaven,
    CorruptRogue,
    QuillRat,
    CorruptLancer,
    Griswold,
    Smith,
}

impl AiFn {
    /// The function of a monstats `AI` value. SOURCE: the D2MOO table function of the same name (monai.txt is not in
    /// the extracted tables: the row index of the name was not checked against it, HYPOTHESIS that the names match).
    pub fn from_ai_name(name: &str) -> Option<Self> {
        Some(match name.trim() {
            "Skeleton" => Self::Skeleton,
            "Zombie" => Self::Zombie,
            "Fallen" => Self::Fallen,
            "Brute" => Self::Brute,
            "FallenShaman" => Self::FallenShaman,
            "Goatman" => Self::Goatman,
            "BloodHawk" => Self::BloodHawk,
            "FoulCrowNest" => Self::FoulCrowNest,
            "CorruptArcher" => Self::CorruptArcher,
            "SkeletonBow" => Self::SkeletonBow,
            "SkeletonMage" => Self::SkeletonMage,
            "Bighead" => Self::Bighead,
            "Wraith" => Self::Wraith,
            "Fetish" => Self::Fetish,
            "Arach" => Self::Arach,
            "Vampire" => Self::Vampire,
            "Andariel" => Self::Andariel,
            "BloodRaven" => Self::BloodRaven,
            "CorruptRogue" => Self::CorruptRogue,
            "QuillRat" => Self::QuillRat,
            "CorruptLancer" => Self::CorruptLancer,
            "Griswold" => Self::Griswold,
            "Smith" => Self::Smith,
            _ => return None,
        })
    }
    /// The classic function (report and start line).
    pub fn source(self) -> &'static str {
        match self {
            Self::Skeleton => "AITHINK_Fn002_Skeleton",
            Self::Zombie => "AITHINK_Fn003_Zombie",
            Self::Fallen => "AITHINK_Fn006_Fallen",
            Self::Brute => "AITHINK_Fn007_Brute",
            Self::FallenShaman => "AITHINK_Fn013_FallenShaman",
            Self::Goatman => "AITHINK_Fn012_019_Goatman_Swarm",
            Self::BloodHawk => "AITHINK_Fn005_BloodHawk",
            Self::FoulCrowNest => "AITHINK_Fn043_FoulCrowNest",
            Self::CorruptArcher => "AITHINK_Fn035_CorruptArcher",
            Self::SkeletonBow => "AITHINK_Fn037_SkeletonBow",
            Self::SkeletonMage => "AITHINK_Fn064_SkeletonMage",
            Self::Bighead => "AITHINK_Fn004_Bighead",
            Self::Wraith => "AITHINK_Fn009_Wraith",
            Self::Fetish => "AITHINK_Fn030_Fetish",
            Self::Arach => "AITHINK_Fn026_Arach",
            Self::Vampire => "AITHINK_Fn028_Vampire",
            Self::Andariel => "AITHINK_Fn034_Andariel",
            Self::BloodRaven => "AITHINK_Fn059_BloodRaven",
            Self::CorruptRogue => "AITHINK_Fn010_CorruptRogue",
            Self::QuillRat => "AITHINK_Fn014_QuillRat",
            Self::CorruptLancer => "AITHINK_Fn036_CorruptLancer",
            Self::Griswold => "AITHINK_Fn090_Griswold",
            Self::Smith => "AITHINK_Fn098_Smith",
        }
    }
}

/// The AI columns of one monstats / monstats2 row at one difficulty.
#[derive(Clone, Debug, PartialEq)]
pub struct AiRow {
    pub monstats: String,
    /// monstats `AI`.
    pub ai: String,
    /// The ported function (None: the cow chase stays, UNRESOLVED).
    pub fun: Option<AiFn>,
    /// 0 Normal, 1 Nightmare, 2 Hell.
    pub difficulty: usize,
    /// monstats `aidel` / `aidel(N)` / `aidel(H)` as written (empty = 0).
    pub aidel: i32,
    /// monstats `aidist` / `(N)` / `(H)` as written (empty = 0).
    pub aidist: i32,
    /// monstats `aip1..aip8` of the difficulty (empty = 0); `aip[0]` is the source's param 0.
    pub aip: [i32; 8],
    /// monstats `SetBoss` (a party first unit becomes the owner of its minions).
    pub set_boss: bool,
    /// monstats2 `mWL` (the unit has a walk mode).
    pub walk_mode: bool,
    pub curse_attack1: bool,
    pub curse_run: bool,
    /// monstats2 `MeleeRng`.
    pub melee_rng: i32,
    /// monstats `Skill1..Skill3` (the Corrupt Lancer skill branch; no monster skill is ported).
    pub skills: [String; 3],
    /// monstats `MissA1` / `MissA2` (an attack with a missile is withheld until the missile is approved).
    pub miss_a: [String; 2],
    /// Monstats `boss` (classic `MONSTERS_IsBoss`; the D2R flag byte's column is HYPOTHESIS).
    pub boss: bool,
    /// Monstats `*hcIdx` (the pre-action names the Summoner, 250).
    pub hc_idx: i32,
}

impl AiRow {
    /// SOURCE: `aidel`, 15 when not positive.
    pub fn think_delay(&self) -> u64 {
        if self.aidel > 0 {
            self.aidel as u64
        } else {
            DEFAULT_AIDEL as u64
        }
    }
    /// SOURCE: `aidist`, 35 when 0.
    pub fn target_range(&self) -> i32 {
        if self.aidist != 0 {
            self.aidist
        } else {
            DEFAULT_AIDIST
        }
    }
    /// SOURCE `AI_GetParamValue`: `wAiParam[param][difficulty]`.
    pub fn param(&self, i: usize) -> i32 {
        self.aip.get(i).copied().unwrap_or(0)
    }
    /// The HOST POLICY decisions of this kind (root 12:18: printed on the kind's console line).
    pub fn host_notes(&self) -> Vec<String> {
        let mut n = Vec::new();
        for (i, m) in self.miss_a.iter().enumerate() {
            if !m.is_empty() {
                n.push(format!("Seam B: an A{} decision plays A{} and launches {m} at its action frame (map_monster_missile, NOT approved by the user); with {}=0 or the row not installed it stands in neutral and thinks after aidel (HOST POLICY)", i + 1, i + 1, crate::map_monster_missile::MONSTER_MISSILES_ENV));
            }
        }
        if self.fun == Some(AiFn::Fallen) {
            n.push("HOST POLICY: SKILL2 (no clip binding) stands in neutral and thinks after aidel".into());
        }
        if self.fun == Some(AiFn::FoulCrowNest) {
            n.push(format!("HOST POLICY: Skill1 {:?} (the crow spawn is not ported) is withheld: the decision idles 20..29 frames and does not count toward aip3", self.skills[0]));
        }
        if self.fun == Some(AiFn::FallenShaman) {
            n.push(format!("HOST POLICY: Skill1 {:?} (corpse revive not ported) and Skill2 {:?} (missile not approved) are withheld: the decision stands in neutral and thinks after aidel", self.skills[0], self.skills[1]));
        }
        n
    }
}

/// The header-keyed cells of the row `id` of a tab-separated table.
fn row(text: &str, id: &str) -> Option<HashMap<String, String>> {
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next()?.split('\t').collect();
    let row = lines.map(|l| l.split('\t').collect::<Vec<_>>()).find(|c| c.first().is_some_and(|v| v.trim().eq_ignore_ascii_case(id)))?;
    Some(head.iter().zip(row).map(|(h, v)| (h.trim().to_string(), v.trim().to_string())).collect())
}

/// The AI row of monstats `id` at `difficulty` (0..2) from the installed `monstats.txt` and `monstats2.txt` text.
/// SOURCE columns; an empty number cell reads 0 (the compiled table). monstats2 is keyed by monstats `MonStatsEx`
/// (empty: the monstats Id).
pub fn ai_row(monstats: &str, monstats2: &str, id: &str, difficulty: usize) -> Result<AiRow, String> {
    let d = difficulty.min(2);
    let ms = row(monstats, id).ok_or_else(|| format!("monstats.txt has no row {id}"))?;
    let ex = ms.get("MonStatsEx").filter(|v| !v.is_empty()).cloned().unwrap_or_else(|| id.to_string());
    let ms2 = row(monstats2, &ex).ok_or_else(|| format!("monstats2.txt has no row {ex}"))?;
    let suffix = ["", "(N)", "(H)"][d];
    let num = |row: &HashMap<String, String>, c: &str| -> Result<i32, String> {
        match row.get(c).map(|v| v.as_str()) {
            None => Err(format!("no column {c} (row {id})")),
            Some("") => Ok(0),
            Some(v) => v.parse::<i32>().map_err(|e| format!("{id} {c} = {v:?}: {e}")),
        }
    };
    let mut aip = [0; 8];
    for (i, p) in aip.iter_mut().enumerate() {
        *p = num(&ms, &format!("aip{}{suffix}", i + 1))?;
    }
    let ai = ms.get("AI").cloned().unwrap_or_default();
    let text = |c: &str| ms.get(c).cloned().unwrap_or_default();
    Ok(AiRow {
        monstats: id.to_string(),
        fun: AiFn::from_ai_name(&ai),
        ai,
        difficulty: d,
        aidel: num(&ms, &format!("aidel{suffix}"))?,
        aidist: num(&ms, &format!("aidist{suffix}"))?,
        aip,
        set_boss: num(&ms, "SetBoss")? != 0,
        walk_mode: num(&ms2, "mWL")? != 0,
        curse_attack1: text("interact") != "1" && ms2.get("mA1").is_some_and(|v| v == "1"),
        curse_run: ms2.get("mRN").is_some_and(|v| v == "1"),
        melee_rng: num(&ms2, "MeleeRng")?,
        skills: [text("Skill1"), text("Skill2"), text("Skill3")],
        miss_a: [text("MissA1"), text("MissA2")],
        boss: num(&ms, "boss")? != 0,
        hc_idx: num(&ms, "*hcIdx").or_else(|_| num(&ms, "hcIdx"))?,
    })
}

/// What a move aims at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goal {
    /// The target unit (the character), followed while it moves.
    Target,
    /// A sub-tile cell.
    Cell([i32; 2]),
}

/// One running walk or run (`MONMODE_WALK` / `MONMODE_RUN` started by `AITACTICS_MoveToTarget`).
#[derive(Clone, Debug)]
#[allow(dead_code)] // `run` and `path_type` are read by the Debug dump only until the registry has a run mode / circle paths.
struct Move {
    goal: Goal,
    run: bool,
    /// The AI velocity percent of this move (`STAT_VELOCITYPERCENT`).
    vel_pct: i32,
    /// `nDistMax` of the move (the new distance): Toward steps of the source path.
    dist_max: u32,
    /// `nStepNum` = bStep - 1: a target move ends when the unit distance is at most this.
    step_num: i32,
    /// Path types other than the default (5 / 6 circle): UNRESOLVED port, kept for the report.
    path_type: u8,
    cells: u32,
    last_cell: [i32; 2],
}

/// `SetVelocityParams` waiting for the next move (each set only when nonzero; the next mode change takes them).
#[derive(Clone, Copy, Debug, Default)]
struct VelParams {
    path_type: u8,
    vel: i32,
    new_dist: u32,
}

/// The AI control of one unit (`D2AiControlStrc` / `D2AiParamStrc` parts the ported functions use).
#[derive(Clone, Debug)]
struct UnitAi {
    curse_target: Option<crate::corpse::LivingHandle>,
    special: Option<crate::map_units::MonsterCurseKind>,
    seed: D2Seed,
    /// Frame of the pending `EVENTTYPE_AITHINK` (None: no think pending).
    next_think: Option<u64>,
    /// `MONSTER_GetAiState`.
    ai_state: u32,
    /// `dwAiParam[0..3]`.
    param: [i32; 3],
    /// Queued AI commands (every command here is `nCmdParam[0] = 1`, so a count holds the queue).
    commands: u32,
    last_mode: UnitMode,
    /// A get-hit started since the last tick (registry `Hit` event with `get_hit`).
    got_hit: bool,
    mv: Option<Move>,
    chaser: Chaser,
    pending: VelParams,
    /// ai flag 0x40 (`MoveToTarget` flag 1): the next target search tests collision. Line of sight is UNRESOLVED.
    flag_0x40: bool,
    /// A queued skill cast ([`SkillCast`]): the frame it was queued and whether monster took it (or its mode
    /// was seen).
    cast: Option<(u64, bool)>,
    /// Blood Raven's AI command 10 (`nCmdParam[1..2]`): the home sub-tile, set at the first think.
    home: Option<[i32; 2]>,
    /// AI control flag 0x10, set by the pre-action taunt (once per AI control).
    flag_0x10: bool,
}

/// One monster skill the AI decided (SOURCE `AITACTICS_UseSequenceSkill` / `AITACTICS_UseSkill`); monster drains
/// these with [`MonsterAi::take_skill_casts`] and plays the `Sk<slot>mode` sequence / mode.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillCast {
    pub unit: UnitId,
    pub monstats: String,
    /// monstats `Skill<slot>`.
    pub skill: String,
    /// 1..3.
    pub slot: usize,
    /// monstats `Sk<slot>mode` (e.g. `seq_shamanresurrect`).
    pub mode: String,
    /// SOURCE (Monster.cpp): monstats `Sk<slot>lvl` + difficultylevels `MonsterSkillBonus`.
    pub level: i32,
    /// The target position (the character here).
    pub target: [f32; 3],
    /// The target unit (a corpse for Resurrect; None = the character).
    pub target_unit: Option<UnitId>,
}

/// HOST POLICY guard: a queued cast that nobody takes ([`MonsterAi::take_skill_casts`]) frees the AI after this
/// many frames (then it thinks after `aidel`).
pub const CAST_START_GUARD: u64 = 25;

/// Decisions per kind.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct AiStats {
    pub thinks: u64,
    pub no_target: u64,
    pub idles: u64,
    pub walks: u64,
    pub runs: u64,
    pub wanders: u64,
    pub escapes: u64,
    pub moves_failed: u64,
    pub attack1: u64,
    pub attack2: u64,
    /// Attacks whose missile is withheld (`MissA1` / `MissA2` set) and SKILL2: HOST neutral, think after `aidel`.
    pub withheld_attacks: u64,
    pub skill2: u64,
    pub flees: u64,
    /// Monster skill decisions (`AITACTICS_UseSkill`: SpiderLay, the Vampire spells, AndrialSpray, AndyPoisonBolt):
    /// HOST POLICY withheld (no monster skill approved), neutral, think after `aidel`.
    pub skills_withheld: u64,
    /// Flees whose dying unit was a SetBoss party leader (report; the SOURCE rule takes any dying monster).
    pub flees_from_leader: u64,
    pub flee_sounds: u64,
    pub commands_given: u64,
    pub commands_followed: u64,
    /// HOST guard: a neutral unit left without a pending think got one after `aidel`.
    pub host_think_guard: u64,
    /// Moves with a circle path type (5 / 6, UNRESOLVED port: the plain path is used).
    pub circle_moves: u64,
    /// Corrupt Lancer skill branches skipped (no monster skill ported).
    pub skills_skipped: u64,
    /// Fallen Shaman Skill1 (Resurrect) decisions on a dead minion: withheld (HOST neutral, think after `aidel`).
    pub resurrects_withheld: u64,
    /// Fallen Shaman Skill2 (ShamanFire) decisions: withheld (HOST neutral, think after `aidel`) while the skill is not
    /// ready ([`MonsterAi::skill_ready`]).
    pub shots_withheld: u64,
    /// Skill casts queued for monster ([`SkillCast`]).
    pub skill_casts: u64,
    /// Queued casts whose mode never started (HOST guard [`CAST_START_GUARD`]).
    pub cast_guards: u64,
    /// Skill event frames: missiles launched / other srvdofunc / withheld.
    pub skill_missiles: u64,
    pub skill_not_missile: u64,
    pub skill_frames_withheld: u64,
    /// Foul Crow Nest Skill1 (Nest) spawn decisions: withheld (HOST idle 20..29, not counted toward aip3).
    pub nests_withheld: u64,
}

/// Per frame inputs of [`MonsterAi::unit_tick`].
pub struct AiFrame<'a> {
    /// Character feet (y = floor).
    pub target: [f32; 3],
    /// The character's unit size (`COLLISION_UNIT_SIZE_SMALL` = 2).
    pub target_size: u32,
    pub dt: f32,
    /// The unit's chill walk rate (1 when not chilled), monster `chill_walk_rate`.
    pub walk_rate: f32,
    pub floor: &'a dyn Fn(f32, f32) -> Option<f32>,
    /// levels.txt `Id` of the level under the unit (None: no listed level).
    pub level_id: Option<i32>,
}

/// The port: AI rows by monstats id and the AI control of every unit it drives.
pub struct MonsterAi {
    rows: HashMap<String, Arc<AiRow>>,
    units: HashMap<UnitId, UnitAi>,
    /// SOURCE `dwOwnerGUIDEx` of a unit (set by [`Self::party_spawned`]).
    owners: HashMap<UnitId, UnitId>,
    /// SOURCE `pMinionList` of an owner.
    minion_lists: HashMap<UnitId, Vec<UnitId>>,
    map_seed: u64,
    cursor: u64,
    pub stats: BTreeMap<String, AiStats>,
    /// Seam B: the monster-owned missiles of the missile attacks.
    pub missiles: crate::map_monster_missile::MonsterMissiles,
    /// (monstats, skill) pairs monster plays ([`Self::skill_played`]).
    played: BTreeSet<(String, String)>,
    /// Casts queued for monster.
    casts: Vec<SkillCast>,
}

impl MonsterAi {
    pub fn new(rows: Vec<AiRow>, map_seed: u64) -> Self {
        Self {
            rows: rows.into_iter().map(|r| (r.monstats.clone(), Arc::new(r))).collect(),
            units: HashMap::new(),
            owners: HashMap::new(),
            minion_lists: HashMap::new(),
            map_seed,
            cursor: 0,
            stats: BTreeMap::new(),
            missiles: crate::map_monster_missile::MonsterMissiles::new(map_seed),
            played: BTreeSet::new(),
            casts: Vec::new(),
        }
    }
    /// monster plays skill `skill` of kind `monstats` (its `Sk<n>mode` sequence and event frame): call once at
    /// the kind registration. Without it the AI keeps the decision withheld.
    pub fn skill_played(&mut self, monstats: &str, skill: &str) {
        if self.played.insert((monstats.to_string(), skill.to_string())) {
            println!("906 path monster skill {monstats} {skill}: played by monster (the AI casts it when ready; {}=0 off)", crate::map_monster_missile::MONSTER_SKILLS_ENV);
        }
    }
    /// The AI may cast skill `skill` of `monstats`: monster plays it, the skill casts are on, skills.txt has the
    /// row, and a missile srvdofunc ([`crate::map_monster_missile::MISSILE_SRVDO`]) has its missile ready
    /// (another srvdofunc is monster's dispatch).
    pub fn skill_ready(&mut self, monstats: &str, skill: &str) -> bool {
        use crate::map_monster_missile as mm;
        if skill.is_empty() || !mm::skills_on() || !self.played.contains(&(monstats.to_string(), skill.to_string())) {
            return false;
        }
        let Some(t) = self.missiles.launch_tables() else { return false };
        let Some(s) = t.skills.get(skill) else { return false };
        matches!(mm::skill_route(s), mm::SkillRoute::Other(_)) || self.missiles.skill_ready(monstats, skill)
    }
    /// The casts the AI queued since the last call (monster drains them every frame after the units tick and
    /// plays each `mode`).
    pub fn take_skill_casts(&mut self) -> Vec<SkillCast> {
        let casts = std::mem::take(&mut self.casts);
        // Taken = started: the caller skips the AI during the cast's one-shot mode, so the next neutral tick is its end.
        for c in &casts {
            if let Some((t0, _)) = self.units.get(&c.unit).and_then(|s| s.cast) {
                self.units.get_mut(&c.unit).unwrap().cast = Some((t0, true));
            }
        }
        casts
    }
    /// The event frame of a cast (monster calls it at the sequence's event frame): a missile srvdofunc launches
    /// its missile through Seam B (drawn at once); another srvdofunc comes back as `NotMissile` for monster.
    pub fn skill_frame(&mut self, r: &UnitRegistry, unit: UnitId, skill: &str, level: i32, target: [f32; 3]) -> crate::map_monster_missile::SkillDo {
        self.skill_seq_frame(r, unit, skill, level, target, None)
    }
    /// [`Self::skill_frame`] with the sequence frame of the event (monster calls it on every event frame of a
    /// sequence; AndrialSpray's `seq_andarielspray` has events on frames 4..12 and needs the frame; `target` = the
    /// cast's target).
    pub fn skill_seq_frame(&mut self, r: &UnitRegistry, unit: UnitId, skill: &str, level: i32, target: [f32; 3], seq_frame: Option<i32>) -> crate::map_monster_missile::SkillDo {
        use crate::map_monster_missile::SkillDo;
        let monstats = r.unit(unit).and_then(|u| r.kinds().get(u.kind)).map(|k| k.monstats.clone()).unwrap_or_default();
        if let Some(st) = self.units.get_mut(&unit) {
            if let Some((t0, _)) = st.cast {
                st.cast = Some((t0, true));
            }
        }
        let since = self.missiles.launch_cursor();
        let aimed = self.curse_target(unit);
        let done = self.missiles.cast_skill_seq(r, &monstats, unit, skill, level, target, seq_frame);
        self.missiles.bind_launched_target(since,r,unit,aimed);
        crate::map_monster_missile::publish(self.missiles.drain_launched());
        let st = self.stats.entry(monstats).or_default();
        match &done {
            SkillDo::Missile { .. } => st.skill_missiles += 1,
            SkillDo::NotMissile { .. } => st.skill_not_missile += 1,
            SkillDo::Withheld(_) => st.skill_frames_withheld += 1,
        }
        done
    }
    /// The same as [`Self::skill_frame`] in the shape monster asked for (`shoot_skill`, kind given).
    pub fn shoot_skill(&mut self, r: &UnitRegistry, kind: &UnitKind, id: UnitId, skill: &str, level: i32, player: [f32; 3]) -> crate::map_monster_missile::SkillDo {
        let _ = kind;
        self.skill_frame(r, id, skill, level, player)
    }
    /// Seam B: the shoot frame of unit `id` in attack `mode` (monster hook at the clip's hit frame). True when the
    /// mode has a missile (then no melee hit), see [`crate::map_monster_missile::MonsterMissiles::shoot`].
    /// The launches go to the drawn missiles at once.
    pub fn shoot(&mut self, r: &UnitRegistry, kind: &UnitKind, id: UnitId, mode: UnitMode, player: [f32; 3]) -> bool {
        let aip3 = self.rows.get(&kind.monstats).map_or(0, |row| row.param(2));
        let since = self.missiles.launch_cursor();
        let aimed = self.curse_target(id);
        let shot = self.missiles.shoot(r, kind, id, mode, player, aip3);
        self.missiles.bind_launched_target(since,r,id,aimed);
        crate::map_monster_missile::publish(self.missiles.drain_launched());
        shot
    }
    /// Seam B: one viewer frame of the flying monster missiles (monster hook after [`Self::begin`]).
    pub fn step_missiles(&mut self, r: &mut UnitRegistry, player: [f32; 3], dt: f32) {
        self.missiles.step(r, player, dt);
        // Seam A: the melee blows (monster `PlayerAttacked`) since the last frame. HOST timing: this step runs
        // before the units tick, so a blow of this frame is applied on the next viewer frame.
        if let Some(t) = self.missiles.launch_tables() {
            let seed = self.missiles.map_seed();
            if let Some(hits) = crate::map_player_hit::with_player(seed, |p| p.pump_melee(r, &t)) {
                crate::map_player_hit::publish_hits(hits);
            }
        }
    }
    /// The rows of `ids` from the installed tables, and one start line per kind (or per unreadable row).
    pub fn from_tables(monstats: &str, monstats2: &str, ids: &[&str], difficulty: usize, map_seed: u64) -> (Self, Vec<String>) {
        let mut rows = Vec::new();
        let mut lines = Vec::new();
        for id in ids {
            match ai_row(monstats, monstats2, id, difficulty) {
                Ok(r) => {
                    lines.push(match r.fun {
                        Some(f) => format!(
                            "path monster AI {id}: AI {} -> {} (SOURCE classic reference D2MOO 2eef3a65); aidel {} aidist {} aip {:?} SetBoss {} mWL {} MeleeRng {} (difficulty {}){}; {}=0 gives the cow chase",
                            r.ai,
                            f.source(),
                            r.think_delay(),
                            r.target_range(),
                            r.aip,
                            r.set_boss,
                            r.walk_mode,
                            r.melee_rng,
                            r.difficulty,
                            r.host_notes().iter().map(|n| format!("; {n}")).collect::<String>(),
                            AI_ENV
                        ),
                        None => format!("path monster AI {id}: AI {:?} not ported (UNRESOLVED): the monster cow chase stays", r.ai),
                    });
                    rows.push(r);
                }
                Err(e) => lines.push(format!("path monster AI {id}: row unreadable ({e}): the monster cow chase stays")),
            }
        }
        (Self::new(rows, map_seed), lines)
    }
    /// The row of monstats `id`.
    pub fn row(&self, id: &str) -> Option<&AiRow> {
        self.rows.get(id).map(|r| r.as_ref())
    }
    /// True when units of monstats `id` think with a ported function.
    pub fn drives(&self, id: &str) -> bool {
        self.row(id).is_some_and(|r| r.fun.is_some())
    }

    /// SOURCE (`MONSTERSPAWN_SpawnMinionParty`): a party first unit whose row has `SetBoss` owns itself and the minions
    /// spawned with it (`AIGENERAL_SetOwnerData`, `AIGENERAL_AllocMinionList`); without `SetBoss` nobody owns anybody.
    /// The viewer calls it after the party of a first unit is placed (monster spawn hook).
    pub fn party_spawned(&mut self, leader: UnitId, leader_monstats: &str, minions: &[UnitId]) {
        if !self.row(leader_monstats).is_some_and(|r| r.set_boss) {
            return;
        }
        self.owners.insert(leader, leader);
        for m in minions {
            self.owners.insert(*m, leader);
        }
        self.minion_lists.entry(leader).or_default().extend_from_slice(minions);
    }
    /// `AIGENERAL_GetMinionOwner`.
    pub fn owner(&self, id: UnitId) -> Option<UnitId> {
        self.owners.get(&id).copied()
    }

    pub(crate) fn curse_target(&self, id: UnitId) -> Option<crate::corpse::LivingHandle> {
        self.units.get(&id)?.curse_target
    }

    pub(crate) fn change_alignment(&mut self, id: UnitId) {
        self.units.remove(&id);
        self.owners.remove(&id);
        if let Some(minions) = self.minion_lists.remove(&id) {
            for m in minions { self.owners.remove(&m); }
        }
        for list in self.minion_lists.values_mut() { list.retain(|&m| m != id); }
    }

    /// A block interrupts the current action. On return to neutral, unit_tick schedules
    /// the next think using the same one-shot completion path as an attack.
    pub(crate) fn blocked(&mut self, r: &UnitRegistry, id: UnitId) {
        if let Some(st) = self.reacting_unit(r, id) {
            st.last_mode = UnitMode::Block;
            st.got_hit = false;
            st.mv = None;
            st.cast = None;
            st.next_think = None;
        }
    }

    /// Once per simulation frame before the units: the registry events since the last call. A hit without get-hit sets
    /// the AI state 19 (SOURCE SUnitDmg.cpp: `MONSTER_SetAiState(19)` when the recovery is skipped); a get-hit is noted
    /// for the AI state 3 at its end; removed units lose their AI control.
    pub fn begin(&mut self, r: &UnitRegistry) {
        let attracted = |id| r.monster_curse(id).is_some_and(|s| s.kind == crate::map_units::MonsterCurseKind::Attract);
        self.owners.retain(|id, _| !attracted(*id));
        for list in self.minion_lists.values_mut() {
            list.retain(|id| !attracted(*id));
        }
        for e in r.events_since(&mut self.cursor) {
            match e.kind {
                UnitEventKind::Hit { .. } => {
                    if let Some(s) = self.units.get_mut(&e.id) {
                        if e.get_hit {
                            s.got_hit = true;
                        } else {
                            s.ai_state = 19;
                        }
                    }
                }
                UnitEventKind::Removed => {
                    self.units.remove(&e.id);
                    self.owners.remove(&e.id);
                    self.minion_lists.remove(&e.id);
                }
                _ => {}
            }
        }
    }

    /// Unit `id` entered KB. SOURCE `MONSTERMODE_EndKnockback` follows KB with GH, so the
    /// unit thinks as after a get-hit: `aidel` frames after the GH clip ends in neutral (monster `tick_on` skips the
    /// unit in KB and GH). A unit of a ported kind without AI state yet gets one with no pending think.
    pub fn knocked(&mut self, r: &UnitRegistry, id: UnitId) {
        if let Some(st) = self.reacting_unit(r, id) {
            st.got_hit = true;
            st.mv = None;
        }
    }

    /// Unit `id` (a revived pet) was relocated with its owner. LEGACY D2MOO
    /// 2eef3a65 PlayerPets.cpp 880-911 `PLAYERPETS_RelocatePet`: `D2Common_10229` drops the path (`dwPathPoints = 0`, the
    /// walk ends at the end of its path), then Monster.cpp 388 `MONSTER_UpdateAiCallbackEvent` deletes the pending AI
    /// think and, for a unit in neutral mode, sets it 2 frames out. A unit without AI state has nothing to drop.
    pub fn relocated(&mut self, r: &mut UnitRegistry, id: UnitId) {
        let Some(u) = r.unit(id) else { return };
        let (frame, mode) = (r.frame, u.mode);
        let Some(st) = self.units.get_mut(&id) else { return };
        st.mv = None;
        st.chaser.reset();
        st.next_think = (mode == UnitMode::Neutral).then_some(frame + 2);
        if matches!(mode, UnitMode::Walk | UnitMode::Run) {
            r.set_mode(id, UnitMode::Neutral);
        }
    }

    fn reacting_unit(&mut self, r: &UnitRegistry, id: UnitId) -> Option<&mut UnitAi> {
        let u = r.unit(id)?;
        let kind = r.kinds().get(u.kind)?;
        if !self.drives(&kind.monstats) {
            return None;
        }
        let size = UnitSize::from_size_x(kind.size[0] as i32);
        let (map_seed, mode) = (self.map_seed, u.mode);
        Some(self.units.entry(id).or_insert_with(|| UnitAi {
            curse_target: None, special: None,
            seed: D2Seed::for_unit(map_seed ^ AI_SEED_STREAM, id),
            next_think: None,
            ai_state: 0,
            param: [0; 3],
            commands: 0,
            last_mode: mode,
            got_hit: false,
            mv: None,
            chaser: Chaser::new(size),
            pending: VelParams::default(),
            flag_0x40: false,
            cast: None,
            home: None,
            flag_0x10: false,
        }))
    }

    /// The AI of live unit `id` for one frame. Returns false when the unit's kind has no ported function (the caller's
    /// cow chase runs); true when this module drove the unit. The caller has already handled the frozen, one-shot
    /// (attack / get-hit) and stunned cases (monster `tick_on`) and builds `occupancy` of the other live units.
    #[allow(clippy::too_many_arguments)]
    pub fn unit_tick<G: PathGrid + ?Sized>(&mut self, r: &mut UnitRegistry, grid: &G, occupancy: &Occupancy, kinds: &[UnitKind], id: UnitId, f: &AiFrame, budget: &mut FrameBudget) -> bool {
        let Some(u) = r.unit(id).cloned() else { return false };
        let Some(kind) = kinds.get(u.kind) else { return false };
        let Some(row) = self.rows.get(&kind.monstats).cloned() else { return false };
        use crate::map_units::MonsterCurseKind::{DimVision, Terror};
        let fun = row.fun;
        let special = r.monster_curse(id).map(|s| s.kind).filter(|s| matches!(s, DimVision | Terror));
        if fun.is_none() && special.is_none() {
            if self.units.get(&id).is_some_and(|s| s.special.is_some()) {
                self.units.remove(&id);
                if matches!(u.mode,UnitMode::Walk|UnitMode::Run) { r.set_mode(id,UnitMode::Neutral); }
            }
            return false;
        }
        let size = UnitSize::from_size_x(kind.size[0] as i32);
        let frame = r.frame;
        let map_seed = self.map_seed;
        // SOURCE `AITHINK_InitializeSpawnTimerAndCount` (the Foul Crow Nest init): AI param 0 = the frame, param 1 = 0.
        let init_param = if fun == Some(AiFn::FoulCrowNest) { [frame as i32, 0, 0] } else { [0; 3] };
        let mut st = self.units.remove(&id).unwrap_or_else(|| UnitAi {
            curse_target: None, special: None,
            seed: D2Seed::for_unit(map_seed ^ AI_SEED_STREAM, id),
            next_think: Some(frame),
            ai_state: 0,
            param: init_param,
            commands: 0,
            last_mode: u.mode,
            got_hit: false,
            mv: None,
            chaser: Chaser::new(size),
            pending: VelParams::default(),
            flag_0x40: false,
            cast: None,
            home: None,
            flag_0x10: false,
        });
        if st.special != special {
            st.special = special;
            st.param = if special.is_some() { [0; 3] } else { init_param };
            st.mv = None;
            st.next_think = Some(frame);
            if matches!(u.mode, UnitMode::Walk | UnitMode::Run) {
                r.set_mode(id, UnitMode::Neutral);
            }
        }
        let mode = r.unit(id).unwrap().mode;
        // SOURCE (MonsterMode.cpp mode change): a mode change out of a non-neutral mode stores that mode as the AI state;
        // a one-shot clip that ended in neutral thinks `aidel` frames later when no think is pending (StartNeutral).
        // Every mode other than neutral, walk, run, death and dead is a one-shot (attacks, get-hit, knock-back and the
        // skill / sequence modes monster plays for a cast).
        let one_shot_end = st.got_hit || (!matches!(st.last_mode, UnitMode::Neutral | UnitMode::Walk | UnitMode::Run | UnitMode::Death | UnitMode::Dead) && mode != st.last_mode);
        if st.got_hit {
            st.ai_state = mode_index(UnitMode::GetHit);
            st.got_hit = false;
        } else if mode != st.last_mode && st.last_mode != UnitMode::Neutral {
            st.ai_state = mode_index(st.last_mode);
        }
        if mode != UnitMode::Walk {
            st.mv = None;
        }
        if one_shot_end && mode == UnitMode::Neutral && st.next_think.is_none() {
            st.next_think = Some(frame + row.think_delay());
        }
        // A queued cast: the AI waits for its mode (monster took the cast) and thinks `aidel` after the return to
        // neutral (SOURCE: as after any one-shot mode); HOST guard: a cast nobody takes frees the AI after
        // CAST_START_GUARD frames.
        let mut casting = false;
        if let Some((t0, started)) = st.cast {
            if mode != UnitMode::Neutral {
                st.cast = Some((t0, true));
                casting = true;
            } else if started {
                st.cast = None;
                if st.next_think.is_none() {
                    st.next_think = Some(frame + row.think_delay());
                }
            } else if frame >= t0 + CAST_START_GUARD {
                st.cast = None;
                st.next_think = Some(frame + row.think_delay());
                self.stats.entry(kind.monstats.clone()).or_default().cast_guards += 1;
                println!("906 path monster skill unit {id} {}: the queued cast never started its mode in {CAST_START_GUARD} frames (HOST guard; the AI thinks after aidel)", kind.monstats);
            } else {
                casting = true;
            }
        }
        let waiting = r.ai_waiting(id);
        if waiting {
            // The think comes
            // when the registry wait ends.
            st.next_think = Some(frame);
        }
        // Seam B: a missile attack may start when its missile row is installed and the missiles are on.
        let missile_ok = [0usize, 1].map(|i| self.missiles.ready(&kind.missiles[i]));
        // The monstats skills the AI may cast (monster plays them and their route is ready).
        let skill_ok = [0usize, 1, 2].map(|i| !row.skills[i].is_empty() && self.played.contains(&(kind.monstats.clone(), row.skills[i].clone())) && self.skill_ready(&kind.monstats, &row.skills[i].clone()));
        let stats = self.stats.entry(kind.monstats.clone()).or_default();
        let mut think_now = false;
        if mode == UnitMode::Walk {
            let ended = match st.mv.as_mut() {
                None => true,
                Some(_) => step_move(r, grid, occupancy, kind, &mut st, id, f, budget),
            };
            if ended {
                // SOURCE (MonsterMode.cpp walk / run end: `UNITS_ChangeAnimMode` neutral, no AI state change, think now).
                st.mv = None;
                r.set_mode(id, UnitMode::Neutral);
                think_now = !waiting;
            }
        }
        let now_mode = r.unit(id).map_or(mode, |u| u.mode);
        let mut cast_out: Option<(usize, Option<UnitId>, &'static str)> = None;
        let mut cast_cell: Option<[i32; 2]> = None;
        if now_mode == UnitMode::Neutral && !waiting && !casting && (think_now || st.next_think.is_some_and(|t| t <= frame)) {
            st.next_think = None;
            stats.thinks += 1;
            let minion_targets: Vec<UnitId> = match fun {
                Some(AiFn::Fallen | AiFn::FallenShaman) => self.owners.get(&id).and_then(|o| self.minion_lists.get(o)).cloned().unwrap_or_default(),
                _ => Vec::new(),
            };
            let is_owner = self.owners.get(&id) == Some(&id);
            // SOURCE `AIUTIL_TargetCallback_CountDeadMinions` (scan 9 over the minions of the unit's owner): dead
            // (mode DEAD) minions whose owner is this unit, within `aip4` squared by the full-unit-size distance (the
            // source compares that distance with the squared parameter).
            // The callback keeps the last match as its target (`pArg->pTarget`), in the owner's minion-list order.
            let (dead_minions, dead_minion_last) = match fun {
                Some(AiFn::FallenShaman) => {
                    let max = row.param(3) * row.param(3);
                    let own = path::cell_of([u.pos[0], u.pos[2]]);
                    let dead: Vec<UnitId> = minion_targets
                        .iter()
                        .filter(|m| self.owners.get(m) == Some(&id))
                        .filter_map(|m| r.unit(*m))
                        .filter(|m| m.mode == UnitMode::Dead && ai_distance_sized(own, path::cell_of([m.pos[0], m.pos[2]]), kind.size[0] as i32) <= max)
                        .map(|m| m.id)
                        .collect();
                    (dead.len() as u32, dead.last().copied())
                }
                _ => (0, None),
            };
            st.curse_target = (!u.converted()).then(|| r.curse_ai_target(&u, &mut st.seed, grid)).flatten()
                .or_else(|| r.conversion_target(&u, f.target, f.target_size, row.target_range(), grid));
            if u.converted() && st.curse_target.is_none() {
                st.mv = None;
                st.next_think = Some(frame + row.think_delay());
                self.units.insert(id, st);
                return true;
            }
            let chosen = st.curse_target.and_then(|h| crate::corpse::resolve_actor(r, h))
                .map(|t| AiFrame { target: t.pos, target_size: t.size[0], ..*f });
            let f = chosen.as_ref().unwrap_or(f);
            let mut cx = Think { r, grid, occupancy, kind, row: &row, st: &mut st, stats, id, size, frame, f, budget, is_owner, dead_minions, dead_minion_last, commands_out: false, flee_from: None, missile_ok, skill_ok, cast_out: None, cast_cell: None };
            cx.think(fun);
            cast_out = cx.cast_out;
            cast_cell = cx.cast_cell;
            if let Some(d) = cx.flee_from {
                // Name the dying unit and whether it led a SetBoss party.
                let leader = self.owners.get(&d) == Some(&d);
                let same_party = self.owners.get(&d).is_some() && self.owners.get(&d) == self.owners.get(&id);
                let d_kind = cx.r.unit(d).and_then(|u| kinds.get(u.kind)).map_or("?", |k| k.monstats.as_str());
                if leader {
                    cx.stats.flees_from_leader += 1;
                }
                println!(
                    "906 path flee frame {frame}: unit {id:?} {} flees from dying unit {d:?} {d_kind} ({}; SOURCE: any monster in its death mode within 15)",
                    kind.monstats,
                    if leader { "the SetBoss party leader" } else if same_party { "a member of its party" } else { "not of its party" }
                );
            }
            let give = cx.commands_out;
            if give {
                // SOURCE `AIGENERAL_AllocCommandsForMinions`: the command goes to every minion of the owner's list.
                for m in minion_targets {
                    if let Some(ms) = self.units.get_mut(&m) {
                        ms.commands += 1;
                    } else if r.unit(m).is_some_and(|u| u.live()) {
                        let size_m = r.unit(m).map_or(size, |u| kinds.get(u.kind).map_or(size, |k| UnitSize::from_size_x(k.size[0] as i32)));
                        let mode_m = r.unit(m).map_or(UnitMode::Neutral, |u| u.mode);
                        self.units.insert(
                            m,
                            UnitAi {
                                curse_target: None, special: None,
                                seed: D2Seed::for_unit(map_seed ^ AI_SEED_STREAM, m),
                                next_think: Some(frame),
                                ai_state: 0,
                                param: [0; 3],
                                commands: 1,
                                last_mode: mode_m,
                                got_hit: false,
                                mv: None,
                                chaser: Chaser::new(size_m),
                                pending: VelParams::default(),
                                flag_0x40: false,
                                cast: None,
                                home: None,
                                flag_0x10: false,
                            },
                        );
                    }
                }
            }
        }
        if let Some((slot, target_unit, tactic)) = cast_out {
            // SOURCE `AITACTICS_UseSkill` / `AITACTICS_UseSequenceSkill`: the unit plays `Sk<slot>mode` with the skill at
            // `Sk<slot>lvl` + MonsterSkillBonus; the think comes after the mode (monster plays it).
            let t = self.missiles.launch_tables();
            let m = t.as_ref().and_then(|t| t.monsters.get(&kind.monstats.to_ascii_lowercase()).cloned());
            let bonus = t.as_ref().map_or(0, |t| t.skill_bonus);
            let c = SkillCast {
                unit: id,
                monstats: kind.monstats.clone(),
                skill: row.skills[slot].clone(),
                slot: slot + 1,
                mode: m.as_ref().map(|m| m.sk_modes[slot].clone()).unwrap_or_default(),
                level: m.as_ref().map_or(1, |m| m.sk_lvls[slot]) + bonus,
                target: match cast_cell {
                    // SOURCE `AITACTICS_UseSkill` with target coordinates (Blood Raven's Nest): the sub-tile centre.
                    Some(c) => {
                        let w = path::centre_of(c);
                        [w[0], f.target[1], w[1]]
                    }
                    None => target_unit.and_then(|t| r.unit(t)).map_or(f.target, |u| u.pos),
                },
                target_unit,
            };
            println!(
                "906 path monster skill cast frame {frame}: unit {id} {} {} (Skill{} in {}, level {}{}) queued for monster (SOURCE {tactic}; think aidel {} after the mode; {}=0 off; NOT approved by the user)",
                c.monstats,
                c.skill,
                c.slot,
                c.mode,
                c.level,
                c.target_unit.map_or(String::new(), |t| format!(", target unit {t}")),
                row.think_delay(),
                crate::map_monster_missile::MONSTER_SKILLS_ENV
            );
            self.casts.push(c);
            st.cast = Some((frame, false));
            st.next_think = None;
            self.stats.entry(kind.monstats.clone()).or_default().skill_casts += 1;
        }
        let final_mode = r.unit(id).map_or(mode, |u| u.mode);
        if final_mode == UnitMode::Neutral && st.mv.is_none() && st.next_think.is_none() && !waiting && st.cast.is_none() {
            // HOST POLICY guard: the host path differs from the source (no wall follow), so a move can fail where the
            // original walks; a neutral unit with no pending think would stand for ever. It thinks after `aidel`.
            st.next_think = Some(frame + row.think_delay());
            self.stats.entry(kind.monstats.clone()).or_default().host_think_guard += 1;
        }
        st.last_mode = final_mode;
        self.units.insert(id, st);
        true
    }

    /// Play report.
    pub fn report(&self) -> serde_json::Value {
        serde_json::json!({
            "on": true,
            "offSwitch": format!("{AI_ENV}=0"),
            "rows": self.rows.values().map(|r| serde_json::json!({"monstats": r.monstats, "ai": r.ai, "fn": r.fun.map(|f| f.source()), "aidel": r.think_delay(), "aidist": r.target_range(), "aip": r.aip, "setBoss": r.set_boss, "mWL": r.walk_mode, "meleeRng": r.melee_rng, "difficulty": r.difficulty})).collect::<Vec<_>>(),
            "stats": self.stats,
            "owners": self.owners.len(),
            "rule": "SOURCE classic AI think functions (Skeleton, Zombie, Fallen, Brute, CorruptRogue, QuillRat, CorruptLancer) on the installed monstats aip / aidel / aidist rows, target selection mode 1, think scheduling (aidel after a one-shot, walk end thinks at once), AI state 3/19, SetBoss party commands, unit seed rolls; HOST POLICY path chase path for every move (no wall follow, circle path types 5/6 plain), dying-unit flee over every registry unit (no room last-dead lists), a run plays the walk mode, a withheld missile attack and SKILL2 stand in neutral and think after aidel, own AI seed stream, Normal difficulty, no line of sight, no town test, think guard; HYPOTHESIS AI velocity percent added to the D2R base 75"
        })
    }
}

/// One walk / run frame. Returns true when the move ended (the source walk end).
fn step_move<G: PathGrid + ?Sized>(r: &mut UnitRegistry, grid: &G, occupancy: &Occupancy, kind: &UnitKind, st: &mut UnitAi, id: UnitId, f: &AiFrame, budget: &mut FrameBudget) -> bool {
    let Some(u) = r.unit(id).cloned() else { return true };
    let Some(mv) = st.mv.as_mut() else { return true };
    let size = UnitSize::from_size_x(kind.size[0] as i32);
    let own = path::cell_of([u.pos[0], u.pos[2]]);
    let tcell = path::cell_of([f.target[0], f.target[2]]);
    // SOURCE (PathMisc.cpp step test): a target move ends when `D2Common_10399(target, unit) <= nStepNum`.
    if mv.goal == Goal::Target && crate::map_units::unit_distance([tcell[0] - own[0], tcell[1] - own[1]], kind.size[0], f.target_size) <= mv.step_num {
        return true;
    }
    let goal = match mv.goal {
        Goal::Target => [f.target[0], f.target[2]],
        Goal::Cell(c) => path::centre_of(c),
    };
    // SOURCE formula (Units.cpp): path velocity = Velocity x (base % + AI %) / 100, the base % at least 25; the D2R
    // base 75 is inside HD_PER_S_PER_VELOCITY (HYPOTHESIS: the AI % adds to it).
    let pct = (BASE_VELOCITY_PCT + mv.vel_pct).max(25) as f32 / BASE_VELOCITY_PCT as f32;
    let speed = kind.velocity * HD_PER_S_PER_VELOCITY * pct * f.walk_rate;
    let with = WithUnits { base: grid, units: occupancy, ignore: Some((own, size)) };
    let s = st.chaser.next_step(&with, [u.pos[0], u.pos[2]], goal, speed, f.dt, budget);
    let y = (f.floor)(s.pos[0], s.pos[1]).unwrap_or(u.pos[1]);
    if let Some(m) = r.unit_mut(id) {
        m.pos = [s.pos[0], y, s.pos[1]];
        m.facing = s.facing;
    }
    let c = path::cell_of(s.pos);
    if c != mv.last_cell {
        mv.cells += 1;
        mv.last_cell = c;
    }
    let at_cell = matches!(mv.goal, Goal::Cell(g) if g == c);
    // SOURCE: the walk ends at the end of its path (at most `nDistMax` Toward steps) or on a blocked step.
    // HOST POLICY: the path chase path walked for `nDistMax` cells stands for the Toward path of that length.
    s.stuck || at_cell || (s.arrived && mv.goal != Goal::Target) || mv.cells >= mv.dist_max || (!s.moved && st.chaser.waypoints().is_empty())
}

/// One think of one unit (`D2AiTickParamStrc` and the tactics it calls).
struct Think<'a, G: PathGrid + ?Sized> {
    r: &'a mut UnitRegistry,
    grid: &'a G,
    occupancy: &'a Occupancy,
    kind: &'a UnitKind,
    row: &'a AiRow,
    st: &'a mut UnitAi,
    stats: &'a mut AiStats,
    id: UnitId,
    size: UnitSize,
    frame: u64,
    f: &'a AiFrame<'a>,
    budget: &'a mut FrameBudget,
    is_owner: bool,
    /// Dead minions in reach of a Fallen Shaman's Resurrect scan.
    dead_minions: u32,
    /// The scan's target: the last dead minion found (SOURCE `AIUTIL_TargetCallback_CountDeadMinions`).
    dead_minion_last: Option<UnitId>,
    /// The Fallen leader gave its "attack" command this think (the caller copies it to the minions).
    commands_out: bool,
    /// The dying unit a Fallen fled from this think (the caller prints it).
    flee_from: Option<UnitId>,
    /// Seam B: the A1 / A2 missile can be launched ([`crate::map_monster_missile::MonsterMissiles::ready`]).
    missile_ok: [bool; 2],
    /// monstats Skill1..3 can be cast ([`MonsterAi::skill_ready`]).
    skill_ok: [bool; 3],
    /// The skill slot (0..2), target unit and SOURCE tactic of this think's cast (the caller queues the
    /// [`SkillCast`]).
    cast_out: Option<(usize, Option<UnitId>, &'static str)>,
    /// The target sub-tile of a cast at coordinates (`AITACTICS_UseSkill` with x / y and no unit).
    cast_cell: Option<[i32; 2]>,
}

/// SOURCE `AIUTIL_GetDistanceToCoordinatesWithSize`: the no-unit-size metric of the offsets, each less `size`.
pub fn ai_distance_sized(a: [i32; 2], b: [i32; 2], size: i32) -> i32 {
    let (dx, dy) = (((a[0] - b[0]).abs() - size).abs(), ((a[1] - b[1]).abs() - size).abs());
    if dx <= dy {
        (dx + 2 * dy) / 2
    } else {
        (dy + 2 * dx) / 2
    }
}

/// SOURCE `AIUTIL_GetDistanceToCoordinates_NoUnitSize`: (min + 2 max) / 2 of the sub-tile offsets.
pub fn ai_distance(a: [i32; 2], b: [i32; 2]) -> i32 {
    let (dx, dy) = ((a[0] - b[0]).abs(), (a[1] - b[1]).abs());
    if dx <= dy {
        (dx + 2 * dy) / 2
    } else {
        (dy + 2 * dx) / 2
    }
}

impl<G: PathGrid + ?Sized> Think<'_, G> {
    fn pos(&self) -> [f32; 3] {
        self.r.unit(self.id).map_or([0.0; 3], |u| u.pos)
    }
    fn own_cell(&self) -> [i32; 2] {
        let p = self.pos();
        path::cell_of([p[0], p[2]])
    }
    fn target_cell(&self) -> [i32; 2] {
        path::cell_of([self.f.target[0], self.f.target[2]])
    }
    /// SOURCE `SEED_RollPercentage` / `ITEMS_RollRandomNumber(..) % 100` (HYPOTHESIS: the same roll).
    fn roll_pct(&mut self) -> i32 {
        (self.st.seed.roll() as u32 % 100) as i32
    }
    /// SOURCE `AIRollChanceParam`.
    fn chance(&mut self, p: usize) -> bool {
        self.roll_pct() < self.row.param(p)
    }
    /// SOURCE AiUtil.cpp hit-state test (AI state 3 or 19).
    fn hit_state(&self) -> bool {
        self.st.ai_state == 3 || self.st.ai_state == 19
    }
    fn mode(&self) -> UnitMode {
        self.r.unit(self.id).map_or(UnitMode::Neutral, |u| u.mode)
    }
    /// SOURCE `D2GAME_ModeChange`: leaving a non-neutral mode stores it as the AI state.
    fn mode_change(&mut self, m: UnitMode) {
        let old = self.mode();
        if old != UnitMode::Neutral && old != m {
            self.st.ai_state = mode_index(old);
        }
        self.r.set_mode(self.id, m);
    }
    fn face_target(&mut self) {
        let p = self.pos();
        let to = [self.f.target[0] - p[0], self.f.target[2] - p[2]];
        if to[0] * to[0] + to[1] * to[1] > 1e-8 {
            if let Some(m) = self.r.unit_mut(self.id) {
                m.facing = to[1].atan2(to[0]);
            }
        }
    }
    /// SOURCE `AITACTICS_IdleInNeutralMode` (0 frames = 1).
    fn idle(&mut self, frames: i32) {
        if self.mode() != UnitMode::Neutral {
            self.mode_change(UnitMode::Neutral);
        }
        let n = if frames == 0 { 1 } else { frames };
        self.st.next_think = Some((self.frame as i64 + n as i64).max(self.frame as i64 + 1) as u64);
        self.stats.idles += 1;
    }
    /// SOURCE `AITACTICS_ChangeModeAndTargetUnit` with an attack mode. Seam B: an attack whose monstats missile is
    /// set (`MissA1` / `MissA2`) plays its mode and launches the missile at the action frame when the missile is ready
    /// (`D2R_MONSTER_MISSILES`, installed row); HOST POLICY otherwise: it stands in neutral and thinks after
    /// `aidel` (the end of a zero-length mode).
    fn attack(&mut self, m: UnitMode) {
        let missile_slot = match m {
            UnitMode::Attack1 => Some(0),
            UnitMode::Attack2 => Some(1),
            _ => None,
        };
        let missile_ready = missile_slot.is_some_and(|i| !self.kind.missiles[i].is_empty() && self.missile_ok[i]);
        if !missile_ready && !self.kind.attack_modes().contains(&m) {
            self.stats.withheld_attacks += 1;
            self.st.next_think = Some(self.frame + self.row.think_delay());
            return;
        }
        self.face_target();
        self.mode_change(m);
        self.st.next_think = None;
        if m == UnitMode::Attack1 {
            self.stats.attack1 += 1;
        } else {
            self.stats.attack2 += 1;
        }
    }
    /// SOURCE `AITACTICS_ChangeModeAndTargetUnitToAttack1Or2`.
    fn attack12(&mut self, p: usize) {
        let m = if self.chance(p) { UnitMode::Attack1 } else { UnitMode::Attack2 };
        self.attack(m);
    }
    /// `MONMODE_SKILL2` (SOURCE `AITACTICS_ChangeModeAndTargetUnit(MONMODE_SKILL2, target)`). monster HOOK
    /// (fallens21160, M1): a kind whose `skill2` clip is loaded ([`UnitKind::skill2_clip`], monstats2 mS2; the
    /// approved Fallen clip) faces the target and plays S2, and thinks when the mode is over (as an attack). Without the
    /// clip: HOST POLICY neutral, think after `aidel` (the earlier rule).
    fn skill2(&mut self) {
        self.stats.skill2 += 1;
        self.face_target();
        if self.kind.skill2_clip() {
            self.mode_change(UnitMode::Skill2);
            self.st.next_think = None;
            return;
        }
        self.st.next_think = Some(self.frame + self.row.think_delay());
    }
    /// SOURCE `AITACTICS_UseSkill` (mode `Sk<n>mode`) / `AITACTICS_UseSequenceSkill` (`tactic` names which): face the
    /// target (the target unit when given) and cast monstats skill `slot` (0..2); the unit waits for the cast's mode
    /// and thinks after it.
    fn cast_skill(&mut self, slot: usize, target_unit: Option<UnitId>, tactic: &'static str) {
        let to = target_unit.and_then(|t| self.r.unit(t)).map(|u| u.pos);
        match to {
            Some(t) => {
                let p = self.pos();
                let d = [t[0] - p[0], t[2] - p[2]];
                if d[0] * d[0] + d[1] * d[1] > 1e-8 {
                    if let Some(m) = self.r.unit_mut(self.id) {
                        m.facing = d[1].atan2(d[0]);
                    }
                }
            }
            None => self.face_target(),
        }
        if self.mode() != UnitMode::Neutral {
            self.mode_change(UnitMode::Neutral);
        }
        self.cast_out = Some((slot, target_unit, tactic));
        self.st.next_think = None;
    }
    /// SOURCE `AITACTICS_SetVelocity` (path type 1 -> 7; each value only when nonzero).
    fn set_velocity(&mut self, path_type: u8, vel: i32, new_dist: u32) {
        let pt = if path_type == 1 { 7 } else { path_type };
        if pt != 0 {
            self.st.pending.path_type = pt;
        }
        if vel != 0 {
            self.st.pending.vel = vel;
        }
        if new_dist != 0 {
            self.st.pending.new_dist = new_dist.min(77);
        }
    }
    /// SOURCE `AITACTICS_MoveToTarget`: start a walk / run to the target or a cell; on failure the flags apply
    /// (4: drop the pending think, 1: ai flag 0x40, 2: 70 % `WalkCloseToUnit(4)` else idle 10, and success).
    /// HOST POLICY: the move "fails" when the path chase path finds no step (the source mode change fails when
    /// its path type and the wall follow find no point).
    fn move_to(&mut self, goal: Goal, run: bool, step: u8, flags: u8) -> bool {
        let vp = std::mem::take(&mut self.st.pending);
        let p = self.pos();
        let own = self.own_cell();
        let goal_pos = match goal {
            Goal::Target => [self.f.target[0], self.f.target[2]],
            Goal::Cell(c) => path::centre_of(c),
        };
        let mut ch = Chaser::new(self.size);
        ch.move_mask = path::mask::MONSTER_PATH | path::mask::MONSTER;
        ch.arrive_hd = match goal {
            Goal::Target => 0.0,
            Goal::Cell(_) => 0.5 * HD_PER_SUBTILE,
        };
        let with = WithUnits { base: self.grid, units: self.occupancy, ignore: Some((own, self.size)) };
        let probe = ch.next_step(&with, [p[0], p[2]], goal_pos, 0.0, 0.0, self.budget);
        if probe.stuck {
            self.stats.moves_failed += 1;
            if flags & 4 != 0 {
                self.st.next_think = None;
            }
            if flags & 1 != 0 {
                self.st.flag_0x40 = true;
            }
            if flags & 2 != 0 {
                if self.st.seed.roll() as u32 % 100 >= 70 {
                    self.idle(10);
                } else {
                    self.walk_close(4);
                }
                return true;
            }
            return false;
        }
        if vp.path_type == 5 || vp.path_type == 6 {
            self.stats.circle_moves += 1;
        }
        self.st.chaser = ch;
        self.st.mv = Some(Move {
            goal,
            run,
            vel_pct: vp.vel,
            dist_max: if vp.new_dist == 0 { DEFAULT_NEW_DIST } else { vp.new_dist },
            step_num: step as i32 - 1,
            path_type: vp.path_type,
            cells: 0,
            last_cell: own,
        });
        // HOST POLICY: the registry has no run mode yet (seam request): a run plays the walk mode at the run speed.
        self.mode_change(UnitMode::Walk);
        self.st.next_think = None;
        if run {
            self.stats.runs += 1;
        } else {
            self.stats.walks += 1;
        }
        true
    }
    fn walk_target(&mut self, flags: u8) -> bool {
        self.move_to(Goal::Target, false, 1, flags)
    }
    fn walk_target_steps(&mut self, step: u8) -> bool {
        self.move_to(Goal::Target, false, step, 0)
    }
    fn run_target_steps(&mut self, step: u8) -> bool {
        self.move_to(Goal::Target, true, step, 0)
    }
    /// SOURCE `AITACTICS_WalkCloseToUnit`: a cell `d` away from the unit itself on one axis, `RollLimited(d)` on the
    /// other, random signs.
    fn walk_close(&mut self, d: i32) -> bool {
        let (ox, oy) = if self.st.seed.roll() & 1 != 0 { (d, self.st.seed.roll_limited(d) as i32) } else { (self.st.seed.roll_limited(d) as i32, d) };
        let ox = if self.st.seed.roll() & 1 != 0 { -ox } else { ox };
        let oy = if self.st.seed.roll() & 1 != 0 { -oy } else { oy };
        let own = self.own_cell();
        self.stats.wanders += 1;
        self.move_to(Goal::Cell([own[0] + ox, own[1] + oy]), false, 1, 0)
    }
    /// SOURCE `D2GAME_AICORE_Escape`: walk to the own cell + sign(own - target) x `d`; above 5 the new
    /// distance is `d`; `delete` = move flag 4.
    fn escape(&mut self, d: i32, delete: bool) -> bool {
        let (own, t) = (self.own_cell(), self.target_cell());
        if d > 5 {
            self.set_velocity(0, 0, d as u32);
        }
        self.stats.escapes += 1;
        let goal = [own[0] + (own[0] - t[0]).signum() * d, own[1] + (own[1] - t[1]).signum() * d];
        self.move_to(Goal::Cell(goal), false, 1, if delete { 4 } else { 0 })
    }
    /// SOURCE `AITACTICS_RunAwayFromTarget`: run to the cell `d` away from the unit, away from the target on both axes
    /// (signs of the offsets); beyond 5 the velocity params get new distance `d`.
    fn run_away(&mut self, d: i32, delete: bool) -> bool {
        let (own, t) = (self.own_cell(), self.target_cell());
        if d > 5 {
            self.set_velocity(0, 0, d as u32);
        }
        self.stats.escapes += 1;
        let goal = [own[0] + (own[0] - t[0]).signum() * d, own[1] + (own[1] - t[1]).signum() * d];
        self.move_to(Goal::Cell(goal), true, 1, if delete { 4 } else { 0 })
    }
    /// SOURCE `AITACTICS_WalkInRadiusToTarget` (`AITACTICS_MoveInRadiusToTarget` in walk mode): toward or away from the
    /// target by at most `max_step` until the full-unit-size distance is `want`; step number 1.
    fn walk_in_radius(&mut self, max_step: i32, want: i32) -> bool {
        let (own, t) = (self.own_cell(), self.target_cell());
        let d = ai_distance_sized(own, t, self.kind.size[0] as i32);
        let sign = (d - want).signum();
        let diff = (d - want).abs().min(max_step);
        let (xd, yd) = ((t[0] - own[0]).abs(), (t[1] - own[1]).abs());
        let sum = (xd + yd).max(diff);
        let (mut xo, mut yo) = (0, 0);
        if sum > 0 {
            xo = diff * xd / sum;
            yo = diff * yd / sum;
            while xo + yo < diff {
                xo += 1;
                yo += 1;
            }
        }
        let goal = [own[0] + sign * xo * (t[0] - own[0]).signum(), own[1] + sign * yo * (t[1] - own[1]).signum()];
        self.move_to(Goal::Cell(goal), false, 1, 0)
    }
    /// SOURCE `AITACTICS_WalkToTargetWithRandomPathType`: path type 5 or 6 (low roll byte < 128), new distance.
    fn walk_random_path(&mut self, new_dist: u32, delete: bool) -> bool {
        let pt = if (self.st.seed.roll() as u8) < 128 { 5 } else { 6 };
        self.set_velocity(pt, 0, new_dist);
        self.move_to(Goal::Target, false, 1, if delete { 4 } else { 0 })
    }

    /// SOURCE `AITHINK_ExecuteMonsterAiTick` after the stun / leash tests (the caller's), target selection mode 1.
    fn think(&mut self, fun: Option<AiFn>) {
        let (own, t) = (self.own_cell(), self.target_cell());
        if let Some(special) = self.st.special {
            let p = self.pos();
            let combat = in_melee_range_on(self.grid, self.kind, [p[0], p[2]], [self.f.target[0], self.f.target[2]], self.f.target_size);
            let dist = ai_distance_sized(own, t, self.kind.size[0] as i32);
            if special == crate::map_units::MonsterCurseKind::DimVision {
                if combat && self.row.curse_attack1 { self.attack(UnitMode::Attack1); }
                else if self.roll_pct() < 20 { self.walk_close(3); }
                else { self.idle(10); }
            } else if dist > 30 {
                self.idle(10);
            } else if self.st.param[2] != 0 && combat && self.row.curse_attack1 {
                self.attack(UnitMode::Attack1);
            } else {
                let subsequent = self.st.param[2] != 0;
                self.st.param[2] = 1;
                let bonus = if self.kind.velocity > 0. { (100. * self.kind.run / self.kind.velocity) as i32 - 100 } else { 0 };
                self.set_velocity(2, bonus.clamp(0, 120), 0);
                let moved = if self.row.curse_run { self.run_away(30, subsequent) } else { self.escape(30, subsequent) };
                if subsequent && !moved { self.walk_close(6); }
            }
            return;
        }
        // SOURCE `AIUTIL_FindAiTarget`: the character within `aidist` (strict), the flag 0x40 is cleared by the search.
        let Some(fun) = fun else { return };
        // HOST POLICY: no line of sight test, no town test (the viewer spawns no monster in town).
        self.st.flag_0x40 = false;
        let dist = ai_distance(own, t);
        if dist >= self.row.target_range() {
            // SOURCE `AITACTICS_FindTargetOrIdleInNeutralMode`.
            self.stats.no_target += 1;
            if self.hit_state() || path::blocked(self.grid, own, self.size, path::mask::MISSILE) {
                if self.row.walk_mode {
                    self.walk_close(5);
                    return;
                }
            }
            let frames = if dist >= 35 {
                25
            } else if dist >= 25 {
                dist - 10
            } else {
                10
            };
            self.idle(frames);
            return;
        }
        let p = self.pos();
        let combat = in_melee_range_on(self.grid, self.kind, [p[0], p[2]], [self.f.target[0], self.f.target[2]], self.f.target_size);
        // SOURCE `AITHINK_HandleMonsterAiPreActions`: teleport (flag 0x20) and the blocked-approach retarget (levels
        // `MonSpcWalk`) are inactive for these kinds and levels.
        // The pre-action boss taunt (STATIC, D2R server = the classic rule): the Summoner
        // (`*hcIdx` 250), a unit with the unique type flag (unique, superunique) or a monstats `boss` row, whose player
        // target is closer than 20 and whose AI control flag 0x10 is clear: unit event 17 (monsounds `Taunt`), set the
        // flag, idle in neutral 20 frames, and the AI function does not run this think. The viewer's target is the player.
        let class = self.r.unit(self.id).map(|u| u.class);
        let unique = matches!(class, Some(crate::map_units::UnitClass::Unique | crate::map_units::UnitClass::SuperUnique(_)));
        if (self.row.hc_idx == 250 || unique || self.row.boss) && dist < 20 && !self.st.flag_0x10 {
            self.st.flag_0x10 = true;
            self.r.taunted(self.id);
            self.idle(20);
            return;
        }
        match fun {
            AiFn::Skeleton => self.skeleton(combat),
            AiFn::Zombie => self.zombie(combat, dist),
            AiFn::Fallen => self.fallen(combat, dist),
            AiFn::Brute => self.brute(combat),
            AiFn::FallenShaman => self.fallen_shaman(combat, dist),
            AiFn::Goatman => self.goatman(combat),
            AiFn::BloodHawk => self.blood_hawk(combat, dist),
            AiFn::FoulCrowNest => self.foul_crow_nest(dist),
            AiFn::CorruptArcher => self.corrupt_archer(combat, dist),
            AiFn::SkeletonBow => self.skeleton_bow(dist),
            AiFn::SkeletonMage => self.skeleton_mage(dist),
            AiFn::Bighead => self.bighead(combat, dist),
            AiFn::Wraith => self.wraith(combat),
            AiFn::Fetish => self.fetish(combat, dist),
            AiFn::Arach => self.arach(combat, dist),
            AiFn::Vampire => self.vampire(combat, dist),
            AiFn::Andariel => self.andariel(combat),
            AiFn::BloodRaven => self.blood_raven(combat, dist),
            AiFn::CorruptRogue => self.corrupt_rogue(combat, dist),
            AiFn::QuillRat => self.quill_rat(combat, dist),
            AiFn::CorruptLancer => self.corrupt_lancer(combat, dist),
            AiFn::Griswold => self.griswold(combat),
            AiFn::Smith => self.smith(combat),
        }
    }

    /// SOURCE `AITHINK_Fn002_Skeleton` (aip: approach %, stall frames, attack %, A1-or-A2 %).
    fn skeleton(&mut self, combat: bool) {
        if combat {
            if self.chance(2) {
                self.attack12(3);
                return;
            }
        } else if self.chance(0) {
            self.walk_target(4 | 2 | 1);
            return;
        }
        let stall = self.row.param(1);
        self.idle(stall);
    }

    /// SOURCE `AITHINK_Fn003_Zombie` (aip: approach %, aware distance, -, A1-or-A2 %).
    fn zombie(&mut self, combat: bool, dist: i32) {
        if combat {
            self.attack12(3);
            return;
        }
        if self.hit_state() || (dist < self.row.param(1) && self.chance(0)) || self.f.level_id == Some(LEVEL_BURIALGROUNDS) {
            self.set_velocity(0, 100, 0);
            self.move_to(Goal::Target, true, 1, 0);
        } else {
            self.walk_close(3);
        }
    }

    /// SOURCE `AITHINK_Fn006_Fallen` (aip: command %, approach distance, attack %, A1-or-A2 %).
    fn fallen(&mut self, combat: bool, dist: i32) {
        self.st.next_think = None;
        // SOURCE: a monster in its death mode within 15 of the unit (the last-dead lists of the adjacent rooms, four per
        // room): flee 12 at +50 %, the sound 17 at 1 in 20. HOST POLICY: every dying unit of the registry (no rooms).
        let own = self.own_cell();
        let dying = self.r.units().iter().find(|o| o.id != self.id && o.mode == UnitMode::Death && ai_distance(path::cell_of([o.pos[0], o.pos[2]]), own) < 15).map(|o| o.id);
        if let Some(dying) = dying {
            self.st.param[0] = 1;
            self.st.commands = self.st.commands.saturating_sub(1);
            self.set_velocity(0, 50, 0);
            if self.escape(12, true) {
                self.stats.flees += 1;
                self.flee_from = Some(dying);
                // The flee start as a unit event; `sound17` = the SOURCE 1-in-20 roll of
                // monster sound 17 (sound plays the monsounds flee cry on it).
                let sound17 = self.st.seed.roll() as u32 % 20 < 1;
                self.r.flee_started(self.id, dying, sound17);
                if sound17 {
                    self.stats.flee_sounds += 1;
                }
                return;
            }
        }
        if self.mode() != UnitMode::Neutral {
            self.idle(10);
            return;
        }
        if self.st.commands == 0 {
            if !combat && self.hit_state() {
                self.walk_target(0);
                return;
            }
            if dist < 15 && self.is_owner && self.chance(0) {
                // SOURCE: the command "attack" (nCmdParam[0] = 1) to the owner's minions and to itself, then SKILL2.
                self.commands_out = true;
                self.st.commands += 1;
                self.stats.commands_given += 1;
                self.skill2();
                return;
            }
            if !combat {
                if dist <= self.row.param(1) {
                    self.walk_target(7);
                    return;
                }
                if self.roll_pct() < 30 {
                    self.walk_close(3);
                    return;
                }
                self.idle(10);
                return;
            }
            if self.st.param[0] == 0 && !self.chance(2) {
                if self.roll_pct() < 30 {
                    self.skill2();
                    return;
                }
                self.idle(10);
                return;
            }
            self.st.param[0] = 0;
            self.attack12(3);
            return;
        }
        // With a command (every command here is "attack", nCmdParam[0] = 1).
        self.stats.commands_followed += 1;
        if combat {
            if !self.chance(2) {
                self.idle(5);
                return;
            }
            self.attack12(3);
            return;
        }
        if !self.walk_target(0) {
            self.st.commands = self.st.commands.saturating_sub(1);
        }
    }

    /// SOURCE `AITHINK_Fn007_Brute` (aip: -, circle % (unused), attack %, A1-or-A2 %).
    fn brute(&mut self, combat: bool) {
        if combat {
            if self.chance(2) {
                self.attack12(3);
            } else if self.chance(2) {
                // UNRESOLVED port of the circle path types 5 / 6: the plain path is used.
                self.walk_random_path(4, false);
            } else {
                self.idle(15);
            }
            return;
        }
        let life = self.r.unit(self.id).map_or(100, |u| if u.hp_max > 0 { u.hp * 100 / u.hp_max } else { 100 });
        let malus = life.clamp(40, 100);
        self.set_velocity(0, 100 - malus, 0);
        // SOURCE `AITACTICS_WalkToTargetWithPathType13`.
        self.set_velocity(13, 0, 0);
        self.walk_target(7);
    }

    /// SOURCE `AITHINK_Fn013_FallenShaman` (aip: resurrect-and-command %, shoot %, melee-and-circle %, resurrect
    /// distance, shoot distance). The viewer spawns no unique or champion shaman, so the non-unique scan (dead minions
    /// of its own party) is the one ported.
    fn fallen_shaman(&mut self, combat: bool, dist: i32) {
        if combat && self.chance(2) {
            self.attack(UnitMode::Attack1);
            return;
        }
        if self.chance(0) {
            // SOURCE `AIGENERAL_AllocCommandsForMinions`: "attack" (nCmdParam[0] = 1) to the minions of its owner.
            self.commands_out = true;
            self.stats.commands_given += 1;
        }
        // SOURCE: Resurrect (`Skill1`, `AITACTICS_UseSequenceSkill`) on the scan's target (the last dead minion found)
        // when `MONSTERSPAWN_CheckSkillPlacement` allows it. UNRESOLVED: the placement test (HOST: allowed). The revive
        // (srvdo 97) is monster's dispatch; while it does not play the skill the decision stays withheld.
        if self.dead_minions > 0 && self.chance(0) {
            if self.skill_ok[0] {
                if let Some(corpse) = self.dead_minion_last {
                    self.cast_skill(0, Some(corpse), "AITACTICS_UseSequenceSkill");
                    return;
                }
            }
            self.stats.resurrects_withheld += 1;
            self.face_target();
            self.st.next_think = Some(self.frame + self.row.think_delay());
            return;
        }
        // SOURCE: ShamanFire (`AITACTICS_UseSkill(Sk2mode, Skill2)`) within `aip5`, rolled for the tick target, then
        // again for the target of `AIUTIL_SelectAiTargetWithCollisionCheck` (HOST: the same character, no line of sight
        // test).
        let shoot = self.row.param(4);
        for _ in 0..2 {
            if dist < shoot && self.chance(1) {
                if self.skill_ok[1] {
                    self.cast_skill(1, None, "AITACTICS_UseSkill");
                    return;
                }
                self.stats.shots_withheld += 1;
                self.face_target();
                self.st.next_think = Some(self.frame + self.row.think_delay());
                return;
            }
        }
        if self.chance(2) {
            // UNRESOLVED port of the circle path types 5 / 6: the plain path is used.
            self.walk_random_path(3, false);
            return;
        }
        self.idle(10);
    }

    /// SOURCE `AITHINK_Fn035_CorruptArcher` (aip: approach %, shoot %, stall, run %, always-run distance, skill 2 %,
    /// skill 3 %, walk-to distance). HOST POLICY: `AIUTIL_SelectAiTargetWithCollisionCheck` gives the character (no line
    /// of sight test), so the no-target branch is not reached. The A1 decision with `MissA1` set is the attack
    /// policy's (withheld until the missile is approved).
    fn corrupt_archer(&mut self, combat: bool, dist: i32) {
        if !combat && self.hit_state() {
            self.attack(UnitMode::Attack1);
            return;
        }
        if dist < 6 && self.chance(3) {
            self.set_velocity(0, 100, 0);
            if self.run_away(12, true) {
                return;
            }
        }
        let tow = self.row.param(7);
        if tow > 0 && dist > tow && self.chance(0) {
            self.set_velocity(0, 10, 0);
            self.walk_target_steps(tow.clamp(0, 255) as u8);
            return;
        }
        let always = self.row.param(4);
        if dist > always {
            self.set_velocity(0, 100, 0);
            self.run_target_steps(always.clamp(0, 255) as u8);
            return;
        }
        if self.chance(1) {
            // SOURCE: Skill2 at aip6 %, Skill3 at aip7 %, else Skill1, else A1. UNRESOLVED: no monster skill is ported;
            // a set skill is skipped without its roll (cr_archer1 has none).
            if self.row.skills.iter().any(|s| !s.is_empty()) {
                self.stats.skills_skipped += 1;
            }
            self.attack(UnitMode::Attack1);
            return;
        }
        let stall = self.row.param(2);
        self.idle(stall);
    }

    /// SOURCE `AITHINK_Fn037_SkeletonBow` (aip: shoot %, stall, approach %, walk steps, target distance). In hit state A1
    /// at the target; within 20 shoot (aip1 %), else 20 % random path walk, else idle aip2; beyond 20 aip3 % walk in
    /// radius (aip4 steps to distance aip5), else idle 20. HOST POLICY as the Corrupt Archer (target, missile).
    fn skeleton_bow(&mut self, dist: i32) {
        if self.hit_state() {
            self.attack(UnitMode::Attack1);
            return;
        }
        if dist < 20 {
            if self.chance(0) {
                self.attack(UnitMode::Attack1);
                return;
            }
            if self.roll_pct() < 20 {
                self.walk_random_path(3, false);
                return;
            }
            let stall = self.row.param(1);
            self.idle(stall);
            return;
        }
        if self.chance(2) {
            let (steps, want) = (self.row.param(3), self.row.param(4));
            self.walk_in_radius(steps, want);
            return;
        }
        self.idle(20);
    }

    /// SOURCE `AITHINK_Fn064_SkeletonMage` (aip: shoot %, approach distance, approach %, too-close distance, walk-away
    /// %, fire distance, circle %, stall). With a target: beyond aip2 at aip3 % walk aip2 steps (+10 %); within aip4 at
    /// aip5 % escape 5 (+25 %), else A1; within aip6 at aip1 % A1. Then: within aip2 or losing aip3 %, aip7 % random
    /// path walk (new distance 4) else idle aip8; otherwise walk aip2 steps (+10 %). HOST POLICY as the Corrupt Archer
    /// (the character is the collision-checked target; the A1 with `MissA1` withheld).
    fn skeleton_mage(&mut self, dist: i32) {
        let (near, fire) = (self.row.param(1), self.row.param(5));
        if dist > near && self.chance(2) {
            self.set_velocity(0, 10, 0);
            self.walk_target_steps(near.clamp(0, 255) as u8);
            return;
        }
        if dist <= self.row.param(3) && self.chance(4) {
            self.set_velocity(0, 25, 0);
            if !self.escape(5, true) {
                self.attack(UnitMode::Attack1);
            }
            return;
        }
        if dist < fire && self.chance(0) {
            self.attack(UnitMode::Attack1);
            return;
        }
        if dist <= near || !self.chance(2) {
            if !self.chance(6) {
                let stall = self.row.param(7);
                self.idle(stall);
            } else {
                self.walk_random_path(4, false);
            }
            return;
        }
        self.set_velocity(0, 10, 0);
        self.walk_target_steps(near.clamp(0, 255) as u8);
    }

    /// SOURCE `AITHINK_Fn004_Bighead` (aip: hurt life %, circle %, fire-while-healthy %, fire-while-hurt %). Out of
    /// combat in hit state A2. Healthy (life >= aip1 %): in combat A1; within 15 at aip3 % A2; else walk to the target
    /// (flags 7). Hurt: within 3 escape 5 at +50 % (else A2); beyond 15 walk 6 steps; aip4 % A2; aip2 % random path
    /// walk (new distance 3), else idle 10. HOST POLICY as the archers (the character is the collision-checked target;
    /// the A2 with `MissA2` withheld).
    fn bighead(&mut self, combat: bool, dist: i32) {
        if !combat && self.hit_state() {
            self.attack(UnitMode::Attack2);
            return;
        }
        if self.life_pct() >= self.row.param(0) {
            if combat {
                self.attack(UnitMode::Attack1);
                return;
            }
            if dist < 15 && self.chance(2) {
                self.attack(UnitMode::Attack2);
                return;
            }
            self.walk_target(7);
            return;
        }
        if dist < 3 {
            self.set_velocity(0, 50, 0);
            if !self.escape(5, true) {
                self.attack(UnitMode::Attack2);
            }
            return;
        }
        if dist > 15 {
            self.walk_target_steps(6);
            return;
        }
        if self.chance(3) {
            self.attack(UnitMode::Attack2);
        } else if self.chance(1) {
            self.walk_random_path(3, false);
        } else {
            self.idle(10);
        }
    }

    /// SOURCE `AITHINK_Fn009_Wraith` (aip: approach %, stall frames, attack %). In combat aip3 % A1; out of combat
    /// aip1 % `AITACTICS_WalkInRadiusToTarget` (12 steps to distance 0); otherwise idle aip2. UNRESOLVED: the wraith's
    /// flight / wall passing (the ground path is used).
    fn wraith(&mut self, combat: bool) {
        if combat {
            if self.chance(2) {
                self.attack(UnitMode::Attack1);
                return;
            }
        } else if self.chance(0) {
            self.walk_in_radius(12, 0);
            return;
        }
        let stall = self.row.param(1);
        self.idle(stall);
    }

    /// SOURCE `AITACTICS_UseSkill` with a monstats skill. HOST POLICY: no monster skill is approved, so the decision
    /// stands in neutral, faces the target and thinks after `aidel` (counted as `skills_withheld`).
    fn skill_withheld(&mut self) {
        self.stats.skills_withheld += 1;
        if self.mode() != UnitMode::Neutral {
            self.mode_change(UnitMode::Neutral);
        }
        self.face_target();
        self.st.next_think = Some(self.frame + self.row.think_delay());
    }

    /// SOURCE `AITHINK_Fn030_Fetish` (aip: attack %, stall frames, attack loop, weak %). A queued command (1 / 14 with
    /// a target; here the character) walks to it (path type 13, +50 %) and is freed. State (AI param 0) 0: in combat
    /// A1 at aip1 % (else idle aip2) and state 1; else walk in (path 13, +50 %, flags 7). State 1: after aip3 attack
    /// thinks while the target's life is above aip4 %, escape 14 (path 2, +50 %) and state 2; else as state 0. State
    /// 2: within 12 escape 14 (on failure state 0, idle 10); else after two thinks state 0; 20 % random path walk
    /// (new distance 4), else idle 10. HOST POLICY: the character's life is 100 % (no monster damage on the
    /// character yet), so the weak test always passes.
    fn fetish(&mut self, combat: bool, dist: i32) {
        if self.st.commands > 0 {
            self.st.commands -= 1;
            self.stats.commands_followed += 1;
            self.st.param[0] = 0;
            self.st.param[1] = 0;
            self.set_velocity(13, 50, 0);
            self.walk_target(0);
            return;
        }
        let target_life = 100;
        match self.st.param[0] {
            0 | 1 => {
                if self.st.param[0] == 1 {
                    self.st.param[1] += 1;
                    if self.st.param[1] > self.row.param(2) && target_life > self.row.param(3) {
                        self.st.param[0] = 2;
                        self.st.param[1] = 0;
                        self.set_velocity(2, 50, 0);
                        self.escape(14, true);
                        return;
                    }
                } else if combat {
                    self.st.param[0] = 1;
                    self.st.param[1] = 0;
                }
                if combat {
                    if self.chance(0) {
                        self.attack(UnitMode::Attack1);
                    } else {
                        let stall = self.row.param(1);
                        self.idle(stall);
                    }
                    return;
                }
                self.set_velocity(13, 50, 0);
                self.walk_target(7);
            }
            2 => {
                if dist <= 12 {
                    self.set_velocity(2, 50, 0);
                    if !self.escape(14, true) {
                        self.st.param[0] = 0;
                        self.st.param[1] = 0;
                        self.idle(10);
                    }
                    return;
                }
                self.st.param[1] += 1;
                if self.st.param[1] > 1 {
                    self.st.param[0] = 0;
                    self.st.param[1] = 0;
                }
                if self.roll_pct() >= 20 {
                    self.idle(10);
                } else {
                    self.walk_random_path(4, false);
                }
            }
            _ => self.idle(10),
        }
    }

    /// SOURCE `AITHINK_Fn026_Arach` (aip: attack %, circle-in-melee %, engage %, run distance, hurt %). State (AI
    /// param 0) 1 (hurt): above 75 % life engage (aip3 %: state 2, path 13 walk) or random path walk 6; out of combat
    /// or losing the attack % - 25 roll: escape 4 inside aip4 or in hit state, else state 0 and random path walk 12;
    /// else A1. Out of combat: every 21st think (AI param 2) engage at aip3 %, or in hit state (AI param 1), walk in
    /// on path 13; else 20 % walk close 6, else idle 15. In combat: state 2, A1 at aip1 %; with life >= aip5 % circle
    /// (aip2 %) or idle 15; hurt: state 1 and Skill1 (SpiderLay) or escape 8 without one. HOST POLICY: Skill1
    /// withheld; state 22 is never set (no unit states here; UNRESOLVED which state it is).
    fn arach(&mut self, combat: bool, dist: i32) {
        let life = self.life_pct();
        if self.st.param[0] == 1 {
            self.st.param[1] = 0;
            if life > 75 {
                self.st.param[0] = 0;
                if !self.chance(2) {
                    self.walk_random_path(6, false);
                    return;
                }
                self.st.param[0] = 2;
                self.set_velocity(13, 0, 0);
                self.walk_target(0);
                return;
            }
            let a = self.row.param(0);
            if !combat || a <= 25 || self.roll_pct() >= a - 25 {
                if dist < self.row.param(3) || self.hit_state() {
                    self.escape(4, false);
                } else {
                    self.st.param[0] = 0;
                    self.walk_random_path(12, false);
                }
                return;
            }
            self.attack(UnitMode::Attack1);
            return;
        }
        if !combat {
            if self.hit_state() || self.st.param[1] == 1 {
                self.st.param[1] = 1;
            } else {
                self.st.param[2] += 1;
                if self.st.param[2] > 20 {
                    self.st.param[2] = 0;
                }
                self.st.param[1] = 0;
                if self.st.param[2] != 1 || !self.chance(2) {
                    if self.roll_pct() >= 20 {
                        self.idle(15);
                    } else {
                        self.walk_close(6);
                    }
                    return;
                }
                self.st.param[1] = 1;
            }
            self.set_velocity(13, 0, 0);
            self.walk_target(0);
            return;
        }
        self.st.param[0] = 2;
        if self.chance(0) {
            self.attack(UnitMode::Attack1);
            return;
        }
        if life >= self.row.param(4) {
            if !self.chance(1) {
                self.idle(15);
            } else {
                self.walk_random_path(4, false);
            }
        } else {
            self.st.param[0] = 1;
            if self.row.skills[0].is_empty() {
                self.escape(8, false);
            } else {
                self.skill_withheld();
            }
        }
    }

    /// SOURCE `AITHINK_Fn028_Vampire` (aip: melee %, cast %, active distance, upgrade cast %, spell flags). Spell
    /// flag 1: Skill1 / Skill4 (50 %) on the target within 20; flag 2 / 4: Skill2 / Skill3 at aip4 % with an 11-think
    /// cool-down (AI param 2). In hit state: in combat 30 % a flag-1 spell, else A1. State (AI param 0) 2 (fled):
    /// back at 75 % life; escape 8 inside 14 or the remembered hit distance (AI param 1); beyond aip3 idle 15; aip2 %
    /// casts, else random path walk 4. Below 33 % life state 2 and escape 8. In combat aip1 % A1 or (30 %) a spell;
    /// else 33 % random path walk 4 or idle 10. Beyond aip3 walk in once active, else idle 15. In reach: aip2 %
    /// casts / walk in beyond 20 / 25 % random path walk; else walk in beyond 20, escape 8 inside 9 at 50 %, 50 %
    /// random path walk 4, else idle 10. HOST POLICY: every spell withheld; the character is the collision-checked
    /// target; the escape velocity (monstats Run / Velocity - 100, clamped 0..120) is 0, because every installed
    /// Vampire row has Run = Velocity (checked by the installed-row test).
    fn vampire(&mut self, combat: bool, dist: i32) {
        let flags = self.row.param(4);
        if self.st.param[2] > 0 {
            self.st.param[2] -= 1;
        }
        if self.hit_state() {
            if self.st.param[0] == 0 {
                self.st.param[0] = 1;
            }
            if dist < 30 && dist > self.st.param[1] {
                self.st.param[1] = dist;
            }
            if combat {
                if self.roll_pct() <= 30 && (flags & 1) != 0 {
                    let _skill1_or_4 = self.roll_pct();
                    self.skill_withheld();
                    return;
                }
                self.attack(UnitMode::Attack1);
                return;
            }
        }
        let life = self.life_pct();
        if self.st.param[0] == 2 {
            if life >= 75 {
                self.st.param[0] = 1;
                self.walk_target(7);
                return;
            }
            if (dist < 14 || dist <= self.st.param[1]) && self.escape(8, true) {
                return;
            }
            if dist >= self.row.param(2) || !self.chance(1) {
                self.idle(15);
                return;
            }
            if self.vampire_upgrade_cast(flags) {
                return;
            }
            if (flags & 1) != 0 && dist <= 20 {
                let _skill1_or_4 = self.roll_pct();
                self.skill_withheld();
                return;
            }
            self.walk_random_path(4, false);
            return;
        }
        if life < 33 {
            self.st.param[0] = 2;
            if self.escape(8, false) {
                return;
            }
        }
        if combat {
            self.st.param[0] = 1;
            if self.chance(0) {
                if (flags & 1) == 0 || self.roll_pct() > 30 {
                    self.attack(UnitMode::Attack1);
                    return;
                }
                if dist <= 20 {
                    let _skill1_or_4 = self.roll_pct();
                    self.skill_withheld();
                    return;
                }
            }
            if self.roll_pct() < 33 {
                self.walk_random_path(4, false);
            } else {
                self.idle(10);
            }
            return;
        }
        if dist >= self.row.param(2) {
            if self.st.param[0] == 1 {
                self.walk_target(7);
            } else {
                self.idle(15);
            }
            return;
        }
        self.st.param[0] = 1;
        if self.chance(1) {
            if self.vampire_upgrade_cast(flags) {
                return;
            }
            if (flags & 1) == 0 || dist > 20 {
                self.walk_target(7);
                return;
            }
            if self.roll_pct() >= 75 {
                self.walk_random_path(4, false);
                return;
            }
            let _skill1_or_4 = self.roll_pct();
            self.skill_withheld();
            return;
        }
        if dist > 20 {
            self.walk_target(7);
            return;
        }
        if dist < 9 && self.roll_pct() < 50 {
            self.escape(8, false);
            return;
        }
        if self.roll_pct() < 50 {
            self.walk_random_path(4, false);
        } else {
            self.idle(10);
        }
    }

    /// SOURCE (Vampire): spell flag 2 (Skill2) then flag 4 (Skill3), each when the cool-down (AI param 2) is over and
    /// aip4 % rolls; the cast sets the cool-down to 11 thinks. HOST POLICY: the cast is withheld.
    fn vampire_upgrade_cast(&mut self, flags: i32) -> bool {
        for bit in [2, 4] {
            if (flags & bit) != 0 && self.st.param[2] <= 0 && self.chance(3) {
                self.skill_withheld();
                self.st.param[2] = 11;
                return true;
            }
        }
        false
    }

    /// SOURCE `AITHINK_Fn034_Andariel` (aip: spray-in-melee %, stall %, fire-or-engage %, spray-from-distance %). In
    /// combat Skill1 (AndrialSpray) at aip1 % else A1. Out of combat aip2 % idle 5; aip3 %: Skill1 at aip4 %, else
    /// Skill2 (AndyPoisonBolt); otherwise walk in (path type 1 = 7, flags 7). Each skill is `AITACTICS_UseSkill`
    /// (mode `Sk<n>mode`); it casts when monster plays it ([`Self::use_skill_or_withhold`]).
    fn andariel(&mut self, combat: bool) {
        let (has1, has2) = (!self.row.skills[0].is_empty(), !self.row.skills[1].is_empty());
        if combat {
            if has1 && self.chance(0) {
                self.use_skill_or_withhold(0);
            } else {
                self.attack(UnitMode::Attack1);
            }
            return;
        }
        if self.chance(1) {
            self.idle(5);
            return;
        }
        if self.chance(2) {
            if has1 && self.chance(3) {
                self.use_skill_or_withhold(0);
                return;
            }
            if has2 {
                self.use_skill_or_withhold(1);
                return;
            }
        }
        self.set_velocity(1, 0, 0);
        self.walk_target(7);
    }

    /// SOURCE `AITHINK_Fn059_BloodRaven` (no aip; Normal: difficulty 0). AI command 10 holds the home sub-tile (the
    /// first think's position). Beyond 45 idle 5. The target 50+ from home (half unit size) or the raven 50+ from home:
    /// AI param 2 = 1 and run home (path type 7, +100 %); while param 2 is set and the raven is more than 5 from home it
    /// keeps running home; a failed run drops the pending think and goes on. Beyond 20 (target within 50 of home): run
    /// close to the target at max(dist / 2, 12). Param 0 += 3; Skill1 (Nest) out of combat while param 1 < 2 x
    /// difficulty + 8 at a roll below param 0, at the target + a random offset (length 5..19 on one axis); param 0 = 0,
    /// param 1 += 1. Beyond 5: 5 % run close to the target at 12 (target within 50 of home); else, not in the hit state,
    /// 80 %: Skill2 (Quick Strike) at 10 x (difficulty + 4) %, else A1; else walk with a random path type (new distance
    /// 4, delete). Within 12, 30 %: run away 12 - dist (a failed run drops the think). Otherwise A1.
    /// HOST POLICY: `AIUTIL_SelectAiTargetWithCollisionCheck` gives the character (no line of sight test).
    fn blood_raven(&mut self, combat: bool, dist: i32) {
        let mut tdist = dist;
        let own = self.own_cell();
        let home = *self.st.home.get_or_insert(own);
        let half = |size: i32| (size >> 1) + 1;
        let ndist = ai_distance_sized(self.target_cell(), home, half(self.f.target_size as i32));
        if tdist > 45 {
            self.idle(5);
            return;
        }
        let own_home = ai_distance_sized(own, home, half(self.kind.size[0] as i32));
        if ndist >= 50 || own_home > 50 {
            self.st.param[2] = 1;
            self.set_velocity(7, 100, 0);
            if self.move_to(Goal::Cell(home), true, 1, 0) {
                return;
            }
            self.st.next_think = None;
        }
        if self.st.param[2] != 0 && own_home > 5 {
            self.set_velocity(7, 100, 0);
            if self.move_to(Goal::Cell(home), true, 1, 0) {
                return;
            }
            self.st.next_think = None;
        }
        self.st.param[2] = 0;
        if tdist > 20 && ndist < 50 {
            tdist = (tdist / 2).max(12);
            self.set_velocity(7, 100, 0);
            if self.run_close_to_target(tdist) {
                return;
            }
            self.st.next_think = None;
        }
        self.st.param[0] += 3;
        if !self.row.skills[0].is_empty() && !combat && self.st.param[1] < 8 && self.roll_pct() < self.st.param[0] {
            let max_len = (self.st.seed.roll() % 15) as i32 + 5;
            let (mut x, mut y) = if self.st.seed.roll() & 1 != 0 { (max_len, self.st.seed.roll_limited(max_len) as i32) } else { (self.st.seed.roll_limited(max_len) as i32, max_len) };
            if self.st.seed.roll() & 1 != 0 {
                x = -x;
            }
            if self.st.seed.roll() & 1 != 0 {
                y = -y;
            }
            let t = self.target_cell();
            self.use_skill_at_or_withhold(0, [t[0] + x, t[1] + y]);
            self.st.param[0] = 0;
            self.st.param[1] += 1;
            return;
        }
        if tdist > 5 {
            if self.roll_pct() < 5 && ndist < 50 {
                self.set_velocity(7, 100, 0);
                self.run_close_to_target(12);
                return;
            }
            if !self.hit_state() && self.roll_pct() < 80 {
                if !self.row.skills[1].is_empty() && self.roll_pct() < 10 * 4 {
                    self.use_skill_or_withhold(1);
                    return;
                }
                self.attack(UnitMode::Attack1);
                return;
            }
            self.set_velocity(0, 50, 0);
            if self.walk_random_path(4, true) {
                return;
            }
        }
        if self.roll_pct() < 30 && tdist < 12 {
            self.set_velocity(7, 100, 0);
            if self.run_away(12 - tdist, false) {
                return;
            }
            self.st.next_think = None;
        }
        self.attack(UnitMode::Attack1);
    }

    /// SOURCE `AITACTICS_RunCloseToTargetUnit`: run to the target's sub-tile + `d` on one axis and `RollLimited(d)` on
    /// the other, random signs (step 1, no flags).
    fn run_close_to_target(&mut self, d: i32) -> bool {
        let (ox, oy) = if self.st.seed.roll() & 1 != 0 { (d, self.st.seed.roll_limited(d) as i32) } else { (self.st.seed.roll_limited(d) as i32, d) };
        let ox = if self.st.seed.roll() & 1 != 0 { -ox } else { ox };
        let oy = if self.st.seed.roll() & 1 != 0 { -oy } else { oy };
        let t = self.target_cell();
        self.move_to(Goal::Cell([t[0] + ox, t[1] + oy]), true, 1, 0)
    }

    /// SOURCE `AITACTICS_UseSkill` of monstats skill `slot` at target coordinates (no target unit): cast at sub-tile
    /// `cell` when ready, else the withheld stand-in.
    fn use_skill_at_or_withhold(&mut self, slot: usize, cell: [i32; 2]) {
        if self.skill_ok[slot] {
            self.cast_skill(slot, None, "AITACTICS_UseSkill");
            self.cast_cell = Some(cell);
        } else {
            self.skill_withheld();
        }
    }

    /// SOURCE `AITACTICS_UseSkill` of monstats skill `slot` (0..2) at the tick target: cast when the skill is ready
    /// ([`MonsterAi::skill_ready`]), else the withheld stand-in ([`Self::skill_withheld`]).
    fn use_skill_or_withhold(&mut self, slot: usize) {
        if self.skill_ok[slot] {
            self.cast_skill(slot, None, "AITACTICS_UseSkill");
        } else {
            self.skill_withheld();
        }
    }

    /// SOURCE `AITHINK_Fn090_Griswold` (no aip): in combat A1 at 80 %; out of combat walk to the target
    /// (`AITACTICS_WalkToTargetUnitWithFlags` flags 7) at 50 %; otherwise idle 10.
    fn griswold(&mut self, combat: bool) {
        if combat {
            if self.roll_pct() < 80 {
                self.attack(UnitMode::Attack1);
                return;
            }
        } else if self.roll_pct() < 50 {
            self.walk_target(7);
            return;
        }
        self.idle(10);
    }

    /// SOURCE `AITHINK_Fn098_Smith` (The Smith, Hephasto; no aip): in combat always A1; otherwise the AI
    /// velocity becomes (100 - life %) >> 1 (life clamped 0..100; 0 at full life keeps the old value, as
    /// `D2GAME_MONSTERMODE_SetVelocityParams` skips 0) and it walks to the target (flags 7).
    fn smith(&mut self, combat: bool) {
        if combat {
            self.attack(UnitMode::Attack1);
            return;
        }
        let life = self.life_pct().clamp(0, 100);
        self.set_velocity(0, (100 - life) >> 1, 0);
        self.walk_target(7);
    }

    /// Life in percent (SOURCE `UNITS_GetCurrentLifePercentage`; 100 without a life value).
    fn life_pct(&self) -> i32 {
        self.r.unit(self.id).map_or(100, |u| if u.hp_max > 0 { (u.hp * 100 / u.hp_max) as i32 } else { 100 })
    }

    /// SOURCE `AITHINK_Fn043_FoulCrowNest` (aip: spawn interval, -, number to spawn). Beyond 20 it idles 25. Below
    /// aip3 spawns: before the interval since the last spawn, idle 20 + roll % 10; else the spawn (Skill1 Nest, at the
    /// spawner exit). After aip3 spawns: mode 0 (death) with UNITFLAG_NOTC. HOST POLICY: the spawn is withheld (no
    /// crow is made, the count and the timer stay, idle 20 + roll % 10). UNRESOLVED: `MONSTERSPAWN_CanSpawnAtSpawnerExit`.
    fn foul_crow_nest(&mut self, dist: i32) {
        if dist > 20 {
            self.idle(25);
            return;
        }
        if self.st.param[1] < self.row.param(2) {
            let diff = (self.frame as i64 - self.st.param[0] as i64).abs();
            if self.row.skills[0].is_empty() || diff < self.row.param(0) as i64 {
                let roll = (self.st.seed.roll() % 10) as i32 + 20;
                self.idle(roll);
                return;
            }
            self.st.param[0] = self.frame as i32;
            // SOURCE: `MONSTERSPAWN_CanSpawnAtSpawnerExit(MONSTER_CROWNEST1, ...)` then `AITACTICS_UseSkill(Sk1mode,
            // Skill1)` (Nest, srvdo 91: monster's spawn). UNRESOLVED: the spawner-exit test (HOST: allowed).
            if self.skill_ok[0] {
                self.st.param[1] += 1;
                self.cast_skill(0, None, "AITACTICS_UseSkill");
                return;
            }
            self.stats.nests_withheld += 1;
            let roll = (self.st.seed.roll() % 10) as i32 + 20;
            self.idle(roll);
            return;
        }
        // SOURCE: the nest ends in mode 0 (death) once its spawns are made; unreachable while the spawn is withheld.
        self.mode_change(UnitMode::Death);
    }

    /// SOURCE `AITHINK_Fn005_BloodHawk` (aip: charge %, wander %, attack %, run velocity, charge velocity). AI param 0
    /// marks a charge: the next think in combat attacks at once. UNRESOLVED: flying units use the ground path here
    /// (the flying collision of the source is not ported).
    fn blood_hawk(&mut self, combat: bool, dist: i32) {
        if self.st.param[0] == 1 && combat {
            self.st.param[0] = 0;
            self.attack(UnitMode::Attack1);
            return;
        }
        self.st.param[0] = 0;
        let (run, charge) = (self.row.param(3), self.row.param(4));
        if combat {
            if !self.chance(2) {
                self.set_velocity(0, run, 0);
                if self.escape(4, true) {
                    return;
                }
            }
            self.attack(UnitMode::Attack1);
            return;
        }
        if self.chance(0) {
            self.set_velocity(0, charge, dist.max(0) as u32);
            self.st.param[0] = 1;
            self.walk_target(0);
            return;
        }
        if dist <= 3 {
            self.set_velocity(0, run, 0);
            if !self.escape(4, true) {
                self.attack(UnitMode::Attack1);
            }
            return;
        }
        if !self.chance(1) {
            self.set_velocity(0, 0, 0);
            self.walk_close(3);
        } else {
            self.set_velocity(0, -50, 0);
            self.walk_close(4);
        }
    }

    /// SOURCE `AITHINK_Fn012_019_Goatman_Swarm` (aip: approach %, stall duration, attack %): in combat aip3 % A1;
    /// out of it aip1 % walk to the target (flags 7); otherwise idle aip2.
    fn goatman(&mut self, combat: bool) {
        if combat {
            if self.chance(2) {
                self.attack(UnitMode::Attack1);
                return;
            }
        } else if self.chance(0) {
            self.walk_target(7);
            return;
        }
        let stall = self.row.param(1);
        self.idle(stall);
    }

    /// SOURCE `AITHINK_Fn010_CorruptRogue` (aip: approach %, stall frames, attack %, run velocity %, run %).
    fn corrupt_rogue(&mut self, combat: bool, dist: i32) {
        // SOURCE: 20 - 3 x the difficulty (`MONSTER_GetPlayerCountBonus` nDifficulty).
        if dist <= 20 - 3 * self.row.difficulty as i32 {
            if combat {
                if self.chance(2) {
                    self.attack(UnitMode::Attack1);
                } else {
                    let stall = self.row.param(1);
                    self.idle(stall);
                }
                return;
            }
            if !self.chance(0) {
                let stall = self.row.param(1);
                self.idle(stall);
                return;
            }
            if !self.chance(4) {
                self.walk_target(7);
                return;
            }
        }
        let vel = self.row.param(3);
        self.set_velocity(13, vel, 0);
        self.run_target_steps(3);
    }

    /// SOURCE `AITHINK_Fn014_QuillRat` (aip: activate distance, shoot %, -, walk distance).
    fn quill_rat(&mut self, combat: bool, dist: i32) {
        // SOURCE: a pending command (target in nCmdParam[1..2]) fires A2; no viewer unit gives Quill Rats commands.
        if combat {
            self.attack(UnitMode::Attack1);
            return;
        }
        if self.hit_state() {
            self.attack(UnitMode::Attack2);
            return;
        }
        let walk = self.row.param(3);
        if dist >= self.row.param(0) {
            self.walk_close(walk.max(3));
            return;
        }
        if self.chance(1) {
            self.attack(UnitMode::Attack2);
            return;
        }
        if !self.escape(walk, true) {
            if dist < 4 {
                self.attack(UnitMode::Attack2);
                return;
            }
            self.walk_close(walk.max(3));
        }
    }

    /// SOURCE `AITHINK_Fn036_CorruptLancer` (aip: approach %, attack %, stall frames, run %, always-run distance,
    /// skill 1..3 %).
    fn corrupt_lancer(&mut self, combat: bool, dist: i32) {
        let melee = self.row.melee_rng.clamp(0, 255) as u8;
        if dist > self.row.param(4) {
            self.set_velocity(13, 100, 0);
            self.run_target_steps(melee);
            self.st.param[0] = 1;
            return;
        }
        if combat {
            if self.st.param[0] == 0 && !self.chance(1) {
                let stall = self.row.param(2);
                self.idle(stall);
                return;
            }
            self.st.param[0] = 0;
            // SOURCE: Skill1..3 at aip6..aip8 %. UNRESOLVED: no monster skill is ported; a set skill is skipped
            // without its roll (cr_lancer1 has none).
            if self.row.skills.iter().any(|s| !s.is_empty()) {
                self.stats.skills_skipped += 1;
            }
            self.attack(UnitMode::Attack1);
            return;
        }
        if self.chance(0) {
            if self.chance(3) {
                self.set_velocity(13, 100, 0);
                self.run_target_steps(melee);
                return;
            }
            self.walk_target_steps(3);
            return;
        }
        let stall = self.row.param(2);
        self.idle(stall);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An open map.
    struct Open;
    impl PathGrid for Open {
        fn mask(&self, _: [i32; 2]) -> u16 {
            0
        }
    }

    fn row(id: &str, ai: &str, aip: [i32; 8]) -> AiRow {
        AiRow { monstats: id.into(), ai: ai.into(), fun: AiFn::from_ai_name(ai), difficulty: 0, aidel: 15, aidist: 0, aip, set_boss: false, walk_mode: true, curse_attack1: true, curse_run: false, melee_rng: 2, skills: Default::default(), miss_a: Default::default(), boss: false, hc_idx: 0 }
    }
    fn kind(id: &str, velocity: f32, melee: u32) -> UnitKind {
        let mut k = UnitKind::blank(id, id);
        k.velocity = velocity;
        k.melee_rng = melee;
        k.clip_seconds = vec![("attack1".into(), 1.0), ("attack2".into(), 1.0), ("gethit".into(), 0.4), ("death".into(), 1.0), ("dead".into(), 0.04), ("walk".into(), 0.8), ("neutral".into(), 1.2)];
        k
    }

    /// The viewer's frame order for one unit set: frame clock, clips, events, then each live unit (one-shot clips are
    /// the caller's, as in monster `tick_on`).
    struct World {
        r: UnitRegistry,
        ai: MonsterAi,
        player: [f32; 3],
        level: Option<i32>,
    }
    impl World {
        fn new(rows: Vec<AiRow>, kinds: Vec<UnitKind>, seed: u64) -> Self {
            let mut r = UnitRegistry::default();
            for k in kinds {
                r.add_kind(k);
            }
            // None would lazily adopt the viewer catalogue. Only the shooting fixtures supply rows.
            let mut ai = MonsterAi::new(rows, seed);
            ai.missiles = ai.missiles.with_tables(Default::default());
            Self { r, ai, player: [0.0; 3], level: None }
        }
        fn spawn(&mut self, kind: usize, cell: [i32; 2]) -> UnitId {
            let c = path::centre_of(cell);
            let id = self.r.spawn(kind, [c[0], 0.0, c[1]], 0.0);
            if let Some(u) = self.r.unit_mut(id) {
                u.hp = 1000;
                u.hp_max = 1000;
                u.hp256 = 1000 << 8;
            }
            id
        }
        fn frames(&mut self, n: usize) {
            let dt = 0.04;
            for _ in 0..n {
                self.r.step_frames(dt);
                self.r.advance(dt);
                self.ai.begin(&self.r);
                let kinds = self.r.kinds().to_vec();
                let mut occ = Occupancy::default();
                for u in self.r.units().iter().filter(|u| u.live()) {
                    occ.add_unit(path::cell_of([u.pos[0], u.pos[2]]), UnitSize::from_size_x(kinds[u.kind].size[0] as i32), path::mask::MONSTER);
                }
                let mut budget = FrameBudget::default();
                let ids: Vec<UnitId> = self.r.units().iter().filter(|u| u.live()).map(|u| u.id).collect();
                for id in ids {
                    let mode = self.r.unit(id).map(|u| u.mode).unwrap();
                    if matches!(mode, UnitMode::Attack1 | UnitMode::Attack2 | UnitMode::GetHit) {
                        continue;
                    }
                    let floor = |_: f32, _: f32| Some(0.0);
                    let f = AiFrame { target: self.player, target_size: crate::map_units::PLAYER_SIZE, dt, walk_rate: 1.0, floor: &floor, level_id: self.level };
                    assert!(self.ai.unit_tick(&mut self.r, &Open, &occ, &kinds, id, &f, &mut budget));
                }
            }
        }
        fn cell(&self, id: UnitId) -> [i32; 2] {
            let u = self.r.unit(id).unwrap();
            path::cell_of([u.pos[0], u.pos[2]])
        }
        fn dist(&self, id: UnitId) -> i32 {
            ai_distance(self.cell(id), path::cell_of([self.player[0], self.player[2]]))
        }
        fn stats(&self, id: &str) -> AiStats {
            self.ai.stats.get(id).cloned().unwrap_or_default()
        }
    }

    fn installed() -> (String, String) {
        let game = d2r_assets::gamefiles::require();
        let text = |n: &str| {
            let rel = format!("data/global/excel/{n}");
            String::from_utf8(game.read_io(&rel).unwrap_or_else(|e| panic!("{rel}: {e}"))).unwrap_or_else(|e| panic!("{rel}: {e}"))
        };
        (text("monstats.txt"), text("monstats2.txt"))
    }

    #[test]
    fn off_switch_parses() {
        assert!(ai_on_from(None));
        assert!(ai_on_from(Some("1")));
        assert!(!ai_on_from(Some("0")));
        assert!(!ai_on_from(Some(" 0 ")));
    }

    #[test]
    fn distance_is_the_source_metric() {
        assert_eq!(ai_distance([0, 0], [10, 0]), 10);
        assert_eq!(ai_distance([0, 0], [3, 4]), 5);
        assert_eq!(ai_distance([0, 0], [7, 7]), 10);
    }

    #[test]
    fn installed_rows_drive_the_ported_functions() {
        let (ms, ms2) = installed();
        let get = |id: &str, d: usize| ai_row(&ms, &ms2, id, d).unwrap();
        let f = get("fallen1", 0);
        assert_eq!((f.fun, f.aidel, f.target_range(), &f.aip[..4], f.set_boss, f.walk_mode), (Some(AiFn::Fallen), 15, 35, &[30, 10, 50, 20][..], true, true));
        assert_eq!(get("fallen1", 1).aip[..2], [40, 15]);
        assert_eq!(get("fallen1", 1).think_delay(), 14);
        assert_eq!(get("fallen1", 2).think_delay(), 13);
        let z = get("zombie1", 0);
        assert_eq!((z.fun, &z.aip[..4]), (Some(AiFn::Zombie), &[30, 10, 0, 20][..]));
        let q = get("quillrat1", 0);
        assert_eq!((q.fun, &q.aip[..4]), (Some(AiFn::QuillRat), &[10, 35, 0, 2][..]));
        let h = get("hellbovine", 0);
        assert_eq!((h.fun, &h.aip[..4], h.set_boss), (Some(AiFn::Skeleton), &[99, 5, 95, 33][..], false));
        let b = get("brute1", 0);
        assert_eq!((b.fun, &b.aip[..4]), (Some(AiFn::Brute), &[0, 0, 100, 45][..]));
        let c = get("corruptrogue1", 0);
        assert_eq!((c.fun, &c.aip[..5]), (Some(AiFn::CorruptRogue), &[60, 15, 75, 100, 20][..]));
        let l = get("cr_lancer1", 0);
        assert_eq!((l.fun, &l.aip[..5], l.melee_rng, l.skills.iter().all(|s| s.is_empty())), (Some(AiFn::CorruptLancer), &[60, 75, 9, 0, 15][..], l.melee_rng, true));
        let a = get("cr_archer1", 0);
        assert_eq!((a.fun, &a.aip[..], a.miss_a[0].as_str()), (Some(AiFn::CorruptArcher), &[60, 70, 14, 20, 20, 0, 0, 12][..], "cr_arrow1"));
        let b = get("sk_archer1", 0);
        assert_eq!((b.fun, &b.aip[..5], b.miss_a[0].as_str()), (Some(AiFn::SkeletonBow), &[75, 15, 50, 5, 6][..], "skbowarrow1"));
        let fe = get("fetish1", 0);
        assert_eq!((fe.fun, &fe.aip[..4], fe.skills[0].as_str(), fe.set_boss), (Some(AiFn::Fetish), &[100, 10, 4, 33][..], "SkeletonRaise", true));
        let ar = get("arach1", 0);
        assert_eq!((ar.fun, &ar.aip[..5], ar.skills[0].as_str()), (Some(AiFn::Arach), &[45, 33, 15, 8, 25][..], "SpiderLay"));
        let va = get("vampire5", 0);
        assert_eq!((va.fun, &va.aip[..5], va.skills[0].as_str()), (Some(AiFn::Vampire), &[85, 40, 28, 25, 1][..], "VampireFireball"));
        let an = get("andariel", 0);
        assert_eq!((an.fun, &an.aip[..4], an.skills[0].as_str(), an.skills[1].as_str()), (Some(AiFn::Andariel), &[30, 10, 30, 50][..], "AndrialSpray", "AndyPoisonBolt"));
        // The Vampire escape velocity (Run / Velocity - 100) is 0 for every installed Vampire row.
        let mut lines = ms.lines();
        let head: Vec<&str> = lines.next().unwrap().split('\t').collect();
        let col = |n: &str| head.iter().position(|h| *h == n).unwrap();
        let (ai, vel, run) = (col("AI"), col("Velocity"), col("Run"));
        let vampires: Vec<Vec<&str>> = lines.map(|l| l.split('\t').collect::<Vec<_>>()).filter(|c| c.get(ai) == Some(&"Vampire")).collect();
        assert!(!vampires.is_empty() && vampires.iter().all(|c| c[vel] == c[run]), "Vampire Run = Velocity");
        let bh = get("bighead1", 0);
        assert_eq!((bh.fun, &bh.aip[..4], bh.miss_a[1].as_str()), (Some(AiFn::Bighead), &[88, 40, 0, 60][..], "bighead1"));
        let wr = get("wraith1", 0);
        assert_eq!((wr.fun, &wr.aip[..3]), (Some(AiFn::Wraith), &[50, 12, 70][..]));
        let m = get("skmage_fire1", 0);
        assert_eq!((m.fun, &m.aip[..], m.miss_a[0].as_str()), (Some(AiFn::SkeletonMage), &[35, 9, 30, 5, 0, 18, 20, 5][..], "skmage3"));
        let n = get("crownest1", 0);
        assert_eq!((n.fun, &n.aip[..3], n.skills[0].as_str()), (Some(AiFn::FoulCrowNest), &[100, 0, 6][..], "Nest"));
        let h = get("foulcrow1", 0);
        assert_eq!((h.fun, &h.aip[..5]), (Some(AiFn::BloodHawk), &[30, 90, 5, 50, 100][..]));
        let g = get("goatman1", 0);
        assert_eq!((g.fun, &g.aip[..3]), (Some(AiFn::Goatman), &[75, 10, 80][..]));
        let sh = get("fallenshaman1", 0);
        assert_eq!((sh.fun, &sh.aip[..5], sh.set_boss, sh.skills[0].as_str(), sh.skills[1].as_str()), (Some(AiFn::FallenShaman), &[45, 60, 100, 24, 15][..], true, "Resurrect", "ShamanFire"));
        assert!(sh.host_notes().iter().any(|n| n.contains("Resurrect") && n.contains("ShamanFire")));
        assert_eq!(q.miss_a[1], "spike1");
        assert!(q.host_notes().iter().any(|n| n.contains("A2") && n.contains("spike1")));
        assert!(f.host_notes().iter().any(|n| n.contains("SKILL2")));
        let (ai, lines) = MonsterAi::from_tables(&ms, &ms2, &["fallen1", "zombie1", "quillrat1", "hellbovine", "nosuchrow"], 0, 1);
        assert!(ai.drives("fallen1") && ai.drives("hellbovine") && !ai.drives("nosuchrow"));
        assert_eq!(lines.len(), 5);
        for l in &lines {
            println!("{l}");
        }
    }

    /// Hell Bovine (Skeleton): the character 30 sub-tiles away (inside 35) is approached in short walks with a think
    /// at each walk end, then attacked; A1 about aip4 33 % of the attacks.
    #[test]
    fn skeleton_approaches_and_attacks() {
        let mut w = World::new(vec![row("hellbovine", "Skeleton", [99, 5, 95, 33, 0, 0, 0, 0])], vec![kind("hellbovine", 5.0, 2)], 7);
        let id = w.spawn(0, [30, 0]);
        w.frames(40 * 25);
        let s = w.stats("hellbovine");
        assert!(w.dist(id) <= 3, "reached the character: {}", w.dist(id));
        assert!(s.walks >= 4, "short walks (new distance 5): {s:?}");
        let attacks = s.attack1 + s.attack2;
        assert!(attacks >= 15, "{s:?}");
        let a1 = s.attack1 as f64 / attacks as f64;
        assert!((0.1..0.6).contains(&a1), "A1 share {a1} ({s:?})");
        assert!(s.idles > 0, "the 5 % attack misses idle aip2 frames: {s:?}");
    }

    /// Beyond `aidist` (35) nobody approaches: the unit idles 25 frames per think.
    #[test]
    fn no_target_idles() {
        let mut w = World::new(vec![row("hellbovine", "Skeleton", [99, 5, 95, 33, 0, 0, 0, 0])], vec![kind("hellbovine", 5.0, 2)], 3);
        let id = w.spawn(0, [40, 0]);
        w.frames(250);
        let s = w.stats("hellbovine");
        assert_eq!(w.cell(id), [40, 0]);
        assert_eq!(s.walks, 0);
        assert!((9..=11).contains(&s.thinks), "one think per 25 frames: {s:?}");
    }

    /// Zombie: 12 away (beyond aip2 10) it only wanders 3 from itself; after a get-hit (AI state 3) it runs at the
    /// character and attacks.
    #[test]
    fn zombie_wanders_then_runs_when_hit() {
        let mut w = World::new(vec![row("zombie1", "Zombie", [30, 10, 0, 20, 0, 0, 0, 0])], vec![kind("zombie1", 1.0, 1)], 11);
        let id = w.spawn(0, [12, 0]);
        w.frames(250);
        let s = w.stats("zombie1");
        assert_eq!(s.runs, 0, "{s:?}");
        assert!(s.wanders > 0, "{s:?}");
        let before = w.dist(id);
        assert!(before >= 7, "wandering does not close in much: {before}");
        assert!(matches!(w.r.damage(id, 1, "test", None), crate::map_units::UnitHitResult::Hit { .. }));
        w.frames(60 * 25);
        let s = w.stats("zombie1");
        assert!(s.runs > 0, "{s:?}");
        assert!(s.attack1 + s.attack2 > 0, "{s:?}");
    }

    /// Burial Grounds: a Zombie always runs.
    #[test]
    fn zombie_runs_in_burial_grounds() {
        let mut w = World::new(vec![row("zombie1", "Zombie", [30, 10, 0, 20, 0, 0, 0, 0])], vec![kind("zombie1", 1.0, 1)], 11);
        w.level = Some(LEVEL_BURIALGROUNDS);
        w.spawn(0, [12, 0]);
        w.frames(100);
        let s = w.stats("zombie1");
        assert!(s.runs > 0 && s.wanders == 0, "{s:?}");
    }

    /// Quill Rat: beyond aip1 10 it wanders (no approach, no attack); in melee reach it bites (A1); inside 10 its A2
    /// (missile spike1 withheld) stands in neutral.
    #[test]
    fn quill_rat_keeps_off_and_bites_in_reach() {
        let mut k = kind("quillrat1", 3.0, 1);
        k.missiles = [String::new(), "spike1".into()];
        let mut w = World::new(vec![row("quillrat1", "QuillRat", [10, 35, 0, 2, 0, 0, 0, 0])], vec![k.clone()], 5);
        w.spawn(0, [25, 0]);
        w.frames(400);
        let s = w.stats("quillrat1");
        assert!(s.wanders > 0 && s.attack1 == 0 && s.attack2 == 0 && s.withheld_attacks == 0, "{s:?}");
        let mut w = World::new(vec![row("quillrat1", "QuillRat", [10, 35, 0, 2, 0, 0, 0, 0])], vec![k.clone()], 5);
        w.spawn(0, [1, 0]);
        w.frames(200);
        let s = w.stats("quillrat1");
        assert!(s.attack1 > 0 && s.attack2 == 0, "{s:?}");
        let mut w = World::new(vec![row("quillrat1", "QuillRat", [10, 35, 0, 2, 0, 0, 0, 0])], vec![k], 5);
        w.spawn(0, [7, 0]);
        w.frames(400);
        let s = w.stats("quillrat1");
        assert!(s.withheld_attacks > 0 && s.escapes > 0, "{s:?}");
    }

    /// Seam B: with spike1 installed (and the missiles on) the Quill Rat decision plays A2 (no withheld attack); the
    /// shoot frame (the monster hook) launches the spike, which ends at the standing character.
    #[test]
    fn quill_rat_a2_plays_and_shoots_when_the_missile_is_ready() {
        use crate::map_monster_missile::{tests as mt, EndKind, MonsterMissiles};
        let _player = crate::map_player_hit::tests::isolated_player();
        let mut k = kind("quillrat1", 3.0, 1);
        k.missiles = [String::new(), "spike1".into()];
        let mut w = World::new(vec![row("quillrat1", "QuillRat", [10, 35, 0, 2, 0, 0, 0, 0])], vec![k], 5);
        let mut m = MonsterMissiles::new(5).with_tables(mt::tables());
        m.on = true;
        m.grid = Some(mt::open(200, 200));
        w.ai.missiles = m;
        let c = path::centre_of([100, 100]);
        w.player = [c[0], 0.0, c[1]];
        let id = w.spawn(0, [107, 100]);
        w.frames(400);
        let s = w.stats("quillrat1");
        assert!(s.attack2 > 0 && s.withheld_attacks == 0, "{s:?}");
        let kind = w.r.kinds()[0].clone();
        let player = w.player;
        assert!(w.ai.shoot(&w.r, &kind, id, UnitMode::Attack2, player));
        assert!(!w.ai.shoot(&w.r, &kind, id, UnitMode::Attack1, player), "A1 is the melee bite");
        assert_eq!(crate::map_monster_missile::take_launches().iter().filter(|l| l.unit == id && l.missile == "spike1").count(), 1);
        for _ in 0..60 {
            w.ai.step_missiles(&mut w.r, player, 0.04);
        }
        assert_eq!(w.ai.missiles.ends.len(), 1);
        assert_eq!(w.ai.missiles.ends[0].2.kind, EndKind::Player, "{:?}", w.ai.missiles.ends);
    }

    /// The pre-action taunt. A monstats `boss` row with the character closer than 20 taunts
    /// once (one `Taunted` event, then the AI control flag 0x10 holds it); the same kind without `boss` never taunts.
    #[test]
    fn boss_taunts_once_within_20() {
        use crate::map_units::UnitEventKind;
        let mut boss = row("andariel", "Andariel", [0; 8]);
        boss.boss = true;
        let plain = row("andariel", "Andariel", [0; 8]);
        for (r, want) in [(boss, 1), (plain, 0)] {
            let mut w = World::new(vec![r], vec![kind("andariel", 4.0, 1)], 31);
            let mut cur = 0;
            w.r.events_since(&mut cur);
            let u = w.spawn(0, [12, 0]);
            w.frames(400);
            let taunts = w.r.events_since(&mut cur).into_iter().filter(|e| e.id == u && e.kind == UnitEventKind::Taunted).count();
            assert_eq!(taunts, want);
        }
    }

    /// Fallen: a SetBoss party; the leader commands "attack" (aip1 30 % within 15), the minions follow it to the
    /// character beyond their own approach distance (aip2 10); a dying Fallen makes the others flee.
    #[test]
    fn fallen_party_command_and_flee() {
        let mut r = row("fallen1", "Fallen", [30, 10, 50, 20, 0, 0, 0, 0]);
        r.set_boss = true;
        let mut w = World::new(vec![r], vec![kind("fallen1", 5.0, 1)], 21);
        let lead = w.spawn(0, [13, 0]);
        let m1 = w.spawn(0, [13, 3]);
        let m2 = w.spawn(0, [13, -3]);
        w.ai.party_spawned(lead, "fallen1", &[m1, m2]);
        assert_eq!(w.ai.owner(m1), Some(lead));
        assert_eq!(w.ai.owner(lead), Some(lead));
        w.frames(300);
        let s = w.stats("fallen1");
        assert!(s.commands_given > 0 && s.commands_followed > 0, "{s:?}");
        assert!(w.dist(m1) < 12 || w.dist(m2) < 12, "a commanded minion came in: {} {}", w.dist(m1), w.dist(m2));
        // A Fallen dies next to the others: they flee.
        let flees = w.stats("fallen1").flees;
        let d_before = w.dist(m1).max(w.dist(m2));
        let mut cur = 0;
        w.r.events_since(&mut cur);
        assert_eq!(w.r.damage(lead, 100_000, "test", None), crate::map_units::UnitHitResult::Killed);
        w.frames(30);
        let s = w.stats("fallen1");
        assert!(s.flees > flees && s.flees_from_leader > 0, "the leader died: {s:?}");
        // One FleeStarted event per flee decision, from the dying leader.
        let fled: Vec<_> = w.r.events_since(&mut cur).into_iter().filter_map(|e| match e.kind {
            crate::map_units::UnitEventKind::FleeStarted { from, .. } => Some((e.id, from)),
            _ => None,
        }).collect();
        assert_eq!(fled.len() as u64, s.flees - flees, "{fled:?}");
        assert!(fled.iter().all(|&(id, from)| from == lead && (id == m1 || id == m2)), "{fled:?}");
        assert!(w.dist(m1).max(w.dist(m2)) > d_before.min(11) || s.flees >= 2, "fled: {} {} ({s:?})", w.dist(m1), w.dist(m2));
    }

    /// Fallen Shaman (SetBoss party of Fallen): in shoot reach its ShamanFire is withheld, it commands its minions,
    /// and a dead minion within aip4 squared is a Resurrect decision (withheld).
    #[test]
    fn fallen_shaman_commands_shoots_and_resurrects() {
        let mut sh = row("fallenshaman1", "FallenShaman", [45, 60, 100, 24, 15, 0, 0, 0]);
        sh.set_boss = true;
        let mut w = World::new(vec![sh, row("fallen1", "Fallen", [30, 10, 50, 20, 0, 0, 0, 0])], vec![kind("fallenshaman1", 4.0, 1), kind("fallen1", 5.0, 1)], 41);
        let s = w.spawn(0, [10, 0]);
        let m1 = w.spawn(1, [12, 3]);
        let m2 = w.spawn(1, [12, -3]);
        w.ai.party_spawned(s, "fallenshaman1", &[m1, m2]);
        w.frames(250);
        let st = w.stats("fallenshaman1");
        assert!(st.shots_withheld > 0 && st.commands_given > 0 && st.resurrects_withheld == 0, "{st:?}");
        assert!(w.stats("fallen1").commands_followed > 0, "{:?}", w.stats("fallen1"));
        assert_eq!(w.r.damage(m1, 100_000, "test", None), crate::map_units::UnitHitResult::Killed);
        // Out of melee (the source's in-combat branch is A1 at aip2 100 %) and in shoot reach: the scan for dead
        // minions runs.
        let c = path::centre_of([w.cell(s)[0] - 10, w.cell(s)[1]]);
        w.player = [c[0], 0.0, c[1]];
        w.frames(250);
        assert_eq!(w.r.unit(m1).map(|u| u.mode), Some(UnitMode::Dead));
        let st = w.stats("fallenshaman1");
        assert!(st.resurrects_withheld > 0, "{st:?}");
    }

    /// ShamanFire live (monster plays it): the AI queues a cast in shoot reach, waits for the cast's mode, the event
    /// frame launches shafire1 (Seam B) and the next think comes `aidel` after the return to neutral. Nobody taking
    /// the cast: the HOST guard frees the AI.
    #[test]
    fn fallen_shaman_casts_shaman_fire_when_played() {
        use crate::map_monster_missile::{tests as mt, EndKind, MonsterMissiles, SkillDo};
        let _player = crate::map_player_hit::tests::isolated_player();
        let mut sh = row("fallenshaman1", "FallenShaman", [45, 60, 100, 24, 15, 0, 0, 0]);
        sh.skills = ["Resurrect".into(), "ShamanFire".into(), String::new()];
        let mk = |seed: u64| {
            let mut w = World::new(vec![sh.clone()], vec![kind("fallenshaman1", 4.0, 1)], seed);
            let mut m = MonsterMissiles::new(seed).with_tables(mt::shaman_tables());
            m.on = true;
            m.grid = Some(mt::open(200, 200));
            w.ai.missiles = m;
            let s = w.spawn(0, [60, 60]);
            let c = path::centre_of([52, 60]);
            w.player = [c[0], 0.0, c[1]];
            (w, s)
        };
        // Not played: withheld as before.
        let (mut w, _) = mk(7);
        assert!(!w.ai.skill_ready("fallenshaman1", "ShamanFire"));
        w.frames(200);
        let st = w.stats("fallenshaman1");
        assert!(st.shots_withheld > 0 && st.skill_casts == 0, "{st:?}");
        // Played: casts, launches, hits; casts are at least the mode + aidel apart.
        let (mut w, s) = mk(7);
        w.ai.skill_played("fallenshaman1", "ShamanFire");
        assert!(w.ai.skill_ready("fallenshaman1", "ShamanFire"));
        assert!(!w.ai.skill_ready("fallenshaman1", "Resurrect"), "not played");
        let mut cast_frames = Vec::new();
        for _ in 0..600 {
            w.frames(1);
            for c in w.ai.take_skill_casts() {
                assert_eq!((c.unit, c.skill.as_str(), c.slot, c.mode.as_str(), c.level, c.target_unit), (s, "ShamanFire", 2, "seq_shamanresurrect", 1, None));
                cast_frames.push(w.r.frame);
                // monster's part, stand-in: a one-shot mode of 1 s, the event frame at once.
                w.r.set_mode(s, UnitMode::Attack2);
                let SkillDo::Missile { missile, .. } = w.ai.skill_frame(&w.r, s, &c.skill, c.level, c.target) else { panic!("no missile") };
                assert_eq!(missile, "shafire1");
            }
            w.ai.step_missiles(&mut w.r, w.player, 0.04);
        }
        let st = w.stats("fallenshaman1");
        assert!(st.skill_casts >= 3 && st.skill_missiles == st.skill_casts && st.shots_withheld == 0 && st.cast_guards == 0, "{st:?}");
        assert!(cast_frames.windows(2).all(|p| p[1] - p[0] >= 25 + 15), "{cast_frames:?}");
        let player_ends = w.ai.missiles.ends.iter().filter(|(_, _, e)| e.kind == EndKind::Player).count();
        assert!(player_ends > 0, "{:?}", w.ai.missiles.ends);
        assert!(w.ai.missiles.ends.iter().all(|(_, _, e)| e.kind != EndKind::Player || e.elem256.iter().find(|f| f.etype == "fire").is_some_and(|f| (256..1024).contains(&f.dmg256))));
        // Nobody takes the casts: the guard frees the AI, which casts again later.
        let (mut w, _) = mk(7);
        w.ai.skill_played("fallenshaman1", "ShamanFire");
        w.frames(300);
        let st = w.stats("fallenshaman1");
        assert!(st.skill_casts >= 2 && st.cast_guards >= 1, "{st:?}");
    }

    /// Resurrect (monster plays it): a dead minion of the shaman's party in reach is the cast's target unit (the
    /// last one found in the minion-list order); the cast carries Skill1, seq_shamanresurrect and the corpse.
    #[test]
    fn fallen_shaman_resurrect_casts_on_the_last_dead_minion_when_played() {
        use crate::map_monster_missile::{tests as mt, MonsterMissiles, SkillDo};
        let mut sh = row("fallenshaman1", "FallenShaman", [45, 60, 100, 24, 15, 0, 0, 0]);
        sh.set_boss = true;
        sh.skills = ["Resurrect".into(), "ShamanFire".into(), String::new()];
        let mut w = World::new(vec![sh, row("fallen1", "Fallen", [30, 10, 50, 20, 0, 0, 0, 0])], vec![kind("fallenshaman1", 4.0, 1), kind("fallen1", 5.0, 1)], 41);
        let mut m = MonsterMissiles::new(41).with_tables(mt::shaman_tables());
        m.on = true;
        m.grid = Some(mt::open(200, 200));
        w.ai.missiles = m;
        let s = w.spawn(0, [60, 60]);
        let m1 = w.spawn(1, [62, 63]);
        let m2 = w.spawn(1, [62, 57]);
        w.ai.party_spawned(s, "fallenshaman1", &[m1, m2]);
        w.ai.skill_played("fallenshaman1", "Resurrect");
        assert!(w.ai.skill_ready("fallenshaman1", "Resurrect"), "srvdo 97: monster's dispatch, ready when played");
        assert_eq!(w.r.damage(m1, 100_000, "test", None), crate::map_units::UnitHitResult::Killed);
        assert_eq!(w.r.damage(m2, 100_000, "test", None), crate::map_units::UnitHitResult::Killed);
        // Out of melee and out of ShamanFire reach (aip5 15): only the Resurrect branch casts.
        let c = path::centre_of([30, 60]);
        w.player = [c[0], 0.0, c[1]];
        let mut casts = Vec::new();
        for _ in 0..400 {
            w.frames(1);
            for c in w.ai.take_skill_casts() {
                w.r.set_mode(s, UnitMode::Attack2);
                assert_eq!(w.ai.skill_frame(&w.r, s, &c.skill, c.level, c.target), SkillDo::NotMissile { srvdofunc: 97 });
                casts.push(c);
            }
        }
        assert!(!casts.is_empty(), "{:?}", w.stats("fallenshaman1"));
        for c in &casts {
            assert_eq!((c.skill.as_str(), c.slot, c.mode.as_str(), c.level), ("Resurrect", 1, "seq_shamanresurrect", 1));
            assert_eq!(c.target_unit, Some(m2), "the last dead minion in list order");
            assert_eq!(c.target, w.r.unit(m2).unwrap().pos);
        }
        let st = w.stats("fallenshaman1");
        assert!(st.resurrects_withheld == 0 && st.skill_not_missile == casts.len() as u64, "{st:?}");
    }

    /// Without SetBoss nobody commands.
    #[test]
    fn fallen_without_setboss_gives_no_command() {
        let mut w = World::new(vec![row("fallen1", "Fallen", [30, 10, 50, 20, 0, 0, 0, 0])], vec![kind("fallen1", 5.0, 1)], 21);
        let lead = w.spawn(0, [13, 0]);
        let m1 = w.spawn(0, [13, 3]);
        w.ai.party_spawned(lead, "fallen1", &[m1]);
        w.frames(300);
        assert_eq!(w.stats("fallen1").commands_given, 0);
        assert_eq!(w.ai.owner(m1), None);
    }

    /// Brute, Dark Hunter (CorruptRogue) and Dark Spearwoman (CorruptLancer) reach the character and attack.
    #[test]
    fn melee_reach_and_attack() {
        for (id, ai, aip, vel) in [("brute1", "Brute", [0, 0, 100, 45, 0, 0, 0, 0], 3.0), ("corruptrogue1", "CorruptRogue", [60, 15, 75, 100, 20, 0, 0, 0], 5.0), ("cr_lancer1", "CorruptLancer", [60, 75, 9, 0, 15, 0, 0, 0], 4.0), ("goatman1", "Goatman", [75, 10, 80, 0, 0, 0, 0, 0], 4.0), ("wraith1", "Wraith", [50, 12, 70, 0, 0, 0, 0, 0], 4.0)] {
            let mut w = World::new(vec![row(id, ai, aip)], vec![kind(id, vel, 2)], 9);
            let u = w.spawn(0, [24, 0]);
            w.frames(30 * 25);
            let s = w.stats(id);
            assert!(w.dist(u) <= 4, "{id} reached: {} ({s:?})", w.dist(u));
            assert!(s.attack1 + s.attack2 > 0, "{id}: {s:?}");
            if id != "brute1" && id != "goatman1" && id != "wraith1" {
                assert!(s.runs > 0, "{id} runs beyond its range: {s:?}");
            }
        }
    }

    /// Act 1 bosses Griswold and The Smith (no aip): they walk in and attack (SOURCE Fn090 / Fn098).
    #[test]
    fn griswold_and_smith_walk_in_and_attack() {
        for (id, ai, vel) in [("griswold", "Griswold", 3.0), ("smith", "Smith", 3.0)] {
            assert_eq!(AiFn::from_ai_name(ai).map(AiFn::source), Some(if id == "smith" { "AITHINK_Fn098_Smith" } else { "AITHINK_Fn090_Griswold" }));
            let mut w = World::new(vec![row(id, ai, [0; 8])], vec![kind(id, vel, 2)], 21);
            let u = w.spawn(0, [20, 0]);
            w.frames(30 * 25);
            let s = w.stats(id);
            assert!(w.dist(u) <= 4, "{id} reached: {} ({s:?})", w.dist(u));
            assert!(s.attack1 > 0 && s.attack2 == 0, "{id}: {s:?}");
        }
    }

    /// Blood Hawk (Foul Crow): charges in (AI param 0), attacks at once on arrival, then mostly escapes 4 (aip3 5 %).
    #[test]
    fn blood_hawk_charges_attacks_and_escapes() {
        let mut w = World::new(vec![row("foulcrow1", "BloodHawk", [30, 90, 5, 50, 100, 0, 0, 0])], vec![kind("foulcrow1", 6.0, 1)], 13);
        w.spawn(0, [20, 0]);
        w.frames(30 * 25);
        let s = w.stats("foulcrow1");
        assert!(s.attack1 > 0 && s.escapes > 0, "{s:?}");
    }

    /// Foul Crow Nest: idles beyond 20; within 20 after its interval (aip1) the Nest spawn is the decision (withheld).
    #[test]
    fn foul_crow_nest_spawn_decision_after_its_interval() {
        let mut r = row("crownest1", "FoulCrowNest", [100, 0, 6, 0, 0, 0, 0, 0]);
        r.skills[0] = "Nest".into();
        let mut w = World::new(vec![r], vec![kind("crownest1", 0.0, 2)], 17);
        w.spawn(0, [30, 0]);
        w.frames(200);
        assert_eq!(w.stats("crownest1").nests_withheld, 0, "beyond 20 (and beyond aidist) no spawn");
        let mut w = World::new(vec![{
            let mut r = row("crownest1", "FoulCrowNest", [100, 0, 6, 0, 0, 0, 0, 0]);
            r.skills[0] = "Nest".into();
            r
        }], vec![kind("crownest1", 0.0, 2)], 17);
        w.spawn(0, [12, 0]);
        w.frames(90);
        assert_eq!(w.stats("crownest1").nests_withheld, 0, "before the interval of 100 frames");
        w.frames(200);
        let s = w.stats("crownest1");
        assert!(s.nests_withheld > 0 && s.idles > 0, "{s:?}");
    }

    /// Corrupt Archer and Skeleton Archer with their missile withheld: they close in (walk-to steps / walk in radius),
    /// the A1 decision is withheld (no missile), the archer runs away inside 6.
    #[test]
    fn archers_close_in_and_their_shot_is_withheld() {
        let mut ka = kind("cr_archer1", 4.0, 1);
        ka.missiles = ["cr_arrow1".into(), String::new()];
        let mut w = World::new(vec![row("cr_archer1", "CorruptArcher", [60, 70, 14, 20, 20, 0, 0, 12])], vec![ka], 23);
        let u = w.spawn(0, [30, 0]);
        w.frames(40 * 25);
        let s = w.stats("cr_archer1");
        assert!(w.dist(u) <= 20 && s.withheld_attacks > 0 && s.attack1 == 0, "archer {} {s:?}", w.dist(u));
        let mut w = World::new(vec![row("cr_archer1", "CorruptArcher", [60, 70, 14, 100, 20, 0, 0, 12])], vec![{
            let mut k = kind("cr_archer1", 4.0, 1);
            k.missiles = ["cr_arrow1".into(), String::new()];
            k
        }], 23);
        w.spawn(0, [3, 0]);
        w.frames(5 * 25);
        assert!(w.stats("cr_archer1").escapes > 0, "{:?}", w.stats("cr_archer1"));
        let mut km = kind("skmage_fire1", 4.0, 1);
        km.missiles = ["skmage3".into(), String::new()];
        let mut w = World::new(vec![row("skmage_fire1", "SkeletonMage", [35, 9, 30, 5, 0, 18, 20, 5])], vec![km], 31);
        let u = w.spawn(0, [30, 0]);
        w.frames(60 * 25);
        let s = w.stats("skmage_fire1");
        assert!(w.dist(u) < 18 && s.withheld_attacks > 0 && s.attack1 == 0, "skeleton mage {} {s:?}", w.dist(u));
        let mut kb = kind("sk_archer1", 4.0, 1);
        kb.missiles = ["skbowarrow1".into(), String::new()];
        let mut w = World::new(vec![row("sk_archer1", "SkeletonBow", [75, 15, 50, 5, 6, 0, 0, 0])], vec![kb], 29);
        let u = w.spawn(0, [30, 0]);
        w.frames(40 * 25);
        let s = w.stats("sk_archer1");
        assert!(w.dist(u) < 20 && s.withheld_attacks > 0 && s.attack1 == 0, "skeleton archer {} {s:?}", w.dist(u));
    }

    /// Bighead: healthy it walks in and bites (A1); hurt below aip1 % it keeps off: escape inside 3, the A2 shot
    /// withheld.
    #[test]
    fn bighead_bites_healthy_and_keeps_off_hurt() {
        let mk = || {
            let mut k = kind("bighead1", 4.0, 1);
            k.missiles = [String::new(), "bighead1".into()];
            k
        };
        let mut w = World::new(vec![row("bighead1", "Bighead", [88, 40, 0, 60, 0, 0, 0, 0])], vec![mk()], 37);
        let u = w.spawn(0, [24, 0]);
        w.frames(30 * 25);
        let s = w.stats("bighead1");
        assert!(w.dist(u) <= 4 && s.attack1 > 0 && s.withheld_attacks == 0, "healthy bighead {} {s:?}", w.dist(u));
        let mut w = World::new(vec![row("bighead1", "Bighead", [88, 40, 0, 60, 0, 0, 0, 0])], vec![mk()], 37);
        let u = w.spawn(0, [2, 0]);
        if let Some(m) = w.r.unit_mut(u) {
            m.hp = 500;
            m.hp256 = 500 << 8;
        }
        w.frames(20 * 25);
        let s = w.stats("bighead1");
        assert!(s.escapes > 0 && s.withheld_attacks > 0 && s.attack1 == 0, "hurt bighead {s:?}");
    }

    /// Fetish: walks in, attacks, and after its attack loop escapes 14 (the character's life is 100 %).
    #[test]
    fn fetish_attacks_then_escapes() {
        let mut w = World::new(vec![row("fetish1", "Fetish", [100, 10, 4, 33, 0, 0, 0, 0])], vec![kind("fetish1", 4.0, 1)], 43);
        let u = w.spawn(0, [24, 0]);
        w.frames(30 * 25);
        let s = w.stats("fetish1");
        assert!(s.attack1 > 0 && s.escapes > 0, "fetish {} {s:?}", w.dist(u));
    }

    /// Arach: in melee it bites; hurt below aip5 % its SpiderLay is withheld, then it keeps off (escape 4).
    #[test]
    fn arach_bites_and_withholds_spider_lay_when_hurt() {
        let mut r = row("arach1", "Arach", [45, 33, 15, 8, 25, 0, 0, 0]);
        r.skills[0] = "SpiderLay".into();
        let mut w = World::new(vec![r.clone()], vec![kind("arach1", 4.0, 1)], 47);
        w.spawn(0, [2, 0]);
        w.frames(15 * 25);
        let s = w.stats("arach1");
        assert!(s.attack1 > 0 && s.skills_withheld == 0, "healthy arach {s:?}");
        let mut w = World::new(vec![r], vec![kind("arach1", 4.0, 1)], 47);
        let u = w.spawn(0, [2, 0]);
        if let Some(m) = w.r.unit_mut(u) {
            m.hp = 200;
            m.hp256 = 200 << 8;
        }
        w.frames(15 * 25);
        let s = w.stats("arach1");
        assert!(s.skills_withheld > 0 && s.escapes > 0, "hurt arach {s:?}");
    }

    /// Vampire (spell flag 1): in melee A1 or a withheld spell; out of melee in reach its spell is withheld.
    #[test]
    fn vampire_bites_and_its_spells_are_withheld() {
        let mut w = World::new(vec![row("vampire5", "Vampire", [85, 40, 28, 25, 1, 0, 0, 0])], vec![kind("vampire5", 4.0, 1)], 53);
        w.spawn(0, [2, 0]);
        w.frames(20 * 25);
        let s = w.stats("vampire5");
        assert!(s.attack1 > 0, "vampire in melee {s:?}");
        let mut w = World::new(vec![row("vampire5", "Vampire", [85, 40, 28, 25, 1, 0, 0, 0])], vec![kind("vampire5", 4.0, 1)], 53);
        w.spawn(0, [14, 0]);
        w.frames(20 * 25);
        let s = w.stats("vampire5");
        assert!(s.skills_withheld > 0, "vampire in reach {s:?}");
    }

    /// Andariel: walks in, attacks (A1); her spray / poison bolt decisions are withheld.
    #[test]
    fn andariel_walks_in_attacks_and_withholds_her_skills() {
        let mut r = row("andariel", "Andariel", [30, 10, 30, 50, 0, 0, 0, 0]);
        r.skills[0] = "AndrialSpray".into();
        r.skills[1] = "AndyPoisonBolt".into();
        let mut w = World::new(vec![r], vec![kind("andariel", 4.0, 2)], 59);
        let u = w.spawn(0, [20, 0]);
        w.frames(30 * 25);
        let s = w.stats("andariel");
        assert!(w.dist(u) <= 4 && s.attack1 > 0 && s.skills_withheld > 0, "andariel {} {s:?}", w.dist(u));
    }

    /// Andariel with both skills played: the spray (Skill1, seq_andarielspray) and the poison bolt (Skill2, A1) are
    /// cast, nothing is withheld.
    #[test]
    fn andariel_casts_her_spray_and_poison_bolt_when_played() {
        use crate::map_monster_missile::{tests as mt, MonsterMissiles};
        let mut r = row("andariel", "Andariel", [30, 10, 30, 50, 0, 0, 0, 0]);
        r.skills = ["AndrialSpray".into(), "AndyPoisonBolt".into(), String::new()];
        let mut w = World::new(vec![r], vec![kind("andariel", 4.0, 2)], 59);
        let mut m = MonsterMissiles::new(59).with_tables(mt::andy_tables());
        m.on = true;
        m.grid = Some(mt::open(200, 200));
        w.ai.missiles = m;
        w.ai.skill_played("andariel", "AndrialSpray");
        w.ai.skill_played("andariel", "AndyPoisonBolt");
        let _u = w.spawn(0, [20, 0]);
        let mut casts = Vec::new();
        for _ in 0..30 * 25 {
            w.frames(1);
            casts.extend(w.ai.take_skill_casts());
        }
        let st = w.stats("andariel");
        assert!(casts.iter().any(|c| (c.skill.as_str(), c.slot, c.mode.as_str()) == ("AndrialSpray", 1, "seq_andarielspray")), "{casts:?} {st:?}");
        assert!(casts.iter().any(|c| (c.skill.as_str(), c.slot, c.mode.as_str()) == ("AndyPoisonBolt", 2, "A1")), "{casts:?} {st:?}");
        assert_eq!(st.skills_withheld, 0, "{st:?}");
    }

    /// Blood Raven with both skills played: Nest at the target + a 5..19 offset and Quick Strike are cast; she keeps
    /// within reach of her home sub-tile.
    #[test]
    fn blood_raven_casts_nest_and_quick_strike_and_keeps_home() {
        use crate::map_monster_missile::{tests as mt, MonsterMissiles};
        let mut r = row("bloodraven", "BloodRaven", [0; 8]);
        r.skills = ["Nest".into(), "Quick Strike".into(), String::new()];
        let mut k = kind("bloodraven", 4.0, 1);
        k.missiles = ["raven1".into(), String::new()];
        let mut w = World::new(vec![r], vec![k], 67);
        let mut m = MonsterMissiles::new(67).with_tables(mt::raven_tables());
        m.on = true;
        m.grid = Some(mt::open(200, 200));
        w.ai.missiles = m;
        w.ai.skill_played("bloodraven", "Nest");
        w.ai.skill_played("bloodraven", "Quick Strike");
        let u = w.spawn(0, [16, 0]);
        let home = w.cell(u);
        let pc = path::cell_of([w.player[0], w.player[2]]);
        let mut casts = Vec::new();
        for _ in 0..60 * 25 {
            w.frames(1);
            casts.extend(w.ai.take_skill_casts());
            assert!(ai_distance(w.cell(u), home) <= 60, "home leash {:?} {home:?}", w.cell(u));
        }
        let st = w.stats("bloodraven");
        let nests: Vec<_> = casts.iter().filter(|c| c.skill == "Nest").collect();
        assert!(!nests.is_empty() && nests.len() <= 8, "{casts:?} {st:?}");
        for c in &nests {
            assert_eq!((c.slot, c.mode.as_str(), c.target_unit), (1, "seq_bloodravencast", None));
            let tc = path::cell_of([c.target[0], c.target[2]]);
            let off = [(tc[0] - pc[0]).abs(), (tc[1] - pc[1]).abs()];
            assert!(off[0].max(off[1]) >= 5 && off[0].max(off[1]) <= 19, "Nest offset {off:?}");
        }
        assert!(casts.iter().any(|c| (c.skill.as_str(), c.slot, c.mode.as_str()) == ("Quick Strike", 2, "seq_brquickstrike")), "{casts:?} {st:?}");
        assert_eq!(st.skills_withheld, 0, "{st:?}");
    }

    /// Foul Crow Nest with Nest played: the spawn is cast (monster's srvdo 91) after the interval, at most aip3
    /// times.
    #[test]
    fn foul_crow_nest_casts_nest_when_played() {
        use crate::map_monster_missile::{tests as mt, MonsterMissiles};
        let mut r = row("crownest1", "FoulCrowNest", [100, 0, 6, 0, 0, 0, 0, 0]);
        r.skills[0] = "Nest".into();
        let mut w = World::new(vec![r], vec![kind("crownest1", 0.0, 2)], 17);
        w.ai.missiles = MonsterMissiles::new(17).with_tables(mt::raven_tables());
        w.ai.skill_played("crownest1", "Nest");
        w.spawn(0, [12, 0]);
        let mut casts = Vec::new();
        for _ in 0..2000 {
            w.frames(1);
            casts.extend(w.ai.take_skill_casts());
        }
        let st = w.stats("crownest1");
        assert!(casts.len() == 6 && casts.iter().all(|c| (c.skill.as_str(), c.mode.as_str()) == ("Nest", "seq_nestlay")), "{casts:?} {st:?}");
        assert_eq!(st.nests_withheld, 0, "{st:?}");
    }

    /// The same seed gives the same encounter.
    #[test]
    fn encounters_are_deterministic() {
        let run = || {
            let mut r = row("fallen1", "Fallen", [30, 10, 50, 20, 0, 0, 0, 0]);
            r.set_boss = true;
            let mut w = World::new(vec![r, row("hellbovine", "Skeleton", [99, 5, 95, 33, 0, 0, 0, 0])], vec![kind("fallen1", 5.0, 1), kind("hellbovine", 5.0, 2)], 33);
            let a = w.spawn(0, [14, 2]);
            let b = w.spawn(0, [14, 5]);
            w.ai.party_spawned(a, "fallen1", &[b]);
            w.spawn(1, [-20, 4]);
            w.frames(500);
            (w.r.units().iter().map(|u| (u.id, u.pos.map(|v| v.to_bits()), u.mode)).collect::<Vec<_>>(), format!("{:?}", w.ai.stats))
        };
        assert_eq!(run(), run());
    }
}
