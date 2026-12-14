//! GenericPet's installed War Goatman melee choices, including the supplied monseq.
use super::*;
use crate::map_player_hit::{roll_crit, roll_melee_pct256};
use crate::map_units::{Unit, UnitClass};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Attack,
    Stun,
    Berserk,
    Frenzy,
    Cleave,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires installed Goatman animation and skill tables"]
    fn installed_goat_actions_damage_states_and_arc() {
        let files = d2r_assets::gamefiles::require();
        let read = |p: &str| files.read(p).map_err(|e| e.to_string());
        let text = |name: &str| {
            String::from_utf8_lossy(&read(&format!("data/global/excel/{name}.txt")).unwrap())
                .into_owned()
        };
        let mon = text("monstats");
        let ex = text("monstats2");
        let kind = |id: &str| {
            crate::map_monsters::kind_from_tables(UnitKind::blank(id, id), &mon, &ex).0
        };
        let mut k = kind("wargoatman");
        let records =
            units::animdata_records(&read("data/global/animdata.d2").unwrap()).unwrap();
        k.hit_frames = units::hit_frames_from_animdata(&k, &records).0;
        let path = "data/hd/character/enemy/wargoatman.json";
        let (set, names) = load_actor(&read, &mut k, &read(path).unwrap(), path).unwrap();
        k.clip_seconds = names
            .into_iter()
            .map(|c| {
                let duration = set.duration(&c).unwrap();
                (c, duration)
            })
            .collect();
        assert!(k.hit_frames.contains(&("attack1".to_string(), 12, 20)));
        let mut actors = UnitRegistry::new();
        let index = actors.add_kind(k.clone());
        let pet = actors.spawn(index, [40., 0., 40.], 0.);
        let friendly = pet | FRIENDLY_BIT;
        let actor = actors.unit(pet).unwrap();
        let mut reg = UnitRegistry::new();
        let index = reg.add_kind(kind("fallen1"));
        let main = reg.spawn(index, [44., 0., 40.], 0.);
        let side = reg.spawn(index, [44., 0., 42.], 0.);
        let behind = reg.spawn(index, [36., 0., 40.], 0.);
        struct Open;
        impl PathGrid for Open {
            fn mask(&self, _: nav::Cell) -> u16 {
                0
            }
        }

        let mut seed = D2Seed::for_unit(231, pet);
        for level in 1..=5 {
            let mut book = Goat::read(&read, 1, level, 231).unwrap();
            assert!(book.ready(&k));
            assert_eq!(book.choices.len(), level as usize);
            assert_eq!(book.cleave_event, (11, 20));
            assert_eq!(book.attack_speed, 10 + level - 1);
            let want = book.choices.last().unwrap().action;
            let mut done = false;
            for _ in 0..1000 {
                let mut state = State::default();
                for id in [main, side, behind] {
                    let t = reg.unit_mut(id).unwrap();
                    t.hp_max = 4000;
                    t.hp = 4000;
                    t.hp256 = t.hp << 8;
                    t.mode = Mode::Neutral;
                    // A Berserk hit can cross complete physical immunity. The separate crushing
                    // blow event also reads physical resistance, so it cannot supply the loss.
                    t.resist_add[0] = if want == Action::Berserk { 100 } else { 0 };
                }
                let base = reg.unit(main).unwrap().hp256;
                assert!(book.start(
                    &mut state,
                    &mut seed,
                    &k,
                    actor,
                    reg.unit(main).unwrap(),
                    &reg,
                    Aura::default()
                ));
                let s = state.swing.as_ref().unwrap();
                if s.choice.action != want {
                    continue;
                }
                let at = s.at;
                let mut anim = actor.clone();
                anim.mode = Mode::Attack1;
                assert!(
                    (at - k.clip_seconds("attack1")
                        * if want == Action::Cleave {
                            11. / 20.
                        } else {
                            12. / 20.
                        })
                    .abs()
                        < 1e-5
                );
                book.advance(
                    &mut state,
                    &mut seed,
                    friendly,
                    &anim,
                    &k,
                    0.,
                    false,
                    &Open,
                    &mut reg,
                    Aura::default(),
                );
                assert!(state.pending());
                assert_eq!(reg.unit(main).unwrap().hp256, base);
                if want == Action::Berserk {
                    assert_eq!(state.armor(200, reg.frame), 0);
                    assert_eq!(state.armor(200, reg.frame + book.berserk_frames), 200);
                    reg.unit_mut(main).unwrap().resist_add[1] = 100;
                }
                anim.clip_t = at;
                book.advance(
                    &mut state,
                    &mut seed,
                    friendly,
                    &anim,
                    &k,
                    0.,
                    false,
                    &Open,
                    &mut reg,
                    Aura::default(),
                );
                assert!(!state.pending());
                let after = reg.unit(main).unwrap().hp256;
                reg.unit_mut(main).unwrap().resist_add[1] = 0;
                if after >= base
                    || (want == Action::Cleave && reg.unit(side).unwrap().hp256 >= base)
                {
                    continue;
                }
                match want {
                    Action::Stun => assert_eq!(
                        reg.stunned_until(main),
                        Some(reg.frame + book.stun_frames as u64)
                    ),
                    Action::Frenzy => {
                        assert_eq!(state.frenzy_stacks, 1);
                        assert!(state.walk_rate(reg.frame) > 1.);
                        assert_eq!(state.walk_rate(reg.frame + book.frenzy_frames), 1.);
                    }
                    _ => {}
                }
                assert_eq!(reg.unit(behind).unwrap().hp256, base);
                if want != Action::Cleave {
                    assert_eq!(reg.unit(side).unwrap().hp256, base);
                }
                book.advance(
                    &mut state,
                    &mut seed,
                    friendly,
                    &anim,
                    &k,
                    0.,
                    false,
                    &Open,
                    &mut reg,
                    Aura::default(),
                );
                assert_eq!(reg.unit(main).unwrap().hp256, after);
                done = true;
                break;
            }
            assert!(done, "rank {level} must select and land {want:?}");
        }
        let mut book = Goat::read(&read, 1, 5, 231).unwrap();
        let mut state = State::default();
        assert!(book.start(
            &mut state,
            &mut seed,
            &k,
            actor,
            reg.unit(main).unwrap(),
            &reg,
            Aura::default()
        ));
        let hp = reg.unit(main).unwrap().hp256;
        let mut anim = actor.clone();
        anim.mode = Mode::GetHit;
        book.advance(
            &mut state,
            &mut seed,
            friendly,
            &anim,
            &k,
            10.,
            false,
            &Open,
            &mut reg,
            Aura::default(),
        );
        assert!(!state.pending());
        assert_eq!(reg.unit(main).unwrap().hp256, hp);
        reg.unit_mut(main).unwrap().mode = Mode::Death;
        assert!(!book.start(
            &mut state,
            &mut seed,
            &k,
            actor,
            reg.unit(main).unwrap(),
            &reg,
            Aura::default()
        ));
    }
}

