//! The vine bodies are missile particle programs. The referenced dummy model and skeleton are absent from CASC.
//!
//! druid (CL1.skill-241 Solar Creeper, 231 Carrion Vine, 222 Poison Creeper): the classic client pod driver
//! ([`Visible`], ON; `D2R_VINE_POD=0` restores the earlier [`Legacy`] driver). Sources (legacy code reconstruction,
//! redivivus 44edd320 D2Client): state `vine_beast` cltactivefunc 89 `Skills_CltDoFunc_EMon_VineAttack` (every client
//! frame), Vine Attack cltstfunc 49 (the attack pod when an S1 skill use starts), the corpse cyclers' cltprgfunc1 93
//! (`recycler delay` on the corpse) with missile clt do 51, and Monster.cpp's death branch for classes 425..427
//! (`vine beast death` + sound row 790). D2R parity of the classic timing is a HYPOTHESIS until the GPU comparison.
use super::*;
use crate::map_monster_missile::{self as missile, FlightShared, Launch};
use d2r_game::missile_collision::{EndKind, MissileRow};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// druid: the classic pod driver, presentation only (`D2R_VINE_POD=0` off: the earlier driver).
pub fn on() -> bool {
    std::env::var("D2R_VINE_POD").map_or(true, |v| v != "0")
}

/// redivivus Monster.cpp (death of classes 0x1a9..0x1ab) plays sound 790; installed sounds.txt row 790 is this one.
pub const DEATH_SOUND: &str = "druidpod_death_1";

pub fn is_vine(name: &str) -> bool {
    matches!(name, "cycleoflife" | "vinecreature" | "plaguepoppy")
}
#[derive(Debug, Clone)]
pub struct Pod {
    pub idle: MissileRow,
    pub walk: MissileRow,
    pub attack: MissileRow,
    pub delay: f32,
    pub separation: i32,
    /// druid: `cltmissilec + 1` (the walk pod is `cltmissile[3] + seed % 2`).
    pub walk2: Option<MissileRow>,
    /// druid: `vine beast death` (Monster.cpp MISSILE_VineBeastDeath).
    pub death: Option<MissileRow>,
    /// druid: Vine Attack `cltcalc2` in client frames, read for both the distance and the frame count.
    pub cadence: i32,
    /// druid: the corpse cyclers (skill id, cltprgfunc1 93 `recycler delay`).
    pub recyclers: Vec<(u32, Arc<Recycler>)>,
}

/// druid: one `recycler delay` row (missiles.txt pCltDoFunc 51) as the corpse cyclers' cltprgfunc1 93 spawns it.
#[derive(Debug, Clone)]
pub struct Recycler {
    pub delay: MissileRow,
    /// CltSubMissile1 (`recycler vine`).
    pub vine: MissileRow,
    /// CltSubMissile2 (`recycler explosion`).
    pub explosion: MissileRow,
    /// Elapsed frame of the explosion, the corpse hide and the ProgSound: Range - CltParam2.
    pub hide_frame: i32,
    /// Elapsed frame of the vines: Range - CltParam1.
    pub vine_frame: i32,
    /// CltParam3 further vines at a random offset of up to CltParam4 subtiles.
    pub extra: i32,
    pub spread: i32,
    pub sound: String,
}

impl Recycler {
    fn read(skills: &Tsv, missiles: &Tsv, skill: &str) -> Option<(u32, Self)> {
        let row = skills.rows.iter().find(|r| skills.get(r, "skill") == skill)?;
        let s = |key: &str| skills.get(row, key);
        if s("cltprgfunc1") != "93" {
            return None;
        }
        let delay_row = missiles.rows.iter().find(|r| missiles.get(r, "Missile") == s("cltmissileb"))?;
        let m = |key: &str| missiles.get(delay_row, key);
        if m("pCltDoFunc") != "51" {
            return None;
        }
        let int = |key: &str| m(key).trim().parse::<i32>().ok();
        let delay = MissileRow::from_tsv(missiles, delay_row);
        Some((
            s("*Id").parse().ok()?,
            Self {
                vine: MissileRow::find(missiles, m("CltSubMissile1"))?,
                explosion: MissileRow::find(missiles, m("CltSubMissile2"))?,
                hide_frame: delay.range - int("CltParam2")?,
                vine_frame: delay.range - int("CltParam1")?,
                extra: int("CltParam3").unwrap_or(0),
                spread: int("CltParam4").unwrap_or(0),
                sound: m("ProgSound").to_owned(),
                delay,
            },
        ))
    }
}
impl Pod {
    pub fn read(skills: &Tsv, missiles: &Tsv) -> Option<Self> {
        let ability = skills
            .rows
            .iter()
            .find(|r| skills.get(r, "skill") == "Vine Attack")?;
        let s = |key: &str| skills.get(ability, key);
        if s("cltstfunc") != "49" {
            return None;
        }
        let row = |col: &str| MissileRow::find(missiles, s(col));
        let walk = row("cltmissilec")?;
        let walk2 = missiles
            .rows
            .iter()
            .map(|r| MissileRow::from_tsv(missiles, r))
            .find(|r| r.id == walk.id + 1);
        Some(Self {
            idle: row("cltmissiled")?,
            attack: row("cltmissilea")?,
            delay: s("cltcalc2").parse::<f32>().ok()? / 25.,
            separation: s("cltcalc3").parse().ok()?,
            cadence: s("cltcalc2").parse().ok()?,
            walk2,
            walk,
            death: MissileRow::find(missiles, "vine beast death"),
            recyclers: ["CorpseCycler", "VineCycler"]
                .iter()
                .filter_map(|n| Recycler::read(skills, missiles, n))
                .map(|(id, r)| (id, Arc::new(r)))
                .collect(),
        })
    }
}

