//! Scalar value noise (`D2RSourceScalarNoise`) with quintic interpolation.

// Ken Perlin's Improved Noise permutation (2002, https://cs.nyu.edu/~perlin/noise/).
// First 256 entries of perm from Stefan Gustavson's public-domain noise1234.c:
// https://github.com/stegu/perlin-noise/blob/a624f5a18395c0ebc04738191efddf1dbd2cad9d/src/noise1234.c#L53-L65
// Expand unsuffixed literals so each sampler keeps its original index type.
#[rustfmt::skip]
macro_rules! perlin_permutation {
    () => {
        [
            151, 160, 137, 91, 90, 15, 131, 13, 201, 95, 96, 53, 194, 233, 7, 225,
            140, 36, 103, 30, 69, 142, 8, 99, 37, 240, 21, 10, 23, 190, 6, 148,
            247, 120, 234, 75, 0, 26, 197, 62, 94, 252, 219, 203, 117, 35, 11, 32,
            57, 177, 33, 88, 237, 149, 56, 87, 174, 20, 125, 136, 171, 168, 68, 175,
            74, 165, 71, 134, 139, 48, 27, 166, 77, 146, 158, 231, 83, 111, 229, 122,
            60, 211, 133, 230, 220, 105, 92, 41, 55, 46, 245, 40, 244, 102, 143, 54,
            65, 25, 63, 161, 1, 216, 80, 73, 209, 76, 132, 187, 208, 89, 18, 169,
            200, 196, 135, 130, 116, 188, 159, 86, 164, 100, 109, 198, 173, 186, 3, 64,
            52, 217, 226, 250, 124, 123, 5, 202, 38, 147, 118, 126, 255, 82, 85, 212,
            207, 206, 59, 227, 47, 16, 58, 17, 182, 189, 28, 42, 223, 183, 170, 213,
            119, 248, 152, 2, 44, 154, 163, 70, 221, 153, 101, 155, 167, 43, 172, 9,
            129, 22, 39, 253, 19, 98, 108, 110, 79, 113, 224, 232, 178, 185, 112, 104,
            218, 246, 97, 228, 251, 34, 242, 193, 238, 210, 144, 12, 191, 179, 162, 241,
            81, 51, 145, 235, 249, 14, 239, 107, 49, 192, 214, 31, 181, 199, 106, 157,
            184, 84, 204, 176, 115, 121, 50, 45, 127, 4, 150, 254, 138, 236, 205, 93,
            222, 114, 67, 29, 24, 72, 243, 141, 128, 195, 78, 66, 215, 61, 156, 180,
        ]
    };
}
pub(super) use perlin_permutation;

const PERM: [u8; 256] = perlin_permutation!();

