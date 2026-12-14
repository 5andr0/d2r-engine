//! Ordinary hostile melee against a nearer, attackable summoned monster.
use super::*;
use crate::map_monster_missile::{Tables, owner_stats};
use crate::map_monsters::units_test_collision;
use crate::map_player_hit::{
    chance_to_hit, roll_crit, roll_melee_pct256, roll_to_hit,
};
use crate::map_units::{UnitHitResult, Unit, UnitClass, UnitId};

#[derive(Clone, Copy, Debug)]
pub struct FireDefense {
    pub(super) fire_resist: i32,
    pub(super) absorb_pct: i32,
}

impl FireDefense {
    pub(super) fn read(skills: &Tsv, row: &[String], rank: i32) -> Option<Self> {
        let get = |key| skills.get(row, key).trim_matches('"');
        if rank <= 0 || get("srvdofunc") != "56" || get("aurastat1") != "fireresist"
            || get("aurastatcalc1").replace(' ', "") != "100-dm12"
            || get("aurastat2") != "item_absorbfire_percent" || get("aurastatcalc2") != "dm12" {
            return None;
        }
        let absorb_pct = goat::diminishing(get("Param1").parse().ok()?, get("Param2").parse().ok()?, rank);
        Some(Self { fire_resist: 100 - absorb_pct, absorb_pct })
    }
}

#[derive(Clone, Copy)]
struct Defense {
    armor: i32,
    threat: i32,
}

pub struct Incoming {
    hostile_defense: Option<bear::DefenseRolls>,
    blows: Tables,
    physical_attackers: std::sync::Arc<BTreeSet<String>>,
    defense: BTreeMap<String, Defense>,
    armor_bonus: BTreeMap<u32, (i32, i32)>,
    crit: BTreeMap<String, i32>,
    hit_classes: BTreeMap<String, u8>,
    hero_level: i32,
}

