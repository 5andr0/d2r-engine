//! CPU metadata constructors only. No compiler module, original extraction or GPU.
use d2r_shader::{
    self as s,
    compiler::{OriginalProfile, Stage},
};
use serde_json::{Value, json};

fn graphics(
    rows: &mut Vec<Value>,
    family: &str,
    source: &str,
    p: OriginalProfile,
    contract: Value,
) {
    rows.push(json!({"family":family,"constructor":source,"source":p,
        "descriptor_remap_revision":s::compiler::descriptor_remap_revision(&p),
        "caller_contract":contract,"readiness":"NOT_EVALUATED_METADATA_ONLY"}));
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("Usage: iridia-corpus54 FRESH_OUTPUT_JSON")?;
    let mut rows = vec![];
    for stage in [Stage::Vertex, Stage::Fragment] {
        graphics(
            &mut rows,
            "ice",
            "compiler::selected_ice_profile",
            s::compiler::selected_ice_profile(stage),
            json!({"kind":"selected_ice","draw_base":"actual first_instance via16B uniform","topology":"triangle-list","source_vs_t4":"DXBC raw buffer, exact512B retained fixture view; legacy SPIRV R32_UINT x-only intermediate is distinct","raw_vertex_stride":76}),
        );
        graphics(
            &mut rows,
            "resolve",
            "resolve::profile",
            s::resolve::profile(stage),
            json!({"kind":"accepted177","zero_texture":"actual host-created resource, never inferredNULL"}),
        );
        graphics(
            &mut rows,
            "water-base",
            "water::profile",
            s::water::profile(stage),
            json!({"revision":s::water::INPUT_REVISION,"views":s::water::source_views(),"NULL_slots":s::water::NULL_SLOTS}),
        );
        graphics(
            &mut rows,
            "water-waves26",
            "water_waves::profile",
            s::water_waves::profile(stage),
            json!({"revision":s::water_waves::REVISION,"historical_isolated_NULL_domain":true,"NULL_image_slots":s::water_waves::IMAGE_SLOTS}),
        );
        graphics(
            &mut rows,
            "water-mixed35",
            "water_mixed::profile",
            s::water_mixed::profile(stage),
            json!({"revision":s::water_mixed::INPUT_REVISION,"views":s::water_mixed::views(),"witness":"SourceWitness, controlled current mixed160"}),
        );
        graphics(
            &mut rows,
            "standard-rock-base",
            "standard_rock::profile",
            s::standard_rock::profile(stage),
            json!({"revision":s::standard_rock::INPUT_REVISION,"views":s::standard_rock::unit_record_views(),"NULL_slots":s::standard_rock::NULL_SLOTS}),
        );
        graphics(
            &mut rows,
            "standard-rock-unit",
            "standard_rock_unit::profile",
            s::standard_rock_unit::profile(stage),
            json!({"revision":s::standard_rock_unit::REVISION,"witness":"UnitWitness; named InstanceWitness adds caller identity without new originalprofile","NULL_slots":s::standard_rock_unit::SLOTS}),
        );
    }
    for shader in s::actor::ActorShader::ALL {
        graphics(
            &mut rows,
            "actor",
            "actor::profile",
            s::actor::profile(shader),
            json!({"kind":format!("{shader:?}"),"NULL_contract":"exact primary/additional NullSrvFixture where required; typed views/caller stream remain explicit"}),
        );
    }
    for shader in s::display::DisplayGraphics::ALL {
        graphics(
            &mut rows,
            "display-graphics",
            "display::profile",
            s::display::profile(shader),
            json!({"kind":format!("{shader:?}"),"register_transport":"source-profile-specific, retained display conversion"}),
        );
    }
    for shader in s::fluid::FluidStage::ALL {
        rows.push(json!({"family":"fluid","constructor":"fluid::profile","source":s::fluid::profile(shader),"descriptor_remap_revision":s::compiler::COMPUTE_REMAP_REVISION,"caller_contract":{"revision":s::fluid::REVISION,"structured_views":s::fluid::structured_views(shader),"fixed_domain":true},"readiness":"NOT_EVALUATED_METADATA_ONLY"}));
    }
    rows.push(json!({"family":"display-compute","constructor":"display::compute_profile","source":s::display::compute_profile(),"descriptor_remap_revision":s::compiler::COMPUTE_REMAP_REVISION,"caller_contract":{"storage_format":"exact source LUT view contract","register_transport":"display profile-specific"},"readiness":"NOT_EVALUATED_METADATA_ONLY"}));
    let mut extra = vec![];
    for stage in s::terrain::OriginalTerrainStage::ALL {
        extra.push(json!({"family":"terrain-original-source","constructor":"terrain::profile","source":s::terrain::profile(stage),"scope":"Separate source stages; HS/DS require composition, not WGSL stage renaming"}));
    }
    for (name, p, revision) in [
        (
            "terrain-original-PS",
            s::terrain::fragment_profile(),
            s::terrain::REMAP_REVISION,
        ),
        (
            "terrain-historical-Native08",
            s::terrain_fixture::profile(),
            s::terrain_fixture::REVISION,
        ),
        (
            "terrain-current-scene40",
            s::terrain_scene::profile(),
            s::terrain_scene::REVISION,
        ),
    ] {
        extra.push(json!({"family":name,"source":p,"revision":revision,"scope":"Separate source/caller contract; not added to historical24/28 baseline"}));
    }
    let hashes: std::collections::BTreeSet<_> = rows
        .iter()
        .map(|r| r["source"]["dxbc_sha256"].as_str().unwrap())
        .collect();
    let result = json!({"schema":"iridia54-authoritative-metadata-constructors-v1","scope":"Current pinned source constructors only; no conversion, native module or GPU calls","profile_stage_cases":rows.len(),"distinct_original_programs":hashes.len(),"converter_revision":s::CONVERTER_REVISION,"naga_version":s::NAGA_VERSION,"registered_constructor_cases":rows,"separate_terrain_constructors":extra});
    use std::io::Write;
    let mut out = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?;
    out.write_all(serde_json::to_string_pretty(&result)?.as_bytes())?;
    Ok(())
}
