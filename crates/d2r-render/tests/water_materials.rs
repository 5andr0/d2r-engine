//! water_materials (B3): the original water pair (vs_water_v / ps_water_p, generic
//! `original-water0-v1` projection) and the three original fluid compute programs prepare
//! from the installed shader files alone, and the Act 1 river models yield WaterMaterial
//! sections with the original raw20 rows and maps.
//!
//! Sources: the installed game files (`D2R_GAME_FILES`).
#![cfg(feature = "map-viewer")]
use d2r_map::generation::window_packets::water_materials as w;
use std::path::Path;

const RIVERS: [&str; 4] = [
    "data/hd/env/model/act1/outdoors/act1_outdoors_rivers/act1_outdoors_river_half01_lod0.model",
    "data/hd/env/model/act1/outdoors/act1_outdoors_rivers/act1_outdoors_river_half02_lod0.model",
    "data/hd/env/model/act1/outdoors/act1_outdoors_rivers/act1_outdoors_river_trans01_lod0.model",
    "data/hd/env/model/act1/outdoors/act1_outdoors_rivers/act1_outdoors_river_01_lod0.model",
];

#[test]
fn water_programs_and_river_sections_from_installed_sources() {
    let game = d2r_assets::gamefiles::require();
    let mut read = |p: &str| -> d2r_render::Result<Vec<u8>> { Ok(game.read_io(p)?) };
    let limits = wgpu::Limits { max_bind_groups: 4, max_dynamic_uniform_buffers_per_pipeline_layout: 8, ..Default::default() };
    let programs = d2r_render::map_water::WaterPrograms::prepare(&mut read, &limits).unwrap_or_else(|e| panic!("water programs: {e}"));
    println!("programs {}", serde_json::to_string_pretty(&programs.receipt).unwrap());
    let i = programs.interfaces().expect("final module reflection");
    println!("interfaces {}", serde_json::to_string_pretty(&i).unwrap());
    let vl: Vec<u64> = i["vertex"]["locations"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    assert!(vl.contains(&0) && vl.iter().all(|l| *l < 4), "VS reads raw20 locations: {vl:?}");
    assert_eq!(i["fluid"].as_array().unwrap().len(), 3);

    let models = d2r_map::generation::model_import::ModelRoots::endless(Path::new("."));
    let mut sections = 0;
    for path in RIVERS {
        let bytes = models.read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let m = w::read_water_model(path, &bytes).expect("river model");
        for wl in &m.withheld {
            println!("WITHHELD {wl}");
        }
        for mesh in &m.meshes {
            for s in &mesh.sections {
                println!(
                    "{path} '{}' layer {:#x} scale {} rows {} first {} count {} maps {:?} flow {} use_flow {} words {:?}",
                    mesh.name,
                    mesh.render_layer,
                    mesh.vertex_scale,
                    mesh.vertex_count,
                    s.first_index,
                    s.index_count,
                    s.maps,
                    s.flow,
                    s.use_flow,
                    s.words.iter().map(|w| f32::from_bits(*w)).collect::<Vec<_>>()
                );
                sections += 1;
            }
        }
    }
    println!("{sections} WaterMaterial sections");
}

/// Constant rows the original water VS/PS and the fluid programs read (immediate and
/// relative, `d2r_map::bank_template::constant_reads`), each marked with whether the tile-path bank
/// produces it (bank_template template rows or `written_elsewhere`). Rows outside both are zero in a
/// donor terrain bank unless the actor setter writes them: the static list of candidates for
/// "an input is bound as zero". CPU only; prints, asserts only that the walk succeeds.
#[test]
fn water_constant_reads_against_bank_rows() {
    use d2r_map::bank_template as b;
    let game = d2r_assets::gamefiles::require();
    let template = b::template(&b::Feed::viewer([1.0, 0.0, 0.0, 0.5]));
    let elsewhere = b::written_elsewhere();
    let produced = |stage: usize, cb: u32, row: u32| -> &'static str {
        let at = b::row_at(stage, cb as usize, row as usize);
        if template[at..at + 16].iter().any(|x| *x != 0) {
            return "template";
        }
        if elsewhere.iter().any(|(r, _)| r.start < at + 16 && at < r.end) {
            return "written elsewhere";
        }
        "NOT PRODUCED by the tile bank"
    };
    let mut programs: Vec<(String, usize, Vec<u8>)> = vec![];
    for (stage, s) in [(0usize, d2r_shader::compiler::Stage::Vertex), (1, d2r_shader::compiler::Stage::Fragment)] {
        let p = d2r_shader::water::profile(s);
        let res = game.read_io(&p.path).unwrap_or_else(|e| panic!("{}: {e}", p.path));
        programs.push((p.path.clone(), stage, res[p.offset..p.offset + p.byte_count].to_vec()));
    }
    for st in d2r_shader::fluid::FluidStage::ALL {
        let p = d2r_shader::fluid::profile(st);
        let res = game.read_io(&p.path).unwrap_or_else(|e| panic!("{}: {e}", p.path));
        programs.push((p.path.clone(), 9, res[p.offset..p.offset + p.byte_count].to_vec()));
    }
    for (path, stage, dxbc) in &programs {
        let r = b::constant_reads(dxbc).expect("constant reads");
        println!("{path}: declared {:?} relative {:?}", r.declared, r.relative);
        for (cb, row) in &r.rows {
            let note = if *stage < 2 && *cb != 4 { produced(*stage, *cb, *row) } else { "per draw / compute" };
            println!("  cb{cb}[{row}]  {note}");
        }
    }
}