// Generated from M. Saito and M. Matsumoto's SFMT19937 (32-bit single-seed stream).
// https://www.math.sci.hiroshima-u.ac.jp/m-mat/MT/SFMT/
// Seed 0xcafe_4269. For each of the first 256 words w in order, store the binary32
// bits of ((w & 0x7f_ffff) as f32 - 4194304.0) / 4194304.0. All steps are exact.
#[rustfmt::skip]
const VALUES: [u32; 256] = [
    0x3f5420d0, 0x3f1e9b8c, 0x3e1b5ad0, 0x3e8b6b58, 0xbe42dd90, 0xbeb03a98, 0xbee5c298, 0xbf2b9388,
    0x3f329318, 0x3dc89900, 0x3e7bfa60, 0xbf36d250, 0x3edd1d50, 0x3f359624, 0x3f439a34, 0xbeb73840,
    0x3ec99498, 0x3eb67950, 0xbf0b7170, 0xbe9c8528, 0x3f4f26a8, 0xbf24d878, 0xbe12d250, 0xbc663d00,
    0x3ca3c580, 0x3f09f1cc, 0x3cef0f80, 0xbe8a7678, 0xbeadd478, 0xbf3af6ac, 0x3e56f620, 0x3f27420c,
    0xbe0bcae0, 0x3ecc9268, 0x3f154a50, 0x3f178dd8, 0x3f491844, 0x3f1cbd88, 0xbf0ee010, 0xbf1c6194,
    0x3f712d4c, 0xbf03a27c, 0xbbe54200, 0xbe5b4bd0, 0xbdf90260, 0x3e191090, 0xbe4e0d70, 0xbe0e8520,
    0xbf1c4b2c, 0x3eb17a30, 0x3f6726fc, 0xbf003988, 0x3f757804, 0x3ebf9728, 0xbe73a6d0, 0x3e4e3790,
    0x3f708854, 0x3eb29388, 0x3f6ccab8, 0x3f4ca190, 0x3e83e410, 0x3e9b3e38, 0x3f771b08, 0x3f348f78,
    0x3f55b2e4, 0xbdcdb480, 0xbe05fa90, 0xbe8fadc0, 0xbf7227b0, 0xbebbb430, 0x3cce1180, 0x3e2d9e40,
    0x3c8c8100, 0x3f657898, 0x3f06f4e8, 0xbdf77680, 0x3dd08860, 0xbf1153ec, 0x3f0c510c, 0xbb844e00,
    0x3f2ae0fc, 0x3f180c48, 0x3f3574e4, 0xbec89a58, 0xbf504f48, 0xbf245408, 0x3f24bfb8, 0xbf035ce0,
    0xbe21f300, 0xbeac2308, 0xbeefc398, 0xbf5a8ad8, 0x3eb28788, 0x3f466610, 0x3e5d8500, 0xbe888d68,
    0xbe554df0, 0xbf2a5708, 0x3f5a27a8, 0x3e9710e8, 0x3f1aa504, 0xbf71743c, 0x3e5ea500, 0xbec11c98,
    0x3d598e00, 0xbf334b14, 0x3f378fb4, 0x3f395a24, 0x3f3cf5bc, 0xbe8c4d30, 0xbd14fb80, 0x3f1fec48,
    0xbf16a1a0, 0xbe881f30, 0xbd687a80, 0xbe5e8d60, 0xbf10acb0, 0xbed33bd8, 0x3d3fea00, 0x3f3a3dd4,
    0xbe567920, 0xbe3c5530, 0xbe208310, 0x3f2d0a24, 0x3f394730, 0xbf73d820, 0xbf183e20, 0xbcba4380,
    0x3f4e3688, 0x3ed9ba38, 0x3f6ca4b8, 0x3f618700, 0x3f3d4290, 0x3f12ac54, 0x3dde8b60, 0xbed0e1c8,
    0x3f34685c, 0xbeefd358, 0x3f1e97ec, 0xbf157668, 0x3ec08f80, 0x3d2c5200, 0xbe7cb9d0, 0xbf2d45d4,
    0xbe0d3660, 0x3f589354, 0xbf44ded4, 0x3f1d1f08, 0xbf477d38, 0x3eb48258, 0x3cef4900, 0xbf4aefe8,
    0x3e84add8, 0xbe214c80, 0x3f2f847c, 0x3e8620d0, 0xbd25c240, 0xbf7c4ed4, 0xbe285090, 0x3f108d0c,
    0x3f23e66c, 0x3f396f08, 0x3ee30878, 0x3f6c8bbc, 0x3efee560, 0xbf21d71c, 0xbf3aef68, 0xbf6bc9d4,
    0xbe97eeb8, 0x3f05ad28, 0xbf26bbc4, 0xbe99b578, 0xbf66a2a0, 0x3eb5e350, 0xbe9933d0, 0xbe8ca000,
    0x3ee36e68, 0xbdabb2a0, 0x3f1d0638, 0x3f6ef7d8, 0xbf006634, 0xbefd3498, 0x3f7aa7dc, 0xbf33db68,
    0xbf08ec70, 0xbf2d381c, 0xbf7591b8, 0x3eda57a8, 0x3f44061c, 0x3ebea568, 0xbee3b6f0, 0x3eafd900,
    0xbe379980, 0x3f155a4c, 0xbdb72b40, 0x3f3e0d80, 0x3e883648, 0x3c940f00, 0x3f1529dc, 0x3f145f74,
    0xbeea7560, 0x3f53f548, 0xbf4f5eb4, 0x3e413ce0, 0x3f5f44ec, 0x3f2f5e58, 0x3e25c780, 0x3f611474,
    0x3e8727d8, 0x3f202e08, 0xbe9fa1f0, 0xbe512ea0, 0x3ed60f98, 0x3e8583a0, 0xbe8bbd18, 0x3ef887e8,
    0x3eb1db90, 0x3f640480, 0x3f489b38, 0xbe50be40, 0xbddbec40, 0x3f0d59d8, 0xbf2031b4, 0x3f5b2b4c,
    0x3f51ff30, 0xbebfa230, 0x3f0f55b0, 0xbd099940, 0x3f326048, 0xbea0fc80, 0xbe80c798, 0x3f619e2c,
    0xbd8b36e0, 0x3f522ed4, 0x3f2478bc, 0xbe346a40, 0x3f4a4f20, 0xbece4398, 0x3f6d1910, 0x3f5537c4,
    0xbf3d2d88, 0x3f557a48, 0xbe8cd4d0, 0xbf5ad89c, 0x3ed65928, 0xbe4ab0f0, 0x3d424100, 0x3f79cb18,
    0x3e95a5e8, 0xbe89e1d0, 0xbe9169f8, 0xbf2d84f0, 0x3f7682ec, 0xbd4554c0, 0xbee39e98, 0xbe9495f0,
];

pub fn d2r_source_scalar_noise(x: f32) -> f32 {
    if !x.is_finite() || x < -2147483000.0 || x > 2147483000.0 {
        return 0.0;
    }
    let base = x.floor() as i32;
    let cell = base as u32;
    let t = x - base as f32;
    let t2 = t * t;
    let t3 = t2 * t;
    let q = t * 6.0 - 15.0;
    let w = (t * q + 10.0) * t3;
    let a = f32::from_bits(VALUES[PERM[(cell & 255) as usize] as usize]);
    let b = f32::from_bits(VALUES[PERM[(cell.wrapping_add(1) & 255) as usize] as usize]);
    a + w * (b - a)
}
