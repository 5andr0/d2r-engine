//! Opt-in CPU-only check of the exact source09 pair from the pinned offline pool.
//! Receipts contain identities/hashes only; no original/derived shader payloads.
use d2r_assets::{pool::Pool, source::AssetSource};
use d2r_shader::{
    BufferBinding, ConversionOptions,
    compiler::{
        CompilerModule, DescriptorBinding, OriginalProfile, Stage, extract_original,
        selected_ice_profile,
    },
    draw::DrawBaseInstanceBinding,
};
use std::{collections::BTreeSet, fs, path::PathBuf};

const BUILD: &str = "623f7a1f73eabb08ccb2b2046e3f9164";
const CDN: &str = "a10f39cd385730caa4ab1909c888a845";
const EXPECTED_SPIRV: [&str; 2] = [
    "995eb81fd725c7da405e73af0bc716e14b9bf71567b39f289438600a712849a3",
    "d8763b80a8450da0f003f03620380acac6c21a21fed202e57d76423842f83796",
];
// Metadata provenance only: original-pipeline03/receipt.json, not a payload input.
const ORACLE_RECEIPT: &str = "43f6cd65e76d6c96b1c6c656d5313099ee310da87db8ce129c814aba16bab6e0";

// Exact ordered source03 metadata, not a shader payload. Fields are
// class/register/resource_type/data_type/flags/group/binding. No normalization:
// sampler data_type=4 is the pinned source compiler's exact default-API result.
type ScanRow = (i32, u32, i32, i32, u32, u32, u32);
const EXPECTED_SCAN_VS: [ScanRow; 4] = [
    (2, 10, 1, 4, 0, 0, 10),
    (2, 3, 1, 4, 0, 0, 3),
    (2, 4, 1, 4, 0, 0, 4),
    (0, 4, 1, 4, 16, 0, 36),
];
const EXPECTED_SCAN_PS: [ScanRow; 12] = [
    (2, 10, 1, 4, 0, 1, 10),
    (2, 4, 1, 4, 0, 1, 4),
    (3, 5, 0, 4, 0, 1, 69),
    (3, 6, 0, 4, 0, 1, 70),
    (3, 7, 0, 4, 0, 1, 71),
    (3, 8, 0, 4, 0, 1, 72),
    (3, 10, 0, 4, 0, 1, 74),
    (0, 10, 3, 5, 0, 1, 42),
    (0, 11, 3, 5, 0, 1, 43),
    (0, 12, 3, 5, 0, 1, 44),
    (0, 13, 3, 5, 0, 1, 45),
    (0, 17, 3, 5, 0, 1, 49),
];
fn validate_pinned_declaration_scan(
    profile: &OriginalProfile,
    actual: &[DescriptorBinding],
) -> Result<(), Box<dyn std::error::Error>> {
    let selected = selected_ice_profile(profile.stage);
    if serde_json::to_value(profile)? != serde_json::to_value(&selected)? {
        return Err(
            "source09 declaration gate requires the complete exact selected profile".into(),
        );
    }
    let expected: &[ScanRow] = match profile.stage {
        Stage::Vertex => &EXPECTED_SCAN_VS,
        Stage::Fragment => &EXPECTED_SCAN_PS,
    };
    let actual: Vec<ScanRow> = actual
        .iter()
        .map(|d| {
            (
                d.class,
                d.register,
                d.resource_type,
                d.data_type,
                d.flags,
                d.group,
                d.binding,
            )
        })
        .collect();
    if actual.as_slice() != expected {
        return Err(
            "source09 ordered declaration scan/remap differs from the pinned source03 receipt"
                .into(),
        );
    }
    Ok(())
}

fn selected_path_absent(message: &str, path: &str) -> bool {
    // Assets currently exposes string errors. Accept only its exact diagnostic
    // for a missing selected name AFTER verified root/encoding metadata loaded.
    // Missing EKeys/manifests, permissions, decode and corruption all stay FAIL.
    message == format!("Path not in pinned root: {path}")
}

