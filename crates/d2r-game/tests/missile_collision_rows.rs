//! Table-driven test on the installed `missiles.txt`, `skills.txt` and `sounds.txt`, read through
//! GameFiles.
//!
//! Needs `D2R_GAME_FILES=<cache dir>` (plus `D2R_CASCLIB` / `D2R_GAME` if they are not found). Without it the
//! test fails. It reads the rows the library depends on and checks four things:
//! * the collision columns;
//! * the hit results;
//! * the HD missile keys;
//! * that every HitSound names a sounds.txt row.
//!
//! The rows may differ in another game version, so a mismatch prints the row and fails. That is a test
//! finding, not a runtime refusal.
//!
//! Run: `cargo test -p d2r-game --test missile_collision_rows -- --nocapture`.
use d2r_game::missile_collision::*;
use d2r_game::skills::Tsv;
use d2r_game::walkability::CollisionGrid;

fn read(rel: &str) -> Vec<u8> {
    d2r_assets::gamefiles::require().read(rel).unwrap_or_else(|e| panic!("{rel}: {}", e.0))
}

fn open_grid(w: u32, h: u32, barrier: Option<(u32, u32)>) -> CollisionGrid {
    let n = (w * h) as usize;
    let mut flags = vec![0u8; n];
    if let Some((x, y)) = barrier {
        flags[(y * w + x) as usize] = 0x4;
    }
    let mut b = b"BMCOL151".to_vec();
    b.extend(w.to_le_bytes());
    b.extend(h.to_le_bytes());
    b.extend(flags);
    b.extend(vec![1u8; n]);
    CollisionGrid::from_bmcol(&b).unwrap()
}

