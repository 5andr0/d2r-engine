//! DruidBear's ordinary melee and BearSmite sequence against its selected hostile.
use super::*;
use crate::map_player_hit::{
    chance_to_hit, roll_crit, roll_melee_pct256, roll_to_hit,
};
use crate::map_units::{UnitHitResult, Unit};

struct Defense {
    level: i32,
    armor: i32,
    block: i32,
    shield_override: i32,
}

pub(crate) struct DefenseRolls {
    defenses: BTreeMap<String, Defense>,
    shields: BTreeSet<String>,
    map_seed: u64,
    block_seeds: BTreeMap<u64, D2Seed>,
}

impl DefenseRolls {
    pub(crate) fn monster_level(&self, u: &Unit) -> Option<i32> {
        Some(self.defenses.get(&u.monstats)?.level + u.level_add)
    }
    pub(crate) fn read(
        mon: &Tsv,
        levels: &Tsv,
        armor: &Tsv,
        map_seed: u64,
    ) -> Result<Self, String> {
        let mut defenses = BTreeMap::new();
        for r in &mon.rows {
            let f = |c: &str| mon.get(r, c);
            let Ok(level) = f("Level").parse::<i32>() else {
                continue;
            };
            let Ok(base) = f("AC").parse::<i32>() else {
                continue;
            };
            if level <= 0 {
                continue;
            }
            let armor = if f("noRatio") == "1" {
                base
            } else {
                let Some(l) = levels.rows.get(level as usize) else {
                    continue;
                };
                units::apply_ratio(base, number(levels.get(l, "AC"))?, 100)
            };
            defenses.insert(
                f("Id").into(),
                Defense {
                    level,
                    armor,
                    block: f("ToBlock").parse::<i32>().unwrap_or(0).clamp(0, 75),
                    shield_override: f("ShieldBlockOverride").parse().unwrap_or(0),
                },
            );
        }
        Ok(Self {
            defenses,
            shields: armor
                .rows
                .iter()
                .filter(|r| matches!(armor.get(r, "type"), "shie" | "ashd" | "head"))
                .map(|r| armor.get(r, "code").into())
                .collect(),
            map_seed,
            block_seeds: BTreeMap::new(),
        })
    }

    pub(crate) fn hit(
        &mut self,
        seed: &mut D2Seed,
        t: &Unit,
        reg: &UnitRegistry,
        attack_rate: i32,
        to_hit_pct: i32,
        attacker_level: i32,
    ) -> Option<bool> {
        let d = self.defenses.get(&t.monstats)?;
        let chance = chance_to_hit(
            attack_rate,
            to_hit_pct,
            reg.battle_cry_defense(t.id, d.armor),
            attacker_level,
            d.level + t.level_add,
        );
        let mut hit = roll_to_hit(seed, chance);
        if hit && d.block > 0 {
            let shield = t
                .component_code(reg.kind(t.kind), 7)
                .is_some_and(|c| self.shields.contains(c));
            if d.shield_override == 1 || (d.shield_override == 0 && shield) {
                let guard = self
                    .block_seeds
                    .entry(t.id)
                    .or_insert_with(|| D2Seed::for_unit(self.map_seed, t.id));
                hit = guard.roll_limited(100) >= d.block as u32;
            }
        }
        Some(hit)
    }
}

pub(super) struct Bear {
    owner_level: i32,
    damage: [i32; 2],
    attack_rate: i32,
    damage_percent: i32,
    smite_percent: i32,
    smite_flat256: i32,
    crit: i32,
    chance: i32,
    stall: f32,
    action: (usize, usize),
    hit_class: u8,
    defense: DefenseRolls,
    // CL1.skill-247: SrvDo119 spawn life, intrinsic resistances and cast-start sight.
    spawn: super::spirit_wolf::SummonStats,
}

pub(super) struct Strike {
    target: u64,
    death: u64,
    mode: Mode,
    at: f32,
    startup_packet: Option<Packet>,
}

struct Packet {
    weapon256: i32,
    phys_resist: i32,
    flat256: i32,
    crit: bool,
}

impl Roster {
    pub fn load_bear(&mut self, read: &dyn Fn(&str) -> Result<Vec<u8>, String>, owner_level: i32) {
        self.bear = Bear::read(read, owner_level, rank(), self.seed)
            .map_err(|e| println!("906 DruidBear melee unavailable ({e})"))
            .ok();
    }
}

fn number(s: &str) -> Result<i32, String> {
    s.parse()
        .map_err(|_| format!("expected DruidBear integer, found {s:?}"))
}

