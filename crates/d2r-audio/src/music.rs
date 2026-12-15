//! music: level music. Which song plays where, when it changes, its fades, the Sound / Music
//! volume and the pause rule. Every song name, file, volume, fade and loop flag is read from the
//! installed tables at run time; nothing game-derived is bundled.
//!
//! Rule (SOURCE, wiki `Technical/Level music.md`): levels.txt `SoundEnv` of the level ->
//! soundenviron.txt row with that `Index` -> `Song` (a sounds.txt `Sound`) -> its `Redirect` (HD row,
//! `music_*_hd`: channel `music_hd`, `Loop 1`, `Stream 1`, `Is2D 1`, `Fade In 125`, `Fade Out 125`).
//! The data guide shipped in the install says it in words: `SoundEnv` "controls what music is played
//! while the player is in the area level"; `Song`: "Play this sound as the background music while
//! the player is in an area level". One song per environment: there is no per-act pool and no random
//! rotation in the data; an act-only song is a song only that act's environments name.
//!
//! - Song change: the old song fades out over its `Fade Out` while the new one fades in over its
//!   `Fade In`, both from the level change (HYPOTHESIS: cross-fade overlap; linear curve, the mixer's
//!   fade). `125` ticks at 25 Hz = 5.0 s (unit HYPOTHESIS, supported: STATIC HD named-sound start
//!   builds its fade as row value / 25, sound's Ice Bolt measurement, the user's "roughly a
//!   5 second window" at Act 1 -> Act 2).
//! - Same song on the next level (Blood Moor -> Cold Plains): kept playing, never restarted.
//! - Level unknown (player between plan rects): the song is kept (HYPOTHESIS).
//! - Original director rules (STATIC, [`Director::tick`], off: `D2R_MUSIC_RULES=0`): a different
//!   song is adopted 75 ticks (3 s) after the level change; a start from silence at offset 0 does not
//!   fade in; a song that returns starts at its stored `Block` offset (updated every 125 ticks to the
//!   next block after its position); quest stingers ([`STINGERS`]) stop the music and the level song
//!   returns at the stinger's block.
//! - Terror Zone (STATIC, [`TerrorZone`]): while the player's level is terrorized the environment 75
//!   `ESOUNDENVIRON_INHERIT_DESECRATED` is laid over the level's ([`level_song`] overlay, its `Song`
//!   `music_desecrated`); entering plays `desecrated_enter` once. The viewer has no terrorized-level
//!   list: its Terror Zone switch ([`set_terror_zone`], key T) stands for "this level is terrorized".
//! - Volume (seam for the options window, ui): [`set_sound_volume`], [`set_music_volume`], 0..100,
//!   live. Sound = MASTER over every voice, music included (SOURCE: the slider's tooltip
//!   `OptionsMenuMasterVolumeTooltip`, ui.json "Controls the volume of all sounds in the game.", and
//!   its message `SetMasterVolume`, soundoptionspanelhd.json); Music scales the `music` group under it
//!   (SOURCE tooltip `OptionsMenuMusicVolumeTooltip` "Adjusts the background music volume."), so music
//!   gain = Sound x Music ([`class_gains`]). Gain = value / 100 (linear, HYPOTHESIS). Defaults 100 / 100
//!   (AUTHORED: today's gains; the game's defaults are UNRESOLVED).
//! - [`set_paused`]: music keeps playing (the user's observation); other voices are held at their
//!   position (HYPOTHESIS until read statically).
//! - Off switch: `D2R_MUSIC=0` (start value); live: [`set_music_enabled`] / [`music_enabled`]
//!   (Options Viewer tab row "Music"): off = the playing song fades out over its `Fade Out`, on = the
//!   area's song starts again with its `Fade In` (viewer switch, AUTHORED; the game has no music on/off).
#[path = "boss.rs"]
pub mod boss;
use crate::tables::{Bank, SoundRow, Tsv, LEVELS_TXT, SOUNDENVIRON_TXT};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// Off switch environment variable (`0`, `off`, `false`, `no`: no level music).
pub const ENV_SWITCH: &str = "D2R_MUSIC";

/// Whether level music is on (default on).
pub fn enabled() -> bool {
    !matches!(std::env::var(ENV_SWITCH).map(|v| v.to_ascii_lowercase()).as_deref(), Ok("0" | "off" | "false" | "no"))
}

// ---------------------------------------------------------------- selection

/// The song a level's sound environment names.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct LevelSong {
    pub level: i64,
    /// levels.txt `Name`.
    pub level_name: String,
    /// levels.txt `Act` + 1 (the column is 0-based).
    pub act: i64,
    pub levels_line: usize,
    /// levels.txt `SoundEnv` (soundenviron.txt `Index`).
    pub env: i64,
    pub env_handle: String,
    pub soundenviron_line: usize,
    /// The inheriting environment laid over the level's own (soundenviron.txt `InheritEnvrionment`
    /// rows, e.g. 75 `ESOUNDENVIRON_INHERIT_DESECRATED`), when one was passed and it names a song.
    pub inherited: Option<i64>,
    /// sounds.txt `Sound` the environment names (`Song`); None: the environment plays no music.
    pub song: Option<String>,
}

