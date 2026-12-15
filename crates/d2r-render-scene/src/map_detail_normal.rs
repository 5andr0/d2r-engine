//! Original opaque DetailNormalMaterial props in character-select and gameplay world scenes.
use crate::actor_mips::ActorTexturePayload;
use crate::map_actor::{ActorGpu, ActorGroup, ActorMesh, ActorPose, actor_source_bank, upload_textures};
use crate::map_standard::{StandardPipeline, StandardProgram, mirror_selector, reflect_stage, standard_directional_set_guards};
use crate::map_terrain::BankRing;
use crate::{Error, Result, need};
use d2r_assets::{gamefiles, gr2::{Node, Reader}, model, texture};
use d2r_map::generation::{model_import::ModelRoots, window_packets::water_materials::{ForwardPlace, RAW20}};
use d2r_shader_iridia as shader;
use std::{collections::{BTreeMap, BTreeSet}, path::Path, sync::Arc};

pub const TECHNIQUE: &str = "DetailNormalMaterial";
const VS: &str = "data/hd/shaders/vs_models_v.bin";
const PS: &str = "data/hd/shaders/ps_detail_normal_p.bin";
const MAPS: [&str; 4] = ["AlbedoTexture", "NormalTexture", "ORMTexture", "DetailNormalTexture"];
const LIVE_IMAGES: [u32; 7] = [10, 11, 12, 13, 34, 35, 37];

fn bad(e: impl ToString) -> Error { Error::Invalid(format!("Cinematic {TECHNIQUE}: {}", e.to_string())) }

fn programs(vs_bytes: &[u8], ps_bytes: &[u8], limits: &wgpu::Limits) -> Result<StandardProgram> {
    use crate::alpha_threshold::{contract, source};
    use shader::{Stage, caller_projection::map_variant_body as projection, resource_contract::ResourceContractKind, stage_link::*};
    let vs = source(VS, vs_bytes, 0, Stage::Vertex).map_err(bad)?;
    // The source permutation table labels key 0 ALPHA_BLEND=0.
    let ps = source(PS, ps_bytes, 0, Stage::Fragment).map_err(bad)?;
    let vertex = contract(&vs, 0).map_err(bad)?;
    let fragment = contract(&ps, 1).map_err(bad)?;
    let declared = fragment.resources.iter().filter_map(|r| {
        matches!(r.resource, ResourceContractKind::Texture { .. }).then_some(r.register)
    }).collect::<BTreeSet<_>>();
    need(LIVE_IMAGES.iter().all(|slot| declared.contains(slot)), "DetailNormal physical images")?;
    let null = declared.into_iter().filter(|slot| !LIVE_IMAGES.contains(slot)).collect::<Vec<_>>();
    // The existing Standard-family structural projection checks the typed slots
    // and exact sample forms before replacing null reads. Its material t13 stays live.
    let capability = projection::MapVariantBodyCapability::seal(&vs, &ps, &null).map_err(bad)?;
    let fragment = shader::projected_caller_contract(&ps, &fragment, capability.projection()).map_err(bad)?;
    let draw = DrawContract { revision: DRAW_REVISION.into(), topology: "triangle-list".into(), base_group: 0, base_binding: 127 };
    let pair = shader::prepare_controlled_graphics(projection::PROFILE, &vs, &ps, &vertex, &fragment, &draw,
        &crate::map_water::target(limits, false), Some(capability.projection())).map_err(bad)?;
    pair.validate_artifact().map_err(bad)?;
    let reflect = |stage: &shader::PreparedShader, naga_stage| {
        let shader::shader_payload::ShaderPayload::ControlledSpirv { words, .. } = stage.payload() else {
            return Err(bad("expected original controlled SPIR-V"));
        };
        let bytes = words.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<_>>();
        reflect_stage(&bytes, &shader::sha256(&bytes), bytes.len() as u64, naga_stage)
    };
    let vertex = reflect(&pair.vertex, naga::ShaderStage::Vertex)?;
    let fragment = reflect(&pair.fragment, naga::ShaderStage::Fragment)?;
    let receipt = serde_json::json!({"vertex": vs.identity(), "fragment": ps.identity(), "physical_images": LIVE_IMAGES, "typed_null_images": null});
    Ok(StandardProgram { vertex, fragment, receipt })
}

fn array(r: &mut Reader, node: Node, name: &str) -> Result<Vec<Node>> {
    let field = r.find(node, name).map_err(bad)?;
    r.array(field).map_err(bad)
}

fn object(r: &mut Reader, node: Node, name: &str) -> Result<Node> {
    let field = r.find(node, name).map_err(bad)?;
    r.object(field).map_err(bad)
}