fn row<'a>(t: &'a Tsv, key: &str, value: &str) -> Result<&'a [String], String> {
    t.rows
        .iter()
        .find(|r| t.get(r, key) == value)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("DruidBear table row {key}={value} missing"))
}

impl Bear {
    fn read(
        read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
        owner_level: i32,
        rank: i32,
        map_seed: u64,
    ) -> Result<Self, String> {
        let excel = |n: &str| read(&format!("data/global/excel/{n}.txt")).map(|v| Tsv::parse(&v));
        let mon = excel("monstats")?;
        let ex = excel("monstats2")?;
        let skills = excel("skills")?;
        let levels = excel("monlvl")?;
        let diff = excel("difficultylevels")?;
        let seq = excel("monseq")?;
        let armor = excel("armor")?;
        let m = row(&mon, "Id", "druidbear")?;
        let get = |k: &str| mon.get(m, k);
        let summon = row(&skills, "skill", get("SkillDamage"))?;
        let s = |k: &str| skills.get(summon, k);
        let attack = row(&skills, "skill", get("Skill1"))?;
        let a = |k: &str| skills.get(attack, k);
        if get("AI") != "DruidBear"
            || get("noRatio") != "1"
            || s("*Id") != "247"
            || s("calc2") != "ulvl"
            || s("passivestat3") != "damagepercent"
            || s("passivecalc3") != "ln12"
            || s("HitShift") != "8"
            || !s("ToHitCalc").is_empty()
            || a("*Id") != "326"
            || a("srvstfunc") != "32"
            || a("srvdofunc") != "2"
            || a("ResultFlags") != "8"
            || a("SrcDam") != "128"
            || a("calc1") != "ln34"
            || a("calc2").trim_matches('"') != "max(250,ln12)"
            || a("calc3") != "0"
            || a("calc4") != "0"
            || !a("EType").is_empty()
            || !a("ToHitCalc").is_empty()
        {
            return Err("unrecognized Grizzly or BearSmite rules".into());
        }
        let frames: Vec<_> = seq
            .rows
            .iter()
            .filter(|r| seq.get(r, "sequence") == get("Sk1mode"))
            .collect();
        let mut event = None;
        for (i, r) in frames.iter().enumerate() {
            if seq.get(r, "mode") != "A2" || seq.get(r, "frame").parse::<usize>() != Ok(i) {
                return Err("BearSmite sequence progression changed".into());
            }
            match seq.get(r, "event") {
                "" | "0" => {}
                "1" if event.is_none() => event = Some(i),
                _ => return Err("unhandled BearSmite action".into()),
            }
        }
        let action = (event.ok_or("BearSmite has no melee action")?, frames.len());
        let normal = row(&diff, "Name", "Normal")?;
        let granted = number(get("Sk1lvl"))? + number(diff.get(normal, "MonsterSkillBonus"))?;
        let linear = |x: i32, y: i32, l: i32| x + (l - 1) * y;
        let raw = |base: &str, incr: &str| -> Result<i32, String> {
            let inc = std::array::from_fn(|i| s(&format!("{incr}{}", i + 1)).parse().unwrap_or(0));
            Ok(number(s(base))? + units::level_bonus(rank, inc))
        };
        let hero = row(&levels, "Level", &owner_level.to_string())?;
        // Both paths update attack stats in the normal A1 branch: UseSequenceSkill selects
        // MONMODE_SEQUENCE, although the authored sequence displays the A2 clip.
        let attack_rate = number(levels.get(hero, "TH"))?
            + number(get("A1TH"))?
            + linear(number(s("ToHit"))?, number(s("LevToHit"))?, rank);
        let add = |k: &str| get(k).parse::<i32>().unwrap_or(0);
        let damage = [
            raw("MinDam", "MinLevDam")? + add("A1MinD"),
            raw("MaxDam", "MaxLevDam")? + add("A1MaxD"),
        ];
        let defense = DefenseRolls::read(&mon, &levels, &armor, map_seed)?;
        let ext = if get("MonStatsEx").is_empty() {
            get("Id")
        } else {
            get("MonStatsEx")
        };
        let xc = row(&ex, "Id", ext)?;
        let spawn = super::spirit_wolf::SummonStats::read(&skills, summon, rank)
            .ok_or("unrecognized Grizzly spawn life, resistance or sight rules")?;
        Ok(Self {
            owner_level,
            damage,
            attack_rate,
            damage_percent: linear(number(s("Param1"))?, number(s("Param2"))?, rank),
            smite_percent: linear(number(a("Param3"))?, number(a("Param4"))?, granted),
            smite_flat256: 250.max(linear(number(a("Param1"))?, number(a("Param2"))?, granted))
                << 8,
            crit: number(get("Crit"))?,
            chance: number(get("aip3"))?,
            stall: number(get("aip1"))? as f32 / 25.,
            action,
            hit_class: ex.get(xc, "HitClass").parse().unwrap_or(0),
            defense,
            spawn,
        })
    }

