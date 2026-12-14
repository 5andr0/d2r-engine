//! Test-only source terrain oracle comparator; never a production asset converter.
use d2r_map::{
    authority::*,
    encoded::{LocalResolver, Reference, Resolver},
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
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
fn run() -> Result<(), Any> {
    let args: Vec<_> = std::env::args_os().collect();
    let config = PathBuf::from(args.get(1).ok_or("input.json")?);
    let oracle = PathBuf::from(args.get(2).ok_or("oracle receipt")?);
    let out = PathBuf::from(args.get(3).ok_or("fresh output")?);
    if out.exists() {
        return Err("fresh output".into());
    }
    fs::create_dir_all(&out)?;
    let start = Instant::now();
    let c = read(&config)?;
    let o = read(&oracle)?;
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
    let a = Authority::from_snapshots(
        d.clone(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )?;
    let t = Instant::now();
    let scene = TerrainScene::new(a.source(), input.clone())?;
    let scene_seconds = t.elapsed().as_secs_f64();
    let mut checks = Vec::new();
    check(
        &mut checks,
        scene.inventory().placements as u64 == o["scene"]["instances"].as_u64().unwrap()
            && scene.inventory().terrain_surfaces as u64
                == o["scene"]["terrainSurfaces"].as_u64().unwrap()
            && serde_json::to_value(&scene.inventory().families)? == o["scene"]["families"],
        "complete source scene/material-family inventory",
    )?;
    let rows = o["outputs"].as_array().ok_or("outputs")?;
    let bounds = |row: &Value| -> Bounds {
        let b = row["bounds"].as_array().unwrap();
        Bounds {
            min_x: b[0].as_f64().unwrap(),
            max_x: b[1].as_f64().unwrap(),
            min_z: b[2].as_f64().unwrap(),
            max_z: b[3].as_f64().unwrap(),
        }
    };
    let demand = rows
        .iter()
        .map(|r| {
            Ok((
                r["key"].as_str().unwrap().to_string(),
                scene.demand_content(bounds(r))?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>, Any>>()?;
    a.publish(1, demand.clone())?;
    let mut outputs = Vec::new();
    let mut held = Vec::new();
    for row in rows {
        let key = row["key"].as_str().unwrap();
        let t = Instant::now();
        let g = scene.prepare(a.ticket(key)?, bounds(row))?;
        let seconds = t.elapsed().as_secs_f64();
        let mut raw = Vec::new();
        for v in g.vertices()? {
            for n in v {
                raw.extend(n.to_le_bytes())
            }
        }
        for i in g.indices()? {
            raw.extend(i.to_le_bytes())
        }
        let expected = load(&row["reference"])?;
        let diff = raw
            .iter()
            .zip(expected.bytes())
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(at, _)| at)
            .collect::<Vec<_>>();
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(out.join(format!("{key}.bin")))?;
        f.write_all(&raw)?;
        let receipts = g
            .receipts()?
            .iter()
            .map(|r| json!({"source":r.source,"instance":r.instance,"triangles":r.triangles}))
            .collect::<Vec<_>>();
        let rec = json!({"key":key,"vertices":g.vertices()?.len(),"indices":g.indices()?.len(),"bytes":raw.len(),"sha256":hex(Sha256::digest(&raw)),"exact":raw==expected.bytes(),"differentBytes":diff.len(),"firstDifference":diff.first(),"recordsExact":receipts==*row["records"].as_array().unwrap(),"records":g.receipts()?,"prepareSeconds":seconds});
        save(&out.join(format!("{key}-comparison.json")), &rec)?;
        check(
            &mut checks,
            raw == expected.bytes(),
            &format!("{key} exact source terrain VB/IB bytes"),
        )?;
        check(
            &mut checks,
            rec["recordsExact"] == true,
            &format!("{key} original source/instance/order receipt"),
        )?;
        outputs.push(rec);
        held.push(g);
    }
    let foreign = Authority::from_snapshots(
        d.clone(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )?;
    foreign.publish(1, demand.clone())?;
    let b = bounds(&rows[0]);
    check(
        &mut checks,
        scene.prepare(foreign.ticket("288-16")?, b).is_err(),
        "same Domain/identity/content foreign live Epoch rejects",
    )?;
    let mut wrong = demand.clone();
    wrong.insert("288-16".into(), [1; 32]);
    a.publish(2, wrong)?;
    check(
        &mut checks,
        scene.prepare(a.ticket("288-16")?, b).is_err() && held[0].check().is_err(),
        "changed demand content rejects and revokes old output",
    )?;
    a.publish(3, demand.clone())?;
    let fresh = scene.prepare(a.ticket("288-16")?, b)?;
    a.publish(4, demand)?;
    check(
        &mut checks,
        fresh.check().is_ok(),
        "same-content newer snapshot continues",
    )?;
    a.publish(5, BTreeMap::new())?;
    check(
        &mut checks,
        fresh.vertices().is_err(),
        "withdrawal revokes geometry admission",
    )?;
    a.close();
    check(
        &mut checks,
        scene.prepare(foreign.ticket("288-16")?, b).is_err(),
        "foreign ticket rejects after expected source closes",
    )?;
    foreign.close();
    check(
        &mut checks,
        d.stats()?.bytes == 0,
        "geometry stage creates no second texture reservation",
    )?;
    save(
        &out.join("receipt.json"),
        &json!({"schema":"rust-map-terrain05-cpu/v1","checks":checks,"count":checks.len(),"inventory":scene.inventory(),"outputs":outputs,"sceneSeconds":scene_seconds,"wallSeconds":start.elapsed().as_secs_f64(),"GPU":false,"ReadyWindow":false,"qualification":"Source-indexed model/placement facts plus retained authored scene crop/visibility/room-height rules; not original seeded generation, complete bank or final height."}),
    )?;
    Ok(())
}
