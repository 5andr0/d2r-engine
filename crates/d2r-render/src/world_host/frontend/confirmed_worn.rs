//! Use confirmed local item identity only to disambiguate a decoded component.
//! The caller owns validation of the save, class, active set and equipment state.
use super::specs::Row;
use crate::classes::HeroClass;
use crate::frontend_hero::gfx::{
    Appearance, Items, decode_appearance, spec_from_appearance,
};
use crate::frontend_hero::{FrontendHero, resolve_hero};
use d2r_assets::source::{AssetSource, ExtractedFolder};

type Worn = [(String, String)];

fn refine(
    items: &Items,
    gfx: &[u8; 11],
    worn: &Worn,
    decoded: &Appearance,
) -> Appearance {
    let mut result = decoded.clone();
    if worn.is_empty() || !crate::equip::own_unit_on() {
        return result;
    }

    // Only canonical, unambiguous body positions. Re-encode together so the
    // left weapon of a pair follows the installed dual-wield rule. Never derive
    // armor, pose or the contents of a missing slot from this list.
    let mut confirmed = Vec::new();
    for loc in ["head", "rarm", "larm"] {
        let mut matches = worn.iter().filter(|(_, l)| l == loc);
        let Some(pair) = matches.next() else { continue };
        if matches.next().is_some() {
            continue;
        }
        let Ok(row) = items.row(&pair.0) else {
            continue;
        };
        let is = |kind| items.types.is(&row.type_code, kind);
        if match loc {
            "head" => is("helm") && !is("circ"),
            "rarm" | "larm" => is("weap") || is("shld"),
            _ => false,
        } {
            confirmed.push(pair.clone());
        }
    }
    let Ok(encoded) = items.worn_components(&confirmed) else {
        return result;
    };
    let is_weap_at = |target_loc: &str| {
        confirmed.iter().any(|(c, l)| {
            l == target_loc
                && items.row(c).is_ok_and(|r| items.types.is(&r.type_code, "weap"))
        })
    };
    let dual_wield = is_weap_at("rarm") && is_weap_at("larm");
    for pair in &confirmed {
        let (code, loc) = pair;
        let Ok(row) = items.row(code) else { continue };
        let slot = match loc.as_str() {
            "head" => 0,
            "rarm" | "larm" if items.types.is(&row.type_code, "shld") => 7,
            "rarm" | "larm" if items.types.is(&row.type_code, "weap") => {
                // Match `Items::worn_components`: a lone weapon in `larm` (such as a Sorceress's
                // two-handed sword equipped in the left-arm slot) mounts in RIGHT_HAND (5), while
                // weapons outside 1hs/1ht/ht1 with an explicit component (bows) keep their own slot.
                let own = row
                    .component
                    .filter(|c| matches!(c, 5 | 6))
                    .filter(|_| !matches!(row.wclass.as_str(), "1hs" | "1ht" | "ht1"));
                match own {
                    Some(c) => usize::from(c),
                    None if loc == "larm" && dual_wield => 6,
                    None => 5,
                }
            }
            _ => continue,
        };
        if encoded[slot] != gfx[slot] || items.component_index(code) != Ok(gfx[slot]) {
            continue;
        }

        // The world helper searches both hands by unit. Copy back ONLY the
        // confirmed slot, even if the other hand has the very same gfx byte.
        let mut candidate = decoded.clone();
        crate::equip::own_units(items, std::slice::from_ref(pair), &mut candidate);
        if slot == 0 {
            result.head = candidate.head;
        } else {
            for ((at, unit), (_, own)) in result.held.iter_mut().zip(candidate.held) {
                if *at == slot as u32 {
                    *unit = own;
                }
            }
        }
    }
    result
}

fn build(
    source: &mut ExtractedFolder,
    classes: &[HeroClass],
    class: &str,
    appearance: &Appearance,
    original: &Appearance,
    shot: &str,
) -> Result<FrontendHero, String> {
    let spec = spec_from_appearance(class, appearance);
    let mut hero = resolve_hero(source, classes, &spec)?;
    let head = appearance
        .head
        .as_deref()
        .filter(|_| crate::equip::helm_on());
    for note in crate::equip::dress(source, &mut hero, head) {
        println!("FRONTEND {shot}: {note}");
    }
    if appearance != original {
        if head.is_some()
            && appearance.head != original.head
            && !hero.items.iter().any(|i| i.slot == 0)
        {
            return Err("unavailable confirmed helm".into());
        }
        // Check the actual LOD paths from the definition, including dropped
        // item models. A missing replacement must not fail the whole roster.
        for item in &hero.items {
            let changed = if item.slot == 0 {
                appearance.head != original.head
            } else {
                !original
                    .held
                    .iter()
                    .any(|(s, u)| *s == item.slot && u == &item.unit)
            };
            if changed {
                for path in &item.models {
                    let bytes = source.read(path).map_err(|e| format!("{path}: {e}"))?;
                    if bytes.bytes().is_empty() {
                        return Err(format!("empty model {path}"));
                    }
                }
            }
        }
    }
    Ok(hero)
}

