//! Candidate coordinates for one completed connected Harrogath frame.
use super::super::walk_target::screen_ray;
use crate::map_viewer::HeightField;
use d2r_map::generation::ground::UNIT_GROUND_SHEAR;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Generation {
    pub lease: (u64, u64),
    pub era: u64,
    pub frame: u64,
}

pub(super) struct PlatformFrame {
    generation: Generation,
    extent: [u32; 2],
    vp: [f32; 16],
    unit: Arc<HeightField>,
    world: Arc<HeightField>,
    terrain: Vec<Arc<HeightField>>,
    // The piece-level fields have no per-triangle draw or owner identity.
    uncertain: Vec<Arc<HeightField>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Point {
    pub logical: [f32; 2],
    pub world: [f32; 3],
}

impl PlatformFrame {
    // All floor handles come from the same world and completed draw.
    pub(super) fn record(
        generation: Generation,
        resident: bool,
        extent: [u32; 2],
        vp: [f32; 16],
        unit: Arc<HeightField>,
        world: Arc<HeightField>,
        terrain: Vec<Arc<HeightField>>,
        uncertain: Vec<Arc<HeightField>>,
    ) -> Option<Self> {
        (resident
            && generation.frame != 0
            && generation.era != 0
            && !extent.contains(&0)
            && vp.iter().all(|n| n.is_finite()))
        .then_some(Self {
            generation,
            extent,
            vp,
            unit,
            world,
            terrain,
            uncertain,
        })
    }

    pub(super) fn point(&self, current: Generation, logical: [f32; 2]) -> Option<Point> {
        if self.generation != current || !logical.iter().all(|n| n.is_finite()) {
            return None;
        }
        let [x, z] = logical;
        let highest = |fields: &[Arc<HeightField>]| {
            fields
                .iter()
                .filter_map(|field| field.sample(x, z))
                .reduce(f32::max)
        };
        let terrain = highest(&self.terrain);
        let uncertain = highest(&self.uncertain);
        let world = match self.unit.sample(x, z) {
            Some(y) => {
                let shift = UNIT_GROUND_SHEAR as f32 * y;
                let foot = [x + shift, y, z + shift];
                if !foot.iter().all(|n| n.is_finite())
                    || self.world.sample(foot[0], foot[2]) != Some(y)
                    || terrain.is_some_and(|h| h > y || (h == y && shift != 0.))
                    || uncertain.is_some_and(|h| h >= y)
                    || self
                        .terrain
                        .iter()
                        .map(|f| (f, false))
                        .chain(self.uncertain.iter().map(|f| (f, true)))
                        .any(|(field, unqualified)| {
                            // Trace the part of the original diagonal above the proposed foot.
                            // A competing surface can cross it between the two X/Z samples.
                            let top = field.y_range[1];
                            if top < y {
                                return false;
                            }
                            let shear = UNIT_GROUND_SHEAR as f32;
                            let start = [x + shear * top, top, z + shear * top];
                            field
                                .ray_floor_t(start, [-shear, -1., -shear])
                                .is_some_and(|t| {
                                    t < top - y || (t == top - y && (unqualified || shift != 0.))
                                })
                        })
                {
                    return None;
                }
                foot
            }
            None => {
                let y = terrain?;
                if self
                    .world
                    .sample(x, z)
                    .into_iter()
                    .chain(uncertain)
                    .any(|h| h >= y)
                {
                    return None;
                }
                [x, y, z]
            }
        };
        Some(Point { logical, world })
    }

    pub(super) fn agrees(
        &self,
        current: Generation,
        confirmed: [f32; 2],
        focus: [f32; 2],
        camera: [f32; 3],
        body: [f32; 3],
    ) -> bool {
        confirmed == focus
            && self
                .point(current, confirmed)
                .is_some_and(|point| point.world == camera && point.world == body)
    }

    pub(super) fn pick(
        &self,
        current: Generation,
        pixel: [f32; 2],
        extent: [u32; 2],
    ) -> Option<[f32; 2]> {
        if current != self.generation || extent != self.extent {
            return None;
        }
        let (near, ray) = screen_ray(pixel, extent, &self.vp)?;
        self.pick_ray(near, ray)
    }

    fn pick_ray(&self, near: [f32; 3], ray: [f32; 3]) -> Option<[f32; 2]> {
        if ray[1] >= 0. || !near.into_iter().chain(ray).all(f32::is_finite) {
            return None;
        }
        let nearest = |fields: &[Arc<HeightField>]| {
            fields
                .iter()
                .filter_map(|field| field.ray_floor_t(near, ray))
                .reduce(f32::min)
        };
        let support_hit = self.world.ray_floor_hit(near, ray);
        let support = support_hit.map(|(t, _)| t);
        let ordinary = nearest(&self.terrain);
        let t = support.into_iter().chain(ordinary).reduce(f32::min)?;
        if !t.is_finite() || nearest(&self.uncertain).is_some_and(|u| u <= t) {
            return None;
        }
        let [x, y, z] = std::array::from_fn(|i| near[i] + t * ray[i]);
        if ![x, y, z].iter().all(|n| n.is_finite()) {
            return None;
        }
        if support != Some(t) {
            let point = self.point(self.generation, [x, z])?;
            return ([point.world[0], point.world[2]] == [x, z]).then_some([x, z]);
        }
        let shift = UNIT_GROUND_SHEAR as f32 * y;
        let logical = [x - shift, z - shift];
        if !logical.iter().all(|n| n.is_finite()) || (ordinary == Some(t) && logical != [x, z]) {
            return None;
        }
        // The inverse must also land on a forward-qualified point of this platform.
        // A ray into a lower tier can otherwise select a logical point on an upper tier.
        self.unit.sample(logical[0], logical[1])?;
        self.point(self.generation, logical)?;
        let shear = UNIT_GROUND_SHEAR as f32;
        let top = self.world.y_range[1];
        let start = [logical[0] + shear * top, top, logical[1] + shear * top];
        let (_, unit_face) = self.world.ray_floor_hit(start, [-shear, -1., -shear])?;
        let (_, visible_face) = support_hit?;
        if unit_face != visible_face {
            let a = self.world.triangle(unit_face);
            let b = self.world.triangle(visible_face);
            if !a.iter().chain(b).all(|p| p[1] == a[0][1]) {
                return None;
            }
        }
        Some(logical)
    }
}
