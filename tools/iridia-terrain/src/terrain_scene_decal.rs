//! The original Terrain PS (6bf62d4e) re-projected as a DECAL RECEIVER on top of
//! the terrain_shadow variant: the 50 t39 samples AND the 8 decal samples (t30 RGB, t31 NRM, t32 MISC, all `sample_d`
//! through s1 inside the `cb2[20].x & 16` gate, terrain PS lines 186..296) stay physical.
//!
//! Same lift, same closed 75-sample walk as the parent; the only difference from terrain_shadow is that the 8 UNOBSERVED
//! sites are not replaced by zero results. Group 3 (terrain_shadow's separate group, so groups 0..2 stay the parent layout
//! and its bind groups are reused) gains t30 / t31 / t32 as float 2D arrays at bindings 3 / 4 / 5. s1 is already a
//! physical parent sampler (group 1, binding 128 + 1). 71 - 50 - 8 = 13 matched-NULL sites stay projected.
//! The light grid t4 / t5 / t8 moves to group 3 bindings 6 / 7 / 8 (same kinds): the decal receiver reads its own
//! decal-carrying grid while the shared grid other programs bind (foliage seals the low 6 count bits to zero) keeps
//! D == 0. The group-1 bind group stays the parent's; its t4 / t5 / t8 entries are simply not read by this program.
//!
//! SOURCE predicate: the decal loop runs only under `cb2[20].x & 16` and over `t4 & 63` entries; with bit 16 clear or a
//! zero decal count the program never reads t30..t32 and reproduces terrain_shadow's results. The caller sets bit 16 only
//! for banks drawn with this program (decals ON, D > 0); D == 0 keeps the terrain_shadow pipeline.
use super::*;

pub const DECAL_REVISION: &str = "terrain53-decal1160-t30-t32-t39-physical-v1";
/// Matched-NULL slots of the parent minus t39 (as terrain_shadow).
const DECAL_NULL: &[u32] = &[33, 40, 44, 45, 46, 47, 48];
/// Physically required (group, binding) PS bindings: terrain_shadow's 18 plus t30, t31, t32, with t4 / t5 / t8 moved from
/// group 1 (36, 37, 40) to group 3 (6, 7, 8).
pub const DECAL_PIXEL_BINDINGS: [(u32, u32); 21] = [
    (1, 0), (1, 1), (1, 2), (1, 3), (1, 6), (1, 10), (1, 66), (1, 67), (1, 68), (1, 69), (1, 128), (1, 129),
    (3, 0), (3, 1), (3, 2), (3, 3), (3, 4), (3, 5), (3, 6), (3, 7), (3, 8),
];
pub const DECAL_GROUP: u32 = 3;
/// Group-3 binding of t30 / t31 / t32.
pub const DECAL_BINDINGS: [u32; 3] = [3, 4, 5];
/// Group-3 binding of the decal receiver's own t4 / t5 / t8 light grid.
pub const DECAL_GRID_BINDINGS: [u32; 3] = [6, 7, 8];
pub const T39_SAMPLES: usize = 50;
pub const DECAL_SAMPLES: usize = 8;


