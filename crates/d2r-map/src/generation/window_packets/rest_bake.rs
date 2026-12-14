//! CPU bake of skinned (28-byte) environment meshes into static raw20 rows.
//!
//! The original renders skinned env meshes (tent and wagon canvases, hanging gourds, street
//! lanterns) with the skinned vertex program (vs_models_v key 4) and a bone palette driven by
//! the cloth / ragdoll simulation. The map renderer has neither, so these meshes were skipped
//! (stride 28 is not a bank or foliage stride). They are now re-encoded once on the CPU to the
//! static raw20 rows and drawn with vs_models_v key 0. The pose is chosen per placement by the
//! owning entity's components, never by name:
//!
//! * entity with a `PhysicsClothDefinitionComponent` (the camp tent and wagon canvases):
//!   **bind pose (authored rows)**, the identity palette. Host policy;
//!   human visual approval: none yet. SOURCE + CPU evidence (cloth_probe): each
//!   canvas entity's authored collision box equals the bind-pose bounds to 0.01, and the rest
//!   pose moves the canvas 0.7-0.9 units off its box and off its driver section.
//!   Label [`BIND_LABEL`].
//! * every other skinned mesh (the partial-ragdoll props: hanging gourds, street lantern):
//!   **rest pose** (each bone's own `Transform`, composed up the hierarchy; skin = inverse bind
//!   x rest world, the original linear blend of up to 4 weights). HYPOTHESIS: a
//!   `PhysicsPartialRagdollDefinitionComponent` prop (anchor (0,0,0)) hangs from its anchor at
//!   rest; at rest the lantern hangs centred under its anchor. Label [`LABEL`]. The CPU check
//!   (example rest_palette) shows the rest palette is NOT the identity for these models.
//!
//! `*_driverShape` meshes (cloth driver sections; their AT sections bind placeholder textures)
//! are not drawn (kept as 28-byte rows, which no packet stride admits). HYPOTHESIS "simulation
//! proxy": their bind bounds coincide with the canvases they drive.
//!
//! `D2R_REST_BAKE`: default = the rule above; `rest` = every skinned mesh at the rest pose (the
//! first bake, bin-22; diagnostic); `0` = no bake (skinned meshes stay skipped, drivers included).
use crate::generation::model_import::{ImportedModel, RawBlock};
use d2r_assets::{
    gr2::Reader,
    model::read_model,
    skeleton::{Bone, Skeleton, read_transform},
};

pub const LABEL: &str = "rest pose baked on CPU; VS key 0 instead of skinned key 4; cloth simulation / wind WITHHELD (UNRESOLVED)";
pub const BIND_LABEL: &str = "bind pose (authored rows); cloth simulation / wind WITHHELD (UNRESOLVED)";
pub const RAGDOLL_HYPOTHESIS: &str = "HYPOTHESIS: a partial-ragdoll prop hangs from its anchor at rest";
pub const DRIVER_LABEL: &str = "cloth driver section not drawn (HYPOTHESIS: simulation proxy)";

/// Model key suffix of a placement whose entity has a `PhysicsClothDefinitionComponent`: the
/// catalogue imports such a placement's model separately, at the bind pose.
pub const CLOTH_KEY: &str = "#cloth";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// No bake: skinned meshes stay skipped.
    Off,
    /// Every skinned mesh at the rest pose (first bake, diagnostic).
    Rest,
    /// Cloth entities at the bind pose, every other skinned mesh at the rest pose (default).
    ClothBind,
}

pub fn mode_of(v: Option<&str>) -> Mode {
    match v {
        Some("0") => Mode::Off,
        Some("rest") => Mode::Rest,
        _ => Mode::ClothBind,
    }
}

pub fn mode() -> Mode {
    static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let m = mode_of(std::env::var("D2R_REST_BAKE").ok().as_deref());
        let what = match m {
            Mode::Off => "off: skinned meshes stay skipped".to_string(),
            Mode::Rest => format!("rest: every skinned mesh: {LABEL}"),
            Mode::ClothBind => format!(
                "cloth-bind: skinned meshes of entities with a PhysicsClothDefinitionComponent: {BIND_LABEL}; other skinned meshes (partial-ragdoll props): {LABEL} ({RAGDOLL_HYPOTHESIS})"
            ),
        };
        eprintln!("REST_BAKE {what} (parts; default cloth-bind, D2R_REST_BAKE=rest bakes every skinned mesh at the rest pose, =0 turns the bake off; {DRIVER_LABEL})");
        m
    })
}

