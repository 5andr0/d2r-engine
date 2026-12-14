//! Actual original Water CPU corpus. Expanded vertices are test outputs only.
use d2r_map::{
    authority::*,
    bank::{MAX_STAGING_BYTES, OriginalInputs, StagingBudget},
    encoded::{LocalResolver, Reference, Resolver},
    snapshot::Snapshot,
    water::*,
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
    let producer = WaterProducer::new(
        a.source(),
        store.clone(),
        scratch.clone(),
        selection.clone(),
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
    let ts = Instant::now();
    let product = producer.prepare(plan.clone(), a.ticket(plan.key())?)?;
    let prepare_seconds = ts.elapsed().as_secs_f64();
    let stats = d.stats()?;
    check(
        &mut checks,
        product.draws()?.len() == 6,
        "actual six Water instances",
    )?;
    let mut geometry = BTreeMap::new();
    let mut records = vec![];
    let mut expanded = vec![];
    let mut indices = vec![];
    let mut base = 0u32;
    let material = load(&cfg["materialOracle"])?;
    for draw in product.draws()? {
        let g = draw.geometry();
        let raw = g.raw()?;
        check(
            &mut checks,
            raw.stride() == 20 && raw.count() == 2145 && g.source_indices()?.len() == 12288,
            "actual raw20 whole geometry counts",
        )?;
        let expanded_words: Vec<u8> = g
            .material_words()?
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        check(
            &mut checks,
            expanded_words == material.bytes()[..108] && g.unknown_material_tail().is_none(),
            "27words exact unknown9 unavailable",
        )?;
        let key = format!("{:x}", Sha256::digest(raw.bytes()));
        if !geometry.contains_key(&key) {
            let prefix = format!("mesh-{}", geometry.len());
            save(&out.join(format!("{prefix}.vb")), raw.bytes())?;
            save(
                &out.join(format!("{prefix}.ib")),
                &g.source_indices()?
                    .iter()
                    .flat_map(|x| x.to_le_bytes())
                    .collect::<Vec<_>>(),
            )?;
            geometry.insert(key, prefix);
        }
        let mut world_bytes = vec![];
        for row in draw.world {
            for x in row {
                world_bytes.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        for (pos, uv) in g.positions()?.iter().zip(g.uvs()?) {
            let mut w = [0f32; 6];
            for j in 0..3 {
                let x = (0..3)
                    .map(|k| pos[k] as f64 * draw.world[k][j])
                    .sum::<f64>()
                    + draw.world[3][j];
                if !(x as f32).is_finite() {
                    return Err("expanded position nonfinite".into());
                }
                w[j] = x as f32;
            }
            w[4] = uv[0];
            w[5] = uv[1];
            for v in w {
                expanded.extend_from_slice(&v.to_le_bytes());
            }
        }
        let group = g.group();
        for i in &g.source_indices()?[group[0] as usize..(group[0] + group[1]) as usize] {
            indices.extend_from_slice(&(i + base).to_le_bytes())
        }
        base += raw.count();
        records.push(json!({"instance":draw.instance,"source":draw.source,"group":group,"sourceSHA":g.source_sha256(),"geometryId":g.id(),"scale":g.vertex_scale(),"world":draw.world,"worldFloatSHA":format!("{:x}",Sha256::digest(&world_bytes)),"sourceRecord":draw.source_record}));
    }
    save(&out.join("expanded-test.vb"), &expanded)?;
    save(&out.join("expanded-test.ib"), &indices)?;
    let oracle_vb = load(&cfg["vertexOracle"])?;
    let oracle_ib = load(&cfg["indexOracle"])?;
    let differences:Vec<_>=expanded.chunks_exact(4).zip(oracle_vb.bytes().chunks_exact(4)).enumerate().filter(|(_, (a,b))|a!=b).map(|(i,(a,b))|json!({"word":i,"actual":f32::from_le_bytes(a.try_into().unwrap()),"expected":f32::from_le_bytes(b.try_into().unwrap()),"actualBits":u32::from_le_bytes(a.try_into().unwrap()),"expectedBits":u32::from_le_bytes(b.try_into().unwrap())})).collect();
    save(
        &out.join("comparison.json"),
        &serde_json::to_vec_pretty(
            &json!({"vertexBytesEqual":expanded==oracle_vb.bytes(),"indexBytesEqual":indices==oracle_ib.bytes(),"differences":differences}),
        )?,
    )?;
    check(
        &mut checks,
        expanded == oracle_vb.bytes(),
        "actual six-instance expanded TEST VB exact",
    )?;
    check(
        &mut checks,
        indices == oracle_ib.bytes(),
        "actual selected IB exact",
    )?;
    check(
        &mut checks,
        geometry.len() == 2,
        "two shared original geometries for six instances",
    )?;
    let draws = product.draws()?;
    check(
        &mut checks,
        draws[0].geometry().same_allocation(draws[2].geometry()),
        "repeated original source shares Arc geometry",
    )?;
    let bindings = product.bindings()?;
    check(
        &mut checks,
        bindings.len() == 5 && bindings[0].image().same_allocation(bindings[1].image()),
        "flow Vertex10 Pixel13 shares one image owner",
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
            mip_count += 1;
        }
        texture_rows.push(json!({"name":b.logical_name,"stage":format!("{:?}",b.stage),"slot":b.slot,"descriptor":b.image().descriptor(),"sourceSHA":b.image().source_sha256()}));
    }
    check(
        &mut checks,
        mip_count == 36 && stats.assets == 4,
        "four physical textures thirty-six mips",
    )?;
    let product2 = producer.prepare(plan.clone(), a.ticket(plan.key())?)?;
    check(
        &mut checks,
        d.stats()?.bytes == stats.bytes && d.stats()?.assets == 4,
        "same store repeated product budget counted once",
    )?;
    drop(product2);
    let mut rebound = original.clone();
    let model_names: Vec<_> = rebound.models.keys().cloned().collect();
    for omitted in &model_names {
        let mut incomplete = original.clone();
        incomplete.models.remove(omitted);
        let missing_model = WaterProducer::new(
            a.source(),
            store.clone(),
            scratch.clone(),
            selection.clone(),
            incomplete,
            shaders.clone(),
        )?;
        check(
            &mut checks,
            matches!(
                missing_model.plan(),
                Err(d2r_map::bank::Error::Invalid(
                    "missing requested original Water model"
                ))
            ) && d.stats()?.bytes == stats.bytes
                && product.check().is_ok(),
            &format!("missing requested known model rejects before admission: {omitted}"),
        )?;
    }
    rebound.models.insert(
        model_names[0].clone(),
        original.models[&model_names[1]].clone(),
    );
    check(
        &mut checks,
        WaterProducer::new(
            a.source(),
            store.clone(),
            scratch.clone(),
            selection.clone(),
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
        WaterProducer::new(
            a.source(),
            store.clone(),
            scratch.clone(),
            selection.clone(),
            original.clone(),
            bad_shader,
        )
        .is_err(),
        "wrong program bytes rejected before admission",
    )?;
    check(
        &mut checks,
        WaterProducer::new(
            a.source(),
            SnapshotStore::new(Domain::new())?,
            scratch.clone(),
            selection.clone(),
            original.clone(),
            shaders.clone(),
        )
        .is_err(),
        "foreign physical Domain rejected",
    )?;
    let short = WaterProducer::new(
        a.source(),
        store.clone(),
        StagingBudget::new(1)?,
        selection.clone(),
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
        .map(|i| pressure_spec(50 + i, if i == 7 { 3968 } else { 4096 }))
        .collect();
    let pressure = store.reserve(&specs)?;
    let pressure_bytes = d.stats()?.bytes;
    let other_store = WaterProducer::new(
        a.source(),
        SnapshotStore::new(d.clone())?,
        scratch.clone(),
        selection.clone(),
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
    missing.textures.remove(FLOW);
    let bad_authority =
        Authority::from_snapshots(d.clone(), selection.sha256(), vec![selection.clone()])?;
    let bad = WaterProducer::new(
        bad_authority.source(),
        store.clone(),
        scratch.clone(),
        selection.clone(),
        missing,
        shaders.clone(),
    )?;
    let bp = bad.plan()?;
    bad_authority.publish(1, BTreeMap::from([(bp.key().into(), bp.content())]))?;
    check(
        &mut checks,
        bad.prepare(bp.clone(), bad_authority.ticket(bp.key())?)
            .is_err(),
        "missing required original flow rejected no fallback",
    )?;
    bad_authority.close();
    // Restore an explicit fresh authority for the actual concurrent staging control.
    let live = std::sync::Arc::new(Authority::from_snapshots(
        d.clone(),
        selection.sha256(),
        vec![selection.clone()],
    )?);
    let concurrent = WaterProducer::new(
        live.source(),
        store.clone(),
        scratch.clone(),
        selection.clone(),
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