fn read_originals(
    source: &mut dyn AssetSource,
    profiles: &[d2r_shader::compiler::OriginalProfile],
) -> Result<(Vec<Vec<u8>>, Vec<String>), Box<dyn std::error::Error>> {
    let mut originals = Vec::new();
    let mut missing = Vec::new();
    // Do not stop at the first absent path: corrupt metadata/bytes reported by
    // the other selected read must still fail the complete bounded check.
    for p in profiles {
        match source.read(&p.path) {
            Ok(bytes) => originals.push(extract_original(p, |_| Ok(bytes.bytes().to_vec()))?),
            Err(error) if selected_path_absent(&error.0, &p.path) => missing.push(p.path.clone()),
            Err(error) => return Err(format!("{}: {error}", p.path).into()),
        }
    }
    Ok((originals, missing))
}

fn run() -> Result<i32, Box<dyn std::error::Error>> {
    let mut data = None;
    let mut output = None;
    let mut module = None;
    let mut mode = None;
    let mut seen = BTreeSet::new();
    let mut args = std::env::args().skip(1);
    while let Some(key) = args.next() {
        if key == "--help" {
            println!(
                "shader_pool_probe --data-dir ABSOLUTE_POOL --out NEW_ABSOLUTE_RESULTS --check-inputs\nshader_pool_probe --data-dir ABSOLUTE_POOL --out NEW_ABSOLUTE_RESULTS --compile --compiler-module ABSOLUTE_LOCAL_LIBRARY\nExact source09 pair only; CPU, no GPU/audio, no shader payload export. Exit77 means a selected path is absent from verified pinned metadata."
            );
            return Ok(0);
        }
        if !seen.insert(key.clone()) {
            return Err(format!("Repeated option {key}").into());
        }
        match key.as_str() {
            "--check-inputs" | "--compile" => {
                if mode.replace(key).is_some() {
                    return Err("Choose exactly one CPU mode".into());
                }
            }
            "--data-dir" | "--out" | "--compiler-module" => {
                let value = PathBuf::from(args.next().ok_or("Missing option value")?);
                if !value.is_absolute() {
                    return Err("Paths must be explicit and absolute".into());
                }
                match key.as_str() {
                    "--data-dir" => data = Some(value),
                    "--out" => output = Some(value),
                    _ => module = Some(value),
                }
            }
            _ => return Err(format!("Unknown option {key}").into()),
        }
    }
    let compile = match mode.as_deref() {
        Some("--compile") if module.is_some() => true,
        Some("--check-inputs") if module.is_none() => false,
        _ => return Err("Select --check-inputs or --compile with --compiler-module".into()),
    };
    let data = data.ok_or("Missing --data-dir")?.canonicalize()?;
    let requested_output = output.ok_or("Missing --out")?;
    let output = requested_output
        .parent()
        .ok_or("Output parent missing")?
        .canonicalize()?
        .join(requested_output.file_name().ok_or("Output name missing")?);
    let package = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .ok_or("Source package location missing")?
        .canonicalize()?;
    if output.starts_with(&data) || output.starts_with(&package) || package.starts_with(&data) {
        return Err("Source package and results must remain outside the original pool; results must be outside the package".into());
    }
    if output.symlink_metadata().is_ok() {
        return Err("Output exists; preserve it and select a fresh directory".into());
    }
    let mut pool = Pool::new(&data, BUILD, CDN)?;
    let profiles = [
        selected_ice_profile(Stage::Vertex),
        selected_ice_profile(Stage::Fragment),
    ];
    let (originals, missing) = read_originals(&mut pool, &profiles)?;
    fs::create_dir(&output)?;
    let mut receipt = serde_json::json!({
        "scope":"exact-source09-pair-cpu-diagnostic", "build_config":BUILD,
        "cdn_config":CDN,"profiles":profiles,"cpu_only":true,"GPU":false,
        "audio_device":false,"platform":std::env::consts::OS,
        "arch":std::env::consts::ARCH,"shader_payloads_written":false,
        "Metal_acceptance":false,"full_skill_or_VM":false,
        "oracle_receipt_sha256":ORACLE_RECEIPT,
        "strict_expected_translated_sha256":EXPECTED_SPIRV,
    });
    if !missing.is_empty() {
        receipt["status"] = "SKIP".into();
        receipt["reason"] = "selected shader path absent from verified pinned root".into();
        receipt["missing_paths"] = serde_json::json!(missing);
        fs::write(
            output.join("receipt.json"),
            serde_json::to_vec_pretty(&receipt)?,
        )?;
        println!(
            "SKIP: selected shader paths absent from verified pinned metadata; no compiler loaded"
        );
        return Ok(77);
    }
    if !compile {
        receipt["status"] = "PASS".into();
        receipt["mode"] = "check-inputs-no-compiler-load".into();
        fs::write(
            output.join("receipt.json"),
            serde_json::to_vec_pretty(&receipt)?,
        )?;
        println!("PASS: both exact original source09 inputs available; no compiler loaded");
        return Ok(0);
    }
    // SAFETY: this explicit optional command approves only the absolute local
    // source-built module supplied by the caller; version/hash is not trust.
    let compiler = unsafe { CompilerModule::open(&module.unwrap()) }?;
    let mut stages = Vec::new();
    let mut converted = Vec::new();
    for (index, (profile, dxbc)) in profiles.iter().zip(originals).enumerate() {
        let (spirv, declarations, messages) = compiler.translate(profile, &dxbc)?;
        validate_pinned_declaration_scan(profile, &declarations)?;
        if d2r_shader::sha256(&spirv) != EXPECTED_SPIRV[index] {
            return Err(format!(
                "{} strict translated SPIR-V hash mismatch; stop for source review",
                profile.stage.name()
            )
            .into());
        }
        let vertex = profile.stage == Stage::Vertex;
        let options = ConversionOptions {
            r32_uint_bindings: if vertex {
                vec![BufferBinding {
                    group: 0,
                    binding: 36,
                    original_register: "vs:t4".into(),
                    format: "R32_UINT".into(),
                }]
            } else {
                vec![]
            },
            draw_base_instance: if vertex {
                Some(DrawBaseInstanceBinding {
                    group: 0,
                    binding: 127,
                })
            } else {
                None
            },
            triangle_list_only: true,
        };
        let identity = d2r_shader::cache::CacheIdentity::original_wgsl(
            profile,
            &compiler.identity,
            &spirv,
            &options,
        );
        let (artifact, lowered) = d2r_shader::convert_spirv(&spirv, &options)?;
        stages.push(serde_json::json!({"stage":profile.stage,"translated_sha256":d2r_shader::sha256(&spirv),"declarations":declarations,"descriptor_scan_exact":true,"descriptor_scan_rule":"source03-ordered-all-seven-fields-v1","messages":messages,"wgsl_sha256":d2r_shader::sha256(artifact.wgsl.as_bytes()),"cache_key":identity.key()?}));
        converted.push((artifact, lowered, identity));
    }
    let (pair, _linked) = d2r_shader::link::link_original_pair(
        &converted[0].0,
        &converted[1].0,
        &converted[0].1,
        &converted[1].1,
        &converted[0].2,
        &converted[1].2,
        "triangle-list",
    )?;
    receipt["status"] = "PASS".into();
    receipt["mode"] = "compile-strict-hashes-scan-WGSL-and-link-validation".into();
    receipt["compiler"] = serde_json::to_value(&compiler.identity)?;
    receipt["stages"] = serde_json::json!(stages);
    receipt["linked_vertex_wgsl_sha256"] = d2r_shader::sha256(pair.vertex_wgsl.as_bytes()).into();
    receipt["linked_fragment_wgsl_sha256"] =
        d2r_shader::sha256(pair.fragment_wgsl.as_bytes()).into();
    fs::write(
        output.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    println!(
        "PASS: exact source09 pair translated, strict hashes/scans matched, WGSL/link validated; no Metal/GPU/full-skill claim"
    );
    Ok(0)
}
fn main() {
    let code = match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("FAIL: {error}");
            1
        }
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn expected_descriptors(stage: Stage) -> Vec<DescriptorBinding> {
        let rows: &[ScanRow] = match stage {
            Stage::Vertex => &EXPECTED_SCAN_VS,
            Stage::Fragment => &EXPECTED_SCAN_PS,
        };
        rows.iter()
            .map(
                |&(class, register, resource_type, data_type, flags, group, binding)| {
                    DescriptorBinding {
                        class,
                        register,
                        resource_type,
                        data_type,
                        flags,
                        group,
                        binding,
                    }
                },
            )
            .collect()
    }
    #[test]
    fn exact_scan_rows_match_independently_pinned_metadata_hashes() {
        for (stage, expected_hash) in [
            (
                Stage::Vertex,
                "03b5d50e52b9da7ce010ce1684fb10c008e54e9380401c0c535706472bea49ef",
            ),
            (
                Stage::Fragment,
                "97ac3f01a30d4ce6344dc42f89c5ccfe665f03e53d0efe680d7ceca92150c7dc",
            ),
        ] {
            let rows: &[ScanRow] = match stage {
                Stage::Vertex => &EXPECTED_SCAN_VS,
                Stage::Fragment => &EXPECTED_SCAN_PS,
            };
            assert_eq!(
                d2r_shader::sha256(&serde_json::to_vec(rows).unwrap()),
                expected_hash
            );
            validate_pinned_declaration_scan(&selected_ice_profile(stage), &expected_descriptors(stage))
                .unwrap();
        }
    }
    #[test]
    fn every_field_of_every_scan_descriptor_is_required() {
        let mut mutations = 0;
        for stage in [Stage::Vertex, Stage::Fragment] {
            let profile = selected_ice_profile(stage);
            for index in 0..profile.descriptor_count as usize {
                for field in 0..7 {
                    let mut rows = expected_descriptors(stage);
                    let d = &mut rows[index];
                    match field {
                        0 => d.class += 1,
                        1 => d.register += 1,
                        2 => d.resource_type += 1,
                        3 => d.data_type += 1,
                        4 => d.flags ^= 1,
                        5 => d.group += 1,
                        _ => d.binding += 1,
                    }
                    assert!(validate_pinned_declaration_scan(&profile, &rows).is_err());
                    mutations += 1;
                }
            }
        }
        assert_eq!(mutations, 112);
    }
    #[test]
    fn scan_length_and_each_adjacent_order_are_exact() {
        for stage in [Stage::Vertex, Stage::Fragment] {
            let profile = selected_ice_profile(stage);
            let mut missing = expected_descriptors(stage);
            missing.pop();
            assert!(validate_pinned_declaration_scan(&profile, &missing).is_err());
            let mut extra = expected_descriptors(stage);
            extra.push(expected_descriptors(stage).remove(0));
            assert!(validate_pinned_declaration_scan(&profile, &extra).is_err());
            for index in 0..profile.descriptor_count as usize - 1 {
                let mut reordered = expected_descriptors(stage);
                reordered.swap(index, index + 1);
                assert!(validate_pinned_declaration_scan(&profile, &reordered).is_err());
            }
        }
    }
    #[test]
    fn scan_admission_requires_every_exact_source_profile_field() {
        for stage in [Stage::Vertex, Stage::Fragment] {
            let profile = selected_ice_profile(stage);
            let rows = expected_descriptors(stage);
            let fields = serde_json::to_value(&profile)
                .unwrap()
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>();
            for field in fields {
                let mut changed = serde_json::to_value(&profile).unwrap();
                changed[&field] = match field.as_str() {
                    "stage" => serde_json::json!(if stage == Stage::Vertex {
                        Stage::Fragment
                    } else {
                        Stage::Vertex
                    }),
                    "resource_sha256" | "dxbc_sha256" => serde_json::json!("0".repeat(64)),
                    "identity" | "path" => {
                        serde_json::json!(format!("{}-changed", changed[&field].as_str().unwrap()))
                    }
                    _ => serde_json::json!(changed[&field].as_u64().unwrap() + 1),
                };
                let changed: OriginalProfile = serde_json::from_value(changed).unwrap();
                assert!(validate_pinned_declaration_scan(&changed, &rows).is_err(), "{field}");
            }
        }
    }
    #[test]
    fn only_exact_selected_path_absence_can_skip() {
        let path = selected_ice_profile(Stage::Vertex).path;
        assert!(selected_path_absent(
            &format!("Path not in pinned root: {path}"),
            &path
        ));
        for message in [
            "Decoded file CKey mismatch",
            "Encoding manifest CKey mismatch",
            "EKey 00000000000000000000000000000000 missing from offline pool; no network fallback",
            "Non-UTF8 root manifest",
            "Path not in pinned root: another/path",
        ] {
            assert!(!selected_path_absent(message, &path));
        }
    }
    struct FixtureSource {
        reads: usize,
        second_error: Option<&'static str>,
        corrupt_second_bytes: bool,
    }
    impl AssetSource for FixtureSource {
        fn read(&mut self, path: &str) -> d2r_assets::Result<d2r_assets::source::AssetBytes> {
            self.reads += 1;
            if self.reads == 2 {
                if let Some(error) = self.second_error {
                    return Err(d2r_assets::Error(error.into()));
                }
                if self.corrupt_second_bytes {
                    return Ok(d2r_assets::source::AssetBytes::new(
                        path.to_owned(),
                        vec![0u8; 32],
                    ));
                }
            }
            Err(d2r_assets::Error(format!(
                "Path not in pinned root: {path}"
            )))
        }
    }
    #[test]
    fn both_absent_paths_are_checked_and_reported() {
        let mut source = FixtureSource {
            reads: 0,
            second_error: None,
            corrupt_second_bytes: false,
        };
        let profiles = [
            selected_ice_profile(Stage::Vertex),
            selected_ice_profile(Stage::Fragment),
        ];
        let (originals, missing) = read_originals(&mut source, &profiles).unwrap();
        assert_eq!(source.reads, 2);
        assert!(originals.is_empty());
        assert_eq!(
            missing,
            profiles.iter().map(|p| p.path.clone()).collect::<Vec<_>>()
        );
    }
    #[test]
    fn another_absent_path_cannot_hide_metadata_payload_or_decode_failure() {
        let profiles = [
            selected_ice_profile(Stage::Vertex),
            selected_ice_profile(Stage::Fragment),
        ];
        for error in [
            "Encoding manifest CKey mismatch",
            "Non-UTF8 root manifest",
            "EKey 00000000000000000000000000000000 missing from offline pool; no network fallback",
            "Decoded file CKey mismatch",
            "BLTE zlib: corrupt stream",
            "Permission denied",
        ] {
            let mut source = FixtureSource {
                reads: 0,
                second_error: Some(error),
                corrupt_second_bytes: false,
            };
            assert!(read_originals(&mut source, &profiles).is_err());
            assert_eq!(source.reads, 2);
        }
    }
    #[test]
    fn another_absent_path_cannot_hide_wrong_original_shader_bytes() {
        let profiles = [
            selected_ice_profile(Stage::Vertex),
            selected_ice_profile(Stage::Fragment),
        ];
        let mut source = FixtureSource {
            reads: 0,
            second_error: None,
            corrupt_second_bytes: true,
        };
        assert!(
            read_originals(&mut source, &profiles)
                .unwrap_err()
                .to_string()
                .contains("original shader resource version/hash")
        );
        assert_eq!(source.reads, 2);
    }
}