pub fn enabled() -> bool {
    mode() != Mode::Off
}

/// Catalogue key of a placement of `model` owned by an entity with `components`: the model path,
/// plus [`CLOTH_KEY`] when the entity has a `PhysicsClothDefinitionComponent`.
pub fn place_key(model: &str, components: &[serde_json::Value]) -> String {
    if components.iter().any(|c| c["type"] == "PhysicsClothDefinitionComponent") {
        format!("{model}{CLOTH_KEY}")
    } else {
        model.to_owned()
    }
}

/// loadperf Report 84: zero-alloc `Arc<str>` variant of [`place_key`]: reuses `model`
/// directly unless the entity carries `PhysicsClothDefinitionComponent`.
pub fn place_key_arc(model: &std::sync::Arc<str>, components: &[serde_json::Value]) -> std::sync::Arc<str> {
    if components.iter().any(|c| c["type"] == "PhysicsClothDefinitionComponent") {
        std::sync::Arc::from(format!("{model}{CLOTH_KEY}"))
    } else {
        std::sync::Arc::clone(model)
    }
}

/// The installed model path of a catalogue key.
pub fn source_path(key: &str) -> &str {
    key.strip_suffix(CLOTH_KEY).unwrap_or(key)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pose {
    Rest,
    Bind,
}

/// Pose of a catalogue key under `mode`.
pub fn pose_of(key: &str, mode: Mode) -> Pose {
    if mode == Mode::ClothBind && key.ends_with(CLOTH_KEY) { Pose::Bind } else { Pose::Rest }
}

/// Facts of one model's bake (one log line).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BakeFacts {
    pub pose: Option<Pose>,
    pub baked: Vec<(String, u32)>,
    pub drivers: Vec<String>,
    /// Largest |skin - I| element over the baked meshes' palettes (0 = rest equals bind).
    pub max_skin_deviation: f32,
}

fn has(b: &RawBlock, name: &str) -> bool {
    b.fields.iter().any(|f| f.name == name)
}

/// Bakes every skinned mesh of `m` (read from the original `bytes`; `key` = catalogue key, see
/// [`place_key`]) in place at the pose of [`pose_of`]; withholds the cloth drivers. Never fails
/// the import: on an error the skinned meshes stay as they were (skipped by the packet stride
/// rule) and the error is logged.
pub fn apply(key: &str, bytes: &[u8], m: &mut ImportedModel) -> Option<BakeFacts> {
    apply_mode(key, bytes, m, mode())
}

pub fn apply_mode(key: &str, bytes: &[u8], m: &mut ImportedModel, mode: Mode) -> Option<BakeFacts> {
    if mode == Mode::Off {
        return None;
    }
    let pose = pose_of(key, mode);
    let model = source_path(key);
    let skinned: Vec<usize> = (0..m.raw.len())
        .filter(|&i| m.raw[i].vertices.as_ref().is_some_and(|b| has(b, "BoneWeights") && has(b, "BoneIndices")))
        .collect();
    if skinned.is_empty() {
        return None;
    }
    let mut facts = BakeFacts { pose: Some(pose), ..Default::default() };
    let mut targets = vec![];
    for &i in &skinned {
        if m.raw[i].name.ends_with("_driverShape") {
            // Withheld by leaving the 28-byte rows in place: no bank / foliage stride admits them
            // (clearing the rows would fail the window's packet build).
            facts.drivers.push(m.raw[i].name.clone());
        } else {
            targets.push(i);
        }
    }
    match bake(bytes, m, &targets, pose) {
        Ok((baked, dev)) => {
            facts.baked = baked;
            facts.max_skin_deviation = dev;
            let verts: u32 = facts.baked.iter().map(|(_, n)| n).sum();
            let label = match pose {
                Pose::Bind => format!("cloth entity: {BIND_LABEL}"),
                Pose::Rest => format!("{LABEL} (max |skin-I| {dev:.3e})"),
            };
            eprintln!("REST_BAKE {model}: {} skinned meshes re-encoded to raw20 ({verts} vertices); {label}", facts.baked.len());
        }
        Err(e) => eprintln!("REST_BAKE {model}: not baked, skinned meshes stay skipped (UNRESOLVED: {e})"),
    }
    if !facts.drivers.is_empty() {
        eprintln!("REST_BAKE {model}: {} {DRIVER_LABEL}", facts.drivers.len());
    }
    Some(facts)
}