fn env_row<'t>(envs: &'t Tsv, index: i64) -> Result<(usize, &'t [String]), String> {
    let j = envs.rows.iter().position(|r| envs.get(r, "Index") == index.to_string()).ok_or(format!("{SOUNDENVIRON_TXT} has no Index {index}"))?;
    Ok((j, &envs.rows[j]))
}

/// The song of `level` (levels.txt `Id`). `overlay`: an inheriting environment (`InheritEnvrionment`
/// set) applied on top of the level's own: its `Song`, when not empty, replaces the level's (STATIC:
/// the inheritance composer overwrites `Song`; the Terror Zone applies 75, see [`TerrorZone`]).
pub fn level_song(levels: &Tsv, envs: &Tsv, level: i64, overlay: Option<i64>) -> Result<LevelSong, String> {
    for c in ["Id", "Name", "Act", "SoundEnv"] {
        if !levels.has(c) {
            return Err(format!("{LEVELS_TXT}: no column {c:?}"));
        }
    }
    for c in ["Handle", "Index", "Song"] {
        if !envs.has(c) {
            return Err(format!("{SOUNDENVIRON_TXT}: no column {c:?}"));
        }
    }
    let i = levels.rows.iter().position(|r| levels.get(r, "Id") == level.to_string()).ok_or(format!("{LEVELS_TXT} has no Id {level}"))?;
    let l = &levels.rows[i];
    let env = levels.int(l, "SoundEnv");
    let (j, e) = env_row(envs, env)?;
    let song = |row: &[String]| Some(envs.get(row, "Song")).filter(|s| !s.is_empty()).map(str::to_owned);
    let mut out = LevelSong {
        level,
        level_name: levels.get(l, "Name").to_owned(),
        act: levels.int(l, "Act") + 1,
        levels_line: levels.lines[i],
        env,
        env_handle: envs.get(e, "Handle").to_owned(),
        soundenviron_line: envs.lines[j],
        inherited: None,
        song: song(e),
    };
    if let Some(o) = overlay {
        let (_, oe) = env_row(envs, o)?;
        if envs.get(oe, "InheritEnvrionment").is_empty() {
            return Err(format!("{SOUNDENVIRON_TXT} {o}: not an inheriting environment (InheritEnvrionment empty)"));
        }
        if let Some(s) = song(oe) {
            out.song = Some(s);
            out.inherited = Some(o);
        }
    }
    Ok(out)
}

/// Every levels.txt `Id` (rows with an empty `Id` are skipped), in file order.
pub fn level_ids(levels: &Tsv) -> Vec<i64> {
    levels.rows.iter().filter(|r| !levels.get(r, "Id").is_empty()).map(|r| levels.int(r, "Id")).collect()
}

/// A song resolved to the sounds.txt row that plays (HD: through `Redirect`).
#[derive(Clone, Debug, serde::Serialize)]
pub struct Track {
    /// The `Song` name.
    pub song: String,
    /// `Redirect` chain (song first, played row last).
    pub chain: Vec<String>,
    pub row: SoundRow,
    /// Voice volume 0..255: `Volume Max` (level songs have `Volume Min` = `Volume Max`; a range is
    /// refused, its draw would need the shared selector).
    pub volume: i64,
    /// Pitch percent: 100 when `Pitch Min` or `Pitch Max` is 0 (the selector rule), else the fixed value.
    pub pitch_percent: u32,
}

pub fn track(bank: &Bank, song: &str) -> Result<Track, String> {
    let r = bank.resolve(song)?;
    if r.count != 1 {
        return Err(format!("song {song:?}: group of {} rows (a song is one row)", r.count));
    }
    let row = bank.rows[r.base].clone();
    if row.volume_min != row.volume_max {
        return Err(format!("song {song:?} -> {}: Volume Min {} != Volume Max {} (not a fixed volume)", row.sound, row.volume_min, row.volume_max));
    }
    let pitch = match (row.pitch_min, row.pitch_max) {
        (0, _) | (_, 0) => 100,
        (a, b) if a == b => a,
        (a, b) => return Err(format!("song {song:?} -> {}: Pitch Min {a} != Pitch Max {b} (not a fixed pitch)", row.sound)),
    };
    Ok(Track { song: song.to_owned(), chain: r.chain, volume: row.volume_max, pitch_percent: pitch.clamp(1, 1000) as u32, row })
}

// ---------------------------------------------------------------- director

/// Switch for the original director rules below (`0`, `off`, `false`, `no`: the earlier viewer
/// director: immediate change, every start fades in, every song from its beginning, no stingers).
pub const RULES_SWITCH: &str = "D2R_MUSIC_RULES";
/// Ticks after a level change before a different song is adopted (STATIC: the original director
/// compares counter - level-change time with 75).
pub const DEBOUNCE_TICKS: u64 = 75;
/// Ticks between two reads of the playing song's position for its resume offset (STATIC: 125).
pub const BLOCK_SAMPLE_TICKS: u64 = 125;

