//! perfb Part O (root 02:52 item 1): who allocates the big Rust heap blocks.
//!
//! Under a process commit cap the first failure was always a Rust heap allocation (13-21 MB), and a failed
//! Rust allocation aborts the process. This module names the allocating code:
//! - the viewer's counting global allocator calls [`on_alloc`] / [`on_free`] for every block of at least
//!   [`min`] bytes (1 MiB, AUTHORED; `D2R_HEAPTRACE=<MiB>` sets it, `=0` turns the tracer off);
//! - each such block records its call stack (`RtlCaptureStackBackTrace`, no allocation) and is summed per call
//!   site: blocks, bytes allocated, bytes still live, peak live, largest block;
//! - [`report`] (every 10 s from the system memory thread) prints `906 HEAPBIG` lines: the sites with the
//!   most live bytes and the sites that allocated the most in the last 10 s, each named by its first frames
//!   outside the allocator / std (function names from the exe's PDB; `<no symbols>` without it);
//! - [`failed`] (the allocator got a null block) prints `906 HEAP ALLOC FAILED` with the failing stack and
//!   the top live sites, before Rust aborts the process.
//!
//! - PF3 (2026-11-26): the moment the traced live total reaches a new maximum, every site's live bytes are copied
//!   to its `at_peak`; the next report prints `906 HEAPBIG peak` lines (traced total, time, top sites at that
//!   moment), so the owners of the traced peak are named exactly instead of from the nearest 10 s sample.
//!
//! Counting only: nothing drawn changes. Function names only, no addresses are printed.
use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Smallest traced block (AUTHORED): 1 MiB.
pub const MIN_DEFAULT: usize = 1 << 20;
const DEPTH: usize = 40;
/// Sites printed per report and per list (AUTHORED).
const TOP: usize = 6;
/// Named frames per site (AUTHORED).
const FRAMES: usize = 5;

/// `usize::MAX` = off (before [`init`] and with `D2R_HEAPTRACE=0`).
static MIN: AtomicUsize = AtomicUsize::new(usize::MAX);
thread_local! {
    static IN: Cell<bool> = const { Cell::new(false) };
}

#[derive(Default)]
struct Fnv(u64);
impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, b: &[u8]) {
        let mut h = if self.0 == 0 { 0xcbf2_9ce4_8422_2325 } else { self.0 };
        for x in b {
            h = (h ^ *x as u64).wrapping_mul(0x100_0000_01b3);
        }
        self.0 = h;
    }
}
type Map<K, V> = HashMap<K, V, BuildHasherDefault<Fnv>>;

#[derive(Clone)]
struct Site {
    ips: [usize; DEPTH],
    n: usize,
    blocks: u64,
    bytes: u64,
    live: u64,
    peak: u64,
    window: u64,
    window_blocks: u64,
    largest: u64,
    /// Live bytes when the traced total last reached its maximum.
    at_peak: u64,
}
struct State {
    sites: Map<u64, Site>,
    live: Map<usize, (u64, u64)>,
    names: Map<u64, String>,
    /// Traced live total, its maximum, when it was reached and whether it was printed since.
    total: u64,
    peak_total: u64,
    peak_at: Option<std::time::Instant>,
    peak_printed: bool,
}
static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Runs `f` unless this thread is already inside the tracer (its own allocations are not traced).
fn guarded<R>(f: impl FnOnce() -> R) -> Option<R> {
    IN.try_with(|g| {
        if g.get() {
            return None;
        }
        g.set(true);
        let r = f();
        g.set(false);
        Some(r)
    })
    .ok()
    .flatten()
}

/// Smallest traced block size (`usize::MAX` = tracer off). Cheap; called by the allocator on every call.
#[inline]
pub fn min() -> usize {
    MIN.load(Relaxed)
}

