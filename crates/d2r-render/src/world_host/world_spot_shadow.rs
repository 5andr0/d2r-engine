//! The spot shadow pass of the in-world `shadowCaster` spots (map preset light sets, for example
//! the Lut Gholein tavern accent spots `act2_town_tavern_accent_spot01_06..08`).
//!
//! Sources: the same original writer as the front-end pass (`frontend::spot_shadow`, which this module
//! follows): t40 = a D16 512x512 array of 4 layers sampled through s6 (comparison, border 0), one layer per shadow
//! slot, cleared to the reverse-depth far value; casters = the original rigid spot caster program
//! (`vs_models_shadows_v` key 2, VS b2 = two identity 3x4 rows) over the windows' Standard models, gated by the
//! caster cache mask `lightMask | 4`; view = `WorldSpotLight::shadow_clip`; receivers read PS CB6 slot k =
//! inverse(grid view) * clip_k * texture bias and the record's +20 index = slot k. The original selects
//! the proxy list for every shadow pass, so shadow proxies also replace visible meshes
//! when casting spot shadows.
//!
//! In the world the receivers are the in-world Standard windows: they already bind the installed shadow receiver
//! pair through `prop_receiver` (t72 and CB6 were placeholders there). This pass gives that receiver real t72
//! layers and CB6 rows, and the casting spots enter the shared light grid with their slot
//! (`MapLightSources::world_casters`).
//!
//! PARTIAL (labelled):
//! - consumers of the shared grid other than the Standard prop receivers (terrain, AlphaThreshold draws, foliage,
//!   grass, particles, units) do not bind this pass's CB6 / t72: they read the casting spots with their own CB6 / t40
//!   binding (a zero CB6 row reads visibility 1, i.e. the spot light without its shadow);
//! - in frames whose model decal grid carries decals, the decal receivers' private grid has no spot records (as for
//!   the non-casting world spots before);
//! - the heroes, the alpha-tested models and the foliage do not cast into the spot maps (as on the front end).
//!
//! HOST POLICY (labelled): the source renders one spot map per frame and publishes a slot from the next frame; here
//! every map renders every frame and is published at once. Which casting spots take the 3 caster views when more are
//! near is UNRESOLVED in the source: the pass takes the ones nearest the camera's view ray (the metric of the world's
//! non-casting spots, `spot_lights::insert_world`), renumbered 0..3 each frame. Caster windows are bound for
//! the windows whose caster bounds meet a selected spot's range sphere.
//!
//! Gate: `D2R_WORLD_SPOT_SHADOW=0` keeps the casting spots WITHHELD in the world (as before).
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::map_bind_input::CasterBindInput;
use crate::map_shadows as sh;
use crate::map_standard::StandardWindow;
use crate::prop_receiver::PropReceiver;
use crate::spot_lights::{CASTER_SLOTS, SPOT_SLOTS, WorldSpotLight};
use super::frontend::spot_shadow::caster_receipt;

/// Two identity 3x4 row sets in VS b2 for the source's rigid spot draws (the Act II capture; as the front end).
const RIGID_SPOT_ROWS: [f32; 24] = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];

pub struct WorldSpotShadows {
    receiver: Arc<PropReceiver>,
    casters: sh::CasterPipeline,
    rigid: wgpu::Buffer,
    /// Caster windows by (window key, caster cache mask): the bind input they were bound from (address) and the window.
    windows: BTreeMap<(String, u32), (usize, sh::CasterWindow)>,
    /// Union of each window's caster bounds, by window key and bind input address.
    extents: BTreeMap<String, (usize, [[f32; 3]; 2])>,
    /// Slots drawn last frame (cleared when unused).
    used: Vec<u32>,
    frame: u64,
    /// Per slot of the last frame: (label, [caster sections drawn, culled], caster windows).
    drawn: Vec<(String, [usize; 2], usize)>,
    notes: Vec<String>,
}

/// The world spot shadow pass, when the gate is on and the scene has a prop receiver with spot maps. Admits the
/// casting spots (`spot_lights::enable_shadows`); call before the scene syncs its spot sources.
pub fn open(dev: &super::scene::Device, root: &std::path::Path, gate: Arc<sh::CasterGate>, receiver: Option<&Arc<PropReceiver>>) -> Option<WorldSpotShadows> {
    if !crate::prop_receiver::world_spot_shadow_on() {
        println!("1211 world spot shadow pass OFF (D2R_WORLD_SPOT_SHADOW=0): the shadowCaster spots stay WITHHELD in the world");
        return None;
    }
    let Some(receiver) = receiver.filter(|r| r.spot_maps().is_some()) else {
        println!("1211 world spot shadow pass not opened (no prop receiver with spot maps): the shadowCaster spots stay WITHHELD in the world");
        return None;
    };
    match WorldSpotShadows::new(dev, root, gate, receiver.clone()) {
        Ok(p) => {
            if crate::spot_lights::enable_shadows() {
                println!("1211 world spot shadow pass ready: D16 {0}x{0}x{SPOT_SLOTS} (t72 of the prop receivers, CB6 rows), original rigid spot casters, {CASTER_SLOTS} caster views (D2R_WORLD_SPOT_SHADOW=0 = WITHHELD)", sh::SPOT_RESOLUTION);
                Some(p)
            } else {
                println!("1211 world spot shadow pass not opened (the spot path is off): the shadowCaster spots stay WITHHELD in the world");
                None
            }
        }
        Err(e) => {
            println!("1211 world spot shadow pass WITHHELD ({e}): the shadowCaster spots stay WITHHELD in the world");
            None
        }
    }
}