fn bake(bytes: &[u8], m: &mut ImportedModel, targets: &[usize], pose: Pose) -> Result<(Vec<(String, u32)>, f32), String> {
    if targets.is_empty() {
        return Ok((vec![], 0.));
    }
    let e = |x: d2r_assets::Error| x.to_string();
    let model = read_model(&mut Reader::new(bytes).map_err(e)?).map_err(e)?;
    let skeletons = if pose == Pose::Rest { skeletons(bytes).map_err(e)? } else { vec![] };
    let mut poses = vec![];
    for sk in &skeletons {
        let parents: Vec<i32> = sk.bones.iter().map(|b| b.parent).collect();
        let inverse: Vec<[f32; 16]> = sk.bones.iter().map(|b| b.inverse).collect();
        let local = sk.bones.iter().map(|b| d2r_animation::compose(&b.local)).collect::<Result<Vec<_>, _>>().map_err(|x| x.to_string())?;
        poses.push(d2r_animation::build_pose(&parents, &inverse, &local).map_err(|x| x.to_string())?);
    }
    let mut baked = vec![];
    let mut dev = 0f32;
    for &i in targets {
        let name = m.raw[i].name.clone();
        // The k-th raw mesh of a name is the k-th source mesh of that name (own vertex block).
        let nth = m.raw[..i].iter().filter(|r| r.name == name).count();
        let src = model.meshes.iter().filter(|x| x.name == name).nth(nth).ok_or_else(|| format!("{name}: no source mesh"))?;
        let raw = m.raw[i].vertices.as_ref().unwrap();
        if !src.skinned || src.vertices.len() != raw.count as usize {
            return Err(format!("{name}: source mesh is not the skinned raw block"));
        }
        let skins: Vec<[f32; 16]> = match pose {
            // Bind pose: the authored rows (identity palette, one entry per bone the mesh binds).
            Pose::Bind => vec![d2r_animation::identity(); src.bone_names.len().max(1)],
            Pose::Rest => {
                // A model may carry several skeletons (wagon02: "Wagon02_payload" and "root"): the
                // mesh's skeleton is the one holding every bone it binds. SOURCE: the entity's
                // SkeletonDefinitionComponent names the skeleton file, and for every camp skinned
                // model that file equals the embedded "root" skeleton (bones, parents, local
                // transforms, inverse binds; cloth_probe), the skeleton this rule selects.
                let fit: Vec<usize> = (0..skeletons.len())
                    .filter(|&k| src.bone_names.iter().all(|n| skeletons[k].bones.iter().any(|b| b.name == *n)))
                    .collect();
                let [k] = fit[..] else { return Err(format!("{name}: {} skeletons hold its bones", fit.len())) };
                let (sk, rest) = (&skeletons[k], &poses[k]);
                let palette = d2r_assets::actor::bone_palette(src, sk).map_err(e)?;
                let skins: Vec<[f32; 16]> = palette.iter().map(|&j| rest.skin[j as usize]).collect();
                for s in &skins {
                    let id = d2r_animation::identity();
                    dev = s.iter().zip(&id).fold(dev, |a, (x, y)| a.max((x - y).abs()));
                }
                skins
            }
        };
        let weights: Vec<([u32; 4], [f32; 4])> = src.vertices.iter().map(|v| (v.joints, v.weights)).collect();
        let scale = crate::generation::object_pose::gr2_skin_scale(src.vertex_scale);
        let block = skin_rows(raw, &weights, &skins, scale).map_err(|x| format!("{name}: {x}"))?;
        baked.push((name, block.count));
        m.raw[i].vertices = Some(block);
    }
    Ok((baked, dev))
}

