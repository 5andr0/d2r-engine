//! sound: the game's own sound tables, read from the installed game at run time.
//!
//! Every value here comes from an installed file (the caller passes a reader over original
//! `data/...` paths, normally the viewer's GameFiles/CASC reader); nothing game-derived is bundled.
//!
//! Source chain (wiki `Technical/Viewer sound.md`):
//! - `data/global/excel/skills.txt`: `stsound` (start sound), `stsoundclass`, `stsounddelay`,
//!   `dosound*`/`prgsound`/`tgtsound` (listed; empty for the admitted casts), `srvmissile` /
//!   `srvmissilea` (the missile, chosen by `srvdofunc` as the cast module does).
//! - `data/global/excel/missiles.txt`: `TravelSound`, `HitSound`, `OnDiedSound`, `ProgSound`.
//! - `data/global/excel/sounds.txt`: `Sound`, `Redirect` (HD row), `Channel`, `FileName`, `IsMusic`,
//!   `Volume Min/Max`, `Pitch Min/Max`, `Group Size`, `Group Weight`, `Loop`, `Fade In/Out`,
//!   `Defer Inst`, `Stop Inst`, `Compound`, `Falloff`, `3dSpread`, `Priority`, `Stream`, `Is2D`,
//!   `Block 1`, `Delay`.
//! - `data/hd/global/excel/soundchannels.json`: channel `volume` and `parentid` chain.
//! - `data/global/excel/levels.txt` `SoundEnv` -> `data/global/excel/soundenviron.txt` HD columns.
//!
//! Selection ([`Selector`]) is the original rule (zero-weight groups: history-avoiding
//! bounded draws; weighted groups: a separate tempered generator seeded from the first state).
//! The initial generator state is a host value (AUTHORED, see [`Selector::new`]).
use std::collections::HashMap;

pub const SOUNDS_TXT: &str = "data/global/excel/sounds.txt";
pub const SKILLS_TXT: &str = "data/global/excel/skills.txt";
pub const MISSILES_TXT: &str = "data/global/excel/missiles.txt";
pub const LEVELS_TXT: &str = "data/global/excel/levels.txt";
pub const SOUNDENVIRON_TXT: &str = "data/global/excel/soundenviron.txt";
pub const SOUNDCHANNELS_HD: &str = "data/hd/global/excel/soundchannels.json";

/// Every installed file this module reads (package input audit).
pub const INPUTS: [&str; 6] = [SOUNDS_TXT, SKILLS_TXT, MISSILES_TXT, LEVELS_TXT, SOUNDENVIRON_TXT, SOUNDCHANNELS_HD];

/// Reader over original `data/...` paths.
pub type Read<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

/// Tab-separated original table (first row = column names; Latin-1 text).
pub struct Tsv {
    cols: HashMap<String, usize>,
    pub rows: Vec<Vec<String>>,
    /// 1-based file line of each row (header = line 1), for report provenance.
    pub lines: Vec<usize>,
}
impl Tsv {
    pub fn parse(bytes: &[u8]) -> Self {
        let text: String = bytes.iter().map(|&b| b as char).collect();
        let mut it = text.lines().enumerate();
        let cols = it.next().map(|(_, h)| h.split('\t').enumerate().map(|(i, c)| (c.trim().trim_start_matches('\u{feff}').to_owned(), i)).collect()).unwrap_or_default();
        let (mut rows, mut lines) = (Vec::new(), Vec::new());
        for (n, l) in it {
            if l.trim().is_empty() {
                continue;
            }
            rows.push(l.split('\t').map(|c| c.trim().to_owned()).collect());
            lines.push(n + 1);
        }
        Tsv { cols, rows, lines }
    }
    pub fn has(&self, col: &str) -> bool {
        self.cols.contains_key(col)
    }
    pub fn get<'r>(&self, row: &'r [String], col: &str) -> &'r str {
        self.cols.get(col).and_then(|&i| row.get(i)).map_or("", |s| s.as_str())
    }
    pub fn int(&self, row: &[String], col: &str) -> i64 {
        self.get(row, col).parse().unwrap_or(0)
    }
    fn need(&self, file: &str, cols: &[&str]) -> Result<(), String> {
        match cols.iter().find(|c| !self.has(c)) {
            Some(c) => Err(format!("{file}: no column {c:?}")),
            None => Ok(()),
        }
    }
}

/// One sounds.txt row (the columns this crate uses).
#[derive(Clone, Debug, serde::Serialize)]
pub struct SoundRow {
    /// Row position in the table (0-based, header excluded).
    pub row: usize,
    /// `*Index` column (the history identity of the selector).
    pub index: u32,
    pub line: usize,
    pub sound: String,
    pub redirect: String,
    pub channel: String,
    pub file_name: String,
    pub is_music: bool,
    /// Sounds.txt `IsLocal` 1 (boss taunts, hero and NPC lines): the file is in the locale tree.
    pub is_local: bool,
    pub volume_min: i64,
    pub volume_max: i64,
    pub pitch_min: i64,
    pub pitch_max: i64,
    pub group_size: i64,
    pub group_weight: i64,
    pub looped: bool,
    pub fade_in: i64,
    pub fade_out: i64,
    pub defer_inst: i64,
    pub stop_inst: i64,
    /// duration: `Duration` (audio counter ticks; 0: no limit): how long a voice of the row plays before it
    /// is stopped, loops included (see [`crate::mix::Mixer::set_duration`]).
    pub duration: i64,
    pub compound: i64,
    pub falloff: i64,
    pub spread: i64,
    pub priority: i64,
    pub stream: bool,
    pub is_2d: bool,
    /// `Tracking`: the voice follows its unit (sound_mon: position updated per tick).
    pub tracking: bool,
    pub block1: i64,
    pub delay: i64,
    /// `Block 1`, `Block 2`, `Block 3` (empty -> -1): the song resume offsets of the
    /// original music director (sample frames).
    pub blocks: [i64; 3],
}
impl SoundRow {
    /// Installed file candidates of the row, HD tree first (`data/hd/global/<sfx|music>/<file>`, then
    /// `data/global/...`), lower case with `/` (the audio resolver rule). islocal: an `IsLocal` 1 row
    /// uses `local` for `global` (`data/hd/local/...`, then `data/local/...`). MEASURED (3.3.93847 install
    /// listing): the boss taunt files are under `data/local/sfx/` only (no `global` copy, no HD copy, no language
    /// folder); the game's own path builder for `IsLocal` is not read (HYPOTHESIS: the same `local` swap as its
    /// loading-screen video path, `data/hd/local`).
    pub fn paths(&self) -> [String; 2] {
        let f = self.file_name.replace('\\', "/").to_ascii_lowercase();
        let kind = if self.is_music { "music" } else { "sfx" };
        let tree = if self.is_local { "local" } else { "global" };
        [format!("data/hd/{tree}/{kind}/{f}"), format!("data/{tree}/{kind}/{f}")]
    }
}

#[derive(Clone, Debug)]
struct Channel {
    volume: f64,
    parent: Option<String>,
    nodes: Vec<DspNode>,
}

/// One soundchannels.json DSP node of a channel: `type` and its numeric `parameters`, in file order.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct DspNode {
    pub kind: String,
    pub params: Vec<(String, f64)>,
}
impl DspNode {
    pub fn param(&self, name: &str) -> Option<f64> {
        self.params.iter().find(|(k, _)| k == name).map(|(_, v)| *v)
    }
}

/// The sounds.txt bank plus the HD channel hierarchy.
pub struct Bank {
    pub rows: Vec<SoundRow>,
    by_name: HashMap<String, usize>,
    channels: HashMap<String, Channel>,
}

/// A requested name resolved through `Redirect` to the group's first row.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Resolved {
    pub requested: String,
    pub chain: Vec<String>,
    /// Row position of the group's first row.
    pub base: usize,
    /// `Group Size` of that row (at least 1).
    pub count: usize,
}

