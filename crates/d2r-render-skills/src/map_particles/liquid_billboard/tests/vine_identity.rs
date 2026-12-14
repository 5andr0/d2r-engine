//! Read-only comparison. Never instantiate an effect, translate shaders or admit a draw.
use super::{FEATURES, PS_PATH, VS_PATH, vine_pod::DEATH};
use d2r_assets::{gamefiles, prepared::sha256_hex as sha, shader_container::ShaderResource};
use d2r_particles::pvm::{EffectProgram, asset::Model, capture};
use std::collections::BTreeMap;

fn original(path: &str) -> Vec<u8> {
    let game = gamefiles::require();
    let bytes = game.read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert!(game.holds_bytes(path, &bytes), "catalogue mismatch {path}");
    println!("VINE_ID file={path} size={} key={:?} sha={}", bytes.len(), game.content_key(path), sha(&bytes));
    bytes
}

#[test]
#[ignore = "installed source metadata only, never a renderer admission"]
fn installed_vine_source_metadata() {
    assert!(!gamefiles::mirror_enabled(), "requires direct installed CASC");
    let bytes = original(DEATH);
    let model = Model::read(&bytes).unwrap();
    println!("VINE_ID version={:?} revision={} objects={}", model.version, model.revision, model.objects.len());
    // Report all caches before binding. Packed string offsets can differ while decoded text agrees.
    for obj in &model.objects {
        println!("VINE_ID object={} kind={} fields={}", obj.uid, obj.kind, obj.fields.len());
        for f in &obj.fields {
            println!("VINE_ID field={} {} {} len={} raw={} text={}", obj.uid, f.name, f.kind,
                f.bytes.len(), sha(&f.bytes), sha(format!("{:?}", (&f.string, &f.strings)).as_bytes()));
        }
    }
    let effect = model.objects.iter().find(|o| o.kind == "CParticleEffect").unwrap();
    let direct = effect.link("LayerGraphCompileCache");
    let graphs: Vec<_> = effect.links("LayerGraphCompileCaches").into_iter()
        .filter_map(|u| model.object(u)).filter(|o| o.kind == "CLayerGraphCompileCache").collect();
    let selected = match direct {
        Some(id) => model.object(id).unwrap(),
        None => graphs.iter().copied().find(|o| o.string("BuildVersionName") == "PC")
            .or_else(|| graphs.first().copied()).unwrap(),
    };
    println!("VINE_ID direct={direct:?} selected={} build={:?} layers={:?} events={:?}",
        selected.uid, selected.string("BuildVersionName"), selected.links("LayerSlots"), selected.links("EventSlots"));

    // Static decode and slot resolution only. No VM state, ticks or material loader.
    let p = EffectProgram::bind(&bytes).unwrap();
    println!("VINE_ID routes={:?} seed={:?} prewarm={:?}/{:?} unresolved={:?} stubs={:?} probe={:?}",
        p.routes, p.child_rsm, p.max_tick_delta, p.max_tick_count, p.unresolved_functions,
        p.reference_stubs, p.probe_host_functions);
    for (i, l) in p.layers.iter().enumerate() {
        println!("VINE_ID layer={i} uid={} bound={} defaults={:?} renderers={:?}",
            l.source_uid, sha(format!("{l:?}").as_bytes()), l.attribute_defaults, l.renderers);
        for (n, s) in l.scopes().iter().enumerate() {
            println!("VINE_ID layer={i} scope={n} code={} constants={} externals={} functions={}",
                sha(format!("{:?}", s.instructions).as_bytes()), sha(&s.constants),
                sha(format!("{:?}", s.externals).as_bytes()), sha(format!("{:?}", s.functions).as_bytes()));
        }
    }
    let plans = capture::plan(&p).unwrap();
    let mut liquids = Vec::new();
    let mut differences = Vec::new();
    if direct.is_none() && selected.string("BuildVersionName") != "PC" {
        differences.push(String::from("non-PC fallback graph"));
    }
    for (i, l) in p.layers.iter().enumerate() {
        let cache = model.objects.iter().find(|o| o.uid_is(&l.source_uid)).unwrap();
        let fields = cache.links("Fields");
        for (j, id) in cache.links("Renderers").into_iter().enumerate() {
            let renderer = model.object(id).unwrap();
            let family = renderer.string("FeatureSetPath");
            println!("VINE_ID layer={i} renderer={j} family={family:?}");
            if family != "vfx/materials/Diablo_Liquid.pkma" { continue; }
            liquids.push((i, j));
            let inputs = &plans[i].inputs;
            if inputs.iter().filter(|v| v.renderer == j && v.name == "General.DrawResolution").count() != 1 {
                differences.push(format!("L{i}/{j} missing or duplicate draw resolution"));
            }
            if matches!(i, 8 | 9) {
                for (semantic, name, ty) in [
                    (115, "AlphaRemap.AlphaCursor", 32),
                    (116, "AlphaRemap.DissolveUVScaleAndOffset", 34),
                ] {
                    if inputs.iter().filter(|v| v.renderer == j && v.name == name && v.semantic == semantic
                        && v.native_type == ty && v.slot.is_some()).count() != 1 {
                        differences.push(format!("L{i}/{j} {name} binding"));
                    }
                }
            }
            for input in plans[i].inputs.iter().filter(|v| v.renderer == j) {
                let field = model.object(fields[input.storage as usize]).unwrap();
                let flags = field.uint("FieldFlags");
                let slot = field.int("FieldConstantSlot");
                let present = field.field("FieldConstantSlot").is_some();
                println!("VINE_ID L{i}/{j} input={input:?} uid={} size={:?} flags={flags:?} slot_present={present} slot={slot:?} range={:?}",
                    field.uid, field.uint("FieldStorageSize"), field.int("FieldRangeSlot"));
                if input.name == "General.DrawResolution" {
                    let bank = match (i, flags, present, slot) {
                        (8 | 9, Some(5), false, None) => Some(0usize),
                        (13, Some(5), true, Some(2)) => Some(2),
                        _ => None,
                    };
                    let words = bank.and_then(|k| cache.bytes("ConstantData").get(4 + 32*k..36 + 32*k))
                        .map(|data| data.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect::<Vec<_>>());
                    println!("VINE_ID L{i}/{j} draw_bank={bank:?} stored={words:?}");
                    if words.as_deref() != Some(&[0u32; 8][..]) || input.native_type != 25 {
                        differences.push(format!("L{i}/{j} draw resolution"));
                    }
                }
            }
            let mut props = BTreeMap::new();
            for uid in renderer.links("Properties") {
                let prop = model.object(uid).unwrap();
                let name = prop.string("PropertyName");
                let path = prop.string("PropertyValueStr");
                let raw = prop.bytes("PropertyValueNumeric");
                let words: Vec<_> = raw.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
                println!("VINE_ID L{i}/{j} property={name:?} value={path:?} words={words:?}");
                if props.insert(name, words.first().copied().unwrap_or(0)).is_some() {
                    differences.push(format!("L{i}/{j} duplicate {name}"));
                }
                if path.starts_with("data/hd/") && path.ends_with(".texture") {
                    let tex = d2r_assets::texture::read_texture(&original(path)).unwrap();
                    println!("VINE_ID L{i}/{j} texture={name} format={} mips={}", tex.source_view_format().unwrap().dxgi_format(), tex.mips.len());
                }
            }
            let word = |name: &str| props.get(name).copied().unwrap_or(0);
            let on: Vec<_> = FEATURES.into_iter().filter_map(|(name, sym)| (word(name) != 0).then_some(sym)).collect();
            println!("VINE_ID L{i}/{j} request={on:?}");
            let spray = matches!(i, 8 | 9);
            if word("GeometryBillboard") == 0 || word("Transparent.Type") != 2 || word("BackfaceCulling") != 0
                || word("General.EnableSize2D") != 0 || word("General.BillboardingMode") != (if spray { 5 } else { 3 })
                || (spray && (on != ["UV_DISTORTION", "ALPHA_REMAP"] || word("AlphaRemap.Dissolve") == 0 || word("AlphaRemap.Sample") != 0))
                || (!spray && !on.is_empty()) {
                differences.push(format!("L{i}/{j} request"));
            }
            for (path, expected) in [
                (VS_PATH, "2800ccefd5ddf98cb24a2becdfc2931f11b23437905334f4699b0fed992f412f"),
                (PS_PATH, "554917329a0cb9b2be24196f3a9916291977cf1c7f4bd0585ce6d7009ef6aa06"),
            ] {
                let data = original(path);
                let resource = ShaderResource::parse(&data).unwrap();
                for sym in &on {
                    assert!(resource.symbols.iter().any(|s| s.name.as_str() == *sym), "{path} missing {sym}");
                }
                let opts: Vec<_> = resource.symbols.iter().map(|s| {
                    let name = s.name.as_str();
                    (name, if on.contains(&name) { "1" } else { "0" })
                }).collect();
                let key = resource.key(&opts).unwrap();
                let code = resource.dxbc(key).unwrap();
                let hash = sha(code);
                println!("VINE_ID L{i}/{j} shader={path} key={key} length={} sha={hash}", code.len());
                if spray && hash != expected { differences.push(format!("L{i}/{j} {path}")); }
            }
        }
    }
    println!("VINE_ID metadata_only=true liquids={liquids:?} differences={differences:?}");
    assert_eq!(liquids, [(8, 0), (9, 0), (13, 0)]);
    assert!(differences.is_empty(), "{differences:?}");
}