pub fn rules_enabled() -> bool {
    !matches!(std::env::var(RULES_SWITCH).map(|v| v.to_ascii_lowercase()).as_deref(), Ok("0" | "off" | "false" | "no"))
}

/// Resume offset stored for a song after reading its position `pos` (source sample frames): the
/// next `Block` boundary after it, else 0 (the song starts from its beginning). STATIC: the original
/// director's comparisons, in its order, on 32-bit signed values (an empty block is -1 and never
/// matches).
pub fn next_block(pos: i32, b: [i32; 3]) -> i32 {
    let mut out = 0;
    if pos >= 0 && pos < b[0] {
        out = b[0];
    } else if pos >= b[0] && pos < b[1] {
        return b[1];
    }
    if pos >= b[1] && pos < b[2] {
        out = b[2];
    }
    out
}

/// What the viewer does this tick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// Music voices to stop (each with its `Fade Out`, once).
    pub stop: Vec<(String, u64)>,
    /// The song to start.
    pub start: Option<String>,
    /// File frame the start begins at (its stored `Block` resume offset; 0 = beginning).
    pub offset: u64,
    /// The start fades in over its `Fade In`; false: at full level at once (STATIC: a start with no
    /// other music voice playing and offset 0).
    pub fade_in: bool,
    /// A quest stinger sound (sounds.txt name) to start now.
    pub stinger: Option<String>,
}
impl Change {
    pub fn is_none(&self) -> bool {
        self.stop.is_empty() && self.start.is_none() && self.stinger.is_none()
    }
}

/// A quest stinger: the original stinger player's arguments (STATIC). Times in 25 Hz ticks (HYPOTHESIS, supported:
/// duration / 25 + the 5 s `Fade Out` matches the file lengths).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct StingerSpec {
    /// Short name (the sound's suffix).
    pub event: &'static str,
    /// Event code the game's unit event handler receives (None: called from a quest object handler).
    pub code: Option<u32>,
    /// sounds.txt row (None: no stinger, the level music only pauses).
    pub sound: Option<&'static str>,
    pub delay: u32,
    /// Ticks from the request until the stinger is stopped (`Fade Out`) and the level song returns.
    pub duration: u32,
    /// The level song returns at its `Block <n>` (0: its beginning).
    pub block: u8,
    /// Hero voice line: (rows after the class's base row [`HERO_VOICE_BASE`], delay). Not played by
    /// the viewer yet (see [`hero_line`]).
    pub voice: Option<(u32, u32)>,
}

const fn st(event: &'static str, code: Option<u32>, sound: Option<&'static str>, delay: u32, duration: u32, block: u8, voice: Option<(u32, u32)>) -> StingerSpec {
    StingerSpec { event, code, sound, delay, duration, block, voice }
}

/// Every call of the original stinger player (STATIC).
pub const STINGERS: [StingerSpec; 15] = [
    st("andariel", Some(0x28), Some("music_quest_andariel"), 0, 475, 0, Some((0, 425))),
    st("bloodraven", Some(0x29), Some("music_quest_bloodraven"), 475, 800, 1, Some((1, 525))),
    st("den", Some(0x2a), Some("music_quest_den"), 0, 300, 1, Some((2, 250))),
    st("tower", Some(0x2c), None, 0, 1500, 0, None),
    st("radament", Some(0x39), Some("music_quest_radament"), 475, 1100, 1, Some((0x11, 525))),
    st("tainted", Some(0x3b), Some("music_quest_tainted"), 0, 425, 1, Some((0x13, 375))),
    st("mephisto", Some(0x49), Some("music_quest_mephisto"), 0, 425, 0, Some((0x21, 375))),
    st("diablo", Some(0x52), Some("music_quest_diablo"), 0, 475, 0, Some((0x2a, 325))),
    st("shenk", Some(0x57), Some("music_quest_shenk"), 0, 500, 1, Some((0x2f, 475))),
    st("nihlathak", Some(0x59), Some("music_quest_nihlathak"), 0, 550, 1, Some((0x31, 400))),
    st("baal", Some(0x5a), Some("music_quest_baal"), 0, 525, 1, Some((0x32, 425))),
    st("horadric", None, Some("music_quest_horadric"), 0, 725, 1, None),
    st("forge", None, Some("music_quest_forge"), 0, 350, 0, None),
    st("izual", None, Some("music_quest_izual"), 0, 250, 0, None),
    st("compelling", None, Some("music_quest_compelling"), 0, 350, 0, None),
];

pub fn stinger(event: &str) -> Option<&'static StingerSpec> {
    STINGERS.iter().find(|s| s.event.eq_ignore_ascii_case(event))
}

