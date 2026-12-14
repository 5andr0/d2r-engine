//! 908 model import stage: byte-equal against the from_window_sources region-5 model catalog.
//! The 13 region-5 recipe models (region-model-recipe.json) are imported from the
//! region-5 extraction and must reproduce `region-models/mesh.bin` and `asset.json`
//! byte for byte, and the `model-audit` material inventory (materials, techniques,
//! model types, raw vertex declarations and bytes). Reads from the main repo
//! (env `D2R_WINDOW_FIXTURE_ROOT`); skips if absent. CPU only.
use d2r_map::generation::model_import::{ImportedModel, ModelRoots, Recipe, export_recipe, import_model_hashed, preview_size};
use serde_json::Value;
use std::path::{Path, PathBuf};

type Any = Box<dyn std::error::Error>;
const REGION: &str = "artifacts/blood-moor-endless151/pipeline17/region-5";

fn root() -> PathBuf {
    let r = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    let need = ["region-models/mesh.bin", "region-models/asset.json", "region-model-recipe.json", "model-audit/material-inventory.json"];
    if let Some(p) = need.iter().find(|p| !r.join(REGION).join(p).exists()) {
        panic!("missing private input: pipeline17 region-5 model catalog {p} under {}", r.display());
    }
    r
}
fn read(p: impl AsRef<Path>) -> Result<Value, Any> {
    let p = p.as_ref();
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let b = b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&b);
    Ok(serde_json::from_slice(b)?)
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
#[ignore = "reads the retained region-5 model catalog outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn region5_catalog_byte_equal() -> Result<(), Any> {
    let r = root();
    let region = r.join(REGION);
    let recipe = read(region.join("region-model-recipe.json"))?;
    let source = region.join("source");
    let roots = ModelRoots(vec![source.clone()]);
    let mut models = Vec::new();
    for m in recipe["models"].as_array().ok_or("models")? {
        let path = m.as_str().ok_or("model path")?;
        let bytes = std::fs::read(source.join(path))?;
        // loadhash: the recipe exporter needs each model's source SHA-256 (not taken on load).
        models.push(import_model_hashed(path, &bytes)?);
    }
    let refs: Vec<&ImportedModel> = models.iter().collect();
    let texture = |p: &str| roots.find(p).and_then(|f| std::fs::read(f).ok()).and_then(|b| preview_size(&b, 1024));
    let out = export_recipe(
        &Recipe {
            id: recipe["id"].as_str().ok_or("id")?,
            name: recipe["name"].as_str().ok_or("name")?,
            category: recipe["category"].as_str().ok_or("category")?,
        },
        &refs,
        &texture,
    );
    let mesh = std::fs::read(region.join("region-models/mesh.bin"))?;
    assert_eq!(out.mesh_bin.len(), mesh.len(), "mesh.bin size");
    if out.mesh_bin != mesh {
        let at = out.mesh_bin.iter().zip(&mesh).position(|(a, b)| a != b).unwrap();
        panic!("mesh.bin differs at byte {at}");
    }
    let asset = std::fs::read(region.join("region-models/asset.json"))?;
    if out.asset_json.as_bytes() != asset.as_slice() {
        let a = out.asset_json.as_bytes();
        let at = a.iter().zip(&asset).position(|(x, y)| x != y).unwrap_or(a.len().min(asset.len()));
        let lo = at.saturating_sub(120);
        panic!(
            "asset.json differs at byte {at}:\n--- ours\n{}\n--- oracle\n{}",
            String::from_utf8_lossy(&a[lo..(at + 120).min(a.len())]),
            String::from_utf8_lossy(&asset[lo..(at + 120).min(asset.len())])
        );
    }
    assert!(out.missing_textures.is_empty());

    // Material / raw-vertex inventory (audit_region_models.py products).
    let inv = read(region.join("model-audit/material-inventory.json"))?;
    let records = inv["records"].as_array().ok_or("records")?;
    assert_eq!(records.len(), models.len());
    let mut raw_meshes = 0;
    for m in &models {
        let rec = records.iter().find(|x| x["source"] == m.source.as_str()).ok_or("inventory record")?;
        assert_eq!(rec["sourceSHA256"].as_str(), Some(m.sha256_hex().as_str()));
        assert_eq!(rec["modelType"].as_i64(), m.model_type, "{}", m.source);
        let mats = rec["materials"].as_array().ok_or("materials")?;
        assert_eq!(mats.len(), m.materials.len(), "{}", m.source);
        for (e, a) in mats.iter().zip(&m.materials) {
            assert_eq!(e["mesh"].as_str(), Some(a.mesh.as_str()));
            assert_eq!(e["material"].as_str(), a.material.as_deref());
            assert_eq!(e["technique"].as_str(), a.technique.as_deref());
        }
        let raw = read(r.join(rec["raw-vertices"]["path"].as_str().ok_or("raw path")?))?;
        let raw = raw.as_array().ok_or("raw list")?;
        assert_eq!(raw.len(), m.raw.len(), "{}", m.source);
        for (e, a) in raw.iter().zip(&m.raw) {
            assert_eq!(e["Name"].as_str(), Some(a.name.as_str()));
            let v = &e["PrimaryVertexData"]["Vertices"];
            let b = a.vertices.as_ref().ok_or("raw vertices")?;
            assert_eq!(v["count"].as_u64(), Some(b.count as u64));
            assert_eq!(v["stride"].as_u64(), Some(b.stride as u64));
            assert_eq!(v["bytes"].as_str(), Some(hex(&b.bytes).as_str()), "{} {}", m.source, a.name);
            let fields = v["fields"].as_array().ok_or("fields")?;
            assert_eq!(fields.len(), b.fields.len());
            for (f, x) in fields.iter().zip(&b.fields) {
                assert_eq!(f["name"].as_str(), Some(x.name.as_str()));
                assert_eq!(f["type"].as_str(), x.type_name());
                assert_eq!(f["arraySize"].as_u64(), Some(x.array as u64));
                assert_eq!(f["offset"].as_u64(), Some(x.offset as u64));
                assert_eq!(f["size"].as_u64(), Some(x.size as u64));
            }
            raw_meshes += 1;
        }
        let layouts = rec["vertexLayouts"].as_array().ok_or("layouts")?;
        assert_eq!(layouts.len(), m.raw.len());
    }
    eprintln!(
        "region-5 model catalog: {} models, mesh.bin {} B, asset.json {} B byte-equal; inventory {} raw meshes equal",
        models.len(),
        mesh.len(),
        asset.len(),
        raw_meshes
    );
    Ok(())
}

