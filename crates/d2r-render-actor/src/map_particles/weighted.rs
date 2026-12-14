//! Particle pass targets and the original weighted transparent resolve.
use crate::{need, Result};
use std::num::NonZeroU64;
use wgpu::util::DeviceExt;

/// Default output extent; hosts pass theirs.
pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticlePass {
    Weighted,
    Additive,
    /// Native `opaqueSource` (ice_source_preview.h: PS material word 1 == 4 on a standard-mesh
    /// record): no blending, written into the scene colour before the weighted pass. Depth write ALL as native05
    /// (`opaque_depth_write`, `D2R_ES_ORB=0` keeps it read-only); the native second (normal) target is not bound.
    Opaque,
}
fn sum() -> wgpu::BlendComponent {
    wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add }
}
/// VERBATIM product `targets`: additive mode1 and weighted RT0 ONE+ONE; weighted
/// mode3 RT1 RGB ZERO+SRC_COLOR, alpha ZERO+INV_SRC_ALPHA (weighted-blend01 proof
/// sha256 0c498f73...).
pub fn particle_color_targets(pass: ParticlePass) -> Vec<Option<wgpu::ColorTargetState>> {
    let accum = wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba16Float, blend: Some(wgpu::BlendState { color: sum(), alpha: sum() }), write_mask: wgpu::ColorWrites::ALL };
    if pass == ParticlePass::Additive {
        // The additive pass draws into the scene colour (same ONE+ONE state as the weighted RT0).
        return vec![Some(wgpu::ColorTargetState { format: crate::formats::hdr_format(), ..accum })];
    }
    if pass == ParticlePass::Opaque {
        // sorccold HOOK; formats HOOK (scene colour format)
        return vec![Some(wgpu::ColorTargetState { format: crate::formats::hdr_format(), blend: None, write_mask: wgpu::ColorWrites::ALL })];
    }
    let color = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::Src, operation: wgpu::BlendOperation::Add };
    let alpha = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
    vec![Some(accum), Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba16Float, blend: Some(wgpu::BlendState { color, alpha }), write_mask: wgpu::ColorWrites::ALL })]
}

/// VERBATIM product `WeightedResolve` (original vs/ps_transparent_resolve-0
/// resolve09 pair; accepted177 host inputs t10 HDR copy, t11 sum, t12 reveal,
/// t13 1x1 zero, s0 linear clamp, b3 256 B, 6x20 B quad, no blend).
pub struct WeightedResolve {
    pub pipeline: wgpu::RenderPipeline,
    pub groups: [wgpu::BindGroup; 2],
    pub base: wgpu::Texture,
    _zero: wgpu::Texture,
    _uniform: wgpu::Buffer,
    pub _sampler: wgpu::Sampler,
    pub quad: wgpu::Buffer,
    /// 923: output extent (the HDR target the resolve copies and writes).
    pub extent: [u32; 2],
    /// Group 1 with t10 = HDR pair target 0 / 1 instead of the copy.
    pub hdr_views: Option<([wgpu::BindGroup; 2], u64)>,
}

impl WeightedResolve {
    pub fn prepare(device: &wgpu::Device, queue: &wgpu::Queue, program: &crate::actor_resolve::OriginalResolveProgram, label: &str, sum: &wgpu::TextureView, reveal: &wgpu::TextureView) -> Result<Self> {
        Self::prepare_at(device, queue, program.wgsl(), label, sum, reveal, [WIDTH, HEIGHT])
    }
    /// 923: the resolve at an output extent.
    /// `(vs_text, ps_text)` in the resolve09 binding layout — the translated pair
    /// (`resolve_wgsl`) or the stored resolve09 text.
    pub fn prepare_at(device: &wgpu::Device, queue: &wgpu::Queue, shaders: (&str, &str), label: &str, sum: &wgpu::TextureView, reveal: &wgpu::TextureView, extent: [u32; 2]) -> Result<Self> {
        Self::prepare_with_pair(device, queue, shaders, label, sum, reveal, extent, true)
    }