#[test]
fn real_rows() {
    let missiles = read("data/global/excel/missiles.txt");
    let sounds = read("data/global/excel/sounds.txt");
    let skills = read("data/global/excel/skills.txt");
    let (m, snd, sk) = (
        Tsv::parse(&missiles),
        Tsv::parse(&sounds),
        Tsv::parse(&skills),
    );
    let row =
        |n: &str| MissileRow::find(&m, n).unwrap_or_else(|| panic!("missiles.txt has no row {n}"));

    // Every flying skill missile: CollideType 3 (mask 0x184, no WALL), Size 1, ClientCol 1, LastCollide 1.
    let flying = [
        "firebolt",
        "icebolt",
        "iceblast",
        "fireball",
        "glacialspike",
        "frostnova",
        "frozenorb",
        "frozenorbbolt",
        "frozenorbnova",
    ];
    for n in flying {
        let r = row(n);
        eprintln!(
            "{n}: Vel {} Range {} CT {} CK {} Size {} AE {} cHit {} sHit {} Hit '{}' Expl '{}' CltHitSub {:?} HitSub {:?}",
            r.vel,
            r.range,
            r.collide_type,
            r.collide_kill,
            r.size,
            r.always_explode,
            r.clt_hit_func,
            r.srv_hit_func,
            r.hit_sound,
            r.explosion_missile,
            r.clt_hit_sub_missiles,
            r.hit_sub_missiles
        );
        assert_eq!(
            (r.collide_type, r.size, r.client_col, r.last_collide),
            (3, 1, true, true),
            "{n}"
        );
        assert_eq!(
            r.move_test_mask() & mask::WALL,
            0,
            "{n}: walk walls do not stop it"
        );
        assert!(
            !r.town,
            "{n}: no Town flag (the classic server removes it in town rooms)"
        );
    }
    for (n, vel, range, ck) in [
        ("firebolt", 20, 50, true),
        ("icebolt", 12, 50, true),
        ("iceblast", 12, 50, true),
        ("fireball", 20, 50, true),
        ("glacialspike", 16, 40, true),
        ("frostnova", 24, 14, false),
        ("frozenorb", 10, 30, false),
    ] {
        let r = row(n);
        assert_eq!((r.vel, r.range, r.collide_kill), (vel, range, ck), "{n}");
    }

    // Skills -> missile rows.
    let skill = |id: &str| {
        sk.rows
            .iter()
            .find(|r| sk.get(r, "*Id") == id || sk.get(r, "Id") == id)
            .map(|r| {
                (
                    sk.get(r, "srvmissile").to_owned(),
                    sk.get(r, "srvmissilea").to_owned(),
                )
            })
    };
    if let Some((srv, _)) = skill("36") {
        assert_eq!(srv, "firebolt");
    }
    if let Some((_, a)) = skill("44") {
        assert_eq!(a, "frostnova");
    }

    // Approved no-hit ends: no visible impact for Fire Bolt or Ice Bolt at range end.
    for n in ["firebolt", "icebolt", "iceblast"] {
        let h = hit_result(&row(n), EndKind::RangeEnd);
        assert!(
            h.removed && h.owner_stop_end_event && h.explosion.is_none() && h.hit_sound.is_none(),
            "{n}"
        );
    }
    let fo = hit_result(&row("frozenorb"), EndKind::RangeEnd);
    assert_eq!(
        (fo.client_hit_func, fo.server_hit_func),
        (Some(30), Some(29))
    );
    assert_eq!(
        fo.server_hit_sub_missiles.first().map(|s| s.name.as_str()),
        Some("frozenorbnova")
    );

    // Wall hits: explosion row, HD key, hit sound.
    let expect = [
        (
            "firebolt",
            Some("fireexplode"),
            vec![],
            Some("sorceress_firebolt_impact_1"),
        ),
        ("icebolt", Some("iceexplode"), vec![], Some("impact_cold_1")),
        (
            "iceblast",
            Some("freezingarrowexp1"),
            vec![],
            Some("sorceress_iceblast_impact_1"),
        ),
        (
            "fireball",
            Some("explodingarrowexp"),
            vec!["fireexplosion_2"],
            Some("sorceress_fireball_impact_1"),
        ),
        (
            "glacialspike",
            None,
            vec!["freezingarrowexp_1", "freezingarrowexp_2"],
            Some("sorceress_iceblast_impact_1"),
        ),
        ("frostnova", None, vec![], None),
    ];
    for (n, expl, subs, sound) in expect {
        let h = hit_result(&row(n), EndKind::Barrier);
        assert!(h.removed && h.server_hit_func.is_none(), "{n}");
        assert_eq!(h.explosion.as_ref().map(|s| s.name.as_str()), expl, "{n}");
        assert_eq!(
            h.client_hit_sub_missiles
                .iter()
                .map(|s| s.hd_key.as_str())
                .collect::<Vec<_>>(),
            subs,
            "{n}"
        );
        assert_eq!(h.hit_sound.as_deref(), sound, "{n}");
        if let Some(s) = sound {
            assert!(
                snd.rows.iter().any(|r| snd.get(r, "Sound") == s),
                "{n}: sounds.txt has no row {s}"
            );
        }
        if let Some(e) = &h.explosion {
            assert!(
                MissileRow::find(&m, &e.name).is_some_and(|r| r.explosion),
                "{n}: {} is an Explosion row",
                e.name
            );
        }
    }

    // Each real row traced into a missile barrier stops at the centre of the last free cell.
    for n in flying {
        let r = row(n);
        let g = open_grid(128, 3, Some((6, 1)));
        let start = [2 * 65536 + 0x8000, 65536 + 0x8000];
        let c = trace(&g, &r, start, [4096, 0], UnknownPolicy::Block, None);
        eprintln!(
            "{n}: tick {} t {:.2}s pos {:?} end {:?}",
            c.tick,
            c.time_s(),
            c.world(),
            c.end
        );
        match c.end {
            End::Barrier(b) => {
                assert_eq!(b.cell, [6, 1], "{n}");
                assert_eq!(c.pos_q16, [5 * 65536 + 0x8000, 65536 + 0x8000], "{n}");
            }
            End::RangeEnd { .. } => {
                // Only a missile too slow or too short-lived to reach the cell: it must stop short of it.
                assert!(c.pos_q16[0] < 6 * 65536, "{n}");
            }
            End::Unit(_) => unreachable!(),
        }
    }
}

/// The root-free aim equals the float formula of the approved orb port (`trunc(c / l * 4096)`). This test
/// sits in tests/ because src/ takes no roots. It covers every integer vector up to 40 cells and fractional
/// starts like the orb's moving positions.
#[test]
fn aim_matches_orb_port_float_formula() {
    let float = |from: [i64; 2], to: [i64; 2]| -> [i64; 2] {
        let c = [(to[0] - from[0]) as f64, (to[1] - from[1]) as f64];
        let l = (c[0] * c[0] + c[1] * c[1]).sqrt();
        c.map(|v| (v / l * 4096.0).trunc() as i64)
    };
    let mut n = 0;
    for from in [
        [128 * 65536 + 32768, 128 * 65536 + 32768],
        [8_400_017, 8_391_211],
        [3, 65535],
    ] {
        for dx in -40i64..=40 {
            for dy in -40i64..=40 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let to = [
                    ((from[0] >> 16) + dx) * 65536 + 32768,
                    ((from[1] >> 16) + dy) * 65536 + 32768,
                ];
                assert_eq!(
                    aim_to_cell_q12(from, [(from[0] >> 16) + dx, (from[1] >> 16) + dy]),
                    float(from, to),
                    "{from:?} -> {dx},{dy}"
                );
                n += 1;
            }
        }
    }
    assert_eq!(n, 3 * (81 * 81 - 1));
}

