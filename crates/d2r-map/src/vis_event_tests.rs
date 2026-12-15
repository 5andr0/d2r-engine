use super::*;
use crate::environment::{BoxFlags, TimeOfDay, blend, file_reader, push_context, time_of_day_contexts, time_of_day_weights};

/// AUTHORED fixture in the shape of `vis_event_map.json` (no game data).
const FIXTURE: &str = r#"{
 "type": "VisualDataEventMap",
 "name": "fixture",
 "DenOfEvil": {"type": "VisualDataEventDefinition", "definition": "data/hd/env/vis/den.json", "inTransitionTime": 3.0, "outTransitionTime": 2.0},
 "Desecrated": {"type": "VisualDataBiomeEventDefinition", "inTransitionTime": 4.0, "outTransitionTime": 2.0,
   "definitions": {"biome_a": {"type": "VisualDataBiomeEvent", "definition": "data/hd/env/vis/a_desecrated.json"},
                   "biome_b": {"type": "VisualDataBiomeEvent", "definition": "data/hd/env/vis/b_desecrated.json"}}}
}"#;
fn map() -> VisEventMap {
    VisEventMap::parse(FIXTURE.as_bytes()).unwrap()
}
fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-6, "{a} {b}");
}

#[test]
fn map_parses_single_and_per_biome_definitions() {
    let m = map();
    assert_eq!(m.events.len(), 2);
    assert_eq!(m.profile_for(VisEvent::DenOfEvil, "any biome"), Some("data/hd/env/vis/den.json"));
    assert_eq!(m.profile_for(VisEvent::Desecrated, "biome_b"), Some("data/hd/env/vis/b_desecrated.json"));
    assert_eq!(m.profile_for(VisEvent::Desecrated, "biome_c"), None);
    assert_eq!(m.profile_for(VisEvent::TaintedSun, "biome_a"), None);
    assert_eq!(VisEvent::parse("desecrated"), Some(VisEvent::Desecrated));
    assert_eq!(VisEvent::parse("TaintedSun"), Some(VisEvent::TaintedSun));
    assert_eq!(VisEvent::parse("rain"), None);
    assert!(VisEventMap::parse(br#"{"type":"Biome"}"#).is_err());
}

#[test]
fn fade_in_hold_and_fade_out_follow_the_original_arithmetic() {
    let m = map();
    let mut s = VisEventState::default();
    assert_eq!(s.step(&m, 0.1), None);
    assert!(s.start(&m, VisEvent::Desecrated, false));
    assert!(!s.start(&m, VisEvent::Desecrated, false), "start of the active event does nothing");
    // in 4 s: weight (in - remaining) / in after the frame's decrement.
    let (e, w) = s.step(&m, 1.0).unwrap();
    assert_eq!(e, VisEvent::Desecrated);
    close(w, 0.25);
    close(s.step(&m, 2.0).unwrap().1, 0.75);
    close(s.step(&m, 1.0).unwrap().1, 1.0);
    close(s.step(&m, 10.0).unwrap().1, 1.0);
    // stop after a finished fade in: out - 0 = the whole out time.
    assert!(!s.stop(&m, VisEvent::DenOfEvil, false), "stop of another event does nothing");
    assert!(s.stop(&m, VisEvent::Desecrated, false));
    close(s.step(&m, 0.5).unwrap().1, 0.75);
    close(s.step(&m, 1.0).unwrap().1, 0.25);
    assert_eq!(s.step(&m, 1.0), None);
    assert_eq!(s.slot, None);
}

#[test]
fn stop_during_fade_in_and_restart_use_the_remaining_time() {
    let m = map();
    let mut s = VisEventState::default();
    s.start(&m, VisEvent::Desecrated, false);
    close(s.step(&m, 1.0).unwrap().1, 0.25); // remaining 3 of 4
    // Original stop: remaining = max(0, out - remaining) = max(0, 2 - 3) = 0.
    s.stop(&m, VisEvent::Desecrated, false);
    assert_eq!(s.slot.unwrap().remaining, 0.);
    assert_eq!(s.step(&m, 0.1), None);
    // Restart while another slot fades out: remaining = max(0, in - old.remaining).
    s.start(&m, VisEvent::DenOfEvil, true);
    close(s.step(&m, 0.1).unwrap().1, 1.0);
    s.stop(&m, VisEvent::DenOfEvil, false); // remaining 2 (out)
    s.step(&m, 0.5); // remaining 1.5
    s.start(&m, VisEvent::Desecrated, false); // 4 - 1.5
    close(s.slot.unwrap().remaining, 2.5);
    assert_eq!(s.active_event(), Some(VisEvent::Desecrated));
    // instant start and stop.
    let mut i = VisEventState::default();
    i.start(&m, VisEvent::Desecrated, true);
    close(i.step(&m, 0.).unwrap().1, 1.0);
    i.stop(&m, VisEvent::Desecrated, true);
    assert_eq!(i.step(&m, 0.), None);
}

#[test]
fn non_positive_or_non_finite_dt_never_rewinds_a_desecrated_fade() {
    let m = map();
    let mut s = VisEventState::default();
    assert!(s.start(&m, VisEvent::Desecrated, false));
    close(s.step(&m, 1.0).unwrap().1, 0.25);
    close(s.step(&m, -5.0).unwrap().1, 0.25);
    close(s.step(&m, f32::NAN).unwrap().1, 0.25);
    close(s.step(&m, f32::INFINITY).unwrap().1, 0.25);
    assert!(s.stop(&m, VisEvent::Desecrated, true));
    assert_eq!(s.step(&m, -1.0), None);
    assert_eq!(s.slot, None);
}

#[test]
fn full_weight_event_replaces_the_time_of_day_contexts() {
    let mut ctx = vec![];
    push_context(&mut ctx, "night", 1.0, false);
    push_context(&mut ctx, "dusk2", 0.25, false);
    push_context(&mut ctx, "box", 0.5, true);
    push_context(&mut ctx, "event", 1.0, false);
    for c in &ctx[..3] {
        assert_eq!((c.w_a, c.w_b), (0., 0.), "{c:?}");
    }
    assert_eq!((ctx[3].w_a, ctx[3].w_b, ctx[3].is_box), (1., 1., false));
    // Half faded: the clock contexts keep half of their weight.
    let mut half = vec![];
    push_context(&mut half, "night", 1.0, false);
    push_context(&mut half, "event", 0.5, false);
    assert_eq!((half[0].w_a, half[0].w_b, half[1].w_a, half[1].w_b), (0.5, 0.5, 0.5, 0.5));
}

#[test]
#[ignore = "requires installed game data via D2R_GAME_FILES"]
fn installed_desecrated_replaces_act1_night() {
    d2r_assets::gamefiles::require();
    check_desecrated_act1_night(file_reader(std::path::PathBuf::new()));
}

#[test]
#[ignore = "requires D2R_VIS_EVENT_FIXTURE containing the extracted data tree"]
fn extracted_desecrated_replaces_act1_night() {
    let root = std::env::var_os("D2R_VIS_EVENT_FIXTURE")
        .filter(|p| !p.is_empty())
        .expect("set D2R_VIS_EVENT_FIXTURE to the directory containing data/");
    let root = std::fs::canonicalize(root).unwrap();
    // Read only this fixture, even if another test has activated installed storage.
    check_desecrated_act1_night(|name| {
        let rel = d2r_assets::source::resource_path(name).map_err(|e| env::Error::Invalid(e.0))?;
        let path = root.join(rel).canonicalize().map_err(|e| env::Error::Io(name.into(), e))?;
        if !path.starts_with(&root) {
            return Err(env::Error::Invalid(format!("fixture path escapes root: {name}")));
        }
        std::fs::read(path).map_err(|e| env::Error::Io(name.into(), e))
    });
}

/// The Terror Zone profile of Act I outdoors replaces the night blend.
fn check_desecrated_act1_night(mut read: impl FnMut(&str) -> env::Result<Vec<u8>>) {
    let biome_path = "data/hd/env/biome/act1_outdoors.json";
    let mut data = EnvironmentData::load(&[biome_path], &mut read).unwrap();
    let mut m = None;
    let notes = load(&mut data, &mut m, &mut read);
    assert!(notes.is_empty(), "{notes:?}");
    let m = m.unwrap();
    assert_eq!(m.events.len(), 4);
    let d = &m.events[&VisEvent::Desecrated];
    assert_eq!((d.in_seconds, d.out_seconds, d.per_biome.len()), (3.5, 3.5, 40));
    for e in [VisEvent::DenOfEvil, VisEvent::DiabloAppeared, VisEvent::TaintedSun] {
        assert_eq!((m.events[&e].in_seconds, m.events[&e].out_seconds), (3.0, 3.0));
        assert!(data.profiles.contains_key(m.events[&e].single.as_deref().unwrap()), "{e:?} profile loaded");
    }
    let biome = data.biomes[biome_path].clone();
    assert_eq!(m.profile_for(VisEvent::Desecrated, &biome.name), Some("data/hd/env/vis/act1_outdoors_desecrated.json"));
    let flags = BoxFlags { global_lights: true, ibl: true };
    let night_ctx = time_of_day_contexts(&biome, &time_of_day_weights(TimeOfDay::ALL.iter().position(|t| *t == TimeOfDay::Night).unwrap(), 0.5)).unwrap();
    let night = blend(&data.profiles, &night_ctx, flags).unwrap();
    assert_eq!((night.ibl_intensity, night.key_power), (0.1, 4.5));
    // Event at full weight: the profile's own values, whatever the clock says.
    for (cycle, frac) in [(5usize, 0.5f64), (2, 0.5), (2, 0.0)] {
        let mut ctx = time_of_day_contexts(&biome, &time_of_day_weights(cycle, frac)).unwrap();
        assert!(push(&mut ctx, &data, &m, &biome, VisEvent::Desecrated, 1.0));
        let b = blend(&data.profiles, &ctx, flags).unwrap();
        assert_eq!((b.ibl_intensity, b.key_power, b.exposure_value), (0.65, 8.0, 4.0));
        assert_eq!(b.key_color[1], 0.0);
        assert!(b.key_color[0] == 1.0 && (b.key_color[2] - 0.353).abs() < 1e-3);
    }
    // Half faded in at mid night: plain weighted sums of the two profiles.
    let mut ctx = night_ctx.clone();
    push(&mut ctx, &data, &m, &biome, VisEvent::Desecrated, 0.5);
    let h = blend(&data.profiles, &ctx, flags).unwrap();
    assert!((h.ibl_intensity - 0.375).abs() < 1e-6 && (h.key_power - 6.25).abs() < 1e-6);
}
