//! CPU-only retained source corpus harness. No runtime converter or catalog writer.
use d2r_map::{
    authority::*,
    encoded::{LocalResolver, Reference, Resolver, VerifiedWorld, WindowValidator},
    grass_height::{HeightProducer, SCRATCH_BYTES, ScratchBudget},
    runtime_grass::RuntimeGrassProducer,
    snapshot::Snapshot,
    terrain::{Bounds, CatalogInput, SceneInput, TerrainScene},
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
fn read(p: &Path) -> Result<Value, Any> {
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
fn save(p: &Path, v: &Value) -> Result<(), Any> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(p)?;
    f.write_all(&serde_json::to_vec_pretty(v)?)?;
    Ok(())
}
fn load(v: &Value) -> Result<Snapshot, Any> {
    Ok(LocalResolver.resolve(&Reference::parse(v)?)?)
}
fn hex(v: impl AsRef<[u8]>) -> String {
    v.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}
fn check(c: &mut Vec<String>, ok: bool, label: &str) -> Result<(), Any> {
    if !ok {
        return Err(format!("FAIL {label}").into());
    }
    println!("PASS {label}");
    c.push(label.into());
    Ok(())
}
fn stats(s: Stats) -> Value {
    json!({"bytes":s.bytes,"assets":s.assets,"peak_bytes":s.peak_bytes})
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
fn run() -> Result<(), Any> {
    let args: Vec<_> = std::env::args_os().collect();
    let config = PathBuf::from(args.get(1).ok_or("terrain config")?);
    let oracle = PathBuf::from(args.get(2).ok_or("height oracle")?);
    let owner_path = PathBuf::from(args.get(3).ok_or("owner input")?);
    let out = PathBuf::from(args.get(4).ok_or("fresh output")?);
    if out.exists() {
        return Err("fresh output required".into());
    }
    fs::create_dir_all(&out)?;
    let profile_path = PathBuf::from(args.get(5).ok_or("runtime profile oracle")?);
    let profile = read(&profile_path)?;
    let start = Instant::now();
    let c = read(&config)?;
    let o = read(&oracle)?;
    let owner = read(&owner_path)?;
    let active = &owner["active"];
    let input = SceneInput {
        assembly: load(&c["assembly"])?,
        anchor: load(&c["anchor"])?,
        catalogs: c["catalogs"]
            .as_array()
            .ok_or("catalogs")?
            .iter()
            .map(|v| {
                Ok(CatalogInput {
                    assets: load(&v["assets"])?,
                    mesh: load(&v["mesh"])?,
                    materials: load(&v["materials"])?,
                })
            })
            .collect::<Result<Vec<_>, Any>>()?,
    };
    let d = Domain::new();
    let store = SnapshotStore::new(d.clone())?;
    let world = VerifiedWorld::load(
        &mut LocalResolver,
        active,
        &Reference::parse(&owner["originalCatalog"])?,
    )?;
    let a = Authority::from_snapshots(d.clone(), input.assembly.sha256(), world.facts())?;
    let base = read(Path::new(
        active["runtimeStorage"]["manifest"]["path"]
            .as_str()
            .unwrap(),
    ))?;
    let validator = WindowValidator::new(
        a.source(),
        store.clone(),
        PathBuf::from(
            base["windows"]
                .as_object()
                .unwrap()
                .values()
                .next()
                .unwrap()["inputs"][0]["storeRoot"]
                .as_str()
                .unwrap(),
        ),
        PathBuf::from(owner["inputRoot"].as_str().unwrap()),
        world,
    )?;
    let baseline_start = Instant::now();
    let old = validator.pin_base(&mut LocalResolver)?;
    let baseline_seconds = baseline_start.elapsed().as_secs_f64();
    let baseline = d.stats()?;
    let scene = TerrainScene::new(a.source(), input.clone())?;
    let keys = ["288-16", "208-16", "208-32"];
    let bounds = |key: &str| {
        let q: Vec<f64> = key
            .split('-')
            .map(|n| n.parse::<f64>().unwrap() * 10.)
            .collect();
        Bounds {
            min_x: q[0],
            max_x: q[0] + 160.,
            min_z: q[1],
            max_z: q[1] + 160.,
        }
    };
    let mut demand = keys
        .iter()
        .map(|k| Ok((k.to_string(), scene.demand_content(bounds(k))?)))
        .collect::<Result<BTreeMap<_, _>, Any>>()?;
    a.publish(1, demand.clone())?;
    let geometry = keys
        .iter()
        .map(|k| scene.prepare(a.ticket(k)?, bounds(k)))
        .collect::<Result<Vec<_>, _>>()?;
    let scratch = ScratchBudget::new(SCRATCH_BYTES)?;
    let producer = HeightProducer::new(a.source(), store.clone(), scratch.clone())?;
    let mut plans = Vec::new();
    let mut preheight = Vec::new();
    let mut proofs = Vec::new();
    for (i, row) in o["outputs"].as_array().unwrap().iter().enumerate() {
        let pre = load(&row["preheight"])?;
        let proof = load(&row["receipt"])?;
        let union = if i == 0 {
            vec![geometry[0].clone()]
        } else {
            vec![geometry[1].clone(), geometry[2].clone()]
        };
        let p = producer.plan(
            union,
            if i == 2 { 1 } else { 0 },
            pre.clone(),
            proof.clone(),
        )?;
        demand.insert(p.key().into(), p.content());
        plans.push(p);
        preheight.push(pre);
        proofs.push(proof);
    }
    a.publish(2, demand.clone())?;
    let mut heights = Vec::new();
    for p in &plans {
        heights.push(producer.prepare(p.clone(), a.ticket(p.key())?)?);
    }
    let before = d.stats()?;
    let template = load(&profile["template"])?;
    let wind = load(&profile["wind"])?;
    let runtime = RuntimeGrassProducer::new(
        a.source(),
        template.clone(),
        template.sha256(),
        wind.clone(),
        wind.sha256(),
    )?;
    let rp = heights
        .iter()
        .map(|h| runtime.plan(h.clone()))
        .collect::<Result<Vec<_>, _>>()?;
    for p in &rp {
        demand.insert(p.key().into(), p.content());
    }
    a.publish(3, demand.clone())?;
    let mut checks = Vec::new();
    let mut outputs = Vec::new();
    let mut products = Vec::new();
    for (i, p) in rp.iter().enumerate() {
        let t = Instant::now();
        let product = runtime.prepare(p.clone(), a.ticket(p.key())?)?;
        let seconds = t.elapsed().as_secs_f64();
        let row = &profile["rows"][i];
        let shaders = [
            hex(Sha256::digest(product.compute_shader().read()?)),
            hex(Sha256::digest(product.vertex_shader().read()?)),
        ];
        check(
            &mut checks,
            json!(shaders) == profile["shaderSHA256"],
            &format!("{} exact source CS/VS IDs", keys[i]),
        )?;
        let ad = product.atlas_descriptor();
        let mip_hashes = product
            .atlas_subresources()
            .iter()
            .map(|s| Ok(hex(Sha256::digest(s.read()?))))
            .collect::<Result<Vec<_>, Any>>()?;
        check(
            &mut checks,
            json!([ad.width, ad.height, ad.layers, ad.mips]) == profile["atlasShape"]
                && ad.format == d2r_map::inputs::Format::Rgba8Srgb
                && ad.view == d2r_map::inputs::View::Texture2dArray
                && json!(mip_hashes) == profile["atlasSHA256"],
            &format!(
                "{} exact 110 layer-major atlas mip ranges and format29",
                keys[i]
            ),
        )?;
        let wind_sha = hex(Sha256::digest(product.wind().read()?));
        check(
            &mut checks,
            wind_sha == profile["windPayloadSHA256"] && product.wind().len() == 32,
            "exact original wind32B; no selected default",
        )?;
        let constants = product
            .constants()
            .iter()
            .map(|c| Ok(hex(Sha256::digest(c.view().read()?))))
            .collect::<Result<Vec<_>, Any>>()?;
        check(
            &mut checks,
            json!(constants) == row["constants"]
                && product
                    .constants()
                    .iter()
                    .map(|c| c.slot)
                    .collect::<Vec<_>>()
                    == [10, 3, 11, 2],
            &format!("{} exact CB10/3/11/2 bytes", keys[i]),
        )?;
        let mut tex = Vec::new();
        for (j, t) in product.compute_inputs().iter().enumerate() {
            let d = &t.descriptor;
            let mut h = Sha256::new();
            for s in t.subresources() {
                h.update(s.read()?)
            }
            let v = json!({"slot":d.slot,"shape":[d.width,d.height,d.layers,d.mips],"array":d.view==d2r_map::inputs::View::Texture2dArray,"sha256":hex(h.finalize()),"bytes":t.subresources().iter().map(|s|s.len()).sum::<usize>()});
            check(
                &mut checks,
                v == row["textures"][j] && d.format == d2r_map::inputs::Format::Rgba32Float,
                &format!("{} exact Compute slot{} view/payload", keys[i], d.slot),
            )?;
            tex.push(v);
        }
        let own: Vec<u8> = product
            .ownership()?
            .flatten()
            .flat_map(f32::to_le_bytes)
            .collect();
        check(
            &mut checks,
            hex(Sha256::digest(&own)) == row["ownershipSHA256"]
                && own.len() / 24 == row["triangleCount"].as_u64().unwrap() as usize,
            &format!(
                "{} newly generated target ownership, not template crop",
                keys[i]
            ),
        )?;
        check(
            &mut checks,
            product.captured_template_path() == profile["templatePath"]
                && product.extent() == [1152, 1152]
                && product.capacity() == 1152 * 1152,
            "captured path unchanged/provenance only; typed final height binding",
        )?;
        check(
            &mut checks,
            product
                .compute_shader()
                .same_allocation(product.vertex_shader())
                && product
                    .compute_shader()
                    .same_allocation(&product.atlas_subresources()[0])
                && product.constants()[0]
                    .view()
                    .same_allocation(&product.compute_inputs()[1].subresources()[0]),
            "source shader/atlas and preheight ranges share original Arc allocations",
        )?;
        check(
            &mut checks,
            product.pin()?.same_domain(&d) && d.stats()?.bytes == before.bytes,
            "same Domain height pin; no duplicated payload reservation",
        )?;
        outputs.push(json!({"key":keys[i],"shaderSHA256":shaders,"atlasSHA256":mip_hashes,"constants":constants,"textures":tex,"ownershipSHA256":hex(Sha256::digest(&own)),"prepareSeconds":seconds}));
        products.push(product);
    }
    check(
        &mut checks,
        products[0]
            .compute_shader()
            .same_allocation(products[1].compute_shader()),
        "three products retain one source template allocation",
    )?;
    let duplicate = runtime.prepare(rp[0].clone(), a.ticket(rp[0].key())?)?;
    check(
        &mut checks,
        duplicate.compute_inputs()[3].subresources()[0]
            .same_allocation(&products[0].compute_inputs()[3].subresources()[0])
            && d.stats()?.bytes == before.bytes,
        "multiple product handles share exact height payload/pin bytes once",
    )?;
    let foreign = Authority::from_snapshots(
        d.clone(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )?;
    foreign.publish(1, demand.clone())?;
    check(
        &mut checks,
        runtime
            .prepare(rp[0].clone(), foreign.ticket(rp[0].key())?)
            .is_err(),
        "same identity/content/Domain foreign Epoch ticket rejects",
    )?;
    let fp = RuntimeGrassProducer::new(
        foreign.source(),
        template.clone(),
        template.sha256(),
        wind.clone(),
        wind.sha256(),
    )?;
    check(
        &mut checks,
        fp.plan(heights[0].clone()).is_err(),
        "foreign source producer rejects height lineage",
    )?;
    check(
        &mut checks,
        RuntimeGrassProducer::new(
            a.source(),
            template.clone(),
            [1; 32],
            wind.clone(),
            wind.sha256(),
        )
        .is_err()
            && RuntimeGrassProducer::new(
                a.source(),
                template.clone(),
                template.sha256(),
                wind.clone(),
                [1; 32],
            )
            .is_err(),
        "wrong expected template/wind identity rejects",
    )?;
    let other = RuntimeGrassProducer::new(
        a.source(),
        template.clone(),
        template.sha256(),
        wind.clone(),
        wind.sha256(),
    )?;
    check(
        &mut checks,
        other
            .prepare(rp[0].clone(), a.ticket(rp[0].key())?)
            .is_err(),
        "foreign plan producer rejects",
    )?;
    let held = products[0].atlas_subresources()[0].clone();
    let pinned = products[0].pin()?;
    let mut less = demand.clone();
    less.remove(rp[0].key());
    a.publish(4, less)?;
    check(
        &mut checks,
        held.read().is_err()
            && products[0].check().is_err()
            && products[1].check().is_ok()
            && pinned.check().is_ok()
            && d.stats()?.bytes == before.bytes,
        "runtime withdrawal revokes reads only, preserves independent height/source pins",
    )?;
    a.publish(5, demand.clone())?;
    check(
        &mut checks,
        held.read().is_err(),
        "reintroduced key cannot resurrect old product ticket",
    )?;
    let fresh = runtime.prepare(rp[0].clone(), a.ticket(rp[0].key())?)?;
    let mut no_height = demand.clone();
    no_height.remove(plans[0].key());
    a.publish(6, no_height)?;
    check(
        &mut checks,
        fresh.check().is_err() && d.stats()?.bytes == before.bytes,
        "height dependency withdrawal revokes runtime despite unchanged runtime key",
    )?;
    a.close();
    check(
        &mut checks,
        products.iter().all(|p| p.check().is_err()) && pinned.check().is_ok(),
        "closed source revokes access without discarding content pin",
    )?;
    drop(held);
    drop(pinned);
    drop(duplicate);
    drop(fresh);
    drop(products);
    drop(rp);
    drop(heights);
    check(
        &mut checks,
        d.stats()?.bytes == baseline.bytes,
        "runtime/height retirement releases only new output pins",
    )?;
    drop(old);
    check(
        &mut checks,
        d.stats()?.bytes == 0,
        "old source pins release at final retirement",
    )?;
    save(
        &out.join("receipt.json"),
        &json!({"schema":"rust-runtime-grass07-actual/v1","checks":checks,"outputs":outputs,"baseline":stats(baseline),"beforeRuntime":stats(before),"final":stats(d.stats()?),"scratch":scratch.stats(),"baselineSeconds":baseline_seconds,"wallSeconds":start.elapsed().as_secs_f64(),"sourceTemplateBytes":template.len(),"sourceTemplateOutsideTypedBudget":true,"scope":"CPU source grass ingredients only; no GPU/ReadyWindow/bank-foliage/PS-lighting/native seed claims"}),
    )?;
    Ok(())
}
