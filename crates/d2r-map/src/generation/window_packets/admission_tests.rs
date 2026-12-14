//! CPU evidence for per-section (per topology group) part admission.
//!
//! Every test needs the installed game storage (`D2R_GAME_FILES=<cache>`, `D2R_CASCLIB`);
//! they are `#[ignore]`d and return early without it. Run:
//! `cargo test -p d2r-map --lib admission -- --ignored --nocapture --test-threads 1`.
use super::resolve;
use super::super::packet::Family;
use super::super::scene::SourceCatalog;
use crate::generation::model_import::{ImportedModel, ModelRoots, import_model};
use crate::instances::{Instance, WindowInstances};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;

const STONEWALLS: &str = "data/hd/env/model/act1/outdoors/act1_outdoors_stonewalls";
const IVY: [&str; 4] = ["l_wall02_ivy01", "r_wall02_ivy01", "r_wall02_ivy02", "r_wall03_ivy01"];
const MAPLE03: &str = "data/hd/env/foliage/act1/model/act1_trees_maple/act1_tree_maple03_lod0.model";

fn ivy(m: &str) -> String {
    format!("{STONEWALLS}_staged/{m}_lod0.model")
}

fn game() -> &'static d2r_assets::gamefiles::GameFiles {
    d2r_assets::gamefiles::require()
}

/// Per mesh: its inventory rows (bindings in order) and its topology groups in part order.
/// Returns the violations of "group k binds row k, groups tile [0, n) in order".
///
/// Several original meshes of one model may share a name (crane01 `Group2Shape`, act3 roots
/// `LOD0SGShape`). Their parts and rows follow each other in mesh order, so the parts of one
/// name are split into mesh instances where a group starts again at triangle 0; each instance
/// is judged on its own, with its rows at `material_row - MaterialIndex`.
fn sections(m: &ImportedModel, print: bool) -> Vec<String> {
    let mut bad = Vec::new();
    let mut meshes: Vec<&str> = Vec::new();
    for p in &m.parts {
        if !meshes.contains(&p.name.as_str()) {
            meshes.push(&p.name);
        }
    }
    for mesh in meshes {
        let rows: Vec<(usize, &crate::generation::model_import::ImportedMaterial)> =
            m.materials.iter().enumerate().filter(|(_, r)| r.mesh == mesh).collect();
        let named = m.raw.iter().filter(|r| r.name == mesh).count();
        let all: Vec<_> = m.parts.iter().filter(|p| p.name == mesh).collect();
        let stride = m.raw.iter().find(|r| r.name == mesh).and_then(|r| r.vertices.as_ref().map(|v| v.stride));
        let mut instances: Vec<Vec<_>> = Vec::new();
        for p in all {
            match instances.last_mut() {
                Some(cur) if !(named > 1 && p.group.1 == 0) => cur.push(p),
                _ => instances.push(vec![p]),
            }
        }
        if print {
            println!("  mesh {mesh}: {} rows, {} meshes of this name, {} instances seen, stride {stride:?}", rows.len(), named, instances.len());
        }
        if instances.len() > named {
            bad.push(format!("{} {mesh}: {} group runs restart at triangle 0 but only {named} meshes have this name", m.source, instances.len()));
        }
        let mut row_total = 0;
        for (n, groups) in instances.iter().enumerate() {
            let base = groups[0].material_row.map(|r| r as i64 - groups[0].group.0);
            let mut next_tri = 0;
            let mut bindings_seen = 0;
            for (k, p) in groups.iter().enumerate() {
                let (mi, first, count) = p.group;
                let row = p.material_row.map(|r| &m.materials[r]);
                if print {
                    println!(
                        "    mesh#{n} group {k}: MaterialIndex {mi} tris [{first}, {}) -> row {:?} material {:?} technique {:?} albedo {:?}",
                        first + count,
                        p.material_row,
                        row.and_then(|r| r.material.as_deref()),
                        row.and_then(|r| r.technique.as_deref()),
                        p.material_maps.iter().find(|(u, _)| u == "AlbedoTexture").map(|(_, v)| v.rsplit(['/', '\\']).next().unwrap_or(v)),
                    );
                }
                if mi != k as i64 {
                    bad.push(format!("{} {mesh}#{n}: group {k} MaterialIndex {mi}", m.source));
                }
                if first != next_tri {
                    bad.push(format!("{} {mesh}#{n}: group {k} TriFirst {first} != {next_tri}", m.source));
                }
                next_tri = first + count;
                if p.material_row.map(|r| r as i64 - mi) != base {
                    bad.push(format!("{} {mesh}#{n}: group {k} row {:?} not at base {base:?} + MaterialIndex {mi}", m.source, p.material_row));
                }
                if row.is_some_and(|r| r.mesh != mesh) {
                    bad.push(format!("{} {mesh}#{n}: group {k} row of another mesh", m.source));
                }
                if p.indices.len() as i64 != count * 3 {
                    bad.push(format!("{} {mesh}#{n}: group {k} index count", m.source));
                }
                bindings_seen = bindings_seen.max(mi + 1);
            }
            row_total += bindings_seen;
        }
        if row_total != rows.len() as i64 {
            bad.push(format!("{} {mesh}: groups reach {row_total} bindings vs {} rows", m.source, rows.len()));
        }
    }
    bad
}

