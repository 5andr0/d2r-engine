use super::*;
use crate::map_units::{D2Seed, DamageTables, UnitHitResult, UnitKind, UnitMode};

fn row(pairs: &[(&str, &str)]) -> Row {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// The installed 103 row's rule columns (data/global/excel/skills.txt).
fn installed_like() -> Row {
    row(&[
        ("*Id", "103"), ("charclass", "pal"), ("srvdofunc", "65"), ("aurastate", "thorns"),
        ("aurastat1", "item_attackertakesdamage"), ("aurastatcalc1", "edmn"),
        ("aurastat2", "thorns_percent"), ("aurastatcalc2", "ln34"), ("HitShift", "8"), ("EMin", "4"),
        ("EMinLev1", "4"), ("EMinLev2", "8"), ("EMinLev3", "12"), ("EMinLev4", "16"), ("EMinLev5", "20"),
        ("Param3", "250"), ("Param4", "40"), ("aurafilter", "73731"), ("auratargetstate", "thorns"),
        ("aurarangecalc", "ln12"), ("Param1", "16"), ("Param2", "2"), ("perdelay", "50"),
    ])
}

/// Rank, flat damage in whole life (edmn), percent (ln34).
const RANKS: [(i32, i32, i32); 7] =
    [(1, 4, 250), (2, 8, 290), (8, 32, 530), (9, 40, 570), (16, 96, 850), (20, 144, 1010), (30, 304, 1410)];

#[test]
fn thorns_rule_scales_flat_and_percent_with_rank() {
    let rule = Rule::read(&installed_like()).unwrap();
    for (rank, flat, percent) in RANKS {
        assert_eq!((rule.flat256(rank), rule.percent(rank)), (flat << 8, percent), "rank {rank}");
    }
    assert_eq!((rule.flat256(0), rule.percent(0)), (0, 0));
    // The classic layout (thorns_percent as the only stat) is not this rule.
    let mut classic = installed_like();
    classic.insert("aurastat1".into(), "thorns_percent".into());
    classic.insert("aurastatcalc1".into(), "ln34".into());
    assert_eq!(Rule::read(&classic), None);
}

#[test]
fn thorns_rule_reads_the_recipient_area() {
    let rule = Rule::read(&installed_like()).unwrap();
    assert_eq!((rule.radius, rule.period), ([16, 2], 50));
    let mut other_filter = installed_like();
    other_filter.insert("aurafilter".into(), "1".into());
    assert_eq!(Rule::read(&other_filter), None);
}

#[test]
fn thorns_recipient_keeps_the_timed_rank_rule() {
    *BOOK.write().unwrap() = Book { rule: Rule::read(&installed_like()), rank: 1 };
    let mut pet = Recipient::default();
    assert_eq!(pet.retaliation(0), None);
    pet.refresh(3, 10, 61);
    assert_eq!(pet.retaliation(10), Some(Retaliation { flat256: 12 << 8, percent: 330 }));
    assert_eq!(pet.retaliation(60), Some(Retaliation { flat256: 12 << 8, percent: 330 }));
    assert_eq!(pet.retaliation(61), None, "the state ends with its period");
    pet.refresh(3, 20, 71);
    pet.refresh(2, 30, 81);
    assert_eq!(pet.retaliation(70), Some(Retaliation { flat256: 12 << 8, percent: 330 }), "a lower rank waits for the end");
    pet.refresh(2, 71, 121);
    assert_eq!(pet.retaliation(100), Some(Retaliation { flat256: 8 << 8, percent: 290 }));
    pet.refresh(5, 80, 131);
    assert_eq!(pet.retaliation(100).map(|t| t.percent), Some(410), "a higher rank replaces at once");
}

#[test]
fn thorns_runs_only_for_the_selected_paladin_aura() {
    let rule = Rule::read(&installed_like());
    let on = Some(Retaliation { flat256: 4 << 8, percent: 250 });
    assert_eq!(active(true, ID, rule, 1), on);
    assert_eq!(active(false, ID, rule, 1), None, "another class");
    assert_eq!(active(true, 98, rule, 1), None, "another aura");
    assert_eq!(active(true, 0, rule, 1), None, "aura off");
    assert_eq!(active(true, ID, None, 1), None, "unrecognized row");
    assert_eq!(active(true, ID, rule, 0), None, "no rank");
}

#[test]
fn thorns_returns_the_stored_physical_percentage() {
    let t = Retaliation { flat256: 0, percent: 250 };
    assert_eq!(t.returned256(1000), 2500);
    assert_eq!(t.returned256(0), 0);
    assert_eq!(Retaliation { flat256: 0, percent: 1010 }.returned256(3), 30);
}

fn registry(hp: i32, physical_resist: i32) -> (UnitRegistry, UnitId) {
    let mut r = UnitRegistry::new();
    let mut kind = UnitKind::blank("zombie1", "");
    kind.hp_range = [hp; 2];
    kind.resist[0] = physical_resist;
    let k = r.add_kind(kind);
    let id = r.spawn(k, [10., 0., 10.], 0.);
    r.set_damage_tables(Some(DamageTables::default()), D2Seed::for_unit(1, id));
    (r, id)
}

#[test]
fn thorns_flat_on_every_attack_and_percent_only_on_a_hit() {
    let t = Retaliation { flat256: 4 << 8, percent: 250 };
    let hp = |r: &UnitRegistry, id| r.unit(id).unwrap().hp256;
    let (mut r, id) = registry(100, 0);
    retaliate(&mut r, id, None, t);
    assert_eq!(hp(&r, id), (100 << 8) - 1024, "a miss: flat only");
    assert_eq!(r.unit(id).unwrap().last_hit_class, Some(HIT_CLASS));
    assert_ne!(r.unit(id).unwrap().mode, UnitMode::GetHit, "soft hit, no get-hit");
    retaliate(&mut r, id, Some(1000), t);
    assert_eq!(hp(&r, id), (100 << 8) - 1024 - 1024 - 2500, "a hit: flat, then 250 %");
    retaliate(&mut r, id, Some(0), t);
    assert_eq!(hp(&r, id), (100 << 8) - 3 * 1024 - 2500, "no physical damage: flat only");
    // Both packets go through the attacker's physical resistance.
    let (mut r, id) = registry(100, 50);
    retaliate(&mut r, id, Some(1000), t);
    assert_eq!(hp(&r, id), (100 << 8) - 512 - 1250);
    // Immune attackers take nothing.
    let (mut r, id) = registry(100, 100);
    retaliate(&mut r, id, Some(1000), t);
    assert_eq!(hp(&r, id), 100 << 8);
}

#[test]
fn thorns_percent_needs_an_attacker_alive_after_the_flat_packet() {
    let t = Retaliation { flat256: 4 << 8, percent: 250 };
    let (mut r, id) = registry(4, 0);
    retaliate(&mut r, id, Some(1000), t);
    assert!(!r.unit(id).unwrap().live());
    assert_eq!(r.paladin_thorns(id, 256, "thorns_percent"), UnitHitResult::NoUnit);
    let (mut r, id) = registry(5, 0);
    retaliate(&mut r, id, Some(1000), t);
    assert!(!r.unit(id).unwrap().live(), "1 life left after the flat packet, the percent packet kills");
}

/// One `hit_thorns` overlay (21) per retaliating attack on a survivor and on a Thorns kill; none when
/// both packets were refused (an attacker already dead).
#[test]
fn thorns_queues_one_hit_overlay_per_attack() {
    use crate::map_cows::companions::death_fx::pending_ids;
    let count = || pending_ids().into_iter().filter(|&x| x == 21).count();
    let t = Retaliation { flat256: 4 << 8, percent: 250 };
    let on = usize::from(hit_overlay_on());
    let (mut r, id) = registry(100, 0);
    let before = count();
    retaliate(&mut r, id, Some(1000), t);
    assert!(r.unit(id).unwrap().live());
    // Parallel tests share the queue, so count at least what this test added.
    assert!(count() >= before + on, "survivor: both packets, one overlay");
    let (mut r, id) = registry(4, 0);
    retaliate(&mut r, id, Some(1000), t);
    assert!(!r.unit(id).unwrap().live());
    assert!(count() >= before + 2 * on, "Thorns kill");
    assert_eq!(r.unit(id).unwrap().last_hit_class, Some(HIT_CLASS));
}

/// The installed rows, when the extracted tables are present: skills.txt 103, the itemstatcost event and states.txt.
#[test]
#[ignore = "reads the installed tables"]
fn installed_thorns_rows() {
    let files = d2r_assets::gamefiles::require();
    let table = |name: &str| crate::map_particles::cast::tsv_rows(&files.read(&format!("data/global/excel/{name}")).unwrap());
    let skills = table("skills.txt");
    let skill = skills.iter().find(|s| int(s, "*Id") == Some(ID as i32)).expect("Thorns row");
    let rule = Rule::read(skill).expect("installed Thorns rule");
    for (rank, flat, percent) in RANKS {
        assert_eq!((rule.flat256(rank), rule.percent(rank)), (flat << 8, percent), "rank {rank}");
    }
    let stats = table("itemstatcost.txt");
    let stat = stats.iter().find(|s| s["Stat"] == "item_attackertakesdamage").unwrap();
    assert_eq!((stat["itemevent1"].as_str(), stat["itemeventfunc1"].as_str()), ("attackedinmelee", "6"));
    assert!(stats.iter().any(|s| s["Stat"] == "thorns_percent"));
    let states = table("states.txt");
    let state = states.iter().find(|s| s["state"] == "thorns").unwrap();
    assert_eq!(
        ["overlay1", "overlay2", "onsound"].map(|k| state.get(k).map(String::as_str).unwrap_or("")),
        ["aura_thorns_front", "aura_thorns_back", "paladin_aura_thorns"]
    );
    install(&skills);
    assert_eq!(BOOK.read().unwrap().rule, Some(rule));
}
