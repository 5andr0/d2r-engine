//! One-shot diagnostic comparison of resident floor support and submitted draw commands.
use super::{Scene, Source, sm, terrain_draw_order};
use crate::map_viewer::HeightField;
use d2r_map::streaming::Window;
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

type Floors = BTreeMap<String, Arc<HeightField>>;
type Fields = (Arc<HeightField>, Arc<HeightField>);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    lease: (u64, u64),
    era: u64,
    ordinal: u64,
    extent: [u32; 2],
}

impl Stamp {
    fn current(scene: &Scene, ordinal: u64) -> Option<Self> {
        let extent = super::super::extent::ext();
        let texture = &scene.display.output;
        let era = crate::map_particles::castspawn::gate_generation();
        (era != 0
            && ordinal != 0
            && !extent.contains(&0)
            && extent == [texture.width(), texture.height()])
        .then_some(Self {
            lease: scene.support_lease?,
            era,
            ordinal,
            extent,
        })
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Windows {
    terrain: Vec<Window>,
    standard: Vec<(Window, Vec<usize>)>,
}

// On this receiver bind iterates facts.models once, inserting at most one DrawGpu per
// model, and checks standard_program_draw before every insertion. Count equality proves
// this window binds every member of the filtered sequence, including in its own bundle.
fn meshes(m: &sm::StandardWindow) -> Option<Vec<usize>> {
    let facts = m.facts();
    let mut indices = Vec::new();
    for model in &facts.models {
        if sm::standard_program_draw(model.mesh, facts.alpha_threshold_first) {
            if model.mesh == 0 || model.index_count == 0 || indices.contains(&model.mesh) {
                return None;
            }
            indices.push(model.mesh);
        }
    }
    (indices.len() == m.draw_count()).then_some(indices)
}

fn same_floors(before: &Floors, after: &Floors) -> bool {
    before.len() == after.len()
        && before
            .iter()
            .all(|(k, a)| after.get(k).is_some_and(|b| Arc::ptr_eq(a, b)))
}

pub(in super::super) struct Forecast {
    request: Arc<()>,
    stamp: Stamp,
    windows: Windows,
    floors: Floors,
    platform: Fields,
    platform_draw: (usize, Vec<usize>),
    // Source rows are immutable Arc<Value>s. A replaced row may describe a different placement.
    rows: BTreeMap<String, Arc<Value>>,
}

// No method here can place a body or certify presentation.
impl Forecast {
    pub(in super::super) fn freeze(
        scene: &mut Scene,
        src: &Source,
        ordinal: u64,
        eye_xz: [f32; 2],
        test: &dyn Fn(&[f32; 4]) -> bool,
        platform: Option<Fields>,
        matches: impl Fn(&Value) -> bool,
    ) -> Option<Self> {
        scene.support_request = None;
        scene.support_submitted = None;
        let platform = platform?;
        let stamp = Stamp::current(scene, ordinal)?;
        if eye_xz.iter().any(|v| !v.is_finite())
            || !Arc::ptr_eq(
                src.floor.fields.get("harrogath-arrival-platform")?,
                &platform.1,
            )
        {
            return None;
        }
        let order = terrain_draw_order(
            eye_xz,
            scene
                .bound
                .iter()
                .filter(|(_, w)| test(&w.bounds))
                .map(|(k, w)| (k.as_str(), w.bounds)),
            scene.ring.capacity() as usize,
        );
        let mut windows = Windows::default();
        let mut rows = BTreeMap::new();
        let mut platform_draw = None;
        for key in order.drawn {
            let terrain = scene.bound.get(key)?;
            let prepared = &src.prepared.get(key)?.window;
            terrain.check().ok()?;
            if terrain.window() != prepared
                || prepared.key != key
                || !src.floor.fields.contains_key(key)
            {
                return None;
            }
            windows.terrain.push(prepared.clone());
            let row = src.rows.get(key)?;
            rows.insert(key.to_owned(), row.clone());
            let draws = row["provenance"]["bankDraws"].as_array()?;
            let parts: Vec<_> = draws
                .iter()
                .enumerate()
                .filter(|(_, d)| matches(d))
                .map(|(index, _)| index + 1)
                .collect();
            if let Some(m) = scene.bound_models.get(key) {
                m.check().ok()?;
                let admitted = meshes(m)?;
                if m.window() != prepared || !parts.iter().all(|mesh| admitted.contains(mesh)) {
                    return None;
                }
                if !parts.is_empty() && platform_draw.replace((windows.standard.len(), parts)).is_some() {
                    return None;
                }
                windows.standard.push((prepared.clone(), admitted));
            } else if !parts.is_empty() {
                return None;
            }
        }
        let platform_draw = platform_draw?;
        let request = Arc::new(());
        scene.support_request = Some((ordinal, request.clone()));
        Some(Self {
            request,
            stamp,
            windows,
            floors: src.floor.fields.clone(),
            platform,
            platform_draw,
            rows,
        })
    }

    pub(in super::super) fn matches_submission(
        self,
        scene: &mut Scene,
        ordinal: u64,
        platform: Fields,
    ) -> Option<CheckedDraws> {
        if scene.frame_now != ordinal
            || Stamp::current(scene, ordinal) != Some(self.stamp)
            || !scene
                .support_submitted
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(&s.request, &self.request))
        {
            return None;
        }
        let actual = scene.support_submitted.take()?;
        (self.stamp == actual.stamp
            && self.windows == actual.windows
            && Arc::ptr_eq(&self.platform.0, &platform.0)
            && Arc::ptr_eq(&self.platform.1, &platform.1)
            && same_floors(&self.floors, &actual.floors)
            && self.rows.len() == actual.rows.len()
            && self
                .rows
                .iter()
                .all(|(k, row)| actual.rows.get(k).is_some_and(|r| Arc::ptr_eq(row, r)))).then_some(CheckedDraws {
                    windows: actual.windows, floors: actual.floors,
                    platform: platform.1, platform_draw: self.platform_draw,
                })
    }
}

/// Draw roles retain the exact order used for worker command-buffer attribution.
pub(in super::super) struct CheckedDraws {
    windows: Windows,
    floors: Floors,
    platform: Arc<HeightField>,
    platform_draw: (usize, Vec<usize>),
}

impl CheckedDraws {
    pub(in super::super) fn supplier(&self, field: &Arc<HeightField>) -> Option<Value> {
        if Arc::ptr_eq(field, &self.platform) {
            let (slot, meshes) = &self.platform_draw;
            let (window, _) = self.windows.standard.get(*slot)?;
            return Some(serde_json::json!({"role":"Standard","slot":slot,"window":window.key,
                "content":window.content,"meshes":meshes,"field":"harrogath-arrival-platform"}));
        }
        let mut candidates = self.windows.terrain.iter().enumerate().filter(|(_, w)|
            self.floors.get(&w.key).is_some_and(|held| Arc::ptr_eq(held, field)));
        let (slot, window) = candidates.next()?;
        candidates.next().is_none().then(|| serde_json::json!({"role":"Terrain","slot":slot,
            "window":window.key,"content":window.content}))
    }
}

pub(super) struct Recording {
    request: Arc<()>,
    stamp: Stamp,
    windows: Windows,
    valid: bool,
}

impl Recording {
    pub(super) fn begin(scene: &mut Scene, ordinal: u64) -> Option<Self> {
        let (expected, request) = scene.support_request.take()?;
        let stamp = Stamp::current(scene, ordinal)?;
        (ordinal == expected).then_some(Self {
            request,
            stamp,
            windows: Windows::default(),
            valid: true,
        })
    }

