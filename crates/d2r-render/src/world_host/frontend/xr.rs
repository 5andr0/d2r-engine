//! The VR hand layer on the realm screen heroes, for the offline close-up videos
//! (`bin/client-vr-hands.rs`). Nothing here runs unless a harness calls it.
//!
//! - [`FrontendScene::set_xr`]: the VR layer key of a stage hero (`PlayerActor::xr`);
//! - [`FrontendScene::set_camera`]: a stage camera (eye in world coordinates, yaw, pitch, vertical FOV, near);
//! - [`FrontendScene::hero_world`]: the world matrices of a stage hero's bones in its current pose;
//! - [`set_fixed_dt`]: a fixed frame step instead of the wall clock, so every dumped frame advances the idle clip,
//!   the effects and the layer by the same time whatever the dump costs.
//! - vrphase3 1212: [`set_eye`]: one stereo eye instead of the stage camera (view and asymmetric projection of
//!   the VR session, `d2r_xr::math`), and [`FrontendScene::hero_actor_world`] (the hero's actor matrix, for
//!   the world-to-skeleton map of the controller grips). The second eye of a frame renders with a zero step
//!   ([`set_fixed_dt`] `Some(0.)`), so the clips, the effects and the world clock advance once per frame.

use super::FrontendScene;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

/// `u32::MAX`: none (the wall clock); otherwise the bits of a finite step >= 0.
static FIXED_DT: AtomicU32 = AtomicU32::new(u32::MAX);

/// A fixed frame step in seconds (None: the wall clock, the default; 0 allowed: a second eye of the same frame).
pub fn set_fixed_dt(dt: Option<f32>) {
    FIXED_DT.store(dt.filter(|d| d.is_finite() && *d >= 0.).map_or(u32::MAX, f32::to_bits), Ordering::Relaxed);
}
/// The frame step of [`set_fixed_dt`].
pub fn fixed_dt() -> Option<f32> {
    match FIXED_DT.load(Ordering::Relaxed) {
        u32::MAX => None,
        b => Some(f32::from_bits(b)),
    }
}

/// One stereo eye in world coordinates (right-handed, `+Y` up, as `Camera::frame` before its z reflection).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    /// `eye_from_world` (rigid, `-Z` forward).
    pub view: glam::Mat4,
    /// Right-handed reverse-Z projection (`d2r_xr::math::projection` of the eye's rendered field of view).
    pub projection: glam::Mat4,
    /// The shader time of the frame (both eyes the same); None: the stage clock.
    pub seconds: Option<f32>,
}
static EYE: Mutex<Option<Eye>> = Mutex::new(None);
/// The eye the next front-end frames render with (None: the stage camera, the default).
pub fn set_eye(eye: Option<Eye>) {
    *EYE.lock().unwrap_or_else(|e| e.into_inner()) = eye;
}
pub fn eye() -> Option<Eye> {
    *EYE.lock().unwrap_or_else(|e| e.into_inner())
}
/// The stage camera's frame with the eye of [`set_eye`] in its place: the same z reflection as
/// `Camera::frame` (the host takes left-handed matrices), the scene extent and the time kept.
pub(super) fn eye_frame(mut f: crate::standard_rock_component::AuthoredFrame) -> crate::standard_rock_component::AuthoredFrame {
    if let Some(e) = eye() {
        let reflect = glam::Mat4::from_scale(glam::Vec3::new(1., 1., -1.));
        f.view = (reflect * e.view).to_cols_array();
        f.projection = (e.projection * reflect).to_cols_array();
        if let Some(s) = e.seconds {
            f.seconds = s;
        }
    }
    f
}

impl FrontendScene {
    fn actor(&mut self, stage: usize, slot: usize) -> Result<&mut crate::map_actor::PlayerActor, String> {
        let h = self.scene.frontend.as_mut().ok_or("vrhands: no front-end heroes")?;
        let s = h.stages.get_mut(stage).and_then(|s| s.get_mut(slot)).ok_or("vrhands: no such stage hero")?;
        Ok(match s.own.as_mut() {
            Some(own) => own,
            None => &mut h.looks[s.look].1,
        })
    }
    /// The VR layer key of hero `slot` of stage `stage` (None: off).
    pub fn set_xr(&mut self, stage: usize, slot: usize, key: Option<crate::xr::XrKey>) -> Result<(), String> {
        self.actor(stage, slot)?.xr = key;
        Ok(())
    }
    /// The camera of stage `stage`: `eye` in world coordinates (the stage translation is taken off here), yaw and
    /// pitch in degrees as the installed Camera3D, vertical FOV in degrees and the near plane (HD).
    pub fn set_camera(&mut self, stage: usize, eye: [f32; 3], yaw_degrees: f32, pitch_degrees: f32, fov_degrees: f32, near: f32) -> Result<(), String> {
        let s = self.stages.get_mut(stage).ok_or("vrhands: stage index")?;
        s.camera.eye = std::array::from_fn(|i| eye[i] - s.t[i]);
        s.camera.yaw_degrees = yaw_degrees;
        s.camera.pitch_degrees = pitch_degrees;
        s.camera.fov_degrees = fov_degrees;
        s.near = near;
        Ok(())
    }
    /// The world camera eye, yaw, pitch and FOV of stage `stage` as installed (plus its translation).
    pub fn camera(&self, stage: usize) -> Result<([f32; 3], f32, f32, f32, f32), String> {
        let s = self.stages.get(stage).ok_or("vrhands: stage index")?;
        Ok((std::array::from_fn(|i| s.camera.eye[i] + s.t[i]), s.camera.yaw_degrees, s.camera.pitch_degrees, s.camera.fov_degrees, s.near))
    }
    /// World matrices (column form) of every bone of hero `slot` of stage `stage` in its current pose (layer
    /// included): the actor world times the pose world.
    pub fn hero_world(&mut self, stage: usize, slot: usize) -> Result<Vec<glam::Mat4>, String> {
        let actor = self.actor(stage, slot)?;
        let key = actor.pose_key_now().map_err(|e| e.to_string())?;
        let set = actor.set();
        let pose = set.pose_matrices_key(&key).map_err(|e| e.to_string())?;
        let world = crate::map_actor::actor_world(set.root_rotation, actor.yaw(), actor.at()).map_err(|e| e.to_string())?;
        let w = glam::Mat4::from_cols_array(&world);
        Ok(pose.world.iter().map(|m| w * glam::Mat4::from_cols_array(m)).collect())
    }
    /// The actor matrix (column form) of hero `slot` of stage `stage`: skeleton space to world.
    pub fn hero_actor_world(&mut self, stage: usize, slot: usize) -> Result<glam::Mat4, String> {
        let actor = self.actor(stage, slot)?;
        let world = crate::map_actor::actor_world(actor.set().root_rotation, actor.yaw(), actor.at()).map_err(|e| e.to_string())?;
        Ok(glam::Mat4::from_cols_array(&world))
    }
    /// The scene's queue (the VR session binds to the renderer's device and queue).
    pub fn queue(&self) -> &wgpu::Queue {
        &self.scene.dev.queue
    }
    /// The skeleton of hero `slot` of stage `stage` (for the rig census of the harness).
    pub fn hero_skeleton(&mut self, stage: usize, slot: usize) -> Result<d2r_animation::Skeleton, String> {
        Ok(self.actor(stage, slot)?.set().skeleton().clone())
    }
}
