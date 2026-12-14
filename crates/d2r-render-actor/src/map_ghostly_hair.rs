//! Source StandardHair groups participating in the layered unit-fade passes.
use super::{HairGpu, HairMesh, HairShaders, Res, res_group, table_sampler};
use crate::{
    Error, Result, map_ghostly::{Material, Pass}, map_skin::{SurfacePass, surface_pipeline},
    precise_stage::{BindingKind, PreciseOwner},
};
use std::{collections::BTreeMap, path::Path, sync::Arc};

struct Draw {
    mesh: usize,
    index: usize,
    vertex: wgpu::BindGroup,
    resources: Vec<(u32, Res)>,
    fragment: Option<wgpu::BindGroup>,
}

struct Batch {
    kind: Pass,
    pipeline: wgpu::RenderPipeline,
    layout: Option<wgpu::BindGroupLayout>,
    draws: Vec<Draw>,
}

pub(super) struct HairPasses {
    batches: Vec<Batch>,
    opacity: wgpu::Buffer,
    camera: wgpu::Buffer,
    range: wgpu::Buffer,
    ao: Option<wgpu::TextureView>,
}

impl HairGpu {
    pub fn prepare_ghostly(&mut self, owner: &PreciseOwner, root: &Path, shaders: &HairShaders, meshes: &[HairMesh]) -> Result<()> {
        if self.ghost.is_none() {
            self.ghost = Some(HairPasses::bind(self, owner, root, shaders, meshes)?);
        }
        let mut material = self.root16.clone();
        material[19 * 16 + 8..19 * 16 + 12].copy_from_slice(&crate::map_ghostly::OPACITY.to_le_bytes());
        owner.queue().write_buffer(&self.ghost.as_ref().unwrap().opacity, 0, &material);
        Ok(())
    }

    pub fn bind_ghost_ao(&mut self, device: &wgpu::Device, ao: &wgpu::TextureView) -> Result<()> {
        let ghost = self.ghost.as_mut().ok_or_else(|| Error::Invalid("Ghostly hair has no source passes".into()))?;
        if ghost.ao.as_ref() == Some(ao) { return Ok(()); }
        for batch in ghost.batches.iter_mut().filter(|b| b.kind == Pass::Weighted) {
            let layout = batch.layout.as_ref().ok_or_else(|| Error::Invalid("Ghostly weighted hair has no fragment resources".into()))?;
            for draw in &mut batch.draws {
                draw.fragment = Some(res_group(device, layout, &draw.resources, Some(ao), "Ghostly weighted hair")?);
            }
        }
        ghost.ao = Some(ao.clone());
        Ok(())
    }

    #[cfg(feature = "map-atmosphere")]
    pub(crate) fn stage_ghost_depth(&self, queue: &wgpu::Queue, target: &crate::map_assao::LinearDepthTarget<'_>) {
        if let Some(ghost) = &self.ghost {
            queue.write_buffer(&ghost.camera, 37 * 16, target.camera_row);
            queue.write_buffer(&ghost.range, 53 * 16, bytemuck::bytes_of(&target.range_row));
        }
    }

    pub(crate) fn record_ghost(&self, pass: &mut wgpu::RenderPass<'_>, kind: Pass) {
        let Some(ghost) = &self.ghost else { return };
        for batch in ghost.batches.iter().filter(|batch| batch.kind == kind) {
            pass.set_pipeline(&batch.pipeline);
            for draw in &batch.draws {
                let mesh = &self.meshes[draw.mesh];
                let group = &mesh.draws[draw.index];
                if !group.active { continue; }
                match (&draw.fragment, &batch.layout) {
                    (Some(fragment), _) => pass.set_bind_group(1, fragment, &[]),
                    (None, Some(_)) => continue,
                    (None, None) => {}
                }
                pass.set_vertex_buffer(0, mesh.vb.slice(..));
                pass.set_index_buffer(mesh.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_bind_group(0, &draw.vertex, &[]);
                pass.draw_indexed(group.first..group.first + group.count, 0, 0..1);
            }
        }
    }
}

impl HairPasses {
    fn bind(hair: &HairGpu, owner: &PreciseOwner, root: &Path, shaders: &HairShaders, meshes: &[HairMesh]) -> Result<Self> {
        let device = owner.device();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let uniform = |label| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: 1536,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::UNIFORM, mapped_at_creation: false });
        let opacity = uniform("Ghostly hair visibility and palette");
        let camera = uniform("Ghostly hair linear-depth projection");
        let range = uniform("Ghostly hair linear-depth range");
        let inputs = ghost_inputs(root, shaders)?;
        let source = inputs.get("data/hd/shaders/ps_hair_p.bin").map_err(Error::Invalid)?;
        let shader = d2r_assets::shader_container::ShaderResource::parse(&source)?;
        let samplers = crate::map_environment::original_sampler_table(root)?;
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for (mesh, entry) in meshes.iter().enumerate() {
            for (index, group) in entry.groups.iter().enumerate() {
                for row in ghost_rows(&shader, group.material.ghost_colour_variant)? {
                    groups.entry(row).or_default().push((mesh,index));
                }
            }
        }

