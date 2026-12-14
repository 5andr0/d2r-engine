//! The end of a GPU batch bin without the process teardown.
//!
//! equip measured (wiki "Connected client equipment", "Batch exit and hold") that `ExitProcess`, which
//! `std::process::exit` calls, can spend up to 47 s in the driver and DLL teardown of a batch that drew a world, and
//! that the GPU hold of `gpu_run.py` lasts until the process is gone. [`finish`] flushes stdout and stderr, prints
//! one `<tag> exit call <mode> code <code>` line and ends the process with `TerminateProcess` on itself, so no DLL
//! detach or atexit work runs. Every result a batch writes (PNG, `index.json`) must be written and closed before.
//!
//! `D2R_BATCH_EXIT=exit` restores `std::process::exit` (off switch). FROM: equip has the same code in its own
//! bin (`client-equip.rs` `finish`, env `D2R_EQUIP_EXIT`); it can call this one instead.

/// The off switch: `exit` ends with `std::process::exit`, anything else (default) with `TerminateProcess`.
pub const EXIT_ENV: &str = "D2R_BATCH_EXIT";

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut core::ffi::c_void;
    fn TerminateProcess(process: *mut core::ffi::c_void, code: u32) -> i32;
}

/// Whether [`finish`] terminates (default) or calls `std::process::exit` (`D2R_BATCH_EXIT=exit`).
pub fn terminates() -> bool {
    std::env::var(EXIT_ENV).map(|v| v.trim() != "exit").unwrap_or(true)
}

/// Flush stdout and stderr, print `<tag> exit call terminate|exit code <code>`, and end the process.
pub fn finish(tag: &str, code: i32) -> ! {
    use std::io::Write;
    let terminate = terminates();
    println!("{tag} exit call {} code {code}", if terminate { "terminate" } else { "exit" });
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    #[cfg(windows)]
    if terminate {
        // SAFETY: the pseudo handle of this process; TerminateProcess on it does not return when it succeeds.
        unsafe {
            TerminateProcess(GetCurrentProcess(), code as u32);
        }
    }
    std::process::exit(code)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_default_terminates_and_exit_restores_process_exit() {
        // Read-only on the process environment: the test only checks the parse of the current value.
        let v = std::env::var(super::EXIT_ENV).ok();
        assert_eq!(super::terminates(), v.as_deref().map(|s| s.trim() != "exit").unwrap_or(true));
    }
}