/// Every source skeleton of the model, read as `d2r_assets::skeleton::read_skeleton` reads its
/// single one (names unique per skeleton, parent-first, local Transform, InverseWorldTransform).
fn skeletons(bytes: &[u8]) -> d2r_assets::Result<Vec<Skeleton>> {
    let bad = |m: &str| d2r_assets::Error(m.into());
    let mut r = Reader::new(bytes)?;
    let field = r.find(r.root(), "Skeletons")?;
    let all = r.array(field)?;
    let mut out = vec![];
    for node in all {
        let f = r.find(node, "Name")?;
        let name = r.string(f)?;
        let f = r.find(node, "Bones")?;
        let nodes = r.array(f)?;
        let mut sk = Skeleton { name, bones: vec![] };
        for b in nodes {
            let f = r.find(b, "Name")?;
            let name = r.string(f)?;
            if name.is_empty() || sk.bones.iter().any(|x: &Bone| x.name == name) {
                return Err(bad("Duplicate/empty bone name"));
            }
            let f = r.find(b, "ParentIndex")?;
            let parent = r.number(f, 0)?;
            if !(parent >= -1. && parent < sk.bones.len() as f32 && parent == parent.floor()) {
                return Err(bad("Skeleton is not parent-first"));
            }
            let f = r.find(b, "Transform")?;
            let local = read_transform(&mut r, f)?;
            let f = r.find(b, "InverseWorldTransform")?;
            if f.member.array != 16 {
                return Err(bad("Invalid inverse bind matrix"));
            }
            let mut inverse = [0.; 16];
            for (i, v) in inverse.iter_mut().enumerate() {
                *v = r.number(f.clone(), i as u32)?;
            }
            sk.bones.push(Bone { name, parent: parent as i32, local, inverse });
        }
        if sk.bones.is_empty() {
            return Err(bad("Empty source skeleton"));
        }
        out.push(sk);
    }
    Ok(out)
}

// The skin / raw20 encoder moved to `object_pose` (public: the object model
// loader also poses skinned meshes with it).
use crate::generation::object_pose::skin_rows;
#[cfg(test)]
use crate::{
    generation::model_import::RawField,
    generation::object_pose::{exponent_scale, raw20_fields, snorm16},
};

#[cfg(test)]
mod tests {
    use super::*;

    fn raw28(rows: &[([i16; 4], [u8; 4], [u8; 4], [u8; 4])]) -> RawBlock {
        let mut fields = raw20_fields();
        for f in &mut fields {
            if f.offset >= 8 {
                f.offset += 8;
            }
        }
        fields.push(RawField { name: "BoneWeights".into(), kind: 14, array: 4, offset: 8, size: 4 });
        fields.push(RawField { name: "BoneIndices".into(), kind: 12, array: 4, offset: 12, size: 4 });
        let mut bytes = vec![];
        for (p, nrm, tan, uv) in rows {
            for c in p {
                bytes.extend_from_slice(&c.to_le_bytes());
            }
            bytes.extend_from_slice(&[255, 0, 0, 0, 0, 0, 0, 0]);
            bytes.extend_from_slice(nrm);
            bytes.extend_from_slice(tan);
            bytes.extend_from_slice(uv);
        }
        RawBlock { count: rows.len() as u32, stride: 28, fields, bytes }
    }
    /// Decoded raw-row position bounds (min xyz, max xyz) of a block (Position @0).
    fn bounds(b: &RawBlock) -> [f32; 6] {
        let mut o = [f32::MAX, f32::MAX, f32::MAX, f32::MIN, f32::MIN, f32::MIN];
        for i in 0..b.count as usize {
            let r = &b.bytes[i * b.stride as usize..i * b.stride as usize + 8];
            let k = (13. * snorm16(r, 3)).exp2();
            for c in 0..3 {
                let x = snorm16(r, c) * k;
                o[c] = o[c].min(x);
                o[c + 3] = o[c + 3].max(x);
            }
        }
        o
    }
    fn decode(b: &RawBlock, i: usize) -> [f32; 3] {
        let r = &b.bytes[i * 20..i * 20 + 8];
        let k = (13. * snorm16(r, 3)).exp2();
        [snorm16(r, 0) * k, snorm16(r, 1) * k, snorm16(r, 2) * k]
    }

