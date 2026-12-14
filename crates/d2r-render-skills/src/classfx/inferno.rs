//! Sorceress Inferno 41 in ordinary Play (CL1.skill-41): the start requests, channel mana, retry, interrupt, state
//! window, rank range and fire damage with the Warmth synergy around the sorcfire held channel
//! (`castapi::inferno`). That channel keeps drawing the installed effect:
//! - `srvmissilea` infernoflame1 -> `infernoflame_1` -> `flamethrower`;
//! - the client RNG picks cltmissilea / cltmissileb, and `infernoflame_2` -> `flamethrower_2`;
//! - the empty `sourceSkill` filter branch `entity_vfx` names `vfx_flamethrower.particles` with TrackReleasePoint.
//!
//! Not this path: the other branches of the same units (FetishInferno, mon inferno sentry, Imp Inferno) and the
//! monster channels (Baal Inferno, Diablo's fire skills, Arctic Blast 230 with the same handlers). Every hook below
//! acts on skill 41 (or the Inferno row through infernoflame1/2) only.
//!
//! SOURCE (classic reference D2MOO 2eef3a65 Skills.cpp / SkillSor.cpp / D2Skills.cpp), with the installed skills.txt
//! row 41:
//! - Request: every player request runs `SKILLS_StartSkill`.
//!   1. The charge first (`SKILLS_HasManaOrChargesForUsedSkill`).
//!   2. Then `SKILLS_SrvSt11_Inferno_ArcticBlast`: the Inferno state OR mana >= `startmana` << 8 (installed 6 mana).
//!   3. Then `SKILLS_StartInferno`: a fresh state until the game frame + 20, or, with the state up, a sequence rewind,
//!      the expiry SET to the frame + 6 (classic; the installed D2R refresh writes + 7, milestone11) and a flame at
//!      once.
//!   4. Then `D2GAME_SKILLMANA_Consume`: row 41 has no `usemanaondo`, so the sequence's own Do19 flames charge
//!      nothing (`SKILLS_ExecuteSkill`). The charge is `(mana + (lvl - 1) * lvlmana) << manashift`, min
//!      `minmana` << 8 (installed 24 / 1 / 2 / 0): 96/256 at rank 1, 172/256 at rank 20.
//!
//!   A refused request runs nothing and charges nothing; each later request is judged afresh.
//! - Held cadence: classic charges per accepted request. The held client's re-request cadence is UNRESOLVED (wiki
//!   Technical "Inferno source channel and packets": held input and state renewal unresolved). The installed skilldesc
//!   line `StrSkillManaCostPerSecond` with skillcalc 22 `mps` (usmc * 25 / 256) states one charge per 25 Hz game
//!   frame. So the viewer makes one request per held game frame from the release.
//! - Damage: infernoflame1/2 carry `Skill` Inferno (`MISSILE_CalculateDamageData`). The rule:
//!   - `SKILLS_GetMin/MaxElemDamage`: `(EMin + level bonus) << HitShift`, then the synergy percent
//!     (`EDmgSymPerCalc`), then the owner's fire mastery on the raised value.
//!   - The maximum always takes the synergy; the minimum takes it when it exceeds 256 or `EMinLev1` is set (24 here).
//!   - Installed synergy `(skill('Warmth'.blvl))*par8` with Param8 16: 16 % per hard Warmth rank.
//!   - Fire, HitShift 3, per collision frame (`map_units::PER_FRAME_FIRE`).
//!   - `DamageRate` 82 only scales damage reduction (MissMode.cpp 4871), which no viewer monster has.
//!
//! Viewer accounting (one console summary per channel):
//! - start: the press request, fresh or refreshing the state;
//! - sustained: accepted held requests;
//! - empty mana: refused held requests. The flames pause while the button stays held and resume at the first accepted
//!   request, fresh after the state expired, which needs `startmana` again;
//! - interrupted: installed `interrupt` 1 and a Seam A blow that enters get-hit (`PlayerHit::recover`). The channel
//!   ends and stays ended until the button is up. UNSUPPORTED: classic re-requests after the get-hit mode, which the
//!   viewer does not model (no player get-hit mode or frame count);
//! - deliberate release: the button up ends the channel; the state runs out 7 frames after the last accepted request.
//!
//! A refused press starts no channel and stays refused until the button is up. UNSUPPORTED: the classic held client
//! re-requests; the viewer casts on press edges only. HOST POLICY: the held loop pose stays during an empty-mana pause
//! (classic: neutral until a request is accepted again, then the SQ sequence restarts).
//!
//! Controls: `D2R_INFERNO41=0` restores the sorcfire channel unchanged (no gate, no charge, level 1 range, no
//! synergy). `D2R_INFERNO41_DAMAGE=0` keeps the channel and leaves the hits on the ordinary table rule, which has no
//! synergy.
use super::int;
use super::transformed_melee::ManaCost;
use crate::map_particles::castapi::{CastHeld, EffectUnit};
use crate::map_units::{apply_ratio, elem_index, UnitHitResult, UnitId, UnitRegistry};
use std::collections::BTreeMap;
use std::sync::{Mutex, RwLock};