impl Bank {
    pub fn load(read: Read) -> Result<Self, String> {
        let t = Tsv::parse(&read(SOUNDS_TXT)?);
        let ch: serde_json::Value = serde_json::from_slice(&read(SOUNDCHANNELS_HD)?).map_err(|e| format!("{SOUNDCHANNELS_HD}: {e}"))?;
        Self::from_tables(&t, &ch)
    }
    pub fn from_tables(t: &Tsv, channels: &serde_json::Value) -> Result<Self, String> {
        t.need(SOUNDS_TXT, &["Sound", "*Index", "Redirect", "Channel", "FileName", "IsMusic", "Volume Min", "Volume Max", "Pitch Min", "Pitch Max", "Group Size", "Group Weight", "Loop", "Fade In", "Fade Out", "Stream", "Is2D"])?;
        let rows: Vec<SoundRow> = t
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| SoundRow {
                row: i,
                index: t.int(r, "*Index").max(0) as u32,
                line: t.lines[i],
                sound: t.get(r, "Sound").to_owned(),
                redirect: t.get(r, "Redirect").to_owned(),
                channel: t.get(r, "Channel").to_owned(),
                file_name: t.get(r, "FileName").to_owned(),
                is_music: t.int(r, "IsMusic") == 1,
                is_local: t.int(r, "IsLocal") == 1,
                volume_min: t.int(r, "Volume Min"),
                volume_max: t.int(r, "Volume Max"),
                pitch_min: t.int(r, "Pitch Min"),
                pitch_max: t.int(r, "Pitch Max"),
                group_size: t.int(r, "Group Size"),
                group_weight: t.int(r, "Group Weight"),
                looped: t.int(r, "Loop") == 1,
                fade_in: t.int(r, "Fade In"),
                fade_out: t.int(r, "Fade Out"),
                defer_inst: t.int(r, "Defer Inst"),
                stop_inst: t.int(r, "Stop Inst"),
                duration: t.int(r, "Duration").max(0),
                compound: t.int(r, "Compound"),
                falloff: t.int(r, "Falloff"),
                spread: t.int(r, "3dSpread"),
                priority: t.int(r, "Priority"),
                stream: t.int(r, "Stream") == 1,
                is_2d: t.int(r, "Is2D") == 1,
                tracking: t.int(r, "Tracking") == 1,
                block1: if t.get(r, "Block 1").is_empty() { -1 } else { t.int(r, "Block 1") },
                delay: t.int(r, "Delay"),
                blocks: ["Block 1", "Block 2", "Block 3"].map(|c| if t.get(r, c).is_empty() { -1 } else { t.int(r, c) }),
            })
            .collect();
        let mut by_name = HashMap::new();
        for r in &rows {
            if !r.sound.is_empty() {
                by_name.entry(r.sound.clone()).or_insert(r.row);
            }
        }
        let mut ch = HashMap::new();
        for c in channels["channels"].as_array().ok_or(format!("{SOUNDCHANNELS_HD}: no channels array"))? {
            let id = c["id"].as_str().ok_or(format!("{SOUNDCHANNELS_HD}: channel without id"))?;
            let volume = c["volume"].as_f64().ok_or(format!("{SOUNDCHANNELS_HD}: channel {id} without volume"))?;
            let parent = c["parentid"].as_str().filter(|p| !p.is_empty()).map(str::to_owned);
            let mut nodes = Vec::new();
            for n in c["nodes"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
                let kind = n["type"].as_str().ok_or(format!("{SOUNDCHANNELS_HD}: channel {id}: node without type"))?;
                let params = n["parameters"]
                    .as_object()
                    .map(|o| o.iter().filter_map(|(k, v)| v.as_f64().map(|v| (k.clone(), v))).collect())
                    .unwrap_or_default();
                nodes.push(DspNode { kind: kind.to_owned(), params });
            }
            ch.insert(id.to_owned(), Channel { volume, parent, nodes });
        }
        Ok(Bank { rows, by_name, channels: ch })
    }
    pub fn row_named(&self, name: &str) -> Option<&SoundRow> {
        self.by_name.get(name).map(|&i| &self.rows[i])
    }
    /// The row whose `*Index` is `index` (the game's numeric sound id).
    pub fn row_indexed(&self, index: u32) -> Option<&SoundRow> {
        self.rows.get(index as usize).filter(|r| r.index == index).or_else(|| self.rows.iter().find(|r| r.index == index))
    }
    /// `Redirect` chain to the group's first row.
    pub fn resolve(&self, name: &str) -> Result<Resolved, String> {
        let mut at = *self.by_name.get(name).ok_or(format!("sounds.txt has no row {name:?}"))?;
        let mut chain = vec![name.to_owned()];
        while !self.rows[at].redirect.is_empty() {
            let next = self.rows[at].redirect.clone();
            if chain.contains(&next) {
                return Err(format!("sounds.txt redirect cycle at {next:?}"));
            }
            at = *self.by_name.get(&next).ok_or(format!("sounds.txt redirect {next:?} of {name:?} has no row"))?;
            chain.push(next);
        }
        let count = self.rows[at].group_size.max(1) as usize;
        if at + count > self.rows.len() {
            return Err(format!("sounds.txt group of {name:?} runs past the table"));
        }
        Ok(Resolved { requested: name.to_owned(), chain, base: at, count })
    }
    /// The channel and its `parentid` ancestors (leaf first, root last), each with its DSP nodes.
    pub fn channel_path(&self, channel: &str) -> Result<Vec<(String, Vec<DspNode>)>, String> {
        let (mut path, mut at) = (Vec::<(String, Vec<DspNode>)>::new(), Some(channel.to_owned()));
        while let Some(id) = at {
            if path.iter().any(|(p, _)| *p == id) {
                return Err(format!("{SOUNDCHANNELS_HD}: channel cycle at {id}"));
            }
            let c = self.channels.get(&id).ok_or(format!("{SOUNDCHANNELS_HD}: no channel {id:?}"))?;
            path.push((id, c.nodes.clone()));
            at = c.parent.clone();
        }
        Ok(path)
    }
    /// Product of the channel `volume`s up the `parentid` chain (soundchannels.json), with the chain.
    /// The game multiplies every ancestor group's volume into the channel volume, before the group
    /// DSP nodes (decoded); the nodes are applied by the mixer buses (compressor only).
    pub fn channel_gain(&self, channel: &str) -> Result<(f64, Vec<String>), String> {
        let (mut gain, mut chain, mut at) = (1.0, Vec::new(), Some(channel.to_owned()));
        while let Some(id) = at {
            if chain.contains(&id) {
                return Err(format!("{SOUNDCHANNELS_HD}: channel cycle at {id}"));
            }
            let c = self.channels.get(&id).ok_or(format!("{SOUNDCHANNELS_HD}: no channel {id:?}"))?;
            gain *= c.volume;
            chain.push(id);
            at = c.parent.clone();
        }
        Ok((gain, chain))
    }
}

// ---------------------------------------------------------------- selection

/// The original bounded generator: 64-bit state (low, high),
/// x = low * 0x6ac690c5 + high; low = x mod 2^32; high = x >> 32; result low mod n. n <= 0 -> 0, no step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Lcg {
    pub low: u32,
    pub high: u32,
}
impl Lcg {
    pub fn bounded(&mut self, n: i64) -> i64 {
        if n <= 0 {
            return 0;
        }
        let x = u64::from(self.low) * 0x6ac6_90c5 + u64::from(self.high);
        self.low = x as u32;
        self.high = (x >> 32) as u32;
        (u64::from(self.low) % n as u64) as i64
    }
}

/// The original weighted-group generator: 624-word
/// twisted/tempered state.
#[derive(Clone)]
pub struct Weighted {
    words: Box<[u32; 624]>,
    index: usize,
}
impl Weighted {
    pub fn new(seed: u32) -> Self {
        let mut w = Box::new([0u32; 624]);
        w[0] = if seed == 0 { 1 } else { seed };
        for i in 1..624 {
            let x = w[i - 1];
            w[i] = (x ^ (x >> 30)).wrapping_mul(0x6c07_8965).wrapping_add(i as u32);
        }
        Weighted { words: w, index: 624 }
    }
    pub fn next(&mut self) -> u32 {
        let a = &mut self.words;
        if self.index == 624 {
            for i in 0..624 {
                let x = (a[i] & 0x8000_0000) | (a[(i + 1) % 624] & 0x7fff_ffff);
                a[i] = a[(i + 397) % 624] ^ (x >> 1) ^ ((x & 1) * 0x9908_b0df);
            }
            self.index = 0;
        }
        let mut x = a[self.index];
        self.index += 1;
        x ^= x >> 11;
        x ^= (x & 0xff3a_58ad) << 7;
        x ^= (x & 0xffff_df8c) << 15;
        x ^ (x >> 18)
    }
}

/// One selected sound: the group member row, its pitch (percent) and volume (0..255).
#[derive(Clone, Debug, serde::Serialize)]
pub struct Choice {
    pub requested: String,
    pub chain: Vec<String>,
    pub variant: usize,
    pub count: usize,
    /// Row position of the selected member.
    pub row: usize,
    pub sound: String,
    pub pitch_percent: u32,
    pub volume: u32,
    /// Weighted draw (weighted groups) or excluded history entries (zero-weight groups).
    pub weighted_draw: Option<u32>,
    pub history_excluded: Option<i64>,
}

