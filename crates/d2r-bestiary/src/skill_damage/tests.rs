use super::*;
use crate::support::NoEngine;

const fn hp(min: i32, max: i32) -> DamageRange {
    DamageRange { min, max }
}

fn fixture() -> Tables {
    let parse = |s: &str| Tsv::parse(s.as_bytes());
    Tables {
        monstats: parse("Id\tenabled\tnoRatio\tA1MinD\tA1MaxD\tSkill1\tSk1mode\tSk1lvl\n\
                        sample\t1\t1\t20\t40\tArrow\tA1\t8\n"),
        difficulty_levels: parse("Name\tMonsterSkillBonus\nNormal\t1\n"),
        skills: parse("skill\tsrvstfunc\tsrvmissile\tHitShift\tSrcDam\tEType\tEMin\tEMax\tEMinLev1\tEMaxLev1\tEMinLev2\tEMaxLev2\n\
                      Arrow\t4\tarrow\t8\t64\tfire\t1\t3\t2\t2\t5\t6\n\
                      Linked\t\t\t8\t128\tltng\t100\t200\n"),
        missiles: parse("Missile\tHitShift\tMissileSkill\tSkill\tpSrvDmgFunc\tDmgCalc1\tdParam1\tdParam2\tEType\n\
                        arrow\t8\t1\tLinked\t1\tdl12\t4\t1\tfire\n"),
        ..Tables::default()
    }
}

#[test]
fn missile_skill_override_retains_tiers_source_fraction_and_conversion() {
    let t = fixture();
    let info = t.info(&t.entries()[0], &NoEngine);
    let stats = t.stats_at(0, 0, 35, false);
    let d = skill_damage(&t, &info, &stats, &info.skills[0]);
    assert_eq!(d.components.len(), 2);
    let physical = &d.components[0];
    let fire = &d.components[1];
    assert_eq!((physical.kind.as_str(), physical.range_256), ("Physical", [2253, 4506]));
    assert_eq!((fire.kind.as_str(), fire.range_256), ("Fire", [2867, 3558]));
    assert_eq!(d.total, Some(hp(20, 31)));
    assert!(d.sources.iter().any(|s| s.contains("12%")));
}

#[test]
fn tier_boundaries_and_partial_formula_evidence() {
    let table = Tsv::parse(b"base\tt1\tt2\tt3\tt4\tt5\n1\t1\t2\t3\t4\t5\n");
    for (level, expected) in [(1, 1), (8, 8), (9, 10), (16, 24), (17, 27), (22, 42), (23, 46), (28, 66), (29, 71)] {
        assert_eq!(scaled_column(&table, 0, level, "base", "t", &[1, 8, 16, 22, 28]), expected);
    }
    let mut t = fixture();
    t.skills = Tsv::parse(b"skill\tsrvdofunc\tHitShift\tEType\tEMin\tEMax\tEDmgSymPerCalc\nArrow\t99\t7\tltng\t3\t5\tformula\n");
    let info = t.info(&t.entries()[0], &NoEngine);
    let stats = t.stats_at(0, 0, 35, false);
    let d = skill_damage(&t, &info, &stats, &info.skills[0]);
    assert_eq!(d.components[0].range_256, [384, 640]);
    assert_eq!(d.total, None);
    assert!(d.unresolved.unwrap().contains("synergy"));
}

#[test]
fn an_optional_attack_element_keeps_its_chance_and_a_missile_drops_owner_stun() {
    let mut t = fixture();
    t.monstats = Tsv::parse(b"Id\tenabled\tA1MinD\tA1MaxD\tMissA1\tEl1Mode\tEl1Type\tEl1Pct\tEl1Dur\tEl2Mode\tEl2Type\tEl2Pct\tEl2MinD\tEl2MaxD\n\
                             melee\t1\t10\t20\t\tA1\tstun\t100\t15\tA1\tfire\t50\t2\t4\n\
                             ranged\t1\t10\t20\tshot\tA1\tstun\t100\t15\tA1\tfire\t50\t2\t4\n");
    t.monlvl = Tsv::parse(b"Level\tDM\n0\t100\n");
    t.missiles = Tsv::parse(b"Missile\tHitShift\tSrcDamage\nshot\t8\t128\n");
    for (row, id, expected) in [(0, "melee", 3), (1, "ranged", 2)] {
        let info = t.info(&t.entries().into_iter().find(|e| e.id == id).unwrap(), &NoEngine);
        let d = attack_damage(&t, &info, &t.stats_at(row, 0, 1, false), "A1");
        assert_eq!(d.components.len(), expected);
        assert_eq!(d.components[0].range, hp(10, 20));
        let fire = d.components.last().unwrap();
        assert_eq!((fire.range, fire.chance_percent), (hp(2, 4), Some(50)));
        assert_eq!(d.total, None);
    }
}