/// Reads `D2R_HEAPTRACE` and prepares the symbol handler. Called once at start (from `install`).
pub fn init() {
    let min = match std::env::var("D2R_HEAPTRACE").ok().as_deref() {
        Some("0") => usize::MAX,
        Some(s) => s.trim().parse::<usize>().map(|m| m.max(1) << 20).unwrap_or(MIN_DEFAULT),
        None => MIN_DEFAULT,
    };
    if min == usize::MAX {
        println!("906 HEAPBIG tracer off (D2R_HEAPTRACE=0)");
        return;
    }
    sym::init();
    let _ = START.set(std::time::Instant::now());
    MIN.store(min, Relaxed);
    println!(
        "906 HEAPBIG tracer on: Rust heap blocks >= {} MiB are summed per call site, 906 HEAPBIG lines every 10 s, 906 HEAP ALLOC FAILED on a failed block (perfb; D2R_HEAPTRACE=<MiB> sets the size, =0 off)",
        min >> 20
    );
}

fn site_key(ips: &[usize]) -> u64 {
    let mut h = Fnv::default();
    for ip in ips {
        h.write(&ip.to_le_bytes());
    }
    h.finish()
}

/// A block of `size` bytes at `ptr` was allocated (size >= [`min`]).
pub fn on_alloc(ptr: *mut u8, size: usize) {
    let _ = guarded(|| {
        let mut ips = [0usize; DEPTH];
        let n = sym::capture(&mut ips);
        let key = site_key(&ips[..n]);
        let Ok(mut s) = STATE.lock() else { return };
        let st = s.get_or_insert_with(|| State {
            sites: Map::default(),
            live: Map::default(),
            names: Map::default(),
            total: 0,
            peak_total: 0,
            peak_at: None,
            peak_printed: true,
        });
        let e = st.sites.entry(key).or_insert_with(|| Site { ips, n, blocks: 0, bytes: 0, live: 0, peak: 0, window: 0, window_blocks: 0, largest: 0, at_peak: 0 });
        let size = size as u64;
        e.blocks += 1;
        e.bytes += size;
        e.live += size;
        e.peak = e.peak.max(e.live);
        e.window += size;
        e.window_blocks += 1;
        e.largest = e.largest.max(size);
        if let Some((_, old)) = st.live.insert(ptr as usize, (key, size)) {
            st.total = st.total.saturating_sub(old); // a missed free of a reused address
        }
        st.total += size;
        if st.total > st.peak_total {
            st.peak_total = st.total;
            st.peak_at = Some(std::time::Instant::now());
            st.peak_printed = false;
            for s in st.sites.values_mut() {
                s.at_peak = s.live;
            }
        }
    });
}

/// The block at `ptr` (size >= [`min`]) is about to be freed.
pub fn on_free(ptr: *mut u8) {
    let _ = guarded(|| {
        let Ok(mut s) = STATE.lock() else { return };
        let Some(st) = s.as_mut() else { return };
        if let Some((key, size)) = st.live.remove(&(ptr as usize)) {
            if let Some(e) = st.sites.get_mut(&key) {
                e.live = e.live.saturating_sub(size);
            }
            st.total = st.total.saturating_sub(size);
        }
    });
}

fn gib(b: u64) -> f64 {
    b as f64 / (1u64 << 30) as f64
}
fn mib(b: u64) -> f64 {
    b as f64 / (1u64 << 20) as f64
}

/// Name of a site: its first frames outside the allocator, the tracer and std / core / alloc.
fn name_of(ips: &[usize]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut any = false;
    for &ip in ips {
        let Some(n) = sym::name(ip) else {
            if out.last().map(String::as_str) != Some("?") && out.len() < FRAMES {
                out.push("?".into()); // a frame without a symbol (no PDB for that module)
            }
            continue;
        };
        any = true;
        if skip(&n) {
            continue;
        }
        if out.last() != Some(&n) {
            out.push(n);
        }
        if out.len() == FRAMES {
            break;
        }
    }
    if !any {
        return "<no symbols>".into();
    }
    if out.is_empty() {
        return "<only std frames>".into();
    }
    out.join(" < ")
}
fn skip(n: &str) -> bool {
    const P: [&str; 14] = [
        "std::", "core::", "alloc::", "hashbrown::", "<alloc::", "<core::", "<std::", "<hashbrown::", "__rust", "__rdl", "map_viewer::CountingAlloc",
        "<map_viewer::CountingAlloc", "d2r_render_core::heaptrace", "RtlCaptureStackBackTrace",
    ];
    P.iter().any(|p| n.starts_with(p)) || n.contains("GlobalAlloc") || n.contains("raw_vec")
}

