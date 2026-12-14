//! monster: unit registry of the playable viewer (pure CPU, no GPU types).
//!
//! One process-wide registry of monster units (first kind: the Hell Bovine, monstats
//! `hellbovine`). Other lanes read and hit units through the free functions at the bottom
//! (`*1160`), so no viewer plumbing is needed:
//!
//! * collide (missile vs unit): [`segment_hit`], [`units_in_radius`], [`damage`]
//! * sorclight (Chain Lightning / Static Field / Thunder Storm / Telekinesis targets):
//!   [`nearest_units`], [`units_in_radius`], [`damage`]
//! * sound (monster sounds): [`take_unit_events`] (own cursor per consumer) and
//!   [`unit_clips`] (current clip per live unit, for timeline events)
//! * path: the walking monster asks `next_step(from, goal, size)`; until it lands the
//!   monster sim walks straight with grid collision (`map_monsters`).
//!
//! World space: HD units, y up, ground plane (x, z); one sub-tile = 2 HD
//! (`d2r_game::units::HD_UNITS_PER_SUBTILE`). Facing = radians of the ground direction,
//! `atan2(dz, dx)`.
//!
//! Source facts (installed tables, wiki/Monsters/Hell Bovine animation and sound180.md):
//! monstats2 `SizeX`/`SizeY` (sub-tiles), `MeleeRng`; monstats `Velocity`/`Run`; the HD clip
//! names and durations. HYPOTHESIS (labelled where used): the collision disc radius from
//! the sub-tile size. SOURCE (classic reference, melee): the melee range test on sub-tile cells
//! (`UNITS_IsInMeleeRange` / `D2Common_10399`, [`in_melee_range`]). SOURCE (classic reference, hp):
//! a spawned unit rolls its hit points from the kind's monstats / monlvl range
//! ([`roll_hp`], [`UnitKind::hp_range`]). AUTHORED: every active skill
//! deals 1 damage; hp = 1 only as the fallback without tables and with the one-hit switch.
use std::collections::VecDeque;
use std::sync::Mutex;

/// HD world units per sub-tile (`d2r_game::units::HD_UNITS_PER_SUBTILE`).
pub const HD_PER_SUBTILE: f32 = 2.0;
/// AUTHORED 1 hp per monster. Since hp this applies only
/// when the installed tables are unreadable or the one-hit switch is enabled
/// (`D2R_MONSTER_ONE_HIT=1`, [`crate::map_monsters::MONSTER_ONE_HIT_ENV`]).
pub const MONSTER_HP: i32 = 1;
/// The amount the skill lanes pass to [`damage`] for "one skill hit". AUTHORED:
/// every active skill deals 1 damage. Since dmg the registry resolves this amount
/// to the classic table damage of the (skill, missile) pair when the tables are installed
/// ([`UnitRegistry::set_damage_tables`], [`DamageTables::rule`]); without tables, with the one-hit switch
/// (`D2R_MONSTER_ONE_HIT=1`) or for an UNRESOLVED pair it stays 1 damage.
pub const SKILL_DAMAGE: i32 = 1;
/// Event ring size: a consumer that falls further behind loses the oldest events.
pub const EVENT_RING: usize = 4096;

pub type UnitId = u64;

/// Unit mode (classic mode tokens in brackets).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnitMode {
    /// NU
    Neutral,
    /// WL
    Walk,
    /// RN (path / sound): clip `run`; a kind without an installed run clip plays `walk`
    /// ([`UnitRegistry::set_mode`], HOST POLICY). The monster cow chase never sets it; each kind's own AI does.
    Run,
    /// A1
    Attack1,
    /// A2
    Attack2,
    /// SC (andariel HOOK): the `cast` clip of a skill whose monstats `Sk<n>mode` is SC or a monseq sequence of SC
    /// frames (Andariel `seq_andarielspray`); one-shot like A1 / A2, then neutral.
    Cast,
    /// GH
    GetHit,
    /// BL, a one-shot shield reaction.
    Block,
    /// KB (knock, collide seam): the `knockback` clip plays once while `map_knockback` slides the unit.
    Knockback,
    /// resurrect S1: monstats2 `ResurrectMode` S1, the Fallen rise after Resurrect (clip `skill1`); plays once,
    /// then neutral. Live (hittable) while it plays.
    Skill1,
    /// fallens21160 (M1): S2 (MONMODE_SKILL2, monmode.txt row 9), clip `skill2`. SOURCE D2MOO 2eef3a65
    /// `AITHINK_Fn006_Fallen` changes to it on the target (`AITACTICS_ChangeModeAndTargetUnit`); the Fallen has no skill
    /// on it, so the mode is its animation only. Plays once, then neutral. A kind enters it only when monstats2 `mS2`
    /// is set and its HD unit has the clip ([`UnitKind::skill2_mode`], map_cows load).
    /// Sound: the D2R unit sound dispatch sends effective mode 9 to monsounds `Skill2` with no HD
    /// gate (STATIC; INSTALLED fallen `Skill2` `fallen_warcry_1`, no CvtMo row; the fallen1
    /// timelines have no `skill2` entry). audio plays it when [`UnitRegistry::clips`] turns `skill2`; no
    /// unit event is needed. HYPOTHESIS: at the mode's first frame.
    Skill2,
    /// S3, the Defiler summon appearance. Plays once and returns to neutral.
    Skill3,
    /// SQ, the one-shot connected Act II hireling Jab.
    HirelingJab,
    /// DT: death clip plays; the unit already left the live set.
    Death,
    /// DD: corpse.
    Dead,
}

impl UnitMode {
    /// Classic two-letter token.
    pub fn token(self) -> &'static str {
        match self {
            Self::Neutral => "NU",
            Self::Walk => "WL",
            Self::Run => "RN",
            Self::Attack1 => "A1",
            Self::Attack2 => "A2",
            Self::Cast => "SC",
            Self::GetHit => "GH",
            Self::Block => "BL",
            Self::Knockback => "KB",
            Self::Skill1 => "S1",
            Self::Skill2 => "S2",
            Self::Skill3 => "S3",
            Self::HirelingJab => "SQ",
            Self::Death => "DT",
            Self::Dead => "DD",
        }
    }
    /// HD timeline / clip key of the mode (`combined.timelines` animation names).
    pub fn clip(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Walk => "walk",
            Self::Run => "run",
            Self::Attack1 => "attack1",
            Self::Attack2 => "attack2",
            Self::Cast => "cast",
            Self::GetHit => "gethit",
            Self::Block => "block",
            Self::Knockback => "knockback",
            Self::Skill1 => "skill1",
            Self::Skill2 => "skill2",
            Self::Skill3 => "skill3",
            Self::HirelingJab => "sequence",
            Self::Death => "death",
            Self::Dead => "dead",
        }
    }
    /// Live = hittable and targetable (not dying, not dead).
    pub fn live(self) -> bool {
        !matches!(self, Self::Death | Self::Dead)
    }
    /// Looping clip (walk, neutral, dead hold); the others play once.
    pub fn looped(self) -> bool {
        matches!(self, Self::Neutral | Self::Walk | Self::Run | Self::Dead)
    }
}

/// Static data of one monster kind (one monstats row), shared by all its units.
#[derive(Clone, Debug, PartialEq)]
pub struct UnitKind {
    /// monstats `Id`, e.g. `hellbovine`.
    pub monstats: String,
    /// HD directory: `data/hd/character/enemy/<hd_dir>/` (`hellbovine`).
    pub hd_dir: String,
    /// monstats2 SizeX / SizeY (sub-tiles).
    pub size: [u32; 2],
    /// HYPOTHESIS: collision disc radius (HD) = (SizeX + 1) / 2 sub-tiles, the disc around the
    /// classic size-2 footprint (centre + four cardinal sub-tiles, "Collision audit43"): 3 HD.
    pub radius_hd: f32,
    /// monstats2 MeleeRng (sub-tiles).
    pub melee_rng: u32,
    /// monstats Velocity / Run (classic speed units; x `HD_PER_S_PER_VELOCITY` = 2.34375 for HD/s, SOURCE).
    pub velocity: f32,
    pub run: f32,
    /// HD clip durations (seconds, at 1x) by mode clip key; missing = 1 s (UNRESOLVED).
    pub clip_seconds: Vec<(String, f32)>,
    /// Attack hit frame per attack clip as (clip, action frame, logical frames) of the legacy
    /// AnimData record. SOURCE (wiki/Monsters/Hell Bovine animation and sound180.md): A1 and A2
    /// have 19 logical frames, action flag 1 at frame 9 (A1) and 8 (A2).
    pub hit_frames: Vec<(String, u32, u32)>,
    /// monstats2 component choices per slot ([`COMPONENT_SLOTS`] order, the `HDv` .. `S8v`
    /// columns split as the classic table linker does, see [`component_choices`]). The choice
    /// count of a slot is the length of its list.
    pub components: Vec<Vec<String>>,
    /// The hit point range [min, max] a unit of this kind rolls at spawn ([`roll_hp`]), from
    /// [`crate::map_monsters::monster_hp`] on the installed monstats / monlvl rows;
    /// [`MONSTER_HP`] for both when the tables were not read or the one-hit switch is set.
    pub hp_range: [i32; 2],
    pub corpse: crate::corpse::CorpseRules,
    /// The rule and inputs behind `hp_range` (play report and start line).
    pub hp_note: String,
    /// players SOURCE: monstats `Align` (`MONALIGN_EVIL` 0, `MONALIGN_GOOD` 1, 2 neutral; an empty cell is 0).
    /// Only an evil kind takes the player count bonus (`MONSTER_GetPlayerCountBonus`).
    pub align: i32,
    /// players SOURCE: one unit's experience before the player count bonus, monstats `Exp` of the difficulty x
    /// monlvl `XP` / 100 (`NoRatio`: the table value; [`crate::map_monsters::monster_exp`]); 0 when the
    /// tables were not read.
    pub exp_base: i32,
    /// Monstats resistances of the difficulty in [`RESIST_COLUMNS`] order (percent; empty = 0).
    pub resist: [i32; 6],
    /// Monstats `DamageRegen` (Hell Bovine 2), see [`regen_per_frame256`].
    pub damage_regen: i32,
    /// Monstats2 `mGH`: the kind has a get-hit mode (Hell Bovine 1), see [`skip_hit_recovery`].
    pub get_hit_mode: bool,
    /// monstats2 mBL with the original Diablo reaction exclusions applied.
    pub block_mode: bool,
    /// fallens21160: monstats2 `mS2` (installed fallen1 / fallen2: 1). The renderer loads the `skill2` clip only for
    /// such a kind; [`UnitKind::skill2_clip`] is true once it is loaded.
    pub skill2_mode: bool,
    /// Base BL recovery in 25 Hz ticks, for an ordinary monster without faster block or Holy Shield.
    pub block_recovery_ticks: u32,
    /// Monstats `aidel` (Normal; Hell Bovine 15): 25 Hz frames from the thaw to the next AI think
    /// (SOURCE `SUNITDMG_RemoveFreezeState`; 15 when not positive).
    pub ai_delay: i32,
    /// Monstats `boss` (Hell Bovine empty = false): a boss is never stunned (SOURCE `SUNITDMG_ExecuteEvents`,
    /// see [`stun_length`]).
    pub boss: bool,
    /// kinds: monstats `Code` (Hell Bovine `EC`), the AnimData key prefix ([`animdata_key`]).
    pub code: String,
    /// kinds: monstats2 `BaseW` (Hell Bovine `hth`), the AnimData weapon class of a monster.
    pub base_w: String,
    /// kinds: monstats `TransLvl` (the class palette selector; the HD variant entry is TransLvl + 2, SOURCE
    /// wiki/Monsters/Carver and Rakanishu animation.md).
    pub trans_lvl: i32,
    /// kinds: monstats `Rarity` (the region pick weight, SOURCE `MONSTERCHOOSE_GetPresetMonsterId`).
    pub rarity: i32,
    /// kinds: monstats `BaseId` (the classic group rule skips the group size of base `fallen1`).
    pub base_id: String,
    /// kinds: monstats `MinGrp` / `MaxGrp` (SOURCE `MONSTERREGION_SpawnMonsterGroup`).
    pub group: [u32; 2],
    /// kinds: monstats `PartyMin` / `PartyMax` and the minion rows `minion1` / `minion2` (SOURCE
    /// `MONSTERSPAWN_SpawnMinionParty`).
    pub party: [u32; 2],
    pub minions: Vec<String>,
    /// kinds: monstats `MissA1` / `MissA2` (empty = a melee attack). A missile attack is withheld while its
    /// missile is not ported (HOST POLICY, [`UnitKind::attack_modes`]).
    pub missiles: [String; 2],
    /// kinds: monstats `rangedtype` (the classic `rangedspawn` retry of [`region_pick`]).
    pub ranged: bool,
    /// The monstats skill slots `Skill1..8` with their skills.txt columns
    /// ([`crate::map_monsters::kind_skills`]); empty = the kind casts nothing.
    pub skills: Vec<MonSkill>,
    /// resurrect: monstats2 `ResurrectMode` (SOURCE `MONSTERSPAWN_GetResurrectMode`: the mode a raised corpse plays;
    /// None = not read, NU / unset = neutral).
    pub resurrect_mode: Option<UnitMode>,
}

/// One monstats skill slot (`Skill<n>`, `Sk<n>mode`, `Sk<n>lvl`) and its skills.txt row (SOURCE tables).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonSkill {
    /// 1..8 (the `Skill<n>` column).
    pub slot: u8,
    /// skills.txt `skill` (e.g. `ShamanFire`) and `*Id` (160).
    pub skill: String,
    pub skill_id: i32,
    /// skills.txt `srvdofunc` (85 ShamanFire, 97 Resurrect).
    pub srvdofunc: i32,
    /// The missile the srvdofunc creates: skills.txt `srvmissilea` moved by the monster chain id (SOURCE
    /// `SKILLS_SrvDo085_UnholyBolt_ShamanFire`, `DATATBLS_GetMonsterChainInfo`); empty = none.
    pub missile: String,
    /// monstats `Sk<n>lvl`.
    pub level: i32,
    /// monstats `Sk<n>mode` as written (a monseq sequence name or a mode token).
    pub mode_cell: String,
    /// The mode the cast plays; None = withheld (`note` says why).
    pub mode: Option<UnitMode>,
    /// The cast's action (event) frame and the frame count of the played mode (SOURCE monseq / AnimData).
    pub action: Option<(u32, u32)>,
    /// Every event frame of the monseq sequence in play order (SOURCE monseq `event`); more than
    /// one = the srvdofunc runs once per event frame with its sequence frame (Andariel's spray: frames 4..12).
    pub events: Vec<u32>,
    pub note: String,
}

/// The monstats skill a unit is casting (set by [`UnitRegistry::start_skill`], cleared by the
/// next mode change).
#[derive(Clone, Debug, PartialEq)]
pub struct Cast {
    /// Index into the kind's `skills`.
    pub skill: usize,
    /// The skill level of the cast (SOURCE Monster.cpp: monstats `Sk<n>lvl` + difficultylevels `MonsterSkillBonus`,
    /// given by the AI's cast).
    pub level: i32,
    /// The target position at the cast start (the character's ground position, the corpse's for Resurrect).
    pub target: [f32; 3],
    /// resurrect: the target unit of the cast (the corpse for Resurrect; None = the character).
    pub target_unit: Option<UnitId>,
}

/// The 16 monstats2 component slots in table order (classic `nComponentChoiceCounts` index).
pub const COMPONENT_SLOTS: [&str; 16] = ["HD", "TR", "LG", "RA", "LA", "RH", "LH", "SH", "S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8"];
/// Index of the right-hand slot (`RH`).
pub const COMPONENT_RH: usize = 5;
/// Index of the torso slot (`TR`).
pub const COMPONENT_TR: usize = 1;

/// The part variant every body part of the kind draws. SOURCE when monstats2 `TRv` lists one variant
/// (Blood Raven `hvy`, her entity has only a `torso` / `hvy` part); HOST POLICY `lit` when the list is empty or
/// contains `lit` (the earlier rule of every kind); otherwise the first listed variant (HOST POLICY). The per-unit
/// roll of the body slots is not applied to the parts: UNRESOLVED.
pub fn body_variant(kind: &UnitKind) -> String {
    match kind.components.get(COMPONENT_TR).map(|v| v.as_slice()).unwrap_or(&[]) {
        [] => "lit".to_string(),
        list if list.iter().any(|v| v == "lit") => "lit".to_string(),
        list => list[0].clone(),
    }
}

/// SOURCE (classic reference, D2MOO 2eef3a65 `DATATBLS_MonStats2CompositLinker`): a `..v` cell is
/// split at commas; the list stops at an empty token, at a token longer than 4 characters, or after
/// 12 tokens. The count of the list is the slot's choice count.
/// The installed D2R `monstats2.txt` stores a list cell CSV-quoted (`"hal,pax,btx"`, weapon_c).
/// One pair of enclosing double quotes is removed first
/// (HOST parsing of the installed text form; the classic reference reads the compiled bin).
pub fn component_choices(cell: &str) -> Vec<String> {
    let mut out = Vec::new();
    let cell = cell.trim();
    let cell = cell.strip_prefix('"').and_then(|c| c.strip_suffix('"')).unwrap_or(cell);
    for t in cell.split(',') {
        let t = t.trim();
        if t.is_empty() || t.len() > 4 || out.len() >= 12 {
            break;
        }
        out.push(t.to_string());
    }
    out
}

/// The classic unit seed (D2MOO `D2SeedStrc`, lo/hi halves of one 64-bit value).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct D2Seed {
    pub lo: u32,
    pub hi: u32,
}

impl D2Seed {
    /// HOST POLICY: the original unit seed is one roll of the game seed (`SUNIT_InitSeed`,
    /// `SEED_InitLowSeed(dwInitSeed)`); the host has no game seed stream and the body of
    /// `SEED_InitLowSeed` was not found, so both halves come from splitmix64(map seed, unit id).
    pub fn for_unit(map_seed: u64, unit: UnitId) -> Self {
        let mut z = map_seed ^ unit.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x1160_5EED;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        Self { lo: z as u32, hi: (z >> 32) as u32 }
    }
    /// SOURCE (D2MOO `D2Seed.h` `SEED_RollRandomNumber`): `hi + 0x6AC690C5 * lo` as 64 bits; the
    /// result becomes the new (lo, hi).
    pub fn roll(&mut self) -> u64 {
        let v = (self.hi as u64).wrapping_add(0x6AC6_90C5u64.wrapping_mul(self.lo as u64));
        self.lo = v as u32;
        self.hi = (v >> 32) as u32;
        v
    }
    /// SOURCE (`SEED_RollLimitedRandomNumber`): 0 without a roll for `max <= 0`; else `(u32)roll % max`,
    /// or `roll & (max - 1)` for a power of two (so a count of 1 consumes a roll and returns 0).
    /// HYPOTHESIS: `ITEMS_RollLimitedRandomNumber`, which MONSTER_SetComponents calls, behaves the
    /// same (its body was not found in the pinned source).
    pub fn roll_limited(&mut self, max: i32) -> u32 {
        if max <= 0 {
            return 0;
        }
        let m = max as u32;
        if (m - 1) & m != 0 {
            (self.roll() as u32) % m
        } else {
            (self.roll() as u32) & (m - 1)
        }
    }
}

/// SOURCE (classic reference, D2MOO 2eef3a65 `MONSTER_SetComponents`, the branch without regional
/// component variants): components 0..12 in slot order, each rolled from the unit's own seed over
/// that slot's choice count. Hell Bovine takes this branch outside a level whose monster palette
/// lists it: `MONSTERREGION_GetMonsterComponentData` registers a new class only when monstats2
/// `TotalPieces` > 2 (Hell Bovine: 2), so no variants exist. Slots 12..16 stay 0.
pub fn roll_components(seed: &mut D2Seed, choices: &[Vec<String>]) -> [u8; 16] {
    let mut c = [0u8; 16];
    for (i, slot) in c.iter_mut().enumerate().take(12) {
        let n = choices.get(i).map_or(0, |v| v.len()) as i32;
        *slot = seed.roll_limited(n) as u8;
    }
    c
}

/// kinds SOURCE (classic reference D2MOO 2eef3a65, D2Common AnimTbls.cpp `DATATBLS_GetAnimDataRecordFromPath`
/// and D2Composit.cpp): the AnimData key of a monster mode is monstats `Code` + the mode token + monstats2 `BaseW`,
/// upper case (`EC` `A1` `hth` = `ECA1HTH`). Only the attack modes are looked up here (death and dead use `HTH`
/// without the composite-death flag, not needed).
pub fn animdata_key(code: &str, mode: UnitMode, base_w: &str) -> String {
    format!("{code}{}{base_w}", mode.token()).to_ascii_uppercase()
}

/// One record of `data/global/animdata.d2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimDataRecord {
    /// `dwFrames` (logical frames of the mode).
    pub frames: u32,
    /// `dwAnimSpeed`.
    pub speed: i32,
    /// SOURCE `DATATBLS_GetAnimDataInfo`: the first frame below `frames` with a nonzero flag (or at index 144);
    /// 0 when none is flagged.
    pub first_tagged: u32,
}

/// kinds SOURCE (D2MOO AnimTbls.cpp, `D2AnimDataRecordStrc`): 256 hash buckets, each an i32 record count
/// followed by that many 160-byte records (name[8], u32 frames, i32 speed, u8 flags[144]); the bucket of a name
/// is the u8 byte sum of the upper-case name (`SimpleStringHash`). A record in the wrong bucket is an error
/// (a different format).
pub fn animdata_records(bytes: &[u8]) -> std::result::Result<std::collections::HashMap<String, AnimDataRecord>, String> {
    let mut out = std::collections::HashMap::new();
    let mut at = 0usize;
    let u32_at = |o: usize| -> std::result::Result<u32, String> { bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| format!("animdata truncated at {o}")) };
    for bucket in 0..256usize {
        let n = u32_at(at)? as i32;
        at += 4;
        if !(0..=65536).contains(&n) {
            return Err(format!("animdata bucket {bucket}: count {n}"));
        }
        for _ in 0..n {
            let rec = bytes.get(at..at + 160).ok_or_else(|| format!("animdata truncated in bucket {bucket}"))?;
            let name: String = rec[..8].iter().take_while(|b| **b != 0).map(|b| *b as char).collect();
            let hash = name.bytes().fold(0u8, |h, b| h.wrapping_add(b));
            if hash as usize != bucket {
                return Err(format!("animdata record {name:?} in bucket {bucket}, hash {hash}"));
            }
            let frames = u32::from_le_bytes([rec[8], rec[9], rec[10], rec[11]]);
            let speed = i32::from_le_bytes([rec[12], rec[13], rec[14], rec[15]]);
            let flags = &rec[16..160];
            let first_tagged = (0..frames).find(|i| *i as usize >= flags.len() || flags[*i as usize] != 0).unwrap_or(0);
            out.insert(name, AnimDataRecord { frames, speed, first_tagged });
            at += 160;
        }
    }
    if at != bytes.len() {
        return Err(format!("animdata: {} trailing bytes", bytes.len() - at));
    }
    Ok(out)
}

/// kinds: the attack hit frames of a kind from AnimData ([`UnitKind::hit_frames`] rows `(clip, first
/// tagged frame, frames)`); a mode without a record keeps no hit frame (notes say which).
pub fn hit_frames_from_animdata(kind: &UnitKind, records: &std::collections::HashMap<String, AnimDataRecord>) -> (Vec<(String, u32, u32)>, Vec<String>) {
    let (mut rows, mut notes) = (vec![], vec![]);
    for mode in [UnitMode::Attack1, UnitMode::Attack2] {
        let key = animdata_key(&kind.code, mode, &kind.base_w);
        match records.get(&key) {
            Some(r) if r.frames > 0 => rows.push((mode.clip().to_string(), r.first_tagged, r.frames)),
            _ => notes.push(format!("{}: no AnimData record {key}: no hit frame for {} (UNRESOLVED)", kind.monstats, mode.clip())),
        }
    }
    // The SC record (frames of a cast sequence, `kind_skills`) when the kind has one; no note
    // without it (most kinds have no SC).
    if let Some(r) = records.get(&animdata_key(&kind.code, UnitMode::Cast, &kind.base_w)).filter(|r| r.frames > 0) {
        rows.push((UnitMode::Cast.clip().to_string(), r.first_tagged, r.frames));
    }
    (rows, notes)
}

/// kinds SOURCE (classic reference D2MOO 2eef3a65, D2Game MonsterRegion.cpp 955-1015, a level's monster
/// region): `min(NumMon, 13, list length)` picks from the levels.txt `mon1..mon25` list (Normal), each an
/// `ITEMS_RollLimitedRandomNumber` index into the remaining list and removed from it; for the first pick with
/// `rangedspawn` up to 20 re-rolls until a `rangedtype` monster comes up; a pick without monstats `isSpawn` is
/// dropped (it still used its slot). The order of the result is the region's order (the rarity walk order).
pub fn region_pick(seed: &mut D2Seed, list: &[String], num_mon: i32, ranged_spawn: bool, ranged: &dyn Fn(&str) -> bool, is_spawn: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut ids: Vec<String> = list.to_vec();
    let n = num_mon.clamp(0, 13).min(ids.len() as i32);
    let mut out = vec![];
    for i in 0..n {
        if ids.is_empty() {
            break;
        }
        let mut idx = seed.roll_limited(ids.len() as i32) as usize;
        if i == 0 && ranged_spawn {
            for _ in 0..20 {
                if ranged(&ids[idx]) {
                    break;
                }
                idx = seed.roll_limited(ids.len() as i32) as usize;
            }
        }
        let id = ids.remove(idx);
        if is_spawn(&id) {
            out.push(id);
        }
    }
    out
}

/// kinds SOURCE (D2MOO MonsterChoose.cpp 182-194, `MONSTERCHOOSE_GetPresetMonsterId`): roll
/// `ITEMS_RollLimitedRandomNumber(total rarity) + 1`, then walk the region list subtracting each rarity until the
/// roll is <= 0. None when the list is empty or every rarity is 0 (the source walks past the list).
pub fn rarity_pick<T: Copy>(seed: &mut D2Seed, entries: &[(T, i32)]) -> Option<T> {
    if entries.is_empty() {
        return None;
    }
    let total: i32 = entries.iter().map(|e| e.1).sum();
    let mut roll = seed.roll_limited(total) as i32 + 1;
    for (t, r) in entries {
        roll -= r;
        if roll <= 0 {
            return Some(*t);
        }
    }
    None
}

