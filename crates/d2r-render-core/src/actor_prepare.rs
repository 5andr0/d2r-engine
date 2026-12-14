//! Authenticated original preparation transferred from reviewed130. No World/device authority.
use d2r_shader::{
    actor::{self, ActorShader as A},
    compiler::{OriginalProfile, Stage as S},
    resolve,
};
use d2r_shader_iridia::{
    caller_projection::*,
    resource_contract::*,
    stage_link::{DRAW_REVISION, DrawContract},
    *,
};
use serde_json::{Value, json};
use std::path::Path;
use crate::actor_program_inputs::{ProgramInput, DiagnosticRepo};
pub const PAIRS: [(&str, Option<(A, A)>); 4] = [
    ("depth", Some((A::ActorDepthVertex4, A::HairDepthVelocity0))),
    ("opaque", Some((A::ActorVertex4, A::HairOpaque6))),
    ("weighted", Some((A::ActorVertex4, A::HairWeighted7))),
    ("resolve", None),
];
pub fn source(root: &Path, p: &OriginalProfile) -> Result<SourceShader> {
    source_from(&DiagnosticRepo(root), p)
}
pub fn source_from(root: &dyn ProgramInput, p: &OriginalProfile) -> Result<SourceShader> {
    let base = if resolve::is_resolve(p) {
        "artifacts/blizzard-worker/weighted-mrt01/shaders/source"
    } else if matches!(p.identity.as_str(), "actor177-ActorBody104-v1" | "actor177-ActorSkin152-v1") {
        "artifacts/rust-migration192/shader/corpus42/source"
    } else {
        "artifacts/sorc-face-quality177/hair177/source"
    };
    let id = SourceIdentity {
        path: p.path.clone(),
        resource_sha256: p.resource_sha256.clone(),
        resource_bytes: p.resource_bytes as u64,
        offset: p.offset as u64,
        byte_count: p.byte_count as u64,
        dxbc_sha256: p.dxbc_sha256.clone(),
        stage: match p.stage {
            S::Vertex => Stage::Vertex,
            S::Fragment => Stage::Fragment,
        },
    };
    id.validate()?;
    let resource = root.read(&format!("{base}/{}", id.path))?;
    d2r_shader_iridia::shader_payload::source_cache::extract_original_shared(&id, &resource)
}
fn actor_contract(p: &OriginalProfile, s: &SourceShader, inputs: &Value) -> Result<CallerContract> {
    let name = p
        .identity
        .strip_prefix("actor177-")
        .unwrap()
        .strip_suffix("-v1")
        .unwrap();
    let row = &inputs["actor"][name];
    let original = &row["original"];
    if original["original_dxbc_sha256"] != p.dxbc_sha256
        || original["original_resource_sha256"] != p.resource_sha256
    {
        return Err(Error::Identity("historical caller source mismatch".into()));
    }
    let c: CallerContract = serde_json::from_value(row["caller"].clone())?;
    let inv = inspect_source(s)?;
    let declared = &inv.interface["resources"];
    let expected = Value::Array(
        row["evidence"]["original_declarations"]
            .as_array()
            .ok_or_else(|| Error::Identity("declaration evidence absent".into()))?
            .iter()
            .map(|d| d["resource"].clone())
            .collect(),
    );
    if declared != &expected {
        return Err(Error::Identity(
            "original declaration inventory differs".into(),
        ));
    }
    for r in &c.resources {
        if let ResourceContractKind::ConstantBuffer { bound_bytes } = &r.resource {
            let rows = row["evidence"]["actual_constant_buffers"]["constant_buffers"]
                .as_array()
                .ok_or_else(|| Error::Identity("CB evidence missing".into()))?;
            if !rows.iter().any(|x| {
                x["register"] == r.register && x["actual_host_bound_bytes"] == *bound_bytes
            }) {
                return Err(Error::Identity("CB extent differs".into()));
            }
        }
    }
    Ok(c)
}
fn resolve_contract(stage: Stage, inputs: &Value) -> Result<CallerContract> {
    let c = &inputs["resolve"];
    let mut resources = vec![];
    if stage == Stage::Vertex {
        resources.push(ResourceContract {
            class: RegisterClass::ConstantBuffer,
            register: 3,
            space: 0,
            count: 1,
            group: 0,
            binding: 3,
            resource: ResourceContractKind::ConstantBuffer {
                bound_bytes: c["vertex_uniform"]["accepted_host_view_bytes"]
                    .as_u64()
                    .ok_or_else(|| Error::Identity("resolve CB extent missing".into()))?
                    as u32,
            },
        });
    } else {
        for x in c["fragment_resources"]
            .as_array()
            .ok_or_else(|| Error::Identity("resolve resources missing".into()))?
        {
            let source = x["source"].as_str().unwrap();
            let reg = source[1..]
                .parse::<u32>()
                .map_err(|e| Error::Invalid(e.to_string()))?;
            let (class, resource) = if source.starts_with('s') {
                (
                    RegisterClass::Sampler,
                    ResourceContractKind::Sampler { comparison: false },
                )
            } else {
                (
                    RegisterClass::ShaderResource,
                    ResourceContractKind::Texture {
                        dimension: "d2".into(),
                        arrayed: false,
                        multisampled: false,
                        sample: "float".into(),
                    },
                )
            };
            resources.push(ResourceContract {
                class,
                register: reg,
                space: 0,
                count: 1,
                group: 1,
                binding: x["binding"].as_u64().unwrap() as u32,
                resource,
            });
        }
    }
    Ok(CallerContract {
        revision: RESOURCE_REVISION.into(),
        resources,
    })
}
pub fn prepare(
    root: &Path,
    inputs: &Value,
    target: &TargetContract,
    pair: Option<(A, A)>,
) -> Result<PreparedGraphics> {
    prepare_from(&DiagnosticRepo(root), inputs, target, pair)
}
pub(crate) fn prepare_from(
    root: &dyn ProgramInput, inputs: &Value, target: &TargetContract, pair: Option<(A,A)>,
) -> Result<PreparedGraphics> {
    let (vp, fp) = pair
        .map(|(v, f)| (actor::profile(v), actor::profile(f)))
        .unwrap_or_else(|| (resolve::profile(S::Vertex), resolve::profile(S::Fragment)));
    let v = source_from(root, &vp)?;
    let f = source_from(root, &fp)?;
    let (vc, fc) = if pair.is_some() {
        (
            actor_contract(&vp, &v, inputs)?,
            actor_contract(&fp, &f, inputs)?,
        )
    } else {
        (
            resolve_contract(Stage::Vertex, inputs)?,
            resolve_contract(Stage::Fragment, inputs)?,
        )
    };
    let cap = if matches!(pair, Some((_, A::HairOpaque6 | A::HairWeighted7))) {
        let name = fp
            .identity
            .strip_prefix("actor177-")
            .unwrap()
            .strip_suffix("-v1")
            .unwrap();
        let id = &inputs["actor"][name]["original"];
        let mut fixtures = vec![serde_json::from_value::<NullImageFixture>(
            id["null_srv_fixture"].clone(),
        )?];
        for v in id["additional_null_srv_fixtures"].as_array().unwrap() {
            fixtures.push(serde_json::from_value(v.clone())?)
        }
        Some(CallerCapability::seal(&fp.identity, fixtures, None).map_err(Error::Unsupported)?)
    } else {
        None
    };
    let fc = if let Some(cap) = &cap {
        projected_caller_contract(&f, &fc, cap)?
    } else {
        fc
    };
    let draw = DrawContract {
        revision: DRAW_REVISION.into(),
        topology: "triangle-list".into(),
        base_group: 0,
        base_binding: 127,
    };
    let out = prepare_controlled_graphics(
        &fp.identity,
        &v,
        &f,
        &vc,
        &fc,
        &draw,
        target,
        cap.as_ref(),
    )?;
    out.validate_for_profile(&fp.identity, v.identity(), f.identity())?;
    Ok(out)
}
pub fn controls(p: &PreparedGraphics) -> Result<Value> {
    let mut rows = vec![];
    for name in [
        "payload-byte",
        "target",
        "source",
        "current-host-authority",
        "link",
    ] {
        let mut v = serde_json::to_value(p)?;
        match name {
            "payload-byte" => {
                if let Some(w) = v["vertex"]["payload"]
                    .get_mut("words")
                    .and_then(Value::as_array_mut)
                {
                    w[0] = json!(0);
                } else {
                    v["vertex"]["payload"]["text"] = json!("corrupted");
                }
            }
            "target" => v["vertex"]["target_capabilities"]["max_bind_groups"] = json!(0),
            "source" => v["vertex"]["identity"]["source"]["dxbc_sha256"] = json!("0".repeat(64)),
            "current-host-authority" => v["requires_host_profile_admission"] = json!(false),
            "link" => v["linkage"]["padding_allowed"] = json!(true),
            _ => unreachable!(),
        }
        let bad: PreparedGraphics = serde_json::from_value(v)?;
        let refused = bad
            .validate_for_profile(
                &p.profile,
                &p.vertex.identity().source,
                &p.fragment.identity().source,
            )
            .is_err();
        if !refused {
            return Err(Error::Validation(format!("mutation accepted: {name}")));
        }
        rows.push(json!({"mutation":name,"rejected":refused}));
    }

    for name in [
        "rehashed-precision-evidence",
        "rehashed-cb-extent",
        "rehashed-projection-authority",
        "rehashed-resolve-real-image-as-null",
    ] {
        if name == "rehashed-projection-authority"
            && p.fragment.manifest()["caller_projection"].is_null()
        {
            continue;
        }
        if name == "rehashed-resolve-real-image-as-null" && p.profile != resolve::PROFILE_ID {
            continue;
        }
        let mut v = serde_json::to_value(p)?;
        let sh = if name.contains("projection") || name.contains("resolve") {
            &mut v["fragment"]
        } else {
            &mut v["vertex"]
        };
        match name {
            "rehashed-precision-evidence" => {
                sh["payload"]["evidence"]["qualification"] = json!("FTZ policy removed");
                sh["identity"]["payload_sha256"] =
                    json!(canonical_metadata_sha256(&sh["payload"])?);
            }
            "rehashed-cb-extent" => {
                sh["caller_contract"]["resources"]["resources"][0]["resource"]["bound_bytes"] =
                    json!(16);
                sh["manifest"]["bindings"]["resources"][0]["resource"]["bound_bytes"] = json!(16);
            }
            "rehashed-projection-authority" => {
                sh["manifest"]["caller_projection"]["grants_current_host_authority"] = json!(true)
            }
            "rehashed-resolve-real-image-as-null" => {
                let i = sh["caller_contract"]["resources"]["resources"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .position(|r| r["class"] == "shader_resource" && r["register"] == 13)
                    .unwrap();
                let null = json!({"kind":"unread_declaration","original_resource_sha256":"0".repeat(64),"reason":"matched_null"});
                sh["caller_contract"]["resources"]["resources"][i]["resource"] = null.clone();
                sh["manifest"]["bindings"]["resources"][i]["resource"] = null;
            }
            _ => unreachable!(),
        }
        for (field, key) in [
            ("manifest", "manifest_sha256"),
            ("caller_contract", "caller_contract_sha256"),
        ] {
            sh["identity"][key] = json!(canonical_metadata_sha256(&sh[field])?);
        }
        let bad: PreparedGraphics = serde_json::from_value(v)?;
        let error = bad
            .validate_artifact()
            .err()
            .ok_or_else(|| Error::Validation(format!("rehashed mutation accepted: {name}")))?;
        rows.push(json!({"mutation":name,"rejected":true,"error":error.to_string(),"dependent_hashes_recomputed":true}));
    }
    Ok(json!(rows))
}

fn read_pinned_bytes(root: &dyn ProgramInput, path: &str) -> Result<std::sync::Arc<[u8]>> {
    let expected = CALLER_FILES.iter().find(|(name,_)| *name == path)
        .ok_or_else(|| Error::Identity("unregistered original caller evidence".into()))?.1;
    let bytes = root.read(path)?;
    if sha256(&bytes) != expected {
        return Err(Error::Identity(format!(
            "original caller/evidence source changed: {path}"
        )));
    }
    Ok(bytes)
}
fn read_pinned_json(root: &dyn ProgramInput, path: &str) -> Result<Value> {
    let b = read_pinned_bytes(root, path)?;
    Ok(serde_json::from_slice(
        b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&b),
    )?)
}
pub(crate) fn pinned_inputs(root: &Path) -> Result<Value> {
    pinned_inputs_from(&DiagnosticRepo(root))
}
pub(crate) fn pinned_inputs_from(root: &dyn ProgramInput) -> Result<Value> {
    let base = "artifacts/rust-migration192/iridia50";
    let meta = read_pinned_json(root, &format!("{base}/baseline54/CALLER_CONTRACTS01.json"))?;
    let mut actor = serde_json::Map::new();
    for (name, stage) in [
        ("ActorVertex4", "vs"),
        ("ActorDepthVertex4", "vs"),
        ("HairDepthVelocity0", "ps"),
        ("HairOpaque6", "ps"),
        ("HairWeighted7", "ps"),
    ] {
        let profile = format!("actor177-{name}-v1");
        let path = format!("{base}/resources52/exports18/graphics/{profile}.{stage}");
        let c = read_pinned_json(root, &format!("{path}.caller.json"))?;
        let e = read_pinned_json(root, &format!("{path}.evidence.json"))?;
        let identity = meta["identities"]
            .as_array()
            .ok_or_else(|| Error::Identity("source caller identities absent".into()))?
            .iter()
            .find(|x| x["profile"] == profile && x["stage"] == stage)
            .ok_or_else(|| Error::Identity("original caller missing".into()))?["identity"]
            .clone();
        actor.insert(
            name.into(),
            json!({"caller":c,"evidence":e,"original":identity}),
        );
    }
    let resolve = read_pinned_json(
        root,
        "artifacts/rust-migration192/shader/resolve09/CONSUMER_CONTRACT09.json",
    )?;
    read_pinned_bytes(
        root,
        "artifacts/rust-migration192/shader/resolve09/FROZEN-RESOLVE09.json",
    )?;
    read_pinned_bytes(
        root,
        resolve["original_host_source"]["path"]
            .as_str()
            .ok_or_else(|| Error::Identity("original resolve host path missing".into()))?,
    )?;
    Ok(json!({"actor":actor,"resolve":resolve}))
}

