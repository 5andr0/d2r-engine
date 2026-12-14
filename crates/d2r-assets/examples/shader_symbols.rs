//! camp CPU probe: the SYM option table (names, values, multipliers) and permutation count of
//! original shader resources from the installed storage. Usage: shader_symbols <data/hd/shaders/x.bin>...
//! With `--list <substring>` it prints the storage paths containing the substring;
//! `--dxbc <path> <key> <out>` writes one permutation's DXBC.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let g = d2r_assets::gamefiles::init_from_env()?.ok_or("D2R_GAME_FILES")?;
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().map(String::as_str) == Some("--list") {
        let mut v: Vec<&str> = g.paths().filter(|p| p.contains(a[1].as_str())).collect();
        v.sort();
        for p in v { println!("{p}"); }
        return Ok(());
    }
    if a.first().map(String::as_str) == Some("--dxbc") {
        // --dxbc <path> <key> <out>: write one permutation's DXBC bytes for offline inspection
        let bytes = g.read(&a[1]).map_err(|e| e.0)?;
        let s = d2r_assets::shader_container::ShaderResource::parse(&bytes)?;
        std::fs::write(&a[3], s.dxbc(a[2].parse()?)?)?;
        return Ok(());
    }
    for path in a {
        let bytes = g.read(&path).map_err(|e| e.0)?;
        let s = d2r_assets::shader_container::ShaderResource::parse(&bytes)?;
        println!("{path}: {} permutations", s.permutation_count());
        for y in &s.symbols {
            println!("  {} x{} {:?}", y.name, y.multiplier, y.values);
        }
    }
    Ok(())
}