/// kinds SOURCE (D2MOO MonsterRegion.cpp 709-717 and 823-856, `MONSTERREGION_SpawnMonsterGroup`): the group
/// members beside the first unit = `(MinGrp - 1) + ITEMS_RollLimitedRandomNumber(MaxGrp - MinGrp + 1)` on the
/// first unit's seed; base `fallen1` (and `scarab1`) use group size 1 (their packs are the party). None = the
/// source spawns no group at all (MinGrp or MaxGrp 0, or MaxGrp < MinGrp).
pub fn group_extra(seed: &mut D2Seed, kind: &UnitKind) -> Option<u32> {
    let [min, max] = if kind.base_id.eq_ignore_ascii_case("fallen1") || kind.base_id.eq_ignore_ascii_case("scarab1") { [1, 1] } else { kind.group };
    if min == 0 || max == 0 || max < min {
        return None;
    }
    Some((min - 1) + seed.roll_limited((max - min + 1) as i32))
}

/// kinds SOURCE (D2MOO MonsterSpawn.cpp 1106-1170, `MONSTERSPAWN_SpawnMinionParty`, called at the end of a
/// normal spawn unless the spawn is itself a minion, flag 0x40, MonsterSpawn.cpp 776-778): `PartyMin
/// + ITEMS_RollLimitedRandomNumber(PartyMax - PartyMin + 1)` minions (no roll when PartyMin >= PartyMax) on the unit's
/// seed, cycling `minion1` / `minion2` (only `minion1` when `minion2` is empty). Empty when the kind has no `minion1`.
pub fn party(seed: &mut D2Seed, kind: &UnitKind) -> Vec<String> {
    if kind.minions.is_empty() {
        return vec![];
    }
    let mut n = kind.party[0];
    if n < kind.party[1] {
        n += seed.roll_limited((kind.party[1] - n + 1) as i32);
    }
    let cycle = kind.minions.len().min(2);
    (0..n as usize).map(|i| kind.minions[i % cycle].clone()).collect()
}

/// SOURCE (classic reference D2MOO 2eef3a65 `DATATBLS_ApplyRatio`, D2Common MonsterTbls.cpp 943-969; the
/// same body as `MONSTERUNIQUE_CalculatePercentage`): `value * mult / div` in the original's integer
/// branches (u32 products, signed division, i64 only for large operands); 0 for `div` 0.
pub fn apply_ratio(value: i32, mult: i32, div: i32) -> i32 {
    if div == 0 {
        return 0;
    }
    if value <= 0x10_0000 {
        if mult <= 0x1_0000 {
            return ((mult as u32).wrapping_mul(value as u32) as i32).wrapping_div(div);
        }
        if div <= (mult >> 4) {
            return (value as u32).wrapping_mul(mult.wrapping_div(div) as u32) as i32;
        }
    } else if div <= (value >> 4) {
        return (mult as u32).wrapping_mul(value.wrapping_div(div) as u32) as i32;
    }
    (mult as i64 * value as i64 / div as i64) as i32
}

/// SOURCE (classic reference D2MOO 2eef3a65 `MONSTER_InitializeStatsAndSkills`, D2Game Monster.cpp 177 and
/// 229-233): right after `MONSTER_SetComponents` ([`roll_components`]) on the same unit seed,
/// base hp = MinHP + `ITEMS_RollLimitedRandomNumber(seed, MaxHP - MinHP + 1)`; then
/// + `MONSTERUNIQUE_CalculatePercentage(base, player-count hp bonus, 100)`, capped at 2^23 - 1.
/// `hp_bonus_pct` = `MONSTER_GetHpBonus(player count)` ([`player_count_hp_bonus`]; 0 for one player).
/// The original stores `hp << 8` (8 fractional bits); the host keeps whole
/// points (HOST POLICY: the damage callers pass whole points).
pub fn roll_hp(seed: &mut D2Seed, range: [i32; 2], hp_bonus_pct: i32) -> i32 {
    let base = range[0] + seed.roll_limited(range[1] - range[0] + 1) as i32;
    (base + apply_ratio(base, hp_bonus_pct, 100)).min((1 << 23) - 1)
}

/// Monstats resist columns of Normal in the classic damage stat table order (`sgDamageStatTable` in
/// D2MOO 2eef3a65 D2Game SUnitDmg.cpp: DAMAGERESIST, MAGICRESIST, FIRERESIST, LIGHTRESIST, COLDRESIST, POISONRESIST).
pub const RESIST_COLUMNS: [&str; 6] = ["ResDm", "ResMa", "ResFi", "ResLi", "ResCo", "ResPo"];

/// The [`RESIST_COLUMNS`] index of an `EType` code. SOURCE (`MISSILE_CalculateDamageData`, D2Common
/// Units/Missile.cpp 755-790): fire, ltng, mag and cold / frze (`ELEMTYPE_FREEZE` routes to cold) are hit-point
/// damage. poison: `pois` (index 5, `ResPo`) is the per-frame poison rate (`dwPoisDamage`), dealt once by the
/// hit itself and then by the poison state ([`UnitRegistry::poison`]). None for the rest: life / mana / stamina
/// drain are no hp damage.
pub fn elem_index(etype: &str) -> Option<usize> {
    match etype.trim() {
        "mag" => Some(1),
        "fire" => Some(2),
        "ltng" => Some(3),
        "cold" | "frze" => Some(4),
        "pois" => Some(5),
        _ => None,
    }
}

/// poison SOURCE (classic reference D2MOO 2eef3a65 `SKILLS_GetElementalLength`, D2Common D2Skills.cpp, and
/// `MISSILE_GetElementalLength`, D2Common Units/Missile.cpp 1279-1309): the elemental length (25 Hz frames) at
/// `level`: `ELen` plus `ELevLen1` per level for levels 2-8, `ELevLen2` for 9-16 and `ELevLen3` from 17. HOST POLICY:
/// the skills.txt synergy term (`ELenSymPerCalc`) is 0 (no other skill points). 0 below level 1 (the missile
/// function returns `ELen` there; no viewer missile has level 0).
pub fn elem_length(level: i32, e_len: i32, lev: [i32; 3]) -> i32 {
    if level <= 0 {
        0
    } else if level > 16 {
        7 * lev[0] + 8 * lev[1] + (level - 16) * lev[2] + e_len
    } else if level > 8 {
        7 * lev[0] + (level - 8) * lev[1] + e_len
    } else {
        lev[0] * (level - 1) + e_len
    }
}

/// SOURCE (classic reference D2MOO 2eef3a65 `SKILLS_CalculateDamageBonusByLevel`, D2Common D2Skills.cpp 2561-2590):
/// the per-level steps of the five `*Lev` columns: levels 2-8 step `lev[0]`, 9-16 `lev[1]`, 17-22 `lev[2]`,
/// 23-28 `lev[3]`, from 29 `lev[4]`; 0 at level 1 and below.
pub fn level_bonus(level: i32, lev: [i32; 5]) -> i32 {
    if level <= 1 {
        0
    } else if level > 28 {
        7 * lev[0] + lev[4] * (level - 28) + 6 * (lev[2] + lev[3]) + 8 * lev[1]
    } else if level > 22 {
        7 * lev[0] + lev[3] * (level - 22) + 6 * lev[2] + 8 * lev[1]
    } else if level > 16 {
        7 * lev[0] + lev[2] * (level - 16) + 8 * lev[1]
    } else if level > 8 {
        7 * lev[0] + lev[1] * (level - 8)
    } else {
        lev[0] * (level - 1)
    }
}

/// The skills.txt damage columns of one row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkillDamageRow {
    pub sorceress: bool,
    /// Installed maximum learned rank for a recognized Sorceress mastery row.
    pub mastery_max: u8,
    pub src_damage: i32,
    pub skill: String,
    pub etype: String,
    pub e_min: i32,
    pub e_min_lev: [i32; 5],
    pub e_max: i32,
    pub e_max_lev: [i32; 5],
    /// `HitShift` (`nToHitShift` in the classic struct): the range is in 1/256 hp after the shift (8 = whole points).
    pub hit_shift: i32,
    /// `calc1`, `calc2` (Static Field: percent of current life, minimum damage).
    pub calc: [String; 2],
    /// `Param1` .. `Param8`.
    pub params: [i32; 8],
    /// `ELen`, `ELevLen1..3` (the poison length, [`elem_length`]).
    pub e_len: i32,
    pub e_lev_len: [i32; 3],
    /// CL1.skill-52: `EDmgSymPerCalc`, the elemental synergy formula text (evaluated only by consumers that
    /// recognize it, e.g. [`enchant::SYNERGY`]).
    pub e_dmg_sym: String,
    /// CL1.skill-52: `ToHit` / `LevToHit` and `ToHitCalc`, the skill's to-hit factor (`toht`, [`enchant::toht`]).
    pub to_hit: [i32; 2],
    pub to_hit_calc: String,
}

impl SkillDamageRow {
    /// SOURCE (`SKILLS_GetMinElemDamage` / `SKILLS_GetMaxElemDamage`, D2Common D2Skills.cpp 2728-2825):
    /// `(EMin + level bonus(EMinLev)) << HitShift`, the same for EMax, in 1/256 hp; [0, 0] below level 1.
    /// Base range before owner mastery. The practice character has zero synergy ranks.
    pub fn elem_range256(&self, level: i32) -> [i32; 2] {
        if level <= 0 {
            return [0, 0];
        }
        let sh = self.hit_shift.clamp(0, 30);
        [(self.e_min + level_bonus(level, self.e_min_lev)) << sh, (self.e_max + level_bonus(level, self.e_max_lev)) << sh]
    }
    /// The `calc1` / `calc2` formula (index 0 / 1) when it is an integer or `parN`; an empty cell is 0 (formula -1
    /// evaluates to 0). None: any other formula (not ported).
    pub fn calc_value(&self, i: usize) -> Option<i32> {
        let c = self.calc.get(i)?.trim();
        if c.is_empty() {
            return Some(0);
        }
        if let Ok(v) = c.parse() {
            return Some(v);
        }
        let n: usize = c.strip_prefix("par")?.parse().ok()?;
        self.params.get(n.checked_sub(1)?).copied()
    }
}

/// Do66 adjusts the already-rolled elemental packet separately for each recipient.
#[cfg(feature = "map-viewer")]
pub(crate) fn aura_proximity_damage(rolled: i32, radius: i32, distance_squared: i32, bonus: f32) -> i32 {
    let close = 5_f32.sqrt();
    let factor = if radius * radius <= 5 {
        0.
    } else if distance_squared <= 5 {
        1.
    } else {
        1. - ((distance_squared as f32).sqrt() - close) / (radius as f32 - close)
    };
    (rolled as f32 * (1. + factor * bonus)) as i32
}

/// The missiles.txt columns the damage routing reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MissileDamageRow {
    pub apply_mastery: bool,
    pub missile: String,
    /// `Skill`: the skills.txt row whose damage columns the missile carries (empty: none).
    pub skill: String,
    /// `DamageRate` (`STAT_DAMAGE_FRAMERATE`). perframe SOURCE (D2Game MissMode.cpp 4871, SUnitDmg.cpp
    /// 809-822): it becomes the hit's `dwPiercePct` and only scales the defender's damage reduction stats by
    /// /1024; a plain Hell Bovine has none, so it changes nothing here (kept for the report).
    pub damage_rate: i32,
    /// The missile's own elemental columns (`EType`, `EMin`, `MinELev1..5`, `EMax`, `MaxELev1..5`, `HitShift`),
    /// used when `Skill` is empty (perframe: the Meteor fire patch `meteorfire`).
    pub etype: String,
    pub e_min: i32,
    pub e_min_lev: [i32; 5],
    pub e_max: i32,
    pub e_max_lev: [i32; 5],
    pub hit_shift: i32,
    /// Missiles.txt `GetHit` / `SoftHit` (see [`DamageTables::get_hit_flag`]).
    pub get_hit: bool,
    pub soft_hit: bool,
    pub hit_flags: i32,
    pub src_damage: i32,
    pub missile_skill: bool,
    /// The missile's own `ELen`, `ELevLen1..3` (used with its own columns, [`elem_length`]).
    pub e_len: i32,
    pub e_lev_len: [i32; 3],
}

impl MissileDamageRow {
    /// perframe SOURCE (`MISSILE_GetMinElemDamage` / `MISSILE_GetMaxElemDamage`, D2Common
    /// Units/Missile.cpp 1167-1275): `(EMin + level bonus(MinELev)) << HitShift`, the same for EMax, in 1/256 hp,
    /// at the missile's level, before owner mastery. The practice character has zero synergy ranks.
    pub fn elem_range256(&self, level: i32) -> [i32; 2] {
        if level <= 0 {
            return [0, 0];
        }
        let sh = self.hit_shift.clamp(0, 30);
        [(self.e_min + level_bonus(level, self.e_min_lev)) << sh, (self.e_max + level_bonus(level, self.e_max_lev)) << sh]
    }
}

/// How one hit's damage is found ([`DamageTables::rule`]).
#[derive(Clone, Debug, PartialEq)]
pub enum DamageRule {
    /// The elemental range (1/256 hp) of skills.txt row `row` at the skill level, element `elem`
    /// ([`RESIST_COLUMNS`] index), rolled per hit ([`roll_damage256`]).
    Table { row: String, elem: usize, range256: [i32; 2] },
    /// Static Field: `pct` percent of the current life, at least `min256` ([`static_field_damage256`]).
    StaticField { pct: i32, min256: i32, elem: usize },
    /// No ported rule: the AUTHORED 1 damage (reason).
    Unresolved(String),
}

/// Skills whose damage is a per-frame ground patch. SOURCE (D2Game MissMode.cpp 827-860
/// `MISSMODE_SrvDo05_FireWall_ImmolationFire_MeteorFire_MoltenBoulderFirePath`: each server frame the patch runs
/// `MISSMODE_HandleMissileCollision`, and the rows have no `NextHit`, so a unit standing in it is hit every frame):
/// each such hit is one ordinary table roll ([`DamageTables::rule`]), so the skills.txt range with its small
/// `HitShift` (Fire Wall 4, Blaze 4, Inferno 3) is the per-frame amount.
pub const PER_FRAME_FIRE: [&str; 3] = ["Fire Wall", "Blaze", "Inferno"];

/// The installed damage tables at one skill level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DamageTables {
    /// Skill level of every skill (HOST POLICY, `D2R_SKILL_LEVEL`, default 20).
    pub level: i32,
    pub skills: Vec<SkillDamageRow>,
    pub missiles: Vec<MissileDamageRow>,
    /// difficultylevels `StaticFieldMin` of Normal (0 in the installed table; used in an expansion game).
    pub static_field_min: i32,
}

#[derive(Default, Debug, Clone)]
struct HitClassTables {
    skills: std::collections::BTreeMap<String, u8>,
    missiles: std::collections::BTreeMap<String, u8>,
    rotation: u32,
}

impl HitClassTables {
    fn read(bytes: &[u8], key: &str) -> std::collections::BTreeMap<String, u8> {
        let table = d2r_game::skills::Tsv::parse(bytes);
        if !table.has(key) || !table.has("HitClass") {
            return Default::default();
        }
        table.rows.iter().filter_map(|row| {
            let name = table.get(row, key);
            if name.is_empty() { return None; }
            // Weapon-sourced damage requires the attacking weapon's low nibble as well.
            // These table-only paths have no equipment hit class.
            let source = table.get(row, if key == "Missile" { "SrcDamage" } else { "SrcDam" });
            if !matches!(source, "" | "0") { return None; }
            let raw = table.get(row, "HitClass");
            let class = if raw.is_empty() { 0 } else { raw.parse::<u8>().ok()? };
            Some((name.to_ascii_lowercase(), class))
        }).collect()
    }

    fn resolve(&mut self, skill: &str, missile: Option<&str>, channels: [i32; 6]) -> Option<u8> {
        let base = match missile {
            Some(name) => self.missiles.get(&name.to_ascii_lowercase()),
            None => self.skills.get(&skill.to_ascii_lowercase()),
        }.copied()?;
        if base & 0xf0 != 0 { return Some(base); }
        let parts: Vec<_> = [(2, "fire"), (3, "ltng"), (4, "cold"), (5, "pois")]
            .into_iter().filter(|&(i, _)| channels[i] > 0)
            .map(|(i, kind)| crate::map_player_hit::ElemPart {
                etype: kind.into(), dmg256: channels[i], len: 0,
            }).collect();
        Some(crate::map_player_hit::hit_class(base as u32, false, &parts, &mut self.rotation) as u8)
    }
}

impl DamageTables {
    /// Missile.cpp initializes runtime flag 1 from owner weapon damage. MissMode.cpp
    /// transfers it to damage hit flag 32, which admits the damaged-by-missile event.
    fn missile_damage_event(&self, name: &str, source: &str) -> bool {
        let Some(row) = self.missile(name) else { return false };
        if row.hit_flags & 32 != 0 { return true; }
        if row.skill.is_empty() && !row.missile_skill { return row.src_damage != 0; }
        let skill = if row.missile_skill && !source.is_empty() { source } else { &row.skill };
        !matches!(row.src_damage, -1 | 255) && self.skill(skill).is_some_and(|s| s.src_damage != 0)
    }
    pub fn skill(&self, name: &str) -> Option<&SkillDamageRow> {
        self.skills.iter().find(|r| r.skill.eq_ignore_ascii_case(name))
    }
    pub fn missile(&self, name: &str) -> Option<&MissileDamageRow> {
        self.missiles.iter().find(|r| r.missile.eq_ignore_ascii_case(name))
    }
    /// The damage rule of a hit by `skill` through `missile`. SOURCE (`MISSILE_CalculateDamageData`, D2Common
    /// Units/Missile.cpp 501-800): a missile row with a `Skill` carries that skill's skills.txt columns at the
    /// missile's level (= the skill level), so Blizzard shards (`blizzard1`), Frozen Orb bolts (`frozenorbbolt`),
    /// Chain Lightning hops (`chainlightning`), Nova rings, Thunder Storm strikes and the Meteor impact
    /// (`meteorcenter`) deal their skill's damage. The per-frame ground fire ([`PER_FRAME_FIRE`]: `firewall`,
    /// `blaze`, `infernoflame1`) is the same rule per collision frame. A missile row without a `Skill` but with its
    /// own elemental columns (the Meteor fire patch `meteorfire`) rolls those columns (SOURCE, same function, the
    /// `nSkill <= 0` branch; `MISSILE_GetMinElemDamage`). Static Field (no missile) is the percent rule. HOST
    /// POLICY: a missile row without a `Skill` and without own elemental columns (or no missile) takes the
    /// caller's skill row. UNRESOLVED (1 damage): unknown rows, element types that are not hit-point damage, other
    /// calc formulas.
    pub fn rule(&self, skill: &str, missile: Option<&str>) -> DamageRule {
        self.rule_with_masteries(skill, missile, SorceressMasteries::NONE)
    }

    fn rule_with_masteries(&self, skill: &str, missile: Option<&str>, masteries: SorceressMasteries) -> DamageRule {
        let m = missile.and_then(|m| self.missile(m));
        if let Some(m) = m.filter(|m| m.skill.is_empty() && m.e_max > 0) {
            let Some(elem) = elem_index(&m.etype) else {
                return DamageRule::Unresolved(format!("{}: missile EType {:?} is not hit-point damage here", m.missile, m.etype));
            };
            let range = m.elem_range256(self.level);
            let range256 = if m.apply_mastery { masteries.damage_range(elem, range) } else { range };
            return DamageRule::Table { row: m.missile.clone(), elem, range256 };
        }
        let name = match m {
            Some(m) if !m.skill.is_empty() => m.skill.as_str(),
            _ => skill,
        };
        let Some(r) = self.skill(name) else { return DamageRule::Unresolved(format!("skills.txt row {name:?} not found")) };
        let Some(elem) = elem_index(&r.etype) else { return DamageRule::Unresolved(format!("{name}: EType {:?} is not hit-point damage here", r.etype)) };
        if name.eq_ignore_ascii_case("Static Field") {
            return match (r.calc_value(0), r.calc_value(1)) {
                (Some(pct), Some(min256)) => DamageRule::StaticField { pct, min256, elem },
                _ => DamageRule::Unresolved(format!("Static Field calc {:?} not ported", r.calc)),
            };
        }
        let range256 = masteries.damage_range(elem, r.elem_range256(self.level));
        if range256[1] <= 0 {
            return DamageRule::Unresolved(format!("{name}: no elemental damage columns"));
        }
        DamageRule::Table { row: r.skill.clone(), elem, range256 }
    }
    /// The poison length (25 Hz frames) of a hit by `skill` through `missile` when the row that
    /// [`Self::rule`] routes to has `EType` `pois`; None for any other element (the hit is then no poison hit).
    /// SOURCE (`MISSILE_CalculateDamageData`, D2Common Units/Missile.cpp 521-600 and 782-785: the length comes from
    /// the same row as the damage, `SKILLS_GetElementalLength` for a skill row, `MISSILE_GetElementalLength` for the
    /// missile's own columns), [`elem_length`] at the skill level.
    pub fn poison_len(&self, skill: &str, missile: Option<&str>) -> Option<i32> {
        let m = missile.and_then(|m| self.missile(m));
        if let Some(m) = m.filter(|m| m.skill.is_empty() && m.e_max > 0) {
            return (m.etype.trim() == "pois").then(|| elem_length(self.level, m.e_len, m.e_lev_len));
        }
        let name = match m {
            Some(m) if !m.skill.is_empty() => m.skill.as_str(),
            _ => skill,
        };
        let r = self.skill(name)?;
        (r.etype.trim() == "pois").then(|| elem_length(self.level, r.e_len, r.e_lev_len))
    }
    /// Whether a hit by `skill` through `missile` asks for the get-hit mode at all
    /// (`DAMAGERESULTFLAG_GETHIT`). SOURCE (classic reference D2MOO 2eef3a65, D2Game MissMode.cpp 4787-4830
    /// `MISSMODE_SetDamageFlags`): a missile hit sets GETHIT only when its missiles.txt row has `GetHit`; a row
    /// with `SoftHit` (or neither) gets no get-hit mode. The ground fire rows `firewall`, `blaze` and `meteorfire`
    /// have neither (their `SrvDmg03` only adds `SOFTHIT`, MissMode.cpp 4494-4505); `infernoflame1` has `GetHit`.
    /// Static Field sets `SUCCESSFULHIT | SOFTHIT` only (SkillSor.cpp 499-503): no get-hit. HOST POLICY: a hit
    /// without a missile row (other than Static Field) keeps the get-hit flag (the behaviour before gethit).
    pub fn get_hit_flag(&self, skill: &str, missile: Option<&str>) -> bool {
        match missile.and_then(|m| self.missile(m)) {
            Some(m) => m.get_hit,
            None => !skill.eq_ignore_ascii_case("Static Field"),
        }
    }
}

/// gethit SOURCE (classic reference D2MOO 2eef3a65, D2Game SUnitDmg.cpp 2184-2252
/// `SUNITDMG_ShouldSkipHitRecovery`; the monster branch of `SUNITDMG_ExecuteMissileDamage` 2142-2156 enters
/// the get-hit mode when GETHIT is set and this returns false): with `dmg256` the hit's total damage and
/// `max256` the unit's max life (both 1/256 hp), the get-hit is skipped when the damage is under 1 hp, under
/// max / 16, under max / 8 on a coin flip (`roll & 1 == 0`), under max / 4 on a one-in-four roll (`roll & 3
/// == 0`), or when the kind has no get-hit mode (monstats2 `mGH`). Divisor 16 is the `default` hit class: the
/// weapon hit classes (8 / 32 / 64) need a weapon swing, spells never reach them. HOST POLICY: no freeze
/// state (a frozen unit always skips; freeze handles it in [`UnitRegistry::damage`]); the poison-only test
/// (a hit whose whole damage is poison never plays get-hit, SUnitDmg.cpp 2191-2194) is also there;
/// the rolls use the registry's damage seed (the original rolls on the defender's seed).
pub fn skip_hit_recovery(seed: &mut D2Seed, dmg256: i32, max256: i32, get_hit_mode: bool) -> bool {
    const DIVISOR: i32 = 16;
    if dmg256 < 256 || dmg256 < max256 / DIVISOR {
        return true;
    }
    if dmg256 < max256 / (DIVISOR / 2) && seed.roll() & 1 == 0 {
        return true;
    }
    if dmg256 < max256 / (DIVISOR / 4) && seed.roll() & 3 == 0 {
        return true;
    }
    !get_hit_mode
}

/// regen SOURCE (classic reference D2MOO 2eef3a65: D2Game Monster.cpp 236 in
/// `MONSTER_InitializeStatsAndSkills`, `STAT_HPREGEN = (max life << 8) x DamageRegen >> 12`; MonsterMode.cpp
/// 590-688 `D2GAME_MONSTER_ApplyStatRegen`, run every server frame, adds it to the life and stops at
/// max life; SUnitDmg.cpp 1397-1401 restarts it on the frame after any damage): life regained per 25 Hz frame
/// in 1/256 hp. Hell Bovine (DamageRegen 2) with 200 max life: 25 / 256 per frame, 2.4 hp per second.
pub fn regen_per_frame256(hp_max: i32, damage_regen: i32) -> i32 {
    (((hp_max as i64) << 8) * damage_regen as i64 >> 12) as i32
}

/// SOURCE (classic reference D2MOO 2eef3a65 `MISSMODE_RollDamageValue`, D2Game MissMode.cpp 287-322, the missile
/// hit roll of `MISSMODE_FillDamageParams` 193-215, from the prepared endpoints): 0 unless both ends are > 0; ends swapped when
/// min > max; then `min + ITEMS_RollLimitedRandomNumber(max - min)` (1/256 hp).
pub fn roll_damage256(seed: &mut D2Seed, range256: [i32; 2]) -> i32 {
    let (mut a, mut b) = (range256[0], range256[1]);
    if a <= 0 || b <= 0 {
        return 0;
    }
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    a + seed.roll_limited(b - a) as i32
}

/// SOURCE (classic reference D2MOO 2eef3a65 `SUNITDMG_ApplyResistancesAndAbsorb`, D2Game SUnitDmg.cpp 949-1072,
/// for a monster defender): no pierce, no difficulty penalty and no 75 % cap for monsters; resist below 0 floors
/// at -100, above 100 counts as 100; damage x (100 - resist) / 100 (`MONSTERUNIQUE_CalculatePercentage`).
/// HOST POLICY: no damage reduction or absorb stats (a plain Hell Bovine has none).
pub fn apply_resist(dmg256: i32, resist: i32) -> i32 {
    if dmg256 <= 0 {
        return 0;
    }
    let res = resist.max(-100).min(100);
    if res != 0 {
        apply_ratio(dmg256, 100 - res, 100)
    } else {
        dmg256
    }
}