#[derive(Clone, Copy)]
struct Choice {
    action: Action,
    name: &'static str,
    rating: i32,
    hit_pct: i32,
    damage_pct: i32,
    resist_index: Option<usize>,
}

struct Packet {
    raw: i32,
    resist: i32,
    crit: bool,
}

struct Swing {
    choice: Choice,
    target: u64,
    death: u64,
    at: f32,
    packet: Option<Packet>,
}

#[derive(Default)]
pub(super) struct State {
    swing: Option<Swing>,
    frenzy_stacks: i32,
    frenzy_until: u64,
    frenzy_bonus: i32,
    berserk_until: u64,
    attack_speed: i32,
    cleave_speed: i32,
}

impl State {
    pub(super) fn pending(&self) -> bool {
        self.swing.is_some()
    }

    pub(super) fn armor(&self, base: i32, frame: u64) -> i32 {
        if frame < self.berserk_until { 0 } else { base }
    }

    fn frenzy(&self, frame: u64) -> i32 {
        if frame < self.frenzy_until {
            self.frenzy_bonus
        } else {
            0
        }
    }

    pub(super) fn walk_rate(&self, frame: u64) -> f32 {
        (100 + self.frenzy(frame)) as f32 / 100.
    }

    pub(super) fn clip_rate(&self, mode: Mode, frame: u64) -> f32 {
        match mode {
            Mode::Attack1 => {
                (100 + self.attack_speed + self.frenzy(frame) + self.cleave_speed).clamp(15, 175)
                    as f32
                    / 100.
            }
            Mode::Neutral | Mode::Walk | Mode::Run => self.walk_rate(frame),
            _ => 1.,
        }
    }
}