pub fn load(
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    mut kind: UnitKind,
) -> Result<UnitKind, String> {
    let records = units::animdata_records(&read("data/global/animdata.d2")?)?;
    let missiles = Tsv::parse(&read("data/global/excel/missiles.txt")?);
    let skills = Tsv::parse(&read("data/global/excel/skills.txt")?);
    let pod = Pod::read(&skills, &missiles).ok_or("vine pod rows missing")?;
    let map = serde_json::from_slice(&read("data/hd/missiles/missiles.json")?)
        .map_err(|e| e.to_string())?;
    for row in [&pod.idle, &pod.walk, &pod.attack] {
        let (_, path, _, _) = crate::map_particles::cast::entity_program(
            read,
            &map,
            &row.name.replace(' ', "_"),
            &row.name,
        )?;
        if read(&path)?.is_empty() {
            return Err(format!("empty original vine effect {path}"));
        }
    }
    for mode in [Mode::Neutral, Mode::Walk, Mode::Attack1, Mode::Skill1] {
        let key = units::animdata_key(&kind.code, mode, &kind.base_w);
        let rec = records
            .get(&key)
            .filter(|r| r.frames > 0 && r.speed > 0)
            .ok_or(format!("{key} unavailable"))?;
        kind.clip_seconds.push((
            mode.clip().into(),
            (rec.frames * 256).div_ceil(rec.speed as u32) as f32 / 25.,
        ));
        if rec.first_tagged > 0 {
            kind.hit_frames.retain(|(name, ..)| name != mode.clip());
            kind.hit_frames
                .push((mode.clip().into(), rec.first_tagged, rec.frames));
        }
    }
    Ok(kind)
}

const FRAME: f32 = 1. / 25.;

/// druid: one vine unit's client pod state (classic `vine_beast` cltactivefunc 89 and the S1 start / death hooks).
/// With `D2R_VINE_POD=0` the earlier driver ([`Legacy`]) runs instead.
#[derive(Default)]
pub struct Visible {
    legacy: Legacy,
    /// Vine Attack Param1: client frames since the last pod.
    count: i32,
    /// Vine Attack Param2/3: the cell of the last pod (None = the classic 0,0 start, which fires at once).
    at: Option<[i32; 2]>,
    clock: f32,
    prev: Option<Mode>,
    /// The unit seed for `seed % 2` (the classic unit seed is the server's init seed; this start is HYPOTHESIS).
    seed: Option<u64>,
}

impl Visible {
    pub fn update(&mut self, pod: &Pod, actor: &units::Unit, dt: f32, serial: &mut u64) {
        if !on() {
            return self.legacy.update(pod, actor, dt, serial);
        }
        self.drive(pod, actor.id | FRIENDLY_BIT, &actor.monstats, actor.pos, actor.facing, actor.mode, dt);
    }

    /// One host frame of a vine unit in `mode` at `pos` (any driver: the companions or the server feed).
    pub fn drive(&mut self, pod: &Pod, unit: u64, monstats: &str, pos: [f32; 3], facing: f32, mode: Mode, dt: f32) {
        if self.seed.is_none() {
            self.seed = Some((unit & 0xffff_ffff) | 0x29a << 32);
        }
        let entered = self.prev != Some(mode);
        if entered {
            trace(|| format!("unit {unit:#x} mode {:?} -> {mode:?} cell {:?}", self.prev, nav::cell_of(xz(pos))));
        }
        // cltstfunc 49 runs when an S1 skill use starts. The summon's spawn mode S1 runs no start function.
        if entered && mode == Mode::Skill1 && self.prev.is_some() {
            launch(&pod.attack, unit, monstats, pos, facing);
        }
        // Monster.cpp: entering DT for classes 425..427 casts `vine beast death` at the unit and plays sound 790.
        if entered && matches!(mode, Mode::Death | Mode::Dead) && !matches!(self.prev, Some(Mode::Death | Mode::Dead)) {
            death(pod, unit, monstats, pos, facing);
        }
        self.prev = Some(mode);
        self.clock += dt;
        while self.clock >= FRAME {
            self.clock -= FRAME;
            self.frame(pod, unit, monstats, pos, facing, mode);
        }
    }