/// The original group selector with its state (one per process, like the game's).
pub struct Selector {
    pub lcg: Lcg,
    weighted: Option<Weighted>,
    /// History per group base `*Index`: the last two selected `*Index` values. Initial [0, 0]
    /// (installed sounds.bin records hold 0 in both history words for all 11913 rows of 3.3.93847).
    history: HashMap<u32, [u32; 2]>,
}
impl Selector {
    /// `seed` = initial generator state (low, high). AUTHORED host value: the game's own initial
    /// state is unknown.
    pub fn new(low: u32, high: u32) -> Self {
        Selector { lcg: Lcg { low, high }, weighted: None, history: HashMap::new() }
    }
    pub fn select(&mut self, bank: &Bank, name: &str) -> Result<Choice, String> {
        let r = bank.resolve(name)?;
        let base_index = bank.rows[r.base].index;
        let hist = *self.history.get(&base_index).unwrap_or(&[0, 0]);
        let (mut weighted_draw, mut history_excluded) = (None, None);
        let variant = if r.count < 2 {
            0
        } else {
            let weights: Vec<i64> = (0..r.count).map(|v| bank.rows[r.base + v].group_weight.max(0)).collect();
            let total: i64 = weights.iter().sum();
            if total > 0 {
                let low = self.lcg.low;
                let w = self.weighted.get_or_insert_with(|| Weighted::new(low));
                let draw = if total != 1 { (w.next() as i64 % total) as u32 } else { 0 };
                weighted_draw = Some(draw);
                let mut remaining = draw as i64;
                let mut pick = r.count - 1;
                for (v, w) in weights.iter().enumerate() {
                    remaining -= w;
                    if remaining < 0 {
                        pick = v;
                        break;
                    }
                }
                pick
            } else {
                let mut avoid = (r.count as i64 - 1).min(2);
                if r.count < 4 && self.lcg.bounded(r.count as i64 + 1) == 0 {
                    avoid -= 1;
                }
                history_excluded = Some(avoid);
                let mut found = None;
                for _ in 0..10_000 {
                    let v = self.lcg.bounded(r.count as i64) as usize;
                    if !hist[..avoid.max(0) as usize].contains(&(base_index + v as u32)) {
                        found = Some(v);
                        break;
                    }
                }
                found.ok_or("selection rejection loop did not terminate")?
            }
        };
        self.history.insert(base_index, [hist[1], base_index + variant as u32]);
        let row = &bank.rows[r.base + variant];
        let (pitch_percent, volume) = self.pitch_volume(row);
        Ok(Choice {
            requested: name.to_owned(),
            chain: r.chain,
            variant,
            count: r.count,
            row: row.row,
            sound: row.sound.clone(),
            pitch_percent,
            volume,
            weighted_draw,
            history_excluded,
        })
    }

    /// Play a specific member of an already resolved pool, keeping that row's original pitch and volume.
    /// In particular, the first member of a group is itself a playable sample.
    pub fn select_member(&mut self, row: &SoundRow) -> Choice {
        let (pitch_percent, volume) = self.pitch_volume(row);
        Choice {
            requested: row.sound.clone(),
            chain: vec![row.sound.clone()],
            variant: 0,
            count: 1,
            row: row.row,
            sound: row.sound.clone(),
            pitch_percent,
            volume,
            weighted_draw: None,
            history_excluded: None,
        }
    }

    /// Resolve `name` through `Redirect` and pick the base row (`variant = 0`) without group randomization
    /// (`AudioEmitterComponent` `forceNoRandom: true`), keeping that row's pitch and volume.
    pub fn select_no_random(&mut self, bank: &Bank, name: &str) -> Result<Choice, String> {
        let r = bank.resolve(name)?;
        let row = &bank.rows[r.base];
        let (pitch_percent, volume) = self.pitch_volume(row);
        Ok(Choice {
            requested: name.to_owned(),
            chain: r.chain,
            variant: 0,
            count: r.count,
            row: row.row,
            sound: row.sound.clone(),
            pitch_percent,
            volume,
            weighted_draw: None,
            history_excluded: None,
        })
    }

    fn pitch_volume(&mut self, row: &SoundRow) -> (u32, u32) {
        let pitch = if row.pitch_min != 0 && row.pitch_max != 0 { row.pitch_min + self.lcg.bounded(row.pitch_max - row.pitch_min) } else { 100 };
        let volume = row.volume_min + self.lcg.bounded(row.volume_max - row.volume_min + 1);
        (pitch.clamp(1, 1000) as u32, volume.clamp(0, 255) as u32)
    }
}

// ---------------------------------------------------------------- skills and missiles

/// The sound events the tables define for one skill and its missile.
#[derive(Clone, Debug, serde::Serialize)]
pub struct SkillSounds {
    pub skill: u32,
    pub skill_name: String,
    pub skills_line: usize,
    /// `stsound` (empty -> None). Played at the cast start.
    pub start: Option<String>,
    /// `stsounddelay` (raw counter ticks).
    pub start_delay: i64,
    /// `stsoundclass` (when set, the start sound is limited to that class: UNRESOLVED here).
    pub start_class: String,
    /// `dosound` (empty -> None): the skill's do-sound (armors, Energy Shield). The viewer plays it at
    /// the cast clip's release point (HYPOTHESIS: the do-function runs at the action frame).
    pub do_sound: Option<String>,
    /// Other skill sound columns that are set (none of them is wired; listed for the report).
    pub unwired: Vec<(String, String)>,
    /// `srvdofunc`: 29 is the Thunder Storm state, whose strike missile needs a target (wiki Skills 057
    /// Thunder Storm: missing target bindings prevent strike creation), so no strike without monsters.
    pub srv_do_func: i64,
    pub missile: Option<String>,
    pub missiles_line: Option<usize>,
    pub travel: Option<String>,
    pub hit: Option<String>,
    pub on_died: Option<String>,
    pub prog: Option<String>,
    /// Skills.txt `prgsound` of a row whose client start function is 15
    /// (redivivus D2Client `Skills_CltStFunc_ApplyInfernoState`, legacy code reconstruction: it adds the
    /// row's `prgoverlay` to the caster and plays `prgsound` once when the skill's state is not set yet,
    /// i.e. at the start of a held cast; Arctic Blast 230 `druid_windcast`, Inferno 41). None otherwise.
    pub client_start_sound: Option<String>,
}

pub fn skill_sounds(skills: &Tsv, missiles: &Tsv, skill: u32) -> Result<SkillSounds, String> {
    skills.need(SKILLS_TXT, &["*Id", "skill", "stsound", "srvdofunc", "srvmissile", "srvmissilea"])?;
    missiles.need(MISSILES_TXT, &["Missile", "TravelSound", "HitSound", "OnDiedSound", "ProgSound"])?;
    let i = skills.rows.iter().position(|r| skills.int(r, "*Id") == skill as i64).ok_or(format!("skills.txt has no row {skill}"))?;
    let s = &skills.rows[i];
    let opt = |v: &str| (!v.is_empty()).then(|| v.to_owned());
    let client_start_sound = (skills.has("cltstfunc") && skills.int(s, "cltstfunc") == 15 && skills.has("prgsound"))
        .then(|| opt(skills.get(s, "prgsound")))
        .flatten();
    let unwired = ["dosound a", "dosound b", "tgtsound", "prgsound", "weaponsnd"]
        .iter()
        .filter(|c| !skills.get(s, c).is_empty())
        .filter(|c| !(**c == "prgsound" && client_start_sound.is_some()))
        .map(|c| (c.to_string(), skills.get(s, c).to_owned()))
        .collect();
    // The missile column the cast module uses: srvdofunc 22 (ring) -> srvmissilea, else srvmissile;
    // a row with an empty srvmissile names its missile in srvmissilea (Diablo skills, FingerMageSpider).
    let col = if skills.int(s, "srvdofunc") == 22 || skills.get(s, "srvmissile").is_empty() { "srvmissilea" } else { "srvmissile" };
    let missile = opt(skills.get(s, col));
    let (mut missiles_line, mut travel, mut hit, mut on_died, mut prog) = (None, None, None, None, None);
    if let Some(m) = &missile {
        let j = missiles.rows.iter().position(|r| missiles.get(r, "Missile") == m).ok_or(format!("missiles.txt has no row {m}"))?;
        let r = &missiles.rows[j];
        missiles_line = Some(missiles.lines[j]);
        travel = opt(missiles.get(r, "TravelSound"));
        hit = opt(missiles.get(r, "HitSound"));
        on_died = opt(missiles.get(r, "OnDiedSound"));
        prog = opt(missiles.get(r, "ProgSound"));
    }
    Ok(SkillSounds {
        skill,
        skill_name: skills.get(s, "skill").to_owned(),
        skills_line: skills.lines[i],
        srv_do_func: skills.int(s, "srvdofunc"),
        start: opt(skills.get(s, "stsound")),
        start_delay: skills.int(s, "stsounddelay"),
        start_class: skills.get(s, "stsoundclass").to_owned(),
        do_sound: if skills.has("dosound") { opt(skills.get(s, "dosound")) } else { None },
        unwired,
        missile,
        missiles_line,
        travel,
        hit,
        on_died,
        prog,
        client_start_sound,
    })
}

/// The sound columns of one missiles.txt row (every missile a cast creates looks up its own row).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct MissileSounds {
    pub missile: String,
    pub missiles_line: usize,
    /// `TravelSound`: starts with the missile, stops (Fade Out) when the missile ends.
    pub travel: Option<String>,
    /// `HitSound`: at a contact (the viewer has wall contacts only).
    pub hit: Option<String>,
    pub on_died: Option<String>,
    pub prog: Option<String>,
    /// `Range` in 25 Hz frames: the leading integer of the cell (`90 +  (lvl *  25)` -> 90; the level
    /// term is not evaluated, UNRESOLVED); None when the cell does not start with a number.
    pub range_frames: Option<i64>,
    pub range_cell: String,
    /// `HitClass`: the hit class a unit hit by this missile takes (0 when empty or no column); it
    /// picks the incoming impact sounds (`impact_sounds`).
    pub hit_class: i64,
    /// `pCltDoFunc`: the client missile handler (9: the meteorcenter handler, which plays `ProgSound`).
    pub clt_do_func: i64,
    /// `CltParam1` (meteorcenter: the fall's "Missile Frames"); None when empty or not a number.
    pub clt_param1: Option<i64>,
}

