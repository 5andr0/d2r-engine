//! In-place rebind of a front-end stage window's Standard draws through the spot shadow receiver
//! pipeline (child module of `map_standard`, `realm HOOK` there; it reads the window's private fields).
//!
//! SOURCE: the stage spots carry `lightMask 1` (`frontendact2.json`, the create preset's
//! `SpotLightDefinitionComponent`s) and the Standard receivers gate each light by `receiver mask & light mask`;
//! the stage window's models with bit 0 in their mask (the Act I mud path `terrain_act1_path01_01`, material
//! `terrain_act1_mud01`, lightMask 19) receive them in the original. Our casting spots (`shadowCaster`: the
//! character spot02 and the accent directional01_02) live only in the private grid of the spot shadow receiver
//! pipeline (`spot_lights`), so a window bound to the shared Standard pipeline never received them.
//!
//! Here the window keeps its root 0 / root 16 / current-bank buffers (its AlphaThreshold draws share them, parts
//! 2b) and rebuilds only its Standard bind groups, colour bundle and depth bundle against the receiver pipeline:
//! private grid (t36/t37/t40), PS CB6 = the receiver matrices, t71/t72 = the spot array, s3/s6 of the quality-0
//! table. The draws, meshes, materials and banks are the window's own.
//!
//! The receiver's spot texel offsets CB10[48].zw reach this window's frame banks through
//! `crate::spot_shadow::window_bank` (a realm HOOK in the scene's model-window bank writer, report 23).
//! PARTIAL (labelled): the AlphaThreshold draws, the height-map terrain, foliage and grass keep the shared grid.
use super::*;