    fn roll(&mut self, n: u64) -> u64 {
        // D2 seed step (lo * 0x6AC690C5 + hi).
        let s = self.seed.get_or_insert(1);
        *s = (*s & 0xffff_ffff) * 0x6ac6_90c5 + (*s >> 32);
        (*s & 0xffff_ffff) % n
    }

    /// `Skills_CltDoFunc_EMon_VineAttack`, one client frame.
    fn frame(&mut self, pod: &Pod, unit: u64, monstats: &str, pos: [f32; 3], facing: f32, mode: Mode) {
        let count = self.count;
        self.count += 1;
        let cell = nav::cell_of(xz(pos));
        let fire = self.at.map_or(true, |a| nav::source_distance(cell, a) >= pod.cadence) || count >= pod.cadence;
        let row = match mode {
            Mode::Neutral => {
                if fire {
                    // creeper-pods: `CallCollisionFunction(room, x, y, class == 0x1d4, 0, 1)` at the unit's position
                    // finds a standing neutral pod of any vine (legacy code reconstruction, redivivus D2Common
                    // Collision.cpp): it explodes into its fade.
                    match collision_search(pod.idle.id, cell) {
                        Some(s) => explode(s),
                        None => trace(|| format!("search miss unit {unit:#x} cell {cell:?}")),
                    }
                }
                &pod.idle
            }
            Mode::Walk => {
                if self.roll(2) == 1 {
                    pod.walk2.as_ref().unwrap_or(&pod.walk)
                } else {
                    &pod.walk
                }
            }
            _ => return,
        };
        if fire && row.id > 0 {
            self.count = 0;
            self.at = Some(cell);
            launch(row, unit, monstats, pos, facing);
        }
    }
}

struct Live {
    shared: Arc<FlightShared>,
    row: MissileRow,
    serial: u64,
    monstats: String,
    pos: [f32; 3],
    age: f32,
}

struct Delay {
    rec: Arc<Recycler>,
    unit: u64,
    monstats: String,
    pos: [f32; 3],
    facing: f32,
    corpse: Option<units::UnitId>,
    frames: i32,
    clock: f32,
    seed: u64,
}

#[derive(Default)]
struct Pods {
    live: Vec<Live>,
    delays: Vec<Delay>,
}

#[cfg(test)]
thread_local! {
    static TEST_LOG: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

static PODS: Mutex<Option<Pods>> = Mutex::new(None);
static SERIAL: AtomicU64 = AtomicU64::new(0x0130_0000_0000);

fn with_pods<R>(f: impl FnOnce(&mut Pods) -> R) -> R {
    let mut g = PODS.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Default::default))
}

/// creeper-pods: `D2R_VINE_POD_TRACE=1` logs every pod launch, explode, Range end and collision search miss
/// with its serial, cell and the pod clock (trace only).
fn trace_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_VINE_POD_TRACE").is_ok_and(|v| v == "1"))
}

/// The pod clock (seconds of [`tick`]) for the trace.
static CLOCK: Mutex<f64> = Mutex::new(0.);

fn trace(line: impl FnOnce() -> String) {
    if trace_on() {
        let t = *CLOCK.lock().unwrap_or_else(|e| e.into_inner());
        println!("vine pod t {t:.3} {}", line());
    }
}

/// creeper-pods: the classic client's collision search for the standing pod (legacy code reconstruction, redivivus
/// D2Common `CallCollisionFunction`, query width 1): a missile of `class` whose subtile is within Manhattan distance 1
/// of `cell` (missiles.txt Size 2, clamped size 2 with width 1 is the `|dx| + |dy| <= 1` case), of any owner. The
/// classic walks the room unit lists and takes the first match; with one standing pod per cell the order does not
/// matter, the newest first here is a HYPOTHESIS.
fn collision_search(class: i32, cell: [i32; 2]) -> Option<u64> {
    with_pods(|p| {
        p.live
            .iter()
            .rev()
            .find(|l| {
                let c = nav::cell_of(xz(l.pos));
                l.row.id == class && (c[0] - cell[0]).abs() + (c[1] - cell[1]).abs() <= 1
            })
            .map(|l| l.serial)
    })
}