/// Prints the 10 s report (`t` = seconds since start).
pub fn report(t: f64) {
    if min() == usize::MAX {
        return;
    }
    let snap = guarded(|| {
        let Ok(mut s) = STATE.lock() else { return None };
        let st = s.as_mut()?;
        let mut v: Vec<(u64, Site)> = st.sites.iter().map(|(k, s)| (*k, s.clone())).collect();
        for s in st.sites.values_mut() {
            s.window = 0;
            s.window_blocks = 0;
        }
        let live_total: u64 = st.live.values().map(|x| x.1).sum();
        let live_blocks = st.live.len();
        v.sort_by(|a, b| b.1.live.cmp(&a.1.live));
        let peak = (!st.peak_printed).then(|| {
            let at = st.peak_at.zip(START.get()).map_or(0.0, |(a, s)| a.duration_since(*s).as_secs_f64());
            (st.peak_total, at)
        });
        st.peak_printed = true;
        Some((v, live_total, live_blocks, peak))
    })
    .flatten();
    let Some((v, live_total, live_blocks, peak)) = snap else { return };
    if let Some((total, at)) = peak {
        println!("906 HEAPBIG peak: traced live reached {:.3} GiB at t {at:.2} s (new maximum since the last report); top sites at that moment:", gib(total));
        let mut p: Vec<&(u64, Site)> = v.iter().filter(|x| x.1.at_peak > 0).collect();
        p.sort_by(|a, b| b.1.at_peak.cmp(&a.1.at_peak));
        for (k, s) in p.into_iter().take(2 * TOP) {
            let name = cached_name(*k, s);
            println!("906 HEAPBIG peak site: {:.3} GiB at the peak (now {:.3}, site peak {:.3}), largest {:.1} MiB: {name}", gib(s.at_peak), gib(s.live), gib(s.peak), mib(s.largest));
        }
    }
    println!(
        "906 HEAPBIG t {t:.0} s: traced live {:.2} GiB in {live_blocks} blocks >= {} MiB, {} call sites",
        gib(live_total),
        min() >> 20,
        v.len()
    );
    let mut lines: Vec<(u64, String, &Site)> = Vec::new();
    for (k, s) in v.iter().filter(|x| x.1.live > 0).take(TOP) {
        lines.push((*k, "live".into(), s));
    }
    let mut w: Vec<&(u64, Site)> = v.iter().filter(|x| x.1.window > 0).collect();
    w.sort_by(|a, b| b.1.window.cmp(&a.1.window));
    for (k, s) in w.into_iter().take(TOP) {
        lines.push((*k, "new".into(), s));
    }
    for (k, what, s) in lines {
        let name = cached_name(k, s);
        println!(
            "906 HEAPBIG t {t:.0} s {what}: live {:.3} GiB (peak {:.3}), +{:.3} GiB in {} blocks in 10 s, {} blocks / {:.2} GiB since start, largest {:.1} MiB: {name}",
            gib(s.live),
            gib(s.peak),
            gib(s.window),
            s.window_blocks,
            s.blocks,
            gib(s.bytes),
            mib(s.largest)
        );
    }
}