pub(super) fn resolve(
    source: &mut ExtractedFolder,
    classes: &[HeroClass],
    items: &Items,
    row: &Row<'_>,
) -> Result<FrontendHero, String> {
    let (shot, class, gfx, colors, worn) = row;
    let original = decode_appearance(items, class, gfx).map_err(|e| format!("{shot}: {e}"))?;
    let worn = if *gfx == [0xff; 11] { &[][..] } else { *worn };
    let mut a = refine(items, gfx, worn, &original);
    let mut hero = match build(source, classes, class, &a, &original, shot) {
        Ok(hero) => hero,
        Err(e) if a != original => {
            println!("FRONTEND {shot}: confirmed model unavailable ({e}), retaining header");
            a = original;
            build(source, classes, class, &a, &a, shot)?
        }
        Err(e) => return Err(e),
    };
    hero.colors = *colors;
    if !worn.is_empty() && shot.starts_with("select-") {
        super::necromancer_trophy::select_trophy(source, items, gfx, worn, &mut hero);
    }
    println!(
        "FRONTEND {shot} ({class}): components {gfx:02x?} colors {colors:02x?} -> parts {:?} family {} held {:?} head {:?}",
        a.variants, a.family, a.held, a.head
    );
    Ok(hero)
}

#[cfg(test)]
mod tests {
    use super::super::specs::{
        LiveColored, stage_specs_lobby_colored, stage_specs_lobby_confirmed,
    };
    use super::*;

    fn pair(code: &str, loc: &str) -> (String, String) {
        (code.into(), loc.into())
    }

    #[test]
    fn only_a_proven_existing_slot_changes() {
        let mut items = Items::from_texts(
            "code\tequiv1\tequiv2\nweap\t\t\n",
            ["code\ttype\talternategfx\twclass\none\tweap\tone\t1hs\ntwo\tweap\tone\t1hs\nnew\tweap\tnew\t1hs\n",
             "code\ttype\n", "code\ttype\n"],
            "class\tbaseWClass\nBarbarian\thth\n",
            br#"[{"one":{"asset":"a"}},{"two":{"asset":"b"}},{"new":{"asset":"c"}}]"#,
        ).unwrap();
        let gfx = items
            .worn_components(&[pair("one", "rarm"), pair("one", "larm")])
            .unwrap();
        let base = decode_appearance(&items, "Barbarian", &gfx).unwrap();
        assert_eq!(base.held.len(), 2);
        let mut expected = base.clone();
        expected.held[0].1 = items.unit_path("two").unwrap();
        assert_eq!(
            refine(&items, &gfx, &[pair("two", "rarm")], &base),
            expected
        );
        for bad in [
            vec![],
            vec![pair("two", "head")],
            vec![pair("two", "tors")],
            vec![pair("new", "rarm")],
            vec![pair("bad", "rarm")],
            vec![pair("two", "rarm"), pair("one", "rarm")],
        ] {
            assert_eq!(refine(&items, &gfx, &bad, &base), base);
        }
        let blank = [0xff; 11];
        let bare = decode_appearance(&items, "Barbarian", &blank).unwrap();
        assert_eq!(refine(&items, &blank, &[pair("two", "rarm")], &bare), bare);
        items.assets.remove("two");
        assert_eq!(refine(&items, &gfx, &[pair("two", "rarm")], &base), base);
    }

    #[test]
    fn sorceress_two_handed_sword_refines_in_either_arm_slot() {
        let items = Items::from_texts(
            "code\tequiv1\tequiv2\nweap\t\t\nswor\tweap\t\n",
            [
                "code\ttype\talternategfx\twclass\t2handed\t1or2handed\t2handedwclass\tcomponent\n\
                 2hs\tswor\tclm\t1hs\t1\t1\t2hs\t5\n\
                 clm\tswor\tclm\t1hs\t1\t1\t2hs\t5\n\
                 bsw\tswor\tclm\t1hs\t1\t1\t2hs\t5\n",
                "code\ttype\n",
                "code\ttype\n",
            ],
            "class\tbaseWClass\nSorceress\thth\n",
            br#"[{"2hs":{"asset":"sword/two_handed_sword"}},{"clm":{"asset":"sword/claymore"}},{"bsw":{"asset":"sword/bastard_sword"}}]"#,
        )
        .unwrap();
        for (code, loc) in [("2hs", "rarm"), ("2hs", "larm"), ("bsw", "rarm"), ("bsw", "larm")] {
            let worn = [pair(code, loc)];
            let gfx = items.worn_components(&worn).unwrap();
            let base = decode_appearance(&items, "Sorceress", &gfx).unwrap();
            assert_eq!(base.family, "2hs", "{code} in {loc} must resolve to 2hs family");
            assert_eq!(base.held.len(), 1, "{code} in {loc} must produce one held slot");
            assert_eq!(base.held[0].0, 5, "{code} in {loc} must mount in right-hand slot 5");
            let refined = refine(&items, &gfx, &worn, &base);
            assert_eq!(
                refined.held,
                vec![(5, items.unit_path(code).unwrap())],
                "{code} in {loc} must refine to its own sword unit"
            );
        }
    }