/// The unit guards on the installed rows: prints the guard columns and checks that one hit on a hostile
/// monster removes the missile exactly when `hit_result(.., EndKind::Unit)` says so.
#[test]
fn unit_hits_on_real_rows() {
    use d2r_game::missile_unit_hit::*;
    let missiles = read("data/global/excel/missiles.txt");
    let m = Tsv::parse(&missiles);
    let caster = UnitRef {
        kind: UnitType::Player,
        id: 1,
    };
    for n in [
        "firebolt",
        "icebolt",
        "iceblast",
        "fireball",
        "glacialspike",
        "frostnova",
        "frozenorb",
        "frozenorbbolt",
        "frozenorbnova",
    ] {
        let r = MissileRow::find(&m, n).unwrap_or_else(|| panic!("missiles.txt has no row {n}"));
        eprintln!(
            "{n}: CollideKill {} CollideFriend {} LastCollide {} NextHit {} NextDelay {} Pierce {} ToHit {} Explosion {} AlwaysExplode {} sHit {}",
            r.collide_kill,
            r.collide_friend,
            r.last_collide,
            r.next_hit,
            r.next_delay,
            r.pierce,
            r.to_hit,
            r.explosion,
            r.always_explode,
            r.srv_hit_func
        );
        let g = open_grid(128, 9, None);
        let mut units = [TargetUnit::monster(7, [6, 4], 1)];
        let mut t = MissileTracer::new(
            &r,
            [2 * 65536 + 0x8000, 4 * 65536 + 0x8000],
            [4096, 0],
            None,
            UnknownPolicy::Block,
        );
        let mut c = UnitContact::new(&r, &mut units, Some(caster), AlwaysHit);
        let end = fly(&g, &mut t, &mut c);
        let first = c
            .outcomes
            .first()
            .unwrap_or_else(|| panic!("{n}: no unit hit, end {end:?}"));
        eprintln!("{n}: first hit {first:?}; flight end {:?}", end.end);
        assert!(first.guard.is_none(), "{n}");
        assert_eq!(
            first.removed,
            hit_result(&r, EndKind::Unit).removed,
            "{n}: unit outcome and hit_result disagree"
        );
    }
}

/// Glacial Spike freeze inputs (`MISSMODE_SrvHit13` -> `SUNITDMG_ApplyFreezeState`): the installed
/// difficultylevels.txt divisors, the Hell Bovine cold columns and the freeze of a level-1 Glacial Spike.
#[test]
fn glacial_spike_freeze_inputs() {
    use d2r_game::missile_unit_hit::*;
    let (dl, ms, sk, mi) = (
        read("data/global/excel/difficultylevels.txt"),
        read("data/global/excel/monstats.txt"),
        read("data/global/excel/skills.txt"),
        read("data/global/excel/missiles.txt"),
    );
    let (dl, ms, sk, mi) = (Tsv::parse(&dl), Tsv::parse(&ms), Tsv::parse(&sk), Tsv::parse(&mi));
    let int = |t: &Tsv, r: &[String], c: &str| t.get(r, c).trim().parse::<i32>().unwrap_or(0);
    let normal = dl.rows.iter().find(|r| dl.get(r, "Name") == "Normal").expect("difficultylevels.txt Normal");
    let (freeze_div, cold_div) = (int(&dl, normal, "MonsterFreezeDivisor"), int(&dl, normal, "MonsterColdDivisor"));
    for r in &dl.rows {
        println!("difficultylevels {}: MonsterFreezeDivisor {} MonsterColdDivisor {}", dl.get(r, "Name"), dl.get(r, "MonsterFreezeDivisor"), dl.get(r, "MonsterColdDivisor"));
    }
    let cow = ms.rows.iter().find(|r| ms.get(r, "Id") == "hellbovine").expect("monstats hellbovine");
    let t = ColdTarget { cold_effect: int(&ms, cow, "coldeffect"), res_cold: int(&ms, cow, "ResCo"), boss: int(&ms, cow, "boss") == 1, uninterruptable: false };
    let gs = sk.rows.iter().find(|r| sk.get(r, "skill") == "Glacial Spike").expect("skills Glacial Spike");
    let params: [i32; 8] = std::array::from_fn(|k| int(&sk, gs, &format!("Param{}", k + 1)));
    let row = mi.rows.iter().find(|r| mi.get(r, "Missile") == "glacialspike").expect("missiles glacialspike");
    assert_eq!(mi.get(row, "EType"), "frze", "glacialspike EType");
    let len = srv_hit13_length(int(&mi, row, "sHitPar2"), eval_skill_calc(sk.get(gs, "auralencalc"), &params, 1, &|s| (s == "Blizzard").then_some(1)));
    let out = freeze_outcome(length_after_cold_resist(len.clone().unwrap_or(0), t.res_cold), &t, freeze_div, cold_div);
    println!("glacial spike level 1 (Blizzard blvl 1): length {len:?}; hellbovine {t:?}; Normal divisors freeze {freeze_div} cold {cold_div}; outcome {out:?}");
    assert_eq!(len, Ok(51));
    assert!(freeze_div > 0 && cold_div > 0);
    assert_eq!(out, ColdOutcome::Freeze { frames: 51 / freeze_div });
}

