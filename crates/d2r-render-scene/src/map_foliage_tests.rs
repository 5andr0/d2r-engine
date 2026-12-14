use super::*;
use std::collections::BTreeSet;

fn identity16() -> [f32; 16] {
    std::array::from_fn(|i| if i % 5 == 0 { 1.0 } else { 0.0 })
}
fn stages() -> Arc<OriginalStages> {
    let root = d2r_assets::gamefiles::require().mirror();
    let programs = OriginalPrograms::load(root).unwrap();
    OriginalStages::from_programs(root, &programs).unwrap()
}

#[test]
fn raw24_layout_is_the_exact_original_foliage_input() {
    use src::VertexFormat::*;
    let a = raw24_attributes();
    let got: Vec<_> = a.iter().map(|a| (a.semantic_index, a.format, a.offset)).collect();
    assert_eq!(got, [(0, Snorm16x4, 0), (1, Snorm8x4, 8), (2, Snorm8x4, 12), (3, Unorm8x4, 16), (4, Float16x2, 20)]);
}

/// light1124 foliage20: raw20 rows are the SourceBank model layout; the stride-20 pipeline
/// state differs from the raw24 one only in its vertex stream.
#[test]
fn foliage20_raw20_layout_and_state() {
    use src::VertexFormat::*;
    let got: Vec<_> = raw20_attributes().iter().map(|a| (a.semantic_index, a.format, a.offset)).collect();
    assert_eq!(got, [(0, Snorm16x4, 0), (1, Snorm8x4, 8), (2, Snorm8x4, 12), (3, Float16x2, 16)]);
    let (a, b) = (pipeline_state(), pipeline_state20());
    assert_eq!((a.stride, b.stride), (24, 20));
    assert_eq!(b.vertex.iter().map(|v| v.2).collect::<Vec<_>>(), [0, 8, 12, 16]);
    assert_eq!(b.vertex.iter().map(|v| v.1).collect::<Vec<_>>(), [wgpu::VertexFormat::Snorm16x4, wgpu::VertexFormat::Snorm8x4, wgpu::VertexFormat::Snorm8x4, wgpu::VertexFormat::Float16x2]);
    assert_eq!(a.targets, b.targets);
    assert_eq!(a.depth, b.depth);
    assert_eq!(a.primitive, b.primitive);
    assert_eq!(pipeline_state20().reversed_depth().depth, pipeline_state().reversed_depth().depth);
}

#[test]
fn typed_null_table_matches_the_source_host_defaults() {
    let s = default_slots();
    assert_eq!(s.len(), SRV_SLOTS);
    let kind = |i: usize| match s[i] {
        Srv::TypedNull(k) => k,
        _ => panic!("default slot is not typed NULL"),
    };
    assert_eq!(kind(64 + 4), NullKind::Structured4);
    assert_eq!(kind(64 + 5), NullKind::Structured1024);
    assert_eq!(kind(64 + 8), NullKind::Float4Buffer);
    assert_eq!(kind(64 + 33), NullKind::CubeFloat4);
    assert_eq!(kind(64 + 40), NullKind::ArrayFloat4);
    assert_eq!(kind(64 + 48), NullKind::Texture3dFloat4);
    assert_eq!(kind(64 + 44), NullKind::Texture2dFloat4);
    // VS slots never take PS-only buffer kinds.
    assert!((0..64).all(|i| kind(i) == NullKind::Texture2dFloat4));
    // Same table as map_draw's 841 recipe slots.
    for i in 0..SRV_SLOTS {
        assert_eq!(to_map_draw_null_kind(kind(i)), map_draw_null(i / 64, i % 64), "slot {i}");
    }
}
fn to_map_draw_null_kind(k: NullKind) -> crate::map_draw::NullKind {
    use crate::map_draw::NullKind as N;
    match k {
        NullKind::Texture2dFloat4 => N::Texture2dFloat,
        NullKind::CubeFloat4 => N::CubeFloat,
        NullKind::ArrayFloat4 => N::ArrayFloat,
        NullKind::Texture3dFloat4 => N::Texture3dFloat,
        NullKind::Structured4 => N::Structured4,
        NullKind::Structured1024 => N::Structured1024,
        NullKind::Float4Buffer => N::Float4Buffer,
    }
}
fn map_draw_null(stage: usize, slot: usize) -> crate::map_draw::NullKind {
    use crate::map_draw::NullKind::*;
    match (stage, slot) {
        (1, 4) => Structured4,
        (1, 5) => Structured1024,
        (1, 8) => Float4Buffer,
        (1, 33 | 34) => CubeFloat,
        (1, 39 | 40) => ArrayFloat,
        (1, 45..=48) => Texture3dFloat,
        _ => Texture2dFloat,
    }
}