/// SOURCE (classic reference D2MOO 2eef3a65 `SKILLS_SrvDo020_StaticField` + `SKILLS_AuraCallback_StaticField`,
/// D2Game SkillSor.cpp 418-500): skipped (None) below 1 hp, or (expansion, `StaticFieldMin` > 0) at or under
/// `StaticFieldMin` % of the maximum life; else `pct` % of the current whole hp, at most hp - 1, `<< 8`, at least
/// `min256`; a negative resist is pre-compensated (`damage x 100 / (100 - resist)`, the ratio helper with the damage
/// as value and 100 as multiplier, in the original argument order). Swapping the arguments changes the result
/// by up to 99/256 hp for damage of 256..4096 hp. The result then goes through the resist step
/// ([`apply_resist`]) like any hit.
pub fn static_field_damage256(hp256: i32, hp_max256: i32, pct: i32, min256: i32, static_field_min: i32, resist: i32) -> Option<i32> {
    let hp = hp256 >> 8;
    if hp < 1 {
        return None;
    }
    if static_field_min != 0 && hp <= apply_ratio(hp_max256 >> 8, static_field_min, 100) {
        return None;
    }
    let mut d = apply_ratio(hp, pct, 100).min(hp - 1) << 8;
    if d < min256 {
        d = min256;
    }
    if resist < 0 {
        d = apply_ratio(d, 100, 100 - resist);
    }
    Some(d)
}

/// SOURCE (classic reference D2MOO 2eef3a65 `MONSTER_GetHpBonus`, D2Game Monster.cpp 431-444): the hp
/// percentage of an evil monster by player count (table 0, 0, 50, 100 .. 350; from 9 players 10 x (5n - 10)).
pub fn player_count_hp_bonus(players: i32) -> i32 {
    const T: [i32; 9] = [0, 0, 50, 100, 150, 200, 250, 300, 350];
    if players >= 9 {
        return 10 * (5 * players - 10);
    }
    T[players.max(0) as usize]
}

/// players SOURCE (classic reference D2MOO 2eef3a65 `MONSTER_GetExperienceBonus`, D2Game Monster.cpp 448-461): the
/// experience percentage of an evil monster by player count (0, 0, 50, 100 .. 350; from 9 players 2 x (5n + 130)).
pub fn player_count_exp_bonus(players: i32) -> i32 {
    const T: [i32; 9] = [0, 0, 50, 100, 150, 200, 250, 300, 350];
    if players >= 9 {
        return 2 * (5 * players + 130);
    }
    T[players.max(0) as usize]
}

/// players: the offline player count input (the game option "Offline Difficulty Scaling", `/players N`).
pub const PLAYERS_ENV: &str = "D2R_PLAYERS";
/// players: the option default 1. STATIC (the registration getter sets 1, wiki Offline difficulty scaling) and
/// OFFICIAL (Blizzard's patch 2.3 announcement: default 1, range 1..8).
pub const PLAYERS_DEFAULT: i32 = 1;

/// OP8 (monster + ui): the Options row "Offline Difficulty Scaling" (`gameplay::players()`) -> the live count,
/// one step per play frame. Published 0 = nothing published yet (ui fe441c751): ignored. The first published
/// value is only recorded: the sim's start count already came from `D2R_PLAYERS`, which ui's `early_store`
/// exported from the same store, and a headless, scripted or `D2R_UI=0` run publishes nothing and keeps its own
/// `D2R_PLAYERS` (ui's `sync_int` first-frame rule, HOST POLICY). A later change calls `set` (the live setter);
/// a refused call keeps the old value seen, so it is retried next frame. Returns the count applied.
pub fn option_players_step(seen: &std::sync::atomic::AtomicU8, published: u8, set: impl FnOnce(i32) -> bool) -> Option<i32> {
    use std::sync::atomic::Ordering::Relaxed;
    let last = seen.load(Relaxed);
    if published == 0 {
        return None; // ui (fe441c751): 0 = nothing published yet
    }
    if last == 0 {
        seen.store(published, Relaxed);
        return None;
    }
    if published == last || !set(published as i32) {
        return None;
    }
    seen.store(published, Relaxed);
    Some(published as i32)
}

/// players: the player count from [`PLAYERS_ENV`]. SOURCE `/players N` rule: the integer clamped to 1..8.
/// Unset, empty or not an integer: [`PLAYERS_DEFAULT`] (HOST POLICY, as a profile without the setting).
pub fn players_from_env() -> i32 {
    std::env::var(PLAYERS_ENV).ok().and_then(|v| parse_players(&v)).unwrap_or(PLAYERS_DEFAULT)
}

/// players: one player count value, clamped to 1..8 (SOURCE `/players`); None when it is not an integer.
pub fn parse_players(v: &str) -> Option<i32> {
    v.trim().parse::<i64>().ok().map(|n| n.clamp(1, 8) as i32)
}

/// players SOURCE (D2MOO `MONSTER_GetPlayerCountBonus` + `PLAYER_GetPlayerCount`): the count a spawning unit of
/// `align` takes from the game's offline player count `players` (one living player: max(players, 1)); a kind that
/// is not evil counts 1. Returns (count, HP %, experience %).
pub fn player_count_bonus(players: i32, align: i32) -> (i32, i32, i32) {
    if align != 0 {
        return (1, 0, 0);
    }
    let n = players.max(1);
    (n, player_count_hp_bonus(n), player_count_exp_bonus(n))
}

/// players SOURCE (D2MOO `MONSTERMODE_UpdateModeAttackStats`, D2Game MonsterMode.cpp 162-245): the attack-mode
/// multiplier of an evil unit with stat 100 = `players` on `difficulty` (0 Normal, 1 Nightmare, 2 Hell): 0 on
/// Normal and below 2 players, else 0, 0, 8, 16 .. 56 (from 9 players 8n - 16).
pub fn attack_mode_multiplier(players: i32, difficulty: usize, evil: bool) -> i32 {
    const T: [i32; 9] = [0, 0, 8, 16, 24, 32, 40, 48, 56];
    let n = players.max(1);
    if !evil || difficulty == 0 || n < 2 {
        return 0;
    }
    if n >= 9 {
        return 8 * n - 16;
    }
    T[n as usize]
}

/// players SOURCE (the expansion branch of `MONSTERMODE_UpdateModeAttackStats`): a mode's min damage, max damage
/// or to-hit with the multiplier, v + multiplier x v / 128 (8 = 6.25 % per extra player). The elemental min / max /
/// length get the same in the source. The classic (non-expansion) branch is not ported: D2R is an expansion game.
pub fn attack_mode_bonus(v: i32, multiplier: i32) -> i32 {
    v + multiplier * v / 128
}

impl UnitKind {
    pub fn bind_block_recovery(&mut self, records: &std::collections::HashMap<String, AnimDataRecord>) {
        let key = animdata_key(&self.code, UnitMode::Block, &self.base_w);
        // UNITS_UpdateBlockAnimRateAndVelocity: for a plain monster the effective Q8 speed is 50%.
        // SUNIT_ScheduleAnimationEvents ends the mode at the first tick reaching the frame count.
        self.block_recovery_ticks = records.get(&key).filter(|r| self.block_mode && r.frames > 0 && r.speed > 0)
            .map_or(0, |r| {
                let speed = (r.speed / 2).clamp(1, 32767) as u32;
                r.frames.saturating_mul(256).div_ceil(speed).max(2)
            });
    }

    /// Hell Bovine (monstats `hellbovine`, ID 391) from the source facts in
    /// wiki/Monsters/Hell Bovine animation and sound180.md and the monstats/monstats2 rows
    /// (SizeX 2, SizeY 2, MeleeRng 2, Velocity 5, Run 5). The viewer replaces these with the
    /// installed table rows and the loaded clips when they are readable.
    pub fn hell_bovine() -> Self {
        let size = [2, 2];
        Self {
            monstats: "hellbovine".into(),
            hd_dir: "hellbovine".into(),
            size,
            radius_hd: Self::radius_from_size(size),
            melee_rng: 2,
            velocity: 5.0,
            run: 5.0,
            clip_seconds: vec![
                ("attack1".into(), 1.1666667),
                ("attack2".into(), 1.0666667),
                ("gethit".into(), 0.4666667),
                ("death".into(), 1.1666667),
                ("dead".into(), 0.033333335),
                ("knockback".into(), 0.26666668),
                ("walk".into(), 0.8000001),
                ("neutral".into(), 1.4666667),
            ],
            hit_frames: vec![("attack1".into(), 9, 19), ("attack2".into(), 8, 19)],
            // monstats2 hellbovine: TRv lit, RHv hal,pax,btx (the installed row replaces this).
            components: COMPONENT_SLOTS.iter().map(|s| match *s { "TR" => vec!["lit".to_string()], "RH" => ["hal", "pax", "btx"].map(String::from).to_vec(), _ => vec![] }).collect(),
            hp_range: [MONSTER_HP; 2],
            corpse: Default::default(),
            hp_note: "AUTHORED one hit: installed monstats / monlvl not read".into(),
            align: 0,
            exp_base: 0,
            // monstats hellbovine Normal: ResDm .. ResPo all empty (the installed row replaces this).
            resist: [0; 6],
            // monstats hellbovine DamageRegen 2, monstats2 mGH 1 (the installed rows replace these).
            damage_regen: 2,
            get_hit_mode: true,
            block_mode: false,
            skill2_mode: false,
            block_recovery_ticks: 0,
            // monstats hellbovine aidel 15 (the installed row replaces this).
            ai_delay: 15,
            // monstats hellbovine boss empty (the installed row replaces this).
            boss: false,
            // monstats hellbovine Code EC, TransLvl 0, Rarity 1, BaseId hellbovine, MinGrp 5, MaxGrp 10, no party,
            // no MissA1 / MissA2; monstats2 BaseW hth (the installed rows replace these).
            code: "EC".into(),
            base_w: "hth".into(),
            trans_lvl: 0,
            rarity: 1,
            base_id: "hellbovine".into(),
            group: [5, 10],
            party: [0, 0],
            minions: vec![],
            missiles: [String::new(), String::new()],
            ranged: false,
            skills: vec![],
            resurrect_mode: None,
        }
    }
    /// kinds: a kind of the monstats row `monstats` drawn from `data/hd/character/enemy/<hd_dir>.json`,
    /// before the installed rows are read ([`crate::map_monsters::kind_from_tables`] fills every
    /// field). Blank values: size 2, no clips, no hit frames, no components, hp [`MONSTER_HP`].
    pub fn blank(monstats: &str, hd_dir: &str) -> Self {
        let size = [2, 2];
        Self {
            monstats: monstats.into(),
            hd_dir: hd_dir.into(),
            size,
            radius_hd: Self::radius_from_size(size),
            melee_rng: 0,
            velocity: 0.0,
            run: 0.0,
            clip_seconds: vec![],
            hit_frames: vec![],
            components: vec![vec![]; COMPONENT_SLOTS.len()],
            hp_range: [MONSTER_HP; 2],
            corpse: Default::default(),
            hp_note: "installed monstats / monlvl not read".into(),
            align: 0,
            exp_base: 0,
            resist: [0; 6],
            damage_regen: 0,
            get_hit_mode: false,
            block_mode: false,
            skill2_mode: false,
            block_recovery_ticks: 0,
            ai_delay: 15,
            boss: false,
            code: String::new(),
            base_w: "hth".into(),
            trans_lvl: 0,
            rarity: 0,
            base_id: monstats.into(),
            group: [0, 0],
            party: [0, 0],
            minions: vec![],
            missiles: [String::new(), String::new()],
            ranged: false,
            skills: vec![],
            resurrect_mode: None,
        }
    }
    /// fallens21160: the kind can play S2: monstats2 `mS2` and its HD `skill2` clip loaded with a length.
    pub fn skill2_clip(&self) -> bool {
        self.skill2_mode && self.clip_seconds.iter().any(|(c, s)| c == UnitMode::Skill2.clip() && *s > 0.0)
    }
    /// kinds HOST POLICY: the attack modes the chase uses. A1 and A2 when both are melee (the Hell Bovine
    /// rule, picked 50/50); an attack whose monstats missile (`MissA1` / `MissA2`) is set is withheld while the
    /// missile is not ported (Quill Rat A2 `spike1`: the needle is outside the reviewed scope). Once the renderer
    /// loaded the kind (`clip_seconds` set), an attack whose HD clip the unit does not have is not used either
    /// (SOURCE wiki Act I monster animation and sound: "Hunter imports only attack1, so attack2 is not
    /// fabricated"; Dark Hunter / Dark Spearwoman have monstats A2 but no `attack2` clip; what the game plays for
    /// their A2 is UNRESOLVED).
    pub fn attack_modes(&self) -> Vec<UnitMode> {
        [UnitMode::Attack1, UnitMode::Attack2]
            .into_iter()
            .zip(&self.missiles)
            .filter(|(a, m)| m.is_empty() && (self.clip_seconds.is_empty() || self.clip_seconds.iter().any(|(c, _)| c == a.clip())))
            .map(|(a, _)| a)
            .collect()
    }
    /// HYPOTHESIS: the hit time in the HD clip (seconds at 1x) = action frame / logical frames x
    /// the HD clip length (the HD phase contract of the original is UNRESOLVED, so the legacy
    /// frame is mapped proportionally). Hell Bovine: attack1 9/19 x 1.1667 = 0.553 s, attack2
    /// 8/19 x 1.0667 = 0.449 s. None = no hit frame known for this clip.
    pub fn hit_seconds(&self, clip: &str) -> Option<f32> {
        let (_, f, n) = self.hit_frames.iter().find(|(k, ..)| k == clip)?;
        (*n > 0).then(|| *f as f32 / *n as f32 * self.clip_seconds(clip))
    }
    /// The action time of a cast (seconds at 1x into the skill's clip) = action frame / frames of the
    /// played mode x the HD clip length (HYPOTHESIS proportional HD time, as [`UnitKind::hit_seconds`]).
    pub fn cast_action_seconds(&self, s: &MonSkill) -> Option<f32> {
        let (f, n) = s.action?;
        let mode = s.mode?;
        (n > 0).then(|| f as f32 / n as f32 * self.clip_seconds(mode.clip()))
    }
    /// HYPOTHESIS (see [`UnitKind::radius_hd`]).
    pub fn radius_from_size(size: [u32; 2]) -> f32 {
        (size[0].max(size[1]).max(1) as f32 + 1.0) * 0.5 * HD_PER_SUBTILE
    }
    pub fn clip_seconds(&self, clip: &str) -> f32 {
        self.clip_seconds.iter().find(|(k, _)| k == clip).map_or(1.0, |(_, s)| *s)
    }
    /// SOURCE (classic reference, melee): `UNITS_IsInMeleeRange(unit, target, 0)` on the
    /// sub-tile cells of both units ([`in_melee_range`]), with this kind's monstats2 `SizeX` and
    /// `MeleeRng`. `own` / `target` are HD world positions (x, z).
    pub fn in_melee_range(&self, own: [f32; 2], target: [f32; 2], target_size: u32) -> bool {
        let c = |p: [f32; 2]| [(p[0] / HD_PER_SUBTILE).floor() as i32, (p[1] / HD_PER_SUBTILE).floor() as i32];
        in_melee_range(c(own), c(target), self.size[0], target_size, self.melee_rng, 0)
    }
    /// HOST POLICY: the chaser's stop distance (HD) when the range test has not fired yet:
    /// (MeleeRng + 1) sub-tiles between centres, inside the classic range for every size pair, so the
    /// per-frame range test (checked before every step) stops the walk first.
    pub fn melee_arrive_hd(&self) -> f32 {
        (self.melee_rng as f32 + 1.0) * HD_PER_SUBTILE
    }
}

/// D2MOO `UNITS_GetUnitSizeX` for a player: `COLLISION_UNIT_SIZE_SMALL` = 2 sub-tiles.
pub const PLAYER_SIZE: u32 = 2;

/// SOURCE (classic reference D2MOO 2eef3a65 `D2Common_10399`, D2Common Units.cpp 3844-3943, 1.10f
/// D2Common near-distance table): the unit distance used by the melee range test, from the absolute sub-tile
/// offset `d` of the two units' coordinates and both `UNITS_GetUnitSizeX`. Near (both offsets < 8 and
/// both sizes < 4): an 8x8 table, -1 = 0 (touching), then -1 when a size is 3, +1 when a size is <= 1.
/// Else: offsets minus (size1/2 + size2/2), clamped at 0, then 2 x the larger + the smaller.
pub fn unit_distance(d: [i32; 2], size1: u32, size2: u32) -> i32 {
    const NEAR: [i32; 64] = [
        -1, -1, -1, 0, 2, 4, 6, 8, //
        -1, -1, 0, 1, 2, 4, 6, 8, //
        -1, 0, 0, 2, 3, 5, 7, 8, //
        0, 1, 2, 2, 4, 5, 7, 8, //
        2, 2, 3, 4, 5, 6, 7, 9, //
        4, 4, 5, 5, 6, 7, 8, 9, //
        6, 6, 7, 7, 7, 8, 10, 10, //
        8, 8, 8, 8, 9, 9, 10, 11,
    ];
    let (ax, ay) = (d[0].abs(), d[1].abs());
    if ax >= 8 || ay >= 8 || size1 >= 4 || size2 >= 4 {
        let s = (size2 >> 1) as i32 + (size1 >> 1) as i32;
        let (x, y) = ((ax - s).max(0), (ay - s).max(0));
        if x <= y { x + 2 * y } else { y + 2 * x }
    } else {
        let mut n = NEAR[(ax + 8 * ay) as usize];
        if n < 0 {
            return 0;
        }
        if size1 == 3 || size2 == 3 {
            n -= 1;
        }
        n = n.max(0);
        if size1 <= 1 || size2 <= 1 {
            n += 1;
        }
        n
    }
}

/// SOURCE (classic reference D2MOO 2eef3a65 `UNITS_IsInMeleeRange`, D2Common Units.cpp 3074-3107):
/// in range when the unit distance ([`unit_distance`]) is <= 0, or when
/// `MeleeRng + range bonus + 1 >= distance`. The monster AI tick passes range bonus 0
/// (`AIUTIL_FindAiTarget` / AiThink `bCombat = UNITS_IsInMeleeRange(pUnit, pTarget, 0)`; the Skeleton
/// AI of the Hell Bovine attacks only with `bCombat`, else walks to the target). The final
/// `UNITS_TestCollisionWithUnit` line check (mask `COLLIDE_MASK_PLAYER_FLYING`) needs the collision grid:
/// [`crate::map_monsters::in_melee_range_on`]. Not modelled: the Tentacle special case
/// and `MeleeRng` 255 (weapon class 2HT -> 2, else 0).
pub fn in_melee_range(attacker: [i32; 2], target: [i32; 2], attacker_size: u32, target_size: u32, melee_rng: u32, range_bonus: i32) -> bool {
    let d = unit_distance([target[0] - attacker[0], target[1] - attacker[1]], attacker_size, target_size);
    d <= 0 || melee_rng as i32 + range_bonus + 1 >= d
}

/// One unit (copy handed out by the queries).
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub id: UnitId,
    /// Index into the registry's kinds ([`UnitRegistry::kind`]).
    pub kind: usize,
    pub monstats: String,
    /// Ground position (y = floor).
    pub pos: [f32; 3],
    /// Ground direction, radians `atan2(dz, dx)`.
    pub facing: f32,
    /// Collision disc radius (HD), from the kind.
    pub radius_hd: f32,
    pub size: [u32; 2],
    pub hp: i32,
    pub hp_max: i32,
    /// Hit points in 1/256 (the original's `STAT_HITPOINTS` keeps 8 fractional bits); `hp` = `hp256 >> 8`.
    /// A writer that sets `hp` alone is picked up at the next hit (`hp256` = `hp << 8`).
    pub hp256: i32,
    /// Last successful hit class reported by the original monster death message.
    /// None means the producing damage path did not supply a verified class.
    pub last_hit_class: Option<u8>,
    pub mode: UnitMode,
    /// Seconds into the current mode's clip (1x source clock).
    pub clip_t: f32,
    /// Duration of the current mode's clip.
    pub clip_dur: f32,
    /// Seconds since death ended (corpse age); 0 while alive.
    pub corpse_age: f32,
    /// This incarnation of the monster, unique across spawns, resurrections and registry resets.
    pub life_generation: u64,
    pub(crate) conversion: Option<conversion::Converted>,
    pub(crate) allegiance_changed: bool,
    pub(crate) conversion_might: Option<conversion::Might>,
    #[cfg(feature = "map-viewer")]
    pub(crate) resistance_auras: Option<Box<crate::classfx::paladin_resistance::Recipient>>,
    pub(crate) slowed: Option<Slowed>,
    pub corpse_death: u64,
    pub corpse_seed: D2Seed,
    /// Component choice per slot (index into the kind's `components` lists), set at spawn by the
    /// simulation ([`roll_components`]); all 0 until then.
    pub components: [u8; 16],
    /// The unit's monster class, set at spawn ([`UnitRegistry::spawn_class`]).
    pub class: UnitClass,
    /// The renderer has not drawn this unit yet (a new unit before its first bind, or one waiting for the
    /// frame's new-bind budget or its kind's fur). A held unit does not think, move or attack and is no hit target
    /// ([`Unit::targetable`]). Set only while a renderer holds new units ([`UnitRegistry::hold_new`]).
    pub draw_held: bool,
    /// The monstats skill being cast (None outside a cast).
    pub cast: Option<Cast>,
    /// resurrect SOURCE (`SKILLS_ResurrectUnit` sets `UNITFLAG_NOXP`): a raised unit gives no experience, so its
    /// next death drops no EXP orb.
    pub no_xp: bool,
    /// players SOURCE stat 100 `monster_playercount` (`MONSTER_InitializeStatsAndSkills`): the player count the
    /// unit spawned with, max(count, 1) for an evil kind, 1 for the others. The attack-mode multiplier
    /// ([`attack_mode_multiplier`]) and Crushing Blow read it.
    pub players: i32,
    /// players SOURCE `STAT_EXPERIENCE`: [`UnitKind::exp_base`] + exp_base x the player count experience
    /// percent / 100 ([`player_count_exp_bonus`]). The champion / unique experience factors are not ported.
    pub exp: i32,
    /// boss SOURCE (`MONSTERUNIQUE_GetUMods`): the unit's monumod ids (a superunique's Mod1..Mod3; a minion's
    /// transferred mods). Empty for a normal unit.
    pub umods: Vec<u8>,
    /// boss SOURCE (`MONSTERUNIQUE_UMod8_Resistant`, called by the enchanted mods): resist points added to the
    /// kind's [`UnitKind::resist`] ([`RESIST_COLUMNS`] order).
    pub resist_add: [i32; 6],
    /// boss SOURCE (`MONSTERUNIQUE_UMod4_LevelBonus`): monster levels added to the kind's level (+3 per call).
    pub level_add: i32,
    /// boss SOURCE (`MONSTERUNIQUE_UMod9_FireEnchanted` / `UMod17_LightningEnchanted` / `UMod18_ColdEnchanted`:
    /// STAT_<ELEM>MINDAM / MAXDAM): elemental damage added to the unit's attacks, whole hit points, one entry per
    /// element. The hit roll (path Seam A) does not read it yet.
    pub elem_add: Vec<ElemAdd>,
    /// boss SOURCE (`MONSTERUNIQUE_UMod18_ColdEnchanted`: STAT_COLDLENGTH 5 x level + 100, frames).
    pub cold_len_add: i32,
    /// boss SOURCE (`MONSTERUNIQUE_UMod5_Strong`: STAT_DAMAGEPERCENT / STAT_ITEM_TOHIT_PERCENT). Not read yet.
    pub damage_pct_add: i32,
    pub tohit_pct_add: i32,
    /// boss SOURCE (`MONSTERUNIQUE_UMod6_Fast`: STAT_VELOCITYPERCENT). Not read by the movement yet (path).
    pub velocity_pct_add: i32,
    /// boss SOURCE (`MONSTERUNIQUE_UMod2_HealthBonus` of a unique sets STAT_HPREGEN to 0): no life regeneration.
    pub no_regen: bool,
}

/// An elemental damage stat pair of a unit (whole hit points).
#[derive(Clone, Debug, PartialEq)]
pub struct ElemAdd {
    /// [`RESIST_COLUMNS`] index of the element (2 fire, 3 lightning, 4 cold).
    pub elem: usize,
    pub min: i32,
    pub max: i32,
}

/// The monster class of a unit, set at spawn from the spawn rule (sound picks the monsounds row by it: superunique
/// `MonSound`, monstats `UMonSound` or `MonSound`). Every current spawn (levels.txt lists, party and group followers,
/// cows) is `Normal`: no champion, unique or superunique spawn is ported. Whether party followers carry the classic
/// minion flag is UNRESOLVED, so they stay `Normal` until that is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnitClass {
    #[default]
    Normal,
    Champion,
    Unique,
    Minion,
    /// superuniques.txt row index (its `MonSound` column).
    SuperUnique(u32),
}

impl UnitClass {
    /// Classic monster type flag bits of the class (kept as the game's bits so the flag reading can be checked later).
    /// D2R parity with the classic flags (superunique 0x02, champion 0x04, unique 0x08, minion 0x10)
    /// remains a HYPOTHESIS. Only 0x02 has supporting evidence. The other flags are unchecked in D2R.
    pub fn type_flags(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::SuperUnique(_) => 0x02,
            Self::Champion => 0x04,
            Self::Unique => 0x08,
            Self::Minion => 0x10,
        }
    }
}

impl Unit {
    /// The chosen code of component `slot` (e.g. `RH` -> "pax"); None when the kind has no choice there.
    pub fn component_code<'a>(&self, kind: &'a UnitKind, slot: usize) -> Option<&'a str> {
        kind.components.get(slot)?.get(*self.components.get(slot)? as usize).map(|s| s.as_str())
    }
}

impl Unit {
    pub fn live(&self) -> bool {
        self.mode.live()
    }
    /// A live unit that is drawn (not held for its first draw): the units hit tests may take.
    pub fn targetable(&self) -> bool {
        self.live() && !self.draw_held
    }
    fn player_target(&self) -> bool {
        self.targetable() && !self.converted()
    }
    fn dist_xz(&self, p: [f32; 3]) -> f32 {
        ((self.pos[0] - p[0]).powi(2) + (self.pos[2] - p[2]).powi(2)).sqrt()
    }
}

