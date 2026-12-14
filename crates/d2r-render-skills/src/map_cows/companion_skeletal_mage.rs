use super::{BTreeMap, Tsv};

#[derive(Default)]
pub(super) struct CorpseElements(BTreeMap<String, u8>);

impl CorpseElements {
    pub(super) fn read(read: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Self {
        let table = |p: &str| read(&format!("data/global/excel/{p}.txt")).map(|b| Tsv::parse(&b));
        match (table("monstats"), table("montype")) {
            (Ok(mons), Ok(types)) => Self::from_tables(&mons, &types),
            _ => Self::default(),
        }
    }

    fn from_tables(mons: &Tsv, types: &Tsv) -> Self {
        let typed: BTreeMap<_, _> = types
            .rows
            .iter()
            .filter_map(|r| {
                let variant = match types.get(r, "element") {
                    "pois" => 0,
                    "cold" => 1,
                    "fire" => 2,
                    "ltng" => 3,
                    _ => return None,
                };
                Some((types.get(r, "type"), variant))
            })
            .collect();
        Self(
            mons.rows
                .iter()
                .filter_map(|r| {
                    Some((
                        mons.get(r, "Id").to_owned(),
                        *typed.get(mons.get(r, "MonType"))?,
                    ))
                })
                .collect(),
        )
    }

    pub(super) fn get(&self, monstats: &str) -> Option<u8> {
        self.0.get(monstats).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::CorpseElements;
    use crate::{corpse, map_monster_missile as missile, map_monsters as monsters};
    use d2r_game::walkability::CollisionGrid;

    #[test]
    #[ignore = "requires installed corpse, mage, animations and all four missile assets"]
    fn installed_skeletal_mage_corpse_owner_seed_and_original_attack() {
        let files = d2r_assets::gamefiles::require();
        let read = |p: &str| files.read(p).map_err(|e| e.to_string());
        let excel = |s: &str| read(&format!("data/global/excel/{s}.txt")).unwrap();
        let mon = excel("monstats");
        let ext = excel("monstats2");
        let skills = excel("skills");
        let missiles = excel("missiles");
        let dirs =
            serde_json::from_slice(&read("data/hd/character/monsters.json").unwrap()).unwrap();
        let spec = specs(
            &Tsv::parse(&skills),
            &Tsv::parse(&mon),
            &Tsv::parse(&excel("pettype")),
            &Tsv::parse(&missiles),
            &dirs,
            4,
        )
        .into_iter()
        .find(|s| s.skill == 80)
        .unwrap();
        let kind = holy_fire::installed_actor(&read, &spec, &mon, &ext);
        let entity = read("data/hd/character/enemy/necromage.json").unwrap();
        let body = raise_skeleton::body_definition(&kind, &entity, 0).unwrap();
        assert!(
            body.models
                .iter()
                .any(|m| m.part == "head" && m.variant == "lit")
        );
        assert!(
            !body
                .models
                .iter()
                .any(|m| matches!(m.part.as_str(), "special1" | "special2"))
        );
        let (ranked, _) = crate::map_cows::KindActors::load_tier(&read, kind.clone(), 4).unwrap();
        mage_wrists::check_installed(&read, &ranked.set);
        let (idle, _) = ranked.set.skin("attack1", 0.).unwrap();
        let (contact, _) = ranked.set.skin("attack1", kind.hit_seconds("attack1").unwrap()).unwrap();
        assert!(!contact.is_empty() && contact != idle);
        let typed = CorpseElements::from_tables(
            &Tsv::parse(b"Id\tMonType\na\tp\nb\tc\nc\tf\nd\tl\ne\tu"),
            &Tsv::parse(b"type\telement\np\tpois\nc\tcold\nf\tfire\nl\tltng\nu\tmag"),
        );
        assert_eq!(
            ["a", "b", "c", "d", "e", "missing"].map(|k| typed.get(k)),
            [Some(0), Some(1), Some(2), Some(3), None, None]
        );
        let at = [40., 0., 40.];
        let grid = CollisionGrid {
            width: 80,
            height: 80,
            flags: vec![0; 6400],
            known: vec![1; 6400],
            sha256: String::new(),
        };
        let mut losses = Vec::new();
        for variant in 0..4 {
            let seed = (0..10000)
                .find(|&n| D2Seed::for_unit(n, 0).roll_limited(4) == variant)
                .unwrap();
            let mut roster = Roster::new(vec![spec.clone()], seed);
            roster.load_revives(&read, 4);
            assert!(
                roster.mage_elements.0.is_empty(),
                "installed MonType.element rows changed"
            );
            roster.set_owner_skeleton_mastery_rank(4);
            roster.register(kind.clone());
            let mut enemies = UnitRegistry::new();
            let fallen = monsters::kind_from_tables(
                UnitKind::blank("fallen1", "fallen1"),
                &String::from_utf8_lossy(&mon),
                &String::from_utf8_lossy(&ext),
            )
            .0;
            let k = enemies.add_kind(fallen);
            let donor = enemies.spawn(k, at, 0.);
            enemies.kill(donor, "Attack", None);
            enemies.set_mode(donor, Mode::Dead);
            let handle = corpse::handle_for(&enemies, 80, donor).unwrap();
            let before = roster.skeleton_owner_seed;
            assert!(!corpse::consume_if(&mut enemies, 80, handle, |u| roster
                .spawn_with_donor_if(80, at, Some(&u.monstats), &grid, |_| false)
                .is_ok()));
            assert_eq!(
                (roster.skeleton_owner_seed.lo, roster.skeleton_owner_seed.hi),
                (before.lo, before.hi)
            );
            assert!(corpse::consume_if(&mut enemies, 80, handle, |u| roster
                .spawn_with_donor_if(80, u.pos, Some(&u.monstats), &grid, |_| true)
                .is_ok()));
            assert!(corpse::resolve(&enemies, 80, handle).is_none());
            let id = roster.pets[0].id;
            let u = roster.actors.unit(id).unwrap();
            assert_eq!(raise_skeleton::body_tier(u), ranked.body_tier);
            assert_eq!([u.components[11], u.components[12]], [variant as u8; 2]);
            assert_eq!(
                (u.components[0], u.components[3], u.components[4]),
                (1, 1, 1)
            );
            let mut hostile = UnitKind::blank("brute1", "brute");
            hostile.corpse.hostile = true;
            hostile.hp_range = [512; 2];
            let k = enemies.add_kind(hostile);
            let target = enemies.spawn(k, [52., 0., 40.], 0.);
            enemies.set_damage_tables(
                Some(
                    monsters::damage_tables(
                        &String::from_utf8_lossy(&skills),
                        &String::from_utf8_lossy(&missiles),
                        None,
                        4,
                    )
                    .unwrap(),
                ),
                D2Seed::for_unit(13, 1),
            );
            roster.actors.set_mode(id, Mode::Attack1);
            roster.pets[0].target = Some(target);
            let before = enemies.unit(target).unwrap().hp256;
            missile::take_launches();
            roster.tick(
                &mut enemies,
                &grid,
                at,
                kind.hit_seconds("attack1").unwrap() + 0.001,
                false,
                &|_, _| Some(0.),
                &mut SupportFrame::default(),
            );
            let launched = missile::take_launches();
            assert_eq!(launched.len(), 1);
            assert_eq!(launched[0].missile, format!("necromage{}", variant + 1));
            let mut flight = roster.flights.pop().unwrap();
            assert!((0..100).any(|_| !flight.tick(0.04, &grid, &mut enemies)));
            let loss = before - enemies.unit(target).unwrap().hp256;
            assert!(loss > 0);
            losses.push(loss);
            roster
                .mage_elements
                .0
                .insert("fallen1".into(), (3 - variant) as u8);
            let before = roster.skeleton_owner_seed;
            let forced = roster
                .spawn_with_donor_if(80, at, Some("fallen1"), &grid, |_| true)
                .unwrap()
                & !FRIENDLY_BIT;
            assert_eq!(
                roster.actors.unit(forced).unwrap().components[11],
                (3 - variant) as u8
            );
            assert_eq!(
                (roster.skeleton_owner_seed.lo, roster.skeleton_owner_seed.hi),
                (before.lo, before.hi)
            );
        }
        println!("Raised mage source A1 contact loss (poison/cold/fire/lightning) Q8 {losses:?}");
    }
}
