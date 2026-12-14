//! Reads each given game file through the read-only game storage
//! (`d2r_assets::gamefiles`), which leaves a copy in the local gamefiles mirror, and prints its size.
//! `--list PREFIX` prints the storage paths that start with PREFIX (sorted) instead.
//! Usage: gamefile_fetch data/hd/objects/chests/chest_5/chest_5_statemachine.json [...]
//!        gamefile_fetch --list data/hd/objects/env_wood/rogue_bonfire/
//! Env: D2R_GAME_FILES, D2R_CASCLIB.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let g = d2r_assets::gamefiles::init_from_env()?.ok_or("D2R_GAME_FILES")?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--list") {
        for prefix in &args[1..] {
            let mut v: Vec<&str> = g.paths().filter(|p| p.starts_with(prefix.as_str())).collect();
            v.sort();
            for p in v {
                println!("{p}");
            }
        }
        return Ok(());
    }
    for rel in args {
        match g.read(&rel) {
            Ok(b) => println!("{rel}: {} B -> {}", b.len(), g.mirror().join(&rel).display()),
            Err(e) => println!("{rel}: {}", e.0),
        }
    }
    Ok(())
}