fn projected_decal(s: &Sources, shadow: bool) -> Result<(iridia::Program, Vec<ProjectionSite>, usize, usize), ShaderError> {
    let source = original_samples(s)?;
    let n39 = source.iter().filter(|r| r.slot == 39 && r.matched_null).count();
    let ndecal = source.iter().filter(|r| r.unobserved).count();
    if n39 != T39_SAMPLES
        || ndecal != DECAL_SAMPLES
        || !source.iter().filter(|r| r.unobserved).all(|r| UNOBS.contains(&r.slot) && r.operation == "sample_d" && r.sampler == 1)
        || source.iter().filter(|r| r.unobserved && r.slot == 32).count() != 6
    {
        return Err(bad("closed original walk: 50 t39 samples + 8 decal sample_d/s1 (t32 x6, t31, t30)"));
    }
    let mut p = source_program(s)?;
    let mut global = BTreeMap::new();
    for r in &p.interface.resources {
        let d = r.provenance.d3d.ok_or_else(|| bad("all original resource provenance"))?;
        if d.space != 0 || r.count != 1 {
            return Err(bad("resource array/space outside closed source"));
        }
        let g = p.global(r.id).ok_or_else(|| bad("actual global for resource"))?;
        global.insert(g.index(), (d.class, d.register));
    }
    for (_, f) in p.module.functions.iter() {
        if f.expressions.iter().any(|(_, e)| matches!(e, E::ImageSample { .. } | E::ImageLoad { .. } | E::ImageQuery { .. })) {
            return Err(bad("foreign sampled helper escape"));
        }
    }
    let f = &p.module.entry_points[0].function;
    let mut samples = vec![];
    let image_reg = |f: &ir::Function, h: ir::Handle<E>| -> Result<(iridia::D3dClass, u32), ShaderError> {
        let E::GlobalVariable(g) = f.expressions[h] else {
            return Err(bad("direct source image/sampler handle closure"));
        };
        global.get(&g.index()).copied().ok_or_else(|| bad("original handle provenance"))
    };
    for (h, e) in f.expressions.iter() {
        match e {
            E::ImageSample { image, sampler, depth_ref, level, gather, clamp_to_edge, .. } => {
                if gather.is_some() || *clamp_to_edge {
                    return Err(bad("unknown sample form"));
                }
                let (c, slot) = image_reg(f, *image)?;
                let (sc, sampler) = image_reg(f, *sampler)?;
                if c != iridia::D3dClass::ShaderResource || sc != iridia::D3dClass::Sampler {
                    return Err(bad("source handle kind"));
                }
                let op = match (depth_ref.is_some(), level) {
                    (true, ir::SampleLevel::Zero) => "sample_c_lz",
                    (false, ir::SampleLevel::Exact(_)) => "sample_l",
                    (false, ir::SampleLevel::Gradient { .. }) => "sample_d",
                    (false, ir::SampleLevel::Auto) => "sample",
                    _ => return Err(bad("source sample operation mismatch")),
                };
                samples.push((h, slot, sampler, op));
            }
            E::ImageLoad { image, .. } | E::ImageQuery { image, .. } => {
                let (_, slot) = image_reg(f, *image)?;
                if NULL.contains(&slot) || UNOBS.contains(&slot) {
                    return Err(bad("NULL/unobserved image query/load"));
                }
            }
            _ => {}
        }
    }
    if samples.len() != source.len() {
        return Err(bad("complete75source-to-IR sample ordering"));
    }
    // t39 must be the depth 2D array the comparison reads require; t30..t32 float 2D arrays.
    let lifted = |reg: u32| {
        p.interface
            .resources
            .iter()
            .find(|r| r.provenance.d3d.is_some_and(|d| d.class == iridia::D3dClass::ShaderResource && d.register == reg))
            .and_then(|r| p.global(r.id))
            .map(|g| p.module.types[p.module.global_variables[g].ty].inner.clone())
    };
    if !matches!(lifted(39), Some(ir::TypeInner::Image { dim: ir::ImageDimension::D2, arrayed: true, class: ir::ImageClass::Depth { multi: false } })) {
        return Err(bad("lifted t39 is not a single-sample depth 2D array"));
    }
    for reg in UNOBS {
        if !matches!(
            lifted(*reg),
            Some(ir::TypeInner::Image { dim: ir::ImageDimension::D2, arrayed: true, class: ir::ImageClass::Sampled { kind: ir::ScalarKind::Float, multi: false } })
        ) {
            return Err(bad("lifted t30..t32 are not single-sample float 2D arrays"));
        }
    }
    let before = f.clone();
    let mut edits = vec![];
    for ((h, slot, sampler, op), src) in samples.into_iter().zip(&source) {
        if (slot, sampler, op) != (src.slot, src.sampler, src.operation.as_str()) {
            return Err(bad("original sample/slot/sampler exact ordered projection"));
        }
        if src.unobserved || (shadow && src.slot == 39) || !src.matched_null {
            continue;
        }
        if !(if shadow { DECAL_NULL } else { NULL }).contains(&slot) {
            return Err(bad("projected site outside the decal NULL set"));
        }
        let E::ImageSample { image, .. } = before.expressions[h] else { unreachable!() };
        let E::GlobalVariable(g) = before.expressions[image] else { unreachable!() };
        let depth = matches!(
            p.module.types[p.module.global_variables[g].ty].inner,
            ir::TypeInner::Image { class: ir::ImageClass::Depth { .. }, .. }
        );
        let wanted = if depth {
            ir::TypeInner::Scalar(ir::Scalar::F32)
        } else {
            ir::TypeInner::Vector { size: ir::VectorSize::Quad, scalar: ir::Scalar::F32 }
        };
        let existing = p.module.types.iter().find_map(|(t, v)| (v.inner == wanted).then_some(t));
        let new_result_type_declaration = existing.is_none();
        let ty = existing.unwrap_or_else(|| p.module.types.insert(ir::Type { name: None, inner: wanted }, ir::Span::UNDEFINED));
        edits.push((
            h,
            ty,
            ProjectionSite {
                expression: h.index(),
                source_word: src.word,
                slot,
                kind: "MATCHING_NULL",
                zero_type: ty.index(),
                new_result_type_declaration,
            },
        ));
    }
    let physical_t39 = if shadow { T39_SAMPLES } else { 0 };
    if edits.len() != 71 - physical_t39 - DECAL_SAMPLES {
        return Err(bad("incorrect original sample projection count"));
    }
    let skip: BTreeSet<_> = edits.iter().map(|(h, _, _)| h.index()).collect();
    let f = &mut p.module.entry_points[0].function;
    for (h, ty, _) in &edits {
        f.expressions[*h] = E::ZeroValue(*ty);
    }
    fix_emits(&mut f.body, &skip);
    let mut a = vec![];
    let mut b = vec![];
    filtered_scope(&before.body, &skip, &mut a);
    filtered_scope(&f.body, &BTreeSet::new(), &mut b);
    if a != b || before.expressions.len() != f.expressions.len() {
        return Err(bad("all control/stores/other emits preserved"));
    }
    for (h, e) in before.expressions.iter() {
        if !skip.contains(&h.index()) && format!("{e:?}") != format!("{:?}", f.expressions[h]) {
            return Err(bad("original numerical/transport expression changed"));
        }
    }
    p.validate().map_err(|e| bad(format!("projected IR validation: {e:?}")))?;
    Ok((p, edits.into_iter().map(|(_, _, r)| r).collect(), physical_t39, ndecal))
}

