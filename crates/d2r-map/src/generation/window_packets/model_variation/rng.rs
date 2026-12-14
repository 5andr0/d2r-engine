//! ModelVariation random stream with seed expansion, state refill and output tempering.
//! This owns a processing stream; it chooses no application/native seed.
use super::{Result, RngConfigurationOrigin, RngInput, StateSnapshot, VariationError};

#[derive(Clone, Copy)]
pub(super) struct Rng {
    pub state: StateSnapshot,
}
impl Rng {
    pub fn configured(input: RngInput) -> Result<(Self, String, RngConfigurationOrigin)> {
        let (state, provenance, origin) = match input {
            RngInput::ConfiguredStandaloneSeed { seed, provenance } => {
                let mut words = [0; 624];
                words[0] = if seed == 0 { 1 } else { seed };
                for i in 1..624 {
                    let p = words[i - 1];
                    words[i] = (p ^ (p >> 30))
                        .wrapping_mul(0x6c07_8965)
                        .wrapping_add(i as u32);
                }
                (
                    StateSnapshot {
                        words,
                        index: 624,
                        draws: 0,
                    },
                    provenance,
                    RngConfigurationOrigin::ConfiguredStandaloneSeed(seed),
                )
            }
            RngInput::ConfiguredState { state, provenance } => {
                if state.index > 624 || state.words.iter().all(|w| *w == 0) {
                    return Err(VariationError::Invalid("MT state/index"));
                }
                (state, provenance, RngConfigurationOrigin::ConfiguredState)
            }
        };
        Ok((Self { state }, provenance, origin))
    }
    /// Caller preflights the entire invocation's draw-count addition.
    pub fn next(&mut self) -> u32 {
        let a = &mut self.state.words;
        if self.state.index == 624 {
            for i in 0..624 {
                let x = (a[i] & 0x8000_0000) | (a[(i + 1) % 624] & 0x7fff_ffff);
                a[i] = a[(i + 397) % 624] ^ (x >> 1) ^ ((x & 1) * 0x9908_b0df);
            }
            self.state.index = 0;
        }
        let mut x = a[self.state.index as usize];
        self.state.index += 1;
        self.state.draws = self.state.draws.checked_add(1).expect("preflighted draws");
        x ^= x >> 11;
        x ^= (x & 0xff3a_58ad) << 7;
        x ^= (x & 0xffff_df8c) << 15;
        x ^ (x >> 18)
    }
}
