//! The serial preview simulation owns its matrix/cache publication and the
//! separate 0x10 release callback. A blocked tail yields to that callback,
//! then resumes in the same layer so its events still reach later layers.
use super::*;
use crate::pvm::context::provider::SourceStep;

pub(super) const TIME_VARYING_GROUP: u32 = 0x10;

#[derive(PartialEq, Eq)]
enum State {
    Queued,
    Released,
    Submitted,
}

pub(super) struct SerialEndpoint {
    issued: Arc<SourceStep>,
    state: State,
}

impl SerialEndpoint {
    pub(super) fn can_replace(&self, old: &SourceCacheFrame, new: &SourceCacheFrame) -> bool {
        self.state != State::Submitted && new.update().clock().sequence > old.update().clock().sequence
    }

    pub(super) fn require(
        &self,
        current: &Arc<SourceStep>,
        frame: &SourceCacheFrame,
    ) -> Result<(), RuntimeError> {
        current.matrices().map_err(ctx)?;
        check(
            Arc::ptr_eq(current.owner(), self.issued.owner())
                && Arc::ptr_eq(current.camera(), self.issued.camera())
                && Arc::ptr_eq(current.transform().frame(), self.issued.transform().frame())
                && current.transform().phase().is_some_and(|phase| Arc::ptr_eq(phase.update(), frame.update())),
            "foreign serial endpoint owner, camera or cache update",
        )
    }

    fn release(&mut self) {
        // The scheduler releases the serial endpoint callback only after
        // publishing the issued owner transform and read bank.
        debug_assert!(self.state == State::Queued);
        self.state = State::Released;
    }
}

impl EffectInstance {
    /// Stage an application-owned serial simulation step and its separate
    /// group-0x10 callback. The producer must already have issued the exact
    /// owner transform, camera and occupied-cache frame for this step.
    pub fn set_source_serial_endpoint_step(
        &mut self,
        issued: &Arc<SourceStep>,
        frame: Arc<SourceCacheFrame>,
        schedule: SourceSchedule,
    ) -> Result<(), RuntimeError> {
        check(
            schedule.task_dependencies == 0 && schedule.context_dependencies == 0 && schedule.work.is_empty(),
            "source serial endpoint submission cannot use external dependency masks or jobs",
        )?;
        check(frame.update().interval() > 0.0, "source serial endpoint needs a positive simulation interval")?;
        let life = self.lifecycle.as_ref()
            .ok_or_else(|| RuntimeError("source lifecycle not installed".into()))?;
        check(Arc::ptr_eq(issued.owner(), life.owner.owner()), "foreign serial endpoint effect owner")?;
        let serial = SerialEndpoint { issued: issued.clone(), state: State::Queued };
        serial.require(issued, &frame)?;
        self.set_source_lifecycle_step(frame, schedule)?;
        self.lifecycle.as_mut().unwrap().step.as_mut().unwrap().serial_endpoint = Some(serial);
        Ok(())
    }

    fn serial_endpoint(&mut self, frame: &Arc<SourceCacheFrame>) -> Result<&mut SerialEndpoint, RuntimeError> {
        let current = self.source.as_ref()
            .ok_or_else(|| RuntimeError("missing current serial endpoint step".into()))?;
        let life = self.lifecycle.as_mut().unwrap();
        frame.require(&life.owner).map_err(ctx)?;
        let step = life.step.as_mut().unwrap();
        check(Arc::ptr_eq(&step.frame, frame), "foreign serial endpoint cache frame")?;
        let serial = step.serial_endpoint.as_mut().unwrap();
        serial.require(current, frame)?;
        Ok(serial)
    }

    pub(super) fn submit_serial_endpoint(&mut self, frame: &Arc<SourceCacheFrame>) -> Result<(), RuntimeError> {
        let serial = self.serial_endpoint(frame)?;
        if serial.state == State::Queued {
            serial.release();
        }
        check(serial.state == State::Released, "unsettled serial endpoint submission")?;
        serial.state = State::Submitted;
        Ok(())
    }

    pub(super) fn observe_serial_endpoint(&mut self, frame: &Arc<SourceCacheFrame>) -> Result<(), RuntimeError> {
        let serial = self.serial_endpoint(frame)?;
        check(serial.state == State::Submitted, "serial endpoint was not submitted")?;
        serial.state = State::Released;
        Ok(())
    }
}