fn cached_name(key: u64, s: &Site) -> String {
    if let Some(n) = guarded(|| STATE.lock().ok().and_then(|st| st.as_ref().and_then(|st| st.names.get(&key).cloned()))).flatten() {
        return n;
    }
    let n = name_of(&s.ips[..s.n]);
    let _ = guarded(|| {
        if let Ok(mut st) = STATE.lock() {
            if let Some(st) = st.as_mut() {
                st.names.insert(key, n.clone());
            }
        }
    });
    n
}

/// The allocator returned a null block of `size` bytes: print the failing stack and the top live sites (best
/// effort, before Rust aborts). Names cached by earlier reports are printed without new allocations.
pub fn failed(size: usize) {
    use std::io::Write;
    let _ = guarded(|| {
        let mut ips = [0usize; DEPTH];
        let n = sym::capture(&mut ips);
        let mut o = std::io::stdout().lock();
        let _ = writeln!(o, "906 HEAP ALLOC FAILED: a Rust heap block of {size} bytes ({:.1} MiB) was refused; the process aborts next. Stack:", size as f64 / (1u64 << 20) as f64);
        sym::write_names(&mut o, &ips[..n]);
        if let Ok(st) = STATE.try_lock() {
            if let Some(st) = st.as_ref() {
                let mut v: Vec<&Site> = Vec::new();
                for s in st.sites.values() {
                    if v.len() < TOP {
                        v.push(s);
                        v.sort_by(|a, b| b.live.cmp(&a.live));
                    } else if s.live > v[TOP - 1].live {
                        v[TOP - 1] = s;
                        v.sort_by(|a, b| b.live.cmp(&a.live));
                    }
                }
                for s in v {
                    let key = site_key(&s.ips[..s.n]);
                    let name = st.names.get(&key).map(String::as_str).unwrap_or("<not named yet>");
                    let _ = writeln!(o, "906 HEAP ALLOC FAILED top live site: {:.3} GiB live (peak {:.3}), {} blocks, largest {:.1} MiB: {name}", gib(s.live), gib(s.peak), s.blocks, mib(s.largest));
                }
            }
        }
        let _ = o.flush();
    });
}

#[cfg(windows)]
mod sym {
    use std::sync::Mutex;
    #[repr(C)]
    struct SymbolInfo {
        size_of_struct: u32,
        type_index: u32,
        reserved: [u64; 2],
        index: u32,
        size: u32,
        mod_base: u64,
        flags: u32,
        value: u64,
        address: u64,
        register: u32,
        scope: u32,
        tag: u32,
        name_len: u32,
        max_name_len: u32,
        name: [u8; 1],
    }
    #[repr(C)]
    struct Buf {
        info: SymbolInfo,
        rest: [u8; 1024],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn RtlCaptureStackBackTrace(skip: u32, n: u32, out: *mut usize, hash: *mut u32) -> u16;
        fn GetCurrentProcess() -> isize;
    }
    #[link(name = "dbghelp")]
    unsafe extern "system" {
        fn SymSetOptions(o: u32) -> u32;
        fn SymInitialize(p: isize, path: *const u8, invade: i32) -> i32;
        fn SymFromAddr(p: isize, addr: u64, disp: *mut u64, info: *mut SymbolInfo) -> i32;
    }
    /// dbghelp is single-threaded: every call goes through this lock.
    static DBG: Mutex<bool> = Mutex::new(false);

