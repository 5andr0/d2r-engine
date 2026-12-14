//! Texture Quality: the original loader drops top mip levels of some textures at load (STATIC).
//!
//! Rule, read in the original texture loader:
//! - `global = 5 - Texture Quality` (0 at VeryHigh, so nothing changes there);
//! - only paths accepted by [`eligible`] are reduced;
//! - `k = min(global, floor(log2(min(width, height))) - 2)`, and `k = 0` when that log is below 2, so the
//!   smaller side keeps at least 4 px;
//! - width and height are shifted right by `k`, the mip count drops by `k`, and the GPU texture is created at
//!   the reduced size.
//!
//! UNRESOLVED:
//! - When `k` exceeds the stored mip count, the original clears the data pointer.
//! - When `k` equals the stored mip count, the original's mip count becomes 0.
//!
//! What the resource holds in either case was not read. [`reduce`] refuses both cases instead of guessing. Whether the original reads
//! the dropped levels from disk was not read.
use d2r_assets::texture::Texture;

/// Path prefixes the reduction applies to, compared case-sensitively.
pub const PREFIXES: [&str; 4] = ["data/hd/character/", "data/hd/objects/", "data/hd/items/", "data/hd/env/"];

/// The original path predicate:
/// - no `$` anywhere in the path;
/// - the extension (from the last `.` of the last path component that is not the component's first
///   character) begins with `.texture` (an 8-byte compare);
/// - the path begins with one of [`PREFIXES`].
pub fn eligible(path: &str) -> bool {
    let b = path.as_bytes();
    if b.contains(&b'$') {
        return false;
    }
    let mut ext = None;
    let mut component_start = true;
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'/' | b'\\' => {
                ext = None;
                component_start = true;
            }
            b'.' if !component_start => ext = Some(i),
            _ => component_start = false,
        }
    }
    let Some(e) = ext else { return false };
    if !b[e..].starts_with(b".texture") {
        return false;
    }
    PREFIXES.iter().any(|p| b.starts_with(p.as_bytes()))
}

/// Number of top levels the original drops for a `width` x `height` texture at this Texture Quality skip
/// (`QualitySettings::texture_skip`, 0..3).
pub fn skip_levels(skip: u32, width: u32, height: u32) -> u32 {
    let side = width.min(height);
    if side == 0 {
        return 0;
    }
    let log = 31 - side.leading_zeros();
    let fit = if log >= 2 { log - 2 } else { 0 };
    fit.min(skip)
}

/// Levels to drop for this path, or 0 when the path is not eligible.
pub fn skip_for(path: &str, skip: u32, width: u32, height: u32) -> u32 {
    if skip == 0 || !eligible(path) { 0 } else { skip_levels(skip, width, height) }
}

/// Drop the top `k` levels: the result is the texture the original creates on the GPU.
pub fn reduce(texture: Texture, k: u32) -> Result<Texture, String> {
    if k == 0 {
        return Ok(texture);
    }
    if k as usize >= texture.mips.len() {
        return Err(format!(
            "texture quality would drop {k} of {} stored levels (original behaviour UNRESOLVED)",
            texture.mips.len()
        ));
    }
    let mut t = texture;
    t.mips.drain(..k as usize);
    t.width >>= k;
    t.height >>= k;
    debug_assert_eq!((t.mips[0].width, t.mips[0].height), (t.width.max(1), t.height.max(1)));
    Ok(t)
}

/// [`skip_for`] and [`reduce`] in one call.
pub fn apply(path: &str, skip: u32, texture: Texture) -> Result<Texture, String> {
    let k = skip_for(path, skip, texture.width, texture.height);
    reduce(texture, k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2r_assets::texture::{Format, Mip};
    use std::sync::Arc;

    #[test]
    fn predicate() {
        assert!(eligible("data/hd/env/act1/x.texture"));
        assert!(eligible("data/hd/character/monsters/a/b.texture"));
        assert!(eligible("data/hd/items/weapons/x.textureb"), "8-byte compare");
        assert!(!eligible("data/hd/env/act1/x$y.texture"));
        assert!(!eligible("data/hd/ENV/act1/x.texture"), "case-sensitive prefix");
        assert!(!eligible("data/hd/env/act1/x.Texture"), "case-sensitive extension");
        assert!(!eligible("data/hd/global/ui/x.texture"));
        assert!(!eligible("data/hd/env/act1/.texture"), "leading dot is not an extension");
        assert!(!eligible("data/hd/env/a.texture/b"), "extension only in the last component");
        assert!(!eligible("data/hd/env/act1/x.model"));
    }

    #[test]
    fn levels() {
        assert_eq!(skip_levels(3, 1024, 1024), 3);
        assert_eq!(skip_levels(3, 1024, 16), 2, "16 px side keeps 4 px");
        assert_eq!(skip_levels(3, 8, 2048), 1);
        assert_eq!(skip_levels(3, 4, 4), 0);
        assert_eq!(skip_levels(3, 2, 2), 0);
        assert_eq!(skip_levels(1, 2048, 2048), 1);
        assert_eq!(skip_levels(0, 2048, 2048), 0);
        assert_eq!(skip_for("data/hd/global/ui/x.texture", 3, 512, 512), 0);
    }

    fn tex(w: u32, h: u32, n: u32) -> Texture {
        let mips = (0..n)
            .map(|i| Mip { width: (w >> i).max(1), height: (h >> i).max(1), bytes: Arc::from(vec![i as u8].as_slice()) })
            .collect();
        Texture { source_format: 31, format: Format::Rgba8, width: w, height: h, mips }
    }

    #[test]
    fn reduces_like_the_loader() {
        let t = apply("data/hd/env/x.texture", 2, tex(256, 64, 9)).unwrap();
        assert_eq!((t.width, t.height, t.mips.len(), t.mips[0].bytes[0]), (64, 16, 7, 2));
        let t = apply("data/hd/env/x.texture", 0, tex(256, 64, 9)).unwrap();
        assert_eq!(t.mips.len(), 9);
        assert!(reduce(tex(256, 256, 2), 2).is_err());
    }
}
