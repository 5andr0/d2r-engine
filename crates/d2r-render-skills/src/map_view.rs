//! perf item 3a: the monster stage only for units the frame can show.
//!
//! AUTHORED host culling, no source value: a unit whose conservative box lies entirely outside one
//! clip plane of the frame's `view * projection` is not staged this frame (no skin, pose, bank, fur,
//! palette or velocity work, nothing drawn). It keeps its bound GPU state and is staged again on the
//! first frame its box touches the view. The box is centred on the unit's feet with half extent
//! `VIEW_MARGIN` x the bind-pose radius of the kind (max |position| over every drawn mesh vertex)
//! x the largest root scale axis, on all three axes: clips and attachments that reach past the bind
//! pose stay inside it (HYPOTHESIS for every clip; checked by the pixel A/B on vs off).
//! Monsters draw in the Standard, fur, cold and velocity passes only (no shadow caster in this port),
//! so a unit outside the view frustum adds no visible pixel. `D2R_VIEW_STAGE=0` turns it off.

use crate::map_viewer::{M4, mul, transform};

/// Half extent of the unit box in bind-pose radii (AUTHORED host margin).
pub const VIEW_MARGIN: f32 = 2.0;

/// On unless `D2R_VIEW_STAGE=0`.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("D2R_VIEW_STAGE").as_deref() != Ok("0");
        println!("906 VIEWSTAGE {}: monsters outside the view frustum are not staged (perf item 3a; D2R_VIEW_STAGE=0 off)", if on { "on" } else { "OFF" });
        on
    })
}

/// The frame's clip transform (row vectors, D3D clip z >= 0, as `window_in_frustum`).
#[derive(Clone, Copy, Debug)]
pub struct View {
    vp: M4,
}

impl View {
    pub fn new(view: &M4, projection: &M4) -> Self {
        Self { vp: mul(view, projection) }
    }

    /// False only when the box [at - h, at + h] lies entirely outside one clip plane.
    pub fn sees(&self, at: [f32; 3], h: f32) -> bool {
        if !(h.is_finite() && h > 0.) {
            return true;
        }
        let mut c = [[0f32; 4]; 8];
        for (i, q) in c.iter_mut().enumerate() {
            let p = [at[0] + if i & 1 == 0 { -h } else { h }, at[1] + if i & 2 == 0 { -h } else { h }, at[2] + if i & 4 == 0 { -h } else { h }, 1.];
            *q = transform(p, &self.vp);
        }
        let planes: [&dyn Fn(&[f32; 4]) -> bool; 5] = [&|q| q[0] < -q[3], &|q| q[0] > q[3], &|q| q[1] < -q[3], &|q| q[1] > q[3], &|q| q[2] < 0.];
        !planes.iter().any(|out| c.iter().all(|q| out(q)))
    }
}

/// Half extent of a kind's unit box: margin x bind-pose radius x largest root scale axis.
pub fn half_extent(bind_radius: f32, scale: [f32; 3]) -> f32 {
    VIEW_MARGIN * bind_radius * scale.iter().fold(1f32, |a, s| a.max(*s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ortho() -> (M4, M4) {
        // Identity view; orthographic projection of x, y in [-10, 10] and z in [0, 100] (row vectors).
        let i: M4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
        let p: M4 = [0.1, 0., 0., 0., 0., 0.1, 0., 0., 0., 0., 0.01, 0., 0., 0., 0., 1.];
        (i, p)
    }

    #[test]
    fn unit_box_inside_touching_and_outside() {
        let (v, p) = ortho();
        let view = View::new(&v, &p);
        assert!(view.sees([0., 0., 50.], 1.), "centre");
        assert!(view.sees([10.5, 0., 50.], 1.), "box overlaps the right plane");
        assert!(!view.sees([11.5, 0., 50.], 1.), "box right of the view");
        assert!(!view.sees([0., -12., 50.], 1.), "box below the view");
        assert!(!view.sees([0., 0., -2.], 1.), "box behind the near plane");
        assert!(view.sees([0., 0., 50.], f32::NAN), "no extent: staged");
    }

    #[test]
    fn half_extent_uses_the_largest_scale_axis() {
        assert_eq!(half_extent(3., [1., 1.5, 0.5]), 9.);
        assert_eq!(half_extent(3., [0.5, 0.5, 0.5]), 6.);
    }
}
