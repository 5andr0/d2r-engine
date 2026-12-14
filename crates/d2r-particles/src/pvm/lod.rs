//! vfx: the Vfx Quality LOD bias of the particle medium collection (STATIC).
//!
//! The original `sim.lodQueryPoint` returns, per particle, the scene LOD at the position (0 when no scene LOD
//! callback is registered) plus the medium collection's LOD bias plus the effect-instance LOD. Vfx Quality sets
//! the medium collection's bias once per frame from the previous frame's rendered particle count (the budget
//! rule lives in `d2r-quality::vfx`). The scene and instance terms are UNRESOLVED in D2R and stay 0 here,
//! as before; with the bias at 0 (Ultra, the default) the query returns exactly the former constant.
//!
//! The bias is process-wide, like the original collection value. Preparation (pre-simulated recordings that are
//! written to the prepared cache) runs inside [`fixed_scope`] and always sees 0, so prepared outputs and their
//! cache identity do not depend on the tier.
use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU32, Ordering};

/// The VM host function that reads the bias.
pub const SYMBOL: &str = "sim.lodQueryPoint_float3_pCtxS";

static BIAS: AtomicU32 = AtomicU32::new(0); // f32 bits, 0.0

thread_local! {
    static FIXED: Cell<u32> = const { Cell::new(0) };
}

/// Sets the medium collection bias for the following ticks. The original clamps the stored value to [-1, 1];
/// a non-finite value counts as 0.
pub fn set_bias(v: f32) {
    BIAS.store(clamp_bias(v).to_bits(), Ordering::Relaxed);
}

fn clamp_bias(v: f32) -> f32 {
    if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 }
}

/// The stored bias.
pub fn bias() -> f32 {
    f32::from_bits(BIAS.load(Ordering::Relaxed))
}

/// The bias a tick on this thread adds to the query: the stored value, or 0 inside a [`fixed_scope`].
#[inline]
pub fn applied() -> f32 {
    gated(bias())
}

#[inline]
fn gated(b: f32) -> f32 {
    if b == 0.0 || FIXED.with(|f| f.get()) != 0 { 0.0 } else { b }
}

/// While alive, ticks on this thread see bias 0 (preparation of cached recordings).
pub struct FixedScope(PhantomData<*const ()>);

impl Drop for FixedScope {
    fn drop(&mut self) {
        FIXED.with(|f| f.set(f.get().saturating_sub(1)));
    }
}

/// Enters a scope in which the bias is 0 on the current thread (nestable).
pub fn fixed_scope() -> FixedScope {
    FIXED.with(|f| f.set(f.get() + 1));
    FixedScope(PhantomData)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The process-wide value is left alone: other VM tests read the query in parallel.
    #[test]
    fn bias_clamps_and_scopes() {
        assert_eq!(gated(0.4), 0.4);
        {
            let _a = fixed_scope();
            let _b = fixed_scope();
            assert_eq!(gated(0.4), 0.0);
        }
        assert_eq!(gated(0.4), 0.4);
        assert_eq!(gated(0.0), 0.0);
        assert_eq!(clamp_bias(3.0), 1.0);
        assert_eq!(clamp_bias(-3.0), -1.0);
        assert_eq!(clamp_bias(f32::NAN), 0.0);
        assert_eq!(bias(), 0.0);
    }
}
