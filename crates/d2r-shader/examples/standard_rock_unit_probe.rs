//! CPU whole original strict UNIT converter. No resources/defaults or device.
use d2r_shader::{
    compiler::{CompilerModule, Stage, extract_original},
    standard_rock_unit as unit,
};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InputFiles {
    t4: PathBuf,
    t5: PathBuf,
    source_unit64: PathBuf,
    t8: PathBuf,
    source_banks: PathBuf,
    final_banks: PathBuf,
    source_epoch: u64,
    cohort: String,
    frame: unit::FrameInput,
    views: Vec<d2r_shader::typed_buffer::StorageView>,
    null_images: Vec<d2r_shader::null_srv::NullSrvFixture>,
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 5 && args.len() != 6 {
        return Err("standard_rock_unit_probe EXTRACTED APPROVED_COMPILER ACTUAL_INPUT_FILES_JSON FRESH_OUTPUT [--prepare]".into());
    }
    let input: InputFiles = serde_json::from_slice(&fs::read(&args[3])?)?;
    let owned = unit::OwnedUnitInput {
        t4: fs::read(input.t4)?.into(),
        t5: fs::read(input.t5)?.into(),
        source_unit64: fs::read(input.source_unit64)?.into(),
        t8: fs::read(input.t8)?.into(),
        source_banks: fs::read(input.source_banks)?.into(),
        final_banks: fs::read(input.final_banks)?.into(),
        source_epoch: input.source_epoch,
        cohort: input.cohort,
        frame: input.frame,
        views: input.views,
        null_images: input.null_images,
    };
    let w = unit::UnitWitness::seal(owned)?;
    let out = Path::new(&args[4]);
    if out.exists() {
        return Err("preserve prior output".into());
    }
    fs::create_dir_all(out)?;
    let c = unsafe { CompilerModule::open(Path::new(&args[2])) }?;
    let prepare = args.len() == 6 && args[5] == "--prepare";
    let options = d2r_shader::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: true,
    };
    let mut results = vec![];
    let mut linked = vec![];
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = unit::profile(stage);
        let dxbc = extract_original(&p, |path| Ok(fs::read(Path::new(&args[1]).join(path))?))?;
        let (raw, bindings, messages) = c.translate(&p, &dxbc)?;
        let name = stage.name();
        fs::write(out.join(format!("{name}-translated.spv")), &raw)?;
        let (specialized, report) = d2r_shader::standard_rock_unit_ir::specialize(&raw, &p, &w)?;
        fs::write(out.join(format!("{name}-specialized.spv")), &specialized)?;
        fs::write(
            out.join(format!("{name}-specialization.json")),
            serde_json::to_vec_pretty(&report)?,
        )?;
        let typed = if stage == Stage::Fragment {
            d2r_shader::typed_buffer::lower(&specialized, &w.summary().views)?.0
        } else {
            specialized
        };
        fs::write(out.join(format!("{name}-typed.spv")), &typed)?;
        let (signed, ir) = d2r_shader::integer::legalize_integer_kinds(&typed)?;
        fs::write(out.join(format!("{name}-signed.spv")), &signed)?;
        fs::write(
            out.join(format!("{name}-integer.json")),
            serde_json::to_vec_pretty(&ir)?,
        )?;
        let (a, b) = unit::convert(&raw, &p, &w, &options)?;
        fs::write(out.join(format!("{name}-lowered.spv")), &b)?;
        fs::write(out.join(format!("{name}.wgsl")), &a.wgsl)?;
        fs::write(
            out.join(format!("{name}-artifact.json")),
            serde_json::to_vec_pretty(&a)?,
        )?;
        let id = d2r_shader::cache::CacheIdentity::original_standard_rock_unit_wgsl(
            &p,
            &c.identity,
            &raw,
            &options,
            &w,
        )?;
        if !prepare {
            d2r_shader::cache::store(&out.join("cache"), &id, &a, &b)?;
            let (ra, rb) =
                d2r_shader::cache::load(&out.join("cache"), &id)?.ok_or("missing cache")?;
            unit::validate_cached_for_witness(&id, &ra, &rb, &w)?;
            if rb != b || ra.wgsl != a.wgsl {
                return Err("cache replay differs".into());
            }
        }
        results.push(serde_json::json!({"profile":p,"identity":id,"stage_key":id.key()?,"bindings":bindings,"messages":messages}));
        linked.push((a, b, id));
    }
    if !prepare {
        let (v, vb, vi) = &linked[0];
        let (p, pb, pi) = &linked[1];
        let (pair, b) =
            d2r_shader::link::link_original_pair(v, p, vb, pb, vi, pi, "triangle-list")?;
        fs::write(out.join("pair.json"), serde_json::to_vec_pretty(&pair)?)?;
        fs::write(out.join("linked-vs.spv"), b)?;
    }
    fs::write(
        out.join(if prepare {
            "prepare-receipt.json"
        } else {
            "receipt.json"
        }),
        serde_json::to_vec_pretty(
            &serde_json::json!({"CPU_only":true,"GPU":false,"Metal":false,"native_parity":false,"compiler":c.identity,"witness":w.summary(),"stages":results}),
        )?,
    )?;
    Ok(())
}