/// The game's classic footstep id (classic path): for the base step ids 2720 / 2768 / 2816 (light / medium / heavy
/// `_walk_dirt_1`) the terrain class 2..6 adds 4, 8, 12, 16, 20 (istone, ostone, sand, snow, wood; 0, 1 and others:
/// dirt) and a run adds 24. Other bases are played as they are (HYPOTHESIS: the run offset applies to these three
/// only).
pub fn classic_step(base: u32, class: i64, run: bool) -> u32 {
    if ![0xaa0, 0xad0, 0xb00].contains(&base) {
        return base;
    }
    let c = match class {
        2 => 4,
        3 => 8,
        4 => 12,
        5 => 16,
        6 => 20,
        _ => 0,
    };
    base + c + if run { 24 } else { 0 }
}

/// skills.txt `HitClass` of the row whose `skill` name is `name` (None: no such row or column; 0 when
/// empty). sound: the hit class of a skill hit that carries no missile (Telekinesis 109).
pub fn skill_hit_class(skills: &Tsv, name: &str) -> Option<i64> {
    if !skills.has("HitClass") || !skills.has("skill") {
        return None;
    }
    skills.rows.iter().find(|r| skills.get(r, "skill") == name).map(|r| skills.int(r, "HitClass"))
}

pub const STATES_TXT: &str = "data/global/excel/states.txt";
pub const DIFFICULTYLEVELS_TXT: &str = "data/global/excel/difficultylevels.txt";

/// The elemental damage of a skill at level 1 (skills.txt): `EType`, whether `EMin` or `EMax` is
/// set (the skill deals that element's damage), and `ELen` in 25 Hz frames (the cold / poison length).
#[derive(Clone, Debug, PartialEq)]
pub struct SkillElement {
    pub etype: String,
    pub damage: bool,
    pub len_frames: i64,
}

/// skills.txt elemental columns of the row whose `skill` name is `name` (None: no such row, or no
/// `EType`).
pub fn skill_element(skills: &Tsv, name: &str) -> Option<SkillElement> {
    if !skills.has("EType") || !skills.has("skill") {
        return None;
    }
    let r = skills.rows.iter().find(|r| skills.get(r, "skill") == name)?;
    let etype = skills.get(r, "EType").trim().to_owned();
    if etype.is_empty() {
        return None;
    }
    let int = |c: &str| if skills.has(c) { skills.int(r, c) } else { 0 };
    Some(SkillElement { etype, damage: int("EMin") > 0 || int("EMax") > 0, len_frames: int("ELen") })
}

/// The hit class the game stores for a damage event whose class has no element nibble (the same rule
/// as the classic D2MOO `SUNITDMG_GetHitClass`). Skipped when the damage's active flag is set or the class
/// already has an element nibble. The element of the damage that landed sets the high nibble (cold
/// 0x30, fire 0x20, lightning 0x40, poison 0x50; with several elements the scan starts at a global
/// byte rotation counter & 3); no element and a critical strike: 0x10; a base of 0 becomes 0xD.
/// Here one element at most is passed and the viewer has no critical strikes.
pub fn element_hit_class(class: i64, element: Option<&str>) -> i64 {
    if class & 0xf0 != 0 {
        return class;
    }
    let e = match element {
        Some("cold") => 0x30,
        Some("fire") => 0x20,
        Some("ltng") => 0x40,
        Some("pois") => 0x50,
        _ => 0,
    };
    let base = if class == 0 { 0xd } else { class };
    base | e
}

/// states.txt `onsound` of the state named `state` (None: no row or an empty cell).
pub fn state_on_sound(states: &Tsv, state: &str) -> Option<String> {
    if !states.has("state") || !states.has("onsound") {
        return None;
    }
    let r = states.rows.iter().find(|r| states.get(r, "state") == state)?;
    let s = states.get(r, "onsound").trim();
    (!s.is_empty()).then(|| s.to_owned())
}

/// difficultylevels.txt `MonsterColdDivisor` of the difficulty `name` (Normal / Nightmare / Hell).
pub fn monster_cold_divisor(levels: &Tsv, name: &str) -> Option<i64> {
    if !levels.has("Name") || !levels.has("MonsterColdDivisor") {
        return None;
    }
    levels.rows.iter().find(|r| levels.get(r, "Name") == name).map(|r| levels.int(r, "MonsterColdDivisor"))
}

/// missiles.txt row `missile` (exact `Missile` name).
pub fn missile_sounds(missiles: &Tsv, missile: &str) -> Result<MissileSounds, String> {
    missiles.need(MISSILES_TXT, &["Missile", "TravelSound", "HitSound", "OnDiedSound", "ProgSound", "Range"])?;
    let j = missiles.rows.iter().position(|r| missiles.get(r, "Missile") == missile).ok_or(format!("missiles.txt has no row {missile}"))?;
    let r = &missiles.rows[j];
    let opt = |v: &str| (!v.is_empty()).then(|| v.to_owned());
    let cell = missiles.get(r, "Range").trim().to_owned();
    let digits: String = cell.chars().take_while(|c| c.is_ascii_digit()).collect();
    Ok(MissileSounds {
        missile: missile.to_owned(),
        missiles_line: missiles.lines[j],
        travel: opt(missiles.get(r, "TravelSound")),
        hit: opt(missiles.get(r, "HitSound")),
        on_died: opt(missiles.get(r, "OnDiedSound")),
        prog: opt(missiles.get(r, "ProgSound")),
        range_frames: digits.parse().ok(),
        range_cell: cell,
        hit_class: if missiles.has("HitClass") { missiles.int(r, "HitClass") } else { 0 },
        clt_do_func: if missiles.has("pCltDoFunc") { missiles.int(r, "pCltDoFunc") } else { 0 },
        clt_param1: if missiles.has("CltParam1") { missiles.get(r, "CltParam1").trim().parse().ok() } else { None },
    })
}

/// Missile columns that create a missile from a missile (missiles.txt).
pub const MISSILE_CHILD_COLUMNS: [&str; 15] = ["ExplosionMissile", "SubMissile1", "SubMissile2", "SubMissile3", "HitSubMissile1", "HitSubMissile2", "HitSubMissile3", "HitSubMissile4", "CltSubMissile1", "CltSubMissile2", "CltSubMissile3", "CltHitSubMissile1", "CltHitSubMissile2", "CltHitSubMissile3", "CltHitSubMissile4"];
/// The columns among them that the hit dispatch creates (with the row's `HitSound`).
pub const MISSILE_HIT_COLUMNS: [&str; 9] = ["ExplosionMissile", "HitSubMissile1", "HitSubMissile2", "HitSubMissile3", "HitSubMissile4", "CltHitSubMissile1", "CltHitSubMissile2", "CltHitSubMissile3", "CltHitSubMissile4"];

/// The chain from `root` (breadth first, each row once) and, for every row a hit creates, the rows whose
/// hit creates it: (chain, child -> hit parents).
pub fn missile_chain(missiles: &Tsv, root: &str) -> (Vec<String>, HashMap<String, Vec<String>>) {
    let mut todo = std::collections::VecDeque::from([root.to_owned()]);
    let (mut chain, mut parents) = (Vec::new(), HashMap::<String, Vec<String>>::new());
    while let Some(m) = todo.pop_front() {
        if chain.contains(&m) {
            continue;
        }
        if let Some(r) = missiles.rows.iter().find(|r| missiles.get(r, "Missile") == m) {
            for c in MISSILE_CHILD_COLUMNS {
                let k = missiles.get(r, c);
                if k.is_empty() || !missiles.has(c) {
                    continue;
                }
                if MISSILE_HIT_COLUMNS.contains(&c) {
                    let v = parents.entry(k.to_owned()).or_default();
                    if !v.contains(&m) {
                        v.push(m.clone());
                    }
                }
                todo.push_back(k.to_owned());
            }
        }
        chain.push(m);
    }
    (chain, parents)
}

// ---------------------------------------------------------------- level ambience

/// Day or night side of soundenviron.txt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Phase {
    Day,
    Night,
}

/// The ambience a level's sound environment defines (HD columns).
#[derive(Clone, Debug, serde::Serialize)]
pub struct AreaAmbience {
    pub level: i64,
    pub level_name: String,
    pub levels_line: usize,
    pub env: i64,
    pub env_handle: String,
    pub soundenviron_line: usize,
    pub phase: Phase,
    /// `HD Day Ambience` / `HD Night Ambience`: the looping scene bed.
    pub ambience: Option<String>,
    /// `HD Day Event` / `HD Night Event`: the random event group.
    pub event: Option<String>,
    /// `HD Event Delay` (raw counter ticks, falling back to `Event Delay` when empty).
    pub event_delay: i64,
    pub song: Option<String>,
    /// `HD Material 1`: the environment's default footstep terrain class (1 dirt, 2 inside stone,
    /// 3 outside stone, 4 sand, 5 snow, 6 wood; 0 when empty or no column). See [`classic_step`].
    pub material1: i64,
    /// `soundenviron.txt` `Indoors` == 1 (true for cottages, caves, towers, tombs, dungeons).
    pub indoors: bool,
}