pub(crate) const ID: u32 = 41;
const NAME: &str = "Inferno";
pub(crate) const OFF_ENV: &str = "D2R_INFERNO41";
pub(crate) const DAMAGE_OFF_ENV: &str = "D2R_INFERNO41_DAMAGE";
/// The installed synergy formula; any other one is refused (not evaluated).
const SYNERGY: &str = "(skill('Warmth'.blvl))*par8";
const MISSILES: [&str; 2] = ["infernoflame1", "infernoflame2"];
/// SOURCE `SKILLS_StartInferno`: a fresh Inferno state expires 20 game frames after the start.
pub(crate) const FRESH_FRAMES: f64 = 20.0;
/// The installed refresh (milestone11: + 7; classic D2MOO + 6): an accepted request with the state up sets the expiry.
pub(crate) const REFRESH_FRAMES: f64 = 7.0;
const HZ: f64 = 25.0;

type Row = BTreeMap<String, String>;

struct Source {
    mana: ManaCost,
    start256: i32,
    p1: i32,
    p2: i32,
    interrupt: bool,
    /// Percent per hard Warmth rank (Param8), or why the synergy is withheld.
    synergy: Result<i32, String>,
}

/// The request gate in 1/256 mana (SOURCE order: the charge, then the state or `startmana`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gate {
    pub start256: i32,
    pub cost256: i32,
}

impl Gate {
    /// The pool a request needs: the charge with the state up, else also `startmana` << 8.
    pub fn need256(&self, state_up: bool) -> i32 {
        if state_up { self.cost256 } else { self.cost256.max(self.start256) }
    }
    #[cfg(test)]
    pub fn admits(&self, mana256: i32, state_up: bool) -> bool {
        mana256 >= self.need256(state_up)
    }
}

/// Why a channel ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum End {
    Release,
    ReleaseStarved,
    Interrupt,
}

/// The Inferno state window and the open channel (game frames on the cast clock).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Channel {
    pub state_until_f: f64,
    pub open: bool,
    /// Held requests are refused (empty mana): no flames until one is accepted.
    pub starved: bool,
    /// Ended early (refused press or interrupt): held reports read as released until the button is up.
    pub cut: bool,
}

impl Channel {
    pub fn state_up(&self, now_f: f64) -> bool {
        now_f.is_finite() && now_f < self.state_until_f
    }
    /// An accepted request (SOURCE `SKILLS_StartInferno`): a fresh state for 20 frames, or the held state's expiry
    /// set to now + 7. Returns whether it was fresh.
    pub fn accept(&mut self, now_f: f64) -> bool {
        let fresh = !self.state_up(now_f);
        self.state_until_f = now_f + if fresh { FRESH_FRAMES } else { REFRESH_FRAMES };
        self.open = true;
        self.starved = false;
        self.cut = false;
        fresh
    }
    pub fn refuse_press(&mut self) {
        self.open = false;
        self.starved = false;
        self.cut = true;
    }
    pub fn end(&mut self, why: End) {
        self.open = false;
        self.starved = false;
        self.cut |= why == End::Interrupt;
    }
}