/// What happened to a unit (for sound, hit effects and the HUD).
#[derive(Clone, Debug, PartialEq)]
pub enum UnitEventKind {
    Spawned,
    /// An attack clip started (`attack1` / `attack2`).
    AttackStarted { clip: String },
    /// Damage taken with hp left: the get-hit clip starts.
    Hit { skill: String, missile: Option<String> },
    /// hp reached 0: the death clip starts (the unit left the live set).
    Died { skill: String, missile: Option<String> },
    /// Removed from the registry (far away, or corpse expired); renderers drop the instance.
    Removed,
    /// An attack clip reached its hit frame while the character was in reach.
    /// The player takes no damage (not ordered): no hp changes. `attacker` = the event's `id`;
    /// `direction` = radians `atan2(dz, dx)` from the attacker toward the character (the way the
    /// blow travels); `target` = the character's ground position; `clip` = `attack1` / `attack2`.
    PlayerAttacked { attacker: UnitId, direction: f32, melee: bool, clip: String, target: [f32; 3] },
    /// A monstats skill cast started ([`UnitRegistry::start_skill`]); raised right after the
    /// mode's `AttackStarted`. `sequence` = monstats `Sk<n>mode` (`seq_shamanresurrect`), `clip` = the played clip.
    SkillStarted { skill: String, skill_id: i32, sequence: String, clip: String, target: [f32; 3] },
    /// The cast clip crossed its action (event) frame; raised right before the srvdofunc dispatch
    /// (monster `tick_on`). `missile` = the missile the srvdofunc creates (None for one without a missile).
    SkillAction { skill: String, skill_id: i32, srvdofunc: i32, missile: Option<String>, level: i32, target: [f32; 3] },
    /// resurrect: the corpse (the event's `id`) was raised by unit `by` (srvdofunc 97) and plays `mode` (token).
    Resurrected { by: UnitId, mode: String },
    /// The unit (a Fallen) started fleeing from the dying unit `from`
    /// ([`UnitRegistry::flee_started`], raised by the AI's flee decision: SOURCE `AITHINK_Fn006_Fallen`, a
    /// monster in its death mode within 15 -> flee 12). `sound17` = the SOURCE roll of that decision (1 in 20) that
    /// plays monster sound 17 (the monsounds flee column); a listener plays the cry only when it is true.
    FleeStarted { from: UnitId, sound17: bool },
    /// The death of the event's unit left plan level `level`
    /// (`LevelSpawn::name`) without a live monster spawned there and without a waiting preset boss in it (HOST
    /// POLICY, once per level; [`crate::map_monsters::MonsterSim`]). SOURCE: the Den of Evil counts the whole
    /// level population; the viewer spawns along the character's walk, so that population rule is UNRESOLVED here.
    LevelCleared { level: String },
    /// The unit taunted ([`UnitRegistry::taunted`], raised by
    /// the AI pre-action: SOURCE `AITHINK_HandleMonsterAiPreActions`, D2R unit event 17 = monsounds `Taunt`; a unique,
    /// superunique, monstats `boss` or the Summoner whose player target is closer than 20, once per AI control).
    Taunted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnitEvent {
    /// Monotonic sequence number (cursor of [`take_unit_events`]).
    pub seq: u64,
    pub id: UnitId,
    pub monstats: String,
    pub kind: UnitEventKind,
    /// Unit ground position when it happened.
    pub world: [f32; 3],
    /// The unit's class ([`UnitClass`]) when the event happened.
    pub class: UnitClass,
    /// `Hit` only: the hit started the get-hit clip. false: a soft hit (damage and hp only,
    /// [`skip_hit_recovery`], [`DamageTables::get_hit_flag`]). Other kinds: false.
    pub get_hit: bool,
    /// Hit class resolved by the damage packet at contact, before any later hit on this unit.
    pub hit_class: Option<u8>,
}

/// Current clip of a live or dying unit (sound fires the clip's timeline events by time).
#[derive(Clone, Debug, PartialEq)]
pub struct UnitClip {
    pub id: UnitId,
    pub monstats: String,
    /// `data/hd/character/enemy/<hd_dir>/animation/combined.timelines`.
    pub hd_dir: String,
    /// Timeline key: walk, neutral, attack1, attack2, gethit, death, dead.
    pub clip: String,
    /// Seconds into the clip at its own 1x rate (wraps for looped clips).
    pub t: f32,
    pub dur: f32,
    pub looped: bool,
    pub world: [f32; 3],
}

/// Result of [`damage`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitHitResult {
    /// No live unit with that id (already dying, dead or removed).
    NoUnit,
    /// Damage taken (the get-hit clip starts unless the hit was soft, see [`UnitEvent::get_hit`]).
    Hit { hp_left: i32 },
    /// hp reached 0, death queued.
    Killed,
}

pub mod sorceress_mastery;
#[cfg(any(test, feature = "retail-display"))] // Retail hover display math, off in ES / client
pub mod retail_display;
use sorceress_mastery::SorceressMasteries;
pub mod enchant;
mod health_link;
pub(crate) mod conversion;
mod hero_curse;
mod slowed;
pub(crate) use slowed::{SlowEvent, Slowed};
pub(crate) use hero_curse::{HeroCurseEvents, HeroCurseRecipient};
use health_link::HealthLink;

enum StrikeRanges {
    #[cfg(feature = "map-particles")]
    Element { elem: usize, range256: [i32; 2] },
    #[cfg(feature = "map-particles")]
    PhysicalFire { physical256: [i32; 2], fire256: [i32; 2] },
    /// CL1.skill-6: one rolled physical value already split by SrvDmg01 into physical and magic (1/256 hp), plus the
    /// rolled fire part (CL1.skill-52 Enchant on the arrow; 0 without it).
    #[cfg(feature = "map-particles")]
    PhysicalMagic { physical256: i32, magic256: i32, fire256: i32 },
    #[cfg(feature = "map-particles")]
    PoisonDuration(i32),
    #[cfg(feature = "map-particles")]
    PoisonRange { range256: [i32; 2], frames: i32 },
}

/// The registry. The viewer owns one global instance ([`with_units`]); tests may own their own.
#[derive(Debug, Default)]
pub struct UnitRegistry {
    health_links: std::collections::BTreeMap<UnitId, HealthLink>,
    pub(crate) has_converted: bool,
    companion_attacker: Option<UnitId>,
    kinds: Vec<UnitKind>,
    units: Vec<Unit>,
    next_id: UnitId,
    pub(crate) corpse_towns: Vec<[f32; 4]>,
    events: VecDeque<UnitEvent>,
    next_seq: u64,
    /// Units killed since start (HUD).
    pub killed: u64,
    /// PlayerAttacked events since start (receipt).
    pub player_attacks: u64,
    /// Units spawned since start (HUD).
    pub spawned: u64,
    /// The installed damage tables (None: every hit deals its `amount`, the AUTHORED 1).
    damage_tables: Option<DamageTables>,
    sorceress_masteries: SorceressMasteries,
    /// CL1.skill-52: the hero's Enchant state ([`enchant`]).
    enchant: Option<enchant::EnchantBuff>,
    /// HOST POLICY damage roll seed (the original rolls on the missile's / attacker's seed).
    damage_seed: D2Seed,
    hit_classes: HitClassTables,
    /// Hits and damage dealt (1/256 hp, after resist) by "skill / missile: rule" (play report).
    pub damage_stats: std::collections::BTreeMap<String, (u64, i64)>,
    /// True = every surviving hit plays get-hit (`D2R_MONSTER_GETHIT_THRESHOLD=0`, the old behaviour).
    pub get_hit_always: bool,
    /// Surviving hits that started the get-hit clip / that were soft (play report).
    pub get_hits: u64,
    pub soft_hits: u64,
    /// True = no life regeneration (`D2R_MONSTER_REGEN=0`).
    pub regen_off: bool,
    /// Fraction of a 25 Hz server frame carried to the next [`Self::regenerate`].
    regen_acc: f64,
    /// Life regained since start, 1/256 hp (play report).
    pub regen256: i64,
    /// The registry's 25 Hz game frame ([`Self::step_frames`]) and the carried fraction.
    pub frame: u64,
    frame_acc: f64,
    /// `STATE_FREEZE` per unit: the expire frame ([`Self::freeze`]). The entry of a unit that died
    /// frozen stays (states.txt `freeze` monstaydeath 1) until the unit is removed.
    frozen: std::collections::BTreeMap<UnitId, u64>,
    /// Thawed units whose next AI think is at this frame (monstats `aidel` after the thaw).
    ai_wait: std::collections::BTreeMap<UnitId, u64>,
    /// The mode, clip time and clip length a unit had before its last get-hit start, and the frame of
    /// that start (the get-hit of the freezing hit is taken back, [`Self::freeze`]).
    pre_get_hit: std::collections::BTreeMap<UnitId, (UnitMode, f32, f32, u64)>,
    /// True = no freeze state (`D2R_MONSTER_FREEZE=0`).
    pub freeze_off: bool,
    /// Play report counters.
    pub freeze_stats: FreezeStats,
    /// True = every new unit starts held ([`Unit::draw_held`]) until the renderer releases it.
    hold_new: bool,
    /// Unit ticks the monster sim skipped while held (play report).
    pub held_ticks: u64,
    /// `STATE_STUNNED` per live unit: the expire frame ([`Self::stun`]).
    stunned: std::collections::BTreeMap<UnitId, u64>,
    monster_curses: std::collections::BTreeMap<UnitId, (MonsterCurse, CurseStats)>,
    /// CL1.skill-8: Inner Sight per live unit ([`Self::apply_inner_sight`]).
    inner_sight: std::collections::BTreeMap<UnitId, InnerSight>,
    hero_curses: hero_curse::HeroCurses,
    /// True = no stun state (`D2R_MONSTER_STUN=0`).
    pub stun_off: bool,
    /// Play report counters.
    pub stun_stats: StunStats,
    /// `STATE_POISON` per live unit ([`Self::poison`]).
    poisoned: std::collections::BTreeMap<UnitId, Poison>,
    /// True = no poison state (`D2R_MONSTER_POISON=0`).
    pub poison_off: bool,
    /// Play report counters.
    pub poison_stats: PoisonStats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MonsterCurseKind {
    BattleCry,
    Weaken,
    AmplifyDamage,
    Decrepify,
    LowerResist,
    DimVision,
    IronMaiden,
    Terror,
    Confuse,
    LifeTap,
    Attract,
}

impl MonsterCurseKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::BattleCry => "Battle Cry",
            Self::Weaken => "Weaken",
            Self::AmplifyDamage => "Amplify Damage",
            Self::Decrepify => "Decrepify",
            Self::LowerResist => "Lower Resist",
            Self::DimVision => "Dim Vision",
            Self::IronMaiden => "Iron Maiden",
            Self::Terror => "Terror",
            Self::Confuse => "Confuse",
            Self::LifeTap => "Life Tap",
            Self::Attract => "Attract",
        }
    }
}

/// CL1.skill-8: one unit's Inner Sight stat list (states.txt `innersight` has no curse flag: SKILLS_ApplyStateEffect
/// gives it its own per-state list beside the curse list). Time uses the registry's 25 Hz clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InnerSight {
    pub rank: i32,
    pub expire: u64,
    /// The `armorclass` stat of the list (`-edmn`, negative).
    pub armorclass: i32,
}

/// One supported curse stat list per live monster. Time uses the registry's 25 Hz clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CurseStats {
    pub resist_delta: [i32; 6],
    pub velocity_pct: i32,
    pub attack_rate_pct: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MonsterCurse {
    pub kind: MonsterCurseKind,
    pub rank: i32,
    pub began: u64,
    pub expire: u64,
    pub armor_pct: i32,
    pub damage_pct: i32,
}

/// The poison state list of one unit. SOURCE (classic reference D2MOO 2eef3a65
/// `SUNITDMG_ApplyPoisonDamage`, D2Game SUnitDmg.cpp 1472-1515): a stat list with `STAT_HPREGEN = -rate`, its expire
/// frame, and its owner (here the skill name, used for the death event of a poison kill).
#[derive(Clone, Debug, PartialEq)]
pub struct Poison {
    /// Life lost per 25 Hz frame, 1/256 hp (the hit's `dwPoisDamage` after resist).
    pub rate256: i32,
    /// Expire frame ([`UnitRegistry::frame`] clock): the state goes at this frame, before its regen tick.
    pub until: u64,
    /// The skill whose hit applied (or last replaced) the state.
    pub skill: String,
}

/// Play report counters of the poison state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PoisonStats {
    /// Poison states started on a unit without one.
    pub applied: u64,
    /// Poison hits at least as strong as the running state: new rate and new expire frame (a shorter one too).
    pub replaced: u64,
    /// Poison hits weaker than the running state: nothing changes.
    pub weaker_kept: u64,
    /// Poison states that reached their expire frame on a live unit.
    pub ends: u64,
    /// Per-frame poison ticks, and of those the ticks on a frozen unit (the regen event runs while frozen).
    pub ticks: u64,
    pub frozen_ticks: u64,
    /// Life taken by the ticks, 1/256 hp (the hit's own share is in the damage stats).
    pub tick_damage256: i64,
    /// Units killed by a poison tick.
    pub kills: u64,
    /// Units that died poisoned by a hit (the state goes with the death).
    pub died_poisoned: u64,
}

/// Play report counters of the stun state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StunStats {
    /// Stun hits applied.
    pub stuns: u64,
    /// Stun hits on a unit already stunned (the new expire frame replaces the old one).
    pub refreshed: u64,
    /// Stun hits refused by the source rule (boss, velocity 0, unique roll; [`stun_length`]).
    pub refused: u64,
    /// Stuns that reached their expire frame on a live unit.
    pub ends: u64,
    /// Hits that played get-hit because the unit was stunned (no hit recovery test).
    pub stunned_get_hits: u64,
    /// AI thinks spent idling in neutral (`AITACTICS_IdleInNeutralMode(.., 3)`).
    pub idle_thinks: u64,
    /// One-shot clip ends while stunned that set the next AI think 45 frames out (`MONSTERMODE_StartNeutral`).
    pub neutral_waits: u64,
    /// Units that died stunned (the state goes with the death).
    pub died_stunned: u64,
}

/// The stun length (25 Hz frames) a hit puts on a monster, or None when the hit does not stun it.
/// SOURCE (classic reference D2MOO 2eef3a65 `SUNITDMG_ExecuteEvents`, D2Game SUnitDmg.cpp 1340-1383): a monster is
/// stunned when it is not a unique (MonType flag 8) or a 0..99 roll of the attacker's seed is at least 90, it is not
/// a boss, and its monstats `Velocity` is not 0. A hireling's stun is cut to 13 frames when it is 13 or more; any
/// other stun to 250 frames. `roll100` is that roll (used only for a unique).
pub fn stun_length(len: i32, unique: bool, boss: bool, velocity: f32, hireling: bool, roll100: i32) -> Option<i32> {
    if len <= 0 || (unique && roll100 < 90) || boss || velocity == 0.0 {
        return None;
    }
    Some(if hireling && len >= 13 { 13 } else { len.min(250) })
}

/// Play report counters of the freeze state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FreezeStats {
    /// Freeze hits applied (live or dying units).
    pub freezes: u64,
    /// Freeze hits that only moved the expire frame of a unit already frozen.
    pub refreshed: u64,
    /// Thaws (expire frame reached on a live unit).
    pub thaws: u64,
    /// Get-hit clips taken back because the same hit froze the unit.
    pub get_hits_taken_back: u64,
    /// Hits on a frozen unit (no get-hit, `SUNITDMG_ShouldSkipHitRecovery`).
    pub frozen_hits: u64,
    /// Units that died with the freeze state.
    pub died_frozen: u64,
    /// Unit ticks (viewer frames) held frozen (AI skipped).
    pub frozen_unit_ticks: u64,
}

impl UnitRegistry {
    pub const fn new() -> Self {
        Self {
            health_links: std::collections::BTreeMap::new(),
            has_converted: false,
            companion_attacker: None,
            kinds: Vec::new(),
            units: Vec::new(),
            next_id: 1,
            corpse_towns: Vec::new(),
            events: VecDeque::new(),
            next_seq: 1,
            killed: 0,
            player_attacks: 0,
            spawned: 0,
            damage_tables: None,
            sorceress_masteries: SorceressMasteries::NONE,
            enchant: None,
            damage_seed: D2Seed { lo: 0x1160, hi: 0xd4a6 },
            hit_classes: HitClassTables {
                skills: std::collections::BTreeMap::new(),
                missiles: std::collections::BTreeMap::new(),
                rotation: 0,
            },
            damage_stats: std::collections::BTreeMap::new(),
            get_hit_always: false,
            get_hits: 0,
            soft_hits: 0,
            regen_off: false,
            regen_acc: 0.0,
            regen256: 0,
            frame: 0,
            frame_acc: 0.0,
            frozen: std::collections::BTreeMap::new(),
            ai_wait: std::collections::BTreeMap::new(),
            pre_get_hit: std::collections::BTreeMap::new(),
            freeze_off: false,
            freeze_stats: FreezeStats { freezes: 0, refreshed: 0, thaws: 0, get_hits_taken_back: 0, frozen_hits: 0, died_frozen: 0, frozen_unit_ticks: 0 },
            hold_new: false,
            held_ticks: 0,
            stunned: std::collections::BTreeMap::new(),
            monster_curses: std::collections::BTreeMap::new(),
            inner_sight: std::collections::BTreeMap::new(),
            hero_curses: hero_curse::HeroCurses::new(),
            stun_off: false,
            stun_stats: StunStats { stuns: 0, refreshed: 0, refused: 0, ends: 0, stunned_get_hits: 0, idle_thinks: 0, neutral_waits: 0, died_stunned: 0 },
            poisoned: std::collections::BTreeMap::new(),
            poison_off: false,
            poison_stats: PoisonStats { applied: 0, replaced: 0, weaker_kept: 0, ends: 0, ticks: 0, frozen_ticks: 0, tick_damage256: 0, kills: 0, died_poisoned: 0 },
        }
    }
    /// Install (or clear) the damage tables and the damage roll seed.
    pub fn set_damage_tables(&mut self, tables: Option<DamageTables>, seed: D2Seed) {
        self.sorceress_masteries = SorceressMasteries::NONE;
        self.enchant = None;
        self.damage_tables = tables;
        self.damage_seed = seed;
    }
    pub fn damage_tables(&self) -> Option<&DamageTables> {
        self.damage_tables.as_ref()
    }

    #[cfg(feature = "map-viewer")]
    pub(crate) fn roll_aura_damage(&mut self, range: [i32; 2]) -> i32 {
        roll_damage256(&mut self.damage_seed, range)
    }

    pub fn set_hit_class_tables(&mut self, skills: &[u8], missiles: &[u8]) {
        self.hit_classes = HitClassTables {
            skills: HitClassTables::read(skills, "skill"),
            missiles: HitClassTables::read(missiles, "Missile"),
            rotation: 0,
        };
    }
    /// Damage in 1/256 hp and its basis. None means the rule skips the unit.
    fn hit_damage256(&mut self, i: usize, amount: i32, skill: &str, missile: Option<&str>, ranges: Option<StrikeRanges>, raw: &mut [i32; 6]) -> (Option<i32>, &'static str) {
        let Some(t) = self.damage_tables.as_ref().filter(|_| amount == SKILL_DAMAGE) else {
            return (Some(amount.max(0) << 8), "fixed");
        };
        let u = &self.units[i];
        // The unit's mod resists on top of the kind's (SOURCE UMod8_Resistant sets the summed stat).
        let masteries = self.masteries_for(skill);
        let resist = self.skill_resistances(u, masteries);
        let rule = match ranges {
            #[cfg(feature = "map-particles")]
            Some(StrikeRanges::Element { elem, range256 }) => DamageRule::Table { row: skill.into(), elem, range256 },
            #[cfg(feature = "map-particles")]
            Some(StrikeRanges::PoisonRange { range256, .. }) => DamageRule::Table { row: skill.into(), elem: 5, range256 },
            #[cfg(feature = "map-particles")]
            Some(StrikeRanges::PhysicalFire { physical256, fire256 }) => {
                let rolls = [physical256, fire256].map(|range| roll_damage256(&mut self.damage_seed, range));
                raw[0] = rolls[0];
                raw[2] = rolls[1];
                let [physical_resist, fire_resist] = [resist[0], resist[2]];
                let physical = apply_resist(rolls[0], physical_resist);
                let fire = apply_resist(rolls[1], fire_resist);
                let total = physical.saturating_add(fire);
                let key = format!("{skill} / {}: physical {}..{} + fire {}..{} (1/256)", missile.unwrap_or("-"), physical256[0], physical256[1], fire256[0], fire256[1]);
                let stats = self.damage_stats.entry(key).or_insert((0, 0));
                stats.0 += 1;
                stats.1 += i64::from(total);
                if crate::classfx::sweep_on() {
                    println!("906 classes fire strike {}", serde_json::json!({
                        "skill": skill, "unit": u.id, "tick": self.frame, "level": t.level,
                        "physical_range256": physical256, "fire_range256": fire256,
                        "physical_roll256": rolls[0], "fire_roll256": rolls[1],
                        "physical_resist": physical_resist, "fire_resist": fire_resist,
                        "physical256": physical, "fire256": fire, "total256": total,
                    }));
                }
                return (Some(total), "table");
            }
            #[cfg(feature = "map-particles")]
            Some(StrikeRanges::PoisonDuration(_)) => t.rule(skill, missile),
            #[cfg(feature = "map-particles")]
            Some(StrikeRanges::PhysicalMagic { physical256, magic256, fire256 }) => {
                raw[0] = physical256.max(0);
                raw[1] = magic256.max(0);
                raw[2] = fire256.max(0);
                let total = apply_resist(raw[0], resist[0]).saturating_add(apply_resist(raw[1], resist[1]))
                    .saturating_add(apply_resist(raw[2], resist[2]));
                let fire = if raw[2] > 0 { " + Enchant fire" } else { "" };
                let key = format!("{skill} / {}: physical + magic split{fire} (1/256)", missile.unwrap_or("-"));
                let stats = self.damage_stats.entry(key).or_insert((0, 0));
                stats.0 += 1;
                stats.1 += i64::from(total);
                return (Some(total), "table");
            }
            None => t.rule_with_masteries(skill, missile, masteries),
        };
        let (d, basis) = match &rule {
            DamageRule::Table { range256, elem, .. } => {
                raw[*elem] = roll_damage256(&mut self.damage_seed, *range256);
                (Some(apply_resist(raw[*elem], resist[*elem])), "table")
            }
            DamageRule::StaticField { pct, min256, elem } => {
                (static_field_damage256(u.hp256, u.hp_max << 8, *pct, *min256, t.static_field_min, resist[*elem])
                    .map(|d| { raw[*elem] = d; apply_resist(d, resist[*elem]) }), "table")
            }
            DamageRule::Unresolved(_) => (Some(SKILL_DAMAGE << 8), "unresolved_probe"),
        };
        let key = format!(
            "{skill} / {}: {}",
            missile.unwrap_or("-"),
            match &rule {
                DamageRule::Table { row, range256, .. } => format!("{row} {}..{} (1/256)", range256[0], range256[1]),
                DamageRule::StaticField { pct, .. } => format!("Static Field {pct} % of life"),
                DamageRule::Unresolved(why) => format!("UNRESOLVED 1 ({why})"),
            }
        );
        let e = self.damage_stats.entry(key).or_insert((0, 0));
        e.0 += 1;
        e.1 += d.unwrap_or(0) as i64;
        (d, basis)
    }
    /// Register a kind (or return the index of the one with the same monstats id).
    pub fn add_kind(&mut self, kind: UnitKind) -> usize {
        if let Some(i) = self.kinds.iter().position(|k| k.monstats == kind.monstats) {
            self.kinds[i] = kind;
            return i;
        }
        self.kinds.push(kind);
        self.kinds.len() - 1
    }
    /// kinds: every registered kind (registry index order).
    pub fn kinds(&self) -> &[UnitKind] {
        &self.kinds
    }
    pub fn kind(&self, i: usize) -> &UnitKind {
        &self.kinds[i]
    }
    /// players (tests and table loaders): the kind for in-place edits.
    pub fn kind_mut(&mut self, i: usize) -> &mut UnitKind {
        &mut self.kinds[i]
    }
    /// Replace the clip durations of kind `monstats` (the renderer's installed clips); false when
    /// the kind is not registered. Units keep their current clip time; new clips use the new lengths.
    pub fn set_clip_seconds(&mut self, monstats: &str, clips: Vec<(String, f32)>) -> bool {
        let Some(i) = self.kind_index(monstats) else { return false };
        self.kinds[i].clip_seconds = clips;
        true
    }
    pub fn kind_index(&self, monstats: &str) -> Option<usize> {
        self.kinds.iter().position(|k| k.monstats == monstats)
    }
    /// All units (live, dying and corpses).
    pub fn units(&self) -> &[Unit] {
        &self.units
    }
    pub fn unit(&self, id: UnitId) -> Option<&Unit> {
        self.units.iter().find(|u| u.id == id)
    }
    pub fn unit_mut(&mut self, id: UnitId) -> Option<&mut Unit> {
        self.units.iter_mut().find(|u| u.id == id)
    }
    pub fn live_count(&self) -> usize {
        self.units.iter().filter(|u| u.live()).count()
    }

    fn push_event(&mut self, id: UnitId, monstats: String, kind: UnitEventKind, world: [f32; 3]) {
        let class = self.units.iter().find(|u| u.id == id).map_or(UnitClass::Normal, |u| u.class);
        self.push_event_class(id, monstats, kind, world, class);
    }

