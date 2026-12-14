//! One frozen genuine Terrain40 tile; diagnostic admission is not production authority.
use crate::{Result, need};
use d2r_shader::{
    terrain::{self, OriginalTerrainStage, TerrainSources},
    terrain_compute,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};
pub const FIXTURE_SHA: &str = "6191bc979582b7797800277d6683b95bcf2b0da94713fd1d5f37abf0ae18e346";
pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub struct Fixture {
    pub ledger: serde_json::Value,
    pub files: BTreeMap<PathBuf, Arc<[u8]>>,
    pub packet: Arc<[u8]>,
    pub vertices: std::ops::Range<usize>,
    pub indices: std::ops::Range<usize>,
    pub bank: Arc<[u8]>,
    pub lights: BTreeMap<u32, Arc<[u8]>>,
    pub originals: BTreeMap<String, Vec<u8>>,
    pub output_signature: Vec<terrain::Signature>,
    pub vertex: terrain::TerrainProgram,
    pub compute: terrain_compute::Artifact,
    pub fragment: serde_json::Value,
    pub fragment_wgsl: String,
    pub cpu: serde_json::Value,
}
fn absolute(value: &serde_json::Value) -> Result<PathBuf> {
    let path = PathBuf::from(value.as_str().ok_or("Expected explicit fixture path")?);
    need(path.is_absolute(), "Fixture reference must be absolute")?;
    Ok(path)
}
fn read(path: &Path) -> Result<Vec<u8>> {
    let len = std::fs::metadata(path)?.len();
    need(
        len > 0 && len <= 512 * 1024 * 1024,
        "Terrain45 CPU input bound512MiB",
    )?;
    Ok(std::fs::read(path)?)
}
fn validate_wgsl(source: &str) -> Result<()> {
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .map_err(|e| e.to_string())?;
    Ok(())
}
impl Fixture {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = read(path)?;
        need(
            hash(&bytes) == FIXTURE_SHA,
            "Only exact independently reviewable Terrain45 fixture01 accepted",
        )?;
        let ledger: serde_json::Value = serde_json::from_slice(&bytes)?;
        need(
            ledger["schema"] == "Terrain45ExactDiagnosticFixture-v1"
                && ledger["production_capability"] == false,
            "Diagnostic fixture schema",
        )?;
        let mut files: BTreeMap<PathBuf, Arc<[u8]>> = BTreeMap::new();
        for row in ledger["references"]
            .as_array()
            .ok_or("Missing immutable references")?
        {
            let path = absolute(&row["path"])?;
            let data = read(&path)?;
            need(
                row["bytes"].as_u64() == Some(data.len() as u64) && row["sha256"] == hash(&data),
                "Terrain45 referenced source or input hash changed",
            )?;
            need(
                files.insert(path, data.into()).is_none(),
                "Repeated fixture file",
            )?;
        }
        need(files.len() == 25, "Exact25 fixture source/input references")?;
        let lookup = |suffix: &str| -> Result<Arc<[u8]>> {
            let matches: Vec<_> = files.iter().filter(|(p, _)| p.ends_with(suffix)).collect();
            need(matches.len() == 1, "Exact fixture file association")?;
            Ok(matches[0].1.clone())
        };
        let packet = lookup("artifacts/developer-update43/bank45/layout28/draw-32-16/packet.bin")?;
        need(
            packet.len() == 256467912 && &packet[..8] == b"BMMP2101",
            "Genuine layout28 packet header",
        )?;
        let word = |at: usize| u32::from_le_bytes(packet[at..at + 4].try_into().unwrap());
        need(
            [word(8), word(12), word(16), word(20), word(24)] == [1920, 1080, 5425, 5547, 242],
            "Original tile header/draw range",
        )?;
        let vertices = 43036..194936;
        let indices = 194936..217124;
        need(
            hash(&packet[vertices.clone()]) == ledger["geometry"]["vertex"]["sha256"]
                && hash(&packet[indices.clone()]) == ledger["geometry"]["index"]["sha256"],
            "Whole original-source raw28/IB hash",
        )?;
        for value in packet[indices.clone()].chunks_exact(4) {
            need(
                u32::from_le_bytes(value.try_into().unwrap()) < 5425,
                "Original tile index range",
            )?;
        }
        for value in packet[vertices.clone()].chunks_exact(4) {
            need(
                f32::from_le_bytes(value.try_into().unwrap()).is_finite(),
                "Nonfinite source vertex",
            )?;
        }
        let bank = files
            .get(&absolute(&ledger["current_bank"]["path"])?)
            .ok_or("Owned actual bank absent")?
            .clone();
        need(
            bank.len() == 43008 && hash(&bank) == ledger["current_bank"]["sha256"],
            "Actual after-setter bank",
        )?;
        need(
            u32::from_le_bytes(
                bank[(16 * 1536 + 320)..(16 * 1536 + 324)]
                    .try_into()
                    .unwrap(),
            ) == 2,
            "Terrain40 actual bit16-off branch input",
        )?;
        let mut lights = BTreeMap::new();
        for row in ledger["lights"]
            .as_array()
            .ok_or("Source light views missing")?
        {
            let slot = row["slot"].as_u64().ok_or("Light slot")? as u32;
            let bytes = files
                .get(&absolute(&row["path"])?)
                .ok_or("Light bytes missing")?
                .clone();
            need(
                bytes.len() as u64 == row["bytes"].as_u64().ok_or("Light view bytes")?
                    && hash(&bytes) == row["sha256"],
                "Finally bound real source light bytes",
            )?;
            need(
                lights.insert(slot, bytes).is_none(),
                "Duplicate source light slot",
            )?;
        }
        need(
            lights.keys().copied().collect::<Vec<_>>() == [4, 5, 8],
            "Exact source light resource slots",
        )?;
        let mut texture_bytes = 0usize;
        let mut subresources = 0usize;
        for image in ledger["images"]
            .as_array()
            .ok_or("Original image metadata missing")?
        {
            let at = image["record_offset"]
                .as_u64()
                .ok_or("Image record offset")? as usize;
            let expected = [
                "stage_mask",
                "slot",
                "kind",
                "width",
                "height",
                "layers",
                "mips",
                "DXGI_format",
            ];
            for (i, key) in expected.iter().enumerate() {
                need(
                    word(at + i * 4) as u64 == image[*key].as_u64().ok_or("Image declaration")?,
                    "Exact original texture declaration",
                )?;
            }
            for sub in image["subresources"]
                .as_array()
                .ok_or("Source mips missing")?
            {
                let offset = sub["offset"].as_u64().ok_or("Mip offset")? as usize;
                let length = sub["bytes"].as_u64().ok_or("Mip byte length")? as usize;
                let end = offset.checked_add(length).ok_or("Mip range overflow")?;
                let data = packet
                    .get(offset..end)
                    .ok_or("Mip outside immutable packet")?;
                need(hash(data) == sub["sha256"], "Original mip payload hash")?;
                need(
                    u64::from_le_bytes(packet[offset - 8..offset].try_into().unwrap())
                        == length as u64,
                    "Original mip length header",
                )?;
                texture_bytes += length;
                subresources += 1;
            }
        }
        need(
            (texture_bytes, subresources) == (212992160, 59),
            "Exact original4image mip payload extent",
        )?;
        let sources = TerrainSources::load(|uri| {
            lookup(&format!(
                "artifacts/synchronous-water/native08/source/{uri}"
            ))
            .map(|b| b.to_vec())
            .map_err(|e| d2r_shader::ShaderError::Unsupported(e.to_string()))
        })?;
        let mut originals = BTreeMap::new();
        for stage in OriginalTerrainStage::ALL {
            let p = terrain::profile(stage);
            let file = lookup(&format!(
                "artifacts/synchronous-water/native08/source/{}",
                p.path
            ))?;
            originals.insert(
                stage.name().to_string(),
                file[p.offset..p.offset + p.byte_count].to_vec(),
            );
        }
        let inspected = terrain::inspect(&sources)?;
        let output_signature = inspected.domain.output_signature.clone();
        need(
            inspected.domain.cb_vectors.is_empty(),
            "Exact original DS has no external CB declarations",
        )?;
        let (vertex, vertex_spirv) = terrain::compose(&sources)?;
        need(
            vertex_spirv.as_slice()
                == files
                    .get(&absolute(&ledger["programs"]["vertex_spirv"])?)
                    .ok_or("Vertex SPIR-V missing")?
                    .as_ref(),
            "Canonical original402 instruction projection changed",
        )?;
        let expected_vertex = std::str::from_utf8(
            files
                .get(&absolute(&ledger["programs"]["vertex_wgsl"])?)
                .ok_or("Vertex WGSL missing")?,
        )?;
        need(
            vertex.wgsl == expected_vertex,
            "Canonical composed vertex WGSL changed",
        )?;
        let (compute, _) = terrain_compute::compose(&sources)?;
        need(
            compute.delta.unchanged_source_numeric_nodes == 402
                && !compute.delta.original_math_or_control_modified,
            "Compute wrapper must preserve all original numeric nodes",
        )?;
        let fragment: serde_json::Value = serde_json::from_slice(
            files
                .get(&absolute(&ledger["programs"]["fragment"])?)
                .ok_or("Fragment program missing")?,
        )?;
        let fragment_wgsl = std::str::from_utf8(
            files
                .get(&absolute(&ledger["programs"]["fragment_wgsl"])?)
                .ok_or("Fragment WGSL missing")?,
        )?
        .to_string();
        need(
            fragment["shader"]["wgsl"] == fragment_wgsl
                && fragment["shader"]["wgsl_sha256"] == hash(fragment_wgsl.as_bytes()),
            "Frozen full Terrain40 PS text/hash",
        )?;
        let used: BTreeSet<_> = fragment["shader"]["material_entrypoint_resource_usage"]
            .as_array()
            .ok_or("Entrypoint reflection missing")?
            .iter()
            .filter(|v| v["entrypoint_used"] == true)
            .map(|v| (v["group"].as_u64().unwrap(), v["binding"].as_u64().unwrap()))
            .collect();
        let expected: BTreeSet<_> = [0, 1, 2, 3, 6, 10, 36, 37, 40, 66, 67, 68, 69, 128, 129]
            .map(|b| (1, b))
            .into_iter()
            .collect();
        need(
            used == expected,
            "Exact fullPS current source entrypoint ABI",
        )?;
        for text in [&vertex.wgsl, &compute.wgsl, &fragment_wgsl] {
            validate_wgsl(text)?;
        }
        let cpu = serde_json::json!({"GPU_used":false,"fixture_sha256":FIXTURE_SHA,"original_stages":sources.identities(),"vertices":5425,"indices":5547,"patches":1849,"vertex_stride":28,"texture_payload_bytes":texture_bytes,"texture_subresources":subresources,"same_physical_gpu_inputs_proved":false,"domain_observed":false,"native_domain_or_cycle_proved":false,"raw_original_vs_ds_projection_verified":true,"numeric_nodes":402,"compute_scope":"Canonical existing numeric body; own45 diagnostic bounds, NOT Native08 Inputs::seal production capability","PS_resource_ABI_checked":true,"not_Bevy_asset_prepare":true});
        Ok(Self {
            ledger,
            files,
            packet,
            vertices,
            indices,
            bank,
            lights,
            originals,
            output_signature,
            vertex,
            compute,
            fragment,
            fragment_wgsl,
            cpu,
        })
    }
}
/// Accept only captured metadata; preserve every domain signed-zero bit.
pub fn observed_domains(bytes: &[u8], patches: u32) -> Result<Vec<u8>> {
    need(
        patches > 0 && bytes.len() == patches as usize * 3 * 16,
        "Observed domain SO extent",
    )?;
    let mut result = Vec::with_capacity(patches as usize * 3 * 12);
    for (patch, group) in bytes.chunks_exact(48).enumerate() {
        let mut corners = BTreeSet::new();
        for record in group.chunks_exact(16) {
            let words: Vec<_> = record
                .chunks_exact(4)
                .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
                .collect();
            need(
                words[3] == patch as u32,
                "Native patchID sequence/correlation",
            )?;
            let mut one = None;
            for (lane, word) in words[..3].iter().enumerate() {
                if *word == 0x3f800000 {
                    need(
                        one.replace(lane).is_none(),
                        "More than one unit domain lane",
                    )?;
                } else {
                    need(*word & 0x7fffffff == 0, "Factor1 observed noncorner domain")?;
                }
            }
            need(
                corners.insert(one.ok_or("No unit domain lane")?),
                "Repeated observed domain corner",
            )?;
            result.extend_from_slice(&record[..12]);
        }
        need(corners.len() == 3, "Incomplete native factor1 patch")?;
    }
    Ok(result)
}
pub fn command(args: &[String]) -> Result<()> {
    let mut fixture = None;
    let mut output = None;
    let mut cpu = false;
    let mut prefix = false;
    let mut full = false;
    let mut seen = BTreeSet::new();
    let mut n = 0;
    while n < args.len() {
        let key = &args[n];
        need(seen.insert(key.clone()), "Repeated Terrain45 option")?;
        if key == "--full-execute" {
            full = true;
            n += 1;
            continue;
        }
        if key == "--prefix-execute" {
            prefix = true;
            n += 1;
            continue;
        }
        if key == "--cpu-check" {
            cpu = true;
            n += 1;
            continue;
        }
        need(n + 1 < args.len(), "Missing Terrain45 argument")?;
        match key.as_str() {
            "--fixture" => fixture = Some(PathBuf::from(&args[n + 1])),
            "--output" => output = Some(PathBuf::from(&args[n + 1])),
            _ => return Err("Unknown Terrain45 option".into()),
        }
        n += 2;
    }
    let fixture = Fixture::load(&fixture.ok_or("Missing Terrain45 --fixture")?)?;
    let output = output.ok_or("Missing Terrain45 --output")?;
    need(
        cpu as u8 + prefix as u8 + full as u8 == 1,
        "Select exactly --cpu-check, --prefix-execute or --full-execute",
    )?;
    #[cfg(not(windows))]
    need(
        !prefix && !full,
        "Terrain45 native prefix requires Windows, no fallback",
    )?;
    crate::new_output(&output)?;
    #[cfg(windows)]
    {
        crate::write_receipt(
            &output.join("full-cpu-contract.json"),
            &crate::terrain_full::cpu_validate(&fixture)?,
        )?;
        let (bytecode, compile) = crate::terrain_probe::compile()?;
        let inputs = compile["reflection"]["input_signature"]
            .as_array()
            .ok_or("Authored observational CP interface absent")?;
        need(
            inputs.len() == fixture.output_signature.len()
                && compile["reflection"]["control_points"] == 3
                && compile["reflection"]["patch_constant_parameters"] == 4,
            "Observed probe originalHS3 boundary",
        )?;
        for (actual, expected) in inputs.iter().zip(&fixture.output_signature) {
            need(
                actual["semantic"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&expected.semantic))
                    && actual["semantic_index"] == expected.semantic_index
                    && actual["register"] == expected.register
                    && actual["mask"] == expected.mask
                    && actual["component_type"] == expected.component_type,
                "Authored probe interface differs from original HS/DS signatures",
            )?;
        }

        std::fs::write(output.join("authored-domain-probe.dxbc"), &bytecode)?;
        crate::write_receipt(&output.join("domain-probe-compile.json"), &compile)?;
        if prefix {
            return crate::terrain_prefix::execute(&fixture, &bytecode, &output);
        }
        if full {
            return crate::terrain_prefix::execute_full(&fixture, &bytecode, &output);
        }
    }
    crate::write_receipt(&output.join("cpu-inputs.json"), &fixture.cpu)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observed_sign_bits_and_order_are_preserved_not_inferred() {
        let source = [
            [0, 0x80000000, 0x3f800000, 0],
            [0x3f800000, 0, 0x80000000, 0],
            [0x80000000, 0x3f800000, 0, 0],
        ];
        let bytes: Vec<_> = source
            .into_iter()
            .flatten()
            .flat_map(u32::to_le_bytes)
            .collect();
        let result = observed_domains(&bytes, 1).unwrap();
        assert_eq!(&result[..12], &bytes[..12]);
        assert_eq!(result.len(), 36);
        let mut wrong = bytes.clone();
        wrong[12] = 1;
        assert!(observed_domains(&wrong, 1).is_err());
    }
    #[test]
    fn missing_repeated_or_interior_capture_is_rejected() {
        assert!(observed_domains(&[0; 47], 1).is_err());
        let repeated = [0x3f800000u32, 0, 0, 0];
        let bytes: Vec<_> = (0..3)
            .flat_map(|_| repeated)
            .flat_map(u32::to_le_bytes)
            .collect();
        assert!(observed_domains(&bytes, 1).is_err());
        let mut interior = bytes.clone();
        interior[..4].copy_from_slice(&0x3f000000u32.to_le_bytes());
        interior[4..8].copy_from_slice(&0x3f000000u32.to_le_bytes());
        assert!(observed_domains(&interior, 1).is_err());
        assert!(observed_domains(&[], 0).is_err());
    }
}
