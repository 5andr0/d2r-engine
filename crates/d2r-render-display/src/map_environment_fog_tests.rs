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