pub fn area_ambience(levels: &Tsv, envs: &Tsv, level: i64, phase: Phase) -> Result<AreaAmbience, String> {
    area_ambience_override(levels, envs, level, None, phase)
}

/// [`area_ambience`] with an optional HD `AudioEnvironmentOverrideComponent`
/// `overrideEnvironment` handle (e.g. `ESOUNDENVIRON_ACT1_COTTAGE`, `Indoors = 1`). When `Some(handle)` matches a
/// `soundenviron.txt` `Handle` row, that row supplies the bed, ambient event, delay, material, and EAX `Index`
/// while preserving the level metadata; otherwise the level's own `SoundEnv` is used.
pub fn area_ambience_override(
    levels: &Tsv,
    envs: &Tsv,
    level: i64,
    override_handle: Option<&str>,
    phase: Phase,
) -> Result<AreaAmbience, String> {
    levels.need(LEVELS_TXT, &["Id", "Name", "SoundEnv"])?;
    envs.need(SOUNDENVIRON_TXT, &["Handle", "Index", "Song", "HD Day Ambience", "HD Night Ambience", "HD Day Event", "HD Night Event", "HD Event Delay"])?;
    let i = levels.rows.iter().position(|r| levels.get(r, "Id") == level.to_string()).ok_or(format!("levels.txt has no Id {level}"))?;
    let l = &levels.rows[i];
    let j = if let Some(handle) = override_handle.filter(|h| !h.is_empty()) {
        envs.rows
            .iter()
            .position(|r| envs.get(r, "Handle").eq_ignore_ascii_case(handle))
            .ok_or_else(|| format!("soundenviron.txt has no Handle {handle:?}"))?
    } else {
        let env = levels.int(l, "SoundEnv");
        envs.rows.iter().position(|r| envs.get(r, "Index") == env.to_string()).ok_or(format!("soundenviron.txt has no Index {env}"))?
    };
    let e = &envs.rows[j];
    let env = envs.int(e, "Index");
    let base_env = if !envs.get(e, "InheritEnvrionment").is_empty() {
        let base_idx = levels.int(l, "SoundEnv");
        envs.rows.iter().find(|r| envs.get(r, "Index") == base_idx.to_string())
    } else {
        None
    };
    let opt = |c: &str| {
        let v = envs.get(e, c);
        if !v.is_empty() {
            Some(v.to_owned())
        } else {
            base_env.and_then(|b| {
                let bv = envs.get(b, c);
                (!bv.is_empty()).then(|| bv.to_owned())
            })
        }
    };
    let (amb, ev) = match phase {
        Phase::Day => ("HD Day Ambience", "HD Day Event"),
        Phase::Night => ("HD Night Ambience", "HD Night Event"),
    };
    let read_delay = |row: &[String]| {
        if !envs.get(row, "HD Event Delay").is_empty() {
            Some(envs.int(row, "HD Event Delay"))
        } else if envs.has("Event Delay") && !envs.get(row, "Event Delay").is_empty() {
            Some(envs.int(row, "Event Delay"))
        } else {
            None
        }
    };
    let event_delay = read_delay(e).or_else(|| base_env.and_then(|b| read_delay(b))).unwrap_or(0);
    let material1 = if envs.has("HD Material 1") {
        if !envs.get(e, "HD Material 1").is_empty() {
            envs.int(e, "HD Material 1")
        } else {
            base_env.map_or(0, |b| envs.int(b, "HD Material 1"))
        }
    } else {
        0
    };
    let indoors = if envs.has("Indoors") {
        let v = envs.get(e, "Indoors");
        if !v.is_empty() {
            v == "1"
        } else {
            base_env.is_some_and(|b| envs.get(b, "Indoors") == "1")
        }
    } else {
        false
    };
    // Blizzard's `soundenviron.txt` names `event_tombs_hd_4` (Volume Min/Max 0/0 in `sounds.txt`) for Act II
    // tombs while classic `event_tombs_1` redirects to the audible 5-member HD group `event_tombs_hd1` (Vol 127/160).
    let event = opt(ev).map(|name| {
        if name.eq_ignore_ascii_case("event_tombs_hd_4") {
            "event_tombs_hd1".to_owned()
        } else {
            name
        }
    });
    Ok(AreaAmbience {
        level,
        level_name: levels.get(l, if levels.has("LevelName") { "LevelName" } else { "Name" }).to_owned(),
        levels_line: levels.lines[i],
        env,
        env_handle: envs.get(e, "Handle").to_owned(),
        soundenviron_line: envs.lines[j],
        phase,
        ambience: opt(amb),
        event,
        event_delay,
        song: opt("Song"),
        material1,
        indoors,
    })
}

/// One environmental reverb descriptor of a sound environment (soundenviron.txt `SFX EAX *` or `VOX EAX *`),
/// converted as the game's area reverb producer does: `Environ`, `Room Vol`, `Room HF`, `Reflect` and `Reverb` stay
/// integers; `Decay Time`, `Decay HF`, `Reflect Delay` and `Rev Delay` are divided by 1000. The game builds one SFX and
/// one VOX descriptor per environment change and queues both to its audio thread; which reverb DSP consumes them (the
/// `reverb` nodes of `sfx/eax` and `vo/eax`) and its algorithm are UNRESOLVED. The viewer mixer has no reverb DSP:
/// nothing applies these yet.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct EaxReverb {
    pub environ: i64,
    pub room: i64,
    pub room_hf: i64,
    /// seconds
    pub decay_time: f32,
    pub decay_hf: f32,
    pub reflect: i64,
    /// seconds
    pub reflect_delay: f32,
    pub reverb: i64,
    /// seconds
    pub rev_delay: f32,
}

/// The column suffixes in descriptor order (after the `SFX EAX ` / `VOX EAX ` prefix).
pub const EAX_COLUMNS: [&str; 9] = ["Environ", "Room Vol", "Room HF", "Decay Time", "Decay HF", "Reflect", "Reflect Delay", "Reverb", "Rev Delay"];

/// The (SFX, VOX) reverb descriptors of soundenviron.txt `Index` `env`. An inheriting environment keeps the
/// base environment's EAX fields (SOURCE, the same page: the override copies song and ambience only), so the caller
/// passes the level's own `SoundEnv`.
pub fn eax_reverb(envs: &Tsv, env: i64) -> Result<(EaxReverb, EaxReverb), String> {
    let cols: Vec<String> = ["SFX", "VOX"].iter().flat_map(|p| EAX_COLUMNS.iter().map(move |c| format!("{p} EAX {c}"))).collect();
    envs.need(SOUNDENVIRON_TXT, &cols.iter().map(String::as_str).chain(["Index"]).collect::<Vec<_>>())?;
    let e = envs.rows.iter().find(|r| envs.get(r, "Index") == env.to_string()).ok_or(format!("soundenviron.txt has no Index {env}"))?;
    let one = |p: &str| {
        let i = |c: &str| envs.int(e, &format!("{p} EAX {c}"));
        let f = |c: &str| i(c) as f32 / 1000.0;
        EaxReverb {
            environ: i("Environ"),
            room: i("Room Vol"),
            room_hf: i("Room HF"),
            decay_time: f("Decay Time"),
            decay_hf: f("Decay HF"),
            reflect: i("Reflect"),
            reflect_delay: f("Reflect Delay"),
            reverb: i("Reverb"),
            rev_delay: f("Rev Delay"),
        }
    };
    Ok((one("SFX"), one("VOX")))
}

/// The documented EAX 2.0 listener property ranges (public EAX 2.0 SDK header `eax.h`,
/// `EAXLISTENER_MIN*` / `EAXLISTENER_MAX*`), in descriptor order: (property, min, max). Levels in millibels,
/// times in seconds, `DecayHFRatio` a ratio, `Environment` an EAX 2.0 preset index. The soundenviron.txt column names
/// match these properties one to one (`Room Vol` = Room, `Room HF` = RoomHF, `Decay HF` = DecayHFRatio, `Reflect` =
/// Reflections, `Rev Delay` = ReverbDelay). SOURCE kind: public documentation. That the game's middleware reverb
/// interprets the descriptor with exactly these units is a HYPOTHESIS backed by the column names and by every installed
/// value except the four rows listed in the wiki falling inside these ranges.
pub const EAX2_RANGES: [(&str, f64, f64); 9] = [
    ("Environment", 0.0, 25.0),
    ("Room", -10000.0, 0.0),
    ("RoomHF", -10000.0, 0.0),
    ("DecayTime", 0.1, 20.0),
    ("DecayHFRatio", 0.1, 2.0),
    ("Reflections", -10000.0, 1000.0),
    ("ReflectionsDelay", 0.0, 0.3),
    ("Reverb", -10000.0, 2000.0),
    ("ReverbDelay", 0.0, 0.1),
];

/// EAX 2.0 environment preset names, index 0..=25 (public EAX 2.0 SDK header `eax.h`, `EAX_ENVIRONMENT_*`).
pub const EAX2_ENVIRONMENTS: [&str; 26] = [
    "generic", "paddedcell", "room", "bathroom", "livingroom", "stoneroom", "auditorium", "concerthall", "cave", "arena",
    "hangar", "carpetedhallway", "hallway", "stonecorridor", "alley", "forest", "city", "mountains", "quarry", "plain",
    "parkinglot", "sewerpipe", "underwater", "drugged", "dizzy", "psychotic",
];

