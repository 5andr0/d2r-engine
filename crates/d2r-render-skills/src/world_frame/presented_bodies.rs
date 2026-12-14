//! Private connected-world admission trace. A frame moves from the actor stage to the swap owner.
use serde_json::json;
use std::{io, sync::OnceLock};

const ENV: &str = "D2R_CLIENT_PRESENTED_BODIES";

fn opted_in(value: Option<&std::ffi::OsStr>) -> bool {
    value == Some(std::ffi::OsStr::new("1"))
}

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| opted_in(std::env::var_os(ENV).as_deref()))
}

#[derive(Debug)]
struct Body {
    uid: u32,
    generation: u32,
    mode: Option<u8>,
    rect: Option<[f32; 4]>,
}

/// One host frame attempt. The caller owns it until the corresponding swap image is presented or dropped.
#[derive(Debug)]
pub struct FrameInventory {
    frame: u64,
    pub(crate) vp: [f32; 16],
    pub(crate) size: [f32; 2],
    bodies: Vec<Body>,
}

/// Stamp derived from the same registry used to produce the ordered actor commands.
#[derive(Clone, Copy, Debug)]
pub struct ReceiptRevision {
    pub act: Option<u8>,
    pub act_epoch: u64,
    pub reducer_tick: u64,
}

/// Owned by one WorldDraw, including the receipt copied during that draw's scoped inbox drain.
#[derive(Debug)]
pub struct StampedInventory {
    inventory: FrameInventory,
    session: u64,
    scene: u64,
    receipt: ReceiptRevision,
}

impl FrameInventory {
    pub fn new(frame: u64, vp: [f32; 16], size: [u32; 2]) -> Self {
        Self { frame, vp, size: size.map(|n| n as f32), bodies: Vec::new() }
    }

    pub(crate) fn admit(&mut self, uid: u32, generation: u32, mode: Option<u8>, rect: Option<[f32; 4]>) {
        let rect = rect.filter(|r| r.iter().all(|v| v.is_finite()) && r[2] > 0. && r[3] > 0.);
        self.bodies.push(Body { uid, generation, mode, rect });
    }

    pub fn take_for(slot: &mut Option<Self>, frame: u64) -> Option<Self> {
        if slot.as_ref().is_some_and(|inventory| inventory.frame == frame) {
            slot.take()
        } else {
            None
        }
    }

    /// Bind before returning WorldDraw. Session and scene are local ordinals.
    pub fn bind(self, session: u64, scene: u64, receipt: ReceiptRevision) -> StampedInventory {
        StampedInventory { inventory: self, session, scene, receipt }
    }
}

impl StampedInventory {
    /// Consume after queue.present returns for this draw. The sink should be locked for the whole row.
    pub fn write_presented(self, out: &mut impl io::Write) -> io::Result<()> {
        let Self { inventory, session, scene, receipt } = self;
        let bodies: Vec<_> = inventory.bodies.into_iter().map(|b| {
            json!({"key": [1, b.uid, b.generation], "mode": b.mode, "box": b.rect})
        }).collect();
        let row = json!({
            "session": session, "scene": scene, "frame": inventory.frame,
            "act_epoch": receipt.act_epoch, "act": receipt.act,
            "reducer_tick": receipt.reducer_tick, "complete_bodies": bodies,
        });
        writeln!(out, "[monster-bodies] {row}")
    }
}
