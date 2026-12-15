use crate::map_environment::*;
use d2r_map::environment::{self as env, Biome, EnvironmentData, TimeOfDay, VisualBox};
use d2r_map::generation::piece_environment::PieceEnvironment;
use std::sync::Arc;

fn vbox(entity: &str, x0: f32) -> VisualBox {
    VisualBox { entity: entity.into(), source: "synthetic".into(), min: [x0, -10., 0.], max: [x0 + 40., 10., 40.], filename: "synthetic.json".into(), priority: 0, flags: Default::default(), target_id: None }
}
fn piece(i: i64, boxes: usize) -> Arc<PieceEnvironment> {
    let x = (640 * i) as f32;
    let mut piece = PieceEnvironment::from_piece(i, &Default::default(), BLOOD_MOOR.0, BLOOD_MOOR.1).unwrap();
    piece.area.assembly_sha256 = format!("synthetic piece {i}");
    piece.area.visual_boxes = (0..boxes).map(|k| vbox(&format!("p{i}b{k}"), x + 100. * k as f32)).collect();
    piece.box_is_preset = vec![true; boxes];
    Arc::new(piece)
}
/// The fog blend takes the box contexts of the environment blend: an entered box without an authored visual
/// profile (Chaos Sanctuary `visbox_diab_01`) adds no fog context and the fog blend does not fail on it.
#[cfg(feature = "map-atmosphere")]
#[test]
fn fog_contexts_follow_the_environment_box_rules_for_a_box_without_profile() {
    let mut index = piece(0, 2).area.clone();
    index.visual_boxes[1].min = index.visual_boxes[0].min;
    index.visual_boxes[1].max = index.visual_boxes[0].max;
    index.visual_boxes[0].filename.clear();
    index.visual_boxes[0].priority = 1;
    let focus = [index.visual_boxes[0].min[0] + 20., index.visual_boxes[0].min[2] + 20.];
    let biome_key = index.resolve(focus[0], focus[1]).biome;
    let biome = Biome {
        path: biome_key.clone(), sha256: String::new(), name: "fixture".into(),
        visual_profiles: TimeOfDay::ALL.iter().map(|t| format!("fixture_{}.json", t.suffix())).collect(),
        cubemap: String::new(), sh3: String::new(), sh3_sha256: String::new(), sh: [[0.; 3]; 9],
    };
    let data = EnvironmentData { biomes: [(biome_key, biome.clone())].into(), profiles: Default::default() };
    let mut environment = MapEnvironment::from_parts(data, index, ClockStart::Allocated);
    let mut atmosphere = crate::map_atmosphere::AtmosphereEnvironment::new(&environment).unwrap();
    let fog = atmosphere.fog_contexts(&environment, focus, 1.).unwrap();
    environment.fades[0].step(true, 1.);
    environment.fades[1].step(true, 1.);
    let (weights, contexts, _, order) = environment.contexts(&biome).unwrap();
    assert_eq!(order, [1, 0], "inside boxes by ascending priority");
    assert_eq!(contexts.len(), weights.len() + 1, "only the box with a profile adds a context");
    assert!(fog.iter().all(|c| !c.profile.is_empty()), "{fog:?}");
    let key = |c: &[env::Context]| c.iter().map(|c| (c.profile.clone(), c.is_box, c.w_a.to_bits())).collect::<Vec<_>>();
    assert_eq!(key(&fog), key(&contexts));
    assert_eq!(fog.last().map(|c| c.profile.as_str()), Some("synthetic.json"));
}
/// The fog blend tests the boxes at the environment's box height: a raised box (Harrogath, Malah's house
/// y 8.6 .. 45.7) weights the fog while the hero stands in it, and a box below the hero does not.
#[cfg(feature = "map-atmosphere")]
#[test]
fn fog_box_test_uses_the_environment_box_height() {
    let mut index = piece(0, 1).area.clone();
    (index.visual_boxes[0].min[1], index.visual_boxes[0].max[1]) = (8.6, 45.7);
    let focus = [index.visual_boxes[0].min[0] + 20., index.visual_boxes[0].min[2] + 20.];
    let biome_key = index.resolve(focus[0], focus[1]).biome;
    let biome = Biome {
        path: biome_key.clone(), sha256: String::new(), name: "fixture".into(),
        visual_profiles: TimeOfDay::ALL.iter().map(|t| format!("fixture_{}.json", t.suffix())).collect(),
        cubemap: String::new(), sh3: String::new(), sh3_sha256: String::new(), sh: [[0.; 3]; 9],
    };
    let boxed = |fog: &[env::Context]| fog.iter().filter(|c| c.is_box).count();
    for (hero, inside) in [(None, false), (Some(10.), true), (Some(45.), true), (Some(46.), false), (Some(8.), false)] {
        let data = EnvironmentData { biomes: [(biome_key.clone(), biome.clone())].into(), profiles: Default::default() };
        let mut environment = MapEnvironment::from_parts(data, index.clone(), ClockStart::Allocated);
        environment.set_focus_y(hero);
        if (!box_focus_y_on() || !crate::map_atmosphere::fog_box_focus_on()) && hero.is_some() {
            continue;
        }
        let mut atmosphere = crate::map_atmosphere::AtmosphereEnvironment::new(&environment).unwrap();
        let fog = atmosphere.fog_contexts(&environment, focus, 1.).unwrap();
        let p = [focus[0], environment.box_focus_y(), focus[1]];
        assert_eq!(environment.index.visual_boxes[0].contains(p), inside, "hero {hero:?}");
        assert_eq!(boxed(&fog) == 1, inside, "hero {hero:?}: {fog:?}");
    }
}