fn select_material(r: &mut Reader, binding: Node) -> Result<Option<[u32; 4]>> {
    let mat = object(r, binding, "Material")?;
    if !mat.data.valid() || !r.has(mat, "ExtendedData").map_err(bad)? { return Ok(None); }
    let ext = object(r, mat, "ExtendedData")?;
    if !ext.data.valid() || !r.has(ext, "technique").map_err(bad)? { return Ok(None); }
    let technique = r.find(ext, "technique").map_err(bad)?;
    if r.string(technique).map_err(bad)? != TECHNIQUE { return Ok(None); }
    let mut value = |name| -> Result<u32> {
        if !r.has(ext, name).map_err(bad)? {
            return Ok(1.0f32.to_bits());
        }
        let field = r.find(ext, name).map_err(bad)?;
        need(field.member.kind == 10 && field.member.array == 0, "DetailNormal scalar type")?;
        let value = r.number(field, 0).map_err(bad)?;
        need(value.is_finite(), "finite DetailNormal scalar")?;
        Ok(value.to_bits())
    };
    // ps_detail_normal_p b4[0].x scales UV; .y scales the sampled normal XY.
    Ok(Some([value("DetailTilingRate")?, value("DetailIntensity")?, 0, 0]))
}

fn meshes(bytes: &[u8], visible: u32) -> Result<(Vec<ActorMesh>, Option<crate::forward_bounds::LocalBox>)> {
    let mut r = Reader::new(bytes).map_err(bad)?;
    let model = model::read_model(&mut r).map_err(bad)?;
    let root = r.root();
    let nodes = array(&mut r, root, "Meshes")?;
    need(nodes.len() == model.meshes.len(), "original DetailNormal mesh records")?;
    let mut result = Vec::new();
    let mut local = None;
    for (mesh, node) in model.meshes.into_iter().zip(nodes) {
        if visible & mesh.render_layer == 0 { continue; }
        let bindings = array(&mut r, node, "MaterialBindings")?;
        let mut groups = Vec::new();
        for section in mesh.groups {
            let Some(binding) = bindings.get(section.material as usize) else { continue };
            let Some(block) = select_material(&mut r, *binding)? else { continue };
            let range = section.first_index as usize..(section.first_index as usize + section.index_count as usize);
            need(section.index_count > 0 && section.index_count % 3 == 0 && mesh.indices.get(range).is_some(), "DetailNormal triangle range")?;
            let maps = MAPS.iter().map(|name| {
                let path = section.texture_maps.get(*name).filter(|s| !s.is_empty()).ok_or_else(|| bad(format!("missing {name}")))?;
                Ok(((*name).into(), path.replace('\\', "/").to_ascii_lowercase()))
            }).collect::<Result<_>>()?;
            groups.push(ActorGroup { first_index: section.first_index, index_count: section.index_count, material_name: section.material_name, maps, block, threshold: None });
        }
        if groups.is_empty() { continue; }
        let raw = mesh.raw_vertices;
        need(!mesh.skinned && raw.stride() == 20 && raw.fields().len() == RAW20.len() && raw.fields().iter().zip(RAW20)
            .all(|(field, (name, kind, lanes, offset, size))| field.name == name && field.original_kind == kind
                && field.array_len == lanes && field.offset == offset && field.byte_size == size), "original DetailNormal raw20 vertices")?;
        for v in &mesh.vertices { crate::forward_bounds::extend(&mut local, v.position); }
        result.push(ActorMesh { name: mesh.name, raw20: raw.bytes().to_vec(), indices: mesh.indices, groups });
    }
    Ok((result, local))
}

type ModelKey = (String, u32);
struct Instance {
    model: ModelKey,
    source_bank: Vec<u8>,
    offset: u32,
}

pub struct DetailNormalPass {
    models: BTreeMap<ModelKey, ActorGpu>,
    instances: Vec<Instance>,
    section_draws: usize,
    ring: BankRing,
}

struct WorldInstance {
    owner_key: String,
    model: ModelKey,
    source_bank: Vec<u8>,
}

/// Gameplay world DetailNormalMaterial pass (Act I cliffs, Act III stairs/riverbanks, Act V mountains).
/// Filters instances to currently drawn windows and allows mirrored placements (`actor_source_bank` sets
/// `TANGENT_SIGN_AT = -1.0`; `StandardPipeline` draws unculled).
pub struct WorldDetailNormalPass {
    models: BTreeMap<ModelKey, ActorGpu>,
    instances: Vec<WorldInstance>,
    active: Vec<(ModelKey, u32)>,
    ring: BankRing,
    first_logged: bool,
    /// L18map: world XZ extent of this pass's placements per owner window key.
    owner_bounds: BTreeMap<String, [f32; 4]>,
}