/// Hero voice base row per player class (class order of the game: amazon, sorceress, necromancer,
/// paladin, barbarian, druid, assassin, warlock): the sounds.txt row index of the class's
/// `<class>_act1_complete_andariel` (STATIC: the client's per-class table; the event's line is this row
/// plus [`StingerSpec::voice`]`.0` = event code - 0x28).
pub const HERO_VOICE_BASE: [(&str, usize); 8] =
    [("amazon", 2961), ("sorceress", 3273), ("necromancer", 3117), ("paladin", 3195), ("barbarian", 3039), ("druid", 3429), ("assassin", 3351), ("warlock", 4775)];

/// The hero voice row (sounds.txt `Sound`) paired with an event stinger for a class (`HERO_VOICE_BASE`
/// name); None when the stinger has no hero line or the class / row is unknown.
pub fn hero_line<'b>(bank: &'b Bank, class: &str, spec: &StingerSpec) -> Option<&'b str> {
    let (_, base) = HERO_VOICE_BASE.iter().find(|(c, _)| c.eq_ignore_ascii_case(class))?;
    let (off, _) = spec.voice?;
    bank.rows.get(base + off as usize).map(|r| r.sound.as_str())
}

/// Kill triggers settled by the original server code (STATIC): the quest attached to the killed monster runs its
/// monster-killed callback, which sends the hero event to every player who has the quest's goal done. monstats `*hcIdx`
/// -> stinger event:
/// Andariel 156 (quest attached by class), Blood Raven 267 (attached by class), Diablo 243 (the
/// callback checks the class), Radament 229, Mephisto 242, Nihlathak 526 (`nihlathakboss`), Baal 544
/// (`baalcrab`) (each attached by class at spawn; Mephisto's and Baal's spawn has a second branch for
/// a special spawn context that is not read: UNRESOLVED, this table follows the ordinary branch). The
/// Countess and Shenk are superuniques: [`SUPERUNIQUE_KILL_STINGERS`]; Tainted Sun is an object:
/// [`OBJECT_STINGERS`].
pub const KILL_STINGERS: [(i64, &str); 7] =
    [(156, "andariel"), (267, "bloodraven"), (243, "diablo"), (229, "radament"), (242, "mephisto"), (526, "nihlathak"), (544, "baal")];
/// monstats `Id` of the [`KILL_STINGERS`] classes (installed monstats.txt `*hcIdx` rows; CPU test
/// `kill_stinger_ids_match_monstats`): the viewer's unit registry names a unit by its Id.
pub const KILL_STINGER_IDS: [(&str, i64); 7] =
    [("andariel", 156), ("bloodraven", 267), ("diablo", 243), ("radament", 229), ("mephisto", 242), ("nihlathakboss", 526), ("baalcrab", 544)];

/// Object triggers (STATIC): objects.txt `OperateFn` -> stinger event. Operate function 24 (the Tainted
/// Sun altar, `TaintedSunShrine`) sends `tainted` to the players with the quest goal done.
pub const OBJECT_STINGERS: [(i64, &str); 1] = [(24, "tainted")];

/// Host seam for the object owner: an object with objects.txt `OperateFn` `operate_fn` was operated by
/// the player. Requests its stinger when [`OBJECT_STINGERS`] names it; returns its event.
pub fn object_operated(operate_fn: i64) -> Option<&'static str> {
    let (_, e) = OBJECT_STINGERS.iter().find(|(f, _)| *f == operate_fn)?;
    request_stinger(e);
    Some(e)
}

/// Host seam for the unit registry: a monster with monstats `Id` `monstats` died (its Died event).
/// Same as [`monster_killed`] by class; any other Id does nothing.
/// Death-mode stingers by Id first ([`DEATH_MODE_STINGERS`]: Izual on every death).
pub fn monster_died(monstats: &str) -> Option<&'static str> {
    if let Some((_, e)) = DEATH_MODE_STINGERS.iter().find(|(m, _)| m.eq_ignore_ascii_case(monstats)) {
        request_stinger(e);
        return Some(e);
    }
    let (_, class) = KILL_STINGER_IDS.iter().find(|(m, _)| m.eq_ignore_ascii_case(monstats))?;
    monster_killed(*class)
}

/// Client death-mode stingers (STATIC): the client's boss death-mode callback (classic
/// `MONSTERUNIQUE_QuestCompleteModeChange`) switches on the unit's monster class when it enters its death
/// mode. Class 256 `izual` plays the Izual stinger, on every death and with no quest state (the hero line
/// `act4_free_izual` is a separate server event). monstats `Id` -> event. HYPOTHESIS: the uber Izual
/// (`uberizual`, class 706) plays nothing, because the switch has no case 704..709 (unless the unit's class
/// field holds the base class: UNRESOLVED).
pub const DEATH_MODE_STINGERS: [(&str, &str); 1] = [("izual", "izual")];

/// The Compelling Orb (monstats class 366 `compellingorb`), same callback: its death mode plays the
/// compelling stinger only when the object of class 386 (`MephistoDoor`) is found (STATIC).
pub const COMPELLING_ORB_ID: &str = "compellingorb";

