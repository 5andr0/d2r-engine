//! Opt-in timing for confirmed connected monster assignments. Correlate wire rows by unit id and registry
//! rows by (id, generation). The launcher stamps both streams. This observer owns no gameplay state.

use std::{collections::BTreeMap, fmt, sync::{Mutex, OnceLock}};

const MAX_TRACKED: usize = 192;
const MAX_LINES: usize = 1_536;

#[derive(Clone, Copy, Debug)]
pub enum Phase {
    Inbox,
    Host,
    Model,
    Stage,
    Projection,
    Render,
}

#[derive(Default)]
struct Probe {
    states: [Option<&'static str>; 6],
}

impl Probe {
    fn changed(&mut self, phase: Phase, state: &'static str) -> bool {
        std::mem::replace(&mut self.states[phase as usize], Some(state)) != Some(state)
    }
}

#[derive(Default)]
struct Trace {
    probes: BTreeMap<u64, Probe>,
    lines: usize,
}

impl Trace {
    fn emit(&mut self, key: u64, phase: &str, details: fmt::Arguments<'_>) {
        if self.lines >= MAX_LINES {
            return;
        }
        self.lines += 1;
        let id = key as u32;
        let generation = key >> 32;
        eprintln!("monster admission {phase} id={id} generation={generation} {details}");
    }
}

static TRACE: Mutex<Option<Trace>> = Mutex::new(None);

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("D2R_CLIENT_MONSTER_ADMISSION").is_some_and(|v| v == "1"))
}

fn with_trace(f: impl FnOnce(&mut Trace)) {
    let mut trace = TRACE.lock().unwrap_or_else(|e| e.into_inner());
    f(trace.get_or_insert_with(Trace::default));
}

pub fn reset() {
    if enabled() {
        with_trace(|trace| trace.probes.clear());
    }
}

pub fn registered(key: u64, details: fmt::Arguments<'_>) {
    with_trace(|trace| {
        if trace.probes.len() < MAX_TRACKED && trace.lines < MAX_LINES {
            trace.probes.entry(key).or_default();
            trace.emit(key, "registered", details);
        }
    });
}

/// The elapsed interval covers the requesting body's view lookup, before its unit bind.
pub(crate) fn body_views(key: u64, renderer_frame: u64, payload: u64, route: &'static str, elapsed_us: u128, ok: bool) {
    with_trace(|trace| {
        if trace.probes.contains_key(&key) {
            trace.emit(key, "body_views", format_args!(
                "renderer_frame={renderer_frame} payload={payload} route={route} elapsed_us={elapsed_us} ok={ok}"
            ));
        }
    });
}

pub fn ended(key: u64, reason: &'static str) {
    with_trace(|trace| {
        if trace.probes.remove(&key).is_some() {
            trace.emit(key, "ended", format_args!("reason={reason}"));
        }
    });
}

pub fn note(key: u64, phase: Phase, state: &'static str, details: fmt::Arguments<'_>) {
    with_trace(|trace| {
        if trace.probes.get_mut(&key).is_some_and(|probe| probe.changed(phase, state)) {
            trace.emit(key, "progress", format_args!("phase={phase:?} state={state:?} {details}"));
        }
    });
}

/// The sample is a ground point in the rendered frame's NDC. Its relation to the viewport
/// can change while the body is still held. A body can already overlap when its feet are outside.
pub fn projection(key: u64, frame: u64, extent: [u32; 2], focus: [f32; 2], ndc: Option<[f32; 2]>) {
    let state = match ndc {
        None => "no_ground_projection",
        Some(p) if p.iter().all(|v| (-1.0..=1.0).contains(v)) => "foot_inside",
        Some(_) => "foot_outside",
    };
    note(key, Phase::Projection, state, format_args!("frame={frame} extent={extent:?} focus_xz={focus:?} foot_ndc={ndc:?}"));
}

fn overlaps([x, y, w, h]: [f32; 4], [width, height]: [u32; 2]) -> bool {
    w > 0. && h > 0. && x < width as f32 && y < height as f32 && x + w > 0. && y + h > 0.
}