/// Draws `row` standing at `pos` for its Range; returns the launch serial.
fn launch(row: &MissileRow, unit: u64, monstats: &str, pos: [f32; 3], facing: f32) -> u64 {
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed) | FRIENDLY_BIT;
    let shared = Arc::new(FlightShared::with_root(None));
    let life = row.range.max(1) as f32 / 25.;
    launch_at(row, unit, monstats, pos, facing, life, serial, shared.clone());
    #[cfg(test)]
    TEST_LOG.with(|l| l.borrow_mut().push(format!("launch {} {unit:#x} {:.1},{:.1}", row.name, pos[0], pos[2])));
    trace(|| format!("launch serial {serial:#x} {} unit {unit:#x} cell {:?} life {life:.2}", row.name, nav::cell_of(xz(pos))));
    with_pods(|p| {
        p.live.push(Live { shared, row: row.clone(), serial, monstats: monstats.to_owned(), pos, age: 0. })
    });
    serial
}

fn end(l: &Live, kind: EndKind) {
    l.shared.set_end(l.age);
    #[cfg(test)]
    TEST_LOG.with(|t| t.borrow_mut().push(format!("end {} {kind:?} {:.2}", l.row.name, l.age)));
    trace(|| format!("end serial {:#x} {} {kind:?} age {:.2} cell {:?}", l.serial, l.row.name, l.age, nav::cell_of(xz(l.pos))));
    let cell = nav::cell_of(xz(l.pos));
    missile::publish_end(missile::EndFx {
        serial: l.serial,
        monstats: l.monstats.clone(),
        missile: l.row.name.clone(),
        world_xz: xz(l.pos),
        cell: [cell[0] as i64, cell[1] as i64],
        tick: (l.age * 25.).round() as u32,
        hit: d2r_game::missile_collision::hit_result(&l.row, kind),
    });
}

/// `MISSILE_ClientHitExplode` on a standing pod: its client hit dispatch (the row's ExplosionMissile, the fade).
fn explode(serial: u64) {
    let l = with_pods(|p| {
        let i = p.live.iter().position(|l| l.serial == serial)?;
        Some(p.live.swap_remove(i))
    });
    if let Some(l) = l {
        end(&l, EndKind::Unit);
    }
}

fn sound(monstats: &str, missile: &str, world: [f32; 3], name: &str) {
    if name.is_empty() {
        return;
    }
    #[cfg(test)]
    TEST_LOG.with(|l| l.borrow_mut().push(format!("sound {name}")));
    crate::map_particles::castapi::push_hit(crate::map_particles::castapi::HitEvent {
        skill: monstats.to_owned(),
        missile: missile.to_owned(),
        after_cast_s: 0.,
        world,
        hit_sound: Some(name.to_owned()),
        wall: false,
    });
}

/// Monster.cpp death branch: `vine beast death` at the unit and sound 790.
pub fn death(pod: &Pod, unit: u64, monstats: &str, pos: [f32; 3], facing: f32) {
    if let Some(row) = &pod.death {
        launch(row, unit, monstats, pos, facing);
        sound(monstats, &row.name, pos, DEATH_SOUND);
    }
}

/// cltprgfunc1 93 (`Skills_CltDoFunc_EMon_BloodAndMissileB`): the `recycler delay` of skill `skill` on the corpse.
/// The blood particles (MONSTER_SpawnBloodParticles, 3) have no known HD counterpart: UNRESOLVED, not drawn.
pub fn recycle(
    pod: &Pod,
    skill: u32,
    unit: u64,
    monstats: &str,
    corpse: Option<units::UnitId>,
    pos: [f32; 3],
    facing: f32,
) -> bool {
    let Some((_, rec)) = pod.recyclers.iter().find(|(id, _)| *id == skill) else {
        return false;
    };
    let seed = (pos[0].to_bits() as u64) | ((pos[2].to_bits() as u64) << 32);
    with_pods(|p| {
        p.delays.push(Delay {
            rec: rec.clone(),
            unit,
            monstats: monstats.to_owned(),
            pos,
            facing,
            corpse,
            frames: 0,
            clock: 0.,
            seed,
        })
    });
    true
}

type Fired = (bool, Arc<Recycler>, u64, String, [f32; 3], f32, Option<units::UnitId>, u64);

