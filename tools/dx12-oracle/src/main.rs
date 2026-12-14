//! Diagnostic only. This is not a second production engine.
use std::path::Path;
type Error = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Error>;
fn need(ok: bool, message: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(message.into()) }
}
fn new_output(path: &Path) -> Result<()> {
    need(!path.exists(), "Output exists; preserve prior evidence")?;
    std::fs::create_dir_all(path)?;
    Ok(())
}
fn write_receipt(path: &Path, value: &impl serde::Serialize) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(serde_json::to_string_pretty(value)?.as_bytes())?;
    file.write_all(b"\n")?;
    Ok(())
}
mod compare;
mod iridia;
#[cfg(windows)]
mod native;
mod paired;
mod terrain;
#[cfg(windows)]
mod terrain_full;
#[cfg(windows)]
mod terrain_full_compare;
#[cfg(windows)]
mod terrain_full_native;
#[cfg(windows)]
mod terrain_prefix;
#[cfg(windows)]
mod terrain_prefix_native;
#[cfg(windows)]
mod terrain_probe;
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let result = if args.first().is_some_and(|s| s == "iridia55") {
        iridia::command(&args[1..])
    } else if args.first().is_some_and(|s| s == "terrain40") {
        terrain::command(&args[1..])
    } else {
        paired::command(&args)
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
