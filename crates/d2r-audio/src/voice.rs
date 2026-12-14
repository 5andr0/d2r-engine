//! Bounded mixer core. Device access is serialized by the internal stream owner.
use crate::{
    decode::Pcm,
    prepare::{Clip, PitchPolicy},
    Error,
};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, RwLock,
    },
};
static INCARNATION: AtomicU64 = AtomicU64::new(1);
#[derive(Debug)]
pub struct Authority {
    generation: AtomicU64,
    live: AtomicBool,
    // Dedicated source-commit gate, never a world/file or device-callback lock.
    // Steam worker holds read guards while committing one bounded audio block.
    commit_gate: RwLock<()>,
}
impl Default for Authority {
    fn default() -> Self {
        Self {
            generation: AtomicU64::new(1),
            live: AtomicBool::new(true),
            commit_gate: RwLock::new(()),
        }
    }
}
impl Authority {
    pub fn advance(&self, expected: u64) -> bool {
        let Ok(_gate) = self.commit_gate.write() else {
            self.live.store(false, Ordering::Release);
            return false;
        };
        expected < u64::MAX
            && self.live.load(Ordering::Acquire)
            && self
                .generation
                .compare_exchange(expected, expected + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
    }
    pub fn revoke(&self) {
        let _gate = self.commit_gate.write().unwrap_or_else(|e| e.into_inner());
        self.live.store(false, Ordering::Release);
    }
    #[cfg(feature = "steam-audio")]
    pub(crate) fn lock_commit(&self) -> Result<std::sync::RwLockReadGuard<'_, ()>, ()> {
        self.commit_gate.read().map_err(|_| ())
    }
    pub fn current(&self, g: u64) -> bool {
        self.live.load(Ordering::Acquire) && self.generation.load(Ordering::Acquire) == g
    }
}
#[derive(Clone, Debug)]
pub struct Guard {
    pub authority: Arc<Authority>,
    pub generation: u64,
}
impl Guard {
    fn current(&self) -> bool {
        self.authority.current(self.generation)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub session: String,
    pub emitter: String,
    pub actor: String,
    pub member_generation: u64,
    pub actor_generation: u64,
    pub tick: u64,
    pub publication: u64,
}
fn text(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}
impl Binding {
    fn valid(&self) -> bool {
        text(&self.session)
            && text(&self.emitter)
            && text(&self.actor)
            && self.member_generation > 0
            && self.actor_generation > 0
            && self.publication > 0
    }
    fn continues(&self, b: &Self) -> bool {
        self.session == b.session
            && self.emitter == b.emitter
            && self.actor == b.actor
            && self.member_generation == b.member_generation
            && self.actor_generation == b.actor_generation
            && b.tick >= self.tick
            && b.publication >= self.publication
    }
}
/// Coordinates are provenance only; matrix is supplied by a separately proved
/// host spatial stage. No projection or falloff is inferred here.
#[derive(Clone, Debug)]
pub struct Position {
    pub frame: String,
    pub relative: [f32; 3],
    pub listener: [f32; 3],
    pub matrix: [f32; 4],
}
impl Position {
    fn valid(&self) -> bool {
        text(&self.frame)
            && self
                .relative
                .iter()
                .chain(&self.listener)
                .all(|x| x.is_finite())
            && self.matrix.iter().all(|x| x.is_finite() && x.abs() <= 4.0)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct VoiceId {
    incarnation: u64,
    sequence: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Natural,
    Cancelled,
    Stopped,
    Revoked,
    OwnerClosed,
    DeviceClosed,
    DeviceFailure,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", content = "reason", rename_all = "snake_case")]
pub enum Kind {
    Started,
    Ended(Reason),
    Failed(Reason),
}
#[derive(Debug)]
pub struct Event {
    pub voice: VoiceId,
    pub kind: Kind,
    pub cursor: usize,
    pub source: Arc<Pcm>,
    pub clip: Arc<Clip>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum ResultCode {
    Accepted,
    Stale,
    IgnoredRetired,
    UnknownVoice,
    Closed,
    Invalid,
    Capacity,
    UnsupportedRate,
    DeviceUnavailable,
    WrongThread,
}
struct Voice {
    id: VoiceId,
    clip: Arc<Clip>,
    gain: f32,
    binding: Binding,
    guard: Guard,
    position: Position,
    cursor: usize,
    started: bool,
    terminal: bool,
}
pub struct Mixer {
    incarnation: u64,
    issued: u64,
    rate: u32,
    master: f32,
    capacity: usize,
    voices: Vec<Voice>,
    events: VecDeque<Event>,
    closed: bool,
    backend_failed: bool,
}
impl Mixer {
    /// Host master and its provenance are mandatory; no original defaults.
    pub fn new(
        rate: u32,
        capacity: usize,
        master: f32,
        host_provenance: &str,
    ) -> Result<Self, Error> {
        if !(8000..=192000).contains(&rate)
            || !(1..=256).contains(&capacity)
            || !master.is_finite()
            || !(0.0..=1.0).contains(&master)
            || !text(host_provenance)
        {
            return Err(Error::Input("host mixer config"));
        }
        let incarnation = INCARNATION
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .map_err(|_| Error::Input("incarnation exhausted"))?;
        Ok(Self {
            incarnation,
            issued: 0,
            rate,
            master,
            capacity,
            voices: Vec::with_capacity(capacity),
            events: VecDeque::with_capacity(2 * capacity),
            closed: false,
            backend_failed: false,
        })
    }
    /// Explicit request only. Pitch other than100 and rate conversion currently
    /// fail; callers must not discard a source cue's pitch to force acceptance.
    pub fn start(
        &mut self,
        source: Arc<Pcm>,
        pitch_percent: u32,
        gain: f32,
        binding: Binding,
        guard: Guard,
        position: Position,
    ) -> Result<VoiceId, ResultCode> {
        if self.closed {
            return Err(ResultCode::Closed);
        }
        if self.backend_failed {
            return Err(ResultCode::DeviceUnavailable);
        }
        if pitch_percent != 100 || source.rate() != self.rate {
            return Err(ResultCode::UnsupportedRate);
        }
        let clip = Clip::prepare(source, pitch_percent, PitchPolicy::ExactRateOnly)
            .map_err(|_| ResultCode::Invalid)?;
        self.start_prepared(clip, gain, binding, guard, position)
    }
    /// Prepared original PCM remains strongly held through the terminal event.
    pub fn start_prepared(
        &mut self,
        clip: Arc<Clip>,
        gain: f32,
        binding: Binding,
        guard: Guard,
        position: Position,
    ) -> Result<VoiceId, ResultCode> {
        if self.closed {
            return Err(ResultCode::Closed);
        }
        if self.backend_failed {
            return Err(ResultCode::DeviceUnavailable);
        }
        if !binding.valid()
            || !position.valid()
            || !gain.is_finite()
            || !(0.0..=4.0).contains(&gain)
        {
            return Err(ResultCode::Invalid);
        }
        if !guard.current() {
            return Err(ResultCode::Stale);
        }
        if clip.rate() != self.rate {
            return Err(ResultCode::UnsupportedRate);
        }
        if self.voices.len() == self.capacity {
            return Err(ResultCode::Capacity);
        }
        self.issued = self.issued.checked_add(1).ok_or(ResultCode::Capacity)?;
        let id = VoiceId {
            incarnation: self.incarnation,
            sequence: self.issued,
        };
        self.voices.push(Voice {
            id,
            clip,
            gain,
            binding,
            guard,
            position,
            cursor: 0,
            started: false,
            terminal: false,
        });
        Ok(id)
    }
    fn absent(&self, id: VoiceId) -> ResultCode {
        if id.incarnation == self.incarnation && id.sequence > 0 && id.sequence <= self.issued {
            ResultCode::IgnoredRetired
        } else {
            ResultCode::UnknownVoice
        }
    }
    pub fn update_position(
        &mut self,
        id: VoiceId,
        binding: Binding,
        guard: Guard,
        position: Position,
    ) -> ResultCode {
        if self.closed {
            return ResultCode::Closed;
        }
        let Some(v) = self.voices.iter_mut().find(|v| v.id == id) else {
            return self.absent(id);
        };
        if v.terminal {
            return ResultCode::IgnoredRetired;
        }
        if !binding.valid() || !position.valid() {
            return ResultCode::Invalid;
        }
        if !v.binding.continues(&binding)
            || v.position.frame != position.frame
            || !Arc::ptr_eq(&v.guard.authority, &guard.authority)
            || !guard.current()
        {
            return ResultCode::Stale;
        }
        v.binding = binding;
        v.guard = guard;
        v.position = position;
        ResultCode::Accepted
    }
    fn end(v: &mut Voice, events: &mut VecDeque<Event>, reason: Reason) {
        if !v.terminal {
            v.terminal = true;
            events.push_back(Event {
                voice: v.id,
                kind: if reason == Reason::DeviceFailure {
                    Kind::Failed(reason)
                } else {
                    Kind::Ended(reason)
                },
                cursor: v.cursor,
                source: v.clip.source().clone(),
                clip: v.clip.clone(),
            });
        }
    }
    pub fn stop(&mut self, id: VoiceId) -> ResultCode {
        if self.closed {
            return ResultCode::Closed;
        }
        let Some(v) = self.voices.iter_mut().find(|v| v.id == id) else {
            return self.absent(id);
        };
        if v.terminal {
            return ResultCode::IgnoredRetired;
        }
        let reason = if v.started {
            Reason::Stopped
        } else {
            Reason::Cancelled
        };
        Self::end(v, &mut self.events, reason);
        ResultCode::Accepted
    }
    /// One authority check per bounded256-frame block, matching's supported
    /// block-boundary acceptance. A later external effect needs its own gate.
    pub fn render_offline(&mut self, stereo: &mut [f32]) -> Result<(), Error> {
        if stereo.len() % 2 != 0 {
            return Err(Error::Input("stereo output extent"));
        }
        stereo.fill(0.0);
        if self.closed {
            return Ok(());
        }
        for block in stereo.chunks_mut(512) {
            for v in &mut self.voices {
                if v.terminal {
                    continue;
                }
                if !v.guard.current() {
                    Self::end(v, &mut self.events, Reason::Revoked);
                    continue;
                }
                if !v.started {
                    v.started = true;
                    self.events.push_back(Event {
                        voice: v.id,
                        kind: Kind::Started,
                        cursor: v.cursor,
                        source: v.clip.source().clone(),
                        clip: v.clip.clone(),
                    });
                }
                let n = (block.len() / 2).min(v.clip.frames() - v.cursor);
                let gain = v.gain * self.master;
                for i in 0..n {
                    let mut left = 0.0;
                    let mut right = 0.0;
                    for c in 0..v.clip.channels() {
                        let sample =
                            v.clip.samples()[(v.cursor + i) * v.clip.channels() + c] * gain;
                        left += sample * v.position.matrix[c * 2];
                        right += sample * v.position.matrix[c * 2 + 1];
                    }
                    block[2 * i] += left;
                    block[2 * i + 1] += right;
                }
                v.cursor += n;
                if v.cursor == v.clip.frames() {
                    Self::end(v, &mut self.events, Reason::Natural);
                }
            }
        }
        Ok(())
    }
    /// Only the owner drains; terminal event's Arc retains PCM through final use.
    pub fn poll(&mut self) -> Option<Event> {
        let e = self.events.pop_front()?;
        if matches!(e.kind, Kind::Ended(_) | Kind::Failed(_)) {
            self.voices.retain(|v| v.id != e.voice);
        }
        Some(e)
    }
    pub fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            for v in &mut self.voices {
                Self::end(v, &mut self.events, Reason::OwnerClosed);
            }
        }
    }
    pub(crate) fn fail_backend(&mut self) {
        self.backend_failed = true;
        for v in &mut self.voices {
            Self::end(v, &mut self.events, Reason::DeviceFailure);
        }
    }
    pub(crate) fn reset_backend(&mut self) {
        self.backend_failed = false;
    }
    pub(crate) fn detach_backend(&mut self) {
        for v in &mut self.voices {
            Self::end(v, &mut self.events, Reason::DeviceClosed);
        }
    }
    pub fn output_rate(&self) -> u32 {
        self.rate
    }
    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }
    pub fn active_count(&self) -> usize {
        self.voices.iter().filter(|v| !v.terminal).count()
    }
}
