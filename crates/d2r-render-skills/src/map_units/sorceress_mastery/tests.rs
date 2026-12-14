use super::*;
use crate::map_monsters::damage_tables;
use crate::map_units::{CurseStats, D2Seed, MonsterCurse, MonsterCurseKind, UnitKind, roll_damage256};
use d2r_game::skills::{SKILL_STRINGS, Tsv};

#[test]
#[ignore = "requires staged installed skills, skilldesc and missile tables"]
fn installed_sorceress_mastery_stages() {
    let files = d2r_assets::gamefiles::require();
    let read = |name: &str| files.read(&format!("data/global/excel/{name}.txt")).unwrap();
    let (sk, mi, desc) = (read("skills"), read("missiles"), Tsv::parse(&read("skilldesc")));
    let strings = files.read(SKILL_STRINGS).unwrap();
    let entries: Vec<serde_json::Value> = serde_json::from_slice(strings.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&strings)).unwrap();
    let labels = entries.iter().filter_map(|entry| Some((
        entry["Key"].as_str()?.to_owned(), entry["enUS"].as_str()?.to_owned(),
    ))).collect();
    let tables = damage_tables(&String::from_utf8_lossy(&sk), &String::from_utf8_lossy(&mi), None, 1).unwrap();
    let mut reg = UnitRegistry::new();
    let mut kind = UnitKind::hell_bovine();
    kind.hp_range = [5000; 2];
    let kind = reg.add_kind(kind);
    let id = reg.spawn(kind, [0.; 3], 0.);
    let seed = D2Seed::for_unit(31, 1);
    reg.set_damage_tables(Some(tables), seed);
    let mut checks = 0;
    let mut failures = Vec::new();
    let mut check = |condition: bool, note: String| {
        checks += 1;
        if !condition { failures.push(note); }
    };
    for (ranks, expected) in [
        ([0, 0, 0], [0, 0, 0]), ([1, 0, 0], [30, 0, 0]), ([0, 1, 0], [0, 50, 0]),
        ([0, 0, 1], [0, 0, 20]), ([4, 7, 9], [51, 122, 60]), ([20; 3], [163, 278, 115]),
    ] {
        reg.set_sorceress_mastery_ranks(ranks);
        let [fire, lightning, cold] = expected;
        for (spell, missile, base, bonus, channel) in [
            ("Fire Bolt", "firebolt", [768, 1536], fire, 2),
            ("Lightning", "lightningbolt", [256, 10240], lightning, 3),
            ("Meteor", "meteorfire", [120, 200], fire, 2),
            // Installed missile-owned fire damage without ApplyMastery, as a flag control.
            ("Meteor", "shafire1", [256, 1024], 0, 2),
            ("Hydra", "hydra", [28 << 7, 39 << 7], fire, 2),
            ("Ice Bolt", "icebolt", [768, 1280], 0, 4),
            ("Cold Arrow", "coldarrow", [768, 1024], 0, 4),
            ("Holy Fire", "", [256, 768], 0, 2),
        ] {
            let range = base.map(|v| v + v * bonus / 100);
            let raw = roll_damage256(&mut seed.clone(), range);
            let resist = if spell == "Ice Bolt" { (50_i32 - cold).max(-100) } else { 50 };
            reg.unit_mut(id).unwrap().resist_add = [50; 6];
            reg.damage_seed = seed;
            let before = reg.unit(id).unwrap().hp256;
            reg.damage(id, 1, spell, (!missile.is_empty()).then_some(missile));
            let actual = before - reg.unit(id).unwrap().hp256;
            let wanted = apply_ratio(raw, 100 - resist, 100);
            check(actual == wanted, format!("{spell} {ranks:?} channel {channel}: got {actual}, expected {wanted}"));
        }
        reg.unit_mut(id).unwrap().resist_add = [0, 0, 100, 105, 0, 0];
        for (spell, missile) in [("Fire Bolt", "firebolt"), ("Lightning", "lightningbolt")] {
            let before = reg.unit(id).unwrap().hp256;
            reg.damage(id, 1, spell, Some(missile));
            check(reg.unit(id).unwrap().hp256 == before, format!("{spell} pierced intact immunity at {ranks:?}"));
        }
        for (name, wanted_labels) in [
            ("fire bolt", vec![format!("Fire Damage: {}-{}", 768*(100+fire)/100/256, 1536*(100+fire)/100/256)]),
            ("lightning", vec![format!("Lightning Damage: {}-{}", 256*(100+lightning)/100/256, 10240*(100+lightning)/100/256)]),
            ("ice bolt", vec!["Cold Damage: 3-5".into()]),
            ("fire wall", vec![format!("Average Fire Damage: {}-{} per second", (240*(100+fire)/100)*75/256, (320*(100+fire)/100)*75/256)]),
            ("meteor", vec![format!("Average Fire Damage: {}-{} per second", 120*75*(100+fire)/100/256, 200*75*(100+fire)/100/256),
                            format!("Fire Damage: {}-{}", 80*256*(100+fire)/100/256, 100*256*(100+fire)/100/256)]),
            ("static field", vec![]),
        ] {
            let row = desc.rows.iter().find(|r| desc.get(r, "skilldesc") == name).unwrap();
            let actual: Vec<_> = SpellDamageDisplay::lines(&desc, row, &labels).into_iter().map(|(display, label)| {
                display.text(&reg, name, desc.get(row, "descmissile1"), &label).unwrap()
            }).collect();
            check(actual == wanted_labels, format!("display {name} {ranks:?}: {actual:?} vs {wanted_labels:?}"));
        }
        for (base, lower, before_pierce) in [(0, 0, 0), (95, 0, 95), (99, 0, 99), (100, 0, 100), (105, -50, 95), (110, -50, 100), (-95, 0, -95)] {
            reg.monster_curses.remove(&id);
            reg.unit_mut(id).unwrap().resist_add = [0, 0, 0, 0, base, 0];
            if lower != 0 {
                let state = MonsterCurse { kind: MonsterCurseKind::LowerResist, rank: 1, began: 0, expire: 1000, armor_pct: 0, damage_pct: 0 };
                reg.apply_monster_curse_stats(id, state, CurseStats { resist_delta: [0, 0, 0, 0, lower, 0], ..Default::default() }).unwrap();
            }
            let expected = if before_pierce >= 100 { before_pierce }
                else { (before_pierce - if base >= 100 { cold / 5 } else { cold }).max(-100) };
            let resistance = reg.sorceress_cold_resist(id, "Ice Bolt").unwrap();
            let length = reg.damage_tables().unwrap().skill("Ice Bolt").unwrap().e_len;
            let frames = d2r_game::missile_unit_hit::length_after_cold_resist(length, resistance);
            check(resistance == expected && frames == 150 * (100 - expected).max(0) / 100,
                format!("Ice Bolt chill {base}/{lower} {ranks:?}: {resistance} resistance, {frames} frames"));
            let before = reg.unit(id).unwrap().hp256;
            reg.damage_seed = seed;
            reg.damage(id, 1, "Ice Bolt", Some("icebolt"));
            let actual = before - reg.unit(id).unwrap().hp256;
            let raw = roll_damage256(&mut seed.clone(), [768, 1280]);
            check(actual == apply_ratio(raw, (100 - expected).max(0), 100), format!("cold HP {base}/{lower} {ranks:?}: {actual}"));
            check(reg.effective_resist(reg.unit(id).unwrap())[4] == before_pierce, format!("target mutated {ranks:?}"));
        }
        reg.monster_curses.remove(&id);
        reg.unit_mut(id).unwrap().resist_add = [0; 6];
        let before = reg.unit(id).unwrap().hp256;
        reg.damage(id, 1, "Static Field", None);
        check(before - reg.unit(id).unwrap().hp256 == (before / 256 * 25 / 100) * 256, format!("Static Field {ranks:?}"));
        let unit = reg.unit_mut(id).unwrap();
        unit.hp = unit.hp_max;
        unit.hp256 = unit.hp << 8;
    }
    // A summoned attacker using the same spell row must use its own stats.
    reg.companion_attacker = Some(7);
    check(reg.masteries_for("Fire Bolt") == SorceressMasteries::NONE, "companion inherited learned masteries".into());
    println!("{checks} installed mastery checks, {} failed", failures.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