pub(crate) const CALLER_FILES: &[(&str, &str)] = &[
    ("artifacts/rust-migration192/iridia50/baseline54/CALLER_CONTRACTS01.json", "e6453735597846caded355461310360edd020b6152e63291d1d82c04457a3687"),
    ("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-ActorVertex4-v1.vs.caller.json", "abd2823c8968e57365d3ff343ae7433b0a79e6a79de18d9e45434d92ca1c5cf7"),
    ("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-ActorVertex4-v1.vs.evidence.json", "3d9341fceda0436ef321fa84d2ba51066c02eadede037182109368da33d691f6"),
    ("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-ActorDepthVertex4-v1.vs.caller.json", "0746206b82d717faaed45992c6dca8b7a50a99551e6f1fe70e5b5e87ce665200"),
    ("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-ActorDepthVertex4-v1.vs.evidence.json", "6a24e4feedcf7bc32e200a646bc5619d21230aad90303168848d649019c508c3"),
    ("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-HairDepthVelocity0-v1.ps.caller.json", "2cdaf41875f4f8b3b1d5d13d5123e36d3cf0607109492b7897681597c3139afd"),
    ("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-HairDepthVelocity0-v1.ps.evidence.json", "5cb138d3b6bfb407a90fcf0e17f038f65f41f3783c9fd7d9216f3e155d27a1fc"),
    ("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-HairOpaque6-v1.ps.caller.json", "cb6e80bf90d57734945c6a83057d8fd84954b546bb59a5af822b1a9fbe47ad54"),
    ("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-HairOpaque6-v1.ps.evidence.json", "bec4e9e40c702672a46eddbf8d987708811e700acaf9707ac344f0da2f7ae417"),
    ("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-HairWeighted7-v1.ps.caller.json", "42e9d1997b98d94c4b55babcfbb499a162256826dae0c8393bc8a324d99acca6"),
    ("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-HairWeighted7-v1.ps.evidence.json", "a21b79091dfba1c4d2810ac982716f1469af624b89ce91ca0b6235bcbb346d0b"),
    ("artifacts/rust-migration192/shader/resolve09/CONSUMER_CONTRACT09.json", "1e766bd50606a648cece65371a5701d2d59e979981bcdf84e1e5f2a956717d06"),
    ("artifacts/rust-migration192/shader/resolve09/FROZEN-RESOLVE09.json", "41150872d88c1d5f47800756ac6ef61d81a07a9d14360169dbbe2f5428c800f9"),
    ("artifacts/sorc-face-quality177/hair-camera177/native/src/source_foliage_resolve23.h", "6970624b89a28fc9a9c232190a7f0a21412f52e0bf3f74f101df80a673781385"),
];