#[test]
fn source_oit_factors_are_exact() {
    assert_eq!(OIT[0], Blend { src_color: Factor::One, dst_color: Factor::One, src_alpha: Factor::One, dst_alpha: Factor::One });
    assert_eq!(OIT[1].dst_color, Factor::SrcColor);
    assert_eq!(OIT[1].dst_alpha, Factor::OneMinusSrcAlpha);
    assert_eq!((OIT[1].src_color, OIT[1].src_alpha), (Factor::Zero, Factor::Zero));
}

#[test]
fn wgpu_pipeline_state_is_the_source_oit_state() {
    let p = pipeline_state();
    let b0 = p.targets[0].blend.unwrap();
    let b1 = p.targets[1].blend.unwrap();
    use wgpu::BlendFactor as F;
    assert_eq!((b0.color.src_factor, b0.color.dst_factor, b0.alpha.src_factor, b0.alpha.dst_factor), (F::One, F::One, F::One, F::One));
    assert_eq!((b1.color.src_factor, b1.color.dst_factor, b1.alpha.src_factor, b1.alpha.dst_factor), (F::Zero, F::Src, F::Zero, F::OneMinusSrcAlpha));
    assert!(p.targets.iter().all(|t| t.format == wgpu::TextureFormat::Rgba16Float && t.write_mask == wgpu::ColorWrites::ALL));
    assert_eq!(p.depth.depth_write_enabled, Some(false));
    assert_eq!(p.depth.depth_compare, Some(wgpu::CompareFunction::LessEqual));
    assert_eq!(pipeline_state().reversed_depth().depth.depth_compare, Some(wgpu::CompareFunction::GreaterEqual));
    assert_eq!(p.primitive.cull_mode, None);
    assert_eq!(p.vertex.iter().map(|v| v.2).collect::<Vec<_>>(), [0, 8, 12, 16, 20]);
}

#[test]
fn original_oit_resolve_lifts_to_diagnostic_wgsl() {
    let r = ResolveStages::load(d2r_assets::gamefiles::require().mirror()).unwrap();
    for (name, s) in [("VS", &r.vertex), ("PS", &r.pixel)] {
        match shader::diagnostic_wgsl(s) {
            Ok(w) => println!("880 resolve {name} WGSL {} bytes {}", w.text.len(), w.sha256),
            Err(e) => println!("880 resolve {name} frontier {e}"),
        }
    }
    let inv = shader::inspect_source(&r.pixel).unwrap();
    assert_eq!(inv.source.dxbc_sha256, RESOLVE_PS.1);
    match r.prepare("vulkan") {
        Ok(g) if std::env::var_os("D2R_FOLIAGE_DUMP").is_some() => {
            println!("880 VSMANIFEST {}", g.vertex.manifest());
            println!("880 DRAW {:?}", g.vertex.draw_transport());
            println!("880 VSWGSL {}", g.vertex.wgsl().unwrap());
            println!("880 PSWGSL {}", g.fragment.wgsl().unwrap());
        }
        Ok(g) => println!("880 resolve pair prepared: VS {} PS {} kinds {}/{} varyings {}", g.vertex.identity().payload_sha256, g.fragment.identity().payload_sha256, g.vertex.payload().kind(), g.fragment.payload().kind(), g.linkage.consumed.len()),
        Err(e) => println!("880 resolve pair frontier {e}"),
    }
}

#[test]
fn zero_srv_keys_follow_the_declared_type() {
    let s = stages();
    let decls = declarations(s.pixel_inventory().unwrap()).unwrap();
    let key = |r: u32| ZeroKey::for_declaration(decls.iter().find(|d| d.class == DeclClass::ShaderResource && d.register == r).unwrap());
    assert_eq!(key(30).unwrap(), ZeroKey { dim: ZeroDim::D2Array, depth: false });
    assert_eq!(key(33).unwrap(), ZeroKey { dim: ZeroDim::Cube, depth: true });
    assert_eq!(key(10).unwrap(), ZeroKey { dim: ZeroDim::D2, depth: false });
    assert!(key(4).is_err());
}

#[test]
fn host_grid_policy_is_explicit_and_bounded() {
    let empty = host_grid_indices(0).unwrap();
    assert!(empty.iter().all(|v| *v == 0));
    let three = host_grid_indices(3).unwrap();
    assert_eq!(&three[..4], &[0, 3, 6, 0]);
    let full = host_grid_indices(GRID_CAPACITY).unwrap();
    assert_eq!(full[255], 255 * 3);
    assert!(host_grid_indices(GRID_CAPACITY + 1).is_err());
}

