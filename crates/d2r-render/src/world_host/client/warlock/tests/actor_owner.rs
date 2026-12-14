//! CPU checks for retained Ward claims at the connected actor dispatch boundary.
//! The pose and emitter return values are controlled inputs. Only the supplied
//! application receipts can start a layer.
use super::*;
use crate::map_particles::cast::WarlockEvent::{
    PsychicWardApplied as Applied, PsychicWardRemoved as Removed,
};

#[derive(Clone, Copy, PartialEq)]
enum Delivery {
    Ready,
    Hidden(Recipient),
    Refused(Recipient),
}

struct Host {
    now: Instant,
    draw: Draw,
    players: [OtherPlayer; 2],
}

impl Host {
    fn new() -> Self {
        Self {
            now: Instant::now(),
            draw: Draw::default(),
            players: [player(8, 0), player(9, 3)],
        }
    }

    fn ward(&self, owner: Recipient) -> WarlockCommand {
        WarlockCommand::new(owner, WarlockAction::WardApplied, self.now)
    }

    fn step(
        &mut self,
        receipts: Option<&[WarlockCommand]>,
        delivery: Delivery,
    ) -> Vec<(Recipient, WarlockEvent)> {
        let frame = Frame {
            active: &[],
            local: Some((8, 4)),
            peers_current: true,
            warlock: receipts,
        };
        let mut events = Vec::new();
        self.draw.dispatch(
            frame.warlock.unwrap_or_default(),
            self.now,
            |owner| {
                frame.warlock?;
                owner_generation(&frame, owner, Some(8), &self.players, true, true)
            },
            |id, _| !matches!(delivery, Delivery::Hidden(holder) if holder.unit().1 == id),
            |action| resolve(action, |_| panic!("Ward has no monster target"), &[]),
            |owner, event| {
                events.push((owner, event));
                event != Applied || delivery != Delivery::Refused(owner)
            },
        );
        events
    }
}

#[test]
fn native_ward_suppressed_replacement_requires_a_fresh_application() {
    for (holder, other) in [(ME, PEER), (PEER, ME)] {
        for failure in [Delivery::Hidden(holder), Delivery::Refused(holder)] {
            let mut host = Host::new();
            let original = [host.ward(holder), host.ward(other)];
            assert_eq!(
                host.step(Some(&original), Delivery::Ready),
                [(holder, Applied), (other, Applied)]
            );
            assert_eq!(host.draw.active, original);

            // Off and On were received between draws. Only the first claim changes.
            let replacement = [host.ward(holder), original[1].clone()];
            assert_ne!(replacement[0], original[0]);
            let queued = replacement.clone();
            let events = host.step(Some(&replacement), failure);
            if failure == Delivery::Hidden(holder) {
                assert_eq!(events, [(holder, Removed)]);
            } else {
                // A failed attempt still follows removal of the prior layer.
                assert_eq!(events, [(holder, Removed), (holder, Applied)]);
            }
            assert!(!queued[0].pending());
            assert_eq!(host.draw.active, [original[1].clone()]);

            // Restoration cannot retry a claimed start. Its Off has nothing to retire.
            assert!(host.step(Some(&queued), Delivery::Ready).is_empty());
            assert!(host.step(Some(&queued[1..]), Delivery::Ready).is_empty());
            assert_eq!(host.draw.active, [original[1].clone()]);
            let fresh = [original[1].clone(), host.ward(holder)];
            assert_eq!(
                host.step(Some(&fresh), Delivery::Ready),
                [(holder, Applied)]
            );
            assert!(host.step(Some(&fresh), Delivery::Ready).is_empty());
            assert_eq!(host.draw.active, fresh);
        }
    }
}

#[test]
fn native_ward_pose_loss_keeps_the_claim_until_state_or_owner_loss() {
    for death in [false, true] {
        let mut host = Host::new();
        let claims = [host.ward(ME), host.ward(PEER)];
        assert_eq!(
            host.step(Some(&claims), Delivery::Ready),
            [(ME, Applied), (PEER, Applied)]
        );
        // An active receipt can outlive the age limit for pending starts.
        host.now += std::time::Duration::from_secs_f32(other_casts::WAIT_S + 1.0);
        assert!(host.step(Some(&claims), Delivery::Hidden(PEER)).is_empty());
        assert_eq!(host.draw.active, claims);
        assert!(host.step(Some(&claims), Delivery::Ready).is_empty());

        // The first frame with a missing state or a dead holder must retire
        // the peer even without a pose. The local receipt remains unchanged.
        let current = if death {
            host.players[1].pose = OtherPlayerPose::Dead;
            &claims[..]
        } else {
            &claims[..1]
        };
        assert_eq!(
            host.step(Some(current), Delivery::Hidden(PEER)),
            [(PEER, Removed)]
        );
        assert_eq!(host.draw.active, [claims[0].clone()]);
        // A stale snapshot still carries the original, already claimed application.
        host.players[1] = player(9, 3);
        assert!(host.step(Some(&claims), Delivery::Ready).is_empty());
        assert_eq!(host.draw.active, [claims[0].clone()]);
    }
}

#[test]
fn native_ward_first_resumed_dispatch_retires_lost_scope_and_rejects_revoked_claims() {
    let mut host = Host::new();
    let live = [host.ward(ME), host.ward(PEER)];
    assert_eq!(
        host.step(Some(&live), Delivery::Ready),
        [(ME, Applied), (PEER, Applied)]
    );

    // During a delivery gap the receive owner revokes an undrawn reapplication.
    let pending = host.ward(PEER);
    let queued = [live[0].clone(), pending.clone()];
    assert!(pending.take());
    assert!(!queued[1].pending());
    assert_eq!(
        host.step(None, Delivery::Hidden(ME)),
        [(ME, Removed), (PEER, Removed)]
    );
    assert!(host.draw.active.is_empty());
    assert!(host.step(None, Delivery::Ready).is_empty());
    assert!(host.step(Some(&queued), Delivery::Ready).is_empty());
    assert!(host.draw.active.is_empty());

    // A new draw object also sees the shared revocation and claimed local On.
    host.draw = Draw::default();
    assert!(host.step(Some(&queued), Delivery::Ready).is_empty());
    let fresh = [host.ward(PEER)];
    assert_eq!(host.step(Some(&fresh), Delivery::Ready), [(PEER, Applied)]);
    assert_eq!(host.draw.active, fresh);
}