impl Incoming {
    pub fn read(
        read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
        hero_level: i32,
        seed: u64,
    ) -> Result<Self, String> {
        let excel = |n: &str| read(&format!("data/global/excel/{n}.txt"));
        let raw = excel("monstats")?;
        let mon = Tsv::parse(&raw);
        let ex = Tsv::parse(&excel("monstats2")?);
        let level_rows = excel("monlvl")?;
        let levels = Tsv::parse(&level_rows);
        let ac: BTreeMap<i32, i32> = levels
            .rows
            .iter()
            .filter_map(|r| {
                Some((
                    levels.get(r, "Level").parse().ok()?,
                    levels.get(r, "AC").parse().ok()?,
                ))
            })
            .collect();
        let extended: BTreeMap<_, _> = ex
            .rows
            .iter()
            .map(|r| (ex.get(r, "Id").to_ascii_lowercase(), r))
            .collect();
        let mut defense = BTreeMap::new();
        let mut crit = BTreeMap::new();
        let mut hit_classes = BTreeMap::new();
        let mut physical_attackers = BTreeSet::new();
        for row in &mon.rows {
            let get = |c| mon.get(row, c);
            let id = get("Id").to_ascii_lowercase();
            // Only families whose ordinary melee modes already run in the hostile AI.
            // SkeletonRaise is its non-attacking rise mode and is handled before target selection.
            if matches!(
                get("AI"),
                "Fallen"
                    | "Zombie"
                    | "Skeleton"
                    | "Brute"
                    | "Goatman"
                    | "BloodHawk"
                    | "CorruptRogue"
                    | "CorruptLancer"
            ) && !matches!(get("Align"), "1" | "2")
                && (1..=8).all(|n| matches!(mon.get(row, &format!("Skill{n}")), "" | "SkeletonRaise"))
                && (1..=3).all(|n| mon.get(row, &format!("El{n}Pct")).parse::<i32>().unwrap_or(0) <= 0
                    || (n == 1 && get("El1Type") == "fire" && get("noRatio") != "1"
                        && matches!(get("El1Mode"), "A1" | "A2")))
                && get("MissA1").is_empty()
                && get("MissA2").is_empty()
            {
                physical_attackers.insert(id.clone());
            }
            if let Ok(chance) = get("Crit").parse() {
                crit.insert(id.clone(), chance);
            }
            let ext = get("MonStatsEx");
            let key = if ext.is_empty() {
                id.clone()
            } else {
                ext.to_ascii_lowercase()
            };
            let Some(x) = extended.get(&key) else {
                continue;
            };
            if ex.has("HitClass") {
                let text = ex.get(x, "HitClass");
                if let Some(class) = text.parse().ok().or_else(|| text.is_empty().then_some(0)) {
                    hit_classes.insert(id.clone(), class);
                }
            }
            let Ok(threat) = get("threat").parse() else {
                continue;
            };
            if get("killable") != "1"
                || ex.get(x, "isAtt") != "1"
                || ex.get(x, "isSel") != "1"
                || threat <= 1
            {
                continue;
            }
            let base = get("AC").parse().unwrap_or(0);
            let armor = if get("noRatio") == "1" {
                base
            } else {
                let Some(scale) = ac.get(&hero_level) else {
                    continue;
                };
                base * scale / 100
            };
            defense.insert(id, Defense { armor, threat });
        }
        let skills = Tsv::parse(&excel("skills")?);
        let lvl = rank();
        let mut armor_bonus = BTreeMap::new();
        for row in &skills.rows {
            let get = |k: &str| skills.get(row, k);
            let Ok(id) = get("*Id").parse() else { continue };
            let p = |n| get(&format!("Param{n}")).parse::<i32>().unwrap_or(0);
            let mut bonuses = (0, 0);
            let mut resolved = true;
            for (stat, calc) in [("aurastat", "aurastatcalc"), ("passivestat", "passivecalc")] {
                for slot in 1..=12 {
                    let dest = match get(&format!("{stat}{slot}")) {
                        "armorclass" => &mut bonuses.0,
                        "item_armor_percent" => &mut bonuses.1,
                        _ => continue,
                    };
                    let formula = get(&format!("{calc}{slot}"))
                        .trim_matches('"')
                        .replace(' ', "");
                    *dest += match formula.as_str() {
                        "(lvl+skill('SkeletonMastery'.lvl))*par5" => lvl * p(5),
                        "par3*(lvl-1)" => p(3) * (lvl - 1),
                        "lvl*par8" => 0, // Iron Golem's installed skill bonus accompanies its transferred item.
                        "skill('IronGolem'.blvl)*skill('IronGolem'.par8)" => 0,
                        "ln91" => p(9) + (lvl - 1) * p(10),
                        "ln78" => p(7) + (lvl - 1) * p(8),
                        "(par4*lvl)+ln56" => p(4) * lvl + p(5) + (lvl - 1) * p(6),
                        "(par6*lvl)+skill('SummonSpiritWolf'.lvl)*skill('SummonSpiritWolf'.par6)" => {
                            p(6) * lvl
                        }
                        "skill('SummonSpiritWolf'.lvl)*skill('SummonSpiritWolf'.par6)" => 0,
                        _ => {
                            resolved = false;
                            0
                        }
                    };
                }
            }
            if resolved {
                armor_bonus.insert(id, bonuses);
            }
        }
        let blows = Tables::parse(
            &excel("missiles")?,
            &raw,
            &level_rows,
            &excel("difficultylevels")?,
            &[],
        )?;
        Ok(Self {
            hostile_defense: excel("armor").ok().and_then(|armor|
                bear::DefenseRolls::read(&mon, &levels, &Tsv::parse(&armor), seed).ok()),
            blows,
            physical_attackers: std::sync::Arc::new(physical_attackers),
            defense,
            armor_bonus,
            crit,
            hit_classes,
            hero_level: hero_level.max(1),
        })
    }

    fn candidate(&self, actor: &Unit, pet: &Pet, frame: u64) -> Option<Candidate> {
        if !actor.targetable() {
            return None;
        }
        let base = self.defense.get(&actor.monstats.to_ascii_lowercase())?;
        let (mut bonus, percent) = *self.armor_bonus.get(&pet.spec.skill)?;
        if let Some(stats) = pet.skeleton { bonus = stats.armor_bonus; }
        let gear = pet
            .equipment
            .as_ref()
            .and_then(|i| i.stats.get("armorclass"))
            .copied()
            .unwrap_or(0);
        let iron = match &pet.spec.attack {
            Attack::Iron { bonus_armor, .. } => *bonus_armor,
            _ => 0,
        };
        Some(Candidate {
            id: pet.id | FRIENDLY_BIT,
            pos: actor.pos,
            size: actor.size[0],
            threat: base.threat,
            armor: pet.goat.armor((base.armor + bonus + gear + iron) * (100 + percent) / 100, frame),
            level: pet.skeleton.map_or(self.hero_level, |s| s.level),
            barrier: false,
        })
    }

