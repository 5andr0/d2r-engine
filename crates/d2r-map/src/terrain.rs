//! Source-indexed terrain stage matching the retained scene host adapter.
//! Crop/visibility/flat-room rules are authored fixture rules, not a seed generator.
use crate::{
    authority::{SourceCapability, Ticket},
    encoded,
    snapshot::Snapshot,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("source authority: {0}")]
    Authority(#[from] crate::authority::Error),
    #[error("source metadata: {0}")]
    Metadata(#[from] encoded::Error),
    #[error("unsupported terrain input: {0}")]
    Invalid(&'static str),
}
pub type Result<T> = std::result::Result<T, Error>;
fn need(ok: bool, s: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(Error::Invalid(s)) }
}
fn required<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.as_object()
        .and_then(|o| o.get(key))
        .ok_or(Error::Invalid("missing required source field"))
}
fn list<'a>(v: &'a Value, k: &str) -> Result<&'a Vec<Value>> {
    v[k].as_array().ok_or(Error::Invalid("source array"))
}
fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().ok_or(Error::Invalid("source string"))
}
fn uint(v: &Value, k: &str) -> Result<u32> {
    v[k].as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(Error::Invalid("source uint32"))
}
fn number(v: &Value) -> Result<f64> {
    v.as_f64()
        .filter(|n| n.is_finite())
        .ok_or(Error::Invalid("finite source number"))
}
fn xyz(v: &Value) -> Result<[f64; 3]> {
    Ok([number(&v["x"])?, number(&v["y"])?, number(&v["z"])?])
}
fn vector(v: &Value) -> Result<[f64; 3]> {
    let a = v.as_array().ok_or(Error::Invalid("three vector"))?;
    need(a.len() == 3, "three vector length")?;
    Ok([number(&a[0])?, number(&a[1])?, number(&a[2])?])
}
pub(crate) type Mat = [[f64; 4]; 4];
pub(crate) fn identity() -> Mat {
    [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]
}
pub(crate) fn transform(t: &Value) -> Result<Mat> {
    if t.is_null() {
        return Ok(identity());
    }
    need(
        t.get("inheritOnlyPosition").map_or(true, |v| v == false),
        "inherit-only-position unsupported",
    )?;
    own_transform(t)
}

/// Whether `m`'s 3x3 part is exactly the identity (no rotation, no scale).
fn linear_identity(m: &Mat) -> bool {
    (0..3).all(|i| (0..3).all(|j| m[i][j] == if i == j { 1. } else { 0. }))
}

/// The world matrix of a reversed transform chain (row vectors; `chain[0]` is the
/// outermost link), as the `for link in chain.iter().rev() { m = mul(m, transform(link)) }` loops.
///
/// A link with `inheritOnlyPosition` true takes only its parent's position; what the game does with its parent's
/// rotation and scale is UNRESOLVED (assembly.rs, bank_scene.rs). When the links outside it have an identity 3x3
/// part, full and position-only inheritance give the same matrix, so the link is composed exactly. Otherwise the
/// chain is refused as before. Installed data (2026-11-28): the 175 such entities in three Act V ice cave presets
/// (poolroom03a, poolroom04, riverice06) are all top-level preset entities. `D2R_INHERIT_POSITION=0`: every
/// such link is refused, as before.
pub(crate) fn chain_world<V: std::borrow::Borrow<Value>>(chain: &[V]) -> Result<Mat> {
    chain_world_by(chain, |a, b| mul(*a, *b), true)
}

/// [`chain_world`] with the site's own matrix product (window scene: the FMA `numerics::gemm`), so each site
/// keeps its rounding. `strict`: a link without `transform` is refused (`required`, as the bank, grunge, water and
/// map_vfx sites); else it is the identity (`link["transform"]` Null, as the window scene and placement sites).
pub(crate) fn chain_world_by<V: std::borrow::Borrow<Value>>(chain: &[V], mul: impl Fn(&Mat, &Mat) -> Mat, strict: bool) -> Result<Mat> {
    fn get(l: &Value, strict: bool) -> Result<&Value> {
        if strict { required(l, "transform") } else { Ok(&l["transform"]) }
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| std::env::var("D2R_INHERIT_POSITION").map_or(true, |v| v.trim() != "0"));
    let mut m = identity();
    for (i, link) in chain.iter().enumerate().rev() {
        let t = get(link.borrow(), strict)?;
        let inherit = !t.is_null() && t.get("inheritOnlyPosition").is_some_and(|v| v != false);
        if inherit && on {
            let mut outer = identity();
            for l in chain[..i].iter().rev() {
                outer = mul(&outer, &chain_link(get(l.borrow(), strict)?)?);
            }
            need(linear_identity(&outer), "inherit-only-position unsupported (parent rotates or scales; semantics unresolved)")?;
            m = mul(&m, &own_transform(t)?);
        } else {
            m = mul(&m, &transform(t)?);
        }
    }
    Ok(m)
}