pub(crate) fn prepare_body(repo: &dyn ProgramInput, target: &TargetContract)
 -> Result<Vec<(A, std::sync::Arc<PreparedGraphics>)>> {
 use d2r_shader::actor::ActorShader;
  let root=repo;
  let metadata:Value=serde_json::from_slice(&read_pinned_body(root,"baseline54/CALLER_CONTRACTS01.json")?)?;
  let source=|selected:ActorShader| source_from(root, &actor::profile(selected));
  let vs=source(ActorShader::ActorVertex4)?;
  let contract=|name:&str,stage:&str|->Result<CallerContract>{Ok(serde_json::from_slice(&read_pinned_body(root,&format!("resources52/exports18/graphics/{name}.{stage}.caller.json"))?)?)};
  let vc=contract("actor177-ActorVertex4-v1","vs")?;
  let draw=DrawContract{revision:DRAW_REVISION.into(),topology:"triangle-list".into(),base_group:0,base_binding:127};
  let mut rows=vec![];
  for selected in [ActorShader::ActorBody104,ActorShader::ActorSkin152]{
   let selected_profile=d2r_shader::actor::profile(selected);let profile=selected_profile.identity;
   let ps=source(selected)?;let initial=contract(&profile,"ps")?;
   let identity=&metadata["identities"].as_array().ok_or_else(||Error::Identity("caller identities".into()))?.iter().find(|r|r["profile"]==profile&&r["stage"]=="ps").ok_or_else(||Error::Identity("caller identity absent".into()))?["identity"];
   let mut fixtures=vec![serde_json::from_value::<NullImageFixture>(identity["null_srv_fixture"].clone())?];
   for f in identity["additional_null_srv_fixtures"].as_array().ok_or_else(||Error::Identity("caller fixtures".into()))?{fixtures.push(serde_json::from_value(f.clone())?);}
   let cap=CallerCapability::seal(&profile,fixtures,None).map_err(Error::Unsupported)?;
   let pc=projected_caller_contract(&ps,&initial,&cap)?;
   let pair=std::sync::Arc::new(prepare_controlled_graphics(&profile,&vs,&ps,&vc,&pc,&draw,&target,Some(&cap))?);
   pair.validate_for_profile(&profile,vs.identity(),ps.identity())?;
   if pair.vertex.target_capabilities()!=&serde_json::to_value(target)? { return Err(Error::Identity("actual device target mismatch".into())); }
   rows.push((selected,pair));
  }
  Ok(rows)
}

