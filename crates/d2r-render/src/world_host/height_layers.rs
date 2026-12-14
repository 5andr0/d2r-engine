//! world step 4c (monster): the host's height-layer hooks for the world source. The source's floor worker
//! hands each prepared window's terrain to the host (the d2r-es viewer: audio footstep layer maps) and admits or
//! forgets the result with the floor field. Same calls, same order and the same threads as the viewer's
//! `crate::audio::{prepare,note,admit,forget}_window_layers`; with no hooks installed every call is a no-op
//! (as a viewer built without `map-audio`). Domain neutral: the engine never reads the layer data.

use d2r_map::renderer_prep::RendererPrepared;
use std::sync::OnceLock;

/// The host's prepared layers of one window, carried from the floor worker to the frame thread unchanged.
pub type PreparedLayers = Box<dyn std::any::Any + Send>;

/// The four host calls (the viewer passes its audio functions).
pub struct HeightLayerHooks {
    /// Floor worker, hybrid runtime: decode the window's layers off the frame thread.
    pub prepare: fn(&str, [f32; 4], &RendererPrepared) -> Option<PreparedLayers>,
    /// Floor worker, catalogue source: note the window's layers in place.
    pub note: fn(&str, [f32; 4], &RendererPrepared),
    /// Frame thread: the window's floor field was admitted with these layers.
    pub admit: fn(&str, PreparedLayers),
    /// Frame thread: the window's floor field left (eviction, stale floor, hybrid release).
    pub forget: fn(&str),
}

static HOOKS: OnceLock<HeightLayerHooks> = OnceLock::new();

/// Installs the host's hooks once, before the source opens; false if hooks were already installed.
pub fn install(hooks: HeightLayerHooks) -> bool {
    HOOKS.set(hooks).is_ok()
}

pub fn prepare_window_layers(key: &str, bounds: [f32; 4], src: &RendererPrepared) -> Option<PreparedLayers> {
    HOOKS.get().and_then(|h| (h.prepare)(key, bounds, src))
}

pub fn note_window_layers(key: &str, bounds: [f32; 4], src: &RendererPrepared) {
    if let Some(h) = HOOKS.get() {
        (h.note)(key, bounds, src)
    }
}

pub fn admit_window_layers(key: &str, layers: PreparedLayers) {
    if let Some(h) = HOOKS.get() {
        (h.admit)(key, layers)
    }
}

pub fn forget_window_layers(key: &str) {
    if let Some(h) = HOOKS.get() {
        (h.forget)(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstalled_hooks_are_inert() {
        // a test binary never installs: every call returns as a viewer built without map-audio
        assert!(HOOKS.get().is_none());
        forget_window_layers("w0");
        admit_window_layers("w0", Box::new(7u32));
    }
}