    pub fn init() {
        if let Ok(mut ok) = DBG.lock() {
            // SAFETY: documented dbghelp calls on the current process; UNDNAME | DEFERRED_LOADS | FAIL_CRITICAL_ERRORS | NO_PROMPTS.
            unsafe {
                SymSetOptions(0x2 | 0x4 | 0x200 | 0x80000);
                // The exe's own directory first: a copied exe finds the PDB beside it (hold d1 named no Rust frame
                // with the default path, which holds only the working directory and the build-time PDB path).
                let mut path = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.display().to_string())).unwrap_or_default();
                path.push_str(";.\0");
                *ok = SymInitialize(GetCurrentProcess(), path.as_ptr(), 1) != 0;
            }
        }
    }
    pub fn capture(out: &mut [usize]) -> usize {
        // SAFETY: fills at most out.len() frame pointers; no allocation.
        unsafe { RtlCaptureStackBackTrace(1, out.len() as u32, out.as_mut_ptr(), std::ptr::null_mut()) as usize }
    }
    /// Raw symbol bytes of `ip` into `buf` (length), under the dbghelp lock held by the caller.
    fn raw(ip: usize, buf: &mut Buf) -> Option<usize> {
        buf.info.size_of_struct = std::mem::size_of::<SymbolInfo>() as u32;
        buf.info.max_name_len = 1024;
        let mut disp = 0u64;
        // SAFETY: the buffer holds a SYMBOL_INFO followed by MaxNameLen name bytes.
        let ok = unsafe { SymFromAddr(GetCurrentProcess(), ip as u64, &mut disp, &mut buf.info) } != 0;
        if !ok {
            return None;
        }
        Some((buf.info.name_len as usize).min(1024))
    }
    pub fn name(ip: usize) -> Option<String> {
        let ok = DBG.lock().ok()?;
        if !*ok {
            return None;
        }
        // SAFETY: plain-old-data buffer, zero is a valid value.
        let mut buf: Box<Buf> = Box::new(unsafe { std::mem::zeroed() });
        let len = raw(ip, &mut buf)?;
        // SAFETY: name bytes start at `info.name` and continue into `rest` (contiguous repr(C) fields).
        let bytes = unsafe { std::slice::from_raw_parts(buf.info.name.as_ptr(), len) };
        Some(super::demangle(&String::from_utf8_lossy(bytes)))
    }
    /// The failure path: names written straight to `o` from a stack buffer (no heap use by this code).
    pub fn write_names(o: &mut impl std::io::Write, ips: &[usize]) {
        let Ok(ok) = DBG.try_lock() else {
            let _ = writeln!(o, "906 HEAP ALLOC FAILED   (symbol handler busy)");
            return;
        };
        if !*ok {
            let _ = writeln!(o, "906 HEAP ALLOC FAILED   <no symbols>");
            return;
        }
        // SAFETY: plain-old-data buffer on the stack.
        let mut buf: Buf = unsafe { std::mem::zeroed() };
        let mut shown = 0;
        for &ip in ips {
            let Some(len) = raw(ip, &mut buf) else { continue };
            // SAFETY: as in `name`.
            let bytes = unsafe { std::slice::from_raw_parts(buf.info.name.as_ptr(), len) };
            let _ = o.write_all(b"906 HEAP ALLOC FAILED   at ");
            super::write_demangled(o, bytes);
            let _ = o.write_all(b"\n");
            shown += 1;
            if shown == 24 {
                break;
            }
        }
    }
}
#[cfg(not(windows))]
mod sym {
    pub fn init() {}
    pub fn capture(_: &mut [usize]) -> usize {
        0
    }
    pub fn name(_: usize) -> Option<String> {
        None
    }
    pub fn write_names(_: &mut impl std::io::Write, _: &[usize]) {}
}