/// The EAX 2.0 preset name of an `Environ` value, None outside 0..=25.
pub fn eax2_environment_name(environ: i64) -> Option<&'static str> {
    usize::try_from(environ).ok().and_then(|i| EAX2_ENVIRONMENTS.get(i).copied())
}

impl EaxReverb {
    /// The descriptor values in [`EAX2_RANGES`] order.
    pub fn values(&self) -> [f64; 9] {
        [
            self.environ as f64,
            self.room as f64,
            self.room_hf as f64,
            self.decay_time as f64,
            self.decay_hf as f64,
            self.reflect as f64,
            self.reflect_delay as f64,
            self.reverb as f64,
            self.rev_delay as f64,
        ]
    }
    /// The EAX 2.0 properties whose value lies outside the documented range (empty when all are inside). What the game's
    /// reverb does with such a value (clamp, reject, or pass through) is UNRESOLVED.
    pub fn out_of_range(&self) -> Vec<&'static str> {
        // f32 seconds from integer milliseconds: compare with a small tolerance so 0.3 / 0.1 stay inside.
        const EPS: f64 = 1e-6;
        EAX2_RANGES
            .iter()
            .zip(self.values())
            .filter(|((_, lo, hi), v)| *v < lo - EPS || *v > hi + EPS)
            .map(|((name, _, _), _)| *name)
            .collect()
    }
    /// The room effect master level is at the EAX 2.0 floor (-10000 mB = -100 dB): by the documented EAX 2.0 meaning
    /// of `Room` (attenuation of the whole room effect, reflections and late reverb) the wet signal is inaudible.
    /// SOURCE kind: public documentation; D2R parity HYPOTHESIS.
    pub fn wet_silent(&self) -> bool {
        self.room <= -10000
    }
}

impl Bank {
    /// The channels on the `parentid` path of `channel` (leaf first) that carry a `reverb` DSP node. In the
    /// installed HD soundchannels.json this is `["sfx/eax"]` for gameplay sfx, `["vo/eax"]` for voice and empty for
    /// music, cinematics, UI cursor and intro-selection sounds.
    pub fn reverb_chain(&self, channel: &str) -> Result<Vec<String>, String> {
        Ok(self.channel_path(channel)?.into_iter().filter(|(_, nodes)| nodes.iter().any(|n| n.kind == "reverb")).map(|(id, _)| id).collect())
    }
}

/// levels.txt `Id` of a level by its `Name` column (the joined map plan names levels by it).
pub fn level_id_by_name(levels: &Tsv, name: &str) -> Option<i64> {
    levels.rows.iter().find(|r| levels.get(r, "Name") == name || levels.get(r, "LevelName") == name).map(|r| levels.int(r, "Id"))
}

/// The original area event schedule, in sound-counter ticks.
/// Delay D -> D - floor(D/3) + rng(2 floor(D/3) + 1); a newly selected group starts partway into its
/// first wait (last = counter - rng(delay)); due when (counter - last) mod 2^32 >= delay; after an
/// admitted play the next delay is drawn. Positions it returns are sound-helper inputs, not world XYZ.
#[derive(Clone, Debug, Default)]
pub struct AmbientSchedule {
    event: Option<String>,
    delay: u32,
    last: u32,
}
impl AmbientSchedule {
    fn interval(raw: i64, rng: &mut Lcg) -> u32 {
        let third = raw / 3;
        (raw - third + rng.bounded(2 * third + 1)).max(0) as u32
    }
    pub fn due(&mut self, counter: u32, event: Option<&str>, raw_delay: i64, rng: &mut Lcg) -> bool {
        let Some(event) = event else {
            return false;
        };
        if raw_delay <= 0 {
            return false;
        }
        if self.event.as_deref() != Some(event) {
            self.delay = Self::interval(raw_delay, rng);
            self.last = counter.wrapping_sub(rng.bounded(self.delay as i64) as u32);
            self.event = Some(event.to_owned());
        }
        counter.wrapping_sub(self.last) >= self.delay
    }
    /// After an admitted start: (x, y) sound-helper position and the next deadline.
    pub fn accepted(&mut self, counter: u32, raw_delay: i64, rng: &mut Lcg) -> [i64; 2] {
        let magnitude = 450 + rng.bounded(301);
        let positive = rng.bounded(2) != 0;
        let pos = [if positive { magnitude } else { -magnitude }, rng.bounded(201) - 100];
        self.last = counter;
        self.delay = Self::interval(raw_delay, rng);
        pos
    }
    pub fn deadline(&self) -> (u32, u32) {
        (self.last, self.delay)
    }
}

#[cfg(test)]
#[path = "tables_tests.rs"]
mod tests;

// ---------------------------------------------------------------------------------------------
// Monster sounds (monstats.txt `MonSound` -> monsounds.txt) and 3D falloff classes.

pub const MONSTATS_TXT: &str = "data/global/excel/monstats.txt";
/// Superuniques.txt (its `MonSound` column overrides the base row's for a superunique).
pub const SUPERUNIQUES_TXT: &str = "data/global/excel/superuniques.txt";

/// Superuniques.txt data row `row` (0-based, the registry's `UnitClass::SuperUnique` index):
/// (`Superunique` name, file line, `MonSound` or None when empty). Err: the column or the row is missing.
pub fn superunique_monsound(su: &Tsv, row: u32) -> Result<(String, usize, Option<String>), String> {
    su.need(SUPERUNIQUES_TXT, &["Superunique", "MonSound"])?;
    let r = su.rows.get(row as usize).ok_or(format!("superuniques.txt has no data row {row}"))?;
    let m = su.get(r, "MonSound");
    Ok((su.get(r, "Superunique").to_owned(), su.lines[row as usize], (!m.is_empty()).then(|| m.to_owned())))
}
pub const MONSOUNDS_TXT: &str = "data/global/excel/monsounds.txt";
pub const SOUNDSETTINGS_HD: &str = "data/hd/global/excel/soundsettings.json";

/// The monsounds.txt row of one monster (monstats.txt `MonSound`; wiki Monsters/Hell Bovine
/// animation and sound180, Act I monster animation and sound). Attack/weapon indices: 0 = A1,
/// 1 = A2. Delays are 25 Hz frames (classic counter; physical cadence qualified).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct MonSounds {
    pub monstats: String,
    pub monstats_line: usize,
    /// monstats.txt `MonSound` (the monsounds.txt `Id`).
    pub monsound: String,
    pub monsounds_line: usize,
    /// `Attack1` / `Attack2`: the attack voice (HD timeline category 3).
    pub attack: [Option<String>; 2],
    /// `Att1Del` / `Att2Del`.
    pub attack_delay: [i64; 2],
    /// `Att1Prb` / `Att2Prb`: admission percent.
    pub attack_prob: [i64; 2],
    /// `Weapon1` / `Weapon2`: the weapon swing (HD timeline category 2).
    pub weapon: [Option<String>; 2],
    /// `Wea1Del` / `Wea2Del` (legacy; an HD timeline cue does not add it again).
    pub weapon_delay: [i64; 2],
    /// `Wea1Vol` / `Wea2Vol`: voice gain x/255.
    pub weapon_volume: [i64; 2],
    /// `HitSound`, `HitDelay`.
    pub hit: Option<String>,
    pub hit_delay: i64,
    /// `DeathSound`, `DeaDelay`.
    pub death: Option<String>,
    pub death_delay: i64,
    /// `Skill1`..`Skill4`: played when the unit enters monster mode S1..S4 (modes 8..11).
    pub skill: [Option<String>; 4],
    /// `Footstep` (HD timeline category 1), `FootstepLayer`, `FsCnt`, `FsOff`, `FsPrb`.
    pub footstep: Option<String>,
    pub footstep_layer: Option<String>,
    pub fs_count: i64,
    pub fs_offset: i64,
    pub fs_prob: i64,
    /// `Neutral`, `NeuTime`.
    pub neutral: Option<String>,
    pub neutral_time: i64,
    /// Non-empty columns with no wired trigger (`Skill1..4`, `Init`, `Taunt`, `Flee`, `Cvt*`).
    pub unwired: Vec<(String, String)>,
}

/// The monster sound row of monstats.txt `Id` == `monstats` (base row; special/superunique
/// overrides are not applied, the viewer spawns plain monsters).
pub fn monster_sounds(monstats: &Tsv, monsounds: &Tsv, id: &str) -> Result<MonSounds, String> {
    monster_sounds_as(monstats, monsounds, id, None)
}