#[test]
fn installed_monster_attack_and_skill_routes() {
    d2r_assets::gamefiles::require();
    let read = crate::game_reader(std::path::PathBuf::new());
    let t = Tables::load(&read).unwrap_or_else(|e| panic!("installed tables: {e}"));
    let entries = t.entries();
    let info = |id: &str| t.info(entries.iter().find(|e| e.id == id).unwrap(), &NoEngine);
    let stats = |id: &str, difficulty, level| t.stats_at(t.monstats.find("Id", id).unwrap(), difficulty, level, true);

    let raven = info("bloodraven");
    let cases = [
        (0, 10, hp(4, 6), hp(1, 3), hp(5, 11), hp(6, 14)),
        (1, 43, hp(21, 36), hp(19, 21), hp(41, 47), hp(60, 68)),
        (2, 88, hp(60, 100), hp(43, 45), hp(89, 95), hp(132, 140)),
    ];
    for (d, level, primary, physical, fire, total) in cases {
        let current = stats("bloodraven", d, level);
        let raw = &current.attacks[0];
        assert_eq!(hp(raw.min, raw.max), primary);

        let plain = attack_damage(&t, &raven, &current, "A1");
        let quick_strike = skill_damage(&t, &raven, &current, &raven.skills[1]);
        for arrow in [plain, quick_strike] {
            assert_eq!(arrow.components.len(), 1);
            assert_eq!(arrow.components[0].range, hp(1, 4));
            assert_eq!(arrow.total, None);
            assert!(arrow.variance.unwrap().contains("Rare affixes"));
            assert!(arrow.sources.iter().any(|s| s.contains("missiles raven1")));
        }

        let sq = attack_damage(&t, &raven, &current, "SQ");
        assert_eq!(sq.components.iter().map(|c| c.range).collect::<Vec<_>>(), [physical, fire]);
        assert_eq!(sq.total, Some(total));
        assert!(sq.variance.is_none());
        assert!(sq.unresolved.unwrap().contains("firing route"));
        let nest = skill_damage(&t, &raven, &current, &raven.skills[0]);
        assert!(nest.components.is_empty() && nest.total.is_none() && nest.unresolved.is_none());
    }

    let archer = info("cr_archer1");
    let shot = attack_damage(&t, &archer, &stats("cr_archer1", 0, 4), "A1");
    assert_eq!(shot.total, Some(hp(2, 3)));
    assert!(shot.variance.is_none());

    let shaman = info("fallenshaman2");
    let hell = stats("fallenshaman2", 2, 85);
    let revive = skill_damage(&t, &shaman, &hell, &shaman.skills[0]);
    assert!(revive.components.is_empty() && revive.unresolved.is_none());
    let fireball = skill_damage(&t, &shaman, &hell, &shaman.skills[1]);
    assert_eq!(fireball.total, Some(hp(72, 76)));
    assert!(fireball.sources.iter().any(|s| s.contains("missiles shafire2")));

    let andy = info("andariel");
    let spray = skill_damage(&t, &andy, &stats("andariel", 1, 49), &andy.skills[0]);
    assert_eq!(spray.components[0].range, hp(22, 25));
    assert_eq!(spray.components[1].range_256, [128 * 430, 160 * 430]);
    assert_eq!(spray.components[1].duration_frames, Some(430));
    assert!(spray.total.is_none());
}