impl StandardWindow {
    /// Rebinds the window's Standard draws through `pipeline` (a shadow receiver program) with `shadows`. Own-bank
    /// windows only. Returns the rebound draw count.
    pub fn rebind_receiver(&mut self, device: &wgpu::Device, pipeline: &StandardPipeline, shadows: StandardShadows<'_>) -> Result<usize> {
        need(pipeline.fragment_bindings.iter().any(|r| r.binding == 71), "receiver program with the shadow arrays")?;
        need(shadows.quality <= 4, "Standard shadow filter mode")?;
        let own = self.own.as_ref().ok_or_else(|| bad("the receiver rebind needs an own-bank Standard window"))?;
        let roots_buffer = &own.buffer;
        let (input, facts) = (self.input.clone(), self.facts.clone());
        let mut draws = Vec::with_capacity(self.draws.len());
        for (i, m) in facts.models.iter().enumerate() {
            let Some(d) = &input.draws[i] else { continue };
            let bank = &d.bank;
            let ring_root = |r: u32| wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: roots_buffer, offset: r as u64 * 1536, size: wgpu::BufferSize::new(1536) });
            let bank_root = |r: u32| wgpu::BindingResource::Buffer(bank.binding(r as u64 * 1536, wgpu::BufferSize::new(1536)));
            let mut e1 = vec![];
            for r in &pipeline.fragment_bindings {
                let resource = match (r.binding, &r.kind) {
                    (0 | 1 | 3 | 10, BindingKind::Uniform { .. }) => ring_root(14 + r.binding),
                    (2, BindingKind::Uniform { .. }) if STANDARD_UNIT_LIGHT => {
                        wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self._roots16, offset: (i * 1536) as u64, size: wgpu::BufferSize::new(1536) })
                    }
                    (6, BindingKind::Uniform { .. }) => shadows.spot_matrices.as_entire_binding(),
                    (2 | 4, BindingKind::Uniform { .. }) => bank_root(14 + r.binding),
                    (36, _) => pipeline.lights[0].as_entire_binding(),
                    (37, _) => pipeline.lights[1].as_entire_binding(),
                    (40, _) => pipeline.lights[2].as_entire_binding(),
                    (96, _) => wgpu::BindingResource::Sampler(&pipeline.samplers[0]),
                    (97, _) => wgpu::BindingResource::Sampler(&pipeline.samplers[1]),
                    (71 | 72, BindingKind::DepthArray) => wgpu::BindingResource::TextureView(if r.binding == 71 { shadows.directional } else { shadows.spots }),
                    (99, BindingKind::Sampler) => wgpu::BindingResource::Sampler(shadows.point_clamp),
                    (102, BindingKind::ComparisonSampler) => wgpu::BindingResource::Sampler(shadows.comparison),
                    (b, BindingKind::Texture { .. }) => {
                        let v = d.images.iter().find(|(s, _)| *s + 32 == b).ok_or_else(|| bad("bound image slot"))?.1;
                        wgpu::BindingResource::TextureView(&input.views[v])
                    }
                    _ => return Err(bad(format!("unbound receiver PS binding {r:?}"))),
                };
                e1.push(wgpu::BindGroupEntry { binding: r.binding, resource });
            }
            let group1 = Arc::new(device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("realm Standard receiver draw"), layout: &pipeline.layouts[1], entries: &e1 }));
            draws.push(DrawGpu { group1, group1_id: draws.len() as u32, vertices: d.vertices.clone(), indices: d.indices.clone(), count: m.index_count, group: m.group, root0_offset: (i * 1536) as u32, mirrored: m.mirrored, mesh: m.mesh, model: i, recipe: None });
        }
        let mut e0 = vec![];
        for r in &pipeline.vertex_bindings {
            let resource = match r.binding {
                0 => wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.roots0, offset: 0, size: wgpu::BufferSize::new(1536) }),
                3 => wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: roots_buffer, offset: 3 * 1536, size: wgpu::BufferSize::new(1536) }),
                127 => pipeline.draw_word.as_entire_binding(),
                _ => return Err(bad("unbound receiver VS binding")),
            };
            e0.push(wgpu::BindGroupEntry { binding: r.binding, resource });
        }
        let group0 = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("realm Standard receiver window"), layout: &pipeline.layouts[0], entries: &e0 });
        fn record<'a>(e: &mut wgpu::RenderBundleEncoder<'a>, draws: &'a [DrawGpu], group0: &'a wgpu::BindGroup, pick: [&'a wgpu::RenderPipeline; 2], bind_group1: bool) {
            e.set_pipeline(pick[0]);
            let mut mirrored = false;
            for d in draws {
                if d.mirrored != mirrored {
                    mirrored = d.mirrored;
                    e.set_pipeline(pick[mirrored as usize]);
                }
                let o = (d.group * BANK_BYTES) as u32;
                e.set_bind_group(0, group0, &[d.root0_offset, o]);
                if bind_group1 {
                    e.set_bind_group(1, d.group1.as_ref(), &[o; 4]);
                }
                e.set_vertex_buffer(0, d.vertices.slice(..));
                e.set_index_buffer(d.indices.slice(..), wgpu::IndexFormat::Uint32);
                e.draw_indexed(0..d.count, 0, 0..1);
            }
        }
        let mut e = standard_bundle_encoder(device, "realm Standard receiver draws (bundle)");
        record(&mut e, &draws, &group0, [colour(pipeline, false), colour(pipeline, true)], true);
        let bundle = e.finish(&wgpu::RenderBundleDescriptor { label: Some("realm Standard receiver draws (bundle)") });
        let depth_bundle = pipeline.prez.as_ref().map(|p| {
            let mut e = device.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                label: Some("realm Standard receiver depth prepass (bundle)"),
                color_formats: &[],
                depth_stencil: Some(wgpu::RenderBundleDepthStencil { format: crate::map_terrain::scene_depth_format(), depth_read_only: false, stencil_read_only: true }),
                sample_count: 1,
                multiview: None,
            });
            record(&mut e, &draws, &group0, [&p.depth[0], &p.depth[1]], !std_prez_group0_on());
            e.finish(&wgpu::RenderBundleDescriptor { label: Some("realm Standard receiver depth prepass (bundle)") })
        });
        let n = draws.len();
        self.draws = draws;
        self.group0 = group0;
        self.bundle = Some(bundle);
        self.depth_bundle = depth_bundle;
        self.pipeline = colour(pipeline, false).clone();
        self.pipeline_mirrored = colour(pipeline, true).clone();
        self.depth = pipeline.prez.as_ref().map(|p| p.depth.clone());
        self.shadow_quality = Some(shadows.quality);
        // The receiver draws own no group 1 recipes: this window keeps the stand-in fade.
        self.ghost_rows = None;
        self.ghost = None;
        Ok(n)
    }
}