pub(super) struct Goat {
    choices: Vec<Choice>,
    owner_level: i32,
    rank: i32,
    defense: bear::DefenseRolls,
    attack_rate: i32,
    damage: [i32; 2],
    damage_percent: i32,
    crit: i32,
    hit_class: u8,
    close_squared: i32,
    melee_bonus: i32,
    attack_speed: i32,
    stun_frames: i32,
    frenzy_frames: u64,
    frenzy_range: [i32; 2],
    berserk_frames: u64,
    cleave_speed: i32,
    cleave_event: (usize, usize),
    cleave_width: f32,
    crush_chance: i32,
}

fn entry<'a>(table: &'a Tsv, col: &str, value: &str) -> Result<&'a [String], String> {
    table
        .rows
        .iter()
        .find(|r| table.get(r, col) == value)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("Goatman row {col}={value} missing"))
}

fn integer(value: &str) -> Result<i32, String> {
    value
        .parse()
        .map_err(|_| format!("invalid installed Goatman integer {value:?}"))
}

pub(super) fn diminishing(low: i32, high: i32, rank: i32) -> i32 {
    (low + (110 * rank / (rank + 6)) * (high - low) / 100).min(high)
}

impl Roster {
    pub fn load_goat(&mut self, read: &dyn Fn(&str) -> Result<Vec<u8>, String>, owner_level: i32) {
        self.goat = Goat::read(read, owner_level, rank(), self.seed)
            .map_err(|e| println!("906 War Goatman melee unavailable ({e})"))
            .ok();
    }
}