    fn push_event_class(&mut self, id: UnitId, monstats: String, kind: UnitEventKind, world: [f32; 3], class: UnitClass) {
        if self.events.len() >= EVENT_RING {
            self.events.pop_front();
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.events.push_back(UnitEvent { seq, id, monstats, kind, world, class, get_hit: false, hit_class: None });
    }

    /// Spawn a unit of kind `kind` at `pos` facing `facing`, in Walk mode, hp = the kind's minimum hp
    /// (`hp_range[0]`; [`MONSTER_HP`] without tables). The simulation then rolls the unit's own hp from
    /// its seed ([`roll_hp`]); a caller without a seed keeps the minimum (HOST POLICY).
    pub fn spawn(&mut self, kind: usize, pos: [f32; 3], facing: f32) -> UnitId {
        self.spawn_class(kind, pos, facing, UnitClass::Normal)
    }

    /// players: the id the next spawn takes (ids only grow), for callers that post-process the units a hook made.
    pub fn next_id(&self) -> UnitId {
        self.next_id
    }

    /// Tests: the ids the next spawns take start at `id`, so state a test leaves in the process-wide registries keyed by
    /// unit id (the chill registry, the freeze ring) cannot reach the low ids other tests' registries hand out.
    #[cfg(test)]
    pub(crate) fn start_ids_at(&mut self, id: UnitId) {
        self.next_id = self.next_id.max(id);
    }

    /// [`Self::spawn`] with the unit's class (sound_j; every current spawn rule passes `Normal`).
    pub fn spawn_class(&mut self, kind: usize, pos: [f32; 3], facing: f32, class: UnitClass) -> UnitId {
        let k = &self.kinds[kind];
        let id = self.next_id;
        self.next_id += 1;
        let u = Unit {
            id,
            kind,
            monstats: k.monstats.clone(),
            pos,
            facing,
            radius_hd: k.radius_hd,
            size: k.size,
            hp: k.hp_range[0],
            hp_max: k.hp_range[0],
            hp256: k.hp_range[0] << 8,
            last_hit_class: None,
            mode: UnitMode::Walk,
            clip_t: 0.0,
            clip_dur: k.clip_seconds(UnitMode::Walk.clip()),
            corpse_age: 0.0,
            life_generation: crate::corpse::next_generation(),
            conversion: None,
            allegiance_changed: false,
            conversion_might: None,
            #[cfg(feature = "map-viewer")]
            resistance_auras: None,
            slowed: None,
            corpse_death: 0,
            corpse_seed: D2Seed::for_unit(0, id),
            components: [0; 16],
            class,
            draw_held: self.hold_new, // Held until the renderer draws it
            cast: None,
            no_xp: false,
            players: 1,
            exp: k.exp_base,
            umods: Vec::new(),
            resist_add: [0; 6],
            level_add: 0,
            elem_add: Vec::new(),
            cold_len_add: 0,
            damage_pct_add: 0,
            tohit_pct_add: 0,
            velocity_pct_add: 0,
            no_regen: false,
        };
        let monstats = u.monstats.clone();
        self.units.push(u);
        self.spawned += 1;
        self.push_event(id, monstats, UnitEventKind::Spawned, pos);
        id
    }

    /// Remove a unit (despawn); emits `Removed`.
    pub fn remove(&mut self, id: UnitId) -> bool {
        let Some(i) = self.units.iter().position(|u| u.id == id) else { return false };
        let u = self.units.remove(i);
        self.health_links.remove(&id);
        self.frozen.remove(&id);
        self.ai_wait.remove(&id);
        self.pre_get_hit.remove(&id);
        self.stunned.remove(&id);
        self.monster_curses.remove(&id);
        self.inner_sight.remove(&id);
        self.hero_curses.forget(id);
        self.poisoned.remove(&id);
        self.push_event_class(u.id, u.monstats, UnitEventKind::Removed, u.pos, u.class);
        true
    }

    /// Switch a unit's mode and restart its clip (no-op for the same looped mode).
    /// An attack start emits `AttackStarted`.
    pub fn set_mode(&mut self, id: UnitId, mode: UnitMode) {
        let Some(i) = self.units.iter().position(|u| u.id == id) else { return };
        // RN on a kind whose run clip is not installed (Hell Bovine, Gargantuan Beast, Quill Rat): the walk clip plays
        // (HOST POLICY; the movement speed is the caller's). Kinds without loaded clips (CPU tests) keep RN.
        let k = &self.kinds[self.units[i].kind];
        if mode == UnitMode::Block && (!self.units[i].live() || !k.block_mode || k.block_recovery_ticks == 0
            || !k.clip_seconds.iter().any(|(clip, seconds)| clip == mode.clip() && *seconds > 0.0)) {
            return;
        }
        let mode = if mode == UnitMode::Run && !k.clip_seconds.is_empty() && !k.clip_seconds.iter().any(|(c, _)| c == "run") { UnitMode::Walk } else { mode };
        if self.units[i].mode == mode && mode.looped() {
            return;
        }
        let dur = self.kinds[self.units[i].kind].clip_seconds(mode.clip());
        let u = &mut self.units[i];
        u.mode = mode;
        u.clip_t = 0.0;
        u.clip_dur = dur;
        u.cast = None;
        if matches!(mode, UnitMode::Attack1 | UnitMode::Attack2) {
            let (m, p) = (u.monstats.clone(), u.pos);
            self.push_event(id, m, UnitEventKind::AttackStarted { clip: mode.clip().into() }, p);
        }
    }

    /// Unit `id` starts its kind's skill `skill` (index into `skills`) at `target`: the skill's mode
    /// (SOURCE monstats `Sk<n>mode`, `AITACTICS_UseSequenceSkill`) restarts with `AttackStarted`, then `SkillStarted`.
    /// False (nothing changes) for a unit that is not live, a skill index out of range or a withheld skill (no mode).
    pub fn start_skill(&mut self, id: UnitId, skill: usize, level: i32, target: [f32; 3], target_unit: Option<UnitId>) -> bool {
        let Some(u) = self.units.iter().find(|u| u.id == id && u.live()) else { return false };
        let Some(s) = self.kinds[u.kind].skills.get(skill).cloned() else { return false };
        let Some(mode) = s.mode else { return false };
        self.set_mode(id, mode);
        let Some(u) = self.units.iter_mut().find(|u| u.id == id) else { return false };
        u.cast = Some(Cast { skill, level, target, target_unit });
        let (m, p) = (u.monstats.clone(), u.pos);
        self.push_event(id, m, UnitEventKind::SkillStarted { skill: s.skill, skill_id: s.skill_id, sequence: s.mode_cell, clip: mode.clip().into(), target }, p);
        true
    }
    /// The cast of `id` reached its action frame: emits `SkillAction` (with the cast's level) and returns
    /// the skill and the cast (the caller dispatches its srvdofunc). None outside a cast.
    pub fn skill_action(&mut self, id: UnitId) -> Option<(MonSkill, Cast)> {
        let u = self.units.iter().find(|u| u.id == id)?;
        let c = u.cast.clone()?;
        let s = self.kinds[u.kind].skills.get(c.skill)?.clone();
        let (m, p) = (u.monstats.clone(), u.pos);
        let missile = (!s.missile.is_empty()).then(|| s.missile.clone());
        self.push_event(id, m, UnitEventKind::SkillAction { skill: s.skill.clone(), skill_id: s.skill_id, srvdofunc: s.srvdofunc, missile, level: c.level, target: c.target }, p);
        Some((s, c))
    }

    /// resurrect SOURCE (classic reference D2MOO 2eef3a65 `SKILLS_SrvDo097_Resurrect`, `SKILLS_ResurrectUnit`,
    /// `MONSTERSPAWN_GetResurrectMode`): the corpse `target` (mode DD) gets its maximum life back, is live again with
    /// the no-experience flag (`UNITFLAG_NOXP`) and plays its kind's monstats2 `ResurrectMode` (S1: the `skill1` clip,
    /// then neutral; NU, unset, or a mode whose HD clip is not installed: neutral, HOST POLICY for the last). The
    /// caller checks the placement at the corpse first (`COLLISION_CheckAnyCollisionWithPattern`). Emits
    /// `Resurrected { by }`. Err = why nothing changed. UNRESOLVED: the classic shatter of a frozen kill (no corpse)
    /// is not modelled; a corpse in the registry can be raised.
    pub fn resurrect(&mut self, by: UnitId, target: UnitId) -> Result<UnitMode, &'static str> {
        let Some(i) = self.units.iter().position(|u| u.id == target) else { return Err("corpse gone") };
        if self.units[i].mode != UnitMode::Dead {
            return Err("target is not a corpse (mode DD)");
        }
        let k = &self.kinds[self.units[i].kind];
        let mode = match k.resurrect_mode {
            Some(m) if m.live() && (k.clip_seconds.is_empty() || k.clip_seconds.iter().any(|(c, _)| c == m.clip())) => m,
            _ => UnitMode::Neutral,
        };
        let u = &mut self.units[i];
        u.clear_conversion_on_raise();
        u.life_generation = crate::corpse::next_generation();
        u.slowed = None;
        u.hp = u.hp_max;
        u.hp256 = u.hp_max << 8;
        u.no_xp = true;
        u.corpse_age = 0.0;
        let (m, p) = (u.monstats.clone(), u.pos);
        self.set_mode(target, mode);
        self.push_event(target, m, UnitEventKind::Resurrected { by, mode: mode.token().into() }, p);
        Ok(mode)
    }

    /// The live unit `id` started fleeing from the dying unit `from` (one AI flee decision): emits
    /// `FleeStarted { from, sound17 }`. false (nothing emitted) when `id` is no live unit.
    /// Emits `LevelCleared { level }` on unit `id` (the last unit that died there, live or not). false
    /// (nothing emitted) when `id` is not in the registry.
    pub fn level_cleared(&mut self, id: UnitId, level: &str) -> bool {
        let Some(u) = self.units.iter().find(|u| u.id == id) else { return false };
        let (m, p) = (u.monstats.clone(), u.pos);
        self.push_event(id, m, UnitEventKind::LevelCleared { level: level.to_string() }, p);
        true
    }

    pub fn flee_started(&mut self, id: UnitId, from: UnitId, sound17: bool) -> bool {
        let Some(u) = self.units.iter().find(|u| u.id == id && u.live()) else { return false };
        let (m, p) = (u.monstats.clone(), u.pos);
        self.push_event(id, m, UnitEventKind::FleeStarted { from, sound17 }, p);
        true
    }

    /// The live unit `id` taunted (one AI pre-action): emits `Taunted`. false (nothing
    /// emitted) when `id` is no live unit.
    pub fn taunted(&mut self, id: UnitId) -> bool {
        let Some(u) = self.units.iter().find(|u| u.id == id && u.live()) else { return false };
        let (m, p) = (u.monstats.clone(), u.pos);
        self.push_event(id, m, UnitEventKind::Taunted, p);
        true
    }

    /// The attack of `id` reached its hit frame with the character in reach: emits
    /// `PlayerAttacked` (no hp change anywhere).
    pub fn player_attacked(&mut self, id: UnitId, direction: f32, melee: bool, target: [f32; 3]) {
        let Some(u) = self.units.iter().find(|u| u.id == id) else { return };
        let (m, p, clip) = (u.monstats.clone(), u.pos, u.mode.clip().to_string());
        self.player_attacks += 1;
        self.push_event(id, m, UnitEventKind::PlayerAttacked { attacker: id, direction, melee, clip, target }, p);
    }

    /// Deal `amount` damage from skill `skill` (skills.txt name) and optional missile
    /// (missiles.txt row). hp left: get-hit clip; hp 0: death clip, the unit leaves the live set.
    pub fn damage(&mut self, id: UnitId, amount: i32, skill: &str, missile: Option<&str>) -> UnitHitResult {
        self.damage_with_range(id, amount, skill, missile, None)
    }

    /// Apply a source-validated physical range with the same roll, ResDm and life path as other table hits.
    #[cfg(feature = "map-particles")]
    pub(crate) fn damage_physical_table(&mut self, id: UnitId, skill: &str, missile: Option<&str>, range256: [i32; 2]) -> UnitHitResult {
        if self.damage_tables.is_none() || range256[0] < 0 || range256[0] > range256[1] {
            return UnitHitResult::NoUnit;
        }
        // CL1.skill-52: an enchanted hero weapon hit carries the state's fire in the same packet.
        let ranges = match self.enchant_hit(skill, missile) {
            Some(hit) => StrikeRanges::PhysicalFire { physical256: range256, fire256: hit.fire256 },
            None => StrikeRanges::Element { elem: 0, range256 },
        };
        self.damage_with_contact(id, SKILL_DAMAGE, skill, missile, Some(ranges), missile.is_none(), |_, _| ())
    }

    /// CL1.skill-6: a pre-rolled missile hit whose physical part moved partly to magic (SrvDmg01); one hit event,
    /// ResDm and ResMa applied to their own part.
    #[cfg(feature = "map-particles")]
    pub(crate) fn damage_physical_magic(&mut self, id: UnitId, skill: &str, missile: Option<&str>, physical256: i32, magic256: i32) -> UnitHitResult {
        self.damage_physical_magic_fire(id, skill, missile, physical256, magic256, 0)
    }

    /// CL1.skill-52 (bow contact): [`Self::damage_physical_magic`] with the arrow's rolled Enchant fire
    /// ([`Self::enchant_missile_fire`]) in the same hit; ResFi on that part.
    #[cfg(feature = "map-particles")]
    pub(crate) fn damage_physical_magic_fire(&mut self, id: UnitId, skill: &str, missile: Option<&str>, physical256: i32, magic256: i32,
        fire256: i32) -> UnitHitResult
    {
        if self.damage_tables.is_none() || physical256 < 0 || magic256 < 0 || fire256 < 0
            || physical256.saturating_add(magic256).saturating_add(fire256) <= 0
        {
            return UnitHitResult::NoUnit;
        }
        self.damage_with_range(id, SKILL_DAMAGE, skill, missile, Some(StrikeRanges::PhysicalMagic { physical256, magic256, fire256 }))
    }

    /// CL1.skill-7: a pre-rolled missile hit (Fire Arrow: physical after SrvDmg01, the skill fire roll plus the moved
    /// part, with Enchant's missile fire range joined before that one roll); one hit event, ResDm and ResFi applied to
    /// their own part. No extra rolls (other item bonus stats on the missile are not ported).
    #[cfg(feature = "map-particles")]
    pub(crate) fn damage_physical_fire(&mut self, id: UnitId, skill: &str, missile: Option<&str>, physical256: i32, fire256: i32) -> UnitHitResult {
        if self.damage_tables.is_none() || physical256 < 0 || fire256 < 0 || physical256.saturating_add(fire256) <= 0 {
            return UnitHitResult::NoUnit;
        }
        self.damage_with_range(id, SKILL_DAMAGE, skill, missile,
            Some(StrikeRanges::PhysicalFire { physical256: [physical256; 2], fire256: [fire256; 2] }))
    }

    /// A direct physical, magic, fire, lightning or cold roll. Poison needs its separate duration path.
    #[cfg(feature = "map-particles")]
    pub(crate) fn damage_element_table(&mut self, id: UnitId, skill: &str, missile: Option<&str>,
        elem: usize, range256: [i32; 2]) -> UnitHitResult
    {
        if self.damage_tables.is_none() || elem >= 5 || range256[0] < 0 || range256[0] > range256[1] {
            return UnitHitResult::NoUnit;
        }
        self.damage_with_range(id, SKILL_DAMAGE, skill, missile, Some(StrikeRanges::Element { elem, range256 }))
    }

    /// One pre-rolled corpse explosion has the same base damage for every target. An outer-ring
    /// target can receive just the fire component. Resistance and hit/death events remain per target.
    #[cfg(feature = "map-particles")]
    pub(crate) fn corpse_blast_damage(&mut self, id: UnitId, physical: i32, fire: i32) -> UnitHitResult {
        self.damage_with_range(id, SKILL_DAMAGE, "Corpse Explosion", None,
            Some(StrikeRanges::PhysicalFire { physical256: [physical; 2], fire256: [fire; 2] }))
    }

    /// A single non-melee goboom packet keeps both original damage channels and its missile identity.
    #[cfg(feature = "map-viewer")]
    pub(crate) fn fire_golem_death_damage(&mut self, id: UnitId, missile: &str, physical: i32, fire: i32) -> UnitHitResult {
        self.damage_with_range(id, SKILL_DAMAGE, "FireGolem", Some(missile),
            Some(StrikeRanges::PhysicalFire { physical256: [physical; 2], fire256: [fire; 2] }))
    }

    /// One rolling contact or one terminal area packet. Each target applies its own resistances.
    #[cfg(feature = "map-particles")]
    pub(crate) fn damage_boulder(
        &mut self, targets: impl IntoIterator<Item = UnitId>, ranges: [[i32; 2]; 2],
    ) {
        const SKILL: &str = "Molten Boulder";
        const MISSILE: &str = "moltenboulder";
        if !self.damage_tables.as_ref().and_then(|tables| tables.missile(MISSILE)).is_some_and(|row| row.skill == SKILL)
            || ranges.iter().any(|&[min, max]| min <= 0 || min > max)
        {
            return;
        }
        let [physical, fire] = ranges.map(|range| roll_damage256(&mut self.damage_seed, range));
        for id in targets {
            self.damage_with_range(id, SKILL_DAMAGE, SKILL, Some(MISSILE),
                Some(StrikeRanges::PhysicalFire { physical256: [physical; 2], fire256: [fire; 2] }));
        }
    }

    /// A direct strike carries one physical roll and one fire roll into the same hit event.
    #[cfg(feature = "map-particles")]
    pub(crate) fn damage_fire_strike(&mut self, id: UnitId, skill: &str, physical256: [i32; 2], fire256: [i32; 2]) -> UnitHitResult {
        if self.damage_tables.is_none() || [physical256, fire256].into_iter().any(|[min, max]| min <= 0 || min > max) {
            return UnitHitResult::NoUnit;
        }
        // CL1.skill-52: Enchant's fire is a second roll added to the skill's own fire (SUNITDMG_RollDamageValueInRange).
        let fire256 = match self.enchant_hit(skill, None) {
            Some(hit) => {
                let extra = roll_damage256(&mut self.damage_seed, hit.fire256);
                fire256.map(|v| v.saturating_add(extra))
            }
            None => fire256,
        };
        self.damage_with_contact(id, SKILL_DAMAGE, skill, None,
            Some(StrikeRanges::PhysicalFire { physical256, fire256 }), true, |_, _| ())
    }

    /// Delivers one table poison missile hit whose callback carries an inherited absolute expiry.
    #[cfg(feature = "map-particles")]
    pub(crate) fn damage_poison_missile(&mut self, id: UnitId, row: &d2r_game::missile_collision::MissileRow, deadline: u64) -> UnitHitResult {
        if row.id != 516 || row.name != "rabiescontagion" || row.skill != "Rabies"
            || row.srv_hit_func != 53 || row.srv_dmg_func != 11
        {
            return UnitHitResult::NoUnit;
        }
        let Some(tables) = self.damage_tables.as_ref() else { return UnitHitResult::NoUnit };
        let Some(len) = i32::try_from(deadline.saturating_sub(self.frame)).ok().filter(|len| *len >= 10) else {
            return UnitHitResult::NoUnit;
        };
        let (skill, missile) = (row.skill.as_str(), row.name.as_str());
        if !tables.missile(missile).is_some_and(|damage| damage.skill == skill)
            || !tables.poison_len(skill, Some(missile)).is_some_and(|table_len| len <= table_len)
            || !matches!(tables.rule(skill, Some(missile)), DamageRule::Table { elem: 5, .. })
        {
            return UnitHitResult::NoUnit;
        }
        self.damage_with_range(id, SKILL_DAMAGE, skill, Some(missile), Some(StrikeRanges::PoisonDuration(len)))
    }

    fn damage_with_range(&mut self, id: UnitId, amount: i32, skill: &str, missile: Option<&str>, ranges: Option<StrikeRanges>) -> UnitHitResult {
        self.damage_with_contact(id, amount, skill, missile, ranges, false, |_, _| ())
    }

    /// Event 23 uses the direct physical component and the victim's remaining life
    /// at contact. Subsequent poison ticks and Health Link copies bypass this hook.
    #[cfg(feature = "map-viewer")]
    pub(crate) fn blood_golem_melee(&mut self, id: u64, range256: [i32; 2], drain: i32) -> i32 {
        if self.damage_tables.is_none() || range256[0] < 0 || range256[1] < range256[0] {
            return 0;
        }
        let drain = if self.curse_neutral(id) { 0 } else { drain };
        let mut drained = 0;
        self.damage_with_contact(id, SKILL_DAMAGE, "BloodGolem", None,
            Some(StrikeRanges::Element { elem: 0, range256 }), true, |damage, life| {
                drained = apply_ratio(damage, drain, 100).min(life).max(0);
            });
        drained
    }

    fn damage_with_contact(&mut self, id: UnitId, amount: i32, skill: &str, missile: Option<&str>,
        ranges: Option<StrikeRanges>, melee: bool, contact: impl FnOnce(i32, i32)) -> UnitHitResult {
        let Some(i) = self.units.iter().position(|u| u.id == id && u.player_target()) else { return UnitHitResult::NoUnit };
        if self.units[i].hp256 >> 8 != self.units[i].hp {
            self.units[i].hp256 = self.units[i].hp << 8;
        }
        // The table damage of the hit (or the amount); Static Field may skip the unit (no hit).
        // An explicit physical packet can share the skill name of a separate poison packet.
        // Only the latter delivers the first poison frame and installs the continuing rate.
        let pois_len = match &ranges {
            #[cfg(feature = "map-particles")]
            Some(StrikeRanges::Element { .. }) => None,
            #[cfg(feature = "map-particles")]
            Some(StrikeRanges::PhysicalMagic { .. }) => None,
            #[cfg(feature = "map-particles")]
            Some(StrikeRanges::PoisonDuration(len)) => Some(*len),
            #[cfg(feature = "map-particles")]
            Some(StrikeRanges::PoisonRange { frames, .. }) => Some(*frames),
            _ => self.damage_tables.as_ref().filter(|_| amount == SKILL_DAMAGE).and_then(|t| t.poison_len(skill, missile)),
        };
        let mut raw = [0; 6];
        let (damage, basis) = self.hit_damage256(i, amount, skill, missile, ranges, &mut raw);
        let Some(d) = damage else { return UnitHitResult::Hit { hp_left: self.units[i].hp } };
        if !self.health_links.is_empty() && raw.iter().any(|d| *d > 0) {
            self.share_health_link_damage(id, skill, missile, raw, pois_len, self.companion_attacker);
            if !self.units[i].live() { return UnitHitResult::Killed; }
        }
        let class = if basis == "table" {
            let resist = self.skill_resistances(&self.units[i], self.masteries_for(skill));
            self.hit_classes.resolve(skill, missile, std::array::from_fn(|n| apply_resist(raw[n], resist[n])))
        } else { None };
        self.units[i].last_hit_class = class;
        let flagged = missile.is_some_and(|m| self.damage_tables.as_ref().is_some_and(|t| t.missile_damage_event(m, skill)));
        if raw[0] > 0 && (melee || flagged) {
            self.life_tap_contact(id, apply_resist(raw[0], self.effective_resist(&self.units[i])[0]));
        }
        contact(d, self.units[i].hp256);
        self.apply_packet_damage(i, d, skill, missile, pois_len.map(|len| (d, len)), basis, true)
    }

    /// Poison Dagger rolls the skill's rate followed by the weapon damage. The first
    /// poison frame and physical strike resolve as one hit and only poison continues.
    #[cfg(feature = "map-particles")]
    pub(crate) fn damage_poison_strike(&mut self, id: UnitId, skill: &str, physical256: [i32; 2],
        poison_rate256: [i32; 2], poison_ticks: i32) -> UnitHitResult {
        if skill != "Poison Dagger" || self.damage_tables.is_none() || poison_ticks <= 0
            || [physical256, poison_rate256].iter().any(|r| r[0] < 0 || r[1] < r[0]) {
            return UnitHitResult::NoUnit;
        }
        let Some(i) = self.units.iter().position(|u| u.id == id && u.player_target()) else {
            return UnitHitResult::NoUnit;
        };
        if self.units[i].hp256 >> 8 != self.units[i].hp {
            self.units[i].hp256 = self.units[i].hp.saturating_mul(256);
        }
        let resist = self.effective_resist(&self.units[i]);
        let mut raw = [0; 6];
        raw[5] = roll_damage256(&mut self.damage_seed, poison_rate256);
        raw[0] = roll_damage256(&mut self.damage_seed, physical256);
        // CL1.skill-52: an enchanted strike adds its fire roll to the same hit.
        let enchant = self.enchant_hit(skill, None);
        raw[2] = enchant.map_or(0, |hit| roll_damage256(&mut self.damage_seed, hit.fire256));
        let poison = apply_resist(raw[5], resist[5]);
        let total = apply_resist(raw[0], resist[0]).saturating_add(poison).saturating_add(apply_resist(raw[2], resist[2]));
        self.share_health_link_damage(id, skill, None, raw, Some(poison_ticks), self.companion_attacker);
        if !self.units[i].live() { return UnitHitResult::Killed; }
        let key = match enchant {
            Some(hit) => format!("{skill} / -: physical + poison + fire {}..{} (1/256)", hit.fire256[0], hit.fire256[1]),
            None => format!("{skill} / -: physical + poison"),
        };
        let stats = self.damage_stats.entry(key).or_default();
        stats.0 += 1;
        stats.1 += i64::from(total);
        // This weapon strike does not supply the actor's weapon hit class to the registry.
        self.units[i].last_hit_class = None;
        self.life_tap_contact(id, apply_resist(raw[0], resist[0]));
        self.apply_packet_damage(i, total, skill, None, Some((poison, poison_ticks)), "physical + poison", true)
    }

    #[cfg(feature = "map-viewer")]
    pub(crate) fn companion_melee_contact(&mut self, id: u64, raw256: i32, base: Option<u8>, critical: bool) -> UnitHitResult {
        let Some(target) = self.unit(id) else { return UnitHitResult::NoUnit };
        self.companion_strike_packet(id, "Attack", raw256, self.effective_resist(target)[0], 0, base, critical)
    }

    /// The weapon packet enters the absorb event before resistance. BearSmite's
    /// start handler adds its separate bonus after the original weapon calculation.
    #[cfg(feature = "map-viewer")]
    pub(crate) fn companion_strike_packet(&mut self, id: u64, skill: &str, raw_phys256: i32,
        phys_resist: i32, post_resist_flat256: i32, base: Option<u8>, critical: bool) -> UnitHitResult {
        self.companion_rolled_packet(id, skill, 0, raw_phys256, phys_resist, post_resist_flat256, base, critical)
    }

    /// A stored melee attack with a physical and a fire part (SrcDam 128 caster fire stats,
    /// classic SUnitDmg.cpp 354-367). Both raw parts and both resistances were fixed when the
    /// attack was stored (AllocCombat), so one hit event carries their resisted sum.
    #[cfg(feature = "map-viewer")]
    pub(crate) fn stored_fire_strike(&mut self, id: u64, skill: &str, raw256: [i32; 2], resist: [i32; 2]) -> UnitHitResult {
        let Some(i) = self.units.iter().position(|u| u.id == id && u.targetable()) else { return UnitHitResult::NoUnit };
        let [physical, fire] = [0, 1].map(|k| apply_resist(raw256[k], resist[k]));
        if raw256.iter().any(|&raw| raw > 0) {
            self.share_health_link_damage(id, skill, None, [raw256[0], 0, raw256[1], 0, 0, 0], None, self.companion_attacker);
            if !self.units[i].live() { return UnitHitResult::Killed; }
        }
        self.units[i].last_hit_class = None;
        self.life_tap_contact(id, physical);
        self.apply_packet_damage(i, physical.saturating_add(fire), skill, None, None, "melee + fire", true)
    }

    /// A hostile hit on an owned monster. The absorb credit is clipped to the
    /// living recipient's maximum before the remaining mixed packet is deducted.
    #[cfg(feature = "map-viewer")]
    pub(crate) fn summon_fire_packet(&mut self, id: u64, missile: Option<&str>,
        raw_physical: i32, raw_fire: i32, absorb_pct: i32, max256: i32, base: Option<u8>, critical: bool) -> UnitHitResult {
        let Some(i) = self.units.iter().position(|u| u.id == id && u.targetable()) else { return UnitHitResult::NoUnit };
        let resist = self.effective_resist(&self.units[i]);
        let physical = apply_resist(raw_physical, resist[0]);
        let fire = apply_resist(raw_fire, resist[2]);
        let absorbed = apply_ratio(fire, absorb_pct.clamp(0, 40), 100);
        let residual = fire - absorbed;
        if raw_physical > 0 || raw_fire > 0 {
            self.share_health_link_damage(id, "Attack", missile, [raw_physical, 0, raw_fire, 0, 0, 0], None, self.companion_attacker);
            if !self.units[i].live() { return UnitHitResult::Killed; }
        }
        let part = crate::map_player_hit::ElemPart { etype: "fire".into(), dmg256: residual, len: 0 };
        self.units[i].last_hit_class = base.map(|class| crate::map_player_hit::hit_class(
            class as u32, critical, &[part], &mut self.hit_classes.rotation) as u8);
        let u = &mut self.units[i];
        if absorbed > 0 {
            u.hp256 = u.hp256.saturating_add(absorbed).min(max256);
            u.hp = u.hp256 >> 8;
        }
        if missile.is_none() { self.life_tap_contact(id, physical); }
        let damage = physical.saturating_add(residual);
        let recovery = damage >= 256 || self.is_stunned(id);
        self.apply_packet_damage(i, damage, "Attack", missile, None, "physical + fire", recovery)
    }