#[test]
fn host_sampler_table_is_labeled_policy() {
    for r in 0..8 {
        let s = HostSampler::for_register(r);
        assert_eq!(s.comparison, r >= 6);
        assert_eq!(s.wrap, r == 0);
    }
}

#[test]
fn original_stages_match_the_pinned_shader_bytes() {
    let s = stages();
    assert_eq!(s.vertex().identity().dxbc_sha256, VS_SHA);
    assert_eq!(s.pixel().identity().dxbc_sha256, PS_SHA);
    assert_eq!(s.vertex().bytes().len() as u64, VS_BYTES);
    assert_eq!(s.pixel().bytes().len() as u64, PS_BYTES);
    assert_eq!(s.vertex().identity().stage, shader::Stage::Vertex);
    assert_eq!(s.pixel().identity().stage, shader::Stage::Fragment);
}

#[test]
fn actual_pixel_declarations_are_all_accounted_for() {
    let s = stages();
    let decls = declarations(s.pixel_inventory().unwrap()).unwrap();
    assert_eq!(decls.len(), 35, "declared PS CB/SRV/sampler count");
    let mut seen = BTreeSet::new();
    for d in &decls {
        assert!(seen.insert(destination(d)), "duplicate destination {d:?}");
        if d.class == DeclClass::ConstantBuffer {
            assert!(d.cb_bytes > 0 && d.cb_bytes <= ROOT_BYTES);
        }
    }
    // The separately labeled host point-grid slots are declared by the PS.
    for slot in GRID_SLOTS {
        assert!(decls.iter().any(|d| d.class == DeclClass::ShaderResource && d.register == slot));
    }
    // Inventory is cached once per shared stage owner.
    assert!(std::ptr::eq(s.pixel_inventory().unwrap(), s.pixel_inventory().unwrap()));
}

#[test]
fn stage_diagnostics_report_the_current_compiler_frontier() {
    let d = stages().prepare_diagnostics();
    // The original VS is precise; WGSL can never carry its controls. Any
    // canonical compiler must refuse it here rather than drop precision.
    let vs = d.vertex.err().expect("precise original VS must not reach WGSL");
    println!("880 VS diagnostic frontier: {vs}");
    match d.pixel {
        Ok(p) => println!("880 PS diagnostic WGSL {} bytes sha256 {}", p.text.len(), p.sha256),
        Err(e) => println!("880 PS diagnostic frontier: {e}"),
    }
}

#[test]
fn actual_pixel_srv_shapes_match_the_source_host_grid() {
    let s = stages();
    let decls = declarations(s.pixel_inventory().unwrap()).unwrap();
    let srv = |r: u32| decls.iter().find(|d| d.class == DeclClass::ShaderResource && d.register == r).unwrap().shape;
    assert_eq!(srv(4), Shape::Structured { stride: 4 });
    assert_eq!(srv(5), Shape::Structured { stride: 1024 });
    assert_eq!(srv(8), Shape::TypedFloat4);
    for d in &decls {
        println!("880 PS decl {:?} r{} {:?} cb{} cmp{}", d.class, d.register, d.shape, d.cb_bytes, d.comparison);
        if d.class == DeclClass::ShaderResource && !GRID_SLOTS.contains(&d.register) {
            assert!(matches!(d.shape, Shape::Texture { multisampled: false, sample: Sample::Float | Sample::Depth, .. }), "{d:?}");
        }
    }
}

#[test]
fn host_samplers_are_the_source_static_samplers() {
    for r in 0..8 {
        let d = host_sampler_descriptor(r).unwrap();
        let addr = if r == 0 { wgpu::AddressMode::Repeat } else { wgpu::AddressMode::ClampToEdge };
        assert_eq!((d.address_mode_u, d.address_mode_v, d.address_mode_w), (addr, addr, addr));
        assert_eq!((d.mag_filter, d.min_filter), (wgpu::FilterMode::Linear, wgpu::FilterMode::Linear));
        let mip = if r >= 6 { wgpu::MipmapFilterMode::Nearest } else { wgpu::MipmapFilterMode::Linear };
        assert_eq!(d.mipmap_filter, mip);
        assert_eq!(d.compare, (r >= 6).then_some(wgpu::CompareFunction::LessEqual));
        assert_eq!((d.lod_min_clamp, d.lod_max_clamp), (0.0, f32::MAX));
    }
    assert!(host_sampler_descriptor(8).is_err());
}