/// Host seam for the unit and object owners: the Compelling Orb entered its death mode, and whether the
/// Mephisto door object was found. Requests the compelling stinger only with the door; returns its event.
/// [`monster_died`] does not take the orb, because the registry's Died event does not know the door.
pub fn compelling_orb_died(door_found: bool) -> Option<&'static str> {
    door_found.then(|| {
        request_stinger("compelling");
        "compelling"
    })
}

/// Quest FX stingers (STATIC): the server's quest FX packet indexes the client's 20-entry FX table; entry 3 (the
/// Horadric Staff placed in the orifice, classic A2Q6) plays horadric, entry 14 (the Hellforge, classic A4Q3) plays
/// forge. FX index -> event.
pub const QUEST_FX_STINGERS: [(i64, &str); 2] = [(3, "horadric"), (14, "forge")];

/// Host seam for the quest / object owner: the quest FX `index` fired (classic `QUESTS_TriggerFX`).
/// Requests its stinger when [`QUEST_FX_STINGERS`] names it; returns its event.
pub fn quest_fx(index: i64) -> Option<&'static str> {
    let (_, e) = QUEST_FX_STINGERS.iter().find(|(i, _)| *i == index)?;
    request_stinger(e);
    Some(e)
}

/// Superunique kill triggers (STATIC): the superunique spawn attaches a quest by superuniques.txt `hcIdx`; The
/// Countess (6) carries the Forgotten Tower quest, whose monster-killed callback sends `tower`; the Siege
/// Boss (42, Shenk) carries the Siege on Harrogath quest, whose callback sends `shenk`.
/// superuniques.txt `hcIdx` -> stinger event.
pub const SUPERUNIQUE_KILL_STINGERS: [(i64, &str); 2] = [(6, "tower"), (42, "shenk")];

/// Host seam for the superunique spawn owner: the superunique with superuniques.txt `hcIdx` `hc_idx`
/// died. Requests its stinger when [`SUPERUNIQUE_KILL_STINGERS`] names it; returns its event.
pub fn superunique_killed(hc_idx: i64) -> Option<&'static str> {
    let (_, e) = SUPERUNIQUE_KILL_STINGERS.iter().find(|(h, _)| *h == hc_idx)?;
    request_stinger(e);
    Some(e)
}

/// Den of Evil (levels.txt Id 8, the only level with `Quest` 1): its stinger is sent when a monster
/// of the level dies and the level's killed count reaches its monster count (every monster dead).
pub const DEN_LEVEL: i64 = 8;

static REQUESTS: std::sync::Mutex<Vec<&'static StingerSpec>> = std::sync::Mutex::new(Vec::new());

/// Host seam: request a quest stinger now (the music director plays it on its next tick). False for an
/// unknown event.
pub fn request_stinger(event: &str) -> bool {
    match stinger(event) {
        Some(s) => {
            if let Ok(mut q) = REQUESTS.lock() {
                q.push(s);
            }
            true
        }
        None => false,
    }
}

/// Host seam for unit death owners: a monster of monstats `*hcIdx` `class` died (killed by the player
/// side). Requests the boss stinger when [`KILL_STINGERS`] names the class; returns its event.
pub fn monster_killed(class: i64) -> Option<&'static str> {
    let (_, e) = KILL_STINGERS.iter().find(|(c, _)| *c == class)?;
    request_stinger(e);
    Some(e)
}

/// Host seam: the last monster of level `level` died (killed count = monster count). Requests the Den
/// of Evil stinger for [`DEN_LEVEL`]; returns its event.
pub fn level_cleared(level: i64) -> Option<&'static str> {
    (level == DEN_LEVEL).then(|| {
        request_stinger("den");
        "den"
    })
}

/// Requests since the last call (the music director's side).
pub fn take_stinger_requests() -> Vec<&'static StingerSpec> {
    REQUESTS.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// A stinger in progress (ticks).
#[derive(Clone, Debug)]
struct Active {
    spec: StingerSpec,
    start_at: u64,
    end_at: u64,
    started: bool,
    voice: Option<u64>,
}

/// Mixer queries the director needs.
pub trait Voices {
    fn playing(&self, voice: u64) -> bool;
    /// Play position in source file frames.
    fn position(&self, voice: u64) -> Option<u64>;
}