    #[cfg(feature = "map-viewer")]
    pub(crate) fn companion_magic_strike_packet(&mut self, id: u64, skill: &str,
        raw_magic256: i32, magic_resist: i32, base: Option<u8>, critical: bool) -> UnitHitResult {
        self.companion_rolled_packet(id, skill, 1, raw_magic256, magic_resist, 0, base, critical)
    }

    #[cfg(feature = "map-viewer")]
    fn companion_rolled_packet(&mut self, id: u64, skill: &str, channel: usize,
        raw256: i32, resist: i32, flat256: i32, base: Option<u8>, critical: bool) -> UnitHitResult {
        self.melee_packet(id, skill, channel, raw256, resist, flat256, |rotation| {
            base.map(|class| crate::map_player_hit::hit_class(class as u32, critical, &[], rotation) as u8)
        })
    }

    #[cfg(feature = "map-viewer")]
    pub(crate) fn melee_packet(&mut self, id: u64, skill: &str, channel: usize,
        raw256: i32, resist: i32, flat256: i32, hit_class: impl FnOnce(&mut u32) -> Option<u8>) -> UnitHitResult {
        self.rolled_packet(id, skill, channel, raw256, resist, flat256, hit_class, "melee", true)
    }

    #[cfg(feature = "map-viewer")]
    pub(crate) fn sanctuary_packet(&mut self, id: u64, raw256: i32, class: u8, recover: bool) -> UnitHitResult {
        let Some(target) = self.unit(id) else { return UnitHitResult::NoUnit };
        let resist = self.effective_resist(target)[1];
        self.rolled_packet(id, "Sanctuary", 1, raw256, resist, 0, |_| Some(class), "aura magic", recover)
    }

    /// Do66's elemental packet on one recipient: the resist of `channel` ([`RESIST_COLUMNS`]), the
    /// installed hit class and, for a soft hit (`recover` false), no get-hit.
    #[cfg(feature = "map-viewer")]
    pub(crate) fn aura_packet(&mut self, id: u64, skill: &str, channel: usize, raw256: i32, class: u8, recover: bool) -> UnitHitResult {
        let Some(target) = self.unit(id) else { return UnitHitResult::NoUnit };
        let resist = self.effective_resist(target)[channel];
        self.rolled_packet(id, skill, channel, raw256, resist, 0, |_| Some(class), "aura element", recover)
    }

    #[cfg(feature = "map-viewer")]
    fn rolled_packet(&mut self, id: u64, skill: &str, channel: usize,
        raw256: i32, resist: i32, flat256: i32, hit_class: impl FnOnce(&mut u32) -> Option<u8>,
        basis: &str, recover: bool) -> UnitHitResult {
        let Some(i) = self.units.iter().position(|u| u.id == id && u.targetable()) else { return UnitHitResult::NoUnit };
        let damage = apply_resist(raw256, resist).saturating_add(flat256);
        if raw256 > 0 {
            let mut original = [0; 6];
            original[channel] = raw256;
            self.share_health_link_damage(id, skill, None, original, None, self.companion_attacker);
            if !self.units[i].live() { return UnitHitResult::Killed; }
        }
        self.units[i].last_hit_class = hit_class(&mut self.hit_classes.rotation);
        if channel == 0 { self.life_tap_contact(id, damage); }
        self.apply_packet_damage(i, damage, skill, None, None, basis, recover)
    }

    /// Item stat 78 produces a soft physical hit which cannot trigger another absorb event.
    #[cfg(feature = "map-viewer")]
    pub(crate) fn iron_thorns(&mut self, id: u64, raw256: i32) -> UnitHitResult {
        let Some(i) = self.units.iter().position(|u| u.id == id && u.targetable()) else { return UnitHitResult::NoUnit };
        let u = &self.units[i];
        let damage = apply_resist(raw256, self.effective_resist(u)[0]);
        self.units[i].last_hit_class = None;
        self.apply_packet_damage(i, damage, "IronGolem", None, None, "item_attackertakesdamage", false)
    }

    /// One Thorns (103) retaliation packet: physical only, result flags 0x4021 (successful soft hit, no get-hit),
    /// hit class 0x8D, through the attacker's own physical resistance (SOURCE D2MOO 2eef3a65
    /// `SKILLS_ApplyThornsDamage` SkillPal.cpp 1578-1602 and `SKILLITEM_EventFunc06_AttackerTakesDamage`
    /// SkillItem.cpp 1024-1042 call `SUNITDMG_ExecuteEvents` with bMissile 1, which runs `CalculateTotalDamage`).
    #[cfg(feature = "map-viewer")]
    pub(crate) fn paladin_thorns(&mut self, id: u64, raw256: i32, basis: &str) -> UnitHitResult {
        let Some(i) = self.units.iter().position(|u| u.id == id && u.targetable()) else { return UnitHitResult::NoUnit };
        let damage = apply_resist(raw256, self.effective_resist(&self.units[i])[0]);
        self.units[i].last_hit_class = Some(crate::classfx::paladin_thorns::HIT_CLASS);
        self.apply_packet_damage(i, damage, "Thorns", None, None, basis, false)
    }

    fn apply_packet_damage(&mut self, i: usize, d: i32, skill: &str, missile: Option<&str>, poison: Option<(i32, i32)>, _basis: &str, recovery_allowed: bool) -> UnitHitResult {
        let id = self.units[i].id;
        // A hit routed to a `pois` row: `d` is its per-frame rate (`dwPoisDamage` after resist), which is part
        // of the hit's own damage total once (SOURCE `SUNITDMG_CalculateTotalDamage`, SUnitDmg.cpp 939) and then the
        // rate of the poison state (applied after the hp step, `SUNITDMG_ExecuteEvents` 1387).
        // SOURCE (the hp step of `SUNITDMG_ExecuteEvents`, D2Game SUnitDmg.cpp 1310-1318): below 1 whole hp counts as 0.
        let u = &mut self.units[i];
        #[cfg(feature = "map-particles")]
        let before = u.hp256;
        u.hp256 -= d.max(0);
        if u.hp256 < 256 {
            u.hp256 = 0;
        }
        u.hp = u.hp256 >> 8;
        #[cfg(feature = "map-particles")]
        if crate::classfx::sweep_on() {
            println!("906 classes health {}", serde_json::json!({
                "skill": skill, "missile": missile, "unit": id, "tick": self.frame,
                "before256": before, "after256": u.hp256, "basis": _basis,
            }));
        }
        let hp = self.units[i].hp;
        let missile = missile.map(str::to_string);
        let frozen = self.is_frozen(id);
        let stunned = self.is_stunned(id);
        let first_event = self.next_seq;
        let result = if hp <= 0 {
            self.kill(id, skill, missile);
            UnitHitResult::Killed
        } else {
            let (m, p) = (self.units[i].monstats.clone(), self.units[i].pos);
            if let Some((rate, len)) = poison {
                self.poison(id, rate, len, skill);
            }
            // poison SOURCE (`SUNITDMG_ShouldSkipHitRecovery`, SUnitDmg.cpp 2191-2194, after the freeze test and before
            // the rolls): a hit whose whole damage is poison skips the get-hit.
            let poison_only = poison.is_some_and(|(rate, _)| rate > 0 && rate == d);
            // With the tables installed the original threshold decides the get-hit clip.
            // A frozen unit never plays get-hit.
            // A hit with the get-hit flag on a stunned monster always
            // plays get-hit (`STATE_STUNNED || !SUNITDMG_ShouldSkipHitRecovery`): no threshold roll, frozen or not.
            let flag = match self.damage_tables.as_ref() {
                Some(t) if !self.get_hit_always => t.get_hit_flag(skill, missile.as_deref()),
                _ => true,
            };
            let get_hit = match self.damage_tables.as_ref() {
                _ if !recovery_allowed => false,
                _ if stunned => {
                    if flag {
                        self.stun_stats.stunned_get_hits += 1;
                    }
                    flag
                }
                _ if frozen => {
                    self.freeze_stats.frozen_hits += 1;
                    false
                }
                Some(t) if !self.get_hit_always => {
                    let mode = self.kinds.get(self.units[i].kind).map_or(true, |k| k.get_hit_mode);
                    t.get_hit_flag(skill, missile.as_deref()) && !poison_only && !skip_hit_recovery(&mut self.damage_seed, d.max(0), self.units[i].hp_max << 8, mode)
                }
                _ => true,
            };
            if get_hit {
                self.get_hits += 1;
                let u = &self.units[i];
                self.pre_get_hit.insert(id, (u.mode, u.clip_t, u.clip_dur, self.frame));
                self.set_mode(id, UnitMode::GetHit);
            } else {
                self.soft_hits += 1;
            }
            self.push_event(id, m, UnitEventKind::Hit { skill: skill.into(), missile }, p);
            if let Some(e) = self.events.back_mut() {
                e.get_hit = get_hit;
            }
            UnitHitResult::Hit { hp_left: hp }
        };
        // kill and the surviving-hit branch each end by recording the receiver's event.
        if let Some(event) = self.events.back_mut().filter(|e| e.seq >= first_event && e.id == id) {
            event.hit_class = self.units[i].last_hit_class;
        }
        result
    }

    /// The death of live unit `id` (hp 0 already): the death clip starts, the unit leaves the live set, `Died` is emitted.
    pub(crate) fn kill(&mut self, id: UnitId, skill: &str, missile: Option<String>) {
        self.health_links.remove(&id);
        let Some(i) = self.units.iter().position(|u| u.id == id && u.live()) else { return };
        self.units[i].hp = 0;
        self.units[i].hp256 = 0;
        let (m, p) = (self.units[i].monstats.clone(), self.units[i].pos);
        if self.is_frozen(id) {
            // The state stays on the dying unit.
            self.freeze_stats.died_frozen += 1;
            #[cfg(feature = "map-particles")]
            crate::map_particles::castapi::state::shatter::push_frozen_death(id, &m, p);
        }
        // stun / poison SOURCE (D2Game MonsterMode.cpp 966 `MONSTERMODE_StartDeath` calls D2Common D2States.cpp
        // `STATES_UpdateStayDeathFlags`, which clears every state without monstaydeath; states.txt `stunned` and `poison`
        // have none): both states go with the death.
        if self.stunned.remove(&id).is_some() {
            self.stun_stats.died_stunned += 1;
        }
        // CL1.skill-8: states.txt innersight has no monstaydeath either.
        self.monster_curses.remove(&id);
        self.inner_sight.remove(&id);
        self.hero_curses.forget(id);
        if self.poisoned.remove(&id).is_some() {
            self.poison_stats.died_poisoned += 1;
        }
        self.units[i].corpse_death = if self.is_frozen(id) { 0 } else { crate::corpse::next_generation() };
        self.set_mode(id, UnitMode::Death);
        self.killed += 1;
        self.push_event(id, m, UnitEventKind::Died { skill: skill.into(), missile }, p);
    }

    /// Life regeneration of every live unit for `dt` seconds, in whole 25 Hz server frames
    /// ([`regen_per_frame256`], capped at max life). Only with the damage tables installed (the one-hit
    /// switch has 1 hp units) and not with `regen_off`. poison SOURCE (`D2GAME_MONSTER_ApplyStatRegen`,
    /// MonsterMode.cpp 590-604: while a state with the states.txt `life` flag is on, the unit's base `STAT_HPREGEN` is
    /// taken out; `poison` has `life` 1): a poisoned unit does not regenerate (its poison ticks run in
    /// [`Self::step_frames`]). HOST POLICY: the regen frames of one call are skipped or taken as a whole, so a poison
    /// that ends inside a call of several frames gives those frames' regen (the viewer calls it every frame, at most 2
    /// to 3 server frames).
    pub fn regenerate(&mut self, dt: f32) {
        if self.damage_tables.is_none() || self.regen_off || !(dt > 0.0) {
            return;
        }
        self.regen_acc += dt as f64 * 25.0;
        let frames = self.regen_acc.floor();
        self.regen_acc -= frames;
        if frames < 1.0 {
            return;
        }
        let poisoned = &self.poisoned;
        for u in self.units.iter_mut().filter(|u| u.live() && !u.no_regen && !poisoned.contains_key(&u.id)) {
            let per = regen_per_frame256(u.hp_max, self.kinds.get(u.kind).map_or(0, |k| k.damage_regen));
            let max = u.hp_max << 8;
            if u.hp256 >> 8 != u.hp {
                u.hp256 = u.hp << 8;
            }
            // A unit below 1 whole hp (a poison tick leaves the fraction, SOURCE `nNewHp < 1` floor) still
            // regenerates; 0 does not (dead or dying).
            if per <= 0 || u.hp256 <= 0 || u.hp256 >= max {
                continue;
            }
            let new = (u.hp256 as i64 + per as i64 * frames as i64).min(max as i64) as i32;
            self.regen256 += (new - u.hp256) as i64;
            u.hp256 = new;
            u.hp = new >> 8;
        }
    }

    /// Advance the registry's 25 Hz game frame by `dt` (whole frames, the fraction carried) and thaw
    /// the units whose freeze expired (SOURCE `SUNITDMG_RemoveFreezeState`: the state goes off, the next AI think
    /// is monstats `aidel` frames later, 15 when not positive). A unit that died frozen keeps the state.
    pub fn step_frames(&mut self, dt: f32) {
        self.take_enchant_notes();
        let start = self.frame;
        if dt > 0.0 {
            self.frame_acc += dt as f64 * 25.0;
            let whole = self.frame_acc.floor();
            self.frame_acc -= whole;
            self.frame += whole as u64;
        }
        // The poison expiries and ticks of every server frame passed, in order.
        if self.frame != start && !self.health_links.is_empty() {
            self.health_links.retain(|_, link| link.until > self.frame);
        }
        if !self.poisoned.is_empty() {
            for f in start + 1..=self.frame {
                self.poison_frame(f);
            }
        }
        let frame = self.frame;
        if self.has_converted { self.expire_conversions(); }
        self.monster_curses.retain(|_, (state, _)| state.expire > frame);
        self.inner_sight.retain(|_, state| state.expire > frame);
        self.hero_curses.expire(frame);
        let due: Vec<UnitId> = self.frozen.iter().filter(|(_, e)| **e <= frame).map(|(id, _)| *id).collect();
        for id in due {
            let Some(u) = self.units.iter().find(|u| u.id == id) else {
                self.frozen.remove(&id);
                continue;
            };
            if !u.live() {
                continue;
            }
            let delay = self.kinds.get(u.kind).map_or(15, |k| if k.ai_delay > 0 { k.ai_delay } else { 15 });
            self.frozen.remove(&id);
            self.ai_wait.insert(id, frame + delay as u64);
            self.freeze_stats.thaws += 1;
        }
        // No AI change.
        let ended: Vec<UnitId> = self.stunned.iter().filter(|(_, e)| **e <= frame).map(|(id, _)| *id).collect();
        for id in ended {
            self.stunned.remove(&id);
            self.stun_stats.ends += 1;
        }
        self.ai_wait.retain(|_, w| *w > frame);
    }

    /// Put unit `id` (live, or dying from the same hit) in `STATE_FREEZE` for `frames` 25 Hz frames from
    /// [`Self::frame`]. SOURCE (classic reference D2MOO 2eef3a65 `SUNITDMG_ApplyFreezeState`, D2Game SUnitDmg.cpp
    /// 1663-1751): a unit already frozen keeps the later expire frame; the pending AI think moves to the thaw. The
    /// length rule (cold resist, `MonsterFreezeDivisor`, coldeffect >= 0, bosses) is collide's `freeze_outcome`.
    /// The source applies the state before the get-hit test of the same hit; here the hit came first, so a get-hit
    /// started by this hit (this or the previous frame) is taken back to the unit's former mode and clip time.
    /// Returns false when nothing was applied (no unit, no length, `freeze_off`).
    pub fn freeze(&mut self, id: UnitId, frames: i32) -> bool {
        if self.freeze_off || frames <= 0 {
            return false;
        }
        let Some(i) = self.units.iter().position(|u| u.id == id && !u.draw_held) else { return false };
        let exp = self.frame + frames as u64;
        let live = self.units[i].live();
        let cur = self.frozen.get(&id).copied().filter(|e| *e > self.frame || !live);
        if cur.is_some() {
            self.freeze_stats.refreshed += 1;
        }
        self.frozen.insert(id, cur.map_or(exp, |e| e.max(exp)));
        self.freeze_stats.freezes += 1;
        self.ai_wait.remove(&id);
        if !live {
            if cur.is_none() {
                self.freeze_stats.died_frozen += 1;
                #[cfg(feature = "map-particles")]
                {
                    let u = &self.units[i];
                    crate::map_particles::castapi::state::shatter::push_frozen_death(id, &u.monstats, u.pos);
                }
            }
            return true;
        }
        // A stunned unit plays the get-hit of the freezing hit (SOURCE SUnitDmg.cpp 2144: the stun test comes
        // before the hit recovery test, whose first test is the freeze), so nothing is taken back.
        if self.units[i].mode == UnitMode::GetHit && !self.is_stunned(id) {
            if let Some((mode, t, dur, _)) = self.pre_get_hit.get(&id).copied().filter(|p| p.3 + 1 >= self.frame) {
                let u = &mut self.units[i];
                u.mode = mode;
                u.clip_t = t;
                u.clip_dur = dur;
                self.get_hits = self.get_hits.saturating_sub(1);
                self.soft_hits += 1;
                self.freeze_stats.get_hits_taken_back += 1;
            }
        }
        true
    }

    /// Unit `id` has `STATE_FREEZE` now (a live unit before its expire frame, or a unit that died frozen).
    pub fn is_frozen(&self, id: UnitId) -> bool {
        self.frozen_until(id).is_some()
    }
    /// The expire frame ([`Self::frame`] clock) while unit `id` is frozen; `u64::MAX` for a dying unit or
    /// corpse that keeps the state (states.txt `freeze` monstaydeath 1); None when not frozen.
    pub fn frozen_until(&self, id: UnitId) -> Option<u64> {
        let e = *self.frozen.get(&id)?;
        let live = self.units.iter().find(|u| u.id == id)?.live();
        if !live {
            Some(u64::MAX)
        } else {
            (e > self.frame).then_some(e)
        }
    }
    /// A thawed unit still waits for its next AI think (monstats `aidel` frames after the thaw).
    pub fn ai_waiting(&self, id: UnitId) -> bool {
        self.ai_wait.get(&id).is_some_and(|w| *w > self.frame)
    }

    /// Put live unit `id` in `STATE_STUNNED` for `len` 25 Hz frames from [`Self::frame`], after the source
    /// rule [`stun_length`] (the viewer spawns no unique monster and no hireling: HOST POLICY, so no roll).
    /// SOURCE (classic reference D2MOO 2eef3a65 `SUNITDMG_ExecuteEvents`, D2Game SUnitDmg.cpp 1364-1381): a unit already
    /// stunned gets the new expire frame (`STATLIST_SetExpireFrame`; a shorter stun shortens it); a new state list
    /// otherwise. The stun is applied before the get-hit test of the same hit: call this before [`Self::damage`] (or
    /// use [`Self::damage_stun`]). Returns false when nothing was applied (no live unit, refused, `stun_off`).
    pub fn stun(&mut self, id: UnitId, len: i32) -> bool {
        if self.stun_off || len <= 0 {
            return false;
        }
        let Some(u) = self.units.iter().find(|u| u.id == id && u.targetable()) else { return false };
        let kind = self.kinds.get(u.kind);
        let Some(frames) = stun_length(len, false, kind.is_some_and(|k| k.boss), kind.map_or(1.0, |k| k.velocity), false, 0) else {
            self.stun_stats.refused += 1;
            return false;
        };
        if self.is_stunned(id) {
            self.stun_stats.refreshed += 1;
        }
        self.stunned.insert(id, self.frame + frames as u64);
        self.stun_stats.stuns += 1;
        true
    }
    /// One hit that carries a stun length: the stun first, then the damage (the source order).
    pub fn damage_stun(&mut self, id: UnitId, amount: i32, skill: &str, missile: Option<&str>, stun_len: i32) -> UnitHitResult {
        self.stun(id, stun_len);
        self.damage(id, amount, skill, missile)
    }
    /// Unit `id` is stunned now (a live unit before its expire frame).
    pub fn is_stunned(&self, id: UnitId) -> bool {
        self.stunned_until(id).is_some()
    }
    /// The expire frame ([`Self::frame`] clock) while unit `id` is stunned; None otherwise.
    pub fn stunned_until(&self, id: UnitId) -> Option<u64> {
        let e = *self.stunned.get(&id)?;
        (e > self.frame && self.units.iter().any(|u| u.id == id && u.live())).then_some(e)
    }

    /// Classic SKILLS_ApplyStateEffect uses one curse list. Rank comparison only applies
    /// when skill and state match. Equal rank refreshes the existing activation.
    pub(crate) fn apply_monster_curse(&mut self, id: UnitId, state: MonsterCurse) -> Option<bool> {
        self.apply_monster_curse_stats(id, state, CurseStats::default())
    }

    pub(crate) fn apply_monster_curse_stats(&mut self, id: UnitId, mut state: MonsterCurse, mut stats: CurseStats) -> Option<bool> {
        if state.rank <= 0 || state.expire <= self.frame || !self.unit(id).is_some_and(Unit::targetable) {
            return None;
        }
        let active = self.monster_curse(id);
        if active.is_some_and(|old| old.kind == MonsterCurseKind::Attract && old.kind != state.kind) {
            return None;
        }
        let previous = active.filter(|old| old.kind == state.kind);
        if previous.is_some_and(|old| old.rank > state.rank) {
            return None;
        }
        let refresh = previous.filter(|old| old.rank == state.rank);
        if let Some(old) = refresh {
            state.began = old.began;
        }
        let u = self.unit(id)?;
        let uncursed = self.uncursed_resist(u);
        for (i, delta) in stats.resist_delta.iter_mut().enumerate() {
            if *delta < 0 && uncursed[i] >= 100 {
                *delta /= 5;
            }
        }
        self.monster_curses.insert(id, (state, stats));
        self.hero_curses.events.remove(&id);
        Some(refresh.is_none())
    }

    pub(crate) fn monster_curse(&self, id: UnitId) -> Option<MonsterCurse> {
        self.monster_curses.get(&id).filter(|(state, _)| state.expire > self.frame).map(|(state, _)| *state)
    }

    pub(crate) fn battle_cry(&self, id: UnitId) -> Option<MonsterCurse> {
        self.monster_curse(id).filter(|state| state.kind == MonsterCurseKind::BattleCry)
    }

    pub(crate) fn clear_monster_curse(&mut self, kind: MonsterCurseKind) -> usize {
        let count = self.monster_curses.len();
        for (&id, (state, _)) in &self.monster_curses {
            if state.kind == kind {
                self.hero_curses.clear_state(id, kind);
            }
        }
        self.monster_curses.retain(|_, (state, _)| state.kind != kind);
        count - self.monster_curses.len()
    }

    /// CL1.skill-8 (SKILLS_ApplyStateEffect, the state's own list): an equal rank refreshes the expire, a lower rank is
    /// refused, a higher rank replaces. Some(true) new or replaced, Some(false) refreshed, None refused.
    pub(crate) fn apply_inner_sight(&mut self, id: UnitId, state: InnerSight) -> Option<bool> {
        if state.rank <= 0 || state.expire <= self.frame || !self.unit(id).is_some_and(Unit::targetable) {
            return None;
        }
        let previous = self.inner_sight(id);
        if previous.is_some_and(|old| old.rank > state.rank) {
            return None;
        }
        self.inner_sight.insert(id, state);
        Some(previous.is_none_or(|old| old.rank != state.rank))
    }

    pub(crate) fn inner_sight(&self, id: UnitId) -> Option<InnerSight> {
        self.inner_sight.get(&id).filter(|state| state.expire > self.frame).copied()
    }

    pub(crate) fn battle_cry_defense(&self, id: UnitId, base: i32) -> i32 {
        // CL1.skill-8: UNITS_GetDefense sums the armorclass stat lists (Inner Sight's -edmn) before the percent.
        let base = base.saturating_add(self.inner_sight(id).map_or(0, |state| state.armorclass));
        let armor_pct = self.monster_curse(id).map_or(0, |state| state.armor_pct);
        // UNITS_GetDefense applies the percentage's signed change to the magnitude of base defense.
        let change = i64::from(base).abs() * i64::from(armor_pct) / 100;
        (i64::from(base) + change).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }

    pub(crate) fn monster_curse_damage_pct(&self, id: UnitId) -> i32 {
        self.monster_curse(id).map_or(0, |state| state.damage_pct)
    }

    pub(crate) fn curse_stats(&self, id: UnitId) -> CurseStats {
        self.monster_curses.get(&id).filter(|(s, _)| s.expire > self.frame).map(|(_, stats)| *stats).unwrap_or_default()
    }

    fn uncursed_resist(&self, unit: &Unit) -> [i32; 6] {
        let base = self.kinds[unit.kind].resist;
        let values = std::array::from_fn(|i| base[i].saturating_add(unit.resist_add[i]));
        #[cfg(feature = "map-viewer")]
        let values = unit.resistance_auras.as_ref().map_or(values, |auras| auras.apply(values, unit.life_generation, self.frame));
        values
    }

    pub(crate) fn effective_resist(&self, unit: &Unit) -> [i32; 6] {
        let uncursed = self.uncursed_resist(unit);
        let delta = self.curse_stats(unit.id).resist_delta;
        std::array::from_fn(|i| uncursed[i].saturating_add(delta[i]))
    }
    /// The AI think of a stunned unit. SOURCE (D2Game AiThink.cpp 17573-17577
    /// `AITHINK_ExecuteMonsterAiTick`, AiTactics.cpp 253-276 `AITACTICS_IdleInNeutralMode` / `AITACTICS_Idle`): the unit
    /// goes to neutral (from walk) and the next AI think is 3 frames later.
    pub fn idle_stunned(&mut self, id: UnitId) {
        self.set_mode(id, UnitMode::Neutral);
        self.ai_wait.insert(id, self.frame + 3);
        self.stun_stats.idle_thinks += 1;
    }

