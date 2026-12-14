//! Standard map translation CPU tests. Installed tests require D2R_GAME_FILES and the translator.
//! Only the ignored comparisons read stage14/15.spirv from D2R_STANDARD_TRANSLATE_STAGE_EXPORT.
use super::*;
use std::path::PathBuf;

fn installed() -> (Installed, Installed) {
    let g = d2r_assets::gamefiles::require();
    let r = |p: &'static str| Installed::from_container(p, g.read(p).unwrap_or_else(|e| panic!("{p}: {}", e.0))).unwrap();
    (r(VS_BIN), r(PS_BIN))
}

#[test]
fn contracts_cover_the_standard_namespace() {
    assert_eq!(vertex_contract().resources.len(), 2);
    assert_eq!(fragment_contract().resources.len(), 34);
}

#[cfg(feature = "map-traversal")]
#[test]
#[ignore = "requires the installed Standard pair and the matching translator"]
fn installed_act2_shadow_receiver_retains_original_depth_comparisons() {
    use crate::map_standard as standard;

    let (vs, ps) = installed();
    let [(_, vertex), (_, fragment)] = translate_standard(&vs, &ps, true).unwrap().files;
    let [(_, ordinary_vertex), (_, ordinary_fragment)] = translate(&vs, &ps).unwrap().files;
    assert_eq!(vertex, ordinary_vertex);
    let reflect = |bytes: &[u8], stage| {
        standard::reflect_stage(bytes, &compiler::sha256(bytes), bytes.len() as u64, stage).unwrap()
    };
    let vertex = reflect(&vertex, naga::ShaderStage::Vertex);
    let fragment = reflect(&fragment, naga::ShaderStage::Fragment);
    let ordinary = reflect(&ordinary_fragment, naga::ShaderStage::Fragment);
    standard::check_bindings(&vertex, &fragment, true).unwrap();
    standard::check_physical_set(&vertex, &ordinary).unwrap();
    assert!(standard::check_physical_set(&vertex, &fragment).is_err());
    assert!(standard::check_bindings(&vertex, &ordinary, true).is_err());
    assert_eq!(fragment.bindings.iter().filter(|r| ![71, 72, 99, 102].contains(&r.binding))
        .cloned().collect::<Vec<_>>(), ordinary.bindings);
    let operations = |binding| {
        let mut reads = [0, 0];
        let functions = fragment.module.functions.iter().map(|(_, f)| f)
            .chain(fragment.module.entry_points.iter().map(|entry| &entry.function));
        for function in functions {
            for (_, expr) in function.expressions.iter() {
                let naga::Expression::ImageSample { image, depth_ref, .. } = expr else { continue };
                let naga::Expression::GlobalVariable(global) = function.expressions[*image] else { continue };
                if fragment.module.global_variables[global].binding.as_ref()
                    .is_some_and(|r| r.group == 1 && r.binding == binding)
                {
                    reads[usize::from(depth_ref.is_some())] += 1;
                }
            }
        }
        reads
    };
    assert_eq!(operations(71), [10, 40]);
    assert_eq!(operations(72), [0, 4]);
}