    /// Identity palette: the baked raw20 rows decode to the source positions within one
    /// quantisation step and keep normal / tangent / UV bytes; a translation palette moves them.
    #[test]
    fn identity_palette_keeps_rows_translation_moves_them() {
        let rows = [([12000i16, -3000, 500, 9000], [127u8, 0, 0, 127], [0u8, 127, 0, 129], [1u8, 2, 3, 4]), ([-32000, 100, 31000, 9000], [0, 0, 127, 1], [127, 0, 0, 255], [5, 6, 7, 8])];
        let raw = raw28(&rows);
        let wts = vec![([0u32, 0, 0, 0], [1f32, 0., 0., 0.]); 2];
        let id = d2r_animation::identity();
        let out = skin_rows(&raw, &wts, &[id], 1.0).unwrap();
        assert_eq!((out.stride, out.count, out.bytes.len()), (20, 2, 40));
        for (i, (p, n, t, uv)) in rows.iter().enumerate() {
            let k = (13. * (p[3] as f32 / 32767.)).exp2();
            let want = [p[0] as f32 / 32767. * k, p[1] as f32 / 32767. * k, p[2] as f32 / 32767. * k];
            let got = decode(&out, i);
            let step = exponent_scale(i16::from_le_bytes([out.bytes[i * 20 + 6], out.bytes[i * 20 + 7]])) / 32767.;
            for c in 0..3 {
                assert!((got[c] - want[c]).abs() <= step, "row {i} c {c}: {got:?} vs {want:?}");
            }
            assert_eq!(&out.bytes[i * 20 + 8..i * 20 + 12], n);
            assert_eq!(&out.bytes[i * 20 + 12..i * 20 + 16], t);
            assert_eq!(&out.bytes[i * 20 + 16..i * 20 + 20], uv);
        }
        let mut moved = id;
        moved[12] = 10.;
        let out = skin_rows(&raw, &wts, &[moved], 2.0).unwrap();
        let k = (13. * (9000. / 32767f32)).exp2();
        let want = 12000. / 32767. * k + 10. / 2.;
        assert!((decode(&out, 0)[0] - want).abs() < 0.01 * want.abs(), "translation in model units / vertex scale");
    }

    /// The pose follows the entity's components (not the name) and the mode.
    #[test]
    fn cloth_entities_key_the_bind_pose() {
        assert_eq!((mode_of(None), mode_of(Some("1")), mode_of(Some("rest")), mode_of(Some("0"))), (Mode::ClothBind, Mode::ClothBind, Mode::Rest, Mode::Off));
        let m = "data/hd/env/model/act1/town/act1_town_tents/act1_town_tent01_canvas_a/tent01_canvas_a_lod0.model";
        let cloth = [serde_json::json!({"type": "TransformDefinitionComponent"}), serde_json::json!({"type": "PhysicsClothDefinitionComponent", "isStatic": true})];
        let ragdoll = [serde_json::json!({"type": "PhysicsPartialRagdollDefinitionComponent"})];
        let k = place_key(m, &cloth);
        assert_eq!(k, format!("{m}{CLOTH_KEY}"));
        assert_eq!(place_key(m, &ragdoll), m, "named like a canvas, but no cloth component: model path only");
        assert_eq!((source_path(&k), source_path(m)), (m, m));
        assert_eq!((pose_of(&k, Mode::ClothBind), pose_of(m, Mode::ClothBind), pose_of(&k, Mode::Rest)), (Pose::Bind, Pose::Rest, Pose::Rest));
    }

    /// Installed data: a cloth-keyed canvas keeps its authored (bind) rows within one quantisation
    /// step; a rest-pose bake of the same model moves it.
    #[test]
    #[ignore = "needs the installed game files (D2R_GAME_FILES)"]
    fn cloth_canvas_bind_pose_keeps_authored_bounds() {
        d2r_assets::gamefiles::init_from_env().unwrap();
        let roots = crate::generation::model_import::ModelRoots::endless(std::path::Path::new("."));
        let path = "data/hd/env/model/act1/town/act1_town_tents/act1_town_wagon02_canvas_a/wagon02_canvas_a_lod0.model";
        let bytes = roots.read(path).unwrap();
        let src = crate::generation::model_import::import_model(path, &bytes).unwrap();
        let mut bind = crate::generation::model_import::import_model(path, &bytes).unwrap();
        let mut rest = crate::generation::model_import::import_model(path, &bytes).unwrap();
        let f = apply_mode(&format!("{path}{CLOTH_KEY}"), &bytes, &mut bind, Mode::ClothBind).unwrap();
        assert_eq!((f.pose, f.max_skin_deviation), (Some(Pose::Bind), 0.));
        apply_mode(&format!("{path}{CLOTH_KEY}"), &bytes, &mut rest, Mode::Rest).unwrap();
        let mut moved = 0f32;
        for ((m, b), r) in src.raw.iter().zip(&bind.raw).zip(&rest.raw) {
            let (Some(s), Some(b), Some(r)) = (&m.vertices, &b.vertices, &r.vertices) else { continue };
            if s.stride != 28 || b.stride != 20 {
                continue;
            }
            let (sb, bb, rb) = (bounds(s), bounds(b), bounds(r));
            println!("BIND {}: authored {sb:.2?} bind {bb:.2?} rest {rb:.2?}", m.name);
            for c in 0..6 {
                assert!((sb[c] - bb[c]).abs() < 0.01, "{}: bind bounds {bb:?} vs authored {sb:?}", m.name);
                moved = moved.max((sb[c] - rb[c]).abs());
            }
        }
        assert!(moved > 0.5, "rest pose moves the canvas ({moved})");
    }