/// A window outside region-5 passes every CPU stage up to the terrain compute:
/// pieces, floors, stamps (per-channel mask textures from the installed game files),
/// the BMTC1101 packet, the neighbourhood scene (models outside the region-5
/// catalog imported by the model import stage) and the window-data source check
/// (raw vertices, texture files).
#[test]
#[ignore = "reads the retained region-5 capture and base packet outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn window_outside_region5_stages() -> Result<(), Any> {
    use d2r_map::generation::{
        stream_source::WindowKey,
        window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, WindowOutcome},
        world::WorldConfig,
    };
    use std::sync::Arc;
    let r = root();
    let game = d2r_assets::gamefiles::require();
    for p in [
        "data/hd/env/texture/terrain/stamp/act1/act1_outdoors_dirt_clearing02_stamp$r.texture",
        "data/hd/env/model/act1/outdoors/act1_outdoors_cottages/cottage02_lod0.model",
    ] {
        assert!(game.contains(p), "installed game files lack {p}");
    }
    let base = r.join("artifacts/blood-moor-map-worker/region24/cache-packet.bin");
    assert!(base.exists(), "missing private input: {}", base.display());
    let compute = Arc::new(RetainedRingFiles::region5(&r)?);
    let inputs = ProducerInputs::from_window_sources(&r, WorldConfig::default(), compute)?;
    let engine = WindowEngine::new(inputs, EngineConfig::default());
    for (x, z) in [(320, 16), (-16, 16)] {
        let key = WindowKey::new(x, z)?;
        let staged = engine.stage(key)?.ok_or("window outside the strip")?;
        assert!(staged.packet.byte_len() > 0);
        let scene = staged.neighbourhood.scene.as_ref().map_err(|e| format!("{key}: scene: {e}"))?;
        let check = scene.check_window_sources([x as i32, z as i32]).map_err(|e| format!("{key}: sources: {e}"))?;
        assert!(check.placements > 0 && check.models > 0 && check.textures > 0, "{key}: {check:?}");
        drop(staged);
        match engine.produce(key)? {
            WindowOutcome::ComputeUnavailable(c) => {
                assert!(c.scene_error.is_none(), "{key}: {:?}", c.scene_error);
                eprintln!("{key}: staged; scene/sources ok ({check:?}); GPU stage skipped: {}", c.reason);
            }
            WindowOutcome::Ready(_) => eprintln!("{key}: READY (compute available)"),
            WindowOutcome::Outside(_) => return Err(format!("{key}: outside").into()),
        }
    }
    Ok(())
}