    #[test]
    fn installed_confirmed_worn_select_and_lobby() {
        let root = d2r_assets::gamefiles::require().mirror();
        let mut source = ExtractedFolder::new(root).unwrap();
        let items = Items::load(&mut source).unwrap();
        let cases = [
            ("Sorceress", 0, "uap", "oba", "uit", 5),
            ("Sorceress", 1, "uap", "oba", "uit", 5),
            ("Druid", 0, "dra", "fla", "uit", 0),
            ("Paladin", 0, "uap", "7cr", "pa9", 7),
        ];
        let mut live: Vec<LiveColored> = Vec::new();
        let mut confirmed = Vec::new();
        let mut expected = Vec::new();
        for (i, (class, act, head, right, left, slot)) in cases.into_iter().enumerate() {
            let equipment = [
                pair(head, "head"),
                pair("utp", "tors"),
                pair(right, "rarm"),
                pair(left, "larm"),
            ];
            let gfx = items.worn_components(&equipment).unwrap();
            let mut colors = [0xff; 11];
            if slot != 0 {
                colors[0] = 0x4d;
            }
            let target = match slot {
                0 => 0,
                5 => 2,
                _ => 3,
            };
            let (own, loc) = &equipment[target];
            let fallback = items.component_code(gfx[slot]).unwrap().unwrap();
            let own_unit = items.unit_path(own).unwrap();
            let base_unit = items.unit_path(fallback).unwrap();
            assert_ne!(own_unit, base_unit);
            let mut same_bytes = equipment.clone();
            same_bytes[target] = pair(fallback, loc);
            assert_eq!(items.worn_components(&same_bytes).unwrap(), gfx);
            let original = decode_appearance(&items, class, &gfx).unwrap();
            assert_eq!(refine(&items, &gfx, &same_bytes, &original), original);
            // Supply a single proven slot. All other equipment comes from the header.
            confirmed.push(vec![equipment[target].clone()]);
            expected.push((slot as u32, own_unit, base_unit));
            live.push((format!("hero{i}"), class.into(), gfx, colors, vec![], act));
        }

        let (stages, shots) =
            stage_specs_lobby_confirmed(root, true, false, true, &live, &confirmed).unwrap();
        let (plain, plain_shots) =
            stage_specs_lobby_colored(root, true, false, true, Some(&live)).unwrap();
        assert_eq!(shots, plain_shots);
        assert_eq!(shots.len(), cases.len() * 2);
        for (i, (slot, own_unit, base_unit)) in expected.iter().enumerate() {
            for prefix in ["select", "lobby"] {
                let key = format!("{prefix}-hero{i}");
                let (_, scene, actor) = shots.iter().find(|s| s.0 == key).unwrap();
                let hero = &stages[*scene].heroes[actor.unwrap()].hero;
                let base = &plain[*scene].heroes[actor.unwrap()].hero;
                assert_eq!(hero.class, base.class);
                assert_eq!(hero.variants, base.variants);
                assert_eq!(hero.family, base.family);
                assert_eq!(hero.clip, base.clip);
                assert_eq!(hero.colors, live[i].3);
                assert_eq!(hero.items.len(), base.items.len());
                assert!(hero.items.iter().any(|item| item.slot == *slot));
                for (item, original) in hero.items.iter().zip(&base.items) {
                    assert_eq!((item.slot, item.socket), (original.slot, original.socket));
                    if item.slot == *slot {
                        assert_eq!(&item.unit, own_unit);
                        assert_eq!(&original.unit, base_unit);
                        assert_ne!(item.models, original.models);
                    } else {
                        assert_eq!(item.unit, original.unit);
                        assert_eq!(item.models, original.models);
                        assert_eq!(item.local, original.local);
                    }
                }
            }
        }

        // A wrong-length side list is never applied, even to its leading rows.
        let (unpaired, _) =
            stage_specs_lobby_confirmed(root, true, false, true, &live, &confirmed[..1])
                .unwrap();
        for (stage, original) in unpaired.iter().zip(&plain) {
            for (here, before) in stage.heroes.iter().zip(&original.heroes) {
                let units = |h: &FrontendHero| {
                    h.items.iter().map(|i| i.unit.clone()).collect::<Vec<_>>()
                };
                assert_eq!(units(&here.hero), units(&before.hero));
            }
        }

        // A missing model must fall back locally, even for an otherwise valid row.
        let mut unavailable = items.clone();
        unavailable
            .assets
            .insert("oba".into(), "missing/test_item".into());
        let classes = crate::classes::hero_classes(&mut source).unwrap();
        let row: Row<'_> = (
            "select-test".into(),
            "Sorceress",
            live[0].2,
            live[0].3,
            &confirmed[0],
        );
        let hero = resolve(&mut source, &classes, &unavailable, &row).unwrap();
        assert!(
            hero.items
                .iter()
                .any(|item| item.slot == 5 && item.unit == expected[0].2)
        );
    }
}