#[test]
fn pinned_setter_rows_load() {
    let rows = SetterRows::load(d2r_assets::gamefiles::require().mirror()).unwrap();
    assert!(f32::from_le_bytes(rows.exposure[1552..1556].try_into().unwrap()).is_finite());
}

#[test]
fn generic_seal_never_admits_the_foliage_profile() {
    // Canonical main: unknown profile. Compiler 883: only the typed foliage
    // capability seal over the source pair and host t4 admits it.
    // The refusal text comes from the dxbc-shader-translator process (the
    // pinned public dxbc-shader-translator build), not from this repository:
    // that build names the type `Foliage23Capability`, the in-tree
    // d2r-shader-iridia copy names it `FoliageCapability`. Accept either
    // spelling of the same refusal so the test follows the shipped translator.
    let refusal = shader::caller_projection::CallerCapability::seal(FOLIAGE_PROFILE, vec![], None).err().unwrap();
    let typed_seal = ["FoliageCapability::seal", "Foliage23Capability::seal"].iter().any(|name| refusal.contains(name));
    assert!(refusal.contains("unknown original caller profile") || typed_seal, "{refusal}");
}

#[cfg(feature = "map-foliage-precise")]
#[test]
fn precise_lineage_lifts_the_original_vertex_stage() {
    let s = stages();
    let p = s.precise_vertex().unwrap();
    assert!(p.receipt_records > 0 && !p.words.is_empty());
    println!("880 precise VS SPIR-V {} words payload {} receipt records {}", p.words.len(), p.payload_sha256, p.receipt_records);
    let inv = s.vertex_inventory().unwrap();
    let decls = declarations(&inv).unwrap();
    for d in &decls {
        println!("880 VS decl {:?} r{} {:?} cb{}", d.class, d.register, d.shape, d.cb_bytes);
    }
    let vs = s.prepare_diagnostics().vertex.err().unwrap();
    assert!(vs.contains("NotRepresentableInWgsl"), "{vs}");
}

