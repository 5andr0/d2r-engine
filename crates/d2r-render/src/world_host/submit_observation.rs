//! One checked flush of the early submitter. Only the frame owner can identify the
//! commands recorded into an encoder. A queue submission index does not attest present.
use super::{Inner, Msg, SegmentQueue};
use std::ops::Range;
use std::sync::{Arc, mpsc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) struct WorkerScope {
    pub ordinal: u64,
    pub lease: (u64, u64),
    pub era: u64,
    pub output: [u32; 2],
}

pub(super) struct Run {
    pub(super) segments: Range<u64>,
    pub(super) index: wgpu::SubmissionIndex,
}

pub(in super::super) struct WorkerFrame {
    scope: Arc<WorkerScope>,
    start: u64,
    received: mpsc::Receiver<Run>,
}

/// Issued only for an encoder handed to this queue by a successful push.
#[derive(Clone)]
pub(in super::super) struct SegmentMark {
    scope: Arc<WorkerScope>,
    sequence: u64,
}

pub(in super::super) struct WorkerSubmissions {
    scope: Arc<WorkerScope>,
    runs: Vec<Run>,
}

/// Ordered by actual submit calls on this queue. Offsets refer to buffers within
/// a submission. Multiple recorded commands may share one buffer.
pub(in super::super) struct SubmissionGroup<'a> {
    pub index: &'a wgpu::SubmissionIndex,
    /// (position in caller's marks, buffer offset within this submission)
    pub buffers: Vec<(usize, u64)>,
}

impl SegmentQueue {
    /// Arm before the first push of the requested frame. An outstanding batch
    /// after an abandoned frame must first drain through the ordinary path.
    pub(in super::super) fn observe_worker_frame(
        &mut self,
        scope: WorkerScope,
    ) -> Option<WorkerFrame> {
        let Inner::Early(e) = &mut self.inner else {
            return None;
        };
        if scope.ordinal == 0
            || scope.era == 0
            || scope.output.contains(&0)
            || e.frame_base != e.next
            || e.jobs.is_none()
        {
            return None;
        }
        let (sender, received) = mpsc::channel();
        e.to_submitter.as_ref()?.send(Msg::Observe(sender)).ok()?;
        let scope = Arc::new(scope);
        e.observing = Some(scope.clone());
        Some(WorkerFrame {
            scope,
            start: e.next,
            received,
        })
    }

    /// Always perform the original push, even for an expired observation.
    pub(in super::super) fn push_observed(
        &mut self,
        frame: &WorkerFrame,
        encoder: wgpu::CommandEncoder,
        tag: Option<usize>,
    ) -> Option<SegmentMark> {
        self.flush_belt();
        let sequence = match &self.inner {
            Inner::Early(e) => Some(e.next),
            Inner::Former(_) => None,
        };
        match tag {
            Some(tag) => self.push_tag(encoder, tag),
            None => self.push(encoder),
        }
        let Inner::Early(e) = &self.inner else {
            return None;
        };
        let sequence = sequence?;
        (sequence.checked_add(1) == Some(e.next)
            && e.observing
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(s, &frame.scope)))
        .then(|| SegmentMark {
            scope: frame.scope.clone(),
            sequence,
        })
    }

    /// Flush exactly as collect_checked does, including on a stale request.
    /// The caller still owns any buffers returned in caller-submit mode.
    pub(in super::super) fn collect_observed_checked(
        &mut self,
        frame: WorkerFrame,
        current: Option<WorkerScope>,
    ) -> Result<(Vec<wgpu::CommandBuffer>, Option<WorkerSubmissions>), String> {
        let end = match &self.inner {
            Inner::Early(e)
                if current.as_ref() == Some(&*frame.scope)
                    && e.frame_base == frame.start
                    && e.jobs.is_some()
                    && e.observing
                        .as_ref()
                        .is_some_and(|s| Arc::ptr_eq(s, &frame.scope)) =>
            {
                Some(e.next)
            }
            _ => None,
        };
        let commands = self.collect_checked()?;
        Ok((commands, end.and_then(|end| frame.complete(end))))
    }
}

impl WorkerFrame {
    fn complete(self, end: u64) -> Option<WorkerSubmissions> {
        let mut next = self.start;
        let mut runs = Vec::new();
        loop {
            match self.received.try_recv() {
                Ok(run)
                    if run.segments.start == next
                        && next < run.segments.end
                        && run.segments.end <= end =>
                {
                    next = run.segments.end;
                    runs.push(run);
                }
                Err(mpsc::TryRecvError::Disconnected) => break,
                _ => return None,
            }
        }
        (next == end && !runs.is_empty()).then_some(WorkerSubmissions {
            scope: self.scope,
            runs,
        })
    }
}

impl WorkerSubmissions {
    /// All requested marks must resolve in this observation. One group means
    /// the same submission. Multiple groups preserve their actual queue order.
    pub(in super::super) fn groups(
        &self,
        current: WorkerScope,
        marks: &[SegmentMark],
    ) -> Option<Vec<SubmissionGroup<'_>>> {
        if *self.scope != current
            || marks.is_empty()
            || marks.iter().any(|m| !Arc::ptr_eq(&self.scope, &m.scope))
        {
            return None;
        }
        let mut groups = Vec::new();
        let mut matched = 0;
        for run in &self.runs {
            let mut buffers = Vec::new();
            for (position, mark) in marks.iter().enumerate() {
                if run.segments.contains(&mark.sequence) {
                    buffers.push((position, mark.sequence - run.segments.start));
                }
            }
            if !buffers.is_empty() {
                matched += buffers.len();
                groups.push(SubmissionGroup {
                    index: &run.index,
                    buffers,
                });
            }
        }
        (matched == marks.len()).then_some(groups)
    }
}