/// One channel's requests, kept apart by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Account {
    pub start_fresh: bool,
    pub start256: i64,
    pub sustained: u32,
    pub sustained256: i64,
    pub pauses: u32,
    pub refused: u32,
    pub resumed: u32,
    pub resumed_fresh: u32,
    pub resumed256: i64,
}

impl Account {
    pub fn total256(&self) -> i64 {
        self.start256 + self.sustained256 + self.resumed256
    }
    pub fn line(&self, why: End) -> String {
        format!(
            "{}: start {} {:.2} mana; sustained {} requests {:.2} mana; empty mana {} pauses ({} refused requests), resumed {} ({} fresh) {:.2} mana; total {:.2} mana",
            match why {
                End::Release => "deliberate release",
                End::ReleaseStarved => "release during an empty-mana pause",
                End::Interrupt => "get-hit interrupt (skills.txt interrupt 1), ended until the button is up",
            },
            if self.start_fresh { "fresh" } else { "refreshing the state" },
            self.start256 as f64 / 256.0,
            self.sustained,
            self.sustained256 as f64 / 256.0,
            self.pauses,
            self.refused,
            self.resumed,
            self.resumed_fresh,
            self.resumed256 as f64 / 256.0,
            self.total256() as f64 / 256.0,
        )
    }
}

/// What one held request did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Request {
    Sustained,
    Resumed { fresh: bool },
    Paused,
    Refused,
}

/// One held request at `now_f` with the pool's answer `paid(need256)` (SOURCE `SKILLS_StartSkill` order): updates
/// the channel and the account.
pub(crate) fn request(channel: &mut Channel, account: &mut Account, gate: Gate, now_f: f64, paid: impl FnOnce(i32) -> bool) -> Request {
    let need = gate.need256(channel.state_up(now_f));
    if !paid(need) {
        account.refused += 1;
        if channel.starved {
            return Request::Refused;
        }
        channel.starved = true;
        account.pauses += 1;
        return Request::Paused;
    }
    let was_starved = channel.starved;
    let fresh = channel.accept(now_f);
    if was_starved {
        account.resumed += 1;
        account.resumed_fresh += u32::from(fresh);
        account.resumed256 += i64::from(gate.cost256);
        Request::Resumed { fresh }
    } else {
        account.sustained += 1;
        account.sustained256 += i64::from(gate.cost256);
        Request::Sustained
    }
}

/// SOURCE `SKILLS_GetMinElemDamage` / `SKILLS_GetMaxElemDamage` synergy step on the shifted range (before mastery).
pub(crate) fn synergy_range256(base: [i32; 2], e_min_lev1: i32, bonus_pct: i32) -> [i32; 2] {
    let [mut min, mut max] = base;
    if bonus_pct != 0 {
        if min > 256 || e_min_lev1 != 0 {
            min += apply_ratio(min, bonus_pct, 100);
        }
        max += apply_ratio(max, bonus_pct, 100);
    }
    [min, max]
}

#[derive(Default)]
struct Live {
    channel: Channel,
    account: Account,
    hit_cursor: u64,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);
static LIVE: Mutex<Option<Live>> = Mutex::new(None);

fn text<'a>(row: &'a Row, key: &str) -> &'a str {
    row.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("")
}

fn read_synergy(skill: &Row) -> Result<i32, String> {
    if text(skill, "EDmgSymPerCalc").replace(' ', "") != SYNERGY {
        return Err("unrecognized Inferno EDmgSymPerCalc".into());
    }
    if elem_index(text(skill, "EType")) != elem_index("fire") {
        return Err("Inferno EType is not fire".into());
    }
    int(skill, "Param8").ok_or_else(|| "missing Inferno Param8".into())
}

