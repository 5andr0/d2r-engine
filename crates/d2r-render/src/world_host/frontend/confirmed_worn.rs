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
    if !shot.starts_with("create-") {
        if !worn.is_empty() {
            super::necromancer_trophy::select_trophy(source, items, gfx, worn, &mut hero);
        }
        super::necromancer_trophy::select_grimoire(source, items, gfx, worn, &mut hero);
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
    fn all_eight_classes_equipment_handedness_armor_tiers_and_colors() {
        use crate::frontend_hero::gfx::{decode_statstring_color, decode_statstring_colors};

        let items = Items::from_texts(
            "code\tequiv1\tequiv2\n\
             weap\t\t\n\
             mele\tweap\t\n\
             miss\tweap\t\n\
             swor\tmele\t\n\
             knif\tmele\t\n\
             jave\tweap\t\n\
             h2h\tmele\t\n\
             staf\tmele\t\n\
             spea\tmele\t\n\
             bow\tmiss\t\n\
             xbow\tmiss\t\n\
             wand\tmele\t\n\
             orb\tweap\t\n\
             armo\t\t\n\
             tors\tarmo\t\n\
             helm\tarmo\t\n\
             circ\thelm\t\n\
             shld\tarmo\t\n\
             shie\tshld\t\n\
             ashd\tshld\t\n\
             head\tshld\t\n\
             grim\tshld\t\n",
            [
                "code\ttype\talternategfx\twclass\t2handed\t1or2handed\t2handedwclass\tcomponent\n\
                 ssd\tswor\tssd\t1hs\t\t\t1hs\t5\n\
                 dgr\tknif\tdgr\t1ht\t\t\t1ht\t5\n\
                 jav\tjave\tjav\t1ht\t\t\t1ht\t5\n\
                 2hs\tswor\tclm\t1hs\t1\t1\t2hs\t5\n\
                 clm\tswor\tclm\t1hs\t1\t1\t2hs\t5\n\
                 spr\tspea\tspr\t2ht\t1\t\t2ht\t5\n\
                 sst\tstaf\tbst\tstf\t1\t\t\tstf\t5\n\
                 bst\tstaf\tbst\tstf\t1\t\t\tstf\t5\n\
                 sbw\tbow\tsbw\tbow\t1\t\tbow\t6\n\
                 lxb\txbow\tlxb\txbw\t1\t\txbw\t5\n\
                 ktr\th2h\tktr\tht1\t\t\tht1\t5\n\
                 wnd\twand\twnd\t1hs\t\t\t1hs\t5\n\
                 ob1\torb\tob1\t1hs\t\t\t1hs\t5\n",
                "code\ttype\talternategfx\tcomponent\trArm\tlArm\tTorso\tLegs\trSPad\tlSPad\n\
                 qui\ttors\tqui\t1\t0\t0\t0\t0\t0\t0\n\
                 brs\ttors\tbrs\t1\t1\t1\t2\t1\t2\t2\n\
                 ful\ttors\tful\t1\t2\t2\t2\t2\t2\t2\n\
                 cap\thelm\tcap\t0\t\t\t\t\t\t\n\
                 ci3\tcirc\tlit\t0\t\t\t\t\t\t\n\
                 buc\tshie\tbuc\t7\t\t\t\t\t\t\n\
                 pa1\tashd\tpa1\t7\t\t\t\t\t\t\n\
                 ne1\thead\tne1\t10\t\t\t\t\t\t\n\
                 wa1\tgrim\twa1\t10\t\t\t\t\t\t\n\
                 wa5\tgrim\twa2\t10\t\t\t\t\t\t\n\
                 wa2\tgrim\twa2\t10\t\t\t\t\t\t\n",
                "code\ttype\n",
            ],
            "class\tbaseWClass\n\
             Amazon\thth\n\
             Sorceress\thth\n\
             Necromancer\thth\n\
             Paladin\thth\n\
             Barbarian\thth\n\
             Druid\thth\n\
             Assassin\thth\n\
             Warlock\thth\n",
            br#"[
                {"ssd":{"asset":"sword/short_sword"}},
                {"dgr":{"asset":"knife/dagger"}},
                {"jav":{"asset":"javelin/javelin"}},
                {"2hs":{"asset":"sword/two_handed_sword"}},
                {"clm":{"asset":"sword/claymore"}},
                {"spr":{"asset":"spear/spear"}},
                {"sst":{"asset":"staff/short_staff"}},
                {"bst":{"asset":"staff/battle_staff"}},
                {"sbw":{"asset":"bow/short_bow"}},
                {"lxb":{"asset":"bow/light_crossbow"}},
                {"ktr":{"asset":"katar/katar"}},
                {"wnd":{"asset":"wand/wand"}},
                {"ob1":{"asset":"orb/eagle_orb"}},
                {"cap":{"asset":"helmet/cap_hat"}},
                {"buc":{"asset":"shield/buckler"}},
                {"pa1":{"asset":"shield/targe"}},
                {"ne1":{"asset":"voodoo_head/preserved_head"}},
                {"wa1":{"asset":"grimoires/oldbook"}},
                {"wa2":{"asset":"grimoires/tome_book"}},
                {"wa5":{"asset":"grimoires/grimoire"}}
            ]"#,
        )
        .unwrap();

        // 1. Amazon: bow mounts in left hand (slot 6), circlet leaves head slot 0 empty.
        let ama_gfx = items.worn_components(&[pair("sbw", "rarm"), pair("ci3", "head"), pair("qui", "tors")]).unwrap();
        let ama = decode_appearance(&items, "Amazon", &ama_gfx).unwrap();
        assert_eq!(ama.family, "bow");
        assert_eq!(ama.head, None);
        assert_eq!(ama.held, vec![(6, "data/hd/items/weapon/bow/short_bow.json".into())]);
        assert_eq!(ama.variants, ["lit", "lit", "lit", "lit", "lit", "lit"]);

        // 2. Sorceress: orb + buckler + mixed-tier Breast Plate (`brs`: torso/spads hvy, limbs med).
        let sor_gfx = items.worn_components(&[pair("ob1", "rarm"), pair("buc", "larm"), pair("brs", "tors")]).unwrap();
        let sor = decode_appearance(&items, "Sorceress", &sor_gfx).unwrap();
        assert_eq!(sor.family, "1hs");
        assert_eq!(sor.variants, ["hvy", "med", "med", "med", "hvy", "hvy"]);
        assert_eq!(sor.held.len(), 2);

        // 3. Necromancer: wand + voodoo head + cap.
        let nec_gfx = items.worn_components(&[pair("wnd", "rarm"), pair("ne1", "larm"), pair("cap", "head")]).unwrap();
        let nec = decode_appearance(&items, "Necromancer", &nec_gfx).unwrap();
        assert_eq!(nec.family, "1hs");
        assert_eq!(nec.head, Some("data/hd/items/armor/helmet/cap_hat.json".into()));
        assert_eq!(nec.held.len(), 2);

        // 4. Paladin: 1H sword + auric shield + Full Plate Mail (`hvy` all parts).
        let pal_gfx = items.worn_components(&[pair("ssd", "rarm"), pair("pa1", "larm"), pair("ful", "tors")]).unwrap();
        let pal = decode_appearance(&items, "Paladin", &pal_gfx).unwrap();
        assert_eq!(pal.family, "1hs");
        assert_eq!(pal.variants, ["hvy", "hvy", "hvy", "hvy", "hvy", "hvy"]);
        assert_eq!(pal.held.len(), 2);

        // 5. Barbarian: all 4 dual-wield combinations (`1ss`, `1js`, `1jt`, `1st`) + 1or2handed 2H sword + shield -> `1hs`.
        for (r, l, expected_family) in [
            ("ssd", "ssd", "1ss"),
            ("ssd", "dgr", "1js"),
            ("dgr", "dgr", "1jt"),
            ("dgr", "ssd", "1st"),
            ("2hs", "buc", "1hs"),
        ] {
            let gfx = items.worn_components(&[pair(r, "rarm"), pair(l, "larm")]).unwrap();
            let app = decode_appearance(&items, "Barbarian", &gfx).unwrap();
            assert_eq!(app.family, expected_family, "Barbarian {r} + {l}");
        }

        // 6. Druid: 2H spear (`2ht`) and crossbow (`xbw` mirrors into LH in statstring, decoded as single RH).
        let dru_spear = decode_appearance(&items, "Druid", &items.worn_components(&[pair("spr", "rarm")]).unwrap()).unwrap();
        assert_eq!(dru_spear.family, "2ht");
        let dru_xbow = decode_appearance(&items, "Druid", &items.worn_components(&[pair("lxb", "rarm")]).unwrap()).unwrap();
        assert_eq!(dru_xbow.family, "xbw");
        assert_eq!(dru_xbow.held, vec![(5, "data/hd/items/weapon/bow/light_crossbow.json".into())]);

        // 7. Assassin: dual claws -> `ht2`, single claw -> `ht1`.
        let asn_one = decode_appearance(&items, "Assassin", &items.worn_components(&[pair("ktr", "rarm")]).unwrap()).unwrap();
        assert_eq!(asn_one.family, "ht1");
        let asn_two = decode_appearance(&items, "Assassin", &items.worn_components(&[pair("ktr", "rarm"), pair("ktr", "larm")]).unwrap()).unwrap();
        assert_eq!(asn_two.family, "ht2");
        assert_eq!(asn_two.held.len(), 2);

        // 8. Warlock: 1H dagger + grimoire -> `1ht`, 2H sword + grimoire (Levitation Mastery) -> `2hs`,
        //    2H staff + grimoire -> `stf`, unarmed + grimoire -> `hth`.
        for (main, expected_family) in [(Some("dgr"), "1ht"), (Some("2hs"), "2hs"), (Some("sst"), "stf"), (None, "hth")] {
            let mut worn = vec![pair("wa5", "larm")];
            if let Some(m) = main {
                worn.push(pair(m, "rarm"));
            }
            let gfx = items.worn_components(&worn).unwrap();
            let app = decode_appearance(&items, "Warlock", &gfx).unwrap();
            assert_eq!(app.family, expected_family, "Warlock {main:?} + grimoire");
            assert!(app.held.iter().any(|(slot, _)| *slot == 7), "Warlock grimoire mounts in shield slot 7");
        }

        // Statstring color decoding: class 8 wraps `(8 << 5)` -> 0, so `0x13` = `(8, 18)` (Tal Rasha purple).
        assert_eq!(decode_statstring_color(0x00), None);
        assert_eq!(decode_statstring_color(0xFF), None);
        assert_eq!(decode_statstring_color(0x13), Some((8, 18)));
        assert_eq!(decode_statstring_color(0x2A), Some((1, 9))); // class 1, color 9 (cred)
        let mut colors = [0xFF; 11];
        colors[1] = 0x13;
        colors[5] = 0x2A;
        let decoded = decode_statstring_colors(&colors);
        assert_eq!(decoded.get(&1).map(|s| (s.0, s.1)), Some((8, 18)));
        assert_eq!(decoded.get(&5).map(|s| (s.0, s.1)), Some((1, 9)));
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