pub(crate) const BODY_FILES: &[(&str,&str)] = &[
("artifacts/rust-migration192/iridia50/baseline54/CALLER_CONTRACTS01.json","e6453735597846caded355461310360edd020b6152e63291d1d82c04457a3687"),
("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-ActorVertex4-v1.vs.caller.json","abd2823c8968e57365d3ff343ae7433b0a79e6a79de18d9e45434d92ca1c5cf7"),
("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-ActorBody104-v1.ps.caller.json","27a42f573adf458c2fc6a807632229dbeda62b860cb3b3232077658206991266"),
("artifacts/rust-migration192/iridia50/resources52/exports18/graphics/actor177-ActorSkin152-v1.ps.caller.json","78dd4ddccd733a2f71357d56e07eb85227f1a6d9214e3d9ed558016c126b271b"),
];
fn read_pinned_body(root: &dyn ProgramInput, name: &str) -> Result<std::sync::Arc<[u8]>> {
 let path=format!("artifacts/rust-migration192/iridia50/{name}");
 let expected=BODY_FILES.iter().find(|(n,_)|*n==path).ok_or_else(||Error::Identity("unregistered qualification caller file".into()))?.1;
 let bytes=root.read(&path)?;
 if sha256(&bytes)!=expected {return Err(Error::Identity("retained caller input hash changed".into()));}
 Ok(bytes)
}

