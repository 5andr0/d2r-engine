//! Test-only retained C++ packet oracle. Never used by runtime preparation.
use d2r_map::{
    authority::*,
    cache::{Action, CacheJournal, Config, Outcome},
    encoded::{self, LocalResolver, Reference, Resolver, VerifiedWorld, WindowValidator},
    renderer_prep::{
        self, ByteView, Mesh, Packet, Profile, RendererPrepared, TextureBinding, Topology,
        VertexFormat,
    },
    snapshot::Snapshot,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
type Any = Box<dyn std::error::Error>;
fn hex(b: impl AsRef<[u8]>) -> String {
    b.as_ref().iter().map(|x| format!("{x:02x}")).collect()
}
fn read(p: &Path) -> Result<Value, Any> {
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
fn save(p: &Path, v: &Value) -> Result<(), Any> {
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(p)?;
    f.write_all(&serde_json::to_vec_pretty(v)?)?;
    Ok(())
}
fn reference(p: &Path) -> Result<Value, Any> {
    let b = fs::read(p)?;
    Ok(json!({"path":p.canonicalize()?,"bytes":b.len(),"sha256":hex(Sha256::digest(b))}))
}
#[derive(Default)]
struct Inputs {
    data: BTreeMap<String, Snapshot>,
    refs: BTreeMap<String, Reference>,
}
impl Resolver for Inputs {
    fn resolve(&mut self, r: &Reference) -> encoded::Result<Snapshot> {
        let k = format!("{}:{}", r.path, r.sha256);
        if let Some(s) = self.data.get(&k) {
            return Ok(s.clone());
        }
        let s = LocalResolver.resolve(r)?;
        self.refs.insert(k.clone(), r.clone());
        self.data.insert(k, s.clone());
        Ok(s)
    }
}
fn check(c: &mut Vec<String>, ok: bool, label: &str) -> Result<(), Any> {
    if !ok {
        return Err(format!("FAIL {label}").into());
    }
    println!("PASS {label}");
    c.push(label.into());
    Ok(())
}
fn u32(f: &mut fs::File) -> Result<u32, Any> {
    let mut b = [0; 4];
    f.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}
fn u64(f: &mut fs::File) -> Result<u64, Any> {
    let mut b = [0; 8];
    f.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}
fn view(f: &mut fs::File, v: &ByteView, label: &str, rows: &mut Vec<Value>) -> Result<(), Any> {
    let offset = f.stream_position()?;
    if offset != v.logical_offset() {
        return Err(format!("offset {label}").into());
    }
    let mut at = 0;
    let mut a = vec![0; 65536];
    let mut b = vec![0; 65536];
    let mut hash = Sha256::new();
    while at < v.len() {
        let n = a.len().min((v.len() - at) as usize);
        f.read_exact(&mut a[..n])?;
        v.read_exact_at(at, &mut b[..n])?;
        if a[..n] != b[..n] {
            return Err(format!("range bytes {label}").into());
        }
        hash.update(&a[..n]);
        at += n as u64;
    }
    rows.push(json!({"label":label,"offset":offset,"bytes":at,"sha256":hex(hash.finalize()),"backing":v.backing_ranges()?}));
    Ok(())
}
fn bindings(
    f: &mut fs::File,
    b: &[TextureBinding],
    prior: &mut Vec<Arc<renderer_prep::Texture>>,
    rows: &mut Vec<Value>,
) -> Result<(), Any> {
    if u32(f)? as usize != b.len() {
        return Err("texture count".into());
    }
    for x in b {
        let mut h = [0; 8];
        for n in &mut h {
            *n = u32(f)?;
        }
        if x.header() != Some(h) {
            return Err("raw texture header".into());
        }
        if h[2] == 0 {
            let t = prior.get(h[3] as usize).ok_or("forward prior")?;
            if !Arc::ptr_eq(t, x.texture()) {
                return Err("kind0 should retain exact Texture Arc".into());
            }
            continue;
        }
        if !x.texture().reserved_asset() {
            return Err("packet texture reservation scope".into());
        }
        let d = x.texture().descriptor();
        if (d.kind, d.width, d.height, d.layers, d.mips, d.source_format)
            != (h[2], h[3], h[4], h[5], h[6], h[7])
        {
            return Err("typed descriptor versus original header".into());
        }
        let n = if h[2] == 3 { h[6] } else { h[5] * h[6] };
        if n as usize != x.texture().subresources().len() {
            return Err("mip count".into());
        }
        for s in x.texture().subresources() {
            if u64(f)? != s.len() {
                return Err("mip length".into());
            }
            view(f, s, "texture-subresource", rows)?;
        }
        prior.push(x.texture().clone());
    }
    Ok(())
}
fn mesh(
    f: &mut fs::File,
    m: &Mesh,
    nv: u32,
    ni: u32,
    stride: u32,
    terrain: bool,
    rows: &mut Vec<Value>,
) -> Result<(), Any> {
    if (m.vertex_count(), m.index_count(), m.stride()) != (nv, ni, stride)
        || m.topology()
            != if terrain {
                Topology::PatchList3
            } else {
                Topology::TriangleList
            }
    {
        return Err("retained geometry declaration".into());
    }
    let expected: Vec<(VertexFormat, u32)> = if terrain {
        vec![
            (VertexFormat::Float32x4, 0),
            (VertexFormat::Float32x3, 16),
            (VertexFormat::Float32x4, 0),
            (VertexFormat::Float32x2, 16),
        ]
    } else if stride == 20 {
        vec![
            (VertexFormat::Snorm16x4, 0),
            (VertexFormat::Snorm8x4, 8),
            (VertexFormat::Snorm8x4, 12),
            (VertexFormat::Float16x2, 16),
        ]
    } else {
        vec![
            (VertexFormat::Snorm16x4, 0),
            (VertexFormat::Snorm8x4, 8),
            (VertexFormat::Snorm8x4, 12),
            (VertexFormat::Unorm8x4, 16),
            (VertexFormat::Float16x2, 20),
        ]
    };
    if m.attributes()
        .iter()
        .map(|a| (a.format, a.offset))
        .collect::<Vec<_>>()
        != expected
    {
        return Err("retained input element layout".into());
    }
    if m.constants().len() != 28 * 1536
        || m.vertices().len() != u64::from(nv) * u64::from(stride)
        || m.indices().len() != u64::from(ni) * 4
    {
        return Err("geometry byte range".into());
    }
    view(f, m.constants(), "constant-template", rows)?;
    view(f, m.vertices(), "vertices", rows)?;
    view(f, m.indices(), "indices", rows)?;
    Ok(())
}
fn texture_metadata(b: &TextureBinding) -> Value {
    json!({"header":b.header(),"stage":b.stage(),"slot":b.slot(),"priorReference":b.prior_reference(),"identity":b.texture().identity(),"descriptor":b.texture().descriptor(),"declaration":b.texture().declaration(),"subresources":b.texture().subresources().iter().map(|v|json!({"offset":v.logical_offset(),"bytes":v.len()})).collect::<Vec<_>>()})
}
fn mesh_metadata(m: &Mesh) -> Value {
    json!({"vertices":m.vertex_count(),"indices":m.index_count(),"stride":m.stride(),"topology":m.topology(),"attributes":m.attributes(),"geometrySHA256":hex(m.geometry_sha256()),"bindings":m.bindings().iter().map(texture_metadata).collect::<Vec<_>>()})
}
fn packet(p: &Packet, path: &Path) -> Result<Value, Any> {
    let mut f = fs::File::open(path)?;
    let mut tag = [0; 8];
    f.read_exact(&mut tag)?;
    if tag != *b"BMMP2101" {
        return Err("original packet magic".into());
    }
    let extent = [u32(&mut f)?, u32(&mut f)?];
    if p.extent() != extent {
        return Err("extent".into());
    }
    let nv = u32(&mut f)?;
    let ni = u32(&mut f)?;
    let models = u32(&mut f)?;
    if models as usize != p.models().len() {
        return Err("model count".into());
    }
    let mut rows = Vec::new();
    let mut prior = Vec::new();
    mesh(&mut f, p.terrain(), nv, ni, 28, true, &mut rows)?;
    bindings(&mut f, p.terrain().bindings(), &mut prior, &mut rows)?;
    for m in p.models() {
        let nv = u32(&mut f)?;
        let ni = u32(&mut f)?;
        mesh(
            &mut f,
            m,
            nv,
            ni,
            if p.profile() == Profile::SourceBank {
                20
            } else {
                24
            },
            false,
            &mut rows,
        )?;
        bindings(&mut f, m.bindings(), &mut prior, &mut rows)?;
    }
    if u32(&mut f)? != p.point_count() {
        return Err("point count".into());
    }
    view(&mut f, p.points(), "original-point-records", &mut rows)?;
    if f.stream_position()? != f.metadata()?.len() || f.metadata()?.len() != p.logical_bytes() {
        return Err("full legacy packet consumption".into());
    }
    Ok(
        json!({"profile":p.profile(),"extent":extent,"modelCount":models,"logicalSHA256":hex(p.logical_sha256()),"logicalBytes":p.logical_bytes(),"terrain":mesh_metadata(p.terrain()),"models":p.models().iter().map(mesh_metadata).collect::<Vec<_>>(),"ranges":rows}),
    )
}
fn grass(g: &renderer_prep::Grass, row: &Value) -> Result<Value, Any> {
    let inputs = row["inputs"].as_array().unwrap();
    let path = |name: &str| {
        PathBuf::from(
            inputs.iter().find(|r| r["role"] == name).unwrap()["reference"]["path"]
                .as_str()
                .unwrap(),
        )
    };
    let mut rows = Vec::new();
    let mut f = fs::File::open(path("grass-input"))?;
    f.seek(SeekFrom::Start(20))?;
    for v in g.constants() {
        view(&mut f, v, "grass-constant", &mut rows)?;
    }
    if u32(&mut f)? != 4 {
        return Err("grass inputs count".into());
    }
    for b in g.inputs() {
        let h = [
            u32(&mut f)?,
            u32(&mut f)?,
            u32(&mut f)?,
            u32(&mut f)?,
            u32(&mut f)?,
            u32(&mut f)?,
        ];
        if b.header().is_some()
            || b.stage() != renderer_prep::BindingStage::Compute
            || b.slot() != h[0]
            || b.texture().subresources()[0].len() != u64::from(h[5])
        {
            return Err("grass original compute binding".into());
        }
        let d = b.texture().descriptor();
        if (d.width, d.height, d.layers, d.source_format, d.mips) != (h[1], h[2], h[3], 2, 1)
            || d.view
                != if h[4] != 0 {
                    renderer_prep::TextureView::Texture2dArray
                } else {
                    renderer_prep::TextureView::Texture2d
                }
        {
            return Err("typed grass descriptor".into());
        }
        view(
            &mut f,
            &b.texture().subresources()[0],
            "grass-input-payload",
            &mut rows,
        )?;
    }
    if f.stream_position()? != f.metadata()?.len() {
        return Err("grass input consumed".into());
    }
    let mut f = fs::File::open(path("grass-runtime"))?;
    f.seek(SeekFrom::Start(8))?;
    let n = u32(&mut f)?;
    f.seek(SeekFrom::Current(n.into()))?;
    for v in [g.compute_shader(), g.vertex_shader()] {
        if u32(&mut f)? as u64 != v.len() {
            return Err("grass shader len".into());
        }
        view(&mut f, v, "original-grass-bytecode", &mut rows)?;
    }
    if u32(&mut f)? != g.triangle_count() {
        return Err("crop count".into());
    }
    view(&mut f, g.triangles(), "grass-crop-triangles", &mut rows)?;
    let (w, h, m, l) = (u32(&mut f)?, u32(&mut f)?, u32(&mut f)?, u32(&mut f)?);
    let d = &g.atlas().declaration()["shape"];
    if (
        d["width"].as_u64(),
        d["height"].as_u64(),
        d["mips"].as_u64(),
        d["layers"].as_u64(),
    ) != (
        Some(w.into()),
        Some(h.into()),
        Some(m.into()),
        Some(l.into()),
    ) {
        return Err("grass atlas metadata".into());
    }
    for v in g.atlas().subresources() {
        if u32(&mut f)? as u64 != v.len() {
            return Err("atlas mip".into());
        }
        view(&mut f, v, "grass-srgb-array-mip", &mut rows)?;
    }
    if f.stream_position()? != f.metadata()?.len() {
        return Err("runtime grass consumed".into());
    }
    let mut f = fs::File::open(path("source-wind"))?;
    f.seek(SeekFrom::Start(8))?;
    view(&mut f, g.wind(), "source-wind", &mut rows)?;
    Ok(
        json!({"extent":g.extent(),"capacity":g.capacity(),"triangles":g.triangle_count(),"inputs":g.inputs().iter().map(texture_metadata).collect::<Vec<_>>(),"atlas":g.atlas().descriptor(),"ranges":rows}),
    )
}
fn textures(
    bundle: &RendererPrepared,
) -> Result<BTreeMap<String, Arc<renderer_prep::Texture>>, Any> {
    let mut all = BTreeMap::new();
    for p in 0..2 {
        let packet = bundle.packet(p)?;
        for b in packet
            .terrain()
            .bindings()
            .iter()
            .chain(packet.models().iter().flat_map(|m| m.bindings()))
        {
            all.insert(b.texture().identity().to_owned(), b.texture().clone());
        }
    }
    Ok(all)
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
fn run() -> Result<(), Any> {
    let args: Vec<_> = std::env::args_os().collect();
    let owner_path = PathBuf::from(args.get(1).ok_or("native17 owner.json")?);
    let out = PathBuf::from(args.get(2).ok_or("fresh output")?);
    if out.exists() {
        return Err("fresh output required".into());
    }
    fs::create_dir_all(&out)?;
    let out = out.canonicalize()?;
    let start = Instant::now();
    let owner = read(&owner_path)?;
    let mut active = owner["active"].clone();
    let base = read(Path::new(
        active["runtimeStorage"]["manifest"]["path"]
            .as_str()
            .unwrap(),
    ))?;
    let p = out.join("active/stream-manifest50.json");
    save(&p, &base)?;
    active["runtimeStorage"]["manifest"] = reference(&p)?;
    let mut txn = read(Path::new(
        active["runtimeStorage"]["transaction"]["path"]
            .as_str()
            .unwrap(),
    ))?;
    txn["files"]["manifest"] = active["runtimeStorage"]["manifest"].clone();
    let p = out.join("active/transaction50.json");
    save(&p, &txn)?;
    active["runtimeStorage"]["transaction"] = reference(&p)?;
    let mut inputs = Inputs::default();
    let world = VerifiedWorld::load(
        &mut inputs,
        &active,
        &Reference::parse(&owner["originalCatalog"])?,
    )?;
    let d = Domain::new();
    let store = SnapshotStore::new(d.clone())?;
    let identity = parse_sha(active["logical"]["assemblySHA256"].as_str().unwrap())?;
    let a = Arc::new(Authority::from_snapshots(
        d.clone(),
        identity,
        world.facts(),
    )?);
    let v = WindowValidator::new(
        a.source(),
        store,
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
        world.clone(),
    )?;
    let old = v.pin_base(&mut inputs)?;
    let mut j = CacheJournal::open(
        Config {
            directory: out.clone(),
            active,
            active_revision: 9,
            world_seed: 151,
        },
        a.clone(),
        v.clone(),
        old,
        true,
    )?;
    let mut rows = BTreeMap::new();
    for key in ["272-16", "272-32"] {
        rows.insert(
            key,
            read(&owner_path.parent().unwrap().join(format!("{key}-row.json")))?,
        );
    }
    let demand = rows
        .iter()
        .map(|(k, r)| Ok(((*k).to_string(), v.demand_content(k, r)?)))
        .collect::<Result<BTreeMap<_, _>, Any>>()?;
    a.publish(1, demand.clone())?;
    let mut checks = Vec::new();
    let mut bundles = Vec::new();
    let mut ready_windows = Vec::new();
    let mut prep_times = Vec::new();
    let mut exports = Vec::new();
    for (key, row) in &rows {
        let t = a.ticket(key)?;
        let ready = match j.append(&mut inputs, key, row, &t, &mut |_| Action::Continue)? {
            Outcome::Ready(r) => r,
            _ => return Err("ready expected".into()),
        };
        let before = d.stats()?;
        let now = Instant::now();
        let b = renderer_prep::prepare_renderer(ready.clone(), t)?;
        prep_times.push(now.elapsed().as_secs_f64());
        check(
            &mut checks,
            d.stats()? == before,
            &format!("{key} preparation reserves no duplicate asset bytes"),
        )?;
        let mut packets = Vec::new();
        for role in 0..2 {
            let original = Path::new(
                row["inputs"][role]["provenance"]["sourcePacket"]["path"]
                    .as_str()
                    .unwrap(),
            );
            packets.push(packet(b.packet(role)?, original)?);
            check(
                &mut checks,
                b.packet(role)?
                    .terrain()
                    .constants()
                    .shares_allocation(b.packet(role)?.terrain().vertices())?,
                "geometry/constants retain original thin Arc without full packet copy",
            )?;
        }
        let g = grass(b.grass()?, row)?;
        check(
            &mut checks,
            true,
            &format!("{key} all original packet and grass ranges exact"),
        )?;
        exports.push(json!({"key":key,"packets":packets,"grass":g}));
        ready_windows.push(ready);
        bundles.push(b);
    }
    let first = textures(&bundles[0])?;
    let second = textures(&bundles[1])?;
    let mut shared = 0;
    for (id, t) in &first {
        if let Some(u) = second.get(id) {
            for (a, b) in t.subresources().iter().zip(u.subresources()) {
                if !a.shares_allocation(b)? {
                    return Err("shared typed payload Arc".into());
                }
            }
            shared += 1;
        }
    }
    check(
        &mut checks,
        shared > 0,
        "multiple window views share exact typed payload allocation and one budget",
    )?;
    let before = d.stats()?;
    let copies = bundles.clone();
    check(
        &mut checks,
        d.stats()? == before
            && copies[0]
                .packet(0)?
                .terrain()
                .vertices()
                .shares_allocation(bundles[0].packet(0)?.terrain().vertices())?,
        "bundle clone retains same geometry Arc and Pin",
    )?;
    drop(copies);
    let foreign = Authority::from_snapshots(d.clone(), identity, world.facts())?;
    foreign.publish(1, demand.clone())?;
    check(
        &mut checks,
        renderer_prep::prepare_renderer(ready_windows[0].clone(), foreign.ticket("272-16")?)
            .is_err(),
        "foreign live Epoch cannot prepare identical source",
    )?;
    foreign.close();
    a.publish(2, demand)?;
    check(
        &mut checks,
        bundles[0].check().is_ok(),
        "same-key newer complete snapshot continues immutable bundle",
    )?;
    let held = bundles[0].packet(0)?.terrain().vertices().clone();
    let old_ticket = a.ticket("272-16")?;
    a.publish(3, BTreeMap::new())?;
    check(
        &mut checks,
        bundles.iter().all(|b| b.check().is_err()) && held.chunks().is_err(),
        "withdrawal revokes all exposed live reads",
    )?;
    check(
        &mut checks,
        d.stats()?.bytes == before.bytes,
        "cancellation retains all submitted-owner pins",
    )?;
    check(
        &mut checks,
        renderer_prep::prepare_renderer(ready_windows[0].clone(), old_ticket.clone()).is_err(),
        "cancelled demand cannot create another prepared bundle",
    )?;
    a.close();
    check(
        &mut checks,
        renderer_prep::prepare_renderer(ready_windows[0].clone(), old_ticket).is_err(),
        "closed expected epoch rejects preparation before output",
    )?;
    drop(bundles);
    drop(ready_windows);
    drop(first);
    drop(second);
    drop(j);
    check(
        &mut checks,
        d.stats()?.bytes > 0,
        "last exposed byte view keeps its window Pin",
    )?;
    a.close();
    check(
        &mut checks,
        held.chunks().is_err(),
        "closed source rejects retained view access",
    )?;
    drop(held);
    check(
        &mut checks,
        d.stats()?.bytes == 0 && d.stats()?.assets == 0,
        "final owner retirement releases exact Domain",
    )?;
    save(&out.join("views.json"), &json!(exports))?;
    save(
        &out.join("input-references.json"),
        &json!(inputs.refs.values().collect::<Vec<_>>()),
    )?;
    save(
        &out.join("receipt.json"),
        &json!({"schema":"rust-map-renderer04-cpu/v1","checks":checks,"count":checks.len(),"sharedTypedAssets":shared,"prepareSeconds":prep_times,"wallSeconds":start.elapsed().as_secs_f64(),"peakReservedBytes":d.stats()?.peak_bytes,"closedBytes":d.stats()?.bytes,"GPU":false,"worldPublication":false,"qualification":"CPU raw views only; original C++ declaration oracle. No HS/DS lowering, mutable GPU constants, upload/fence or cold generation."}),
    )?;
    Ok(())
}
