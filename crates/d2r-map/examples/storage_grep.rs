//! Storage listing search (coldplains, CPU): every installed game file path (the full CASC
//! listing GameFiles indexes, not only the mirrored cache) that contains each pattern.
//!
//! Usage: storage_grep <pattern> [<pattern> ...]   (case-insensitive substring)
//!        storage_grep --ensure <path> ...            (extract into the mirror, print its file)
//! Env: D2R_GAME_FILES, D2R_CASCLIB.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let g = d2r_assets::gamefiles::init_from_env()?.ok_or("needs D2R_GAME_FILES")?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--ensure") {
        for a in &args[1..] {
            println!("{a} -> {:?}", g.ensure(a));
        }
        return Ok(());
    }
    let pats: Vec<String> = std::env::args().skip(1).map(|p| p.to_ascii_lowercase()).collect();
    let mut total = 0usize;
    for p in g.paths() {
        total += 1;
        let l = p.to_ascii_lowercase();
        if pats.iter().any(|q| l.contains(q.as_str())) {
            println!("{p}");
        }
    }
    eprintln!("{total} storage paths searched");
    Ok(())
}