#[cfg(test)]
mod source_from_tests {
    use super::*;
    use d2r_shader_iridia::shader_payload::source_cache::remembered_sha256;
    use std::sync::{Arc, Mutex};

    const OFFSET: usize = 4100;
    const LEN: usize = 70_000;
    /// The container stays alive in the input, as the shared installed containers do.
    struct Held(Arc<[u8]>, Mutex<Vec<String>>);
    impl ProgramInput for Held {
        fn read(&self, logical: &str) -> Result<Arc<[u8]>> {
            self.1.lock().unwrap().push(logical.to_owned());
            Ok(Arc::clone(&self.0))
        }
    }
    fn container(seed: u8) -> Vec<u8> {
        let mut c: Vec<u8> = (0..1usize << 18).map(|i| (i as u8).wrapping_mul(13).wrapping_add(seed)).collect();
        c[OFFSET..OFFSET + 4].copy_from_slice(b"DXBC");
        c
    }
    fn profile(c: &[u8], stage: S) -> OriginalProfile {
        OriginalProfile {
            identity: "fixture-hair-v1".into(),
            stage,
            path: "data/hd/shaders/fixture_source_from.bin".into(),
            resource_sha256: sha256(c),
            resource_bytes: c.len(),
            offset: OFFSET,
            byte_count: LEN,
            dxbc_sha256: sha256(&c[OFFSET..OFFSET + LEN]),
            descriptor_count: 0,
        }
    }
    fn identity(p: &OriginalProfile) -> SourceIdentity {
        SourceIdentity {
            path: p.path.clone(),
            resource_sha256: p.resource_sha256.clone(),
            resource_bytes: p.resource_bytes as u64,
            offset: p.offset as u64,
            byte_count: p.byte_count as u64,
            dxbc_sha256: p.dxbc_sha256.clone(),
            stage: match p.stage {
                S::Vertex => Stage::Vertex,
                S::Fragment => Stage::Fragment,
            },
        }
    }
    fn tolerant() -> bool {
        std::env::var_os("D2R_VERSION_TOLERANT").is_some_and(|v| !v.is_empty() && v != "0")
    }