/// The chill / freeze lengths of the generic cold missiles at level 1 from the installed skills.txt and
/// missiles.txt (`MISSILE_CalculateDamageData` + the missiles.txt damage function), and the Hell Bovine outcome.
#[test]
fn generic_cold_missile_lengths() {
    use d2r_game::missile_collision::MissileRow;
    use d2r_game::missile_unit_hit::*;
    let (dl, ms, sk, mi) = (
        read("data/global/excel/difficultylevels.txt"),
        read("data/global/excel/monstats.txt"),
        read("data/global/excel/skills.txt"),
        read("data/global/excel/missiles.txt"),
    );
    let (dl, ms, sk, mi) = (Tsv::parse(&dl), Tsv::parse(&ms), Tsv::parse(&sk), Tsv::parse(&mi));
    let int = |t: &Tsv, r: &[String], c: &str| t.get(r, c).trim().parse::<i32>().unwrap_or(0);
    let normal = dl.rows.iter().find(|r| dl.get(r, "Name") == "Normal").expect("difficultylevels.txt Normal");
    let (freeze_div, cold_div) = (int(&dl, normal, "MonsterFreezeDivisor"), int(&dl, normal, "MonsterColdDivisor"));
    let cow = ms.rows.iter().find(|r| ms.get(r, "Id") == "hellbovine").expect("monstats hellbovine");
    let t = ColdTarget { cold_effect: int(&ms, cow, "coldeffect"), res_cold: int(&ms, cow, "ResCo"), boss: int(&ms, cow, "boss") == 1, uninterruptable: false };
    let table = skill_cold_table(&sk, 1, &|_| Some(1));
    let want = [
        ("icebolt", (150, 0)),
        ("frostnova", (200, 0)),
        ("iceblast", (0, 82)),
        ("blizzard1", (100, 0)),
        ("blizzard2", (100, 0)),
        ("blizzard3", (100, 0)),
        ("frozenorbbolt", (200, 0)),
        ("frozenorbnova", (200, 0)),
        ("glacialspike", (0, 0)),
        ("firebolt", (0, 0)),
    ];
    for (name, lens) in want {
        let row = MissileRow::find(&mi, name).expect(name);
        let got = row_cold_lengths(&row, &table, 1);
        let (cold, frz) = got.clone().unwrap_or((0, 0));
        let chill = cold_outcome(length_after_cold_resist(cold, t.res_cold), &t, cold_div);
        let freeze = freeze_outcome(length_after_cold_resist(frz, t.res_cold), &t, freeze_div, cold_div);
        println!("{name}: Skill {:?} pSrvDmgFunc {} -> (cold, freeze) {got:?}; hellbovine Normal chill {chill:?} freeze {freeze:?}", row.skill, row.srv_dmg_func);
        assert_eq!(got, Ok(lens), "{name}");
    }
}

