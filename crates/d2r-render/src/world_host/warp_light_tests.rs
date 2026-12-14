use super::*;

const SML: &str = "data/hd/vfx/particles/env/ui/vfx_mouse_over_light_sml.particles";

#[test]
fn roomtile_path_and_parse() {
    assert_eq!(roomtile_path("Act 1 Wilderness to Cave Floor R"), "data/hd/roomtiles/act_1_wilderness_to_cave_floor_r.json");
    let v: Value = serde_json::from_str(
        r#"{"type":"UnitDefinition","name":"t","entities":[
            {"name":"entity_root","components":[{"type":"UnitRootComponent","rotationOverride":{"x":0.0,"y":0.3826834,"z":0.0,"w":0.9238795},"doNotInheritRotation":false}]},
            {"name":"entity_vfx1","components":[{"type":"VfxDefinitionComponent","filename":"data/hd/vfx/particles/env/UI/vfx_mouse_over_light_sml.particles"},
                {"type":"TransformDefinitionComponent","position":{"x":3.0,"y":-2.0,"z":-4.0}}]},
            {"name":"sfx","components":[{"type":"AudioEmitterComponent","audioId":"x"}]}]}"#,
    )
    .unwrap();
    let d = parse_roomtile("data/hd/roomtiles/t.json", &v);
    assert_eq!(d.vfx, vec![RoomTileVfx { entity: "entity_vfx1".into(), filename: SML.into(), local: [3., -2., -4.] }]);
    assert_eq!(d.do_not_inherit_rotation, Some(false));
    // The room-tile root takes the stored rotation: local (3, -2, -4) turns to (-0.707, -2, -4.950).
    let q = d.root_q_with(true);
    assert!((q[1] - 0.3826834).abs() < 1e-6 && (q[3] - 0.9238795).abs() < 1e-6, "{q:?}");
    if stored_rotation_on() {
        let p = d.placements([850., 600.], 1.5)[0];
        let want = [850. - 0.70710677, -0.5, 600. - 4.9497476];
        assert!(p.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4), "{p:?}");
    }
    if crate::object_pick::object_root_rule_on() {
        assert_eq!(d.root_q_with(false), [0., 0., 0., 1.]);
    }
    let r = rotate([0., 0.3826834, 0., 0.9238795], [1., 0., 0.]);
    assert!((r[0] - 0.70710677).abs() < 1e-5 && (r[2] + 0.70710677).abs() < 1e-5, "{r:?}");
}

/// The file evidence for the stored root rotation: the left/right twins of a warp (the same row name ending in
/// " L" / " R", or numbered twins with mirrored LvlWarp offsets) mirror their light offsets across the subtile
/// diagonal (world x <-> z) under the stored 45 degree rotation, and not under identity.
#[test]
fn roomtile_twins_mirror_under_the_stored_rotation() {
    let g = d2r_assets::gamefiles::require();
    let text = String::from_utf8_lossy(&g.read("data/global/excel/lvlwarp.txt").unwrap()).into_owned();
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next().unwrap().split('\t').collect();
    let name = head.iter().position(|h| *h == "Name").unwrap();
    let names: BTreeSet<String> = lines.filter_map(|l| l.split('\t').nth(name)).filter(|n| !n.is_empty() && *n != "Expansion").map(str::to_owned).collect();
    let local = |n: &str| {
        let path = roomtile_path(n);
        let d = parse_roomtile(&path, &serde_json::from_slice(&g.read(&path).unwrap()).unwrap());
        (d.vfx.first().map(|v| v.local), d)
    };
    let mut pairs = Vec::new();
    for l in names.iter().filter(|n| n.ends_with(" L")) {
        let r = format!("{} R", &l[..l.len() - 2]);
        if names.contains(&r) {
            pairs.push((l.clone(), r));
        }
    }
    assert!(pairs.len() >= 8, "{pairs:?}");
    let (mut stored, mut ident) = (0.0_f32, 0.0_f32);
    for (l, r) in &pairs {
        let ((Some(a), da), (Some(b), db)) = (local(l), local(r)) else { continue };
        let err = |qa: [f32; 4], qb: [f32; 4]| {
            let (x, y) = (rotate(qa, a), rotate(qb, b));
            ((x[2] - y[0]).powi(2) + (x[0] - y[2]).powi(2)).sqrt()
        };
        let (s, i) = (err(da.root_q_with(true), db.root_q_with(true)), err([0., 0., 0., 1.], [0., 0., 0., 1.]));
        println!("warplight twins {l:?} {a:?} / {r:?} {b:?}: mirror error stored {s:.2}, identity {i:.2}");
        stored += s;
        ident += i;
    }
    let n = pairs.len() as f32;
    println!("warplight twins: {} pairs, mean mirror error stored {:.2}, identity {:.2}", pairs.len(), stored / n, ident / n);
    assert!(stored * 2. < ident, "stored rotation mirrors the twins: {stored} vs identity {ident}");
}

