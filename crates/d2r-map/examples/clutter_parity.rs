//! Actual fixed Clutter resource corpus; file loading/export is a test adapter only.
use d2r_map::{
    authority::*,
    bank::{MAX_STAGING_BYTES, OriginalInputs, StagingBudget},
    clutter::*,
    encoded::{LocalResolver, Reference, Resolver},
    snapshot::Snapshot,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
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
fn check(c: &mut Vec<String>, ok: bool, name: impl Into<String>) -> Result<(), Any> {
    let name = name.into();
    if !ok {
        return Err(format!("FAIL {name}").into());
    }
    println!("PASS {name}");
    c.push(name);
    Ok(())
}
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn scalar(f: Option<SourceScalar>) -> Value {
    f.map(|f|json!({"kind":f.original_kind,"bits":f.bits,"bytes":f.bits.to_le_bytes().iter().map(|v|format!("{v:02x}")).collect::<String>()})).unwrap_or(Value::Null)
}
fn pressure_spec(seed: &str) -> AssetSpec {
    let bytes = 4096u64 * 4096 * 16;
    let shape = json!({"kind":2,"width":4096,"height":4096,"layers":1,"mips":1,"format":2,"resourceDimension":"texture2d","sampleCount":1,"sampleQuality":0,"resourceFlags":0,"viewDimension":"texture2d","componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,"firstArraySlice":0,"arraySize":1,"planeSlice":0,"minLODClamp":0});
    let payload = seed.repeat(32);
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
    let out = PathBuf::from(args.get(2).ok_or("fresh output")?);
    if out.exists() {
        return Err("output exists".into());
    }
    fs::create_dir_all(&out)?;
    let start = Instant::now();
    let biome = load(&cfg["biome"])?;
    let mut original = OriginalInputs {
        models: BTreeMap::new(),
        textures: BTreeMap::new(),
    };
    for (key, dst) in [
        ("models", &mut original.models),
        ("textures", &mut original.textures),
    ] {
        for r in cfg[key].as_array().ok_or("source rows")? {
            dst.insert(
                r["name"].as_str().ok_or("logical name")?.into(),
                load(&r["reference"])?,
            );
        }
    }
    let mut checks = vec![];
    let domain = Domain::new();
    let store = SnapshotStore::new(domain.clone())?;
    let scratch = StagingBudget::new(MAX_STAGING_BYTES)?;
    let authority = Authority::from_snapshots(domain.clone(), biome.sha256(), vec![biome.clone()])?;
    let producer = ClutterProducer::new(
        authority.source(),
        store.clone(),
        scratch.clone(),
        original.clone(),
        biome.clone(),
    )?;
    let request = supported_models();
    let qualities = vec![Quality::Ultra, Quality::High, Quality::Medium, Quality::Low];
    let plan = producer.plan(request.clone(), qualities.clone())?;
    authority.publish(1, BTreeMap::from([(plan.key().into(), plan.content())]))?;
    let foreign = Authority::from_snapshots(domain.clone(), biome.sha256(), vec![biome.clone()])?;
    foreign.publish(1, BTreeMap::from([(plan.key().into(), plan.content())]))?;
    check(
        &mut checks,
        producer
            .prepare(plan.clone(), foreign.ticket(plan.key())?)
            .is_err(),
        "same Domain identity foreign Epoch rejects",
    )?;
    check(
        &mut checks,
        ClutterProducer::new(
            authority.source(),
            SnapshotStore::new(Domain::new())?,
            scratch.clone(),
            original.clone(),
            biome.clone(),
        )
        .is_err(),
        "foreign Domain rejects",
    )?;
    for (i, r) in request.iter().enumerate() {
        let mut bad = original.clone();
        bad.models.remove(&r.physical);
        let p = ClutterProducer::new(
            authority.source(),
            store.clone(),
            scratch.clone(),
            bad,
            biome.clone(),
        )?;
        check(
            &mut checks,
            p.plan(request.clone(), qualities.clone()).is_err(),
            format!("missing requested known model {i} rejects"),
        )?;
    }
    for (i, name) in original.textures.keys().enumerate() {
        let mut bad = original.clone();
        bad.textures.remove(name);
        let p = ClutterProducer::new(
            authority.source(),
            store.clone(),
            scratch.clone(),
            bad,
            biome.clone(),
        )?;
        check(
            &mut checks,
            p.plan(request.clone(), qualities.clone()).is_err(),
            format!("missing requested known texture {i} rejects"),
        )?;
    }
    let mut bad = original.clone();
    bad.models.insert(
        request[0].physical.clone(),
        original.models[&request[1].physical].clone(),
    );
    check(
        &mut checks,
        ClutterProducer::new(
            authority.source(),
            store.clone(),
            scratch.clone(),
            bad,
            biome.clone(),
        )
        .is_err(),
        "wrong original model hash rejects",
    )?;
    let mut bad = original.clone();
    let name = bad.textures.keys().next().unwrap().clone();
    bad.textures.insert(name, biome.clone());
    check(
        &mut checks,
        ClutterProducer::new(
            authority.source(),
            store.clone(),
            scratch.clone(),
            bad,
            biome.clone(),
        )
        .is_err(),
        "wrong original texture hash rejects",
    )?;
    let mut bad = request.clone();
    bad[0].declared = request[1].declared.clone();
    check(
        &mut checks,
        producer.plan(bad, qualities.clone()).is_err(),
        "full-path declaration relabel rejects",
    )?;
    let mut bad = request.clone();
    bad[0].physical = request[1].physical.clone();
    check(
        &mut checks,
        producer.plan(bad, qualities.clone()).is_err(),
        "physical resource relabel rejects",
    )?;
    let short = ClutterProducer::new(
        authority.source(),
        store.clone(),
        StagingBudget::new(1)?,
        original.clone(),
        biome.clone(),
    )?;
    let shortplan = short.plan(request.clone(), qualities.clone())?;
    check(
        &mut checks,
        short
            .prepare(shortplan, authority.ticket(plan.key())?)
            .is_err(),
        "shared staging rejects before source decode",
    )?;
    check(
        &mut checks,
        domain.stats()?.bytes == 0,
        "negative admissions leave Domain empty",
    )?;
    let prepare = Instant::now();
    let product = producer.prepare(plan.clone(), authority.ticket(plan.key())?)?;
    let prepare_seconds = prepare.elapsed().as_secs_f64();
    check(
        &mut checks,
        product.bindings()?.len() == 9,
        "all nine bindings including both grass meshes",
    )?;
    check(
        &mut checks,
        product.biome_records()?.len() == 43,
        "all explicitly requested quality biome rows",
    )?;
    let mut rows = vec![];
    let mut images = BTreeMap::new();
    let mut fallback = 0;
    for (i, b) in product.bindings()?.iter().enumerate() {
        let g = b.geometry();
        let raw = g.raw()?;
        let ib: Vec<u8> = g.indices()?.iter().flat_map(|v| v.to_le_bytes()).collect();
        save(&out.join(format!("geometry-{i}.vb")), raw.bytes())?;
        save(&out.join(format!("geometry-{i}.ib")), &ib)?;
        let maps:Vec<_>=b.maps()?.iter().map(|m|{let image=m.image();if m.origin==MapOrigin::ProvenGrassMissingBackscatter{fallback+=1;}let mip_rows=(0..image.mip_count()).map(|level|Ok(json!({"level":level,"bytes":image.mip(level)?.len(),"sha256":hash(image.mip(level)?)}))).collect::<Result<Vec<Value>,d2r_map::bank::Error>>()?;
            images.insert(m.logical_name.to_ascii_lowercase(),json!({"sourceSHA256":image.source_sha256(),"descriptor":image.descriptor(),"mips":mip_rows}));Ok(json!({"field":m.field,"logical":m.logical_name,"origin":m.origin,"imageId":image.id()}))}).collect::<Result<_,d2r_map::bank::Error>>()?;
        rows.push(json!({"declared":b.declared_model,"physical":b.physical_model,"mesh":b.mesh_name,"material":b.material_name,"sourceSHA256":g.source_sha256(),"stride":raw.stride(),"vertices":raw.count(),"rawSHA256":hash(raw.bytes()),"wholeIndexCount":g.indices()?.len(),"wholeIndexSHA256":hash(&ib),"groups":g.groups()?,"selectedGroup":b.group,"scaleBits":g.vertex_scale_bits(),"renderLayer":g.render_layer(),"fields":{"AlphaThresholdEnabled":scalar(b.fields.alpha_threshold_enabled),"AlphaThreshold":scalar(b.fields.alpha_threshold),"IsDoubleSided":scalar(b.fields.is_double_sided)},"firstRequests":b.first_requests,"maps":maps}));
    }
    check(
        &mut checks,
        fallback == 2,
        "only two proven grass fallback bindings",
    )?;
    check(
        &mut checks,
        images.len() == 22,
        "twenty-two original texture resources",
    )?;
    check(
        &mut checks,
        images
            .values()
            .map(|v| v["mips"].as_array().unwrap().len())
            .sum::<usize>()
            == 216,
        "all 216 original stored mips",
    )?;
    let grass: Vec<_> = product
        .bindings()?
        .iter()
        .filter(|b| b.physical_model.contains("/grass_clump01_"))
        .collect();
    check(
        &mut checks,
        grass.len() == 2
            && grass[0].maps()?[0]
                .image()
                .same_allocation(grass[1].maps()?[0].image()),
        "grass two meshes share image owner",
    )?;
    let old_bytes = domain.stats()?.bytes;
    let product2 = producer.prepare(plan.clone(), authority.ticket(plan.key())?)?;
    check(
        &mut checks,
        domain.stats()?.bytes == old_bytes,
        "second product same physical assets counted once",
    )?;
    let id = product.bindings()?[0].maps()?[0].image().id();
    check(
        &mut checks,
        product
            .pin()?
            .snapshot(id)?
            .same_allocation(product2.pin()?.snapshot(id)?),
        "second product reuses immutable source payload allocation",
    )?;
    drop(product2);
    save(
        &out.join("records.json"),
        &serde_json::to_vec_pretty(
            &json!({"rows":rows,"textures":images,"biome":product.biome_records()?,"missing":product.unavailable()}),
        )?,
    )?;
    let geometry = product.bindings()?[0].geometry().clone();
    let view = product.bindings()?[0].maps()?[0].image().clone();
    drop(product);
    check(
        &mut checks,
        geometry.raw().is_ok() && view.mip(0).is_ok() && domain.stats()?.bytes == old_bytes,
        "cloned views retain complete immutable owner and pins",
    )?;
    authority.publish(2, BTreeMap::new())?;
    check(
        &mut checks,
        geometry.raw().is_err() && view.mip(0).is_err(),
        "withdrawal revokes payload views without discarding pins",
    )?;
    check(
        &mut checks,
        domain.stats()?.bytes == old_bytes,
        "revocation retains physical owners",
    )?;
    drop(geometry);
    drop(view);
    check(
        &mut checks,
        domain.stats()?.bytes == 0,
        "last cloned owner releases all pins",
    )?;
    authority.publish(3, BTreeMap::from([(plan.key().into(), plan.content())]))?;
    let (send, recv) = std::sync::mpsc::channel();
    let worker = producer.clone();
    let wp = plan.clone();
    let ticket = authority.ticket(plan.key())?;
    let join = std::thread::spawn(move || {
        send.send(worker.prepare(wp, ticket).is_err()).unwrap();
    });
    let wait = Instant::now();
    while scratch.used() == 0 && wait.elapsed() < Duration::from_secs(10) {
        std::thread::yield_now();
    }
    let observed = scratch.used() > 0;
    authority.publish(4, BTreeMap::new())?;
    let rejected = recv.recv_timeout(Duration::from_secs(30))?;
    join.join().map_err(|_| "worker panic")?;
    check(
        &mut checks,
        observed && rejected,
        "actual concurrent cancellation during source preparation rejects",
    )?;
    check(
        &mut checks,
        scratch.used() == 0 && domain.stats()?.bytes == 0,
        "cancel releases shared staging and unsubmitted pins",
    )?;
    // Synthetic pressure is reservation-only; no fake texture payload is admitted.
    let d = Domain::new();
    let st = SnapshotStore::new(d.clone())?;
    let a = Authority::from_snapshots(d.clone(), biome.sha256(), vec![biome.clone()])?;
    let p = ClutterProducer::new(
        a.source(),
        st.clone(),
        scratch.clone(),
        original.clone(),
        biome.clone(),
    )?;
    let pp = p.plan(request.clone(), qualities.clone())?;
    a.publish(1, BTreeMap::from([(pp.key().into(), pp.content())]))?;
    let pressure = st.reserve(
        &(0..8)
            .map(|i| pressure_spec(&format!("{i:02x}")))
            .collect::<Vec<_>>(),
    )?;
    let used = d.stats()?.bytes;
    check(
        &mut checks,
        p.prepare(pp.clone(), a.ticket(pp.key())?).is_err(),
        "real Domain capacity rejects complete requested textures",
    )?;
    check(
        &mut checks,
        d.stats()?.bytes == used,
        "budget failure preserves prior reservation",
    )?;
    drop(pressure);
    check(
        &mut checks,
        d.stats()?.bytes == 0,
        "pressure fixture released",
    )?;
    // Explicit one-model resource subset does not require unrequested snapshots.
    let first = &request[0];
    let mut subset = original.clone();
    subset.models.retain(|n, _| n == &first.physical);
    let p = ClutterProducer::new(a.source(), st, scratch.clone(), subset, biome.clone())?;
    let pp = p.plan(vec![first.clone()], vec![])?;
    a.publish(2, BTreeMap::from([(pp.key().into(), pp.content())]))?;
    let sub = p.prepare(pp.clone(), a.ticket(pp.key())?)?;
    check(
        &mut checks,
        sub.bindings()?.len() == 1 && sub.biome_records()?.is_empty(),
        "explicit resource subset no automatic quality",
    )?;
    a.close();
    check(
        &mut checks,
        sub.check().is_err(),
        "source close revokes prepared asset product",
    )?;
    drop(sub);
    check(
        &mut checks,
        d.stats()?.bytes == 0,
        "source close and final owner release",
    )?;
    let foreign_ticket = foreign.ticket(plan.key())?;
    authority.close();
    foreign.close();
    check(
        &mut checks,
        producer.prepare(plan.clone(), foreign_ticket).is_err(),
        "closed owner cannot prepare",
    )?;
    save(
        &out.join("receipt.json"),
        &serde_json::to_vec_pretty(
            &json!({"status":"PASS","checks":checks,"count":checks.len(),"firstPrepareSeconds":prepare_seconds,"wholeTestSeconds":start.elapsed().as_secs_f64(),"typedTextureBytes":old_bytes,"scratchPeak":scratch.peak(),"scratchFinal":scratch.used(),"domainFinal":domain.stats()?.bytes,"scope":"CPU original resource and source biome metadata only; no placement/render/publish"}),
        )?,
    )?;
    Ok(())
}
