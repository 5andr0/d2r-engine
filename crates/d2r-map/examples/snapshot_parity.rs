//! Portable CPU source admission test. Original bytes stay in local fixtures.
use d2r_assets::source::AssetBytes;
use d2r_map::{authority::*, grass, inputs, snapshot::Snapshot};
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
fn load(v: &Value) -> Result<Snapshot, Any> {
    let path = v["path"].as_str().ok_or("path")?;
    let bytes = v["bytes"].as_u64().ok_or("bytes")?;
    if bytes > 512 * 1024 * 1024 {
        return Err("snapshot source bound".into());
    }
    let mut b = Vec::new();
    fs::File::open(path)?.take(bytes + 1).read_to_end(&mut b)?;
    let asset = AssetBytes::new(path, b);
    Ok(Snapshot::admit(
        &asset,
        bytes,
        parse_sha(v["sha256"].as_str().ok_or("sha")?)?,
    )?)
}
fn json_file(path: &Path) -> Result<(Snapshot, Value), Any> {
    let b = fs::read(path)?;
    let sha: [u8; 32] = Sha256::digest(&b).into();
    let asset = AssetBytes::new(path.to_string_lossy().to_string(), b);
    let s = Snapshot::admit(&asset, asset.bytes().len() as u64, sha)?;
    let j = serde_json::from_slice(s.bytes())?;
    Ok((s, j))
}
fn check(checks: &mut Vec<String>, yes: bool, label: &str) -> Result<(), Any> {
    if !yes {
        return Err(format!("FAIL {label}").into());
    }
    println!("PASS {label}");
    checks.push(label.into());
    Ok(())
}
fn run() -> Result<(), Any> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 4 {
        return Err("snapshot_parity <native21 config> <native21 controls> <fresh output>".into());
    }
    let out = Path::new(&args[3]);
    if out.exists() {
        return Err("fresh output required".into());
    }
    fs::create_dir_all(out)?;
    let started = Instant::now();
    let (config_snapshot, cfg) = json_file(Path::new(&args[1]))?;
    let (oracle_snapshot, oracle) = json_file(Path::new(&args[2]))?;
    let source = load(&cfg["sourceAssembly"])?;
    let biome = load(&cfg["grass21"]["biome"])?;
    let biome_json: Value = serde_json::from_slice(biome.bytes())?;
    let domain = Domain::new();
    let a = Authority::from_snapshots(
        domain.clone(),
        source.sha256(),
        vec![source.clone(), biome.clone(), config_snapshot.clone()],
    )?;
    let b = Authority::from_snapshots(domain.clone(), source.sha256(), vec![source.clone()])?;
    let sa = a.source();
    let sb = b.source();
    let store = SnapshotStore::new(domain.clone())?;
    let mut checks = Vec::new();
    let mut records = Vec::new();
    let mut sequence = 0;
    check(
        &mut checks,
        !sa.same_owner(&sb),
        "portable source snapshot never aliases expected epoch",
    )?;
    for record in oracle["records"].as_array().ok_or("records")? {
        let key = record["key"].as_str().ok_or("key")?;
        let (x, z) = key.split_once('-').ok_or("window key")?;
        let window = [x.parse()?, z.parse()?];
        let packet = load(&record["packet"])?;
        let parsed = inputs::grass(&mut packet.reader())?;
        let constants = grass::tables(&biome_json["terrainDataUltra"]["terrainLayers"], window)?;
        check(
            &mut checks,
            constants == parsed.constants,
            &format!("{key} snapshot constants exact"),
        )?;
        let mut assets = Vec::new();
        let mut same_rows = true;
        let mut hash = Sha256::new();
        hash.update(b"D2GRASS1");
        for n in [1152u32, 1152, 1152 * 1152] {
            hash.update(n.to_le_bytes());
        }
        hash.update(&constants);
        hash.update(4u32.to_le_bytes());
        for texture in &parsed.textures {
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
                hash.update(n.to_le_bytes());
            }
            let span = texture.subresources[0];
            let actual = &packet.bytes()[span.offset as usize..(span.offset + span.bytes) as usize];
            let payload: Vec<u8> = if texture.slot == 35 || texture.slot == 36 {
                let gpu =
                    load(&record["originalCompute"][if texture.slot == 35 { "u4" } else { "u5" }])?;
                let mut reader = gpu.reader();
                let mut bytes = Vec::with_capacity(span.bytes as usize);
                let mut row = vec![0; 2304 * 16];
                for y in 0..2304 {
                    inputs::dephase_row(&mut reader, window, y, &mut row)?;
                    same_rows &=
                        row == actual[y as usize * 2304 * 16..(y as usize + 1) * 2304 * 16];
                    bytes.extend_from_slice(&row);
                }
                bytes
            } else {
                let mut bytes = vec![0; 16];
                if texture.slot == 41 {
                    bytes[..4].copy_from_slice(&0.125f32.to_le_bytes());
                }
                same_rows &= bytes == actual;
                bytes
            };
            hash.update(&payload);
            let payload_sha: [u8; 32] = Sha256::digest(&payload).into();
            let decl = record["assets"]
                .as_object()
                .ok_or("assets")?
                .values()
                .find(|v| parse_sha(v["payloadSHA256"].as_str().unwrap()).ok() == Some(payload_sha))
                .ok_or("matching exact payload")?;
            let spec = AssetSpec::from_declaration(decl)?;
            let asset =
                AssetBytes::new(format!("retained-compute/{key}/{}", texture.slot), payload);
            let snapshot = Snapshot::admit(&asset, spec.bytes(), spec.payload_sha256())?;
            assets.push((spec, snapshot));
        }
        check(
            &mut checks,
            same_rows,
            &format!("{key} every snapshot row exact"),
        )?;
        let reconstructed: [u8; 32] = hash.finalize().into();
        check(
            &mut checks,
            reconstructed == packet.sha256(),
            &format!("{key} entire packet reconstruction exact"),
        )?;
        sequence += 1;
        let content = packet.sha256();
        a.publish(sequence, BTreeMap::from([(key.into(), content)]))?;
        b.publish(sequence, BTreeMap::from([(key.into(), content)]))?;
        let pin = store.admit(&assets)?;
        let expected: u64 = assets.iter().map(|(s, _)| s.bytes()).sum();
        check(
            &mut checks,
            domain.stats()?.bytes == expected,
            &format!("{key} portable same Domain exact asset budget"),
        )?;
        let prepared =
            PreparedInputs::from_snapshots(sa.clone(), a.ticket(key)?, pin, vec![packet.clone()])?;
        check(
            &mut checks,
            prepared.require_source(&sb) == Err(Error::ForeignEpoch),
            &format!("{key} foreign owner rejected"),
        )?;
        let duplicate = store.admit(&assets)?;
        check(
            &mut checks,
            domain.stats()?.bytes == expected,
            &format!("{key} duplicate typed admission reuses allocation"),
        )?;
        let payload_id = assets[1].0.id();
        check(
            &mut checks,
            prepared
                .snapshot_payload(payload_id)?
                .same_allocation(duplicate.snapshot(payload_id)?),
            &format!("{key} identical owner Arc exposed"),
        )?;
        drop(assets);
        drop(packet);
        let renderer = prepared.pin()?;
        sequence += 1;
        a.publish(sequence, BTreeMap::new())?;
        check(
            &mut checks,
            prepared.check() == Err(Error::Revoked),
            &format!("{key} current withdrawal prevents use"),
        )?;
        drop(prepared);
        drop(duplicate);
        check(
            &mut checks,
            domain.stats()?.bytes == expected,
            &format!("{key} retirement retains all bytes after cancellation"),
        )?;
        drop(renderer);
        check(
            &mut checks,
            domain.stats()?.bytes == 0,
            &format!("{key} last pin retires resources"),
        )?;
        records.push(json!({"key":key,"reference":record["packet"],"snapshotBudgetBytes":expected,"constantParity":true,"everyRowParity":true,"reconstructionParity":true}));
    }
    a.close();
    b.close();
    domain.close();
    let hex = |h: [u8; 32]| h.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let result = json!({"schema":"rust-map-portable-snapshot-proof192/v1","status":"PASS_CPU_ONLY","passed":checks.len(),"checks":checks,"sourceConfigSHA256":hex(config_snapshot.sha256()),"oracleSHA256":hex(oracle_snapshot.sha256()),"records":records,"closedPins":domain.stats()?.bytes,"peakBytes":domain.stats()?.peak_bytes,"wallSeconds":started.elapsed().as_secs_f64(),"filesystemLeaseUsed":false,"GPUExecuted":false,"ReadyPublished":false,"qualification":"Portable Arc admission exercised on Windows CPU. Not an M4 execution or filesystem immutability claim. No full window/journal/residency."});
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(out.join("receipt.json"))?;
    file.write_all(serde_json::to_string_pretty(&result)?.as_bytes())?;
    file.sync_all()?;
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
