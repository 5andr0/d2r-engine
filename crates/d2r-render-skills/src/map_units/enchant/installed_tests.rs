//! CL1.skill-52 against the staged installed tables: buff values, the hover line, and HP through the weapon-hit entries.
use super::*;
use crate::map_monsters::damage_tables;
use crate::map_units::sorceress_mastery::SpellDamageDisplay;
use crate::map_units::{D2Seed, UnitId, UnitKind, apply_resist, roll_damage256};
use d2r_game::skills::{SKILL_STRINGS, Tsv};

#[test]
#[ignore = "requires staged installed skills, skilldesc and missile tables"]
fn installed_enchant_stages() {
    let files = d2r_assets::gamefiles::require();
    let read = |name: &str| files.read(&format!("data/global/excel/{name}.txt")).unwrap();
    let (sk, mi, desc) = (read("skills"), read("missiles"), Tsv::parse(&read("skilldesc")));
    let skills = Tsv::parse(&sk);
    let strings = files.read(SKILL_STRINGS).unwrap();
    let entries: Vec<serde_json::Value> = serde_json::from_slice(strings.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&strings)).unwrap();
    let labels = entries.iter().filter_map(|e| Some((e["Key"].as_str()?.to_owned(), e["enUS"].as_str()?.to_owned()))).collect();
    let mut checks = 0;
    let mut failures = Vec::new();
    let mut check = |condition: bool, note: String| {
        checks += 1;
        if !condition { failures.push(note); }
    };

    // Installed row: the columns this reconstruction reads or relies on.
    let row = skills.rows.iter().find(|r| skills.get(r, "skill") == SKILL).expect("Enchant row");
    for (col, want) in [("*Id", "52"), ("srvdofunc", "25"), ("aurastate", "enchant"), ("auralencalc", "ln12"),
        ("aurastat1", "firemindam"), ("aurastatcalc1", "enma"), ("aurastat2", "firemaxdam"), ("aurastatcalc2", "exma"),
        ("aurastat3", "item_tohit_percent"), ("aurastatcalc3", "toht"), ("Param3", "33"), ("EType", "fire"), ("SrcDam", ""),
        ("EDmgSymPerCalc", SYNERGY), ("Param8", "9"), ("EMinLev1", "3"), ("ToHit", "20"), ("LevToHit", "9"), ("ToHitCalc", "")] {
        check(skills.get(row, col) == want, format!("skills.txt Enchant {col} = {:?}, expected {want:?}", skills.get(row, col)));
    }
    // Weapon-damage rows the viewer's hit entries name (SrcDam 128), and rows that must stay without Enchant fire.
    for (skill, want) in [("Attack", "128"), ("Poison Dagger", "128"), ("Conversion", "128"), ("Feral Rage", "128"),
        ("Maul", "128"), ("Fury", "128"), ("Hunger", "128"), ("Fire Claws", "128"), ("Multiple Shot", "96"),
        ("Rabies", ""), ("Shock Wave", ""), ("War Cry", ""), ("Smite", ""), ("Fire Arrow", "128"), ("Magic Arrow", "128")] {
        let got = skills.rows.iter().find(|r| skills.get(r, "skill") == skill).map(|r| skills.get(r, "SrcDam"));
        check(got == Some(want), format!("{skill} SrcDam {got:?}, expected {want:?}"));
    }

    let tables = damage_tables(&String::from_utf8_lossy(&sk), &String::from_utf8_lossy(&mi), None, 1).unwrap();
    let mut reg = UnitRegistry::new();
    let mut kind = UnitKind::hell_bovine();
    kind.hp_range = [50000; 2];
    let kind = reg.add_kind(kind);
    let id: UnitId = reg.spawn(kind, [0.; 3], 0.);
    let seed = D2Seed::for_unit(52, 1);
    reg.set_damage_tables(Some(tables), seed);
    let enchant_desc = desc.rows.iter().find(|r| desc.get(r, "skilldesc") == "enchant").unwrap();

    // Fire Mastery rank, its percent, and the buff at hard Warmth 0 / 1 / 20 (synergy 0 / 9 / 180 % before the mastery).
    for (rank, mastery, buff_fire, buff_w1, buff_w20) in [
        (0u8, 0, [8, 10], [8, 10], [22, 28]),
        (1, 30, [10, 13], [11, 14], [29, 36]),
        (4, 51, [12, 15], [13, 16], [33, 42]),
        (20, 163, [21, 26], [22, 28], [58, 73]),
    ] {
        reg.set_sorceress_mastery_ranks([rank, 0, 0]);
        reg.frame = 0;
        // Positive hard Warmth ranks (labelled practice ranks), then the hover at the same practice rank.
        for (blvl, synergy, want) in [(1, 9, buff_w1), (20, 180, buff_w20)] {
            let warmth = WarmthRank { blvl, source: "installed test practice rank" };
            let buff = reg.apply_enchant_with(0, warmth).unwrap();
            check(buff.fire == want && buff.synergy_pct == synergy && buff.warmth == warmth && buff.caster_mastery == mastery,
                format!("buff at Fire Mastery {rank}, hard Warmth {blvl}: {buff:?}"));
            set_test_warmth(warmth);
            let hover: Vec<_> = SpellDamageDisplay::lines(&desc, enchant_desc, &labels).into_iter()
                .filter_map(|(d, label)| d.text(&reg, SKILL, desc.get(enchant_desc, "descmissile1"), &label)).collect();
            set_test_warmth(WarmthRank::ZERO);
            check(hover == vec![format!("Fire Damage: {}-{}", want[0], want[1])], format!("hover at {rank}, Warmth {blvl}: {hover:?}"));
        }
        // Hard Warmth 0: no synergy, the same state as before the synergy existed.
        let buff = reg.apply_enchant(0).unwrap();
        check(buff.fire == buff_fire && buff.caster_mastery == mastery && buff.until == 3600 && buff.ranged_pct == 33
            && buff.synergy_pct == 0 && buff.warmth.blvl == 0,
            format!("buff at Fire Mastery {rank}: {buff:?}"));
        let hover: Vec<_> = SpellDamageDisplay::lines(&desc, enchant_desc, &labels).into_iter()
            .filter_map(|(d, label)| d.text(&reg, SKILL, desc.get(enchant_desc, "descmissile1"), &label)).collect();
        check(hover == vec![format!("Fire Damage: {}-{}", buff_fire[0], buff_fire[1])], format!("hover at {rank}: {hover:?}"));

        let hit = |v: i32, pct: i32| v + apply_ratio(v, pct, 100);
        let melee = [hit(buff_fire[0] << 8, mastery), hit(buff_fire[1] << 8, mastery)];
        let ranged = melee.map(|v| apply_ratio(v, 33, 100));
        // Fire resistance 50, physical 0: each hit's HP equals the separately rolled channels.
        reg.unit_mut(id).unwrap().resist_add = [0, 0, 50, 0, 0, 0];
        for (skill, missile, fire256) in [
            ("Attack", None, melee),
            ("Fury", None, melee),
            ("Attack", Some("arrow"), ranged),
            ("Multiple Shot", Some("multipleshotarrow"), ranged.map(|v| apply_ratio(v, 96, 128))),
        ] {
            let got = reg.enchant_hit(skill, missile).map(|h| h.fire256);
            check(got == Some(fire256), format!("{skill} {missile:?} at {rank}: {got:?} vs {fire256:?}"));
            reg.damage_seed = seed;
            let mut s = seed;
            let physical = roll_damage256(&mut s, [1024; 2]);
            let fire = roll_damage256(&mut s, fire256);
            let before = reg.unit(id).unwrap().hp256;
            reg.damage_physical_table(id, skill, missile, [1024; 2]);
            let actual = before - reg.unit(id).unwrap().hp256;
            check(actual == physical + apply_resist(fire, 50), format!("{skill} {missile:?} HP at {rank}: {actual}"));
        }
        // Skills without weapon damage and spells keep their own packets.
        for skill in ["Rabies", "Shock Wave", "Fire Bolt"] {
            check(reg.enchant_hit(skill, None).is_none(), format!("{skill} took Enchant fire at {rank}"));
        }
        // Fire Claws: Enchant's roll is added to the skill's own fire range.
        reg.damage_seed = seed;
        let mut s = seed;
        let extra = roll_damage256(&mut s, melee);
        let physical = roll_damage256(&mut s, [1024, 2048]);
        let fire = roll_damage256(&mut s, [512 + extra, 768 + extra]);
        let before = reg.unit(id).unwrap().hp256;
        reg.damage_fire_strike(id, "Fire Claws", [1024, 2048], [512, 768]);
        let actual = before - reg.unit(id).unwrap().hp256;
        check(actual == physical + apply_resist(fire, 50), format!("Fire Claws HP at {rank}: {actual}"));
        // Poison Dagger: physical, poison and the Enchant fire in one strike.
        reg.damage_seed = seed;
        let mut s = seed;
        let poison = roll_damage256(&mut s, [512; 2]);
        let physical = roll_damage256(&mut s, [2560; 2]);
        let fire = roll_damage256(&mut s, melee);
        let before = reg.unit(id).unwrap().hp256;
        reg.damage_poison_strike(id, "Poison Dagger", [2560; 2], [512; 2], 20);
        let actual = before - reg.unit(id).unwrap().hp256;
        check(actual == physical + poison + apply_resist(fire, 50), format!("Poison Dagger HP at {rank}: {actual}"));
        reg.poisoned.clear();
        // Bow contact (classes arrows): toht 20 at level 1, the ranged fire range, and the arrow deliveries.
        let toht = reg.enchant().and_then(|b| b.to_hit_pct);
        check(toht == Some(20) && reg.enchant_to_hit_pct() == 20, format!("Enchant toht at {rank}: {toht:?}"));
        for (skill, missile) in [("Fire Arrow", "firearrow"), ("Magic Arrow", "magicarrow")] {
            let got = reg.enchant_missile_fire(skill, missile);
            check(got == Some(ranged), format!("{skill} Enchant fire at {rank}: {got:?} vs {ranged:?}"));
        }
        let mut s = seed;
        let fire = roll_damage256(&mut s, ranged);
        let before = reg.unit(id).unwrap().hp256;
        reg.damage_physical_magic_fire(id, "Magic Arrow", Some("magicarrow"), 1024, 256, fire);
        let actual = before - reg.unit(id).unwrap().hp256;
        check(actual == 1024 + 256 + apply_resist(fire, 50), format!("Magic Arrow HP at {rank}: {actual}"));

        // A companion strike of the same row is not the hero's state.
        reg.companion_attacker = Some(7);
        check(reg.enchant_hit("Attack", None).is_none(), format!("companion took the hero's Enchant at {rank}"));
        reg.companion_attacker = None;
        // Expiry on the 25 Hz clock, then no fire.
        reg.frame = 3599;
        check(reg.enchant_hit("Attack", None).is_some(), format!("ended early at {rank}"));
        reg.frame = 3600;
        check(reg.enchant_hit("Attack", None).is_none(), format!("still on at frame 3600, {rank}"));
        reg.damage_seed = seed;
        let before = reg.unit(id).unwrap().hp256;
        reg.damage_physical_table(id, "Attack", None, [1024; 2]);
        check(before - reg.unit(id).unwrap().hp256 == 1024, format!("expired hit carried fire at {rank}"));
        let unit = reg.unit_mut(id).unwrap();
        unit.hp = unit.hp_max;
        unit.hp256 = unit.hp << 8;
    }
    println!("{checks} installed Enchant checks, {} failed", failures.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