    pub fn prepare_with_pair(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (vs_text, ps_text): (&str, &str),
        label: &str,
        sum: &wgpu::TextureView,
        reveal: &wgpu::TextureView,
        extent: [u32; 2],
        use_registered_pair: bool,
    ) -> Result<Self> {
        let vs = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("original vs_transparent_resolve-0"), source: wgpu::ShaderSource::Wgsl(vs_text.into()) });
        let ps = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("original ps_transparent_resolve-0"), source: wgpu::ShaderSource::Wgsl(ps_text.into()) });
        let g0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("original resolve VS b3 native256B"), entries: &[wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: NonZeroU64::new(256) }, count: None }] });
        let mut px = (42..=45).map(|binding| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None }).collect::<Vec<_>>();
        px.push(wgpu::BindGroupLayoutEntry { binding: 64, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None });
        let g1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("original resolve t10..t13 s0"), entries: &px });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("original resolve layout"), bind_group_layouts: &[Some(&g0), Some(&g1)], immediate_size: 0 });
        let attrs = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }, wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 12, shader_location: 3 }];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &vs, entry_point: Some("main"), compilation_options: Default::default(), buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 20, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })] },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, front_face: wgpu::FrontFace::Ccw, cull_mode: None, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &ps, entry_point: Some("main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: crate::formats::hdr_format(), blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        let base = crate::rt_pool::texture(device, &wgpu::TextureDescriptor { label: Some("original resolve t10 separate pre-resolve HDR copy"), size: wgpu::Extent3d { width: extent[0], height: extent[1], depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: crate::formats::hdr_format(), usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[] }, crate::rt_pool::Class::HdrCopy);
        let zero = device.create_texture(&wgpu::TextureDescriptor { label: Some("original resolve t13 actual 1x1 zero (not NULL)"), size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba16Float, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[] });
        queue.write_texture(zero.as_image_copy(), &[0u8; 8], wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(8), rows_per_image: Some(1) }, zero.size());
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("original resolve b3 accepted host 256B"), contents: &crate::actor_resolve::constants(), usage: wgpu::BufferUsages::UNIFORM });
        let quad = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("original resolve accepted quad 6x20B"), contents: &crate::actor_resolve::quad_bytes(), usage: wgpu::BufferUsages::VERTEX });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("original resolve s0 linear clamp"), address_mode_u: wgpu::AddressMode::ClampToEdge, address_mode_v: wgpu::AddressMode::ClampToEdge, address_mode_w: wgpu::AddressMode::ClampToEdge, mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, lod_min_clamp: 0., lod_max_clamp: f32::MAX, ..Default::default() });
        let base_view = base.create_view(&Default::default());
        let zero_view = zero.create_view(&Default::default());
        let a = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("original resolve VS group"), layout: &g0, entries: &[wgpu::BindGroupEntry { binding: 3, resource: uniform.as_entire_binding() }] });
        let b = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("original resolve PS group"),
            layout: &g1,
            entries: &[
                wgpu::BindGroupEntry { binding: 42, resource: wgpu::BindingResource::TextureView(&base_view) },
                wgpu::BindGroupEntry { binding: 43, resource: wgpu::BindingResource::TextureView(sum) },
                wgpu::BindGroupEntry { binding: 44, resource: wgpu::BindingResource::TextureView(reveal) },
                wgpu::BindGroupEntry { binding: 45, resource: wgpu::BindingResource::TextureView(&zero_view) },
                wgpu::BindGroupEntry { binding: 64, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        // The same group with t10 = each HDR pair target (no copy).
        let pair = if use_registered_pair { crate::hdr_pair::views_gen() } else { None };
        let hdr_views = pair.filter(|_| extent == [base.width(), base.height()]).map(|(pv, pair_generation)| {
            (pv.map(|v| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("original resolve t10 = HDR pair target (perf)"),
                    layout: &g1,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 42, resource: wgpu::BindingResource::TextureView(&v) },
                        wgpu::BindGroupEntry { binding: 43, resource: wgpu::BindingResource::TextureView(sum) },
                        wgpu::BindGroupEntry { binding: 44, resource: wgpu::BindingResource::TextureView(reveal) },
                        wgpu::BindGroupEntry { binding: 45, resource: wgpu::BindingResource::TextureView(&zero_view) },
                        wgpu::BindGroupEntry { binding: 64, resource: wgpu::BindingResource::Sampler(&sampler) },
                    ],
                })
            }), pair_generation)
        });
        Ok(Self { pipeline, groups: [a, b], base, _zero: zero, _uniform: uniform, _sampler: sampler, quad, extent, hdr_views })
    }
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, hdr: &wgpu::Texture, view: &wgpu::TextureView) -> Result<()> {
        // `hdr` is a pair target: read it, write the other in full, flip.
        if let (Some((pg, _)), Some(i)) = (self.hdr_views.as_ref().filter(|p| p.1 == crate::hdr_pair::generation()), crate::hdr_pair::index_of(hdr)) {
            if let Some((_, dst)) = crate::hdr_pair::get(i ^ 1) {
                let [w, h] = self.extent;
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("ORIGINAL weighted transparent resolve0 (perf HDR pair)"), color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &dst, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })], ..Default::default() });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.groups[0], &[]);
                pass.set_bind_group(1, &pg[i], &[]);
                pass.set_vertex_buffer(0, self.quad.slice(..));
                pass.set_viewport(0., 0., w as f32, h as f32, 0., 1.);
                pass.set_scissor_rect(0, 0, w, h);
                pass.draw(0..6, 0..1);
                drop(pass);
                crate::hdr_pair::flip();
                return Ok(());
            }
        }
        need(hdr.format() == crate::formats::hdr_format() && [hdr.width(), hdr.height()] == self.extent && hdr.mip_level_count() == 1 && hdr.sample_count() == 1 && hdr.usage().contains(wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT), "actual HDR target for original resolve copy/output")?;
        let [w, h] = self.extent;
        encoder.copy_texture_to_texture(hdr.as_image_copy(), self.base.as_image_copy(), wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("ORIGINAL weighted transparent resolve0"), color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })], ..Default::default() });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.groups[0], &[]);
        pass.set_bind_group(1, &self.groups[1], &[]);
        pass.set_vertex_buffer(0, self.quad.slice(..));
        pass.set_viewport(0., 0., w as f32, h as f32, 0., 1.);
        pass.set_scissor_rect(0, 0, w, h);
        pass.draw(0..6, 0..1);
        Ok(())
    }
    /// The same copy and resolve limited to `rect` = [x, y, w, h] (the
    /// weighted targets outside it hold their clear values, where the resolve writes the base unchanged).
    /// None: the full target ([`Self::encode`]).
    pub fn encode_rect(&self, encoder: &mut wgpu::CommandEncoder, hdr: &wgpu::Texture, view: &wgpu::TextureView, rect: Option<[u32; 4]>) -> Result<()> {
        let Some([x, y, rw, rh]) = rect.filter(|r| r[2] > 0 && r[3] > 0 && r[0] + r[2] <= self.extent[0] && r[1] + r[3] <= self.extent[1]) else {
            return self.encode(encoder, hdr, view);
        };
        need(hdr.format() == crate::formats::hdr_format() && [hdr.width(), hdr.height()] == self.extent && hdr.mip_level_count() == 1 && hdr.sample_count() == 1 && hdr.usage().contains(wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT), "actual HDR target for original resolve copy/output")?;
        let [w, h] = self.extent;
        let origin = wgpu::Origin3d { x, y, z: 0 };
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: hdr, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo { texture: &self.base, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
            wgpu::Extent3d { width: rw, height: rh, depth_or_array_layers: 1 },
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("ORIGINAL weighted transparent resolve0 (perf rect)"), color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })], ..Default::default() });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.groups[0], &[]);
        pass.set_bind_group(1, &self.groups[1], &[]);
        pass.set_vertex_buffer(0, self.quad.slice(..));
        pass.set_viewport(0., 0., w as f32, h as f32, 0., 1.);
        pass.set_scissor_rect(x, y, rw, rh);
        pass.draw(0..6, 0..1);
        Ok(())
    }
}