    /// Put live unit `id` in `STATE_POISON`: it loses `rate256` (1/256 hp) per 25 Hz frame until the expire
    /// frame [`Self::frame`] + `len`. SOURCE (classic reference D2MOO 2eef3a65 `SUNITDMG_ApplyPoisonDamage`, D2Game
    /// SUnitDmg.cpp 1472-1515):
    /// - nothing when the rate or the length is not positive;
    /// - a unit already poisoned takes the new rate and the new expire frame (a shorter one too) when the new rate is at
    ///   least the running one; a weaker poison changes nothing (`-STAT_HPREGEN <= nPoisonDamage`);
    /// - otherwise a new state list (`STAT_HPREGEN = -rate`, expire frame, `STATE_POISON` on).
    ///
    /// The ticks ([`Self::step_frames`]) run on the frames after the hit up to the frame before the expire frame: the
    /// `EVENTTYPE_REMOVESTATE` timer of the expire frame was queued at the hit and runs before that frame's
    /// `EVENTTYPE_STATREGEN` timer, which is re-queued one frame ahead every frame (D2Game Event.cpp `EVENT_ScheduleTimer`
    /// appends to the frame's list, `EVENT_ExecuteEventsImpl` runs it head first; SUnitDmg.cpp 1397-1401 re-queues the
    /// regen after the hit). With the one frame of rate inside the hit's own damage, a poison deals `len` x `rate`.
    /// The caller's hit deals that one frame (the table route of [`Self::damage`] does it). Returns false when nothing
    /// changed (no live unit, no rate or length, weaker than the running poison, `poison_off`).
    pub fn poison(&mut self, id: UnitId, rate256: i32, len: i32, skill: &str) -> bool {
        if self.poison_off || rate256 <= 0 || len <= 0 || !self.units.iter().any(|u| u.id == id && u.targetable()) {
            return false;
        }
        let until = self.frame + len as u64;
        match self.poisoned.get_mut(&id) {
            Some(p) if p.rate256 <= rate256 => {
                *p = Poison { rate256, until, skill: skill.into() };
                self.poison_stats.replaced += 1;
                true
            }
            Some(_) => {
                self.poison_stats.weaker_kept += 1;
                false
            }
            None => {
                self.poisoned.insert(id, Poison { rate256, until, skill: skill.into() });
                self.poison_stats.applied += 1;
                true
            }
        }
    }

    /// One server frame `f` of the poison states: first the states whose expire frame is `f` go
    /// (`EVENTTYPE_REMOVESTATE`, `STATLIST_UpdateStatListsExpiration`: expire frame <= now), then every poisoned live unit
    /// loses its rate. SOURCE (`D2GAME_MONSTER_ApplyStatRegen`, MonsterMode.cpp 590-688): new life = life +
    /// `STAT_HPREGEN` (the base regen taken out by the `life` state flag), below 1 (1/256 hp) it is 0, and at 0 the
    /// unit is killed (`SUNITDMG_KillMonster`, credited to the poison's owner). The regen and remove-state events also
    /// run while the unit is frozen (`MONSTERMODE_EventHandler`, MonsterMode.cpp 2193-2207) and nothing in them looks at
    /// the stun. HOST POLICY: the town test (a negative regen under 1 hp stops in town) is not needed: no monster spawns
    /// in a town here.
    fn poison_frame(&mut self, f: u64) {
        let ended: Vec<UnitId> = self.poisoned.iter().filter(|(_, p)| p.until <= f).map(|(id, _)| *id).collect();
        for id in ended {
            self.poisoned.remove(&id);
            self.poison_stats.ends += 1;
        }
        let ids: Vec<UnitId> = self.poisoned.keys().copied().collect();
        for id in ids {
            let Some(i) = self.units.iter().position(|u| u.id == id && u.live()) else {
                self.poisoned.remove(&id);
                continue;
            };
            let rate = self.poisoned[&id].rate256;
            let frozen = self.frozen.get(&id).is_some_and(|e| *e > f);
            let u = &mut self.units[i];
            if u.hp256 >> 8 != u.hp {
                u.hp256 = u.hp << 8;
            }
            let old = u.hp256;
            let new = if old - rate < 1 { 0 } else { old - rate };
            u.hp256 = new;
            u.hp = new >> 8;
            self.poison_stats.ticks += 1;
            self.poison_stats.tick_damage256 += (old - new) as i64;
            #[cfg(feature = "map-particles")]
            if self.poisoned[&id].skill == "Rabies" && crate::classfx::sweep_on() {
                println!("906 classes rabies poison tick {}", serde_json::json!({
                    "unit": id, "tick": f, "rate256": rate, "before256": old, "after256": new,
                }));
            }
            if frozen {
                self.poison_stats.frozen_ticks += 1;
            }
            if new == 0 {
                // The state goes with the death (see [`Self::kill`]); counted as a poison kill, not as a death by a hit.
                let skill = self.poisoned.remove(&id).map(|p| p.skill).unwrap_or_default();
                self.poison_stats.kills += 1;
                self.kill(id, &skill, None);
            }
        }
    }

    /// Unit `id` is poisoned now (a live unit before its expire frame).
    pub fn is_poisoned(&self, id: UnitId) -> bool {
        self.poisoned_until(id).is_some()
    }
    /// The expire frame ([`Self::frame`] clock) while unit `id` is poisoned; None otherwise.
    pub fn poisoned_until(&self, id: UnitId) -> Option<u64> {
        self.poison_of(id).map(|p| p.until)
    }
    /// The poison state of unit `id` (rate, expire frame, skill) while it is poisoned.
    pub fn poison_of(&self, id: UnitId) -> Option<&Poison> {
        let p = self.poisoned.get(&id)?;
        (p.until > self.frame && self.units.iter().any(|u| u.id == id && u.live())).then_some(p)
    }

    /// Advance every unit's clip clock by `dt`. Ended one-shot clips: GetHit and attacks return
    /// to Neutral (the AI picks the next mode), Death becomes Dead (corpse).
    pub fn advance(&mut self, dt: f32) {
        self.advance_rated(dt, &|_| 1.0);
    }
    /// [`Self::advance`] with a per-unit clip rate (chill: a chilled unit's clips run at (100 + coldeffect) %).
    pub fn advance_rated(&mut self, dt: f32, rate: &dyn Fn(&Unit) -> f32) {
        let mut ended = Vec::new();
        let (frozen, frame) = (&self.frozen, self.frame);
        for u in &mut self.units {
            // freeze (the native freeze gate holds frame and path advance except in the
            // death modes): a frozen live unit's clip does not advance; the death clip of a frozen unit plays.
            let held = u.live() && frozen.get(&u.id).is_some_and(|e| *e > frame);
            if !held {
                let playback = if u.mode == UnitMode::Block {
                    u.clip_dur * 25.0 / self.kinds[u.kind].block_recovery_ticks.max(1) as f32
                } else {
                    rate(u)
                };
                u.clip_t += dt * playback;
            }
            if u.mode == UnitMode::Dead {
                u.corpse_age += dt;
            }
            if u.mode.looped() {
                if u.clip_dur > 0.0 {
                    u.clip_t %= u.clip_dur;
                }
            } else if u.clip_t >= u.clip_dur {
                ended.push((u.id, u.mode));
            }
        }
        for (id, mode) in ended {
            // The end of the KB clip starts GH. Every kind that
            // can enter KB has mGH (`MONSTERMODE_StartKnockback`); the sand leaper exception (an AI think 15 / 45 frames
            // later instead) is not spawned by the viewer (`map_knockback::after_knockback`).
            let next = match mode {
                UnitMode::Death => UnitMode::Dead,
                UnitMode::Knockback => UnitMode::GetHit,
                _ => UnitMode::Neutral,
            };
            self.set_mode(id, next);
            // A one-shot clip that ends in
            // neutral while the unit is stunned and no AI think is pending puts the next AI think 45 frames out.
            if next == UnitMode::Neutral && self.is_stunned(id) && !self.ai_waiting(id) {
                self.ai_wait.insert(id, self.frame + 45);
                self.stun_stats.neutral_waits += 1;
            }
        }
    }

    /// A renderer is present (`on`): every unit spawned from now on starts held until it is drawn.
    /// `on` false: nothing is held and the units act at once (CPU tests, no renderer, `D2R_MONSTER_DRAW_HOLD=0`).
    pub fn hold_new(&mut self, on: bool) {
        self.hold_new = on;
        if !on {
            self.units.iter_mut().for_each(|u| u.draw_held = false);
        }
    }

    /// The renderer's verdict of one stage. Every unit of `seen` (the units that stage was given) is
    /// released, then the units of `held` (seen, not drawn for a frame-side reason) are held. Units spawned after the
    /// stage's snapshot stay held until a stage sees them. Returns the units held now.
    pub fn set_draw_held(&mut self, seen: &[UnitId], held: &[UnitId]) -> usize {
        if self.hold_new {
            let seen: std::collections::HashSet<UnitId> = seen.iter().copied().collect();
            let held: std::collections::HashSet<UnitId> = held.iter().copied().collect();
            for u in &mut self.units {
                if held.contains(&u.id) {
                    u.draw_held = true;
                } else if seen.contains(&u.id) {
                    u.draw_held = false;
                }
            }
        }
        self.draw_held_count()
    }

    /// True while the unit waits for its first draw.
    pub fn draw_held(&self, id: UnitId) -> bool {
        self.units.iter().any(|u| u.id == id && u.draw_held)
    }

    /// The number of live units held for their first draw.
    pub fn draw_held_count(&self) -> usize {
        self.units.iter().filter(|u| u.live() && u.draw_held).count()
    }

    /// Live units whose collision disc touches the circle (`pos`, `r`) on the ground plane.
    /// Units not drawn yet are skipped ([`Unit::targetable`]).
    pub fn units_in_radius(&self, pos: [f32; 3], r: f32) -> Vec<Unit> {
        self.units.iter().filter(|u| u.player_target() && u.dist_xz(pos) <= r + u.radius_hd).cloned().collect()
    }

    /// First live unit hit by a disc of `radius` moving from `from` to `to` (ground plane), with
    /// the contact point on the segment (y interpolated). Missiles call this per step.
    pub fn segment_hit(&self, from: [f32; 3], to: [f32; 3], radius: f32) -> Option<(UnitId, [f32; 3])> {
        let d = [to[0] - from[0], to[2] - from[2]];
        let len2 = d[0] * d[0] + d[1] * d[1];
        let mut best: Option<(f32, UnitId)> = None;
        for u in self.units.iter().filter(|u| u.player_target()) {
            let rr = u.radius_hd + radius;
            let f = [from[0] - u.pos[0], from[2] - u.pos[2]];
            let c = f[0] * f[0] + f[1] * f[1] - rr * rr;
            let t = if c <= 0.0 {
                0.0
            } else if len2 <= 0.0 {
                continue;
            } else {
                let b = f[0] * d[0] + f[1] * d[1];
                let disc = b * b - len2 * c;
                if b >= 0.0 || disc < 0.0 {
                    continue;
                }
                let t = (-b - disc.sqrt()) / len2;
                if t > 1.0 {
                    continue;
                }
                t
            };
            if best.map_or(true, |(bt, _)| t < bt) {
                best = Some((t, u.id));
            }
        }
        best.map(|(t, id)| (id, [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t, from[2] + (to[2] - from[2]) * t]))
    }

    /// Up to `n` live units nearest to `pos` within `max_range` (centre distance), nearest first,
    /// skipping ids in `exclude` (Chain Lightning hops).
    pub fn nearest_units(&self, pos: [f32; 3], n: usize, max_range: f32, exclude: &[UnitId]) -> Vec<Unit> {
        let mut v: Vec<(f32, &Unit)> = self.units.iter().filter(|u| u.player_target() && !exclude.contains(&u.id)).map(|u| (u.dist_xz(pos), u)).filter(|(d, _)| *d <= max_range).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
        v.into_iter().take(n).map(|(_, u)| u.clone()).collect()
    }

    /// Events with `seq > *cursor`, oldest first; advances the cursor (one cursor per consumer).
    pub fn events_since(&self, cursor: &mut u64) -> Vec<UnitEvent> {
        let out: Vec<UnitEvent> = self.events.iter().filter(|e| e.seq > *cursor).cloned().collect();
        if let Some(e) = out.last() {
            *cursor = e.seq;
        }
        out
    }

    /// Current clip of every unit still animating (live, dying, corpse).
    pub fn clips(&self) -> Vec<UnitClip> {
        self.units
            .iter()
            .map(|u| UnitClip {
                id: u.id,
                monstats: u.monstats.clone(),
                hd_dir: self.kinds[u.kind].hd_dir.clone(),
                clip: u.mode.clip().into(),
                t: u.clip_t,
                dur: u.clip_dur,
                looped: u.mode.looped(),
                world: u.pos,
            })
            .collect()
    }
}

/// The viewer's registry.
static UNITS: Mutex<UnitRegistry> = Mutex::new(UnitRegistry::new());

/// Run `f` on the global registry (poisoned lock recovered: the data stays usable).
pub fn with_units<R>(f: impl FnOnce(&mut UnitRegistry) -> R) -> R {
    let hitch_span = d2r_assets::hitch::span("monster units registry lock wait"); // Kept only when >= 1 ms
    let mut g = UNITS.lock().unwrap_or_else(|e| e.into_inner());
    drop(hitch_span);
    f(&mut g)
}

