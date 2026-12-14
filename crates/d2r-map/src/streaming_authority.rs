//! Bind planner work to the existing live source/demand authority. This adds no
//! journal, cache-readiness, renderer-publication or GPU-residency capability.
use crate::{authority::{SourceCapability, Ticket}, streaming::{DemandGuard, GuardFailure}};
use std::sync::Arc;
impl DemandGuard for (SourceCapability, Ticket) {
    fn check(&self) -> Result<(), GuardFailure> {
        self.0.check_ticket(&self.1).map_err(|e| Arc::new(e) as GuardFailure)
    }
}
