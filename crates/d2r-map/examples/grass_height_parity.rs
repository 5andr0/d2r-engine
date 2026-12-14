//! CPU-only retained source corpus harness. No runtime converter or catalog writer.
use d2r_assets::source::AssetBytes;
use d2r_map::{
    authority::*,
    encoded::{LocalResolver, Reference, Resolver, VerifiedWorld, WindowValidator},
    grass_height::{HeightProducer, SCRATCH_BYTES, ScratchBudget},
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
fn snapshot(bytes: Vec<u8>) -> Snapshot {
    let a = AssetBytes::new("test-fixture", bytes);
    Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap()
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
    let mut checks = Vec::new();
    let mut outputs = Vec::new();
    let mut held = Vec::new();
    check(
        &mut checks,
        old.len() == 6 && baseline.bytes == 1542637856,
        "actual six old source-window owners in same Domain",
    )?;
    // These are explicit unfilled test reservations, never source assets/ready pins.
    let reservations = store.reserve(&(1..=7).map(fixture_spec).collect::<Vec<_>>())?;
    let reserved = d.stats()?.bytes;
    let rejected = producer.prepare(plans[0].clone(), a.ticket(plans[0].key())?);
    check(
        &mut checks,
        matches!(
            rejected,
            Err(d2r_map::grass_height::Error::Authority(
                d2r_map::authority::Error::Budget
            ))
        ) && d.stats()?.bytes == reserved
            && scratch.stats().used == 0,
        "post-compute output budget rejection preserves old pins and reservations",
    )?;
    drop(reservations);
    check(
        &mut checks,
        d.stats()?.bytes == baseline.bytes,
        "unfilled fixture reservations release without extra source pool",
    )?;
    let during_ticket = a.ticket(plans[0].key())?;
    let during = std::thread::scope(|scope| {
        let p = producer.clone();
        let plan = plans[0].clone();
        let job = scope.spawn(move || p.prepare(plan, during_ticket));
        while scratch.stats().used == 0 && !job.is_finished() {
            std::thread::yield_now()
        }
        let observed = scratch.stats().used == SCRATCH_BYTES;
        let mut withdrawn = demand.clone();
        withdrawn.remove(plans[0].key());
        a.publish(3, withdrawn).unwrap();
        (observed, job.join().unwrap().is_err())
    });
    check(
        &mut checks,
        during.0 && during.1 && scratch.stats().used == 0 && d.stats()?.bytes == baseline.bytes,
        "actual concurrent cancellation after scratch acquisition prevents admission",
    )?;
    a.publish(4, demand.clone())?;
    for (i, row) in o["outputs"].as_array().unwrap().iter().enumerate() {
        let t = Instant::now();
        let h = producer.prepare(plans[i].clone(), a.ticket(plans[i].key())?)?;
        let seconds = t.elapsed().as_secs_f64();
        let expected = load(&row["texture"])?;
        let actual = h.texture()?;
        let differing = actual
            .iter()
            .zip(expected.bytes())
            .filter(|(a, b)| a != b)
            .count();
        let mut hash = Sha256::new();
        for part in h.input_chunks()? {
            hash.update(part)
        }
        let input_sha = hex(hash.finalize());
        let ownership: Vec<u8> = h
            .ownership()?
            .flatten()
            .flat_map(f32::to_le_bytes)
            .collect();
        let own = load(&row["ownership"])?;
        let rec = json!({"key":keys[i],"textureSHA256":hex(Sha256::digest(actual)),"inputSHA256":input_sha,"textureExact":actual==expected.bytes(),"differentBytes":differing,"ownershipSHA256":hex(Sha256::digest(&ownership)),"stats":h.stats(),"prepareSeconds":seconds,"domain":stats(d.stats()?),"scratch":scratch.stats()});
        save(&out.join(format!("{}-comparison.json", keys[i])), &rec)?;
        check(
            &mut checks,
            differing == 0,
            &format!("{} full t41 byte equality", keys[i]),
        )?;
        check(
            &mut checks,
            input_sha == row["inputSHA256"],
            &format!("{} full input logical SHA with unchanged prefix", keys[i]),
        )?;
        check(
            &mut checks,
            ownership == own.bytes(),
            &format!("{} exact target ownership triangles", keys[i]),
        )?;
        check(
            &mut checks,
            h.stats().covered_texels == row["covered"].as_u64().unwrap()
                && h.stats().min_height as f64 == row["heightRange"][0].as_f64().unwrap()
                && h.stats().max_height as f64 == row["heightRange"][1].as_f64().unwrap(),
            &format!("{} covered count and height extrema", keys[i]),
        )?;
        check(
            &mut checks,
            h.pin()?.same_domain(&d) && scratch.stats().used == 0,
            "same Domain output admission and scratch release",
        )?;
        outputs.push(rec);
        held.push(h);
    }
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
        "same identity/content/Domain foreign Epoch rejects",
    )?;
    let other = HeightProducer::new(a.source(), store.clone(), scratch.clone())?;
    check(
        &mut checks,
        other
            .prepare(plans[0].clone(), a.ticket(plans[0].key())?)
            .is_err(),
        "foreign producer plan rejects",
    )?;
    check(
        &mut checks,
        HeightProducer::new(
            a.source(),
            SnapshotStore::new(Domain::new())?,
            scratch.clone(),
        )
        .is_err(),
        "foreign Domain store rejects",
    )?;
    let rev = producer.plan(
        vec![geometry[2].clone(), geometry[1].clone()],
        1,
        preheight[1].clone(),
        proofs[1].clone(),
    )?;
    check(
        &mut checks,
        rev.content() != plans[1].content(),
        "ordered union identity remains distinct",
    )?;
    check(
        &mut checks,
        producer.prepare(rev, a.ticket(plans[1].key())?).is_err(),
        "wrong union with current target ticket rejects",
    )?;
    check(
        &mut checks,
        producer
            .plan(
                vec![geometry[0].clone()],
                0,
                preheight[1].clone(),
                proofs[0].clone(),
            )
            .is_err(),
        "wrong preheight hash rejects",
    )?;
    let mut wrong: Value = serde_json::from_slice(proofs[0].bytes())?;
    wrong["sourceAssembly"]["sha256"] = json!("01".repeat(32));
    check(
        &mut checks,
        producer
            .plan(
                vec![geometry[0].clone()],
                0,
                preheight[0].clone(),
                snapshot(serde_json::to_vec(&wrong)?),
            )
            .is_err(),
        "wrong source receipt rejects",
    )?;
    let short = ScratchBudget::new(SCRATCH_BYTES - 1)?;
    let short_producer = HeightProducer::new(a.source(), store.clone(), short.clone())?;
    let sp = short_producer.plan(
        vec![geometry[0].clone()],
        0,
        preheight[0].clone(),
        proofs[0].clone(),
    )?;
    let before = d.stats()?;
    check(
        &mut checks,
        short_producer
            .prepare(sp, a.ticket(plans[0].key())?)
            .is_err()
            && short.stats().used == 0
            && d.stats()?.bytes == before.bytes,
        "insufficient scratch fails before allocation; old and new pins retained",
    )?;
    let hpin = held[0].pin()?;
    let before = d.stats()?;
    let mut less = demand.clone();
    less.remove(plans[0].key());
    a.publish(5, less)?;
    check(
        &mut checks,
        producer
            .prepare(plans[0].clone(), foreign.ticket(plans[0].key())?)
            .is_err()
            && held[0].texture().is_err()
            && hpin.check().is_ok()
            && d.stats()?.bytes == before.bytes,
        "withdrawn demand revokes reads without premature pin retirement",
    )?;
    check(
        &mut checks,
        held[1].check().is_ok(),
        "unrelated current demand remains live",
    )?;
    a.close();
    check(
        &mut checks,
        held.iter().all(|h| h.check().is_err()) && d.stats()?.bytes == before.bytes,
        "source closure revokes all products but retains pins",
    )?;
    drop(hpin);
    drop(held);
    check(
        &mut checks,
        d.stats()?.bytes == baseline.bytes,
        "output retirement restores old owner bytes",
    )?;
    drop(old);
    check(
        &mut checks,
        d.stats()?.bytes == 0 && scratch.stats().used == 0,
        "all raw pins and scratch released",
    )?;
    save(
        &out.join("receipt.json"),
        &json!({"schema":"rust-grass-height06-actual/v1","checks":checks,"outputs":outputs,"baselineSeconds":baseline_seconds,"baseline":stats(baseline),"final":stats(d.stats()?),"scratch":scratch.stats(),"wallSeconds":start.elapsed().as_secs_f64(),"scope":"CPU authored height15 parity; no original native raster/seed/GPU/ReadyWindow/runtime grass publication"}),
    )?;
    Ok(())
}