/// Advances the standing pods (Range end: the row's client dispatch, AlwaysExplode) and the recycler delays
/// (missile clt do 51). Returns the corpses whose body the delay hides now (NODRAW in the classic client).
pub fn tick(dt: f32) -> Vec<units::UnitId> {
    *CLOCK.lock().unwrap_or_else(|e| e.into_inner()) += f64::from(dt);
    let (ended, fired) = with_pods(|p| {
        let mut ended = Vec::new();
        let mut i = 0;
        while i < p.live.len() {
            p.live[i].age += dt;
            if p.live[i].age + 1e-4 >= p.live[i].row.range.max(1) as f32 / 25. {
                ended.push(p.live.swap_remove(i));
            } else {
                i += 1;
            }
        }
        let mut fired: Vec<Fired> = Vec::new();
        p.delays.retain_mut(|d| {
            d.clock += dt;
            while d.clock >= FRAME {
                d.clock -= FRAME;
                d.frames += 1;
                if d.frames == d.rec.hide_frame || d.frames == d.rec.vine_frame {
                    let hide = d.frames == d.rec.hide_frame;
                    fired.push((hide, d.rec.clone(), d.unit, d.monstats.clone(), d.pos, d.facing, d.corpse, d.seed));
                }
            }
            d.frames < d.rec.delay.range
        });
        (ended, fired)
    });
    for l in &ended {
        end(l, EndKind::RangeEnd);
    }
    let mut hidden = Vec::new();
    for (hide, rec, unit, monstats, pos, facing, corpse, seed) in fired {
        if hide {
            launch(&rec.explosion, unit, &monstats, pos, facing);
            sound(&monstats, &rec.delay.name, pos, &rec.sound);
            hidden.extend(corpse);
        } else {
            launch(&rec.vine, unit, &monstats, pos, facing);
            let mut s = seed | 1;
            for _ in 0..rec.extra.max(0) {
                let mut off = [0f32; 2];
                for o in &mut off {
                    s = (s & 0xffff_ffff) * 0x6ac6_90c5 + (s >> 32);
                    let n = (2 * rec.spread + 1).max(1) as u64;
                    // One subtile is two HD world units (path cell_of). The random pick is HYPOTHESIS.
                    *o = (((s & 0xffff_ffff) % n) as i32 - rec.spread) as f32 * 2.;
                }
                launch(&rec.vine, unit, &monstats, [pos[0] + off[0], pos[1], pos[2] + off[1]], facing);
            }
        }
    }
    hidden
}

/// Drops every pending pod state (a world reset).
pub fn reset() {
    with_pods(|p| {
        for l in p.live.drain(..) {
            l.shared.set_end(l.age);
        }
        p.delays.clear();
    });
}

/// Server-fed vine units. Each tracked unit with a vine monstats drives its own
/// [`Visible`] from the server mode; a unit that left the feed keeps its pods to their Range (classic client missiles).
pub struct External {
    pod: Option<Arc<Pod>>,
    units: BTreeMap<u64, Visible>,
    tried: bool,
}

impl Default for External {
    fn default() -> Self {
        Self { pod: None, units: BTreeMap::new(), tried: false }
    }
}

static EXTERNAL: Mutex<Option<External>> = Mutex::new(None);

/// One frame of the server-fed vines (see [`External::frame`]).
pub fn client_frame(
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    units: Vec<(u64, String, [f32; 3], f32, Mode)>,
    dt: f32,
) {
    EXTERNAL.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).frame(read, units, dt);
}

/// The server's skill event `0x4C` / `0xA3` of a vine (`unit` = its external
/// key) with skill 307 `CorpseCycler` or 325 `VineCycler` on a corpse at `corpse_pos` (HD ground with height):
/// cltprgfunc1 93, the recycler delay. The corpse hide at frame 24 is not applied to server units (UNRESOLVED
/// owner: the monster store). Returns false when the skill is no corpse cycler or the tables are not loaded yet.
pub fn client_skill(unit: u64, monstats: &str, skill: u32, corpse_pos: [f32; 3], facing: f32) -> bool {
    if !on() {
        return false;
    }
    let pod = EXTERNAL.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|e| e.pod.clone());
    pod.is_some_and(|p| recycle(&p, skill, unit, monstats, None, corpse_pos, facing))
}

impl External {
    /// `units`: (key, monstats, position, facing, mode) of every tracked unit this frame.
    pub fn frame(
        &mut self,
        read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
        units: Vec<(u64, String, [f32; 3], f32, Mode)>,
        dt: f32,
    ) {
        if !on() {
            return;
        }
        if !self.tried && units.iter().any(|u| is_vine(&u.1)) {
            self.tried = true;
            let tables = (|| -> Result<Pod, String> {
                let missiles = Tsv::parse(&read("data/global/excel/missiles.txt")?);
                let skills = Tsv::parse(&read("data/global/excel/skills.txt")?);
                Pod::read(&skills, &missiles).ok_or_else(|| "vine pod rows missing".to_string())
            })();
            match tables {
                Ok(p) => self.pod = Some(Arc::new(p)),
                Err(e) => println!("world vine pods (druid) WITHHELD: {e}"),
            }
        }
        let Some(pod) = self.pod.clone() else { return };
        let mut seen = BTreeSet::new();
        for (key, monstats, pos, facing, mode) in units.into_iter().filter(|u| is_vine(&u.1)) {
            seen.insert(key);
            if !self.units.contains_key(&key) {
                trace(|| format!("unit {key:#x} {monstats} enters the feed mode {mode:?} cell {:?}", nav::cell_of(xz(pos))));
            }
            self.units.entry(key).or_default().drive(&pod, key, &monstats, pos, facing, mode, dt);
        }
        self.units.retain(|k, _| {
            let keep = seen.contains(k);
            if !keep {
                trace(|| format!("unit {k:#x} left the feed"));
            }
            keep
        });
        tick(dt);
    }
}

