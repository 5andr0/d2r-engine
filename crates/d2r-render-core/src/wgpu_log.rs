//! perfb Part O (zip -48 device lost "Out of memory"): name the failing GPU allocation.
//!
//! wgpu-hal reports every failed D3D12 call through the `log` crate ("<call> failed: <HRESULT>", "Unable to
//! allocate descriptors", "There is no more room in the global sampler heap ..."), and wgpu-core logs
//! validation and device-loss details there too. The viewer installed no `log` backend, so these lines were
//! dropped and the user's log could not say which allocation failed. [`install`] installs a small sink:
//! warnings and errors from `wgpu*` / `naga` targets are printed as `906WGPU <level> <target>: <message>`
//! (errors always, warnings up to [`WARN_LINES`] then counted), and each error line is followed by one
//! `906 SYSMEM` line (system commit limit and headroom at that moment). [`spawn_sysmem`] prints the same
//! SYSMEM line at start and every 10 s. `D2R_WGPU_LOG=0` turns both off. Nothing here changes rendering.
use std::sync::atomic::{AtomicU64, Ordering};

/// AUTHORED: warning lines printed before further warnings are only counted.
pub const WARN_LINES: u64 = 64;
static WARNS: AtomicU64 = AtomicU64::new(0);
static ERRORS: AtomicU64 = AtomicU64::new(0);
static LAST_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The latest `906WGPU ERROR` line (for the loss block).
pub fn last_error() -> Option<String> {
    LAST_ERROR.lock().ok().and_then(|l| l.clone())
}

pub fn on() -> bool {
    std::env::var("D2R_WGPU_LOG").map_or(true, |v| v != "0")
}

fn wanted(target: &str) -> bool {
    target.starts_with("wgpu") || target.starts_with("naga")
}

struct Sink;
impl log::Log for Sink {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn && wanted(m.target())
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        match r.level() {
            log::Level::Error => {
                let n = ERRORS.fetch_add(1, Ordering::Relaxed) + 1;
                let line = format!("906WGPU ERROR #{n} {}: {}", r.target(), r.args());
                eprintln!("{line}");
                if let Ok(mut l) = LAST_ERROR.lock() {
                    *l = Some(line.chars().take(600).collect());
                }
                eprintln!("906 SYSMEM at wgpu error #{n}: {}", sysmem_line());
            }
            _ => {
                let n = WARNS.fetch_add(1, Ordering::Relaxed) + 1;
                if n <= WARN_LINES {
                    eprintln!("906WGPU WARN #{n} {}: {}", r.target(), r.args());
                } else if n == WARN_LINES + 1 {
                    eprintln!("906WGPU: further wgpu warnings are counted only (WARN_LINES = {WARN_LINES}, AUTHORED)");
                }
            }
        }
    }
    fn flush(&self) {}
}
static SINK: Sink = Sink;

/// Installs the sink (once; reports when another `log` backend is already installed).
pub fn install() {
    crate::heaptrace::init();
    if !on() {
        println!("906WGPU log sink off (D2R_WGPU_LOG=0)");
        return;
    }
    match log::set_logger(&SINK) {
        Ok(()) => {
            log::set_max_level(log::LevelFilter::Warn);
            println!("906WGPU log sink on: wgpu/naga warnings and errors are printed as 906WGPU lines, each error with a 906 SYSMEM line (perfb; D2R_WGPU_LOG=0 off)");
        }
        Err(_) => println!("906WGPU log sink NOT installed: another log backend is already set"),
    }
}

/// (warnings, errors) seen so far.
pub fn counts() -> (u64, u64) {
    (WARNS.load(Ordering::Relaxed), ERRORS.load(Ordering::Relaxed))
}

#[repr(C)]
#[derive(Default)]
struct MemoryStatusEx {
    length: u32,
    memory_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalMemoryStatusEx(b: *mut MemoryStatusEx) -> i32;
}

/// System memory GiB: (physical total, physical available, commit limit, commit available), or None.
pub fn sysmem() -> Option<(f64, f64, f64, f64)> {
    #[cfg(windows)]
    {
        let mut s = MemoryStatusEx { length: std::mem::size_of::<MemoryStatusEx>() as u32, ..Default::default() };
        // SAFETY: documented Win32 call writing into a correctly sized struct with `length` set.
        if unsafe { GlobalMemoryStatusEx(&mut s) } == 0 {
            return None;
        }
        let g = |b: u64| b as f64 / (1u64 << 30) as f64;
        Some((g(s.total_phys), g(s.avail_phys), g(s.total_page_file), g(s.avail_page_file)))
    }
    #[cfg(not(windows))]
    None
}