    /// CL1.skill-247: the Summon Grizzly SrvDo119 spawn stats (calc1 life, four aurastat
    /// resistances and LineOfSight 4), shared with Summon Spirit Wolf.
    pub(super) fn spawn_stats(&self) -> &super::spirit_wolf::SummonStats {
        &self.spawn
    }

    pub(super) fn ready(&self, k: &UnitKind) -> bool {
        k.hit_seconds("attack1").is_some_and(|t| t > 0.)
            && ["attack1", "attack2"]
                .into_iter()
                .all(|c| k.clip_seconds.iter().any(|(n, t)| n == c && *t > 0.))
    }

    pub(super) fn start(
        &mut self,
        seed: &mut D2Seed,
        k: &UnitKind,
        actor: &Unit,
        t: &Unit,
        reg: &UnitRegistry,
        aura: Aura,
    ) -> Option<(Mode, f32, Strike)> {
        if !self.ready(k) || !actor.live() || !reg.companion_enemy(t) {
            return None;
        }
        let smite = seed.roll_limited(100) < self.chance as u32;
        let (mode, at, wait) = if smite {
            (
                Mode::Attack2,
                k.clip_seconds("attack2") * self.action.0 as f32 / self.action.1 as f32,
                0.,
            )
        } else {
            (Mode::Attack1, k.hit_seconds("attack1")?, self.stall)
        };
        let startup_packet = if smite {
            self.roll(seed, t, reg, aura, true)
        } else {
            None
        };
        Some((
            mode,
            wait,
            Strike {
                target: t.id,
                death: t.corpse_death,
                mode,
                at,
                startup_packet,
            },
        ))
    }
    fn roll(
        &mut self,
        seed: &mut D2Seed,
        t: &Unit,
        reg: &UnitRegistry,
        aura: Aura,
        smite: bool,
    ) -> Option<Packet> {
        if !self.defense.hit(
            seed,
            t,
            reg,
            self.attack_rate,
            aura.attack_rate_percent,
            self.owner_level,
        )? {
            return None;
        }
        let pct =
            self.damage_percent + aura.damage_percent + if smite { self.smite_percent } else { 0 };
        let mut weapon256 = roll_melee_pct256(seed, self.damage[0], self.damage[1], pct);
        let crit = roll_crit(seed, self.crit);
        if crit {
            weapon256 = weapon256.saturating_mul(2);
        }
        Some(Packet {
            weapon256,
            phys_resist: reg.effective_resist(t)[0],
            flat256: if smite { self.smite_flat256 } else { 0 },
            crit,
        })
    }