/// The parent contract with t39 / s3 / s6 in group 3 (as terrain_shadow), t30..t32 as float 2D arrays in group 3 and the
/// t4 / t5 / t8 grid moved to group 3.
fn contract_decal(p: &iridia::Program, shadow: bool) -> Result<rc::CallerContract, ShaderError> {
    use rc::{RegisterClass as C, ResourceContractKind as K, UnreadReason as U};
    let parent = contract(p)?;
    let mut rows = vec![];
    for mut r in parent.resources {
        match (r.class, r.register) {
            (C::ShaderResource, 39) if shadow => {
                r.resource = K::Texture { dimension: "d2".into(), arrayed: true, multisampled: false, sample: "depth".into() };
                (r.group, r.binding) = (DECAL_GROUP, 0);
            }
            (C::ShaderResource, reg @ 30..=32) => {
                if !matches!(r.resource, K::UnreadDeclaration { reason: U::UnobservedSourceBranch, .. }) {
                    return Err(bad("t30..t32 come from the parent as unobserved declarations"));
                }
                r.resource = K::Texture { dimension: "d2".into(), arrayed: true, multisampled: false, sample: "float".into() };
                (r.group, r.binding) = (DECAL_GROUP, DECAL_BINDINGS[(reg - 30) as usize]);
            }
            (C::ShaderResource, reg @ (4 | 5 | 8)) => {
                if (r.group, r.binding) != (1, 32 + reg) {
                    return Err(bad("t4 / t5 / t8 come from the parent at group 1, binding 32 + register"));
                }
                r.binding = DECAL_GRID_BINDINGS[match reg { 4 => 0, 5 => 1, _ => 2 }];
                r.group = DECAL_GROUP;
            }
            (C::Sampler, 3) if shadow => {
                r.resource = K::Sampler { comparison: false };
                (r.group, r.binding) = (DECAL_GROUP, 1);
            }
            (C::Sampler, 6) if shadow => {
                r.resource = K::Sampler { comparison: true };
                (r.group, r.binding) = (DECAL_GROUP, 2);
            }
            (C::Sampler, 4 | 7) => {
                if !matches!(r.resource, K::UnreadDeclaration { reason: U::UnusedProjectionDependency, .. }) {
                    return Err(bad("s4/s7 stay unused projection dependencies"));
                }
            }
            _ => {}
        }
        rows.push(r);
    }
    Ok(rc::CallerContract { revision: rc::RESOURCE_REVISION.into(), resources: rows })
}