/// The level music director.
///
/// With the original rules ([`Director::tick`], STATIC from the original director): a different song
/// is adopted when no song is current or [`DEBOUNCE_TICKS`] after the last level change; at a start
/// every other music voice stops (`Fade Out`) and the song starts at its stored resume offset, fading
/// in unless nothing else plays and the offset is 0; every [`BLOCK_SAMPLE_TICKS`] the playing song's
/// position updates its resume offset ([`next_block`]); a stinger stops the music, plays, and the
/// level song returns at the stinger's block. Same song -> nothing; level unknown -> keep
/// (HYPOTHESIS: the original reads the player's room level every tick).
///
/// Without them ([`Director::want`], the earlier viewer director): immediate cross-fade, every song
/// from its beginning with its `Fade In`.
#[derive(Clone, Debug, Default)]
pub struct Director {
    song: Option<String>,
    voice: Option<u64>,
    /// The start failed (no file): not retried until the song changes.
    failed: bool,
    /// A start was handed out and its voice is not reported yet (file loading).
    pending: bool,
    blocks: [i32; 3],
    level: Option<i64>,
    level_at: u64,
    t_set: u64,
    resume: std::collections::HashMap<String, u64>,
    /// Stopped music voices that may still be fading out.
    fading: Vec<u64>,
    stinger: Option<Active>,
}
impl Director {
    pub fn song(&self) -> Option<&str> {
        self.song.as_deref()
    }
    pub fn voice(&self) -> Option<u64> {
        self.voice
    }
    /// Stored resume offset of `song` (0: none).
    pub fn resume(&self, song: &str) -> u64 {
        self.resume.get(song).copied().unwrap_or(0)
    }
    /// The stinger in progress (event, its voice).
    pub fn stinger_active(&self) -> Option<(&'static str, Option<u64>)> {
        self.stinger.as_ref().map(|a| (a.spec.event, a.voice))
    }
    /// Earlier director: the level's song this tick. `None`: level unknown (keep). `Some(None)`: no music.
    pub fn want(&mut self, song: Option<Option<&str>>) -> Change {
        let Some(want) = song else { return Change::default() };
        if want == self.song.as_deref() {
            return Change::default();
        }
        let stop = self.voice.take().zip(self.song.clone()).map(|(v, s)| (s, v)).into_iter().collect();
        self.song = want.map(str::to_owned);
        Change { stop, start: self.song.clone(), offset: 0, fade_in: true, stinger: None }
    }
    /// Original rules, one 25 Hz tick `now`. `level`: the player's level (None: unknown, kept);
    /// `want`: its song (None: unknown; Some(None): no music there).
    pub fn tick(&mut self, now: u64, level: Option<i64>, want: Option<Option<&str>>, v: &dyn Voices) -> Change {
        let mut c = Change::default();
        self.fading.retain(|&id| v.playing(id));
        if level.is_some() && level != self.level {
            self.level = level;
            self.level_at = now;
        }
        if let Some(a) = &mut self.stinger {
            if !a.started && now >= a.start_at {
                a.started = true;
                c.stinger = a.spec.sound.map(str::to_owned);
            }
            if now < a.end_at {
                return c;
            }
            if let Some(id) = a.voice {
                retire(&mut c, &mut self.fading, a.spec.sound.unwrap_or_default(), id);
            }
            self.stinger = None;
        }
        if let Some(w) = want {
            if w != self.song.as_deref() && (self.song.is_none() || now.saturating_sub(self.level_at) >= DEBOUNCE_TICKS) {
                if let (Some(id), Some(old)) = (self.voice.take(), &self.song) {
                    retire(&mut c, &mut self.fading, old, id);
                }
                self.song = w.map(str::to_owned);
                self.t_set = now;
                self.failed = false;
                self.pending = false;
            }
        }
        let Some(song) = self.song.clone() else {
            // No music here: every music voice stops (each was stopped when it was retired).
            return c;
        };
        let playing = self.voice.is_some_and(|id| v.playing(id));
        if !playing && !self.failed && !self.pending {
            let offset = self.resume(&song);
            let others = self.fading.iter().any(|&id| v.playing(id));
            if let Some(id) = self.voice.take() {
                retire(&mut c, &mut self.fading, &song, id);
            }
            c.start = Some(song);
            c.offset = offset;
            c.fade_in = others || offset != 0;
            self.pending = true;
            return c;
        }
        if playing && now > self.t_set + BLOCK_SAMPLE_TICKS {
            if let Some(pos) = self.voice.and_then(|id| v.position(id)) {
                let next = next_block(pos.min(i32::MAX as u64) as i32, self.blocks);
                self.resume.insert(song, next.max(0) as u64);
                self.t_set = now;
            }
        }
        c
    }
    /// The voice the started song got and its row's `Block 1..3` (None: refused or no file; the song
    /// stays current and is not retried until it changes).
    pub fn started(&mut self, voice: Option<u64>, blocks: [i64; 3]) {
        self.voice = voice;
        self.failed = voice.is_none();
        self.pending = false;
        self.blocks = blocks.map(|b| b.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
    }
    /// A quest stinger is requested at tick `now`: the playing song's resume offset becomes its
    /// `Block <spec.block>` (0: beginning), every music voice stops, the level logic waits until the
    /// stinger's end (STATIC, the original stinger player).
    pub fn request_stinger(&mut self, spec: &StingerSpec, now: u64, v: &dyn Voices) -> Change {
        let mut c = Change::default();
        if let (Some(song), Some(id)) = (self.song.clone(), self.voice) {
            if v.playing(id) {
                let off = match spec.block {
                    0 => 0,
                    n => self.blocks[(n as usize - 1).min(2)].max(0) as u64,
                };
                self.resume.insert(song, off);
                self.t_set = now;
            }
        }
        if let (Some(id), Some(song)) = (self.voice.take(), self.song.clone()) {
            retire(&mut c, &mut self.fading, &song, id);
        }
        if let Some(a) = self.stinger.take() {
            if let Some(id) = a.voice {
                retire(&mut c, &mut self.fading, a.spec.sound.unwrap_or_default(), id);
            }
        }
        self.failed = false;
        self.pending = false;
        self.stinger = Some(Active { spec: *spec, start_at: now + spec.delay as u64, end_at: now + spec.duration as u64, started: false, voice: None });
        c
    }
    /// The voice the stinger got.
    pub fn stinger_started(&mut self, voice: Option<u64>) {
        if let Some(a) = &mut self.stinger {
            a.voice = voice;
        }
    }
    /// The caller stops any stinger voice before clearing. Cancel its timer and reset
    /// session state (level debounce, stored Block offsets, fading list) so a departing
    /// game or a music toggle starts cleanly from the beginning in the next area.
    pub fn clear(&mut self) -> Option<(String, u64)> {
        self.stinger = None;
        let s = self.song.take();
        self.failed = false;
        self.pending = false;
        self.level = None;
        self.level_at = 0;
        self.t_set = 0;
        self.blocks = [-1; 3];
        self.resume.clear();
        self.fading.clear();
        self.voice.take().zip(s).map(|(v, s)| (s, v))
    }
}

/// Stop a music voice (its `Fade Out`) and remember it while it fades.
fn retire(c: &mut Change, fading: &mut Vec<u64>, name: &str, id: u64) {
    c.stop.push((name.to_owned(), id));
    fading.push(id);
}

/// Fade seconds of `ticks` table ticks (25 Hz sound counter, the mixer's [`crate::mix::COUNTER_HZ`]).
pub fn fade_seconds(ticks: i64) -> f64 {
    ticks.max(0) as f64 / crate::mix::COUNTER_HZ
}

/// Envelope of a cross-fade `t` seconds after the change: (old song, new song), linear (HYPOTHESIS).
pub fn crossfade(t: f64, fade_out_ticks: i64, fade_in_ticks: i64) -> (f64, f64) {
    let ramp = |secs: f64| if secs <= 0.0 { 1.0 } else { (t / secs).clamp(0.0, 1.0) };
    (1.0 - ramp(fade_seconds(fade_out_ticks)), ramp(fade_seconds(fade_in_ticks)))
}

// ---------------------------------------------------------------- live on / off (ui Viewer tab)

/// 0: not set yet (the start value comes from [`ENV_SWITCH`]), 1: off, 2: on.
/// Terror Zone environment (soundenviron.txt Index 75 `ESOUNDENVIRON_INHERIT_DESECRATED`, `Song`
/// `music_desecrated`): the original passes this index to the override when the player enters a
/// terrorized level (STATIC).
pub const TERROR_ENV: i64 = 75;
/// sounds.txt row played once when the player enters a terrorized level (row 4738; STATIC).
pub const TERROR_ENTER_SOUND: &str = "desecrated_enter";

/// What a Terror Zone step asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrorEdge {
    /// Not terrorized -> terrorized: play [`TERROR_ENTER_SOUND`] and lay [`TERROR_ENV`] over the level.
    Entered,
    /// Terrorized -> not: remove the overlay (the level's own song returns).
    Left,
}