impl Goat {
    fn read(
        read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
        owner_level: i32,
        rank: i32,
        seed: u64,
    ) -> Result<Self, String> {
        let excel = |n: &str| read(&format!("data/global/excel/{n}.txt")).map(|v| Tsv::parse(&v));
        let mon = excel("monstats")?;
        let ext = excel("monstats2")?;
        let levels = excel("monlvl")?;
        let skills = excel("skills")?;
        let seq = excel("monseq")?;
        let armor = excel("armor")?;
        let row = entry(&mon, "Id", "wargoatman")?;
        let m = |c: &str| mon.get(row, c);
        let extended = entry(&ext, "Id", m("MonStatsEx"))?;
        let summon = entry(&skills, "*Id", "373")?;
        let s = |c: &str| skills.get(summon, c);
        if m("AI") != "GenericPet"
            || m("noRatio") != "1"
            || m("Align") != "1"
            || s("summon") != m("Id")
            || [
                m("aip3"),
                m("aip3(N)"),
                m("aip3(H)"),
                m("aip4"),
                m("aip4(N)"),
                m("aip7"),
            ] != ["0", "0", "1", "4", "4", "0"]
        {
            return Err("unrecognized Goatman AI".into());
        }
        let par = |r: &[String], n: usize| integer(skills.get(r, &format!("Param{n}")));
        let pair = |r: &[String], first: usize| -> Result<i32, String> {
            Ok(par(r, first)? + (rank - 1) * par(r, first + 1)?)
        };
        let raw = |ability: &str| entry(&skills, "skill", ability);
        let stun = raw("Goatman Stun")?;
        let rage = raw("Goatman Berserk")?;
        let frenzy = raw("Goatman Frenzy")?;
        let cleave = raw("Goatman Cleave")?;
        let compact =
            |r: &[String], col: &str| skills.get(r, col).trim_matches('"').replace(' ', "");
        if [
            s("passivestat2"),
            s("passivestat3"),
            s("passivestat9"),
            s("passivestat12"),
        ] != [
            "tohit",
            "damagepercent",
            "item_normaldamage",
            "item_crushingblow",
        ] || compact(summon, "passivecalc2") != "skill('DemonicMastery'.ln56)+ln78"
            || compact(summon, "passivecalc3") != "(ln56+(skill('DemonicMastery'.ln21))"
            || s("passivecalc9") != "ln34"
            || compact(summon, "passivecalc12") != "(skill('DeathMark'.blvl)*par2)+5"
            || compact(summon, "aurastatcalc1")
                != "min(ln21,25)+(min(skill('DemonicMastery'.ln12),25))"
            || compact(stun, "ToHitCalc") != "10+lvl*5+skill('Concentrate'.blvl)*par7"
            || skills.get(rage, "aurastat2") != "armor_override_percent"
            || skills.get(rage, "aurastatcalc2") != "-100"
            || skills.get(rage, "calc4") != "100"
            || skills.get(rage, "EType") != "mag"
            || compact(rage, "calc2") != "par4-min(((110*lvl)/(lvl+6)*(par4-par3)/100),(par4-par3))"
            || skills.get(frenzy, "aurastate") != "monfrenzy"
            || skills.get(frenzy, "auralencalc") != "ln12"
            || (1..=3).any(|i| skills.get(frenzy, &format!("aurastatcalc{i}")) != "dm34")
            || skills.get(cleave, "aurafilter") != "41347"
            || skills.get(cleave, "calc3") != "dm34"
            || skills.get(cleave, "calc7") != "0"
            || m("Sk4mode") != "seq_wargoatmancleave"
        {
            return Err("unrecognized Goatman skill formulas".into());
        }
        let mut choices = vec![Choice {
            action: Action::Attack,
            name: "Attack",
            rating: integer(m("aip4(H)"))?,
            hit_pct: 0,
            damage_pct: 0,
            resist_index: None,
        }];
        for (i, (action, name, r, st, do_fn, etype)) in [
            (Action::Stun, "Goatman Stun", stun, "32", "2", "stun"),
            (Action::Berserk, "Goatman Berserk", rage, "39", "2", "mag"),
            (Action::Frenzy, "Goatman Frenzy", frenzy, "67", "9", ""),
            (Action::Cleave, "Goatman Cleave", cleave, "68", "164", ""),
        ]
        .into_iter()
        .enumerate()
        {
            let slot = i + 1;
            if m(&format!("Skill{slot}")) != name
                || s(&format!("sumskill{slot}")) != name
                || compact(summon, &format!("sumsk{slot}calc"))
                    != format!("(lvl<{})?0:(lvl)", slot + 1)
                || (slot < 4 && m(&format!("Sk{slot}mode")) != "A1")
                || skills.get(r, "srvstfunc") != st
                || skills.get(r, "srvdofunc") != do_fn
                || skills.get(r, "aitype") != "4"
                || skills.get(r, "SrcDam") != "128"
                || skills.get(r, "EType") != etype
            {
                return Err(format!("unrecognized skill grant or action for {name}"));
            }
            if rank < slot as i32 + 1 {
                continue;
            }
            let bonus = skills.get(r, "aibonus");
            let rating = rank
                + integer(skills.get(r, "reqlevel"))? / 4
                + if bonus.is_empty() { 0 } else { integer(bonus)? };
            let hit_pct = if action == Action::Stun {
                10 + rank * 5
            } else {
                integer(skills.get(r, "ToHit"))? + (rank - 1) * integer(skills.get(r, "LevToHit"))?
            };
            let damage_pct = if skills.get(r, "calc1") == "ln12" {
                pair(r, 1)?
            } else {
                0
            };
            choices.push(Choice {
                action,
                name,
                rating,
                hit_pct,
                damage_pct,
                resist_index: match etype {
                    "" => Some(0),
                    "mag" => Some(1),
                    _ => None,
                },
            });
        }
        let frames: Vec<_> = seq
            .rows
            .iter()
            .filter(|r| seq.get(r, "sequence") == m("Sk4mode"))
            .collect();
        let mut events = Vec::new();
        for (i, r) in frames.iter().enumerate() {
            if seq.get(r, "mode") != "A1" || seq.get(r, "frame").parse::<usize>() != Ok(i) {
                return Err("unrecognized Goatman cleave sequence".into());
            }
            match seq.get(r, "event") {
                "" | "0" => {}
                "1" => events.push(i),
                _ => return Err("unknown Goatman cleave event".into()),
            }
        }
        let [event] = events[..] else {
            return Err("missing or repeated cleave action".into());
        };
        let stun_step = [1, 2, 3].map(|i| integer(skills.get(stun, &format!("ELevLen{i}"))));
        let [x, y, z] = stun_step;
        let [low, high] = [par(rage, 3)?, par(rage, 4)?];
        let speed = pair(summon, 11)?.min(25);
        let flat = pair(summon, 3)?;
        let lvl = entry(&levels, "Level", &owner_level.to_string())?;
        let divisor = integer(skills.get(cleave, "calc6"))?;
        if divisor <= 0 {
            return Err("invalid cleave arc denominator".into());
        }
        Ok(Self {
            choices,
            owner_level,
            rank,
            defense: bear::DefenseRolls::read(&mon, &levels, &armor, seed)?,
            attack_rate: integer(m("A1TH"))? + integer(levels.get(lvl, "TH"))? + pair(summon, 7)?,
            damage: [integer(m("A1MinD"))? + flat, integer(m("A1MaxD"))? + flat],
            damage_percent: pair(summon, 5)?,
            crit: integer(m("Crit"))?,
            hit_class: ext
                .get(extended, "HitClass")
                .parse()
                .map_err(|_| "invalid Goatman HitClass")?,
            close_squared: integer(m("aip5(N)"))? / 2,
            melee_bonus: integer(m("aip5(H)"))?,
            attack_speed: speed,
            stun_frames: units::elem_length(
                rank,
                integer(skills.get(stun, "ELen"))?,
                [x?, y?, z?],
            ),
            frenzy_frames: pair(frenzy, 1)? as u64,
            frenzy_range: [par(frenzy, 3)?, par(frenzy, 4)?],
            berserk_frames: (high - (110 * rank / (rank + 6) * (high - low) / 100).min(high - low))
                as u64,
            cleave_speed: diminishing(par(cleave, 3)?, par(cleave, 4)?, rank),
            cleave_event: (event, frames.len()),
            cleave_width: integer(skills.get(cleave, "calc5"))? as f32 / divisor as f32 * 32.,
            crush_chance: 5,
        })
    }
}

