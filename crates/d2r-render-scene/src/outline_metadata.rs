//! Source inventory only. No device, shader translation or draw selection.
use crate::map_grass::{Dxbc, ShaderStage, SignatureElement};
use d2r_assets::{gamefiles, prepared::sha256_hex, shader_container::ShaderResource};
use serde_json::{Value, json};

fn signature(rows: &[SignatureElement]) -> Vec<Value> {
    rows.iter().map(|x| json!({
        "name":x.name, "index":x.index, "system":x.system_value, "component":x.component_type,
        "register":x.register, "mask":x.mask, "rw_mask":x.rw_mask
    })).collect()
}

#[test]
#[ignore = "installed CASC only, CPU outline metadata"]
fn installed_outline_program_inventory() {
    assert!(!gamefiles::mirror_enabled() && !gamefiles::offline());
    let game = gamefiles::require();
    let read = |path: &str| {
        let data = game.read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(game.holds_bytes(path, &data), "catalogue mismatch {path}");
        println!("OUTLINE_META {}", json!({"file":path,"sha256":sha256_hex(&data)}));
        data
    };
    let unit: Value = serde_json::from_slice(&read("data/hd/character/player/warlock.frontend")).unwrap();
    let mut defs = unit["entities"].as_array().unwrap().iter()
        .filter_map(|e| e["components"].as_array()).flatten()
        .filter(|c| c["type"] == "WarlockEffectsDefinitionComponent");
    let component = defs.next().unwrap();
    assert!(defs.next().is_none());
    let outline = &component["outlineEffectSettings"];
    assert_eq!(outline["type"], "OutlineModelEffectParameters");
    println!("OUTLINE_META {}", json!({"authored_outline":outline}));
    assert_eq!(outline["isOnWeapon"], true);
    assert_eq!(outline["isOnArm"], false);
    assert_eq!(outline["isOnMirroredWeapon"], true);

    let mut failures = Vec::new();
    for path in ["data/hd/shaders/ps_models_outline_p.bin", "data/hd/shaders/ps_outline_blur_p.bin"] {
        let bytes = read(path);
        let resource = match ShaderResource::parse(&bytes) {
            Ok(r) => r,
            Err(e) => { failures.push(format!("{path}: {e}")); continue; }
        };
        let symbols: Vec<_> = resource.symbols.iter().map(|s| json!({
            "name":s.name, "values":s.values, "multiplier":s.multiplier
        })).collect();
        let count = resource.permutation_count();
        println!("OUTLINE_META {}", json!({"container":path,"count":count,"symbols":symbols}));
        if count == 0 { failures.push(format!("{path}: no keys")); }
        for index in 0..count {
            let key = u32::try_from(index).unwrap();
            let request: Vec<_> = resource.symbols.iter().filter(|s| !s.values.is_empty()).map(|s| {
                let ordinal = (key / s.multiplier) as usize % s.values.len();
                (s.name.as_str(), s.values[ordinal].as_str())
            }).collect();
            if resource.key(&request).ok() != Some(key) {
                failures.push(format!("{path} {key}: symbol key mismatch"));
                continue;
            }
            let result = resource.dxbc(key).map_err(|e| e.to_string()).and_then(|code| {
                let dx = Dxbc::parse(code)?;
                if dx.stage != ShaderStage::Pixel { return Err(format!("stage {:?}", dx.stage)); }
                let declarations: Vec<_> = dx.declarations.iter().map(|d| format!("{d:?}")).collect();
                println!("OUTLINE_META {}", json!({
                    "container":path, "key":key, "request":request, "dxbc_sha256":sha256_hex(code),
                    "stage":"pixel", "inputs":signature(&dx.inputs), "outputs":signature(&dx.outputs),
                    "flat_registers":dx.flat_registers, "declarations":declarations
                }));
                Ok(())
            });
            if let Err(e) = result { failures.push(format!("{path} {key}: {e}")); }
        }
    }
    assert!(failures.is_empty(), "incomplete outline metadata: {failures:?}");
}