/// Section k of each wall model and of maple03 is the k-th index range of its mesh and
/// binds the k-th inventory row of that mesh (original `Groups[k].MaterialIndex == k`).
#[test]
#[ignore]
fn section_k_is_row_k() {
    let g = game();
    let mut models: Vec<String> = IVY.iter().map(|m| ivy(m)).collect();
    models.push(format!("{STONEWALLS}/l_wall02_lod0.model"));
    models.push(MAPLE03.into());
    let mut bad = Vec::new();
    for path in &models {
        let m = import_model(path, &g.read(path).unwrap()).unwrap();
        println!("{path}");
        bad.extend(sections(&m, true));
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Every `.model` under data/hd/env: how many meshes have more than one group, and every
/// group whose MaterialIndex differs from its position (the per-row hypothesis would fail).
#[test]
#[ignore]
fn section_scan_env_models() {
    let g = game();
    let mut paths: Vec<&str> = g.paths().filter(|p| p.starts_with("data/hd/env/") && p.ends_with(".model")).collect();
    paths.sort();
    // 8 threads: each model is extracted from the storage on first read.
    type Scan = (u32, u32, u32, u32, Vec<String>, BTreeMap<String, u32>);
    let chunks: Vec<Vec<&str>> = paths.chunks(paths.len().div_ceil(8).max(1)).map(|c| c.to_vec()).collect();
    let results: Vec<Scan> = std::thread::scope(|sc| {
        let hs: Vec<_> = chunks
            .into_iter()
            .map(|chunk| {
                sc.spawn(move || {
                    let (mut models, mut multi, mut mixed, mut errors) = (0, 0, 0, 0);
                    let mut bad = Vec::new();
                    let mut mixes: BTreeMap<String, u32> = BTreeMap::new();
                    for path in chunk {
                        let Ok(bytes) = g.read(path) else {
                            errors += 1;
                            continue;
                        };
                        let Ok(m) = import_model(path, &bytes) else {
                            errors += 1;
                            continue;
                        };
                        models += 1;
                        let mut by_mesh: HashMap<&str, Vec<Option<&str>>> = HashMap::new();
                        for p in &m.parts {
                            by_mesh.entry(&p.name).or_default().push(p.material_row.and_then(|r| m.materials[r].technique.as_deref()));
                        }
                        for t in by_mesh.values() {
                            if t.len() > 1 {
                                multi += 1;
                                let mut s: Vec<&str> = t.iter().map(|x| x.unwrap_or("None")).collect();
                                s.sort();
                                s.dedup();
                                if s.len() > 1 {
                                    mixed += 1;
                                    *mixes.entry(s.join("+")).or_default() += 1;
                                }
                            }
                        }
                        for r in &m.materials {
                            let b = r.scalar_block;
                            let class = if b == [0; 4] { "zero" } else if b[..3] == [0; 3] { "emissive only" } else if b[3] == 0 { "thresholds only" } else { "thresholds+emissive" };
                            *mixes.entry(format!("~scalar block {} / {class}", r.technique.as_deref().unwrap_or("None"))).or_default() += 1;
                            if r.technique.as_deref() == Some("AlphaThresholdMaterial") {
                                *mixes.entry(format!("~AlphaThresholdMaterial cb4.x {}", f32::from_bits(r.alpha_threshold))).or_default() += 1;
                            }
                        }
                        bad.extend(sections(&m, false));
                    }
                    (models, multi, mixed, errors, bad, mixes)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let (mut models, mut multi, mut mixed, mut errors) = (0, 0, 0, 0);
    let mut bad = Vec::new();
    let mut mixes: BTreeMap<String, u32> = BTreeMap::new();
    for (a, b, c, d, e, f) in results {
        models += a;
        multi += b;
        mixed += c;
        errors += d;
        bad.extend(e);
        for (k, v) in f {
            *mixes.entry(k).or_default() += v;
        }
    }
    println!("env models {models} (unreadable/import errors {errors}); meshes with >1 group {multi}; mixed-technique meshes {mixed}");
    for (k, v) in &mixes {
        println!("  {v:5} {k}");
    }
    let mut by_model: BTreeMap<&str, u32> = BTreeMap::new();
    for b in &bad {
        *by_model.entry(b.split(' ').next().unwrap_or("")).or_default() += 1;
    }
    println!("violations of group k = row k: {} in {} models", bad.len(), by_model.len());
    for (k, v) in &by_model {
        println!("  model {v:4} {k}");
    }
    for b in bad.iter().take(400) {
        println!("  {b}");
    }
    assert!(bad.is_empty(), "group k = row k fails in {} models", by_model.len());
}

/// Bank / foliage admission of single-instance windows under the per-section rule
/// (`instance_generation::resolve`) next to the previous per-mesh rule.
#[test]
#[ignore]
fn ivy_wall_stones_admitted() {
    let g = game();
    let catalog = SourceCatalog::import_only(Path::new("."), [0.0; 3], ModelRoots(vec![g.mirror().to_path_buf()]));
    let opaque = Mutex::new(HashMap::new());
    let mut models: Vec<String> = IVY.iter().map(|m| ivy(m)).collect();
    let plain = [format!("{STONEWALLS}/l_wall02_lod0.model"), format!("{STONEWALLS}/r_wall02_lod0.model"), MAPLE03.to_string()];
    models.extend(plain.iter().cloned());
    for model in &models {
        let inst = WindowInstances {
            key: [0, 0],
            assets: vec![model.clone()],
            entities: vec![String::new()],
            instances: vec![Instance { asset: 0, entity: 0, visible: u32::MAX, shadow_mask: None, world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] }],
            ..Default::default()
        };
        let rec = catalog.record(model).unwrap();
        let parts = catalog.parts(model);
        // Previous rule: every inventory row of the part's mesh.
        let tech = |fam: Family| match fam {
            Family::Bank => "StandardMaterial",
            Family::Foliage => "FoliageMaterial",
        };
        let ok = |t: &[Option<&str>], fam: Family| !t.is_empty() && t.iter().all(|t| *t == Some(tech(fam)));
        let mesh_rule = |fam: Family| parts.iter().filter(|p| ok(&rec.techniques(&p.name), fam)).count();
        let section_rule = |fam: Family| parts.iter().filter(|p| ok(&rec.part_techniques(p), fam)).count();
        let bank = resolve(Family::Bank, &inst, &catalog, &opaque).unwrap();
        let foliage = resolve(Family::Foliage, &inst, &catalog, &opaque).unwrap();
        let albedo = |d: &super::ResolvedDraw| d.textures.iter().find(|t| t.slot == 10).map(|t| t.path.rsplit('/').next().unwrap().to_owned()).unwrap_or_default();
        println!(
            "{model}: parts {} | bank per-section {} (per-mesh rule technique-eligible {}) | foliage per-section {} (per-mesh {})",
            parts.len(),
            bank.len(),
            mesh_rule(Family::Bank),
            foliage.len(),
            mesh_rule(Family::Foliage)
        );
        for d in &bank {
            println!("    bank    {} idx {} stride {} albedo {}", d.part_name, d.index_count, d.stride, albedo(d));
        }
        for d in &foliage {
            println!("    foliage {} idx {} stride {} albedo {}", d.part_name, d.index_count, d.stride, albedo(d));
        }
        if IVY.iter().any(|m| model.contains(m)) {
            // Every StandardMaterial section of the mixed mesh is admitted, and only those.
            let standard = parts
                .iter()
                .filter(|p| p.material_row.and_then(|r| rec.materials[r].1.as_deref()) == Some("StandardMaterial"))
                .count();
            assert!(standard > 0, "{model}: no Standard section");
            assert_eq!(bank.len(), standard, "{model}: stones admitted");
            // Each admitted draw carries its own section's material (stones: stone wall albedo).
            let stones = parts
                .iter()
                .filter(|p| p.material_row.and_then(|r| rec.materials[r].1.as_deref()) == Some("StandardMaterial"))
                .filter(|p| p.maps.get("AlbedoTexture").and_then(|v| v.as_str()).is_some_and(|a| a.contains("stonewall")))
                .count();
            assert!(stones >= 3, "{model}: stone sections");
            assert_eq!(bank.iter().filter(|d| albedo(d).contains("stonewall")).count(), stones, "{model}: every stone section admitted");
        } else if model == MAPLE03 {
            // Mixed trunk mesh {Standard a, Standard b, Foliage c on stride 20}: both bark
            // sections are admitted to the bank (previous rule: none); c stays skipped.
            assert_eq!(bank.len(), 2, "{model}: trunk bark sections");
            assert_eq!(mesh_rule(Family::Bank), 0);
        } else {
            // Single-technique meshes: the per-section rule admits exactly the same parts.
            for fam in [Family::Bank, Family::Foliage] {
                for p in parts.iter() {
                    assert_eq!(ok(&rec.techniques(&p.name), fam), ok(&rec.part_techniques(p), fam), "{model} {}: plain model unchanged", p.name);
                }
                assert_eq!(mesh_rule(fam), section_rule(fam));
            }
        }
    }
}

/// Every material binding of the models named in `D2R_MODELS` (comma-separated stems,
/// `<stem>_lod0.model` under data/hd/env) with every `ExtendedData` member of the material
/// (strings, numbers, ints) and its map usages: evidence for the gated classes (step 2).
#[test]
#[ignore]
fn material_extended_data() {
    use d2r_assets::gr2::{Node, Reader};
    let g = game();
    let stems = std::env::var("D2R_MODELS").unwrap_or_else(|_| "cottage05,roof05,act1_tree_oak02,tent01,vase02,candle01".into());
    fn value(r: &mut Reader, n: Node, depth: u32) -> String {
        let mut out = Vec::new();
        for m in r.members(n).unwrap_or_default() {
            let Ok(f) = r.find(n, &m.name) else { continue };
            let v = match m.kind {
                8 => r.string(f).map(|s| format!("{s:?}")).unwrap_or_else(|_| "null".into()),
                10 | 21 | 11..=18 => (0..m.array.max(1)).map(|i| r.number(f.clone(), i).map(|x| format!("{x}")).unwrap_or_default()).collect::<Vec<_>>().join(","),
                19 | 20 => r.int(f.data).map(|x| format!("{}", x as i32)).unwrap_or_default(),
                1 | 2 | 5 if depth < 2 => match r.object(f) {
                    Ok(o) if o.data.valid() && o.type_ref.valid() => format!("{{{}}}", value(r, o, depth + 1)),
                    _ => "null".into(),
                },
                k => format!("<kind {k}>"),
            };
            out.push(format!("{}={v}", m.name));
        }
        out.join(" ")
    }
    for stem in stems.split(',').filter(|s| !s.is_empty()) {
        let suffix = format!("/{stem}_lod0.model");
        let paths: Vec<String> = g.paths().filter(|p| p.starts_with("data/hd/env/") && p.ends_with(&suffix)).map(str::to_owned).collect();
        for path in paths {
            let bytes = g.read(&path).unwrap();
            let mut r = Reader::new(&bytes).unwrap();
            let root = r.root();
            let model_ext = r.find(root, "ExtendedData").ok().and_then(|f| r.object(f).ok()).map(|o| value(&mut r, o, 1)).unwrap_or_default();
            println!("{path}: model ExtendedData {model_ext}");
            let mf = r.find(root, "Meshes").unwrap();
            for mesh in r.array(mf).unwrap() {
                let name = r.find(mesh, "Name").and_then(|f| r.string(f)).unwrap_or_default();
                let Ok(bf) = r.find(mesh, "MaterialBindings") else { continue };
                for (i, b) in r.array(bf).unwrap().into_iter().enumerate() {
                    let Ok(mf) = r.find(b, "Material") else { continue };
                    let Ok(m) = r.object(mf) else { continue };
                    if !m.data.valid() {
                        continue;
                    }
                    let mname = r.find(m, "Name").and_then(|f| r.string(f)).unwrap_or_default();
                    let ext = r.find(m, "ExtendedData").ok().and_then(|f| r.object(f).ok()).filter(|o| o.data.valid() && o.type_ref.valid()).map(|o| value(&mut r, o, 1)).unwrap_or_default();
                    let mut usages = Vec::new();
                    if let Ok(af) = r.find(m, "Maps") {
                        for e in r.array(af).unwrap_or_default() {
                            usages.push(r.find(e, "Usage").and_then(|f| r.string(f)).unwrap_or_default());
                        }
                    }
                    println!("  mesh {name} binding {i} material {mname:?}\n    maps {usages:?}\n    ExtendedData {ext}");
                }
            }
        }
    }
}

fn one_instance(model: &str) -> WindowInstances {
    WindowInstances {
        key: [0, 0],
        assets: vec![model.to_owned()],
        entities: vec![String::new()],
        instances: vec![Instance { asset: 0, entity: 0, visible: u32::MAX, shadow_mask: None, world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] }],
        ..Default::default()
    }
}

/// Step 2a: the slot-12 ORM alpha gate. cottage05 (the black Cott5A cottage) and the act2 town
/// vase02 (material small_props01) have
/// Standard sections whose ORM alpha is not all 255. Their materials give an all-zero original
/// scalar block (`EmissiveIntensity` 0 and no enabled threshold). PS b4 is therefore zero
/// and the ORM alpha is unread: every Standard section is admitted. Before this change,
/// the gated sections were skipped.
#[test]
#[ignore]
fn slot12_gate_follows_scalar_block() {
    let g = game();
    let catalog = SourceCatalog::import_only(Path::new("."), [0.0; 3], ModelRoots(vec![g.mirror().to_path_buf()]));
    let opaque = Mutex::new(HashMap::new());
    for model in [
        "data/hd/env/model/act1/outdoors/act1_outdoors_cottages/cottage05_lod0.model",
        "data/hd/env/model/act1/outdoors/act1_outdoors_cottages/cottage05_front_lod0.model",
        "data/hd/env/model/act1/outdoors/act1_outdoors_cottages/cottage05_floor_lod0.model",
        "data/hd/env/model/global/prop/act2/town/act2_town_bottles/vase02_lod0.model",
    ] {
        let model = model.to_owned();
        let m = import_model(&model, &g.read(&model).unwrap()).unwrap();
        let rec = catalog.record(&model).unwrap();
        let parts = catalog.parts(&model);
        let bank = resolve(Family::Bank, &one_instance(&model), &catalog, &opaque).unwrap();
        let mut standard = 0;
        let mut gated = 0;
        for p in parts.iter().filter(|p| rec.part_techniques(p) == [Some("StandardMaterial")]) {
            standard += 1;
            let row = &m.materials[p.material_row.unwrap()];
            let orm = p.maps.get("ORMTexture").and_then(|v| v.as_str()).unwrap();
            let t = catalog.texture(orm).unwrap();
            let all255 = t.omitted_bc3_opaque && (0..t.levels.len()).all(|i| super::super::packet::bc3_alpha_opaque(t.level(i)));
            println!("{model} {} {:?}: block {:08x?} ORM {} alpha all-255 {all255}", p.name, row.material, row.scalar_block, orm.rsplit('/').next().unwrap());
            assert_eq!(p.scalar_block, Some(row.scalar_block));
            assert_eq!(row.scalar_block, [0; 4], "{model}: zero scalar block");
            gated += usize::from(!all255);
        }
        println!("{model}: Standard sections {standard}, ORM alpha not all 255 {gated}, bank draws now {}", bank.len());
        assert!(gated > 0, "{model}: the gate was the blocker");
        assert_eq!(bank.len(), standard, "{model}: every Standard section admitted");
    }
}

/// parts 2b: the AlphaThresholdMaterial pass constant (key 21 = PS b4, `cb4[0].x` of the
/// prepass/caster alpha test) per section, from the material's `ExtendedData.AlphaThreshold`
/// (default 0.5 when absent). These sections stay unadmitted until the alpha-test programs
/// exist in the renderer.
#[test]
#[ignore]
fn alpha_threshold_material_constant() {
    let g = game();
    let catalog = SourceCatalog::import_only(Path::new("."), [0.0; 3], ModelRoots(vec![g.mirror().to_path_buf()]));
    let opaque = Mutex::new(HashMap::new());
    for (model, want) in [
        ("data/hd/env/model/act1/outdoors/act1_outdoors_cottages/roof05_lod0.model", 0.5f32),
        ("data/hd/env/foliage/act1/model/act1_trees_oak/act1_tree_oak02_lod0.model", 0.4),
        ("data/hd/env/model/act1/outdoors/act1_outdoors_markers/tent01_lod0.model", 0.76),
    ] {
        let model = model.to_owned();
        let m = import_model(&model, &g.read(&model).unwrap()).unwrap();
        let rec = catalog.record(&model).unwrap();
        let parts = catalog.parts(&model);
        let bank = resolve(Family::Bank, &one_instance(&model), &catalog, &opaque).unwrap();
        let mut found = 0;
        for p in parts.iter().filter(|p| rec.part_techniques(p) == [Some("AlphaThresholdMaterial")]) {
            let row = &m.materials[p.material_row.unwrap()];
            let v = f32::from_bits(row.alpha_threshold);
            println!("{model} {} {:?}: cb4.x {v} ({:08x}), scalar block {:08x?}, albedo {:?}", p.name, row.material, row.alpha_threshold, row.scalar_block, p.maps.get("AlbedoTexture"));
            assert_eq!(v.to_bits(), want.to_bits(), "{model}: AlphaThreshold");
            found += 1;
        }
        println!("{model}: AlphaThresholdMaterial sections {found}, bank draws {} (alpha-test sections not admitted)", bank.len());
        assert!(found > 0, "{model}: has an AlphaThresholdMaterial section");
    }
}

/// parts 2c/2d: vertex layouts of meshes per technique (Foliage, AlphaThreshold, StandardHair,
/// Grunge, Standard; Act I env models). Key: stride, declared members, and whether the mesh also
/// has sections of other techniques.
#[test]
#[ignore]
fn foliage_vertex_layouts() {
    let g = game();
    let mut paths: Vec<&str> = g.paths().filter(|p| p.starts_with("data/hd/env/") && p.contains("act1") && p.ends_with("_lod0.model")).collect();
    paths.sort();
    // (technique, stride, mixed, fields) -> (meshes, example); each mesh counted once per technique
    // it carries, by its own vertex block (`raw_mesh`).
    let mut census: BTreeMap<(String, String), (u32, String)> = BTreeMap::new();
    let wanted = ["FoliageMaterial", "AlphaThresholdMaterial", "StandardHair", "GrungeMaterial", "StandardMaterial"];
    for path in &paths {
        let Ok(bytes) = g.read(path) else { continue };
        let Ok(m) = import_model(path, &bytes) else { continue };
        for (ri, raw) in m.raw.iter().enumerate() {
            let techs: Vec<&str> = m.parts.iter().filter(|p| p.raw_mesh == ri).map(|p| p.material_row.and_then(|r| m.materials[r].technique.as_deref()).unwrap_or("None")).collect();
            let Some(v) = &raw.vertices else { continue };
            let fields: Vec<String> = v.fields.iter().map(|f| format!("{}:{}", f.name, f.size)).collect();
            let mut seen: Vec<&str> = techs.clone();
            seen.sort();
            seen.dedup();
            for t in seen.into_iter().filter(|t| wanted.contains(t)) {
                let mixed = if techs.iter().all(|x| *x == t) { "only" } else { "mixed" };
                let e = census.entry((t.to_string(), format!("stride {} {mixed} [{}]", v.stride, fields.join(" ")))).or_insert((0, String::new()));
                e.0 += 1;
                if e.1.is_empty() {
                    e.1 = format!("{path} {}", raw.name);
                }
            }
        }
    }
    println!("act1 lod0 models {}", paths.len());
    for ((t, k), (n, ex)) in &census {
        println!("  {t:24} {n:5} {k}
        e.g. {ex}");
    }
}

/// Same-name meshes. Each part's vertex block is its own mesh's block (`raw_mesh`), not
/// the first mesh with that name. Counts the parts whose name lookup would pick another block and
/// checks that resolved bank/foliage draws take the vertex count of their own mesh.
#[test]
#[ignore]
fn same_name_meshes_use_their_own_vertices() {
    let g = game();
    let mut paths: Vec<&str> = g.paths().filter(|p| p.starts_with("data/hd/env/") && p.contains("act1") && p.ends_with("_lod0.model")).collect();
    paths.sort();
    let catalog = SourceCatalog::import_only(Path::new("."), [0.0; 3], ModelRoots(vec![g.mirror().to_path_buf()]));
    let opaque = Mutex::new(HashMap::new());
    let (mut models, mut wrong_by_name, mut draws) = (0, 0, 0);
    for path in &paths {
        let Ok(bytes) = g.read(path) else { continue };
        let Ok(m) = import_model(path, &bytes) else { continue };
        if !m.raw.iter().enumerate().any(|(i, r)| m.raw[..i].iter().any(|q| q.name == r.name)) {
            continue;
        }
        models += 1;
        for p in &m.parts {
            let own = m.raw[p.raw_mesh].vertices.as_ref().unwrap();
            assert_eq!(m.raw[p.raw_mesh].name, p.name);
            assert_eq!(own.count as usize * 3, p.positions.len(), "{path} {}: own mesh vertex count", p.name);
            let first = m.raw.iter().position(|r| r.name == p.name).unwrap();
            if first != p.raw_mesh && m.raw[first].vertices.as_ref().map(|v| (v.count, &v.bytes)) != Some((own.count, &own.bytes)) {
                wrong_by_name += 1;
                println!("  {path} {} (mesh {} of name; first {first}) technique {:?}", p.name, p.raw_mesh, p.material_row.and_then(|r| m.materials[r].technique.as_deref()));
            }
        }
        let model = path.to_string();
        for fam in [Family::Bank, Family::Foliage] {
            for d in resolve(fam, &one_instance(&model), &catalog, &opaque).unwrap() {
                let ip = m.parts.iter().find(|p| p.raw_mesh == d.raw_index && p.name == d.part_name).expect("draw maps to its mesh");
                assert_eq!(d.vertex_count as usize * 3, ip.positions.len(), "{model} {}", d.part_name);
                draws += 1;
            }
        }
    }
    println!("act1 lod0 models with same-name meshes {models}; parts a name lookup would give another vertex block {wrong_by_name}; draws checked {draws}");
    assert!(models > 0);
}

/// parts 2d: material texture maps under the original helper rule (Act I env `_lod0` models).
/// Per technique and requested name: bound file, missing (-> black4x4_alb), refused; plus rows
/// where a later duplicate `Usage` names another file (the previous rule took the later one).
/// Then the bank/foliage draws of the models with a missing name, original rule vs previous rule.
#[test]
#[ignore]
fn missing_maps_bind_the_original_default() {
    use crate::generation::model_import::{MISSING_MAP_TEXTURE, MapBinding};
    let g = game();
    let mut paths: Vec<&str> = g.paths().filter(|p| p.starts_with("data/hd/env/") && p.contains("act1") && p.ends_with("_lod0.model")).collect();
    paths.sort();
    let catalog = SourceCatalog::import_only(Path::new("."), [0.0; 3], ModelRoots(vec![g.mirror().to_path_buf()]));
    let def = catalog.texture(MISSING_MAP_TEXTURE).expect("original default texture");
    println!("{MISSING_MAP_TEXTURE}: tag {} levels {}", def.tag, def.levels.len());
    let names: [(&str, &[&str]); 2] = [
        ("StandardMaterial", &["AlbedoTexture", "NormalTexture", "ORMTexture"]),
        ("FoliageMaterial", &["AlbedoTexture", "NormalTexture", "ORMTexture", "BackscatterTexture"]),
    ];
    let mut census: BTreeMap<String, (u32, String)> = BTreeMap::new();
    let mut missing_models = Vec::new();
    for path in &paths {
        let Ok(bytes) = g.read(path) else { continue };
        let Ok(m) = import_model(path, &bytes) else { continue };
        let mut has_missing = false;
        for row in &m.materials {
            let Some((tech, req)) = names.iter().find(|(t, _)| row.technique.as_deref() == Some(*t)) else { continue };
            for n in req.iter() {
                let b = row.map_binding(n);
                let k = match b {
                    MapBinding::File(_) => "file",
                    MapBinding::Missing => "missing",
                    MapBinding::Refused => "refused",
                };
                has_missing |= b == MapBinding::Missing;
                let e = census.entry(format!("{tech} {n} {k}")).or_insert((0, String::new()));
                e.0 += 1;
                if e.1.is_empty() && k != "file" {
                    e.1 = format!("{path} {:?}", row.material);
                }
                let files: Vec<&Option<String>> = row.maps.iter().filter(|(u, _)| u == n).map(|(_, f)| f).collect();
                if files.len() > 1 && files.iter().any(|f| *f != files[0]) {
                    let e = census.entry(format!("{tech} {n} duplicate usage, different file")).or_insert((0, String::new()));
                    e.0 += 1;
                    if e.1.is_empty() {
                        e.1 = format!("{path} {:?} {files:?}", row.material);
                    }
                }
            }
        }
        if has_missing {
            missing_models.push(path.to_string());
        }
    }
    for (k, (n, ex)) in &census {
        println!("  {n:6} {k}{}", if ex.is_empty() { String::new() } else { format!("\n         e.g. {ex}") });
    }
    let opaque = Mutex::new(HashMap::new());
    let (mut bank, mut foliage, mut with_default) = (0, 0, 0);
    for model in &missing_models {
        for fam in [Family::Bank, Family::Foliage] {
            for d in resolve(fam, &one_instance(model), &catalog, &opaque).unwrap() {
                if fam == Family::Bank { bank += 1 } else { foliage += 1 }
                if d.textures.iter().any(|t| t.path == MISSING_MAP_TEXTURE) {
                    with_default += 1;
                }
            }
        }
    }
    println!("models with a missing name {}; their draws now: bank {bank}, foliage {foliage}, binding the default {with_default}", missing_models.len());
}

/// parts 2b route B: with the AlphaThreshold append on, the bank packet is the Standard
/// packet (byte-identical prefix; only the draw count changes) followed by the AT sections,
/// starting at `alpha_threshold_first`. Each AT draw carries its material's raw AlphaThreshold
/// in PS b4.x (root 18, offset 0). Off (the default), nothing changes.
#[test]
#[ignore = "reads the legacy pond19 base packet outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn alpha_threshold_draws_append_to_the_bank_packet() {
    use super::super::packet::{BLOCK, BasePacket, Camera, PS_B4_AT, RingOutputs, build_with};
    use super::super::scene::{Place, WindowScene, WindowTerrain};
    use std::sync::Arc;
    let g = game();
    let root = std::env::var("D2R_WINDOW_FIXTURE_ROOT").expect("D2R_WINDOW_FIXTURE_ROOT (repository with the legacy base packet)");
    let base = BasePacket::load(&Path::new(&root).join("artifacts/synchronous-water/pond19/base-packet.bin")).unwrap();
    let ring_file = |n: u32| -> Arc<[u8]> {
        let mut b = b"D2TCGPU1".to_vec();
        b.extend_from_slice(&n.to_le_bytes());
        b.extend_from_slice(&n.to_le_bytes());
        b.resize(16 + (n * n * 16) as usize, 0);
        b.into()
    };
    let ring = RingOutputs::new(ring_file(2304), ring_file(2304), ring_file(1152), ring_file(1152)).unwrap();
    let catalog = Arc::new(SourceCatalog::import_only(Path::new("."), [0.0; 3], ModelRoots(vec![g.mirror().to_path_buf()])));
    let place = |model: &str, x: f64| Place {
        model: Arc::from(model),
        visible: u32::MAX,
        world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, 0.0, 0.0, 1.0]],
        entity: Arc::from(format!("e{x}")),
        shadow_mask: Some(1),
        light_mask: Some(19),
    };
    let scene = WindowScene::for_test(
        catalog,
        vec![
            place("data/hd/env/model/act1/outdoors/act1_outdoors_cottages/roof05_lod0.model", 0.0),
            place("data/hd/env/model/act1/outdoors/act1_outdoors_cottages/cottage05_front_lod0.model", 10.0),
            place("data/hd/env/foliage/act1/model/act1_trees_oak/act1_tree_oak02_lod0.model", 20.0),
        ],
        [0, 0],
    );
    let terrain = WindowTerrain { vertices: vec![], indices: vec![] };
    let camera = Camera::source_fixture();
    let (off, s0) = build_with(Family::Bank, &scene, &camera, &base, &ring, [0, 0], &terrain, false).unwrap();
    let (on, s1) = build_with(Family::Bank, &scene, &camera, &base, &ring, [0, 0], &terrain, true).unwrap();
    assert_eq!(s0.alpha_threshold_first, None);
    assert!(s0.receipts.iter().all(|r| r.technique == "StandardMaterial" && r.alpha_threshold.is_none()));
    let n = s1.alpha_threshold_first.expect("AT pass ran") as usize;
    assert_eq!(n, s0.draws as usize, "AT draws start after every Standard draw");
    assert!(s1.draws as usize > n, "roof05 / oak02 trunk AlphaThreshold sections are appended");
    assert_eq!(&s1.receipts[..n].iter().map(|r| (&r.source, &r.part)).collect::<Vec<_>>(), &s0.receipts.iter().map(|r| (&r.source, &r.part)).collect::<Vec<_>>());
    for r in &s1.receipts[n..] {
        assert_eq!(r.technique, "AlphaThresholdMaterial");
        println!("  AT draw {} / {} b4.x {:?}", r.source, r.part, r.alpha_threshold.map(f32::from_bits));
    }
    // Byte prefix: identical except the draw count word (24..28) and the final terminator.
    assert_eq!(&on[..24], &off[..24]);
    assert_eq!(&on[28..off.len() - 4], &off[28..off.len() - 4]);
    // First AT draw: [vertex count][index count][28-root constants]...; b4.x = its threshold.
    let rc = off.len() - 4 + 8;
    let b4 = u32::from_le_bytes(on[rc + PS_B4_AT..rc + PS_B4_AT + 4].try_into().unwrap());
    assert_eq!(Some(b4), s1.receipts[n].alpha_threshold);
    assert!(on[rc + PS_B4_AT + 4..rc + PS_B4_AT + BLOCK].iter().all(|b| *b == 0), "rest of b4 stays zero");
    println!("bank draws: standard {n}, with AT {} (alpha_threshold_first {n}); first AT b4.x = {}", s1.draws, f32::from_bits(b4));
}

/// parts rest bake (installed data): the camp's skinned non-foliage sections reach the bank
/// packet as baked raw20 draws (wagon canvases as AlphaThreshold draws, street lantern / hanging
/// gourds), the cloth drivers never do, and the foliage tent canvas stays out of the bank packet.
#[test]
#[ignore = "reads the legacy pond19 base packet outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn rest_baked_skinned_sections_reach_the_bank_packet() {
    use super::super::packet::{BasePacket, Camera, RingOutputs, build_with};
    use super::super::scene::{Place, WindowScene, WindowTerrain};
    use std::sync::Arc;
    let g = game();
    let root = std::env::var("D2R_WINDOW_FIXTURE_ROOT").expect("D2R_WINDOW_FIXTURE_ROOT (repository with the legacy base packet)");
    let base = BasePacket::load(&Path::new(&root).join("artifacts/synchronous-water/pond19/base-packet.bin")).unwrap();
    let ring_file = |n: u32| -> Arc<[u8]> {
        let mut b = b"D2TCGPU1".to_vec();
        b.extend_from_slice(&n.to_le_bytes());
        b.extend_from_slice(&n.to_le_bytes());
        b.resize(16 + (n * n * 16) as usize, 0);
        b.into()
    };
    let ring = RingOutputs::new(ring_file(2304), ring_file(2304), ring_file(1152), ring_file(1152)).unwrap();
    let catalog = Arc::new(SourceCatalog::import_only(Path::new("."), [0.0; 3], ModelRoots(vec![g.mirror().to_path_buf()])));
    let place = |model: &str, x: f64| Place {
        model: Arc::from(model),
        visible: u32::MAX,
        world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, 0.0, 0.0, 1.0]],
        entity: Arc::from(format!("e{x}")),
        shadow_mask: Some(1),
        light_mask: Some(19),
    };
    let models = [
        "data/hd/env/model/act1/town/act1_town_tents/act1_town_wagon02_canvas_a/wagon02_canvas_a_lod0.model",
        "data/hd/env/model/act1/town/act1_town_tents/act1_town_wagon04_canvas_b/wagon04_canvas_b_lod0.model",
        "data/hd/env/model/global/prop/act2/town/act2_town_lights/street_lantern01_lod0.model",
        "data/hd/env/model/global/prop/act2/town/act2_town_hanging_props/hanging_gourds01/hanging_gourds01_lod0.model",
        "data/hd/env/model/act1/town/act1_town_tents/act1_town_tent01_canvas_b/tent01_canvas_b_lod0.model",
    ];
    let scene = WindowScene::for_test(catalog, models.iter().enumerate().map(|(i, m)| place(m, 10.0 * i as f64)).collect(), [0, 0]);
    let terrain = WindowTerrain { vertices: vec![], indices: vec![] };
    let (_, s) = build_with(Family::Bank, &scene, &Camera::source_fixture(), &base, &ring, [0, 0], &terrain, true).unwrap();
    let drawn: Vec<(String, &str)> = s.receipts.iter().map(|r| (r.part.clone(), r.technique)).collect();
    println!("bank draws {drawn:?}");
    assert!(drawn.iter().all(|(p, _)| !p.ends_with("_driverShape")), "cloth drivers are withheld");
    assert!(drawn.contains(&("wagon02_canvas_aShape".into(), "AlphaThresholdMaterial")), "baked wagon02 canvas AT draw");
    assert!(drawn.contains(&("wagon04_canvas_aShape".into(), "AlphaThresholdMaterial")), "baked wagon04 canvas AT draw");
    assert!(drawn.iter().any(|(p, _)| p == "street_lantern01Shape"), "baked street lantern");
    assert!(drawn.iter().any(|(p, _)| p == "hanging_gourds01Shape"), "baked hanging gourds");
    assert!(drawn.iter().all(|(p, _)| p != "tent01_canvas_bShape"), "Foliage tent canvas is not a bank draw");
}

/// parts 2c packet side (installed data; contract with light1124): `D2R_FOLIAGE20=1` appends
/// the FoliageMaterial sections on 20-byte rows after every raw24 draw of the foliage packet.
/// The raw24 prefix is byte-identical (only the draw count changes), every draw from
/// `foliage20_first` on has bit 31 of its vertex-count word set and count * 20 vertex bytes, no
/// raw24 draw has the bit. Off, nothing changes.
#[test]
#[ignore = "reads the legacy pond19 base packet outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn foliage20_draws_append_to_the_foliage_packet() {
    use super::super::packet::{BasePacket, Camera, FOLIAGE20_BIT, RingOutputs, build_with_foliage20};
    use super::super::scene::{Place, WindowScene, WindowTerrain};
    use std::sync::Arc;
    let g = game();
    let root = std::env::var("D2R_WINDOW_FIXTURE_ROOT").expect("D2R_WINDOW_FIXTURE_ROOT (repository with the legacy base packet)");
    let base = BasePacket::load(&Path::new(&root).join("artifacts/synchronous-water/pond19/base-packet.bin")).unwrap();
    let ring_file = |n: u32| -> Arc<[u8]> {
        let mut b = b"D2TCGPU1".to_vec();
        b.extend_from_slice(&n.to_le_bytes());
        b.extend_from_slice(&n.to_le_bytes());
        b.resize(16 + (n * n * 16) as usize, 0);
        b.into()
    };
    let ring = RingOutputs::new(ring_file(2304), ring_file(2304), ring_file(1152), ring_file(1152)).unwrap();
    let catalog = Arc::new(SourceCatalog::import_only(Path::new("."), [0.0; 3], ModelRoots(vec![g.mirror().to_path_buf()])));
    let place = |model: &str, x: f64| Place {
        model: Arc::from(model),
        visible: u32::MAX,
        world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, 0.0, 0.0, 1.0]],
        entity: Arc::from(format!("e{x}")),
        shadow_mask: Some(1),
        light_mask: Some(19),
    };
    let scene = WindowScene::for_test(
        catalog,
        vec![
            place("data/hd/env/foliage/act1/model/act1_bushes_hawthorn/act1_bush_hawthorn01_lod0.model", 0.0),
            place("data/hd/env/model/act1/town/act1_town_tents/act1_town_tent01_canvas_a/tent01_canvas_a_lod0.model", 10.0),
            place("data/hd/env/model/act1/town/act1_town_tents/act1_town_tent01_canvas_b/tent01_canvas_b_lod0.model", 20.0),
        ],
        [0, 0],
    );
    let terrain = WindowTerrain { vertices: vec![], indices: vec![] };
    let camera = Camera::source_fixture();
    let (off, s0) = build_with_foliage20(Family::Foliage, &scene, &camera, &base, &ring, [0, 0], &terrain, true, false).unwrap();
    let (on, s1) = build_with_foliage20(Family::Foliage, &scene, &camera, &base, &ring, [0, 0], &terrain, true, true).unwrap();
    assert_eq!(s0.foliage20_first, None);
    let n = s1.foliage20_first.expect("stride-20 pass ran") as usize;
    assert_eq!(n, s0.draws as usize, "stride-20 draws start after every raw24 draw");
    assert!(n > 0, "hawthorn raw24 draws");
    let parts: Vec<&str> = s1.receipts[n..].iter().map(|r| r.part.as_str()).collect();
    println!("foliage draws: raw24 {n}, stride-20 {parts:?}");
    assert!(parts.contains(&"tent01_canvas_aShape"), "tent01_canvas_a (20-byte) section");
    assert!(parts.contains(&"tent01_canvas_bShape"), "tent01_canvas_b (28-byte, rest-baked) section");
    assert!(parts.iter().all(|p| !p.ends_with("_driverShape")), "drivers withheld");
    assert_eq!(&on[..24], &off[..24]);
    assert_eq!(&on[28..off.len() - 4], &off[28..off.len() - 4], "raw24 prefix byte-identical");
    // Walk the draws: [vertex count][index count][28 roots][vertices][indices][textures].
    let rd = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    // Locate the first draw of `on`: the off packet ends with the 0 terminator where draw n starts.
    let mut at = off.len() - 4;
    for k in n..s1.draws as usize {
        let nv = rd(&on, at);
        assert!(nv & FOLIAGE20_BIT != 0, "draw {k}: bit 31");
        let (nv, ni) = ((nv & !FOLIAGE20_BIT) as usize, rd(&on, at + 4) as usize);
        at += 8 + 28 * 1536 + nv * 20 + ni * 4;
        let nt = rd(&on, at) as usize;
        at += 4;
        for _ in 0..nt {
            let w: Vec<u32> = (0..8).map(|i| rd(&on, at + 4 * i)).collect();
            at += 32;
            if w[2] == 2 {
                for _ in 0..w[6] {
                    let len = u64::from_le_bytes(on[at..at + 8].try_into().unwrap()) as usize;
                    at += 8 + len;
                }
            }
        }
    }
    assert_eq!(rd(&on, at), 0, "terminator after the last stride-20 draw");
    assert_eq!(at + 4, on.len());
}

