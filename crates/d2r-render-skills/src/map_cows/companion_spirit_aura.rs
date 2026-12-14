//! CL1.skill-226: the recipients of the Druid spirit auras (Oak Sage, Heart of Wolverine, Spirit of Barbs) and the
//! Oak Sage life bonus on the companions and on the spirit itself.
//!
//! Classic rules, LEGACY D2MOO 2eef3a65 (public legacy code reconstruction; D2R parity is a HYPOTHESIS):
//! - `SKILLS_SrvDo065_BasicAura`: the aura stats go onto the source itself (`SKILLS_ApplyAuraToSelf`, no range,
//!   town or filter test) and onto the targets of `SKILLS_IterateAuraTargets`.
//! - `SKILLS_IterateAuraTargets`: never the source unit; `nAuraRange² >= PATH_ComputeSquaredDistance` on the unit
//!   sub-tiles; no target when the range is 0 or less; monsters with the monstats `noAura` flag are skipped.
//! - `SKILLS_CheckAuraTarget` with the installed `aurafilter` 65795 (0x10103): players and monsters, not dead or
//!   dying, not in a town room (0x100), aligned with the source and not a monstats `npc` (0x10000).
//! - `SKILLS_SrvDo119_DruidSummon` then `D2GAME_SetSummonPassiveStats`: the new maximum life is
//!   `nMaxHp + nMaxHp * calc1 / 100`, and current life is set to it.
//!
//! Installed data (CPU check, `installed_spirit_aura_rows_and_companion_recipients`): no companion monster carries
//! `noAura` or `npc` (only the Bone Wall and Bone Prison rows have `noAura`), so those skips need no table here.
//!
//! HOST POLICY, labelled: a companion's current life keeps its ratio to maximum life when the bonus changes (the
//! shipped hero rule in `SupportFrame::publish`); a living companion keeps at least 1/256 life. How classic current
//! life follows a maximum-life stat change is UNRESOLVED (`STATLIST_ClampStat` only clamps it to the maximum; the
//! D2Game stat-change callback was not traced). The aura is evaluated every host tick; the SrvDo065 pulse period
//! (`perdelay` is empty on the three installed aura rows) and the state duration are not modelled.
use super::*;
use support::Aura;

/// `aurafilter` of the three installed spirit auras (Oak Sage Aura 298, Wolverine Aura 297, Barbs Aura 296).
pub(super) const SPIRIT_AURA_FILTER: &str = "65795";

/// The live spirit (the aura source) and its aura.
#[derive(Clone, Copy, Debug)]
pub(super) struct Source {
    pub id: u64,
    pub aura: Aura,
    pub pos: [f32; 3],
}

fn in_town(towns: &[[f32; 4]], pos: [f32; 3]) -> bool {
    towns.iter().any(|b| (b[0]..b[2]).contains(&pos[0]) && (b[1]..b[3]).contains(&pos[2]))
}

/// The aura a unit other than the source receives at `pos`: inside the squared sub-tile range and not in a town room.
pub(super) fn recipient(source: Option<Source>, pos: [f32; 3], towns: &[[f32; 4]]) -> Aura {
    source
        .filter(|s| {
            let r = i64::from(s.aura.radius);
            r > 0 && owner_move::squared_subtiles(s.pos, pos) <= r * r && !in_town(towns, pos)
        })
        .map(|s| s.aura)
        .unwrap_or_default()
}

/// The spirit's own maximum life at spawn (SetSummonPassiveStats with the summon skill `calc1`).
pub(super) fn spawn_life256(attack: &Attack, max256: i32) -> i32 {
    match attack {
        Attack::Aura(a) if a.summon_life_percent != 0 => {
            max256.saturating_add(units::apply_ratio(max256, a.summon_life_percent, 100))
        }
        _ => max256,
    }
}

/// `item_maxhp_percent` on a companion: returns (maximum, bonus, current life), all in 1/256 life. The bonus is a
/// percent of the maximum without the bonus; current life keeps its ratio (HOST POLICY, see the module notes).
pub(super) fn life_bonus256(max256: i32, prior256: i32, life256: i32, percent: i32) -> (i32, i32, i32) {
    let base = max256 - prior256;
    let bonus = units::apply_ratio(base, percent, 100);
    if bonus == prior256 {
        return (max256, prior256, life256);
    }
    let max = base + bonus;
    let mut life = units::apply_ratio(life256, max, max256.max(1)).min(max);
    if life256 > 0 {
        life = life.max(1);
    }
    (max, bonus, life)
}