#[test]
#[ignore = "requires D2R_MAP_FOLIAGE_OWNER and D2R_MAP_FOLIAGE_OUTPUT with installed storage or an isolated D2R_MAP_FIXTURE_ROOT fixture"]
fn genuine_streamed_window_foliage_candidate() -> std::result::Result<(), Box<dyn std::error::Error>> {
    use d2r_map::{
        authority::*,
        cache,
        encoded::{LocalResolver, Reference, VerifiedWorld, WindowValidator},
        streaming::Priority,
        streaming_runtime as rt,
    };
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::path::PathBuf;
    use std::{
        thread,
        time::{Duration, Instant},
    };
    type R<T> = std::result::Result<T, Box<dyn std::error::Error>>;
    fn read(p: impl AsRef<Path>) -> R<Value> {
        Ok(serde_json::from_slice(&std::fs::read(p)?)?)
    }
    fn fresh(p: &Path, v: &Value) -> R<()> {
        use std::io::Write;
        std::fs::create_dir_all(p.parent().unwrap())?;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(p)?;
        f.write_all(&serde_json::to_vec(v)?)?;
        Ok(())
    }
    fn reference(p: &Path) -> R<Value> {
        let b = std::fs::read(p)?;
        Ok(json!({"path":p.canonicalize()?,"bytes":b.len(),"sha256":format!("{:x}",Sha256::digest(&b))}))
    }
    let input = PathBuf::from(std::env::var_os("D2R_MAP_FOLIAGE_OWNER").ok_or("D2R_MAP_FOLIAGE_OWNER")?);
    let output = PathBuf::from(std::env::var_os("D2R_MAP_FOLIAGE_OUTPUT").ok_or("D2R_MAP_FOLIAGE_OUTPUT")?);
    // Only this diagnostic accepts an explicit fixture root. A configured install must open.
    let root = if std::env::var_os(d2r_assets::gamefiles::ENV).is_some() {
        d2r_assets::gamefiles::require().mirror().to_path_buf()
    } else {
        assert!(d2r_assets::gamefiles::active().is_none(), "run the source fixture in isolation");
        std::env::var_os("D2R_MAP_FIXTURE_ROOT")
            .or_else(|| option_env!("D2R_MAP_FIXTURE_ROOT").map(Into::into))
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .ok_or("set D2R_GAME_FILES or supply the isolated D2R_MAP_FIXTURE_ROOT fixture")?
    };
    assert!(!output.exists());
    std::fs::create_dir_all(&output)?;
    let started = Instant::now();
    let owner = read(&input)?;
    let mut active = owner["active"].clone();
    let base = read(active["runtimeStorage"]["manifest"]["path"].as_str().unwrap())?;
    let manifest = output.join("active/stream-manifest50.json");
    fresh(&manifest, &base)?;
    let mut transaction = read(active["runtimeStorage"]["transaction"]["path"].as_str().unwrap())?;
    active["runtimeStorage"]["manifest"] = reference(&manifest)?;
    transaction["files"]["manifest"] = active["runtimeStorage"]["manifest"].clone();
    let txn = output.join("active/transaction50.json");
    fresh(&txn, &transaction)?;
    active["runtimeStorage"]["transaction"] = reference(&txn)?;
    let mut resolver = LocalResolver;
    let world = VerifiedWorld::load(&mut resolver, &active, &Reference::parse(&owner["originalCatalog"])?)?;
    let domain = Domain::new();
    let store = SnapshotStore::new(domain.clone())?;
    let authority = Arc::new(Authority::from_snapshots(
        domain.clone(),
        parse_sha(active["logical"]["assemblySHA256"].as_str().unwrap())?,
        world.facts(),
    )?);
    let store_root = PathBuf::from(
        base["windows"].as_object().unwrap().values().next().unwrap()["inputs"][0]["storeRoot"].as_str().unwrap(),
    );
    let validator =
        WindowValidator::new(authority.source(), store, store_root, PathBuf::from(owner["inputRoot"].as_str().unwrap()), world)?;
    let baseline = validator.pin_base(&mut resolver)?;
    let config = cache::Config {
        directory: output.clone(),
        active,
        active_revision: owner["activeRevision"].as_u64().unwrap(),
        world_seed: 151,
    };
    let limits = rt::Limits { windows: 2, completed: 2, total_row_bytes: 1024 * 1024, source_fact_cache_bytes: 8 * 1024 * 1024 };
    let mut driver = rt::Driver::start(authority.clone(), validator, baseline, config, LocalResolver, true, limits)?;
    let key = base["windows"].as_object().unwrap().keys().next().unwrap().clone();
    driver.publish(1, vec![rt::RequestedWindow { key: key.clone(), row: base["windows"][&key].clone().into(), priority: Priority::Current }])?;
    let handoff = loop {
        if let Some(e) = driver.poll()? {
            match e {
                rt::Event::Prepared(h) => break h,
                rt::Event::Failed { error, .. } => return Err(error.into()),
                _ => {}
            }
        }
        if started.elapsed() > Duration::from_secs(90) {
            return Err("source preparation timeout".into());
        }
        thread::sleep(Duration::from_millis(1));
    };
    let prepared_at = started.elapsed();
    let inputs = handoff.inputs()?.clone();
    let programs = OriginalPrograms::load(&root)?;
    let recipe = SourceRecipe::build(inputs.clone(), programs.clone())?;
    let stages = OriginalStages::from_programs(&root, &programs)?;
    let derive_start = Instant::now();
    let candidate = Candidate::from_recipe(&recipe, stages.clone())?;
    let derive_time = derive_start.elapsed();
    let p = inputs.packet(1)?;
    assert_eq!(candidate.draws().len(), p.models().len());
    assert!(!candidate.draws().is_empty());
    // The 841 recipe lists the same Foliage draws.
    let recipe_foliage = recipe.draws().iter().filter(|d| d.family == crate::map_draw::Family::Foliage).count();
    assert_eq!(recipe_foliage, candidate.draws().len());
    for (i, d) in candidate.draws().iter().enumerate() {
        let m = &p.models()[i];
        assert_eq!(d.mesh, i + 1);
        assert_eq!(d.srvs.len(), SRV_SLOTS);
        assert_eq!((d.vertex_count, d.index_count), (m.vertex_count(), m.index_count()));
        let plan = candidate.pixel_caller_plan(i)?;
        assert_eq!(plan.bindings.len(), 35);
        assert!(plan.typed_null_projection_required);
        let mut destinations = BTreeSet::new();
        for b in &plan.bindings {
            assert_eq!(b.group, 1);
            assert!(destinations.insert((b.group, b.binding)));
            match &b.source {
                BindingSource::BankRoot { original, offset, bound_bytes } => {
                    assert_eq!(*bound_bytes as u64, ROOT_BYTES);
                    assert_eq!(*offset, u64::from(14 + b.register) * ROOT_BYTES);
                    assert!(original.shares_allocation(&d.bank)?);
                    assert_eq!(b.class, DeclClass::ConstantBuffer);
                }
                BindingSource::Srv(_) => assert_eq!(b.class, DeclClass::ShaderResource),
                BindingSource::HostSampler(s) => {
                    assert_eq!(b.class, DeclClass::Sampler);
                    assert_eq!(*s, HostSampler::for_register(b.register));
                }
            }
        }
        assert_eq!(d.geometry_sha256, m.geometry_sha256());
        assert!(d.vertices.shares_allocation(m.vertices())?);
        assert!(d.indices.shares_allocation(m.indices())?);
        assert!(d.bank.shares_allocation(m.constants())?);
        let mut original = [0; 64];
        m.constants().read_exact_at(0, &mut original)?;
        assert_eq!(d.world, original);
        for stage in 0..2 {
            for register in 0..14 {
                let mut original = [0; 1536];
                m.constants().read_exact_at(((stage * 14 + register) * 1536) as u64, &mut original)?;
                assert_eq!(candidate.bank_root(i, stage, register)?, original);
            }
        }
        let vs = candidate.bank_root(i, 0, 3)?;
        let ps = candidate.bank_root(i, 1, 3)?;
        candidate.require_current_cb3(i, &vs, &ps)?;
        let mut stale = ps;
        stale[80] ^= 1;
        assert!(candidate.require_current_cb3(i, &vs, &stale).is_err());
        for slot in GRID_SLOTS {
            assert!(matches!(d.srvs[64 + slot as usize], Srv::HostPointGrid { slot: s } if s == slot));
        }
        for binding in p.terrain().bindings().iter().chain(m.bindings()) {
            let src::BindingStage::VertexPixelMask(mask) = binding.stage() else { unreachable!() };
            for stage in 0..2 {
                if mask & (1 << stage) != 0 && !(stage == 1 && GRID_SLOTS.contains(&binding.slot())) {
                    let effective = m
                        .bindings()
                        .iter()
                        .rev()
                        .chain(p.terrain().bindings().iter().rev())
                        .find(|b| {
                            b.slot() == binding.slot()
                                && matches!(b.stage(), src::BindingStage::VertexPixelMask(m) if m & (1 << stage) != 0)
                        })
                        .unwrap();
                    let Srv::Texture { source, original_header } = &d.srvs[stage * 64 + binding.slot() as usize] else {
                        panic!("lost original texture")
                    };
                    assert!(Arc::ptr_eq(source, effective.texture()));
                    assert_eq!(*original_header, effective.header());
                }
            }
        }
    }
    // Step 2: host grid bytes, caller contracts, compiler seal frontier, current bank.
    let grid_bytes = candidate.grid().host_bytes()?;
    assert_eq!(grid_bytes.indices.len(), 1024);
    assert_eq!(grid_bytes.records.len() as u64, if p.point_count() == 0 { 48 } else { p.points().len() });
    let rows = SetterRows::load(&root)?;
    let frame = crate::standard_rock_component::AuthoredFrame {
        width: 1920,
        height: 1080,
        seconds: 0.0,
        view: identity16(),
        projection: identity16(),
    };
    let mut null_counts = BTreeSet::new();
    let mut mismatched = BTreeSet::new();
    let contract_start = Instant::now();
    for i in 0..candidate.draws().len() {
        let c = candidate.caller_contract(1, i, stages.pixel_inventory()?, &grid_bytes)?;
        assert_eq!(c.contract.resources.len(), 35);
        null_counts.insert(c.null_images.iter().map(|n| n.original_register.clone()).collect::<Vec<_>>());
        assert_eq!(c.zero_bindings.len(), c.null_images.len());
        mismatched.extend(c.mismatched_nulls.iter().copied());
        let bank = candidate.current_bank(i, &frame, &rows)?;
        assert_eq!(bank.len() as u64, BANK_BYTES);
        let mut vs = [0; 1536];
        vs.copy_from_slice(&bank[3 * 1536..4 * 1536]);
        let mut ps = [0; 1536];
        ps.copy_from_slice(&bank[17 * 1536..18 * 1536]);
        assert_eq!(vs[80..144], ps[80..144], "both stages carry the same current view");
    }
    let contract_time = contract_start.elapsed();
    // Per-frame CPU setter cost for every Foliage draw, and which roots change.
    let frame_start = Instant::now();
    let mut changed_roots = BTreeSet::new();
    for i in 0..candidate.draws().len() {
        let bank = candidate.current_bank(i, &frame, &rows)?;
        let mut original = vec![0; BANK_BYTES as usize];
        candidate.draws()[i].bank.read_exact_at(0, &mut original)?;
        for root in 0..28 {
            let r = root * 1536..(root + 1) * 1536;
            if bank[r.clone()] != original[r] {
                changed_roots.insert(root);
            }
        }
    }
    let frame_setter_time = frame_start.elapsed();
    // Off-frame-thread worker: exact against the full canonical setter.
    let rows_arc = Arc::new(SetterRows::load(&root)?);
    let mut worker_runs = Vec::new();
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    for threads in [1, 4, cores] {
        let worker = BankWorker::spawn(&candidate, rows_arc.clone(), &frame, threads)?;
        let mut times = Vec::new();
        let mut take_times = Vec::new();
        for ordinal in 1..=8u64 {
            let mut next = frame.clone();
            next.seconds = ordinal as f32 / 60.0;
            worker.request(ordinal, next.clone())?;
            let banks = worker.wait()?;
            let t = Instant::now();
            let roots = banks.draw_roots(banks.draws - 1).len();
            take_times.push(t.elapsed().as_secs_f64());
            assert_eq!(roots, FRAME_ROOT_BYTES);
            times.push(banks.compute.as_secs_f64());
            if ordinal == 8 {
                for i in 0..candidate.draws().len() {
                    let full = candidate.current_bank(i, &next, &rows)?;
                    for (k, root) in SETTER_ROOTS.iter().enumerate() {
                        assert_eq!(&banks.draw_roots(i)[k * 1536..(k + 1) * 1536], &full[root * 1536..(root + 1) * 1536]);
                    }
                }
            }
        }
        times.sort_by(f64::total_cmp);
        worker_runs.push(json!({"threads":threads,"compute_median_s":times[times.len()/2],"compute_max_s":times[times.len()-1],
            "frame_thread_take_max_s":take_times.iter().cloned().fold(0.0,f64::max)}));
    }
    let seal = candidate.caller_contract(1, 0, stages.pixel_inventory()?, &grid_bytes)?.seal().err().ok_or("Foliage profile unexpectedly sealed")?;
    // Step 3: original pair linkage through the controlled compiler path.
    let pair_start = Instant::now();
    #[cfg(not(feature = "map-foliage-precise"))]
    let pair = json!({"pair":"requires feature map-foliage-precise (compiler-883 lineage)","seconds":pair_start.elapsed().as_secs_f64()});
    #[cfg(feature = "map-foliage-precise")]
    let pair = match stages.vertex_inventory() {
        Ok(_) => {
            let a = candidate.prepare_pair(0, &grid_bytes, "dx12")?;
            if let Ok(g) = &a.prepared {
                let projected = g.fragment.resource_contract()?;
                let unread: Vec<u32> = projected.resources.iter()
                    .filter(|r| matches!(r.resource, shader::resource_contract::ResourceContractKind::UnreadDeclaration { .. }))
                    .map(|r| r.register).collect();
                println!("880 projected PS unread registers {unread:?}");
            }
            json!({"VS_null_images":a.vertex_contract.null_images.len(),"VS_resources":a.vertex_contract.contract.resources.len(),
                "PS_null_images":a.pixel_contract.null_images.len(),"seal":format!("{:?}",a.seal.err()),
                "prepared":match &a.prepared {Ok(g)=>json!({"vertex_payload":g.vertex.identity().payload_sha256.clone(),"fragment_payload":g.fragment.identity().payload_sha256.clone(),"linked_varyings":g.linkage.consumed.len(),"vertex_payload_kind":g.vertex.payload().kind(),"fragment_payload_kind":g.fragment.payload().kind()}),Err(e)=>json!(e)},
                "seconds":pair_start.elapsed().as_secs_f64()})
        }
        Err(e) => json!({"VS_inventory_refusal":e}),
    };
    println!("880 pair attempt {pair}");
    let grid = candidate.grid();
    assert_eq!(grid.point_count, p.point_count());
    assert_eq!(grid.records.len(), p.points().len());
    assert_eq!(grid.encoded_count, p.point_count() << 6);
    assert_eq!(grid.t8_elements(), p.points().len() / 16);
    let diagnostics = stages.prepare_diagnostics();
    assert!(Arc::ptr_eq(candidate.stages(), &stages));
    let vs_refusal = diagnostics.vertex.err().ok_or("precise original VS unexpectedly reached WGSL")?;
    let ps = diagnostics.pixel.as_ref().map(|p| (p.text.len(), p.sha256.clone())).map_err(Clone::clone);
    fresh(
        &output.join("PROOF.private.json"),
        &json!({"visibility":"private","publish":false,"draft":true,
            "genuine_foliage_draws":candidate.draws().len(),"point_count":grid.point_count,"source_extent":candidate.extent(),
            "all_bank_roots_verified":candidate.draws().len()*28,"original_vertices_indices_shared":true,
            "effective128_srv_slots_verified":true,"declared_PS_bindings_per_draw":35,
            "window_prepared_s":prepared_at.as_secs_f64(),"candidate_derive_s":derive_time.as_secs_f64(),
            "VS_frontier":vs_refusal,"PS_null_image_records_per_draw":null_counts,"PS_mismatched_null_registers":mismatched,
            "compiler_seal_refusal":seal,"per_frame_setter_all_draws_s":frame_setter_time.as_secs_f64(),"bank_worker":worker_runs,"frame_root_bytes_per_frame":candidate.draws().len()*FRAME_ROOT_BYTES,"setter_changed_roots":changed_roots,"pair_attempt":pair,"contract_and_current_bank_all_draws_s":contract_time.as_secs_f64(),
            "grid_padded_empty_records":grid_bytes.padded_empty_records,"PS_diagnostic":format!("{ps:?}"),
            "unresolved":candidate.unresolved(),"stage_pair_prepared":false,"GPU":false}),
    )?;
    println!("880 draws {} derive {:?} prepared {:?}", candidate.draws().len(), derive_time, prepared_at);
    driver.publish(2, vec![])?;
    assert!(candidate.check().is_err());
    assert!(candidate.bank_root(0, 0, 0).is_err());
    assert!(Candidate::derive(inputs, stages).is_err());
    drop(candidate);
    drop(recipe);
    drop(handoff);
    driver.shutdown()?;
    Ok(())
}