/// Original Terror Zone sound state (STATIC): every
/// frame the player's level id is looked up in the game's terrorized-level list; a change of the
/// result from no to yes sets the flag, plays `desecrated_enter` (2D, no unit) and applies the
/// inheriting environment 75; from yes to no clears the flag and the override. A global gate skips
/// the sound and the override (its meaning is UNRESOLVED; the viewer has none).
#[derive(Clone, Debug, Default)]
pub struct TerrorZone {
    on: bool,
}
impl TerrorZone {
    pub fn step(&mut self, terrorized: bool) -> Option<TerrorEdge> {
        if terrorized == self.on {
            return None;
        }
        self.on = terrorized;
        Some(if terrorized { TerrorEdge::Entered } else { TerrorEdge::Left })
    }
    /// The overlay environment for [`level_song`].
    pub fn overlay(&self) -> Option<i64> {
        self.on.then_some(TERROR_ENV)
    }
}

static TERROR_ZONE: AtomicBool = AtomicBool::new(false);
/// Host seam: the player's current level is terrorized (viewer: the Terror Zone look switch).
pub fn set_terror_zone(on: bool) {
    TERROR_ZONE.store(on, Ordering::Relaxed);
}
pub fn terror_zone() -> bool {
    TERROR_ZONE.load(Ordering::Relaxed)
}

static MUSIC_ON: AtomicU8 = AtomicU8::new(0);

