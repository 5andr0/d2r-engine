//! Startup texture quality for original HD world material resources.
use super::Texture;
use std::{borrow::Cow, sync::OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextureQuality {
    Low,
    Medium,
    High,
    #[default]
    VeryHigh,
}

impl TextureQuality {
    pub fn startup() -> Self {
        static TIER: OnceLock<TextureQuality> = OnceLock::new();
        *TIER.get_or_init(|| Self::parse(std::env::var("D2R_TEXTURE_QUALITY").ok().as_deref()))
    }

    pub fn parse(value: Option<&str>) -> Self {
        let value = value.unwrap_or("").trim();
        match value.parse::<i64>() {
            Ok(n) => match n.clamp(2, 5) {
                2 => Self::Low,
                3 => Self::Medium,
                4 => Self::High,
                _ => Self::VeryHigh,
            },
            Err(_) if value.eq_ignore_ascii_case("low") => Self::Low,
            Err(_) if value.eq_ignore_ascii_case("medium") => Self::Medium,
            Err(_) if value.eq_ignore_ascii_case("high") => Self::High,
            _ => Self::VeryHigh,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::VeryHigh => "veryhigh",
        }
    }

    /// First source mip for a reduced GPU image. A compressed base must also
    /// satisfy WebGPU's block alignment even for uncommon non-power-of-two art.
    pub fn first_mip(self, path: &str, width: u32, height: u32, levels: usize, block: (u32, u32)) -> usize {
        let requested = match self {
            Self::VeryHigh => return 0,
            Self::High => 1,
            Self::Medium => 2,
            Self::Low => 3,
        };
        if !original_quality_path(path) {
            return 0;
        }
        let min_side = width.min(height);
        let by_size = min_side.checked_ilog2().unwrap_or(0).saturating_sub(2) as usize;
        let max_drop = requested.min(by_size).min(levels.saturating_sub(1));
        (1..=max_drop).rev().find(|&n| (width >> n) % block.0 == 0 && (height >> n) % block.1 == 0).unwrap_or(0)
    }

    /// Select once at the GPU upload boundary, after any full-resolution
    /// source transforms. Remaining mip payloads share their original storage.
    pub fn image<'a>(self, path: &str, t: &'a Texture) -> Cow<'a, Texture> {
        let first = self.first_mip(path, t.width, t.height, t.mips.len(), t.format.block_dimensions());
        if first == 0 { return Cow::Borrowed(t); }
        let mips = t.mips[first..].to_vec();
        Cow::Owned(Texture { width: mips[0].width, height: mips[0].height, source_format: t.source_format, format: t.format, mips })
    }
}

// Original loader compares the prefix and first eight bytes of the final
// extension case-sensitively. A dollar sign denotes an excluded input.
fn original_quality_path(path: &str) -> bool {
    const PREFIXES: [&str; 4] = ["data/hd/character/", "data/hd/objects/", "data/hd/items/", "data/hd/env/"];
    if path.contains('$') || !PREFIXES.iter().any(|&prefix| path.starts_with(prefix)) {
        return false;
    }
    let file = path.rsplit(['/', '\\']).next().unwrap_or("");
    file.rsplit_once('.').is_some_and(|(stem, ext)| stem.bytes().any(|c| c != b'.') && ext.starts_with("texture"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_tiers_preserve_four_texels_and_valid_gpu_extents() {
        use TextureQuality::*;
        for (setting, tier, expected) in [("low", Low, 3), ("medium", Medium, 2), ("high", High, 1), ("veryhigh", VeryHigh, 0)] {
            assert_eq!(TextureQuality::parse(Some(setting)), tier);
            for path in ["data/hd/objects/a.texture", "data/hd/character/a.texture", "data/hd/items/a.textureb", "data/hd/env/a.texture"] {
                assert_eq!(tier.first_mip(path, 512, 128, 10, (4,4)), expected);
            }
            for path in ["data/hd/global/ui/a.texture", "data/hd/vfx/a.texture", "data/hd/environment/a.texture",
                         "data/hd/ENV/a.texture", "data/hd/env/a.Texture", "data/hd/env/.texture",
                         "data/hd/env/a$test.texture", "data/hd/env/a.texture/b", "data/hd/env/a.model"] {
                assert_eq!(tier.first_mip(path, 512, 128, 10, (4,4)), 0);
            }
        }
        assert_eq!(TextureQuality::parse(None), VeryHigh);
        for (input, tier) in [("2", Low), ("3", Medium), ("4", High), ("5", VeryHigh),
                              ("1", Low), ("6", VeryHigh), (" MEDIUM ", Medium), ("VERY-HIGH", VeryHigh),
                              ("true", VeryHigh), ("false", VeryHigh)] {
            assert_eq!(TextureQuality::parse(Some(input)), tier);
        }
        let p = "data/hd/env/a.texture";
        for (w,h,mips,skip) in [(256,8,9,1),(4,128,8,0),(64,16,1,0),(24,64,6,1)] {
            assert_eq!(Low.first_mip(p,w,h,mips,(4,4)),skip);
        }
    }
}