    pub(super) fn terrain(&mut self, w: &Window) {
        self.windows.terrain.push(w.clone());
    }

    pub(super) fn standard(&mut self, m: &sm::StandardWindow) {
        if let Some(indices) = meshes(m) {
            self.windows.standard.push((m.window().clone(), indices));
        } else {
            self.valid = false;
        }
    }

    pub(super) fn submitted(
        self,
        scene: &Scene,
        src: &Source,
        ordinal: u64,
        missing: usize,
    ) -> Option<Submitted> {
        let stamp = Stamp::current(scene, ordinal)?;
        if !self.valid || stamp != self.stamp || missing != 0 {
            return None;
        }
        let rows = self
            .windows
            .terrain
            .iter()
            .map(|w| {
                let key = &w.key;
                if src.prepared.get(key)?.window != *w || !src.floor.fields.contains_key(key) {
                    return None;
                }
                Some((key.clone(), src.rows.get(key)?.clone()))
            })
            .collect::<Option<_>>()?;
        Some(Submitted {
            request: self.request,
            stamp,
            windows: self.windows,
            floors: src.floor.fields.clone(),
            rows,
        })
    }
}

pub(super) struct Submitted {
    request: Arc<()>,
    stamp: Stamp,
    windows: Windows,
    floors: Floors,
    rows: BTreeMap<String, Arc<Value>>,
}
