//! One local equipped actor/appearance and one successfully written action.
//! Inputs are ordered renderer edges projected from the local owner reducer.
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Assignment {
    pub connection: u64,
    pub world: u64,
    pub player: u32,
    pub assignment: u64,
    pub placement: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Write {
    pub owner: Assignment,
    pub ordinal: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resident {
    pub owner: Assignment,
    pub actor_instance: u64,
    pub equipped_look_lease: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    pub resident: Resident,
    pub action_serial: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edge {
    Admit,
    Release,
}

#[derive(Clone, Copy, Debug)]
pub struct PoseReceipt {
    pub write: Write,
    pub ordinal: u64,
    pub edge: Edge,
}

/// Resolve against the installed Barbarian machine and this resident's loaded
/// clip slot. The generic equipment animation fallback is ineligible.
pub struct StockSpin<'a> {
    clip: &'a str,
    duration: f32,
}

impl<'a> StockSpin<'a> {
    pub fn resolve(
        machine: &'a Value,
        family: &str,
        loaded_clip: &str,
        duration: f32,
    ) -> Option<Self> {
        let mut steps = machine.get("states")?.as_array()?.iter().filter(|s| {
            s["skillIndex"].as_u64() == Some(151) && s["stepIndex"].as_u64() == Some(0)
        });
        let step = steps.next()?;
        if steps.next().is_some()
            || step["_name"] != "SKILL_WHIRLWIND"
            || step["loopCount"].as_u64() != Some(0)
            || !(duration.is_finite() && duration > 0.)
        {
            return None;
        }
        let [binding] = step["animationBindings"]
            .get(family)?
            .as_array()?
            .as_slice()
        else {
            return None;
        };
        let clip = binding.as_str()?;
        (!clip.is_empty() && clip == loaded_clip).then_some(Self { clip, duration })
    }
}

enum Phase {
    Pending,
    Playing(ActiveSpin),
    Ended,
}

#[derive(Clone)]
pub(super) struct ActiveSpin {
    pub(super) channel: Channel,
    clip: String,
    pub(super) duration: f32,
}

impl ActiveSpin {
    pub(super) fn matches(&self, serial: u64, clip: &str) -> bool {
        self.channel.action_serial == serial && self.clip == clip
    }

    pub(super) fn sample(&self, next_time: f32) -> Option<f32> {
        if !next_time.is_finite() || next_time < 0. {
            return None;
        }
        Some(if next_time < self.duration {
            next_time
        } else {
            next_time.rem_euclid(self.duration)
        })
    }
}

pub struct OwnerPose {
    write: Write,
    resident: Resident,
    last: u64,
    phase: Phase,
}

impl OwnerPose {
    pub fn pending(write: Write, local: Resident) -> Option<Self> {
        (write.owner == local.owner).then_some(Self {
            write,
            resident: local,
            last: write.ordinal,
            phase: Phase::Pending,
        })
    }

    /// Begin once. The caller adopts the current action for this exact write
    /// or starts the qualified stock clip and returns its actual actor serial.
    /// A release returns the handle to cut, even on a lifecycle bind to None.
    pub fn receive(
        &mut self,
        receipt: PoseReceipt,
        local: Option<Resident>,
        stock: Option<StockSpin<'_>>,
        begin: impl FnOnce(&str) -> Option<u64>,
    ) -> Option<Channel> {
        if receipt.write != self.write || receipt.ordinal <= self.last {
            return None;
        }
        self.last = receipt.ordinal;
        match receipt.edge {
            Edge::Release => self.retire(),
            Edge::Admit if matches!(self.phase, Phase::Pending) => {
                self.phase = Phase::Ended;
                if local == Some(self.resident) {
                    let stock = stock?;
                    let serial = begin(stock.clip)?;
                    self.phase = Phase::Playing(ActiveSpin {
                        channel: Channel {
                            resident: self.resident,
                            action_serial: serial,
                        },
                        clip: stock.clip.to_owned(),
                        duration: stock.duration,
                    });
                }
                None
            }
            Edge::Admit => None,
        }
    }

    /// Called by the owner of this lease before replacing its actor, look or
    /// action, including between draws. Cut only the exact returned channel.
    pub fn retire(&mut self) -> Option<Channel> {
        match std::mem::replace(&mut self.phase, Phase::Ended) {
            Phase::Playing(spin) => Some(spin.channel),
            _ => None,
        }
    }

    /// Advance the same stock step at the actor's existing rate. next_time is
    /// the actor's t + dt after its normal action-rate scaling. This is the
    /// peer's held step at start=0, with its unit taken from the loaded clip.
    pub fn sample(&self, current: Channel, current_clip: &str, next_time: f32) -> Option<f32> {
        self.select(current, current_clip)?.sample(next_time)
    }

    pub(super) fn select(&self, current: Channel, clip: &str) -> Option<&ActiveSpin> {
        match &self.phase {
            Phase::Playing(spin) if spin.channel == current && spin.clip == clip => Some(spin),
            _ => None,
        }
    }
}