    pub(super) fn skeleton_connects(&mut self, stats: skeleton_mastery::Stats, seed: &mut D2Seed,
        target: &Unit, reg: &UnitRegistry, percent: i32) -> bool {
        stats.attack_rating.and_then(|ar| self.hostile_defense.as_mut()?.hit(seed, target, reg, ar, percent, stats.level)) == Some(true)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Candidate {
    pub id: u64,
    pub pos: [f32; 3],
    pub size: u32,
    threat: i32,
    armor: i32,
    level: i32,
    barrier: bool,
}

pub(crate) fn supported(
    attacker: &Unit,
    kind: &UnitKind,
    sources: &BTreeSet<String>,
) -> bool {
    attacker.class == UnitClass::Normal
        && sources.contains(&attacker.monstats)
        && attacker.umods.is_empty()
        && attacker.elem_add.is_empty()
        && kind.missiles.iter().all(String::is_empty)
}

fn threat_distance(from: [i32; 2], to: [i32; 2], size: u32) -> i32 {
    let x = ((to[0] - from[0]).abs() - size as i32).abs();
    let z = ((to[1] - from[1]).abs() - size as i32).abs();
    x.max(z) + x.min(z) / 2
}

pub(crate) fn nearest(
    grid: &(impl PathGrid + ?Sized),
    attacker: &Unit,
    hero: [f32; 3],
    hero_size: u32,
    candidates: &[Candidate],
) -> Option<Candidate> {
    let from = nav::cell_of(xz(attacker.pos));
    let mut nearest = threat_distance(from, nav::cell_of(xz(hero)), hero_size);
    let mut best = None;
    for &c in candidates {
        let to = nav::cell_of(xz(c.pos));
        let d = threat_distance(from, to, c.size);
        if (c.threat > 1 || c.barrier)
            && d <= 48
            && d < nearest
            && !units_test_collision(
                grid,
                to,
                c.size,
                from,
                attacker.size[0],
                nav::mask::MISSILE_BARRIER,
            )
        {
            nearest = d;
            best = Some(c);
        }
    }
    best
}

impl Roster {
    pub(crate) fn physical_attackers(&self) -> Option<std::sync::Arc<BTreeSet<String>>> {
        self.incoming
            .as_ref()
            .map(|data| data.physical_attackers.clone())
    }
    pub(crate) fn incoming_candidates(&self) -> Vec<Candidate> {
        let Some(incoming) = self.incoming.as_ref() else {
            return vec![];
        };
        self.pets
            .iter()
            .filter_map(|p| incoming.candidate(self.actors.unit(p.id)?, p, self.actors.frame))
            .chain(self.barrier_ids().filter_map(|id| self.barrier_candidate(id)))
            .collect()
    }

    fn barrier_candidate(&self, id: UnitId) -> Option<Candidate> {
        let unit = self.actors.unit(id).filter(|unit| unit.targetable())?;
        let (armor, level) = self.barrier_defense()?;
        Some(Candidate { id: id | FRIENDLY_BIT, pos: unit.pos, size: unit.size[0], threat: 1, armor, level, barrier: true })
    }

    pub(crate) fn hostile_against_hostile(&mut self, reg: &mut UnitRegistry, actor: &Unit,
        handle: crate::corpse::LivingHandle, grid: &(impl PathGrid + ?Sized), seed: &mut D2Seed) -> Option<UnitHitResult> {
        let data = self.incoming.as_mut()?;
        let target = crate::corpse::resolve_actor(reg, handle)?;
        let k = reg.kind(actor.kind);
        if !actor.live() || !actor.umods.is_empty() || !actor.elem_add.is_empty()
            || !in_melee_range_on(grid, k, xz(actor.pos), xz(target.pos), target.size[0]) { return None; }
        let slot = match actor.mode { Mode::Attack1 => 0, Mode::Attack2 => 1, _ => return None };
        let m = data.blows.monsters.get(&actor.monstats)?;
        let (lo, hi, ar) = owner_stats(&data.blows, m, slot);
        let (elems,_) = crate::map_monster_missile::owner_elem(&data.blows,m,if slot == 0 {"A1"} else {"A2"},seed);
        if !data.hostile_defense.as_mut()?.hit(seed, target, reg, ar, actor.tohit_pct_add, m.level + actor.level_add)? { return None; }
        let mut channels=[0i32;6];
        channels[0]=roll_melee_pct256(seed,lo,hi,reg.monster_curse_damage_pct(actor.id)+actor.damage_pct_add+actor.converted_might(reg.frame));
        let mut poison_len=0;
        for e in crate::map_player_hit::roll_melee_elems(seed,&elems) {
            let c=match e.etype.as_str() {"mag"=>1,"fire"=>2,"ltng"=>3,"cold"=>4,"pois"=>5,_=>continue};
            channels[c]=channels[c].saturating_add(e.dmg256);
            if c==5 {poison_len=poison_len.max(e.len);}
        }
        let crit = roll_crit(seed, *data.crit.get(&actor.monstats)?);
        if crit {for d in &mut channels {*d=d.saturating_mul(2);}}
        let class = data.hit_classes.get(&actor.monstats).copied();
        let owner=crate::corpse::LivingHandle{id:actor.id,life_generation:actor.life_generation};
        reg.hostile_contact_packet(owner,handle,None,channels,poison_len,class,crit)
    }

    pub(crate) fn hostile_melee(
        &mut self,
        enemies: &mut UnitRegistry,
        attacker: &Unit,
        target: u64,
        mode: Mode,
        grid: &(impl PathGrid + ?Sized),
        seed: &mut D2Seed,
    ) -> Option<UnitHitResult> {
        if !supported(
            attacker,
            enemies.kind(attacker.kind),
            &self.incoming.as_ref()?.physical_attackers,
        ) || !attacker.live()
        {
            return None;
        }
        if target & FRIENDLY_BIT == 0 {
            return None;
        }
        let pet_id = target & !FRIENDLY_BIT;
        let pet = self.pets.iter().find(|p| p.id == pet_id);
        // CL1.skill-103: the companion's Thorns aura stats (a recipient inside the selected aura).
        #[cfg(feature = "map-viewer")]
        let thorns_aura = pet.and_then(|p| p.thorns.retaliation(enemies.frame));
        let data = self.incoming.as_ref()?;
        let c = match pet {
            Some(pet) => data.candidate(self.actors.unit(pet_id)?, pet, enemies.frame)?,
            None => {
                self.barrier_life_limit256(pet_id)?;
                self.barrier_candidate(pet_id)?
            }
        };
        if crate::corpse::in_town(enemies, c.pos)
            || !in_melee_range_on(
                grid,
                enemies.kind(attacker.kind),
                xz(attacker.pos),
                xz(c.pos),
                c.size,
            )
        {
            return None;
        }
        let slot = match mode {
            Mode::Attack1 => 0,
            Mode::Attack2 => 1,
            _ => return None,
        };
        let m = data.blows.monsters.get(&attacker.monstats)?;
        let (elems, _) = crate::map_monster_missile::owner_elem(
            &data.blows, m, if slot == 0 { "A1" } else { "A2" }, seed);
        let (min, max, ar) = owner_stats(&data.blows, m, slot);
        let chance = chance_to_hit(ar, 0, c.armor, m.level, c.level);
        if !roll_to_hit(seed, chance) {
            // Thorns `attackedinmelee` (flat) also on a miss; HYPOTHESIS for D2R, see paladin_thorns.
            #[cfg(feature = "map-viewer")]
            if let Some(t) = thorns_aura {
                enemies.with_companion_attacker(target, |r| crate::classfx::paladin_thorns::retaliate(r, attacker.id, None, t));
            }
            return None;
        }
        let raw = roll_melee_pct256(
            seed,
            min,
            max,
            enemies.monster_curse_damage_pct(attacker.id),
        );
        let parts = crate::map_player_hit::roll_melee_elems(seed, &elems);
        let fire = crate::map_player_hit::direct_sum(&parts);
        let crit = roll_crit(seed, *data.crit.get(&attacker.monstats)?);
        let raw = if crit { raw.saturating_mul(2) } else { raw };
        let fire = if crit { fire.saturating_mul(2) } else { fire };
        let (thorns, clay_slow) = match pet.map(|pet| &pet.spec.attack) {
            Some(Attack::Iron { thorns256, .. }) => (*thorns256, 0),
            Some(Attack::Clay { slow_pct, .. }) => (0, *slow_pct),
            _ => (0, 0),
        };
        let class = data.hit_classes.get(&attacker.monstats).copied();
        let physical = units::apply_resist(raw, self.actors.effective_resist(self.actors.unit(pet_id)?)[0]);
        #[cfg(feature = "map-viewer")]
        let hp_before256 = self.actors.unit(pet_id).map_or(0, |u| u.hp256);
        let hit = if fire > 0 {
            self.fire_contact(target, None, raw, fire, class, crit)
        } else {
            self.actors.companion_melee_contact(pet_id, raw, class, crit)
        };
        if hit != UnitHitResult::NoUnit {
            if clay_slow > 0 {
                enemies.apply_slowed(attacker.id, clay_slow, units::SlowEvent::ReceivedMelee);
            }
            enemies.iron_maiden_melee(attacker.id, physical);
        }
        if raw > 0 && thorns > 0 && hit != UnitHitResult::NoUnit {
            enemies.with_companion_attacker(target, |r| r.iron_thorns(attacker.id, thorns));
        }
        // CL1.skill-103: Thorns after the other melee events; the percent packet only on a hit, from the stored
        // physical damage capped at the companion's life (SOURCE `SUNITDMG_ExecuteEvents`).
        #[cfg(feature = "map-viewer")]
        if let Some(t) = thorns_aura {
            let stored = (hit != UnitHitResult::NoUnit).then(|| physical.min(hp_before256));
            enemies.with_companion_attacker(target, |r| crate::classfx::paladin_thorns::retaliate(r, attacker.id, stored, t));
        }
        Some(hit)
    }

    pub(crate) fn fire_contact(&mut self, target: u64, missile: Option<&str>, physical: i32, fire: i32,
        class: Option<u8>, critical: bool) -> UnitHitResult {
        let id = target & !FRIENDLY_BIT;
        if target & FRIENDLY_BIT != 0 && let Some(max256) = self.barrier_life_limit256(id) {
            return self.actors.summon_fire_packet(id, missile, physical, fire, 0, max256, class, critical);
        }
        let Some(pet) = self.pets.iter().find(|p| (p.id | FRIENDLY_BIT) == target) else {
            return UnitHitResult::NoUnit;
        };
        let max256 = pet.max_life256;
        let pct = match pet.spec.attack { Attack::FireStrike(_, _, _, d) => d.absorb_pct, _ => 0 };
        self.actors.summon_fire_packet(pet.id, missile, physical, fire, pct, max256, class, critical)
    }
}

#[cfg(test)]
#[path = "companion_fire_defense_tests.rs"]
mod fire_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_monsters::{Frame, MonsterSim, SpawnRules};
    use crate::map_units::UnitEventKind;

    struct Grid(Option<[i32; 2]>);
    impl PathGrid for Grid {
        fn mask(&self, cell: [i32; 2]) -> u16 {
            if self.0 == Some(cell) {
                nav::mask::MISSILE_BARRIER
            } else {
                0
            }
        }
    }
    fn tables(path: &str) -> Result<Vec<u8>, String> {
        let text = match path.rsplit('/').next().unwrap() {
            "monstats.txt" => {
                "Id\tAI\tMonStatsEx\tLevel\tnoRatio\tAC\tthreat\tkillable\tCrit\tA1MinD\tA1MaxD\tA1TH\tA2MinD\tA2MaxD\tA2TH\nfallen1\tFallen\tfallen1\t1\t\t84\t10\t1\t5\t51\t101\t101\t51\t101\t101\nzombie1\tZombie\tzombie1\t1\t\t84\t10\t1\t5\t51\t151\t101\t101\t151\t101\nskeleton1\tSkeleton\tskeleton1\t2\t\t84\t10\t1\t5\t34\t101\t101\t34\t101\t101\nbrute1\tBrute\tbrute1\t2\t\t84\t10\t1\t5\t67\t101\t101\t101\t134\t101\nnecroskeleton\tNecroPet\tnecroskeleton\t\t1\t5\t10\t1\t5"
            }
            "monlvl.txt" => "Level\tAC\tTH\tDM\n0\t1\t1\t1\n1\t6\t8\t2\n2\t12\t12\t3",
            "monstats2.txt" => "Id\tisAtt\tisSel\nnecroskeleton\t1\t1",
            "skills.txt" => {
                "*Id\taurastat3\taurastatcalc3\tParam5\n70\tarmorclass\t(lvl+skill('Skeleton Mastery'.lvl))*par5\t15"
            }
            "difficultylevels.txt" => "Name\tMonsterSkillBonus\nNormal\t0",
            "missiles.txt" => "Missile\t*ID",
            "armor.txt" => "code\ttype\nbuc\tshie",
            _ => return Err(path.into()),
        };
        Ok(text.as_bytes().to_vec())
    }
    fn setup(name: &str) -> (UnitRegistry, MonsterSim, Mutex<Roster>, u64, u64) {
        let incoming = Incoming::read(&tables, 1, 1).unwrap();
        let mut r = UnitRegistry::new();
        let mut k = UnitKind::blank(name, "");
        k.corpse.hostile = true;
        k.corpse.switch_ai = true;
        k.size = [2, 2];
        k.melee_rng = 1;
        k.hp_range = [20, 20];
        k.hit_frames = vec![("attack1".into(), 2, 10)];
        k.clip_seconds = vec![("attack1".into(), 1.)];
        let index = r.add_kind(k);
        let id = r.spawn(index, [20., 0., 20.], 0.);
        let m = &incoming.blows.monsters[name];
        let ar = owner_stats(&incoming.blows, m, 0).2;
        let chance = chance_to_hit(ar, 0, 5 + 15 * rank(), m.level, 1);
        let seed = (1..10000)
            .find(|n| roll_to_hit(&mut D2Seed::for_unit(*n, id), chance))
            .unwrap();
        let mut sim = MonsterSim::with_kind(
            index,
            seed,
            SpawnRules {
                max_alive: 0,
                ..Default::default()
            },
        );
        // Not the global freeze ring and chill registry (hitend, keyed by unit id): map_cold's installed
        // Chilling Armor test chills unit 1, the attacker here, and the test frame clock never ends it.
        sim.freeze_of = |_| Vec::new();
        sim.chill_of = |_| None;
        let mut roster = Roster::new(vec![], 1);
        roster.incoming = Some(incoming);
        let mut k = UnitKind::blank("necroskeleton", "");
        k.size = [2, 2];
        k.hp_range = [20, 20];
        let k = roster.actors.add_kind(k);
        let spec = Spec {
            skill: 70,
            name: "Raise Skeleton".into(),
            monster: "necroskeleton".into(),
            hd_dir: String::new(),
            pet_type: "skeleton".into(),
            mana256: 0,
            max: 1,
            spawn: Mode::Neutral,
            attack: Attack::Physical([1, 1]),
            attacks_left: None,
            acquire_cells: 10,
            leash_cells: 20,
            flying: false,
            shots: vec![],
            rage: None,
            pod: None,
        };
        let p = roster.create(spec, k, [24., 0., 20.], |_| true).unwrap() & !FRIENDLY_BIT;
        (r, sim, Mutex::new(roster), id, p)
    }
    fn step(
        r: &mut UnitRegistry,
        sim: &mut MonsterSim,
        pets: &Mutex<Roster>,
        hero: [f32; 3],
    ) {
        let frame = Frame {
            player: hero,
            walking: false,
            dt: 0.1,
            floor: &|_, _| Some(0.),
            hidden: &|_| false,
        };
        sim.tick_on_with_roster(r, &Grid(None), &frame, pets);
    }
    fn curse_zombie_ai() -> crate::map_monster_ai::MonsterAi {
        use crate::map_monster_ai as ai;
        let row = ai::AiRow { monstats:"zombie1".into(), ai:"Zombie".into(),
            fun:ai::AiFn::from_ai_name("Zombie"),difficulty:0,aidel:1,aidist:35,
            aip:[100,35,0,100,0,0,0,0],set_boss:false,walk_mode:true,curse_attack1:true,
            curse_run:false,melee_rng:1,skills:Default::default(),miss_a:Default::default(),boss:false,hc_idx:0 };
        ai::MonsterAi::new(vec![row],1)
    }

    #[test]
    fn hero_curse_dim_vision_terror_and_confuse_release_their_overrides() {
        use units::MonsterCurseKind::{DimVision,Terror,Confuse};
        let (mut r,mut sim,pets,id,_)=setup("zombie1");
        sim.ai=Some(curse_zombie_ai());
        pets.lock().unwrap().clear();
        let other=r.spawn(r.unit(id).unwrap().kind,[24.,0.,20.],0.);
        let state=|kind| units::MonsterCurse {kind,rank:1,began:0,expire:200,armor_pct:0,damage_pct:0};
        let payload=units::HeroCurseEvents::default();
        assert_eq!(r.apply_hero_curse(id,state(DimVision),payload),Some(true));
        step(&mut r,&mut sim,&pets,[22.,0.,20.]);
        assert_eq!(r.unit(id).unwrap().mode,Mode::Attack1);
        r.set_mode(id,Mode::Neutral);
        assert_eq!(r.apply_hero_curse(id,state(Terror),payload),Some(true));
        step(&mut r,&mut sim,&pets,[26.,0.,20.]);
        assert!(!matches!(r.unit(id).unwrap().mode,Mode::Attack1|Mode::Attack2));
        assert_eq!(r.apply_hero_curse(id,state(Confuse),payload),Some(true));
        let actor=r.unit(id).unwrap().clone();
        let mut seed=D2Seed::for_unit(1,id);
        let sequence:Vec<_>=(0..40).map(|_|r.curse_ai_target(&actor,&mut seed,&Grid(None)).map(|h|h.id)).collect();
        assert!(sequence.contains(&Some(other)) && sequence.contains(&None));
        assert!(r.curse_neutral(id));
        r.frame=200;
        assert!(!r.curse_neutral(id));
        assert!(r.curse_ai_target(&actor,&mut seed,&Grid(None)).is_none());
    }

    #[test]
    fn hero_curse_life_tap_heals_the_actual_living_companion_or_player() {
        let (mut r,_,pets,victim,pet)=setup("zombie1");
        let mut roster=pets.lock().unwrap();
        let id=pet|FRIENDLY_BIT;
        let state=units::MonsterCurse {kind:units::MonsterCurseKind::LifeTap,rank:1,
            began:0,expire:100,armor_pct:0,damage_pct:0};
        assert_eq!(r.apply_hero_curse(victim,state,units::HeroCurseEvents {life_tap_pct:50,..Default::default()}),Some(true));
        r.with_companion_attacker(id,|r|r.life_tap_contact(victim,4*256));
        r.life_tap_contact(victim,4*256);
        let u=roster.actors.unit_mut(pet).unwrap(); u.hp=18; u.hp256=18*256;
        let mut support=SupportFrame::default();
        roster.apply_life_tap(&mut r,[1.;3],&mut support);
        assert_eq!(roster.actors.unit(pet).unwrap().hp,20);
        assert_eq!(support.life_tap_cues.len(),1);
        assert_eq!(support.life_tap_cues[0].0,units::HeroCurseRecipient::Companion(id));
        assert_eq!(support.life_tap_player,vec![(512,[1.;3])]);
        let mut life=2560;
        assert!(support.apply_player_recovery(&mut life,2816));
        assert_eq!(life,2816);
        assert!(support.apply_player_recovery(&mut life,2816));
        assert!(!support.apply_player_recovery(&mut 0,2816));
        r.with_companion_attacker(id,|r|r.life_tap_contact(victim,4*256));
        roster.actors.kill(pet,"fixture",None);
        roster.apply_life_tap(&mut r,[1.;3],&mut support);
        assert_eq!(support.life_tap_cues.len(),1);
    }

    #[test]
    fn hero_curse_attract_selects_a_real_melee_recipient_through_the_action() {
        let (mut r, mut sim, pets, source, _) = setup("zombie1");
        let kind = r.unit(source).unwrap().kind;
        let victim = r.spawn(kind,[24.,0.,20.],0.);
        let other = r.spawn(kind,[28.,0.,20.],0.);
        let state = units::MonsterCurse {kind:units::MonsterCurseKind::Attract,rank:1,
            began:0,expire:1000,armor_pct:0,damage_pct:0};
        assert_eq!(r.apply_attract(victim,state,&[source]),Some(true));
        sim.ai = Some(curse_zombie_ai());
        let hero=[90.,0.,90.];
        let start = r.unit(victim).unwrap().hp256;
        for _ in 0..60 {
            step(&mut r,&mut sim,&pets,hero);
            if r.unit(victim).unwrap().hp256 < start { break; }
        }
        assert!(r.unit(victim).unwrap().hp256 < start);
        assert_eq!(r.unit(other).unwrap().hp256,20*256);
        assert_eq!(hero_hits(&r),0);
        let handle=r.attracted_target(source).unwrap();
        r.kill(victim,"Attack",None);
        let actor = r.unit(source).unwrap().clone();
        let mut seed=D2Seed::for_unit(1,source);
        assert!(pets.lock().unwrap().hostile_against_hostile(&mut r,&actor,handle,&Grid(None),&mut seed).is_none());
    }

    fn hero_hits(r: &UnitRegistry) -> usize {
        r.events_since(&mut 0)
            .iter()
            .filter(|e| matches!(e.kind, UnitEventKind::PlayerAttacked { .. }))
            .count()
    }

    #[test]
    fn conversion_switches_melee_target_and_returns_to_player() {
        let (mut r, mut sim, pets, source, _) = setup("zombie1");
        pets.lock().unwrap().clear();
        sim.ai = Some(curse_zombie_ai());
        let kind = r.unit(source).unwrap().kind;
        let t = r.spawn(kind,[24.,0.,20.],0.);
        let ally = crate::corpse::LivingHandle::from(r.unit(source).unwrap());
        let enemy = crate::corpse::LivingHandle::from(r.unit(t).unwrap());
        let hero = [90.,0.,90.];
        let mut stale=ally;
        stale.life_generation+=1;
        assert!(!r.convert(stale,400,1,1));
        r.unit_mut(source).unwrap().class=units::UnitClass::Unique;
        assert!(!r.convert(ally,400,1,1));
        r.unit_mut(source).unwrap().class=units::UnitClass::Normal;
        assert!(r.convert(ally,400,5,10));
        assert_eq!(r.unit(source).unwrap().hp_max,10);
        assert!(!r.convert(ally,400,5,10));
        let hp=r.unit(t).unwrap().hp256;
        for _ in 0..60 {
            step(&mut r,&mut sim,&pets,hero);
            if r.unit(t).unwrap().hp256<hp { break; }
        }
        assert!(r.unit(t).unwrap().hp256<hp);
        assert_eq!(hero_hits(&r),0);
        assert!(r.conversion_opponents(r.unit(source).unwrap(),enemy));
        r.step_frames(16.);
        assert_eq!(r.unit(source).unwrap().hp_max,20);
        assert!(!r.conversion_opponents(r.unit(source).unwrap(),enemy));
        r.remove(t);
        for _ in 0..60 {
            step(&mut r,&mut sim,&pets,[22.,0.,20.]);
            if hero_hits(&r)>0 { break; }
        }
        assert!(hero_hits(&r)>0, "expired original actor must attack the player again");
    }

    #[test]
    fn clay_golem_slow_delays_the_hostile_attack_action() {
        let first_contact = |percent| {
            let (mut r, mut sim, pets, attacker, pet) = setup("fallen1");
            r.apply_slowed(attacker, percent, units::SlowEvent::DealtMelee);
            for tick in 1..=20 {
                step(&mut r, &mut sim, &pets, [50., 0., 20.]);
                if pets.lock().unwrap().actors.unit(pet).unwrap().hp256 < 20 * 256 {
                    return tick;
                }
            }
            panic!("Fallen never reached melee contact");
        };
        let ordinary = first_contact(0);
        let slowed = first_contact(63);
        assert_eq!(ordinary, 3);
        assert!(slowed > ordinary);
        println!("Fallen first accepted melee contact on 100 ms step {ordinary} / {slowed}");
    }

    #[test]
    fn incoming_melee_three_presets_contact_pet_once_and_never_credit_pet_death_as_enemy() {
        for name in ["fallen1", "zombie1", "skeleton1", "brute1"] {
            let (mut r, mut sim, pets, attacker, pet) = setup(name);
            let hero = [50., 0., 20.];
            step(&mut r, &mut sim, &pets, hero);
            assert_eq!(r.unit(attacker).unwrap().mode, Mode::Attack1);
            step(&mut r, &mut sim, &pets, hero);
            assert_eq!(
                pets.lock().unwrap().actors.unit(pet).unwrap().hp256,
                20 * 256
            );
            step(&mut r, &mut sim, &pets, hero);
            let struck = pets.lock().unwrap().actors.unit(pet).unwrap().hp256;
            assert!(struck < 20 * 256, "{name} must damage the pet");
            step(&mut r, &mut sim, &pets, hero);
            assert_eq!(pets.lock().unwrap().actors.unit(pet).unwrap().hp256, struck);
            assert_eq!(hero_hits(&r), 0);
            assert_eq!(r.killed, 0);
        }
        let (mut r, mut sim, pets, _, pet) = setup("fallen1");
        {
            let mut p = pets.lock().unwrap();
            let u = p.actors.unit_mut(pet).unwrap();
            u.hp = 1;
            u.hp256 = 256;
        }
        for _ in 0..3 {
            step(&mut r, &mut sim, &pets, [50., 0., 20.]);
        }
        assert!(!pets.lock().unwrap().actors.unit(pet).unwrap().live());
        assert!(pets.lock().unwrap().incoming_candidates().is_empty());
        assert_eq!(r.killed, 0);
        assert_eq!(hero_hits(&r), 0);
    }

    #[test]
    fn incoming_melee_preserves_hero_swing_and_denies_redirect_after_pet_moves_or_vanishes() {
        for removed in [false, true] {
            let (mut r, mut sim, pets, _, pet) = setup("zombie1");
            step(&mut r, &mut sim, &pets, [50., 0., 20.]);
            {
                let mut p = pets.lock().unwrap();
                if removed {
                    p.actors.remove(pet);
                } else {
                    p.actors.unit_mut(pet).unwrap().pos = [80., 0., 20.];
                }
            }
            for _ in 0..3 {
                step(&mut r, &mut sim, &pets, [24., 0., 20.]);
            }
            assert_eq!(hero_hits(&r), 0);
            if !removed {
                assert_eq!(pets.lock().unwrap().actors.unit(pet).unwrap().hp, 20);
            }
        }
        let (mut r, mut sim, pets, _, pet) = setup("skeleton1");
        pets.lock().unwrap().actors.remove(pet);
        for _ in 0..3 {
            step(&mut r, &mut sim, &pets, [24., 0., 20.]);
        }
        assert_eq!(hero_hits(&r), 1);
    }

    #[test]
    fn incoming_melee_ignores_low_threat_and_missile_barriers() {
        let (r, _, pets, attacker, _) = setup("fallen1");
        let mut c = pets.lock().unwrap().incoming_candidates()[0];
        let a = r.unit(attacker).unwrap();
        c.pos = [36., 0., 20.];
        assert!(nearest(&Grid(None), a, [60., 0., 20.], 2, &[c]).is_some());
        assert!(nearest(&Grid(Some([14, 10])), a, [60., 0., 20.], 2, &[c]).is_none());
        c.threat = 1;
        assert!(nearest(&Grid(None), a, [60., 0., 20.], 2, &[c]).is_none());
    }

    #[test]
    fn incoming_melee_returns_soft_thorns_on_a_terminal_pet_contact_only_to_attacker() {
        let (mut r, mut sim, pets, attacker, pet) = setup("fallen1");
        let other = r.spawn(0, [36., 0., 20.], 0.);
        r.unit_mut(other).unwrap().draw_held = true;
        {
            let mut p = pets.lock().unwrap();
            p.pets[0].spec.attack = Attack::Iron {
                base: [256; 2],
                bonus_armor: 0,
                thorns256: 8 * 256,
            };
            let actor = p.actors.unit_mut(pet).unwrap();
            actor.hp = 1;
            actor.hp256 = 256;
        }
        r.unit_mut(attacker).unwrap().resist_add[0] = 50;
        for _ in 0..3 {
            step(&mut r, &mut sim, &pets, [50., 0., 20.]);
        }
        assert_eq!(r.unit(attacker).unwrap().hp, 16);
        assert_eq!(r.unit(other).unwrap().hp, 20);
        assert_eq!(r.get_hits, 0);
        assert_eq!(r.killed, 0);
        assert_eq!(pets.lock().unwrap().actors.killed, 1);
    }
}