/// [`monster_sounds`] with the monsounds row `monsound` instead of the monstats row's `MonSound`
/// (a superunique's `MonSound` override).
pub fn monster_sounds_as(monstats: &Tsv, monsounds: &Tsv, id: &str, monsound: Option<&str>) -> Result<MonSounds, String> {
    monstats.need(MONSTATS_TXT, &["Id", "MonSound"])?;
    monsounds.need(
        MONSOUNDS_TXT,
        &["Id", "Attack1", "Weapon1", "Att1Del", "Wea1Del", "Att1Prb", "Wea1Vol", "Attack2", "Weapon2", "Att2Del", "Wea2Del", "Att2Prb", "Wea2Vol", "HitSound", "DeathSound", "HitDelay", "DeaDelay", "Footstep", "FsPrb", "Neutral", "NeuTime"],
    )?;
    let i = monstats.rows.iter().position(|r| monstats.get(r, "Id").eq_ignore_ascii_case(id)).ok_or(format!("monstats.txt has no row {id}"))?;
    let ms = &monstats.rows[i];
    let key = monsound.map_or_else(|| monstats.get(ms, "MonSound").to_owned(), str::to_owned);
    if key.is_empty() {
        return Err(format!("monstats.txt {id} (line {}): MonSound empty", monstats.lines[i]));
    }
    let j = monsounds.rows.iter().position(|r| monsounds.get(r, "Id").eq_ignore_ascii_case(&key)).ok_or(format!("monsounds.txt has no row {key}"))?;
    let r = &monsounds.rows[j];
    let opt = |c: &str| {
        let v = monsounds.get(r, c);
        (!v.is_empty()).then(|| v.to_owned())
    };
    let int = |c: &str| monsounds.int(r, c);
    let mut unwired = Vec::new();
    for c in ["Init", "Taunt", "Flee", "CvtMo1", "CvtSk1", "CvtTgt1", "CvtMo2", "CvtSk2", "CvtTgt2", "CvtMo3", "CvtSk3", "CvtTgt3"] {
        if let Some(v) = opt(c) {
            unwired.push((c.to_owned(), v));
        }
    }
    Ok(MonSounds {
        monstats: monstats.get(ms, "Id").to_owned(),
        monstats_line: monstats.lines[i],
        monsound: key,
        monsounds_line: monsounds.lines[j],
        attack: [opt("Attack1"), opt("Attack2")],
        attack_delay: [int("Att1Del"), int("Att2Del")],
        attack_prob: [int("Att1Prb"), int("Att2Prb")],
        weapon: [opt("Weapon1"), opt("Weapon2")],
        weapon_delay: [int("Wea1Del"), int("Wea2Del")],
        weapon_volume: [int("Wea1Vol"), int("Wea2Vol")],
        hit: opt("HitSound"),
        hit_delay: int("HitDelay"),
        death: opt("DeathSound"),
        death_delay: int("DeaDelay"),
        skill: [opt("Skill1"), opt("Skill2"), opt("Skill3"), opt("Skill4")],
        footstep: opt("Footstep"),
        footstep_layer: opt("FootstepLayer"),
        fs_count: int("FsCnt"),
        fs_offset: int("FsOff"),
        fs_prob: int("FsPrb"),
        neutral: opt("Neutral"),
        neutral_time: int("NeuTime"),
        unwired,
    })
}

/// soundsettings.json 3D inputs (audio: `audiorolloff`, `maxaudibledistance`, `falloffdimensions[].mindistance`,
/// listener position, and `system.hd-emitter-fade-in/out-seconds` in 25 Hz ticks).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Falloffs {
    /// `mindistance` per sounds.txt `Falloff` class (array order = class index, names "... - <n>").
    pub minimum: Vec<f32>,
    pub rolloff: f32,
    pub listener: [f32; 3],
    /// `factors.maxaudibledistance` (installed HD soundsettings.json: 2500 px). Parsed and reported only: it does
    /// not bound the rejection distance ([`Falloffs::reject_distance`]; its consumer is UNRESOLVED).
    pub max_audible_distance: f32,
    /// `system.hd-emitter-fade-in-seconds` converted to 25 Hz ticks (installed: 2.0 s = 50 ticks).
    pub hd_emitter_fade_in_ticks: i64,
    /// `system.hd-emitter-fade-out-seconds` converted to 25 Hz ticks (installed: 0.5 s = 13 ticks).
    pub hd_emitter_fade_out_ticks: i64,
}
impl Falloffs {
    pub fn from_settings(s: &serde_json::Value) -> Result<Self, String> {
        let dims = s["falloffdimensions"].as_array().ok_or(format!("{SOUNDSETTINGS_HD}: no falloffdimensions"))?;
        let mut minimum = Vec::new();
        for (k, d) in dims.iter().enumerate() {
            let m = d["mindistance"].as_f64().ok_or(format!("{SOUNDSETTINGS_HD}: falloffdimensions[{k}] no mindistance"))?;
            if let Some(n) = d["name"].as_str().and_then(|n| n.rsplit('-').next()).and_then(|n| n.trim().parse::<usize>().ok()) {
                if n != k {
                    return Err(format!("{SOUNDSETTINGS_HD}: falloffdimensions[{k}] is named class {n}"));
                }
            }
            minimum.push(m as f32);
        }
        let rolloff = s["factors"]["audiorolloff"].as_f64().ok_or(format!("{SOUNDSETTINGS_HD}: no factors.audiorolloff"))? as f32;
        let max_audible_distance = s["factors"]["maxaudibledistance"].as_f64().unwrap_or(2500.0) as f32;
        let p = &s["listener"]["position"];
        let listener = [p["x"].as_f64().unwrap_or(f64::NAN) as f32, p["y"].as_f64().unwrap_or(f64::NAN) as f32, p["z"].as_f64().unwrap_or(f64::NAN) as f32];
        let hd_emitter_fade_in_ticks = (s["system"]["hd-emitter-fade-in-seconds"].as_f64().unwrap_or(2.0) * 25.0).round().max(0.0) as i64;
        let hd_emitter_fade_out_ticks = (s["system"]["hd-emitter-fade-out-seconds"].as_f64().unwrap_or(0.5) * 25.0).round().max(0.0) as i64;
        Ok(Falloffs { minimum, rolloff, listener, max_audible_distance, hd_emitter_fade_in_ticks, hd_emitter_fade_out_ticks })
    }
    pub fn min_for(&self, class: i64) -> Option<f32> {
        usize::try_from(class).ok().and_then(|c| self.minimum.get(c).copied())
    }
    /// 3D rejection distance of a `Falloff` class in audio-plane pixels: `3.5 * mindistance`
    /// ([`crate::spatial::reject_distance`]). SOURCE (D2R AudioEmitter rejection predicate): `distance > 3.5 *
    /// minimum` and nothing else, so `maxaudibledistance` is no cap (it was
    /// `min(3.5 * mindistance, maxaudibledistance)`, which cut Falloff 3 at 2500 instead of 2625 px).
    pub fn reject_distance(&self, class: i64) -> Option<f32> {
        self.min_for(class).map(crate::spatial::reject_distance)
    }
}

/// Relative audio-plane coordinates `(emitter - listener)` in pixels for two HD world points `(x, y, z)`.
pub fn relative_plane_hd(emitter_hd: [f32; 3], listener_hd: [f32; 3]) -> Result<[f32; 3], String> {
    use crate::spatial::{emitter_plane, listener_plane, relative, Rounding};
    let fixed = |hd: f32| -> Result<u32, String> {
        let v = (hd as f64 / 2.0 * 65536.0).floor();
        if (0.0..4294967295.0).contains(&v) {
            Ok(v as u32)
        } else {
            Err(format!("listener coordinate {hd} outside the game's unsigned sub-tile range"))
        }
    };
    let listener = listener_plane([fixed(listener_hd[0])?, fixed(listener_hd[2])?]);
    let emitter = emitter_plane([emitter_hd[0].to_bits(), emitter_hd[2].to_bits()]).map_err(|e| format!("emitter {emitter_hd:?}: {e:?}"))?;
    relative(emitter, listener, Rounding::NearestEven).map_err(|e| format!("relative: {e:?}"))
}

/// Systemic 3.5x falloff rejection check (audio `within_distance`, the source predicate) for HD world points:
/// map emitters, object loops and positioned unit / item sounds. No `maxaudibledistance` cap
/// ([`Falloffs::reject_distance`]).
pub fn within_audible_distance_hd(emitter_hd: [f32; 3], listener_hd: [f32; 3], f: &Falloffs, falloff: i64) -> Result<bool, String> {
    let minimum = f.min_for(falloff).ok_or(format!("Falloff class {falloff} not in {SOUNDSETTINGS_HD}"))?;
    let rel = relative_plane_hd(emitter_hd, listener_hd)?;
    Ok(crate::spatial::within_distance(rel, minimum))
}

/// 3D gains of a voice at `emitter_hd` heard by the player at `listener_hd` (viewer HD
/// world, y up, ground (x, z); one sub-tile = 2 HD units). Routes through the audio retained
/// arithmetic (`spatial`): emitter plane from the HD floats (sub-tile truncation, 16/8 px per
/// sub-tile), listener plane from 16.16 fixed sub-tile coordinates, mode-2 matrix with the
/// listener offset, inverse-distance attenuation `min / (min + (d - min) * rolloff)` above the
/// row's falloff class minimum, spread = the row's `3dSpread`.
/// The gain distance `d` is the length of the emitter position
/// relative to the PLAYER in raw iso pixels; the soundsettings listener offset (0, 280, 0) goes only to the
/// engine's listener (pan), not to the gain callback. So the attenuation uses `|rel|` and the pan direction keeps
/// the offset (the retained mode-2 matrix, rescaled from its offset attenuation to the player-distance one).
/// Before gain the offset was subtracted from the gain distance too (a fire 200 px beside the player played
/// at 0.46 of its row gain for Falloff 6, the original at 1.0).
/// HYPOTHESIS: unit voices use the map-emitter projection (verified for map emitters only); the
/// viewer's HD (x, z) are the game's sub-tile (x, y) times 2. Returns (matrix, relative px, gain).
pub fn voice_matrix_hd(emitter_hd: [f32; 3], listener_hd: [f32; 3], f: &Falloffs, falloff: i64, spread: i64, channels: usize) -> Result<([f32; 4], [f32; 3], f32), String> {
    let rel = relative_plane_hd(emitter_hd, listener_hd)?;
    voice_matrix_relative(rel, f, falloff, spread, channels)
}