/// parts technique index: for every `data/hd/env/**/*.model` of the installed storage,
/// `binding_techniques` (no mesh decode) equals the `(mesh, technique)` rows `import_model`
/// gives, row for row; prints how many models bind TerrainMaterial and the CPU time of both.
#[test]
#[ignore]
fn technique_index_matches_import_env_models() {
    use crate::generation::model_import::binding_techniques;
    let g = game();
    let mut paths: Vec<&str> = g.paths().filter(|p| p.starts_with("data/hd/env/") && p.ends_with(".model")).collect();
    paths.sort();
    let chunks: Vec<Vec<&str>> = paths.chunks(paths.len().div_ceil(8).max(1)).map(|c| c.to_vec()).collect();
    // (models compared, index errors, import errors, mismatches, terrain models, index s, import s)
    type Scan = (u32, u32, u32, Vec<String>, u32, f64, f64);
    let results: Vec<Scan> = std::thread::scope(|sc| {
        let hs: Vec<_> = chunks
            .into_iter()
            .map(|chunk| {
                sc.spawn(move || {
                    let (mut models, mut index_errors, mut import_errors, mut bad, mut terrain) = (0, 0, 0, Vec::new(), 0);
                    let (mut ti, mut tm) = (0f64, 0f64);
                    for path in chunk {
                        let Ok(bytes) = g.read(path) else {
                            import_errors += 1;
                            continue;
                        };
                        let t = std::time::Instant::now();
                        let index = binding_techniques(&bytes);
                        ti += t.elapsed().as_secs_f64();
                        let t = std::time::Instant::now();
                        let imported = import_model(path, &bytes);
                        tm += t.elapsed().as_secs_f64();
                        let (index, m) = match (index, imported) {
                            (Ok(i), Ok(m)) => (i, m),
                            (i, m) => {
                                // Both failing keeps the old class (missing source model); one
                                // failing alone changes what the scene reports, so list it.
                                index_errors += 1;
                                let class = match (&i, &m) {
                                    (Err(_), Err(_)) => "both",
                                    (Err(_), Ok(_)) => "INDEX ONLY",
                                    _ => "IMPORT ONLY",
                                };
                                let index_terrain = i.as_ref().ok().map(|i| i.iter().any(|(_, t)| t.iter().any(|t| t.as_deref() == Some("TerrainMaterial"))));
                                println!(
                                    "  error {class} {path}: index {:?} (terrain {index_terrain:?}); import {:?}",
                                    i.as_ref().err().map(|e| e.to_string()),
                                    m.as_ref().err().map(|e| e.to_string())
                                );
                                continue;
                            }
                        };
                        models += 1;
                        let rows: Vec<(&str, Option<&str>)> = m.materials.iter().map(|r| (r.mesh.as_str(), r.technique.as_deref())).collect();
                        let flat: Vec<(&str, Option<&str>)> = index.iter().flat_map(|(n, t)| t.iter().map(move |x| (n.as_str(), x.as_deref()))).collect();
                        if rows != flat {
                            bad.push(path.to_owned());
                        }
                        terrain += flat.iter().any(|(_, t)| *t == Some("TerrainMaterial")) as u32;
                    }
                    (models, index_errors, import_errors, bad, terrain, ti, tm)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let (mut models, mut errors, mut unread, mut bad, mut terrain, mut ti, mut tm) = (0, 0, 0, Vec::new(), 0, 0.0, 0.0);
    for (a, b, c, d, e, f, h) in results {
        models += a;
        errors += b;
        unread += c;
        bad.extend(d);
        terrain += e;
        ti += f;
        tm += h;
    }
    println!(
        "technique index: {models} env models compared ({errors} index or import errors, {unread} unreadable); {} mismatches; {terrain} bind TerrainMaterial; CPU index {ti:.1} s vs import {tm:.1} s (sum over 8 threads)",
        bad.len()
    );
    for b in bad.iter().take(10) {
        println!("  mismatch {b}");
    }
    assert!(bad.is_empty(), "technique index differs from the import rows");
}

/// parts 2a (nonzero scalar block, installed data): lantern02 (Burial Grounds) and
/// room_lantern01 (Cold Plains) are Standard sections whose original scalar block carries
/// `EmissiveIntensity` (word 3) and whose ORM alpha is not 255 everywhere. The AUTHORED slot-12
/// gate skipped them because the packet zero-filled PS b4. The block is now uploaded unchanged
/// as PS b4 (`scalar_b4`), so the draw equals the original for any ORM alpha and both admit.
#[test]
#[ignore]
fn nonzero_scalar_block_is_uploaded_as_ps_b4() {
    let g = game();
    let catalog = SourceCatalog::import_only(Path::new("."), [0.0; 3], ModelRoots(vec![g.mirror().to_path_buf()]));
    let opaque = Mutex::new(HashMap::new());
    for model in [
        "data/hd/env/model/global/prop/act1/barracks/act1_barracks_props/lantern02_lod0.model",
        "data/hd/env/model/global/prop/act1/outdoors/act1_outdoors_cottage_props/room_lantern01_lod0.model",
    ] {
        let model = model.to_owned();
        let m = import_model(&model, &g.read(&model).unwrap()).unwrap();
        let rec = catalog.record(&model).unwrap();
        let parts = catalog.parts(&model);
        let bank = resolve(Family::Bank, &one_instance(&model), &catalog, &opaque).unwrap();
        let (mut standard, mut gated) = (0, 0);
        for p in parts.iter().filter(|p| rec.part_techniques(p) == [Some("StandardMaterial")]) {
            standard += 1;
            let row = &m.materials[p.material_row.unwrap()];
            let orm = p.texture_path("ORMTexture").unwrap().unwrap().to_owned();
            let t = catalog.texture(&orm).unwrap();
            let all255 = t.omitted_bc3_opaque && (0..t.levels.len()).all(|i| super::super::packet::bc3_alpha_opaque(t.level(i)));
            println!(
                "{model} {} {:?}: block {:08x?} (EmissiveIntensity {}), ORM {} alpha all-255 {all255}",
                p.name,
                row.material,
                row.scalar_block,
                f32::from_bits(row.scalar_block[3]),
                orm.rsplit('/').next().unwrap()
            );
            assert_eq!(p.scalar_block, Some(row.scalar_block));
            assert_ne!(row.scalar_block, [0; 4], "{model}: nonzero scalar block");
            let b4 = super::scalar_b4(p).expect("nonzero block uploaded");
            for (i, w) in row.scalar_block.iter().enumerate() {
                assert_eq!(b4[4 * i..4 * i + 4], w.to_le_bytes(), "{model}: PS b4 word {i} = original block word");
            }
            gated += usize::from(!all255);
        }
        println!("{model}: Standard sections {standard}, ORM alpha not all 255 {gated}, bank draws now {}", bank.len());
        assert!(gated > 0, "{model}: the gate was the blocker");
        assert_eq!(bank.len(), standard, "{model}: every Standard section admitted");
    }
}

/// parts 2f (installed data, CPU): every GrungeMaterial section of the census models (seed
/// 3101: Rogue Encampment, Burial Grounds, Cold Plains) is admissible by the original grunge rule:
/// raw20 rows, Albedo / Normal / ORM bound by the original map helper in a packet format, and
/// PS b4.x = the material's own `AlphaIntensity` bits. No packet draws them yet (no consumer).
#[test]
#[ignore]
fn grunge_sections_are_admissible_with_their_alpha_intensity() {
    use super::super::packet::{Admit, GRUNGE_PASS, admit};
    let g = game();
    let catalog = SourceCatalog::import_only(Path::new("."), [0.0; 3], ModelRoots(vec![g.mirror().to_path_buf()]));
    let mut opaque = HashMap::new();
    let mut total = 0;
    for model in [
        "data/hd/env/model/global/grunge/dirt/grunge_act3_mud01_100_lod0.model",
        "data/hd/env/model/global/grunge/generic/grunge_ash01_100_lod0.model",
        "data/hd/env/model/global/grunge/dirt/grunge_erosion01_100_lod0.model",
        "data/hd/env/model/global/grunge/dirt/grunge_erosion02_100_lod0.model",
        "data/hd/env/model/global/grunge/generic/grunge_grunge_dark01_80_lod0.model",
        "data/hd/env/model/global/grunge/dirt/grunge_jungle_mud01_100_lod0.model",
        "data/hd/env/model/global/grunge/dirt/grunge_pressed_dirt01_100_lod0.model",
        "data/hd/env/model/global/grunge/generic/grunge_straw01_80_lod0.model",
        "data/hd/env/model/act1/outdoors/act1_outdoors_bridge/town_tracks_entrance01_lod0.model",
        "data/hd/env/model/act1/barracks/act1_barracks_props/bones07_lod0.model",
        "data/hd/env/model/act1/barracks/act1_barracks_props/bones08_lod0.model",
        "data/hd/env/model/global/grunge/damage/grunge_stonepile01_lod0.model",
    ] {
        let model = model.to_owned();
        let m = import_model(&model, &g.read(&model).unwrap()).unwrap();
        let rec = catalog.record(&model).unwrap();
        let raw = catalog.raw_model(&rec).unwrap();
        let mut n = 0;
        for p in catalog.parts(&model).iter().filter(|p| rec.part_techniques(p) == [Some(GRUNGE_PASS)]) {
            let row = &m.materials[p.material_row.unwrap()];
            let bits = row.grunge.alpha_intensity.expect("AlphaIntensity authored");
            match admit(Family::Bank, GRUNGE_PASS, &rec, p, &raw, &catalog, &mut opaque).unwrap() {
                Admit::Draw { vd, alpha_threshold, textures } => {
                    assert_eq!(vd.stride, 20, "{model} {}: raw20", p.name);
                    assert_eq!(alpha_threshold, Some(bits), "{model} {}: PS b4.x = AlphaIntensity", p.name);
                    assert_eq!(textures.iter().map(|t| t.0).collect::<Vec<_>>(), [10, 11, 12]);
                    println!("{model} {} {:?}: AlphaIntensity {} IsDoubleSided {} maps {:?}", p.name, row.material, f32::from_bits(bits), row.grunge.is_double_sided, textures.iter().map(|t| t.1.rsplit('/').next().unwrap().to_owned()).collect::<Vec<_>>());
                }
                Admit::Skip(why) => panic!("{model} {}: not admissible: {why:?}", p.name),
            }
            n += 1;
        }
        assert!(n > 0, "{model}: has grunge sections");
        total += n;
    }
    println!("grunge sections admissible: {total}");
}