impl WorldSpotShadows {
    fn new(dev: &super::scene::Device, root: &std::path::Path, gate: Arc<sh::CasterGate>, receiver: Arc<PropReceiver>) -> Result<Self, String> {
        let err = |e: crate::Error| e.to_string();
        let backend = match dev.owner.backend() {
            wgpu::Backend::Dx12 => "dx12",
            wgpu::Backend::Vulkan => "vulkan",
            b => return Err(format!("no original spot caster program for {b:?}")),
        };
        let programs = sh::CasterPrograms::prepare_spot(root, backend).map_err(err)?;
        let casters = sh::CasterPipeline::new(&dev.owner, &programs, sh::depth_policy()).map_err(err)?.with_views(&dev.device, gate);
        use wgpu::util::DeviceExt as _;
        let rigid = dev.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("1211 world rigid spot deformation VS CB2"),
            contents: bytemuck::cast_slice(&RIGID_SPOT_ROWS),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        Ok(Self { receiver, casters, rigid, windows: BTreeMap::new(), extents: BTreeMap::new(), used: vec![], frame: 0, drawn: vec![], notes: vec![] })
    }

    fn note(&mut self, line: String) {
        if !self.notes.contains(&line) {
            println!("1211 world spot shadow {line}");
            self.notes.push(line);
        }
    }

    /// Selects this frame's casting spots, renders their maps, publishes the receiver rows and sets
    /// `lights.world_casters` (call before the scene packs its light grid for `view`).
    pub fn frame(&mut self, dev: &super::scene::Device, lights: &mut crate::map_lights::MapLightSources,
        models: &BTreeMap<String, StandardWindow>, bounds: &BTreeMap<String, Arc<Vec<[[f32; 3]; 2]>>>, view: &[f32; 16]) -> Result<(), String> {
        let err = |e: crate::Error| e.to_string();
        let (device, queue) = (&dev.device, &dev.queue);
        self.frame += 1;
        let selected = select(lights.spots.values().flatten(), view);
        // Caster windows: drop the ones of windows that left or were rebound.
        let live = |k: &str| models.get(k).map(|m| Arc::as_ptr(m.bind_input()) as usize);
        self.windows.retain(|(k, _), (id, _)| live(k) == Some(*id));
        self.extents.retain(|k, (id, _)| live(k) == Some(*id));
        for (k, b) in bounds {
            let Some(id) = live(k) else { continue };
            if self.extents.get(k).is_some_and(|(i, _)| *i == id) || b.is_empty() {
                continue;
            }
            let mut e = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
            for bb in b.iter() {
                for a in 0..3 {
                    e[0][a] = e[0][a].min(bb[0][a]);
                    e[1][a] = e[1][a].max(bb[1][a]);
                }
            }
            self.extents.insert(k.clone(), (id, e));
        }
        let mut wanted: Vec<(String, u32)> = vec![];
        for s in &selected {
            let mask = s.light_mask | 4;
            for (k, (_, e)) in &self.extents {
                if sphere_meets_box(s.position, s.distance, e) && !wanted.iter().any(|w| w.0 == *k && w.1 == mask) {
                    wanted.push((k.clone(), mask));
                }
            }
        }
        for (k, mask) in &wanted {
            if self.windows.contains_key(&(k.clone(), *mask)) {
                continue;
            }
            let (Some(m), Some(b)) = (models.get(k), bounds.get(k)) else { continue };
            let input = Arc::new(CasterBindInput::from_standard(m.bind_input()));
            match sh::CasterWindow::bind_masked(device, queue, &self.casters, input, m.facts(), b, *mask, Some(&self.rigid)) {
                Ok(w) => {
                    println!("1211 world spot shadow casters of {k} (mask {mask}): {}", caster_receipt(&w, m.facts().models.len()));
                    self.windows.insert((k.clone(), *mask), (Arc::as_ptr(m.bind_input()) as usize, w));
                }
                Err(e) => self.note(format!("casters of {k} (mask {mask}) REFUSED ({e})")),
            }
        }
        let (maps, cb6) = self.receiver.spot_maps().ok_or("the prop receiver has no spot maps")?;
        let clear = sh::depth_policy().clear;
        let mut matrices = [[0f32; 16]; SPOT_SLOTS];
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("1211 world spot shadow casters") });
        // Retire the layers a previous frame used and this one does not.
        for slot in std::mem::take(&mut self.used) {
            if slot as usize >= selected.len() {
                drop(depth_pass(&mut encoder, &maps.layers[slot as usize], clear));
            }
        }
        self.drawn.clear();
        for (k, s) in selected.iter().enumerate() {
            let slot = k as u32;
            let clip = s.shadow_clip().map_err(err)?;
            self.casters.write_view(queue, slot, &clip);
            let mut n = [0usize; 2];
            let mut windows = 0;
            {
                let mut pass = depth_pass(&mut encoder, &maps.layers[k], clear);
                for ((wk, mask), (_, w)) in &self.windows {
                    if *mask == s.light_mask | 4 && wanted.iter().any(|x| x.0 == *wk && x.1 == *mask) {
                        let (a, b) = w.record(&mut pass, slot, &clip);
                        n = [n[0] + a, n[1] + b];
                        windows += 1;
                    }
                }
            }
            matrices[k] = crate::world_host::frontend::spot_shadow::receiver_matrix(view, &clip)?;
            self.used.push(slot);
            self.drawn.push((s.label.clone(), n, windows));
        }
        queue.write_buffer(cb6, 0, bytemuck::cast_slice(&matrices));
        queue.submit([encoder.finish()]);
        lights.world_casters = selected;
        Ok(())
    }

    /// Diagnostics: per slot (label, [caster sections drawn, culled], caster windows).
    pub fn state(&self) -> String {
        format!("world spot shadow slots {:?}, caster windows bound {}", self.drawn, self.windows.len())
    }
}