/// A link's own matrix for the outer-product test (its flag does not change its own matrix).
fn chain_link(t: &Value) -> Result<Mat> {
    if t.is_null() { Ok(identity()) } else { own_transform(t) }
}

/// The matrix of one `TransformDefinitionComponent` from its own position, orientation and scale.
fn own_transform(t: &Value) -> Result<Mat> {
    let [x, y, z] = xyz(&t["orientation"])?;
    let w = number(&t["orientation"]["w"])?;
    let s = xyz(&t["scale"])?;
    let p = xyz(&t["position"])?;
    let r = [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y + w * z),
            2. * (x * z - w * y),
        ],
        [
            2. * (x * y - w * z),
            1. - 2. * (x * x + z * z),
            2. * (y * z + w * x),
        ],
        [
            2. * (x * z + w * y),
            2. * (y * z - w * x),
            1. - 2. * (x * x + y * y),
        ],
    ];
    let mut m = identity();
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = s[i] * r[i][j];
        }
        m[3][i] = p[i];
    }
    Ok(m)
}
pub(crate) fn mul(a: Mat, b: Mat) -> Mat {
    let mut c = [[0.; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            for k in 0..4 {
                c[i][j] += a[i][k] * b[k][j];
            }
        }
    }
    c
}
pub(crate) fn normal(m: Mat) -> Result<[[f64; 3]; 3]> {
    // Explicit inverse transpose; no dependency on host SIMD/FMA or a guessed normal.
    let a = m[0][0];
    let b = m[0][1];
    let c = m[0][2];
    let d = m[1][0];
    let e = m[1][1];
    let f = m[1][2];
    let g = m[2][0];
    let h = m[2][1];
    let i = m[2][2];
    let cof = [
        [e * i - f * h, f * g - d * i, d * h - e * g],
        [c * h - b * i, a * i - c * g, b * g - a * h],
        [b * f - c * e, c * d - a * f, a * e - b * d],
    ];
    let det = a * cof[0][0] + b * cof[0][1] + c * cof[0][2];
    need(det.is_finite() && det != 0., "singular normal matrix")?;
    let mut n = cof;
    for row in &mut n {
        for v in row {
            *v /= det;
        }
    }
    Ok(n)
}
/// Ordered first-source/part precedence is explicit, never inferred from a basename.
#[derive(Clone)]
pub struct CatalogInput {
    pub assets: Snapshot,
    pub mesh: Snapshot,
    pub materials: Snapshot,
}
#[derive(Clone)]
pub struct SceneInput {
    pub assembly: Snapshot,
    pub anchor: Snapshot,
    pub catalogs: Vec<CatalogInput>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Bounds {
    pub min_x: f64,
    pub max_x: f64,
    pub min_z: f64,
    pub max_z: f64,
}
impl Bounds {
    fn validate(self) -> Result<()> {
        need(
            [self.min_x, self.max_x, self.min_z, self.max_z]
                .iter()
                .all(|v| v.is_finite())
                && self.min_x < self.max_x
                && self.min_z < self.max_z,
            "finite ordered bounds",
        )
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Receipt {
    pub source: String,
    pub part: String,
    pub instance: u32,
    pub triangles: u32,
    pub original_model_sha256: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct Inventory {
    pub placements: u32,
    pub terrain_surfaces: u32,
    pub visible_parts: u32,
    pub families: BTreeMap<String, u32>,
    pub retained_source_bytes: u64,
}
struct Part {
    metadata: Value,
    mesh: Snapshot,
}
struct Surface {
    vertices: Vec<[f64; 7]>,
    indices: Vec<u32>,
    source: String,
    part: String,
    instance: u32,
    model_sha: String,
    min: [f64; 2],
    max: [f64; 2],
}
/// Immutable source scene, derived once; retains original snapshots and exact owner.
#[derive(Clone)]
pub struct TerrainScene {
    inner: Arc<Scene>,
}
struct Scene {
    input: SceneInput,
    source: SourceCapability,
    surfaces: Vec<Surface>,
    inventory: Inventory,
    facts: [u8; 32],
}
struct Output {
    scene: TerrainScene,
    ticket: Ticket,
    vertices: Vec<[f32; 7]>,
    indices: Vec<u32>,
    receipts: Vec<Receipt>,
    bounds: Bounds,
}
#[derive(Clone)]
pub struct TerrainGeometry {
    inner: Arc<Output>,
}
impl TerrainGeometry {
    pub(crate) fn lineage(&self) -> (&SourceCapability, [u8; 32], &Ticket, u64) {
        (
            &self.inner.scene.inner.source,
            self.inner.scene.inner.facts,
            &self.inner.ticket,
            self.inner.scene.inner.input.assembly.len(),
        )
    }
    pub fn check(&self) -> Result<()> {
        Ok(self
            .inner
            .scene
            .inner
            .source
            .check_ticket(&self.inner.ticket)?)
    }
    pub fn vertices(&self) -> Result<&[[f32; 7]]> {
        self.check()?;
        Ok(&self.inner.vertices)
    }
    pub fn indices(&self) -> Result<&[u32]> {
        self.check()?;
        Ok(&self.inner.indices)
    }
    pub fn receipts(&self) -> Result<&[Receipt]> {
        self.check()?;
        Ok(&self.inner.receipts)
    }
    pub fn bounds(&self) -> Bounds {
        self.inner.bounds
    }
    pub fn inventory(&self) -> &Inventory {
        &self.inner.scene.inner.inventory
    }
}
pub(crate) fn source_facts(input: &SceneInput) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"d2r-map/source-terrain05/ordered-inputs/v1\0");
    h.update(input.assembly.sha256());
    h.update(input.anchor.sha256());
    for c in &input.catalogs {
        h.update(c.assets.sha256());
        h.update(c.mesh.sha256());
        h.update(c.materials.sha256());
    }
    h.finalize().into()
}
fn words(part: &Part, key: &str, kind: &str) -> Result<Vec<u32>> {
    let v = &part.metadata[key];
    need(v["type"] == kind, "mesh field type")?;
    let at = v["offset"].as_u64().ok_or(Error::Invalid("mesh offset"))?;
    let n = v["count"].as_u64().ok_or(Error::Invalid("mesh count"))?;
    need(n <= 12_000_000, "mesh field limit")?;
    let bytes = n.checked_mul(4).ok_or(Error::Invalid("mesh overflow"))?;
    let end = at
        .checked_add(bytes)
        .ok_or(Error::Invalid("mesh offset overflow"))?;
    need(end <= part.mesh.len(), "mesh range")?;
    Ok(part.mesh.bytes()[at as usize..end as usize]
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect())
}
fn source_surface(part: &Part, m: Mat, instance: u32, model_sha: &str) -> Result<Surface> {
    let pp = words(part, "positions", "float32")?;
    let nn = words(part, "normals", "float32")?;
    let indices = words(part, "indices", "uint32")?;
    need(
        pp.len() % 3 == 0 && pp.len() == nn.len() && !pp.is_empty() && indices.len() % 3 == 0,
        "mesh position normal triangle counts",
    )?;
    need(
        indices.iter().all(|i| (*i as usize) < pp.len() / 3),
        "mesh index bounds",
    )?;
    let norm = normal(m)?;
    let mut vertices = Vec::with_capacity(pp.len() / 3);
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for (p, n) in pp.chunks_exact(3).zip(nn.chunks_exact(3)) {
        let p = p.map3();
        let n = n.map3();
        need(
            p.iter().chain(n.iter()).all(|x| x.is_finite()),
            "finite mesh source",
        )?;
        let mut q = [0.; 7];
        for j in 0..3 {
            for k in 0..3 {
                q[j] += p[k] * m[k][j];
                q[j + 4] += n[k] * norm[k][j];
            }
            q[j] += m[3][j];
        }
        let length = (q[4] * q[4] + q[5] * q[5] + q[6] * q[6]).sqrt();
        need(length > 0. && length.is_finite(), "finite nonzero normal")?;
        for j in 4..7 {
            q[j] /= length;
        }
        for (k, j) in [0, 2].into_iter().enumerate() {
            let value = q[j] - 1.224745 * q[1];
            need(value.is_finite(), "finite projected geometry")?;
            min[k] = min[k].min(value);
            max[k] = max[k].max(value);
        }
        need(
            q.iter().all(|x| x.is_finite()),
            "finite transformed geometry",
        )?;
        vertices.push(q);
    }
    Ok(Surface {
        vertices,
        indices,
        source: text(&part.metadata, "source")?.into(),
        part: text(&part.metadata, "name")?.into(),
        instance,
        model_sha: model_sha.into(),
        min,
        max,
    })
}
trait Float3 {
    fn map3(&self) -> [f64; 3];
}
impl Float3 for [u32] {
    fn map3(&self) -> [f64; 3] {
        [
            f32::from_bits(self[0]) as f64,
            f32::from_bits(self[1]) as f64,
            f32::from_bits(self[2]) as f64,
        ]
    }
}
impl TerrainScene {
    pub fn new(source: SourceCapability, input: SceneInput) -> Result<Self> {
        source.check()?;
        need(
            source.identity() == input.assembly.sha256(),
            "assembly/source identity",
        )?;
        need(
            !input.catalogs.is_empty() && input.catalogs.len() <= 32,
            "ordered catalog count",
        )?;
        let assembly = encoded::parse_json(input.assembly.bytes())?;
        let anchor = encoded::parse_json(input.anchor.bytes())?;
        let a = list(&anchor, "anchor")?;
        need(a.len() >= 3, "anchor length")?;
        let anchor = [number(&a[0])?, number(&a[1])?, number(&a[2])?];
        let mut seen = BTreeSet::new();
        let mut parts: BTreeMap<String, Vec<Part>> = BTreeMap::new();
        let mut materials = BTreeMap::new();
        let mut bytes = input.assembly.len() + input.anchor.len();
        for c in &input.catalogs {
            source.check()?;
            bytes += c.assets.len() + c.mesh.len() + c.materials.len();
            let asset = encoded::parse_json(c.assets.bytes())?;
            let inv = encoded::parse_json(c.materials.bytes())?;
            for p in list(&asset, "parts")? {
                let key = (text(p, "source")?.to_owned(), text(p, "name")?.to_owned());
                if seen.insert(key.clone()) {
                    parts.entry(key.0).or_default().push(Part {
                        metadata: p.clone(),
                        mesh: c.mesh.clone(),
                    });
                }
            }
            for row in list(&inv, "records")? {
                materials
                    .entry(text(row, "source")?.to_owned())
                    .or_insert_with(|| row.clone());
            }
        }
        let placements = list(&assembly, "placements")?;
        let rooms = list(&assembly, "roomGround")?;
        need(
            placements.len() + rooms.len() <= 200_000,
            "scene placement bound",
        )?;
        let mut inventory = Inventory {
            placements: (placements.len() + rooms.len()) as u32,
            terrain_surfaces: 0,
            visible_parts: 0,
            families: BTreeMap::new(),
            retained_source_bytes: bytes,
        };
        let mut surfaces = Vec::new();
        let mut total_vertices = 0usize;
        for (i, p) in placements.iter().chain(rooms).enumerate() {
            source.check()?;
            let room = i >= placements.len();
            let model = if room {
                text(p, "model")?
            } else {
                text(p, "resolvedModel")?
            };
            let ps = parts
                .get(model)
                .ok_or(Error::Invalid("missing source model"))?;
            let mut m = identity();
            if room {
                let scale = vector(&p["scale"])?;
                for k in 0..3 {
                    m[k][k] = scale[k];
                }
            } else {
                let chain = list(p, "transformChain")?;
                need(
                    !chain.is_empty() && chain.len() <= 128,
                    "transform chain bound",
                )?;
                m = chain_world(chain)?;
            }
            let offset = vector(&p["offsetWorld"])?;
            for k in 0..3 {
                m[3][k] += offset[k];
            }
            if !room {
                let kind = required(required(p, "placement")?, "kind")?;
                need(kind.is_string() || kind.is_null(), "placement kind type")?;
                if kind == "preset" {
                    for k in 0..3 {
                        m[3][k] += anchor[k];
                    }
                }
            }
            // Retained scene computes inverse for every placement; singular inputs fail even if nonterrain.
            normal(m)?;
            let mask = if room {
                u32::MAX
            } else {
                uint(&p["model"], "visibleLayers")?
            };
            for part in ps {
                if mask & uint(&part.metadata, "renderLayer")? == 0 {
                    continue;
                }
                inventory.visible_parts += 1;
                let mat = materials
                    .get(model)
                    .ok_or(Error::Invalid("missing material inventory"))?;
                let name = text(&part.metadata, "name")?;
                let mut families = BTreeSet::new();
                for material in list(mat, "materials")? {
                    let mesh = required(material, "mesh")?
                        .as_str()
                        .ok_or(Error::Invalid("material mesh type"))?;
                    if mesh != name {
                        continue;
                    }
                    let technique = required(material, "technique")?;
                    if technique.is_null() {
                        families.insert("null".to_string());
                    } else {
                        families.insert(
                            technique
                                .as_str()
                                .ok_or(Error::Invalid("material technique type"))?
                                .to_owned(),
                        );
                    }
                }
                for f in &families {
                    *inventory.families.entry(f.clone()).or_default() += 1;
                }
                if families.len() != 1 || !families.contains("TerrainMaterial") {
                    continue;
                }
                let sha = text(mat, "sourceSHA256")?;
                crate::authority::parse_sha(sha)?;
                let surface = source_surface(part, m, i as u32, sha)?;
                total_vertices += surface.vertices.len();
                need(total_vertices <= 8_000_000, "scene terrain vertex bound")?;
                surfaces.push(surface);
            }
        }
        inventory.terrain_surfaces = surfaces.len() as u32;
        source.check()?;
        let facts = source_facts(&input);
        Ok(Self {
            inner: Arc::new(Scene {
                input,
                source,
                surfaces,
                inventory,
                facts,
            }),
        })
    }
    pub fn inventory(&self) -> &Inventory {
        &self.inner.inventory
    }
    pub fn input(&self) -> &SceneInput {
        &self.inner.input
    }
    pub fn demand_content(&self, b: Bounds) -> Result<[u8; 32]> {
        b.validate()?;
        let mut h = Sha256::new();
        h.update(b"d2r-map/terrain05/projected-crop-host/v1\0");
        h.update(self.inner.facts);
        for v in [b.min_x, b.max_x, b.min_z, b.max_z] {
            h.update(v.to_bits().to_le_bytes());
        }
        Ok(h.finalize().into())
    }
    pub fn prepare(&self, ticket: Ticket, b: Bounds) -> Result<TerrainGeometry> {
        self.inner.source.check_ticket(&ticket)?;
        need(
            ticket.content() == self.demand_content(b)?,
            "exact terrain demand content",
        )?;
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut receipts = Vec::new();
        for s in &self.inner.surfaces {
            self.inner.source.check_ticket(&ticket)?;
            if s.max[0] < b.min_x || s.min[0] > b.max_x || s.max[1] < b.min_z || s.min[1] > b.max_z
            {
                continue;
            }
            let before = indices.len();
            for tri in s.indices.chunks_exact(3) {
                let mut poly = tri
                    .iter()
                    .map(|i| s.vertices[*i as usize])
                    .collect::<Vec<_>>();
                for (axis, edge, sign) in [
                    (0, b.min_x, 1.),
                    (0, b.max_x, -1.),
                    (2, b.min_z, 1.),
                    (2, b.max_z, -1.),
                ] {
                    if poly.is_empty() {
                        break;
                    }
                    let mut dest = Vec::new();
                    for j in 0..poly.len() {
                        let a = poly[j];
                        let z = poly[(j + 1) % poly.len()];
                        let da = sign * (a[axis] - 1.224745 * a[1] - edge);
                        let db = sign * (z[axis] - 1.224745 * z[1] - edge);
                        if da >= -1e-7 {
                            dest.push(a)
                        }
                        if (da >= 0.) != (db >= 0.) {
                            let t = da / (da - db);
                            let mut v = [0.; 7];
                            for k in 0..7 {
                                v[k] = a[k] + (z[k] - a[k]) * t;
                            }
                            dest.push(v);
                        }
                    }
                    poly = dest;
                }
                if poly.len() >= 3 {
                    need(
                        vertices.len() + poly.len() <= 4_000_000
                            && indices.len() + (poly.len() - 2) * 3 <= 12_000_000,
                        "output geometry bound",
                    )?;
                    let start = vertices.len() as u32;
                    for v in poly.iter() {
                        let q = v.map(|x| x as f32);
                        need(q.iter().all(|v| v.is_finite()), "output finite f32")?;
                        vertices.push(q);
                    }
                    for i in 1..poly.len() - 1 {
                        indices.extend([start, start + i as u32, start + i as u32 + 1]);
                    }
                }
            }
            if indices.len() > before {
                receipts.push(Receipt {
                    source: s.source.clone(),
                    part: s.part.clone(),
                    instance: s.instance,
                    triangles: ((indices.len() - before) / 3) as u32,
                    original_model_sha256: s.model_sha.clone(),
                });
            }
        }
        self.inner.source.check_ticket(&ticket)?;
        Ok(TerrainGeometry {
            inner: Arc::new(Output {
                scene: self.clone(),
                ticket,
                vertices,
                indices,
                receipts,
                bounds: b,
            }),
        })
    }
}