fn read_source(skill: &Row) -> Result<Source, String> {
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Inferno *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "sor"), ("anim", "SQ"), ("srvstfunc", "11"), ("srvdofunc", "19"), ("repeat", "1"), ("calc1", "ln12/2")] {
        if !text(skill, key).replace(' ', "").eq_ignore_ascii_case(value) {
            return Err(format!("unsupported Inferno {key}"));
        }
    }
    // Per-Do mana (SKILLS_ExecuteSkill's USEMANAONDO branch) is another charge rule: not this path.
    if !matches!(text(skill, "usemanaondo"), "" | "0") {
        return Err("Inferno usemanaondo is not supported".into());
    }
    let start = int(skill, "startmana").unwrap_or(0);
    if !(0..=i32::from(u16::MAX)).contains(&start) {
        return Err("Inferno startmana out of range".into());
    }
    Ok(Source {
        mana: ManaCost::parse(skill)?,
        start256: start << 8,
        p1: int(skill, "Param1").unwrap_or(0),
        p2: int(skill, "Param2").unwrap_or(0),
        interrupt: int(skill, "interrupt") == Some(1),
        synergy: read_synergy(skill),
    })
}

/// Validate the installed row; `publish` makes the result the live source.
pub(super) fn install(skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_source(skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Inferno source lock poisoned")?;
        *live = None;
        if let Ok(mut l) = LIVE.lock() {
            *l = None;
        }
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn switch_on() -> bool {
    std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

/// The ordinary Play path is on (installed row, no off switch).
pub(crate) fn on() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some()) && switch_on()
}

fn damage_on() -> bool {
    on() && std::env::var(DAMAGE_OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn rank() -> i32 {
    crate::map_monsters::skill_level().0
}

/// The hard Warmth rank the synergy reads. HOST POLICY: the viewer's learned Warmth rank (the one its passive
/// regeneration uses, `D2R_WARMTH_RANK37`, else the host skill level; 0 with Warmth off) stands as `blvl`. The
/// viewer has no items or other skill bonuses, so the hard and effective ranks are the same.
fn warmth_blvl() -> i32 {
    super::warmth::rank().0.max(0)
}

fn gate() -> Option<Gate> {
    let source = SOURCE.read().ok()?;
    let source = source.as_ref()?;
    Some(Gate { start256: source.start256, cost256: source.mana.cost256(rank()) })
}

fn now_frames() -> f64 {
    crate::map_particles::cast::clock(f64::NAN) * HZ
}

/// `calc1` ln12/2 (min 1) at `rank` (SOURCE `SKILLS_DoInferno`).
pub(crate) fn range_at(rank: i32, p1: i32, p2: i32) -> i32 {
    crate::map_particles::castapi::inferno::inferno_range(rank, p1, p2)
}

/// (rank, range frames) of the Play plan; None when off.
pub(crate) fn rank_range(skill: &Row) -> Option<(i32, i32)> {
    if int(skill, "*Id") != Some(ID as i32) || !switch_on() {
        return None;
    }
    let r = rank();
    Some((r, range_at(r, int(skill, "Param1").unwrap_or(0), int(skill, "Param2").unwrap_or(0))))
}

/// The console receipt of the install line.
pub(crate) fn receipt() -> String {
    let damage = damage_on();
    let Ok(source) = SOURCE.read() else { return "values WITHHELD (lock)".into() };
    let Some(s) = source.as_ref() else { return "values WITHHELD (no row)".into() };
    let r = rank();
    let cost = s.mana.cost256(r);
    let synergy = match &s.synergy {
        Ok(per) if damage => format!("fire damage + {} % Warmth synergy ({per} % x hard Warmth rank {}, HOST POLICY viewer Warmth rank; SOURCE order synergy then fire mastery; {DAMAGE_OFF_ENV}=0 off)", per * warmth_blvl(), warmth_blvl()),
        Ok(_) => format!("Warmth synergy off ({DAMAGE_OFF_ENV}=0): ordinary table rule"),
        Err(error) => format!("Warmth synergy WITHHELD ({error}): ordinary table rule"),
    };
    format!(
        "rank {r} (HOST POLICY D2R_SKILL_LEVEL): each request needs {}/256 (startmana) unless the Inferno state holds, else the charge {cost}/256; one request at the press and per held game frame = {:.2} mana/s (skilldesc mps; classic per accepted request, held re-request cadence UNRESOLVED); refused held requests pause the flames and retry; range {} frames; state +{FRESH_FRAMES} fresh / set to +{REFRESH_FRAMES} per accepted request; get-hit interrupt {}; {synergy}",
        s.start256,
        cost as f64 * HZ / 256.0,
        range_at(r, s.p1, s.p2),
        if s.interrupt { "on (interrupt 1), ended until the button is up (classic re-request after get-hit UNSUPPORTED)" } else { "off" }
    )
}

/// The press request. None: paid (or not this path), the table chain
/// builds the first flame; Some(Err): refused, nothing starts.
pub(crate) fn start(skill: u32) -> Option<Result<Vec<EffectUnit>, String>> {
    if skill != ID || !on() {
        return None;
    }
    let g = gate()?;
    let now_f = now_frames();
    let Ok(mut slot) = LIVE.lock() else { return None };
    let live = slot.get_or_insert_with(Live::default);
    let up = live.channel.state_up(now_f);
    let need = g.need256(up);
    if !super::table_release_affordable(ID, need) || !super::table_release_pay(ID, g.cost256) {
        live.channel.refuse_press();
        println!("906 classes Inferno press refused: the pool is below {need}/256 ({}; SOURCE SKILLS_StartSkill / SrvSt11); no channel until the button is up (held re-request UNSUPPORTED: press edges only)", if up { "the charge, Inferno state up" } else { "startmana and the charge" });
        return Some(Err(format!("{NAME} start requires mana ({need}/256)")));
    }
    let fresh = live.channel.accept(now_f);
    let _ = crate::map_player_hit::take_player_hits(&mut live.hit_cursor);
    live.account = Account { start_fresh: fresh, start256: i64::from(g.cost256), ..Account::default() };
    println!(
        "906 classes Inferno start: {} Inferno state to frame {:.0} (cast clock), charged {}/256; {}",
        if fresh { "fresh" } else { "refreshed" }, live.channel.state_until_f, g.cost256, receipt()
    );
    None
}

/// One game frame of the channel with the
/// channel's own step (`fire`, `done`). Returns the step to use: a refused request pauses the flames while held,
/// an interrupt or the button up ends the channel.
pub(crate) fn frame(held: bool, fire: bool, done: bool) -> (bool, bool) {
    if !on() {
        return (fire, done);
    }
    let Some(g) = gate() else { return (fire, done) };
    let source_interrupt = SOURCE.read().ok().and_then(|s| s.as_ref().map(|s| s.interrupt)).unwrap_or(false);
    let Ok(mut slot) = LIVE.lock() else { return (fire, done) };
    let Some(live) = slot.as_mut() else { return (fire, done) };
    if !live.channel.open {
        return (fire, done);
    }
    if done || !held {
        let why = if live.channel.starved { End::ReleaseStarved } else { End::Release };
        live.channel.end(why);
        println!("906 classes Inferno channel ended, {}", live.account.line(why));
        return (false, true);
    }
    if source_interrupt && crate::map_player_hit::take_player_hits(&mut live.hit_cursor).iter().any(|h| h.recover) {
        live.channel.end(End::Interrupt);
        println!("906 classes Inferno channel ended, {}", live.account.line(End::Interrupt));
        return (false, true);
    }
    let Live { channel, account, .. } = live;
    let step = request(channel, account, g, now_frames(), |need| {
        crate::map_player_hit::can_afford_cast_mana(need) == Some(true)
            && crate::map_player_hit::spend_player_mana(g.cost256).is_some_and(|(_, _, paid)| paid)
    });
    match step {
        Request::Paused => println!(
            "906 classes Inferno empty mana: the pool is below {}/256, flames paused while held (each held frame requests again)",
            g.need256(channel.state_up(now_frames()))
        ),
        Request::Resumed { fresh } => println!("906 classes Inferno resumed: {} state, charged {}/256", if fresh { "fresh (startmana met)" } else { "refreshed" }, g.cost256),
        Request::Sustained | Request::Refused => {}
    }
    (fire && !channel.starved, false)
}

/// A held Inferno whose channel was refused at the press or interrupted reads as
/// released until the button is up (the held loop and the ticker see no hold); any other report passes unchanged
/// and clears the latch.
pub(crate) fn held(h: CastHeld) -> CastHeld {
    if !on() {
        return h;
    }
    let Ok(mut slot) = LIVE.lock() else { return h };
    let Some(live) = slot.as_mut() else { return h };
    if h.skill == Some(ID) {
        if live.channel.cut {
            return CastHeld { skill: None, ..h };
        }
    } else {
        live.channel.cut = false;
    }
    h
}

/// The mana line of this path.
pub(crate) fn policy() -> Option<String> {
    on().then(|| format!("classes CL1.skill-41: {} ({OFF_ENV}=0 off)", receipt()))
}

/// The fire range (1/256) of one Inferno flame hit at the registry's skill level: the shifted table range, the
/// Warmth synergy, then the owner's fire mastery. None: not this path (off, no tables, withheld synergy).
fn hit_range256(reg: &UnitRegistry) -> Option<(usize, [i32; 2], i32)> {
    let per = SOURCE.read().ok()?.as_ref()?.synergy.clone().ok()?;
    let tables = reg.damage_tables().filter(|t| t.level > 0)?;
    let row = tables.skill(NAME)?;
    let elem = elem_index(&row.etype)?;
    let bonus = per * warmth_blvl();
    let raised = synergy_range256(row.elem_range256(tables.level), row.e_min_lev[0], bonus);
    Some((elem, reg.sorceress_mastery_range(NAME, elem, raised), bonus))
}

/// A player Inferno flame's unit hit through the ordinary table
/// path with the Warmth synergy. None: not an Inferno flame, or off (the ordinary rule applies).
pub(crate) fn unit_hit(reg: &mut UnitRegistry, unit: UnitId, skill: &str, missile: &str) -> Option<bool> {
    if !skill.eq_ignore_ascii_case(NAME) || !MISSILES.iter().any(|m| m.eq_ignore_ascii_case(missile)) || !damage_on() {
        return None;
    }
    let (elem, range256, bonus) = hit_range256(reg)?;
    let result = reg.damage_element_table(unit, skill, Some(missile), elem, range256);
    if super::sweep_on() {
        println!("906 classes inferno hit {}", serde_json::json!({
            "unit": unit, "missile": missile, "level": reg.damage_tables().map(|t| t.level),
            "warmth_blvl": warmth_blvl(), "synergy_pct": bonus, "range256": range256, "result": format!("{result:?}"),
        }));
    }
    Some(result != UnitHitResult::NoUnit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed skills.txt row 41 columns this path reads.
    fn fixture() -> Row {
        row(&[
            ("skill", "Inferno"), ("*Id", "41"), ("charclass", "sor"), ("anim", "SQ"), ("srvstfunc", "11"), ("srvdofunc", "19"),
            ("repeat", "1"), ("calc1", "ln12/2"), ("startmana", "6"), ("minmana", "0"), ("manashift", "2"), ("mana", "24"),
            ("lvlmana", "1"), ("interrupt", "1"), ("Param1", "35"), ("Param2", "3"), ("Param3", "4"), ("Param8", "16"),
            ("EType", "fire"), ("EDmgSymPerCalc", "(skill('Warmth'.blvl))*par8"),
        ])
    }

    /// Charge, start need, range, synergy at ranks 1 / 20, and the unsupported-row refusals.
    #[test]
    fn row_values_and_refusals() {
        let s = read_source(&fixture()).unwrap();
        assert_eq!((s.mana.cost256(1), s.mana.cost256(20), s.start256, s.interrupt, s.synergy.clone()), (96, 172, 1536, true, Ok(16)));
        assert_eq!((range_at(1, s.p1, s.p2), range_at(20, s.p1, s.p2)), (17, 46));
        // skilldesc mps: the charge per 25 Hz frame.
        assert!((f64::from(s.mana.cost256(1)) * HZ / 256.0 - 9.375).abs() < 1e-9);
        for (key, value) in [("usemanaondo", "1"), ("srvdofunc", "18"), ("repeat", "0"), ("calc1", "ln12"), ("charclass", "dru"), ("*Id", "230")] {
            let mut bad = fixture();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad).is_err(), "{key} {value}");
        }
        // Another synergy formula withholds the synergy only (the channel stays).
        let mut other = fixture();
        other.insert("EDmgSymPerCalc".into(), "skill('Fire Bolt'.blvl)*par8".into());
        assert!(read_source(&other).unwrap().synergy.is_err());
    }

    /// SOURCE request order: the charge, then the state or startmana.
    #[test]
    fn request_gate_follows_the_state() {
        let g = Gate { start256: 1536, cost256: 172 };
        assert!(!g.admits(1535, false), "below startmana without the state");
        assert!(g.admits(1536, false));
        assert!(g.admits(172, true), "the state up needs only the charge");
        assert!(!g.admits(171, true), "below the charge even with the state");
        assert_eq!((g.need256(false), g.need256(true)), (1536, 172));
        let tiny = Gate { start256: 0, cost256: 96 };
        assert_eq!(tiny.need256(false), 96, "no startmana: the charge still applies");
    }

    /// Fresh +20, accepted requests SET the expiry to +7, the window after release, press refusal and the latch.
    #[test]
    fn state_window_and_latch() {
        let mut c = Channel::default();
        assert!(!c.state_up(100.0) && !c.state_up(f64::NAN));
        assert!(c.accept(100.0), "fresh");
        assert_eq!((c.state_until_f, c.open, c.cut), (120.0, true, false));
        assert!(!c.accept(101.0), "refresh");
        assert_eq!(c.state_until_f, 108.0, "SOURCE sets the expiry (+7), it does not extend it");
        c.end(End::Release);
        assert!(!c.open && !c.cut, "release: no latch");
        assert!(c.state_up(107.9) && !c.state_up(108.0), "the state outlives the release to its expiry");
        c.accept(107.0);
        c.end(End::Interrupt);
        assert!(c.cut, "interrupt latches");
        let mut r = Channel::default();
        r.refuse_press();
        assert!(!r.open && r.cut && r.state_until_f == 0.0, "a refused press grants no state");
    }

    /// Start, sustained, empty mana pause, retry fresh after the state ran out, and the account.
    #[test]
    fn held_requests_pause_and_resume() {
        let g = Gate { start256: 1536, cost256: 172 };
        let (mut c, mut a) = (Channel::default(), Account { start_fresh: true, start256: 172, ..Account::default() });
        c.accept(0.0);
        let mut pool = 172 * 3 + 100;
        let pay = |need: i32, pool: &mut i32| {
            let ok = *pool >= need;
            if ok {
                *pool -= 172;
            }
            ok
        };
        let mut steps = Vec::new();
        for f in 1..=12 {
            steps.push(request(&mut c, &mut a, g, f as f64, |need| pay(need, &mut pool)));
        }
        assert_eq!(&steps[..4], &[Request::Sustained, Request::Sustained, Request::Sustained, Request::Paused]);
        assert!(steps[4..].iter().all(|s| *s == Request::Refused));
        assert!(c.starved && c.open);
        assert_eq!(c.state_until_f, 10.0, "the last accepted request at frame 3 set +7");
        // The pool refills to 1535 (below startmana) after the state ran out: still refused; 1536 resumes fresh.
        pool = 1535;
        assert_eq!(request(&mut c, &mut a, g, 13.0, |need| pay(need, &mut pool)), Request::Refused);
        pool = 1536;
        assert_eq!(request(&mut c, &mut a, g, 14.0, |need| pay(need, &mut pool)), Request::Resumed { fresh: true });
        assert_eq!(c.state_until_f, 34.0);
        // Within the window a refusal followed by an accepted request refreshes (needs only the charge).
        pool = 0;
        assert_eq!(request(&mut c, &mut a, g, 15.0, |need| pay(need, &mut pool)), Request::Paused);
        pool = 172;
        assert_eq!(request(&mut c, &mut a, g, 16.0, |need| pay(need, &mut pool)), Request::Resumed { fresh: false });
        assert_eq!((a.sustained, a.pauses, a.refused, a.resumed, a.resumed_fresh), (3, 2, 11, 2, 1));
        assert_eq!(a.total256(), 172 * 6);
        assert!(a.line(End::ReleaseStarved).starts_with("release during an empty-mana pause"));
    }

    /// SOURCE synergy step: the max always, the min when above 256 or EMinLev1 set; at rank 20 with Warmth 20.
    #[test]
    fn synergy_raises_the_shifted_range() {
        // Inferno rank 20: (580 .. 635) << 3; Warmth 20 x 16 % = 320 %.
        assert_eq!(synergy_range256([580 << 3, 635 << 3], 24, 320), [19_488, 21_336]);
        assert_eq!(synergy_range256([36 << 3, 72 << 3], 24, 16), [334, 668], "rank 1, Warmth 1");
        assert_eq!(synergy_range256([200, 300], 0, 50), [200, 450], "min at or below 256 without EMinLev1 keeps its value");
        assert_eq!(synergy_range256([200, 300], 0, 0), [200, 300]);
    }

    /// The Play range follows the host rank; the off switch keeps the plan's own range.
    #[test]
    fn rank_range_of_the_row() {
        let s = fixture();
        if std::env::var_os(OFF_ENV).is_none() && std::env::var_os("D2R_SKILL_LEVEL").is_none() {
            assert_eq!(rank_range(&s), Some((20, 46)));
        }
        let mut other = s.clone();
        other.insert("*Id".into(), "230".into());
        assert_eq!(rank_range(&other), None, "Arctic Blast keeps its own path");
    }

    /// Installed row 41: source values, the live pool refusal, and one flame hit on
    /// a registry unit through the table path with the synergy.
    #[test]
    #[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
    fn installed_inferno_row_pool_and_hit() {
        let files = d2r_assets::gamefiles::require();
        let read = |path: &str| files.read(path).map_err(|error| error.to_string());
        let skills_bytes = read(crate::map_particles::cast::SKILLS_TXT).unwrap();
        let skills = crate::map_particles::cast::tsv_rows(&skills_bytes);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).unwrap();
        let s = read_source(skill).unwrap();
        assert_eq!((s.mana.cost256(1), s.mana.cost256(20), s.start256, s.interrupt, s.synergy.clone()), (96, 172, 1536, true, Ok(16)));
        use crate::map_player_hit as player;
        player::note_tables_from(&read);
        player::select_player_mana_class("Sorceress");
        player::with_player(17, |_| ()).unwrap();
        player::set_unlimited_cast_mana(false);
        let g = Gate { start256: s.start256, cost256: s.mana.cost256(20) };
        let start = player::current_player_mana().unwrap();
        assert!(g.admits(start.current256, false), "{start:?}");
        let drain = start.current256 - (g.start256 - 1);
        assert!(player::spend_player_mana(drain).unwrap().2);
        let low = player::current_player_mana().unwrap().current256;
        assert!(!g.admits(low, false) && g.admits(low, true));
        // The flame's table range at rank 20 with the synergy (no mastery ranks on a fresh registry).
        let missiles = String::from_utf8_lossy(&read(crate::map_particles::cast::MISSILES_TXT).unwrap()).into_owned();
        let tables = crate::map_monsters::damage_tables(&String::from_utf8_lossy(&skills_bytes), &missiles, None, 20).unwrap();
        let row = tables.skill(NAME).unwrap();
        assert_eq!(synergy_range256(row.elem_range256(20), row.e_min_lev[0], 16 * 20), [19_488, 21_336]);
    }
}