pub fn sysmem_line() -> String {
    match sysmem() {
        Some((tp, ap, cl, ca)) => format!(
            "RAM {tp:.2} GiB (available {ap:.2}) | system commit limit {cl:.2} GiB (RAM + page files), used by all processes {:.2}, available {ca:.2} GiB",
            cl - ca
        ),
        None => "system memory status unavailable".into(),
    }
}

/// AUTHORED (O-3): system commit kept free for the frame's own allocations; below it optional holds
/// (optional allocations, the free-fly mode-switch payload keep) are refused or cut.
pub const COMMIT_RESERVE: u64 = 2 << 30;
static LOW_COMMIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// O-3 guard switch: `D2R_OPTIONAL_GUARD=0` turns the commit guards off.
pub fn guard_on() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_OPTIONAL_GUARD").map_or(true, |v| v != "0"))
}

/// True while the system commit available was below [`COMMIT_RESERVE`] at the last 1 s sample
/// (always false with the guard off or without the sampler). Cheap: one atomic load.
pub fn commit_low() -> bool {
    LOW_COMMIT.load(Ordering::Relaxed)
}

fn sample_low() {
    let low = guard_on() && sysmem().is_some_and(|(_, _, _, ca)| ca * ((1u64 << 30) as f64) < COMMIT_RESERVE as f64);
    if LOW_COMMIT.swap(low, Ordering::Relaxed) != low {
        println!("906 SYSMEM commit guard {}: {} (reserve {:.2} GiB, COMMIT_RESERVE AUTHORED; optional holds {}; D2R_OPTIONAL_GUARD=0 off)", if low { "LOW" } else { "ok again" }, sysmem_line(), COMMIT_RESERVE as f64 / (1u64 << 30) as f64, if low { "refused / cut" } else { "allowed" });
    }
}

/// Prints `906 SYSMEM t <s> s: ...` now and every 10 s, and samples the commit guard every 1 s (own thread;
/// the lines are off with the sink switch, the guard with its own switch).
pub fn spawn_sysmem(t0: std::time::Instant) {
    let lines = on();
    let heap = crate::heaptrace::min() != usize::MAX;
    #[cfg(feature = "gpu")]
    let gpumem = crate::gpumem::on();
    #[cfg(not(feature = "gpu"))] // perf feature-gate repair: no GPU allocations without wgpu
    let gpumem = false;
    if !lines && !guard_on() && !heap && !gpumem {
        return;
    }
    if lines {
        println!("906 SYSMEM t 0 s: {}", sysmem_line());
    }
    sample_low();
    let _ = std::thread::Builder::new().name("viewer-sysmem".into()).spawn(move || {
        for tick in 1u64.. {
            std::thread::sleep(std::time::Duration::from_secs(1));
            sample_low();
            if lines && tick % 10 == 0 {
                println!("906 SYSMEM t {:.0} s: {}", t0.elapsed().as_secs_f64(), sysmem_line());
            }
            if heap && tick % 10 == 0 {
                crate::heaptrace::report(t0.elapsed().as_secs_f64());
            }
            if tick % 10 == 0 {
                crate::prodgate::report(t0.elapsed().as_secs_f64());
                if crate::shadersrc::on() {
                    let (n, b) = crate::shadersrc::kept();
                    println!("906 SHADERSRC t {:.0} s: {n} installed containers kept once, {:.1} MiB shared by every actor set (D2R_SHADER_SOURCE_SHARE=0 off)", t0.elapsed().as_secs_f64(), b as f64 / 1048576.0);
                }
                #[cfg(feature = "map-foliage")] // perf feature-gate repair: foliage line only with foliage
                println!("{}", crate::dynoff::line());
                #[cfg(feature = "gpu")]
                crate::gpumem::report(t0.elapsed().as_secs_f64());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sysmem_reads_the_machine() {
        let (tp, ap, cl, ca) = sysmem().expect("GlobalMemoryStatusEx");
        assert!(tp > 0.5 && ap <= tp && cl >= tp * 0.5 && ca <= cl, "{tp} {ap} {cl} {ca}");
        assert!(sysmem_line().contains("system commit limit"));
    }
    #[test]
    fn only_wgpu_targets_pass() {
        assert!(wanted("wgpu_hal::dx12::device") && wanted("wgpu_core::device") && wanted("naga::front"));
        assert!(!wanted("d2r_render") && !wanted("bevy_render"));
    }
}