/// light1124 foliage20: the stride-20 Foliage VS (`vs_models_v` key 0) loads from the installed
/// container with the 3.3.93847 identity, and reads only constant buffers the raw24 bank already
/// carries for the key-1 VS (VS bank roots are `stage 0, root = register`).
#[test]
#[ignore = "requires the installed game (D2R_GAME_FILES, D2R_CASCLIB); CPU only"]
fn foliage20_vertex_program_reads_a_subset_of_the_raw24_bank() {
    d2r_assets::gamefiles::require();
    let vs20 = installed_vertex20().unwrap();
    assert_eq!(vs20.identity().dxbc_sha256, VS20_SHA);
    let g = d2r_assets::gamefiles::active().unwrap();
    let raw = g.read(crate::alpha_threshold::MODELS_VS_BIN).unwrap();
    let vs24 = crate::alpha_threshold::source(crate::alpha_threshold::MODELS_VS_BIN, &raw, 1, shader::Stage::Vertex).unwrap();
    assert_eq!(vs24.identity().dxbc_sha256, VS_SHA);
    let cbs = |s: &shader::SourceShader| -> Vec<(u32, u64)> {
        let inv = shader::inspect_source(s).unwrap();
        if std::env::var("D2R_F20_DUMP").is_ok() {
            println!("{}", serde_json::to_string_pretty(&inv.interface).unwrap());
        }
        let mut v: Vec<(u32, u64)> = declarations(&inv).unwrap().iter().filter(|d| d.class == DeclClass::ConstantBuffer).map(|d| (d.register, d.cb_bytes)).collect();
        v.sort();
        v
    };
    // Input registers: VS key 0 reads v0..v3 = the raw20 semantics 0..3 (position, normal,
    // tangent, uv); VS key 1 reads v0..v4 = the raw24 semantics (v3 = the colour row).
    let inputs = |s: &shader::SourceShader| -> Vec<(u64, u64)> {
        let inv = shader::inspect_source(s).unwrap();
        inv.interface["inputs"].as_array().unwrap().iter().map(|i| (i["provenance"]["d3d"]["register"].as_u64().unwrap(), i["value"]["width"].as_u64().unwrap())).collect()
    };
    assert_eq!(inputs(&vs20), [(0, 4), (1, 3), (2, 4), (3, 2)]);
    assert_eq!(inputs(&vs24), [(0, 4), (1, 3), (2, 4), (3, 4), (4, 2)]);
    assert_eq!(raw20_attributes().map(|a| a.semantic_index), [0, 1, 2, 3]);
    let (c20, c24) = (cbs(&vs20), cbs(&vs24));
    println!("vs20 cbs {c20:?}; vs24 cbs {c24:?}");
    assert_eq!(c20.iter().map(|c| c.0).collect::<Vec<_>>(), [0, 3]);
    for (r, n) in &c20 {
        assert!(c24.iter().any(|(r24, n24)| r24 == r && n <= n24), "VS20 b{r} ({n} B) outside the raw24 VS bank use {c24:?}");
        assert!(*r < 14 && *n <= ROOT_BYTES, "VS20 b{r} outside the 14 x 1536 B stage-0 bank");
    }
}
