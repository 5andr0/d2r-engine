use crate::standard_rock_component::AuthoredFrame;

#[derive(Clone, Copy)]
pub struct History {
    frame: u64,
    eye: [f32; 3],
    view: [f32; 16],
    projection: [f32; 16],
}

impl History {
    pub fn new(frame: u64, camera: &AuthoredFrame) -> Self {
        Self { frame, eye: eye(&camera.view), view: camera.view, projection: camera.projection }
    }

    #[cfg(feature = "dlss-nr")]
    pub fn previous_vp(self, frame: u64, camera: &AuthoredFrame) -> Option<[f32; 16]> {
        // Camera paths move by far less than 48 HD in a normal displayed interval.
        // Large translation, hard orientation and lens changes start a new history.
        let displacement_squared = self.eye.into_iter().zip(eye(&camera.view))
            .map(|(old, new)| (new - old).powi(2)).sum::<f32>();
        (self.frame.checked_add(1) == Some(frame)
            && displacement_squared.is_finite() && displacement_squared < 48.0_f32.powi(2)
            && !camera_cut(
                (&self.view, &self.projection), (&camera.view, &camera.projection),
            ))
            .then(|| crate::map_nr::view_projection(&self.view, &self.projection))
    }
}

/// world step 5d-1: moved unchanged from the viewer's bestiary_nr_motion.rs (which re-exports it).
/// Treat a sudden orbit-direction or lens change as an authored history cut.
/// Normal preview orbit and incremental zoom keep history.
pub fn camera_cut(previous: (&[f32; 16], &[f32; 16]), current: (&[f32; 16], &[f32; 16])) -> bool {
    let (view0, projection0) = previous;
    let (view1, projection1) = current;
    let facing_dot = [2, 6, 10].into_iter().map(|i| view0[i] * view1[i]).sum::<f32>();
    let lens_cut = [0, 5].into_iter().any(|i| {
        let ratio = (projection1[i] / projection0[i]).abs();
        !(0.8..=1.25).contains(&ratio)
    });
    !facing_dot.is_finite() || facing_dot < 0.866_025_4 || lens_cut
}

/// Invert the rigid row-vector view's translation without the projection or its jitter.
fn eye(view: &[f32; 16]) -> [f32; 3] {
    std::array::from_fn(|axis| {
        let axis = axis * 4;
        -(view[12] * view[axis] + view[13] * view[axis + 1] + view[14] * view[axis + 2])
    })
}

#[derive(Default)]
pub enum Mode {
    #[default]
    Legacy,
    Temporal(Option<History>),
}

pub type DrawActors<'a> = &'a mut dyn FnMut(&mut wgpu::RenderPass<'_>) -> usize;

pub struct SceneInputs<'a> {
    pub camera: &'a AuthoredFrame,
    pub ordinal: u64,
    pub depth: &'a wgpu::TextureView,
    pub reset: bool,
    pub draw_actors: Option<DrawActors<'a>>,
}

#[cfg(feature = "dlss-nr")]
#[derive(Default)]
pub struct Stabilization {
    pub active: bool,
    pub pending: Option<bool>,
    pub failed: bool,
    pub history: Option<History>,
}

#[cfg(feature = "dlss-nr")]
pub fn record_velocity(
    encoder: &mut wgpu::CommandEncoder, vectors: &wgpu::TextureView,
    depth: &wgpu::TextureView, draw: DrawActors<'_>,
) -> usize {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("NR original actor velocity"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: vectors, depth_slice: None, resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth, depth_ops: None, stencil_ops: None,
        }),
        ..Default::default()
    });
    draw(&mut pass)
}

#[cfg(all(test, feature = "dlss-nr"))]
mod tests {
    use super::*;

    #[test]
    fn dlss5_gameplay_camera_passes_incremental_motion_and_rejects_cuts() {
        let identity = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
        let first = AuthoredFrame { width: 1920, height: 1080, seconds: 0., view: identity, projection: identity };
        let history = History::new(3, &first);
        let mut camera = first.clone();
        camera.view[12] = -2.0;
        assert_eq!(history.previous_vp(4, &camera), Some(identity));
        assert!(history.previous_vp(5, &camera).is_none());
        camera.view[12] = -50.0;
        assert!(history.previous_vp(4, &camera).is_none());
        camera.view = identity;
        camera.projection[0] = 1.5;
        assert!(history.previous_vp(4, &camera).is_none());
    }
}
