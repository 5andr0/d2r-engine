//! Diagnostic read-back of Clutter placement records.
//!
//! Not a game pass: a host probe, off unless `D2R_CLUTREC` names a directory. It answers where
//! the original `clutter_placement_c` placed each model (absolute world x, y, z per record), so a
//! script can plot the spawn points over the t36 layer map (`grass_layer_dump`) and project
//! them with the frame's view x projection.
//!
//! From placement call `D2R_CLUTREC_AT` (default 300) it copies u0 (records, 5184 per type)
//! and u1 (one u32 counter per type) of `D2R_CLUTREC_MAX` (default 24) consecutive placements
//! and writes `<n>.u0` / `<n>.u1` once mapped (16 placement calls later). `types.json` lists the
//! table's type names (record block = type index).
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

const LAG: u64 = 16;

fn target() -> Option<&'static PathBuf> {
    static T: OnceLock<Option<PathBuf>> = OnceLock::new();
    T.get_or_init(|| std::env::var_os("D2R_CLUTREC").filter(|v| !v.is_empty()).map(PathBuf::from)).as_ref()
}
fn num(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(d)
}

struct Read {
    place: u64,
    u0: wgpu::Buffer,
    u1: wgpu::Buffer,
    state: Arc<AtomicU8>,
}
static DEVICE: OnceLock<wgpu::Device> = OnceLock::new();
static N: AtomicU64 = AtomicU64::new(0);
static READS: Mutex<Vec<Read>> = Mutex::new(Vec::new());

/// Whether the probe is on (the records buffer then also carries COPY_SRC).
pub fn on() -> bool {
    target().is_some()
}

/// At domain creation: keeps the device and writes the type names.
pub fn domain(device: &wgpu::Device, biome: &str, types: &[String]) {
    let Some(dir) = target() else { return };
    let _ = DEVICE.set(device.clone());
    let _ = std::fs::create_dir_all(dir);
    let v = serde_json::json!({"probe": "Clutter record dump (host diagnostic)", "biome": biome, "types": types, "records_per_type": d2r_map::clutter_table::RECORDS_PER_TYPE, "stride": crate::clutter_translate::RECORD_STRIDE});
    let _ = std::fs::write(dir.join(format!("types-{}.json", biome.replace(['/', '\\'], "_"))), serde_json::to_vec_pretty(&v).unwrap_or_default());
}

/// After a placement dispatch was recorded into `encoder`.
pub fn place(encoder: &mut wgpu::CommandEncoder, w: &crate::map_clutter::ClutterWindow) {
    let Some(dir) = target() else { return };
    let Some(device) = DEVICE.get() else { return };
    let n = N.fetch_add(1, Relaxed);
    let Ok(mut reads) = READS.lock() else { return };
    for r in reads.iter_mut() {
        match r.state.load(Relaxed) {
            0 if n >= r.place + LAG => {
                r.state.store(1, Relaxed);
                let (s0, s1) = (r.state.clone(), r.state.clone());
                r.u0.map_async(wgpu::MapMode::Read, .., move |res| {
                    if res.is_ok() { s0.fetch_add(2, Relaxed); } else { s0.store(9, Relaxed); }
                });
                r.u1.map_async(wgpu::MapMode::Read, .., move |res| {
                    if res.is_ok() { s1.fetch_add(2, Relaxed); } else { s1.store(9, Relaxed); }
                });
            }
            5 => {
                if let (Ok(a), Ok(b)) = (r.u0.slice(..).get_mapped_range(), r.u1.slice(..).get_mapped_range()) {
                    let _ = std::fs::write(dir.join(format!("{}.u0", r.place)), &a[..]);
                    let _ = std::fs::write(dir.join(format!("{}.u1", r.place)), &b[..]);
                }
                r.u0.unmap();
                r.u1.unmap();
                println!("906 clutrec placement {} written", r.place);
                r.state.store(10, Relaxed);
            }
            s if s == 9 || (s > 5 && s < 10) => {
                println!("906 clutrec placement {}: map failed", r.place);
                r.state.store(10, Relaxed);
            }
            _ => {}
        }
    }
    reads.retain(|r| r.state.load(Relaxed) != 10);
    let at = num("D2R_CLUTREC_AT", 300);
    let max = num("D2R_CLUTREC_MAX", 24);
    if n >= at && n < at + max {
        let mk = |size: u64, label: &str| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let u0 = mk(w.records.size(), "clutrec u0");
        let u1 = mk(w.counter.size(), "clutrec u1");
        encoder.copy_buffer_to_buffer(&w.records, 0, &u0, 0, w.records.size());
        encoder.copy_buffer_to_buffer(&w.counter, 0, &u1, 0, w.counter.size());
        reads.push(Read { place: n, u0, u1, state: Default::default() });
    }
}