/// The CollideType move-mask gate of the unit find on the installed rows, all in one run.
/// * `impfireball` (CollideType 6) flies through a hostile player and a hostile monster with no unit contact and
///   ends at its Range (the Bestiary Imp Fireball route);
/// * `succubusmiss` (CollideType 3) hits a hostile player, and a hostile monster receiver (the Bestiary positive);
/// * census: every installed row with a size of 1-3 finds exactly the unit types its CollideType takes.
#[test]
fn unitmask_installed_rows() {
    use d2r_game::missile_unit_hit::*;
    let missiles = read("data/global/excel/missiles.txt");
    let m = Tsv::parse(&missiles);
    let owner = UnitRef { kind: UnitType::Monster, id: 0 };
    let hostile_player = |cell| TargetUnit { hostile_to_owner: true, ..TargetUnit::player(7, cell) };
    let flight = |r: &MissileRow, units: &mut [TargetUnit]| {
        let g = open_grid(256, 9, None);
        let mut t = MissileTracer::new(r, [2 * 65536 + 0x8000, 4 * 65536 + 0x8000], [4096, 0], None, UnknownPolicy::Block);
        let mut c = UnitContact::new(r, units, Some(owner), AlwaysHit);
        let end = fly(&g, &mut t, &mut c);
        (end, c.outcomes)
    };
    let imp = MissileRow::find(&m, "impfireball").expect("missiles.txt has no impfireball");
    println!("impfireball: CollideType {} Size {} Vel {} Range {} AlwaysExplode {}", imp.collide_type, imp.size, imp.vel, imp.range, imp.always_explode);
    assert_eq!(imp.collide_type, 6);
    let mut units = [hostile_player([8, 4]), TargetUnit::monster(8, [12, 4], 2), TargetUnit::monster(9, [16, 4], 3)];
    let (end, outcomes) = flight(&imp, &mut units);
    println!("impfireball: end {:?}, unit outcomes {}", end.end, outcomes.len());
    assert!(outcomes.is_empty(), "impfireball: {outcomes:?}");
    assert!(matches!(end.end, End::RangeEnd { .. }), "impfireball: {:?}", end.end);

    let succ = MissileRow::find(&m, "succubusmiss").expect("missiles.txt has no succubusmiss");
    println!("succubusmiss: CollideType {} Size {} CollideKill {} LastCollide {}", succ.collide_type, succ.size, succ.collide_kill, succ.last_collide);
    assert_eq!(succ.collide_type, 3);
    let mut units = [hostile_player([8, 4])];
    let (end, outcomes) = flight(&succ, &mut units);
    println!("succubusmiss vs player: end {:?}, first {:?}", end.end, outcomes.first());
    assert_eq!(outcomes.first().map(|o| (o.unit.id, o.guard)), Some((7, None)));
    let mut units = [TargetUnit::monster(8, [8, 4], 2)];
    let (end, outcomes) = flight(&succ, &mut units);
    println!("succubusmiss vs hostile monster receiver: end {:?}, first {:?}", end.end, outcomes.first());
    assert_eq!(outcomes.first().map(|o| (o.unit.id, o.guard)), Some((8, None)));

    // Census. The owner is a monster (id 0); targets are hostile and stand on the tested cell.
    let mut per_type = std::collections::BTreeMap::<u8, (u32, u32, u32)>::new();
    let mut skipped_size = 0;
    for row in &m.rows {
        let r = MissileRow::from_tsv(&m, row);
        if !(1..=3).contains(&r.size) {
            skipped_size += 1;
            continue;
        }
        let st = MissileUnitState::new(&r, Some(owner));
        let at = [10, 10];
        let p = [hostile_player(at)];
        let mon = [TargetUnit::monster(8, at, 2)];
        let good = TargetUnit { good_alignment: true, ..TargetUnit::monster(9, at, 2) };
        let got = (
            find_target(&r, &st, &p, at, r.size, 0).is_some(),
            find_target(&r, &st, &mon, at, r.size, 0).is_some(),
            find_target(&r, &st, std::slice::from_ref(&good), at, r.size, 0).is_some(),
            find_target(&r, &st, &[good.clone(), hostile_player([10, 11])], at, r.size, 0),
        );
        let want = match r.collide_type {
            1 => (true, false, false, Some(0)),
            2 | 5 => (false, true, true, Some(0)),
            3 | 8 => (true, true, true, Some(0)),
            _ => (false, false, false, None),
        };
        assert_eq!(got, want, "{} CollideType {}", r.name, r.collide_type);
        let e = per_type.entry(r.collide_type).or_default();
        e.0 += 1;
        e.1 += u32::from(got.0);
        e.2 += u32::from(got.1);
    }
    println!("census (CollideType: rows, player finds, monster finds): {per_type:?}; rows with Size outside 1-3: {skipped_size}");
}