/// Hard biome switches (e.g. Chaos Sanctuary / Travincal / Act V caves to Arreat Summit) crossfade
/// fog smoothly over `BIOME_FOG_FADE_SECONDS` instead of producing a 1-frame color pop.
#[cfg(feature = "map-atmosphere")]
#[test]
fn atmosphere_environment_smoothly_crossfades_fog_across_biome_transition() {
    let mut index = piece(0, 0).area.clone();
    index.level_biome = "data/hd/env/biome/act5_icecave.json".into();
    index.preset_biome.insert("p_cave".into(), "data/hd/env/biome/act5_icecave.json".into());
    index.preset_biome.insert("p_summit".into(), "data/hd/env/biome/expansion_mountaintop.json".into());
    index.cells.insert((0, 0), "p_cave".into());
    index.cells.insert((1, 0), "p_summit".into());
    let cave_vis = "data/hd/env/vis/act5_icecave_day.json";
    let summit_vis = "data/hd/env/vis/expansion_mountaintop_day.json";
    let make_fog_json = |col: [f32; 3], density: f32, plane: f32| {
        serde_json::json!({
            "fogScale": {"x": 5.0, "y": 20.0, "z": 50.0},
            "fogExtent": {"x": 40.0, "y": 8.0, "z": 20.0},
            "fogDiffuse": {"x": 0.5, "y": 0.5, "z": 0.5},
            "fogEmissive": {"x": 0.0, "y": 0.0, "z": 0.0},
            "fogDensity": 0.0,
            "fogDensityGrain": 0.25,
            "fogWispiness": 0.006,
            "fogHeightFade": 1.0,
            "fogPlayerRadius": 7.0,
            "fogPlayerFade": 0.464,
            "fogAnisotropy": 0.45,
            "fogChurnStrength": 0.25,
            "fogChurnRate": 0.25,
            "fogChurnGrain": 0.5,
            "depthFogColor": {"x": col[0], "y": col[1], "z": col[2]},
            "depthFogDensity": density,
            "depthFogPlane": plane,
            "heightFogColor": {"x": col[0], "y": col[1], "z": col[2]},
            "heightFogDensity": 0.0,
            "heightFogPlane": 10.0,
        })
    };
    let make_profile = |path: &str, fog: serde_json::Value| env::VisualProfile {
        path: path.into(),
        sha256: String::new(),
        exposure_value: 4.0,
        ibl_intensity: 0.5,
        key_light_shadow_pitch_deg: 45.0,
        character_shadow_darkness: 0.5,
        character_brightness_factor: 0.0,
        character_contrast_points: [0.25, 0.25, 0.75, 0.99],
        character_shadow_orientation: None,
        grading_lut: String::new(),
        bloom: [1.0, 1.0, 0.0, 1.0],
        wind_direction: [1.0, 0.0, 0.0],
        wind_scale: 0.5,
        fog,
        lights: vec![env::DirectionalLight {
            entity: "global_key_light".into(),
            color: [1.0, 1.0, 1.0],
            power: 10.0,
            diffuse: 1.0,
            specular: 1.0,
            light_mask: 1,
            shadow_caster: true,
            orientation: [0.0, 0.0, 0.0, 1.0],
        }],
    };
    let make_biome = |path: &str, vis: &str| Biome {
        path: path.into(),
        sha256: String::new(),
        name: path.into(),
        visual_profiles: vec![vis.into(); 6],
        cubemap: String::new(),
        sh3: String::new(),
        sh3_sha256: String::new(),
        sh: [[0.5; 3]; 9],
    };
    let data = EnvironmentData {
        biomes: [
            ("data/hd/env/biome/act5_icecave.json".into(), make_biome("data/hd/env/biome/act5_icecave.json", cave_vis)),
            ("data/hd/env/biome/expansion_mountaintop.json".into(), make_biome("data/hd/env/biome/expansion_mountaintop.json", summit_vis)),
        ]
        .into(),
        profiles: [
            (cave_vis.into(), make_profile(cave_vis, make_fog_json([0.1, 0.2, 0.8], 0.8, 700.0))),
            (summit_vis.into(), make_profile(summit_vis, make_fog_json([0.9, 0.9, 0.9], 0.2, 880.0))),
        ]
        .into(),
    };
    let mut env = MapEnvironment::from_parts(data, index, ClockStart::At(TimeOfDay::Day, 0.5));
    let mut atmo = crate::map_atmosphere::AtmosphereEnvironment::new(&env).unwrap();

    // Frame 0 in ice cave biome: snaps to cave fog.
    env.update([10.0, 10.0], 0, 0.0).unwrap();
    let (f0, _, _) = atmo.update(&env, [10.0, 10.0], 0.0).unwrap();
    assert!((f0.depth_fog_density - 0.8).abs() < 1e-5);
    assert!((f0.depth_fog_color[0] - 0.1).abs() < 1e-5);

    // Step across biome boundary into summit biome with small dt (half of fade duration):
    // fog must interpolate smoothly without a 1-frame snap to 0.2 / 0.9.
    let half = crate::map_atmosphere::BIOME_FOG_FADE_SECONDS * 0.5;
    env.update([90.0, 10.0], 1, half).unwrap();
    let (f1, _, _) = atmo.update(&env, [90.0, 10.0], half).unwrap();
    assert!(f1.depth_fog_density > 0.3 && f1.depth_fog_density < 0.7, "smooth mid-density: {}", f1.depth_fog_density);
    assert!(f1.depth_fog_color[0] > 0.3 && f1.depth_fog_color[0] < 0.7, "smooth mid-color: {}", f1.depth_fog_color[0]);

    // Finish fade: settles cleanly to summit fog.
    env.update([90.0, 10.0], 2, 1.0).unwrap();
    let (f2, _, _) = atmo.update(&env, [90.0, 10.0], 1.0).unwrap();
    assert!((f2.depth_fog_density - 0.2).abs() < 1e-5);
    assert!((f2.depth_fog_color[0] - 0.9).abs() < 1e-5);
}