        let mut batches = Vec::new();
        for ((kind, family, key), members) in groups {
            let program = crate::map_zombie_surface::actor_pair(&inputs, &device.limits(), kind != Pass::Weighted, family, key)?;
            let (vs, fs, layout, pipeline, _) = surface_pipeline(owner, &program, SurfacePass::Ghost(kind, Material::HAIR))?;
            let mut draws = Vec::new();
            for (mesh,index) in members {
                let data = &hair.meshes[mesh];
                let vertex_entries = vs.bindings().iter().map(|binding| {
                    let buffer = match binding.binding {
                        0 => &hair.roots[0], 2 => &data.palette, 3 => &hair.roots[1], 127 => &hair._static[1],
                        slot => return Err(Error::Invalid(format!("Ghostly hair VS binding {slot}"))),
                    };
                    Ok(wgpu::BindGroupEntry { binding: binding.binding, resource: buffer.as_entire_binding() })
                }).collect::<Result<Vec<_>>>()?;
                let vertex = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(kind.label()), layout: &layout.bind_group_layouts[0], entries: &vertex_entries });
                let ordinary = data.draws[index].ps_weighted.as_ref().ok_or_else(|| Error::Invalid("Ghostly StandardHair lacks the original material bindings".into()))?;
                let mut resources = Vec::new();
                for binding in fs.bindings() {
                    let b = binding.binding;
                    let resource = match (b,binding.kind) {
                        (2,_) => Res::Buffer(opacity.clone()),
                        (3,_) if kind == Pass::Dither => Res::Buffer(camera.clone()),
                        (10,_) if kind == Pass::Dither => Res::Buffer(range.clone()),
                        (_,BindingKind::Sampler {comparison}) => {
                            let sampler = samplers.get((b-96) as usize).ok_or_else(|| Error::Invalid(format!("Ghostly hair sampler {b}")))?;
                            Res::Sampler(table_sampler(device, sampler, comparison)?.0)
                        }
                        _ => ordinary.iter().find(|(slot,_)| *slot == b).map(|(_,r)| r.clone())
                            .ok_or_else(|| Error::Invalid(format!("Ghostly hair PS {family}/{key} binding {b}")))?,
                    };
                    resources.push((b,resource));
                }
                let fragment = match layout.bind_group_layouts.get(1) {
                    Some(group) if kind != Pass::Weighted => Some(res_group(device, group, &resources, None, kind.label())?),
                    _ => None,
                };
                draws.push(Draw {mesh,index,vertex,resources,fragment});
            }
            batches.push(Batch {kind,pipeline,layout:layout.bind_group_layouts.get(1).cloned(),draws});
        }
        if let Some(error) = crate::map_terrain::pollster_block(scope.pop()) {
            return Err(Error::Invalid(format!("Ghostly hair pipeline validation: {error}")));
        }
        println!("906 Bestiary Ghostly original hair: {} meshes, {} pass batches", meshes.len(), batches.len());
        Ok(Self { batches,opacity,camera,range,ao:None })
    }
}

/// The shader inputs of the Ghostly hair rows: the actor's containers plus installed ones.
fn ghost_inputs(root: &Path, shaders: &HairShaders) -> Result<HairShaders> {
    let mut inputs = shaders.clone();
    for name in ["vs_models_v", "vs_models_shadows_v", "ps_hair_p", "ps_hair_shadows_p", "ps_ghost_depth_dither_p"] {
        let file = format!("data/hd/shaders/{name}.bin");
        if inputs.get(&file).is_err() {
            let bytes = d2r_assets::gamefiles::read_under(&root.join(".local/extracted"), &file)?;
            inputs.files.push((file, Arc::from(bytes), "installed game"));
        }
    }
    Ok(inputs)
}

/// The three source passes of one hair group colour variant: (pass, program family, key).
fn ghost_rows(shader: &d2r_assets::shader_container::ShaderResource<'_>, variant: u8) -> Result<[(Pass, &'static str, u32); 3]> {
    let variant = variant.to_string();
    let key = shader.key(&[("COLOR_VARIANT",variant.as_str()),("ALPHA_THRESHOLD","2"),("ALPHA_BLEND","1")])?;
    Ok([(Pass::Depth,"ps_hair_shadows_p",0), (Pass::Weighted,"ps_hair_p",key), (Pass::Dither,"ps_ghost_depth_dither_p",0)])
}

/// The Ghostly colour variant of every hair group (a worker plan input).
pub(crate) fn ghost_hair_variants(meshes: &[HairMesh]) -> Vec<u8> {
    let mut variants: Vec<u8> = meshes.iter().flat_map(|mesh| &mesh.groups).map(|group| group.material.ghost_colour_variant).collect();
    variants.sort_unstable();
    variants.dedup();
    variants
}

/// Translates and compiles every Ghostly hair program and pipeline into the
/// shared caches (worker thread), so the frame-thread [`HairPasses::bind`] only binds.
pub(crate) fn prewarm_ghost_hair(owner: &PreciseOwner, root: &Path, shaders: &HairShaders, variants: &[u8]) -> Result<()> {
    let inputs = ghost_inputs(root, shaders)?;
    let source = inputs.get("data/hd/shaders/ps_hair_p.bin").map_err(Error::Invalid)?;
    let shader = d2r_assets::shader_container::ShaderResource::parse(&source)?;
    let mut rows = std::collections::BTreeSet::new();
    for variant in variants { rows.extend(ghost_rows(&shader, *variant)?); }
    let limits = owner.device().limits();
    for (kind, family, key) in rows {
        let program = crate::map_zombie_surface::actor_pair(&inputs, &limits, kind != Pass::Weighted, family, key)?;
        surface_pipeline(owner, &program, SurfacePass::Ghost(kind, Material::HAIR))?;
    }
    Ok(())
}