/// Apply the row's spatial settings to coordinates already in the audio plane.
pub fn voice_matrix_relative(rel: [f32; 3], f: &Falloffs, falloff: i64, spread: i64, channels: usize) -> Result<([f32; 4], [f32; 3], f32), String> {
    use crate::spatial::{attenuation, mode2_matrix, Profile};
    if !rel.iter().all(|v| v.is_finite()) {
        return Err("matrix: nonfinite relative position".into());
    }
    let minimum = f.min_for(falloff).ok_or(format!("Falloff class {falloff} not in {SOUNDSETTINGS_HD}"))?;
    let spread_deg = spread.clamp(0, 360) as f32;
    let ch = channels.clamp(1, 2);
    let gain = attenuation((rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2]).sqrt(), minimum, f.rolloff).map_err(|e| format!("{e:?}"))?;
    let dy = rel[1] - f.listener[1];
    let pan_dist = (rel[0] * rel[0] + dy * dy + rel[2] * rel[2]).sqrt();
    if !pan_dist.is_finite() || pan_dist == 0.0 {
        // Emitter sits directly at the listener offset (e.g. [0, 280, 0]): fall back to centred
        // forward pan scaled by the player-distance attenuation instead of dropping the voice.
        let m = mode2_matrix([0.0, 1.0], spread_deg, ch)
            .map_err(|e| format!("matrix: {e:?}"))?
            .map(|v| v * gain);
        return Ok((m, rel, gain));
    }
    let p = Profile { layout_mode: 2, blend: 1.0, listener_offset: f.listener, minimum, rolloff: f.rolloff, spread_degrees: spread_deg, ieee_nearest_host: true };
    let m = p.matrix(rel, ch).map_err(|e| format!("matrix: {e:?}"))?;
    let pan_att = attenuation(pan_dist, minimum, f.rolloff).map_err(|e| format!("{e:?}"))?;
    let m = if pan_att > 0.0 { m.map(|v| v / pan_att * gain) } else { [0.0; 4] };
    Ok((m, rel, gain))
}

// ---------------------------------------------------------------------------------------------
// The player's weapon sound of an HD animation weapon event.

/// Per weapon hit class (hitclass.txt row: none, hth, 1hss, 1hsl, 2hss, 2hsl, 1ht, 2ht, club, staf, bow,
/// xbow, claw, over), the sounds.txt `*Index` of the player's weapon sound (0: none) and its classic start frame.
/// SOURCE: 1.14d `gaUnitSoundTable` (redivivus Source/D2Client/Unit/UnitSnd.cpp, legacy code reconstruction, MIT).
/// Category 2 (`PlaySoundByCategory` 2) uses the low four bits of the equipped weapon's hit class
/// to select one of the 14 sound and frame pairs.
/// In HD mode the timeline event supplies the timing. The start frame applies only to classic playback.
/// Do not schedule both.
pub const PLAYER_WEAPON_SOUNDS: [(u32, u32); 14] = [
    (0, 0),
    (251, 6), // hth: weapon_punch_1
    (262, 6), // 1hss: weapon_1hs_small_1
    (268, 6), // 1hsl: weapon_1hs_large_1
    (274, 8), // 2hss: weapon_2hs_small_1
    (280, 8), // 2hsl: weapon_2hs_large_1
    (286, 6), // 1ht: weapon_1ht_1
    (292, 8), // 2ht: weapon_2ht_1
    (268, 6), // club: weapon_1hs_large_1 (not weapon_staff_1)
    (298, 6), // staf: weapon_staff_1
    (0, 0),   // bow: none (the arrow's TravelSound plays at the release)
    (0, 0),   // xbow: none (the bolt's TravelSound)
    (0, 0),   // claw: none
    (0, 0),   // over
];

/// The sounds.txt `*Index` of a player's weapon event sound for weapon hit class `hit_class` (the
/// hitclass.txt row; its low four bits index [`PLAYER_WEAPON_SOUNDS`]). None: that class plays none.
pub fn player_weapon_sound(hit_class: u8) -> Option<u32> {
    PLAYER_WEAPON_SOUNDS.get(usize::from(hit_class & 0x0f)).map(|e| e.0).filter(|&i| i != 0)
}

// ---------------------------------------------------------------------------------------------
// sound: incoming impact sounds and the player hurt / death voice.

/// The two incoming impact sound ids (sounds.txt `*Index`) the game plays first when a unit enters
/// get-hit, knockback or death: `[weapon impact by hit class & 0xF, element layer by hit class &
/// 0xF0]`, for a player or monster target. `death`: the unit enters death (mode 0). A monster whose
/// monstats2 record carries the game's no-impact flag gets none (that flag is not read here).
pub fn impact_sounds(hit_class: i64, death: bool) -> [Option<u32>; 2] {
    let c = hit_class.max(0) as u32;
    let a = match c & 0xf {
        1 => Some(321),        // impact_punch_1
        2..=5 => Some(341),    // impact_blade_swing_1
        6 | 7 => Some(335),    // impact_blade_thrust_1
        8 | 9 => Some(329),    // impact_blunt_1
        10 | 11 => Some(347),  // impact_arrow_1
        12 => Some(325),       // impact_claw_1
        _ => None,
    };
    let layered = a.is_some();
    let b = match c & 0xf0 {
        0x10 => layered.then_some(379),                                // impact_double_1
        0x20 => Some(if layered { 356 } else { 353 }),                 // impact_fire(_layer)_1
        0x30 if !layered => Some(359),                                 // impact_cold_1
        0x30 => (!death).then_some(362),                               // impact_cold_layer_1
        0x40 => Some(if layered { 372 } else { 368 }),                 // impact_lightning(_layer)_1
        0x50 if !layered => Some(376),                                 // impact_poison_1
        0x50 => (!death).then_some(376),
        0x60 => Some(382),                                             // impact_stun_1
        0x70 => Some(395),                                             // impact_bash
        0x80 => Some(2390),                                            // paladin_thorns_hit
        0xb0 => Some(391),                                             // impact_goo_1
        0xc0 => Some(if layered { 4829 } else { 4826 }),               // impact_pyschic(_layer)_1
        0xd0 => Some(if layered { 4835 } else { 4832 }),               // impact_shadow(_layer)_1
        _ => None,
    };
    [a, b]
}

/// The hurt voice is skipped for hit class high nibble 0xA0.
pub fn impact_voice_allowed(hit_class: i64) -> bool {
    (hit_class.max(0) as u32) & 0xf0 != 0xa0
}

/// The player class's `{hurt, death}` voice ids (sounds.txt `*Index`) and their delays in 25 Hz
/// ticks (hurt 2, death 1), by class index (0 Amazon, 1 Sorceress, 2 Necromancer, 3 Paladin,
/// 4 Barbarian, 5 Druid, 6 Assassin, 7 the eighth class). The hurt voice plays only when the unit has
/// no voice playing (the admission helper is not decoded).
pub fn player_voice(class: usize) -> Option<[(u32, i64); 2]> {
    const IDS: [(u32, u32); 8] = [(2878, 2883), (2910, 2915), (2894, 2899), (2886, 2891), (2902, 2907), (2926, 2931), (2918, 2923), (4740, 4745)];
    IDS.get(class).map(|&(h, d)| [(h, 2), (d, 1)])
}

pub const MONSTATS2_TXT: &str = "data/global/excel/monstats2.txt";

/// monstats2.txt `HitClass` of the monstats.txt row `id` (through its `MonStatsEx`): the hit class a
/// target takes from this monster's melee (HYPOTHESIS: the game stores it as the target's hit class).
pub fn monster_hit_class(monstats: &Tsv, monstats2: &Tsv, id: &str) -> Result<i64, String> {
    monstats.need(MONSTATS_TXT, &["Id", "MonStatsEx"])?;
    monstats2.need(MONSTATS2_TXT, &["Id", "HitClass"])?;
    let ms = monstats.rows.iter().find(|r| monstats.get(r, "Id").eq_ignore_ascii_case(id)).ok_or(format!("monstats.txt has no row {id}"))?;
    let ex = monstats.get(ms, "MonStatsEx");
    let r = monstats2.rows.iter().find(|r| monstats2.get(r, "Id").eq_ignore_ascii_case(ex)).ok_or(format!("monstats2.txt has no row {ex} (MonStatsEx of {id})"))?;
    Ok(monstats2.int(r, "HitClass"))
}