/// First compositor-accepted frame with an overlapping ready-body box. The box is a
/// draw-side observation, without claiming visible pixels through occluders or scanout.
pub fn image(frame: u64, extent: [u32; 2], focus: [f32; 2], resident: bool, bounds: &[(u64, [f32; 4])]) {
    with_trace(|trace| {
        for &(key, rect) in bounds {
            if overlaps(rect, extent) && trace.probes.remove(&key).is_some() {
                trace.emit(key, "first_image", format_args!("frame={frame} extent={extent:?} focus_xz={focus:?} terrain_resident={resident} body_box={rect:?}"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_first_state_and_transitions_independently_for_each_stage() {
        let mut probe = Probe::default();
        assert!(probe.changed(Phase::Model, "loading"));
        assert!(!probe.changed(Phase::Model, "loading"));
        assert!(probe.changed(Phase::Stage, "no_facing"));
        assert!(probe.changed(Phase::Model, "ready"));
        assert!(!probe.changed(Phase::Stage, "no_facing"));
        assert!(probe.changed(Phase::Stage, "staged"));
        assert!(probe.changed(Phase::Render, "ready"));
        assert!(probe.changed(Phase::Render, "outside_frustum"));
        assert!(probe.changed(Phase::Render, "ready"));
    }

    #[test]
    #[ignore = "requires D2R_CLIENT_MONSTER_ADMISSION=1 and an isolated process for the shared observer"]
    fn fallen_first_image_waits_for_matching_overlap_after_loading() {
        use crate::map_external_units::ExternalUnits;
        use crate::world_frame::{KindReady, WorldUnitCommand, WorldUnits, server_key, tests::unit};

        assert!(enabled(), "set D2R_CLIENT_MONSTER_ADMISSION=1 before starting the process");
        let mut fallen = unit(19, 2);
        fallen.facing = Some(std::f32::consts::FRAC_PI_4);
        let key = fallen.key().unwrap();
        let stale = server_key(1, fallen.server_id).unwrap();
        let mut units = WorldUnits::default();
        let mut store = ExternalUnits::default();
        let extent = [1920, 1080];
        let focus = fallen.ground_xz;
        registered(key, format_args!("class=19"));
        assert_eq!(units.apply(vec![WorldUnitCommand::Spawn(fallen)], 0.).spawned, 1);
        assert_eq!(units.stage(0., &|_, _| KindReady::Loading, &|_, _| Some(0.), &mut store).drawn, 0);
        units.trace_projection(0., 10, extent, focus, |_| Some([0., 0.]));
        with_trace(|trace| {
            let states = &trace.probes[&key].states;
            assert_eq!(states[Phase::Host as usize], Some("fed"));
            assert_eq!(states[Phase::Model as usize], Some("loading"));
            assert_eq!(states[Phase::Stage as usize], Some("kind_loading"));
            assert_eq!(states[Phase::Projection as usize], Some("foot_inside"));
        });

        assert_eq!(units.stage(0.1, &|_, _| KindReady::Ready, &|_, _| Some(0.), &mut store).drawn, 1);
        let inside = [940., 510., 40., 60.];
        image(11, extent, focus, true, &[(stale, inside), (key, [-40., 510., 40., 60.])]);
        let mut lines = 0;
        with_trace(|trace| {
            assert_eq!(trace.probes[&key].states[Phase::Stage as usize], Some("staged"));
            lines = trace.lines;
        });

        // Adjacent terrain can still stream when a body first overlaps the image.
        image(12, extent, focus, false, &[(key, inside), (key, inside)]);
        image(13, extent, focus, true, &[(key, inside)]);
        with_trace(|trace| {
            assert!(!trace.probes.contains_key(&key));
            assert_eq!(trace.lines, lines + 1);
        });
    }

    #[test]
    fn body_bounds_require_positive_overlap_with_the_image() {
        let extent = [1680, 945];
        assert!(!overlaps([-40., 400., 40., 60.], extent));
        assert!(!overlaps([1680., 400., 40., 60.], extent));
        assert!(overlaps([-39., 400., 40., 60.], extent));
        assert!(overlaps([800., 400., 40., 60.], extent));
        assert!(!overlaps([800., 400., 0., 60.], extent));
        assert!(!overlaps([f32::NAN, 400., 40., 60.], extent));
    }
}
