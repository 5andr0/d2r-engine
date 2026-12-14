//! Source parameters only. Field order and numeric representation are not a GPU ABI.
use d2r_assets::{gamefiles::{self, GameFiles}, prepared::sha256_hex, shader_container::ShaderResource, texture};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;
use serde_json::Value;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Fresnel {
    pub hand_fresnel_gradient_cursor: f64,
    pub hand_fresnel_u_scroll_step: f64,
    pub hand_fresnel_v_scroll_step: f64,
    pub hand_fresnel_power: f64,
    pub hand_fresnel_alpha: f64,
    pub hand_noise_base_contribution: f64,
    pub hand_noise_blend_contribution: f64,
    #[serde(rename = "handUVScaleX")]
    pub hand_uv_scale_x: f64,
    #[serde(rename = "handUVScaleY")]
    pub hand_uv_scale_y: f64,
    pub weapon_fresnel_gradient_cursor: f64,
    pub weapon_fresnel_u_scroll_step: f64,
    pub weapon_fresnel_v_scroll_step: f64,
    pub weapon_fresnel_power: f64,
    pub weapon_fresnel_alpha: f64,
    pub weapon_noise_base_contribution: f64,
    pub weapon_noise_blend_contribution: f64,
    #[serde(rename = "weaponUVScaleX")]
    pub weapon_uv_scale_x: f64,
    #[serde(rename = "weaponUVScaleY")]
    pub weapon_uv_scale_y: f64,
    pub vertical_cursor_step: f64,
    pub mirrored_weapon_starting_strength: f64,
    pub is_on_arm: bool,
    pub is_on_weapon: bool,
    pub is_on_mirrored_weapon: bool,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Outline {
    pub hand_outline_gradient_cursor: f64,
    pub hand_outline_u_scroll_step: f64,
    pub hand_outline_v_scroll_step: f64,
    pub hand_outline_intensity: f64,
    pub hand_noise_base_contribution: f64,
    pub hand_noise_blend_contribution: f64,
    pub weapon_outline_gradient_cursor: f64,
    pub weapon_outline_u_scroll_step: f64,
    pub weapon_outline_v_scroll_step: f64,
    pub weapon_outline_intensity: f64,
    pub weapon_noise_base_contribution: f64,
    pub weapon_noise_blend_contribution: f64,
    pub vertical_cursor_step: f64,
    pub horizontal_cursor_offset: f64,
    pub mirrored_weapon_starting_strength: f64,
    pub is_on_arm: bool,
    pub is_on_weapon: bool,
    pub is_on_mirrored_weapon: bool,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelEffects {
    pub fresnel_effect_settings: Fresnel,
    pub outline_effect_settings: Outline,
    #[serde(rename = "GradientRemap")]
    pub gradient_remap: String,
    #[serde(rename = "NoiseBase")]
    pub noise_base: String,
    #[serde(rename = "NoiseBlend")]
    pub noise_blend: String,
    #[serde(rename = "WarlockEffectGradient")]
    pub warlock_effect_gradient: String,
    #[serde(rename = "WarlockEffectMaskHand")]
    pub warlock_effect_mask_hand: String,
    #[serde(rename = "WarlockEffectMaskGlove")]
    pub warlock_effect_mask_glove: String,
}

pub fn decode(unit: &Value) -> Result<Option<ModelEffects>, String> {
    let entities = unit["entities"].as_array().ok_or("missing entities")?;
    let mut rows = entities.iter()
        .filter_map(|entity| entity["components"].as_array())
        .flatten()
        .filter(|row| row["type"] == "WarlockEffectsDefinitionComponent");
    let Some(row) = rows.next() else {
        return Ok(None);
    };
    if rows.next().is_some() {
        return Err("ambiguous Warlock model effects".into());
    }
    if row["fresnelEffectSettings"]["type"] != "FresnelModelEffectParameters"
        || row["outlineEffectSettings"]["type"] != "OutlineModelEffectParameters"
    {
        return Err("unexpected model effect parameter type".into());
    }
    let effects: ModelEffects = serde_json::from_value(row.clone()).map_err(|e| e.to_string())?;
    for path in [
        &effects.gradient_remap,
        &effects.noise_base,
        &effects.noise_blend,
        &effects.warlock_effect_gradient,
        &effects.warlock_effect_mask_hand,
        &effects.warlock_effect_mask_glove,
    ] {
        if !path.starts_with("data/") || !path.ends_with(".texture") {
            return Err("invalid model effect texture reference".into());
        }
    }
    Ok(Some(effects))
}


fn installed(game: &GameFiles, path: &str) -> Vec<u8> {
    let bytes = game.read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert!(game.holds_bytes(path, &bytes), "catalogue mismatch for {path}");
    println!("MODEL_META {}", json!({"file":path,"bytes":bytes.len(),"sha256":sha256_hex(&bytes),
                                      "content_key":game.content_key(path)}));
    bytes
}

// As in packaging/bloom_tests, collect only simple texture, sampler and CB
// declarations. Never label an instruction as a material binding or a sample.
fn declarations(dxbc: &[u8]) -> Value {
    let word = |p: usize| u32::from_le_bytes(dxbc[p..p+4].try_into().unwrap()) as usize;
    assert_eq!(&dxbc[..4], b"DXBC");
    assert_eq!(word(24), dxbc.len());
    let count = word(28);
    assert!(count <= (dxbc.len()-32)/4);
    let mut chunks = Vec::new();
    let mut program = None;
    for n in 0..count {
        let start = word(32+4*n);
        let tag = &dxbc[start..start+4];
        let payload = &dxbc[start+8..start+8+word(start+4)];
        chunks.push(String::from_utf8_lossy(tag).into_owned());
        if matches!(tag, b"SHEX" | b"SHDR") {
            assert!(program.replace(payload).is_none());
        }
    }
    let Some(program) = program else {
        return json!({"chunks":chunks,"unsupported":"no SHEX/SHDR"});
    };
    assert_eq!(program.len()%4, 0);
    let w: Vec<u32> = program.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    assert_eq!(w[1] as usize, w.len());
    if w[0] & 0xff != 0x50 {
        return json!({"chunks":chunks,"version":w[0],"unsupported":"expected SM5.0"});
    }
    let mut i = 2;
    let mut registers = BTreeSet::new();
    let mut unsupported = 0;
    while i < w.len() {
        let token = w[i];
        let op = token & 0x7ff;
        let len = (if op == 0x35 { w[i+1] } else { (token >> 24) & 127 }) as usize;
        assert!(len > 0 && len <= w.len()-i, "invalid instruction length");
        let kind = match op { 0x58 => Some('t'), 0x59 => Some('b'), 0x5a => Some('s'), _ => None };
        if let Some(kind) = kind {
            // Only an unextended declaration with an immediate first index.
            if len >= 3 && token >> 31 == 0 && w[i+1] >> 31 == 0
                && (w[i+1] >> 20) & 3 != 0 && (w[i+1] >> 22) & 7 == 0 {
                registers.insert(format!("{kind}{}", w[i+2]));
            } else {
                unsupported += 1;
            }
        }
        i += len;
    }
    json!({"chunks":chunks,"version":w[0],"simple_t_s_b":registers,"unparsed_t_s_b":unsupported})
}

fn controls(game: &GameFiles, path: &str, keys: &[u32]) {
    let bytes = installed(game, path);
    let shader = ShaderResource::parse(&bytes).unwrap();
    let symbols: Vec<_> = shader.symbols.iter().map(|s| json!({
        "name":s.name, "values":s.values, "multiplier":s.multiplier
    })).collect();
    println!("MODEL_META {}", json!({"control":path,"symbols":symbols,"permutations":shader.permutation_count()}));
    let mut selected: BTreeSet<u32> = keys.iter().copied().collect();
    for &base in keys {
        for s in &shader.symbols {
            if !["FRESNEL","OUTLINE"].iter().any(|name| s.name.eq_ignore_ascii_case(name)) {
                continue;
            }
            if s.values.is_empty() { continue; }
            let ordinal = (base / s.multiplier) % s.values.len() as u32;
            for k in 0..s.values.len() as u32 {
                let sibling = base - ordinal*s.multiplier + k*s.multiplier;
                if (sibling as usize) < shader.permutation_count() {
                    selected.insert(sibling);
                }
            }
        }
    }
    for key in selected {
        let request: Vec<_> = shader.symbols.iter().filter(|s| !s.values.is_empty()).map(|s| {
            let at = (key / s.multiplier) as usize % s.values.len();
            (s.name.as_str(), s.values[at].as_str())
        }).collect();
        assert_eq!(shader.key(&request).unwrap(), key, "symbol round trip for {path}");
        let code = match shader.dxbc(key) {
            Ok(code) => code,
            Err(e) if !keys.contains(&key) => {
                println!("MODEL_META {}", json!({"control":path,"sibling":key,"unavailable":e.to_string()}));
                continue;
            }
            Err(e) => panic!("{path} control {key}: {e}"),
        };
        println!("MODEL_META {}", json!({"control":path,"key":key,"baseline":keys.contains(&key),
            "request":request,"dxbc_sha256":sha256_hex(code),"declarations":declarations(code)}));
    }
}

#[test]
#[ignore = "installed CASC only, metadata inventory, no renderer"]
fn installed_warlock_model_metadata() {
    assert!(!gamefiles::offline() && !gamefiles::mirror_enabled(), "direct CASC only");
    let game = gamefiles::require();
    let load = |path: &str| {
        let unit: Value = serde_json::from_slice(&installed(game, path)).unwrap();
        decode(&unit).unwrap().expect("missing Warlock model effects")
    };
    let fx = load("data/hd/character/player/warlock.frontend");
    let player = load("data/hd/character/player/warlock.json");
    println!("MODEL_META {}", json!({"frontend":fx,"matches_player":fx == player}));
    let candidates: BTreeSet<_> = game.paths().filter(|p| p.starts_with("data/hd/shaders/")
        && p.ends_with(".bin") && ["warlock","fresnel","outline"].iter().any(|term| p.contains(*term))).collect();
    println!("MODEL_META {}", json!({"catalogue_name_matches_only":candidates}));
    controls(game, "data/hd/shaders/vs_models_v.bin", &[0,4]);
    controls(game, "data/hd/shaders/ps_models_p.bin", &[0,104,112,152]);
    let mut unsupported = Vec::new();
    for (field, path) in [
        ("GradientRemap", &fx.gradient_remap), ("NoiseBase", &fx.noise_base),
        ("NoiseBlend", &fx.noise_blend), ("WarlockEffectGradient", &fx.warlock_effect_gradient),
        ("WarlockEffectMaskHand", &fx.warlock_effect_mask_hand),
        ("WarlockEffectMaskGlove", &fx.warlock_effect_mask_glove),
    ] {
        let bytes = installed(game, path);
        match texture::read_texture_levels(&bytes, |_, _, levels, _| levels.saturating_sub(1)) {
            Ok(t) => {
                let view = t.source_view_format().map(|v| v.dxgi_format()).map_err(|e| e.to_string());
                if view.is_err() { unsupported.push(field); }
                println!("MODEL_META {}", json!({"field":field,"texture":path,"width":t.width,"height":t.height,
                    "mips":t.mips.len(),"source_tag":t.source_format,"source_dxgi":view}));
            }
            Err(e) => {
                unsupported.push(field);
                println!("MODEL_META {}", json!({"field":field,"texture":path,"unresolved":e.to_string()}));
            }
        }
    }
    assert!(unsupported.is_empty(), "unsupported texture metadata {unsupported:?}");
    assert_eq!(fx, player, "player and selection parameters diverged");
    let f = fx.fresnel_effect_settings;
    let o = fx.outline_effect_settings;
    assert!(f.is_on_arm && !f.is_on_weapon && f.is_on_mirrored_weapon);
    assert!(!o.is_on_arm && o.is_on_weapon && o.is_on_mirrored_weapon);
}

// Metadata only. Map order, text indices and shader registers are distinct namespaces.
#[test]
#[ignore = "direct installed CASC, CPU model and shader metadata only"]
fn installed_warlock_fresnel_name_sources() {
    use d2r_assets::{actor::diagnostic_lod_path, gr2::{Node, Reader}};

    fn object(r: &mut Reader, n: Node, key: &str) -> Option<Node> {
        if !r.has(n, key).unwrap() { return None; }
        let f = r.find(n, key).unwrap();
        let child = r.object(f).unwrap();
        (child.data.valid() && child.type_ref.valid()).then_some(child)
    }
    fn text(r: &mut Reader, n: Node, key: &str) -> Option<String> {
        if !r.has(n, key).unwrap() { return None; }
        let f = r.find(n, key).unwrap();
        (f.member.kind == 8).then(|| r.string(f).unwrap())
    }
    fn array(r: &mut Reader, n: Node, key: &str) -> Vec<Node> {
        if !r.has(n, key).unwrap() { return vec![]; }
        let f = r.find(n, key).unwrap();
        r.array(f).unwrap()
    }
    fn fields(r: &mut Reader, n: Node) -> Vec<String> {
        r.members(n).unwrap().into_iter().map(|m| m.name).collect()
    }
    fn word(bytes: &[u8], at: usize) -> usize {
        u32::from_le_bytes(bytes[at..at+4].try_into().unwrap()) as usize
    }
    // Read only top-level TXT[ entries after the production SHAD reader accepts the container.
    fn names(bytes: &[u8]) -> BTreeSet<String> {
        let mut result = BTreeSet::new();
        let mut start = word(bytes, 20);
        for _ in 0..word(bytes, 8) {
            let end = start + word(bytes, start+24);
            let block = &bytes[start..end];
            if &block[..4] == b"TXT[" {
                let table = word(block, 16);
                let payload = word(block, 20);
                for i in 0..word(block, 8) {
                    let pos = payload + word(block, table+4*i);
                    let z = block[pos..].iter().position(|&b| b == 0).unwrap();
                    result.insert(std::str::from_utf8(&block[pos..pos+z]).unwrap().to_owned());
                }
            }
            start = end;
        }
        result
    }

    assert!(!gamefiles::offline() && !gamefiles::mirror_enabled());
    let game = gamefiles::require();
    let unit = |path: &str| serde_json::from_slice::<Value>(&installed(game, path)).unwrap();
    let player = unit("data/hd/character/player/warlock.frontend");
    let sword = unit("data/hd/items/weapon/sword/scimitar.json");
    let fx = decode(&player).unwrap().unwrap();
    let inputs = [
        ("GradientRemap", &fx.gradient_remap), ("NoiseBase", &fx.noise_base),
        ("NoiseBlend", &fx.noise_blend), ("WarlockEffectGradient", &fx.warlock_effect_gradient),
        ("WarlockEffectMaskHand", &fx.warlock_effect_mask_hand),
        ("WarlockEffectMaskGlove", &fx.warlock_effect_mask_glove),
    ].map(|(field, path)| (field, gamefiles::normal(path).expect("canonical authored input")));
    let mut usage_names = BTreeSet::new();
    let mut inspected = BTreeSet::new();
    let mut incomplete = Vec::new();
    for (source, unit) in [("player", &player), ("item", &sword)] {
        for entity in unit["entities"].as_array().unwrap() {
            let parts = entity["components"].as_array().unwrap();
            let part = parts.iter().find(|c| c["type"] == "UnitPartComponent");
            let is_arm = part.is_some_and(|p| matches!(p["part"].as_str(), Some("larm" | "rarm")));
            let is_item = parts.iter().any(|c| c["type"] == "ObjectEffectDefinitionComponent"
                && c["isWarlockWeaponVfx"] == true);
            if !(if source == "player" { is_arm } else { is_item }) { continue; }
            for model in parts.iter().filter(|c| c["type"] == "ModelDefinitionComponent") {
                let path = diagnostic_lod_path(model["filename"].as_str().unwrap(), 0).unwrap();
                let bytes = installed(game, &path);
                let mut r = Reader::new(&bytes).unwrap();
                let root = r.root();
                let mut count = 0;
                for mesh in array(&mut r, root, "Meshes") {
                    let mesh_name = text(&mut r, mesh, "Name");
                    for (id, binding) in array(&mut r, mesh, "MaterialBindings").into_iter().enumerate() {
                        let Some(mat) = object(&mut r, binding, "Material") else {
                            incomplete.push(format!("{path} {mesh_name:?} null material {id}"));
                            continue;
                        };
                        count += 1;
                        let ext = object(&mut r, mat, "ExtendedData");
                        let technique = ext.and_then(|x| text(&mut r, x, "technique"));
                        let members = ext.map(|x| fields(&mut r, x));
                        let mut maps = vec![];
                        for entry in array(&mut r, mat, "Maps") {
                            let usage = text(&mut r, entry, "Usage");
                            if let Some(name) = &usage { usage_names.insert(name.clone()); }
                            let file = object(&mut r, entry, "Map")
                                .and_then(|m| object(&mut r, m, "Texture"))
                                .and_then(|t| text(&mut r, t, "FromFileName"));
                            let canonical = file.as_deref().and_then(gamefiles::normal);
                            let hits: Vec<_> = inputs.iter().filter_map(|(name, p)|
                                (canonical.as_ref() == Some(p)).then_some(*name)).collect();
                            maps.push(json!({"usage":usage,"map_fields":fields(&mut r, entry),
                                "file":file,"canonical":canonical,"exact_path_fields":hits}));
                        }
                        println!("MODEL_NAMES {}", json!({"model":path,"mesh":mesh_name,"material":id,
                            "technique":technique,"extended_fields":members,"maps":maps}));
                    }
                }
                if count == 0 { incomplete.push(path); } else { inspected.insert(source); }
            }
        }
    }

    for path in ["data/hd/shaders/ps_models_p.bin", "data/hd/shaders/ps_models_outline_p.bin",
                 "data/hd/shaders/ps_outline_blur_p.bin"] {
        let bytes = installed(game, path);
        let resource = match ShaderResource::parse(&bytes) {
            Ok(x) => x,
            Err(e) => { incomplete.push(format!("{path}: {e}")); continue; }
        };
        let strings = names(&bytes);
        let symbols: BTreeSet<_> = resource.symbols.iter().flat_map(|s|
            std::iter::once(s.name.clone()).chain(s.values.iter().cloned())).collect();
        let other: Vec<_> = strings.difference(&symbols).collect();
        let usage_hits: Vec<_> = strings.intersection(&usage_names).collect();
        let field_hits: Vec<_> = inputs.iter().filter_map(|(name, _)|
            strings.contains(*name).then_some(*name)).collect();
        let mut reflection = vec![];
        let mut unavailable = vec![];
        let mut checked = 0;
        for key in 0..resource.permutation_count() as u32 {
            let Ok(code) = resource.dxbc(key) else { unavailable.push(key); continue };
            checked += 1;
            for n in 0..word(code, 28) {
                let offset = word(code, 32+4*n);
                if &code[offset..offset+4] == b"RDEF" {
                    let size = word(code, offset+4);
                    let chunk = &code[offset+8..offset+8+size];
                    reflection.push(json!({"key":key,"bytes":size,"sha256":sha256_hex(chunk)}));
                }
            }
        }
        println!("MODEL_NAMES {}",json!({"shader":path,"symbols_and_values":symbols,
            "other_text":other,"exact_usage_names":usage_hits,"exact_field_names":field_hits,
            "checked":checked,"unavailable":unavailable,"rdef":reflection}));
        if checked == 0 || !unavailable.is_empty() { incomplete.push(path.to_owned()); }
    }
    assert_eq!(inspected, BTreeSet::from(["player","item"]));
    assert!(incomplete.is_empty(), "incomplete metadata inventory: {incomplete:?}");
}