impl Roster {
    /// The first live spirit with an aura (the three spirits share the `totem` pet type, `petmax` 1).
    pub(super) fn spirit_aura_source(&self) -> Option<Source> {
        self.pets.iter().find_map(|p| match p.spec.attack {
            Attack::Aura(aura) => self
                .actors
                .unit(p.id)
                .filter(|u| u.live())
                .map(|u| Source { id: p.id, aura, pos: u.pos }),
            _ => None,
        })
    }

    /// druid (CL1.skill-226/236/246): the live spirit's summon skill and its aura recipients (the hero and the
    /// living companions in range, never the source) for the target state overlays.
    pub(super) fn publish_spirit_aura(&self, source: Option<Source>, towns: &[[f32; 4]], owner: [f32; 3]) {
        use crate::classfx::spirit_aura_overlay::{publish, Recipient};
        let skill = source.and_then(|s| self.pets.iter().find(|p| p.id == s.id).map(|p| p.spec.skill));
        let mut out = Vec::new();
        if let Some(s) = source {
            if recipient(source, owner, towns).radius > 0 {
                out.push(Recipient { key: 0, pos: owner, facing: 0.0 });
            }
            for p in self.pets.iter().filter(|p| p.id != s.id) {
                if let Some(u) = self.actors.unit(p.id).filter(|u| u.live() && recipient(source, u.pos, towns).radius > 0) {
                    out.push(Recipient { key: p.id as u64 + 1, pos: u.pos, facing: u.facing });
                }
            }
        }
        publish(skill, out);
        // The spirit body effect follows the drawn spirit unit (id with the friendly bit).
        let body = source.and_then(|s| self.actors.unit(s.id).filter(|u| u.live()).map(|u| (s.id | super::FRIENDLY_BIT, u.monstats.clone(), u.pos, u.facing)));
        crate::classfx::spirit_aura_overlay::publish_body(body);
    }

