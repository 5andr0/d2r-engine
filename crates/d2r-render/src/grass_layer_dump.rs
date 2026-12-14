//! Diagnostic read-back of a grass window's t36 terrain ring (layer and biome ids).
//!
//! Not a game shader and not a game behaviour: a host probe, off unless `D2R_GRASS_LAYER_DUMP`
//! names a directory. It answers which layer id the original grass placement CS reads at a world
//! point. The CS reads t36 with `ld` at `frc((p - CB10[3].zw) / 180) * CB10[13].x` and takes
//! `t36.z` (STATIC, wiki "Clutter placement" and the grass CS listing): layer = high nibble,
//! biome = low nibble of the 8-bit value.
//!
//! Per bound grass window (at most `D2R_GRASS_LAYER_DUMP_MAX`, default 16) it writes:
//! - `<key>.t36z.f32`: every second texel of t36 mip 0 (1152 x 1152 for the 2304 ring), the raw `z`
//!   channel as little-endian f32 exactly as `textureLoad` returns it (UNORM: id / 255);
//! - `<key>.json`: extent, step, the format, CB10 rows 3 and 47 (zw = ring origin, window origin) and
//!   row 13 x (the texel scale), so a script can map world xz to texels; CB10 rows 4..6 as u32 words
//!   (the ring cell skip mask: bit `row*18 + col` set = no grass or clutter in that 10-unit cell).
//!
//! The read-back runs once at window bind, on its own encoder, and maps on a worker thread.
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const WGSL: &str = "
@group(0) @binding(0) var t36: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> out: array<f32>;
@group(0) @binding(2) var<uniform> dims: vec4<u32>;
@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= dims.x || g.y >= dims.y) { return; }
    let v = textureLoad(t36, vec2<i32>(g.xy * dims.z), 0);
    out[g.y * dims.x + g.x] = v.z;
}
";

/// Every second texel.
const STEP: u32 = 2;

fn target() -> Option<PathBuf> {
    std::env::var_os("D2R_GRASS_LAYER_DUMP").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn row(cb10: &[u8], r: usize) -> [f32; 4] {
    let f = |at: usize| cb10.get(at..at + 4).map_or(f32::NAN, |b| f32::from_le_bytes(b.try_into().unwrap()));
    [f(r * 16), f(r * 16 + 4), f(r * 16 + 8), f(r * 16 + 12)]
}

/// Dumps `t36` of window `key` with its CB10 bytes `cb10` when the probe is on (see the module docs).
pub fn dump(device: &wgpu::Device, queue: &wgpu::Queue, key: &str, cb10: &[u8], t36: &wgpu::Texture) {
    static DONE: AtomicUsize = AtomicUsize::new(0);
    let Some(dir) = target() else { return };
    let max = std::env::var("D2R_GRASS_LAYER_DUMP_MAX").ok().and_then(|v| v.parse().ok()).unwrap_or(16usize);
    if DONE.fetch_add(1, Ordering::Relaxed) >= max {
        return;
    }
    let (w, h) = (t36.width() / STEP, t36.height() / STEP);
    let bytes = u64::from(w) * u64::from(h) * 4;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("grassref t36 dump"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("grassref t36 dump"),
        entries: &[
            wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
            wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: false }, has_dynamic_offset: false, min_binding_size: None }, count: None },
            wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
        ],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("grassref t36 dump"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
    let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("grassref t36 dump"), layout: Some(&pl), module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
    let out = device.create_buffer(&wgpu::BufferDescriptor { label: Some("grassref t36 dump out"), size: bytes, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let read = device.create_buffer(&wgpu::BufferDescriptor { label: Some("grassref t36 dump read"), size: bytes, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let dims = device.create_buffer(&wgpu::BufferDescriptor { label: Some("grassref t36 dump dims"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let d: Vec<u8> = [w, h, STEP, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
    queue.write_buffer(&dims, 0, &d);
    let view = t36.create_view(&wgpu::TextureViewDescriptor { base_mip_level: 0, mip_level_count: Some(1), dimension: Some(wgpu::TextureViewDimension::D2), ..Default::default() });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("grassref t36 dump"),
        layout: &layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 1, resource: out.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: dims.as_entire_binding() },
        ],
    });
    let mut e = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("grassref t36 dump") });
    {
        let mut p = e.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("grassref t36 dump"), timestamp_writes: None });
        p.set_pipeline(&pipe);
        p.set_bind_group(0, &group, &[]);
        p.dispatch_workgroups(w.div_ceil(16), h.div_ceil(16), 1);
    }
    e.copy_buffer_to_buffer(&out, 0, &read, 0, bytes);
    queue.submit([e.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r.is_ok());
    });
    let meta = serde_json::json!({
        "probe": "grassref t36 dump (HOST diagnostic, not a game pass)",
        "key": key,
        "format": format!("{:?}", t36.format()),
        "extent": [t36.width(), t36.height()],
        "step": STEP,
        "dump": [w, h],
        "cb10_row3": row(cb10, 3),
        "cb10_row13": row(cb10, 13),
        "cb10_row47": row(cb10, 47),
        "cb10_row1": row(cb10, 1),
        "cb10_rows4_6_u32": (4..7).flat_map(|r| (0..4).map(move |c| cb10.get(r * 16 + c * 4..r * 16 + c * 4 + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap())))).collect::<Vec<u32>>(),
    });
    let key = key.to_string();
    if let Err(e) = crate::host_jobs::Builder::new().name("grass layer readback".into()).spawn(move || {
        let ok = rx.recv_timeout(std::time::Duration::from_secs(120)).unwrap_or(false);
        if !ok { crate::host_jobs::record_failure("grass layer readback callback failed or timed out".into()); }
        let _ = std::fs::create_dir_all(&dir);
        if ok {
            if let Ok(v) = read.slice(..).get_mapped_range() {
                let _ = std::fs::write(dir.join(format!("{key}.t36z.f32")), &v[..]);
            }
        }
        let mut meta = meta;
        meta["readback_ok"] = serde_json::Value::Bool(ok);
        let _ = std::fs::write(dir.join(format!("{key}.json")), serde_json::to_vec_pretty(&meta).unwrap_or_default());
        println!("906 grassref t36 dump {key}: {}", if ok { "written" } else { "read-back failed" });
    }) { crate::host_jobs::record_failure(format!("grass layer readback worker refused: {e}")); }
}

#[cfg(test)]
mod tests {
    #[test]
    fn row_reads_little_endian_rows() {
        let mut b = vec![0u8; 48 * 16];
        b[3 * 16 + 8..3 * 16 + 12].copy_from_slice(&540f32.to_le_bytes());
        assert_eq!(super::row(&b, 3)[2], 540.0);
        assert!(super::row(&b, 60)[0].is_nan(), "past the end is NaN, not a panic");
    }
}
