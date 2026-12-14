//! Actual original Grunge CPU corpus. Expanded vertices are test outputs only.
use d2r_map::{
    authority::*,
    bank::{MAX_STAGING_BYTES, OriginalInputs, StagingBudget},
    encoded::{LocalResolver, Reference, Resolver},
    grunge::*,
    snapshot::Snapshot,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};
type Any = Box<dyn std::error::Error>;
fn load(v: &Value) -> Result<Snapshot, Any> {
    Ok(LocalResolver.resolve(&Reference::parse(v)?)?)
}
fn save(p: &Path, b: &[u8]) -> Result<(), Any> {
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(p)?
        .write_all(b)?;
    Ok(())
}
fn check(c: &mut Vec<String>, b: bool, name: &str) -> Result<(), Any> {
    if !b {
        return Err(format!("FAIL {name}").into());
    }
    println!("PASS {name}");
    c.push(name.into());
    Ok(())
}
fn pressure_spec(seed: u8, height: u32) -> AssetSpec {
    let bytes = 4096u64 * height as u64 * 16;
    let shape = json!({"kind":2,"width":4096,"height":height,"layers":1,"mips":1,"format":2,"resourceDimension":"texture2d","sampleCount":1,"sampleQuality":0,"resourceFlags":0,"viewDimension":"texture2d","componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,"firstArraySlice":0,"arraySize":1,"planeSlice":0,"minLODClamp":0});
    let payload = [seed; 32]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let identity = json!({"shape":shape,"lengths":[bytes],"payloadSHA256":payload});
    let mut h = Sha256::new();
    h.update(b"d2rvs/texture-asset49/v1\0");
    h.update(serde_json::to_vec(&identity).unwrap());
    let id = format!("{:x}", h.finalize());
    AssetSpec::from_declaration(&json!({"id":id,"path":format!("assets/{}/{}.bin",&id[..2],id),"shape":shape,"lengths":[bytes],"payloadSHA256":payload,"bytes":bytes})).unwrap()
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
fn run() -> Result<(), Any> {
    let args: Vec<_> = std::env::args_os().collect();
    let cfg: Value = serde_json::from_slice(&fs::read(args.get(1).ok_or("config")?)?)?;
    let out = PathBuf::from(args.get(2).ok_or("fresh out")?);
    if out.exists() {
        return Err("output exists".into());
    }
    fs::create_dir_all(&out)?;
    let start = Instant::now();
    let selection = load(&cfg["selection"])?;
    let preset = load(&cfg["preset"])?;
    let mut original = OriginalInputs {
        models: BTreeMap::new(),
        textures: BTreeMap::new(),
    };
    for row in cfg["models"].as_array().ok_or("models")? {
        original.models.insert(
            row["name"].as_str().ok_or("name")?.into(),
            load(&row["reference"])?,
        );
    }
    for row in cfg["textures"].as_array().ok_or("textures")? {
        original.textures.insert(
            row["name"].as_str().ok_or("name")?.into(),
            load(&row["reference"])?,
        );
    }
    let shaders = ShaderInputs {
        vertex: load(&cfg["vertex"])?,
        pixel: load(&cfg["pixel"])?,
    };
    let mut checks = vec![];
    let d = Domain::new();
    let store = SnapshotStore::new(d.clone())?;
    let a = Authority::from_snapshots(d.clone(), selection.sha256(), vec![selection.clone()])?;
    let scratch = StagingBudget::new(MAX_STAGING_BYTES)?;
    let producer = GrungeProducer::new(
        a.source(),
        store.clone(),
        scratch.clone(),
        selection.clone(),
        preset.clone(),
        original.clone(),
        shaders.clone(),
    )?;
    let plan = producer.plan()?;
    a.publish(1, BTreeMap::from([(plan.key().into(), plan.content())]))?;
    let foreign =
        Authority::from_snapshots(d.clone(), selection.sha256(), vec![selection.clone()])?;
    foreign.publish(1, BTreeMap::from([(plan.key().into(), plan.content())]))?;
    check(
        &mut checks,
        producer
            .prepare(plan.clone(), foreign.ticket(plan.key())?)
            .is_err(),
        "same Domain same identity foreign Epoch rejected",
    )?;
    for mode in 0..6 {
        let mut v: Value = serde_json::from_slice(selection.bytes())?;
        let row = v["placements"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|r| r["resolvedModel"] == MODEL)
            .unwrap();
        match mode {
            0 => {
                row["transformChain"][0]["transform"]["position"]["x"] = json!(42.);
            }
            1 => {
                row["model"]["terrainBlendMode"] = json!(2);
            }
            2 => {
                row["kind"] = json!("invented");
            }
            3 => {
                row["offset"] = json!([f64::MAX, 0., 0.]);
            }
            4 => {
                row["transformChain"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("transform");
            }
            _ => row["resolvedModel"] = json!("data/unrelated.model"),
        }
        let a_bytes =
            d2r_assets::source::AssetBytes::new("negative-selection", serde_json::to_vec(&v)?);
        let bad = Snapshot::admit(&a_bytes, a_bytes.bytes().len() as u64, a_bytes.sha256())?;
        let p = GrungeProducer::new(
            a.source(),
            store.clone(),
            scratch.clone(),
            bad,
            preset.clone(),
            original.clone(),
            shaders.clone(),
        )?;
        check(
            &mut checks,
            p.plan().is_err(),
            &format!("source chain/profile/nonfinite negative {mode}"),
        )?;
    }
    check(
        &mut checks,
        GrungeProducer::new(
            a.source(),
            store.clone(),
            scratch.clone(),
            selection.clone(),
            selection.clone(),
            original.clone(),
            shaders.clone(),
        )
        .is_err(),
        "wrong original preset SHA rejects",
    )?;
    let preset_json: Value = serde_json::from_slice(preset.bytes())?;
    let water = preset_json["entities"]
        .as_array()
        .ok_or("entities")?
        .iter()
        .find(|e| e["id"] == 3603335199u64)
        .ok_or("original water entity")?;
    let component = |kind: &str| -> Result<Value, Any> {
        Ok(water["components"]
            .as_array()
            .ok_or("components")?
            .iter()
            .find(|c| c["type"] == kind)
            .ok_or("component")?
            .clone())
    };
    let wrong = json!({"regionMapOrigin":REGION_ORIGIN,"placements":[{"kind":"preset","source":PRESET,"resolvedModel":MODEL,"offset":[400,0,160],"model":component("ModelDefinitionComponent")?,"transformChain":[{"source":PRESET,"id":water["id"],"entity":water["name"],"transform":component("TransformDefinitionComponent")?}]}]});
    let wrong_bytes = d2r_assets::source::AssetBytes::new(
        "original-water-relabel-negative",
        serde_json::to_vec(&wrong)?,
    );
    let wrong = Snapshot::admit(
        &wrong_bytes,
        wrong_bytes.bytes().len() as u64,
        wrong_bytes.sha256(),
    )?;
    let wrong = GrungeProducer::new(
        a.source(),
        store.clone(),
        scratch.clone(),
        wrong,
        preset.clone(),
        original.clone(),
        shaders.clone(),
    )?;
    check(
        &mut checks,
        wrong.plan().is_err() && d.stats()?.bytes == 0,
        "actual original Water entity cannot be relabelled Grunge",
    )?;
    let ts = Instant::now();
    let product = producer.prepare(plan.clone(), a.ticket(plan.key())?)?;
    let prepare_seconds = ts.elapsed().as_secs_f64();
    let stats = d.stats()?;
    check(
        &mut checks,
        product.draws()?.len() == 6,
        "actual six Grunge instances",
    )?;
    let mut geometry = BTreeMap::new();
    let mut records = vec![];
    let oracle = load(&cfg["drawOracles"])?;
    let oracle: Value = serde_json::from_slice(oracle.bytes())?;
    let orows = oracle.as_array().ok_or("oracle rows")?;
    check(
        &mut checks,
        orows.len() == 6,
        "six retained packet oracle records",
    )?;
    for (draw, expected) in product.draws()?.iter().zip(orows) {
        let g = draw.geometry();
        let raw = g.raw()?;
        let ib: Vec<u8> = g
            .source_indices()?
            .iter()
            .flat_map(|i| i.to_le_bytes())
            .collect();
        check(
            &mut checks,
            raw.stride() == 20 && raw.count() == 4 && g.source_indices()?.len() == 6,
            "original raw20 whole source geometry",
        )?;
        check(
            &mut checks,
            format!("{:x}", Sha256::digest(raw.bytes()))
                == expected["rawSHA"].as_str().ok_or("vb SHA")?
                && format!("{:x}", Sha256::digest(&ib))
                    == expected["indexSHA"].as_str().ok_or("ib SHA")?,
            "retained raw VB/IB byte equality",
        )?;
        let world_bits: Vec<u32> = draw
            .world
            .iter()
            .flatten()
            .map(|x| (*x as f32).to_bits())
            .collect();
        check(
            &mut checks,
            json!(world_bits) == expected["worldBits"],
            "retained packet world f32 exact",
        )?;
        check(
            &mut checks,
            g.alpha_intensity_bits()? == expected["alphaBits"].as_u64().ok_or("alpha")? as u32
                && g.alpha_intensity_bits()? == 1.5f32.to_bits()
                && g.complete_material_buffer().is_none(),
            "source-read AlphaIntensity exact; full CB unavailable",
        )?;
        check(
            &mut checks,
            draw.original_preset_sha256 == preset.sha256(),
            "original uriver lineage retained separately",
        )?;
        let key = format!("{:x}", Sha256::digest(raw.bytes()));
        if !geometry.contains_key(&key) {
            save(&out.join("mesh-0.vb"), raw.bytes())?;
            save(&out.join("mesh-0.ib"), &ib)?;
            geometry.insert(key, "mesh-0".to_string());
        }
        records.push(json!({"instance":draw.instance,"source":draw.source,"group":g.group(),"sourceSHA":g.source_sha256(),"geometryId":g.id(),"scale":g.vertex_scale(),"scaleBits":g.vertex_scale().to_bits(),"world":draw.world,"worldBits":world_bits,"normal":draw.normal,"determinantSign":draw.determinant_sign,"sourceRecord":draw.source_record,"originalPresetSHA":draw.original_preset_sha256}));
    }
    check(
        &mut checks,
        geometry.len() == 1,
        "one original geometry shared by six instances",
    )?;
    let draws = product.draws()?;
    check(
        &mut checks,
        draws
            .iter()
            .all(|d| d.geometry().same_allocation(draws[0].geometry())),
        "all repeated source Arc geometry shared",
    )?;
    let bindings = product.bindings()?;
    check(
        &mut checks,
        bindings.len() == 3
            && bindings
                .iter()
                .enumerate()
                .all(|(i, b)| b.stage == Stage::Pixel && b.slot == 10 + i as u32),
        "exact original three pixel bindings",
    )?;
    let mut mip_count = 0;
    let mut texture_rows = vec![];
    for b in bindings
        .iter()
        .filter(|b| !(b.stage == Stage::Pixel && b.slot == 13))
    {
        let src = &original.textures[&b.logical_name];
        let t = d2r_assets::texture::read_texture(src.bytes())?;
        for (i, m) in t.mips.iter().enumerate() {
            check(
                &mut checks,
                b.image().mip(i)? == m.bytes.as_ref(),
                "full original mip byte equality",
            )?;
            let om = &orows[0]["maps"][texture_rows.len()]["levels"][i];
            check(
                &mut checks,
                format!("{:x}", Sha256::digest(b.image().mip(i)?))
                    == om["sha256"].as_str().ok_or("oracle mip")?
                    && b.image().mip(i)?.len() as u64
                        == om["bytes"].as_u64().ok_or("oracle mip size")?,
                "independent retained packet mip equality",
            )?;
            mip_count += 1;
        }
        texture_rows.push(json!({"name":b.logical_name,"stage":format!("{:?}",b.stage),"slot":b.slot,"descriptor":b.image().descriptor(),"sourceSHA":b.image().source_sha256()}));
    }
    check(
        &mut checks,
        mip_count == 32 && stats.assets == 3,
        "three physical textures thirty-two mips",
    )?;
    let product2 = producer.prepare(plan.clone(), a.ticket(plan.key())?)?;
    check(
        &mut checks,
        d.stats()?.bytes == stats.bytes && d.stats()?.assets == 3,
        "same store repeated product budget counted once",
    )?;
    drop(product2);
    let mut rebound = original.clone();
    let model_names: Vec<_> = rebound.models.keys().cloned().collect();
    for omitted in &model_names {
        let mut incomplete = original.clone();
        incomplete.models.remove(omitted);
        let missing_model = GrungeProducer::new(
            a.source(),
            store.clone(),
            scratch.clone(),
            selection.clone(),
            preset.clone(),
            incomplete,
            shaders.clone(),
        )?;
        check(
            &mut checks,
            matches!(
                missing_model.plan(),
                Err(d2r_map::bank::Error::Invalid(
                    "missing requested original Grunge model"
                ))
            ) && d.stats()?.bytes == stats.bytes
                && product.check().is_ok(),
            &format!("missing requested known model rejects before admission: {omitted}"),
        )?;
    }
    rebound
        .models
        .insert(model_names[0].clone(), selection.clone());
    check(
        &mut checks,
        GrungeProducer::new(
            a.source(),
            store.clone(),
            scratch.clone(),
            selection.clone(),
            preset.clone(),
            rebound,
            shaders.clone(),
        )
        .is_err(),
        "original model rebound under another logical name rejects",
    )?;
    let mut bad_shader = shaders.clone();
    bad_shader.vertex = selection.clone();
    check(
        &mut checks,
        GrungeProducer::new(
            a.source(),
            store.clone(),
            scratch.clone(),
            selection.clone(),
            preset.clone(),
            original.clone(),
            bad_shader,
        )
        .is_err(),
        "wrong program bytes rejected before admission",
    )?;
    check(
        &mut checks,
        GrungeProducer::new(
            a.source(),
            SnapshotStore::new(Domain::new())?,
            scratch.clone(),
            selection.clone(),
            preset.clone(),
            original.clone(),
            shaders.clone(),
        )
        .is_err(),
        "foreign physical Domain rejected",
    )?;
    let short = GrungeProducer::new(
        a.source(),
        store.clone(),
        StagingBudget::new(1)?,
        selection.clone(),
        preset.clone(),
        original.clone(),
        shaders.clone(),
    )?;
    let short_plan = short.plan()?;
    check(
        &mut checks,
        short.prepare(short_plan, a.ticket(plan.key())?).is_err()
            && d.stats()?.bytes == stats.bytes,
        "shared scratch denial preserves old live pins",
    )?;
    let specs: Vec<_> = (0..8)
        .map(|i| pressure_spec(50 + i, if i == 7 { 4032 } else { 4096 }))
        .collect();
    let pressure = store.reserve(&specs)?;
    let pressure_bytes = d.stats()?.bytes;
    let other_store = GrungeProducer::new(
        a.source(),
        SnapshotStore::new(d.clone())?,
        scratch.clone(),
        selection.clone(),
        preset.clone(),
        original.clone(),
        shaders.clone(),
    )?;
    let other_plan = other_store.plan()?;
    check(
        &mut checks,
        other_store
            .prepare(other_plan, a.ticket(plan.key())?)
            .is_err()
            && d.stats()?.bytes == pressure_bytes
            && product.check().is_ok(),
        "real 2GiB late denial distinct store preserves old owners",
    )?;
    drop(pressure);
    let mut missing = original.clone();
    missing
        .textures
        .remove(original.textures.keys().next().unwrap());
    let bad_authority =
        Authority::from_snapshots(d.clone(), selection.sha256(), vec![selection.clone()])?;
    let bad = GrungeProducer::new(
        bad_authority.source(),
        store.clone(),
        scratch.clone(),
        selection.clone(),
        preset.clone(),
        missing,
        shaders.clone(),
    )?;
    let bp = bad.plan()?;
    bad_authority.publish(1, BTreeMap::from([(bp.key().into(), bp.content())]))?;
    check(
        &mut checks,
        bad.prepare(bp.clone(), bad_authority.ticket(bp.key())?)
            .is_err(),
        "missing required original map rejected no fallback",
    )?;
    bad_authority.close();
    // Restore an explicit fresh authority for the actual concurrent staging control.
    let live = std::sync::Arc::new(Authority::from_snapshots(
        d.clone(),
        selection.sha256(),
        vec![selection.clone()],
    )?);
    let concurrent = GrungeProducer::new(
        live.source(),
        store.clone(),
        scratch.clone(),
        selection.clone(),
        preset.clone(),
        original.clone(),
        shaders.clone(),
    )?;
    let cp = concurrent.plan()?;
    live.publish(1, BTreeMap::from([(cp.key().into(), cp.content())]))?;
    let ct = live.ticket(cp.key())?;
    let worker = std::thread::spawn(move || concurrent.prepare(cp, ct));
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    let mut observed = false;
    while !worker.is_finished() && Instant::now() < deadline {
        if scratch.used() > 0 {
            observed = true;
            live.publish(2, BTreeMap::new())?;
            break;
        }
        std::thread::yield_now();
    }
    let result = worker.join().map_err(|_| "worker panic")?;
    check(
        &mut checks,
        observed
            && match &result {
                Err(_) => true,
                Ok(v) => v.check().is_err(),
            },
        "actual concurrent withdrawal during shared staging rejects current use",
    )?;
    drop(result);
    live.close();
    check(
        &mut checks,
        product.check().is_ok() && d.stats()?.bytes == stats.bytes,
        "other source cancellation preserves old live owner",
    )?;
    let view = draws[0].geometry().clone();
    let image = bindings[0].image().clone();
    let pin = product.pin()?;
    a.publish(2, BTreeMap::new())?;
    check(
        &mut checks,
        product.check().is_err() && view.raw().is_err() && image.mip(0).is_err(),
        "withdrawal revokes product and all cloned payload views",
    )?;
    check(
        &mut checks,
        pin.check().is_ok() && d.stats()?.bytes == stats.bytes,
        "cancel retains submitted-capable content pin",
    )?;
    a.publish(3, BTreeMap::from([(plan.key().into(), plan.content())]))?;
    check(
        &mut checks,
        product.check().is_err(),
        "same key does not resurrect withdrawn ticket",
    )?;
    drop(product);
    drop(pin);
    check(
        &mut checks,
        d.stats()?.bytes == stats.bytes,
        "cloned views retain SAME physical pins",
    )?;
    drop(view);
    drop(image);
    check(
        &mut checks,
        d.stats()?.bytes == 0 && scratch.used() == 0,
        "last views release raw and staging ownership",
    )?;
    a.close();
    check(
        &mut checks,
        producer.plan().is_err(),
        "closed source cannot plan",
    )?;
    save(
        &out.join("receipt.json"),
        &serde_json::to_vec_pretty(
            &json!({"scope":"CPU source input product; no live shader/frame/ReadyWindow","checks":checks,"records":records,"textures":texture_rows,"prepareSeconds":prepare_seconds,"wholeHarnessSeconds":start.elapsed().as_secs_f64(),"physicalBytes":stats.bytes,"assets":stats.assets,"stagingPeak":scratch.peak(),"finalRaw":d.stats()?.bytes,"finalStaging":scratch.used()}),
        )?,
    )?;
    Ok(())
}