/// Every LvlWarp row names an installed room-tile definition and every definition names a row.
#[test]
fn roomtiles_match_lvlwarp() {
    let g = d2r_assets::gamefiles::require();
    let text = String::from_utf8_lossy(&g.read("data/global/excel/lvlwarp.txt").unwrap()).into_owned();
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next().unwrap().split('\t').collect();
    let name = head.iter().position(|h| *h == "Name").unwrap();
    let rows: BTreeSet<String> =
        lines.filter_map(|l| l.split('\t').nth(name)).filter(|n| !n.is_empty() && *n != "Expansion").map(roomtile_path).collect();
    let files: BTreeSet<String> = g.paths().filter(|p| p.to_ascii_lowercase().starts_with("data/hd/roomtiles/")).map(|p| p.to_ascii_lowercase()).collect();
    println!("warplight: {} LvlWarp rows, {} room-tile files", rows.len(), files.len());
    assert_eq!(rows, files);
    let mut lights = BTreeMap::<String, usize>::new();
    for f in &files {
        let v: Value = serde_json::from_slice(&g.read(f).unwrap()).unwrap();
        for x in parse_roomtile(f, &v).vfx {
            *lights.entry(x.filename).or_default() += 1;
        }
    }
    println!("warplight programs {lights:?}");
    assert_eq!(lights.get(SML), Some(&57));
}

/// The Den of Evil entrance warp (LvlWarp 3): one mouse-over light 3, -2, -4 HD units from the unit.
#[test]
fn den_entrance_definition() {
    let g = d2r_assets::gamefiles::require();
    let path = roomtile_path("Act 1 Wilderness to Cave Floor R");
    let d = parse_roomtile(&path, &serde_json::from_slice(&g.read(&path).unwrap()).unwrap());
    assert_eq!(d.vfx.len(), 1);
    assert_eq!(d.vfx[0].filename, SML);
    assert_eq!(d.vfx[0].local, [3., -2., -4.]);
}

fn power_curve(p: &LightProgram, sim: &mut WarpLightSim, t0: f64, frames: usize, state: i32) -> Vec<(f32, [f32; 3], f32)> {
    (1..=frames)
        .map(|k| {
            sim.step(t0 + k as f64 / 60.0, state).unwrap();
            let s = sim.samples(p);
            assert!(s.len() <= 1, "one light particle: {s:?}");
            s.first().map_or((0., [0.; 3], 0.), |s| (s.power, s.color, s.range))
        })
        .collect()
}

/// The installed mouse-over light: dark at `HighlightState` false, lit at true, dark again after release. Prints the
/// curves (the fade the GPU frames are compared with).
#[test]
fn mouse_over_light_follows_highlight_state() {
    let g = d2r_assets::gamefiles::require();
    let p = bind_light_program(&g.read(SML).unwrap()).unwrap();
    let mut sim = WarpLightSim::new(&p, [0., 0., 0., 1.], [10., -2., 20.], 0, 0.0).unwrap();
    assert_eq!(sim.inst.host_attribute_type(HIGHLIGHT), Some(1), "HighlightState is a bool attribute");
    let off = power_curve(&p, &mut sim, 0.0, 30, 0);
    let on = power_curve(&p, &mut sim, 0.5, 90, 1);
    let rel = power_curve(&p, &mut sim, 2.0, 180, 0);
    let fmt = |c: &[(f32, [f32; 3], f32)]| c.iter().step_by(3).map(|x| format!("{:.3}", x.0)).collect::<Vec<_>>().join(" ");
    println!("warplight power, state 0 (every 3rd frame): {}", fmt(&off));
    println!("warplight power, state 1: {}", fmt(&on));
    println!("warplight power, released: {}", fmt(&rel));
    println!("warplight lit sample: colour {:?} range {}", on.last().unwrap().1, on.last().unwrap().2);
    let first_full = on.iter().position(|x| (x.0 - on.last().unwrap().0).abs() < 1e-4);
    println!("warplight full power from hover frame {first_full:?}");
    assert!(off.iter().all(|x| x.0 == 0.), "no light before the hover");
    assert!(on.last().unwrap().0 > 0., "lit while hovered");
    let c = on.last().unwrap().1;
    assert!((c[0] - 0.937).abs() < 0.01 && (c[1] - 0.468).abs() < 0.01 && (c[2] - 0.175).abs() < 0.01, "{c:?}");
    assert!(rel.last().unwrap().0 < on.last().unwrap().0, "released: dims");
}

/// The scene hook end to end on the installed files: a hover report admits the light at the unit + offset on the
/// floor; no report for longer than the release time removes it.
#[test]
fn lights_admits_the_hovered_warp() {
    let _ = d2r_assets::gamefiles::require();
    let mut sources = MapLightSources::default();
    let floor = |_: f32, _: f32| Some(1.0_f32);
    let focus = [840., 1.0, 590.];
    let mut lit = 0;
    for k in 0..90 {
        let now = 100.0 + k as f64 / 60.0;
        hover([10., 10.], "Act 1 Wilderness to Cave Floor R", now);
        lit = lights(&mut sources, focus, &floor, now);
    }
    assert_eq!(lit, 1, "one admitted point while hovered");
    assert!(sources.points.iter().all(|l| l.label.starts_with(LABEL)));
    let n = lights(&mut sources, focus, &floor, 100.0 + 90. / 60. + RELEASE_S + 0.5);
    assert_eq!(n, 0);
    assert!(sources.points.is_empty());
}
