//! One diagnostic request for the connected local body. The caller arms it before sampling.
//! Fallback identity comes from the cached actor binding. Its bank root is a draw coordinate.
use super::super::submit::{
    SegmentQueue,
    observation::{SegmentMark, WorkerFrame, WorkerScope, WorkerSubmissions},
};
use super::super::others::fitted_body;
use crate::{map_viewer::HeightField, world_frame::LocalHero};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) struct Scope {
    pub ordinal: u64,
    pub lease: (u64, u64),
    pub era: u64,
    pub output: [u32; 2],
}

impl Scope {
    pub(in super::super) fn with_owner(self, (player, assignment): (u32, u64)) -> fitted_body::Scope {
        fitted_body::Scope { ordinal: self.ordinal, lease: self.lease, era: self.era,
            output: self.output, player, assignment }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(in super::super) struct Camera {
    pub host_view: [f32; 16],
    pub host_projection: [f32; 16],
    pub view: [f32; 16],
    pub projection: [f32; 16],
    pub extent: [u32; 2],
    pub scene_focus: [f32; 3],
    pub streaming_anchor: Option<[f32; 2]>,
}

impl Camera {
    fn valid(&self) -> bool {
        !self.extent.contains(&0)
            && self
                .host_view
                .iter()
                .chain(&self.host_projection)
                .chain(&self.view)
                .chain(&self.projection)
                .chain(&self.scene_focus)
                .chain(self.streaming_anchor.iter().flatten())
                .all(|v| v.is_finite())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Unknown {
    NoIdentifiedBody,
    FittedOrOtherActor,
    ResidentOwnership,
    StageOrRecordMismatch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) enum Body {
    Fallback {
        hero: LocalHero,
        generation: u64,
        root: [f32; 3],
    },
    Fitted(fitted_body::Body),
    Unknown(Unknown),
}

pub(super) struct Request {
    pub scope: Scope,
    pub sampled: Option<LocalHero>,
}

impl From<Scope> for WorkerScope {
    fn from(scope: Scope) -> Self {
        Self {
            ordinal: scope.ordinal,
            lease: scope.lease,
            era: scope.era,
            output: scope.output,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum ColourRecord {
    // Position in the respective ordered draw list checked by the support forecast.
    Terrain(usize),
    Standard(usize),
    FallbackBody,
    FittedBody,
}

#[derive(Debug)]
pub(in super::super) struct ColourGroup {
    pub index: wgpu::SubmissionIndex,
    pub records: Vec<(ColourRecord, u64)>, // buffer offset within this submission
}

#[derive(Debug)]
pub(in super::super) enum Submission {
    Caller(wgpu::SubmissionIndex),
    WorkerSingle(ColourGroup),
    WorkerOrdered(Vec<ColourGroup>),
}

impl Submission {
    /// Actual group order and buffer offsets. Caller collection only identifies its submit.
    pub(in super::super) fn command_rows(&self) -> serde_json::Value {
        use serde_json::json;
        let groups = match self {
            Self::Caller(index) => return json!({"mode":"caller","queue_submit":format!("{index:?}")}),
            Self::WorkerSingle(group) => std::slice::from_ref(group),
            Self::WorkerOrdered(groups) => groups.as_slice(),
        };
        let groups: Vec<_> = groups.iter().map(|g| {
            let records: Vec<_> = g.records.iter().map(|(role, offset)| {
                let (name, slot) = match *role {
                    ColourRecord::Terrain(n) => ("Terrain", Some(n)),
                    ColourRecord::Standard(n) => ("Standard", Some(n)),
                    ColourRecord::FittedBody => ("FittedBody", None),
                    ColourRecord::FallbackBody => ("FallbackBody", None),
                };
                json!({"role":name,"slot":slot,"buffer_offset":offset})
            }).collect();
            json!({"queue_submit":format!("{:?}", g.index),"records":records})
        }).collect();
        json!({"mode":"worker","groups":groups})
    }

    /// Resolve the group containing this exact worker role. Caller mode submits the whole scene together.
    fn fitted_index(&self) -> Option<&wgpu::SubmissionIndex> {
        let groups = match self {
            Self::Caller(index) => return Some(index),
            Self::WorkerSingle(group) => std::slice::from_ref(group),
            Self::WorkerOrdered(groups) => groups.as_slice(),
        };
        let mut indices = groups.iter().flat_map(|group| group.records.iter()
            .filter(|(role, _)| *role == ColourRecord::FittedBody).map(|_| &group.index));
        let index = indices.next()?;
        indices.next().is_none().then_some(index)
    }

    pub(super) fn caller(
        collected_scene_segments: bool,
        index: wgpu::SubmissionIndex,
    ) -> Option<Self> {
        collected_scene_segments.then_some(Self::Caller(index))
    }
}

/// Lives on the frame stack, from before the first push until successful frame completion.
pub(super) struct WorkerColour {
    frame: Option<WorkerFrame>,
    collected: Option<WorkerSubmissions>,
    records: Vec<ColourRecord>,
    // Marks cover a prefix of records. The remaining records belong to the open encoder.
    marks: Vec<SegmentMark>,
    failed_push: bool,
    expected_terrain: usize,
    expected_standard: usize,
}

impl WorkerColour {
    pub(super) fn arm(
        queue: &mut SegmentQueue,
        recording: &Recording,
        current: Scope,
        expected_terrain: usize,
        expected_standard: usize,
    ) -> Option<Self> {
        if current != recording.scope {
            return None;
        }
        Some(Self {
            frame: Some(queue.observe_worker_frame(current.into())?),
            collected: None,
            records: Vec::new(),
            marks: Vec::new(),
            failed_push: false,
            expected_terrain,
            expected_standard,
        })
    }

    pub(super) fn record(&mut self, role: ColourRecord) {
        self.records.push(role);
    }

    pub(super) fn push(
        worker: Option<&mut Self>,
        queue: &mut SegmentQueue,
        encoder: wgpu::CommandEncoder,
        tag: Option<usize>,
    ) {
        if let Some(worker) = worker
            && let Some(frame) = &worker.frame
            && !worker.failed_push
            && worker.marks.len() < worker.records.len()
        {
            match queue.push_observed(frame, encoder, tag) {
                Some(mark) => worker.marks.resize(worker.records.len(), mark),
                None => worker.failed_push = true,
            }
        } else if let Some(tag) = tag {
            queue.push_tag(encoder, tag);
        } else {
            queue.push(encoder);
        }
    }

    pub(super) fn collect(
        worker: Option<&mut Self>,
        queue: &mut SegmentQueue,
        current: impl FnOnce() -> Option<Scope>,
    ) -> Result<Vec<wgpu::CommandBuffer>, String> {
        if let Some(worker) = worker {
            // A second collect has no custody of the previously submitted scene.
            worker.collected = None;
            if let Some(frame) = worker.frame.take() {
                let (commands, proof) =
                    queue.collect_observed_checked(frame, current().map(Into::into))?;
                worker.collected = proof;
                return Ok(commands);
            }
        }
        queue.collect_checked()
    }

    pub(super) fn finish(self, current: Scope) -> Option<Submission> {
        if self.failed_push
            || self.marks.len() != self.records.len()
            || self.expected_terrain == 0
            || self.expected_standard == 0
        {
            return None;
        }
        let (mut terrain_seen, mut standard_seen, mut body_seen) = (0, 0, false);
        for &record in &self.records {
            match record {
                ColourRecord::Terrain(n) if n == terrain_seen => terrain_seen += 1,
                ColourRecord::Standard(n) if n == standard_seen => standard_seen += 1,
                ColourRecord::FallbackBody | ColourRecord::FittedBody if !body_seen => body_seen = true,
                _ => return None,
            }
        }
        if !body_seen
            || terrain_seen != self.expected_terrain
            || standard_seen != self.expected_standard
        {
            return None;
        }
        let proof = self.collected?;
        let mut groups: Vec<_> = proof
            .groups(current.into(), &self.marks)?
            .into_iter()
            .map(|g| ColourGroup {
                index: g.index.clone(),
                records: g
                    .buffers
                    .into_iter()
                    .map(|(i, offset)| (self.records[i], offset))
                    .collect(),
            })
            .collect();
        match groups.len() {
            0 => None,
            1 => Some(Submission::WorkerSingle(groups.pop()?)),
            _ => Some(Submission::WorkerOrdered(groups)),
        }
    }
}

pub(super) struct Recording {
    scope: Scope,
    camera: Camera,
    sampled: Option<LocalHero>,
    pub(super) attached_world: Option<Arc<HeightField>>,
    staged: Option<([f32; 3], u64)>,
    body: Body,
}

impl Request {
    pub(super) fn begin(self, scope: Scope, camera: Camera) -> Option<Recording> {
        (self.scope == scope
            && scope.ordinal != 0
            && scope.era != 0
            && !scope.output.contains(&0)
            && camera.valid())
        .then_some(Recording {
            scope,
            camera,
            sampled: self.sampled,
            attached_world: None,
            staged: None,
            body: Body::Unknown(Unknown::NoIdentifiedBody),
        })
    }
}

impl Recording {
    pub(super) fn stage_fallback(&mut self, root: [f32; 3], generation: u64) {
        self.staged = root.iter().all(|n| n.is_finite()).then_some((root, generation));
    }

    pub(super) fn sampled(&self) -> Option<LocalHero> {
        self.sampled
    }

    pub(super) fn record_fallback(
        &mut self,
        recorded: Option<([f32; 3], u64)>,
        resident: bool,
        other: bool,
    ) -> bool {
        self.body = match (self.sampled, self.staged, recorded) {
            _ if resident => Body::Unknown(Unknown::ResidentOwnership),
            _ if other => Body::Unknown(Unknown::FittedOrOtherActor),
            (Some(hero), Some((root, generation)), Some(actual))
                if (root, generation) == actual && hero.ground_hd.iter().all(|v| v.is_finite()) =>
            {
                Body::Fallback {
                    hero,
                    generation,
                    root,
                }
            }
            (None, None, None) => Body::Unknown(Unknown::NoIdentifiedBody),
            _ => Body::Unknown(Unknown::StageOrRecordMismatch),
        };
        matches!(self.body, Body::Fallback { .. })
    }

    pub(super) fn join_fitted(
        &mut self,
        current: fitted_body::Scope,
        segment: &fitted_body::ColourSegment,
        recorded: fitted_body::Recorded,
        submission: &Submission,
    ) {
        if self.sampled.is_none() && self.staged.is_none()
            && matches!(self.body, Body::Unknown(Unknown::FittedOrOtherActor | Unknown::NoIdentifiedBody))
            && let Some(index) = submission.fitted_index()
            && let Some((body, _)) = recorded.at_submission(current, Some((segment, index)))
        {
            self.body = Body::Fitted(body);
        }
    }

    pub(super) fn submitted(
        self,
        submission: Option<Submission>,
    ) -> Option<(Submission, Submitted)> {
        let submission = submission?;
        if !matches!(submission, Submission::Caller(_))
            && !matches!(self.body, Body::Fallback { .. } | Body::Fitted(_))
        {
            return None;
        }
        Some((
            submission,
            Submitted {
                scope: self.scope,
                camera: self.camera,
                body: self.body,
                attached_world: self.attached_world?,
            },
        ))
    }
}

pub(in super::super) struct Submitted {
    pub scope: Scope,
    pub camera: Camera,
    pub body: Body,
    // Source attachment only. The support draw commands are checked by Forecast::matches_submission.
    attached_world: Arc<HeightField>,
}

impl Submitted {
    /// Compare a caller's requested body and camera only after the actual command/support join.
    pub(in super::super) fn matches_fallback(
        &self,
        camera: &Camera,
        hero: LocalHero,
        generation: u64,
        root: [f32; 3],
    ) -> bool {
        self.camera == *camera
            && self.body
                == (Body::Fallback {
                    hero,
                    generation,
                    root,
                })
    }

    /// The host supplies its own live assignment and the camera observed by its callback.
    pub(in super::super) fn local_body(
        &self, current: Scope, owner: (u32, u64), hero: LocalHero, camera: Camera,
    ) -> Option<Body> {
        if self.scope != current || self.camera != camera || hero.player != owner.0 {
            return None;
        }
        match self.body {
            Body::Fallback { hero: drawn, generation, .. } if drawn == hero && generation == owner.1 => Some(self.body),
            Body::Fitted(body) if body.hero == hero && body.scope == current.with_owner(owner) => Some(self.body),
            _ => None,
        }
    }

    pub(super) fn current(&self, scope: Scope, world: &Arc<HeightField>) -> bool {
        self.scope == scope && Arc::ptr_eq(&self.attached_world, world)
    }
}