    #[test]
    fn source_from_reads_the_shared_container_once() {
        let c = container(5);
        for stage in [S::Vertex, S::Fragment] {
            let held = Held(Arc::from(c.clone()), Mutex::default());
            let p = profile(&c, stage);
            assert_eq!(remembered_sha256(&held.0), None);
            let got = source_from(&held, &p).unwrap();
            let old = extract_original(&identity(&p), |_| Ok(c.clone())).unwrap();
            assert_eq!(got.identity(), old.identity());
            assert_eq!(got.bytes(), old.bytes());
            let reads = held.1.lock().unwrap().clone();
            assert_eq!(reads.len(), 1);
            assert!(reads[0].ends_with(&format!("/{}", p.path)), "{}", reads[0]);
            // The digest of the live container is kept, so a later extract over it does not hash it again.
            assert_eq!(remembered_sha256(&held.0).as_deref(), Some(sha256(&c).as_str()));
            let again = source_from(&held, &p).unwrap();
            assert_eq!(again.identity(), old.identity());
        }
    }

    #[test]
    fn source_from_refuses_like_extract_original() {
        let c = container(6);
        let good = profile(&c, S::Vertex);
        // An invalid identity is refused before any read.
        let held = Held(Arc::from(c.clone()), Mutex::default());
        let invalid = OriginalProfile { dxbc_sha256: "x".into(), ..profile(&c, S::Vertex) };
        let old = extract_original(&identity(&invalid), |_| Ok(c.clone())).unwrap_err();
        assert_eq!(source_from(&held, &invalid).unwrap_err(), old);
        assert!(held.1.lock().unwrap().is_empty());
        if tolerant() {
            eprintln!("D2R_VERSION_TOLERANT set: refusal comparison skipped");
            return;
        }
        let wrong_slice = OriginalProfile { dxbc_sha256: "a".repeat(64), ..profile(&c, S::Vertex) };
        let wrong_resource = OriginalProfile { resource_sha256: "b".repeat(64), ..profile(&c, S::Vertex) };
        let wrong_extent = OriginalProfile { resource_bytes: good.resource_bytes + 1, ..profile(&c, S::Vertex) };
        for p in [&wrong_slice, &wrong_resource, &wrong_extent] {
            let old = extract_original(&identity(p), |_| Ok(c.clone())).unwrap_err();
            assert_eq!(source_from(&held, p).unwrap_err(), old);
        }
    }
}