/// Rust symbol to a path without hashes: v0 (`_R...`, also without the leading underscore that dbghelp's
/// undecoration strips) through rustc-demangle, legacy (`_ZN...17h<hash>E`) by hand; other names unchanged.
pub fn demangle(s: &str) -> String {
    if let Some(n) = v0(s) {
        return n;
    }
    let mut v = Vec::new();
    write_legacy(&mut v, s.as_bytes());
    String::from_utf8_lossy(&v).into_owned()
}
fn v0(s: &str) -> Option<String> {
    let full = if s.starts_with("_R") {
        std::borrow::Cow::Borrowed(s)
    } else if s.starts_with('R') && s.len() > 3 && s.as_bytes()[1].is_ascii_uppercase() {
        std::borrow::Cow::Owned(format!("_{s}"))
    } else {
        return None;
    };
    rustc_demangle::try_demangle(&full).ok().map(|d| format!("{d:#}"))
}
fn write_demangled(o: &mut impl std::io::Write, s: &[u8]) {
    // The failure path: v0 names need a String (best effort); legacy ones are written without heap use.
    if let Some(n) = std::str::from_utf8(s).ok().and_then(v0) {
        let _ = o.write_all(n.as_bytes());
        return;
    }
    write_legacy(o, s);
}
fn write_legacy(o: &mut impl std::io::Write, s: &[u8]) {
    let body = s.strip_prefix(b"__ZN").or_else(|| s.strip_prefix(b"_ZN"));
    let Some(mut b) = body else {
        let _ = o.write_all(s);
        return;
    };
    let mut first = true;
    loop {
        let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            break;
        }
        let len: usize = std::str::from_utf8(&b[..digits]).ok().and_then(|x| x.parse().ok()).unwrap_or(0);
        let rest = &b[digits..];
        if len == 0 || len > rest.len() {
            break;
        }
        let id = &rest[..len];
        b = &rest[len..];
        let is_hash = id.len() == 17 && id[0] == b'h' && id[1..].iter().all(|c| c.is_ascii_hexdigit());
        if is_hash && b.first() == Some(&b'E') {
            break;
        }
        if !first {
            let _ = o.write_all(b"::");
        }
        first = false;
        write_ident(o, id);
    }
}
fn write_ident(o: &mut impl std::io::Write, id: &[u8]) {
    const ESC: [(&[u8], &[u8]); 13] = [
        (b"$LT$", b"<"),
        (b"$GT$", b">"),
        (b"$RF$", b"&"),
        (b"$BP$", b"*"),
        (b"$C$", b","),
        (b"$SP$", b"@"),
        (b"$u20$", b" "),
        (b"$u27$", b"'"),
        (b"$u5b$", b"["),
        (b"$u5d$", b"]"),
        (b"$u7b$", b"{"),
        (b"$u7d$", b"}"),
        (b"$u7e$", b"~"),
    ];
    let id = if id.starts_with(b"_$") { &id[1..] } else { id };
    let mut i = 0;
    'outer: while i < id.len() {
        if id[i..].starts_with(b"..") {
            let _ = o.write_all(b"::");
            i += 2;
            continue;
        }
        if id[i] == b'$' {
            for (k, v) in ESC {
                if id[i..].starts_with(k) {
                    let _ = o.write_all(v);
                    i += k.len();
                    continue 'outer;
                }
            }
        }
        let _ = o.write_all(&id[i..i + 1]);
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn demangles_legacy_and_sums_sites() {
        assert_eq!(demangle("_ZN3std2rt10lang_start17h0123456789abcdefE"), "std::rt::lang_start");
        assert_eq!(demangle("_ZN63_$LT$alloc..vec..Vec$LT$T$GT$$u20$as$u20$core..clone..Clone$GT$5clone17h0123456789abcdefE"), "<alloc::vec::Vec<T> as core::clone::Clone>::clone");
        assert_eq!(demangle("memcpy"), "memcpy");
        assert_eq!(demangle("RNvNtNtCsdqObitDJyUX_10d2r_render13map_particles8cast113720extend_catalogue"), "d2r_render::map_particles::cast::extend_catalogue");
        // The tracer itself (the test binary has the system allocator, so feed it directly).
        MIN.store(1 << 20, Relaxed);
        sym::init();
        let p = 0x1000usize as *mut u8;
        on_alloc(p, 3 << 20);
        on_alloc(0x2000usize as *mut u8, 2 << 20);
        on_free(p);
        let st = STATE.lock().unwrap();
        let live: u64 = st.as_ref().unwrap().live.values().map(|x| x.1).sum();
        assert_eq!(live, 2 << 20);
        let s = st.as_ref().unwrap().sites.values().map(|s| s.bytes).sum::<u64>();
        assert_eq!(s, 5 << 20);
        drop(st);
        report(1.0);
    }
}