/// Level music on / off, live (the next audio tick applies it): off fades the song out over its
/// `Fade Out`, on starts the area's song with its `Fade In`. Overrides [`ENV_SWITCH`] from now on.
pub fn set_music_enabled(on: bool) {
    MUSIC_ON.store(if on { 2 } else { 1 }, Ordering::Relaxed);
}
/// Whether level music is on: the last [`set_music_enabled`], else the start value [`enabled`].
pub fn music_enabled() -> bool {
    match MUSIC_ON.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let on = enabled();
            // A concurrent set_music_enabled wins.
            let _ = MUSIC_ON.compare_exchange(0, if on { 2 } else { 1 }, Ordering::Relaxed, Ordering::Relaxed);
            MUSIC_ON.load(Ordering::Relaxed) == 2
        }
    }
}

// ---------------------------------------------------------------- volume and pause (ui seam)

static SOUND: AtomicU8 = AtomicU8::new(DEFAULT_VOLUME);
static MUSIC: AtomicU8 = AtomicU8::new(DEFAULT_VOLUME);
static PAUSED: AtomicBool = AtomicBool::new(false);
static SOUND_MUTED: AtomicBool = AtomicBool::new(false);
static WINDOW_FOCUSED: AtomicBool = AtomicBool::new(true);
/// 0: unset (reads `D2R_MUTE_IN_BACKGROUND`), 1: off, 2: on.
static MUTE_IN_BG: AtomicU8 = AtomicU8::new(0);

/// Environment variable for muting audio while the window is unfocused (`1`, `on`, `true`, `yes`).
pub const MUTE_IN_BACKGROUND_ENV: &str = "D2R_MUTE_IN_BACKGROUND";

/// Slider default (AUTHORED: the gains before this change; the game's defaults are UNRESOLVED).
pub const DEFAULT_VOLUME: u8 = 100;

/// Options `Sound` slider, 0..100 (values above 100 read as 100). Live: the next audio tick applies it.
pub fn set_sound_volume(v: u8) {
    SOUND.store(v.min(100), Ordering::Relaxed);
}
/// Options `Music` slider, 0..100. Live.
pub fn set_music_volume(v: u8) {
    MUSIC.store(v.min(100), Ordering::Relaxed);
}
/// Options / pause menu open: music keeps playing, other voices hold (HYPOTHESIS).
pub fn set_paused(p: bool) {
    PAUSED.store(p, Ordering::Relaxed);
}
/// Master sound mute (`Sound On` off in options). Shared with cinema and front-end jukebox mixers.
pub fn set_sound_muted(muted: bool) {
    SOUND_MUTED.store(muted, Ordering::Relaxed);
}
pub fn sound_muted() -> bool {
    SOUND_MUTED.load(Ordering::Relaxed)
}
/// Whether unfocused windows mute audio output. Overrides [`MUTE_IN_BACKGROUND_ENV`] from now on.
pub fn set_mute_in_background(on: bool) {
    MUTE_IN_BG.store(if on { 2 } else { 1 }, Ordering::Relaxed);
}
pub fn mute_in_background() -> bool {
    match MUTE_IN_BG.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let on = matches!(
                std::env::var(MUTE_IN_BACKGROUND_ENV).map(|v| v.to_ascii_lowercase()).as_deref(),
                Ok("1" | "on" | "true" | "yes")
            );
            let _ = MUTE_IN_BG.compare_exchange(0, if on { 2 } else { 1 }, Ordering::Relaxed, Ordering::Relaxed);
            MUTE_IN_BG.load(Ordering::Relaxed) == 2
        }
    }
}
/// Host window focus state for [`mute_in_background`].
pub fn set_window_focused(focused: bool) {
    WINDOW_FOCUSED.store(focused, Ordering::Relaxed);
}
pub fn window_focused() -> bool {
    WINDOW_FOCUSED.load(Ordering::Relaxed)
}
/// Whether audio output should currently be muted (explicit mute or unfocused under `mute_in_background`).
pub fn effectively_muted() -> bool {
    sound_muted() || (mute_in_background() && !window_focused())
}
pub fn sound_volume() -> u8 {
    SOUND.load(Ordering::Relaxed)
}
pub fn music_volume() -> u8 {
    MUSIC.load(Ordering::Relaxed)
}
pub fn paused() -> bool {
    PAUSED.load(Ordering::Relaxed)
}
/// Slider defaults (sound, music): [`DEFAULT_VOLUME`] both (AUTHORED; the game's are UNRESOLVED).
pub fn default_volumes() -> (u8, u8) {
    (DEFAULT_VOLUME, DEFAULT_VOLUME)
}
/// Gain of a slider value: value / 100, linear (HYPOTHESIS).
pub fn slider_gain(v: u8) -> f32 {
    v.min(100) as f32 / 100.0
}
/// Mixer class gains (non-music voices, music voices) for the sliders: Sound is the master volume
/// ("Controls the volume of all sounds in the game.", SOURCE tooltip `OptionsMenuMasterVolumeTooltip`),
/// Music is multiplied under it (SOURCE tooltip `OptionsMenuMusicVolumeTooltip`).
pub fn class_gains(sound: u8, music: u8) -> (f32, f32) {
    let master = slider_gain(sound);
    (master, master * slider_gain(music))
}

#[cfg(test)]
#[path = "music_tests.rs"]
mod tests;