/// receives_decals: the decal receiver is the shadow receiver plus t30..t32 (62..64) as float 2D arrays,
/// read by exactly the source's 1 / 1 / 6 gradient samples; the vertex stage and every other binding are unchanged.
#[cfg(feature = "map-traversal")]
#[test]
#[ignore = "requires the installed Standard pair and the matching translator"]
fn installed_decal_receiver_reads_the_three_decal_arrays() {
    use crate::map_standard as standard;

    let (vs, ps) = installed();
    let [(_, vertex), (_, fragment)] = translate_variant(&vs, &ps, StandardVariant::Decal).unwrap().files;
    let [(_, shadow_vertex), (_, shadow_fragment)] = translate_standard(&vs, &ps, true).unwrap().files;
    assert_eq!(vertex, shadow_vertex);
    let reflect = |bytes: &[u8], stage| standard::reflect_stage(bytes, &compiler::sha256(bytes), bytes.len() as u64, stage).unwrap();
    let vertex = reflect(&vertex, naga::ShaderStage::Vertex);
    let fragment = reflect(&fragment, naga::ShaderStage::Fragment);
    let shadow = reflect(&shadow_fragment, naga::ShaderStage::Fragment);
    standard::check_bindings_variant(&vertex, &fragment, true, true).unwrap();
    assert!(standard::check_bindings(&vertex, &fragment, true).is_err(), "the shadow check refuses the decal arrays");
    assert!(standard::check_bindings_variant(&vertex, &shadow, true, true).is_err(), "the decal check needs the arrays");
    assert_eq!(fragment.bindings.iter().filter(|r| !(62..=64).contains(&r.binding)).cloned().collect::<Vec<_>>(), shadow.bindings);
    assert!((62..=64).all(|b| fragment.bindings.iter().any(|r| r.binding == b && r.kind == standard::BindingKind::TextureArray)));
    let samples = |binding| {
        let mut n = 0;
        for function in fragment.module.functions.iter().map(|(_, f)| f).chain(fragment.module.entry_points.iter().map(|e| &e.function)) {
            for (_, expr) in function.expressions.iter() {
                let naga::Expression::ImageSample { image, depth_ref: None, .. } = expr else { continue };
                let naga::Expression::GlobalVariable(global) = function.expressions[*image] else { continue };
                n += usize::from(fragment.module.global_variables[global].binding.as_ref().is_some_and(|r| r.group == 1 && r.binding == binding));
            }
        }
        n
    };
    assert_eq!([samples(62), samples(63), samples(64)], [1, 1, 6]);
    // Evidence dump of the decal loop (box test, fades): the translated PS as WGSL.
    if let Some(out) = std::env::var_os("D2R_STANDARD_WGSL_OUT") {
        let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&fragment.module).unwrap();
        std::fs::write(out, naga::back::wgsl::write_string(&fragment.module, &info, naga::back::wgsl::WriterFlags::empty()).unwrap()).unwrap();
    }
}

#[test]
fn decal_contract_arrays_t30_to_t32_only() {
    let c = fragment_contract_variant(StandardVariant::Decal);
    assert_eq!(c.resources.len(), 34);
    for r in &c.resources {
        if let K::Texture { arrayed, sample, .. } = &r.resource {
            assert_eq!(*arrayed, matches!(r.register, 30..=32 | 39 | 40), "t{}", r.register);
            assert_eq!(sample == "depth", matches!(r.register, 39 | 40), "t{}", r.register);
        }
    }
    assert_eq!(fragment_contract_variant(StandardVariant::Typed), fragment_contract());
}

#[test]
fn installed_translation_produces_standard_stages() {
    let (vs, ps) = installed();
    println!("STANDARD_SOURCE vs {} offset {} ({} B) ps {} offset {} ({} B) notes {:?}", compiler::sha256(vs.dxbc()), vs.offset, vs.len, compiler::sha256(ps.dxbc()), ps.offset, ps.len, version_notes(&vs, &ps));
    let t0 = std::time::Instant::now();
    let s = translate(&vs, &ps).unwrap();
    println!("STANDARD_TRANSLATE_MS {:.0}", t0.elapsed().as_secs_f64() * 1e3);
    for (name, bytes) in &s.files {
        assert!(bytes.len() >= 20 && bytes.len() % 4 == 0, "{name}: SPIR-V header and whole words");
        assert_eq!(&bytes[..4], &0x0723_0203u32.to_le_bytes(), "{name}: SPIR-V magic");
    }
    #[cfg(feature = "map-traversal")]
    {
        use crate::map_standard as standard;
        let reflect = |bytes: &[u8], stage| {
            standard::reflect_stage(bytes, &compiler::sha256(bytes), bytes.len() as u64, stage).unwrap()
        };
        let vertex = reflect(&s.files[0].1, naga::ShaderStage::Vertex);
        let fragment = reflect(&s.files[1].1, naga::ShaderStage::Fragment);
        standard::check_physical_set(&vertex, &fragment).unwrap();
    }
    if let Some(out) = std::env::var_os("D2R_GRASS_TRANSLATE_OUT").map(PathBuf::from) {
        std::fs::create_dir_all(&out).unwrap();
        for (name, bytes) in &s.files {
            std::fs::write(out.join(name), bytes).unwrap();
        }
    }
}

fn stage_export_dir() -> PathBuf {
    std::env::var_os("D2R_STANDARD_TRANSLATE_STAGE_EXPORT").filter(|p| !p.is_empty()).map(PathBuf::from)
        .expect("set D2R_STANDARD_TRANSLATE_STAGE_EXPORT to the directory containing stage14.spirv and stage15.spirv")
}

