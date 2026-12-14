use super::*;
use crate::classfx::{Read, paladin_aura_sound, select_aura};
use crate::map_player_hit::{HitTables, PlayerHits};

pub(crate) fn player(read: Read) {
    let sounds = super::super::tsv_rows(&read("data/global/excel/sounds.txt").unwrap());
    let old_rank = BOOK.read().unwrap().rank;
    let mut tables = HitTables::default();
    tables.chars.vitality = 1000;
    let mut hero = PlayerHits::new(tables, 1, 0);
    set_paladin(true);
    for (rank, pct, cap) in [
        (1, 52, 76),
        (2, 66, 77),
        (3, 76, 78),
        (4, 85, 79),
        (20, 131, 95),
        (60, 150, 95),
    ] {
        BOOK.write().unwrap().rank = rank;
        for (id, raw_name, sound) in [
            (105, "cold", "paladin_aura_resistcold"),
            (110, "ltng", "paladin_aura_resistlightning"),
        ] {
            select_aura(None);
            let rule = rule(id).unwrap();
            let passive = rule.bonus(rank, rank, false);
            assert_eq!(passive.resistance, 0);
            assert_eq!(passive.max_bonus, rank.min(20) / 2);
            assert_eq!(passive.effective(90), 75 + rank.min(20) / 2);
            assert_eq!(rule.bonus(rank, 1, true).max_bonus, 1);
            assert_eq!(select_aura(Some(id)), Some(id));
            let stats = player_stats();
            let (active, other) = if id == 105 {
                (stats.cold, stats.lightning)
            } else {
                (stats.lightning, stats.cold)
            };
            assert_eq!((active.resistance, active.effective(100)), (pct, cap));
            assert_eq!(other, passive);
            assert_eq!(select_aura(Some(id)), None);
            // A mixed projectile contains physical, both tested elements, fire and magic.
            let parts = ["cold", "ltng", "fire", "mag"].map(|etype| ElemPart {
                etype: etype.into(),
                dmg256: 1000,
                len: 25,
            });
            let before = hero.life256;
            let hit = hero
                .missile_end(1, "test", "test", 1, 4500, parts.to_vec())
                .unwrap();
            assert_eq!(before - hero.life256, hit.damage256);
            assert_eq!(hit.physical256, 500);
            assert_eq!(hit.damage256, 4500 - 10 * pct.min(cap));
            let mut reduced = parts.clone();
            stats.apply(&mut reduced);
            let cold_frames = if id == 105 {
                25 * (100 - pct.min(cap)) / 100
            } else {
                25
            };
            assert_eq!(reduced[0].len, cold_frames);
            if rank == 1 {
                let combined = [1, 2].map(|dmg256| ElemPart {
                    etype: raw_name.into(),
                    dmg256,
                    len: 0,
                });
                let hit = hero
                    .missile_end(1, "test", "test", 1, 3, combined.to_vec())
                    .unwrap();
                assert_eq!(hit.damage256, 1, "round the combined channel once");
                let cue = paladin_aura_sound(id).unwrap();
                assert_eq!(cue, sound);
                let by_name = |name: &str| sounds.iter().find(|r| r["Sound"] == name).unwrap();
                let hd = by_name(&by_name(&cue)["Redirect"]);
                assert_eq!(hd["Loop"], "0");
                let file = hd["FileName"].replace('\\', "/");
                let bytes = read(&format!("data/hd/global/sfx/{file}")).unwrap();
                assert!(bytes.starts_with(b"fLaC"));
            }
            set_paladin(false);
            let hit = hero
                .missile_end(
                    1,
                    "test",
                    "test",
                    1,
                    1000,
                    vec![ElemPart {
                        etype: raw_name.into(),
                        dmg256: 1000,
                        len: 0,
                    }],
                )
                .unwrap();
            assert_eq!(hit.damage256, 1000);
            assert_eq!(player_stats().cold, Bonus::default());
            set_paladin(true);
        }
    }
    select_aura(None);
    set_paladin(false);
    BOOK.write().unwrap().rank = old_rank;
    println!(
        "Paladin 105 and 110: active, passive, hard/effective rank split, mixed incoming blows, class exit, and both original HD audio files verified"
    );
}
