//! Explicit opt-in real CPAL adapter. Never called by offline tests or app startup.
//! This branch is Windows-compiled only; actual CoreAudio remains unverified.
use crate::{
    stream::{BackendHealth, Lease, SharedMixer},
    Error,
};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{marker::PhantomData, rc::Rc, time::Duration};

pub struct Device {
    stream: Option<cpal::Stream>,
    lease: Option<Lease>,
    backend: &'static str,
    health: BackendHealth,
    // Stream teardown must run on its owner, never from an audio callback.
    _owner_thread: PhantomData<Rc<()>>,
}
impl Device {
    /// Enumerates/opens/plays only on an explicit caller invocation. Compilation
    /// and SharedMixer construction do none of these operations.
    pub fn open(shared: &SharedMixer) -> Result<Self, Error> {
        let lease = shared.attach()?;
        let health = lease.health();
        let result = (|| {
            #[cfg(target_os = "windows")]
            let (id, name) = (cpal::HostId::Wasapi, "WASAPI");
            #[cfg(target_os = "macos")]
            let (id, name) = (cpal::HostId::CoreAudio, "CoreAudio");
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            return Err(Error::Input("only actual WASAPI/CoreAudio supported"));
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            {
                let host =
                    cpal::host_from_id(id).map_err(|e| Error::Codec(format!("CPAL host: {e}")))?;
                let device = host
                    .default_output_device()
                    .ok_or(Error::Input("no actual output device"))?;
                let range = device
                    .supported_output_configs()
                    .map_err(|e| Error::Codec(e.to_string()))?
                    .find(|c| {
                        c.channels() == 2
                            && c.sample_format() == cpal::SampleFormat::F32
                            && c.min_sample_rate() <= lease.rate
                            && c.max_sample_rate() >= lease.rate
                    })
                    .ok_or(Error::Input(
                        "exact stereo f32 source rate not supported; no automatic conversion",
                    ))?;
                let config = range.with_sample_rate(lease.rate).config();
                let callback = lease.endpoint();
                let errors = lease.endpoint();
                let stream = device
                    .build_output_stream(
                        config,
                        move |out: &mut [f32], _| callback.render(out),
                        move |_| errors.failure(),
                        Some(Duration::from_secs(3)),
                    )
                    .map_err(|e| Error::Codec(e.to_string()))?;
                stream.play().map_err(|e| Error::Codec(e.to_string()))?;
                Ok((stream, name))
            }
        })();
        match result {
            Ok((stream, backend)) => Ok(Self {
                stream: Some(stream),
                lease: Some(lease),
                backend,
                health,
                _owner_thread: PhantomData,
            }),
            Err(e) => {
                lease.fail();
                drop(lease);
                Err(e)
            }
        }
    }
    pub fn backend(&self) -> &str {
        self.backend
    }
    /// Retained per-attachment health, including errors after Natural was
    /// drained. It remains queryable after close; it never rewrites a voice end.
    pub fn health(&self) -> BackendHealth {
        self.health.clone()
    }
    /// Stop/drop the OS stream before ending its mixer lease. The internal lease
    /// lock also waits for an in-progress render and rejects late callbacks.
    /// No mixer lock is held during OS teardown. Actual Mac teardown is untested.
    pub fn close(&mut self) -> Result<(), Error> {
        let failure = self.stream.as_ref().and_then(|s| s.pause().err());
        if failure.is_some() {
            if let Some(lease) = &self.lease {
                lease.fail();
            }
        }
        drop(self.stream.take());
        drop(self.lease.take());
        match failure {
            Some(e) => Err(Error::Codec(format!("CPAL close: {e}"))),
            None => self.health.check(),
        }
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode::Pcm, stream::Endpoint, voice::*};
    use std::sync::Arc;

    // Real lease/health/Device::close paths, but no OS stream, enumeration or
    // Device::open. The endpoint injects the same callback flag as CPAL errors.
    fn completed_fixture() -> (Device, SharedMixer, Endpoint) {
        let shared = SharedMixer::new(Mixer::new(44100, 1, 1.0, "CPU fixture").unwrap());
        shared
            .start(
                Pcm::fixture(vec![0.25, -0.25]),
                100,
                1.0,
                Binding {
                    session: "fixture".into(),
                    emitter: "source".into(),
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
            .unwrap();
        let lease = shared.attach().unwrap();
        let endpoint = lease.endpoint();
        let health = lease.health();
        endpoint.render(&mut [0.0; 2]);
        assert_eq!(shared.poll().unwrap().unwrap().kind, Kind::Started);
        assert_eq!(
            shared.poll().unwrap().unwrap().kind,
            Kind::Ended(Reason::Natural)
        );
        assert!(shared.poll().unwrap().is_none());
        (
            Device {
                stream: None,
                lease: Some(lease),
                backend: "CPU fixture, not a device",
                health,
                _owner_thread: PhantomData,
            },
            shared,
            endpoint,
        )
    }

    #[test]
    fn late_error_after_natural_fails_cli_health_and_close_without_second_terminal() {
        let (mut d, shared, endpoint) = completed_fixture();
        // Same health handle/check used by the CLI's post-natural drain loop.
        let health = d.health();
        assert!(health.check().is_ok());
        endpoint.failure();
        assert!(shared.poll().unwrap().is_none());
        assert!(health.check().is_err());
        assert!(d.close().is_err());
        assert!(d.health().check().is_err());
        assert!(d.close().is_err());
        assert!(shared.poll().unwrap().is_none());
        drop(d);
        assert!(health.check().is_err());
    }

    #[test]
    fn error_after_last_drain_check_is_caught_by_close() {
        let (mut d, shared, endpoint) = completed_fixture();
        assert!(d.health().check().is_ok());
        // Forced ordering: drain checked OK, then callback failed, then close.
        endpoint.failure();
        assert!(d.close().is_err());
        assert!(shared.poll().unwrap().is_none());
    }

    #[test]
    fn old_closed_health_is_sticky_and_does_not_poison_next_attachment() {
        let (mut d, shared, endpoint) = completed_fixture();
        let old = d.health();
        assert!(d.close().is_ok());
        let mut next = shared.attach().unwrap();
        endpoint.failure();
        assert!(old.check().is_err());
        assert!(d.close().is_err());
        assert!(next.health().check().is_ok());
        next.close();
        assert!(next.health().check().is_ok());
        assert!(shared.poll().unwrap().is_none());
    }

    #[test]
    fn healthy_natural_drain_and_repeated_close_remain_successful() {
        let (mut d, shared, _) = completed_fixture();
        let health = d.health();
        assert!(health.check().is_ok());
        assert!(d.close().is_ok());
        assert!(d.close().is_ok());
        assert!(health.check().is_ok());
        assert!(shared.poll().unwrap().is_none());
    }
}
