//! monster: monster spawning and chase AI of the playable viewer (pure CPU, no GPU types).
//!
//! The units live in the shared registry ([`crate::map_units`]); this module adds them, walks
//! them with the path pathing ([`d2r_game::path::Chaser`]) and starts their attacks. The
//! renderer (`map_cows`) and the other lanes only read the registry.
//!
//! Status of every rule (wiki/Technical/Monster spawning and AI.md):
//! * SOURCE: Hell Bovine monstats `Velocity` 5 / `Run` 5, monstats2 `SizeX`/`SizeY` 2, `MeleeRng` 2
//!   (installed tables, read at start when readable), the HD clip durations (installed
//!   `combined.animations`), A1/A2 attack modes (wiki/Monsters/Hell Bovine animation and sound180.md).
//! * SOURCE (path): path search and movement on the collision grid, re-search every 0.6 s
//!   (Hell Bovine `aidel` 15 frames at 25 Hz).
//! * SOURCE (wiki/Monsters/Act I monster animation and sound.md "Baseline movement table"):
//!   ordinary monster walking speed `HD/s = Velocity*256*75/100*16/65536*2*25 = Velocity x 2.34375`
//!   (native monster movement percent 75, path velocity x16/65536 sub-tiles per tick, 2 HD per
//!   sub-tile, 25 ticks/s); Hell Bovine Velocity 5 = 11.71875 HD/s. Run/buff modifiers stay
//!   UNRESOLVED there; the cow's Run equals its Velocity (5/5).
//! * SOURCE (classic reference, melee): a monster attacks when
//!   `UNITS_IsInMeleeRange(monster, player, 0)` holds on the sub-tile cells of both
//!   ([`crate::map_units::in_melee_range`]: `D2Common_10399` distance <= MeleeRng + 1, monster
//!   SizeX, player size 2); else it walks on. Hell Bovine: 4 sub-tiles along an axis, (3,3), (4,2).
//!   Replaces the earlier HYPOTHESIS (own radius + target radius + MeleeRng = 10 HD between centres),
//!   which let cows attack from cell offset (2,5). HOST POLICY: the range is tested every frame, not
//!   on AI ticks. SOURCE: the final line check
//!   `UNITS_TestCollisionWithUnit(monster, player, COLLIDE_MASK_PLAYER_FLYING)` on the collision grid
//!   ([`in_melee_range_on`]): a door or missile barrier cell between the two units keeps the monster
//!   walking.
//! * AUTHORED: spawn while the character walks (never because the
//!   camera moved), at a random direction at the nearest point outside the ORIGINAL gameplay framing
//!   centred on the character plus a generous margin, only on walkable ground; chase relentlessly;
//!   attack in melee range; 1 hp; every active skill deals 1 damage.
//! * AUTHORED host numbers (exposed below, env overrides): [`SpawnRules`] defaults.
//! * AUTHORED: A1 or A2 picked 50/50 from the seeded RNG per attack (the source selection rule of the
//!   Skeleton AI is UNRESOLVED here); the next attack starts when the previous clip ends (no extra
//!   think pause); no crossfades (source fades UNRESOLVED, as for the player actor).
//! * At an attack clip's hit frame with the character in reach the registry emits
//!   `PlayerAttacked { attacker, direction, melee: true }` without changing hp.
//!   SOURCE AnimData action frame 9/19 (A1), 8/19 (A2); HYPOTHESIS proportional HD clip time.
//! * SOURCE (classic reference, hp): hit points from the installed
//!   monstats / monlvl rows ([`monster_hp`], `DATATBLS_CalculateMonsterStatsByLevel` and
//!   `MONSTER_InitializeStatsAndSkills`), rolled per unit on its seed after the components. HOST POLICY:
//!   Normal difficulty (the viewer has no difficulty choice), so the level is monstats `Level` (Hell
//!   Bovine 28); non-ladder monlvl columns; one player (hp bonus 0); whole points. Hell Bovine: 159..342.
//!   `D2R_MONSTER_ONE_HIT=1` restores the AUTHORED one-hit units (hp 1).
//! * SOURCE (classic reference, dmg): a skill hit deals the skills.txt /
//!   missiles.txt elemental damage at the skill level ([`crate::map_units::DamageTables`], read by
//!   [`damage_tables`]), rolled per hit and reduced by the monstats resistance; Static Field takes its
//!   percent of the current life. HOST POLICY: one skill level for every skill (`D2R_SKILL_LEVEL`, default 20,
//!   1..60), independent Sorceress mastery ranks, zero synergies and items, the registry's own roll seed. perframe: the ground fire
//!   (Fire Wall, Blaze, Inferno flames) is the same roll on every collision frame; the Meteor fire patch rolls
//!   its own missiles.txt columns.
//! * SOURCE (classic reference, chill, rates corrected in freeze): a chilled monster
//!   (`SUNITDMG_ApplyColdState` adds coldeffect to velocity / attack rate / other anim rate) walks at
//!   max(25, 75 + coldeffect) / 75 of its speed (monster velocity percent 75, floor 25: Hell Bovine Normal
//!   1/3), plays attack and neutral clips at (100 + coldeffect) % clamped 15..175, and get-hit and death clips
//!   unslowed (`UNITS_UpdateAnimRateAndVelocity`). The chill itself comes from collide (`chill_of`).
//!   `D2R_MONSTER_CHILL_SLOW=0` switches the slow off. The slowdown was confirmed by human review.
//! * SOURCE (classic reference, freeze): a Glacial Spike freeze (collide's
//!   freeze ring) puts the unit in `STATE_FREEZE` until its expire frame (a new freeze keeps the later one): no AI
//!   (no movement, no new attack, no facing), the clip held, no get-hit; regeneration goes on. At the thaw the
//!   clip resumes and the next AI decision waits monstats `aidel` frames. A unit that dies frozen keeps the state
//!   (states.txt `freeze` monstaydeath 1); its death clip plays. The shatter look is UNRESOLVED (client side).
//!   `D2R_MONSTER_FREEZE=0` switches it off.
//! * SOURCE (classic reference, gethit): a surviving hit plays the get-hit
//!   clip only when its missiles.txt row has `GetHit` and `SUNITDMG_ShouldSkipHitRecovery` does not skip it
//!   (under 1 hp, under max life / 16, rolls under / 8 and / 4, monstats2 `mGH`); Static Field and the ground
//!   fire are soft hits. `D2R_MONSTER_GETHIT_THRESHOLD=0`: every surviving hit plays get-hit.
//! * SOURCE (classic reference, regen): monsters regain (max life << 8) x `DamageRegen` >> 12 per 25 Hz
//!   frame up to max life. `D2R_MONSTER_REGEN=0` switches it off.
//! * SOURCE (classic reference, poison): a hit routed to a skills.txt /
//!   missiles.txt row with `EType` `pois` deals its rolled per-frame rate (after `ResPo`) once and puts the unit in
//!   `STATE_POISON` for the row's `ELen` (+ `ELevLen` by level): it loses the rate every server frame until the frame
//!   before the expire frame, without natural regen; a poison at least as strong replaces rate and expire frame, a
//!   weaker one changes nothing; a poison-only hit plays no get-hit; the ticks go on while frozen or stunned and kill
//!   at 0; the state goes at death. No viewer skill sets poison today (entry `poison_unit`, getter
//!   `poisoned_now`). `D2R_MONSTER_POISON=0` switches the state off.
//! * kinds: [`APPROVED_KINDS`] records the review status and scope of each monster kind.
//!   The viewer reads the data for each kind from
//!   the installed monstats / monstats2 rows ([`kind_from_tables`]) and the AnimData hit frames
//!   ([`crate::map_units::hit_frames_from_animdata`]); each unit walks, attacks and is hit by its OWN kind.
//!   SOURCE (classic reference): the levels.txt `mon1..mon25` region pick ([`crate::map_units::region_pick`],
//!   NumMon), the per-spawn rarity pick ([`crate::map_units::rarity_pick`]), the group size
//!   ([`crate::map_units::group_extra`]) and the Fallen party ([`crate::map_units::party`]). HOST POLICY:
//!   the spawn point is the existing walk spawn ray, the level under it chooses the list. The initial list excluded
//!   the Fallen Shaman. Disabled kinds (`D2R_MONSTER_KIND<ID>=0`) and kinds without clip durations are excluded.
//!   The Hell Bovine stays a candidate everywhere and spawns singly as before.
//!   Group members and the party stand on the first free hidden cell of rings around the first unit. The
//!   region seed is splitmix64(map seed, level id), the spawn seed one stream of the map seed; the AI of every kind is
//!   the Hell Bovine chase (the AI rules per monster are UNRESOLVED, not ported); `D2R_MONSTERS_LEVELS=0` restores the
//!   single-kind spawn.
//! * The player takes no damage here.
use crate::map_units::{
    with_units, Cast, MonSkill, Unit, UnitClass, UnitId, UnitKind, UnitMode, UnitRegistry, HD_PER_SUBTILE,
};
use d2r_game::path::{self, Chaser, FrameBudget, Occupancy, PathGrid, UnitSize, WithUnits};
use std::collections::{HashMap, HashSet};

/// kinds: one registered monster kind and its review status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApprovedKind {
    /// monstats `Id`.
    pub monstats: &'static str,
    /// HD unit directory (`data/hd/character/enemy/<hd_dir>.json`).
    pub hd_dir: &'static str,
    /// Review status and scope for this entry.
    pub approval: &'static str,
    pub scope: &'static str,
}

/// kinds: only registered kinds can spawn. Review scope varies by entry.
/// Blood Moor (levels.txt id 2) includes zombie1, fallen1 and quillrat1.
/// The Cold Plains list includes Fallen Shaman (review pending).
pub const APPROVED_KINDS: [ApprovedKind; 16] = [
    ApprovedKind { monstats: "hellbovine", hd_dir: "hellbovine", approval: "reviewed within scope", scope: "in the viewer since monster (animation, sound, weapons, fur)" },
    ApprovedKind { monstats: "fallen1", hd_dir: "fallen1", approval: "reviewed within scope", scope: "the fallen1 HD unit's movement, attacks, hit, death and voices (same HD unit as Carver); torch motion (torch FX not ported: torch withheld); base palette entry 2 is identity" },
    ApprovedKind { monstats: "zombie1", hd_dir: "zombie1", approval: "reviewed within scope", scope: "locomotion, attack and hurt clips and audio; Skill1 excluded (not used)" },
    ApprovedKind { monstats: "quillrat1", hd_dir: "quillrat1", approval: "reviewed within scope", scope: "movement, attack and firing poses, hurt sounds; the needle spike1 release, flight and impact excluded (A2 withheld)" },
    // Cold Plains (levels.txt id 3): brute1, corruptrogue1,
    // fallenshaman1 (pending), cr_lancer1.
    ApprovedKind { monstats: "brute1", hd_dir: "brute2", approval: "reviewed within scope", scope: "Gargantuan Beast: static model, textures and fur; walk, two attacks, four hurt variants, sound; HD dir brute2 (data/hd/character/monsters.json); palette entry 6 drawn as identity in the reviewed appearance" },
    ApprovedKind { monstats: "corruptrogue1", hd_dir: "corruptrogue1", approval: "reviewed within scope", scope: "Dark Hunter: walk / run clips, club attack, six hurt variants; the other ten weapons and three shields are drawn and listed without separate review statements; flail withheld (44-bone secondary skeleton); no attack2 clip (A1 only); palette entry 2 drawn as identity in the reviewed appearance" },
    ApprovedKind { monstats: "cr_lancer1", hd_dir: "cr_lancer1", approval: "reviewed within scope", scope: "Dark Spearwoman: locomotion, ordinary attack, hurt and equipment; the jab clip is excluded (never played); no attack2 clip (A1 only)" },
    // Reviewed kinds outside the plan levels. In mode game they
    // spawn only where their levels.txt list says (Dark Wood, Stony Field: not in the plan); mode all spawns them anywhere.
    ApprovedKind { monstats: "fallen2", hd_dir: "fallen1", approval: "reviewed within scope", scope: "Carver: the fallen1 HD unit's movement, attacks, hit, death and voices; palette comparison; Rakanishu (superunique of fallen2) is not spawned (superunique spawn not ported)" },
    ApprovedKind { monstats: "foulcrow1", hd_dir: "foulcrow1", approval: "reviewed within scope", scope: "Foul Crow: feathers, in-place movement poses, attack, sounds; spawned directly (the crownest1 nest spawner is not ported, HOST POLICY); flight height UNRESOLVED (drawn at its model's own root)" },
    ApprovedKind { monstats: "goatman1", hd_dir: "goatman1", approval: "reviewed within scope", scope: "Moon Clan: model, fur, colour and weapons; movement, weapon attacks, hit / death and sounds; Attack1 only (no attack2 track)" },
    // Enabled with review pending.
    ApprovedKind { monstats: "fallenshaman1", hd_dir: "fallenshaman1", approval: "pending", scope: "Fallen Shaman: model, clips and sound pending human review; ShamanFire (Skill2, srvdofunc 85, shafire1) cast in seq_shamanresurrect; Resurrect (Skill1) withheld; D2R_MONSTER_KIND_FALLENSHAMAN1=0 off" },
    // andariel: enabled with review pending.
    // Not in any levels.txt list (her Catacombs 4 preset is not in the plan): mode game never spawns her; mode all and
    // the scripted spawn (D2R_ANDARIEL_SPAWN) do.
    ApprovedKind { monstats: "andariel", hd_dir: "andariel", approval: "pending", scope: "Andariel: model, clips and sound pending human review; AndrialSpray (Skill1, srvdofunc 88, seq_andarielspray SC, 9 event frames) and AndyPoisonBolt (Skill2, A1) cast by path; D2R_MONSTER_KIND_ANDARIEL=0 or D2R_ANDARIEL=0 off" },
    // duriel: enabled with review pending. Not in any levels.txt list
    // (his Duriel's Lair preset is not in the plan): mode game never spawns him; mode all and D2R_DURIEL_SPAWN do.
    ApprovedKind { monstats: "duriel", hd_dir: "duriel", approval: "pending", scope: "Duriel: model, clips and sound pending human review; plain A1 / A2 attacks only: Charge, Jab, Smite and the MonHolyFreeze aura wait for path's seam (not played); D2R_MONSTER_KIND_DURIEL=0 off" },
    // Preset-only kinds, enabled with review pending.
    // Never a level or "all" spawn candidate ([`PRESET_ONLY_KINDS`]).
    // Each spawns only from its installed plan preset (DS1 type-1 unit, MonPreset `Place`).
    ApprovedKind { monstats: "bloodraven", hd_dir: "bloodraven", approval: "pending", scope: "Blood Raven: model, clips and sound pending human review; spawned only by her monplace preset (place_bloodraven, record 5, INSTALLED graveyard/gravey.ds1, Burial Grounds); monstats2 TRv hvy body and her torso / hvy bow attachment (bow string state machine UNRESOLVED); A1 missile raven1; AI and skills path; D2R_MONSTER_KIND_BLOODRAVEN=0 off" },
    // hd_dir: INSTALLED data/hd/character/monsters.json maps cowking -> cowking (own HD unit enemy/cowking.json). The
    // classic sprite designation "hellbovine" (monstats2 Code EC) does not identify the HD unit.
    ApprovedKind { monstats: "cowking", hd_dir: "cowking", approval: "pending", scope: "The Cow King: model, clips and sound pending human review; spawned only by his superunique preset (The Cow King, hcIdx 39, INSTALLED outdoors/bivouac.ds1, Moo Moo Farm) with MinGrp..MaxGrp 6 minions of his own class (monstats Minion1 empty, SOURCE); D2R_MONSTER_KIND_COWKING=0 off" },
    ApprovedKind { monstats: "cr_archer1", hd_dir: "cr_archer1", approval: "pending", scope: "Coldcrow (superunique hcIdx 2 of cr_archer1, INSTALLED caves/caveecrow.ds1 and cavescrow.ds1, Cave Level 1) and her 4 cr_archer1 minions: original archer actor, lit body, A1 missile cr_arrow1; animated left-hand bow and missile drawing UNRESOLVED; the Dark Ranger level lists (Stony Field, Cave Level 1, Cave Level 2) are not spawned (preset-only); D2R_MONSTER_KIND_CR_ARCHER1=0 off" },
];

/// Kinds of [`APPROVED_KINDS`] that spawn only from an installed plan preset (a monplace record or a
/// superunique row): never a levels.txt spawn candidate and never an "all" mode kind.
pub const PRESET_ONLY_KINDS: [&str; 3] = ["bloodraven", "cowking", "cr_archer1"];

fn preset_only_kind(kind: &UnitKind) -> bool {
    PRESET_ONLY_KINDS.iter().any(|id| id.eq_ignore_ascii_case(&kind.monstats))
}

fn ambient_kind_ready(kind: &UnitKind) -> bool {
    !preset_only_kind(kind) && !kind.clip_seconds.is_empty()
}

/// kinds: per-kind off switch prefix: `D2R_MONSTER_KIND<MONSTATS ID>=0` (e.g. `D2R_MONSTER_KIND_FALLEN1=0`).
pub const KIND_ENV_PREFIX: &str = "D2R_MONSTER_KIND";
/// kinds: `D2R_MONSTERS_LEVELS=0` = the single-kind spawn (Hell Bovines only) of the earlier heads.
pub const LEVELS_ENV: &str = "D2R_MONSTERS_LEVELS";

/// kinds: the kind is ON unless `D2R_MONSTER_KIND<ID>=0`.
pub fn kind_enabled(monstats: &str) -> bool {
    std::env::var(format!("{KIND_ENV_PREFIX}{}", monstats.to_ascii_uppercase())).map_or(true, |v| v.trim() != "0")
}
/// kinds: level spawn lists ON unless `D2R_MONSTERS_LEVELS=0`.
pub fn levels_on() -> bool {
    std::env::var(LEVELS_ENV).map_or(true, |v| v.trim() != "0")
}

/// kinds: a level name in compare form (lower-case letters and digits only: `Blood Moor`, `blood-moor`,
/// `Act 1 - Wilderness 1`).
fn level_key(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

/// kinds: the levels.txt row of a plan level, matched on `Name`, `*StringName` or `LevelName` (compare form).
pub fn level_row(levels: &str, name: &str) -> Option<HashMap<String, String>> {
    let key = level_key(name);
    table_rows(levels).into_iter().find(|r| ["Name", "*StringName", "LevelName"].iter().any(|c| r.get(*c).is_some_and(|v| !v.is_empty() && level_key(v) == key)))
}

/// kinds: one plan level's spawn list.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelSpawn {
    pub name: String,
    pub level_id: i32,
    /// HD rectangle `[x0, z0, x1, z1]` ([`level_rect_hd`]).
    pub rect_hd: [f32; 4],
    /// levels.txt `mon1..mon25` (Normal) and `NumMon`.
    pub list: Vec<String>,
    pub num_mon: i32,
    /// The region (SOURCE pick, [`crate::map_units::region_pick`]) in rarity walk order.
    pub region: Vec<String>,
    /// Candidates: (registry kind, rarity, spawns its group and party). Registered, enabled ambient region kinds,
    /// then the Hell Bovine (HOST POLICY, singly).
    pub candidates: Vec<(usize, i32, bool)>,
    /// Region kinds that are not candidates, with the reason.
    pub withheld: Vec<(String, String)>,
}

/// kinds: the levels.txt list and region of a plan level. `ranged` / `is_spawn` read monstats (`rangedtype`,
/// `isSpawn`); the region seed is HOST POLICY (splitmix64 of the map seed and the level id).
pub fn level_region(levels: &str, monstats: &str, name: &str, map_seed: u64) -> Result<(i32, Vec<String>, i32, Vec<String>), String> {
    let row = level_row(levels, name).ok_or_else(|| format!("levels.txt has no row {name:?}"))?;
    let id: i32 = row.get("Id").and_then(|v| v.parse().ok()).ok_or_else(|| format!("levels.txt {name:?}: Id"))?;
    let list: Vec<String> = (1..=25).filter_map(|i| row.get(&format!("mon{i}")).filter(|v| !v.is_empty()).cloned()).collect();
    let num_mon: i32 = row.get("NumMon").and_then(|v| v.parse().ok()).unwrap_or(0);
    let ranged_spawn = row.get("rangedspawn").is_some_and(|v| !v.is_empty() && v != "0");
    let rows = table_rows(monstats);
    let flag = |id: &str, col: &str| rows.iter().find(|r| r.get("Id").is_some_and(|v| v.eq_ignore_ascii_case(id))).is_some_and(|r| r.get(col).is_some_and(|v| !v.is_empty() && v != "0"));
    let mut seed = crate::map_units::D2Seed::for_unit(map_seed ^ 0x1160_1E7E_15EE_D000, id as u64);
    let region = crate::map_units::region_pick(&mut seed, &list, num_mon, ranged_spawn, &|m| flag(m, "rangedtype"), &|m| flag(m, "isSpawn"));
    Ok((id, list, num_mon, region))
}

/// SOURCE: HD units per second per monstats velocity point, `256*75/100*16/65536*2*25` = 2.34375
/// (wiki/Monsters/Act I monster animation and sound.md, ordinary no-later-modifier walking).
pub const HD_PER_S_PER_VELOCITY: f32 = 256.0 * 75.0 / 100.0 * 16.0 / 65536.0 * 2.0 * 25.0;
/// Env off switch (ON by default).
pub const ENV_OFF: &str = "D2R_MONSTERS";

/// AUTHORED host parameters for spawning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnRules {
    /// Live monsters at most (`D2R_MONSTERS_MAX`).
    pub max_alive: usize,
    /// Seconds of character walking per new monster (`D2R_MONSTERS_EVERY_S`).
    pub every_walk_s: f32,
    /// A live monster farther than this from the character is removed (`D2R_MONSTERS_DESPAWN_HD`).
    pub despawn_hd: f32,
    /// Corpses kept at most; the oldest is removed first (`D2R_MONSTERS_CORPSES`).
    pub max_corpses: usize,
    /// Spawn ray: first test distance and step (HD).
    pub ray_start_hd: f32,
    pub ray_step_hd: f32,
    /// Spawn ray: farthest tested distance (HD); a ray without a hidden walkable point is dropped.
    pub ray_max_hd: f32,
    /// Directions tried per spawn.
    pub tries: u32,
}

impl Default for SpawnRules {
    fn default() -> Self {
        Self { max_alive: 8, every_walk_s: 2.5, despawn_hd: 360.0, max_corpses: 24, ray_start_hd: 20.0, ray_step_hd: 2.0, ray_max_hd: 300.0, tries: 24 }
    }
}

impl SpawnRules {
    /// Defaults with the env overrides applied.
    pub fn from_env() -> Self {
        let mut r = Self::default();
        let num = |k: &str| std::env::var(k).ok().and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite() && *v >= 0.0);
        if let Some(v) = num("D2R_MONSTERS_MAX") {
            r.max_alive = v as usize;
        }
        if let Some(v) = num("D2R_MONSTERS_EVERY_S") {
            r.every_walk_s = v.max(0.05);
        }
        if let Some(v) = num("D2R_MONSTERS_DESPAWN_HD") {
            r.despawn_hd = v;
        }
        if let Some(v) = num("D2R_MONSTERS_CORPSES") {
            r.max_corpses = v as usize;
        }
        r
    }
}

/// The spawn mode, key C (AUTHORED binding, HOST POLICY).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpawnMode {
    /// The levels.txt lists per plan level (SOURCE rule; the default).
    Game,
    /// The Hell Bovine everywhere (what `D2R_MONSTERS_LEVELS=0` gives).
    Cows,
    /// Every registered kind on every outdoor plan level, equal weight, each with its own group and party
    /// (HOST POLICY: a showcase mix, not game behaviour).
    All,
}

impl SpawnMode {
    /// C cycles game lists -> cows only -> all supported kinds -> game lists.
    pub fn next(self) -> Self {
        match self {
            Self::Game => Self::Cows,
            Self::Cows => Self::All,
            Self::All => Self::Game,
        }
    }
    /// The `D2R_MONSTER_MODE` value.
    pub fn name(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Cows => "cows",
            Self::All => "all",
        }
    }
    /// HUD / console text.
    pub fn label(self) -> &'static str {
        match self {
            Self::Game => "GAME LISTS",
            Self::Cows => "COWS ONLY",
            Self::All => "ALL SUPPORTED KINDS (SHOWCASE MIX)",
        }
    }
    pub fn parse(v: &str) -> Option<Self> {
        match v.trim().to_ascii_lowercase().as_str() {
            "game" | "lists" | "levels" => Some(Self::Game),
            "cows" | "cow" => Some(Self::Cows),
            "all" => Some(Self::All),
            _ => None,
        }
    }
    /// `D2R_MONSTER_MODE=game|cows|all` (default game).
    pub fn from_env() -> Self {
        std::env::var(MODE_ENV).ok().and_then(|v| Self::parse(&v)).unwrap_or(Self::Game)
    }
}

/// Start spawn mode env.
pub const MODE_ENV: &str = "D2R_MONSTER_MODE";
/// Start density env (`D2R_MONSTER_DENSITY=<n>`, n >= 1).
pub const DENSITY_ENV: &str = "D2R_MONSTER_DENSITY";
/// Key B density steps (HOST POLICY).
pub const DENSITY_STEPS: [u32; 4] = [1, 2, 4, 8];
/// teaser HOST POLICY: the largest start density accepted from the env.
pub const DENSITY_MAX: u32 = 16;
/// teaser HOST POLICY: live monsters at most with a density above 1 (`max_alive x density`, capped here) to keep
/// the viewer usable; density 1 keeps `max_alive` unchanged.
pub const DENSITY_LIVE_CAP: usize = 96;

/// The next key B density (x1 -> x2 -> x4 -> x8 -> x1; any other value goes to x1).
pub fn next_density(d: u32) -> u32 {
    match DENSITY_STEPS.iter().position(|s| *s == d) {
        Some(i) => DENSITY_STEPS[(i + 1) % DENSITY_STEPS.len()],
        None => 1,
    }
}
/// `D2R_MONSTER_DENSITY` (default 1, clamped to 1..=DENSITY_MAX).
pub fn density_from_env() -> u32 {
    std::env::var(DENSITY_ENV).ok().and_then(|v| v.trim().parse::<u32>().ok()).map_or(1, |d| d.clamp(1, DENSITY_MAX))
}

/// Live monsters at most at `density` (`max_alive`; above density 1 `max_alive x density` capped at
/// [`DENSITY_LIVE_CAP`], HOST POLICY). [`Spawner::max_live`] of that density.
pub fn live_cap(max_alive: usize, density: u32) -> usize {
    if density <= 1 {
        max_alive
    } else {
        (max_alive * density as usize).min(DENSITY_LIVE_CAP.max(max_alive))
    }
}

/// The most live monsters any
/// density of this run can ask for: the start density (`D2R_MONSTER_DENSITY`) and every B key step.
pub fn max_live_reachable(max_alive: usize, start_density: u32) -> usize {
    DENSITY_STEPS.iter().copied().chain([start_density.clamp(1, DENSITY_MAX)]).map(|d| live_cap(max_alive, d)).max().unwrap_or(max_alive)
}

/// Units the monster draw ring holds in one frame: every live unit of the highest reachable density, one
/// dying unit per live slot and every kept corpse (`2 x live + max_corpses`, at most [`DRAW_UNITS_MAX`]).
/// Before invis the ring was sized from `max_alive` alone (density x1), so at x2..x8 it filled and the units of
/// the kinds staged last were not drawn while they lived, attacked and were hit.
pub fn draw_units_reachable(rules: &SpawnRules, start_density: u32) -> usize {
    (2 * max_live_reachable(rules.max_alive, start_density) + rules.max_corpses).clamp(1, DRAW_UNITS_MAX)
}

/// Spawn groups per tick while a mode / density change refills (AUTHORED host rate; the former burst spawned
/// every group in one tick: up to 64 first binds in one frame at x8).
pub const BURST_GROUPS_PER_TICK: usize = 2;

/// Ceiling of [`draw_units_reachable`] (the former ring clamp, AUTHORED host limit).
pub const DRAW_UNITS_MAX: usize = 256;

/// Monsters ON unless `D2R_MONSTERS=0`.
pub fn enabled() -> bool {
    std::env::var(ENV_OFF).map_or(true, |v| v.trim() != "0")
}

/// AUTHORED spawn visibility bound for a cow, deliberately larger than the model.
/// The box around the feet uses this half width (HD)
/// the feet and this height. The installed model fits well inside (footprint radius printed at start).
pub const SPAWN_BOUND_RADIUS_HD: f32 = 12.0;
pub const SPAWN_BOUND_HEIGHT_HD: f32 = 20.0;

/// Screen-space test: true when every corner of the bound box at `feet` lies outside the viewport on
/// the same side (left, right, above or below), i.e. no part of the box can be on screen.
/// `project` maps a world point to pixels (None = behind the camera, counted as outside every side).
pub fn bound_hidden(project: &dyn Fn([f32; 3]) -> Option<[f32; 2]>, size: [f32; 2], feet: [f32; 3], radius: f32, height: f32) -> bool {
    let mut side = [true; 4];
    for dx in [-radius, radius] {
        for dz in [-radius, radius] {
            for dy in [0.0, height] {
                if let Some(s) = project([feet[0] + dx, feet[1] + dy, feet[2] + dz]) {
                    side[0] &= s[0] < 0.0;
                    side[1] &= s[0] > size[0];
                    side[2] &= s[1] < 0.0;
                    side[3] &= s[1] > size[1];
                }
            }
        }
    }
    side.iter().any(|s| *s)
}

/// `COLLIDE_MASK_PLAYER_FLYING` = DOOR | MISSILE_BARRIER (0x0804), D2MOO `D2Collision.h`.
pub const MASK_PLAYER_FLYING: u16 = path::mask::DOOR | path::mask::MISSILE_BARRIER;

/// HOST POLICY: the classic walk visits rooms (`DUNGEON_GetRoomAtPosition` +
/// `DungeonTestRoomGame`); the host has one stitched grid, so a cell reading exactly `BLANK | WALL` (the
/// path value outside the map or on an unknown cell) stands for "no room there".
fn no_room(grid: &(impl PathGrid + ?Sized), c: [i32; 2]) -> bool {
    grid.mask(c) == (path::mask::BLANK | path::mask::WALL)
}

/// SOURCE (classic reference D2MOO 2eef3a65 `COLLISION_RayTrace`, D2Common D2Collision.cpp 1292-1582): the
/// Bresenham walk from `a` to `b`, both included; true (collision) at the first cell whose mask meets `m`
/// or that has no room ([`no_room`]); false when the end is passed. Begin == end tests that cell only;
/// a straight line tests |delta| + 1 cells; else one cell per major-axis step, the minor axis moving when
/// the deviation reaches the major delta (`dx == dy` takes the x-major branch). The room walk itself is
/// HOST POLICY: one global grid, so crossing a room edge is seamless.
pub fn collision_ray_trace(grid: &(impl PathGrid + ?Sized), a: [i32; 2], b: [i32; 2], m: u16) -> bool {
    if no_room(grid, a) {
        return true;
    }
    let hit = |c: [i32; 2]| no_room(grid, c) || grid.mask(c) & m != 0;
    let (dx, dy) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs());
    let (sx, sy) = (if b[0] < a[0] { -1 } else { 1 }, if b[1] < a[1] { -1 } else { 1 });
    let mut c = a;
    if dx == 0 && dy == 0 {
        return grid.mask(c) & m != 0;
    }
    if dx == 0 {
        for _ in 0..=dy {
            if hit(c) {
                return true;
            }
            c[1] += sy;
        }
        return false;
    }
    if dy == 0 {
        for _ in 0..=dx {
            if hit(c) {
                return true;
            }
            c[0] += sx;
        }
        return false;
    }
    let mut dev = 0;
    if dx < dy {
        let stop = b[1] + sy;
        loop {
            if hit(c) {
                return true;
            }
            c[1] += sy;
            dev += dx;
            if dev >= dy {
                dev -= dy;
                c[0] += sx;
            }
            if c[1] == stop {
                return false;
            }
        }
    } else {
        let stop = b[0] + sx;
        loop {
            if hit(c) {
                return true;
            }
            c[0] += sx;
            dev += dy;
            if dev >= dx {
                dev -= dx;
                c[1] += sy;
            }
            if c[0] == stop {
                return false;
            }
        }
    }
}

/// SOURCE (classic reference D2MOO 2eef3a65 `UNITS_TestCollision`, D2Common Units.cpp 2909-2980, called by
/// `UNITS_TestCollisionWithUnit` 2984-3002): sizes of 3 and more count as 2; units closer than
/// |dx| + |dy| < size1 + size2 never collide; else both ends move toward each other by their size along the
/// major axis (both axes when |dx| == |dy|) and [`collision_ray_trace`] tests the line. The wrapper's
/// "no room under unit 1" (no collision) is `no_room` at `p1`.
pub fn units_test_collision(grid: &(impl PathGrid + ?Sized), p1: [i32; 2], size1: u32, p2: [i32; 2], size2: u32, m: u16) -> bool {
    if no_room(grid, p1) {
        return false;
    }
    let (s1, s2) = (size1.min(2) as i32, size2.min(2) as i32);
    let (xd, yd) = ((p2[0] - p1[0]).abs(), (p2[1] - p1[1]).abs());
    if xd + yd < s1 + s2 {
        return false;
    }
    let (mut a, mut b) = (p1, p2);
    if s1 != 0 || s2 != 0 {
        if xd >= yd {
            if b[0] <= a[0] {
                a[0] -= s1;
                b[0] += s2;
            } else {
                a[0] += s1;
                b[0] -= s2;
            }
        }
        if yd >= xd {
            if b[1] <= a[1] {
                a[1] -= s1;
                b[1] += s2;
            } else {
                a[1] += s1;
                b[1] -= s2;
            }
        }
    }
    collision_ray_trace(grid, a, b, m)
}

/// SOURCE (classic reference D2MOO 2eef3a65 `UNITS_IsInMeleeRange`, Units.cpp 3074-3107) in full: distance
/// <= 0 is in range at once; else `MeleeRng + 1 >= distance` ([`crate::map_units::in_melee_range`])
/// and no door / missile barrier on the line ([`units_test_collision`] with
/// [`MASK_PLAYER_FLYING`]). `own` / `target` are HD world positions (x, z).
pub fn in_melee_range_on(grid: &(impl PathGrid + ?Sized), kind: &UnitKind, own: [f32; 2], target: [f32; 2], target_size: u32) -> bool {
    let (a, b) = (path::cell_of(own), path::cell_of(target));
    let d = crate::map_units::unit_distance([b[0] - a[0], b[1] - a[1]], kind.size[0], target_size);
    if d <= 0 {
        return true;
    }
    kind.in_melee_range(own, target, target_size) && !units_test_collision(grid, a, kind.size[0], b, target_size, MASK_PLAYER_FLYING)
}

/// Env of the skill level of every skill (HOST POLICY).
pub const SKILL_LEVEL_ENV: &str = "D2R_SKILL_LEVEL";
/// The default skill level (HOST POLICY: cows die after a few hits, chilled cows stand in between).
pub const SKILL_LEVEL_DEFAULT: i32 = 20;

/// The skill level from `D2R_SKILL_LEVEL` (1..60; out of range is clamped, unreadable is the default),
/// with a note for the start line.
pub fn skill_level() -> (i32, String) {
    match std::env::var(SKILL_LEVEL_ENV) {
        Err(_) => (SKILL_LEVEL_DEFAULT, format!("default {SKILL_LEVEL_DEFAULT} (HOST POLICY; {SKILL_LEVEL_ENV}=<1..60>)")),
        Ok(v) => match v.trim().parse::<i32>() {
            Ok(n) if (1..=60).contains(&n) => (n, format!("{SKILL_LEVEL_ENV}={n}")),
            Ok(n) => (n.clamp(1, 60), format!("{SKILL_LEVEL_ENV}={n} clamped to 1..60")),
            Err(_) => (SKILL_LEVEL_DEFAULT, format!("{SKILL_LEVEL_ENV}={v:?} unreadable, default {SKILL_LEVEL_DEFAULT}")),
        },
    }
}

/// Rows of a tab-separated table as column maps (header row first).
fn table_rows(text: &str) -> Vec<HashMap<String, String>> {
    let mut lines = text.lines();
    let Some(head) = lines.next() else { return Vec::new() };
    let head: Vec<&str> = head.split('\t').collect();
    lines.map(|l| head.iter().zip(l.split('\t')).map(|(h, v)| (h.trim().to_string(), v.trim().to_string())).collect()).collect()
}

/// The damage tables from the installed skills.txt, missiles.txt and (optional) difficultylevels.txt at
/// skill level `level`. Rows without a `skill` / `Missile` name are skipped; empty numbers are 0.
pub fn damage_tables(skills: &str, missiles: &str, difficultylevels: Option<&str>, level: i32) -> Result<crate::map_units::DamageTables, String> {
    use crate::map_units::{DamageTables, MissileDamageRow, SkillDamageRow};
    let num = |r: &HashMap<String, String>, c: &str| r.get(c).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
    let lev = |r: &HashMap<String, String>, c: &str| std::array::from_fn::<i32, 5, _>(|i| num(r, &format!("{c}{}", i + 1)));
    let s = table_rows(skills);
    if !s.first().is_some_and(|r| r.contains_key("skill") && r.contains_key("EMin") && r.contains_key("HitShift")) {
        return Err("skills.txt: no skill / EMin / HitShift columns".into());
    }
    let m = table_rows(missiles);
    if !m.first().is_some_and(|r| r.contains_key("Missile") && r.contains_key("Skill")) {
        return Err("missiles.txt: no Missile / Skill columns".into());
    }
    let static_field_min = difficultylevels
        .map(table_rows)
        .and_then(|d| d.into_iter().find(|r| r.get("Name").is_some_and(|n| n == "Normal")))
        .map_or(0, |r| num(&r, "StaticFieldMin"));
    Ok(DamageTables {
        level,
        skills: s
            .iter()
            .filter(|r| r.get("skill").is_some_and(|v| !v.is_empty()))
            .map(|r| SkillDamageRow {
                sorceress: r.get("charclass").is_some_and(|class| class == "sor"),
                mastery_max: crate::map_units::sorceress_mastery::mastery_max(r).unwrap_or(0),
                src_damage: num(r,"SrcDam"),
                skill: r["skill"].clone(),
                etype: r.get("EType").cloned().unwrap_or_default(),
                e_min: num(r, "EMin"),
                e_min_lev: lev(r, "EMinLev"),
                e_max: num(r, "EMax"),
                e_max_lev: lev(r, "EMaxLev"),
                hit_shift: num(r, "HitShift"),
                calc: [r.get("calc1").cloned().unwrap_or_default(), r.get("calc2").cloned().unwrap_or_default()],
                params: std::array::from_fn(|i| num(r, &format!("Param{}", i + 1))),
                e_dmg_sym: r.get("EDmgSymPerCalc").cloned().unwrap_or_default(), // CL1.skill-52 (Enchant Warmth synergy)
                to_hit: [num(r, "ToHit"), num(r, "LevToHit")], // CL1.skill-52 (Enchant toht)
                to_hit_calc: r.get("ToHitCalc").cloned().unwrap_or_default(),
                e_len: num(r, "ELen"),
                e_lev_len: std::array::from_fn(|i| num(r, &format!("ELevLen{}", i + 1))),
            })
            .collect(),
        missiles: m
            .iter()
            .filter(|r| r.get("Missile").is_some_and(|v| !v.is_empty()))
            .map(|r| MissileDamageRow {
                apply_mastery: num(r, "ApplyMastery") != 0,
                missile: r["Missile"].clone(),
                skill: r.get("Skill").cloned().unwrap_or_default(),
                damage_rate: num(r, "DamageRate"),
                etype: r.get("EType").cloned().unwrap_or_default(),
                e_min: num(r, "EMin"),
                e_min_lev: lev(r, "MinELev"),
                e_max: num(r, "EMax"),
                e_max_lev: lev(r, "MaxELev"),
                hit_shift: num(r, "HitShift"),
                get_hit: num(r, "GetHit") != 0,
                soft_hit: num(r, "SoftHit") != 0,
                hit_flags: num(r, "HitFlags"),
                src_damage: num(r, "SrcDamage"),
                missile_skill: num(r, "MissileSkill") != 0,
                e_len: num(r, "ELen"),
                e_lev_len: std::array::from_fn(|i| num(r, &format!("ELevLen{}", i + 1))),
            })
            .collect(),
        static_field_min,
    })
}

/// The Normal resist columns of the kind's monstats row ([`crate::map_units::RESIST_COLUMNS`])
/// and its `DamageRegen`; notes when the row is missing.
pub fn apply_resist_tables(k: &mut UnitKind, monstats: &str) -> Vec<String> {
    let Some(r) = table_rows(monstats).into_iter().find(|r| r.get("Id").is_some_and(|v| v.eq_ignore_ascii_case(&k.monstats))) else {
        return vec![format!("resist: monstats row {} not found, kept {:?}", k.monstats, k.resist)];
    };
    k.resist = crate::map_units::RESIST_COLUMNS.map(|c| r.get(c).and_then(|v| v.parse().ok()).unwrap_or(0));
    // Monstats DamageRegen (empty = 0).
    k.damage_regen = r.get("DamageRegen").and_then(|v| v.parse().ok()).unwrap_or(0);
    // Monstats aidel (Normal; the thaw delay).
    if let Some(d) = r.get("aidel").and_then(|v| v.parse().ok()) {
        k.ai_delay = d;
    }
    // Monstats boss (empty = not a boss).
    k.boss = r.get("boss").is_some_and(|v| v.trim() == "1");
    Vec::new()
}

/// Env switch of the get-hit threshold (`0` = every surviving hit plays get-hit).
pub const GETHIT_THRESHOLD_ENV: &str = "D2R_MONSTER_GETHIT_THRESHOLD";
/// Env switch of monster life regeneration (`0` = off).
pub const REGEN_ENV: &str = "D2R_MONSTER_REGEN";
/// (threshold on, regen on) from the env switches (ON unless `0`).
pub fn hit_switches() -> (bool, bool) {
    let on = |k: &str| std::env::var(k).map_or(true, |v| v.trim() != "0");
    (on(GETHIT_THRESHOLD_ENV), on(REGEN_ENV))
}

/// Env switch of the chill slow (`0` = off).
pub const CHILL_SLOW_ENV: &str = "D2R_MONSTER_CHILL_SLOW";
pub fn chill_slow_on() -> bool {
    !std::env::var(CHILL_SLOW_ENV).is_ok_and(|v| v.trim() == "0")
}

/// SOURCE (classic reference D2MOO 2eef3a65 `SUNITDMG_ApplyColdState`, D2Game SUnitDmg.cpp 1568-1640): the cold
/// state list adds the monster's coldeffect to `STAT_ATTACKRATE` and `STAT_OTHER_ANIMRATE` (both 100 at spawn,
/// Monster.cpp 221-223); D2Common Units.cpp `UNITS_UpdateAttackAnimRateAndVelocity` /
/// `UNITS_UpdateOtherAnimRateAndVelocity` clamp the rate to 15..175 %. So the attack and neutral clips run at
/// (100 + coldeffect) % (Hell Bovine Normal: -50 -> 0.5).
pub fn chill_rate(cold_effect: i32) -> f32 {
    (100 + cold_effect).clamp(15, 175) as f32 / 100.0
}

/// A chilled monster walks at max(25, 75 + coldeffect) / 75 of its speed, and its walk clip runs at the same ratio.
/// Hell Bovine Normal -50: 25 / 75 = 1/3; Nightmare -40: 35 / 75; Hell -33: 42 / 75.
pub fn chill_walk_rate(cold_effect: i32) -> f32 {
    (75 + cold_effect).max(25) as f32 / 75.0
}

/// The clip rate of a chilled unit in `mode` (SOURCE `UNITS_UpdateAnimRateAndVelocity` dispatch, classic
/// monster mode table): walk -> [`chill_walk_rate`]; attack and neutral -> [`chill_rate`]; get-hit (own rate,
/// faster hit recovery only) and death / dead (anim speed allowed as is) -> 1.
pub fn chill_clip_rate(cold_effect: i32, mode: UnitMode) -> f32 {
    match mode {
        // SOURCE: classic D2MOO dispatches walk and run to one function (UNITS_UpdateRunWalkAnimRateAndVelocity).
        // resurrect: S1 (classic monster mode table `gaMonModesAnimModulators` row 8 sets bCanUseVelocityModifier,
        // so `UNITS_UpdateAnimRateAndVelocity` takes the run / walk branch). fallens21160: S2 is row 9, the same flags
        // as row 8 in the classic table (the Fallen is a classic monster).
        UnitMode::Walk | UnitMode::Run | UnitMode::Skill1 | UnitMode::Skill2 => chill_walk_rate(cold_effect),
        UnitMode::Attack1 | UnitMode::Attack2 | UnitMode::Neutral => chill_rate(cold_effect),
        // SC with the attack modes (HYPOTHESIS: the classic dispatch row of SC is not read yet).
        UnitMode::Cast | UnitMode::Skill3 => chill_rate(cold_effect),
        // The Act II
        // hireling Jab is a classic monster SQ. D2MOO 2eef3a65 `UNITS_UpdateAnimRateAndVelocity` (Units.cpp 1773-1826)
        // gives monmode row 14 of `gaMonModesAnimModulators` (flags {1,0,1,0,0}) the attack-rate path when the used
        // skill carries skills.txt `UseAttackRate`; installed Jab (10) has UseAttackRate 1. So it runs at the chilled
        // attack rate like Attack1.
        UnitMode::HirelingJab => chill_rate(cold_effect),
        // KB keeps its base anim speed and path velocity 4096 (SOURCE `UNITS_UpdateKnockbackAnimRateAndVelocity`).
        UnitMode::GetHit | UnitMode::Block | UnitMode::Death | UnitMode::Dead | UnitMode::Knockback => 1.0,
    }
}

/// Env switch of the freeze state (`0` = off).
pub const FREEZE_ENV: &str = "D2R_MONSTER_FREEZE";
pub fn freeze_on() -> bool {
    !std::env::var(FREEZE_ENV).is_ok_and(|v| v.trim() == "0")
}

/// Env switch of the stun state (`0` = off).
pub const STUN_ENV: &str = "D2R_MONSTER_STUN";
pub fn stun_on() -> bool {
    !std::env::var(STUN_ENV).is_ok_and(|v| v.trim() == "0")
}

/// Env switch of the poison state (`0` = off: a poison hit deals only its own one frame of rate).
pub const POISON_ENV: &str = "D2R_MONSTER_POISON";
pub fn poison_on() -> bool {
    !std::env::var(POISON_ENV).is_ok_and(|v| v.trim() == "0")
}

/// The freeze hits since `cursor` from collide's ring (`freeze_events_since`) as (unit, frames).
#[cfg(feature = "map-particles")]
pub fn freeze_hits(cursor: &mut u64) -> Vec<(UnitId, i32)> {
    use d2r_game::missile_unit_hit::ColdOutcome;
    crate::map_particles::hitend::freeze_events_since(cursor)
        .into_iter()
        .filter_map(|e| match e.outcome {
            ColdOutcome::Freeze { frames } => Some((e.unit as UnitId, frames)),
            _ => None,
        })
        .collect()
}
/// Without the particle lanes nothing freezes.
#[cfg(not(feature = "map-particles"))]
pub fn freeze_hits(_cursor: &mut u64) -> Vec<(UnitId, i32)> {
    Vec::new()
}

/// The expire frame (registry frame clock, [`UnitRegistry::frame`]) while
/// unit `id` is frozen, `u64::MAX` when it died frozen (the state stays on the dying unit and the corpse), None when
/// not frozen. Locks the unit registry: inside `with_units` use [`UnitRegistry::frozen_until`].
pub fn frozen_now(id: UnitId) -> Option<u64> {
    with_units(|r| r.frozen_until(id))
}

/// The expire frame (registry frame clock) while
/// unit `id` is stunned, None otherwise. Locks the unit registry: inside `with_units` use
/// [`UnitRegistry::stunned_until`].
pub fn stunned_now(id: UnitId) -> Option<u64> {
    with_units(|r| r.stunned_until(id))
}

/// Entry for a hit that carries a stun length (`D2DamageStrc::dwStunLen`, 25 Hz frames). Call it before the
/// hit's `damage` (the source applies the stun before the get-hit test). No viewer skill sets a stun length today.
/// Locks the unit registry: inside `with_units` use [`UnitRegistry::stun`].
pub fn stun_unit(id: UnitId, len: i32) -> bool {
    with_units(|r| r.stun(id, len))
}

/// The expire frame (registry frame
/// clock) while unit `id` is poisoned, None otherwise. The state goes at death (no monstaydeath). Locks the unit
/// registry: inside `with_units` use [`UnitRegistry::poisoned_until`] (or `poison_of` for the rate).
pub fn poisoned_now(id: UnitId) -> Option<u64> {
    with_units(|r| r.poisoned_until(id))
}

/// Entry for a hit that carries poison (`D2DamageStrc::dwPoisDamage` after resist, 1/256 hp per 25 Hz
/// frame, and `dwPoisLen`, frames), outside the table route of `damage` (a skills.txt / missiles.txt row with
/// `EType` `pois` goes through that route by itself). Call it after the hit's `damage`; the hit's own damage
/// total holds one frame of the rate (SOURCE `SUNITDMG_CalculateTotalDamage`). No viewer skill sets poison today.
/// Locks the unit registry: inside `with_units` use [`UnitRegistry::poison`].
pub fn poison_unit(id: UnitId, rate256: i32, len: i32, skill: &str) -> bool {
    with_units(|r| r.poison(id, rate256, len, skill))
}

/// The coldeffect of unit `id` while collide's chill holds on it (None: not chilled).
#[cfg(feature = "map-particles")]
pub fn chill_now(id: UnitId) -> Option<i32> {
    let now = crate::map_particles::hitend::chill_frame();
    crate::map_particles::hitend::chill_of(id).filter(|c| c.1 >= now).map(|c| c.0)
}
/// Without the particle lanes nothing chills.
#[cfg(not(feature = "map-particles"))]
pub fn chill_now(_id: UnitId) -> Option<i32> {
    None
}

/// Env switch for the old one-hit units (hp 1, AUTHORED).
pub const MONSTER_ONE_HIT_ENV: &str = "D2R_MONSTER_ONE_HIT";

/// True when `D2R_MONSTER_ONE_HIT=1`: units keep [`crate::map_units::MONSTER_HP`].
pub fn one_hit() -> bool {
    std::env::var(MONSTER_ONE_HIT_ENV).is_ok_and(|v| v.trim() == "1")
}

/// The inputs and result of the classic hit point rule for one kind.
#[derive(Clone, Debug, PartialEq)]
pub struct MonsterHp {
    /// 0 Normal, 1 Nightmare, 2 Hell.
    pub difficulty: usize,
    /// The monster level (monlvl row index).
    pub level: i32,
    /// The monlvl column read (`HP`, `HP(N)`, .., `L-HP(H)`) and its value (percent).
    pub monlvl_column: String,
    pub monlvl_pct: i32,
    /// monstats `NoRatio`: the table hp is used without the monlvl ratio.
    pub no_ratio: bool,
    /// monstats MinHP / MaxHP of the difficulty.
    pub table_hp: [i32; 2],
    /// The hp range a unit rolls in ([`crate::map_units::roll_hp`]).
    pub range: [i32; 2],
}

impl MonsterHp {
    /// The rule line for the kind's `hp_note`.
    pub fn note(&self) -> String {
        format!(
            "SOURCE classic DATATBLS_CalculateMonsterStatsByLevel + MONSTER_InitializeStatsAndSkills: difficulty {} level {} monlvl {} {} %{} x monstats MinHP/MaxHP {:?} = {:?}, rolled per unit on its seed after the components; HOST POLICY: Normal difficulty, non-ladder monlvl columns, one player (hp bonus 0), whole points; off: {}=1",
            self.difficulty, self.level, self.monlvl_column, self.monlvl_pct, if self.no_ratio { " (NoRatio: not applied)" } else { "" }, self.table_hp, self.range, MONSTER_ONE_HIT_ENV
        )
    }
}

/// One tab-separated table row by its first column (ignoring case): (header, cell) pairs.
fn table_row(text: &str, id: &str) -> Option<Vec<(String, String)>> {
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next()?.split('\t').collect();
    let row = lines.map(|l| l.split('\t').collect::<Vec<_>>()).find(|c| c.first().is_some_and(|v| v.trim().eq_ignore_ascii_case(id)))?;
    Some(head.iter().zip(row).map(|(h, v)| (h.trim().to_string(), v.trim().to_string())).collect())
}

/// SOURCE (classic reference D2MOO 2eef3a65: D2Game Monster.cpp 198-229 `MONSTER_InitializeStatsAndSkills`,
/// D2Common MonsterTbls.cpp 566-607 `DATATBLS_CalculateMonsterStatsByLevel`, 2487-2524 the monlvl columns):
/// * level = monstats `Level` / `Level(N)` / `Level(H)` of the difficulty; in an expansion game on Nightmare
///   and Hell (not `NoRatio`, not `boss`) the area level instead (`DATATBLS_GetMonsterLevelInArea`, given
///   as `area_level`; an error when missing);
/// * the level is clamped to the last monlvl record (records in row order);
/// * `NoRatio`: MinHP / MaxHP of the difficulty as they are; else each x monlvl `HP` of the difficulty
///   (`L-` columns with `ladder`) / 100 ([`crate::map_units::apply_ratio`]).
/// Empty cells read as 0 (the compiled table). D2R is an expansion game (HOST POLICY).
pub fn monster_hp(monstats: &str, monlvl: &str, id: &str, difficulty: usize, ladder: bool, area_level: Option<i32>) -> Result<MonsterHp, String> {
    let d = difficulty.min(2);
    let row = table_row(monstats, id).ok_or_else(|| format!("monstats.txt has no row {id}"))?;
    let cell = |c: &str| row.iter().find(|(h, _)| h.eq_ignore_ascii_case(c)).map(|(_, v)| v.as_str());
    let num = |c: &str| -> Result<i32, String> {
        match cell(c) {
            None => Err(format!("monstats.txt has no column {c}")),
            Some("") => Ok(0),
            Some(v) => v.parse::<i32>().map_err(|e| format!("monstats {id} {c} = {v:?}: {e}")),
        }
    };
    let flag = |c: &str| cell(c).is_some_and(|v| !v.is_empty() && v != "0");
    let sfx = ["", "(N)", "(H)"][d];
    let (no_ratio, boss) = (flag("NoRatio"), flag("boss"));
    let mut level = num(&format!("Level{sfx}"))?;
    if d > 0 && !no_ratio && !boss {
        level = area_level.ok_or_else(|| format!("difficulty {d}: the area level is needed (DATATBLS_GetMonsterLevelInArea) and none was given"))?;
    }
    let table_hp = [num(&format!("MinHP{sfx}"))?, num(&format!("MaxHP{sfx}"))?];
    let mut lines = monlvl.lines();
    let head: Vec<&str> = lines.next().ok_or("monlvl.txt is empty")?.split('\t').map(str::trim).collect();
    let records: Vec<Vec<&str>> = lines.filter(|l| !l.trim().is_empty()).map(|l| l.split('\t').map(str::trim).collect()).collect();
    if records.is_empty() {
        return Err("monlvl.txt has no records".into());
    }
    level = level.min(records.len() as i32 - 1);
    if level < 0 {
        return Err(format!("level {level} below the first monlvl record"));
    }
    let column = format!("{}HP{}", if ladder { "L-" } else { "" }, sfx);
    let ci = head.iter().position(|h| h.eq_ignore_ascii_case(&column)).ok_or_else(|| format!("monlvl.txt has no column {column}"))?;
    let pct = match records[level as usize].get(ci).copied().unwrap_or("") {
        "" => 0,
        v => v.parse::<i32>().map_err(|e| format!("monlvl level {level} {column} = {v:?}: {e}"))?,
    };
    let range = if no_ratio { table_hp } else { table_hp.map(|v| crate::map_units::apply_ratio(pct, v, 100)) };
    Ok(MonsterHp { difficulty: d, level, monlvl_column: column, monlvl_pct: pct, no_ratio, table_hp, range })
}

/// players: the inputs and result of the classic experience rule for one kind.
#[derive(Clone, Debug, PartialEq)]
pub struct MonsterExp {
    pub level: i32,
    /// The monlvl column read (`XP`, `XP(N)`, .., `L-XP(H)`) and its value (percent).
    pub column: String,
    pub pct: i32,
    pub no_ratio: bool,
    /// monstats `Exp` / `Exp(N)` / `Exp(H)`.
    pub table: i32,
    /// The experience of one unit before the player count bonus.
    pub exp: i32,
}

/// players SOURCE (D2MOO `DATATBLS_CalculateMonsterStatsByLevel` flag 4, D2Common MonsterTbls.cpp 622-632): exp =
/// monstats `Exp` of the difficulty x monlvl `XP` of the difficulty (`L-` columns with `ladder`) / 100 at the level of
/// [`monster_hp`]; `NoRatio`: the table value.
pub fn monster_exp(monstats: &str, monlvl: &str, id: &str, difficulty: usize, ladder: bool, area_level: Option<i32>) -> Result<MonsterExp, String> {
    let h = monster_hp(monstats, monlvl, id, difficulty, ladder, area_level)?;
    let d = h.difficulty;
    let row = table_row(monstats, id).ok_or_else(|| format!("monstats.txt has no row {id}"))?;
    let sfx = ["", "(N)", "(H)"][d];
    let col = format!("Exp{sfx}");
    let table = match row.iter().find(|(c, _)| c.eq_ignore_ascii_case(&col)).map(|(_, v)| v.as_str()) {
        None => return Err(format!("monstats.txt has no column {col}")),
        Some("") => 0,
        Some(v) => v.parse::<i32>().map_err(|e| format!("monstats {id} {col} = {v:?}: {e}"))?,
    };
    let column = format!("{}XP{}", if ladder { "L-" } else { "" }, sfx);
    let mut lines = monlvl.lines();
    let head: Vec<&str> = lines.next().ok_or("monlvl.txt is empty")?.split('\t').map(str::trim).collect();
    let ci = head.iter().position(|c| c.eq_ignore_ascii_case(&column)).ok_or_else(|| format!("monlvl.txt has no column {column}"))?;
    let rec: Vec<&str> = lines.filter(|l| !l.trim().is_empty()).nth(h.level as usize).ok_or("monlvl record")?.split('\t').map(str::trim).collect();
    let pct = match rec.get(ci).copied().unwrap_or("") {
        "" => 0,
        v => v.parse::<i32>().map_err(|e| format!("monlvl level {} {column} = {v:?}: {e}", h.level))?,
    };
    let exp = if h.no_ratio { table } else { crate::map_units::apply_ratio(pct, table, 100) };
    Ok(MonsterExp { level: h.level, column, pct, no_ratio: h.no_ratio, table, exp })
}

/// Set the kind's hp range from [`monster_hp`] (Normal, non-ladder: HOST POLICY), unless the
/// one-hit switch is set; players: the kind's experience from [`monster_exp`] (same columns). Returns the
/// start-line notes.
pub fn apply_hp_tables(k: &mut UnitKind, monstats: &str, monlvl: &str) -> Vec<String> {
    let exp_note = match monster_exp(monstats, monlvl, &k.monstats, 0, false, None) {
        Ok(e) => {
            k.exp_base = e.exp;
            None
        }
        Err(e) => Some(format!("experience tables unreadable ({e}); experience {}", k.exp_base)),
    };
    let mut notes = apply_hp_only(k, monstats, monlvl);
    notes.extend(exp_note);
    notes
}

fn apply_hp_only(k: &mut UnitKind, monstats: &str, monlvl: &str) -> Vec<String> {
    if one_hit() {
        k.hp_range = [crate::map_units::MONSTER_HP; 2];
        k.hp_note = format!("AUTHORED one hit by {MONSTER_ONE_HIT_ENV}=1");
        return vec![k.hp_note.clone()];
    }
    match monster_hp(monstats, monlvl, &k.monstats, 0, false, None) {
        Ok(h) => {
            k.hp_range = h.range;
            k.hp_note = h.note();
            vec![]
        }
        Err(e) => {
            k.hp_note = format!("hp tables unreadable ({e}); kept {:?} ({})", k.hp_range, k.hp_note);
            vec![k.hp_note.clone()]
        }
    }
}

/// Read a kind's numbers from the installed tables (tab-separated `monstats.txt` and
/// `monstats2.txt`); missing columns keep the `base` values.
pub fn kind_from_tables(base: UnitKind, monstats: &str, monstats2: &str) -> (UnitKind, Vec<String>) {
    let mut k = base;
    let mut notes = Vec::new();
    let row = |text: &str, id: &str| -> Option<HashMap<String, String>> {
        let mut lines = text.lines();
        let head: Vec<&str> = lines.next()?.split('\t').collect();
        lines.map(|l| l.split('\t').collect::<Vec<_>>()).find(|c| c.first().is_some_and(|v| v.eq_ignore_ascii_case(id))).map(|c| head.iter().zip(c).map(|(h, v)| (h.to_string(), v.trim().to_string())).collect())
    };
    let id = k.monstats.clone();
    // kinds: the monstats2 row is monstats `MonStatsEx` (equal to Id for the registered kinds).
    let mut id2 = id.clone();
    match row(monstats, &id) {
        Some(r) => {
            for (col, slot) in [("Velocity", &mut k.velocity), ("Run", &mut k.run)] {
                match r.get(col).and_then(|v| v.parse::<f32>().ok()) {
                    Some(v) => *slot = v,
                    None => notes.push(format!("monstats {id} {col} unreadable, kept {slot}")),
                }
            }
            // kinds: the spawn and AnimData columns (a table without a column keeps the kind's value).
            let s = |c: &str| r.get(c).map(|v| v.trim().to_string());
            let n = |c: &str| r.get(c).and_then(|v| v.trim().parse::<i64>().ok());
            k.corpse.switch_ai = n("switchai") == Some(1) && n("boss") != Some(1);
            k.corpse.hostile = n("Align").unwrap_or(0) == 0 && n("npc") != Some(1) && n("killable") == Some(1);
            if let Some(v) = s("MonStatsEx").filter(|v| !v.is_empty()) {
                id2 = v;
            }
            if let Some(v) = s("Code").filter(|v| !v.is_empty()) {
                k.code = v;
            }
            if let Some(v) = s("BaseId").filter(|v| !v.is_empty()) {
                k.base_id = v;
            }
            if r.contains_key("TransLvl") {
                k.trans_lvl = n("TransLvl").unwrap_or(0) as i32;
            }
            if r.contains_key("Rarity") {
                k.rarity = n("Rarity").unwrap_or(0) as i32;
            }
            if r.contains_key("MinGrp") {
                k.group = [n("MinGrp").unwrap_or(0).max(0) as u32, n("MaxGrp").unwrap_or(0).max(0) as u32];
            }
            if r.contains_key("PartyMin") {
                k.party = [n("PartyMin").unwrap_or(0).max(0) as u32, n("PartyMax").unwrap_or(0).max(0) as u32];
            }
            if r.contains_key("minion1") {
                k.minions = ["minion1", "minion2"].iter().map_while(|c| s(c).filter(|v| !v.is_empty())).collect();
            }
            if r.contains_key("MissA1") {
                k.missiles = [s("MissA1").unwrap_or_default(), s("MissA2").unwrap_or_default()];
            }
            // players: monstats Align (an empty cell is 0, evil).
            if r.contains_key("Align") {
                k.align = n("Align").unwrap_or(0) as i32;
            }
            if r.contains_key("rangedtype") {
                k.ranged = n("rangedtype").unwrap_or(0) != 0;
            }
        }
        None => notes.push(format!("monstats.txt has no row {id}; source values of the wiki kept")),
    }
    match row(monstats2, &id2) {
        Some(r) => {
            let u = |c: &str| r.get(c).and_then(|v| v.parse::<u32>().ok());
            k.corpse.selectable = u("corpseSel") == Some(1);
            k.corpse.switch_ai &= u("mWL") == Some(1);
            k.corpse.soft = u("soft") == Some(1);
            k.corpse.revive = u("revive") == Some(1) && u("mWL") == Some(1);
            k.corpse.hostile &= u("isAtt") == Some(1);
            k.block_mode = u("mBL") == Some(1) && !matches!(id.as_str(), "diablo" | "diabloclone" | "uberdiablo");
            // fallens21160: the S2 mode flag (installed fallen1 / fallen2 mS2 1).
            k.skill2_mode = u("mS2") == Some(1);
            match (u("SizeX"), u("SizeY")) {
                (Some(x), Some(y)) => {
                    k.size = [x, y];
                    k.radius_hd = UnitKind::radius_from_size(k.size);
                }
                _ => notes.push(format!("monstats2 {id} SizeX/SizeY unreadable, kept {:?}", k.size)),
            }
            match u("MeleeRng") {
                Some(m) => k.melee_rng = m,
                None => notes.push(format!("monstats2 {id} MeleeRng unreadable, kept {}", k.melee_rng)),
            }
            // MGH (the kind has a get-hit mode); a table without the column keeps the kind's value.
            if let Some(g) = u("mGH") {
                k.get_hit_mode = g != 0;
            }
            // resurrect: ResurrectMode (SOURCE `MONSTERSPAWN_GetResurrectMode`; a mode token, unset = NU).
            if let Some(v) = r.get("ResurrectMode") {
                k.resurrect_mode = Some(match v.trim() {
                    "S1" => UnitMode::Skill1,
                    "" | "NU" => UnitMode::Neutral,
                    other => {
                        notes.push(format!("monstats2 {id} ResurrectMode {other} not a ported mode: neutral (UNRESOLVED)"));
                        UnitMode::Neutral
                    }
                });
            }
            // kinds: BaseW (the AnimData weapon class).
            if let Some(w) = r.get("BaseW").filter(|v| !v.is_empty()) {
                k.base_w = w.clone();
            }
            // Component choices (HDv .. S8v); a table without these columns keeps the kind's lists.
            // The installed header spells some slots in mixed case (`Rav`, `Lav`): matched ignoring case.
            let cell = |s: &str| r.iter().find(|(h, _)| h.eq_ignore_ascii_case(&format!("{s}v"))).map(|(_, v)| v.as_str());
            if crate::map_units::COMPONENT_SLOTS.iter().any(|s| cell(s).is_some()) {
                k.components = crate::map_units::COMPONENT_SLOTS.iter().map(|s| cell(s).map_or(vec![], crate::map_units::component_choices)).collect();
            }
        }
        None => notes.push(format!("monstats2.txt has no row {id}; source values of the wiki kept")),
    }
    (k, notes)
}

/// The srvdofunc numbers a cast runs at its action frame (SOURCE skills.txt `srvdofunc`): 85 =
/// `SKILLS_SrvDo085_UnholyBolt_ShamanFire` through path's missile seam (`MonsterAi::skill_frame`, its
/// `MISSILE_SRVDO`). The kinds' skills with these numbers are played (opt-in `skill_played`); other numbers
/// are withheld (printed). 97 = `SKILLS_SrvDo097_Resurrect` in this module (resurrect: the corpse target of the cast).
pub const SRVDO_PORTED: &[i32] = &[85, 97];

/// A skill this module plays (its mode) and path casts: a srvdofunc of [`SRVDO_PORTED`], or
/// one of Andariel's two skills (`crate::andariel::skill_played`: the spray srvdofunc 88 per event frame, the
/// bolt's srvmissile route).
pub fn skill_ported(monstats: &str, s: &MonSkill) -> bool {
    SRVDO_PORTED.contains(&s.srvdofunc) || crate::andariel::skill_played(monstats, &s.skill)
}

/// The monstats chain id of `id` (SOURCE `DATATBLS_GetMonsterChainInfo` reads `nChainId`, the
/// position of the row in its class chain: `BaseId` row = 0, then `NextInClass` steps); None when the chain does not
/// reach `id` within 16 steps.
pub fn chain_id(monstats: &str, id: &str) -> Option<i32> {
    let rows = table_rows(monstats);
    let get = |k: &str| rows.iter().find(|r| r.get("Id").is_some_and(|v| v.eq_ignore_ascii_case(k)));
    let base = get(id)?.get("BaseId").filter(|v| !v.is_empty()).cloned().unwrap_or_else(|| id.to_string());
    let mut cur = base;
    for n in 0..16 {
        if cur.eq_ignore_ascii_case(id) {
            return Some(n);
        }
        cur = get(&cur)?.get("NextInClass").filter(|v| !v.is_empty())?.clone();
    }
    None
}

/// The monstats skill slots of a kind (`Skill1..8`, `Sk<n>mode`, `Sk<n>lvl`) with their skills.txt
/// `*Id` / `srvdofunc` / `srvmissilea`, the missile moved by the chain id (SOURCE `SrvDo085`), and the played mode:
/// a monseq sequence (`seq_shamanresurrect`) whose frames are the whole A1 / A2 clip of the kind's AnimData record
/// (frames 0..n-1 in order) plays that mode with the sequence's event frame as action frame; a plain mode token A1 /
/// A2 plays that mode with the AnimData action frame. Any other mode cell is withheld (UNRESOLVED, named in `note`).
/// Needs the kind's `hit_frames` (AnimData) first.
pub fn kind_skills(kind: &mut UnitKind, monstats: &str, skills: &str, monseq: &str, missiles: &str) -> Vec<String> {
    let mut notes = Vec::new();
    let rows = table_rows(monstats);
    let Some(row) = rows.iter().find(|r| r.get("Id").is_some_and(|v| v.eq_ignore_ascii_case(&kind.monstats))) else {
        return vec![format!("skills: monstats has no row {}", kind.monstats)];
    };
    let skill_rows = table_rows(skills);
    let seq_rows = table_rows(monseq);
    let miss_rows = table_rows(missiles);
    let chain = chain_id(monstats, &kind.monstats).unwrap_or(0);
    let plain = |t: &str| match t.to_ascii_uppercase().as_str() {
        "A1" => Some(UnitMode::Attack1),
        "A2" => Some(UnitMode::Attack2),
        // SC plays the kind's `cast` clip.
        "SC" => Some(UnitMode::Cast),
        _ => None,
    };
    let mut out = Vec::new();
    for n in 1..=8u8 {
        let Some(name) = row.get(&format!("Skill{n}")).filter(|v| !v.is_empty()).cloned() else { continue };
        let mode_cell = row.get(&format!("Sk{n}mode")).cloned().unwrap_or_default();
        let level = row.get(&format!("Sk{n}lvl")).and_then(|v| v.parse().ok()).unwrap_or(0);
        let mut s = MonSkill { slot: n, skill: name.clone(), level, mode_cell: mode_cell.clone(), ..Default::default() };
        match skill_rows.iter().find(|r| r.get("skill").is_some_and(|v| v.eq_ignore_ascii_case(&name))) {
            Some(r) => {
                s.skill_id = r.get("*Id").and_then(|v| v.parse().ok()).unwrap_or(-1);
                s.srvdofunc = r.get("srvdofunc").and_then(|v| v.parse().ok()).unwrap_or(0);
                let base = r.get("srvmissilea").cloned().unwrap_or_default();
                if !base.is_empty() {
                    s.missile = if chain == 0 {
                        base
                    } else {
                        let id = miss_rows.iter().find(|m| m.get("Missile") == Some(&base)).and_then(|m| m.get("*ID")).and_then(|v| v.parse::<i32>().ok());
                        id.and_then(|id| miss_rows.iter().find(|m| m.get("*ID").and_then(|v| v.parse::<i32>().ok()) == Some(id + chain))).and_then(|m| m.get("Missile").cloned()).unwrap_or_default()
                    };
                }
            }
            None => s.note = format!("skills.txt has no row {name}"),
        }
        let frames_of = |m: UnitMode| kind.hit_frames.iter().find(|h| h.0 == m.clip()).map(|h| (h.1, h.2));
        let seq: Vec<&HashMap<String, String>> = seq_rows.iter().filter(|r| r.get("sequence").is_some_and(|v| v.eq_ignore_ascii_case(&mode_cell))).collect();
        if s.note.is_empty() {
            if !seq.is_empty() {
                let modes: Vec<Option<UnitMode>> = seq.iter().map(|r| r.get("mode").and_then(|m| plain(m))).collect();
                let frames: Vec<u32> = seq.iter().map(|r| r.get("frame").and_then(|v| v.parse().ok()).unwrap_or(u32::MAX)).collect();
                let event = seq.iter().position(|r| r.get("event").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0) != 0);
                match (modes[0], modes.iter().all(|m| *m == modes[0])) {
                    (Some(m), true) => match frames_of(m) {
                        Some((_, total)) if frames.iter().enumerate().all(|(i, f)| *f == i as u32) && frames.len() as u32 == total => match event {
                            Some(e) => {
                                s.mode = Some(m);
                                s.action = Some((e as u32, total));
                                // All event frames (SOURCE monseq `event`), in play order.
                                s.events = seq.iter().zip(&frames).filter(|(r, _)| r.get("event").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0) != 0).map(|(_, f)| *f).collect();
                            }
                            None => s.note = format!("sequence {mode_cell} has no event frame (UNRESOLVED)"),
                        },
                        other => s.note = format!("sequence {mode_cell}: frames {frames:?} are not the whole {} clip of AnimData {other:?} (partial sequences UNRESOLVED)", m.clip()),
                    },
                    _ => s.note = format!("sequence {mode_cell}: mode other than one A1 / A2 / SC (UNRESOLVED)"),
                }
            } else if let Some(m) = plain(&mode_cell) {
                match frames_of(m) {
                    Some(a) => {
                        s.mode = Some(m);
                        s.action = Some(a);
                    }
                    None => s.note = format!("mode {mode_cell}: no AnimData action frame"),
                }
            } else {
                s.note = format!("mode {mode_cell:?} not ported (UNRESOLVED)");
            }
        }
        if s.mode.is_some() && !skill_ported(&kind.monstats, &s) {
            s.note = format!("srvdofunc {} not ported: the cast plays, the server function is withheld", s.srvdofunc);
        }
        notes.push(format!(
            "skill {n} {} (*Id {}, srvdofunc {}, missile {:?}, level {}, mode {} -> {:?} action {:?}){}",
            s.skill,
            s.skill_id,
            s.srvdofunc,
            s.missile,
            s.level,
            s.mode_cell,
            s.mode.map(|m| m.clip()),
            s.action,
            if s.note.is_empty() { String::new() } else { format!(": {}", s.note) }
        ));
        out.push(s);
    }
    kind.skills = out;
    notes
}

/// One frame's inputs from the viewer.
pub struct Frame<'a> {
    /// Character feet (y = floor).
    pub player: [f32; 3],
    /// The character walked this frame (on foot, moving). Never true in free fly.
    pub walking: bool,
    pub dt: f32,
    /// Terrain floor at (x, z).
    pub floor: &'a dyn Fn(f32, f32) -> Option<f32>,
    /// True when a monster standing at these feet is fully outside the ORIGINAL gameplay framing
    /// centred on the character (the viewer builds it from [`bound_hidden`]).
    pub hidden: &'a dyn Fn([f32; 3]) -> bool,
}

/// The monster simulation (one per viewer).
pub struct MonsterSim {
    pub rules: SpawnRules,
    kind: usize,
    chasers: HashMap<UnitId, Chaser>,
    #[cfg(feature = "map-viewer")]
    pet_swings: HashMap<UnitId, (crate::map_cows::companions::incoming::Candidate, bool)>,
    #[cfg(feature = "map-viewer")]
    pet_attack_seeds: HashMap<UnitId, crate::map_units::D2Seed>,
    rng: u64,
    spawn_acc: f32,
    /// No-spawn rectangles (HD `[x0, z0, x1, z1]`): towns (the game has no monsters in them).
    pub no_spawn: Vec<[f32; 4]>,
    /// Target unit size for the melee range (a player: `COLLISION_UNIT_SIZE_SMALL` = 2).
    pub target_size: u32,
    occupancy: Occupancy,
    /// path seam: each kind's own classic AI ([`crate::map_monster_ai`]); None = the cow
    /// chase for every kind (`D2R_MONSTER_AI=0`). Kinds whose AI is not ported keep the cow chase.
    pub ai: Option<crate::map_monster_ai::MonsterAi>,
    /// Per `monstats/skill`: [action frames reached, server functions run, withheld].
    pub casts: std::collections::BTreeMap<String, [u64; 3]>,
    /// resurrect: corpses raised by srvdofunc 97.
    pub resurrected: u64,
    /// The plan's superunique presets (set by the viewer at play start) and their tables.
    pub bosses: Vec<PresetBoss>,
    pub boss_tables: Option<BossTables>,
    pub bosses_spawned: u64,
    /// Registry event cursor, resident units by spawn level (`levels` index), levels already cleared.
    pub level_cursor: u64,
    pub level_units: std::collections::BTreeMap<UnitId, usize>,
    pub levels_cleared: Vec<String>,
    /// cleared -> music handoff: levels.txt Ids with `Quest` set ([`quest_level_ids`], set by the viewer from
    /// the installed table) and the Ids already handed off ([`MonsterSim::cleared_handoff`], one-shot per run).
    pub cleared_quest_levels: Vec<i32>,
    pub cleared_handed: Vec<i32>,
    /// players: the game's offline player count (option "Offline Difficulty Scaling" / `/players`, 1..8, default 1;
    /// [`crate::map_units::players_from_env`]). Read at each spawn (SOURCE: the bonus is set at the spawn).
    pub players: i32,
    /// The plan's monplace presets with a fixed class (Blood Raven).
    pub places: Vec<PresetPlace>,
    /// boss umods join: units registered in path's unique-mod registry (removed at the unit's removal).
    pub umods_registered: Vec<UnitId>,
    /// boss umods join: the registry setter (path `set_unit_umods`; tests: a per-thread map).
    pub umods_sink: fn(UnitId, crate::map_player_hit::UMods),
    pub spawn_fails: u64,
    pub despawned: u64,
    pub stuck_steps: u64,
    counter: u32,
    /// Map seed (unit component seeds, [`crate::map_units::D2Seed::for_unit`]).
    map_seed: u64,
    /// The coldeffect of a chilled unit ([`chill_now`]; tests swap it).
    pub chill_of: fn(UnitId) -> Option<i32>,
    /// The slow is applied (`D2R_MONSTER_CHILL_SLOW` not `0`).
    pub chill_slow: bool,
    /// Unit frames played chilled.
    pub chilled_frames: u64,
    /// The freeze hits since the cursor ([`freeze_hits`]; tests swap it).
    pub freeze_of: fn(&mut u64) -> Vec<(UnitId, i32)>,
    freeze_cursor: u64,
    /// The freeze state is applied (`D2R_MONSTER_FREEZE` not `0`).
    pub freeze_on: bool,
    /// The stun state is applied (`D2R_MONSTER_STUN` not `0`).
    pub stun_on: bool,
    /// The poison state is applied (`D2R_MONSTER_POISON` not `0`).
    pub poison_on: bool,
    /// kinds: the plan levels' spawn lists (empty = every spawn is `kind`, the earlier single-kind spawn).
    pub levels: Vec<LevelSpawn>,
    /// kinds: `kind` (the Hell Bovine) spawns outside every listed level (false: `D2R_MONSTER_KIND_HELLBOVINE=0`).
    pub fallback_on: bool,
    /// kinds: the spawn seed (rarity picks; HOST POLICY one stream of the map seed).
    spawn_seed: crate::map_units::D2Seed,
    /// kinds: units spawned per kind (first units, group members, party minions) and the followers that found no cell.
    pub spawned_by_kind: std::collections::BTreeMap<String, [u64; 3]>,
    pub followers_unplaced: u64,
    /// The knockback table facts per registry kind index (the viewer sets them from the
    /// installed rows; a kind without an entry gets no knockback), the slides, the request cursor and the off switch
    /// (`D2R_KNOCKBACK=0`).
    pub knock_kinds: std::collections::BTreeMap<usize, crate::map_knockback::KnockKind>,
    pub knock: crate::map_knockback::Knockbacks,
    knock_cursor: u64,
    pub knock_on: bool,
    /// The spawn mode (key C) and the group multiplier (key B; 1 = the source rule).
    pub mode: SpawnMode,
    pub density: u32,
    /// The registry kinds of mode All (registered, enabled ambient kinds; the viewer sets them).
    pub all_kinds: Vec<usize>,
    /// Spawn around the character on the next ticks (after a mode or density change); invis: at most
    /// [`BURST_GROUPS_PER_TICK`] groups per tick until the live limit or `burst_tries` runs out.
    burst: bool,
    burst_tries: usize,
    /// Live units removed by mode / density changes (no death, no orb) and the changes.
    pub mode_removed: u64,
    pub mode_changes: u64,
}

/// The simulation's start draws of map seed `seed`: (placement rng, kinds spawn seed).
fn start_seeds(seed: u64) -> (u64, crate::map_units::D2Seed) {
    ((seed ^ 0x1160_c0de_b0b1_ce55).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1, crate::map_units::D2Seed::for_unit(seed ^ 0x1160_5BA7_0000_0000, 1))
}

impl MonsterSim {
    /// A simulation of kind `kind` (registered in the global registry), seeded from the map seed.
    pub fn new(kind: UnitKind, seed: u64, rules: SpawnRules) -> Self {
        let kind = with_units(|r| r.add_kind(kind));
        Self::with_kind(kind, seed, rules)
    }
    pub(crate) fn with_kind(kind: usize, seed: u64, rules: SpawnRules) -> Self {
        Self {
            rules,
            kind,
            chasers: HashMap::new(),
            #[cfg(feature = "map-viewer")]
            pet_swings: HashMap::new(),
            #[cfg(feature = "map-viewer")]
            pet_attack_seeds: HashMap::new(),
            rng: start_seeds(seed).0,
            spawn_acc: 0.0,
            no_spawn: Vec::new(),
            target_size: crate::map_units::PLAYER_SIZE,
            occupancy: Occupancy::default(),
            ai: None,
            casts: std::collections::BTreeMap::new(),
            resurrected: 0,
            bosses: Vec::new(),
            boss_tables: None,
            bosses_spawned: 0,
            places: Vec::new(),
            level_cursor: 0,
            level_units: std::collections::BTreeMap::new(),
            levels_cleared: Vec::new(),
            cleared_quest_levels: Vec::new(),
            cleared_handed: Vec::new(),
            players: crate::map_units::players_from_env(),
            umods_registered: Vec::new(),
            umods_sink: if cfg!(test) { test_umods_sink } else { crate::map_player_hit::set_unit_umods },
            spawn_fails: 0,
            despawned: 0,
            stuck_steps: 0,
            counter: 0,
            map_seed: seed,
            chill_of: chill_now,
            chill_slow: chill_slow_on(),
            chilled_frames: 0,
            freeze_of: freeze_hits,
            // Start after the freeze hits already in the ring (an earlier map load).
            freeze_cursor: {
                let mut c = 0;
                let _ = freeze_hits(&mut c);
                c
            },
            freeze_on: freeze_on(),
            stun_on: stun_on(),
            poison_on: poison_on(),
            levels: Vec::new(),
            fallback_on: true,
            spawn_seed: start_seeds(seed).1,
            spawned_by_kind: Default::default(),
            followers_unplaced: 0,
            knock_kinds: Default::default(),
            knock: Default::default(),
            // Start after the requests already in the ring (an earlier map load).
            knock_cursor: {
                let mut c = 0;
                let _ = crate::map_knockback::take_knockbacks(&mut c);
                c
            },
            knock_on: crate::map_knockback::knockback_on(),
            mode: SpawnMode::Game,
            density: 1,
            all_kinds: Vec::new(),
            burst: false,
            burst_tries: 0,
            mode_removed: 0,
            mode_changes: 0,
        }
    }
    /// kinds: the registry kind of the single-kind spawn (the Hell Bovine).
    pub fn fallback_kind(&self) -> usize {
        self.kind
    }
    /// Live monsters at most (`max_alive`; above density 1 `max_alive x density` capped at
    /// [`DENSITY_LIVE_CAP`], HOST POLICY).
    pub fn max_live(&self) -> usize {
        live_cap(self.rules.max_alive, self.density)
    }
    /// Switch mode and density. On a mode change the living monsters are removed (no death, no orb;
    /// corpses stay). To limit lag, a density
    /// change keeps the living units that the new live limit still holds and removes only the newest beyond it (HOST
    /// POLICY). The next ticks spawn around the character under the same spawn rules (hidden points, spawnable cells),
    /// [`BURST_GROUPS_PER_TICK`] groups per tick. Returns whether anything changed.
    /// cleared -> music handoff: the levels.txt Ids of this tick's `LevelCleared` events whose level carries a
    /// levels.txt quest ([`Self::cleared_quest_levels`]), each once per run. The viewer passes them to
    /// `d2r_audio::music::level_cleared` (the Den of Evil stinger). The clear itself is cleared's: no live unit
    /// spawned in the level and no waiting preset boss inside it, so the Den's Corpsefire preset holds it until he dies.
    /// Reset (`reset`) and spawn-mode changes keep the handed-off set.
    pub fn cleared_handoff(&mut self, events: &[crate::map_units::UnitEvent]) -> Vec<i32> {
        let mut out = vec![];
        for e in events {
            let crate::map_units::UnitEventKind::LevelCleared { level } = &e.kind else { continue };
            let Some(id) = self.levels.iter().find(|l| l.name == *level).map(|l| l.level_id) else { continue };
            if self.cleared_quest_levels.contains(&id) && !self.cleared_handed.contains(&id) {
                self.cleared_handed.push(id);
                out.push(id);
            }
        }
        out
    }

    pub fn set_spawn(&mut self, r: &mut UnitRegistry, mode: SpawnMode, density: u32) -> bool {
        let density = density.clamp(1, DENSITY_MAX);
        if mode == self.mode && density == self.density {
            return false;
        }
        let live: Vec<UnitId> = r.units().iter().filter(|u| u.live()).map(|u| u.id).collect();
        let keep = if mode == self.mode { live_cap(self.rules.max_alive, density) } else { 0 };
        // Registry order is spawn order: the newest units go first.
        for id in live.iter().skip(keep) {
            r.remove(*id);
            self.mode_removed += 1;
        }
        let kept: std::collections::HashSet<UnitId> = live.iter().take(keep).copied().collect();
        self.chasers.retain(|id, _| kept.contains(id));
        self.occupancy = Occupancy::default();
        self.mode = mode;
        self.density = density;
        self.burst = true;
        self.burst_tries = 2 * self.max_live() + 4;
        self.mode_changes += 1;
        true
    }
    /// The
    /// units leave without death or orb (`all`: dying units and corpses too, else the living ones) and the next ticks
    /// spawn around the character at once, armed as invis's set_spawn arms the burst. Returns how many left.
    fn respawn_units(&mut self, r: &mut UnitRegistry, all: bool) -> usize {
        let gone: Vec<UnitId> = r.units().iter().filter(|u| all || u.live()).map(|u| u.id).collect();
        for &id in &gone {
            r.remove(id);
        }
        self.chasers.clear();
        #[cfg(feature = "map-viewer")]
        { self.pet_swings.clear(); self.pet_attack_seeds.clear(); }
        self.occupancy = Occupancy::default();
        self.burst = true;
        self.burst_tries = 2 * self.max_live() + 4;
        gone.len()
    }
    /// The B / C change route at the current setting,
    /// with every unit removed (living, dying, corpses; no death, no orb), the knockback slides dropped and the spawn
    /// draws back at their start seeds, so the burst places what a fresh simulation of the same seed places around
    /// the same character position. Returns how many units left.
    pub fn reset(&mut self, r: &mut UnitRegistry) -> usize {
        let n = self.respawn_units(r, true);
        (self.rng, self.spawn_seed) = start_seeds(self.map_seed);
        self.spawn_acc = 0.0;
        self.knock = Default::default();
        n
    }
    /// The console / HUD text of the spawn state.
    pub fn spawn_text(&self, live: usize) -> String {
        format!("SPAWN {} (C)  DENSITY x{} (B)  LIVE {live}/{}", self.mode.label(), self.density, self.max_live())
    }
    /// Deterministic xorshift64* in [0, 1).
    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        ((self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32) / (1u64 << 24) as f32
    }

    /// One frame on the global registry.
    pub fn tick(&mut self, grid: &(impl PathGrid + ?Sized), f: &Frame) {
        with_units(|r| self.tick_on(r, grid, f));
    }

    /// One frame on `r` (tests own their registry).
    /// The action frame of unit `id`'s cast: `SkillAction`, then the skill's server function at the
    /// cast's level. A missile srvdofunc (85, SOURCE `SKILLS_SrvDo085_UnholyBolt_ShamanFire` ->
    /// `SKILLS_CreateMissileAtOffset` with no target point: the missile flies at the target unit's position of this
    /// frame, the character) goes to path's `skill_frame` (Seam B launch, drawn at once); `NotMissile` comes back
    /// for this module's dispatch (none ported yet: withheld and counted, Resurrect 97 is plan item 2).
    /// `seq` = the monseq frame of a multi-event cast (the spray), dispatched through
    /// `crate::andariel::seq_frame` at the decision's target (path: SrvSt46's target sub-tile, kept for the
    /// whole sequence).
    fn skill_dispatch(&mut self, r: &mut UnitRegistry, grid: &(impl PathGrid + ?Sized), kind: &UnitKind, id: UnitId, player: [f32; 3], seq: Option<u32>) {
        use crate::map_monster_missile::SkillDo;
        let Some((s, cast)) = r.skill_action(id) else { return };
        let key = format!("{}/{}", kind.monstats, s.skill);
        let first = {
            let st = self.casts.entry(key.clone()).or_default();
            st[0] += 1;
            st[0] == 1
        };
        // resurrect: srvdofunc 97 is this module's (no missile), so it does not need path's seam.
        let done = match (self.ai.as_mut(), seq) {
            _ if s.srvdofunc == 97 => SkillDo::NotMissile { srvdofunc: 97 },
            (Some(ai), Some(f)) => crate::andariel::seq_frame(ai, r, id, &s.skill, cast.level, cast.target, f as i32),
            (Some(ai), None) => ai.skill_frame(r, id, &s.skill, cast.level, player),
            (None, _) => SkillDo::Withheld("no monster AI (D2R_MONSTER_AI=0 or tables unreadable)".into()),
        };
        let (ran, what) = match &done {
            SkillDo::Missile { serial, missile } => (true, format!("missile {missile} launched by Seam B (flight {serial})")),
            SkillDo::NotMissile { srvdofunc: 97 } => match self.resurrect_cast(r, grid, id, &cast) {
                Ok(what) => (true, what),
                Err(why) => (false, format!("Resurrect failed: {why}")),
            },
            SkillDo::NotMissile { srvdofunc } => (false, format!("srvdofunc {srvdofunc} not ported here, withheld (UNRESOLVED until its plan item)")),
            SkillDo::Withheld(why) => (false, format!("WITHHELD by Seam B: {why}")),
        };
        let st = self.casts.entry(key).or_default();
        st[if ran { 1 } else { 2 }] += 1;
        if first {
            println!("906 monster cast {} {} (skill {}, srvdofunc {}, level {}) unit {id} frame {}: {what}", kind.monstats, s.skill, s.skill_id, s.srvdofunc, cast.level, r.frame);
        }
    }

    /// resurrect SOURCE (`SKILLS_SrvDo097_Resurrect`): the cast's target corpse must still be dead and its cell
    /// free for a monster (`COLLISION_CheckAnyCollisionWithPattern` with the unit's pattern and
    /// `COLLIDE_MASK_MONSTER_PATH`; here the path grid and the live-unit occupancy), then
    /// [`UnitRegistry::resurrect`]. Ok = the line for the console.
    fn resurrect_cast(&mut self, r: &mut UnitRegistry, grid: &(impl PathGrid + ?Sized), id: UnitId, cast: &Cast) -> Result<String, String> {
        let Some(t) = cast.target_unit else { return Err("the cast has no corpse target".into()) };
        let Some(u) = r.unit(t) else { return Err(format!("corpse {t} gone")) };
        let size = UnitSize::from_size_x(r.kind(u.kind).size[0] as i32);
        let c = path::cell_of([u.pos[0], u.pos[2]]);
        if !path::walkable(grid, c, size) || path::blocked(&WithUnits { base: grid, units: &self.occupancy, ignore: None }, c, size, path::mask::MONSTER) {
            return Err(format!("corpse {t}: its cell is taken (placement check)"));
        }
        let mode = r.resurrect(id, t).map_err(|e| format!("corpse {t}: {e}"))?;
        self.resurrected += 1;
        Ok(format!("corpse {t} raised, plays {}", mode.token()))
    }

    /// The casts the AI queued this frame (path `take_skill_casts`): each starts its skill's mode
    /// (`UnitRegistry::start_skill`, the slot's index in the kind's `skills`). A cast that cannot start (unit gone,
    /// skill withheld) is counted; path's guard frees its AI.
    fn start_casts(&mut self, r: &mut UnitRegistry) {
        let Some(ai) = self.ai.as_mut() else { return };
        for c in ai.take_skill_casts() {
            let idx = r.unit(c.unit).and_then(|u| r.kinds().get(u.kind)).and_then(|k| k.skills.iter().position(|s| s.slot as usize == c.slot));
            let ok = idx.is_some_and(|i| r.start_skill(c.unit, i, c.level, c.target, c.target_unit));
            if !ok {
                let st = self.casts.entry(format!("{}/{}", c.monstats, c.skill)).or_default();
                st[2] += 1;
                if st[2] == 1 {
                    println!("906 monster cast {} {} (slot {}, {}) unit {}: not started (unit gone or skill withheld, see the kind line)", c.monstats, c.skill, c.slot, c.mode, c.unit);
                }
            }
        }
    }

    pub fn tick_on(&mut self, r: &mut UnitRegistry, grid: &(impl PathGrid + ?Sized), f: &Frame) {
        self.tick_on_with_roster(r, grid, f,
            #[cfg(feature = "map-viewer")]
            &crate::map_cows::companions::ROSTER,
        );
    }

    pub(crate) fn tick_on_with_roster(&mut self, r: &mut UnitRegistry, grid: &(impl PathGrid + ?Sized), f: &Frame,
        #[cfg(feature = "map-viewer")] roster: &std::sync::Mutex<crate::map_cows::companions::Roster>,
    ) {
        if r.corpse_towns != self.no_spawn { r.corpse_towns.clone_from(&self.no_spawn); }
        let dt = f.dt.clamp(0.0, 0.1);
        // The new freeze hits (collide's ring), then the frame clock and the thaws.
        r.freeze_off = !self.freeze_on;
        r.stun_off = !self.stun_on;
        r.poison_off = !self.poison_on;
        for (id, frames) in (self.freeze_of)(&mut self.freeze_cursor) {
            r.freeze(id, frames);
        }
        r.step_frames(dt);
        #[cfg(feature = "map-viewer")]
        crate::classfx::prayer::tick(r, roster, f.player);
        #[cfg(feature = "map-viewer")]
        let sanctuary_knocks = crate::classfx::sanctuary::pulse::tick(r, grid, f.player, self.map_seed,
            |kind| self.knock_on && self.knock_kinds.get(&kind).is_some_and(|k| k.has_kb));
        #[cfg(feature = "map-viewer")]
        crate::classfx::damage_aura::tick(r, grid, f.player, self.map_seed);
        // The scripted test spawn (D2R_ANDARIEL_SPAWN, HOST POLICY; nothing when unset).
        // His scripted test spawn (D2R_DURIEL_SPAWN, HOST POLICY; nothing when unset).
        // players: both made units take the spawn-time rules (hp with the applied count, stat 100, experience).
        // A boss the generated plan places as a preset (places class) is not spawned again.
        let plan_bosses = crate::andariel::PlanBosses::of(self.places.iter().map(|p| p.class.as_str()));
        self.scripted_spawns(r, |r| {
            crate::andariel::spawn_hook(r, grid, f.player, dt, f.floor, plan_bosses);
            crate::duriel::duriel_spawn_hook(r, grid, f.player, dt, f.floor, plan_bosses);
        });
        // The knockback requests (sorclight Telekinesis) start mode KB and the slide;
        // an immune kind (no mKB) keeps the get-hit route of its hit (SOURCE: the flag becomes GETHIT).
        let requests = crate::map_knockback::take_knockbacks(&mut self.knock_cursor);
        let knocks = requests.iter().map(|q| (q.unit, q.from));
        #[cfg(feature = "map-viewer")]
        let knocks = knocks.chain(sanctuary_knocks.into_iter().map(|id| (id, f.player)));
        for (unit, from) in knocks {
            let Some(u) = r.unit(unit).cloned() else { continue };
            let Some(kk) = self.knock_kinds.get(&u.kind).filter(|_| self.knock_on) else { continue };
            let s = self.knock.start(grid, u.id, kk, u.live(), [u.pos[0], u.pos[2]], [from[0], from[2]]);
            println!("906 knock unit {} {}: {s:?}", u.id, u.monstats);
            if let crate::map_knockback::KnockStart::Started { facing, .. } = s {
                r.set_mode(u.id, UnitMode::Knockback);
                if let (Some(fc), Some(m)) = (facing, r.unit_mut(u.id)) {
                    m.facing = fc;
                }
                // path seam: no AI think during KB and the GH after it; the next think follows the GH end.
                if let Some(ai) = self.ai.as_mut() {
                    ai.knocked(r, u.id);
                }
            }
        }
        // Chilled units walk and play their clips slower
        // ([`chill_clip_rate`], [`chill_walk_rate`]); a frozen unit's clip is held ([`UnitRegistry::advance_rated`]).
        let chill_of = self.chill_of;
        let chill: HashMap<UnitId, i32> = if self.chill_slow { r.units().iter().filter(|u| u.live()).filter_map(|u| chill_of(u.id).map(|c| (u.id, c))).collect() } else { HashMap::new() };
        self.chilled_frames += chill.len() as u64;
        let mut rates = HashMap::new();
        for u in r.units().iter().filter(|u| u.live()) {
            let c = r.curse_stats(u.id);
            let cold = chill.get(&u.id).copied().unwrap_or(0);
            let (slow_walk, slow_attack) = u.slow_rates(r.frame);
            let velocity = cold + c.velocity_pct + slow_walk;
            let attack = cold + c.attack_rate_pct + slow_attack;
            if velocity != 0 || attack != 0 {
                rates.insert(u.id, (velocity, attack));
            }
        }
        let clip_rate = |id, mode| rates.get(&id).map_or(1., |&(velocity, attack)| {
            let pct = if matches!(mode, UnitMode::Walk | UnitMode::Run | UnitMode::Skill1 | UnitMode::Skill2) {velocity} else {attack};
            chill_clip_rate(pct, mode)
        });
        r.advance_rated(dt, &|u| clip_rate(u.id, u.mode));
        // Life regeneration (whole 25 Hz frames, capped at max life).
        r.regenerate(dt);
        // kinds: every unit walks, attacks and reaches with its own kind (one copy of the kinds per frame).
        let kinds: Vec<UnitKind> = r.kinds().to_vec();
        let size_of = |k: &UnitKind| UnitSize::from_size_x(k.size[0] as i32);
        let target_size = self.target_size;
        let goal = [f.player[0], f.player[2]];
        #[cfg(feature = "map-viewer")]
        let (mut pet_candidates, pet_attackers, barriers) = {
            self.pet_swings.retain(|id,_| r.unit(*id).is_some_and(|u| u.live() && u.cast.is_none() && matches!(u.mode, UnitMode::Attack1 | UnitMode::Attack2)));
            self.pet_attack_seeds.retain(|id,_| r.unit(*id).is_some_and(|u| u.live()));
            let roster = roster.lock().unwrap_or_else(|e| e.into_inner());
            let mut targets = roster.incoming_candidates();
            targets.retain(|p| !crate::corpse::in_town(r,p.pos));
            (targets, roster.physical_attackers(), roster.barrier_occupancy([0.; 2]))
        };
        #[cfg(feature = "map-viewer")]
        let grid = &WithUnits { base: grid, units: &barriers, ignore: None };
        // AUTHORED separation (path note): other live monsters' footprints block a monster's path.
        self.occupancy.clear();
        for u in r.units().iter().filter(|u| u.live()) {
            self.occupancy.add_unit(path::cell_of([u.pos[0], u.pos[2]]), size_of(&kinds[u.kind]), path::mask::MONSTER);
        }
        let mut budget = FrameBudget::default();
        // A slide stops when its unit left KB (clip end: GH; death; removal).
        // A unit that left KB for GH counts in the report's getHitsAfter.
        self.knock.retain(|id| match r.unit(id).map(|u| u.mode) {
            Some(UnitMode::Knockback) => crate::map_knockback::SlideUnit::InKb,
            Some(UnitMode::GetHit) => crate::map_knockback::SlideUnit::GetHit,
            _ => crate::map_knockback::SlideUnit::Gone,
        });
        let ids: Vec<UnitId> = r.units().iter().filter(|u| u.live()).map(|u| u.id).collect();
        // path seam: the AI reads the hit / removal events of this frame.
        if let Some(ai) = self.ai.as_mut() {
            ai.begin(r);
            ai.step_missiles(r, f.player, dt); // The flying monster missiles
        }
        for id in ids {
            if r.unit(id).is_some_and(|u| u.live() && u.allegiance_changed) {
                if let Some(ai) = self.ai.as_mut() { ai.change_alignment(id); }
                #[cfg(feature = "map-viewer")]
                self.pet_swings.remove(&id);
                let u = r.unit_mut(id).unwrap();
                u.allegiance_changed = false;
                u.cast = None;
                r.set_mode(id, UnitMode::Neutral);
            }
            let Some(u) = r.unit(id).filter(|u| u.live()).cloned() else { continue };
            // A unit the renderer has not drawn yet does not think, move or attack (no sound from it).
            if u.draw_held {
                r.held_ticks += 1;
                continue;
            }
            let kind = &kinds[u.kind];
            let size = size_of(kind);
            let speed = kind.velocity * HD_PER_S_PER_VELOCITY;
            // Nothing moves.
            if r.is_frozen(id) {
                r.freeze_stats.frozen_unit_ticks += 1;
                continue;
            }
            if u.mode == UnitMode::Knockback {
                // The slide at 50 HD/s toward the ray end; no AI think, no cow chase, no facing change during KB.
                if let Some(p) = self.knock.step(id, [u.pos[0], u.pos[2]], dt, false) {
                    let y = (f.floor)(p[0], p[1]).unwrap_or(u.pos[1]);
                    if let Some(m) = r.unit_mut(id) {
                        m.pos = [p[0], y, p[1]];
                    }
                }
                continue;
            }
            if u.mode == UnitMode::Block {
                if let Some(ai) = self.ai.as_mut() { ai.blocked(r, id); }
                continue;
            }
            // The resurrection rise (S1) plays to its end without moving or thinking.
            if u.mode == UnitMode::Skill1 {
                continue;
            }
            let rate = clip_rate(id, u.mode);
            let walk_rate = rates.get(&id).map_or(1., |&(velocity, _)| chill_walk_rate(velocity));
            // After the thaw the next AI decision waits `aidel` frames;
            // a running clip ends on its own and a walking unit keeps walking.
            let waiting = r.ai_waiting(id);
            #[cfg(feature = "map-viewer")]
            let pet_target = {
                use crate::map_cows::companions::incoming;
                if let Some((bound,_)) = self.pet_swings.get(&id) {
                    Some(pet_candidates.iter().find(|p| p.id == bound.id).copied().unwrap_or(*bound))
                } else if !matches!(u.mode, UnitMode::Attack1 | UnitMode::Attack2 | UnitMode::Cast | UnitMode::GetHit)
                    && !pet_candidates.is_empty() && pet_attackers.as_ref().is_some_and(|sources| incoming::supported(&u,kind,sources)) {
                    incoming::nearest(grid,&u,f.player,target_size,&pet_candidates)
                } else { None }
            };
            #[cfg(feature = "map-viewer")]
            let (target, target_size) = pet_target.map_or((f.player,target_size), |p| (p.pos,p.size));
            #[cfg(feature = "map-viewer")]
            let bound_curse = self.ai.as_ref().and_then(|ai| ai.curse_target(id));
            #[cfg(feature = "map-viewer")]
            let (target, target_size) = bound_curse.filter(|_| matches!(u.mode, UnitMode::Attack1|UnitMode::Attack2|UnitMode::Cast))
                .and_then(|h| crate::corpse::resolve_actor(r,h))
                .map_or((target,target_size), |t| (t.pos,t.size[0]));
            #[cfg(not(feature = "map-viewer"))]
            let target = f.player;
            #[cfg(feature = "map-viewer")]
            let goal = [target[0],target[2]];
            let to = [target[0] - u.pos[0], target[2] - u.pos[2]];
            let dist = (to[0] * to[0] + to[1] * to[1]).sqrt();
            let in_range = in_melee_range_on(grid, kind, [u.pos[0], u.pos[2]], goal, target_size);
            // One-shot clips (attack, get-hit) run to their end; the monster keeps facing the target.
            if matches!(u.mode, UnitMode::Attack1 | UnitMode::Attack2 | UnitMode::Cast | UnitMode::GetHit) {
                if dist > 1e-4 {
                    if let Some(m) = r.unit_mut(id) {
                        m.facing = to[1].atan2(to[0]);
                    }
                }
                // The attack clip crossing its hit frame (HYPOTHESIS time, see
                // `UnitKind::hit_seconds`) with the character in reach emits PlayerAttacked.
                // The clip clock was advanced by `dt` above, so the crossing is (t - dt, t].
                if matches!(u.mode, UnitMode::Attack1 | UnitMode::Attack2 | UnitMode::Cast) {
                    // A cast acts at its skill's action frame (monseq event / AnimData), no melee hit.
                    let cast = u.cast.as_ref().and_then(|c| kind.skills.get(c.skill));
                    #[cfg(feature = "map-viewer")]
                    if let Some(h) = bound_curse {
                        // A resurrection intentionally keeps the AI's separately selected corpse.
                        let resurrection = cast.is_some_and(|s| s.srvdofunc == 97);
                        if !resurrection {
                            let active = r.conversion_opponents(&u, h) || (!u.converted() && crate::corpse::resolve_living(r,h).is_some()
                                && (r.attracted_target(id) == Some(h) || r.monster_curse(id).is_some_and(|s| s.kind == crate::map_units::MonsterCurseKind::Confuse)));
                            if !active { continue; }
                            if let Some(s) = cast {
                                if s.events.len() > 1 {
                                    let (n,length) = (s.action.map_or(0,|a| a.1),s.mode.map_or(0.,|m| kind.clip_seconds(m.clip())));
                                    for fr in crate::andariel::events_crossed(&s.events,n,length,u.clip_t-dt*rate,u.clip_t) {
                                        self.skill_dispatch(r,grid,kind,id,target,Some(fr));
                                    }
                                } else if kind.cast_action_seconds(s).is_some_and(|t| u.clip_t-dt*rate<t && u.clip_t>=t) {
                                    self.skill_dispatch(r,grid,kind,id,target,None);
                                }
                            } else if kind.hit_seconds(u.mode.clip()).is_some_and(|t| u.clip_t - dt * rate < t && u.clip_t >= t) {
                                if self.ai.as_mut().is_some_and(|ai| ai.shoot(r,kind,id,u.mode,target)) { continue; }
                                let seed = self.pet_attack_seeds.entry(id).or_insert_with(|| crate::map_units::D2Seed::for_unit(self.map_seed,id));
                                roster.lock().unwrap_or_else(|e| e.into_inner()).hostile_against_hostile(r,&u,h,grid,seed);
                            }
                            continue;
                        }
                    }
                    // A sequence with several event frames (the spray) dispatches once per crossed frame.
                    if let Some(s) = cast.filter(|s| s.events.len() > 1) {
                        let (n, clip_s) = (s.action.map_or(0, |a| a.1), s.mode.map_or(0.0, |m| kind.clip_seconds(m.clip())));
                        for fr in crate::andariel::events_crossed(&s.events, n, clip_s, u.clip_t - dt * rate, u.clip_t) {
                            self.skill_dispatch(r, grid, kind, id, f.player, Some(fr));
                        }
                        continue;
                    }
                    let hit = match cast {
                        Some(s) => kind.cast_action_seconds(s),
                        None => kind.hit_seconds(u.mode.clip()),
                    };
                    if let Some(hit) = hit {
                        if u.clip_t - dt * rate < hit && u.clip_t >= hit {
                            if cast.is_some() {
                                self.skill_dispatch(r, grid, kind, id, f.player, None);
                            } else {
                                #[cfg(feature = "map-viewer")]
                                if let Some((bound, spent)) = self.pet_swings.get_mut(&id) {
                                    if !*spent {
                                        *spent = true;
                                        let seed = self.pet_attack_seeds.entry(id).or_insert_with(|| crate::map_units::D2Seed::for_unit(self.map_seed,id));
                                        let hit = roster.lock().unwrap_or_else(|e| e.into_inner())
                                            .hostile_melee(r,&u,bound.id,u.mode,grid,seed);
                                        if hit == Some(crate::map_units::UnitHitResult::Killed) {
                                            pet_candidates.retain(|p| p.id != bound.id);
                                        }
                                    }
                                    continue;
                                }
                                // A mode with a monstats missile launches it here (no melee hit).
                                let shot = self.ai.as_mut().is_some_and(|ai| ai.shoot(r, kind, id, u.mode, f.player));
                                if !shot && in_range {
                                    r.player_attacked(id, to[1].atan2(to[0]), true, f.player);
                                }
                            }
                        }
                    }
                }
                continue;
            }
            // The AI think of a stunned unit puts it in
            // neutral and thinks again 3 frames later (no step, no facing, no attack). A running clip ends on its own.
            if !waiting && r.is_stunned(id) {
                r.idle_stunned(id);
                continue;
            }
            if waiting && u.mode != UnitMode::Walk {
                continue;
            }
            // Converted actors never take the fallback path toward the player.
            // path seam: a kind with a ported classic AI thinks and moves there (true); the others go on below.
            if let Some(ai) = self.ai.as_mut() {
                let p = u.pos;
                let level_id = self.levels.iter().find(|l| p[0] >= l.rect_hd[0] && p[0] < l.rect_hd[2] && p[2] >= l.rect_hd[1] && p[2] < l.rect_hd[3]).map(|l| l.level_id);
                let af = crate::map_monster_ai::AiFrame { target, target_size, dt, walk_rate, floor: f.floor, level_id };
                if ai.unit_tick(r, grid, &self.occupancy, &kinds, id, &af, &mut budget) {
                    #[cfg(feature = "map-viewer")]
                    if let Some(p) = pet_target.filter(|_| ai.curse_target(id).is_none() && r.unit(id).is_some_and(|now| now.cast.is_none() && matches!(now.mode, UnitMode::Attack1|UnitMode::Attack2))) {
                        self.pet_swings.insert(id,(p,false));
                    }
                    continue;
                }
            }
            if u.converted() { continue; }
            // The kind's attack modes (a missile attack withheld, `UnitKind::attack_modes`); A1 / A2
            // 50/50 when both are melee (the earlier rule, the same RNG use); a kind without one stands.
            let modes = kind.attack_modes();
            if in_range && !waiting && modes.is_empty() {
                r.set_mode(id, UnitMode::Neutral);
                continue;
            }
            if in_range && !waiting {
                let mode = if modes.len() == 2 { if self.rand() < 0.5 { modes[0] } else { modes[1] } } else { modes[0] };
                if let Some(m) = r.unit_mut(id) {
                    if dist > 1e-4 {
                        m.facing = to[1].atan2(to[0]);
                    }
                }
                r.set_mode(id, mode);
                #[cfg(feature = "map-viewer")]
                if let Some(p) = pet_target { self.pet_swings.insert(id,(p,false)); }
                continue;
            }
            let ch = self.chasers.entry(id).or_insert_with(|| {
                let mut c = Chaser::new(size);
                c.arrive_hd = kind.melee_arrive_hd();
                c.move_mask = path::mask::MONSTER_PATH | path::mask::MONSTER;
                c.stagger(id as u32);
                c
            });
            let own = path::cell_of([u.pos[0], u.pos[2]]);
            let with = WithUnits { base: grid, units: &self.occupancy, ignore: Some((own, size)) };
            let s = ch.next_step(&with, [u.pos[0], u.pos[2]], goal, speed * walk_rate, dt, &mut budget);
            if s.stuck {
                self.stuck_steps += 1;
            }
            let y = (f.floor)(s.pos[0], s.pos[1]).unwrap_or(u.pos[1]);
            if let Some(m) = r.unit_mut(id) {
                m.pos = [s.pos[0], y, s.pos[1]];
                m.facing = s.facing;
            }
            r.set_mode(id, if s.moved { UnitMode::Walk } else { UnitMode::Neutral });
        }
        // The casts the AI decided this frame start their skill modes (path `take_skill_casts`).
        self.start_casts(r);
        self.cull(r, f.player);
        // The plan's superunique presets near the character (D2R_MONSTER_BOSSES=0 off at the viewer).
        self.preset_bosses(r, grid, f);
        self.level_clear(r);
        // After a mode / density change, spawn around the character (same spawn rules); invis: over
        // ticks, BURST_GROUPS_PER_TICK groups per tick, so the draw side binds the new units over frames.
        if self.burst {
            let mut groups = BURST_GROUPS_PER_TICK;
            while r.live_count() < self.max_live() && self.burst_tries > 0 && groups > 0 {
                self.burst_tries -= 1;
                groups -= 1;
                if !self.spawn_one(r, grid, f) {
                    self.spawn_fails += 1;
                }
            }
            if r.live_count() >= self.max_live() || self.burst_tries == 0 {
                self.burst = false;
            }
            self.spawn_acc = 0.0;
        }
        if f.walking {
            self.spawn_acc += dt;
        }
        if self.spawn_acc >= self.rules.every_walk_s {
            self.spawn_acc = 0.0;
            // Density = spawned groups per spawn step (1: the earlier single spawn).
            for _ in 0..self.density.max(1) {
                if r.live_count() < self.max_live() {
                    if !self.spawn_one(r, grid, f) {
                        self.spawn_fails += 1;
                    }
                }
            }
        }
    }

    /// Remove far live monsters and the oldest corpses beyond the limit (AUTHORED).
    fn cull(&mut self, r: &mut UnitRegistry, player: [f32; 3]) {
        let far = |p: [f32; 3]| ((p[0] - player[0]).powi(2) + (p[2] - player[2]).powi(2)).sqrt();
        let gone: Vec<UnitId> = r.units().iter().filter(|u| far(u.pos) > self.rules.despawn_hd).map(|u| u.id).collect();
        for id in gone {
            if r.unit(id).is_some_and(|u| u.live()) {
                self.despawned += 1;
            }
            r.remove(id);
        }
        let mut corpses: Vec<(f32, UnitId)> = r.units().iter().filter(|u| u.mode == UnitMode::Dead).map(|u| (u.corpse_age, u.id)).collect();
        if corpses.len() > self.rules.max_corpses {
            let extra = corpses.len() - self.rules.max_corpses;
            corpses.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, id) in corpses.into_iter().take(extra) {
                r.remove(id);
            }
        }
        let live: Vec<UnitId> = r.units().iter().filter(|u| u.live()).map(|u| u.id).collect();
        self.chasers.retain(|id, _| live.contains(id));
    }

    fn spawn_ok(&self, grid: &(impl PathGrid + ?Sized), p: [f32; 2], size: UnitSize) -> bool {
        if self.no_spawn.iter().any(|b| p[0] >= b[0] && p[0] < b[2] && p[1] >= b[1] && p[1] < b[3]) {
            return false;
        }
        let c = path::cell_of(p);
        // The unit pattern and a one-cell ring around it are open (a spawn never touches a wall).
        path::walkable(grid, c, size) && [[1, 1], [-1, 1], [1, -1], [-1, -1]].iter().all(|o| path::walkable(grid, [c[0] + o[0], c[1] + o[1]], size)) && !path::blocked(&WithUnits { base: grid, units: &self.occupancy, ignore: None }, c, size, path::mask::MONSTER)
    }

    /// kinds: the candidates at a spawn point: the listed level under it, else the single kind (when on).
    /// Preset-only kinds stay out of ambient spawns even when a host supplies them in a candidate list.
    fn candidates_at(&self, r: &UnitRegistry, p: [f32; 2]) -> Vec<(usize, i32, bool)> {
        let ready = |k: usize| r.kinds().get(k).is_some_and(ambient_kind_ready);
        let level = self.levels.iter().find(|l| p[0] >= l.rect_hd[0] && p[0] < l.rect_hd[2] && p[1] >= l.rect_hd[1] && p[1] < l.rect_hd[3]);
        match (self.mode, level) {
            // teaser all supported kinds: equal weight, each with its own group and party (HOST POLICY).
            (SpawnMode::All, _) => self.all_kinds.iter().copied().filter(|k| ready(*k)).map(|k| (k, 1, true)).collect(),
            (SpawnMode::Game, Some(l)) => l.candidates.iter().copied().filter(|c| ready(c.0)).collect(),
            // teaser cows only, or outside every level: the fallback kind, singly.
            _ if self.fallback_on && r.kinds().get(self.kind).is_some_and(|k| !preset_only_kind(k)) => {
                vec![(self.kind, 1, false)]
            }
            _ => vec![],
        }
    }

    /// One unit of kind `k` at `p` (components then hp from its own seed, the earlier order); returns its id and seed.
    fn spawn_unit(&mut self, r: &mut UnitRegistry, k: usize, p: [f32; 3], facing: f32) -> (UnitId, crate::map_units::D2Seed) {
        self.spawn_unit_as(r, k, p, facing, UnitClass::Normal)
    }
    /// [`Self::spawn_unit`] with the unit's monster class (boss: superunique boss, its minions).
    fn spawn_unit_as(&mut self, r: &mut UnitRegistry, k: usize, p: [f32; 3], facing: f32, class: UnitClass) -> (UnitId, crate::map_units::D2Seed) {
        let id = r.spawn_class(k, p, facing, class);
        (id, self.spawn_rules(r, id))
    }

    /// The spawn-time rules of a unit the registry just made (every spawn route: walk spawns, superuniques and their
    /// minions, and the scripted test spawns of [`Self::scripted_spawns`]): components, hp roll and players
    /// count on the unit's own seed, occupancy. Returns the seed after the hp roll.
    fn spawn_rules(&mut self, r: &mut UnitRegistry, id: UnitId) -> crate::map_units::D2Seed {
        let Some((k, p)) = r.unit(id).map(|u| (u.kind, u.pos)) else { return crate::map_units::D2Seed::for_unit(self.map_seed, id) };
        // SOURCE rule, HOST seed: the unit's components (right-hand weapon) from its own seed.
        let mut seed = crate::map_units::D2Seed::for_unit(self.map_seed, id);
        let c = crate::map_units::roll_components(&mut seed, &r.kind(k).components);
        // SOURCE rule: the hp roll follows on the same seed. players SOURCE (`MONSTER_GetPlayerCountBonus`):
        // an evil kind takes the game's player count (HP % and experience %, stat 100); others count 1.
        let (players, hp_pct, exp_pct) = crate::map_units::player_count_bonus(self.players, r.kind(k).align);
        let hp = crate::map_units::roll_hp(&mut seed, r.kind(k).hp_range, hp_pct);
        let exp_base = r.kind(k).exp_base;
        if let Some(u) = r.unit_mut(id) {
            u.components = c;
            u.corpse_seed = seed;
            u.hp = hp;
            u.hp_max = hp;
            u.hp256 = hp << 8;
            u.players = players;
            u.exp = exp_base + crate::map_units::apply_ratio(exp_base, exp_pct, 100);
        }
        // The new unit blocks the cells of the followers placed after it.
        self.occupancy.add_unit(path::cell_of([p[0], p[2]]), UnitSize::from_size_x(r.kind(k).size[0] as i32), path::mask::MONSTER);
        self.counter += 1;
        seed
    }

    /// players: units made by the scripted test spawns (andariel / duriel
    /// `spawn_kind_step` -> `UnitRegistry::spawn`, HOST POLICY env spawns) get the same spawn-time rules as every
    /// other spawn ([`Self::spawn_rules`]: hp roll with the applied player count, stat 100, experience, components)
    /// instead of the registry's bare defaults (minimum hp, count 1). Only ids made inside `hooks` are touched: living
    /// units keep their values. Returns those ids.
    pub fn scripted_spawns(&mut self, r: &mut UnitRegistry, hooks: impl FnOnce(&mut UnitRegistry)) -> Vec<UnitId> {
        let first = r.next_id();
        hooks(r);
        let made: Vec<UnitId> = (first..r.next_id()).filter(|id| r.unit(*id).is_some()).collect();
        for id in &made {
            self.spawn_rules(r, *id);
            if let Some(u) = r.unit(*id) {
                println!("906 monster players: scripted spawn unit {id} {} takes the spawn rules: hp {} count {} experience {}", r.kind(u.kind).monstats, u.hp_max, u.players, u.exp);
            }
        }
        made
    }

    /// kinds HOST POLICY: a follower (group member or party minion) on the first free, hidden, spawnable cell of
    /// the rings around the first unit (ring r at r x 2 sub-tiles, r = 1..4, 8 directions each).
    fn place_follower(&self, grid: &(impl PathGrid + ?Sized), f: &Frame, at: [f32; 3], size: UnitSize) -> Option<[f32; 3]> {
        for ring in 1..=4 {
            let d = ring as f32 * 2.0 * HD_PER_SUBTILE;
            for (dx, dz) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.), (1., 1.), (-1., 1.), (-1., -1.), (1., -1.)] {
                let p = [at[0] + dx * d, at[2] + dz * d];
                let y = (f.floor)(p[0], p[1]).unwrap_or(at[1]);
                if (f.hidden)([p[0], y, p[1]]) && self.spawn_ok(grid, p, size) {
                    return Some([p[0], y, p[1]]);
                }
            }
        }
        None
    }

    /// One spawn: random directions; along each, the nearest hidden point, then the first spawnable
    /// cell farther out on the same ray (still hidden). The level under the point chooses the kind (kinds);
    /// a listed kind brings its party and group. Returns false when no direction had one.
    fn spawn_one(&mut self, r: &mut UnitRegistry, grid: &(impl PathGrid + ?Sized), f: &Frame) -> bool {
        for _ in 0..self.rules.tries.max(1) {
            let a = self.rand() * std::f32::consts::TAU;
            let dir = [a.cos(), a.sin()];
            let mut d = self.rules.ray_start_hd;
            let mut outside = false;
            while d <= self.rules.ray_max_hd {
                let p = [f.player[0] + dir[0] * d, f.player[2] + dir[1] * d];
                let y = (f.floor)(p[0], p[1]).unwrap_or(f.player[1]);
                if !outside {
                    outside = (f.hidden)([p[0], y, p[1]]);
                }
                let cands = if outside { self.candidates_at(r, p) } else { vec![] };
                let probe = cands.iter().map(|c| r.kind(c.0).size[0]).max().map(|s| UnitSize::from_size_x(s as i32));
                if let (true, Some(probe)) = (outside && (f.hidden)([p[0], y, p[1]]), probe) {
                    if self.spawn_ok(grid, p, probe) {
                        // SOURCE rarity pick over the candidates (the single kind: no roll).
                        let pick = if cands.len() == 1 { Some(cands[0]) } else { crate::map_units::rarity_pick(&mut self.spawn_seed, &cands.iter().map(|c| (*c, c.1)).collect::<Vec<_>>()) };
                        let Some((k, _, with_followers)) = pick else { return false };
                        // Face the character from the start.
                        let facing = (f.player[2] - p[1]).atan2(f.player[0] - p[0]);
                        let at = [p[0], y, p[1]];
                        let (first, mut seed) = self.spawn_unit(r, k, at, facing);
                        // path seam: the party minions of this first unit (SOURCE `MONSTERSPAWN_SpawnMinionParty` owner links).
                        let mut party_ids: Vec<UnitId> = Vec::new();
                        let name = r.kind(k).monstats.clone();
                        self.spawned_by_kind.entry(name).or_default()[0] += 1;
                        if with_followers {
                            // SOURCE counts on the first unit's seed after its components and hp (the inner roll order of
                            // the original unit init is not traced: HOST order): party first (end of the spawn), then the group.
                            let kind = r.kind(k).clone();
                            let party = crate::map_units::party(&mut seed, &kind);
                            let group = crate::map_units::group_extra(&mut seed, &kind).unwrap_or(0);
                            let followers: Vec<(String, usize)> = party.into_iter().map(|m| (m, 2)).chain((0..group).map(|_| (kind.monstats.clone(), 1))).collect();
                            for (m, slot) in followers {
                                if r.live_count() >= self.max_live() {
                                    self.followers_unplaced += 1;
                                    continue;
                                }
                                let Some(mk) = r.kind_index(&m).filter(|i| {
                                    ambient_kind_ready(r.kind(*i))
                                        && (self.levels.iter().any(|l| l.candidates.iter().any(|c| c.0 == *i))
                                            || (self.mode == SpawnMode::All && self.all_kinds.contains(i)))
                                }) else {
                                    self.followers_unplaced += 1;
                                    continue;
                                };
                                match self.place_follower(grid, f, at, UnitSize::from_size_x(r.kind(mk).size[0] as i32)) {
                                    Some(q) => {
                                        let facing = (f.player[2] - q[2]).atan2(f.player[0] - q[0]);
                                        let (mid, _) = self.spawn_unit(r, mk, q, facing);
                                        if slot == 2 {
                                            party_ids.push(mid);
                                        }
                                        let name = r.kind(mk).monstats.clone();
                                        self.spawned_by_kind.entry(name).or_default()[slot] += 1;
                                    }
                                    None => self.followers_unplaced += 1,
                                }
                            }
                        }
                        if let Some(ai) = self.ai.as_mut() {
                            ai.party_spawned(first, &r.kind(k).monstats, &party_ids);
                        }
                        return true;
                    }
                }
                d += self.rules.ray_step_hd;
            }
        }
        false
    }

    pub fn report(&self) -> serde_json::Value {
        with_units(|r| {
            let k = r.kind(self.kind);
            // kinds: its own object (the json! macro recursion limit).
            let kinds = serde_json::json!({"levelsOn": !self.levels.is_empty(), "spawnMode": self.mode.name(), "density": self.density, "maxLive": self.max_live(), "densityLiveCap": DENSITY_LIVE_CAP, "allKinds": self.all_kinds.iter().map(|k| r.kind(*k).monstats.clone()).collect::<Vec<_>>(), "modeChanges": self.mode_changes, "modeRemoved": self.mode_removed, "modeSwitch": format!("C; {MODE_ENV}=game|cows|all; {DENSITY_ENV}=<n>; B x1/x2/x4/x8"), "levelsSwitch": format!("{LEVELS_ENV}=0"), "kindSwitch": format!("{KIND_ENV_PREFIX}<ID>=0"), "fallbackOn": self.fallback_on,
                    "spawnedByKind": self.spawned_by_kind.iter().map(|(k, v)| (k.clone(), serde_json::json!({"first": v[0], "group": v[1], "party": v[2]}))).collect::<serde_json::Map<_, _>>(), "followersUnplaced": self.followers_unplaced,
                    "levels": self.levels.iter().map(|l| serde_json::json!({"name": l.name, "id": l.level_id, "list": l.list, "numMon": l.num_mon, "region": l.region, "candidates": l.candidates.iter().map(|c| serde_json::json!({"kind": r.kind(c.0).monstats, "rarity": c.1, "followers": c.2, "drawn": !r.kind(c.0).clip_seconds.is_empty()})).collect::<Vec<_>>(), "withheld": l.withheld})).collect::<Vec<_>>(),
                    "kinds": r.kinds().iter().map(|k| serde_json::json!({"monstats": k.monstats, "hdDir": k.hd_dir, "code": k.code, "baseW": k.base_w, "transLvl": k.trans_lvl, "rarity": k.rarity, "group": k.group, "party": k.party, "minions": k.minions, "missiles": k.missiles, "attackModes": k.attack_modes().iter().map(|m| m.clip()).collect::<Vec<_>>(), "hitFrames": k.hit_frames, "velocity": k.velocity, "size": k.size, "meleeRng": k.melee_rng, "hp": k.hp_range, "resist": k.resist, "clips": k.clip_seconds.len()})).collect::<Vec<_>>(),
                    "rule": "SOURCE levels.txt mon list region pick (NumMon), rarity pick per spawn, MinGrp/MaxGrp group (base fallen1: 1), PartyMin/PartyMax minion party; HOST POLICY spawn point = walk spawn ray, level under it, Hell Bovine a candidate everywhere and single, followers on rings around the first unit, AI = the Hell Bovine chase for every kind (AI per monster UNRESOLVED)"});
            serde_json::json!({"kind": k.monstats, "live": r.live_count(), "spawned": r.spawned, "killed": r.killed, "playerAttacks": r.player_attacks, "despawned": self.despawned, "spawnFails": self.spawn_fails, "stuckSteps": self.stuck_steps, "ai": self.ai.as_ref().map(|a| a.report()), "resurrected": self.resurrected, "bosses": self.bosses.iter().map(|b| serde_json::json!({"name": b.row.name, "class": b.row.class, "at": b.at, "state": format!("{:?}", b.state), "minions": b.minions, "notes": b.notes})).collect::<Vec<_>>(), "bossesSpawned": self.bosses_spawned, "casts": self.casts,
                "rules": format!("{:?}", self.rules).replacen("SpawnRules {", "SpawnRules {", 1), "speedHdPerS": k.velocity * HD_PER_S_PER_VELOCITY, "hp": {"range": k.hp_range, "rule": k.hp_note, "oneHitSwitch": format!("{MONSTER_ONE_HIT_ENV}=1")}, "resist": k.resist,
                "skillDamage": {"level": r.damage_tables().map(|t| t.level), "levelEnv": SKILL_LEVEL_ENV, "tables": r.damage_tables().is_some(), "rule": "SOURCE skills.txt / missiles.txt elemental range at the skill level, rolled per hit (per collision frame for the ground fire; meteorfire its own missile columns), monster resistance and Sorceress cold pierce; configured Sorceress mastery ranks, zero synergies / items", "hits": r.damage_stats.iter().map(|(k, (n, d))| serde_json::json!({"key": k, "hits": n, "damage": *d as f64 / 256.0})).collect::<Vec<_>>()},
                "getHit": {"threshold": !r.get_hit_always, "offSwitch": format!("{GETHIT_THRESHOLD_ENV}=0"), "getHits": r.get_hits, "softHits": r.soft_hits, "rule": "SOURCE MISSMODE_SetDamageFlags (missiles.txt GetHit) + SUNITDMG_ShouldSkipHitRecovery (< 1 hp, < max/16, < max/8 half, < max/4 quarter, monstats2 mGH)"},
                "regen": {"on": !r.regen_off, "offSwitch": format!("{REGEN_ENV}=0"), "damageRegen": k.damage_regen, "regainedHp": r.regen256 as f64 / 256.0, "rule": "SOURCE STAT_HPREGEN = (max life << 8) x DamageRegen >> 12 per 25 Hz frame, capped at max life"},
                "coldTint": crate::map_cold::report(),
                "chillSlow": {"on": self.chill_slow, "offSwitch": format!("{CHILL_SLOW_ENV}=0"), "chilledUnitFrames": self.chilled_frames, "rule": "SOURCE SUNITDMG_ApplyColdState + UNITS_UpdateAnimRateAndVelocity: walk max(25, 75 + coldeffect) / 75, attack and neutral clips (100 + coldeffect) % clamped 15..175, get-hit and death unslowed", "humanConfirmed": "confirmed"},
                "poison": {"on": self.poison_on, "offSwitch": format!("{POISON_ENV}=0"), "stats": format!("{:?}", r.poison_stats).replacen("PoisonStats {", "PoisonStats {", 1), "rule": "SOURCE SUNITDMG_ApplyPoisonDamage + D2GAME_MONSTER_ApplyStatRegen: a pois row's rolled rate (after ResPo) is dealt once by the hit and then every frame until the frame before the expire frame (len x rate in all), no natural regen while poisoned (states.txt poison life 1), a poison at least as strong replaces rate and expire frame, a weaker one changes nothing, poison-only hits skip get-hit, ticks go on while frozen or stunned, under 1/256 hp the unit dies, the state goes at death; no viewer skill sets poison; look states.txt poison (green, colorpri 95, colorshift 104) not drawn here"},
                "stun": {"on": self.stun_on, "offSwitch": format!("{STUN_ENV}=0"), "boss": k.boss, "stats": format!("{:?}", r.stun_stats).replacen("StunStats {", "StunStats {", 1), "rule": "SOURCE SUNITDMG_ExecuteEvents (length cap 250, no boss / velocity 0, unique 10 %), get-hit on every get-hit-flag hit while stunned, AI idles in neutral (next think +3), one-shot end while stunned: next think +45, new stun replaces the expire frame; no viewer skill sets a stun length; overlay states.txt stunned overlay1 stun not drawn here"}, "freeze": {"on": self.freeze_on, "offSwitch": format!("{FREEZE_ENV}=0"), "frame": r.frame, "aiDelay": k.ai_delay, "stats": format!("{:?}", r.freeze_stats).replacen("FreezeStats {", "FreezeStats {", 1), "rule": "SOURCE SUNITDMG_ApplyFreezeState / RemoveFreezeState, MONSTERMODE_EventHandler, ShouldSkipHitRecovery: no AI, clip held, no get-hit, later expiry kept, thaw then aidel frames to the next AI decision, state kept into death; shatter look UNRESOLVED"}, "meleeRange": {"rule": "SOURCE classic UNITS_IsInMeleeRange(monster, player, 0) on sub-tile cells: D2Common_10399 distance <= MeleeRng + 1", "meleeRng": k.melee_rng, "sizeX": k.size[0], "targetSize": self.target_size, "axisReachSubtiles": (0..32).take_while(|dx| crate::map_units::in_melee_range([0, 0], [*dx, 0], k.size[0], self.target_size, k.melee_rng, 0)).last(), "arriveHd": k.melee_arrive_hd()}, "hitSeconds": {"attack1": k.hit_seconds("attack1"), "attack2": k.hit_seconds("attack2"), "status": "SOURCE AnimData action frame / HYPOTHESIS proportional HD time"}, "size": k.size, "radiusHd": k.radius_hd,
                "kinds": kinds,
                "knockback": self.knock.report(), "knockKinds": self.knock_kinds.values().map(|k| format!("{k:?}").replacen("KnockKind {", "KnockKind {", 1)).collect::<Vec<_>>(),
                "noSpawn": self.no_spawn, "authored": "spawn while walking outside the original framing on walkable ground, chase, melee, 1 damage per hit (hp: see hp); host numbers in rules"})
        })
    }
}

/// HD rectangle `[x0, z0, x1, z1]` of a plan level (`[offset x, offset z, size x, size z]` in tiles;
/// 1 tile = 5 sub-tiles = 10 HD).
pub fn level_rect_hd(tiles: [i64; 4]) -> [f32; 4] {
    let t = 5.0 * HD_PER_SUBTILE;
    [tiles[0] as f32 * t, tiles[1] as f32 * t, (tiles[0] + tiles[2]) as f32 * t, (tiles[1] + tiles[3]) as f32 * t]
}

/// SOURCE (levels.txt of the five town levels, ids 1 / 40 / 75 / 103 / 109): `LevelName` (any case,
/// spaces or kebab-case) or `Name` "Act N - Town". No monsters spawn in a town.
pub const TOWNS: [&str; 5] = ["rogue encampment", "lut gholein", "kurast docks", "pandemonium fortress", "harrogath"];
pub fn is_town(level_name: &str) -> bool {
    let n: String = level_name.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect();
    let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
    TOWNS.iter().any(|t| n.contains(t)) || (n.starts_with("act ") && n.ends_with(" town"))
}

// ---------------------------------------------------------------------------------------------------------------
// Superunique spawn from the plan's preset monsters, the unique mods (monumod), the minions.
// SOURCE classic reference D2MOO 2eef3a65 MonsterUnique.cpp: D2GAME_SpawnSuperUnique,
// MONSTERUNIQUE_SpawnUniqueMonster, MONSTERUNIQUE_SpawnMinions, MONSTERUNIQUE_InitializeUMod and the UMod init
// functions; MonsterRegion-full.cpp D2GAME_SpawnPresetMonster (a preset id past the monstats records is a
// superunique).

/// One superuniques.txt record (SOURCE columns). `row` = record index (file order, the `Expansion` marker
/// row is no record).
#[derive(Clone, Debug, PartialEq)]
pub struct SuperUnique {
    pub row: u32,
    pub name: String,
    /// monstats `Id` of the boss.
    pub class: String,
    /// Mod1..Mod3 up to the first 0 (SOURCE: the copy loop stops at the first empty mod; MONUMOD_THIEF 24 is skipped).
    pub mods: Vec<u8>,
    pub min_grp: u32,
    pub max_grp: u32,
    /// `AutoPos` 1: `MONSTERUNIQUE_SpawnUniqueMonster(.., 0, 0, ..)` finds a spawn location in the preset's room.
    pub auto_pos: bool,
    /// `Stacks` 0: once killed (game boss flag), never again in this game.
    pub stacks: bool,
    pub hc_idx: i32,
    /// `Utrans` (classic palette shift of the boss); the HD look of it is UNRESOLVED.
    pub utrans: i32,
}

/// The superuniques.txt records.
pub fn superunique_rows(text: &str) -> Vec<SuperUnique> {
    let num = |r: &HashMap<String, String>, c: &str| r.get(c).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
    table_rows(text)
        .into_iter()
        .filter(|r| r.get("Superunique").is_some_and(|v| !v.is_empty() && !v.eq_ignore_ascii_case("Expansion")))
        .enumerate()
        .map(|(i, r)| SuperUnique {
            row: i as u32,
            name: r.get("Name").cloned().unwrap_or_default(),
            class: r.get("Class").cloned().unwrap_or_default(),
            mods: ["Mod1", "Mod2", "Mod3"].iter().map(|c| num(&r, c)).take_while(|m| *m > 0).filter(|m| *m != 24).map(|m| m as u8).collect(),
            min_grp: num(&r, "MinGrp").max(0) as u32,
            max_grp: num(&r, "MaxGrp").max(0) as u32,
            auto_pos: num(&r, "AutoPos") != 0,
            stacks: num(&r, "Stacks") != 0,
            hc_idx: num(&r, "hcIdx"),
            utrans: num(&r, "Utrans"),
        })
        .collect()
}

/// Monumod.txt by record index (= the mod id): `constants` (read by record index as the classic
/// `MONSTERUNIQUE_GetMonUModTxtRecord(n)->dwConstants`) and `xfer`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UModTable {
    pub names: Vec<String>,
    pub constants: Vec<i32>,
    pub xfer: Vec<bool>,
}
impl UModTable {
    pub fn parse(text: &str) -> Self {
        let num = |r: &HashMap<String, String>, c: &str| r.get(c).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        let rows: Vec<_> = table_rows(text).into_iter().filter(|r| r.get("uniquemod").is_some_and(|v| !v.is_empty() && !v.eq_ignore_ascii_case("Expansion"))).collect();
        Self { names: rows.iter().map(|r| r["uniquemod"].clone()).collect(), constants: rows.iter().map(|r| num(r, "constants")).collect(), xfer: rows.iter().map(|r| num(r, "xfer") != 0).collect() }
    }
    pub fn constant(&self, record: usize) -> i32 {
        self.constants.get(record).copied().unwrap_or(0)
    }
    pub fn xfer(&self, id: u8) -> bool {
        self.xfer.get(id as usize).copied().unwrap_or(false)
    }
    pub fn name(&self, id: u8) -> &str {
        self.names.get(id as usize).map_or("?", |s| s.as_str())
    }
}

/// boss SOURCE `MONSTERUNIQUE_CalculatePercentage` (the classic overflow-avoiding order, kept bit for bit).
pub fn calculate_percentage(value: i32, mult: i32, div: i32) -> i32 {
    if div == 0 {
        return 0;
    }
    if value <= 0x100000 {
        if mult <= 0x10000 {
            return ((mult as u32).wrapping_mul(value as u32) as i32) / div;
        }
        if div <= (mult >> 4) {
            return (value as u32).wrapping_mul((mult / div) as u32) as i32;
        }
    } else if div <= (value >> 4) {
        return (mult as u32).wrapping_mul((value / div) as u32) as i32;
    }
    (mult as i64 * value as i64 / div as i64) as i32
}

/// boss SOURCE `MONSTERUNIQUE_UMod8_Resistant` (also the tail of the enchanted mods 9 / 17 / 18 / 23 / 25 and the
/// mods 27 / 28): only for a unique; counts the immunities (>= 100) of the summed resists and adds the mod's resist while
/// fewer than two. Mod 28 also doubles the defence (no defence stat here: not applied).
pub fn resistant(u: &mut Unit, kind_resist: [i32; 6], umod: u8, unique: bool) {
    if !unique {
        return;
    }
    // RESIST_COLUMNS order: 0 damage, 1 magic, 2 fire, 3 lightning, 4 cold, 5 poison.
    let cur: [i32; 6] = std::array::from_fn(|i| kind_resist[i] + u.resist_add[i]);
    let (dm, ma, fi, li, co, po) = (cur[0], cur[1], cur[2], cur[3], cur[4], cur[5]);
    let mut immune = cur.iter().filter(|v| **v >= 100).count();
    if immune >= 2 {
        return;
    }
    let mut set = |u: &mut Unit, i: usize, v: i32| u.resist_add[i] = v - kind_resist[i];
    match umod {
        8 => {
            if co < 100 {
                set(u, 4, co + 40);
                immune += (co + 40 >= 100) as usize;
            }
            if immune < 2 {
                if fi < 100 {
                    set(u, 2, fi + 40);
                    immune += (fi + 40 >= 100) as usize;
                }
                if immune < 2 && li < 100 {
                    set(u, 3, li + 40);
                }
            }
        }
        9 => set(u, 2, fi + 75),
        18 => set(u, 4, co + 75),
        17 => set(u, 3, li + 75),
        23 => set(u, 5, po + 75),
        25 => set(u, 1, ma + 20),
        27 => {
            if co < 75 {
                set(u, 4, co + 20);
                immune += (co + 20 >= 100) as usize;
            }
            if immune < 2 {
                if fi < 75 {
                    set(u, 2, fi + 20);
                    immune += (fi + 20 >= 100) as usize;
                }
                if immune < 2 && li < 75 {
                    set(u, 3, li + 20);
                }
            }
        }
        28 => set(u, 0, dm + 50),
        _ => {}
    }
}

/// What the umod init needs besides the unit.
pub struct UModInit<'a> {
    pub umods: &'a UModTable,
    /// The kind's monstats resists ([`UnitKind::resist`]).
    pub kind_resist: [i32; 6],
    /// The kind's monstats `Level` of the difficulty.
    pub base_level: i32,
    /// monlvl `DM` (Normal, non-ladder: HOST POLICY as hp) by monlvl record.
    pub monlvl_dm: &'a [i32],
    pub difficulty: usize,
    pub champion: bool,
    /// difficultylevels `ChampionDamageBonus` of the difficulty (None: no record, the source then scales nothing).
    pub champion_dmg_bonus: Option<i32>,
    /// The unit's monstats `Velocity` (UMod6_Fast).
    pub velocity: i32,
}

/// boss SOURCE UMod9 / UMod17 / UMod18: the enchanted elemental damage (monlvl DM at the unit level, clamped to the
/// records, x the unique records d + 28 / d + 31 or the minion records d + 16 / d + 19), added to the element's entry.
/// Returns the clamped level.
fn enchanted_damage(u: &mut Unit, elem: usize, unique: bool, c: &UModInit) -> i32 {
    let d = c.difficulty.min(2);
    let n = c.monlvl_dm.len() as i32;
    let level = (c.base_level + u.level_add).clamp(1, (n - 1).max(1));
    let dm = c.monlvl_dm.get(level as usize).copied().unwrap_or(0);
    let (lo, hi) = if unique { (d + 28, d + 31) } else { (d + 16, d + 19) };
    let (add_lo, add_hi) = (dm * c.umods.constant(lo) / 100, dm * c.umods.constant(hi) / 100);
    match u.elem_add.iter_mut().find(|e| e.elem == elem) {
        Some(e) => {
            e.min += add_lo;
            e.max += add_hi;
        }
        None => u.elem_add.push(crate::map_units::ElemAdd { elem, min: add_lo, max: add_hi }),
    }
    level
}

/// boss SOURCE `MONSTERUNIQUE_InitializeUMod` (`tUModInitCallbacks`): the init of one mod on one unit; `unique` =
/// the boss itself (TRUE), a minion gets FALSE. Err = a mod without a ported init (named in the start line).
pub fn umod_init(u: &mut Unit, umod: u8, unique: bool, c: &UModInit) -> Result<(), String> {
    let d = c.difficulty.min(2);
    match umod {
        // UMod1_RandomName: the name seed of a unique (a superunique shows its row's Name: UI, not here).
        1 => Ok(()),
        2 => {
            // UMod2_HealthBonus: unique +Unique HP % (records 7..9; champion 4..6), minion +Minion HP % (records 1..3);
            // STAT_MAXHP is fixed point (<< 8) in the source, so the percentage is taken on hp << 8.
            if c.difficulty >= 3 {
                return Ok(());
            }
            let rec = if unique { if c.champion { d + 4 } else { d + 7 } } else { d + 1 };
            let max256 = u.hp_max << 8;
            let new256 = max256 + calculate_percentage(max256, c.umods.constant(rec), 100);
            u.hp_max = new256 >> 8;
            u.hp = u.hp_max;
            u.hp256 = new256;
            if unique {
                u.no_regen = true;
            }
            Ok(())
        }
        // No init function in the table (the light radius is client side, not drawn here).
        3 => Ok(()),
        // UMod4_LevelBonus: level + 3 for boss and minions (experience x5 is not counted here).
        4 => {
            u.level_add += 3;
            Ok(())
        }
        8 => {
            resistant(u, c.kind_resist, 8, unique);
            Ok(())
        }
        5 => {
            // UMod5_Strong: damage % / to-hit % (unique records 15 / 13, minion 14 / 12) x difficultylevels
            // ChampionDamageBonus / 100.
            let (dr, tr) = if unique { (15, 13) } else { (14, 12) };
            let (mut dmg, mut hit) = (c.umods.constant(dr), c.umods.constant(tr));
            if let Some(b) = c.champion_dmg_bonus {
                dmg = dmg * b / 100;
                hit = hit * b / 100;
            }
            u.damage_pct_add += dmg;
            u.tohit_pct_add += hit;
            Ok(())
        }
        6 => {
            // UMod6_Fast: velocity % = clamp(2048 / monstats Velocity - 128, 10, 100); nothing for Velocity <= 0.
            if c.velocity > 0 {
                u.velocity_pct_add += (2048 / c.velocity - 128).clamp(10, 100);
            }
            Ok(())
        }
        9 => {
            // UMod9_FireEnchanted: fire, then Resistant(9).
            enchanted_damage(u, 2, unique, c);
            resistant(u, c.kind_resist, 9, unique);
            Ok(())
        }
        17 => {
            // UMod17_LightningEnchanted: lightning, then Resistant(17).
            enchanted_damage(u, 3, unique, c);
            resistant(u, c.kind_resist, 17, unique);
            Ok(())
        }
        18 => {
            // UMod18_ColdEnchanted: cold, STAT_COLDLENGTH 5 x level + 100, then Resistant(18).
            let level = enchanted_damage(u, 4, unique, c);
            u.cold_len_add += 5 * level + 100;
            resistant(u, c.kind_resist, 18, unique);
            Ok(())
        }
        // The table's slots 27 and 28 call UMod8_Resistant (27 spectral hit: + 20 below 75; 28 stone skin: damage
        // resist + 50). Their runtime parts (spectral hit's random element, stone skin's defence) are not ported.
        27 | 28 => {
            resistant(u, c.kind_resist, umod, unique);
            Ok(())
        }
        m => Err(format!("umod {m} ({}) init not ported", c.umods.name(m))),
    }
}

/// The tables the preset bosses need (start of play).
#[derive(Clone, Debug, Default)]
pub struct BossTables {
    pub rows: Vec<SuperUnique>,
    pub umods: UModTable,
    /// monstats `Id` -> `Level` (Normal).
    pub levels: HashMap<String, i32>,
    /// monlvl `DM` by record.
    pub monlvl_dm: Vec<i32>,
    pub difficulty: usize,
    /// monstats `Id` -> `Velocity`.
    pub velocities: HashMap<String, i32>,
    /// difficultylevels `ChampionDamageBonus` of `difficulty` (None without the table).
    pub champion_dmg_bonus: Option<i32>,
}
impl BossTables {
    pub fn parse(superuniques: &str, monumod: &str, monstats: &str, monlvl: &str, difficultylevels: Option<&str>) -> Self {
        let ms = table_rows(monstats);
        let col = |name: &str| -> HashMap<String, i32> { ms.iter().filter_map(|r| Some((r.get("Id")?.clone(), r.get(name)?.parse::<i32>().ok()?))).collect() };
        let (levels, velocities) = (col("Level"), col("Velocity"));
        let monlvl_dm = table_rows(monlvl).into_iter().filter(|r| r.get("Level").is_some_and(|v| !v.is_empty())).map(|r| r.get("DM").and_then(|v| v.parse().ok()).unwrap_or(0)).collect();
        let difficulty = 0;
        let champion_dmg_bonus = difficultylevels.and_then(|t| table_rows(t).get(difficulty).and_then(|r| r.get("ChampionDamageBonus")?.parse().ok()));
        Self { rows: superunique_rows(superuniques), umods: UModTable::parse(monumod), levels, monlvl_dm, difficulty, velocities, champion_dmg_bonus }
    }
    /// SOURCE: a type-1 preset names its monpreset `Place`; a superunique place is the row's `Name` (the classic
    /// preset id past the monstats records).
    pub fn row_named(&self, place: &str) -> Option<&SuperUnique> {
        self.rows.iter().find(|r| r.name.eq_ignore_ascii_case(place))
    }

    /// Stable `superuniques.txt` key for the audio consumer of a registry death event.
    pub fn death_key(&self, event: &crate::map_units::UnitEvent) -> Option<i64> {
        use crate::map_units::UnitEventKind;
        let (UnitEventKind::Died { .. }, UnitClass::SuperUnique(record)) = (&event.kind, &event.class) else {
            return None;
        };
        self.rows.get(*record as usize).map(|row| i64::from(row.hc_idx))
    }
}

/// One class preset of the plan spawned with `SpawnMonster` (no mods, no minions). SOURCE
/// `SpawnPresetMonster`: a MonPreset class past the monstats and superuniques records is a monplace.txt record
/// (`record` Some); a class below the monstats record count is that monstats class itself (`record` None, the
/// regular branch, [`preset_monster_class`]: Andariel in Catacombs 4, Duriel in Duriel's Lair).
#[derive(Clone, Debug, PartialEq)]
pub struct PresetPlace {
    /// The MonPreset `Place` (monplace `code`, or the monstats `Id` of a regular preset).
    pub name: String,
    /// The monplace.txt record; None for a regular (monstats class) preset.
    pub record: Option<usize>,
    /// The monstats class the record spawns.
    pub class: String,
    /// World HD of the preset.
    pub at: [f32; 2],
    pub state: BossState,
}

/// The monplace.txt record of `place` (the `Expansion` marker is no record; None when not a monplace code).
pub fn monplace_record(monplace: &str, place: &str) -> Option<usize> {
    table_rows(monplace).iter().filter(|r| r.get("code").is_some_and(|c| !c.is_empty() && !c.eq_ignore_ascii_case("Expansion"))).position(|r| r.get("code").is_some_and(|c| c.eq_ignore_ascii_case(place)))
}

/// boss SOURCE SpawnPresetMonster monplace switch, the records that spawn one fixed class with
/// `SpawnMonster` (no mods, no minions): 4 -> navi, 5 -> bloodraven, 8 -> maggotqueen1 (flags 8). The
/// other records (unique / champion packs, river monsters, nests, ...) are not ported (None).
pub fn monplace_class(record: usize) -> Option<&'static str> {
    match record {
        4 => Some("navi"),
        5 => Some("bloodraven"),
        8 => Some("maggotqueen1"),
        _ => None,
    }
}

/// cleared -> music handoff: the levels.txt `Id`s whose `Quest` column is set. STATIC (music REPORT07 row
/// den; wiki `Technical/Level music`): levels.txt `Quest` attaches the level's quest to every monster spawned there,
/// and the Den of Evil quest sends its stinger when the level's killed count reaches its monster count. Installed: 8
/// Den of Evil (Quest 1), 74 Arcane Sanctuary (Quest 11; the music seam requests nothing for it).
pub fn quest_level_ids(levels_txt: &str) -> Vec<i32> {
    table_rows(levels_txt)
        .iter()
        .filter(|r| r.get("Quest").is_some_and(|q| q.trim().parse::<i32>().is_ok_and(|q| q != 0)))
        .filter_map(|r| r.get("Id").and_then(|i| i.trim().parse().ok()))
        .collect()
}

/// boss SOURCE `D2GAME_SpawnPresetMonster` (D2MOO 2eef3a65, MonsterRegion), the regular branch: a
/// MonPreset `Place` that is a monstats `Id` spawns that class with `SpawnMonster` (mode as placed, no mods, no
/// minions); a monstats2 `critter` class spawns nothing. None: `place` is no monstats `Id` (a superunique name or a
/// monplace code). Err: the class exists but its preset is not ported: the Act V cases that depend on quest state or
/// difficulty (catapult2 / catapultspotter2 in Bloody Foothills, minion1 / deathmauler1 outside Normal, prisondoor,
/// barricadedoor1 / 2 with their objects), and critters. monstats `neverCount` (spawn flag 8) is not modelled.
pub fn preset_monster_class(monstats: &str, monstats2: &str, place: &str) -> Option<Result<String, String>> {
    let rows = table_rows(monstats);
    let id = rows.iter().filter_map(|r| r.get("Id")).find(|id| !id.is_empty() && !id.eq_ignore_ascii_case("Expansion") && id.eq_ignore_ascii_case(place))?.clone();
    const QUEST_OR_DIFFICULTY: [&str; 7] = ["catapult2", "catapultspotter2", "minion1", "deathmauler1", "prisondoor", "barricadedoor1", "barricadedoor2"];
    if QUEST_OR_DIFFICULTY.iter().any(|q| q.eq_ignore_ascii_case(&id)) {
        return Some(Err(format!("regular preset {id}: quest / difficulty / object case of SpawnPresetMonster not ported")));
    }
    let critter = table_rows(monstats2).iter().find(|r| r.get("Id").is_some_and(|i| i.eq_ignore_ascii_case(&id))).and_then(|r| r.get("critter").cloned()).is_some_and(|c| c.trim() == "1");
    if critter {
        return Some(Err(format!("regular preset {id}: monstats2 critter (SOURCE: no preset spawn)")));
    }
    Some(Ok(id))
}

/// The state of one preset boss.
#[derive(Clone, Debug, PartialEq)]
pub enum BossState {
    /// Not spawned (or despawned alive: HOST POLICY it spawns again when the character comes back).
    Waiting,
    Live(UnitId),
    /// Killed; `Stacks` 0 (SOURCE game boss flag): never again.
    Killed,
    /// The boss kind is not registered or drawn (named in the start line).
    Withheld(String),
}

/// One superunique preset of the plan.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetBoss {
    pub row: SuperUnique,
    /// World HD of the preset (plan HD).
    pub at: [f32; 2],
    pub state: BossState,
    pub minions: Vec<UnitId>,
    pub notes: Vec<String>,
}

impl MonsterSim {
    /// boss HOST POLICY: a waiting preset boss spawns when the character is within the spawn ray reach
    /// (`ray_max_hd`) and the preset point is hidden (off screen), like the walk spawn. SOURCE: the classic spawns it when
    /// its room is built. Despawned alive (cull): waits again; killed: never again (`Stacks` 0).
    fn preset_bosses(&mut self, r: &mut UnitRegistry, grid: &(impl PathGrid + ?Sized), f: &Frame) {
        // umods join: unit ids are never reused, so a registered unit missing from the registry was Removed.
        let sink = self.umods_sink;
        self.umods_registered.retain(|id| {
            if r.unit(*id).is_some() {
                return true;
            }
            sink(*id, crate::map_player_hit::UMods::default());
            false
        });
        self.preset_places(r, grid, f);
        for i in 0..self.bosses.len() {
            match self.bosses[i].state.clone() {
                BossState::Live(id) => match r.unit(id) {
                    None => {
                        self.bosses[i].state = BossState::Waiting;
                        println!("906 monster boss {} despawned alive (unit {id}): waits for the character again (HOST POLICY)", self.bosses[i].row.name);
                    }
                    Some(u) if !u.live() => {
                        self.bosses[i].state = if self.bosses[i].row.stacks { BossState::Waiting } else { BossState::Killed };
                        println!("906 monster boss {} killed (unit {id}); Stacks {} -> {:?}", self.bosses[i].row.name, self.bosses[i].row.stacks as u8, self.bosses[i].state);
                    }
                    _ => {}
                },
                BossState::Waiting => {
                    let at = self.bosses[i].at;
                    let dist = ((at[0] - f.player[0]).powi(2) + (at[1] - f.player[2]).powi(2)).sqrt();
                    let y = (f.floor)(at[0], at[1]).unwrap_or(f.player[1]);
                    if dist <= self.rules.ray_max_hd && (f.hidden)([at[0], y, at[1]]) {
                        self.spawn_boss(r, grid, f, i);
                    }
                }
                _ => {}
            }
        }
    }

    /// players: a live change of the offline player count (the option's change handler: values 1..8 are taken, others
    /// ignored, SOURCE). Living units keep the count they spawned with; the next spawns take the new one.
    pub fn set_players(&mut self, players: i32) {
        if (1..=8).contains(&players) {
            self.players = players;
        }
    }

    /// cleared HOST POLICY (music inbox-18): a unit belongs to the plan level its `Spawned` event lies in;
    /// the first death that leaves a level without a live unit of its own and without a waiting preset boss or monplace
    /// preset inside it emits `LevelCleared { level }` once.
    fn level_clear(&mut self, r: &mut UnitRegistry) {
        if self.levels.is_empty() {
            return;
        }
        let inside = |rect: [f32; 4], x: f32, z: f32| x >= rect[0] && x < rect[2] && z >= rect[1] && z < rect[3];
        let mut cur = self.level_cursor;
        let events = r.events_since(&mut cur);
        self.level_cursor = cur;
        let mut died: Vec<(UnitId, usize)> = Vec::new();
        for e in events {
            match e.kind {
                crate::map_units::UnitEventKind::Spawned => {
                    if let Some(i) = self.levels.iter().position(|l| inside(l.rect_hd, e.world[0], e.world[2])) {
                        self.level_units.insert(e.id, i);
                    }
                }
                crate::map_units::UnitEventKind::Died { .. } => {
                    if let Some(&i) = self.level_units.get(&e.id) {
                        died.push((e.id, i));
                    }
                }
                crate::map_units::UnitEventKind::Removed => {
                    self.level_units.remove(&e.id);
                }
                _ => {}
            }
        }
        if died.is_empty() {
            return;
        }
        // A corpse keeps its spawn level until removal because it can return to the live count.
        let live_levels: HashSet<usize> = r.units().iter()
            .filter(|u| u.live())
            .filter_map(|u| self.level_units.get(&u.id).copied())
            .collect();
        for (id, i) in died.into_iter().rev() {
            let (name, rect) = (self.levels[i].name.clone(), self.levels[i].rect_hd);
            if self.levels_cleared.contains(&name) || live_levels.contains(&i) {
                continue;
            }
            let waiting = |at: [f32; 2], st: &BossState| *st == BossState::Waiting && inside(rect, at[0], at[1]);
            if self.bosses.iter().any(|b| waiting(b.at, &b.state)) || self.places.iter().any(|p| waiting(p.at, &p.state)) {
                continue;
            }
            if r.level_cleared(id, &name) {
                println!("906 monster level {name:?} CLEARED at the death of unit {id} (HOST POLICY: no live unit spawned there, no waiting preset)");
                self.levels_cleared.push(name);
            }
        }
    }

    /// Monplace presets, the same HOST POLICY spawn rule as the superunique presets (within `ray_max_hd`, the
    /// point off screen); killed -> never again, despawned alive -> waits.
    fn preset_places(&mut self, r: &mut UnitRegistry, grid: &(impl PathGrid + ?Sized), f: &Frame) {
        for i in 0..self.places.len() {
            match self.places[i].state.clone() {
                BossState::Live(id) => match r.unit(id) {
                    None => self.places[i].state = BossState::Waiting,
                    Some(u) if !u.live() => {
                        self.places[i].state = BossState::Killed;
                        println!("906 monster preset {} killed (unit {id})", self.places[i].class);
                    }
                    _ => {}
                },
                BossState::Waiting => {
                    let at0 = self.places[i].at;
                    let dist = ((at0[0] - f.player[0]).powi(2) + (at0[1] - f.player[2]).powi(2)).sqrt();
                    let y0 = (f.floor)(at0[0], at0[1]).unwrap_or(f.player[1]);
                    if dist > self.rules.ray_max_hd || !(f.hidden)([at0[0], y0, at0[1]]) {
                        continue;
                    }
                    let class = self.places[i].class.clone();
                    let Some(k) = r.kind_index(&class).filter(|k| !r.kind(*k).clip_seconds.is_empty()) else {
                        let why = format!("preset class {class} is not a registered, drawn kind");
                        println!("906 monster preset {} WITHHELD: {why}", self.places[i].name);
                        self.places[i].state = BossState::Withheld(why);
                        continue;
                    };
                    let size = UnitSize::from_size_x(r.kind(k).size[0] as i32);
                    let at = if self.spawn_ok(grid, at0, size) { Some([at0[0], y0, at0[1]]) } else { self.place_follower(grid, f, [at0[0], y0, at0[1]], size) };
                    let Some(at) = at else { continue };
                    let facing = (f.player[2] - at[2]).atan2(f.player[0] - at[0]);
                    let (id, _) = self.spawn_unit_as(r, k, at, facing, UnitClass::Normal);
                    if let Some(ai) = self.ai.as_mut() {
                        ai.party_spawned(id, &class, &[]);
                    }
                    println!(
                        "906 monster preset {} SPAWNED unit {id} ({class}, {}) at [{:.1},{:.1}] (preset [{:.1},{:.1}]): hp {}; SOURCE SpawnPresetMonster -> SpawnMonster (no mods, no minions)",
                        self.places[i].name,
                        self.places[i].record.map_or_else(|| "regular monstats class".to_string(), |r| format!("monplace record {r}")),
                        at[0],
                        at[2],
                        at0[0],
                        at0[1],
                        r.unit(id).map_or(0, |u| u.hp_max)
                    );
                    self.places[i].state = BossState::Live(id);
                    self.bosses_spawned += 1;
                }
                _ => {}
            }
        }
    }

    /// boss SOURCE `D2GAME_SpawnSuperUnique` + `MONSTERUNIQUE_SpawnUniqueMonster` +
    /// `MONSTERUNIQUE_SpawnMinions`: the boss (class SuperUnique(row)), its mods (Mod1..3; the extra difficulty rolls
    /// are Nightmare / Hell only), MinGrp..MaxGrp minions of monstats `Minion1` (else the boss class) with the
    /// transferable (`xfer`) mods, then the inits of mods 1..4 and of the boss's mods on the boss (unique) and on every
    /// minion (not unique). AutoPos: `MONSTERREGION_FindSpawnLocation` is UNRESOLVED; HOST POLICY the preset point, else
    /// the follower rings around it.
    fn spawn_boss(&mut self, r: &mut UnitRegistry, grid: &(impl PathGrid + ?Sized), f: &Frame, i: usize) {
        let row = self.bosses[i].row.clone();
        let Some(k) = r.kind_index(&row.class).filter(|k| !r.kind(*k).clip_seconds.is_empty()) else {
            let why = format!("boss class {} is not a registered, drawn kind", row.class);
            println!("906 monster boss {} WITHHELD: {why}", row.name);
            self.bosses[i].state = BossState::Withheld(why);
            return;
        };
        let size = UnitSize::from_size_x(r.kind(k).size[0] as i32);
        let at0 = self.bosses[i].at;
        let y0 = (f.floor)(at0[0], at0[1]).unwrap_or(f.player[1]);
        let at = if self.spawn_ok(grid, at0, size) { Some([at0[0], y0, at0[1]]) } else { self.place_follower(grid, f, [at0[0], y0, at0[1]], size) };
        let Some(at) = at else { return };
        let facing = (f.player[2] - at[2]).atan2(f.player[0] - at[0]);
        let (boss, mut seed) = self.spawn_unit_as(r, k, at, facing, UnitClass::SuperUnique(row.row));
        let mut umods: Vec<u8> = row.mods.clone();
        umods.truncate(9);
        if let Some(u) = r.unit_mut(boss) {
            u.umods = umods.clone();
        }
        // Minions: count on the boss seed (SOURCE ITEMS_RollLimitedRandomNumber(max - min + 1)).
        let tables = self.boss_tables.clone().unwrap_or_default();
        let (mut lo, mut hi) = (row.min_grp, row.max_grp);
        if lo > 0 && hi > 0 {
            lo += tables.difficulty as u32;
            hi += tables.difficulty as u32;
        }
        let count = if hi >= lo { lo + seed.roll_limited((hi - lo + 1) as i32) } else { lo };
        let minion_class = r.kind(k).minions.first().cloned().unwrap_or_else(|| row.class.clone());
        let mut minions = Vec::new();
        let mut notes = Vec::new();
        match r.kind_index(&minion_class).filter(|m| !r.kind(*m).clip_seconds.is_empty()) {
            Some(mk) => {
                let msize = UnitSize::from_size_x(r.kind(mk).size[0] as i32);
                for _ in 0..count {
                    let Some(q) = self.place_follower(grid, f, at, msize) else {
                        notes.push("a minion found no free hidden cell (HOST rings)".to_string());
                        continue;
                    };
                    let facing = (f.player[2] - q[2]).atan2(f.player[0] - q[0]);
                    let (m, _) = self.spawn_unit_as(r, mk, q, facing, UnitClass::Minion);
                    if let Some(u) = r.unit_mut(m) {
                        u.umods = umods.iter().copied().filter(|x| tables.umods.xfer(*x)).collect();
                    }
                    minions.push(m);
                }
            }
            None => notes.push(format!("minion class {minion_class} is not a registered, drawn kind: {count} minions withheld")),
        }
        // Inits: mods 1..4, then the boss's mods (SOURCE order), boss TRUE / minions FALSE.
        let level_of = |r: &UnitRegistry, id: UnitId| r.unit(id).and_then(|u| tables.levels.get(&u.monstats).copied()).unwrap_or(1);
        for m in [1u8, 2, 3, 4].into_iter().chain(umods.iter().copied()) {
            for (id, unique) in std::iter::once((boss, true)).chain(minions.iter().map(|m| (*m, false))) {
                let base_level = level_of(r, id);
                let kind_resist = r.unit(id).map(|u| r.kind(u.kind).resist).unwrap_or([0; 6]);
                let velocity = r.unit(id).and_then(|u| tables.velocities.get(&u.monstats).copied()).unwrap_or(0);
                let init = UModInit { umods: &tables.umods, kind_resist, base_level, monlvl_dm: &tables.monlvl_dm, difficulty: tables.difficulty, champion: false, champion_dmg_bonus: tables.champion_dmg_bonus, velocity };
                if let Some(u) = r.unit_mut(id) {
                    if let Err(e) = umod_init(u, m, unique, &init) {
                        if !notes.contains(&e) {
                            notes.push(e);
                        }
                    }
                }
            }
        }
        // umods join (path registry): boss unique with its STAT_LEVEL (monstats Level + UMod4), minions with their
        // xfer mods, not unique. The Seam A blows and SrcDamage missiles of the unit read the entry.
        for (id, unique) in std::iter::once((boss, true)).chain(minions.iter().map(|m| (*m, false))) {
            let Some(u) = r.unit(id) else { continue };
            if u.umods.iter().all(|&m| m == 0) {
                continue;
            }
            let level = Some(level_of(r, id) + u.level_add);
            (self.umods_sink)(id, crate::map_player_hit::UMods { mods: u.umods.clone(), unique, level });
            self.umods_registered.push(id);
        }
        if let Some(ai) = self.ai.as_mut() {
            ai.party_spawned(boss, &row.class, &minions);
        }
        let b = r.unit(boss).cloned();
        println!(
            "906 monster boss {} SPAWNED unit {boss} ({}, superuniques row {}, hcIdx {}) at [{:.1},{:.1}] (preset [{:.1},{:.1}]): hp {} level +{} resist add {:?} elem add {:?} cold length +{} damage/to-hit/velocity % {:?} mods {:?}; minions {:?} of {minion_class} ({}..{} SOURCE count {count}); notes {:?}",
            row.name,
            row.class,
            row.row,
            row.hc_idx,
            at[0],
            at[2],
            at0[0],
            at0[1],
            b.as_ref().map_or(0, |u| u.hp_max),
            b.as_ref().map_or(0, |u| u.level_add),
            b.as_ref().map(|u| u.resist_add),
            b.as_ref().map(|u| u.elem_add.clone()).unwrap_or_default(),
            b.as_ref().map_or(0, |u| u.cold_len_add),
            b.as_ref().map(|u| [u.damage_pct_add, u.tohit_pct_add, u.velocity_pct_add]),
            umods.iter().map(|m| format!("{m} {}", tables.umods.name(*m))).collect::<Vec<_>>(),
            minions,
            lo,
            hi,
            notes
        );
        let p = &mut self.bosses[i];
        p.state = BossState::Live(boss);
        p.minions = minions;
        p.notes = notes;
        self.bosses_spawned += 1;
    }
}

#[cfg(test)]
thread_local! {
    static TEST_UMODS: std::cell::RefCell<std::collections::BTreeMap<UnitId, crate::map_player_hit::UMods>> = Default::default();
}
/// Tests: the umods sink writes a per-thread map (the path registry is process wide and keyed by unit id).
#[cfg(test)]
fn test_umods_sink(id: UnitId, u: crate::map_player_hit::UMods) {
    TEST_UMODS.with(|m| {
        if u.mods.iter().all(|&x| x == 0) {
            m.borrow_mut().remove(&id);
        } else {
            m.borrow_mut().insert(id, u);
        }
    });
}
#[cfg(test)]
fn test_umods(id: UnitId) -> Option<crate::map_player_hit::UMods> {
    TEST_UMODS.with(|m| m.borrow().get(&id).cloned())
}
#[cfg(not(test))]
fn test_umods_sink(_: UnitId, _: crate::map_player_hit::UMods) {}

#[cfg(test)]
mod tests {
    /// The draw ring covers every unit the sim can hold at every reachable density (including x8).
    #[test]
    fn draw_ring_covers_every_reachable_density() {
        let rules = SpawnRules::default();
        for start in [1u32, 2, 4, 8, 16] {
            let units = draw_units_reachable(&rules, start);
            for d in DENSITY_STEPS.iter().copied().chain([start]) {
                let live = live_cap(rules.max_alive, d);
                assert!(units >= 2 * live + rules.max_corpses, "start x{start}, density x{d}: {units} < 2 x {live} + {}", rules.max_corpses);
            }
        }
        // The default start (x1): B reaches x8 = 64 live -> 2 x 64 + 24 corpses; the old sizing held 2 x 8 + 24.
        assert_eq!(draw_units_reachable(&rules, 1), 152);
        assert_eq!(max_live_reachable(rules.max_alive, 1), 64);
        assert_eq!(max_live_reachable(rules.max_alive, 16), DENSITY_LIVE_CAP);
    }

    use super::*;
    use d2r_game::path::mask;

    /// boss fixture tables: the installed monumod constants and xfer flags (records 0..36 / 0..44), one
    /// superuniques row (Bishibosh as installed, then the Expansion marker), monstats levels and monlvl DM (installed).
    fn boss_tables() -> BossTables {
        let constants = [20, 100, 75, 50, 200, 150, 100, 300, 200, 100, 75, 100, 50, 100, 75, 150, 0, 33, 33, 0, 50, 50, 33, 33, 33, 50, 50, 50, 66, 66, 66, 100, 100, 100, 75, 5, 737];
        let xfer = [1, 0, 0, 0, 0, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 1, 0];
        let mut monumod = String::from("uniquemod\tid\txfer\tconstants\n");
        for (i, x) in xfer.iter().enumerate() {
            let c = constants.get(i).map_or(String::new(), |c| c.to_string());
            monumod.push_str(&format!("mod{i}\t{i}\t{x}\t{c}\n"));
        }
        let su = "Superunique\tName\tClass\thcIdx\tMod1\tMod2\tMod3\tMinGrp\tMaxGrp\tAutoPos\tStacks\tUtrans\n\
                  Bishibosh\tBishibosh\tfallenshaman1\t0\t8\t9\t0\t2\t2\t1\t0\t11\n\
                  Expansion\t\t\t\t\t\t\t\t\t\t\t\n\
                  Thief Row\tThief Row\tfallen1\t1\t24\t6\t0\t0\t0\t0\t0\t0\n\
                  Corpsefire\tCorpsefire\tzombie1\t40\t27\t0\t0\t5\t5\t1\t0\t25\n";
        let monstats = "Id\tLevel\nfallen1\t1\nfallenshaman1\t2\n";
        // monlvl DM of records 0..32 (installed).
        let dm = [1, 2, 3, 3, 4, 4, 5, 5, 6, 7, 7, 8, 8, 9, 10, 10, 11, 11, 12, 13, 13, 14, 14, 15, 16, 16, 17, 17, 18, 19, 19, 20, 20];
        let monlvl = std::iter::once("Level\tDM\n".to_string()).chain(dm.iter().enumerate().map(|(i, d)| format!("{i}\t{d}\n"))).collect::<String>();
        let monlvl = monlvl.as_str();
        BossTables::parse(su, &monumod, monstats, monlvl, Some("Name\tChampionDamageBonus\nNormal\t90\n"))
    }

    #[test]
    fn superunique_tables_follow_the_source_rows() {
        let t = boss_tables();
        assert_eq!(t.rows.len(), 3, "the Expansion marker is no record");
        let b = &t.rows[0];
        assert_eq!((b.row, b.name.as_str(), b.class.as_str(), &b.mods[..], b.min_grp, b.max_grp, b.auto_pos, b.stacks, b.utrans), (0, "Bishibosh", "fallenshaman1", &[8u8, 9][..], 2, 2, true, false, 11));
        // MONUMOD_THIEF 24 is not copied; the next mod is.
        assert_eq!(t.rows[1].mods, vec![6]);
        assert_eq!((t.umods.constant(7), t.umods.constant(28), t.umods.constant(31), t.umods.constant(16)), (300, 66, 100, 0));
        assert!(t.umods.xfer(8) && t.umods.xfer(9) && !t.umods.xfer(2));
        assert_eq!(t.levels.get("fallenshaman1"), Some(&2));
        assert_eq!(t.monlvl_dm[5], 4);
        assert!(t.row_named("bishibosh").is_some());
        // CalculatePercentage: the plain branch and the large-value branches.
        assert_eq!(calculate_percentage(2560, 300, 100), 7680);
        assert_eq!(calculate_percentage(0x200000, 300, 100), 300 * (0x200000 / 100));
        assert_eq!(calculate_percentage(5, 7, 0), 0);
    }

    /// The inits of the next bosses' mods on the installed values: Rakanishu (fallen2 Level 5, mods 17
    /// lightning + 6 fast), Strong (5) with ChampionDamageBonus 90, Cold (18) at a high level, and the minion side.
    #[test]
    fn umod_inits_lightning_fast_strong_cold() {
        let t = boss_tables();
        let mut reg = UnitRegistry::new();
        let mut kind = UnitKind::hell_bovine();
        kind.resist = [0; 6];
        let k = reg.add_kind(kind);
        let id = reg.spawn(k, [0.0; 3], 0.0);
        let init = |base_level: i32, velocity: i32| UModInit { umods: &t.umods, kind_resist: [0; 6], base_level, monlvl_dm: &t.monlvl_dm, difficulty: 0, champion: false, champion_dmg_bonus: t.champion_dmg_bonus, velocity };
        // Rakanishu: level 5 + 3 = 8, monlvl DM 6: lightning 6 x 66 / 100 = 3 .. 6, lightning resist + 75; fast:
        // 2048 / 5 - 128 = 281 -> 100.
        let mut b = reg.unit(id).unwrap().clone();
        for m in [1u8, 2, 3, 4, 17, 6] {
            umod_init(&mut b, m, true, &init(5, 5)).unwrap();
        }
        assert_eq!((b.level_add, b.elem_add.clone(), b.resist_add, b.velocity_pct_add), (3, vec![crate::map_units::ElemAdd { elem: 3, min: 3, max: 6 }], [0, 0, 0, 75, 0, 0], 100));
        // Its minion (fallen2 with the xfer mods 17 and 6): records 16 / 19 are 0, no resist, the same velocity.
        let mut m = reg.unit(id).unwrap().clone();
        for u in [1u8, 2, 3, 4, 17, 6] {
            umod_init(&mut m, u, false, &init(5, 5)).unwrap();
        }
        assert_eq!((m.elem_add.clone(), m.resist_add, m.velocity_pct_add), (vec![crate::map_units::ElemAdd { elem: 3, min: 0, max: 0 }], [0; 6], 100));
        // Strong: unique records 15 / 13 (150 / 100) x 90 %; minion records 14 / 12 (75 / 50) x 90 %.
        let mut s = reg.unit(id).unwrap().clone();
        umod_init(&mut s, 5, true, &init(1, 1)).unwrap();
        assert_eq!((s.damage_pct_add, s.tohit_pct_add), (135, 90));
        let mut s = reg.unit(id).unwrap().clone();
        umod_init(&mut s, 5, false, &init(1, 1)).unwrap();
        assert_eq!((s.damage_pct_add, s.tohit_pct_add), (67, 45));
        // Fast: a slow kind (Velocity 1) clamps to 100; Velocity 20 -> 2048 / 20 - 128 = -26 -> 10; Velocity 0: nothing.
        for (v, want) in [(1, 100), (20, 10), (0, 0)] {
            let mut f = reg.unit(id).unwrap().clone();
            umod_init(&mut f, 6, true, &init(1, v)).unwrap();
            assert_eq!(f.velocity_pct_add, want, "Velocity {v}");
        }
        // Cold: level 28 + 3 = 31 (DM 20): 13 .. 20, cold length 5 x 31 + 100, cold resist + 75.
        let mut c = reg.unit(id).unwrap().clone();
        for u in [4u8, 18] {
            umod_init(&mut c, u, true, &init(28, 5)).unwrap();
        }
        assert_eq!((c.elem_add.clone(), c.cold_len_add, c.resist_add[4]), (vec![crate::map_units::ElemAdd { elem: 4, min: 13, max: 20 }], 255, 75));
        // Two elements stay two entries.
        umod_init(&mut c, 9, true, &init(28, 5)).unwrap();
        assert_eq!(c.elem_add.iter().map(|e| e.elem).collect::<Vec<_>>(), vec![4, 2]);
        // A mod without a ported init is named.
        let mut x = reg.unit(id).unwrap().clone();
        assert_eq!(umod_init(&mut x, 30, true, &init(1, 1)), Err("umod 30 (mod30) init not ported".into()));
    }

    /// Corpsefire (zombie1 Level 1, monstats poison resist 50, Mod1 27 spectral hit, 5..5 minions of its own
    /// class because zombie1 has no Minion1): boss + 300 % HP, level + 3, + 20 cold / fire / lightning (all below 75),
    /// poison unchanged; five zombie1 minions with mod 27 (xfer) and no resists.
    #[test]
    fn superunique_preset_spawns_corpsefire_with_spectral_resists() {
        let mut reg = UnitRegistry::new();
        let mut zombie = UnitKind::hell_bovine();
        zombie.monstats = "zombie1".into();
        zombie.minions = vec![];
        zombie.resist = [0, 0, 0, 0, 0, 50];
        zombie.hp_range = [10, 10];
        let kz = reg.add_kind(zombie);
        let mut s = MonsterSim::with_kind(kz, 3101, SpawnRules { despawn_hd: 10_000.0, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.rules.max_alive = 0;
        let t = boss_tables();
        let row = t.row_named("Corpsefire").unwrap().clone();
        assert_eq!((&row.mods[..], row.min_grp, row.max_grp), (&[27u8][..], 5, 5));
        s.bosses.push(PresetBoss { row, at: [100.0, 200.0], state: BossState::Waiting, minions: vec![], notes: vec![] });
        s.boss_tables = Some(t);
        let hidden = |_: [f32; 3]| true;
        let floor = |_: f32, _: f32| Some(0.0);
        s.tick_on(&mut reg, &Field, &Frame { player: [150.0, 0.0, 200.0], walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        let BossState::Live(boss) = s.bosses[0].state.clone() else { panic!("{:?}", s.bosses[0]) };
        let b = reg.unit(boss).unwrap().clone();
        assert_eq!((b.hp_max, b.level_add, b.resist_add, b.elem_add.len()), (40, 3, [0, 0, 20, 20, 20, 0], 0));
        assert!(s.bosses[0].notes.is_empty(), "{:?}", s.bosses[0].notes);
        let minions = s.bosses[0].minions.clone();
        assert_eq!(minions.len(), 5);
        for m in &minions {
            let u = reg.unit(*m).unwrap();
            assert_eq!((u.monstats.as_str(), &u.umods[..], u.hp_max, u.resist_add), ("zombie1", &[27u8][..], 20, [0; 6]));
        }
    }

    /// boss umods join: the boss and every minion register their unique mods in path's registry at
    /// the spawn (boss unique, minions the xfer mods, not unique; both with level + 3 of UMod4); the entry stays while the unit is
    /// in the registry (also as a corpse) and goes at its removal.
    #[test]
    fn superunique_umods_join_path_registry_until_removed() {
        let mut reg = UnitRegistry::new();
        let mut zombie = UnitKind::hell_bovine();
        zombie.monstats = "zombie1".into();
        zombie.minions = vec![];
        zombie.hp_range = [10, 10];
        let kz = reg.add_kind(zombie);
        let mut s = MonsterSim::with_kind(kz, 3101, SpawnRules { despawn_hd: 10_000.0, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.rules.max_alive = 0;
        let t = boss_tables();
        let row = t.row_named("Corpsefire").unwrap().clone();
        s.bosses.push(PresetBoss { row, at: [100.0, 200.0], state: BossState::Waiting, minions: vec![], notes: vec![] });
        s.boss_tables = Some(t);
        let hidden = |_: [f32; 3]| true;
        let floor = |_: f32, _: f32| Some(0.0);
        let frame = Frame { player: [150.0, 0.0, 200.0], walking: false, dt: 0.05, floor: &floor, hidden: &hidden };
        s.tick_on(&mut reg, &Field, &frame);
        let BossState::Live(boss) = s.bosses[0].state.clone() else { panic!("{:?}", s.bosses[0]) };
        let minions = s.bosses[0].minions.clone();
        assert_eq!(test_umods(boss), Some(crate::map_player_hit::UMods { mods: vec![27], unique: true, level: Some(4) }));
        for m in &minions {
            assert_eq!(test_umods(*m), Some(crate::map_player_hit::UMods { mods: vec![27], unique: false, level: Some(4) }));
        }
        // A dead minion keeps its entry (corpse in the registry); its removal drops it at the next tick.
        let m0 = minions[0];
        reg.unit_mut(m0).unwrap().hp = 0;
        s.tick_on(&mut reg, &Field, &frame);
        assert!(test_umods(m0).is_some());
        reg.remove(m0);
        s.tick_on(&mut reg, &Field, &frame);
        assert_eq!(test_umods(m0), None);
        assert!(test_umods(boss).is_some());
        assert_eq!(s.umods_registered.len(), minions.len());
    }

    /// boss SOURCE SpawnPresetMonster monplace branch: records 4 / 5 / 8 spawn their fixed class; place_bloodraven
    /// (record 5 of the installed monplace.txt) spawns one bloodraven, class Normal, no mods, no minions; killed stays
    /// killed, despawned alive waits again.
    #[test]
    fn monplace_preset_spawns_blood_raven() {
        let monplace = "code\nplace_nothing\nplace_npc_pack\nplace_unique_pack\nplace_champion\nplace_rogue_warner\nplace_bloodraven\nplace_rivermonster_right\n";
        assert_eq!(monplace_record(monplace, "place_bloodraven"), Some(5));
        assert_eq!(monplace_record(monplace, "Bishibosh"), None);
        assert_eq!((monplace_class(4), monplace_class(5), monplace_class(8), monplace_class(2)), (Some("navi"), Some("bloodraven"), Some("maggotqueen1"), None));
        let mut reg = UnitRegistry::new();
        let mut raven = UnitKind::hell_bovine();
        raven.monstats = "bloodraven".into();
        raven.hp_range = [323, 323];
        let kr = reg.add_kind(raven);
        let mut s = MonsterSim::with_kind(kr, 3101, SpawnRules { despawn_hd: 10_000.0, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.rules.max_alive = 0;
        s.places.push(PresetPlace { name: "place_bloodraven".into(), record: Some(5), class: "bloodraven".into(), at: [100.0, 200.0], state: BossState::Waiting });
        let hidden = |_: [f32; 3]| true;
        let floor = |_: f32, _: f32| Some(0.0);
        let frame = Frame { player: [150.0, 0.0, 200.0], walking: false, dt: 0.05, floor: &floor, hidden: &hidden };
        s.tick_on(&mut reg, &Field, &frame);
        let BossState::Live(id) = s.places[0].state.clone() else { panic!("{:?}", s.places[0]) };
        let u = reg.unit(id).unwrap().clone();
        assert_eq!((u.monstats.as_str(), u.class, u.umods.len(), reg.live_count()), ("bloodraven", UnitClass::Normal, 0, 1));
        reg.remove(id);
        s.tick_on(&mut reg, &Field, &frame);
        assert_eq!(s.places[0].state, BossState::Waiting);
        s.tick_on(&mut reg, &Field, &frame);
        let BossState::Live(id2) = s.places[0].state.clone() else { panic!("despawned alive waits and comes back: {:?}", s.places[0]) };
        assert_ne!(id, id2);
        assert_eq!(reg.damage(id2, 1_000_000, "test", None), crate::map_units::UnitHitResult::Killed);
        s.tick_on(&mut reg, &Field, &frame);
        assert_eq!(s.places[0].state, BossState::Killed);
    }

    /// A level is cleared once, at the death that leaves no live unit spawned in it and no waiting preset
    /// boss inside it; units spawned outside the level do not count; a despawned (removed alive) unit leaves the count.
    #[test]
    fn level_cleared_once_when_its_spawned_units_are_dead() {
        let mut reg = UnitRegistry::new();
        let k = reg.add_kind(UnitKind::hell_bovine());
        let mut s = MonsterSim::with_kind(k, 3101, SpawnRules { despawn_hd: 10_000.0, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.rules.max_alive = 0;
        let level = |name: &str, rect_hd: [f32; 4]| LevelSpawn { name: name.into(), level_id: 8, rect_hd, list: vec![], num_mon: 0, region: vec![], candidates: vec![], withheld: vec![] };
        s.levels = vec![level("Den of Evil", [0.0, 0.0, 500.0, 500.0]), level("Blood Moor", [500.0, 0.0, 1000.0, 500.0])];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        let frame = Frame { player: [5000.0, 0.0, 5000.0], walking: false, dt: 0.05, floor: &floor, hidden: &hidden };
        let (a, b, c) = (reg.spawn(k, [100.0, 0.0, 100.0], 0.0), reg.spawn(k, [200.0, 0.0, 100.0], 0.0), reg.spawn(k, [300.0, 0.0, 100.0], 0.0));
        let outside = reg.spawn(k, [700.0, 0.0, 100.0], 0.0);
        // A waiting preset boss in the Den keeps it uncleared.
        let t = boss_tables();
        s.bosses.push(PresetBoss { row: t.rows[0].clone(), at: [400.0, 400.0], state: BossState::Waiting, minions: vec![], notes: vec![] });
        let mut cur = 0;
        s.tick_on(&mut reg, &Field, &frame);
        reg.events_since(&mut cur);
        let cleared = |reg: &UnitRegistry, cur: &mut u64| reg.events_since(cur).into_iter().filter_map(|e| match e.kind { crate::map_units::UnitEventKind::LevelCleared { level } => Some((e.id, level)), _ => None }).collect::<Vec<_>>();
        reg.damage(a, 1_000_000, "test", None);
        s.tick_on(&mut reg, &Field, &frame);
        assert!(cleared(&reg, &mut cur).is_empty(), "b and c live");
        reg.remove(b);
        s.tick_on(&mut reg, &Field, &frame);
        reg.damage(c, 1_000_000, "test", None);
        s.tick_on(&mut reg, &Field, &frame);
        assert!(cleared(&reg, &mut cur).is_empty(), "the waiting preset boss");
        s.bosses[0].state = BossState::Killed;
        let d = reg.spawn(k, [150.0, 0.0, 150.0], 0.0);
        s.tick_on(&mut reg, &Field, &frame);
        reg.set_mode(a, UnitMode::Dead);
        reg.resurrect(outside, a).unwrap();
        reg.damage(d, 1_000_000, "test", None);
        s.tick_on(&mut reg, &Field, &frame);
        assert!(cleared(&reg, &mut cur).is_empty(), "the revived unit still counts in its spawn level");
        let e = reg.spawn(k, [120.0, 0.0, 120.0], 0.0);
        s.tick_on(&mut reg, &Field, &frame);
        reg.damage(e, 1_000_000, "test", None);
        reg.damage(a, 1_000_000, "test", None);
        s.tick_on(&mut reg, &Field, &frame);
        assert_eq!(cleared(&reg, &mut cur), vec![(a, "Den of Evil".to_string())]);
        // Once per level; the Blood Moor unit is still alive.
        let f = reg.spawn(k, [130.0, 0.0, 130.0], 0.0);
        s.tick_on(&mut reg, &Field, &frame);
        reg.damage(f, 1_000_000, "test", None);
        s.tick_on(&mut reg, &Field, &frame);
        assert!(cleared(&reg, &mut cur).is_empty());
        assert!(reg.unit(outside).unwrap().live());
        assert_eq!(s.levels_cleared, vec!["Den of Evil".to_string()]);
    }

    /// cleared -> music handoff: the Den of Evil (levels.txt Id 8, Quest 1) is handed off once, only after its
    /// waiting preset boss (Corpsefire's place) is killed and every unit spawned there is dead; a level without a quest
    /// (Blood Moor) is never handed off; a second clear event, a reset and a spawn-mode change hand off nothing again.
    #[test]
    fn cleared_handoff_is_one_shot_for_the_den_boss_encounter() {
        assert_eq!(quest_level_ids("Name\tId\tQuest\nExpansion\t\t\nAct 1 - Wilderness 1\t2\t0\nAct 1 - Cave 1\t8\t1\nAct 2 - Arcane\t74\t11\n"), vec![8, 74]);
        let mut reg = UnitRegistry::new();
        let k = reg.add_kind(UnitKind::hell_bovine());
        let mut s = MonsterSim::with_kind(k, 3101, SpawnRules { despawn_hd: 10_000.0, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.rules.max_alive = 0;
        s.cleared_quest_levels = vec![8, 74];
        let level = |name: &str, level_id: i32, rect_hd: [f32; 4]| LevelSpawn { name: name.into(), level_id, rect_hd, list: vec![], num_mon: 0, region: vec![], candidates: vec![], withheld: vec![] };
        s.levels = vec![level("Den of Evil", 8, [0.0, 0.0, 500.0, 500.0]), level("Blood Moor", 2, [500.0, 0.0, 1000.0, 500.0])];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        let frame = Frame { player: [5000.0, 0.0, 5000.0], walking: false, dt: 0.05, floor: &floor, hidden: &hidden };
        let t = boss_tables();
        s.bosses.push(PresetBoss { row: t.rows[0].clone(), at: [400.0, 400.0], state: BossState::Waiting, minions: vec![], notes: vec![] });
        let (a, b) = (reg.spawn(k, [100.0, 0.0, 100.0], 0.0), reg.spawn(k, [700.0, 0.0, 100.0], 0.0));
        let mut cur = 0;
        let mut handed = vec![];
        let mut step = |s: &mut MonsterSim, reg: &mut UnitRegistry, handed: &mut Vec<i32>| {
            s.tick_on(reg, &Field, &frame);
            let events = reg.events_since(&mut cur);
            handed.extend(s.cleared_handoff(&events));
        };
        step(&mut s, &mut reg, &mut handed);
        reg.damage(a, 1_000_000, "test", None);
        step(&mut s, &mut reg, &mut handed);
        assert!(handed.is_empty(), "the waiting preset boss holds the Den");
        // The boss encounter: spawned, then killed; the last Den unit's death clears the level.
        s.bosses[0].state = BossState::Killed;
        let c = reg.spawn(k, [150.0, 0.0, 150.0], 0.0);
        step(&mut s, &mut reg, &mut handed);
        reg.damage(c, 1_000_000, "test", None);
        step(&mut s, &mut reg, &mut handed);
        assert_eq!(handed, vec![8], "Den handed off once");
        assert_eq!(s.cleared_handed, vec![8]);
        // Blood Moor (no quest) clears: no handoff.
        reg.damage(b, 1_000_000, "test", None);
        step(&mut s, &mut reg, &mut handed);
        assert_eq!(s.levels_cleared, vec!["Den of Evil".to_string(), "Blood Moor".to_string()]);
        assert_eq!(handed, vec![8]);
        // A repeated clear event (after a reset or spawn change) hands off nothing.
        s.reset(&mut reg);
        let (mode, density) = (s.mode, s.density);
        s.set_spawn(&mut reg, mode, density);
        let d = reg.spawn(k, [120.0, 0.0, 120.0], 0.0);
        assert!(reg.level_cleared(d, "Den of Evil"));
        let events = reg.events_since(&mut cur);
        assert!(s.cleared_handoff(&events).is_empty());
        assert_eq!(s.cleared_handed, vec![8]);
    }

    /// players: the offline player count through the live spawn entry point (`MonsterSim::tick_on`): the
    /// default and a profile without the setting give the old one-player rolls; 8 players give an evil unit
    /// HP + 350 %, experience + 350 % and stat 100 = 8; a kind that is not evil keeps 1 and no bonus; a live change
    /// reaches only the next spawns; the env value follows the `/players` clamp; the attack-mode multiplier is 0 on
    /// Normal and 56 / 128 at 8 players on Nightmare / Hell.
    #[test]
    fn offline_player_count_scales_spawns() {
        use crate::map_units::*;
        // The input (option default 1, `/players` clamp).
        assert_eq!(PLAYERS_DEFAULT, 1);
        assert_eq!((parse_players("3"), parse_players(" 8 "), parse_players("0"), parse_players("12"), parse_players("x")), (Some(3), Some(8), Some(1), Some(8), None));
        assert_eq!([1, 2, 3, 8, 9].map(player_count_exp_bonus), [0, 50, 100, 350, 350]);
        assert_eq!(player_count_exp_bonus(10), 360);
        assert_eq!(player_count_bonus(8, 0), (8, 350, 350));
        assert_eq!(player_count_bonus(8, 1), (1, 0, 0), "good");
        assert_eq!(player_count_bonus(8, 2), (1, 0, 0), "neutral");
        assert_eq!(player_count_bonus(0, 0), (1, 0, 0), "one living player");
        // Attack-mode multiplier (expansion): Normal never scales; Nightmare / Hell from 2 players.
        assert_eq!(attack_mode_multiplier(8, 0, true), 0);
        assert_eq!(attack_mode_multiplier(1, 2, true), 0);
        assert_eq!([2, 3, 8].map(|n| attack_mode_multiplier(n, 1, true)), [8, 16, 56]);
        assert_eq!(attack_mode_multiplier(10, 2, true), 64);
        assert_eq!(attack_mode_multiplier(8, 2, false), 0);
        assert_eq!((attack_mode_bonus(100, 56), attack_mode_bonus(7, 8), attack_mode_bonus(100, 0)), (143, 7, 100));

        let player = [100.0, 0.0, 200.0];
        let hidden = far_hidden(player);
        let floor = |_: f32, _: f32| Some(0.0);
        let run = |players: Option<i32>, align: i32, ticks: usize| {
            let mut reg = UnitRegistry::new();
            let mut s = sim(&mut reg);
            {
                let k = reg.kind_mut(s.kind);
                k.hp_range = [159, 342];
                k.exp_base = 120;
                k.align = align;
            }
            if let Some(n) = players {
                s.players = n;
            }
            s.rules.max_alive = 3;
            for _ in 0..ticks {
                s.tick_on(&mut reg, &Field, &Frame { player, walking: true, dt: 0.05, floor: &floor, hidden: &hidden });
            }
            (reg, s)
        };
        // Default (no option set): the old one-player rolls, stat 100 = 1.
        let (reg, s) = run(None, 0, 40);
        assert_eq!(s.players, players_from_env());
        if std::env::var(PLAYERS_ENV).is_err() {
            assert_eq!(s.players, 1);
            assert_eq!(reg.live_count(), 3);
            for u in reg.units().iter() {
                let mut seed = D2Seed::for_unit(s.map_seed, u.id);
                let _ = roll_components(&mut seed, &reg.kind(s.kind).components);
                assert_eq!(u.hp, roll_hp(&mut seed, [159, 342], 0), "the old one-player roll");
                assert_eq!((u.players, u.exp), (1, 120));
            }
        }
        // 8 players, evil: same seeds, HP + 350 %, experience + 350 %.
        let (reg8, s8) = run(Some(8), 0, 40);
        assert_eq!(reg8.live_count(), 3);
        for u in reg8.units().iter() {
            let mut seed = D2Seed::for_unit(s8.map_seed, u.id);
            let _ = roll_components(&mut seed, &reg8.kind(s8.kind).components);
            let base = 159 + seed.roll_limited(342 - 159 + 1) as i32;
            assert_eq!(u.hp, base + base * 350 / 100);
            assert_eq!((u.hp_max, u.hp256), (u.hp, u.hp << 8));
            assert_eq!((u.players, u.exp), (8, 120 + 120 * 350 / 100));
        }
        // 8 players, a good kind: 1 player, no bonus.
        let (regg, sg) = run(Some(8), 1, 40);
        for u in regg.units().iter() {
            let mut seed = D2Seed::for_unit(sg.map_seed, u.id);
            let _ = roll_components(&mut seed, &regg.kind(sg.kind).components);
            assert_eq!(u.hp, roll_hp(&mut seed, [159, 342], 0));
            assert_eq!((u.players, u.exp), (1, 120));
        }
        // A live change: the living units keep their spawn values, the next spawns take the new count.
        let (mut regl, mut sl) = run(Some(1), 0, 40);
        let old: Vec<u64> = regl.units().iter().map(|u| u.id).collect();
        sl.set_players(5);
        assert_eq!(sl.players, 5);
        sl.set_players(12);
        assert_eq!(sl.players, 5, "SOURCE change handler: a value above 8 is ignored");
        sl.rules.max_alive = 6;
        for _ in 0..80 {
            sl.tick_on(&mut regl, &Field, &Frame { player, walking: true, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        assert!(regl.units().iter().any(|u| !old.contains(&u.id)), "new spawns");
        for u in regl.units().iter() {
            let want = if old.contains(&u.id) { 1 } else { 5 };
            assert_eq!(u.players, want, "unit {}", u.id);
            assert_eq!(u.exp, 120 + 120 * player_count_exp_bonus(want) / 100);
        }
    }

    /// players: a superunique boss spawned with 3 players takes the player count HP before its unique HP factor and
    /// stores stat 100 = 3 (boss and minions).
    #[test]
    fn superunique_spawn_takes_the_player_count() {
        let one = |players: i32| {
            let mut reg = UnitRegistry::new();
            let mut zombie = UnitKind::hell_bovine();
            zombie.monstats = "zombie1".into();
            zombie.minions = vec![];
            zombie.hp_range = [10, 10];
            zombie.exp_base = 9;
            let kz = reg.add_kind(zombie);
            let mut s = MonsterSim::with_kind(kz, 3101, SpawnRules { despawn_hd: 10_000.0, ..Default::default() });
            s.freeze_of = |_| Vec::new();
            s.rules.max_alive = 0;
            s.players = players;
            let t = boss_tables();
            let row = t.row_named("Corpsefire").unwrap().clone();
            s.bosses.push(PresetBoss { row, at: [100.0, 200.0], state: BossState::Waiting, minions: vec![], notes: vec![] });
            s.boss_tables = Some(t);
            let hidden = |_: [f32; 3]| true;
            let floor = |_: f32, _: f32| Some(0.0);
            s.tick_on(&mut reg, &Field, &Frame { player: [150.0, 0.0, 200.0], walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
            let BossState::Live(boss) = s.bosses[0].state.clone() else { panic!("{:?}", s.bosses[0]) };
            let minions = s.bosses[0].minions.clone();
            let b = reg.unit(boss).unwrap().clone();
            let m: Vec<_> = minions.iter().map(|m| reg.unit(*m).unwrap().clone()).collect();
            (b, m)
        };
        let (b1, m1) = one(1);
        let (b3, m3) = one(3);
        assert_eq!((b1.players, b3.players), (1, 3));
        assert!(!m3.is_empty());
        assert!(m3.iter().all(|u| u.players == 3), "{:?}", m3.iter().map(|u| (u.players, u.hp)).collect::<Vec<_>>());
        assert!(m1.iter().all(|u| u.players == 1));
        // HP + 100 % at 3 players, before the unique / minion HP factors (the same factor for both counts).
        assert_eq!(b3.hp, b1.hp * 2, "boss {} vs {}", b3.hp, b1.hp);
        assert_eq!(m3[0].hp, m1[0].hp * 2, "minion {} vs {}", m3[0].hp, m1[0].hp);
        assert_eq!((b1.exp, b3.exp, m3[0].exp), (9, 18, 18));
    }

    /// players: the experience rule on table rows (monstats Exp x monlvl XP / 100; NoRatio keeps the table value)
    /// and the Align column.
    #[test]
    fn monster_exp_and_align_from_tables() {
        let lvl = monlvl_t();
        let e = monster_exp(MONSTATS_T, &lvl, "hellbovine", 0, false, None).unwrap();
        assert_eq!((e.level, e.column.as_str(), e.pct, e.table, e.exp), (28, "XP", 250, 100, 250));
        let n = monster_exp(MONSTATS_T, &lvl, "hellbovine", 1, false, Some(64)).unwrap();
        assert_eq!((n.column.as_str(), n.pct, n.exp), ("XP(N)", 1164, 200 * 1164 / 100));
        let l = monster_exp(MONSTATS_T, &lvl, "hellbovine", 2, true, Some(70)).unwrap();
        assert_eq!((l.column.as_str(), l.exp), ("L-XP(H)", 300 * 3170 / 100));
        let f = monster_exp(MONSTATS_T, &lvl, "flat", 2, false, None).unwrap();
        assert_eq!(f.exp, 9, "NoRatio");
        let mut k = UnitKind::hell_bovine();
        let _ = apply_hp_tables(&mut k, MONSTATS_T, &lvl);
        assert_eq!(k.exp_base, 250);
        let ms2 = "Id\tSizeX\tSizeY\tMeleeRng\nhellbovine\t3\t3\t1\nflat\t1\t1\t1\n";
        let ms = "Id\tVelocity\tRun\tAlign\nhellbovine\t5\t7\t\nflat\t5\t7\t1\n";
        let (a, _) = kind_from_tables(UnitKind::hell_bovine(), ms, ms2);
        assert_eq!(a.align, 0, "empty Align = evil");
        let mut fk = UnitKind::hell_bovine();
        fk.monstats = "flat".into();
        let (b, _) = kind_from_tables(fk, ms, ms2);
        assert_eq!(b.align, 1);
    }

    #[test]
    fn resistant_stops_at_two_immunities() {
        let mut reg = UnitRegistry::new();
        let mut kind = UnitKind::hell_bovine();
        kind.resist = [0, 0, 0, 0, 75, 0];
        let k = reg.add_kind(kind);
        let id = reg.spawn(k, [0.0; 3], 0.0);
        let mut u = reg.unit(id).unwrap().clone();
        // Cold 75 + 40 = 115 (immune), fire 0 + 40, lightning 0 + 40.
        resistant(&mut u, [0, 0, 0, 0, 75, 0], 8, true);
        assert_eq!(u.resist_add, [0, 0, 40, 40, 40, 0]);
        // Fire enchanted on top: fire 40 + 75 = 115 (two immunities now).
        resistant(&mut u, [0, 0, 0, 0, 75, 0], 9, true);
        assert_eq!(u.resist_add, [0, 0, 115, 40, 40, 0]);
        // A third mod finds two immunities and adds nothing; a minion (not unique) never gets resists.
        resistant(&mut u, [0, 0, 0, 0, 75, 0], 17, true);
        assert_eq!(u.resist_add, [0, 0, 115, 40, 40, 0]);
        let mut m = reg.unit(id).unwrap().clone();
        resistant(&mut m, [0; 6], 8, false);
        assert_eq!(m.resist_add, [0; 6]);
    }

    /// The Bishibosh preset spawns once the character is near and the point is hidden: the boss is
    /// SuperUnique(0) with mods [8, 9], Unique HP +300 %, level +3, resists 8 then 9, fire damage from monlvl DM at
    /// level 5 x 66 % / 100 %, no regeneration; two fallen1 minions with the xfer mods, minion HP +100 %, no resists.
    /// Killed: never again (Stacks 0); despawned alive: waits again.
    #[test]
    fn superunique_preset_spawns_bishibosh_with_mods_and_minions() {
        let mut reg = UnitRegistry::new();
        let mut shaman = UnitKind::hell_bovine();
        shaman.monstats = "fallenshaman1".into();
        shaman.minions = vec!["fallen1".into()];
        shaman.resist = [0; 6];
        shaman.hp_range = [10, 10];
        let mut fallen = UnitKind::hell_bovine();
        fallen.monstats = "fallen1".into();
        fallen.resist = [0; 6];
        fallen.hp_range = [10, 10];
        let ks = reg.add_kind(shaman);
        reg.add_kind(fallen);
        let mut s = MonsterSim::with_kind(ks, 3101, SpawnRules { despawn_hd: 10_000.0, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.rules.max_alive = 0;
        let t = boss_tables();
        s.bosses.push(PresetBoss { row: t.rows[0].clone(), at: [100.0, 200.0], state: BossState::Waiting, minions: vec![], notes: vec![] });
        s.boss_tables = Some(t);
        let hidden = |_: [f32; 3]| true;
        let floor = |_: f32, _: f32| Some(0.0);
        let far = [1000.0, 0.0, 200.0];
        s.tick_on(&mut reg, &Field, &Frame { player: far, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        assert_eq!(s.bosses[0].state, BossState::Waiting, "900 HD away: beyond the spawn reach");
        let near = [150.0, 0.0, 200.0];
        s.tick_on(&mut reg, &Field, &Frame { player: near, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        let BossState::Live(boss) = s.bosses[0].state.clone() else { panic!("{:?}", s.bosses[0]) };
        let b = reg.unit(boss).unwrap().clone();
        assert_eq!((b.class.clone(), &b.umods[..]), (UnitClass::SuperUnique(0), &[8u8, 9][..]));
        assert_eq!((b.hp_max, b.hp, b.level_add, b.no_regen), (40, 40, 3, true));
        assert_eq!(b.resist_add, [0, 0, 115, 40, 40, 0]);
        assert_eq!(b.elem_add, vec![crate::map_units::ElemAdd { elem: 2, min: 2, max: 4 }]);
        let minions = s.bosses[0].minions.clone();
        assert_eq!(minions.len(), 2);
        for m in &minions {
            let u = reg.unit(*m).unwrap();
            assert_eq!((u.monstats.as_str(), u.class.clone(), &u.umods[..], u.hp_max, u.level_add, u.resist_add, u.no_regen), ("fallen1", UnitClass::Minion, &[8u8, 9][..], 20, 3, [0; 6], false));
            assert_eq!(u.elem_add, vec![crate::map_units::ElemAdd { elem: 2, min: 0, max: 0 }], "minion elemental % records 16 / 19 are 0");
        }
        assert_eq!(s.bosses_spawned, 1);
        // Despawned alive: waits, and spawns again.
        reg.remove(boss);
        s.tick_on(&mut reg, &Field, &Frame { player: far, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        assert_eq!(s.bosses[0].state, BossState::Waiting);
        s.tick_on(&mut reg, &Field, &Frame { player: near, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        let BossState::Live(boss2) = s.bosses[0].state.clone() else { panic!("{:?}", s.bosses[0]) };
        // Killed: never again.
        assert_eq!(reg.damage(boss2, 1_000_000, "test", None), crate::map_units::UnitHitResult::Killed);
        s.tick_on(&mut reg, &Field, &Frame { player: near, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        assert_eq!(s.bosses[0].state, BossState::Killed);
        assert_eq!(s.bosses_spawned, 2);
    }

    /// Open 200x200-cell field with a wall column at x = 60 cells (z 80..120).
    struct Field;
    impl PathGrid for Field {
        fn mask(&self, c: [i32; 2]) -> u16 {
            if c[0] < 0 || c[1] < 0 || c[0] >= 200 || c[1] >= 200 {
                return mask::BLANK | mask::WALL;
            }
            if c[0] == 60 && (80..120).contains(&c[1]) {
                mask::WALL
            } else {
                0
            }
        }
    }

    fn sim(reg: &mut UnitRegistry) -> MonsterSim {
        let k = reg.add_kind(UnitKind::hell_bovine());
        let mut s = MonsterSim::with_kind(k, 3101, SpawnRules { every_walk_s: 0.1, ..Default::default() });
        // The tests feed their own freeze hits (not the global ring of the particle tests).
        s.freeze_of = |_| Vec::new();
        // Nor the global chill registry (hitend `CHILL`, keyed by unit id; map_cold's
        // installed Chilling Armor test chills unit 1 and the test frame clock never ends it). Chill tests set their own.
        s.chill_of = |_| None;
        s
    }
    fn far_hidden(player: [f32; 3]) -> impl Fn([f32; 3]) -> bool {
        move |p| ((p[0] - player[0]).powi(2) + (p[2] - player[2]).powi(2)).sqrt() > 60.0
    }

    #[test]
    fn spawns_only_while_walking_outside_view_on_open_ground() {
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        let player = [100.0, 0.0, 200.0];
        let hidden = far_hidden(player);
        let floor = |_: f32, _: f32| Some(0.0);
        for _ in 0..20 {
            s.tick_on(&mut reg, &Field, &Frame { player, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        assert_eq!(reg.spawned, 0, "no spawn while standing");
        for _ in 0..4 {
            s.tick_on(&mut reg, &Field, &Frame { player, walking: true, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        assert!(reg.spawned >= 1);
        let mut cur = 0;
        let spawns: Vec<[f32; 3]> = reg.events_since(&mut cur).into_iter().filter(|e| matches!(e.kind, crate::map_units::UnitEventKind::Spawned)).map(|e| e.world).collect();
        assert_eq!(spawns.len() as u64, reg.spawned);
        for p in spawns {
            let d = ((p[0] - player[0]).powi(2) + (p[2] - player[2]).powi(2)).sqrt();
            assert!(d > 60.0 && d < 66.0, "nearest hidden point: {d}");
            assert!(path::walkable(&Field, path::cell_of([p[0], p[2]]), UnitSize::Small));
        }
    }

    #[test]
    fn spawn_respects_max_alive_and_town() {
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 3;
        let player = [100.0, 0.0, 200.0];
        let hidden = far_hidden(player);
        let floor = |_: f32, _: f32| Some(0.0);
        for _ in 0..40 {
            s.tick_on(&mut reg, &Field, &Frame { player, walking: true, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        assert_eq!(reg.live_count(), 3);
        // Each spawn has its RH component rolled from its own (map seed, unit id) seed.
        let k = reg.kind(s.kind).clone();
        for u in reg.units() {
            let mut seed = crate::map_units::D2Seed::for_unit(s.map_seed, u.id);
            let want = crate::map_units::roll_components(&mut seed, &k.components);
            assert_eq!(u.components, want);
            // The hp roll follows on the same seed.
            assert_eq!(u.hp, crate::map_units::roll_hp(&mut seed, k.hp_range, 0));
            assert_eq!(u.hp, u.hp_max);
            assert!(u.component_code(&k, crate::map_units::COMPONENT_RH).is_some());
        }
        let mut reg2 = UnitRegistry::new();
        let mut t = sim(&mut reg2);
        t.no_spawn.push([-1000.0, -1000.0, 1000.0, 1000.0]);
        for _ in 0..10 {
            t.tick_on(&mut reg2, &Field, &Frame { player, walking: true, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        assert_eq!(reg2.spawned, 0);
        assert!(t.spawn_fails > 0);
    }

    #[test]
    fn chases_around_a_wall_and_attacks_in_reach_then_dies() {
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 0;
        // Monster east of the wall, player west of it.
        let id = reg.spawn(s.kind, [150.0, 0.0, 200.0], 0.0);
        let player = [80.0, 0.0, 200.0];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        let mut attacked = false;
        let mut cur = 0;
        reg.events_since(&mut cur);
        for _ in 0..1200 {
            s.tick_on(&mut reg, &Field, &Frame { player, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
            let u = reg.unit(id).unwrap();
            assert!(path::walkable(&Field, path::cell_of([u.pos[0], u.pos[2]]), UnitSize::Small), "never inside the wall");
            if matches!(u.mode, UnitMode::Attack1 | UnitMode::Attack2) {
                attacked = true;
                break;
            }
        }
        assert!(attacked, "reached the player around the wall: {:?}", reg.unit(id));
        let ev = reg.events_since(&mut cur);
        assert!(ev.iter().any(|e| matches!(e.kind, crate::map_units::UnitEventKind::AttackStarted { .. })));
        assert_eq!(reg.damage(id, crate::map_units::SKILL_DAMAGE, "Fire Bolt", Some("firebolt")), crate::map_units::UnitHitResult::Killed);
        // Dead units no longer move.
        let p0 = reg.unit(id).unwrap().pos;
        for _ in 0..60 {
            s.tick_on(&mut reg, &Field, &Frame { player: [20.0, 0.0, 20.0], walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        let u = reg.unit(id).unwrap();
        assert_eq!(u.pos, p0);
        assert_eq!(u.mode, UnitMode::Dead);
    }

    /// A unit the renderer has not drawn yet neither moves nor
    /// attacks and no hit query, damage or state reaches it; it still counts toward the live limit. The stage that
    /// draws it releases it and it attacks; a unit spawned after a stage's snapshot stays held; no renderer = no hold.
    #[test]
    fn held_unit_neither_attacks_nor_is_hit_until_drawn() {
        use crate::map_units::{UnitHitResult, UnitEventKind, SKILL_DAMAGE};
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 0;
        reg.hold_new(true);
        let at = [105.0, 0.0, 200.0];
        let id = reg.spawn(s.kind, at, 0.0);
        let player = [100.0, 0.0, 200.0];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        let mut cur = 0;
        reg.events_since(&mut cur);
        let attacks = |reg: &mut UnitRegistry, s: &mut MonsterSim, cur: &mut u64| {
            let mut n = 0;
            for _ in 0..60 {
                s.tick_on(reg, &Field, &Frame { player, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
                n += reg.events_since(cur).iter().filter(|e| matches!(e.kind, UnitEventKind::AttackStarted { .. } | UnitEventKind::PlayerAttacked { .. })).count();
            }
            n
        };
        assert_eq!(attacks(&mut reg, &mut s, &mut cur), 0);
        assert!(reg.draw_held(id));
        assert!(reg.held_ticks >= 60);
        assert_eq!(reg.unit(id).unwrap().pos, at, "a held unit does not move");
        assert_eq!(reg.live_count(), 1, "a held unit counts toward the live limit");
        assert!(reg.units_in_radius(at, 50.0).is_empty());
        assert!(reg.segment_hit([90.0, 0.0, 200.0], [120.0, 0.0, 200.0], 2.0).is_none());
        assert!(reg.nearest_units(player, 1, 400.0, &[]).is_empty());
        assert_eq!(reg.damage(id, SKILL_DAMAGE, "Fire Bolt", Some("firebolt")), UnitHitResult::NoUnit);
        assert!(!reg.freeze(id, 50));
        assert!(!reg.stun(id, 50));
        assert!(!reg.poison(id, 256, 50, "Poison Dagger"));
        // A stage that saw it and deferred it keeps it held; the stage that drew it releases it.
        assert_eq!(reg.set_draw_held(&[id], &[id]), 1);
        assert_eq!(reg.set_draw_held(&[id], &[]), 0);
        assert!(attacks(&mut reg, &mut s, &mut cur) >= 1);
        assert_eq!(reg.units_in_radius(reg.unit(id).unwrap().pos, 50.0).len(), 1);
        // A unit spawned after the stage's snapshot stays held until a stage sees it.
        let late = reg.spawn(s.kind, [300.0, 0.0, 200.0], 0.0);
        reg.set_draw_held(&[id], &[]);
        assert!(reg.draw_held(late));
        // No renderer: nothing is held.
        reg.hold_new(false);
        assert!(!reg.draw_held(late));
        let free = reg.spawn(s.kind, [300.0, 0.0, 300.0], 0.0);
        assert!(!reg.draw_held(free));
    }

    /// The installed fallenshaman1 rows (monstats Skill1 Resurrect / Skill2 ShamanFire in
    /// seq_shamanresurrect, Sk lvl 1; skills.txt *Id 160 srvdofunc 85 srvmissilea shafire1, 181 Resurrect srvdofunc 97;
    /// monseq A2 frames 0..16, event 2 at frame 12; AnimData FSA2HTH 17 frames) give ShamanFire mode A2, action
    /// frame 12 of 17 and missile shafire1; Resurrect plays but its srvdofunc is withheld. The chain id moves the
    /// missile (a chain member 1 takes *ID + 1); a partial sequence and an unknown mode are withheld.
    #[test]
    fn kind_skills_from_the_installed_rows() {
        let monstats = "Id\tBaseId\tNextInClass\tSkill1\tSk1mode\tSk1lvl\tSkill2\tSk2mode\tSk2lvl\tSkill3\tSk3mode\tSk3lvl\n\
fallenshaman1\tfallenshaman1\tfallenshaman2\tResurrect\tseq_shamanresurrect\t1\tShamanFire\tseq_shamanresurrect\t1\t\t\t\n\
fallenshaman2\tfallenshaman1\t\t\t\t\tShamanFire\tA2\t3\tShamanFire\tSC\t1\n";
        let skills = "skill\t*Id\tsrvdofunc\tsrvmissilea\nShamanFire\t160\t85\tshafire1\nResurrect\t181\t97\t\n";
        let mut monseq = String::from("sequence\tmode\tframe\tdir\tevent\n");
        for f in 0..17 {
            monseq.push_str(&format!("seq_shamanresurrect\tA2\t{f}\t\t{}\n", if f == 12 { 2 } else { 0 }));
        }
        let missiles = "Missile\t*ID\nshafire1\t22\nshafire2\t23\n";
        let mut k = UnitKind::blank("fallenshaman1", "fallenshaman1");
        k.hit_frames = vec![("attack1".into(), 8, 17), ("attack2".into(), 12, 17)];
        k.clip_seconds = vec![("attack2".into(), 1.7)];
        let notes = kind_skills(&mut k, monstats, skills, &monseq, missiles);
        assert_eq!(k.skills.len(), 2, "{notes:?}");
        let fire = &k.skills[1];
        assert_eq!((fire.slot, fire.skill.as_str(), fire.skill_id, fire.srvdofunc, fire.missile.as_str(), fire.level), (2, "ShamanFire", 160, 85, "shafire1", 1));
        assert_eq!((fire.mode, fire.action), (Some(UnitMode::Attack2), Some((12, 17))));
        assert!(fire.note.is_empty(), "{notes:?}");
        assert!((k.cast_action_seconds(fire).unwrap() - 12.0 / 17.0 * 1.7).abs() < 1e-5);
        let res = &k.skills[0];
        assert_eq!((res.srvdofunc, res.mode, res.missile.as_str()), (97, Some(UnitMode::Attack2), ""));
        assert!(res.note.is_empty(), "{}", res.note);
        // Chain member 1: shafire1 *ID 22 + 1 = shafire2; plain A2 takes the AnimData action frame; SC is withheld.
        assert_eq!(chain_id(monstats, "fallenshaman2"), Some(1));
        let mut k2 = UnitKind::blank("fallenshaman2", "fallenshaman1");
        k2.hit_frames = k.hit_frames.clone();
        kind_skills(&mut k2, monstats, skills, &monseq, missiles);
        assert_eq!((k2.skills[0].missile.as_str(), k2.skills[0].mode, k2.skills[0].action, k2.skills[0].level), ("shafire2", Some(UnitMode::Attack2), Some((12, 17)), 3));
        assert_eq!(k2.skills[1].mode, None);
        // SC is a cast mode now; without the kind's AnimData SC record it stays withheld.
        assert!(k2.skills[1].note.contains("mode SC: no AnimData action frame"), "{}", k2.skills[1].note);
        // A sequence that is not the whole clip (AnimData 19 frames) is withheld.
        let mut k3 = UnitKind::blank("fallenshaman1", "fallenshaman1");
        k3.hit_frames = vec![("attack2".into(), 8, 19)];
        kind_skills(&mut k3, monstats, skills, &monseq, missiles);
        assert_eq!(k3.skills[1].mode, None);
        assert!(k3.skills[1].note.contains("partial sequences UNRESOLVED"), "{}", k3.skills[1].note);
    }

    /// A cast plays its skill's mode (AttackStarted, then SkillStarted), acts once at the skill's
    /// action frame (SkillAction, before the mode's own melee hit frame would have come) and never emits a melee
    /// PlayerAttacked, even with the character in reach. Without a monster AI the srvdofunc is counted as withheld.
    /// The next mode change ends the cast; a withheld skill (no mode) does not start.
    #[test]
    fn cast_acts_at_the_skill_action_frame_without_a_melee_hit() {
        use crate::map_units::{MonSkill, UnitEventKind};
        let mut reg = UnitRegistry::new();
        let mut base = UnitKind::hell_bovine();
        base.skills = vec![
            MonSkill { slot: 2, skill: "ShamanFire".into(), skill_id: 160, srvdofunc: 85, missile: "shafire1".into(), level: 1, mode_cell: "seq_shamanresurrect".into(), mode: Some(UnitMode::Attack2), action: Some((12, 19)), events: vec![], note: String::new() },
            MonSkill { slot: 3, skill: "Nope".into(), ..Default::default() },
        ];
        let k = reg.add_kind(base);
        let mut s = MonsterSim::with_kind(k, 3101, SpawnRules { every_walk_s: 0.1, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.chill_of = |_| None; // not the global chill registry (see `sim`)
        s.rules.max_alive = 0;
        let id = reg.spawn(s.kind, [105.0, 0.0, 200.0], 0.0);
        let player = [100.0, 0.0, 200.0];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        let mut cur = 0;
        reg.events_since(&mut cur);
        assert!(!reg.start_skill(id, 1, 1, player, None), "a withheld skill does not start");
        assert!(reg.start_skill(id, 0, 1, player, None));
        let ev = reg.events_since(&mut cur);
        assert!(matches!(&ev[0].kind, UnitEventKind::AttackStarted { clip } if clip == "attack2"), "{ev:?}");
        assert!(matches!(&ev[1].kind, UnitEventKind::SkillStarted { skill, skill_id: 160, sequence, clip, .. } if skill == "ShamanFire" && sequence == "seq_shamanresurrect" && clip == "attack2"), "{ev:?}");
        let action_s = reg.kind(s.kind).cast_action_seconds(&reg.kind(s.kind).skills[0]).unwrap();
        assert!(action_s > reg.kind(s.kind).hit_seconds("attack2").unwrap());
        let (mut actions, mut melee, mut t, mut at) = (0, 0, 0.0f32, 0.0f32);
        while t < 1.0 {
            s.tick_on(&mut reg, &Field, &Frame { player, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
            t += 0.05;
            for e in reg.events_since(&mut cur) {
                match e.kind {
                    UnitEventKind::SkillAction { srvdofunc: 85, missile: Some(m), level: 1, .. } if m == "shafire1" => {
                        actions += 1;
                        at = t;
                    }
                    UnitEventKind::PlayerAttacked { .. } => melee += 1,
                    _ => {}
                }
            }
        }
        assert_eq!((actions, melee), (1, 0));
        assert!((at - action_s).abs() <= 0.05 + 1e-4, "{at} vs {action_s}");
        assert_eq!(s.casts.get(&format!("{}/ShamanFire", reg.kind(s.kind).monstats)), Some(&[1, 0, 1]));
        assert!(reg.unit(id).unwrap().cast.is_some());
        reg.set_mode(id, UnitMode::Neutral);
        assert!(reg.unit(id).unwrap().cast.is_none());
        assert!(reg.skill_action(id).is_none());
    }

    /// resurrect: a Resurrect cast (srvdofunc 97) at its action frame raises the target corpse: full life, live
    /// again, the no-experience flag, the kind's ResurrectMode S1 (`skill1` clip) and then neutral; `Resurrected` names
    /// the caster. A cast at a live unit, at a corpse whose cell is taken, or without a target changes nothing.
    #[test]
    fn resurrect_raises_the_corpse_in_its_resurrect_mode() {
        use crate::map_units::{UnitHitResult, MonSkill, UnitEventKind};
        let mut reg = UnitRegistry::new();
        let mut base = UnitKind::hell_bovine();
        base.skills = vec![MonSkill { slot: 1, skill: "Resurrect".into(), skill_id: 181, srvdofunc: 97, missile: String::new(), level: 1, mode_cell: "seq_shamanresurrect".into(), mode: Some(UnitMode::Attack2), action: Some((12, 17)), events: vec![], note: String::new() }];
        base.resurrect_mode = Some(UnitMode::Skill1);
        base.clip_seconds.push(("skill1".into(), 1.2));
        let k = reg.add_kind(base);
        let mut s = MonsterSim::with_kind(k, 3101, SpawnRules { every_walk_s: 0.1, despawn_hd: 10_000.0, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.chill_of = |_| None; // not the global chill registry (see `sim`)
        s.rules.max_alive = 0;
        let player = [400.0, 0.0, 400.0];
        let caster = reg.spawn(s.kind, [100.0, 0.0, 200.0], 0.0);
        let corpse = reg.spawn(s.kind, [130.0, 0.0, 200.0], 0.0);
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        let mut tick = |s: &mut MonsterSim, reg: &mut UnitRegistry, secs: f32| {
            let mut t = 0.0;
            while t < secs {
                s.tick_on(reg, &Field, &Frame { player, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
                t += 0.05;
            }
        };
        // At a live unit: nothing happens.
        assert!(reg.start_skill(caster, 0, 1, player, Some(corpse)));
        tick(&mut s, &mut reg, 1.0);
        assert_eq!(s.resurrected, 0);
        assert!(reg.unit(corpse).unwrap().live(), "a live target is no corpse; its AI keeps it walking");
        // Kill it, let the death clip end.
        let hp_max = reg.unit(corpse).unwrap().hp_max;
        assert_eq!(reg.damage(corpse, 1_000_000, "test", None), UnitHitResult::Killed);
        tick(&mut s, &mut reg, 3.0);
        assert_eq!(reg.unit(corpse).unwrap().mode, UnitMode::Dead);
        let mut cur = 0;
        reg.events_since(&mut cur);
        reg.set_mode(caster, UnitMode::Neutral);
        assert!(reg.start_skill(caster, 0, 1, player, Some(corpse)));
        tick(&mut s, &mut reg, 1.0);
        assert_eq!(s.resurrected, 1);
        let u = reg.unit(corpse).unwrap();
        assert!(u.live() && u.no_xp && u.hp == hp_max, "{u:?}");
        assert!(matches!(u.mode, UnitMode::Skill1 | UnitMode::Neutral), "{:?}", u.mode);
        let ev = reg.events_since(&mut cur);
        assert!(ev.iter().any(|e| e.id == corpse && e.kind == UnitEventKind::Resurrected { by: caster, mode: "S1".into() }), "{ev:?}");
        assert_eq!(s.casts.get(&format!("{}/Resurrect", reg.kind(s.kind).monstats)), Some(&[2, 1, 1]));
        // The rise ends in neutral.
        tick(&mut s, &mut reg, 1.5);
        assert!(reg.unit(corpse).unwrap().mode != UnitMode::Skill1, "the S1 rise is a one-shot");
        // Without a target: withheld, counted.
        reg.set_mode(caster, UnitMode::Neutral);
        assert!(reg.start_skill(caster, 0, 1, player, None));
        tick(&mut s, &mut reg, 1.0);
        assert_eq!(s.resurrected, 1);
    }

    #[test]
    fn attack_hit_frame_emits_player_attacked_only_in_reach() {
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 0;
        let kind = reg.kind(s.kind).clone();
        assert!((kind.hit_seconds("attack1").unwrap() - 9.0 / 19.0 * 1.1666667).abs() < 1e-5);
        assert!((kind.hit_seconds("attack2").unwrap() - 8.0 / 19.0 * 1.0666667).abs() < 1e-5);
        assert_eq!(kind.hit_seconds("walk"), None);
        // Cow 5 HD east of the player: cell offset 2, in the classic melee range, attacks at once.
        let id = reg.spawn(s.kind, [105.0, 0.0, 200.0], 0.0);
        let player = [100.0, 0.0, 200.0];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        let mut cur = 0;
        reg.events_since(&mut cur);
        let mut attacked = vec![];
        let mut starts = 0;
        for _ in 0..60 {
            s.tick_on(&mut reg, &Field, &Frame { player, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
            for e in reg.events_since(&mut cur) {
                match e.kind {
                    crate::map_units::UnitEventKind::AttackStarted { .. } => starts += 1,
                    crate::map_units::UnitEventKind::PlayerAttacked { attacker, direction, melee, target, .. } => attacked.push((attacker, direction, melee, target)),
                    _ => {}
                }
            }
        }
        assert!(starts >= 2, "{starts}");
        // One blow per attack whose hit frame passed (3 s of attacks of 1.07..1.17 s).
        assert!(attacked.len() >= 2 && attacked.len() <= starts, "{attacked:?} starts {starts}");
        for (a, d, m, t) in &attacked {
            assert_eq!((*a, *m, *t), (id, true, player));
            // From the cow (east) toward the player (west): direction pi.
            assert!((d.abs() - std::f32::consts::PI).abs() < 1e-4, "{d}");
        }
        assert_eq!(reg.player_attacks as usize, attacked.len());
        assert_eq!(reg.unit(id).unwrap().hp, reg.unit(id).unwrap().hp_max, "no hp change");
        // Player out of reach when the hit frame passes: no event.
        let mut reg2 = UnitRegistry::new();
        let mut t = sim(&mut reg2);
        t.rules.max_alive = 0;
        reg2.spawn(t.kind, [105.0, 0.0, 200.0], 0.0);
        t.tick_on(&mut reg2, &Field, &Frame { player, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        let away = [160.0, 0.0, 200.0];
        for _ in 0..20 {
            t.tick_on(&mut reg2, &Field, &Frame { player: away, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        assert_eq!(reg2.player_attacks, 0);
    }

    /// The stop distance in sub-tiles. A cow walking in along an axis on open ground stops
    /// and attacks at cell offset 4 (classic range: distance 2 <= MeleeRng 2 + 1; offset 5 = 4 is out);
    /// a small monster (SizeX 1, MeleeRng 0) at offset 3.
    #[test]
    fn walks_in_and_stops_at_the_classic_melee_range() {
        let stop = |size: u32, rng: u32| -> i32 {
            let mut reg = UnitRegistry::new();
            let mut k = UnitKind::hell_bovine();
            k.size = [size, size];
            k.radius_hd = UnitKind::radius_from_size(k.size);
            k.melee_rng = rng;
            let ki = reg.add_kind(k);
            let mut s = MonsterSim::with_kind(ki, 3101, SpawnRules { max_alive: 0, ..Default::default() });
            // Not the global freeze ring and chill registry of the particle tests (see `sim`).
            s.freeze_of = |_| Vec::new();
            s.chill_of = |_| None;
            let id = reg.spawn(ki, [141.0, 0.0, 301.0], 0.0);
            let player = [101.0, 0.0, 301.0];
            let hidden = |_: [f32; 3]| false;
            let floor = |_: f32, _: f32| Some(0.0);
            for _ in 0..400 {
                s.tick_on(&mut reg, &Field, &Frame { player, walking: false, dt: 0.02, floor: &floor, hidden: &hidden });
                let u = reg.unit(id).unwrap();
                if matches!(u.mode, UnitMode::Attack1 | UnitMode::Attack2) {
                    let (a, b) = (path::cell_of([u.pos[0], u.pos[2]]), path::cell_of([player[0], player[2]]));
                    return (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
                }
            }
            panic!("never attacked: {:?}", reg.unit(id));
        };
        assert_eq!(stop(2, 2), 4, "Hell Bovine stops 4 sub-tiles away");
        assert_eq!(stop(1, 0), 3, "small monster stops 3 sub-tiles away");
    }

    const MONSTATS_T: &str = "Id\thcIdx\tLevel\tLevel(N)\tLevel(H)\tNoRatio\tboss\tminHP\tmaxHP\tMinHP(N)\tMaxHP(N)\tMinHP(H)\tMaxHP(H)\tExp\tExp(N)\tExp(H)\n\
        hellbovine\t391\t28\t61\t81\t\t\t133\t285\t220\t270\t220\t270\t100\t200\t300\n\
        flat\t1\t3\t3\t3\t1\t\t10\t20\t30\t40\t50\t60\t7\t8\t9\n";

    fn monlvl_t() -> String {
        let mut s = String::from("Level\tHP\tHP(N)\tHP(H)\tL-HP\tL-HP(N)\tL-HP(H)\tXP\tXP(N)\tXP(H)\tL-XP\tL-XP(N)\tL-XP(H)\n");
        for l in 0..=110 {
            let hp = if l == 28 { 120 } else { l + 1 };
            let xp = if l == 28 { 250 } else { l + 2 };
            s += &format!("{l}\t{hp}\t{}\t{}\t{hp}\t{}\t{}\t{xp}\t{}\t{}\t{xp}\t{}\t{}\n", 1000 + l, 2000 + l, 1000 + l, 3000 + l, 1100 + l, 2100 + l, 1100 + l, 3100 + l);
        }
        s
    }

    /// The classic hp rule on table rows. Hell Bovine Normal: level 28, monlvl HP 120 %,
    /// 133 / 285 -> 159 .. 342.
    #[test]
    fn monster_hp_follows_the_classic_rule() {
        let lvl = monlvl_t();
        let h = monster_hp(MONSTATS_T, &lvl, "hellbovine", 0, false, None).unwrap();
        assert_eq!((h.level, h.monlvl_pct, h.table_hp, h.range), (28, 120, [133, 285], [159, 342]));
        assert_eq!(h.monlvl_column, "HP");
        // Nightmare (expansion, not NoRatio / boss): the area level, monlvl HP(N).
        assert!(monster_hp(MONSTATS_T, &lvl, "hellbovine", 1, false, None).is_err(), "area level needed");
        let n = monster_hp(MONSTATS_T, &lvl, "hellbovine", 1, false, Some(64)).unwrap();
        assert_eq!((n.level, n.monlvl_pct, n.range), (64, 1064, [220 * 1064 / 100, 270 * 1064 / 100]));
        // Hell with the ladder columns; levels above the table clamp to the last record.
        let l = monster_hp(MONSTATS_T, &lvl, "hellbovine", 2, true, Some(500)).unwrap();
        assert_eq!((l.level, l.monlvl_column.as_str(), l.monlvl_pct), (110, "L-HP(H)", 3110));
        // NoRatio: the table values as they are, monstats level even on Hell.
        let f = monster_hp(MONSTATS_T, &lvl, "flat", 2, false, None).unwrap();
        assert_eq!((f.level, f.range), (3, [50, 60]));
        assert!(monster_hp(MONSTATS_T, &lvl, "nosuch", 0, false, None).is_err());
        let mut k = UnitKind::hell_bovine();
        assert_eq!(k.hp_range, [1, 1], "without tables: the AUTHORED one hit");
        let notes = apply_hp_tables(&mut k, MONSTATS_T, &lvl);
        if one_hit() {
            assert_eq!(k.hp_range, [1, 1]);
        } else {
            assert!(notes.is_empty(), "{notes:?}");
            assert_eq!(k.hp_range, [159, 342]);
            assert!(k.hp_note.contains("level 28"), "{}", k.hp_note);
        }
    }

    /// fallens21160 (M1): S2 takes the walk / run chill branch like S1 (SOURCE D2MOO classic gaMonModesAnimModulators
    /// rows 8 and 9), and a kind takes `mS2` from monstats2.
    #[test]
    fn fallen_skill2_mode_flag_and_chill_branch() {
        for cold in [-50, -25, 0] {
            assert_eq!(chill_clip_rate(cold, UnitMode::Skill2), chill_clip_rate(cold, UnitMode::Skill1));
            assert_eq!(chill_clip_rate(cold, UnitMode::Skill2), chill_clip_rate(cold, UnitMode::Walk));
        }
        let monstats = "Id	Velocity	Run
fallen1	5	8
";
        let (k, _) = kind_from_tables(UnitKind { monstats: "fallen1".into(), ..UnitKind::hell_bovine() }, monstats, "Id	mS2
fallen1	1
");
        assert!(k.skill2_mode);
        let (k, _) = kind_from_tables(UnitKind { monstats: "fallen1".into(), ..UnitKind::hell_bovine() }, monstats, "Id	mS2
fallen1	0
");
        assert!(!k.skill2_mode);
    }

    /// fallens21160 (M1): installed monstats2: the registered Fallen kinds have S2 (mS2 1), the other registered Blood Moor
    /// / Cold Plains kinds do not (their AI never chooses S2 either).
    #[test]
    #[ignore = "installed game files (D2R_GAME_FILES)"]
    fn installed_fallen_skill2_mode() {
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map(|b| String::from_utf8_lossy(&b).into_owned());
        let (Ok(ms), Ok(ms2)) = (read("data/global/excel/monstats.txt"), read("data/global/excel/monstats2.txt")) else {
            panic!("installed monstats / monstats2 not readable");
        };
        for (id, s2) in [("fallen1", true), ("fallen2", true), ("zombie1", false), ("quillrat1", false), ("brute1", false), ("corruptrogue1", false), ("cr_lancer1", false), ("hellbovine", false)] {
            let (k, notes) = kind_from_tables(UnitKind { monstats: id.into(), ..UnitKind::hell_bovine() }, &ms, &ms2);
            assert_eq!(k.skill2_mode, s2, "{id}: {notes:?}");
        }
    }

    /// With the installed tables, Hell Bovine on Normal is level 28 with 159.. 342 hp, and the
    /// Normal monlvl HP equals L-HP in every record (so the ladder choice does not change Normal).
    #[test]
    fn installed_hell_bovine_hp() {
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map(|b| String::from_utf8_lossy(&b).into_owned());
        let (ms, lvl) = (read("data/global/excel/monstats.txt").unwrap(), read("data/global/excel/monlvl.txt").unwrap());
        let h = monster_hp(&ms, &lvl, "hellbovine", 0, false, None).unwrap();
        println!("{h:?}");
        assert_eq!((h.level, h.monlvl_pct, h.table_hp, h.range), (28, 120, [133, 285], [159, 342]));
        let l = monster_hp(&ms, &lvl, "hellbovine", 0, true, None).unwrap();
        assert_eq!(l.range, h.range);
        let mut lines = lvl.lines();
        let head: Vec<&str> = lines.next().unwrap().split('\t').map(str::trim).collect();
        let (a, b) = (head.iter().position(|h| *h == "HP").unwrap(), head.iter().position(|h| *h == "L-HP").unwrap());
        for (i, l) in lines.enumerate() {
            let c: Vec<&str> = l.split('\t').map(str::trim).collect();
            if c.len() > a.max(b) {
                assert_eq!(c[a], c[b], "record {i}");
                assert_eq!(c[0], i.to_string(), "record {i} is level {i}");
            }
        }
    }

    /// players: with the installed tables, every registered kind is evil (Align empty) and has its Normal experience
    /// (Hell Bovine 140 x monlvl XP 576 % at level 28 = 806; Fallen 61 x 30 % = 18); an NPC row (Align 1) takes no
    /// player count; an 8-player Fallen spawn through the live entry point has HP + 350 % and experience 18 + 63.
    #[test]
    fn installed_player_count_inputs() {
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map(|b| String::from_utf8_lossy(&b).into_owned());
        let (ms, ms2, lvl) = (read("data/global/excel/monstats.txt").unwrap(), read("data/global/excel/monstats2.txt").unwrap(), read("data/global/excel/monlvl.txt").unwrap());
        let mut exp = std::collections::BTreeMap::new();
        for id in APPROVED_KINDS.iter().map(|k| k.monstats) {
            let mut base = UnitKind::hell_bovine();
            base.monstats = id.to_string();
            let (mut k, _) = kind_from_tables(base, &ms, &ms2);
            let _ = apply_hp_tables(&mut k, &ms, &lvl);
            assert_eq!(k.align, 0, "{id} is evil");
            assert!(k.exp_base > 0, "{id} experience");
            exp.insert(id.to_string(), k.exp_base);
        }
        println!("installed players Normal experience: {exp:?}");
        assert_eq!((exp["hellbovine"], exp["fallen1"]), (806, 18));
        let mut npc = UnitKind::hell_bovine();
        npc.monstats = "akara".into();
        let (npc, _) = kind_from_tables(npc, &ms, &ms2);
        assert_eq!(npc.align, 1);
        assert_eq!(crate::map_units::player_count_bonus(8, npc.align), (1, 0, 0));
        // Live entry point: 8 players, installed Fallen.
        let mut base = UnitKind::hell_bovine();
        base.monstats = "fallen1".into();
        let (mut fallen, _) = kind_from_tables(base, &ms, &ms2);
        let _ = apply_hp_tables(&mut fallen, &ms, &lvl);
        let mut reg = UnitRegistry::new();
        let range = fallen.hp_range;
        let k = reg.add_kind(fallen);
        let mut s = MonsterSim::with_kind(k, 3101, SpawnRules { every_walk_s: 0.1, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.rules.max_alive = 2;
        s.players = 8;
        let player = [100.0, 0.0, 200.0];
        let hidden = far_hidden(player);
        let floor = |_: f32, _: f32| Some(0.0);
        for _ in 0..40 {
            s.tick_on(&mut reg, &Field, &Frame { player, walking: true, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        assert!(reg.live_count() > 0);
        for u in reg.units().iter() {
            assert_eq!((u.players, u.exp), (8, 18 + 18 * 350 / 100));
            if !one_hit() {
                assert!(u.hp >= range[0] * 9 / 2 && u.hp <= range[1] * 9 / 2, "hp {} range {range:?}", u.hp);
            }
        }
    }

    /// players scripted bosses: the real andariel `spawn_kind_step` (the step behind D2R_ANDARIEL_SPAWN /
    /// D2R_DURIEL_SPAWN) run inside [`MonsterSim::scripted_spawns`] gives the installed Andariel and Duriel
    /// the spawn-time rules with the applied count: 1 player = the one-player hp roll in the installed range, stat 1,
    /// Normal experience; 3 players = hp x2, stat 3, experience + 100 %. A Fallen living before the spawns keeps its hp,
    /// count and experience.
    #[test]
    fn scripted_boss_spawns_take_the_player_count() {
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map(|b| String::from_utf8_lossy(&b).into_owned());
        let (ms, ms2, lvl) = (read("data/global/excel/monstats.txt").unwrap(), read("data/global/excel/monstats2.txt").unwrap(), read("data/global/excel/monlvl.txt").unwrap());
        let kind = |id: &str| {
            let mut base = UnitKind::hell_bovine();
            base.monstats = id.to_string();
            let (mut k, _) = kind_from_tables(base, &ms, &ms2);
            let _ = apply_hp_tables(&mut k, &ms, &lvl);
            k
        };
        let player = [100.0, 0.0, 200.0];
        let floor = |_: f32, _: f32| Some(0.0);
        let mut rows = vec![];
        for players in [1, 3] {
            let mut reg = UnitRegistry::new();
            let fallen = reg.add_kind(kind("fallen1"));
            let mut bosses = vec![];
            for id in ["andariel", "duriel"] {
                let k = kind(id);
                assert_eq!(k.align, 0, "{id} is evil");
                bosses.push((id, k.hp_range, k.exp_base));
                reg.add_kind(k);
            }
            let mut s = MonsterSim::with_kind(fallen, 3101, SpawnRules::default());
            s.freeze_of = |_| Vec::new();
            // A unit living before the spawns, made at one player.
            let (old, _) = s.spawn_unit(&mut reg, fallen, [140.0, 0.0, 200.0], 0.0);
            let before = reg.unit(old).map(|u| (u.hp, u.hp_max, u.players, u.exp)).unwrap();
            assert_eq!((before.2, before.3), (1, 18));
            s.set_players(players);
            let made = s.scripted_spawns(&mut reg, |r| {
                for (n, (id, ..)) in bosses.iter().enumerate() {
                    let mut clock = crate::andariel::SpawnClock { t: 0.0, done: false };
                    let got = crate::andariel::spawn_kind_step(&mut clock, Some((0.0, 40.0 + 20.0 * n as f32)), true, id, "TEST", r, &Field, player, 0.05, &floor);
                    assert!(got.is_some(), "{id} scripted spawn");
                }
            });
            assert_eq!(made.len(), 2);
            assert_eq!(reg.unit(old).map(|u| (u.hp, u.hp_max, u.players, u.exp)), Some(before), "living unit unchanged");
            let num = if players == 3 { 2 } else { 1 };
            for (id, (name, range, exp)) in made.iter().zip(&bosses) {
                let u = reg.unit(*id).unwrap();
                assert_eq!(reg.kind(u.kind).monstats, *name);
                assert_eq!((u.players, u.exp), (players, exp + exp * crate::map_units::player_count_exp_bonus(players) / 100), "{name}");
                assert_eq!(u.hp, u.hp_max);
                if !one_hit() {
                    assert!(u.hp_max >= range[0] * num && u.hp_max <= range[1] * num, "{name} hp {} range {range:?} x{num}", u.hp_max);
                }
                rows.push((players, name.to_string(), u.hp_max, u.exp));
            }
        }
        println!("players scripted bosses (players, kind, hp, experience): {rows:?}");
    }

    /// OP8 ordinary Play chain on the CPU: ui's Options store (default, then the row moved to 3) -> its publish /
    /// `gameplay::players()` -> the play-frame step [`crate::map_units::option_players_step`] -> the sim's live
    /// setter -> `tick_on` spawns of the installed Fallen (monstats / monstats2 / monlvl): default spawns keep the
    /// one-player HP roll, experience 18 and stat 100 = 1; after the change the next spawns take HP + 100 %, experience
    /// 36 and stat 100 = 3 while the living units keep theirs (SOURCE: set at the spawn).
    #[cfg(feature = "map-viewer")]
    #[test]
    fn options_row_reaches_installed_spawns() {
        use d2r_ui::options::store::{gameplay, MemBackend, Store};
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map(|b| String::from_utf8_lossy(&b).into_owned());
        let (ms, ms2, lvl) = (read("data/global/excel/monstats.txt").unwrap(), read("data/global/excel/monstats2.txt").unwrap(), read("data/global/excel/monlvl.txt").unwrap());
        let mut base = UnitKind::hell_bovine();
        base.monstats = "fallen1".into();
        let (mut fallen, _) = kind_from_tables(base, &ms, &ms2);
        let _ = apply_hp_tables(&mut fallen, &ms, &lvl);
        assert_eq!((fallen.align, fallen.exp_base), (0, 18), "installed Fallen: evil, Normal experience 61 x 30 %");
        let range = fallen.hp_range;
        let mut reg = UnitRegistry::new();
        let k = reg.add_kind(fallen);
        let mut s = MonsterSim::with_kind(k, 3101, SpawnRules { every_walk_s: 0.1, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.rules.max_alive = 3;
        s.players = crate::map_units::PLAYERS_DEFAULT;
        let player = [100.0, 0.0, 200.0];
        let hidden = far_hidden(player);
        let floor = |_: f32, _: f32| Some(0.0);
        let seen = std::sync::atomic::AtomicU8::new(0);
        let mut store = Store::load(Box::new(MemBackend::default()), |_| None);
        // One play frame: the reader step, then the spawn tick.
        let frame = |s: &mut MonsterSim, reg: &mut UnitRegistry, published: u8| {
            let applied = crate::map_units::option_players_step(&seen, published, |n| {
                s.set_players(n);
                s.players == n
            });
            s.tick_on(reg, &Field, &Frame { player, walking: true, dt: 0.05, floor: &floor, hidden: &hidden });
            applied
        };
        assert_eq!(frame(&mut s, &mut reg, 0), None, "nothing published yet: ignored");
        gameplay::publish(&store);
        let mut applied = vec![];
        for _ in 0..40 {
            applied.extend(frame(&mut s, &mut reg, gameplay::players()));
        }
        assert!(applied.is_empty(), "the default row changes nothing: {applied:?}");
        assert_eq!(s.players, 1);
        let first: Vec<u64> = reg.units().iter().map(|u| u.id).collect();
        assert!(!first.is_empty());
        let check = |u: &crate::map_units::Unit, n: i32, num: i32| {
            assert_eq!((u.players, u.exp), (n, 18 + 18 * crate::map_units::player_count_exp_bonus(n) / 100), "unit {}", u.id);
            if !one_hit() {
                assert!(u.hp_max >= range[0] * num && u.hp_max <= range[1] * num, "unit {} hp {} range {range:?} x{num}", u.id, u.hp_max);
            }
        };
        for u in reg.units().iter() {
            check(u, 1, 1);
        }
        // The row moves to 3: applied on the next frame; only new spawns take it.
        store.set(gameplay::ids::OFFLINE_DIFFICULTY_SCALING, 3.into());
        gameplay::publish(&store);
        s.rules.max_alive = 6;
        let mut applied = vec![];
        for _ in 0..80 {
            applied.extend(frame(&mut s, &mut reg, gameplay::players()));
        }
        assert_eq!(applied, vec![3]);
        let units = reg.units();
        assert!(units.iter().any(|u| !first.contains(&u.id)), "new spawns after the change");
        for u in units.iter() {
            if first.contains(&u.id) {
                check(u, 1, 1);
            } else {
                check(u, 3, 2);
            }
        }
    }

    /// A grid with chosen cells set (outside 0..200: BLANK | WALL like path).
    struct Cells(Vec<([i32; 2], u16)>);
    impl PathGrid for Cells {
        fn mask(&self, c: [i32; 2]) -> u16 {
            if c[0] < 0 || c[1] < 0 || c[0] >= 200 || c[1] >= 200 {
                return mask::BLANK | mask::WALL;
            }
            self.0.iter().filter(|(p, _)| *p == c).map(|(_, m)| *m).fold(0, |a, b| a | b)
        }
    }

    /// `COLLISION_RayTrace`, `UNITS_TestCollision` and the full `UNITS_IsInMeleeRange`.
    #[test]
    fn melee_line_check_matches_the_classic_reference() {
        let open = Cells(vec![]);
        assert!(!collision_ray_trace(&open, [10, 10], [20, 13], MASK_PLAYER_FLYING));
        // Bresenham cells of (10,10) -> (14,12), x-major: (10,10) (11,10) (12,11) (13,11) (14,12).
        let path = [[10, 10], [11, 10], [12, 11], [13, 11], [14, 12]];
        for c in path {
            assert!(collision_ray_trace(&Cells(vec![(c, mask::DOOR)]), [10, 10], [14, 12], MASK_PLAYER_FLYING), "{c:?} is on the line");
        }
        for c in [[11, 11], [12, 10], [13, 12], [15, 12]] {
            assert!(!collision_ray_trace(&Cells(vec![(c, mask::DOOR)]), [10, 10], [14, 12], MASK_PLAYER_FLYING), "{c:?} is off the line");
        }
        // y-major and straight lines include both ends; other bits (WALL, MONSTER) do not block this mask.
        assert!(collision_ray_trace(&Cells(vec![([11, 14], mask::MISSILE_BARRIER)]), [10, 10], [11, 14], MASK_PLAYER_FLYING));
        assert!(collision_ray_trace(&Cells(vec![([10, 14], mask::DOOR)]), [10, 10], [10, 14], MASK_PLAYER_FLYING));
        assert!(!collision_ray_trace(&Cells(vec![([10, 12], mask::WALL | mask::MONSTER | mask::PLAYER)]), [10, 10], [10, 14], MASK_PLAYER_FLYING));
        assert!(collision_ray_trace(&open, [198, 10], [203, 10], MASK_PLAYER_FLYING), "no room beyond the map");
        // UNITS_TestCollision: ends move by the sizes, so a door under either unit's centre is not tested.
        let door_at_target = Cells(vec![([14, 10], mask::DOOR)]);
        assert!(!units_test_collision(&door_at_target, [10, 10], 2, [14, 10], 2, MASK_PLAYER_FLYING));
        let door_between = Cells(vec![([12, 10], mask::DOOR)]);
        assert!(units_test_collision(&door_between, [10, 10], 2, [14, 10], 2, MASK_PLAYER_FLYING));
        assert!(!units_test_collision(&door_between, [11, 10], 2, [13, 10], 2, MASK_PLAYER_FLYING), "|dx| + |dy| < 4: too close to test");
        // The full melee test: a cow 4 cells east is in range on open ground, not through a door.
        let k = UnitKind::hell_bovine();
        let (cow, me) = ([108.9, 200.5], [100.5, 200.5]);
        assert!(in_melee_range_on(&open, &k, cow, me, crate::map_units::PLAYER_SIZE));
        let door = Cells(vec![([52, 100], mask::DOOR)]);
        assert!(!in_melee_range_on(&door, &k, cow, me, crate::map_units::PLAYER_SIZE));
        // Touching (distance 0) skips the line check.
        assert!(in_melee_range_on(&Cells(vec![([50, 100], mask::DOOR), ([51, 100], mask::DOOR)]), &k, [102.5, 200.5], me, crate::map_units::PLAYER_SIZE));
    }

    /// Skill rows for the damage tests (the installed Fire Bolt, Ice Bolt, Blizzard, Static Field, Fire Wall columns).
    const SKILLS_T: &str = "skill\tEType\tEMin\tEMinLev1\tEMinLev2\tEMinLev3\tEMinLev4\tEMinLev5\tEMax\tEMaxLev1\tEMaxLev2\tEMaxLev3\tEMaxLev4\tEMaxLev5\tHitShift\tcalc1\tcalc2\tParam1\tParam2\tParam3\tParam4\n\
Fire Bolt\tfire\t6\t3\t4\t8\t18\t54\t12\t3\t6\t10\t20\t56\t7\t\t\t\t\t\t\n\
Ice Bolt\tcold\t6\t2\t4\t6\t8\t10\t10\t3\t5\t7\t9\t11\t7\t\t\t\t\t\t\n\
Blizzard\tcold\t45\t15\t30\t45\t55\t65\t75\t16\t31\t46\t56\t66\t8\tpar1\tpar3\t7\t\t4\t\n\
Static Field\tltng\t\t\t\t\t\t\t\t\t\t\t\t\t8\tpar4\tpar3\t5\t1\t0\t25\n\
Fire Wall\tfire\t15\t9\t14\t21\t21\t21\t20\t9\t14\t21\t21\t21\t4\tpar1\t\t0\t\t\t\n";
    const MISSILES_T: &str = "Missile\tSkill\tDamageRate\tEType\tEMin\tMinELev1\tMinELev2\tMinELev3\tMinELev4\tMinELev5\tEMax\tMaxELev1\tMaxELev2\tMaxELev3\tMaxELev4\tMaxELev5\tHitShift\n\
firebolt\tFire Bolt\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\n\
blizzard1\tBlizzard\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\n\
blizzardcenter\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\n\
firewall\tFire Wall\t41\t\t\t\t\t\t\t\t\t\t\t\t\t\t\n\
meteorfire\t\t41\tfire\t15\t4\t5\t6\t6\t6\t25\t4\t5\t6\t6\t6\t3\n\
magicfire\t\t\tmag\t\t\t\t\t\t\t\t\t\t\t\t\t\n";

    /// The classic level formula, the missile -> skill routing, the roll, the resist step and Static Field.
    #[test]
    fn skill_damage_follows_the_classic_rule() {
        use crate::map_units::*;
        assert_eq!(level_bonus(1, [3, 4, 8, 18, 54]), 0);
        assert_eq!(level_bonus(8, [3, 4, 8, 18, 54]), 21);
        assert_eq!(level_bonus(16, [3, 4, 8, 18, 54]), 21 + 32);
        assert_eq!(level_bonus(20, [3, 4, 8, 18, 54]), 21 + 32 + 32);
        assert_eq!(level_bonus(28, [3, 4, 8, 18, 54]), 21 + 32 + 48 + 108);
        assert_eq!(level_bonus(30, [3, 4, 8, 18, 54]), 21 + 32 + 48 + 108 + 108);
        let t = damage_tables(SKILLS_T, MISSILES_T, None, 20).unwrap();
        // Fire Bolt level 20: (6 + 85) << 7 .. (12 + 109) << 7 = 45.5 .. 60.5 hp.
        assert_eq!(t.rule("Fire Bolt", Some("firebolt")), DamageRule::Table { row: "Fire Bolt".into(), elem: 2, range256: [91 << 7, 121 << 7] });
        // A shard carries its skill's columns; a missile row without a Skill takes the caller's skill.
        let bl = DamageRule::Table { row: "Blizzard".into(), elem: 4, range256: [570 << 8, 619 << 8] };
        assert_eq!(t.rule("Blizzard", Some("blizzard1")), bl);
        assert_eq!(t.rule("Blizzard", Some("blizzardcenter")), bl);
        assert_eq!(t.rule("Blizzard", None), bl);
        assert_eq!(t.rule("Static Field", None), DamageRule::StaticField { pct: 25, min256: 0, elem: 3 });
        // Fire Wall is its skill row per collision frame: level 20 = (15 + 7x9 + 8x14 + 4x21) << 4
        // .. (20 + 259) << 4 = 17.1 .. 17.4 hp per frame; the same with or without the missile row.
        let fw = DamageRule::Table { row: "Fire Wall".into(), elem: 2, range256: [274 << 4, 279 << 4] };
        assert_eq!(t.rule("Fire Wall", Some("firewall")), fw);
        assert_eq!(t.rule("Fire Wall", None), fw);
        // The Meteor fire patch has no Skill: its own columns, (15 + 7x4 + 8x5 + 4x6) << 3 .. (25 + 92) << 3.
        assert_eq!(t.rule("Meteor", Some("meteorfire")), DamageRule::Table { row: "meteorfire".into(), elem: 2, range256: [107 << 3, 117 << 3] });
        // A missile without a Skill and without own damage keeps the caller's skill (blizzardcenter above);
        // unknown rows stay UNRESOLVED.
        assert_eq!(t.rule("Fire Bolt", Some("magicfire")), t.rule("Fire Bolt", None));
        assert!(matches!(t.rule("Nope", None), DamageRule::Unresolved(_)));
        // The roll: min + RollLimited(max - min); 0 unless both ends > 0; swapped ends.
        let mut a = D2Seed { lo: 7, hi: 9 };
        let mut b = a;
        assert_eq!(roll_damage256(&mut a, [100, 300]), 100 + b.roll_limited(200) as i32);
        assert_eq!(roll_damage256(&mut a, [0, 300]), 0);
        let (mut c, mut d) = (a, a);
        assert_eq!(roll_damage256(&mut c, [300, 100]), roll_damage256(&mut d, [100, 300]));
        // Resist: x (100 - res) / 100, res clamped to -100 .. 100.
        assert_eq!(apply_resist(1000, 0), 1000);
        assert_eq!(apply_resist(1000, 25), 750);
        assert_eq!(apply_resist(1000, 150), 0);
        assert_eq!(apply_resist(1000, -300), 2000);
        // Static Field: 25 % of the current whole hp, at most hp - 1; the floor (Nightmare 33 %) skips the unit.
        assert_eq!(static_field_damage256(200 << 8, 300 << 8, 25, 0, 0, 0), Some(50 << 8));
        assert_eq!(static_field_damage256(3 << 8, 300 << 8, 25, 0, 0, 0), Some(0));
        assert_eq!(static_field_damage256(255, 300 << 8, 25, 0, 0, 0), None, "below 1 whole hp");
        assert_eq!(static_field_damage256(99 << 8, 300 << 8, 25, 0, 33, 0), None, "at the StaticFieldMin floor");
        assert_eq!(static_field_damage256(200 << 8, 300 << 8, 25, 0, 33, 0), Some(50 << 8));
        assert_eq!(static_field_damage256(200 << 8, 300 << 8, 25, 0, 0, -25), Some(apply_ratio(50 << 8, 100, 125)));
        // The negative-resist step takes the damage as value and 100 as multiplier (original argument order, CPU model
        // S/sorclight1152/sfgate/sweep.py): 1365 of 4095 hp, 25 % = 341 hp = 87296/256, x 100 / (100 - res) exactly.
        // The swapped order (value 100, mult 87296 > 0x10000) truncates 87296 / 200 first and gives 43600.
        assert_eq!(static_field_damage256(1365 << 8, 4095 << 8, 25, 0, 0, -100), Some(43648));
        assert_eq!(static_field_damage256(1365 << 8, 4095 << 8, 25, 0, 33, -50), Some(58197));
        assert_eq!(static_field_damage256(1365 << 8, 4095 << 8, 25, 0, 0, -1), Some(86431));
        // The registry: a level-20 Ice Bolt (38 .. 49.5 hp) takes several hits off a 200 hp cow; Static Field 25 %.
        let mut reg = UnitRegistry::new();
        let k = reg.add_kind(UnitKind::hell_bovine());
        reg.set_damage_tables(Some(t.clone()), D2Seed { lo: 3, hi: 4 });
        let id = reg.spawn(k, [0.0; 3], 0.0);
        reg.unit_mut(id).unwrap().hp = 200;
        reg.unit_mut(id).unwrap().hp_max = 200;
        assert_eq!(reg.damage(id, SKILL_DAMAGE, "Static Field", None), UnitHitResult::Hit { hp_left: 150 });
        let mut hits = 1;
        let mut last = 150 << 8;
        loop {
            hits += 1;
            match reg.damage(id, SKILL_DAMAGE, "Ice Bolt", Some("icebolt")) {
                UnitHitResult::Hit { hp_left } => {
                    let u = reg.unit(id).unwrap();
                    assert_eq!(hp_left, u.hp256 >> 8);
                    let dealt = last - u.hp256;
                    assert!(((76 << 7)..(99 << 7)).contains(&dealt), "{dealt}");
                    last = u.hp256;
                    reg.advance(10.0);
                }
                UnitHitResult::Killed => break,
                UnitHitResult::NoUnit => panic!(),
            }
        }
        assert!((4..=5).contains(&hits), "Static Field + 3 or 4 Ice Bolts: {hits}");
        assert_eq!(reg.damage_stats.values().map(|v| v.0).sum::<u64>(), hits as u64);
        // Without tables (or with the one-hit switch) an amount of 1 is 1 hp.
        let mut reg = UnitRegistry::new();
        let k = reg.add_kind(UnitKind::hell_bovine());
        let id = reg.spawn(k, [0.0; 3], 0.0);
        reg.unit_mut(id).unwrap().hp = 3;
        assert_eq!(reg.damage(id, SKILL_DAMAGE, "Blizzard", Some("blizzard1")), UnitHitResult::Hit { hp_left: 2 });
        // A resisting kind takes the reduced roll.
        let mut reg = UnitRegistry::new();
        let mut kind = UnitKind::hell_bovine();
        kind.resist = [0, 0, 0, 0, 100, 0];
        let k = reg.add_kind(kind);
        reg.set_damage_tables(Some(t), D2Seed { lo: 3, hi: 4 });
        let id = reg.spawn(k, [0.0; 3], 0.0);
        reg.unit_mut(id).unwrap().hp = 10;
        assert_eq!(reg.damage(id, SKILL_DAMAGE, "Blizzard", Some("blizzard1")), UnitHitResult::Hit { hp_left: 10 }, "cold immune");
    }

    /// The get-hit threshold
    /// (`MISSMODE_SetDamageFlags` + `SUNITDMG_ShouldSkipHitRecovery`) and monster life regeneration.
    #[test]
    fn get_hit_threshold_and_regen() {
        use crate::map_units::*;
        // The skip rule on a 320 hp unit (max / 16 = 20 hp, / 8 = 40 hp, / 4 = 80 hp).
        let max = 320 << 8;
        let s0 = D2Seed { lo: 11, hi: 5 };
        let mut s = s0;
        assert!(skip_hit_recovery(&mut s, 255, max, true), "under 1 hp");
        assert!(skip_hit_recovery(&mut s, (20 << 8) - 1, max, true), "under max / 16");
        assert_eq!(s, s0, "no roll below max / 16");
        for seed in 0..64u32 {
            let s0 = D2Seed { lo: seed, hi: seed ^ 0x5a };
            // [max / 16, max / 8): a coin flip, then the one-in-four roll.
            let (mut s, mut e) = (s0, s0);
            let want = e.roll() & 1 == 0 || e.roll() & 3 == 0;
            assert_eq!(skip_hit_recovery(&mut s, 30 << 8, max, true), want);
            assert_eq!(s, e);
            // [max / 8, max / 4): only the one-in-four roll.
            let (mut s, mut e) = (s0, s0);
            let want = e.roll() & 3 == 0;
            assert_eq!(skip_hit_recovery(&mut s, 60 << 8, max, true), want);
            assert_eq!(s, e);
        }
        // From max / 4: no roll; only a kind without a get-hit mode skips.
        let mut s = s0;
        assert!(!skip_hit_recovery(&mut s, 80 << 8, max, true));
        assert!(skip_hit_recovery(&mut s, 80 << 8, max, false));
        assert_eq!(s, s0);
        // The GetHit column: soft for the ground fire rows and Static Field.
        let mut t = damage_tables(SKILLS_T, MISSILES_T, None, 20).unwrap();
        for m in t.missiles.iter_mut().filter(|m| ["firebolt", "blizzard1"].contains(&m.missile.as_str())) {
            m.get_hit = true;
        }
        assert!(t.get_hit_flag("Fire Bolt", Some("firebolt")));
        assert!(!t.get_hit_flag("Fire Wall", Some("firewall")));
        assert!(!t.get_hit_flag("Meteor", Some("meteorfire")));
        assert!(!t.get_hit_flag("Static Field", None));
        assert!(t.get_hit_flag("Ice Bolt", None), "HOST POLICY: no missile row keeps get-hit");
        // The registry: a 200 max-life cow with 5000 hp left so nothing dies.
        let mut reg = UnitRegistry::new();
        let k = reg.add_kind(UnitKind::hell_bovine());
        reg.set_damage_tables(Some(t.clone()), D2Seed { lo: 3, hi: 4 });
        let id = reg.spawn(k, [0.0; 3], 0.0);
        let set = |reg: &mut UnitRegistry, hp: i32| {
            let u = reg.unit_mut(id).unwrap();
            (u.hp, u.hp_max, u.mode) = (hp, 200, UnitMode::Walk);
        };
        let mut cur = 0;
        reg.events_since(&mut cur);
        let last_hit = |reg: &UnitRegistry, cur: &mut u64| reg.events_since(cur).into_iter().filter(|e| matches!(e.kind, UnitEventKind::Hit { .. })).map(|e| e.get_hit).last();
        // Fire Wall (17 hp per frame): soft, no get-hit clip.
        set(&mut reg, 5000);
        assert!(matches!(reg.damage(id, SKILL_DAMAGE, "Fire Wall", Some("firewall")), UnitHitResult::Hit { .. }));
        assert_eq!(reg.unit(id).unwrap().mode, UnitMode::Walk);
        assert_eq!(last_hit(&reg, &mut cur), Some(false));
        // Static Field: soft.
        set(&mut reg, 5000);
        reg.damage(id, SKILL_DAMAGE, "Static Field", None);
        assert_eq!(reg.unit(id).unwrap().mode, UnitMode::Walk);
        // A Blizzard shard at level 20 (570 .. 619 hp >= max / 4): get-hit.
        set(&mut reg, 5000);
        reg.damage(id, SKILL_DAMAGE, "Blizzard", Some("blizzard1"));
        assert_eq!(reg.unit(id).unwrap().mode, UnitMode::GetHit);
        assert_eq!(last_hit(&reg, &mut cur), Some(true));
        assert_eq!((reg.get_hits, reg.soft_hits), (1, 2));
        // A Fire Bolt (45.5 .. 60.5 hp) on a 2000 max-life unit is under max / 16: soft despite GetHit.
        set(&mut reg, 5000);
        reg.unit_mut(id).unwrap().hp_max = 2000;
        reg.damage(id, SKILL_DAMAGE, "Fire Bolt", Some("firebolt"));
        assert_eq!(reg.unit(id).unwrap().mode, UnitMode::Walk);
        // The off switch: every surviving hit plays get-hit.
        reg.get_hit_always = true;
        set(&mut reg, 5000);
        reg.damage(id, SKILL_DAMAGE, "Fire Wall", Some("firewall"));
        assert_eq!(reg.unit(id).unwrap().mode, UnitMode::GetHit);
        // Regeneration: DamageRegen 2 on 200 max life = 25 / 256 hp per 25 Hz frame.
        assert_eq!(regen_per_frame256(200, 2), 25);
        set(&mut reg, 100);
        reg.regenerate(1.0);
        assert_eq!(reg.unit(id).unwrap().hp256, (100 << 8) + 25 * 25);
        assert_eq!(reg.unit(id).unwrap().hp, 102);
        reg.regenerate(0.03125);
        assert_eq!(reg.unit(id).unwrap().hp256, (100 << 8) + 25 * 25, "0.78 of a frame carried");
        reg.regenerate(0.03125);
        assert_eq!(reg.unit(id).unwrap().hp256, (100 << 8) + 26 * 25);
        reg.regenerate(1000.0);
        assert_eq!((reg.unit(id).unwrap().hp, reg.unit(id).unwrap().hp256), (200, 200 << 8), "capped at max life");
        set(&mut reg, 100);
        reg.regen_off = true;
        reg.regenerate(10.0);
        assert_eq!(reg.unit(id).unwrap().hp, 100, "off switch");
        // Without tables (one-hit switch): no regeneration, every hit plays get-hit.
        let mut reg = UnitRegistry::new();
        let k = reg.add_kind(UnitKind::hell_bovine());
        let id = reg.spawn(k, [0.0; 3], 0.0);
        reg.unit_mut(id).unwrap().hp = 3;
        reg.regenerate(100.0);
        assert_eq!(reg.unit(id).unwrap().hp, 3);
        reg.damage(id, 1, "Fire Wall", Some("firewall"));
        assert_eq!(reg.unit(id).unwrap().mode, UnitMode::GetHit);
    }

    /// The installed skills.txt / missiles.txt at levels 1 and 20.
    #[test]
    fn installed_skill_damage() {
        use crate::map_units::DamageRule;
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map(|b| String::from_utf8_lossy(&b).into_owned());
        let (sk, mi) = (read("data/global/excel/skills.txt").unwrap(), read("data/global/excel/missiles.txt").unwrap());
        let dl = read("data/global/excel/difficultylevels.txt").ok();
        let table = |s: &str, m: Option<&str>, lvl: i32| damage_tables(&sk, &mi, dl.as_deref(), lvl).unwrap().rule(s, m);
        let t = |row: &str, elem: usize, range256: [i32; 2]| DamageRule::Table { row: row.into(), elem, range256 };
        // Fire Bolt: 3 .. 6 hp at level 1, 45.5 .. 60.5 at level 20 (HitShift 7).
        assert_eq!(table("Fire Bolt", Some("firebolt"), 1), t("Fire Bolt", 2, [6 << 7, 12 << 7]));
        assert_eq!(table("Fire Bolt", Some("firebolt"), 20), t("Fire Bolt", 2, [91 << 7, 121 << 7]));
        // Blizzard shard: 45 .. 75 / 570 .. 619 (HitShift 8).
        assert_eq!(table("Blizzard", Some("blizzard1"), 1), t("Blizzard", 4, [45 << 8, 75 << 8]));
        assert_eq!(table("Blizzard", Some("blizzard1"), 20), t("Blizzard", 4, [570 << 8, 619 << 8]));
        // Frozen Orb bolt: 40 .. 45 / 262 .. 276.5 (HitShift 7).
        assert_eq!(table("Frozen Orb", Some("frozenorbbolt"), 1), t("Frozen Orb", 4, [80 << 7, 90 << 7]));
        assert_eq!(table("Frozen Orb", Some("frozenorbbolt"), 20), t("Frozen Orb", 4, [524 << 7, 553 << 7]));
        // Chain Lightning hop: 1 .. 40 / 1 .. 281.
        assert_eq!(table("Chain Lightning", Some("chainlightning"), 1), t("Chain Lightning", 3, [1 << 8, 40 << 8]));
        assert_eq!(table("Chain Lightning", Some("chainlightning"), 20), t("Chain Lightning", 3, [1 << 8, 281 << 8]));
        // Static Field: 25 % of the current life at every level (calc1 par4 = 25, calc2 par3 = 0); Normal floor 0.
        for lvl in [1, 20] {
            assert_eq!(table("Static Field", None, lvl), DamageRule::StaticField { pct: 25, min256: 0, elem: 3 });
        }
        assert_eq!(damage_tables(&sk, &mi, dl.as_deref(), 1).unwrap().static_field_min, 0);
        // Sub-missiles of the other routes: Meteor impact, Thunder Storm strike, Nova ring, Charged Bolt.
        assert_eq!(table("Meteor", Some("meteorcenter"), 1), t("Meteor", 2, [80 << 8, 100 << 8]));
        assert_eq!(table("Thunder Storm", Some("thunderstorm1"), 1), t("Thunder Storm", 3, [1 << 8, 100 << 8]));
        assert_eq!(table("Nova", Some("nova"), 1), t("Nova", 3, [1 << 8, 20 << 8]));
        assert_eq!(table("Charged Bolt", Some("chargedbolt"), 1), t("Charged Bolt", 3, [4 << 7, 8 << 7]));
        // The per-frame ground fire, one roll per collision frame (25 per second).
        // Fire Wall: 15 .. 20 << 4 at level 1 (23.4 .. 31.25 hp per second), 274 .. 279 << 4 at level 20.
        assert_eq!(table("Fire Wall", Some("firewall"), 1), t("Fire Wall", 2, [15 << 4, 20 << 4]));
        assert_eq!(table("Fire Wall", Some("firewall"), 20), t("Fire Wall", 2, [274 << 4, 279 << 4]));
        // Blaze: 4 .. 8 << 4 / (4 + 21 + 40 + 28) .. (8 + 21 + 48 + 32) << 4.
        assert_eq!(table("Blaze", Some("blaze"), 1), t("Blaze", 2, [4 << 4, 8 << 4]));
        assert_eq!(table("Blaze", Some("blaze"), 20), t("Blaze", 2, [93 << 4, 109 << 4]));
        // Inferno flame: 36 .. 72 << 3 / (36 + 168 + 240 + 136) .. (72 + 175 + 248 + 140) << 3.
        assert_eq!(table("Inferno", Some("infernoflame1"), 1), t("Inferno", 2, [36 << 3, 72 << 3]));
        assert_eq!(table("Inferno", Some("infernoflame1"), 20), t("Inferno", 2, [580 << 3, 635 << 3]));
        // Meteor fire patch: the missile's own columns, 15 .. 25 << 3 / 107 .. 117 << 3.
        assert_eq!(table("Meteor", Some("meteorfire"), 1), t("meteorfire", 2, [15 << 3, 25 << 3]));
        assert_eq!(table("Meteor", Some("meteorfire"), 20), t("meteorfire", 2, [107 << 3, 117 << 3]));
        // Hell Bovine Normal resists: all empty (0); DamageRegen 2.
        if let Ok(ms) = read("data/global/excel/monstats.txt") {
            let mut k = UnitKind::hell_bovine();
            k.resist = [9; 6];
            k.damage_regen = 0;
            assert!(apply_resist_tables(&mut k, &ms).is_empty());
            assert_eq!(k.resist, [0; 6]);
            assert_eq!(k.damage_regen, 2);
        }
        // Installed GetHit flags (the bolts and shards ask for get-hit, the ground fire does not).
        let t20 = damage_tables(&sk, &mi, dl.as_deref(), 20).unwrap();
        for (m, want) in [("firebolt", true), ("icebolt", true), ("blizzard1", true), ("frozenorbbolt", true), ("chainlightning", true), ("infernoflame1", true), ("firewall", false), ("blaze", false), ("meteorfire", false)] {
            assert_eq!(t20.get_hit_flag("x", Some(m)), want, "{m}");
        }
    }

    /// A chilled cow (coldeffect -50) walks a third as far (velocity
    /// percent 75 - 50 = 25 of 75) and its walk clip runs at the same third; attack and neutral clips at half rate,
    /// get-hit and death clips unslowed; the switch turns the slow off.
    #[test]
    fn chill_slows_walk_and_clips() {
        assert_eq!(chill_rate(-50), 0.5);
        assert_eq!(chill_rate(-40), 0.6);
        assert_eq!(chill_rate(-150), 0.15, "attack / other anim rate floor 15");
        assert_eq!(chill_rate(100), 1.75, "ceiling 175");
        assert!((chill_walk_rate(-50) - 1.0 / 3.0).abs() < 1e-6);
        assert!((chill_walk_rate(-40) - 35.0 / 75.0).abs() < 1e-6);
        assert!((chill_walk_rate(-33) - 42.0 / 75.0).abs() < 1e-6);
        assert!((chill_walk_rate(-100) - 25.0 / 75.0).abs() < 1e-6, "velocity floor 25");
        for (m, want) in [
            (UnitMode::Walk, 1.0 / 3.0),
            (UnitMode::Attack1, 0.5),
            (UnitMode::Attack2, 0.5),
            (UnitMode::Neutral, 0.5),
            (UnitMode::HirelingJab, 0.5), // SQ with UseAttackRate (D2MOO attack-rate path)
            (UnitMode::GetHit, 1.0),
            (UnitMode::Death, 1.0),
            (UnitMode::Dead, 1.0),
        ] {
            assert!((chill_clip_rate(-50, m) - want).abs() < 1e-6, "{m:?}");
        }
        let run = |slow: bool| {
            let mut reg = UnitRegistry::new();
            let mut s = sim(&mut reg);
            s.chill_of = |id| (id == 1).then_some(-50);
            s.chill_slow = slow;
            let (a, b) = (reg.spawn(s.kind, [100.0, 0.0, 120.0], 0.0), reg.spawn(s.kind, [100.0, 0.0, 280.0], 0.0));
            assert_eq!(a, 1);
            let player = [100.0, 0.0, 200.0];
            let hidden = |_: [f32; 3]| false;
            let floor = |_: f32, _: f32| Some(0.0);
            for _ in 0..10 {
                s.tick_on(&mut reg, &Field, &Frame { player, walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
            }
            let moved = |id, z0: f32| (reg.unit(id).unwrap().pos[2] - z0).abs();
            let clip = |id| reg.unit(id).unwrap().clip_t;
            (moved(a, 120.0), moved(b, 280.0), clip(a), clip(b), s.chilled_frames)
        };
        // Same unit ids (same path search stagger) in both runs: unit 1 chilled vs not; unit 2 never chilled.
        let (sa, sb, sca, scb, n) = run(true);
        let (fa, fb, fca, fcb, n0) = run(false);
        assert!(fa > 1.0 && (sa / fa - 1.0 / 3.0).abs() < 0.02, "chilled walk {sa} vs {fa}");
        assert!(fca > 0.0 && (sca / fca - 1.0 / 3.0).abs() < 0.02, "chilled walk clip {sca} vs {fca}");
        assert!((sb - fb).abs() < 1e-4 && (scb - fcb).abs() < 1e-4, "unit 2 is not chilled: {sb} {fb} {scb} {fcb}");
        assert!((fa - fb).abs() < 1.5, "switch off: both walk alike {fa} {fb} (path stagger differs by id)");
        assert_eq!((n, n0), (10, 0));
    }

    #[test]
    fn clay_golem_slow_changes_walk_distance_and_clip_of_the_struck_actor() {
        let walk = |percent| {
            let mut reg = UnitRegistry::new();
            let mut kind = UnitKind::hell_bovine();
            kind.corpse.hostile = true;
            let kind = reg.add_kind(kind);
            let mut sim = MonsterSim::with_kind(kind, 3101, SpawnRules::default());
            sim.freeze_of = |_| Vec::new();
            sim.chill_of = |_| None;
            let struck = reg.spawn(kind, [100., 0., 120.], 0.);
            let other = reg.spawn(kind, [100., 0., 280.], 0.);
            reg.apply_slowed(struck, percent, crate::map_units::SlowEvent::DealtMelee);
            for _ in 0..10 {
                sim.tick_on(&mut reg, &Field, &Frame { player: [100., 0., 200.], walking: false,
                    dt: 0.05, floor: &|_, _| Some(0.), hidden: &|_| false });
            }
            let position = |id| reg.unit(id).unwrap().pos[2];
            (position(struck) - 120., reg.unit(struck).unwrap().clip_t, position(other))
        };
        let (normal, normal_clip, neighbor) = walk(0);
        let (slow, slow_clip, same_neighbor) = walk(27);
        assert!(slow > 0. && slow < normal && slow_clip < normal_clip);
        assert_eq!(neighbor, same_neighbor);
        println!("Clay slow 27 percent: hostile walked {normal} / {slow} HD in 500 ms");
    }

    /// A frozen cow does nothing (no step, no facing, clip held, no new attack, no blow) until its expire
    /// frame; a hit on it plays no get-hit; a new freeze keeps the later expiry; at the thaw the clip resumes and the
    /// next AI decision waits `aidel` (15) frames (a walker walks on, an attacker finishes its clip and then stands);
    /// the get-hit of the freezing hit is taken back; a unit that dies frozen keeps the state and its death clip
    /// plays; the off switch ignores freeze hits.
    #[test]
    fn freeze_holds_the_unit_until_the_thaw() {
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 0;
        s.chill_of = |_| None;
        // One freeze hit through the ring cursor: unit 1 for 60 frames. `with_kind` starts the cursor after the hits
        // already in the shared ring (other tests push them); this stub counts from 0.
        s.freeze_cursor = 0;
        s.freeze_of = |c| {
            if *c == 0 {
                *c = 1;
                vec![(1, 60)]
            } else {
                Vec::new()
            }
        };
        let player = [100.0, 0.0, 200.0];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        // Unit 1 walks in from 80 HD south; unit 2 stands 5 HD east (attacks at once).
        let a = reg.spawn(s.kind, [100.0, 0.0, 120.0], 0.0);
        let b = reg.spawn(s.kind, [105.0, 0.0, 200.0], 0.0);
        assert_eq!((a, b), (1, 2));
        for id in [a, b] {
            reg.unit_mut(id).unwrap().hp = 50;
            reg.unit_mut(id).unwrap().hp_max = 50;
        }
        let tick = |s: &mut MonsterSim, reg: &mut UnitRegistry| s.tick_on(reg, &Field, &Frame { player, walking: false, dt: 0.04, floor: &floor, hidden: &hidden });
        // Tick 1: unit 1 frozen at frame 0 for 60 frames (before it moved); unit 2 starts an attack.
        tick(&mut s, &mut reg);
        assert_eq!(reg.frozen_until(a), Some(60));
        assert!(reg.is_frozen(a) && !reg.is_frozen(b));
        assert_eq!(reg.unit(a).unwrap().pos, [100.0, 0.0, 120.0], "frozen before its first step");
        assert!(matches!(reg.unit(b).unwrap().mode, UnitMode::Attack1 | UnitMode::Attack2));
        // Freeze unit 2 mid-attack, before its hit frame.
        tick(&mut s, &mut reg);
        let b_mode = reg.unit(b).unwrap().mode;
        assert!(reg.freeze(b, 30));
        let (a0, b0) = (reg.unit(a).unwrap().clone(), reg.unit(b).unwrap().clone());
        let blows = reg.player_attacks;
        for _ in 0..20 {
            tick(&mut s, &mut reg);
        }
        let (a1, b1) = (reg.unit(a).unwrap().clone(), reg.unit(b).unwrap().clone());
        assert_eq!((a1.pos, a1.facing, a1.mode, a1.clip_t), (a0.pos, a0.facing, a0.mode, a0.clip_t), "unit 1 held");
        assert_eq!((b1.mode, b1.clip_t), (b_mode, b0.clip_t), "unit 2 attack clip held");
        assert_eq!(reg.player_attacks, blows, "no blow while frozen");
        assert!(reg.freeze_stats.frozen_unit_ticks >= 40);
        // A hit on frozen unit 1: hp drops, no get-hit (SUNITDMG_ShouldSkipHitRecovery).
        let (gh, soft) = (reg.get_hits, reg.soft_hits);
        assert_eq!(reg.damage(a, 5, "Glacial Spike", None), crate::map_units::UnitHitResult::Hit { hp_left: 45 });
        assert_eq!(reg.unit(a).unwrap().mode, a0.mode);
        assert_eq!((reg.get_hits, reg.soft_hits, reg.freeze_stats.frozen_hits), (gh, soft + 1, 1));
        // Refresh: a shorter freeze keeps the later expiry; a longer one moves it.
        let f = reg.frame;
        assert!(reg.freeze(a, 5));
        assert_eq!(reg.frozen_until(a), Some(60));
        assert!(reg.freeze(a, 80 - f as i32));
        assert_eq!(reg.frozen_until(a), Some(80));
        assert_eq!(reg.freeze_stats.refreshed, 2);
        // Unit 2 thaws at its expire frame: the held attack clip resumes and its blow lands during the aidel wait.
        let b_exp = reg.frozen_until(b).unwrap();
        while reg.frame < b_exp {
            tick(&mut s, &mut reg);
        }
        assert!(!reg.is_frozen(b) && reg.ai_waiting(b), "thawed, AI waits aidel frames");
        assert_eq!(reg.freeze_stats.thaws, 1);
        let thaw = reg.frame;
        while reg.frame < thaw + 14 {
            tick(&mut s, &mut reg);
        }
        assert!(reg.player_attacks > blows, "the held attack lands after the thaw");
        // A standing unit in reach (unit 5, 5 HD west) frozen for 5 frames: no attack until 15 frames after its thaw.
        let e = reg.spawn(s.kind, [95.0, 0.0, 200.0], 0.0);
        reg.set_mode(e, UnitMode::Neutral);
        let mut cur = 0;
        reg.events_since(&mut cur);
        assert!(reg.freeze(e, 5));
        while reg.is_frozen(e) {
            tick(&mut s, &mut reg);
        }
        let e_thaw = reg.frame;
        let starts = |reg: &UnitRegistry, cur: &mut u64| reg.events_since(cur).iter().filter(|v| v.id == e && matches!(v.kind, crate::map_units::UnitEventKind::AttackStarted { .. })).count();
        while reg.frame + 1 < e_thaw + 15 {
            tick(&mut s, &mut reg);
            assert_eq!(starts(&reg, &mut cur), 0, "no attack during the aidel wait (frame {})", reg.frame);
            assert_eq!(reg.unit(e).unwrap().mode, UnitMode::Neutral);
        }
        for _ in 0..3 {
            tick(&mut s, &mut reg);
        }
        assert_eq!(starts(&reg, &mut cur), 1, "attacks after the wait");
        // Unit 1 thaws at frame 80 and walks on during its wait.
        while reg.frame < 80 {
            assert_eq!(reg.unit(a).unwrap().pos, a0.pos);
            tick(&mut s, &mut reg);
        }
        assert!(reg.ai_waiting(a));
        tick(&mut s, &mut reg);
        tick(&mut s, &mut reg);
        assert!(reg.unit(a).unwrap().pos[2] > a0.pos[2], "walks on after the thaw");
        // The get-hit of the freezing hit is taken back (the source freezes before the get-hit test).
        let c = reg.spawn(s.kind, [100.0, 0.0, 300.0], 0.0);
        reg.unit_mut(c).unwrap().hp = 50;
        reg.unit_mut(c).unwrap().hp_max = 50;
        tick(&mut s, &mut reg);
        let c0 = reg.unit(c).unwrap().clone();
        assert_eq!(reg.damage(c, 5, "Glacial Spike", None), crate::map_units::UnitHitResult::Hit { hp_left: 45 });
        assert_eq!(reg.unit(c).unwrap().mode, UnitMode::GetHit);
        assert!(reg.freeze(c, 40));
        let c1 = reg.unit(c).unwrap().clone();
        assert_eq!((c1.mode, c1.clip_t, c1.clip_dur), (c0.mode, c0.clip_t, c0.clip_dur));
        assert_eq!(reg.freeze_stats.get_hits_taken_back, 1);
        // Death while frozen: the state stays (monstaydeath), the death clip plays.
        assert_eq!(reg.damage(c, 100, "Glacial Spike", None), crate::map_units::UnitHitResult::Killed);
        assert_eq!(reg.freeze_stats.died_frozen, 1);
        assert_eq!(reg.frozen_until(c), Some(u64::MAX));
        tick(&mut s, &mut reg);
        assert!(reg.unit(c).unwrap().clip_t > 0.0, "death clip advances");
        for _ in 0..60 {
            tick(&mut s, &mut reg);
        }
        assert_eq!(reg.frozen_until(c), Some(u64::MAX), "kept past the expire frame");
        // A freeze hit on a unit that died from the same hit: the state is kept, counted once.
        let d = reg.spawn(s.kind, [140.0, 0.0, 300.0], 0.0);
        assert_eq!(reg.damage(d, 100, "Glacial Spike", None), crate::map_units::UnitHitResult::Killed);
        assert!(reg.freeze(d, 40));
        assert!(reg.freeze(d, 40));
        assert_eq!((reg.frozen_until(d), reg.freeze_stats.died_frozen), (Some(u64::MAX), 2));
        // Off switch: freeze hits are ignored.
        let mut reg2 = UnitRegistry::new();
        let mut t = sim(&mut reg2);
        t.freeze_on = false;
        t.freeze_of = |c| {
            if *c == 0 {
                *c = 1;
                vec![(1, 60)]
            } else {
                Vec::new()
            }
        };
        let g = reg2.spawn(t.kind, [100.0, 0.0, 120.0], 0.0);
        for _ in 0..5 {
            t.tick_on(&mut reg2, &Field, &Frame { player, walking: false, dt: 0.04, floor: &floor, hidden: &hidden });
        }
        assert!(!reg2.is_frozen(g) && reg2.freeze_stats.freezes == 0);
        assert!(reg2.unit(g).unwrap().pos[2] > 120.0, "walks");
    }

    /// The stun length rule (cap 250, hireling 13, no boss, no velocity 0,
    /// unique 10 %); a stunned walker goes to neutral at its next AI think and stays there until the expire frame,
    /// then walks again within 3 frames; a stunned attacker finishes its attack clip, and the clip end puts its next
    /// AI think 45 frames out (no attack in that wait, although the stun has ended); a stunned unit plays get-hit on
    /// every hit with the get-hit flag (no hit recovery test, frozen or not) and the freeze takes nothing back; a new
    /// stun replaces the expire frame; a boss is not stunned; the state goes with the death; the off switch.
    #[test]
    fn stun_idles_the_unit_and_forces_get_hit() {
        use crate::map_units::{stun_length, D2Seed, UnitEventKind, SKILL_DAMAGE};
        // The length rule (SUnitDmg.cpp 1340-1383).
        assert_eq!(stun_length(0, false, false, 5.0, false, 0), None);
        assert_eq!(stun_length(300, false, false, 5.0, false, 0), Some(250));
        assert_eq!(stun_length(40, false, false, 5.0, false, 0), Some(40));
        assert_eq!(stun_length(40, false, true, 5.0, false, 0), None, "boss");
        assert_eq!(stun_length(40, false, false, 0.0, false, 0), None, "monstats Velocity 0");
        assert_eq!(stun_length(40, true, false, 5.0, false, 89), None, "unique: roll under 90");
        assert_eq!(stun_length(40, true, false, 5.0, false, 90), Some(40));
        assert_eq!(stun_length(40, false, false, 5.0, true, 0), Some(13), "hireling");
        assert_eq!(stun_length(12, false, false, 5.0, true, 0), Some(12));

        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 0;
        s.chill_of = |_| None;
        let player = [100.0, 0.0, 200.0];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        // Unit a walks in from 80 HD south; unit b stands 5 HD east (attacks at once).
        let a = reg.spawn(s.kind, [100.0, 0.0, 120.0], 0.0);
        let b = reg.spawn(s.kind, [105.0, 0.0, 200.0], 0.0);
        for id in [a, b] {
            let u = reg.unit_mut(id).unwrap();
            (u.hp, u.hp_max) = (5000, 5000);
        }
        let tick = |s: &mut MonsterSim, reg: &mut UnitRegistry| s.tick_on(reg, &Field, &Frame { player, walking: false, dt: 0.04, floor: &floor, hidden: &hidden });
        let mut cur = 0;
        reg.events_since(&mut cur);
        tick(&mut s, &mut reg);
        assert_eq!(reg.unit(a).unwrap().mode, UnitMode::Walk);
        assert!(matches!(reg.unit(b).unwrap().mode, UnitMode::Attack1 | UnitMode::Attack2));
        let starts = |reg: &UnitRegistry, cur: &mut u64| reg.events_since(cur).iter().filter(|v| v.id == b && matches!(v.kind, UnitEventKind::AttackStarted { .. })).count();
        assert_eq!(starts(&reg, &mut cur), 1);
        // Stun both: a for 30 frames, b for 60 (longer than its attack clip).
        assert!(reg.stun(a, 30) && reg.stun(b, 60));
        let (a_exp, b_exp) = (reg.stunned_until(a).unwrap(), reg.stunned_until(b).unwrap());
        assert_eq!((a_exp, b_exp), (reg.frame + 30, reg.frame + 60));
        let blows = reg.player_attacks;
        // a: the next AI think puts it in neutral; it stays there, unmoved, until the expire frame.
        tick(&mut s, &mut reg);
        assert_eq!(reg.unit(a).unwrap().mode, UnitMode::Neutral);
        let a0 = reg.unit(a).unwrap().pos;
        let mut b_end = None;
        while reg.frame < a_exp {
            assert_eq!((reg.unit(a).unwrap().mode, reg.unit(a).unwrap().pos), (UnitMode::Neutral, a0), "frame {}", reg.frame);
            tick(&mut s, &mut reg);
            if b_end.is_none() && reg.unit(b).unwrap().mode == UnitMode::Neutral {
                b_end = Some(reg.frame);
            }
        }
        assert!(!reg.is_stunned(a));
        assert!(reg.stun_stats.idle_thinks >= 5, "a idled every 3 frames: {:?}", reg.stun_stats);
        // After the expire frame a walks again within its pending 3-frame think.
        while reg.frame < a_exp + 4 {
            tick(&mut s, &mut reg);
            if b_end.is_none() && reg.unit(b).unwrap().mode == UnitMode::Neutral {
                b_end = Some(reg.frame);
            }
        }
        assert_eq!(reg.unit(a).unwrap().mode, UnitMode::Walk);
        assert!(reg.unit(a).unwrap().pos[2] > a0[2], "walks on after the stun");
        // b: its attack clip ran to its end (the blow lands: no AI think is pending during an attack), then the
        // neutral start while stunned put its next AI think 45 frames out.
        assert!(reg.player_attacks > blows, "the attack in progress lands");
        let b_end = b_end.expect("b's attack ended while stunned");
        assert_eq!(reg.stun_stats.neutral_waits, 1);
        assert_eq!(starts(&reg, &mut cur), 0);
        while reg.frame + 1 < b_end + 45 {
            tick(&mut s, &mut reg);
            assert_eq!(starts(&reg, &mut cur), 0, "no attack in the 45-frame wait (frame {}, stun ends {b_exp})", reg.frame);
            assert_eq!(reg.unit(b).unwrap().mode, UnitMode::Neutral);
        }
        assert!(reg.frame > b_exp, "the wait outlasts the stun");
        for _ in 0..3 {
            tick(&mut s, &mut reg);
        }
        assert_eq!(starts(&reg, &mut cur), 1, "attacks after the wait");
        assert_eq!(reg.stun_stats.ends, 2);
        // The sim's off switch reaches the registry.
        s.stun_on = false;
        tick(&mut s, &mut reg);
        assert!(!reg.stun(a, 10) && !reg.is_stunned(a));

        // Get-hit while stunned, with the fixture tables (Fire Bolt has GetHit, Fire Wall has not).
        let mut t = damage_tables(SKILLS_T, MISSILES_T, None, 20).unwrap();
        for m in t.missiles.iter_mut().filter(|m| m.missile == "firebolt") {
            m.get_hit = true;
        }
        let mut reg = UnitRegistry::new();
        let k = reg.add_kind(UnitKind::hell_bovine());
        reg.set_damage_tables(Some(t), D2Seed { lo: 3, hi: 4 });
        let c = reg.spawn(k, [0.0; 3], 0.0);
        let set = |reg: &mut UnitRegistry| {
            let u = reg.unit_mut(c).unwrap();
            (u.hp, u.hp_max, u.mode) = (5000, 2000, UnitMode::Walk);
        };
        // Not stunned: a Fire Bolt (45.5 .. 60.5 hp) under max / 16 is soft.
        set(&mut reg);
        reg.damage(c, SKILL_DAMAGE, "Fire Bolt", Some("firebolt"));
        assert_eq!(reg.unit(c).unwrap().mode, UnitMode::Walk);
        // The stunning hit itself plays get-hit (the stun comes before the get-hit test).
        set(&mut reg);
        reg.damage_stun(c, SKILL_DAMAGE, "Fire Bolt", Some("firebolt"), 100);
        assert_eq!(reg.unit(c).unwrap().mode, UnitMode::GetHit);
        assert_eq!(reg.stunned_until(c), Some(reg.frame + 100));
        // No get-hit flag: soft even while stunned.
        set(&mut reg);
        reg.damage(c, SKILL_DAMAGE, "Fire Wall", Some("firewall"));
        assert_eq!(reg.unit(c).unwrap().mode, UnitMode::Walk);
        // Stunned and then frozen by the same hit: the get-hit stays (nothing taken back), and a hit on the frozen,
        // stunned unit plays get-hit again.
        set(&mut reg);
        reg.damage(c, SKILL_DAMAGE, "Fire Bolt", Some("firebolt"));
        assert!(reg.freeze(c, 40));
        assert_eq!(reg.unit(c).unwrap().mode, UnitMode::GetHit);
        assert_eq!(reg.freeze_stats.get_hits_taken_back, 0);
        reg.unit_mut(c).unwrap().mode = UnitMode::Walk;
        reg.damage(c, SKILL_DAMAGE, "Fire Bolt", Some("firebolt"));
        assert_eq!(reg.unit(c).unwrap().mode, UnitMode::GetHit);
        assert_eq!((reg.stun_stats.stunned_get_hits, reg.freeze_stats.frozen_hits), (3, 0));
        // A new stun replaces the expire frame, a shorter one too.
        assert!(reg.stun(c, 5));
        assert_eq!(reg.stunned_until(c), Some(reg.frame + 5));
        assert_eq!(reg.stun_stats.refreshed, 1);
        // The state goes with the death.
        reg.unit_mut(c).unwrap().hp = 1;
        assert_eq!(reg.damage(c, 50, "Fire Bolt", Some("firebolt")), crate::map_units::UnitHitResult::Killed);
        assert!(!reg.is_stunned(c) && reg.stunned_until(c).is_none());
        assert_eq!(reg.stun_stats.died_stunned, 1);
        // A boss is not stunned; the registry off switch.
        let mut boss = UnitKind::hell_bovine();
        boss.monstats = "bossbovine".into();
        boss.boss = true;
        let kb = reg.add_kind(boss);
        let d = reg.spawn(kb, [50.0, 0.0, 0.0], 0.0);
        assert!(!reg.stun(d, 40) && !reg.is_stunned(d));
        assert_eq!(reg.stun_stats.refused, 1);
        let e = reg.spawn(k, [80.0, 0.0, 0.0], 0.0);
        reg.stun_off = true;
        assert!(!reg.stun(e, 40));
        reg.stun_off = false;
        assert!(reg.stun(e, 40));
    }

    thread_local! {
        /// chill tests: the chill of unit 1 is on (the test's stand-in for collide's chill registry).
        static CHILL_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// The classic poison state (D2MOO 2eef3a65
    /// `SUNITDMG_ApplyPoisonDamage`, `D2GAME_MONSTER_ApplyStatRegen`, the event order of Event.cpp) on the
    /// installed Poison Nova, Poison Dagger, Poison Javelin and corpsepoisoncloud columns (no viewer skill has them).
    #[test]
    fn poison_ticks_until_the_expire_frame_and_kills() {
        use crate::map_units::*;
        let row = |c: &[&str]| c.join("\t") + "\n";
        let e = |n: usize| vec![""; n];
        let mut sk = row(&["skill", "EType", "EMin", "EMinLev1", "EMinLev2", "EMinLev3", "EMinLev4", "EMinLev5", "EMax", "EMaxLev1", "EMaxLev2", "EMaxLev3", "EMaxLev4", "EMaxLev5", "HitShift", "ELen", "ELevLen1", "ELevLen2", "ELevLen3"]);
        sk += &row(&["Poison Nova", "pois", "16", "4", "6", "9", "14", "16", "29", "4", "6", "9", "14", "16", "4", "50", "", "", ""]);
        sk += &row(&["Poison Dagger", "pois", "18", "10", "15", "20", "23", "26", "40", "10", "15", "20", "23", "26", "1", "50", "10", "10", "10"]);
        sk += &row(&["Poison Javelin", "pois", "32", "16", "32", "48", "64", "96", "48", "16", "36", "52", "68", "100", "0", "200", "50", "50", "50"]);
        sk += &row(&["Fire Bolt", "fire", "6", "3", "4", "8", "18", "54", "12", "3", "6", "10", "20", "56", "7", "", "", "", ""]);
        let mut mi = row(&["Missile", "Skill", "EType", "EMin", "MinELev1", "MinELev2", "MinELev3", "MinELev4", "MinELev5", "EMax", "MaxELev1", "MaxELev2", "MaxELev3", "MaxELev4", "MaxELev5", "HitShift", "ELen", "ELevLen1", "ELevLen2", "ELevLen3", "GetHit"]);
        mi += &row(&[&["poisonnova", "Poison Nova"][..], &e(13), &["8"], &e(5)].concat());
        mi += &row(&[&["poisonjav", "Poison Javelin"][..], &e(18), &["1"]].concat());
        mi += &row(&["corpsepoisoncloud", "", "pois", "2", "1", "", "", "", "", "2", "1", "", "", "", "", "1", "175", "", "", "", ""]);
        mi += &row(&[&["firebolt", "Fire Bolt"][..], &e(18), &["1"]].concat());
        assert!(sk.lines().all(|l| l.split('\t').count() == 19) && mi.lines().all(|l| l.split('\t').count() == 21));
        // The length rule (SKILLS_GetElementalLength / MISSILE_GetElementalLength) and the routing.
        assert_eq!([1, 8, 9, 16, 17, 20].map(|l| elem_length(l, 50, [10, 10, 10])), [50, 120, 130, 200, 210, 240]);
        assert_eq!(elem_length(0, 50, [10, 10, 10]), 0);
        let t = damage_tables(&sk, &mi, None, 20).unwrap();
        assert_eq!(t.poison_len("Poison Dagger", None), Some(240));
        assert_eq!(t.poison_len("Poison Nova", Some("poisonnova")), Some(50));
        assert_eq!(t.poison_len("Poison Javelin", Some("poisonjav")), Some(200 + 7 * 50 + 8 * 50 + 4 * 50));
        assert_eq!(t.poison_len("Fire Bolt", Some("corpsepoisoncloud")), Some(175), "the missile's own columns");
        assert_eq!(t.poison_len("Fire Bolt", Some("firebolt")), None);
        assert_eq!(t.rule("Poison Nova", Some("poisonnova")), DamageRule::Table { row: "Poison Nova".into(), elem: 5, range256: [128 << 4, 141 << 4] });
        assert_eq!(t.rule("Poison Javelin", Some("poisonjav")), DamageRule::Table { row: "Poison Javelin".into(), elem: 5, range256: [592, 656] });
        assert_eq!(t.rule("Fire Bolt", Some("corpsepoisoncloud")), DamageRule::Table { row: "corpsepoisoncloud".into(), elem: 5, range256: [9 << 1, 9 << 1] });

        let mut reg = UnitRegistry::new();
        let k = reg.add_kind(UnitKind::hell_bovine());
        reg.set_damage_tables(Some(t), D2Seed { lo: 7, hi: 9 });
        // One server frame per call (0.0401 s = 1.0025 frames; the carried fraction stays under 1 for 400 calls).
        let step = |reg: &mut UnitRegistry| {
            reg.step_frames(0.0401);
            reg.regenerate(0.0401);
        };
        let spawn = |reg: &mut UnitRegistry, hp: i32| {
            let id = reg.spawn(k, [0.0; 3], 0.0);
            let u = reg.unit_mut(id).unwrap();
            (u.hp, u.hp_max, u.hp256) = (hp, hp, hp << 8);
            id
        };
        let hp256 = |reg: &UnitRegistry, id| reg.unit(id).unwrap().hp256;
        let mut cur = 0;
        reg.events_since(&mut cur);

        // (1) A Poison Nova hit on a 1000 hp unit: one frame of rate at the hit, then one per frame up to the frame before
        // the expire frame (49 ticks), no natural regen meanwhile; at the expire frame the state goes before the regen.
        let a = spawn(&mut reg, 1000);
        let f0 = reg.frame;
        assert!(matches!(reg.damage(a, SKILL_DAMAGE, "Poison Nova", Some("poisonnova")), UnitHitResult::Hit { .. }));
        let rate = reg.poison_of(a).unwrap().rate256;
        assert!((2048..=2256).contains(&rate), "{rate}");
        assert_eq!(reg.poison_of(a).unwrap(), &Poison { rate256: rate, until: f0 + 50, skill: "Poison Nova".into() });
        assert_eq!(hp256(&reg, a), (1000 << 8) - rate, "the hit deals one frame of the rate");
        let ev = reg.events_since(&mut cur);
        assert!(ev.iter().any(|v| v.id == a && matches!(v.kind, UnitEventKind::Hit { .. }) && !v.get_hit), "a poison-only hit is soft: {ev:?}");
        assert_eq!(reg.unit(a).unwrap().mode, UnitMode::Walk);
        for n in 1..50 {
            step(&mut reg);
            assert_eq!(reg.frame, f0 + n);
            assert_eq!(hp256(&reg, a), (1000 << 8) - (n as i32 + 1) * rate, "frame {n}");
            assert!(reg.is_poisoned(a));
        }
        step(&mut reg);
        assert!(!reg.is_poisoned(a) && reg.poison_of(a).is_none());
        assert_eq!(hp256(&reg, a), (1000 << 8) - 50 * rate + regen_per_frame256(1000, 2), "len x rate in all, then the regen again");
        assert_eq!((reg.poison_stats.ticks, reg.poison_stats.ends, reg.poison_stats.tick_damage256), (49, 1, 49 * rate as i64));
        assert!(reg.events_since(&mut cur).is_empty(), "ticks are no hits");

        // (2) Stacking: a weaker poison changes nothing; one at least as strong takes its rate and expire frame (shorter).
        assert!(reg.poison(a, 500, 100, "Poison Dagger"));
        let f1 = reg.frame;
        assert!(!reg.poison(a, 499, 300, "weaker"));
        assert_eq!(reg.poison_of(a).unwrap(), &Poison { rate256: 500, until: f1 + 100, skill: "Poison Dagger".into() });
        assert!(reg.poison(a, 500, 5, "Poison Nova"));
        assert_eq!(reg.poisoned_until(a), Some(f1 + 5));
        let h = hp256(&reg, a);
        for _ in 0..5 {
            step(&mut reg);
        }
        assert!(!reg.is_poisoned(a));
        assert_eq!(hp256(&reg, a), h - 4 * 500 + regen_per_frame256(1000, 2));
        assert!(!reg.poison(a, 0, 10, "none") && !reg.poison(a, 10, 0, "none"));
        assert_eq!((reg.poison_stats.applied, reg.poison_stats.replaced, reg.poison_stats.weaker_kept), (2, 1, 1));

        // (3) Frozen and stunned: the ticks go on; under 1/256 hp the unit lives with hp 0, at 0 it dies by the poison.
        let b = spawn(&mut reg, 3);
        assert!(reg.freeze(b, 100) && reg.stun(b, 100) && reg.poison(b, 300, 50, "Poison Nova"));
        step(&mut reg);
        assert_eq!(hp256(&reg, b), 768 - 300);
        step(&mut reg);
        assert_eq!(hp256(&reg, b), 168);
        assert!(reg.unit(b).unwrap().live() && reg.unit(b).unwrap().hp == 0);
        reg.events_since(&mut cur);
        step(&mut reg);
        let u = reg.unit(b).unwrap();
        assert_eq!((u.mode, u.hp, u.hp256), (UnitMode::Death, 0, 0));
        let ev = reg.events_since(&mut cur);
        assert!(ev.iter().any(|v| v.id == b && v.kind == UnitEventKind::Died { skill: "Poison Nova".into(), missile: None }), "{ev:?}");
        assert_eq!((reg.poison_stats.kills, reg.poison_stats.frozen_ticks), (1, 3));
        assert!(!reg.is_poisoned(b) && !reg.is_stunned(b));
        assert_eq!(reg.frozen_until(b), Some(u64::MAX), "the freeze stays on the dying unit (monstaydeath 1)");

        // (4) Killed by a hit while poisoned: the state goes with the death.
        let c = spawn(&mut reg, 5);
        assert!(reg.poison(c, 10, 100, "Poison Nova"));
        assert_eq!(reg.damage(c, 50, "Fire Bolt", None), UnitHitResult::Killed);
        assert!(reg.poison_of(c).is_none());
        assert_eq!(reg.poison_stats.died_poisoned, 1);

        // (5) Get-hit: a 2.3 .. 2.6 hp Poison Javelin hit on a 4 hp unit is above max / 4 (the threshold would not skip it),
        // but a poison-only hit plays no get-hit; while stunned the GetHit row plays it.
        let mut s = D2Seed { lo: 1, hi: 2 };
        assert!(!skip_hit_recovery(&mut s, 592, 4 << 8, true));
        let d = spawn(&mut reg, 4);
        reg.events_since(&mut cur);
        assert!(matches!(reg.damage(d, SKILL_DAMAGE, "Poison Javelin", Some("poisonjav")), UnitHitResult::Hit { .. }));
        assert_eq!(reg.unit(d).unwrap().mode, UnitMode::Walk);
        let e2 = spawn(&mut reg, 4);
        assert!(reg.stun(e2, 50));
        assert!(matches!(reg.damage(e2, SKILL_DAMAGE, "Poison Javelin", Some("poisonjav")), UnitHitResult::Hit { .. }));
        assert_eq!(reg.unit(e2).unwrap().mode, UnitMode::GetHit);
        let gh: Vec<bool> = reg.events_since(&mut cur).into_iter().filter(|v| matches!(v.kind, UnitEventKind::Hit { .. })).map(|v| v.get_hit).collect();
        assert_eq!(gh, [false, true]);
        assert_eq!(reg.poisoned_until(d), Some(reg.frame + 1150));

        // (6) Poison resist (ResPo 25): the rate after resist is both the hit's share and the state's rate.
        let mut kr = UnitKind::hell_bovine();
        kr.resist[5] = 25;
        assert_eq!(reg.add_kind(kr), k);
        let g = spawn(&mut reg, 1000);
        reg.damage(g, SKILL_DAMAGE, "Fire Bolt", Some("corpsepoisoncloud"));
        let want = apply_resist(18, 25);
        assert_eq!(reg.poison_of(g).map(|p| (p.rate256, p.until)), Some((want, reg.frame + 175)));
        assert_eq!(hp256(&reg, g), (1000 << 8) - want);

        // (7) Off switch: the hit's own frame only, no state (the installed kind again, no resist).
        assert_eq!(reg.add_kind(UnitKind::hell_bovine()), k);
        reg.poison_off = true;
        let o = spawn(&mut reg, 1000);
        reg.damage(o, SKILL_DAMAGE, "Poison Nova", Some("poisonnova"));
        let dealt = (1000 << 8) - hp256(&reg, o);
        assert!((2048..=2256).contains(&dealt) && !reg.is_poisoned(o));
        assert!(!reg.poison(o, 100, 10, "Poison Nova"));
        // The simulation carries its switch into the registry.
        let mut reg2 = UnitRegistry::new();
        let mut sm = sim(&mut reg2);
        sm.rules.max_alive = 0;
        sm.chill_of = |_| None;
        sm.poison_on = false;
        let floor = |_: f32, _: f32| Some(0.0);
        let hidden = |_: [f32; 3]| false;
        sm.tick_on(&mut reg2, &Field, &Frame { player: [0.0; 3], walking: false, dt: 0.04, floor: &floor, hidden: &hidden });
        assert!(reg2.poison_off);
    }

    /// A chill (Blizzard / Frozen Orb, coldeffect -50) arriving while a unit
    /// is frozen neither shortens nor lengthens the freeze and moves nothing while frozen; after the thaw the unit
    /// runs at the rate of the chill as it is then: a chill that ended during the freeze leaves rate 1, a chill that
    /// still holds gives the walk rate 1/3. SOURCE: the freeze and cold states are separate stat lists
    /// (`SUNITDMG_ApplyColdState` sets only the rate stats and its own expiry, `SUNITDMG_ApplyFreezeState` only the
    /// freeze expiry), and the rates are read from the stats on every update.
    #[test]
    fn chill_while_frozen_keeps_the_freeze_and_the_rate_after_the_thaw() {
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 0;
        s.chill_slow = true;
        s.chill_of = |id| (id == 1 && CHILL_ON.with(|c| c.get())).then_some(-50);
        CHILL_ON.with(|c| c.set(false));
        let player = [100.0, 0.0, 200.0];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        let a = reg.spawn(s.kind, [100.0, 0.0, 100.0], 0.0);
        assert_eq!(a, 1);
        let tick = |s: &mut MonsterSim, reg: &mut UnitRegistry| s.tick_on(reg, &Field, &Frame { player, walking: false, dt: 0.04, floor: &floor, hidden: &hidden });
        for _ in 0..5 {
            tick(&mut s, &mut reg);
        }
        assert_eq!(reg.unit(a).unwrap().mode, UnitMode::Walk);
        // Clip advance and walk distance per tick over `n` ticks (walk clip looped).
        let measure = |s: &mut MonsterSim, reg: &mut UnitRegistry, n: usize| {
            let (mut dc, mut dz) = (0.0f32, 0.0f32);
            for _ in 0..n {
                let u0 = reg.unit(a).unwrap().clone();
                tick(s, reg);
                let u1 = reg.unit(a).unwrap().clone();
                assert_eq!(u1.mode, UnitMode::Walk);
                dc += (u1.clip_t - u0.clip_t).rem_euclid(u1.clip_dur);
                dz += u1.pos[2] - u0.pos[2];
            }
            (dc / n as f32, dz / n as f32)
        };
        let (c_free, z_free) = measure(&mut s, &mut reg, 5);
        assert!((c_free - 0.04).abs() < 1e-4 && z_free > 0.3, "unchilled walk {c_free} {z_free}");
        // Case 1: frozen for 40 frames; a chill starts during the freeze and ends before the thaw.
        assert!(reg.freeze(a, 40));
        let exp = reg.frozen_until(a).unwrap();
        let held = reg.unit(a).unwrap().clone();
        let start = reg.frame;
        while reg.frame < exp {
            let f = reg.frame - start;
            CHILL_ON.with(|c| c.set((10..25).contains(&f)));
            tick(&mut s, &mut reg);
            let u = reg.unit(a).unwrap();
            if reg.frame < exp {
                assert_eq!((u.pos, u.clip_t, u.mode), (held.pos, held.clip_t, held.mode), "held at frame {}", reg.frame);
                assert_eq!(reg.frozen_until(a), Some(exp), "the chill does not change the freeze");
            }
        }
        assert!(s.chilled_frames > 0, "the chill was on during the freeze");
        assert!(!reg.is_frozen(a) && reg.ai_waiting(a), "thawed at its own expire frame");
        let (c1, z1) = measure(&mut s, &mut reg, 5);
        assert!((c1 - 0.04).abs() < 1e-4, "chill ended during the freeze: rate 1 after the thaw ({c1})");
        assert!((z1 / z_free - 1.0).abs() < 0.05, "walk speed 1 after the thaw ({z1} vs {z_free})");
        // Case 2: frozen for 30 frames with the chill on from the start; it still holds after the thaw.
        CHILL_ON.with(|c| c.set(true));
        assert!(reg.freeze(a, 30));
        let exp2 = reg.frozen_until(a).unwrap();
        let held2 = reg.unit(a).unwrap().clone();
        while reg.frame < exp2 {
            tick(&mut s, &mut reg);
            if reg.frame < exp2 {
                assert_eq!(reg.unit(a).unwrap().clip_t, held2.clip_t);
                assert_eq!(reg.frozen_until(a), Some(exp2));
            }
        }
        assert!(!reg.is_frozen(a));
        let (c2, z2) = measure(&mut s, &mut reg, 5);
        assert!((c2 - 0.04 / 3.0).abs() < 1e-4, "chill still on: walk clip 1/3 after the thaw ({c2})");
        assert!((z2 / z_free - 1.0 / 3.0).abs() < 0.05, "chill still on: walk 1/3 after the thaw ({z2} vs {z_free})");
        // The chill ends: back to rate 1.
        CHILL_ON.with(|c| c.set(false));
        let (c3, _) = measure(&mut s, &mut reg, 3);
        assert!((c3 - 0.04).abs() < 1e-4, "{c3}");
    }

    #[test]
    fn far_monsters_despawn() {
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 0;
        reg.spawn(s.kind, [390.0, 0.0, 390.0], 0.0);
        let hidden = |_: [f32; 3]| true;
        let floor = |_: f32, _: f32| Some(0.0);
        s.tick_on(&mut reg, &Field, &Frame { player: [10.0, 0.0, 10.0], walking: false, dt: 0.05, floor: &floor, hidden: &hidden });
        assert_eq!(reg.units().len(), 0);
        assert_eq!(s.despawned, 1);
    }

    #[test]
    fn bound_hidden_needs_one_side() {
        let size = [100.0, 100.0];
        // Identity-like projection: x -> px, z -> py.
        let project = |p: [f32; 3]| Some([p[0], p[2]]);
        assert!(bound_hidden(&project, size, [130.0, 0.0, 50.0], 10.0, 5.0));
        assert!(!bound_hidden(&project, size, [105.0, 0.0, 50.0], 10.0, 5.0));
        assert!(!bound_hidden(&project, size, [50.0, 0.0, 50.0], 10.0, 5.0));
    }

    #[test]
    fn tables_override_kind_numbers() {
        let ms = "Id\thcIdx\tVelocity\tRun\nhellbovine\t391\t6\t7\n";
        let ms2 = "Id\tSizeX\tSizeY\tMeleeRng\nhellbovine\t3\t3\t1\n";
        let (k, notes) = kind_from_tables(UnitKind::hell_bovine(), ms, ms2);
        assert!(notes.is_empty(), "{notes:?}");
        // no component columns: the kind's lists stay; with them, the table's RHv decides
        assert_eq!(k.components[crate::map_units::COMPONENT_RH], ["hal", "pax", "btx"]);
        let ms2c = "Id\tSizeX\tSizeY\tMeleeRng\tTRv\tRav\tRHv\nhellbovine\t2\t2\t2\tlit\t\t\"pax,btx\"\n";
        let (kc, _) = kind_from_tables(UnitKind::hell_bovine(), ms, ms2c);
        assert_eq!(kc.components[crate::map_units::COMPONENT_RH], ["pax", "btx"]);
        assert_eq!(kc.components[1], ["lit"]);
        assert!(kc.components[0].is_empty());
        assert_eq!((k.velocity, k.run, k.size, k.melee_rng), (6.0, 7.0, [3, 3], 1));
        assert_eq!(k.radius_hd, 4.0);
        // SOURCE conversion: Hell Bovine Velocity 5 walks at 11.71875 HD/s.
        assert_eq!(HD_PER_S_PER_VELOCITY, 2.34375);
        assert_eq!(5.0 * HD_PER_S_PER_VELOCITY, 11.71875);
        assert!(is_town("Rogue Encampment") && is_town("rogue-encampment") && is_town("Act 1 - Town") && is_town("The Pandemonium Fortress"));
        assert!(!is_town("Blood Moor") && !is_town("blood-moor"));
        assert_eq!(level_rect_hd([1, 2, 3, 4]), [10.0, 20.0, 40.0, 60.0]);
    }

    #[test]
    fn knockback_slides_to_the_wall_then_plays_get_hit() {
        // A request slides the unit away from the caster on the grid, stops before the
        // wall at cell x = 60 (SMALL pattern), plays KB and then GH.
        use crate::map_knockback as kb;
        if !kb::knockback_on() {
            return;
        }
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 0;
        s.chill_of = |_| None;
        s.knock_kinds.insert(s.kind, kb::KnockKind { id: "hellbovine".into(), has_kb: true, has_gh: true, sand_leaper: false, move_mask: kb::move_mask(false, true), size: UnitSize::Small });
        let player = [300.0, 0.0, 380.0];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        // Unit at cell (56, 100); caster at cell (45, 100): target cell 59, the wall at 60 stops the centre at 58.
        let a = reg.spawn(s.kind, [113.0, 0.0, 201.0], 0.0);
        assert!(kb::request_knockback(a, [91.0, 0.0, 201.0]));
        let tick = |s: &mut MonsterSim, reg: &mut UnitRegistry| s.tick_on(reg, &Field, &Frame { player, walking: false, dt: 0.04, floor: &floor, hidden: &hidden });
        tick(&mut s, &mut reg);
        let u = reg.unit(a).unwrap().clone();
        assert_eq!(u.mode, UnitMode::Knockback);
        assert!((u.facing.abs() - std::f32::consts::PI).abs() < 1e-4, "faces the caster");
        assert!((u.pos[0] - 115.0).abs() < 1e-3, "{:?}", u.pos);
        tick(&mut s, &mut reg);
        tick(&mut s, &mut reg);
        assert_eq!(reg.unit(a).unwrap().pos, [117.0, 0.0, 201.0], "stopped at cell 58 before the wall");
        for _ in 0..5 {
            tick(&mut s, &mut reg);
        }
        // 8 ticks = 0.32 s > the 0.2667 s knockback clip: GH follows, the slide is gone.
        assert_eq!(reg.unit(a).unwrap().mode, UnitMode::GetHit);
        assert_eq!(reg.unit(a).unwrap().pos, [117.0, 0.0, 201.0]);
        assert!(!s.knock.active(a));
        assert_eq!((s.knock.stats.started, s.knock.stats.ray_stopped, s.knock.stats.ended), (1, 1, 1));
    }

    #[test]
    fn knockback_position_holds_through_get_hit_at_60_fps() {
        // The viewer ticks at 1/60 s. The slide ends at its ray
        // target, the unit stays there through the rest of KB and the whole GH clip (no snap back to the pre-hit
        // position), and the report counts the GH after the knockback (getHitsAfter was 0).
        use crate::map_knockback as kb;
        if !kb::knockback_on() {
            return;
        }
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 0;
        s.chill_of = |_| None;
        s.knock_kinds.insert(s.kind, kb::KnockKind { id: "hellbovine".into(), has_kb: true, has_gh: true, sand_leaper: false, move_mask: kb::move_mask(false, true), size: UnitSize::Small });
        let player = [300.0, 0.0, 380.0];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        let start = [113.0f32, 0.0, 151.0];
        let a = reg.spawn(s.kind, start, 0.0);
        assert!(kb::request_knockback(a, [91.0, 0.0, 151.0]));
        let tick = |s: &mut MonsterSim, reg: &mut UnitRegistry| s.tick_on(reg, &Field, &Frame { player, walking: false, dt: 1.0 / 60.0, floor: &floor, hidden: &hidden });
        let mut seen: Vec<(UnitMode, usize, [f32; 3])> = vec![];
        let mut last = start;
        let mut gh_end = None;
        for i in 0..60 {
            tick(&mut s, &mut reg);
            let u = reg.unit(a).unwrap();
            let step = ((u.pos[0] - last[0]).powi(2) + (u.pos[2] - last[2]).powi(2)).sqrt();
            assert!(step <= 50.0 / 60.0 + 1e-3, "frame {i} {:?}: moved {step} HD in one frame", u.mode);
            last = u.pos;
            if u.mode == UnitMode::GetHit {
                gh_end = Some(u.pos);
            }
            if seen.last().map(|v| v.0) != Some(u.mode) {
                seen.push((u.mode, i, u.pos));
            }
        }
        let modes: Vec<_> = seen.iter().map(|v| v.0).collect();
        assert_eq!(&modes[..2], &[UnitMode::Knockback, UnitMode::GetHit], "{seen:?}");
        // KB 0.2667 s = 16 frames, GH 0.4667 s = 28 frames at 60 fps (index 0 is the first frame: GH from index 15,
        // the next mode from index 43).
        assert_eq!((seen[1].1, seen.get(2).map(|v| v.1)), (15, Some(43)), "{seen:?}");
        let slide_end = seen[1].2;
        assert!(slide_end[0] > start[0] + 3.0, "slid away from the caster: {slide_end:?}");
        // Through GH the unit stands at the slide end.
        assert_eq!(gh_end, Some(slide_end), "{seen:?}");
        assert_eq!((s.knock.stats.started, s.knock.stats.ended, s.knock.stats.get_hits_after), (1, 1, 1));
        assert_eq!(s.knock.report()["getHitsAfter"], 1);
    }

    #[test]
    fn knockback_skips_the_ai_think_until_aidel_after_get_hit() {
        // knock + path seam (SOURCE `MONSTERMODE_EndKnockback`: KB then GH): no think during KB or GH; the first
        // think comes `aidel` (15) frames after GH ended in neutral, as after any get-hit.
        use crate::map_knockback as kb;
        use crate::map_monster_ai as ai;
        if !kb::knockback_on() {
            return;
        }
        let mut reg = UnitRegistry::new();
        let mut s = sim(&mut reg);
        s.rules.max_alive = 0;
        s.chill_of = |_| None;
        s.knock_kinds.insert(s.kind, kb::KnockKind { id: "hellbovine".into(), has_kb: true, has_gh: true, sand_leaper: false, move_mask: kb::move_mask(false, true), size: UnitSize::Small });
        let row = ai::AiRow { monstats: "hellbovine".into(), ai: "Skeleton".into(), fun: ai::AiFn::from_ai_name("Skeleton"), difficulty: 0, aidel: 15, aidist: 35, aip: [0; 8], set_boss: false, walk_mode: true, curse_attack1: true, curse_run: false, melee_rng: 2, skills: Default::default(), miss_a: Default::default(), boss: false, hc_idx: 0 };
        s.ai = Some(ai::MonsterAi::new(vec![row], 3101));
        let thinks = |s: &MonsterSim| s.ai.as_ref().unwrap().report()["stats"]["hellbovine"]["thinks"].as_u64().unwrap_or(0);
        let player = [300.0, 0.0, 380.0];
        let hidden = |_: [f32; 3]| false;
        let floor = |_: f32, _: f32| Some(0.0);
        let a = reg.spawn(s.kind, [113.0, 0.0, 151.0], 0.0);
        assert!(kb::request_knockback(a, [91.0, 0.0, 151.0]));
        let tick = |s: &mut MonsterSim, reg: &mut UnitRegistry| s.tick_on(reg, &Field, &Frame { player, walking: false, dt: 0.04, floor: &floor, hidden: &hidden });
        let mut seen = vec![];
        let mut neutral_at = None;
        for i in 0..80 {
            tick(&mut s, &mut reg);
            let m = reg.unit(a).unwrap().mode;
            if seen.last() != Some(&m) {
                seen.push(m);
            }
            if m == UnitMode::Neutral && neutral_at.is_none() {
                neutral_at = Some(i);
            }
            match neutral_at {
                None => assert_eq!(thinks(&s), 0, "no think in {m:?} (tick {i})"),
                Some(n) if i < n + 15 => assert_eq!(thinks(&s), 0, "no think before aidel (tick {i}, neutral at {n})"),
                Some(n) if i >= n + 16 => {
                    assert!(thinks(&s) >= 1, "thinks after aidel (tick {i}, neutral at {n})");
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(&seen[..3], &[UnitMode::Knockback, UnitMode::GetHit, UnitMode::Neutral]);
        assert!(thinks(&s) >= 1);
    }

    /// boss SOURCE SpawnPresetMonster regular branch (D2MOO 2eef3a65): a monstats `Id` place spawns that class;
    /// critters and the quest / difficulty / object cases are not ported; superunique names and monplace codes are
    /// no regular preset.
    #[test]
    fn regular_presets_follow_spawn_preset_monster() {
        let ms = "Id\thcIdx\nExpansion\t\nandariel\t156\nduriel\t211\nchicken\t1\nprisondoor\t2\n";
        let ms2 = "Id\tcritter\nandariel\t\nduriel\t\nchicken\t1\nprisondoor\t\n";
        assert_eq!(preset_monster_class(ms, ms2, "andariel"), Some(Ok("andariel".to_string())));
        assert_eq!(preset_monster_class(ms, ms2, "Duriel"), Some(Ok("duriel".to_string())));
        assert!(matches!(preset_monster_class(ms, ms2, "chicken"), Some(Err(_))));
        assert!(matches!(preset_monster_class(ms, ms2, "prisondoor"), Some(Err(_))));
        assert_eq!(preset_monster_class(ms, ms2, "Bishibosh"), None);
        assert_eq!(preset_monster_class(ms, ms2, "place_bloodraven"), None);
        assert_eq!(preset_monster_class(ms, ms2, "Expansion"), None);
    }

    /// boss ordinary game mode: the seed generator's own Catacombs 4 (37) and Duriel's Lair (73) plans carry the
    /// installed MonPreset places of their DS1 (lvlprest 299 Andy3.ds1, 481 Duriel.ds1); each regular boss preset is
    /// its monstats class; a waiting regular preset spawns once near the character through spawn_unit_as (the
    /// applied player count: hp x2 at 3 players, class Normal, no mods). Root: D2R_ROOT or the checkout.
    #[test]
    fn installed_boss_levels_carry_their_presets() {
        use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
        let root = std::env::var("D2R_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map(|b| String::from_utf8_lossy(&b).into_owned());
        let (ms, ms2, lvl) = (read("data/global/excel/monstats.txt").unwrap(), read("data/global/excel/monstats2.txt").unwrap(), read("data/global/excel/monlvl.txt").unwrap());
        let mut g = SeedGenerator::open(&root).unwrap_or_else(|e| panic!("seed generator on the installed game files: {e}"));
        let mut boss_at = vec![];
        for (level, boss) in [(37, "andariel"), (73, "duriel")] {
            for seed in [3101u32, 3090, 3091, 3092] {
                let p = g.level_plan(d2r_map::generation::seed_pairing::UserSeed::CommandLine(seed as _), 0, level, &PlanOptions::default()).unwrap_or_else(|e| panic!("level {level} seed {seed}: {e}"));
                let mons: Vec<_> = p.plan.preset_units.iter().filter(|u| u.unit_type == 1).map(|u| (u.id, u.name.clone(), u.hd)).collect();
                let defs: Vec<_> = p.plan.pieces.iter().map(|q| q.def).collect();
                println!("BOSSLEVEL level {level} seed {seed} act {} defs {defs:?} size {:?} type-1 presets {mons:?}", p.plan.act, p.plan.size_cells);
                let hits: Vec<_> = mons.iter().filter(|m| m.1.as_deref() == Some(boss)).collect();
                assert_eq!(hits.len(), 1, "level {level} seed {seed}: one {boss} preset");
                assert_eq!(preset_monster_class(&ms, &ms2, boss), Some(Ok(boss.to_string())));
                for m in &mons {
                    let name = m.1.as_deref().unwrap_or("");
                    let regular = preset_monster_class(&ms, &ms2, name);
                    println!("BOSSLEVEL   preset {} {name:?} -> regular {regular:?}", m.0);
                }
                if seed == 3101 {
                    boss_at.push((boss, [hits[0].2[0] as f32, hits[0].2[1] as f32]));
                }
            }
        }
        // cleared -> music handoff: the installed quest levels, and the Den of Evil plan carries its boss preset.
        let levels_txt = read("data/global/excel/levels.txt").expect("installed levels.txt");
        assert_eq!(quest_level_ids(&levels_txt), vec![8, 74], "installed levels.txt Quest");
        for seed in [3101u32, 3090] {
            let p = g.level_plan(d2r_map::generation::seed_pairing::UserSeed::CommandLine(seed as _), 0, 8, &PlanOptions::default()).unwrap_or_else(|e| panic!("Den seed {seed}: {e}"));
            let mons: Vec<_> = p.plan.preset_units.iter().filter(|u| u.unit_type == 1).map(|u| (u.id, u.name.clone(), u.hd)).collect();
            println!("BOSSLEVEL level 8 (Den of Evil) seed {seed} type-1 presets {mons:?}");
            assert_eq!(mons.iter().filter(|m| m.1.as_deref() == Some("Corpsefire")).count(), 1, "Den seed {seed}: one Corpsefire preset");
        }
        // The waiting regular preset spawns through spawn_unit_as with the applied count. An open 1000-cell grid: the
        // Duriel's Lair preset (HD 436) lies past the 200-cell `Field`.
        struct Open;
        impl PathGrid for Open {
            fn mask(&self, c: [i32; 2]) -> u16 {
                if c[0] < 0 || c[1] < 0 || c[0] >= 1000 || c[1] >= 1000 { mask::BLANK | mask::WALL } else { 0 }
            }
        }
        let kind = |id: &str| {
            let mut base = UnitKind::hell_bovine();
            base.monstats = id.to_string();
            let (mut k, _) = kind_from_tables(base, &ms, &ms2);
            let _ = apply_hp_tables(&mut k, &ms, &lvl);
            k
        };
        for (boss, at) in boss_at {
            for players in [1, 3] {
                let mut reg = UnitRegistry::new();
                let k = kind(boss);
                let range = k.hp_range;
                let kb = reg.add_kind(k);
                let mut s = MonsterSim::with_kind(kb, 3101, SpawnRules { despawn_hd: 100_000.0, ..Default::default() });
                s.freeze_of = |_| Vec::new();
                s.rules.max_alive = 0;
                s.set_players(players);
                s.places.push(PresetPlace { name: boss.into(), record: None, class: boss.into(), at, state: BossState::Waiting });
                let hidden = |_: [f32; 3]| true;
                let floor = |_: f32, _: f32| Some(0.0);
                let frame = Frame { player: [at[0] + 50.0, 0.0, at[1]], walking: false, dt: 0.05, floor: &floor, hidden: &hidden };
                s.tick_on(&mut reg, &Open, &frame);
                let BossState::Live(id) = s.places[0].state.clone() else { panic!("{boss}: {:?}", s.places[0]) };
                let u = reg.unit(id).unwrap();
                let num = if players == 3 { 2 } else { 1 };
                assert_eq!((u.monstats.as_str(), u.class, u.umods.len(), u.players, reg.live_count()), (boss, UnitClass::Normal, 0, players, 1));
                if !one_hit() {
                    assert!(u.hp_max >= range[0] * num && u.hp_max <= range[1] * num, "{boss} hp {} range {range:?} x{num}", u.hp_max);
                }
                println!("BOSSLEVEL {boss} preset at {at:?} players {players}: hp {} exp {}", u.hp_max, u.exp);
                s.tick_on(&mut reg, &Open, &frame);
                assert_eq!(reg.live_count(), 1, "{boss}: spawned once");
            }
        }
    }
}

#[cfg(test)]
mod kinds_tests {
    use super::*;

    struct Open;
    impl PathGrid for Open {
        fn mask(&self, c: [i32; 2]) -> u16 {
            if c[0] < 0 || c[1] < 0 || c[0] >= 400 || c[1] >= 400 {
                d2r_game::path::mask::BLANK | d2r_game::path::mask::WALL
            } else {
                0
            }
        }
    }

    fn ready(mut k: UnitKind) -> UnitKind {
        k.clip_seconds = ["neutral", "walk", "attack1", "attack2", "gethit", "death", "dead"].iter().map(|c| (c.to_string(), 1.0)).collect();
        k.velocity = 5.0;
        k
    }

    /// kinds: inside a listed level the spawn draws from the level's candidates (Fallen with its party);
    /// outside every level the Hell Bovine fallback spawns singly; a kind without clips is never a candidate.
    #[test]
    fn level_candidates_spawn_fallen_parties() {
        let mut reg = UnitRegistry::new();
        let cow = reg.add_kind(ready(UnitKind::hell_bovine()));
        let mut fa = ready(UnitKind::blank("fallen1", "fallen1"));
        fa.rarity = 2;
        fa.group = [2, 3];
        fa.party = [2, 3];
        fa.minions = vec!["fallen1".into()];
        let fa = reg.add_kind(fa);
        let zo = reg.add_kind(UnitKind::blank("zombie1", "zombie1")); // no clips: never spawned
        let mut s = MonsterSim::with_kind(cow, 3101, SpawnRules { every_walk_s: 0.1, max_alive: 8, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.levels.push(LevelSpawn { name: "Blood Moor".into(), level_id: 2, rect_hd: [0.0, 0.0, 4000.0, 4000.0], list: vec![], num_mon: 3, region: vec![], candidates: vec![(fa, 2, true), (zo, 2, true)], withheld: vec![] });
        let player = [400.0, 0.0, 400.0];
        let hidden = move |p: [f32; 3]| ((p[0] - player[0]).powi(2) + (p[2] - player[2]).powi(2)).sqrt() > 60.0;
        let floor = |_: f32, _: f32| Some(0.0);
        for _ in 0..3 {
            s.tick_on(&mut reg, &Open, &Frame { player, walking: true, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        let kinds: Vec<usize> = reg.units().iter().map(|u| u.kind).collect();
        assert!(!kinds.is_empty() && kinds.iter().all(|k| *k == fa), "only Fallen in the level: {kinds:?}");
        let by = s.spawned_by_kind.get("fallen1").copied().unwrap_or_default();
        assert!(by[0] >= 1 && by[2] >= 2, "first {} party {}", by[0], by[2]);
        assert_eq!(by[1], 0, "base fallen1 spawns no group (size 1)");
        // Party members stand near their leader.
        let first = reg.units()[0].pos;
        for u in reg.units().iter().take(3) {
            assert!(((u.pos[0] - first[0]).powi(2) + (u.pos[2] - first[2]).powi(2)).sqrt() < 20.0, "{:?} vs {first:?}", u.pos);
        }
        // Outside every level: the Hell Bovine, alone.
        let mut reg2 = UnitRegistry::new();
        let cow2 = reg2.add_kind(ready(UnitKind::hell_bovine()));
        let fa2 = reg2.add_kind(reg.kind(fa).clone());
        let mut s2 = MonsterSim::with_kind(cow2, 3101, SpawnRules { every_walk_s: 0.1, ..Default::default() });
        s2.freeze_of = |_| Vec::new();
        s2.levels.push(LevelSpawn { name: "elsewhere".into(), level_id: 3, rect_hd: [9000.0, 9000.0, 9100.0, 9100.0], list: vec![], num_mon: 1, region: vec![], candidates: vec![(fa2, 2, true)], withheld: vec![] });
        for _ in 0..3 {
            s2.tick_on(&mut reg2, &Open, &Frame { player, walking: true, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        assert!(reg2.spawned >= 1 && reg2.units().iter().all(|u| u.kind == cow2));
        s2.fallback_on = false;
        let before = reg2.spawned;
        for _ in 0..3 {
            s2.tick_on(&mut reg2, &Open, &Frame { player, walking: true, dt: 0.05, floor: &floor, hidden: &hidden });
        }
        assert_eq!(reg2.spawned, before, "fallback off: nothing outside the levels");
    }

    /// BO1: stale host lists can name preset-only kinds, including as a normal group's party member.
    /// The real encounters must still load their boss and authored minions.
    #[test]
    fn preset_only_encounters_stay_out_of_ambient_spawns() {
        for mode in [SpawnMode::Game, SpawnMode::All] {
            let mut reg = UnitRegistry::new();
            let mut fallen = ready(UnitKind::blank("fallen1", "fallen1"));
            fallen.party = [1, 1];
            fallen.minions = vec!["cr_archer1".into()];
            let fallen = reg.add_kind(fallen);
            let [raven, king, archer] = PRESET_ONLY_KINDS.map(|id| {
                reg.add_kind(ready(UnitKind::blank(id, id)))
            });
            let mut sim = MonsterSim::with_kind(fallen, 3101, SpawnRules {
                max_alive: 24,
                ..Default::default()
            });
            sim.mode = mode;
            sim.density = 1;
            sim.all_kinds = vec![fallen, raven, king, archer];
            sim.levels.push(LevelSpawn {
                name: "BO1 fixture".into(),
                level_id: 9,
                rect_hd: [0.0, 0.0, 400.0, 400.0],
                list: vec![],
                num_mon: 4,
                region: vec![],
                candidates: sim.all_kinds.iter().map(|&kind| (kind, 1, true)).collect(),
                withheld: vec![],
            });
            sim.places.push(PresetPlace {
                name: "place_bloodraven".into(),
                record: Some(5),
                class: "bloodraven".into(),
                at: [120.0, 200.0],
                state: BossState::Waiting,
            });
            let bosses = "Superunique\tName\tClass\thcIdx\tMinGrp\tMaxGrp\n\
                          Coldcrow\tColdcrow\tcr_archer1\t2\t4\t4\n\
                          The Cow King\tThe Cow King\tcowking\t39\t6\t6\n";
            for (row, at) in superunique_rows(bosses).into_iter().zip([[150.0, 200.0], [185.0, 200.0]]) {
                sim.bosses.push(PresetBoss {
                    row, at, state: BossState::Waiting, minions: vec![], notes: vec![],
                });
            }
            let frame = Frame {
                player: [100.0, 0.0, 200.0],
                walking: true,
                dt: 0.05,
                floor: &|_, _| Some(0.0),
                hidden: &|_| true,
            };
            assert_eq!(sim.candidates_at(&reg, [100.0, 200.0]), vec![(fallen, 1, true)]);

            sim.preset_bosses(&mut reg, &Open, &frame);
            assert!(matches!(sim.places[0].state, BossState::Live(_)));
            for (boss, kind, count) in [(&sim.bosses[0], archer, 4), (&sim.bosses[1], king, 6)] {
                let BossState::Live(id) = boss.state else { panic!("{boss:?}") };
                let unit = reg.unit(id).unwrap();
                assert_eq!((unit.kind, unit.class), (kind, UnitClass::SuperUnique(boss.row.row)));
                assert_eq!(boss.minions.len(), count);
                for &minion in &boss.minions {
                    let unit = reg.unit(minion).unwrap();
                    assert_eq!((unit.kind, unit.class), (kind, UnitClass::Minion));
                }
            }

            assert!(sim.spawn_one(&mut reg, &Open, &frame));
            assert_eq!(sim.followers_unplaced, 1, "the ambient party cannot borrow Coldcrow's archer");
            sim.preset_bosses(&mut reg, &Open, &frame);
            for (kind, expected) in [(fallen, 1), (raven, 1), (archer, 5), (king, 7)] {
                assert_eq!(reg.units().iter().filter(|u| u.kind == kind).count(), expected);
            }

            sim.kind = raven;
            sim.fallback_on = true;
            for fallback_mode in [SpawnMode::Game, SpawnMode::Cows] {
                sim.mode = fallback_mode;
                assert!(sim.candidates_at(&reg, [500.0, 500.0]).is_empty());
            }
        }
    }

    /// A registry with the cow, a Fallen with its party and a Zombie group, all with clips, plus the Blood
    /// Moor level whose candidates are the Fallen and the Zombie.
    fn teaser_sim(seed: u64, max_alive: usize) -> (UnitRegistry, MonsterSim, [usize; 3]) {
        let mut reg = UnitRegistry::new();
        let cow = reg.add_kind(ready(UnitKind::hell_bovine()));
        let mut fa = ready(UnitKind::blank("fallen1", "fallen1"));
        fa.rarity = 2;
        fa.party = [2, 3];
        fa.minions = vec!["fallen1".into()];
        let fa = reg.add_kind(fa);
        let mut zo = ready(UnitKind::blank("zombie1", "zombie1"));
        zo.rarity = 2;
        zo.group = [1, 2];
        let zo = reg.add_kind(zo);
        let mut s = MonsterSim::with_kind(cow, seed, SpawnRules { every_walk_s: 0.1, max_alive, ..Default::default() });
        s.freeze_of = |_| Vec::new();
        s.levels.push(LevelSpawn { name: "Blood Moor".into(), level_id: 2, rect_hd: [0.0, 0.0, 4000.0, 4000.0], list: vec![], num_mon: 3, region: vec![], candidates: vec![(fa, 2, true), (zo, 2, true)], withheld: vec![] });
        s.all_kinds = vec![cow, fa, zo];
        (reg, s, [cow, fa, zo])
    }
    fn teaser_ticks(reg: &mut UnitRegistry, s: &mut MonsterSim, n: usize, walking: bool) {
        let player = [400.0, 0.0, 400.0];
        let hidden = move |p: [f32; 3]| ((p[0] - player[0]).powi(2) + (p[2] - player[2]).powi(2)).sqrt() > 60.0;
        let floor = |_: f32, _: f32| Some(0.0);
        for _ in 0..n {
            s.tick_on(reg, &Open, &Frame { player, walking, dt: 0.05, floor: &floor, hidden: &hidden });
        }
    }

    /// After fights (a frozen unit, a poisoned unit, a corpse, a knockback
    /// slide) the reset leaves no unit, and the next tick places the set a fresh simulation of the same seed places
    /// by the same route at the same character position: same kinds, same positions, all alive, none frozen or
    /// poisoned. The density and mode stay. Mode cows (single spawns): group and party sizes are drawn from the
    /// unit's id seed, and unit ids continue after the key (no id reuse), so grouped kinds get other group sizes.
    #[test]
    fn reset_key_respawns_the_fresh_set() {
        let set = |reg: &UnitRegistry| reg.units().iter().map(|u| (u.kind, u.pos.map(|v| (v * 1000.0).round() as i64), u.live())).collect::<Vec<_>>();
        let (mut reg, mut s, _) = teaser_sim(3101, 8);
        (s.mode, s.density) = (SpawnMode::Cows, 2);
        teaser_ticks(&mut reg, &mut s, 40, true);
        let ids: Vec<UnitId> = reg.units().iter().map(|u| u.id).collect();
        assert!(ids.len() >= 3, "{} units", ids.len());
        reg.freeze(ids[0], 100);
        reg.poison(ids[1], 256, 100, "test");
        reg.unit_mut(ids[2]).unwrap().mode = UnitMode::Dead;
        let removed = s.reset(&mut reg);
        assert_eq!((removed, reg.units().len()), (ids.len(), 0), "living, dying and corpses leave");
        assert!(reg.is_frozen(ids[0]) == false && reg.is_poisoned(ids[1]) == false);
        teaser_ticks(&mut reg, &mut s, 1, false);
        let (mut fresh_reg, mut fresh, _) = teaser_sim(3101, 8);
        (fresh.mode, fresh.density) = (SpawnMode::Cows, 2);
        assert_eq!(fresh.reset(&mut fresh_reg), 0);
        teaser_ticks(&mut fresh_reg, &mut fresh, 1, false);
        let (a, b) = (set(&reg), set(&fresh_reg));
        println!("RK1 monsters: {} after the key, {} fresh; density x{}", a.len(), b.len(), s.density);
        assert!(!a.is_empty());
        assert_eq!(a, b, "the set after the key equals the fresh set");
        assert!(reg.units().iter().all(|u| u.live() && !reg.is_frozen(u.id) && !reg.is_poisoned(u.id)));
        assert_eq!((s.mode, s.density), (SpawnMode::Cows, 2), "the mode and density stay");
    }

    /// C cycles game -> cows -> all -> game, B x1 -> x2 -> x4 -> x8 -> x1; the env names parse; a change
    /// removes the living monsters (no death, corpses stay) and spawns around the character on the next tick without
    /// walking; the same setting changes nothing.
    #[test]
    fn spawn_mode_cycle() {
        use SpawnMode::*;
        assert_eq!((Game.next(), Cows.next(), All.next()), (Cows, All, Game));
        assert_eq!((SpawnMode::parse("cows"), SpawnMode::parse(" ALL "), SpawnMode::parse("game"), SpawnMode::parse("x")), (Some(Cows), Some(All), Some(Game), None));
        assert_eq!([1, 2, 4, 8, 3].map(next_density), [2, 4, 8, 1, 1]);
        let (mut reg, mut s, [cow, ..]) = teaser_sim(3101, 8);
        assert_eq!((s.mode, s.density, s.max_live()), (Game, 1, 8));
        teaser_ticks(&mut reg, &mut s, 20, true);
        let live = reg.live_count();
        assert!(live >= 1);
        // One corpse: it stays across the change.
        let dead = reg.units()[0].id;
        reg.unit_mut(dead).unwrap().mode = UnitMode::Dead;
        let mut cur = 0;
        let _ = reg.events_since(&mut cur);
        assert!(!s.set_spawn(&mut reg, Game, 1), "same setting: no change");
        assert!(s.set_spawn(&mut reg, Cows, 1));
        let ev = reg.events_since(&mut cur);
        assert!(ev.iter().all(|e| matches!(e.kind, crate::map_units::UnitEventKind::Removed)), "no death events: {ev:?}");
        assert_eq!(ev.len(), live - 1);
        assert_eq!((reg.live_count(), reg.units().len(), s.mode_removed), (0, 1, live as u64 - 1));
        // The burst: standing still, the new mode fills up to the live limit over ticks (invis: at most
        // BURST_GROUPS_PER_TICK groups per tick; cows spawn singly), only cows.
        teaser_ticks(&mut reg, &mut s, 1, false);
        assert!(reg.live_count() >= 1 && reg.live_count() <= BURST_GROUPS_PER_TICK, "{}", reg.live_count());
        let n = s.max_live();
        teaser_ticks(&mut reg, &mut s, n, false);
        assert_eq!(reg.live_count(), s.max_live());
        assert!(reg.units().iter().filter(|u| u.live()).all(|u| u.kind == cow));
        assert!(s.spawn_text(reg.live_count()).contains("COWS ONLY"));
    }

    /// A density change keeps the living units the new limit
    /// holds (no Removed event for them), fills the rest over ticks; lowering removes only the newest beyond the limit.
    #[test]
    fn density_change_keeps_living_units() {
        let (mut reg, mut s, _) = teaser_sim(3101, 8);
        s.mode = SpawnMode::Cows;
        teaser_ticks(&mut reg, &mut s, 400, true);
        assert_eq!(reg.live_count(), 8);
        let before: Vec<UnitId> = reg.units().iter().filter(|u| u.live()).map(|u| u.id).collect();
        let mut cur = 0;
        let _ = reg.events_since(&mut cur);
        assert!(s.set_spawn(&mut reg, SpawnMode::Cows, 2));
        assert!(reg.events_since(&mut cur).is_empty(), "nothing removed going up");
        assert_eq!(s.mode_removed, 0);
        teaser_ticks(&mut reg, &mut s, 1, false);
        assert!(reg.live_count() <= 8 + BURST_GROUPS_PER_TICK);
        teaser_ticks(&mut reg, &mut s, 40, false);
        assert_eq!(reg.live_count(), 16);
        assert!(before.iter().all(|id| reg.unit(*id).is_some_and(|u| u.live())), "the first 8 still live");
        // Down: x2 -> x1 removes the 8 newest, keeps the oldest 8.
        let live: Vec<UnitId> = reg.units().iter().filter(|u| u.live()).map(|u| u.id).collect();
        assert!(s.set_spawn(&mut reg, SpawnMode::Cows, 1));
        assert_eq!(reg.live_count(), 8);
        assert!(live[..8].iter().all(|id| reg.unit(*id).is_some()) && live[8..].iter().all(|id| reg.unit(*id).is_none()));
        // A mode change still removes every living unit.
        assert!(s.set_spawn(&mut reg, SpawnMode::All, 1));
        assert_eq!(reg.live_count(), 0);
    }

    /// Mode cows spawns only Hell Bovines, singly, inside the listed level too.
    #[test]
    fn spawn_mode_cows_only() {
        let (mut reg, mut s, [cow, ..]) = teaser_sim(3101, 16);
        s.mode = SpawnMode::Cows;
        teaser_ticks(&mut reg, &mut s, 60, true);
        assert!(reg.spawned >= 10);
        assert!(reg.units().iter().all(|u| u.kind == cow));
        assert_eq!(s.spawned_by_kind.get("hellbovine").map(|v| v[1] + v[2]), Some(0), "singly");
    }

    /// Mode all gives every registered kind at least once over 200 seeds (equal weight), the Fallen with
    /// its party, the Zombie with its group; mode game never leaves the level's candidates inside the level.
    #[test]
    fn spawn_mode_all_reaches_every_kind() {
        let mut firsts = std::collections::BTreeMap::<usize, u32>::new();
        let mut party = 0;
        for seed in 0..200u64 {
            let (mut reg, mut s, [_, fa, _]) = teaser_sim(seed, 8);
            s.mode = SpawnMode::All;
            teaser_ticks(&mut reg, &mut s, 3, true);
            let first = reg.units().first().map(|u| u.kind).expect("one spawn");
            *firsts.entry(first).or_default() += 1;
            if first == fa {
                party += s.spawned_by_kind.get("fallen1").map_or(0, |v| v[2]);
            }
        }
        println!("TEASER all: first kinds over 200 seeds {firsts:?}, fallen party members {party}");
        assert_eq!(firsts.len(), 3, "{firsts:?}");
        assert!(firsts.values().all(|n| *n >= 40), "equal weight: {firsts:?}");
        assert!(party > 0);
        let (mut reg, mut s, [cow, ..]) = teaser_sim(3101, 16);
        teaser_ticks(&mut reg, &mut s, 60, true);
        assert!(reg.units().iter().all(|u| u.kind != cow), "game: the level's candidates only");
    }

    /// Density n spawns n groups per spawn step; the live limit is max_alive x n capped at
    /// DENSITY_LIVE_CAP (x1 keeps max_alive).
    #[test]
    fn density_scales_group_count() {
        let groups = |density: u32| {
            let (mut reg, mut s, _) = teaser_sim(3101, 400);
            s.mode = SpawnMode::Cows;
            s.density = density;
            teaser_ticks(&mut reg, &mut s, 8, true);
            (s.spawned_by_kind.values().map(|v| v[0]).sum::<u64>(), s.max_live())
        };
        let (g1, m1) = groups(1);
        let (g4, m4) = groups(4);
        println!("TEASER density: groups x1 {g1} x4 {g4}; live limit x1 {m1} x4 {m4}");
        assert!(g1 >= 2);
        assert_eq!(g4, 4 * g1);
        assert_eq!((m1, m4), (400, 400));
        let (_, mut s, _) = teaser_sim(3101, 16);
        s.density = 8;
        assert_eq!(s.max_live(), 96);
        s.density = 4;
        assert_eq!(s.max_live(), 64);
    }

    /// Mode game x1 is the earlier spawn: the same events, positions and kinds as a sim whose mode
    /// was never touched (the default is game x1 and setting it again is no change).
    #[test]
    fn game_mode_x1_unchanged() {
        let run = |touch: bool| {
            let (mut reg, mut s, _) = teaser_sim(3092, 8);
            if touch {
                assert!(!s.set_spawn(&mut reg, SpawnMode::Game, 1));
            }
            teaser_ticks(&mut reg, &mut s, 80, true);
            let mut cur = 0;
            reg.events_since(&mut cur).iter().map(|e| format!("{:?} {} {:?}", e.kind, e.monstats, e.world)).collect::<Vec<_>>()
        };
        let (a, b) = (run(false), run(true));
        assert!(!a.is_empty());
        assert_eq!(a, b);
    }

    /// kinds: levels.txt rows match on Name / *StringName / LevelName in compare form; the region uses the list.
    #[test]
    fn level_rows_and_region() {
        let levels = "Name\t*StringName\tId\tNumMon\tmon1\tmon2\tmon3\trangedspawn\tLevelName\nAct 1 - Town\tRogue Encampment\t1\t0\t\t\t\t0\tRogue Encampment\nAct 1 - Wilderness 1\tBlood Moor\t2\t3\tzombie1\tfallen1\tquillrat1\t0\tBlood Moor\n";
        let monstats = "Id\tisSpawn\trangedtype\nzombie1\t1\t0\nfallen1\t1\t0\nquillrat1\t1\t1\n";
        assert_eq!(level_row(levels, "blood-moor").and_then(|r| r.get("Id").cloned()).as_deref(), Some("2"));
        assert_eq!(level_row(levels, "Act 1 - Wilderness 1").and_then(|r| r.get("Id").cloned()).as_deref(), Some("2"));
        let (id, list, n, region) = level_region(levels, monstats, "Blood Moor", 99).unwrap();
        assert_eq!((id, n), (2, 3));
        assert_eq!(list, ["zombie1", "fallen1", "quillrat1"]);
        let mut r = region.clone();
        r.sort();
        assert_eq!(r, ["fallen1", "quillrat1", "zombie1"]);
        assert_eq!(level_region(levels, monstats, "Blood Moor", 99).unwrap().3, region, "deterministic");
        assert!(level_region(levels, monstats, "Cold Plains", 99).is_err());
    }

    /// kinds batch 2 hold planning: the joined Blood Moor + Cold Plains plan per seed (offsets, sizes, start) and
    /// the Cold Plains region (NumMon 3 of 4; fallenshaman1 pending review). CPU only; prints, asserts nothing installed.
    #[test]
    fn installed_cold_plains_plans() {
        use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
        let root = std::env::var("D2R_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map(|b| String::from_utf8_lossy(&b).into_owned());
        let (levels, monstats) = (read("data/global/excel/levels.txt").unwrap(), read("data/global/excel/monstats.txt").unwrap());
        let mut g = SeedGenerator::open(&root).unwrap();
        for seed in [3101u64].into_iter().chain(3090..3130) {
            let cold = level_region(&levels, &monstats, "Cold Plains", seed).map(|r| r.3).unwrap_or_default();
            let moor = level_region(&levels, &monstats, "Blood Moor", seed).map(|r| r.3).unwrap_or_default();
            let plan = g.joined_plan(d2r_map::generation::seed_pairing::UserSeed::CommandLine(seed as _), 0, &[2, 3], &PlanOptions::default());
            let lv = plan.as_ref().map(|j| (j.levels.iter().map(|l| (l.level, l.offset_tiles, l.size_tiles)).collect::<Vec<_>>(), j.level_start_hd(2), j.level_centre_tiles(2))).map_err(|e| e.to_string());
            println!("COLDPLANS seed {seed} cold {cold:?} moor {moor:?} plan {lv:?}");
            // `--level cold-plains+blood-moor` starts at the Cold Plains centre.
            let plan32 = g.joined_plan(d2r_map::generation::seed_pairing::UserSeed::CommandLine(seed as _), 0, &[3, 2], &PlanOptions::default());
            let lv32 = plan32.as_ref().map(|j| (j.levels.iter().map(|l| (l.level, l.offset_tiles, l.size_tiles)).collect::<Vec<_>>(), j.level_start_hd(3), j.level_centre_tiles(3))).map_err(|e| e.to_string());
            println!("COLDFIRST seed {seed} plan [3,2] {lv32:?}");
        }
    }
    /// kinds: the first spawn picks per map seed in the installed Blood Moor
    /// (region order, then the Hell Bovine; rarity 2/2/2/1), without the GPU. Prints; asserts nothing installed-specific.
    #[test]
    fn installed_blood_moor_first_picks() {
        let game = d2r_assets::gamefiles::require();
        let read = |rel: &str| game.read_io(rel).map(|b| String::from_utf8_lossy(&b).into_owned());
        let (levels, monstats) = (read("data/global/excel/levels.txt").unwrap(), read("data/global/excel/monstats.txt").unwrap());
        for seed in [3101u64].into_iter().chain(3090..3130) {
            let (_, _, _, region) = level_region(&levels, &monstats, "Blood Moor", seed).unwrap();
            let mut c: Vec<(&str, i32)> = region.iter().map(|m| (m.as_str(), 2)).collect();
            c.push(("hellbovine", 1));
            let mut ss = crate::map_units::D2Seed::for_unit(seed ^ 0x1160_5BA7_0000_0000, 1);
            let picks: Vec<&str> = (0..8).map(|_| crate::map_units::rarity_pick(&mut ss, &c).unwrap()).collect();
            let cold = level_region(&levels, &monstats, "Cold Plains", seed).map(|r| r.3).unwrap_or_default();
            println!("FIRSTPICKS seed {seed} region {region:?} picks {picks:?} coldPlains {cold:?}");
        }
    }

}
