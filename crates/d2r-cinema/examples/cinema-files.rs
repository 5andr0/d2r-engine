//! Research helper for the cinema screens: searches the installed storage's catalogue and text files.
//!   cargo run -p d2r-cinema --example cinema-files -- list <substring>
//!   cargo run -p d2r-cinema --example cinema-files -- grep <path substring> <text>   (case-insensitive, text files)
//!   cargo run -p d2r-cinema --example cinema-files -- cat <path>   (the file to stdout, for a local look only)
//! Nothing is written to disk.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut casc = d2r_assets::casc::CascSource::locate().expect("installed storage");
    let entries = casc.list().expect("catalogue");
    let lower = |s: &str| s.to_ascii_lowercase().replace('\\', "/");
    match args.first().map(String::as_str) {
        Some("list") => {
            let want = lower(args.get(1).map(String::as_str).unwrap_or(""));
            for e in entries.iter().filter(|e| lower(&e.path).contains(&want)) {
                println!("{} {}", e.size, e.path);
            }
        }
        Some("grep") => {
            let want = lower(&args[1]);
            let text = args[2].to_ascii_lowercase();
            for e in entries.iter().filter(|e| lower(&e.path).contains(&want) && e.size < 64 << 20) {
                let Ok(b) = casc.read_raw(&lower(&e.path)) else { continue };
                let s = String::from_utf8_lossy(&b);
                for (i, line) in s.lines().enumerate() {
                    if i == 0 || line.to_ascii_lowercase().contains(&text) {
                        let l: String = line.chars().take(400).collect();
                        println!("{}:{}: {l}", e.path, i + 1);
                    }
                }
            }
        }
        Some("cat") => {
            use std::io::Write;
            let b = casc.read_raw(&lower(&args[1])).expect("file");
            std::io::stdout().write_all(&b).unwrap();
        }
        _ => eprintln!("usage: list <substring> | grep <path substring> <text> | cat <path>"),
    }
}