/// Witness development check: Scene40 seal, then the SAME source-only preparation.
pub fn prepare_decal_pixel(s: &Sources, w: &SceneWitness, shadow: bool) -> Result<PreparedPixel, ShaderError> {
    w.validate()?;
    let mut p = prepare_decal_pixel_from_sources(s, shadow)?;
    p.source_scope["witness"] = w.receipt();
    Ok(p)
}
/// Decal + shadow receiver pixel preparation from the original sources alone.
pub fn prepare_decal_pixel_from_sources(s: &Sources, shadow: bool) -> Result<PreparedPixel, ShaderError> {
    let (mut p, sites, n39, ndecal) = projected_decal(s, shadow)?;
    let c = contract_decal(&p, shadow)?;
    let original_notes = p.notes.clone();
    let function_bodies = format!("{:?} {:?}", p.module.functions, p.module.entry_points);
    let manifest = rc::apply_resources(&mut p, &c).map_err(bad)?;
    if function_bodies != format!("{:?} {:?}", p.module.functions, p.module.entry_points) {
        return Err(bad("resource contract changed Terrain function bodies"));
    }
    let physical: Vec<(u32, u32)> = manifest.resources.iter().filter(|r| r.physical_binding_required).map(|r| (r.group, r.binding)).collect::<BTreeSet<_>>().into_iter().collect();
    let expected: Vec<_> = DECAL_PIXEL_BINDINGS.into_iter().filter(|&(g, b)| shadow || g != 3 || b >= 3).collect();
    if physical != expected {
        return Err(bad(format!("expected PS bindings {expected:?}, got {physical:?}")));
    }
    p.validate().map_err(|e| bad(format!("bound pixel validation: {e:?}")))?;
    let unresolved = p.notes.iter().filter(|note| !manifest.resolved_notes.iter().any(|r| &r.original_note == *note)).collect::<Vec<_>>();
    if !unresolved.is_empty() {
        return Err(bad(format!("unresolved pixel lifter notes: {unresolved:?}")));
    }
    let io = iridia::entry_io(&p.interface).map_err(bad)?;
    let mut module = p.module.clone();
    let f = &mut module.entry_points[0].function;
    let mut linked = vec![];
    if f.arguments.len() != io.arguments.len() {
        return Err(bad("exact original PS arguments"));
    }
    for (arg, item) in f.arguments.iter_mut().zip(io.arguments) {
        if let Some(ir::Binding::Location { location, .. }) = &mut arg.binding {
            if item.varyings.len() != 1 {
                return Err(bad("one source register per input"));
            }
            let v = &p.interface.inputs[item.varyings[0]];
            let d = v.provenance.d3d.ok_or_else(|| bad("source varying provenance"))?;
            if d.register == 0 || d.register > 5 || v.value.scalar != iridia::ScalarType::Float || v.value.width != d2r_shader::terrain::WIDTHS[d.register as usize] {
                return Err(bad("exact-width original PS/402 interface"));
            }
            linked.push(json!({"semantic":v.label,"old_location":*location,"original_register_location":d.register,"width":v.value.width,"used":v.used}));
            *location = d.register;
        }
    }
    let info = ir::valid::Validator::new(ir::valid::ValidationFlags::all(), ir::valid::Capabilities::all())
        .validate(&module)
        .map_err(|e| bad(e.to_string()))?;
    let wgsl = ir::back::wgsl::write_string(&module, &info, ir::back::wgsl::WriterFlags::empty()).map_err(|e| bad(e.to_string()))?;
    let stock = naga::front::wgsl::parse_str(&wgsl).map_err(|e| bad(e.emit_to_string(&wgsl)))?;
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&stock)
        .map_err(|e| bad(e.to_string()))?;
    let preparation_key = sha256(
        &serde_json::to_vec(&json!({"revision":REVISION,"decal_revision":DECAL_REVISION,
        "original_sources":s.canonical.identities(),"locked_packages_sha256":sha256(include_bytes!("../Cargo.lock")),
        "sampling51":sample_lod::SAMPLE_LOD_REVISION,"resources52":rc::RESOURCE_REVISION,
        "null_capabilities":source_null_capabilities(),"physical_t39":shadow,"physical_t30_t32":true,
        "actual_bank_predicate":"PSb2[20].x bit16 set only with decals present",
        "static_bindings":manifest,"wgsl_sha256":sha256(wgsl.as_bytes()),
        "source_bank45_sha256":SOURCE_BANK_SHA256,
        "dynamic_frame_banks_lights_images_not_shader_key":true}))
        .map_err(|e| bad(e.to_string()))?,
    );
    Ok(PreparedPixel {
        revision: DECAL_REVISION,
        preparation_key,
        wgsl_sha256: sha256(wgsl.as_bytes()),
        wgsl,
        bindings: serde_json::to_value(manifest).map_err(|e| bad(e.to_string()))?,
        source_scope: json!({"revision":DECAL_REVISION,"witness":null,"terrain_source":"installed original shader","bank_predicate_checked_by_caller":"bit16 independently enabled on the decal bank","current_World_or_GPU_authority":false}),
        projection: json!({"parent_revision":REVISION,"sites":sites,"source_samples":75,"physical_t39_samples":n39,
            "physical_decal_samples":ndecal,"matched_null":63 - n39,"unobserved":0,"control_stores_other_expressions_exact":true,
            "original_iridia_notes":original_notes,"remaining_iridia_notes":p.notes,"unclassified_notes":[]}),
        linking: json!({"location_only":linked,"padding":false,"math_body_rewritten":false,"original_outputs":"o0/o1float4; no velocityo2"}),
        source_math_control_preserved: true,
        physical_null_substitutes: false,
        current_world_or_gpu_authority: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn root() -> std::path::PathBuf {
        std::env::var_os("D2R_TERRAIN_WITNESS_ROOT").expect("private original sources").into()
    }
    #[test]
    #[ignore = "actual original Terrain sources"]
    fn decal_variant_keeps_the_8_decal_and_50_t39_samples_physical() {
        let s = Sources::load(|p| Ok(fs::read(root().join("artifacts/synchronous-water/native08/source").join(p))?)).unwrap();
        let shadow = super::super::terrain_shadow::prepare_shadow_pixel_from_sources(&s).unwrap();
        let p = prepare_decal_pixel_from_sources(&s, true).unwrap();
        assert_eq!((p.projection["physical_t39_samples"].as_u64(), p.projection["physical_decal_samples"].as_u64()), (Some(50), Some(8)));
        assert_eq!(p.projection["sites"].as_array().unwrap().len(), 13);
        assert!(p.projection["remaining_iridia_notes"].as_array().unwrap().is_empty());
        assert!(p.wgsl.contains("texture_2d_array<f32>") && p.wgsl.contains("textureSampleGrad"));
        assert!(p.wgsl.contains("@group(3) @binding(8)") && !p.wgsl.contains("@group(1) @binding(40)"));
        assert_ne!(p.wgsl_sha256, shadow.wgsl_sha256);
        if let Some(o) = std::env::var_os("D2R_DECAL_OUT") {
            fs::write(Path::new(&o).join("terrain_decal1160.wgsl"), &p.wgsl).unwrap();
            fs::write(Path::new(&o).join("terrain_decal1160_bindings.json"), serde_json::to_vec_pretty(&p.bindings).unwrap()).unwrap();
        }
    }
}