    /// Applies or removes the Oak Sage life bonus on every living companion: the source by its self aura, the others
    /// as aura recipients. A dead or out-of-range spirit removes the bonus.
    pub(super) fn apply_oak_sage_life(&mut self, source: Option<Source>, towns: &[[f32; 4]]) {
        for p in &mut self.pets {
            let Some(u) = self.actors.unit_mut(p.id).filter(|u| u.live()) else {
                continue;
            };
            let percent = match source {
                Some(s) if s.id == p.id => s.aura.life_percent,
                _ => recipient(source, u.pos, towns).life_percent,
            };
            let (max, bonus, life) = life_bonus256(p.max_life256, p.oak_life256, u.hp256, percent);
            if bonus == p.oak_life256 {
                continue;
            }
            p.max_life256 = max;
            p.oak_life256 = bonus;
            u.hp256 = life;
            u.hp = life >> 8;
            u.hp_max = max >> 8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oak(radius: i32, life_percent: i32, pos: [f32; 3]) -> Option<Source> {
        Some(Source { id: 1, aura: Aura { radius, life_percent, ..Default::default() }, pos })
    }

    #[test]
    fn spirit_aura_recipients_use_the_squared_subtile_range_and_skip_town() {
        let o = [1.0, 0.0, 1.0];
        let source = oak(30, 45, o);
        // 2 HD per sub-tile: 30 sub-tiles straight is inside (900 <= 900), 31 is outside.
        assert_eq!(recipient(source, [1.0 + 60.0, 0.0, 1.0], &[]).life_percent, 45);
        assert_eq!(recipient(source, [1.0 + 62.0, 0.0, 1.0], &[]).life_percent, 0);
        // 21 x 21 diagonal: 882 <= 900 inside; 22 x 22: 968 outside. The old estimate table stopped at 2 * max + min.
        assert_eq!(recipient(source, [1.0 + 42.0, 0.0, 1.0 + 42.0], &[]).life_percent, 45);
        assert_eq!(recipient(source, [1.0 + 44.0, 0.0, 1.0 + 44.0], &[]).life_percent, 0);
        let town = [[0.0, 0.0, 30.0, 30.0]];
        assert_eq!(recipient(source, [20.0, 0.0, 20.0], &town).life_percent, 0, "a recipient in a town room");
        assert_eq!(recipient(source, [40.0, 0.0, 20.0], &town).life_percent, 45, "the source may stand in town");
        assert_eq!(recipient(oak(0, 45, o), o, &[]).life_percent, 0, "no target for a range of 0");
        assert_eq!(recipient(None, o, &[]).life_percent, 0);
    }

    #[test]
    fn oak_sage_life_bonus_scales_current_life_and_removes_cleanly() {
        let full = 100 << 8;
        assert_eq!(life_bonus256(full, 0, full, 30), (130 << 8, 30 << 8, 130 << 8));
        assert_eq!(life_bonus256(130 << 8, 30 << 8, 65 << 8, 30), (130 << 8, 30 << 8, 65 << 8), "unchanged");
        assert_eq!(life_bonus256(130 << 8, 30 << 8, 65 << 8, 45), (145 << 8, 45 << 8, (145 << 8) / 2));
        assert_eq!(life_bonus256(130 << 8, 30 << 8, 130 << 8, 0), (full, 0, full), "removed");
        assert_eq!(life_bonus256(130 << 8, 30 << 8, 1, 0).2, 1, "a living companion keeps some life");
        let spirit = Attack::Aura(Aura { summon_life_percent: 60, ..Default::default() });
        assert_eq!(spawn_life256(&spirit, 400 << 8), 640 << 8);
        assert_eq!(spawn_life256(&Attack::Aura(Aura::default()), 400 << 8), 400 << 8);
        assert_eq!(spawn_life256(&Attack::Physical([1, 1]), 400 << 8), 400 << 8);
    }

    fn spec(skill: u32, monster: &str, pet_type: &str, attack: Attack) -> Spec {
        Spec {
            skill,
            name: monster.into(),
            monster: monster.into(),
            hd_dir: String::new(),
            pet_type: pet_type.into(),
            mana256: 0,
            max: 1,
            spawn: Mode::Neutral,
            attack,
            attacks_left: None,
            acquire_cells: 10,
            leash_cells: 20,
            flying: false,
            shots: vec![],
            rage: None,
            pod: None,
        }
    }

    /// The spawn hook, the tick hook, the self aura, a companion recipient, range, town, the hero aura and death.
    #[test]
    fn oak_sage_tick_gives_life_to_itself_companions_and_the_owner() {
        use d2r_game::walkability::CollisionGrid;
        let grid = CollisionGrid { width: 96, height: 96, flags: vec![0; 9216], known: vec![1; 9216], sha256: String::new() };
        let mut roster = Roster::new(vec![], 7);
        let kind = |roster: &mut Roster, name: &str, hp: i32| {
            let mut k = UnitKind::blank(name, "");
            k.size = [2, 2];
            k.hp_range = [hp, hp];
            roster.actors.add_kind(k)
        };
        let (oak_kind, wolf_kind) = (kind(&mut roster, "oaksage", 100), kind(&mut roster, "spiritwolf", 50));
        let aura = Aura { radius: 30, life_percent: 45, summon_life_percent: 60, ..Default::default() };
        let at = [40.0, 0.0, 40.0];
        let oak_id = roster.create(spec(226, "oaksage", "totem", Attack::Aura(aura)), oak_kind, at, |_| true).unwrap()
            & !FRIENDLY_BIT;
        let oak_spawn = roster.actors.unit(oak_id).unwrap().hp256;
        assert_eq!(oak_spawn, 160 << 8, "calc1 life at spawn: 100 + 60%, current life at the new maximum");
        let wolf_id = roster
            .create(spec(227, "spiritwolf", "wolf", Attack::Physical([1, 1])), wolf_kind, [44.0, 0.0, 40.0], |_| true)
            .unwrap()
            & !FRIENDLY_BIT;
        let wolf_base = roster.actors.unit(wolf_id).unwrap().hp256;
        let mut enemies = UnitRegistry::new();
        enemies.set_damage_tables(Some(units::DamageTables::default()), D2Seed::for_unit(7, 1));
        let mut support = SupportFrame::default();
        let tick = |roster: &mut Roster, enemies: &mut UnitRegistry, owner: [f32; 3], s: &mut SupportFrame| {
            roster.tick(enemies, &grid, owner, 0.04, false, &|_, _| Some(0.), s)
        };
        let max = |roster: &Roster, id| roster.pets.iter().find(|p| p.id == id).unwrap().max_life256;
        tick(&mut roster, &mut enemies, [42.0, 0.0, 40.0], &mut support);
        assert_eq!(max(&roster, oak_id), oak_spawn + units::apply_ratio(oak_spawn, 45, 100), "self aura");
        assert_eq!(max(&roster, wolf_id), wolf_base + units::apply_ratio(wolf_base, 45, 100), "recipient");
        assert_eq!(roster.actors.unit(wolf_id).unwrap().hp256, max(&roster, wolf_id), "full life stays full");
        assert_eq!(support.aura.life_percent, 45, "the owner inside the range");
        enemies.corpse_towns = vec![[0.0, 0.0, 50.0, 80.0]];
        tick(&mut roster, &mut enemies, [42.0, 0.0, 40.0], &mut support);
        assert_eq!(support.aura.life_percent, 0, "the owner in a town room");
        assert_eq!(max(&roster, wolf_id), wolf_base, "a companion in a town room");
        assert_eq!(max(&roster, oak_id), oak_spawn + units::apply_ratio(oak_spawn, 45, 100), "self aura in town");
        enemies.corpse_towns.clear();
        tick(&mut roster, &mut enemies, [40.0 + 62.0, 0.0, 40.0], &mut support);
        assert_eq!(support.aura.life_percent, 0, "the owner 31 sub-tiles away");
        roster.actors.kill(oak_id, "test", None);
        tick(&mut roster, &mut enemies, [42.0, 0.0, 40.0], &mut support);
        assert_eq!(max(&roster, wolf_id), wolf_base, "the bonus ends with the spirit");
        assert_eq!(support.aura.life_percent, 0);
    }

    /// The installed spirit rows give the documented values; no companion monster has `noAura` or `npc`.
    #[test]
    #[ignore = "uses the installed skills, monstats and pettype rows"]
    fn installed_spirit_aura_rows_and_companion_recipients() {
        let files = d2r_assets::gamefiles::require();
        let read = |p: &str| files.read(p).map_err(|e| e.to_string());
        let excel = |name: &str| Tsv::parse(&read(&format!("data/global/excel/{name}.txt")).unwrap());
        let (skills, mons, pets, missiles) = (excel("skills"), excel("monstats"), excel("pettype"), excel("missiles"));
        let directories = serde_json::from_slice(&read("data/hd/character/monsters.json").unwrap()).unwrap();
        for level in [1, 2, 10, 20] {
            let specs = specs(&skills, &mons, &pets, &missiles, &directories, level);
            let aura = |skill| match specs.iter().find(|s| s.skill == skill).map(|s| &s.attack) {
                Some(Attack::Aura(a)) => *a,
                _ => panic!("spirit {skill} at level {level} has no aura"),
            };
            let oak = aura(226);
            assert_eq!(oak.summon_life_percent, (level - 1) * 30, "Oak Sage calc1 (lvl-1)*par3");
            assert_eq!(oak.life_percent, 30 + (level - 1) * 5, "Oak Sage Aura ln34");
            assert_eq!(oak.radius, 30 + (level - 1) * 2, "Oak Sage Aura ln12");
            assert_eq!(aura(236).summon_life_percent, (level - 1) * 25, "Heart of Wolverine calc1 (lvl-1)*par1");
            assert_eq!(aura(246).summon_life_percent, (level - 1) * 25, "Spirit of Barbs calc1 (lvl-1)*par1");
            for spec in &specs {
                let row = mons.rows.iter().find(|r| mons.get(r, "Id") == spec.monster).unwrap();
                assert!(matches!(mons.get(row, "noAura"), "" | "0"), "{} has noAura", spec.monster);
                assert!(matches!(mons.get(row, "npc"), "" | "0"), "{} is an npc", spec.monster);
            }
        }
        println!("Oak Sage level 20: own life +570%, aura +125% max life, radius 68 sub-tiles");
    }
}