    pub(super) fn advance(
        &mut self,
        pending: &mut Option<Strike>,
        seed: &mut D2Seed,
        friendly: u64,
        actor: &Unit,
        k: &UnitKind,
        dt: f32,
        town: bool,
        grid: &impl PathGrid,
        reg: &mut UnitRegistry,
        aura: Aura,
    ) {
        let Some(p) = pending.as_ref() else { return };
        if actor.mode != p.mode || !actor.live() || town {
            *pending = None;
            return;
        }
        if actor.clip_t + dt < p.at {
            return;
        }
        let p = pending.take().expect("checked pending strike");
        let Some(t) = reg.unit(p.target).filter(|t| {
            t.corpse_death == p.death
                && reg.companion_enemy(t)
                && in_melee_range_on(grid, k, xz(actor.pos), xz(t.pos), t.size[0])
        }) else {
            return;
        };
        let smite = p.mode == Mode::Attack2;
        // The ordinary monster update resolves basic A1 after the action marker. St32 has
        // already allocated the original skill combat, including its start-time resistance.
        let Some(packet) = (if smite {
            p.startup_packet
        } else {
            self.roll(seed, t, reg, aura, false)
        }) else {
            return;
        };
        let result = reg.with_companion_attacker(friendly, |reg| {
            reg.companion_strike_packet(
                p.target,
                if smite { "BearSmite" } else { "Summon Grizzly" },
                packet.weapon256,
                packet.phys_resist,
                packet.flat256,
                Some(self.hit_class),
                packet.crit,
            )
        });
        if smite && matches!(result,UnitHitResult::Hit{hp_left} if hp_left>0) {
            crate::map_knockback::request_knockback(p.target, actor.pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CL1.skill-247 expectation from the installed rows and the classic SrvDo119 rule (D2R parity is a HYPOTHESIS):
    /// druidbear rolls 750 life (minHP = maxHP, noRatio), then `calc1` adds 10% per rank and the four
    /// resistances are min(5 x rank, 85). The Dire Wolf term of `calc1` is 0 (HOST LIMIT).
    #[test]
    #[ignore = "requires installed skill and monster tables"]
    fn installed_grizzly_spawn_life_resistances_and_sight() {
        let files = d2r_assets::gamefiles::require();
        let read = |p: &str| files.read(p).map_err(|e| e.to_string());
        for (rank, life, resist, max) in [(1, 10, 5, 825), (4, 40, 20, 1050), (17, 170, 85, 2025), (20, 200, 85, 2250)] {
            let book = Bear::read(&read, 1, rank, 7).unwrap();
            let stats = super::super::spirit_wolf::SummonStats { life_percent: life, resist_percent: resist, sight: true };
            assert_eq!(*book.spawn_stats(), stats, "rank {rank}");
            let mut reg = UnitRegistry::new();
            let kind = reg.add_kind(UnitKind::blank("druidbear", ""));
            let id = reg.spawn(kind, [0.; 3], 0.);
            let unit = reg.unit_mut(id).unwrap();
            unit.resist_add = [0; 6];
            let grizzly = super::super::spirit_wolf::apply_spawn(&Attack::Physical([1, 1]), Some(book.spawn_stats()), unit, 750 << 8);
            assert_eq!((grizzly, unit.resist_add), (max << 8, [0, 0, resist, resist, resist, resist]), "rank {rank}");
            println!("Summon Grizzly rank {rank}: {max} HP, {resist}% elemental/poison resistance, LineOfSight 4");
        }
    }

    #[test]
    #[ignore = "requires original Grizzly HD clips and installed tables"]
    fn installed_bear_smite_sequence_and_packet() {
        let files = d2r_assets::gamefiles::require();
        let read = |p: &str| files.read(p).map_err(|e| e.to_string());
        let mut book = Bear::read(&read, 1, 1, 7).unwrap();
        assert_eq!(
            (
                book.damage,
                book.attack_rate,
                book.action,
                book.smite_percent,
                book.smite_flat256
            ),
            ([30, 60], 608, (8, 17), 15, 250 << 8)
        );
        let text = |p: &str| {
            String::from_utf8(read(&format!("data/global/excel/{p}.txt")).unwrap()).unwrap()
        };
        let mon = text("monstats");
        let ex = text("monstats2");
        let mut kind = crate::map_monsters::kind_from_tables(
            UnitKind::blank("druidbear", "druidbear"),
            &mon,
            &ex,
        )
        .0;
        let records =
            units::animdata_records(&read("data/global/animdata.d2").unwrap()).unwrap();
        kind.hit_frames = units::hit_frames_from_animdata(&kind, &records).0;
        let path = crate::map_cows::entity_path(&kind.hd_dir);
        let (set, names) = load_actor(&read, &mut kind, &read(&path).unwrap(), &path).unwrap();
        kind.clip_seconds = names
            .into_iter()
            .map(|c| {
                let d = set.duration(&c).unwrap();
                (c, d)
            })
            .collect();
        let k = kind;
        assert!(book.ready(&k), "Grizzly clips {:?}", k.clip_seconds);
        let mut pet_reg = UnitRegistry::new();
        let idx = pet_reg.add_kind(k.clone());
        let pet = pet_reg.spawn(idx, [20., 0., 20.], 0.);
        let actor = pet_reg.unit(pet).unwrap();
        let hostile = crate::map_monsters::kind_from_tables(
            UnitKind::blank("fallen1", "fallen1"),
            &mon,
            &ex,
        )
        .0;
        let mut reg = UnitRegistry::new();
        let idx = reg.add_kind(hostile);
        let target = reg.spawn(idx, [22., 0., 20.], 0.);
        let mut events = 0;
        struct Open;
        impl PathGrid for Open {
            fn mask(&self, _: nav::Cell) -> u16 {
                0
            }
        }
        let mut seed = D2Seed::for_unit(7, pet);
        let mut observed = [false; 4];
        let mut a1_immune = false;
        let mut interrupted = false;
        for n in 0..1500 {
            let t = reg.unit_mut(target).unwrap();
            t.mode = Mode::Neutral;
            t.hp_max = 10000;
            t.hp = 10000;
            t.hp256 = t.hp << 8;
            t.resist_add[0] = 50;
            let (mode, delay, strike) = book
                .start(
                    &mut seed,
                    &k,
                    actor,
                    reg.unit(target).unwrap(),
                    &reg,
                    Aura::default(),
                )
                .unwrap();
            let mut anim = actor.clone();
            anim.mode = mode;
            let at = strike.at;
            let smite = mode == Mode::Attack2;
            assert_eq!(delay, if smite { 0. } else { 15. / 25. });
            if smite {
                assert!((at - k.clip_seconds("attack2") * 8. / 17.).abs() < 1e-6);
            }
            let before = reg.unit(target).unwrap().hp256;
            let expected_smite_damage = strike
                .startup_packet
                .as_ref()
                .map(|p| {
                    assert_eq!(p.phys_resist, 50);
                    units::apply_resist(p.weapon256, p.phys_resist) + p.flat256
                })
                .unwrap_or(0);
            assert!(smite || strike.startup_packet.is_none());
            let mut pending = Some(strike);
            book.advance(
                &mut pending,
                &mut seed,
                pet | FRIENDLY_BIT,
                &anim,
                &k,
                at * 0.5,
                false,
                &Open,
                &mut reg,
                Aura::default(),
            );
            assert!(pending.is_some());
            assert_eq!(reg.unit(target).unwrap().hp256, before);
            let seed_at_windup = seed;
            if !smite && !interrupted {
                anim.mode = Mode::GetHit;
                book.advance(
                    &mut pending,
                    &mut seed,
                    pet | FRIENDLY_BIT,
                    &anim,
                    &k,
                    at,
                    false,
                    &Open,
                    &mut reg,
                    Aura::default(),
                );
                assert!(!interrupted && pending.is_none());
                assert_eq!(seed_at_windup, seed);
                assert_eq!(reg.unit(target).unwrap().hp256, before);
                interrupted = true;
                continue;
            }
            let immune = !smite && n % 2 == 0;
            reg.unit_mut(target).unwrap().resist_add[0] = if smite || immune { 100 } else { 0 };
            anim.clip_t = at;
            book.advance(
                &mut pending,
                &mut seed,
                pet | FRIENDLY_BIT,
                &anim,
                &k,
                0.,
                false,
                &Open,
                &mut reg,
                Aura::default(),
            );
            book.advance(
                &mut pending,
                &mut seed,
                pet | FRIENDLY_BIT,
                &anim,
                &k,
                0.,
                false,
                &Open,
                &mut reg,
                Aura::default(),
            );
            let damage = before - reg.unit(target).unwrap().hp256;
            let hit = damage > 0;
            let knocks = crate::map_knockback::take_knockbacks(&mut events);
            assert_eq!(knocks.len(), usize::from(hit && smite));
            if smite {
                assert_eq!(seed_at_windup, seed);
                assert_eq!(damage, expected_smite_damage);
            } else {
                assert_ne!(seed_at_windup, seed, "A1 rolls at its action");
                if immune {
                    assert_eq!(damage, 0);
                    a1_immune = true;
                    continue;
                }
                if hit {
                    assert!(
                        damage >= (30 * 256) * 125 / 100 && damage < (60 * 256) * 125 / 100 * 2
                    );
                }
            }
            observed[usize::from(smite) * 2 + usize::from(hit)] = true;
            if observed == [true; 4] && a1_immune && interrupted {
                break;
            }
        }
        assert!(interrupted && a1_immune);
        assert_eq!(observed, [true; 4], "both authored modes can hit and miss");
        reg.unit_mut(target).unwrap().resist_add[0] = 0;
        let mut actor = actor.clone();
        loop {
            let (mode, _, strike) = book
                .start(
                    &mut seed,
                    &k,
                    &actor,
                    reg.unit(target).unwrap(),
                    &reg,
                    Aura::default(),
                )
                .unwrap();
            if mode != Mode::Attack2 || strike.startup_packet.is_none() {
                continue;
            }
            actor.mode = mode;
            actor.clip_t = strike.at;
            let t = reg.unit_mut(target).unwrap();
            t.hp = 1;
            t.hp256 = 256;
            book.advance(
                &mut Some(strike),
                &mut seed,
                pet | FRIENDLY_BIT,
                &actor,
                &k,
                0.,
                false,
                &Open,
                &mut reg,
                Aura::default(),
            );
            assert!(!reg.unit(target).unwrap().live());
            assert!(crate::map_knockback::take_knockbacks(&mut events).is_empty());
            break;
        }
    }
}
