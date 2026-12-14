//! Offline original-fixture gate. No assets are embedded. Arguments are a
//! pinned native21 input JSON, its controls receipt, and a fresh output folder.
use d2r_map::{
    authority::*,
    grass, inputs,
    lease::{StoreLease, VerifiedFile},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::Path,
    time::Instant,
};
type Any = Box<dyn std::error::Error>;
fn reference(v: &Value) -> Result<VerifiedFile, Any> {
    let path = v["path"].as_str().ok_or("path")?;
    let bytes = v["bytes"].as_u64().ok_or("bytes")?;
    let sha = parse_sha(v["sha256"].as_str().ok_or("sha")?)?;
    Ok(VerifiedFile::open(path, bytes, sha)?)
}
fn read_json(f: &VerifiedFile) -> Result<Value, Any> {
    if f.len() > 32 * 1024 * 1024 {
        return Err("JSON bound".into());
    }
    let mut bytes = vec![0; f.len() as usize];
    f.read_exact_at(0, &mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}
fn open_json(path: &Path) -> Result<(VerifiedFile, Value), Any> {
    let b = fs::read(path)?;
    let f = VerifiedFile::open(path, b.len() as u64, Sha256::digest(&b).into())?;
    Ok((f, serde_json::from_slice(&b)?))
}
fn note(checks: &mut Vec<String>, ok: bool, name: &str) -> Result<(), Any> {
    if !ok {
        return Err(format!("FAIL: {name}").into());
    }
    println!("PASS {name}");
    checks.push(name.into());
    Ok(())
}
fn demand(key: &str, content: [u8; 32]) -> BTreeMap<String, [u8; 32]> {
    BTreeMap::from([(key.into(), content)])
}
fn specs(v: &Value) -> Result<Vec<AssetSpec>, Any> {
    v.as_object()
        .ok_or("assets object")?
        .values()
        .map(|v| Ok(AssetSpec::from_declaration(v)?))
        .collect()
}
fn run() -> Result<(), Any> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 4 {
        return Err("source_parity <native21 input> <native21 controls> <fresh output>".into());
    }
    let output = Path::new(&args[3]);
    if output.exists() {
        return Err("fresh output required".into());
    }
    fs::create_dir_all(output)?;
    let start = Instant::now();
    let (config_file, cfg) = open_json(Path::new(&args[1]))?;
    let (oracle_file, oracle) = open_json(Path::new(&args[2]))?;
    let mut checks = Vec::new();
    let source = reference(&cfg["sourceAssembly"])?;
    let biome = reference(&cfg["grass21"]["biome"])?;
    let biome_json = read_json(&biome)?;
    let domain = Domain::new();
    let a = Authority::new(
        domain.clone(),
        source.sha256(),
        vec![source.clone(), config_file.clone(), biome.clone()],
    )?;
    let b = Authority::new(domain.clone(), source.sha256(), vec![source.clone()])?;
    let sa = a.source();
    let sb = b.source();
    note(
        &mut checks,
        !sa.same_owner(&sb),
        "same Domain/hash have different sealed epochs",
    )?;
    let content: [u8; 32] = Sha256::digest(b"actual source fixture demand").into();
    b.publish(1, demand("208-16", content))?;
    let tb = b.ticket("208-16")?;
    note(
        &mut checks,
        sa.check_ticket(&tb) == Err(Error::ForeignEpoch),
        "foreign live epoch rejected",
    )?;
    note(
        &mut checks,
        Authority::new(domain.clone(), [0; 32], vec![source.clone()]).is_err(),
        "wrong source lease rejected",
    )?;
    note(
        &mut checks,
        Authority::new(domain.clone(), source.sha256(), vec![]).is_err(),
        "missing source lease rejected",
    )?;
    let manifest_file = reference(&cfg["initialManifest"])?;
    let manifest = read_json(&manifest_file)?;
    let mut baseline_assets = BTreeMap::new();
    let mut baseline_store = None;
    let mut metadata_leases = vec![manifest_file];
    for row in manifest["windows"].as_object().ok_or("windows")?.values() {
        for input in row["inputs"].as_array().ok_or("inputs")? {
            if input["encoding"] == "texture-reference-v1" {
                let store = input["storeRoot"].as_str().ok_or("store")?;
                if let Some(previous) = &baseline_store {
                    if previous != store {
                        return Err("multiple baseline stores".into());
                    }
                } else {
                    baseline_store = Some(store.to_string());
                }
                let file = reference(&input["reference"])?;
                let packet = read_json(&file)?;
                metadata_leases.push(file);
                for (id, decl) in packet["assets"].as_object().ok_or("packet assets")? {
                    if baseline_assets
                        .insert(id.clone(), decl.clone())
                        .is_some_and(|prior| prior != *decl)
                    {
                        return Err("baseline alias".into());
                    }
                }
            }
        }
    }
    let old_store = StoreLease::open(baseline_store.ok_or("baseline store")?)?;
    let baseline_specs: Vec<_> = baseline_assets
        .values()
        .map(AssetSpec::from_declaration)
        .collect::<Result<_, _>>()?;
    let baseline_pin = domain.reserve(&old_store, &baseline_specs)?;
    let mut baseline_files = Vec::new();
    for spec in &baseline_specs {
        baseline_files.push(VerifiedFile::open(
            old_store.asset_path(spec.id()),
            spec.bytes(),
            spec.payload_sha256(),
        )?);
    }
    let baseline = domain.stats()?;
    note(
        &mut checks,
        baseline.bytes == oracle["baseline"]["bytes"].as_u64().unwrap()
            && baseline.assets as u64 == oracle["baseline"]["assets"].as_u64().unwrap(),
        "actual six-window reservation equals native21 corpus",
    )?;
    let duplicate = domain.reserve(&old_store, &baseline_specs)?;
    note(
        &mut checks,
        domain.stats()?.bytes == baseline.bytes,
        "same physical typed assets share reservation",
    )?;
    drop(duplicate);
    let file = baseline_files[0].clone();
    let expected = file.sha256();
    let joined = std::thread::spawn(move || -> Result<[u8; 32], String> {
        let mut hash = Sha256::new();
        let mut r = file.reader();
        let mut buf = [0; 65536];
        loop {
            let n = r.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        Ok(hash.finalize().into())
    })
    .join()
    .map_err(|_| "thread panic")?
    .map_err(|e| format!("thread: {e}"))?;
    note(
        &mut checks,
        joined == expected,
        "independent cursor source lease reads across thread",
    )?;
    let actual_root = Path::new(&args[2]).parent().ok_or("receipt parent")?;
    let generated_store = StoreLease::open(actual_root.join("store"))?;
    let mut records = Vec::new();
    let mut sequence = 0;
    for record in oracle["records"].as_array().ok_or("records")? {
        let key = record["key"].as_str().ok_or("key")?;
        let (x, z) = key.split_once('-').ok_or("key separator")?;
        let window = [x.parse::<u32>()?, z.parse::<u32>()?];
        sequence += 1;
        a.publish(sequence, demand(key, content))?;
        let ticket = a.ticket(key)?;
        let comp_path = actual_root
            .join(key)
            .join("compute-input/prepared-input20.json");
        let (comp_receipt_file, comp_receipt) = open_json(&comp_path)?;
        let comp_file = reference(&comp_receipt["packet"])?;
        let comp = inputs::composite(&mut comp_file.reader())?;
        note(
            &mut checks,
            comp.tiles.len() == 324 && comp.textures.len() == 6,
            &format!("{key} BMTC1101 original dispatch/input count"),
        )?;
        note(
            &mut checks,
            comp.textures
                .iter()
                .all(|t| t.view == inputs::View::Texture2dArray),
            &format!("{key} array view preserved even one layer"),
        )?;
        let grass_file = reference(&record["packet"])?;
        let grass = inputs::grass(&mut grass_file.reader())?;
        let tables = grass::tables(&biome_json["terrainDataUltra"]["terrainLayers"], window)?;
        note(
            &mut checks,
            tables == grass.constants,
            &format!("{key} all 57728 constant bytes match native21"),
        )?;
        let mut packet = Sha256::new();
        packet.update(b"D2GRASS1");
        for n in [1152u32, 1152, 1152 * 1152] {
            packet.update(n.to_le_bytes());
        }
        packet.update(&tables);
        packet.update(4u32.to_le_bytes());
        let mut every_row = true;
        let mut row = vec![0; 2304 * 16];
        let mut retained = vec![0; 2304 * 16];
        for texture in &grass.textures {
            for n in [
                texture.slot,
                texture.width,
                texture.height,
                texture.layers,
                if texture.view == inputs::View::Texture2dArray {
                    1
                } else {
                    0
                },
                texture.subresources[0].bytes as u32,
            ] {
                packet.update(n.to_le_bytes());
            }
            if texture.slot == 35 || texture.slot == 36 {
                let name = if texture.slot == 35 { "u4" } else { "u5" };
                let gpu = reference(&record["originalCompute"][name])?;
                let mut reader = gpu.reader();
                for y in 0..2304 {
                    inputs::dephase_row(&mut reader, window, y, &mut row)?;
                    grass_file.read_exact_at(
                        texture.subresources[0].offset + u64::from(y) * 2304 * 16,
                        &mut retained,
                    )?;
                    every_row &= row == retained;
                    packet.update(&row);
                }
            } else {
                let mut solid = [0; 16];
                if texture.slot == 41 {
                    solid[..4].copy_from_slice(&0.125f32.to_le_bytes());
                }
                let mut actual = [0; 16];
                grass_file.read_exact_at(texture.subresources[0].offset, &mut actual)?;
                every_row &= solid == actual;
                packet.update(solid);
            }
        }
        note(
            &mut checks,
            every_row,
            &format!("{key} every original compute row dephases byte exact"),
        )?;
        let reconstructed: [u8; 32] = packet.finalize().into();
        note(
            &mut checks,
            reconstructed == grass_file.sha256(),
            &format!("{key} full169927192 byte logical reconstruction SHA"),
        )?;
        let mut all = comp_receipt["assets"]
            .as_object()
            .ok_or("compute assets")?
            .clone();
        for (id, v) in record["assets"].as_object().ok_or("grass assets")? {
            if all
                .insert(id.clone(), v.clone())
                .is_some_and(|old| old != *v)
            {
                return Err("typed alias".into());
            }
        }
        let declarations = Value::Object(all);
        let all_specs = specs(&declarations)?;
        let pin = domain.reserve(&generated_store, &all_specs)?;
        let mut files = vec![grass_file.clone(), comp_file.clone(), comp_receipt_file];
        for spec in &all_specs {
            files.push(VerifiedFile::open(
                generated_store.asset_path(spec.id()),
                spec.bytes(),
                spec.payload_sha256(),
            )?);
        }
        let prepared = PreparedInputs::new(sa.clone(), ticket.clone(), pin, files)?;
        note(
            &mut checks,
            prepared.require_source(&sb) == Err(Error::ForeignEpoch),
            &format!("{key} upstream cannot join foreign source chain"),
        )?;
        note(
            &mut checks,
            domain.stats()?.bytes == record["pins"]["bytes"].as_u64().unwrap(),
            &format!("{key} exact old+compute+grass reservation matches C++"),
        )?;
        sequence += 1;
        a.publish(sequence, demand(key, content))?;
        note(
            &mut checks,
            prepared.check().is_ok() && ticket.sequence() == sequence,
            &format!("{key} newer same-content snapshot continues sealed ticket"),
        )?;
        let retirement_pin = prepared.pin()?;
        sequence += 1;
        a.publish(sequence, BTreeMap::new())?;
        note(
            &mut checks,
            prepared.check() == Err(Error::Revoked),
            &format!("{key} withdrawal revokes access"),
        )?;
        let held = domain.stats()?.bytes;
        drop(prepared);
        note(
            &mut checks,
            domain.stats()?.bytes == held,
            &format!("{key} simulated renderer retirement owner retains pins after cancel"),
        )?;
        drop(retirement_pin);
        note(
            &mut checks,
            domain.stats()?.bytes == baseline.bytes,
            &format!("{key} final retire preserves only old live owners"),
        )?;
        records.push(json!({"key":key,"packetSHA256":record["packet"]["sha256"],"allConstantsEqual":true,"allPayloadRowsEqual":true,"fullReconstructionEqual":true,"bytes":grass_file.len(),"sourcePacket":comp_receipt["packet"]}));
    }
    sequence += 1;
    a.publish(sequence, demand("208-16", content))?;
    let old = a.ticket("208-16")?;
    note(
        &mut checks,
        a.publish(sequence, BTreeMap::new()) == Err(Error::Stale),
        "equal sequence rejected without revoking current demand",
    )?;
    note(
        &mut checks,
        sa.check_ticket(&old).is_ok(),
        "rejected snapshot leaves old ticket live",
    )?;
    sequence += 1;
    a.publish(sequence, demand("208-16", [7; 32]))?;
    note(
        &mut checks,
        sa.check_ticket(&old) == Err(Error::Revoked),
        "changed immutable content revokes old key",
    )?;
    let new = a.ticket("208-16")?;
    let intent = a.claim(&new)?;
    a.close();
    note(
        &mut checks,
        intent.key() == "208-16" && intent.sequence() == sequence,
        "claimed intent remains reconciliation evidence after close",
    )?;
    note(
        &mut checks,
        sa.check_ticket(&tb) == Err(Error::Revoked),
        "foreign same identity cannot resurrect closed expected owner",
    )?;
    note(
        &mut checks,
        sb.check_ticket(&tb).is_ok(),
        "independent same-identity owner remains valid",
    )?;
    b.close();
    note(
        &mut checks,
        sb.check_ticket(&tb) == Err(Error::Revoked),
        "actual owner closure revokes its ticket",
    )?;
    note(
        &mut checks,
        domain.stats()?.bytes == baseline.bytes,
        "epoch closure does not prematurely retire baseline pins",
    )?;
    drop(baseline_pin);
    note(
        &mut checks,
        domain.stats()?.bytes == 0,
        "all reservation owners retire to zero",
    )?;
    domain.close();
    note(
        &mut checks,
        domain.reserve(&old_store, &baseline_specs).is_err(),
        "closed domain cannot reserve",
    )?;
    let result = json!({"status":"PASS_CPU_ONLY","checks":checks,"passed":checks.len(),"native21Checks":oracle["passed"],"sourceConfigSHA256":config_file.sha256().iter().map(|b|format!("{b:02x}")).collect::<String>(),"oracleSHA256":oracle_file.sha256().iter().map(|b|format!("{b:02x}")).collect::<String>(),"records":records,"peakBytes":domain.stats()?.peak_bytes,"closedPins":domain.stats()?.bytes,"wallSeconds":start.elapsed().as_secs_f64(),"GPUExecuted":false,"ReadyPublished":false,"qualification":"Decoder/constants/dephase and Windows source lease/CPU ownership proof. No original compute reexecution, GPU fence, durable journal, final height, cold geometry, or live world publication."});
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output.join("receipt.json"))?;
    file.write_all(serde_json::to_string_pretty(&result)?.as_bytes())?;
    file.sync_all()?;
    println!("{} CPU checks passed", checks.len());
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