/// The R2 carrier encoding (CARRIER_RULE870, commit 15de8022 "naga: R2 carrier rule") written back
/// in the pre-R2 form, and nothing else: `OpDecorate id FPFastMathMode 0x7` -> `OpDecorate id
/// NoContraction`; the `OpExecutionModeId FPFastMathDefault` instructions and the `OpConstant`
/// each names as its mask are removed (each such constant must be the highest id, which then
/// leaves the bound). Returns the rewritten words and the number of each change.
fn undo_r2_carrier(words: &[u32]) -> (Vec<u32>, usize, usize) {
    const DECORATE: u32 = 71;
    const EXECUTION_MODE_ID: u32 = 331;
    const CONSTANT: u32 = 43;
    const FP_FAST_MATH_MODE: u32 = 40;
    const NO_CONTRACTION: u32 = 42;
    const FP_FAST_MATH_DEFAULT: u32 = 6028;
    let mut insts = vec![];
    let mut i = 5;
    while i < words.len() {
        let n = (words[i] >> 16) as usize;
        assert!(n > 0 && i + n <= words.len(), "SPIR-V instruction stream");
        insts.push(words[i..i + n].to_vec());
        i += n;
    }
    let masks: Vec<u32> = insts.iter().filter(|w| w[0] & 0xffff == EXECUTION_MODE_ID && w[2] == FP_FAST_MATH_DEFAULT).map(|w| w[4]).collect();
    let mut bound = words[3];
    let mut decorations = 0;
    let mut out = words[..5].to_vec();
    for w in &insts {
        let op = w[0] & 0xffff;
        if op == EXECUTION_MODE_ID && w[2] == FP_FAST_MATH_DEFAULT {
            continue;
        }
        if op == CONSTANT && masks.contains(&w[2]) {
            assert_eq!(w[2] + 1, bound, "FPFastMathDefault mask constant is the highest id");
            bound -= 1;
            continue;
        }
        if op == DECORATE && w.len() == 4 && w[2] == FP_FAST_MATH_MODE && w[3] == 7 {
            decorations += 1;
            out.extend([(3 << 16) | DECORATE, w[1], NO_CONTRACTION]);
            continue;
        }
        out.extend_from_slice(w);
    }
    out[3] = bound;
    (out, masks.len(), decorations)
}
fn le_words(b: &[u8]) -> Vec<u32> {
    assert_eq!(b.len() % 4, 0, "SPIR-V word alignment");
    b.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

#[test]
fn r2_carrier_undo_is_exact_on_a_synthetic_module() {
    // header(bound 9) | OpDecorate %5 FPFastMathMode 7 | OpExecutionModeId %1 FPFastMathDefault %2 %8 | OpConstant %2 %8 0x7000F
    let r2 = [0x0723_0203, 0x0001_0600, 0, 9, 0, (4 << 16) | 71, 5, 40, 7, (5 << 16) | 331, 1, 6028, 2, 8, (4 << 16) | 43, 2, 8, 0x7000F];
    let pre = [0x0723_0203, 0x0001_0600, 0, 8, 0, (3 << 16) | 71, 5, 42];
    assert_eq!(undo_r2_carrier(&r2), (pre.to_vec(), 1, 1));
    // Any other difference is not undone.
    let other = [0x0723_0203, 0x0001_0600, 0, 9, 0, (4 << 16) | 71, 5, 40, 3];
    assert_eq!(undo_r2_carrier(&other).0, other.to_vec());
}

/// Only the vertex precision controls may differ from the exported words.
#[test]
#[ignore = "requires reference SPIR-V stages in D2R_STANDARD_TRANSLATE_STAGE_EXPORT"]
fn installed_translation_differs_from_stage_export_only_by_the_r2_carrier_encoding() {
    let dir = stage_export_dir();
    let (vs, ps) = installed();
    let s = translate(&vs, &ps).unwrap();
    let stage14 = std::fs::read(dir.join("stage14.spirv")).unwrap();
    let stage15 = std::fs::read(dir.join("stage15.spirv")).unwrap();
    let mut same = 0;
    for ((name, bytes), (reference, r)) in s.files.iter().zip([("stage14.spirv", &stage14), ("stage15.spirv", &stage15)]) {
        let eq = r == bytes;
        same += eq as usize;
        let first = bytes.iter().zip(r).position(|(a, b)| a != b);
        println!("STANDARD {name}: translated {} ({} B) {reference} {} ({} B) identical={eq} first_difference={first:?}", compiler::sha256(bytes), bytes.len(), compiler::sha256(r), r.len());
    }
    println!("STANDARD_IDENTICAL {same}/2");
    assert!(s.files[1].1 == stage15, "Standard PS words equal stage15");
    let (undone, modes, decorations) = undo_r2_carrier(&le_words(&s.files[0].1));
    println!("STANDARD_R2_CLASS vs: FPFastMathDefault modes {modes}, FPFastMathMode->NoContraction {decorations}, identical_after_undo={}", undone == le_words(&stage14));
    assert!(undone == le_words(&stage14), "Standard VS words equal stage14 after undoing the R2 carrier encoding only");
}

/// The module's debug text without source byte offsets (`Span { start, end }`): the spans name
/// positions in the SPIR-V words, which the longer R2 instructions shift; they are not program content.
fn without_spans(debug: &str) -> String {
    let mut out = String::with_capacity(debug.len());
    let mut rest = debug;
    while let Some(i) = rest.find("Span { start: ") {
        out.push_str(&rest[..i]);
        out.push_str("Span");
        let tail = &rest[i..];
        let end = tail.find('}').expect("Span debug text");
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}
/// The viewer's DX12 route hands wgpu the naga module that `map_standard::reflect_stage`
/// parses from the words (the Vulkan route passes the words through). Equal modules mean the
/// same program reaches the DX12 backend, whatever the SPIR-V encoding of the precision controls.
#[cfg(feature = "map-traversal")]
#[test]
#[ignore = "requires reference SPIR-V stages in D2R_STANDARD_TRANSLATE_STAGE_EXPORT"]
fn installed_translation_reaches_the_dx12_route_as_the_stage_export_module() {
    use crate::map_standard::reflect_stage;
    let dir = stage_export_dir();
    let (vs, ps) = installed();
    let s = translate(&vs, &ps).unwrap();
    for ((_, bytes), (reference, stage)) in s.files.iter().zip([("stage14.spirv", naga::ShaderStage::Vertex), ("stage15.spirv", naga::ShaderStage::Fragment)]) {
        let r = std::fs::read(dir.join(reference)).unwrap();
        let reflect = |b: &[u8]| reflect_stage(b, &compiler::sha256(b), b.len() as u64, stage).unwrap();
        let (a, b) = (reflect(bytes), reflect(&r));
        let (da, db) = (without_spans(&format!("{:?}", a.module)), without_spans(&format!("{:?}", b.module)));
        let first = da.bytes().zip(db.bytes()).position(|(x, y)| x != y);
        println!("STANDARD_DX12_MODULE {reference}: naga module equal={} bindings equal={} locations equal={} first_difference={first:?}{}", da == db, a.bindings == b.bindings, a.locations == b.locations,
            first.map(|i| format!(" translated `{}` export `{}`", &da[i.saturating_sub(80)..(i + 80).min(da.len())], &db[i.saturating_sub(80)..(i + 80).min(db.len())])).unwrap_or_default());
        assert!(da == db, "{reference}: the DX12 route receives the same naga module");
    }
}

/// The preparer run through a real cache gives the `translate` words, and a second
/// `ensure` is a cache hit with the same bytes.
#[test]
fn preparer_outputs_equal_translate() {
    use d2r_assets::prepared::{Cache, InstalledGame, Mode, Preparer};
    let (vs, ps) = installed();
    let s = translate(&vs, &ps).unwrap();
    let dir = std::env::temp_dir().join(format!("standard-prep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = Cache::open(&dir, Mode::On).unwrap();
    let e = cache.ensure(&StandardSpirvPreparer, &InstalledGame).unwrap();
    for (name, bytes) in &s.files {
        assert!(&e.read(name).unwrap() == bytes, "{name}: prepared bytes equal translate()");
    }
    let again = cache.ensure(&StandardSpirvPreparer, &InstalledGame).unwrap();
    assert_eq!(again.digest(), e.digest(), "cache hit");
    println!("STANDARD_PREPARED kind {} digest {}", StandardSpirvPreparer.kind(), e.digest());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The fade rows bind the Standard windows of every map variant: the weighted request is request 0
/// with ALPHA_BLEND = 1 (the container's own resolver), its VS bindings equal the variant's, every weighted PS binding
/// is a binding of the variant's PS (bound from the draw's group 1), it writes RT0 + RT1, and the dither pair stays in
/// the map binding rule with RAW20 vertex inputs.
#[cfg(feature = "map-traversal")]
#[test]
#[ignore = "requires the installed Standard, vs_models_shadows_v and ps_ghost_depth_dither_p containers and the matching translator"]
fn installed_roof_ghost_rows_bind_the_standard_windows() {
    use crate::map_standard::{BindingKind, Reflected};
    let g = d2r_assets::gamefiles::require();
    let ps = g.read(PS_BIN).unwrap();
    let meta = d2r_assets::shader_container::ShaderResource::parse(&ps).unwrap();
    let key = weighted_key(&ps).unwrap();
    let mult = meta.symbols.iter().find(|s| s.name == "ALPHA_BLEND").unwrap().multiplier;
    println!("roof-ghost weighted request ps_models_p#{key} (ALPHA_BLEND multiplier {mult}, opaque request {PERMUTATION})");
    assert_eq!(key, PERMUTATION + mult);
    let same = |a: &Reflected, b: &Reflected| a.binding == b.binding && match (&a.kind, &b.kind) {
        (BindingKind::Uniform { size: x }, BindingKind::Uniform { size: y }) => *x <= 1536 && *y <= 1536,
        (x, y) => x == y,
    };
    let mut failures = vec![];
    for variant in [StandardVariant::Typed, StandardVariant::Shadow, StandardVariant::Decal] {
        let (w, k) = match weighted_program(variant) {
            Ok(x) => x,
            Err(e) => {
                failures.push(format!("{variant:?}: weighted program: {e}"));
                continue;
            }
        };
        assert_eq!(k, key);
        let base = match variant {
            StandardVariant::Typed => map_program(),
            StandardVariant::Shadow => shadow_receiver_program(),
            StandardVariant::Decal => decal_receiver_program(),
        }
        .unwrap();
        if w.vertex.bindings != base.vertex.bindings {
            failures.push(format!("{variant:?}: VS bindings {:?} != {:?}", w.vertex.bindings, base.vertex.bindings));
        }
        let outside: Vec<_> = w.fragment.bindings.iter().filter(|r| !base.fragment.bindings.iter().any(|b| same(r, b))).collect();
        println!("roof-ghost {variant:?}: weighted PS {} bindings, opaque PS {}, outside {:?}", w.fragment.bindings.len(), base.fragment.bindings.len(), outside);
        if !outside.is_empty() {
            failures.push(format!("{variant:?}: weighted PS bindings outside the opaque group 1: {outside:?}"));
        }
        let entry = &w.fragment.module.entry_points[0];
        let outputs = match entry.function.result.as_ref().map(|r| &w.fragment.module.types[r.ty].inner) {
            Some(naga::TypeInner::Struct { members, .. }) => members.iter().filter(|m| matches!(m.binding, Some(naga::Binding::Location { .. }))).count(),
            Some(_) => 1,
            None => 0,
        };
        if outputs != 2 {
            failures.push(format!("{variant:?}: weighted PS writes {outputs} colour targets, not RT0 + RT1"));
        }
    }
    let (dv, dp, receipt) = match dither_pair() {
        Ok(x) => x,
        Err(e) => panic!("dither pair: {e}; earlier failures: {failures:#?}"),
    };
    println!("roof-ghost dither pair {receipt}");
    println!("roof-ghost dither VS bindings {:?} locations {:?}", dv.bindings, dv.locations);
    println!("roof-ghost dither PS bindings {:?}", dp.bindings);
    for r in &dv.bindings {
        if !(r.group == 0 && matches!(r.binding, 0 | 3 | 127)) {
            failures.push(format!("dither VS binding outside the map rule: {r:?}"));
        }
    }
    for r in &dp.bindings {
        let ok = r.group == 1 && match (&r.kind, r.binding) {
            (BindingKind::Uniform { size }, 0..=4 | 6 | 10) => *size <= 1536,
            (BindingKind::Texture { cube: false }, 32..=95) => true,
            (BindingKind::Sampler, 96..=111) => true,
            _ => false,
        };
        if !ok {
            failures.push(format!("dither PS binding outside the map rule: {r:?}"));
        }
    }
    if dv.locations.is_empty() || dv.locations.iter().any(|l| *l as usize >= crate::map_standard::RAW20.len()) {
        failures.push(format!("dither VS inputs {:?} outside RAW20", dv.locations));
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
