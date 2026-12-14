//! One selector on the fitted actor that actually played this local cast.
use super::{Others, PlayerActor, Unit, owner_pose};
use owner_pose::{Assignment, Edge, OwnerPose, PoseReceipt, Resident, StockSpin, Write};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(super) struct FittedSpin {
    pub(super) resident: Option<Resident>,
    pending: Option<(OwnerPose, u64)>,
    // The existing input gate observes the ordinary one-shot. Its duration may end
    // either before or after the independently retired body channel.
    ordinary: Option<OrdinaryCast>,
}

struct OrdinaryCast {
    serial: u64,
    time: f32,
    duration: f32,
    rate: f32,
}

impl FittedSpin {
    pub(super) fn witness(&mut self, owner: Assignment) {
        if self.resident.is_none() {
            // The fitted unit installs its actor and look together. One non-reused lease
            // identifies the pair, including a rebuild from the same cached look.
            static NEXT: AtomicU64 = AtomicU64::new(1);
            if let Ok(lease) =
                NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            {
                self.resident = Some(Resident {
                    owner,
                    actor_instance: lease,
                    equipped_look_lease: lease,
                });
            }
        }
    }

    pub(super) fn busy(&self, actor: &PlayerActor) -> bool {
        if let Some(cast) = &self.ordinary
            && actor
                .action_serial()
                .is_none_or(|serial| serial == cast.serial)
        {
            return cast.time < cast.duration;
        }
        // The tail of a forwarded-rate cast clip after its classic mode is not busy.
        actor.action().is_some() && !actor.classic_cycle_done()
    }

    pub(super) fn sampled(&mut self, dt: f32) {
        if let Some(cast) = &mut self.ordinary {
            cast.time = (cast.time + (dt * cast.rate).max(0.)).min(cast.duration);
        }
    }

    pub(super) fn retire_action(&mut self, actor: &mut PlayerActor) {
        self.ordinary = None;
        if let Some((mut pose, _)) = self.pending.take()
            && let Some(channel) = pose.retire()
        {
            actor.retire_owner_spin(channel);
        }
    }

    pub(super) fn revoke(&mut self, actor: &mut PlayerActor) {
        self.retire_action(actor);
        self.resident = None;
    }
}

impl Unit {
    pub(super) fn revoke_spin(&mut self) {
        if let Some((_, actor)) = &mut self.actor {
            self.spin.revoke(actor);
        }
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        // Includes unit removal, generation or wardrobe replacement, and entire scene teardown.
        self.revoke_spin();
    }
}

/// `D2R_WHIRLWIND_TRACE=1` prints each bind / receipt decision.
fn trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_WHIRLWIND_TRACE").as_deref() == Ok("1"))
}

macro_rules! spin_trace {
    ($($arg:tt)*) => { if trace() { println!("whirlwind {}", format_args!($($arg)*)); } };
}

impl Others {
    pub fn revoke_spin(&mut self, player: u32) {
        if let Some(unit) = self.units.get_mut(&player) {
            unit.revoke_spin();
        }
    }

    pub fn fitted_spin(&self, owner: Assignment) -> Option<Resident> {
        self.staged_actor_for_settlement(owner.player)?;
        self.units
            .get(&owner.player)?
            .spin
            .resident
            .filter(|r| r.owner == owner)
    }

    pub fn bind_spin(&mut self, write: Write, original: Resident) {
        let Some(unit) = self.units.get_mut(&write.owner.player) else {
            return;
        };
        if unit.spin.resident != Some(original) {
            spin_trace!("bind refused: resident {:?} != original {original:?}", unit.spin.resident);
            return;
        }
        let Some((_, actor)) = &unit.actor else {
            spin_trace!("bind refused: no actor");
            return;
        };
        if let Some(serial) = actor.action_serial()
            && let Some(pose) = OwnerPose::pending(write, original)
        {
            spin_trace!("bind pending write {} serial {serial} clip {:?}", write.ordinal, actor.action());
            unit.spin.pending = Some((pose, serial));
        } else {
            spin_trace!("bind refused: serial {:?} clip {:?}", actor.action_serial(), actor.action());
        }
    }

    pub fn receive_spin(&mut self, receipt: PoseReceipt) {
        let Some(unit) = self.units.get_mut(&receipt.write.owner.player) else {
            return;
        };
        let Some((look, actor)) = &mut unit.actor else {
            return;
        };
        let Some((pose, original_serial)) = &mut unit.spin.pending else {
            spin_trace!("receipt {:?} {} ignored: nothing pending", receipt.edge, receipt.ordinal);
            return;
        };
        let Some(resident) = unit.spin.resident else {
            return;
        };
        let stock = (receipt.edge == Edge::Admit)
            .then(|| {
                let clip = actor.action()?;
                StockSpin::resolve(
                    &look.states,
                    &look.family,
                    clip,
                    actor.set().duration(clip).ok()?,
                )
            })
            .flatten();
        let mut began = false;
        let has_stock = stock.is_some();
        let cut = pose.receive(receipt, Some(resident), stock, |_| {
            let serial = actor
                .action_serial()
                .filter(|s| *s == *original_serial)?;
            began = true;
            Some(serial)
        });
        spin_trace!("receipt {:?} {}: stock {} began {began} cut {} clip {:?} t {:?}", receipt.edge, receipt.ordinal,
            has_stock, cut.is_some(), actor.action(), actor.action_time());
        if let Some(channel) = cut {
            actor.retire_owner_spin(channel);
        } else if began {
            if actor.adopt_owner_spin(pose, resident) {
                unit.spin.ordinary = actor.action().and_then(|clip| {
                    Some(OrdinaryCast {
                        serial: *original_serial,
                        time: actor.action_time()?,
                        duration: actor.set().duration(clip).ok()?,
                        rate: actor.action_rate(),
                    })
                });
            } else {
                spin_trace!("adopt refused");
                pose.retire();
            }
        }
    }
}
