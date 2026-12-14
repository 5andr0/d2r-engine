//! world step 5b (monster): the world frame's output extent and scene (render) extent. The output extent
//! statics and functions moved unchanged from the d2r-es viewer's main.rs (923 `--extent`, ui live output pair);
//! the scene extent is the host's (the viewer installs `sr::scene_ext`, DLSS SR render size), else the output.

/// 923: output extent (`--extent WxH`, default native 1920x1080; set once before the scene).
pub static OUTPUT_EXTENT: std::sync::OnceLock<[u32; 2]> = std::sync::OnceLock::new();
/// Shared packet extent of the realm and connected renderers, including concurrent first callers.
pub fn claim_extent(request: [u32; 2]) -> Result<(), String> {
    if request.contains(&0) { return Err("cannot open a renderer with a zero extent".into()); }
    let first = *OUTPUT_EXTENT.get_or_init(|| request);
    // A world reopened at a new window extent rebases the live pair first
    // ([`rebase_extent`]); the claim then checks against the live pair, not only the first open's.
    let established = if rebase_on() { ext() } else { first };
    if request != established { return Err(format!("renderer output already fixed at {established:?}, asked {request:?}")); }
    Ok(())
}

/// Attached DX12 host uses the same fixed size in both controllers. Standalone callers may use a separate render size.
pub fn claim_attached_extent(request: [u32; 2]) -> Result<(), String> {
    claim_extent(request)?;
    if ext() != request || scene_ext() != request {
        return Err(format!("renderer extent conflict: request {request:?}, output {:?}, scene {:?}", ext(), scene_ext()));
    }
    Ok(())
}
// A nonzero pair is only published after the frame-boundary transaction.
static LIVE_OUTPUT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub fn ext() -> [u32; 2] {
    let live = LIVE_OUTPUT.load(std::sync::atomic::Ordering::Acquire);
    if live == 0 {
        *OUTPUT_EXTENT.get().unwrap_or(&crate::map_terrain::NATIVE_EXTENT)
    } else {
        [(live >> 32) as u32, live as u32]
    }
}

/// The output extent of the next open, when the window changed size (Alt+Enter to a 4K
/// fullscreen). Called by the host only while no world or stage renderer is open (between a close and the next
/// open); every renderer reads [`ext`] when it is built. `D2R_EXTENT_REBASE=0` keeps the first open's extent
/// for the process, as before.
pub fn rebase_extent(extent: [u32; 2]) -> bool {
    if !rebase_on() || extent.contains(&0) || OUTPUT_EXTENT.get().is_none() {
        return false;
    }
    publish_extent(extent);
    true
}

fn rebase_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_EXTENT_REBASE").map_or(true, |v| v != "0"))
}

pub fn publish_extent([w, h]: [u32; 2]) {
    let pair = (u64::from(w) << 32) | u64::from(h);
    LIVE_OUTPUT.store(pair, std::sync::atomic::Ordering::Release);
}

/// world: the host's scene extent (viewer: `sr::scene_ext`, the DLSS SR render size or the output extent).
static SCENE_EXT: std::sync::OnceLock<fn() -> [u32; 2]> = std::sync::OnceLock::new();

/// world: installs the host's scene extent once, before the scene; false if one was installed.
pub fn set_scene_ext(f: fn() -> [u32; 2]) -> bool {
    SCENE_EXT.set(f).is_ok()
}

/// Scene (render) extent: the host's, else the output extent [`ext`].
pub fn scene_ext() -> [u32; 2] {
    SCENE_EXT.get().map_or_else(ext, |f| f())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extents_default_to_native_and_follow_the_live_pair() {
        // one test owns the process statics: native default, live pair, scene extent without a host
        assert_eq!(ext(), *OUTPUT_EXTENT.get().unwrap_or(&crate::map_terrain::NATIVE_EXTENT));
        assert_eq!(scene_ext(), ext());
        publish_extent([2560, 1440]);
        assert_eq!(ext(), [2560, 1440]);
        assert_eq!(scene_ext(), [2560, 1440]);
    }
}
