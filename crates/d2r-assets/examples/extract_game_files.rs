//! clientportal round 1316: list installed game files whose lower-case path contains every given pattern, and
//! copy the matches (path `/` -> `__`) into `EXTRACT_OUT` when it is set. Usage:
//! `cargo run -p d2r-assets --example extract_game_files -- <pattern> [<pattern> ...]` (D2R_GAME_FILES as for the client).

fn main() {
    let pats: Vec<String> = std::env::args().skip(1).map(|p| p.to_ascii_lowercase()).collect();
    let Some(gf) = d2r_assets::gamefiles::init_from_env().expect("open game files") else {
        eprintln!("no game files (D2R_GAME_FILES)");
        std::process::exit(2);
    };
    let out = std::env::var_os("EXTRACT_OUT").map(std::path::PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).expect("out dir");
    }
    let mut n = 0;
    for path in gf.paths() {
        let l = path.to_ascii_lowercase();
        if !pats.iter().all(|p| l.contains(p.as_str())) {
            continue;
        }
        n += 1;
        println!("{path}");
        if let Some(o) = &out
            && let Ok(b) = gf.read(path)
        {
            let _ = std::fs::write(o.join(l.replace('/', "__")), b);
        }
    }
    eprintln!("{n} matches");
}