fn distance_squared(a: nav::Cell, b: nav::Cell) -> i64 {
    let dx = i64::from(b[0]) - i64::from(a[0]);
    let dy = i64::from(b[1]) - i64::from(a[1]);
    dx * dx + dy * dy
}

fn resist_rating(resist: i32) -> i32 {
    let n = match resist.unsigned_abs() {
        0..=32 => 0,
        33..=65 => 5,
        66..=99 => 10,
        _ => 20,
    };
    -resist.signum() * n
}

// The installed arc uses a quantized 64-direction heading and inclusive wrapped limits.
fn direction(from: nav::Cell, to: nav::Cell) -> i32 {
    let x = (to[0] - from[0]) as f32;
    let y = (to[1] - from[1]) as f32;
    let a = -x.atan2(y) - 3. * std::f32::consts::FRAC_PI_4;
    ((a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) * (64. / std::f32::consts::TAU))
        .round() as i32
        & 63
}

fn in_arc(heading: i32, direction: i32, width: f32) -> bool {
    if width >= 32. {
        return true;
    }
    let first = ((heading as f32 - width) as i32).rem_euclid(64);
    let last = ((heading as f32 + width) as i32).rem_euclid(64);
    if first <= last {
        (first..=last).contains(&direction)
    } else {
        direction >= first || direction <= last
    }
}