pub struct PreparedDetailNormal {
    pipeline: StandardPipeline,
    meshes: BTreeMap<ModelKey, Vec<ActorMesh>>,
    views: Vec<(String, wgpu::TextureView)>,
    placements: Vec<ForwardPlace>,
    ring: BankRing,
    local_bounds: BTreeMap<ModelKey, crate::forward_bounds::LocalBox>,
}

impl PreparedDetailNormal {
    pub fn load(root: &Path, device: &wgpu::Device, queue: &wgpu::Queue, placements: Vec<ForwardPlace>) -> Result<Option<Self>> {
        if placements.is_empty() { return Ok(None); }
        let roots = ModelRoots::endless(root);
        let read = |path: &str| roots.read(path).map_err(|error| bad(format!("{path}: {error}")));
        let shader_root = root.join(crate::map_reflections::SHADER_SOURCE_ROOT);
        let program = programs(&gamefiles::read_under(&shader_root, VS)?, &gamefiles::read_under(&shader_root, PS)?, &device.limits())?;
        let pipeline = StandardPipeline::new(device, &program)?;
        let ring = BankRing::new(device, 3, placements.len().clamp(1, 512) as u32)?;
        let keys = placements.iter().map(|place| (place.model.clone(), place.visible)).collect::<BTreeSet<_>>();
        let mut source_meshes = BTreeMap::new();
        let mut local_bounds = BTreeMap::new();
        let mut paths = BTreeSet::new();
        for key in keys {
            let meshes = match meshes(&read(&key.0)?, key.1) {
                Ok((m, local)) => {
                    if let Some(local) = local.filter(|_| !m.is_empty()) { local_bounds.insert(key.clone(), local); }
                    m
                }
                Err(error) => {
                    println!("906 world {TECHNIQUE} skip {}: {error}", key.0);
                    continue;
                }
            };
            for group in meshes.iter().flat_map(|mesh| &mesh.groups) { paths.extend(group.maps.values().cloned()); }
            if !meshes.is_empty() { source_meshes.insert(key, meshes); }
        }
        if source_meshes.is_empty() { return Ok(None); }
        let textures = paths.into_iter().map(|path| {
            let texture = texture::read_texture(&read(&path)?).map_err(|error| bad(format!("{path}: {error}")))?;
            Ok((path, texture))
        }).collect::<Result<Vec<_>>>()?;
        let views = upload_textures(device, queue, &textures)?;
        Ok(Some(Self { pipeline, meshes: source_meshes, views, placements, ring, local_bounds }))
    }

    pub fn bind(self, device: &wgpu::Device, standard: &StandardPipeline,
        donor: &crate::map_standard::StandardWindow) -> Result<DetailNormalPass> {
        let Self { mut pipeline, meshes: source_meshes, views, placements, ring, .. } = self;
        pipeline.lights = standard.lights.clone();
        pipeline.use_samplers([standard.sampler(0).clone(), standard.sampler(1).clone()]);
        let (source, environment) = donor.actor_donor()?;
        let empty = Arc::new(ActorTexturePayload::resident(vec![]));
        let mut models = BTreeMap::new();
        let mut sections = 0;
        let mut model_sections = BTreeMap::new();
        for (key, meshes) in source_meshes {
            let count: usize = meshes.iter().map(|mesh| mesh.groups.len()).sum();
            sections += count;
            model_sections.insert(key.clone(), count);
            let pose = ActorPose { meshes, textures: empty.clone(), root_rotation: [0., 0., 0., 1.], receipt: serde_json::Value::Null };
            let bank = actor_source_bank(&source, &d2r_animation::identity())?;
            let gpu = ActorGpu::bind_detail_views(device, &pipeline, &ring, &pose, bank, &source, &environment, &views)?;
            models.insert(key, gpu);
        }
        let mut instances = Vec::new();
        let mut section_draws = 0usize;
        for place in placements {
            let model = (place.model.clone(), place.visible);
            if !models.contains_key(&model) { continue; }
            let world = crate::map_water::f32_world(&place.world);
            need(!mirror_selector(&world), "original cinematic DetailNormal placement is not mirrored")?;
            section_draws += model_sections.get(&model).copied().unwrap_or(0);
            instances.push(Instance { model, source_bank: actor_source_bank(&source, &world)?, offset: 0 });
        }
        println!("906 Cinematic original {TECHNIQUE}: {} instances, {} models, {sections} source sections, {section_draws} section draws, {} textures",
            instances.len(), models.len(), views.len());
        Ok(DetailNormalPass { models, instances, section_draws, ring })
    }