#[derive(Default)]
pub struct Legacy {
    shared: Option<Arc<FlightShared>>,
    mode: Option<Mode>,
    at: [i32; 2],
    age: f32,
}
impl Drop for Legacy {
    fn drop(&mut self) {
        if let Some(s) = self.shared.take() {
            s.set_end(self.age)
        }
    }
}
impl Legacy {
    pub fn update(&mut self, pod: &Pod, actor: &units::Unit, dt: f32, serial: &mut u64) {
        self.age += dt;
        let mode = if actor.mode == Mode::Skill1 {
            Mode::Skill1
        } else if actor.mode == Mode::Walk {
            Mode::Walk
        } else {
            Mode::Neutral
        };
        let row = match mode {
            Mode::Walk => &pod.walk,
            Mode::Skill1 => &pod.attack,
            _ => &pod.idle,
        };
        let cell = nav::cell_of(xz(actor.pos));
        let moved = mode == Mode::Walk
            && self.age >= pod.delay
            && nav::source_distance(cell, self.at) >= pod.separation;
        if self.mode == Some(mode) && !moved && self.age < row.range as f32 / 25. {
            return;
        }
        if let Some(s) = self.shared.take() {
            s.set_end(self.age)
        }
        let state = stationary(
            row,
            actor.id | FRIENDLY_BIT,
            &actor.monstats,
            actor.pos,
            actor.facing,
            None,
            row.range as f32 / 25.,
            serial,
        );
        self.mode = Some(mode);
        self.at = cell;
        self.age = 0.;
        self.shared = Some(state);
    }
}

pub(super) fn stationary(
    row: &MissileRow,
    unit: u64,
    monster: &str,
    origin: [f32; 3],
    facing: f32,
    root_rotation: Option<[f32; 4]>,
    life_s: f32,
    serial: &mut u64,
) -> Arc<FlightShared> {
    let state = Arc::new(FlightShared::with_root(root_rotation));
    *serial += 1;
    launch_at(row, unit, monster, origin, facing, life_s, *serial | FRIENDLY_BIT, state.clone());
    state
}