impl Goat {
    pub(super) fn ready(&self, k: &UnitKind) -> bool {
        k.monstats == "wargoatman"
            && k.hit_seconds("attack1").is_some_and(|t| t > 0.)
            && k.clip_seconds
                .iter()
                .any(|(s, t)| s == "attack1" && *t > 0.)
    }

    fn choose(&self, seed: &mut D2Seed, near: bool, resist: [i32; 6]) -> Choice {
        let mut ends = [0; 5];
        let mut total = 0;
        for (end, c) in ends.iter_mut().zip(&self.choices) {
            let mut weight = c.rating + self.melee_bonus + if near { 10 } else { 0 };
            if let Some(i) = c.resist_index {
                weight += resist_rating(resist[i]);
            }
            total += weight.max(1);
            *end = total;
        }
        let roll = seed.roll_limited(total) as i32;
        let index = ends[..self.choices.len()].partition_point(|&limit| limit < roll);
        self.choices[index]
    }

    fn roll(
        &mut self,
        choice: Choice,
        seed: &mut D2Seed,
        t: &Unit,
        reg: &UnitRegistry,
        aura: Aura,
    ) -> Option<Packet> {
        if !self.defense.hit(
            seed,
            t,
            reg,
            self.attack_rate,
            aura.attack_rate_percent + choice.hit_pct,
            self.owner_level,
        )? {
            return None;
        }
        let mut raw = roll_melee_pct256(
            seed,
            self.damage[0],
            self.damage[1],
            self.damage_percent + aura.damage_percent + choice.damage_pct,
        );
        let crit = roll_crit(seed, self.crit);
        if crit {
            raw = raw.saturating_mul(2);
        }
        let index = usize::from(choice.action == Action::Berserk);
        Some(Packet {
            raw,
            crit,
            resist: reg.effective_resist(t)[index],
        })
    }

    pub(super) fn start(
        &mut self,
        state: &mut State,
        seed: &mut D2Seed,
        k: &UnitKind,
        actor: &Unit,
        t: &Unit,
        reg: &UnitRegistry,
        aura: Aura,
    ) -> bool {
        if state.pending() || !self.ready(k) || !actor.live() || !reg.companion_enemy(t) {
            return false;
        }
        let near = distance_squared(nav::cell_of(xz(actor.pos)), nav::cell_of(xz(t.pos)))
            < i64::from(self.close_squared);
        let choice = self.choose(seed, near, reg.effective_resist(t));
        let at = if choice.action == Action::Cleave {
            k.clip_seconds("attack1") * self.cleave_event.0 as f32 / self.cleave_event.1 as f32
        } else {
            k.hit_seconds("attack1").expect("validated action marker")
        };
        // St32/St39 allocate their combat at start. Basic monster A1, Frenzy Do9 and
        // Cleave Do164 resolve at their authored action.
        let packet = if matches!(choice.action, Action::Stun | Action::Berserk) {
            self.roll(choice, seed, t, reg, aura)
        } else {
            None
        };
        if choice.action == Action::Berserk {
            state.berserk_until = reg.frame + self.berserk_frames;
        }
        state.attack_speed = self.attack_speed;
        state.cleave_speed = if choice.action == Action::Cleave {
            self.cleave_speed
        } else {
            0
        };
        state.swing = Some(Swing {
            choice,
            target: t.id,
            death: t.corpse_death,
            at,
            packet,
        });
        true
    }