    /// Installed data (gamefiles mirror, D2R_GAME_FILES): the camp canvases bake to raw20, the
    /// cloth drivers are withheld, and the rest palette is not the identity.
    #[test]
    #[ignore = "needs the installed game files (D2R_GAME_FILES)"]
    fn camp_canvases_bake_and_drivers_are_withheld() {
        d2r_assets::gamefiles::init_from_env().unwrap();
        let roots = crate::generation::model_import::ModelRoots::endless(std::path::Path::new("."));
        for (path, drivers) in [
            ("data/hd/env/model/act1/town/act1_town_tents/act1_town_tent02_canvas_b/tent02_canvas_b_lod0.model", 1),
            ("data/hd/env/model/act1/town/act1_town_tents/act1_town_wagon02_canvas_a/wagon02_canvas_a_lod0.model", 1),
            ("data/hd/env/model/global/prop/act2/town/act2_town_lights/street_lantern01_lod0.model", 0),
            ("data/hd/env/model/global/prop/act2/town/act2_town_hanging_props/hanging_gourds01/hanging_gourds01_lod0.model", 0),
            ("data/hd/env/model/act1/town/act1_town_tents/act1_town_wagon03_canvas_a/wagon03_canvas_a_lod0.model", 1),
            ("data/hd/env/model/act1/town/act1_town_tents/act1_town_wagon04_canvas_b/wagon04_canvas_b_lod0.model", 1),
        ] {
            let bytes = roots.read(path).unwrap();
            let mut m = crate::generation::model_import::import_model(path, &bytes).unwrap();
            let before: Vec<Option<[f32; 6]>> = m.raw.iter().map(|r| r.vertices.as_ref().map(bounds)).collect();
            let f = apply(path, &bytes, &mut m).expect("skinned model");
            for (r, b) in m.raw.iter().zip(&before) {
                if let (Some(v), Some(b)) = (&r.vertices, b) {
                    println!("BOUNDS {path} {} raw rows {b:.1?} -> baked {:.1?}", r.name, bounds(v));
                }
            }
            println!("{path}: {f:?}");
            assert!(!f.baked.is_empty(), "{path}: nothing baked");
            assert_eq!(f.drivers.len(), drivers, "{path}: drivers");
            for r in &m.raw {
                if let Some(v) = &r.vertices {
                    // Drivers keep their 28-byte rows (withheld by the stride rule); the rest is baked.
                    assert_eq!(v.stride == 28, r.name.ends_with("_driverShape"), "{path}: {} stride {}", r.name, v.stride);
                }
            }
        }
    }

    /// Probe (installed data): skeletons of a model and each skinned mesh's bone bindings.
    /// `D2R_SKELETON_PROBE` = comma-separated model paths.
    #[test]
    #[ignore = "needs D2R_GAME_FILES and D2R_SKELETON_PROBE"]
    fn skeleton_probe() {
        let Ok(list) = std::env::var("D2R_SKELETON_PROBE") else { return };
        d2r_assets::gamefiles::init_from_env().unwrap();
        let roots = crate::generation::model_import::ModelRoots::endless(std::path::Path::new("."));
        for path in list.split(',') {
            let bytes = roots.read(path).unwrap();
            let mut r = Reader::new(&bytes).unwrap();
            let root = r.root();
            let f = r.find(root, "Skeletons").unwrap();
            let all = r.array(f).unwrap();
            for node in &all {
                let nf = r.find(*node, "Name").unwrap();
                let name = r.string(nf).unwrap();
                let bf = r.find(*node, "Bones").unwrap();
                let bones = r.array(bf).unwrap();
                println!("PROBE {path}: skeleton {name:?} bones {}", bones.len());
            }
            println!("PROBE {path}: skeletons {}", all.len());
            let model = read_model(&mut Reader::new(&bytes).unwrap()).unwrap();
            for m in &model.meshes {
                println!("PROBE {path}: mesh {} skinned {} bones {} first {:?}", m.name, m.skinned, m.bone_names.len(), m.bone_names.first());
            }
        }
    }
}
