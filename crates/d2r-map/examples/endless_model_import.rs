//! 908 model import stage tool.
//!
//! `list-textures LIST OUT`: import every `.model` named in LIST (one `data/...` path
//! per line; other lines ignored) from the endless roots under `D2R_WINDOW_FIXTURE_ROOT` and
//! write the union of their material texture references to OUT (input for
//! `tools/endless_act1_closure.py --model-textures`). Models that fail to import
//! are reported as UNRESOLVED on stderr.
use d2r_map::generation::model_import::ModelRoots;
use std::collections::BTreeSet;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 || args[1] != "list-textures" {
        return Err("usage: endless_model_import list-textures LIST OUT".into());
    }
    let repo = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").map_err(|_| "D2R_WINDOW_FIXTURE_ROOT unset")?);
    let roots = ModelRoots::endless(&repo);
    let list = std::fs::read_to_string(&args[2])?;
    let (mut refs, mut models, mut failed, mut absent) = (BTreeSet::new(), 0, 0, 0);
    for line in list.lines().map(str::trim).filter(|l| l.ends_with(".model")) {
        if roots.find(line).is_none() {
            absent += 1;
            eprintln!("UNRESOLVED absent: {line}");
            continue;
        }
        match roots.import(line) {
            Ok(m) => {
                models += 1;
                refs.extend(m.texture_refs.iter().map(|t| t.to_ascii_lowercase()));
            }
            Err(e) => {
                failed += 1;
                eprintln!("UNRESOLVED import: {e}");
            }
        }
    }
    std::fs::write(&args[3], refs.iter().map(|s| format!("{s}\n")).collect::<String>())?;
    println!("models {models} imported, {failed} failed, {absent} absent; {} texture refs", refs.len());
    Ok(())
}