    fn impact(
        &self,
        s: &mut State,
        seed: &mut D2Seed,
        owner: u64,
        choice: Choice,
        id: u64,
        packet: Packet,
        reg: &mut UnitRegistry,
    ) {
        let frame = reg.frame;
        let Some(t) = reg.unit(id).filter(|t| reg.companion_enemy(t)) else {
            return;
        };
        let phys = reg.effective_resist(t)[0];
        let extended = reg.kind(t.kind);
        let unique = matches!(
            t.class,
            UnitClass::Unique | UnitClass::SuperUnique(_)
        );
        let half = extended.boss || matches!(t.class, UnitClass::SuperUnique(_));
        // Event 16 changes current life before the weapon packet. This separate loss is not
        // part of the weapon damage or Health Link's copy. Ordinary maps have one player.
        if seed.roll_limited(100) < self.crush_chance as u32 {
            let divisor = if half { 8 } else { 4 };
            let loss = t.hp256 / divisor;
            let after = t.hp256 - (loss - units::apply_ratio(loss, phys.clamp(0, 100), 100));
            let t = reg.unit_mut(id).unwrap();
            t.hp256 = after;
            t.hp = after >> 8;
        }
        let class = if choice.action == Action::Stun {
            if !unique || seed.roll_limited(100) >= 90 {
                reg.stun(id, self.stun_frames);
            }
            96
        } else {
            self.hit_class
        };
        reg.with_companion_attacker(owner, |r| {
            if choice.action == Action::Berserk {
                r.companion_magic_strike_packet(
                    id,
                    choice.name,
                    packet.raw,
                    packet.resist,
                    Some(class),
                    packet.crit,
                )
            } else {
                r.companion_strike_packet(
                    id,
                    choice.name,
                    packet.raw,
                    packet.resist,
                    0,
                    Some(class),
                    packet.crit,
                )
            }
        });
        if choice.action == Action::Frenzy {
            if frame >= s.frenzy_until {
                s.frenzy_stacks = 0;
            }
            s.frenzy_stacks = (s.frenzy_stacks + 1).min(self.rank);
            s.frenzy_until = frame + self.frenzy_frames;
            s.frenzy_bonus =
                diminishing(self.frenzy_range[0], self.frenzy_range[1], s.frenzy_stacks);
        }
    }

    pub(super) fn advance(
        &mut self,
        state: &mut State,
        seed: &mut D2Seed,
        owner: u64,
        actor: &Unit,
        k: &UnitKind,
        dt: f32,
        town: bool,
        grid: &impl PathGrid,
        reg: &mut UnitRegistry,
        aura: Aura,
    ) {
        let Some(s) = state.swing.as_ref() else {
            return;
        };
        if actor.mode != Mode::Attack1 || !actor.live() || town {
            state.swing = None;
            return;
        }
        if actor.clip_t + dt * state.clip_rate(actor.mode, reg.frame) < s.at {
            return;
        }
        let s = state.swing.take().unwrap();
        let Some(t) = reg
            .unit(s.target)
            .filter(|t| t.corpse_death == s.death && reg.companion_enemy(t))
        else {
            return;
        };
        let own = xz(actor.pos);
        let target = xz(t.pos);
        if s.choice.action == Action::Cleave {
            let center = nav::cell_of(own);
            let heading = direction(center, nav::cell_of(target));
            let reach = i64::from(k.melee_rng) + 4;
            let ids: Vec<_> = reg
                .units()
                .iter()
                .filter(|t| {
                    let cell = nav::cell_of(xz(t.pos));
                    reg.companion_enemy(t)
                        && distance_squared(cell, center) <= reach * reach
                        && in_arc(heading, direction(center, cell), self.cleave_width)
                })
                .map(|t| t.id)
                .collect();
            for id in ids {
                let Some(t) = reg.unit(id).filter(|t| reg.companion_enemy(t)) else {
                    continue;
                };
                if let Some(packet) = self.roll(s.choice, seed, t, reg, aura) {
                    self.impact(state, seed, owner, s.choice, id, packet, reg);
                }
            }
        } else if in_melee_range_on(grid, k, own, target, t.size[0]) {
            let packet = match s.choice.action {
                Action::Stun | Action::Berserk => s.packet,
                _ => self.roll(s.choice, seed, t, reg, aura),
            };
            if let Some(packet) = packet {
                self.impact(state, seed, owner, s.choice, s.target, packet, reg);
            }
        }
    }
}
