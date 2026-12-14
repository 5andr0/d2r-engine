//! One internal mutex; no user callbacks/world/file locks on the render path.
//! Bounded preallocated core, not a hard-real-time or lock-free guarantee.
use crate::{decode::Pcm, prepare::Clip, voice::*, Error};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

struct Active {
    token: u64,
    failed: Arc<AtomicBool>,
}
struct State {
    mixer: Mixer,
    active: Option<Active>,
    issued: u64,
}
struct Inner {
    state: Mutex<State>,
    owner: std::thread::ThreadId,
}
/// Sticky health of one backend attachment, independent of voice terminals.
/// Keep through teardown and check on the owner before reporting playback
/// success. A successful read observes errors published before that read only.
#[derive(Clone)]
pub struct BackendHealth {
    failed: Arc<AtomicBool>,
}
impl BackendHealth {
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
    pub fn check(&self) -> Result<(), Error> {
        if self.failed() {
            Err(Error::Input("backend attachment reported failure"))
        } else {
            Ok(())
        }
    }
}
#[derive(Clone)]
pub struct SharedMixer {
    inner: Arc<Inner>,
}
impl SharedMixer {
    fn on_owner(&self) -> bool {
        std::thread::current().id() == self.inner.owner
    }
    pub fn new(mixer: Mixer) -> Self {
        Self {
            inner: Arc::new(Inner {
                owner: std::thread::current().id(),
                state: Mutex::new(State {
                    mixer,
                    active: None,
                    issued: 0,
                }),
            }),
        }
    }
    fn pump(state: &mut State) {
        if state
            .active
            .as_ref()
            .is_some_and(|a| a.failed.load(Ordering::Acquire))
        {
            state.mixer.fail_backend();
        }
    }
    pub fn start(
        &self,
        source: Arc<Pcm>,
        pitch: u32,
        gain: f32,
        binding: Binding,
        guard: Guard,
        position: Position,
    ) -> Result<VoiceId, ResultCode> {
        if !self.on_owner() {
            return Err(ResultCode::WrongThread);
        }
        let mut s = self.inner.state.lock().map_err(|_| ResultCode::Closed)?;
        Self::pump(&mut s);
        s.mixer.start(source, pitch, gain, binding, guard, position)
    }
    pub fn start_prepared(
        &self,
        clip: Arc<Clip>,
        gain: f32,
        binding: Binding,
        guard: Guard,
        position: Position,
    ) -> Result<VoiceId, ResultCode> {
        if !self.on_owner() {
            return Err(ResultCode::WrongThread);
        }
        let mut s = self.inner.state.lock().map_err(|_| ResultCode::Closed)?;
        Self::pump(&mut s);
        s.mixer.start_prepared(clip, gain, binding, guard, position)
    }
    pub fn update_position(
        &self,
        id: VoiceId,
        binding: Binding,
        guard: Guard,
        position: Position,
    ) -> ResultCode {
        if !self.on_owner() {
            return ResultCode::WrongThread;
        }
        let Ok(mut s) = self.inner.state.lock() else {
            return ResultCode::Closed;
        };
        Self::pump(&mut s);
        s.mixer.update_position(id, binding, guard, position)
    }
    pub fn stop(&self, id: VoiceId) -> ResultCode {
        if !self.on_owner() {
            return ResultCode::WrongThread;
        }
        let Ok(mut s) = self.inner.state.lock() else {
            return ResultCode::Closed;
        };
        Self::pump(&mut s);
        s.mixer.stop(id)
    }
    pub fn poll(&self) -> Result<Option<Event>, Error> {
        if !self.on_owner() {
            return Err(Error::Input("control call requires mixer owner thread"));
        }
        let mut s = self
            .inner
            .state
            .lock()
            .map_err(|_| Error::Input("mixer poisoned"))?;
        Self::pump(&mut s);
        Ok(s.mixer.poll())
    }
    pub fn render_offline(&self, out: &mut [f32]) -> Result<(), Error> {
        if !self.on_owner() {
            return Err(Error::Input("control call requires mixer owner thread"));
        }
        let mut s = self
            .inner
            .state
            .lock()
            .map_err(|_| Error::Input("mixer poisoned"))?;
        if s.active.is_some() {
            return Err(Error::Input("device owns render cursor"));
        }
        s.mixer.render_offline(out)
    }
    pub fn close(&self) -> Result<(), Error> {
        if !self.on_owner() {
            return Err(Error::Input("control call requires mixer owner thread"));
        }
        let mut s = self
            .inner
            .state
            .lock()
            .map_err(|_| Error::Input("mixer poisoned"))?;
        Self::pump(&mut s);
        s.mixer.close();
        Ok(())
    }
    pub(crate) fn attach(&self) -> Result<Lease, Error> {
        if !self.on_owner() {
            return Err(Error::Input("control call requires mixer owner thread"));
        }
        let mut s = self
            .inner
            .state
            .lock()
            .map_err(|_| Error::Input("mixer poisoned"))?;
        if s.active.is_some() || s.mixer.is_closed() {
            return Err(Error::Input("mixer already attached/closed"));
        }
        s.issued = s
            .issued
            .checked_add(1)
            .ok_or(Error::Input("attachment exhausted"))?;
        let failed = Arc::new(AtomicBool::new(false));
        let token = s.issued;
        let rate = s.mixer.output_rate();
        s.mixer.reset_backend();
        s.active = Some(Active {
            token,
            failed: failed.clone(),
        });
        Ok(Lease {
            endpoint: Endpoint {
                inner: self.inner.clone(),
                token,
                failed,
            },
            rate,
            closed: false,
        })
    }
}
/// Private per-attachment identity prevents late callbacks/errors affecting a
/// later stream. Error notification only touches this attachment's atomic flag.
#[derive(Clone)]
pub(crate) struct Endpoint {
    inner: Arc<Inner>,
    token: u64,
    failed: Arc<AtomicBool>,
}
impl Endpoint {
    pub(crate) fn failure(&self) {
        self.failed.store(true, Ordering::Release);
    }
    pub(crate) fn render(&self, out: &mut [f32]) {
        out.fill(0.0);
        let Ok(mut s) = self.inner.state.lock() else {
            self.failure();
            return;
        };
        if !s.active.as_ref().is_some_and(|a| a.token == self.token) {
            return;
        }
        SharedMixer::pump(&mut s);
        if self.failed.load(Ordering::Acquire) {
            return;
        }
        if s.mixer.render_offline(out).is_err() {
            self.failure();
            s.mixer.fail_backend();
        }
    }
}
pub(crate) struct Lease {
    endpoint: Endpoint,
    pub(crate) rate: u32,
    closed: bool,
}
impl Lease {
    pub(crate) fn health(&self) -> BackendHealth {
        BackendHealth {
            failed: self.endpoint.failed.clone(),
        }
    }
    pub(crate) fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }
    pub(crate) fn fail(&self) {
        self.endpoint.failure();
    }
    pub(crate) fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if let Ok(mut s) = self.endpoint.inner.state.lock() {
            if s.active
                .as_ref()
                .is_some_and(|a| a.token == self.endpoint.token)
            {
                SharedMixer::pump(&mut s);
                s.mixer.detach_backend();
                s.active = None;
            }
        }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input() -> (Arc<Pcm>, Binding, Guard, Position) {
        (
            Pcm::fixture(vec![0.25, -0.5, 0.75, -0.125]),
            Binding {
                session: "fixture".into(),
                emitter: "source/component".into(),
                actor: "actor".into(),
                member_generation: 1,
                actor_generation: 1,
                tick: 0,
                publication: 1,
            },
            Guard {
                authority: Arc::new(Authority::default()),
                generation: 1,
            },
            Position {
                frame: "fixture".into(),
                relative: [0.0; 3],
                listener: [0.0; 3],
                matrix: [1.0, 0.0, 0.0, 1.0],
            },
        )
    }
    fn shared() -> SharedMixer {
        SharedMixer::new(Mixer::new(44100, 2, 1.0, "CPU device callback fixture").unwrap())
    }
    #[test]
    fn callback_exact_once() {
        let m = shared();
        let (p, b, g, pos) = input();
        let id = m.start(p, 100, 1.0, b, g, pos).unwrap();
        let mut lease = m.attach().unwrap();
        assert_eq!(lease.rate, 44100);
        let e = lease.endpoint();
        let mut out = [0.0; 4];
        e.render(&mut out);
        assert_eq!(out, [0.25, -0.5, 0.75, -0.125]);
        assert_eq!(m.poll().unwrap().unwrap().kind, Kind::Started);
        let end = m.poll().unwrap().unwrap();
        assert_eq!(end.voice, id);
        assert_eq!(end.kind, Kind::Ended(Reason::Natural));
        lease.close();
        e.render(&mut out);
        assert_eq!(out, [0.0; 4]);
        assert!(m.poll().unwrap().is_none());
    }
    #[test]
    fn cancel_queued_before_callback() {
        let m = shared();
        let (p, b, g, pos) = input();
        let id = m.start(p, 100, 1.0, b, g, pos).unwrap();
        let l = m.attach().unwrap();
        m.stop(id);
        l.endpoint().render(&mut [0.0; 4]);
        assert_eq!(
            m.poll().unwrap().unwrap().kind,
            Kind::Ended(Reason::Cancelled)
        );
        assert!(m.poll().unwrap().is_none());
    }
    #[test]
    fn revoked_pending_and_active() {
        for active in [false, true] {
            let m = shared();
            let (p, b, g, pos) = input();
            m.start(p, 100, 1.0, b, g.clone(), pos).unwrap();
            let l = m.attach().unwrap();
            let e = l.endpoint();
            if active {
                e.render(&mut [0.0; 2]);
                assert_eq!(m.poll().unwrap().unwrap().kind, Kind::Started);
            }
            g.authority.revoke();
            let mut out = [1.0; 2];
            e.render(&mut out);
            assert_eq!(out, [0.0; 2]);
            assert_eq!(
                m.poll().unwrap().unwrap().kind,
                Kind::Ended(Reason::Revoked)
            );
            assert!(m.poll().unwrap().is_none());
        }
    }
    #[test]
    fn injected_failure_once_and_no_restart() {
        let m = shared();
        let (p, b, g, pos) = input();
        m.start(p.clone(), 100, 1.0, b.clone(), g.clone(), pos.clone())
            .unwrap();
        let mut l = m.attach().unwrap();
        let e = l.endpoint();
        e.failure();
        e.failure();
        e.render(&mut [0.0; 4]);
        assert_eq!(
            m.poll().unwrap().unwrap().kind,
            Kind::Failed(Reason::DeviceFailure)
        );
        assert!(m.poll().unwrap().is_none());
        assert_eq!(
            m.start(p, 100, 1.0, b, g, pos),
            Err(ResultCode::DeviceUnavailable)
        );
        l.close();
        assert!(m.poll().unwrap().is_none());
    }
    #[test]
    fn late_old_callback_cannot_touch_new_stream() {
        let m = shared();
        let mut old = m.attach().unwrap();
        let old_endpoint = old.endpoint();
        old.close();
        let (p, b, g, pos) = input();
        m.start(p, 100, 1.0, b, g, pos).unwrap();
        let new = m.attach().unwrap();
        old_endpoint.failure();
        let mut out = [1.0; 4];
        old_endpoint.render(&mut out);
        assert_eq!(out, [0.0; 4]);
        new.endpoint().render(&mut out);
        assert_eq!(out, [0.25, -0.5, 0.75, -0.125]);
        assert_eq!(m.poll().unwrap().unwrap().kind, Kind::Started);
        assert_eq!(
            m.poll().unwrap().unwrap().kind,
            Kind::Ended(Reason::Natural)
        );
    }
    #[test]
    fn device_close_retains_source_until_owner_terminal() {
        let m = shared();
        let (p, b, g, pos) = input();
        let weak = Arc::downgrade(&p);
        m.start(p, 100, 1.0, b, g, pos).unwrap();
        let mut l = m.attach().unwrap();
        l.endpoint().render(&mut [0.0; 2]);
        drop(m.poll().unwrap());
        l.close();
        let end = m.poll().unwrap().unwrap();
        assert_eq!(end.kind, Kind::Ended(Reason::DeviceClosed));
        assert!(weak.upgrade().is_some());
        drop(end);
        assert!(weak.upgrade().is_none());
    }
    #[test]
    fn attachment_and_offline_mutually_exclusive() {
        let m = shared();
        let _l = m.attach().unwrap();
        assert!(m.attach().is_err());
        assert!(m.render_offline(&mut [0.0; 2]).is_err());
    }
    #[test]
    fn owner_close_and_late_callback() {
        let m = shared();
        let (p, b, g, pos) = input();
        m.start(p, 100, 1.0, b, g, pos).unwrap();
        let l = m.attach().unwrap();
        m.close().unwrap();
        l.endpoint().render(&mut [0.0; 4]);
        assert_eq!(
            m.poll().unwrap().unwrap().kind,
            Kind::Ended(Reason::OwnerClosed)
        );
        assert!(m.poll().unwrap().is_none());
    }
    #[test]
    fn callback_position_keeps_cursor() {
        let m = shared();
        let (p, mut b, g, mut pos) = input();
        let id = m
            .start(p, 100, 1.0, b.clone(), g.clone(), pos.clone())
            .unwrap();
        let l = m.attach().unwrap();
        let e = l.endpoint();
        e.render(&mut [0.0; 2]);
        drop(m.poll().unwrap());
        b.tick = 1;
        pos.matrix = [0.0, 1.0, 1.0, 0.0];
        assert_eq!(m.update_position(id, b, g, pos), ResultCode::Accepted);
        let mut out = [0.0; 2];
        e.render(&mut out);
        assert_eq!(out, [-0.125, 0.75]);
        assert_eq!(m.poll().unwrap().unwrap().cursor, 2);
        assert!(m.poll().unwrap().is_none());
    }
    #[test]
    fn malformed_callback_fails_closed() {
        let m = shared();
        let (p, b, g, pos) = input();
        m.start(p, 100, 1.0, b, g, pos).unwrap();
        let l = m.attach().unwrap();
        l.endpoint().render(&mut [1.0; 3]);
        assert_eq!(
            m.poll().unwrap().unwrap().kind,
            Kind::Failed(Reason::DeviceFailure)
        );
        assert!(m.poll().unwrap().is_none());
    }
    #[test]
    fn callback_storage_no_allocations_or_deallocations() {
        let m = shared();
        let (p, b, g, pos) = input();
        m.start(p, 100, 1.0, b, g, pos).unwrap();
        let l = m.attach().unwrap();
        let e = l.endpoint();
        let mut out = [0.0; 4];
        assert_eq!(crate::alloc_probe::measure(|| e.render(&mut out)), (0, 0));
        assert_eq!(
            crate::alloc_probe::measure(|| {
                e.failure();
                e.render(&mut out);
            }),
            (0, 0)
        );
        assert_eq!(m.poll().unwrap().unwrap().kind, Kind::Started);
        assert_eq!(
            m.poll().unwrap().unwrap().kind,
            Kind::Ended(Reason::Natural)
        );
        assert!(m.poll().unwrap().is_none());
    }
    #[test]
    fn failure_queue_no_allocations_or_pcm_release() {
        let m = shared();
        let (p, b, g, pos) = input();
        let weak = Arc::downgrade(&p);
        m.start(p, 100, 1.0, b, g, pos).unwrap();
        let l = m.attach().unwrap();
        let e = l.endpoint();
        let mut out = [0.0; 4];
        assert_eq!(
            crate::alloc_probe::measure(|| {
                e.failure();
                e.render(&mut out);
            }),
            (0, 0)
        );
        assert!(weak.upgrade().is_some());
        let event = m.poll().unwrap().unwrap();
        assert_eq!(event.kind, Kind::Failed(Reason::DeviceFailure));
        drop(event);
        assert!(weak.upgrade().is_none());
    }
    #[test]
    fn callback_thread_stop_and_close_are_ordered() {
        let m = shared();
        let (p, b, g, pos) = input();
        let id = m.start(p, 100, 1.0, b, g, pos).unwrap();
        let mut l = m.attach().unwrap();
        let e = l.endpoint();
        let (sent, seen) = std::sync::mpsc::channel();
        let (resume, wait) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            let mut out = [0.0; 2];
            e.render(&mut out);
            sent.send(out).unwrap();
            wait.recv().unwrap();
            e.render(&mut out);
            out
        });
        assert_eq!(seen.recv().unwrap(), [0.25, -0.5]);
        assert_eq!(m.poll().unwrap().unwrap().kind, Kind::Started);
        assert_eq!(m.stop(id), ResultCode::Accepted);
        l.close();
        resume.send(()).unwrap();
        assert_eq!(t.join().unwrap(), [0.0; 2]);
        assert_eq!(
            m.poll().unwrap().unwrap().kind,
            Kind::Ended(Reason::Stopped)
        );
        assert!(m.poll().unwrap().is_none());
    }
    #[test]
    fn controls_reject_non_owner_thread() {
        let m = shared();
        let clone = m.clone();
        std::thread::spawn(move || {
            let (p, b, g, pos) = input();
            assert_eq!(
                clone.start(p, 100, 1.0, b, g, pos),
                Err(ResultCode::WrongThread)
            );
            assert!(clone.poll().is_err());
            assert!(clone.attach().is_err());
            assert!(clone.close().is_err());
        })
        .join()
        .unwrap();
        assert!(m.poll().unwrap().is_none());
    }
}
