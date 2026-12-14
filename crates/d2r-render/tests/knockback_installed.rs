//! The knockback table facts and HD clips of the installed game (D2R_GAME_FILES).
//! Prints the rows, the `State_Knockback` state of each HD state machine and the `knockback` clip length.

use d2r_render::map_knockback::{knockback_path, knockback_start, KnockKind, KnockStart};
use serde_json::Value;

fn strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(m) => m.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

#[test]
fn installed_knockback_rows_and_clips() {
    let game = d2r_assets::gamefiles::require();
    let read = |rel: &str| game.read_io(rel).map_err(|e| format!("{rel}: {e}"));
    let (ms, ms2) = (read("data/global/excel/monstats.txt").unwrap(), read("data/global/excel/monstats2.txt").unwrap());
    let (ms, ms2) = (String::from_utf8_lossy(&ms).into_owned(), String::from_utf8_lossy(&ms2).into_owned());
    // Census: kinds with mKB, and mKB without mGH (StartKnockback refuses those).
    let head: Vec<String> = ms2.lines().next().unwrap().split('\t').map(|h| h.trim().to_ascii_lowercase()).collect();
    let col = |c: &str| head.iter().position(|h| h == c).unwrap();
    let (ckb, cgh) = (col("mkb"), col("mgh"));
    let (mut n, mut kb, mut kb_no_gh) = (0, 0, Vec::new());
    for l in ms2.lines().skip(1) {
        let c: Vec<&str> = l.split('\t').collect();
        if c.first().is_none_or(|v| v.trim().is_empty()) {
            continue;
        }
        n += 1;
        let on = |i: usize| c.get(i).is_some_and(|v| v.trim() == "1");
        if on(ckb) {
            kb += 1;
            if !on(cgh) {
                kb_no_gh.push(c[0].to_string());
            }
        }
    }
    println!("knock monstats2: {n} rows, {kb} with mKB, {} with mKB but no mGH: {kb_no_gh:?}", kb_no_gh.len());
    assert!(kb > 0);
    struct Open;
    impl d2r_game::path::PathGrid for Open {
        fn mask(&self, _: [i32; 2]) -> u16 {
            0
        }
    }
    for id in ["hellbovine", "fallen1", "zombie1", "quillrat1", "sandleaper1", "andariel", "act5barb1"] {
        let k = KnockKind::from_tables(&ms, &ms2, id).unwrap();
        let start = knockback_start(&Open, &k, true, [101.0, 101.0], [85.0, 101.0]);
        println!(
            "knock kind {id}: mKB {} mGH {} sandleaper {} mask {:#06x} size {:?} distance {} -> {start:?} (path {:?})",
            k.has_kb, k.has_gh, k.sand_leaper, k.move_mask, k.size, k.distance(), knockback_path(&Open, &k, [50, 50], [42, 50])
        );
        if ["hellbovine", "fallen1", "zombie1", "quillrat1"].contains(&id) {
            assert!(k.has_kb && k.has_gh, "{id}");
            assert!(matches!(start, KnockStart::Started { moves: true, .. }), "{id}");
        }
    }
    // HD state machines and the knockback clip.
    for id in ["hellbovine", "fallen1", "zombie1", "quillrat1"] {
        let entity_path = format!("data/hd/character/enemy/{id}.json");
        let entity = match read(&entity_path) {
            Ok(b) => b,
            Err(e) => {
                println!("knock {id}: {e}");
                continue;
            }
        };
        let v: Value = serde_json::from_slice(&entity).unwrap();
        let mut s = Vec::new();
        strings(&v, &mut s);
        let skeleton = s.iter().find(|x| x.contains("/skeleton/")).cloned();
        let dir = skeleton.as_deref().and_then(|p| p.rsplit_once("/skeleton/")).map(|(d, _)| d.to_string()).unwrap_or(format!("data/hd/character/enemy/{id}"));
        let sm_path = s.iter().find(|x| x.contains("state_machine")).cloned().unwrap_or_else(|| format!("{dir}/{}_state_machine.json", dir.rsplit('/').next().unwrap()));
        match read(&sm_path).map(|b| serde_json::from_slice::<Value>(&b)) {
            Ok(Ok(sm)) => {
                let st = sm["states"].as_array().into_iter().flatten().find(|x| x["name"] == "State_Knockback");
                match st {
                    Some(st) => println!(
                        "knock {id}: {sm_path} State_Knockback modeId {} loopCount {} audioId {:?} bindings {}",
                        st["modeId"], st["loopCount"], st["audioId"], st["animationBindings"]
                    ),
                    None => println!("knock {id}: {sm_path} has no State_Knockback"),
                }
                let into = sm["transitions"].as_array().into_iter().flatten().flat_map(|t| t["settings"].as_array().into_iter().flatten()).filter(|x| x["name"].as_str().is_some_and(|n| n.ends_with("_to_Knockback") || n == "Knockback_transition_to_GetHit")).map(|x| format!("{}={}", x["name"].as_str().unwrap(), x["crossfadeSeconds"])).collect::<Vec<_>>();
                println!("knock {id}: transitions {}", into.join(" "));
            }
            other => println!("knock {id}: {sm_path}: {other:?}"),
        }
        let bundle = format!("{dir}/animation/combined.animations");
        match read(&bundle) {
            Ok(b) => {
                let names = d2r_assets::gr2::Reader::new(&b).ok().and_then(|mut r| d2r_animation::decode::animation_names(&mut r).ok()).unwrap_or_default();
                let dur = |clip: &str| d2r_assets::gr2::Reader::new(&b).ok().and_then(|mut r| d2r_animation::decode::read_animation(&mut r, clip).ok()).map(|a| a.duration);
                println!("knock {id}: {bundle} knockback {:?} s, gethit {:?} s, clips {names:?}", dur("knockback"), dur("gethit"));
                if ["hellbovine", "fallen1", "zombie1"].contains(&id) {
                    assert!(dur("knockback").is_some_and(|d| d > 0.0), "{id} knockback clip");
                }
            }
            Err(e) => println!("knock {id}: {e}"),
        }
    }
}