fn launch_at(
    row: &MissileRow,
    unit: u64,
    monster: &str,
    origin: [f32; 3],
    facing: f32,
    life_s: f32,
    serial: u64,
    state: Arc<FlightShared>,
) {
    missile::publish(vec![Launch {
        serial,
        unit,
        monstats: monster.to_string(),
        missile: row.name.clone(),
        // The stationary monster explosion already has an authored enchant plan.
        plan_key: if row.name == crate::map_particles::castapi::enchant::CORPSE_MISSILE {
            crate::map_particles::castapi::enchant::ENCHANT_KEY_BASE + row.id as u32
        } else {
            missile::plan_key(row.id)
        },
        origin,
        dir: [facing.cos(), 0., facing.sin()],
        speed_world_per_s: 0.,
        life_s,
        shared: state,
        policies: vec![],
    }]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn excel(name: &str) -> Vec<u8> {
        let rel = format!("data/global/excel/{name}");
        d2r_assets::gamefiles::require().read_io(&rel).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    fn take() -> Vec<String> {
        TEST_LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
    }

    /// druid CPU batch: tables, the classic cadence, S1 start, death, recycler delay and Range ends in one run.
    #[test]
    fn vine_pods_follow_the_classic_client() {
        let tsv = |n: &str| Tsv::parse(&excel(n));
        let (skills, missiles, sounds) = (tsv("skills.txt"), tsv("missiles.txt"), tsv("sounds.txt"));
        let pod = Pod::read(&skills, &missiles).expect("pod rows");
        let mut failures: Vec<String> = Vec::new();
        let mut check = |what: &str, ok: bool, got: String| {
            if !ok {
                failures.push(format!("{what}: {got}"));
            }
        };
        let ids = (pod.idle.id, pod.walk.id, pod.walk2.as_ref().map(|r| r.id), pod.attack.id, pod.death.as_ref().map(|r| r.id));
        check("rows", ids == (468, 466, Some(467), 469, Some(470)), format!("{ids:?}"));
        check("cadence cltcalc2", pod.cadence == 35, pod.cadence.to_string());
        let rec: Vec<_> = pod
            .recyclers
            .iter()
            .map(|(id, r)| (*id, r.delay.id, r.hide_frame, r.vine_frame, r.extra, r.spread, r.vine.name.clone(), r.explosion.name.clone(), r.sound.clone()))
            .collect();
        let rec_ok = rec.len() == 2
            && rec.iter().all(|r| {
                r.1 == 498 && r.2 == 24 && r.3 == 37 && r.4 == 3 && r.5 == 1 && r.6 == "recycler vine" && r.7 == "recycler explosion" && r.8 == "necromancer_corpseexp_1"
            })
            && rec[0].0 == 307
            && rec[1].0 == 325;
        check("recyclers", rec_ok, format!("{rec:?}"));
        let s790 = sounds.rows.iter().find(|r| sounds.get(r, "*Index") == "790").map(|r| sounds.get(r, "Sound").to_owned());
        check("sound 790", s790.as_deref() == Some(DEATH_SOUND), format!("{s790:?}"));
        // Hover and targeting (d2r-client world_pointer / monster_view) read monstats2 isSel: no vine is hoverable, so a
        // targeted Unsummon cannot reach it (root note; the cause of the user's report is a HYPOTHESIS).
        let text = |n: &str| String::from_utf8_lossy(&excel(n)).into_owned();
        let sel = d2r_ui::monster_target::selection_table(&text("monstats.txt"), &text("monstats2.txt"));
        let vines: Vec<_> = ["plaguepoppy", "cycleoflife", "vinecreature"].iter().map(|m| (*m, sel.get(*m).map(|f| f.hoverable(false)))).collect();
        check("vines unselectable (isSel)", vines.iter().all(|(_, h)| *h == Some(false)), format!("{vines:?}"));

        reset();
        take();
        let step = 1. / 25.;
        let at = [100., 0., 100.];
        let mut v = Visible::default();
        // Summon: spawn mode S1 (no start function), then NU.
        v.drive(&pod, 0x51, "vinecreature", at, 0., Mode::Skill1, step);
        let first = take();
        check("spawn S1 draws nothing", first.is_empty(), format!("{first:?}"));
        let mut frames = Vec::new();
        for f in 0..80 {
            v.drive(&pod, 0x51, "vinecreature", at, 0., Mode::Neutral, step);
            tick(step);
            for l in take() {
                frames.push((f, l));
            }
        }
        let launches: Vec<_> = frames.iter().filter(|(_, l)| l.starts_with("launch vine beast neutral")).map(|(f, _)| *f).collect();
        check("neutral at once, then every 36 frames", launches == [0, 36, 72], format!("{frames:?}"));
        let fades: Vec<_> = frames.iter().filter(|(_, l)| l.starts_with("end vine beast neutral Unit")).map(|(f, _)| *f).collect();
        check("old neutral explodes at each refire", fades == [36, 72], format!("{frames:?}"));
        // creeper-pods: the classic collision search (Manhattan 1 around the unit's subtile, any owner).
        {
            let base = [300.25f32, 0., 300.25];
            let cell0 = nav::cell_of([base[0], base[2]]);
            let shifted = |n: i32| {
                (1..400)
                    .map(|k| base[0] + k as f32 * 0.05)
                    .find(|x| { let c = nav::cell_of([*x, base[2]]); (c[0] - cell0[0]).abs() + (c[1] - cell0[1]).abs() == n })
                    .map(|x| [x, base[1], base[2]])
                    .expect("shifted cell")
            };
            let (near, far) = (shifted(1), shifted(2));
            let run = |v: &mut Visible, unit: u64, start: [f32; 3], then: [f32; 3], frames: usize| {
                let mut out = Vec::new();
                for f in 0..frames {
                    let p = if f == 0 { start } else { then };
                    v.drive(&pod, unit, "cycleoflife", p, 0., Mode::Neutral, step);
                    tick(step);
                    out.extend(take().into_iter().map(|l| (f, l)));
                }
                out
            };
            let ends = |log: &[(usize, String)]| log.iter().filter(|(_, l)| l.starts_with("end vine beast neutral Unit")).map(|(f, _)| *f).collect::<Vec<_>>();
            reset();
            take();
            // The unit's position moves one subtile after its first pod (server correction, interpolation).
            let near_log = run(&mut Visible::default(), 0x61, base, near, 40);
            check("search: a pod one subtile away explodes", ends(&near_log) == [36], format!("{near_log:?}"));
            reset();
            take();
            let far_log = run(&mut Visible::default(), 0x62, base, far, 40);
            check("search: a pod two subtiles away stays", ends(&far_log).is_empty(), format!("{far_log:?}"));
            reset();
            take();
            // The unit leaves the feed and comes back (a new driver state): its first pod explodes the orphan.
            let first = run(&mut Visible::default(), 0x63, base, base, 5);
            let again = run(&mut Visible::default(), 0x63, base, base, 2);
            check("search: an orphan pod of the same unit explodes", ends(&first).is_empty() && ends(&again) == [0], format!("{first:?} {again:?}"));
            reset();
            take();
            // Any owner: another vine standing on the same cell explodes the first one's pod.
            let one = run(&mut Visible::default(), 0x64, base, base, 3);
            let other = run(&mut Visible::default(), 0x65, base, base, 2);
            check("search: any owner", ends(&one).is_empty() && ends(&other) == [0], format!("{one:?} {other:?}"));
            reset();
            take();
            // Walk pods are not class 468: a neutral fire on a walk pod's cell leaves it.
            let mut w = Visible::default();
            w.drive(&pod, 0x66, "cycleoflife", base, 0., Mode::Walk, step);
            tick(step);
            let walked = take();
            let stand = run(&mut w, 0x66, base, base, 40);
            let walk_end = stand.iter().any(|(_, l)| l.starts_with("end vine beast walk"));
            check("search: walk pods stay", walked.iter().any(|l| l.starts_with("launch vine beast walk")) && !walk_end, format!("{walked:?} {stand:?}"));
            reset();
            take();
        }
        // S1 from NU: the attack pod (cltstfunc 49).
        v.drive(&pod, 0x51, "vinecreature", at, 0., Mode::Skill1, step);
        let s1 = take();
        check("S1 start: attack pod", s1.iter().any(|l| l.starts_with("launch vine beast attack")), format!("{s1:?}"));
        // Walk: one pod per 36 frames, walk 1 or walk 2 by the seed; Range ends dispatch.
        let mut walk = Vec::new();
        for f in 0..400 {
            let p = [100. + f as f32 * 0.01, 0., 100.];
            v.drive(&pod, 0x51, "vinecreature", p, 0., Mode::Walk, step);
            tick(step);
            walk.extend(take().into_iter().map(|l| (f, l)));
        }
        let w: Vec<_> = walk.iter().filter(|(_, l)| l.starts_with("launch vine beast walk")).collect();
        let both = w.iter().any(|(_, l)| l.contains("walk 1")) && w.iter().any(|(_, l)| l.contains("walk 2"));
        check("walk pods", w.len() >= 10 && both, format!("{w:?}"));
        let range_end = walk.iter().any(|(_, l)| l.starts_with("end vine beast walk") && l.contains("RangeEnd"));
        check("range ends dispatch", range_end, format!("{walk:?}"));
        // Death.
        v.drive(&pod, 0x51, "vinecreature", at, 0., Mode::Death, step);
        let d = take();
        let death_ok = d.iter().any(|l| l.starts_with("launch vine beast death")) && d.iter().any(|l| *l == format!("sound {DEATH_SOUND}"));
        check("death", death_ok, format!("{d:?}"));
        // Server DT then DD (0x69 twice): one unsummon only (user observation: kill and replacement look alike).
        v.drive(&pod, 0x51, "vinecreature", at, 0., Mode::Dead, step);
        let dd = take();
        check("DD after DT adds no second death", !dd.iter().any(|l| l.starts_with("launch vine beast death")), format!("{dd:?}"));
        // Recycler delay on a corpse.
        reset();
        take();
        assert!(recycle(&pod, 325, 0x51, "vinecreature", Some(77), [50., 0., 50.], 0.));
        let mut rec_log = Vec::new();
        let mut hidden = Vec::new();
        for f in 1..=50 {
            let h = tick(step);
            if !h.is_empty() {
                hidden.push((f, h));
            }
            rec_log.extend(take().into_iter().map(|l| (f, l)));
        }
        let expl: Vec<_> = rec_log.iter().filter(|(_, l)| l.starts_with("launch recycler explosion")).map(|(f, _)| *f).collect();
        let vines: Vec<_> = rec_log.iter().filter(|(_, l)| l.starts_with("launch recycler vine")).map(|(f, _)| *f).collect();
        check("explosion at frame 24", expl == [24], format!("{rec_log:?}"));
        check("corpse hidden at frame 24", hidden == [(24, vec![77])], format!("{hidden:?}"));
        check("1 + 3 recycler vines at frame 37", vines == [37, 37, 37, 37], format!("{rec_log:?}"));
        let prog = rec_log.iter().any(|(f, l)| *f == 24 && l == "sound necromancer_corpseexp_1");
        check("prog sound", prog, format!("{rec_log:?}"));
        reset();
        assert!(failures.is_empty(), "{} failure(s):\n{}", failures.len(), failures.join("\n"));
    }
}
