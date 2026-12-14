//! D2 seed generator (`D2SeedStrc`), ported from D2MOO (MIT, Copyright (c) 2020-2025
//! The Phrozen Keep community): `SEED_RollRandomNumber`, `SEED_RollLimitedRandomNumber`,
//! `SEED_InitLowSeed` (D2Common `D2Seed.cpp`), as compiled into PieceGenerator.cpp.

/// `D2SeedStrc { nLowSeed, nHighSeed }` (`lSeed` aliases both halves).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seed {
    pub low: u32,
    pub high: u32,
}

impl Seed {
    /// `SEED_InitLowSeed(pSeed, int nLowSeed)`: high seed becomes 666.
    pub fn init_low(low: u32) -> Self {
        Self { low, high: 666 }
    }

    /// `lSeed = nHighSeed + 0x6AC690C5i64 * nLowSeed` (never overflows i64; unsigned is equal).
    pub fn roll(&mut self) -> u64 {
        let l = (self.high as u64).wrapping_add(0x6AC6_90C5u64.wrapping_mul(self.low as u64));
        self.low = l as u32;
        self.high = (l >> 32) as u32;
        l
    }

    /// `SEED_RollLimitedRandomNumber(pSeed, int nMax)`.
    pub fn limited(&mut self, max: i32) -> u32 {
        if max > 0 {
            if (max - 1) & max != 0 {
                (self.roll() as u32) % (max as u32)
            } else {
                (self.roll() & (max - 1) as u64) as u32
            }
        } else {
            0
        }
    }
}
