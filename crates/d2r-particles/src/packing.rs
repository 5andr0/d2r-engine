//! Selected VFX bridge layout; all words are caller supplied, including position.w.
pub const VFX_STRIDE: usize = 76;
pub const ATTRIBUTES: [(&str, usize, usize); 6] = [
    ("position", 0, 4),
    ("normal", 16, 3),
    ("tangent", 28, 4),
    ("uv", 44, 2),
    ("uv2", 52, 2),
    ("color", 60, 4),
];
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VfxVertex {
    pub position: [u32; 4],
    pub normal: [u32; 3],
    pub tangent: [u32; 4],
    pub uv: [u32; 2],
    pub uv2: [u32; 2],
    pub color: [u32; 4],
}
impl VfxVertex {
    pub fn to_le_bytes(&self) -> [u8; 76] {
        let mut out = [0; 76];
        for (i, word) in self
            .position
            .iter()
            .chain(&self.normal)
            .chain(&self.tangent)
            .chain(&self.uv)
            .chain(&self.uv2)
            .chain(&self.color)
            .enumerate()
        {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        out
    }
    pub fn from_le_bytes(bytes: [u8; 76]) -> Self {
        let words: [u32; 19] = std::array::from_fn(|i| {
            u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap())
        });
        Self {
            position: words[0..4].try_into().unwrap(),
            normal: words[4..7].try_into().unwrap(),
            tangent: words[7..11].try_into().unwrap(),
            uv: words[11..13].try_into().unwrap(),
            uv2: words[13..15].try_into().unwrap(),
            color: words[15..19].try_into().unwrap(),
        }
    }
}