    pub fn bind_world(self, device: &wgpu::Device, standard: &StandardPipeline,
        donor: &crate::map_standard::StandardWindow) -> Result<WorldDetailNormalPass> {
        let Self { mut pipeline, meshes: source_meshes, views, placements, ring, local_bounds } = self;
        pipeline.lights = standard.lights.clone();
        pipeline.use_samplers([standard.sampler(0).clone(), standard.sampler(1).clone()]);
        let (source, environment) = donor.actor_donor()?;
        let empty = Arc::new(ActorTexturePayload::resident(vec![]));
        let mut models = BTreeMap::new();
        let mut sections = 0;
        for (key, meshes) in source_meshes {
            sections += meshes.iter().map(|mesh| mesh.groups.len()).sum::<usize>();
            let pose = ActorPose { meshes, textures: empty.clone(), root_rotation: [0., 0., 0., 1.], receipt: serde_json::Value::Null };
            let bank = actor_source_bank(&source, &d2r_animation::identity())?;
            let gpu = ActorGpu::bind_detail_views(device, &pipeline, &ring, &pose, bank, &source, &environment, &views)?;
            models.insert(key, gpu);
        }
        let mut instances = Vec::new();
        let mut placed = Vec::new();
        for place in placements {
            let model = (place.model.clone(), place.visible);
            if !models.contains_key(&model) { continue; }
            let world = crate::map_water::f32_world(&place.world);
            let owner_key = format!("{}-{}", place.window[0], place.window[1]);
            if let Some(b) = local_bounds.get(&model).and_then(|local| crate::forward_bounds::placed_xz(local, &place.world)) {
                placed.push((owner_key.clone(), b));
            }
            instances.push(WorldInstance { owner_key, model, source_bank: actor_source_bank(&source, &world)? });
        }
        let owner_bounds = crate::forward_bounds::per_owner(placed);
        println!("906 world original {TECHNIQUE}: {} instances, {} models, {sections} source sections, {} textures",
            instances.len(), models.len(), views.len());
        Ok(WorldDetailNormalPass { models, instances, active: Vec::new(), ring, first_logged: false, owner_bounds })
    }
}

impl DetailNormalPass {
    pub fn load(root: &Path, device: &wgpu::Device, queue: &wgpu::Queue, standard: &StandardPipeline,
        donor: &crate::map_standard::StandardWindow, placements: &[ForwardPlace]) -> Result<Option<Self>> {
        PreparedDetailNormal::load(root, device, queue, placements.to_vec())?
            .map(|prepared| prepared.bind(device, standard, donor)).transpose()
    }


    pub fn prepare(&mut self, queue: &wgpu::Queue, ordinal: u64, bank: &dyn Fn(&[u8]) -> Result<Vec<u8>>, directional_count: u32) -> Result<()> {
        self.ring.begin_frame(ordinal);
        for instance in &mut self.instances {
            let current = bank(&instance.source_bank)?;
            standard_directional_set_guards(&current, directional_count)?;
            self.models[&instance.model].write_root16(queue, &current)?;
            instance.offset = self.ring.stage(&current)?;
        }
        self.ring.flush(queue);
        Ok(())
    }

    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }

    pub fn section_draws(&self) -> usize {
        self.section_draws
    }

    pub fn record(&self, pass: &mut wgpu::RenderPass<'_>) {
        for instance in &self.instances { self.models[&instance.model].record(pass, instance.offset); }
    }
}

impl WorldDetailNormalPass {
    /// L18map: world XZ extent of the placements per owner window key (`"x-z"`).
    pub fn owner_bounds(&self) -> &BTreeMap<String, [f32; 4]> { &self.owner_bounds }

    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        ordinal: u64,
        drawn_keys: &BTreeSet<String>,
        bank: &dyn Fn(&[u8]) -> Result<Vec<u8>>,
        directional_count: u32,
    ) -> Result<()> {
        self.ring.begin_frame(ordinal);
        self.active.clear();
        for inst in &self.instances {
            if !drawn_keys.contains(&inst.owner_key) {
                continue;
            }
            let current = bank(&inst.source_bank)?;
            standard_directional_set_guards(&current, directional_count)?;
            if let Some(m) = self.models.get(&inst.model) {
                m.write_root16(queue, &current)?;
            }
            let Ok(offset) = self.ring.stage(&current) else {
                break;
            };
            self.active.push((inst.model.clone(), offset));
        }
        self.ring.flush(queue);
        if !self.first_logged && !self.active.is_empty() {
            self.first_logged = true;
            println!(
                "906 world original {TECHNIQUE} first frame: {} active instances of {}",
                self.active.len(),
                self.instances.len()
            );
        }
        Ok(())
    }

    pub fn record(&self, pass: &mut wgpu::RenderPass<'_>) {
        for (model, offset) in &self.active {
            if let Some(gpu) = self.models.get(model) {
                gpu.record(pass, *offset);
            }
        }
    }
}
