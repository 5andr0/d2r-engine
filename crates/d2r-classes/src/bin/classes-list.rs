//! classes-list: per class, per skill, what the generic chain finds in the install and what is missing.
//!
//!     classes-list [--legacy <extracted root>] [--out <dir>]
//!
//! Reads through GameFiles when `D2R_GAME_FILES` is set (the user's install), else from `--legacy` (default
//! `.local/extracted` under the current directory). Writes `<out>/classes-listing.md` and `.json`
//! (default out: the current directory) and prints the summary counts.
use d2r_classes::{chain, game_exists, game_reader, report, Tables};
use std::path::PathBuf;

fn main() {
    let mut legacy = PathBuf::from(".local/extracted");
    let mut out = PathBuf::from(".");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--legacy" => legacy = args.next().map(PathBuf::from).unwrap_or(legacy),
            "--out" => out = args.next().map(PathBuf::from).unwrap_or(out),
            "-h" | "--help" => {
                println!("classes-list [--legacy <extracted root>] [--out <dir>]");
                return;
            }
            other => {
                eprintln!("unknown argument {other:?}");
                std::process::exit(2);
            }
        }
    }
    let source = match d2r_assets::gamefiles::init_from_env() {
        Ok(Some(_)) => "the installed game storage (GameFiles)".to_owned(),
        Ok(None) => format!("the extracted tree {}", legacy.display()),
        Err(e) => {
            eprintln!("GameFiles init failed ({e}); reading {}", legacy.display());
            format!("the extracted tree {}", legacy.display())
        }
    };
    let read = game_reader(legacy.clone());
    let exists = game_exists(legacy);
    let t = match Tables::load(&read) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("tables not readable: {e}");
            std::process::exit(1);
        }
    };
    let l = chain::listing(&t, &read, &exists);
    let _ = std::fs::create_dir_all(&out);
    let md = out.join("classes-listing.md");
    let js = out.join("classes-listing.json");
    if let Err(e) = std::fs::write(&md, report::markdown(&l, &source)).and_then(|_| std::fs::write(&js, report::json(&l))) {
        eprintln!("write failed: {e}");
        std::process::exit(1);
    }
    for c in &l.classes {
        let k = |kind: chain::Kind| c.skills.iter().filter(|s| s.kind == kind).count();
        println!(
            "{:<12} {} skills {:>2}: passive {:>2}, data only {:>2}, shared functions {:>2}, single-skill function {:>2}, engine ports {:>2}; class links missing {}",
            c.name,
            c.code,
            c.skills.len(),
            k(chain::Kind::Passive),
            k(chain::Kind::DataOnly),
            k(chain::Kind::SharedFunctions),
            k(chain::Kind::SingleSkillFunction),
            c.skills.iter().filter(|s| s.engine_port).count(),
            c.missing.len()
        );
    }
    println!("source: {source}");
    println!("wrote {} and {}", md.display(), js.display());
}
