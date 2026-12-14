//! ORDER-2 CPU probe of the translator transport (development only, not shipped).
//!
//! - `identity`: one translator call; prints `PROBE OK` or the error the viewer would print.
//! - `warm <ms>`: starts the warm-up like the viewer, waits, then ends normally.
//! - `warm-abort <ms>`: the same, then ends by `abort()` (a crashing viewer).
//! - `lock-abort <res path>`: holds the lock of one request, then aborts.

use d2r_shader_client::rpc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ms = |i: usize| std::time::Duration::from_millis(args.get(i).and_then(|v| v.parse().ok()).unwrap_or(1000));
    match args.get(1).map(String::as_str) {
        Some("identity") => match rpc::identity() {
            Ok(_) => println!("PROBE OK"),
            Err(e) => {
                println!("PROBE ERR");
                eprintln!("--- returned error (call-site form) ---\n{e}");
                std::process::exit(1);
            }
        },
        Some("warm") => {
            rpc::start_warm();
            std::thread::sleep(ms(2));
            eprintln!("PROBE viewer exits normally");
        }
        Some("warm-abort") => {
            rpc::start_warm();
            std::thread::sleep(ms(2));
            eprintln!("PROBE viewer aborts");
            std::process::abort();
        }
        Some("lock-abort") => {
            let res = std::path::PathBuf::from(&args[2]);
            let lock = rpc::Lock::try_take(&res).expect("lock taken");
            println!("PROBE LOCKED {}", rpc::lock_path(&res).display());
            std::mem::forget(lock);
            std::process::abort();
        }
        _ => {
            eprintln!("usage: probe1177 identity | warm <ms> | warm-abort <ms> | lock-abort <res path>");
            std::process::exit(2);
        }
    }
}