/// The casting spots (a slot from the piece sync) nearest the camera's view ray that reach within 120 HD of it, at
/// most [`CASTER_SLOTS`], renumbered 0.. in that order (HOST POLICY, module notes).
pub fn select<'a>(spots: impl IntoIterator<Item = &'a WorldSpotLight>, view: &[f32; 16]) -> Vec<WorldSpotLight> {
    let mut near: Vec<(f32, &WorldSpotLight)> = vec![];
    for s in spots.into_iter().filter(|s| s.slot.is_some()) {
        let v = s.position;
        let px = v[0] * view[0] + v[1] * view[4] + v[2] * view[8] + view[12];
        let py = v[0] * view[1] + v[1] * view[5] + v[2] * view[9] + view[13];
        if !(px.is_finite() && py.is_finite()) {
            continue;
        }
        let d2 = px * px + py * py;
        let reach = s.distance.max(0.0) + 120.0;
        if d2 <= reach * reach {
            near.push((d2, s));
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.label.cmp(&b.1.label)));
    near.into_iter().take(CASTER_SLOTS).enumerate().map(|(k, (_, s))| WorldSpotLight { slot: Some(k as u32), ..s.clone() }).collect()
}

fn sphere_meets_box(c: [f32; 3], r: f32, b: &[[f32; 3]; 2]) -> bool {
    let d2: f32 = (0..3).map(|a| {
        let d = (b[0][a] - c[a]).max(0.0).max(c[a] - b[1][a]);
        d * d
    }).sum();
    d2 <= r.max(0.0) * r.max(0.0)
}

fn depth_pass<'a>(encoder: &'a mut wgpu::CommandEncoder, view: &wgpu::TextureView, clear: f32) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("1211 world spot shadow caster depth"),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(label: &str, at: [f32; 3], slot: Option<u32>) -> WorldSpotLight {
        WorldSpotLight {
            label: label.into(), position: at, direction: [0., 0., -1.], power: 1., color: [1.; 3], distance: 10., attenuation: 1.,
            cos_half: 0.9, sin_half: 0.43, diffuse: 1., specular: 1., world: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [at[0], at[1], at[2], 1.]],
            light_mask: 1, slot,
        }
    }

    #[test]
    fn world_casters_take_the_nearest_three_and_renumber() {
        let ident: [f32; 16] = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
        let all = [
            spot("far", [100., 0., 0.], Some(0)),
            spot("plain", [0., 0., 0.], None),
            spot("a", [3., 0., 0.], Some(1)),
            spot("b", [1., 0., 0.], Some(0)),
            spot("c", [2., 0., 0.], Some(2)),
            spot("d", [4., 0., 0.], Some(0)),
            spot("out", [500., 0., 0.], Some(0)),
        ];
        let s = select(all.iter(), &ident);
        let got: Vec<(&str, Option<u32>)> = s.iter().map(|s| (s.label.as_str(), s.slot)).collect();
        assert_eq!(got, [("b", Some(0)), ("c", Some(1)), ("a", Some(2))]);
        assert!(sphere_meets_box([0., 0., 0.], 1.0, &[[0.5, -1., -1.], [2., 1., 1.]]));
        assert!(!sphere_meets_box([0., 0., 0.], 1.0, &[[1.5, -1., -1.], [2., 1., 1.]]));
    }
}