/// Live units touching the circle (`pos`, `r`).
pub fn units_in_radius(pos: [f32; 3], r: f32) -> Vec<Unit> {
    with_units(|u| u.units_in_radius(pos, r))
}
/// First live unit on the swept disc `from` -> `to` of `radius`, with the contact point.
pub fn segment_hit(from: [f32; 3], to: [f32; 3], radius: f32) -> Option<(UnitId, [f32; 3])> {
    with_units(|u| u.segment_hit(from, to, radius))
}
/// Damage a live unit (get-hit or death queued). Use [`SKILL_DAMAGE`] as `amount`.
pub fn damage(id: UnitId, amount: i32, skill: &str, missile: Option<&str>) -> UnitHitResult {
    with_units(|u| u.damage(id, amount, skill, missile))
}
/// Unit events after `cursor` (start at 0; each consumer keeps its own cursor).
pub fn take_unit_events(cursor: &mut u64) -> Vec<UnitEvent> {
    with_units(|u| u.events_since(cursor))
}
/// Up to `n` nearest live units within `max_range`, skipping `exclude`.
pub fn nearest_units(pos: [f32; 3], n: usize, max_range: f32, exclude: &[UnitId]) -> Vec<Unit> {
    with_units(|u| u.nearest_units(pos, n, max_range, exclude))
}
/// Current clip of each unit (live, dying, corpse); a unit missing from the list was removed.
pub fn unit_clips() -> Vec<UnitClip> {
    let clips = with_units(|u| u.clips());
    #[cfg(feature = "map-viewer")]
    let clips = {
        let mut combined = clips;
        combined.extend(crate::map_cows::companions::ROSTER.lock().unwrap_or_else(|e|e.into_inner()).clips());
        combined
    };
    clips
}
/// Copy of a unit by id.
pub fn unit(id: UnitId) -> Option<Unit> {
    with_units(|u| u.unit(id).cloned())
}
/// Live units (copies).
pub fn live_units() -> Vec<Unit> {
    with_units(|u| u.units().iter().filter(|x| x.live()).cloned().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battle_cry_reduces_effective_defense_refreshes_and_naturally_expires() {
        let mut registry = UnitRegistry::new();
        let kind = registry.add_kind(UnitKind::hell_bovine());
        let unit = registry.spawn(kind, [0.; 3], 0.);
        let hp256 = registry.unit(unit).unwrap().hp256;
        let curse = MonsterCurse { kind: MonsterCurseKind::BattleCry, rank: 20, began: 0, expire: 12, armor_pct: -88, damage_pct: -44 };
        assert_eq!(registry.apply_monster_curse(unit, curse), Some(true));
        assert_eq!(registry.battle_cry_defense(unit, 147), 18);
        assert_eq!(registry.battle_cry_defense(unit, -25), -47);
        assert_eq!(registry.monster_curse_damage_pct(unit), -44);
        registry.step_frames(0.4);
        assert_eq!(registry.apply_monster_curse(unit, MonsterCurse { rank: 19, ..curse }), None);
        assert_eq!(registry.apply_monster_curse(unit, MonsterCurse { began: 10, expire: 20, ..curse }), Some(false));
        assert_eq!(registry.battle_cry(unit).unwrap().began, 0);
        registry.step_frames(0.2);
        assert_eq!(registry.battle_cry_defense(unit, 147), 18);
        registry.step_frames(0.3);
        assert_eq!(registry.battle_cry_defense(unit, 147), 147);
        assert_eq!(registry.monster_curse_damage_pct(unit), 0);
        assert_eq!(registry.unit(unit).unwrap().hp256, hp256);
        assert!(registry.monster_curses.is_empty());
    }

    #[test]
    fn supported_monster_curses_replace_cross_kind_and_compare_rank_within_kind() {
        let mut registry = UnitRegistry::new();
        let kind = registry.add_kind(UnitKind::hell_bovine());
        let id = registry.spawn(kind, [0.; 3], 0.);
        let hp = registry.unit(id).unwrap().hp256;
        let battle = MonsterCurse { kind: MonsterCurseKind::BattleCry, rank: 20, began: 0,
            expire: 1440, armor_pct: -88, damage_pct: -44 };
        let weaken = MonsterCurse { kind: MonsterCurseKind::Weaken, rank: 1, began: 0,
            expire: 350, armor_pct: 0, damage_pct: -33 };
        assert_eq!(registry.apply_monster_curse(id, battle), Some(true));
        assert_eq!(registry.apply_monster_curse(id, weaken), Some(true));
        assert_eq!(registry.monster_curse_damage_pct(id), -33);
        assert_eq!(registry.battle_cry_defense(id, 147), 147);
        assert_eq!(registry.battle_cry(id), None);
        assert_eq!(registry.apply_monster_curse(id, MonsterCurse {
            rank: 20, expire: 1490, damage_pct: -52, ..weaken
        }), Some(true));
        assert_eq!(registry.apply_monster_curse(id, weaken), None);
        assert_eq!(registry.monster_curse_damage_pct(id), -52);
        assert_eq!(registry.apply_monster_curse(id, battle), Some(true));
        assert_eq!(registry.monster_curse_damage_pct(id), -44);
        assert_eq!(registry.battle_cry_defense(id, 147), 18);
        assert_eq!(registry.unit(id).unwrap().hp256, hp);
    }

    #[test]
    #[cfg(feature = "map-particles")]
    fn poison_dagger_curse_mitigates_one_initial_hit_and_only_poison_continues() {
        let mut registry = UnitRegistry::new();
        let mut kind = UnitKind::blank("target", "");
        kind.hp_range = [100; 2];
        kind.resist = [100, 0, 0, 0, 0, 50];
        let index = registry.add_kind(kind);
        let id = registry.spawn(index, [0.; 3], 0.);
        registry.set_damage_tables(Some(DamageTables { level: 1, ..Default::default() }), D2Seed::for_unit(3, 1));
        let curse = MonsterCurse { kind: MonsterCurseKind::AmplifyDamage, rank: 1, began: 0,
            expire: 50, armor_pct: 0, damage_pct: 0 };
        let payload = CurseStats { resist_delta: [-100, 0, 0, 0, 0, 0], ..Default::default() };
        assert_eq!(registry.apply_monster_curse_stats(id, curse, payload), Some(true));
        assert_eq!(registry.effective_resist(registry.unit(id).unwrap())[0], 80);
        let hits = registry.get_hits + registry.soft_hits;
        assert_eq!(registry.damage_poison_strike(id, "Poison Dagger", [2560; 2], [512; 2], 20),
            UnitHitResult::Hit { hp_left: 97 });
        assert_eq!(registry.get_hits + registry.soft_hits - hits, 1);
        assert_eq!(registry.poison_of(id).unwrap().rate256, 256);
        registry.step_frames(0.05);
        assert_eq!(registry.unit(id).unwrap().hp, 96);
        registry.unit_mut(id).unwrap().hp = 1;
        assert_eq!(registry.damage_poison_strike(id, "Poison Dagger", [2560; 2], [512; 2], 20), UnitHitResult::Killed);
        assert!(registry.poison_of(id).is_none());
        assert_eq!(registry.damage_poison_strike(id, "Poison Dagger", [2560; 2], [512; 2], 20), UnitHitResult::NoUnit);
    }

    /// The classic ratio helper and the hp roll.
    #[test]
    fn hp_roll_matches_the_classic_reference() {
        // Hell Bovine Normal: monstats minHP 133 / maxHP 285 at monlvl level 28 HP 120 %.
        assert_eq!(apply_ratio(120, 133, 100), 159);
        assert_eq!(apply_ratio(120, 285, 100), 342);
        assert_eq!(apply_ratio(7, 3, 100), 0, "integer division");
        assert_eq!(apply_ratio(5, 0x2_0000, 100), 5 * (0x2_0000 / 100), "large multiplier branch");
        assert_eq!(apply_ratio(0x20_0000, 3, 100), 3 * (0x20_0000 / 100), "large value branch");
        assert_eq!(apply_ratio(5, 7, 0), 0);
        let mut s = D2Seed { lo: 12345, hi: 678 };
        let mut t = s;
        let hp = roll_hp(&mut s, [159, 342], 0);
        assert_eq!(hp, 159 + t.roll_limited(342 - 159 + 1) as i32);
        assert_eq!(s, t, "one roll consumed");
        for i in 0..200u64 {
            let mut s = D2Seed::for_unit(3101, i);
            let hp = roll_hp(&mut s, [159, 342], 0);
            assert!((159..=342).contains(&hp), "{hp}");
        }
        let mut s = D2Seed { lo: 1, hi: 2 };
        let t0 = s;
        assert_eq!(roll_hp(&mut s, [1, 1], 0), 1, "one-hit range");
        assert_ne!(s, t0, "a count of 1 still consumes a roll (SEED_RollLimitedRandomNumber)");
        assert_eq!(player_count_hp_bonus(1), 0);
        assert_eq!(player_count_hp_bonus(2), 50);
        assert_eq!(player_count_hp_bonus(9), 350);
        assert_eq!(roll_hp(&mut D2Seed { lo: 0, hi: 0 }, [100, 100], 50), 150);
        assert_eq!(roll_hp(&mut D2Seed { lo: 0, hi: 0 }, [1 << 23, 1 << 23], 0), (1 << 23) - 1, "cap");
    }

    fn reg() -> (UnitRegistry, usize) {
        let mut r = UnitRegistry::new();
        let k = r.add_kind(UnitKind::hell_bovine());
        (r, k)
    }

    /// The class rides on the unit and on every event, also on `Removed` after the unit left.
    #[test]
    fn unit_class_on_events() {
        let (mut r, k) = reg();
        let a = r.spawn(k, [0.0; 3], 0.0);
        let b = r.spawn_class(k, [10.0, 0.0, 0.0], 0.0, UnitClass::SuperUnique(39));
        assert_eq!((r.unit(a).unwrap().class, r.unit(b).unwrap().class), (UnitClass::Normal, UnitClass::SuperUnique(39)));
        assert!(r.remove(b));
        let ev: Vec<_> = r.events.iter().filter(|e| e.id == b).map(|e| (e.kind.clone(), e.class)).collect();
        assert!(ev.iter().all(|(_, c)| *c == UnitClass::SuperUnique(39)) && ev.len() == 2, "{ev:?}");
        assert_eq!((UnitClass::Normal.type_flags(), UnitClass::SuperUnique(0).type_flags(), UnitClass::Minion.type_flags()), (0, 2, 0x10));
    }

    /// Run mode (path / sound): RN plays clip `run` where the kind has it, else WL (walk clip); a
    /// kind without loaded clips (CPU) keeps RN. Looped like walk.
    #[test]
    fn run_mode_falls_back_to_walk() {
        let mut r = UnitRegistry::new();
        let mut cow = UnitKind::hell_bovine();
        cow.clip_seconds = vec![("walk".into(), 0.9), ("neutral".into(), 1.0)];
        let mut dark = UnitKind::hell_bovine();
        dark.monstats = "corruptrogue1".into();
        dark.clip_seconds = vec![("walk".into(), 0.9), ("run".into(), 0.6)];
        let mut bare = UnitKind::hell_bovine();
        bare.monstats = "zombie1".into();
        bare.clip_seconds.clear();
        let (kc, kd, kt) = (r.add_kind(cow), r.add_kind(dark), r.add_kind(bare));
        let (a, b, c) = (r.spawn(kc, [0.0; 3], 0.0), r.spawn(kd, [10.0, 0.0, 0.0], 0.0), r.spawn(kt, [20.0, 0.0, 0.0], 0.0));
        for id in [a, b, c] {
            r.set_mode(id, UnitMode::Run);
        }
        assert_eq!(r.unit(a).unwrap().mode, UnitMode::Walk);
        assert_eq!(r.unit(b).unwrap().mode, UnitMode::Run);
        assert!((r.unit(b).unwrap().clip_dur - 0.6).abs() < 1e-6);
        assert_eq!(r.unit(c).unwrap().mode, UnitMode::Run);
        assert!(UnitMode::Run.looped() && UnitMode::Run.live());
        assert_eq!((UnitMode::Run.token(), UnitMode::Run.clip()), ("RN", "run"));
    }

    /// The classic range test in sub-tiles. Hell Bovine (SizeX 2, MeleeRng 2) against a
    /// player (size 2): along an axis in range up to 4 sub-tiles, not at 5; the offset (2, 5) of the
    /// sorclight holds is out of range. A small monster (SizeX 1, MeleeRng 0): up to 3 along an axis.
    #[test]
    fn melee_range_matches_the_classic_reference() {
        let axis = |size: u32, rng: u32| (0..20).take_while(|dx| in_melee_range([0, 0], [*dx, 0], size, PLAYER_SIZE, rng, 0)).last().unwrap();
        assert_eq!(axis(2, 2), 4, "cow: axis reach 4 sub-tiles");
        assert_eq!(axis(1, 0), 3, "small monster: axis reach 3 sub-tiles");
        assert_eq!(axis(3, 1), 4, "big monster, MeleeRng 1");
        assert!(!in_melee_range([0, 0], [2, 5], 2, PLAYER_SIZE, 2, 0), "sorclight offset (2,5)");
        assert!(in_melee_range([0, 0], [3, 3], 2, PLAYER_SIZE, 2, 0));
        assert!(in_melee_range([0, 0], [4, 2], 2, PLAYER_SIZE, 2, 0));
        assert!(!in_melee_range([0, 0], [4, 3], 2, PLAYER_SIZE, 2, 0));
        // symmetric in the offset sign
        assert!(in_melee_range([10, 10], [6, 8], 2, PLAYER_SIZE, 2, 0));
        // far branch: offsets minus (1 + 1), then 2 x larger + smaller
        assert_eq!(unit_distance([9, 0], 2, 2), 14);
        assert_eq!(unit_distance([9, 4], 2, 2), 16);
        assert_eq!(unit_distance([1, 1], 2, 2), 0);
        assert_eq!(unit_distance([3, 0], 1, 2), 1);
        // every cell inside a level-1 Static Field (radius 5 cells, d2 <= 25) is reachable by a cow in range
        let k = UnitKind::hell_bovine();
        assert!(k.in_melee_range([108.9, 200.5], [100.5, 200.5], PLAYER_SIZE), "4 cells east");
        assert!(!k.in_melee_range([110.5, 200.5], [100.5, 200.5], PLAYER_SIZE), "5 cells east");
        assert!(k.melee_arrive_hd() < 4.0 * HD_PER_SUBTILE);
    }

    #[test]
    fn radius_and_reach_from_tables() {
        let k = UnitKind::hell_bovine();
        assert_eq!(k.radius_hd, 3.0);
        assert_eq!(k.melee_arrive_hd(), 6.0);
    }

    #[test]
    fn flee_started_emits_one_event_for_a_live_unit() {
        let (mut r, k) = reg();
        let a = r.spawn(k, [10.0, 0.0, 10.0], 0.0);
        let d = r.spawn(k, [12.0, 0.0, 10.0], 0.0);
        let mut cur = 0;
        r.events_since(&mut cur);
        assert!(r.flee_started(a, d, true));
        let ev = r.events_since(&mut cur);
        assert_eq!(ev.len(), 1);
        assert_eq!((ev[0].id, ev[0].kind.clone(), ev[0].world), (a, UnitEventKind::FleeStarted { from: d, sound17: true }, [10.0, 0.0, 10.0]));
        // A dying unit does not flee.
        assert_eq!(r.damage(a, 1_000_000, "test", None), UnitHitResult::Killed);
        r.events_since(&mut cur);
        assert!(!r.flee_started(a, d, false));
        assert!(r.events_since(&mut cur).is_empty());
    }

    /// A taunt is one event of a live unit; a dead unit does not taunt.
    #[test]
    fn taunted_emits_one_event_for_a_live_unit() {
        let (mut r, k) = reg();
        let a = r.spawn(k, [10.0, 0.0, 10.0], 0.0);
        let mut cur = 0;
        r.events_since(&mut cur);
        assert!(r.taunted(a));
        let ev = r.events_since(&mut cur);
        assert_eq!((ev.len(), ev[0].id, ev[0].kind.clone()), (1, a, UnitEventKind::Taunted));
        assert_eq!(r.damage(a, 1_000_000, "test", None), UnitHitResult::Killed);
        r.events_since(&mut cur);
        assert!(!r.taunted(a));
        assert!(r.events_since(&mut cur).is_empty());
    }

    #[test]
    fn damage_kills_one_hp_unit_and_emits_events() {
        let (mut r, k) = reg();
        let id = r.spawn(k, [10.0, 0.0, 10.0], 0.0);
        let mut cur = 0;
        assert!(matches!(r.events_since(&mut cur)[0].kind, UnitEventKind::Spawned));
        assert_eq!(r.damage(id, SKILL_DAMAGE, "Fire Bolt", Some("firebolt")), UnitHitResult::Killed);
        assert_eq!(r.unit(id).unwrap().mode, UnitMode::Death);
        assert_eq!(r.damage(id, 1, "Fire Bolt", None), UnitHitResult::NoUnit);
        let ev = r.events_since(&mut cur);
        assert_eq!(ev.len(), 1);
        assert!(matches!(&ev[0].kind, UnitEventKind::Died { missile: Some(m), .. } if m == "firebolt"));
        assert!(r.events_since(&mut cur).is_empty());
        assert_eq!(r.live_count(), 0);
        assert_eq!(r.killed, 1);
        r.advance(1.2);
        assert_eq!(r.unit(id).unwrap().mode, UnitMode::Dead);
    }

    #[cfg(feature = "map-particles")]
    #[test]
    fn fire_strike_rolls_and_resists_each_component_before_one_hit() {
        let mut registry = UnitRegistry::new();
        let mut kind = UnitKind::blank("fire-strike-test", "");
        kind.hp_range = [100, 100];
        kind.resist = [25, 0, 75, 0, 0, 0];
        let kind = registry.add_kind(kind);
        let id = registry.spawn(kind, [0.; 3], 0.);
        registry.unit_mut(id).unwrap().resist_add[0] = 15;
        let seed = D2Seed { lo: 71, hi: 91 };
        registry.set_damage_tables(Some(DamageTables { level: 20, ..Default::default() }), seed);
        let physical = [2 << 8, 6 << 8];
        let fire = [15 << 8, 25 << 8];
        let mut cursor = 0;
        registry.events_since(&mut cursor);
        assert_eq!(registry.damage_fire_strike(id + 1, "Fire Claws", physical, fire), UnitHitResult::NoUnit);
        assert_eq!(registry.damage_fire_strike(id, "Fire Claws", physical, [9, 1]), UnitHitResult::NoUnit);
        assert_eq!(registry.damage_seed, seed);
        assert!(registry.events_since(&mut cursor).is_empty());

        let mut expected_seed = seed;
        let expected = apply_resist(roll_damage256(&mut expected_seed, physical), 40)
            + apply_resist(roll_damage256(&mut expected_seed, fire), 75);
        let life = (100 << 8) - expected;
        assert_eq!(registry.damage_fire_strike(id, "Fire Claws", physical, fire), UnitHitResult::Hit { hp_left: life >> 8 });
        assert_eq!(registry.unit(id).unwrap().hp256, life);
        let events = registry.events_since(&mut cursor);
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0].kind, UnitEventKind::Hit { skill, missile: None } if skill == "Fire Claws"));
    }

    #[cfg(feature = "map-particles")]
    #[test]
    fn last_hit_class_uses_the_resolved_hit_and_survives_death() {
        let mut reg = UnitRegistry::new();
        let mut kind = UnitKind::blank("zombie1", "");
        kind.hp_range = [12, 12];
        let k = reg.add_kind(kind);
        let id = reg.spawn(k, [10., 0., 10.], 0.);
        reg.set_damage_tables(Some(DamageTables::default()), D2Seed::for_unit(1, id));
        reg.set_hit_class_tables(b"skill\tHitClass\nFire Bolt\t\n", b"Missile\tHitClass\n");
        assert_eq!(reg.unit(id).unwrap().last_hit_class, None);
        reg.damage_element_table(id, "Fire Bolt", None, 2, [256; 2]);
        assert_eq!(reg.unit(id).unwrap().last_hit_class, Some(0x2d));
        reg.damage(id, 1, "unclassified hit", None);
        assert_eq!(reg.unit(id).unwrap().last_hit_class, None);
        reg.damage_element_table(id, "Fire Bolt", None, 2, [4096; 2]);
        assert_eq!(reg.unit(id).unwrap().last_hit_class, Some(0x2d));
        assert!(!reg.unit(id).unwrap().live());
        assert_eq!(reg.damage(id, 5, "unknown", None), UnitHitResult::NoUnit);
        assert_eq!(reg.unit(id).unwrap().last_hit_class, Some(0x2d));
    }

    #[test]
    fn hit_class_tables_preserve_explicit_missile_and_absent_source() {
        let mut t = HitClassTables::default();
        t.missiles = HitClassTables::read(b"Missile\tHitClass\nchargedbolt\t64\n", "Missile");
        assert_eq!(t.resolve("Charged Bolt", Some("chargedbolt"), [0, 0, 0, 1024, 0, 0]), Some(0x40));
        assert_eq!(t.resolve("unknown", None, [0, 0, 1024, 0, 0, 0]), None);
        t.skills = HitClassTables::read(b"skill\tHitClass\tSrcDam\nFire Claws\t\t128\n", "skill");
        assert_eq!(t.resolve("Fire Claws", None, [256, 0, 256, 0, 0, 0]), None);
    }

    #[cfg(feature = "map-particles")]
    #[test]
    fn rabies_physical_and_poison_packets_resist_separately_and_tick_once_per_frame() {
        let mut r = UnitRegistry::new();
        let mut kind = UnitKind::blank("rabies-test", "");
        kind.hp_range = [100, 100];
        kind.resist = [25, 0, 0, 0, 0, 50];
        let kind = r.add_kind(kind);
        let id = r.spawn(kind, [0.; 3], 0.);
        let row = SkillDamageRow {
            skill: "Rabies".into(), etype: "pois".into(), e_min: 200, e_max: 200, e_len: 5,
            ..Default::default()
        };
        r.set_damage_tables(Some(DamageTables { level: 1, skills: vec![row], ..Default::default() }), D2Seed::for_unit(0, 0));
        let before = r.unit(id).unwrap().hp256;
        r.damage_physical_table(id, "Rabies", None, [1024; 2]);
        assert_eq!(r.unit(id).unwrap().hp256, before - 768);
        assert!(!r.is_poisoned(id));

        r.damage(id, SKILL_DAMAGE, "Rabies", None);
        let poison = r.poison_of(id).unwrap();
        assert_eq!((poison.rate256, poison.until), (100, 5));
        assert_eq!(r.unit(id).unwrap().hp256, before - 768 - 100);
        r.step_frames(0.05);
        assert_eq!(r.unit(id).unwrap().hp256, before - 768 - 200);
        r.step_frames(0.15);
        assert_eq!(r.frame, 5);
        assert!(!r.is_poisoned(id));
        assert_eq!(r.unit(id).unwrap().hp256, before - 768 - 500);
        assert_eq!((r.poison_stats.ticks, r.poison_stats.tick_damage256), (4, 400));

        let lethal = r.spawn(kind, [1., 0., 0.], 0.);
        r.unit_mut(lethal).unwrap().hp = 1;
        assert_eq!(r.damage(lethal, SKILL_DAMAGE, "Rabies", None), UnitHitResult::Killed);
        r.step_frames(0.2);
        assert!(!r.is_poisoned(lethal));
        assert_eq!(r.poison_stats.ticks, 4);
    }

    #[test]
    fn get_hit_returns_to_neutral() {
        let (mut r, k) = reg();
        let id = r.spawn(k, [0.0; 3], 0.0);
        r.unit_mut(id).unwrap().hp = 2;
        assert_eq!(r.damage(id, 1, "Charged Bolt", None), UnitHitResult::Hit { hp_left: 1 });
        assert_eq!(r.unit(id).unwrap().mode, UnitMode::GetHit);
        r.advance(0.5);
        assert_eq!(r.unit(id).unwrap().mode, UnitMode::Neutral);
    }

    /// The classic table split, seed roll and per-slot component roll.
    #[test]
    fn component_rule_matches_the_classic_reference() {
        // DATATBLS_MonStats2CompositLinker: stop at an empty token or one longer than 4 characters.
        assert_eq!(component_choices("hal,pax,btx"), ["hal", "pax", "btx"]);
        assert_eq!(component_choices("lit"), ["lit"]);
        // The installed text form quotes a list cell
        assert_eq!(component_choices("\"hal,pax,btx\""), ["hal", "pax", "btx"]);
        assert!(component_choices("").is_empty());
        assert_eq!(component_choices("a,,b"), ["a"]);
        assert_eq!(component_choices("a,toolong,b"), ["a"]);
        assert_eq!(component_choices(&vec!["x"; 20].join(",")).len(), 12);
        // SEED_RollRandomNumber: hi + 0x6AC690C5 * lo, the 64-bit result is the new (lo, hi).
        let mut s = D2Seed { lo: 1, hi: 666 };
        assert_eq!(s.roll(), 666 + 0x6AC6_90C5);
        assert_eq!(s, D2Seed { lo: 666 + 0x6AC6_90C5, hi: 0 });
        let v = 0x6AC6_90C5u64 * (666 + 0x6AC6_90C5);
        assert_eq!(s.roll(), v);
        // count 0: no roll; count 1: a roll that returns 0; count 3: (u32)roll % 3.
        let mut a = D2Seed { lo: 7, hi: 9 };
        let b0 = a;
        assert_eq!(a.roll_limited(0), 0);
        assert_eq!(a, b0, "count 0 consumes nothing");
        assert_eq!(a.roll_limited(1), 0);
        assert_ne!(a, b0, "count 1 consumes a roll");
        let mut c = D2Seed { lo: 7, hi: 9 };
        let r = c.roll();
        let mut d = D2Seed { lo: 7, hi: 9 };
        assert_eq!(d.roll_limited(3), (r as u32) % 3);
        assert_eq!(D2Seed { lo: 7, hi: 9 }.roll_limited(4), (r as u32) & 3);
        // MONSTER_SetComponents per-slot branch for Hell Bovine (TRv lit, RHv hal,pax,btx): two rolls,
        // TR (count 1) then RH (count 3); every other slot 0.
        let k = UnitKind::hell_bovine();
        let mut e = D2Seed { lo: 11, hi: 13 };
        let comps = roll_components(&mut e, &k.components);
        let mut f = D2Seed { lo: 11, hi: 13 };
        f.roll();
        let rh = (f.roll() as u32) % 3;
        assert_eq!(e, f, "exactly two rolls");
        assert_eq!(comps[COMPONENT_RH] as u32, rh);
        assert!(comps.iter().enumerate().all(|(i, c)| i == COMPONENT_RH || *c == 0));
        // the HOST seed (map seed, unit id) spreads the three weapons over units
        let mut seen = [0u32; 3];
        for id in 1..=300u64 {
            let c = roll_components(&mut D2Seed::for_unit(3101, id), &k.components);
            seen[c[COMPONENT_RH] as usize] += 1;
        }
        assert!(seen.iter().all(|n| *n > 60), "{seen:?}");
        assert_eq!(roll_components(&mut D2Seed::for_unit(3101, 5), &k.components), roll_components(&mut D2Seed::for_unit(3101, 5), &k.components));
        let mut r = UnitRegistry::new();
        let ki = r.add_kind(k.clone());
        let id = r.spawn(ki, [0.0; 3], 0.0);
        r.unit_mut(id).unwrap().components[COMPONENT_RH] = 2;
        assert_eq!(r.unit(id).unwrap().component_code(r.kind(ki), COMPONENT_RH), Some("btx"));
        assert_eq!(r.unit(id).unwrap().component_code(r.kind(ki), 0), None);
    }

    #[test]
    fn segment_hit_takes_first_contact() {
        let (mut r, k) = reg();
        let far = r.spawn(k, [20.0, 0.0, 0.0], 0.0);
        let near = r.spawn(k, [10.0, 0.0, 0.0], 0.0);
        let (id, p) = r.segment_hit([0.0, 1.0, 0.0], [30.0, 1.0, 0.0], 0.5).unwrap();
        assert_eq!(id, near);
        assert!((p[0] - 6.5).abs() < 1e-4, "{p:?}");
        assert!(r.segment_hit([0.0, 1.0, 5.0], [30.0, 1.0, 5.0], 0.5).is_none());
        r.damage(near, 1, "x", None);
        assert_eq!(r.segment_hit([0.0, 1.0, 0.0], [30.0, 1.0, 0.0], 0.5).unwrap().0, far);
        // Starting inside a disc is an immediate hit.
        assert_eq!(r.segment_hit([20.0, 0.0, 1.0], [21.0, 0.0, 1.0], 0.0).unwrap().0, far);
    }

    #[test]
    fn nearest_and_radius_queries() {
        let (mut r, k) = reg();
        let a = r.spawn(k, [5.0, 0.0, 0.0], 0.0);
        let b = r.spawn(k, [10.0, 0.0, 0.0], 0.0);
        let _c = r.spawn(k, [50.0, 0.0, 0.0], 0.0);
        let n = r.nearest_units([0.0; 3], 5, 20.0, &[]);
        assert_eq!(n.iter().map(|u| u.id).collect::<Vec<_>>(), vec![a, b]);
        let n = r.nearest_units([0.0; 3], 5, 20.0, &[a]);
        assert_eq!(n.iter().map(|u| u.id).collect::<Vec<_>>(), vec![b]);
        assert_eq!(r.units_in_radius([0.0; 3], 3.0).len(), 1);
    }

    #[test]
    fn attack_start_event_and_clips() {
        let (mut r, k) = reg();
        let id = r.spawn(k, [0.0; 3], 0.0);
        let mut cur = 0;
        r.events_since(&mut cur);
        r.set_mode(id, UnitMode::Attack2);
        let ev = r.events_since(&mut cur);
        assert!(matches!(&ev[0].kind, UnitEventKind::AttackStarted { clip } if clip == "attack2"));
        let c = &r.clips()[0];
        assert_eq!((c.clip.as_str(), c.hd_dir.as_str(), c.looped), ("attack2", "hellbovine", false));
        assert!(r.remove(id));
        assert!(matches!(r.events_since(&mut cur)[0].kind, UnitEventKind::Removed));
    }
}

#[cfg(test)]
mod kinds_tests {
    use super::*;

    /// One stored Sacrifice
    /// strike is one `Hit` event on its target with the resisted sum of both stored parts (resistances changed after
    /// storage do not apply). A lethal one takes the ordinary kill: one `Died`, no `Hit`, and the dead unit is no
    /// target. A unit playing the Fallen S2 keeps its clip export (sound_i reads `skill2` from t = 0).
    #[cfg(feature = "map-viewer")]
    #[test]
    fn stored_fire_strike_is_one_target_event() {
        let mut reg = UnitRegistry::new();
        let mut k = UnitKind::blank("fallen1", "fallen1");
        (k.skill2_mode, k.clip_seconds) = (true, vec![("neutral".into(), 1.0), ("skill2".into(), 0.9333334)]);
        let kind = reg.add_kind(k);
        let id = reg.spawn(kind, [41.0, 0.0, 41.0], 0.0);
        let full = 1000 * 256;
        {
            let u = reg.unit_mut(id).unwrap();
            (u.hp_max, u.hp, u.hp256) = (1000, 1000, full);
            u.resist_add = [100; 6];
        }
        reg.set_mode(id, UnitMode::Skill2);
        let mut cursor = 0;
        let _ = reg.events_since(&mut cursor);
        let count = |events: &[UnitEvent]| (
            events.iter().filter(|e| e.id == id && matches!(e.kind, UnitEventKind::Hit { .. })).count(),
            events.iter().filter(|e| e.id == id && matches!(e.kind, UnitEventKind::Died { .. })).count(),
        );
        let (raw, resist) = ([3001, 1537], [25, 50]);
        let dealt = apply_resist(raw[0], resist[0]) + apply_resist(raw[1], resist[1]);
        assert!(matches!(reg.stored_fire_strike(id, "Sacrifice", raw, resist), UnitHitResult::Hit { .. }));
        assert_eq!(count(&reg.events_since(&mut cursor)), (1, 0), "one target event for both stored parts");
        assert_eq!(reg.unit(id).unwrap().hp256, full - dealt);
        let c = reg.clips().into_iter().find(|c| c.id == id).expect("clip export");
        assert!(c.clip != "skill2" || c.t == 0.0, "a hit does not advance the S2 clip time");
        assert!(matches!(reg.stored_fire_strike(id, "Sacrifice", [full, 0], [0, 0]), UnitHitResult::Killed));
        assert_eq!(count(&reg.events_since(&mut cursor)), (0, 1), "the ordinary kill: one Died");
        assert!(matches!(reg.stored_fire_strike(id, "Sacrifice", raw, resist), UnitHitResult::NoUnit));
        assert!(reg.events_since(&mut cursor).is_empty());
    }

    /// fallens21160 (M1): S2 is the one-shot `skill2` clip; a kind plays it only with mS2 and the clip loaded.
    #[test]
    fn skill2_is_a_one_shot_clip_of_ms2_kinds() {
        assert_eq!((UnitMode::Skill2.token(), UnitMode::Skill2.clip(), UnitMode::Skill2.looped()), ("S2", "skill2", false));
        let mut k = UnitKind::hell_bovine();
        k.clip_seconds = vec![("neutral".into(), 1.0), ("skill2".into(), 0.9333334)];
        assert!(!k.skill2_clip(), "no mS2");
        k.skill2_mode = true;
        assert!(k.skill2_clip());
        let mut without = k.clone();
        without.clip_seconds.retain(|(c, _)| c != "skill2");
        assert!(!without.skill2_clip(), "no loaded clip");
        let mut reg = UnitRegistry::new();
        let kind = reg.add_kind(k);
        let id = reg.spawn_class(kind, [0.0; 3], 0.0, UnitClass::Normal);
        reg.set_mode(id, UnitMode::Skill2);
        assert_eq!(reg.unit(id).unwrap().mode, UnitMode::Skill2);
        // Audio dispatches monsounds Skill<n> on a clip named `skill<n>` starting at 0.
        let c = reg.clips().into_iter().find(|c| c.id == id).expect("clip export");
        assert_eq!((c.clip.as_str(), c.t, c.looped), ("skill2", 0.0, false), "S2 entry as audio reads it");
        assert_eq!(c.clip.strip_prefix("skill"), Some("2"));
        reg.advance_rated(0.5, &|_| 1.0);
        assert_eq!(reg.unit(id).unwrap().mode, UnitMode::Skill2, "still playing at 0.5 s of 0.933 s");
        reg.advance_rated(0.5, &|_| 1.0);
        assert_eq!(reg.unit(id).unwrap().mode, UnitMode::Neutral, "one-shot: neutral after the clip");
    }

    fn record(name: &str, frames: u32, speed: i32, tagged: Option<usize>) -> Vec<u8> {
        let mut r = vec![0u8; 160];
        r[..name.len()].copy_from_slice(name.as_bytes());
        r[8..12].copy_from_slice(&frames.to_le_bytes());
        r[12..16].copy_from_slice(&speed.to_le_bytes());
        if let Some(t) = tagged {
            r[16 + t] = 1;
        }
        r
    }
    /// An AnimData file with the given records in their hash buckets.
    fn animdata(records: &[(&str, u32, i32, Option<usize>)]) -> Vec<u8> {
        let mut out = vec![];
        for bucket in 0..256usize {
            let mine: Vec<_> = records.iter().filter(|r| r.0.bytes().fold(0u8, |h, b| h.wrapping_add(b)) as usize == bucket).collect();
            out.extend((mine.len() as u32).to_le_bytes());
            for r in mine {
                out.extend(record(r.0, r.1, r.2, r.3));
            }
        }
        out
    }

    /// kinds: AnimData buckets, keys and the first tagged frame (SOURCE DATATBLS_GetAnimDataInfo).
    #[test]
    fn animdata_records_and_hit_frames() {
        let bytes = animdata(&[("ECA1HTH", 19, 256, Some(9)), ("ECA2HTH", 19, 256, Some(8)), ("FAA1HTH", 15, 256, None)]);
        let r = animdata_records(&bytes).unwrap();
        assert_eq!(r["ECA1HTH"], AnimDataRecord { frames: 19, speed: 256, first_tagged: 9 });
        assert_eq!(r["FAA1HTH"].first_tagged, 0, "no flag: 0");
        assert_eq!(animdata_key("ec", UnitMode::Attack1, "hth"), "ECA1HTH");
        let cow = UnitKind::hell_bovine();
        let (hits, missing) = hit_frames_from_animdata(&cow, &r);
        assert_eq!(hits, [("attack1".to_string(), 9, 19), ("attack2".to_string(), 8, 19)]);
        assert!(missing.is_empty());
        // The cow's AnimData rows are the hit frames it carried before (wiki source values).
        for h in &hits {
            assert!(cow.hit_frames.contains(h), "{h:?} vs {:?}", cow.hit_frames);
        }
        let mut fa = UnitKind::blank("fallen1", "fallen1");
        fa.code = "FA".into();
        let (hits, missing) = hit_frames_from_animdata(&fa, &r);
        assert_eq!((hits.len(), missing.len()), (1, 1));
        // Trailing bytes: a different format.
        let mut bad = bytes.clone();
        bad.push(0);
        assert!(animdata_records(&bad).is_err());
    }

    /// kinds: the region pick removes each pick, keeps only isSpawn kinds, and honours NumMon / 13.
    #[test]
    fn region_pick_follows_the_classic_rule() {
        let list: Vec<String> = ["zombie1", "fallen1", "quillrat1"].iter().map(|s| s.to_string()).collect();
        for seed in 0..64u64 {
            let mut s = D2Seed::for_unit(seed, 2);
            let r = region_pick(&mut s, &list, 3, false, &|_| false, &|_| true);
            let mut sorted = r.clone();
            sorted.sort();
            assert_eq!(sorted, ["fallen1", "quillrat1", "zombie1"], "all three, each once");
            let mut s = D2Seed::for_unit(seed, 2);
            let r = region_pick(&mut s, &list, 2, false, &|_| false, &|m| m != "fallen1");
            assert!(r.len() <= 2 && !r.contains(&"fallen1".to_string()), "{r:?}");
            // rangedspawn: the first pick re-rolls (up to 20) until a ranged kind comes up.
            let mut s = D2Seed::for_unit(seed, 2);
            let r = region_pick(&mut s, &list, 1, true, &|m| m == "quillrat1", &|_| true);
            assert_eq!(r, ["quillrat1"], "seed {seed}");
        }
        let mut s = D2Seed::for_unit(1, 2);
        assert!(region_pick(&mut s, &list, 0, false, &|_| false, &|_| true).is_empty());
    }

    /// kinds: the rarity walk, the group count and the party (SOURCE rules).
    #[test]
    fn rarity_group_and_party_follow_the_classic_rules() {
        let mut s = D2Seed::for_unit(7, 1);
        let mut counts = [0u32; 3];
        for _ in 0..3000 {
            counts[rarity_pick(&mut s, &[(0usize, 2), (1, 2), (2, 1)]).unwrap()] += 1;
        }
        assert!(counts[0] > 1000 && counts[1] > 1000 && counts[2] > 400 && counts[2] < 800, "{counts:?}");
        assert_eq!(rarity_pick::<usize>(&mut s, &[]), None);
        assert_eq!(rarity_pick(&mut s, &[(0usize, 0)]), None, "every rarity 0: the walk passes the list");
        let mut z = UnitKind::blank("zombie1", "zombie1");
        z.group = [1, 2];
        let mut seen = std::collections::BTreeSet::new();
        for i in 0..200 {
            seen.insert(group_extra(&mut D2Seed::for_unit(i, 3), &z).unwrap());
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [0, 1], "MinGrp 1..MaxGrp 2: 0 or 1 beside the first");
        let mut fa = UnitKind::blank("fallen1", "fallen1");
        fa.group = [2, 3];
        fa.party = [2, 3];
        fa.minions = vec!["fallen1".into()];
        assert_eq!(group_extra(&mut s, &fa), Some(0), "base fallen1: group size 1");
        z.group = [0, 0];
        assert_eq!(group_extra(&mut s, &z), None);
        let mut n = std::collections::BTreeSet::new();
        for i in 0..200 {
            let p = party(&mut D2Seed::for_unit(i, 4), &fa);
            assert!(p.iter().all(|m| m == "fallen1"));
            n.insert(p.len());
        }
        assert_eq!(n.into_iter().collect::<Vec<_>>(), [2, 3]);
        fa.minions = vec!["a".into(), "b".into()];
        fa.party = [3, 3];
        assert_eq!(party(&mut s, &fa), ["a", "b", "a"]);
        assert!(party(&mut s, &z).is_empty());
    }

    /// kinds: an attack with a monstats missile is withheld (Quill Rat A2 spike1); the cow keeps both.
    #[test]
    fn attack_modes_withhold_missile_attacks() {
        assert_eq!(UnitKind::hell_bovine().attack_modes(), [UnitMode::Attack1, UnitMode::Attack2]);
        let mut q = UnitKind::blank("quillrat1", "quillrat1");
        q.missiles = [String::new(), "spike1".into()];
        assert_eq!(q.attack_modes(), [UnitMode::Attack1]);
    }
}
