use crate::map_viewer::{M4, mul, transform};
use super::screen_box;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeerOverhead {
    pub bounds_px: [f32; 4],
    pub root_px: [f32; 2],
}

struct Request {
    frame: u64,
    local: u32,
    extent: [u32; 2],
}

pub(super) struct Camera {
    local: u32,
    size: [f32; 2],
    vp: M4,
}

#[derive(Default)]
pub(super) struct PeerOverheads {
    pending: Option<Request>,
    frame: Option<u64>,
    bodies: Vec<((u32, u32), PeerOverhead)>,
}

impl PeerOverheads {
    pub(super) fn reset(&mut self) {
        self.pending = None;
        self.frame = None;
        self.bodies.clear();
    }

    pub(super) fn arm(&mut self, frame: u64, local: u32, extent: [u32; 2]) {
        self.reset();
        self.pending = Some(Request { frame, local, extent });
    }

    pub(super) fn begin_stage(&mut self, view: &M4, projection: &M4) -> Option<Camera> {
        let pending = self.pending.take();
        self.reset();
        let request = pending?;
        let vp = mul(view, projection);
        if request.extent.contains(&0) || !vp.iter().all(|v| v.is_finite()) {
            return None;
        }
        self.frame = Some(request.frame);
        Some(Camera { local: request.local, size: request.extent.map(|v| v as f32), vp })
    }

    /// Called only on the success path of this body's terrain stage. An empty donor can still
    /// return success without binding the actor's body bank for this frame.
    pub(super) fn capture(&mut self, camera: &Camera, owner: (u32, u32), corpse_of: Option<u32>,
        body_bound: bool, at: [f32; 3], half_extent: impl FnOnce() -> f32) {
        if !body_bound || owner.0 == camera.local || owner.1 == 0 || corpse_of.is_some() {
            return;
        }
        let [x, y, z, w] = transform([at[0], at[1], at[2], 1.], &camera.vp);
        if ![x, y, z, w].into_iter().all(f32::is_finite) || w <= 0. || z < 0. || z > w {
            return;
        }
        let half = half_extent();
        if !(half.is_finite() && half > 0.) {
            return;
        }
        let Some(bounds_px) = screen_box(&camera.vp, at, half, camera.size) else { return };
        let [left, top, width, height] = bounds_px;
        if !bounds_px.into_iter().all(f32::is_finite) || width <= 0. || height <= 0.
            || left >= camera.size[0] || top >= camera.size[1] || left + width <= 0. || top + height <= 0. {
            return;
        }
        let root_px = [(1. + x / w) * 0.5 * camera.size[0], (1. - y / w) * 0.5 * camera.size[1]];
        if root_px.into_iter().all(f32::is_finite) {
            self.bodies.push((owner, PeerOverhead { bounds_px, root_px }));
        }
    }

    pub(super) fn get(&self, frame: u64, id: u32, generation: u32) -> Option<PeerOverhead> {
        if self.frame != Some(frame) {
            return None;
        }
        self.bodies.iter().find(|(owner, _)| *owner == (id, generation)).map(|(_, body)| *body)
    }
}
