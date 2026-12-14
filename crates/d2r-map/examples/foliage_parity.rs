//! CPU-only retained source corpus harness. No runtime converter or catalog writer.
use d2r_map::{
    authority::*,
    bank::{MAX_STAGING_BYTES, OriginalInputs, StagingBudget},
    encoded::{LocalResolver, Reference, Resolver, VerifiedWorld, WindowValidator},
    foliage::{FoliageProducer, ShaderInputs},
    snapshot::Snapshot,
    terrain::{CatalogInput, SceneInput},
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
fn fixture_spec(seed: u8) -> AssetSpec {
    let shape = json!({"kind":2,"width":2304,"height":2304,"layers":1,"mips":1,"format":2,"resourceDimension":"texture2d","sampleCount":1,"sampleQuality":0,"resourceFlags":0,"viewDimension":"texture2d","componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,"firstArraySlice":0,"arraySize":1,"planeSlice":0,"minLODClamp":0});
    let payload = hex([seed; 32]);
    let lengths = json!([84934656]);
    let identity = json!({"shape":shape,"lengths":lengths,"payloadSHA256":payload});
    let mut h = Sha256::new();
    h.update(b"d2rvs/texture-asset49/v1\0");
    h.update(serde_json::to_vec(&identity).unwrap());
    let id = hex(h.finalize());
    AssetSpec::from_declaration(&json!({"id":id,"path":format!("assets/{}/{}.bin",&id[..2],id),"shape":shape,"lengths":lengths,"payloadSHA256":payload,"bytes":84934656})).unwrap()
}
fn small_fixture_spec(seed: u8) -> AssetSpec {
    let shape = json!({"kind":2,"width":1024,"height":512,"layers":1,"mips":1,"format":2,"resourceDimension":"texture2d","sampleCount":1,"sampleQuality":0,"resourceFlags":0,"viewDimension":"texture2d","componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,"firstArraySlice":0,"arraySize":1,"planeSlice":0,"minLODClamp":0});
    let payload = hex([seed; 32]);
    let lengths = json!([8388608]);
    let identity = json!({"shape":shape,"lengths":lengths,"payloadSHA256":payload});
    let mut h = Sha256::new();
    h.update(b"d2rvs/texture-asset49/v1\0");
    h.update(serde_json::to_vec(&identity).unwrap());
    let id = hex(h.finalize());
    AssetSpec::from_declaration(&json!({"id":id,"path":format!("assets/{}/{}.bin",&id[..2],id),"shape":shape,"lengths":lengths,"payloadSHA256":payload,"bytes":8388608})).unwrap()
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
    let start = Instant::now();
    let profile = read(&config)?;
    let c = read(Path::new(profile["sceneInput"]["path"].as_str().unwrap()))?;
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
    let originals = OriginalInputs {
        models: profile["models"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| Ok((k.clone(), load(&v["reference"])?)))
            .collect::<Result<BTreeMap<_, _>, Any>>()?,
        textures: profile["textures"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| Ok((k.clone(), load(&v["reference"])?)))
            .collect::<Result<BTreeMap<_, _>, Any>>()?,
    };
    let shaders = ShaderInputs {
        vertex: load(&profile["shaders"]["vertex"])?,
        pixel: load(&profile["shaders"]["pixel"])?,
    };
    let scratch = StagingBudget::new(MAX_STAGING_BYTES)?;
    let producer = FoliageProducer::new(
        a.source(),
        store.clone(),
        scratch.clone(),
        input.clone(),
        originals.clone(),
        shaders.clone(),
    )?;
    let keys = [(288, 16), (208, 16), (208, 32)];
    let mut plans = Vec::new();
    let mut demand = BTreeMap::new();
    for (x, z) in keys {
        let plan = producer.plan(x, z)?;
        demand.insert(plan.key().into(), plan.content());
        plans.push(plan);
    }
    a.publish(1, demand.clone())?;
    let mut checks = Vec::new();
    let mut pressure = (1..=7).map(fixture_spec).collect::<Vec<_>>();
    pressure.push(small_fixture_spec(8));
    let reservations = store.reserve(&pressure)?;
    let reserved = d.stats()?.bytes;
    let rejected = producer.prepare(plans[0].clone(), a.ticket(plans[0].key())?);
    let outcome = match &rejected {
        Ok(p) => format!("accepted {} draws", p.draws()?.len()),
        Err(e) => e.to_string(),
    };
    save(
        &out.join("budget-probe.json"),
        &json!({"outcome":outcome,"reserved":reserved,"current":stats(d.stats()?),"scratch":scratch.used()}),
    )?;
    println!("budget probe: {outcome}");
    check(
        &mut checks,
        matches!(
            rejected,
            Err(d2r_map::bank::Error::Authority(
                d2r_map::authority::Error::Budget
            ))
        ) && d.stats()?.bytes == reserved
            && scratch.used() == 0,
        "late typed-budget rejection preserves all old owners and releases scratch",
    )?;
    drop(reservations);
    check(
        &mut checks,
        d.stats()?.bytes == baseline.bytes,
        "unfilled test reservations release without second pool",
    )?;
    let concurrent = std::thread::scope(|scope| -> Result<bool, Any> {
        let plan = plans[0].clone();
        let ticket = a.ticket(plan.key())?;
        let p = producer.clone();
        let job = scope.spawn(move || p.prepare(plan, ticket));
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while scratch.used() == 0 && !job.is_finished() && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_micros(100));
        }
        let observed = scratch.used() > 0;
        let mut less = demand.clone();
        less.remove(plans[0].key());
        a.publish(2, less)?;
        let result = job.join().unwrap();
        Ok(observed && result.is_err())
    })?;
    check(
        &mut checks,
        concurrent && d.stats()?.bytes == baseline.bytes && scratch.used() == 0,
        "actual preparation cancellation during shared texture staging publishes no product/new pin",
    )?;
    a.publish(3, demand.clone())?;
    let mut products = Vec::new();
    let mut outputs = Vec::new();
    for (i, p) in plans.iter().enumerate() {
        let start = Instant::now();
        let product = producer.prepare(p.clone(), a.ticket(p.key())?)?;
        let seconds = start.elapsed().as_secs_f64();
        let row = &o["outputs"][i];
        let expected = row["draws"].as_array().unwrap();
        check(
            &mut checks,
            hex(Sha256::digest(product.vertex_shader()?)) == profile["shaders"]["vertex"]["sha256"]
                && hex(Sha256::digest(product.pixel_shader()?))
                    == profile["shaders"]["pixel"]["sha256"]
                && product.required_frame_inputs().len() == 5,
            "exact source shader identities; missing frame globals explicit",
        )?;
        let draws = product.draws()?;
        check(
            &mut checks,
            draws.len() == expected.len()
                && product.exclusions().len() == row["skips"].as_array().unwrap().len(),
            &format!("{} exact draw/exclusion counts", p.key()),
        )?;
        let mut result = Vec::new();
        let mut normal_differences = 0;
        let mut signed_zero_differences = 0;
        let mut nonzero_differences = 0;
        let mut geometry_ids = BTreeMap::new();
        for (draw, want) in draws.iter().zip(expected) {
            if draw.instance as u64 != want["instance"].as_u64().unwrap()
                || draw.source != want["source"]
                || draw.part != want["part"]
                || draw.entity != want["entity"]
            {
                return Err("source draw identity/order mismatch".into());
            }
            let lineage = draw
                .source_lineage()
                .ok_or("missing exact source lineage")?;
            let mut value = serde_json::to_value(lineage)?;
            if value.as_object_mut().unwrap().remove("assembly_sha256")
                != Some(serde_json::to_value(input.assembly.sha256())?)
            {
                return Err("source assembly lineage mismatch".into());
            }
            if value != want["lineage"] {
                save(&out.join("lineage-mismatch.json"),&json!({"actual":value,"expected":want["lineage"]}))?;
                return Err(format!(
                    "source material/model/declared biome lineage mismatch {}",
                    draw.source
                )
                .into());
            }
            let g = draw.geometry();
            let raw = g.raw()?;
            let ge = &o["geometry"][want["geometry"].as_str().unwrap()];
            let index_bytes: Vec<u8> = g.indices()?.iter().flat_map(|v| v.to_le_bytes()).collect();
            if hex(Sha256::digest(raw.bytes())) != ge["vertexSHA256"]
                || hex(Sha256::digest(&index_bytes)) != ge["indexSHA256"]
            {
                return Err(format!("raw original geometry mismatch {}", draw.source).into());
            }
            for (f, e) in raw.fields().iter().zip(ge["fields"].as_array().unwrap()) {
                if f.name != e["name"]
                    || f.scalar_kind_name().unwrap() != e["type"]
                    || f.array_len as u64 != e["arraySize"].as_u64().unwrap()
                    || f.offset as u64 != e["offset"].as_u64().unwrap()
                    || f.byte_size as u64 != e["size"].as_u64().unwrap()
                {
                    return Err("raw declaration mismatch".into());
                }
            }
            let world: Vec<u8> = draw
                .world
                .iter()
                .flatten()
                .flat_map(|v| (*v as f32).to_le_bytes())
                .collect();
            let normal: Vec<u8> = draw
                .normal
                .iter()
                .flatten()
                .flat_map(|v| (*v as f32).to_le_bytes())
                .collect();
            if hex(Sha256::digest(&world)) != want["worldF32SHA256"] {
                return Err(format!("world f32 mismatch {}", draw.source).into());
            }
            if hex(Sha256::digest(&normal)) != want["normalF32SHA256"] {
                normal_differences += 1;
            }
            for y in 0..3 {
                for x in 0..3 {
                    let a = draw.normal[y][x] as f32;
                    let b = want["normal"][y][x].as_f64().unwrap() as f32;
                    if a.to_bits() != b.to_bits() {
                        if a == 0. && b == 0. {
                            signed_zero_differences += 1;
                        } else {
                            nonzero_differences += 1;
                        }
                    }
                }
            }
            if draw.determinant_sign as f64 != want["determinantSign"].as_f64().unwrap() {
                return Err("determinant sign mismatch".into());
            }
            for (binding, want) in draw
                .materials()
                .iter()
                .zip(want["maps"].as_array().unwrap())
            {
                if binding.slot as u64 != want["slot"].as_u64().unwrap()
                    || binding.logical_name != want["logical"]
                {
                    return Err("material map association mismatch".into());
                }
                let tex = &profile["textures"][&binding.logical_name];
                let image = binding.image();
                let mut h = Sha256::new();
                for mip in 0..image.mip_count() {
                    let data = image.mip(mip)?;
                    if hex(Sha256::digest(data)) != tex["mipSHA256"][mip] {
                        return Err("original texture mip mismatch".into());
                    }
                    h.update(data);
                }
                let desc = image.descriptor();
                if hex(h.finalize()) != tex["payloadSHA256"]
                    || desc["shape"]["format"] != tex["format"]
                    || desc["shape"]["width"] != tex["width"]
                    || desc["shape"]["height"] != tex["height"]
                    || desc["shape"]["mips"] != tex["mips"]
                {
                    return Err("texture view/payload mismatch".into());
                }
            }
            let key = (draw.source.clone(), draw.part.clone());
            if let Some(old) = geometry_ids.get(&key) {
                if !g.same_allocation(old) {
                    return Err("duplicate geometry allocation for instances".into());
                }
            } else {
                geometry_ids.insert(key, g.clone());
            }
            result.push(json!({"instance":draw.instance,"source":draw.source,"part":draw.part,"geometryID":hex(g.id()),"rawVertexSHA256":hex(Sha256::digest(raw.bytes())),"indicesSHA256":hex(Sha256::digest(&index_bytes)),"sourceIndices":g.source_indices()?.len(),"selectedGroup":g.topology_group(),"worldSHA256":hex(Sha256::digest(&world)),"normalSHA256":hex(Sha256::digest(&normal)),"normal":draw.normal,"expectedNormal":want["normal"],"sourceVertexScale":g.vertex_scale(),"lineage":lineage}));
        }
        check(
            &mut checks,
            serde_json::to_value(product.exclusions())? == row["skips"],
            "exact original exclusion reasons/order",
        )?;
        check(
            &mut checks,
            true,
            "all original raw VB/IB/declarations/maps/mips and exact source-chain/material/declared-biome identities",
        )?;
        save(
            &out.join(format!("{}-comparison.json", row["key"].as_str().unwrap())),
            &json!({"normalDifferences":normal_differences,"signedZeroComponents":signed_zero_differences,"nonzeroDifferences":nonzero_differences,"draws":result}),
        )?;
        check(
            &mut checks,
            nonzero_differences == 0,
            "cofactor inverse-transpose nonzero f32 values exact; signed-zero byte gap recorded",
        )?;
        check(
            &mut checks,
            scratch.used() == 0 && product.pin()?.same_domain(&d),
            "staging released; same Domain texture pin",
        )?;
        outputs.push(json!({"key":row["key"],"prepareSeconds":seconds,"draws":result,"exclusions":product.exclusions(),"domain":stats(d.stats()?),"uniqueGeometry":geometry_ids.len(),"normalDifferences":normal_differences,"signedZeroComponents":signed_zero_differences,"nonzeroDifferences":nonzero_differences}));
        products.push(product);
    }
    let before = d.stats()?;
    let mut texture_owners = BTreeMap::new();
    let mut shared = 0;
    for p in &products {
        for draw in p.draws()? {
            for b in draw.materials() {
                let image = b.image();
                let address = image.mip(0)?.as_ptr() as usize;
                if let Some(old) = texture_owners.insert(image.id(), address) {
                    if old != address {
                        return Err("same typed image ID has duplicate payload allocation".into());
                    }
                    shared += 1;
                }
            }
        }
    }
    check(
        &mut checks,
        shared > 0,
        "same physical typed images share payload Arc across materials and windows",
    )?;

    let foreign = Authority::from_snapshots(
        d.clone(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )?;
    foreign.publish(1, demand.clone())?;
    check(
        &mut checks,
        producer
            .prepare(plans[0].clone(), foreign.ticket(plans[0].key())?)
            .is_err(),
        "same identity/content/Domain foreign Epoch rejected",
    )?;
    let short = StagingBudget::new(0)?;
    let short_prod = FoliageProducer::new(
        a.source(),
        store.clone(),
        short.clone(),
        input.clone(),
        originals.clone(),
        shaders.clone(),
    )?;
    let short_plan = short_prod.plan(288, 16)?;
    check(
        &mut checks,
        short_prod
            .prepare(short_plan, a.ticket(plans[0].key())?)
            .is_err()
            && short.used() == 0
            && d.stats()?.bytes == before.bytes,
        "staging rejection before texture decoding preserves old pins",
    )?;
    let oldview = products[0].draws()?[0].geometry().clone();
    let oldimage = products[0].draws()?[0].materials()[0].image().clone();
    let pin = products[0].pin()?;
    let mut less = demand.clone();
    less.remove(plans[0].key());
    a.publish(4, less)?;
    check(
        &mut checks,
        oldview.raw().is_err()
            && oldimage.mip(0).is_err()
            && pin.check().is_ok()
            && d.stats()?.bytes == before.bytes,
        "withdrawal revokes payload access without dropping in-flight pin",
    )?;
    a.publish(5, demand)?;
    check(
        &mut checks,
        oldview.raw().is_err(),
        "same key reintroduction cannot resurrect old product",
    )?;
    a.close();
    check(
        &mut checks,
        products.iter().all(|p| p.check().is_err()),
        "source close revokes every product",
    )?;
    drop(oldview);
    drop(oldimage);
    drop(pin);
    drop(products);
    check(
        &mut checks,
        d.stats()?.bytes == baseline.bytes,
        "product retirement restores old baseline pins",
    )?;
    drop(old);
    check(
        &mut checks,
        d.stats()?.bytes == 0 && scratch.used() == 0,
        "final raw pins and scratch zero",
    )?;
    save(
        &out.join("receipt.json"),
        &json!({"schema":"rust-foliage09-actual/v1","checks":checks,"outputs":outputs,"baseline":stats(baseline),"final":stats(d.stats()?),"baselineSeconds":baseline_seconds,"wallSeconds":start.elapsed().as_secs_f64(),"scratchPeak":scratch.peak(),"scope":"source FoliageMaterial raw24 CPU product, retained admission rules, no shader/tessellation/GPU/native seed or ReadyWindow claim"}),
    )?;
    Ok(())
}
