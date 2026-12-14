//! sampler_index_buffer: the patched wgpu-hal DX12 backend keeps one sampler index buffer per distinct
//! sampler index list (refcounted by the bind groups that use it, freed with the last one)
//! instead of one 4-byte-per-sampler placed buffer per bind group. Counted from the allocator
//! report labels "(Internal Sampler Index Buffer…)". `D2R_SAMPLER_TABLE_SHARE=0` restores one
//! buffer per bind group. D3D12 WARP device (CPU) only.
#![cfg(feature = "gpu")]

use std::sync::Arc;

fn block<F: std::future::Future>(f: F) -> F::Output {
    struct Wake(std::thread::Thread);
    impl std::task::Wake for Wake {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::task::Waker::from(Arc::new(Wake(std::thread::current())));
    let mut cx = std::task::Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::park_timeout(std::time::Duration::from_millis(5));
    }
}

fn warp_device() -> wgpu::Device {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::DX12;
    desc.flags = wgpu::InstanceFlags::empty();
    let instance = wgpu::Instance::new(desc);
    let adapter = block(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        force_fallback_adapter: true,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .unwrap();
    assert_eq!(adapter.get_info().device_type, wgpu::DeviceType::Cpu, "WARP only");
    block(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap().0
}

/// Sampler index buffers alive on `device` (allocator report labels).
fn tables(device: &wgpu::Device) -> usize {
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let report = device.generate_allocator_report().expect("allocator report");
    report.allocations.iter().filter(|a| a.name.contains("Internal Sampler Index Buffer")).count()
}

struct Groups {
    a: Vec<wgpu::BindGroup>,
    #[allow(dead_code)] // held only to keep the list-B groups alive
    b: Vec<wgpu::BindGroup>,
    ab: Vec<wgpu::BindGroup>,
}

/// 10 groups naming sampler A, 5 naming B, 3 naming (A, B) - three distinct lists.
fn make_groups(device: &wgpu::Device) -> Groups {
    let sampler = |f| device.create_sampler(&wgpu::SamplerDescriptor { label: Some("sampler_index_buffer"), mag_filter: f, ..Default::default() });
    let (sa, sb) = (sampler(wgpu::FilterMode::Nearest), sampler(wgpu::FilterMode::Linear));
    let entry = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    };
    let one = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("sib one"), entries: &[entry(0)] });
    let two = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("sib two"), entries: &[entry(0), entry(1)] });
    let group = |layout: &wgpu::BindGroupLayout, samplers: &[&wgpu::Sampler]| {
        let entries: Vec<_> = samplers
            .iter()
            .enumerate()
            .map(|(i, s)| wgpu::BindGroupEntry { binding: i as u32, resource: wgpu::BindingResource::Sampler(s) })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sib group"), layout, entries: &entries })
    };
    Groups {
        a: (0..10).map(|_| group(&one, &[&sa])).collect(),
        b: (0..5).map(|_| group(&one, &[&sb])).collect(),
        ab: (0..3).map(|_| group(&two, &[&sa, &sb])).collect(),
    }
}

#[test]
#[ignore = "D3D12 WARP device (CPU)"]
fn sib_sampler_index_buffers_shared_and_freed_with_the_last_group() {
    // Shared (default): one buffer per distinct list, freed with the last group using it.
    unsafe { std::env::remove_var("D2R_SAMPLER_TABLE_SHARE") };
    let device = warp_device();
    let base = tables(&device);
    let mut g = make_groups(&device);
    assert_eq!(tables(&device) - base, 3, "three distinct sampler index lists");
    g.a.truncate(1);
    assert_eq!(tables(&device) - base, 3, "list A still has one group");
    g.a.clear();
    assert_eq!(tables(&device) - base, 2, "list A freed with its last group");
    g.ab.clear();
    assert_eq!(tables(&device) - base, 1, "list (A, B) freed");
    // A new group with list A after the free creates the buffer again.
    let again = make_groups(&device);
    assert_eq!(tables(&device) - base, 3, "B shared with the earlier groups, A and (A, B) created again");
    drop((g, again));
    assert_eq!(tables(&device), base, "all freed");
    drop(device);

    // Off switch: one buffer per bind group, as upstream.
    unsafe { std::env::set_var("D2R_SAMPLER_TABLE_SHARE", "0") };
    let device = warp_device();
    unsafe { std::env::remove_var("D2R_SAMPLER_TABLE_SHARE") };
    let base = tables(&device);
    let g = make_groups(&device);
    assert_eq!(tables(&device) - base, 18, "one buffer per bind group");
    drop(g);
    assert_eq!(tables(&device), base, "all freed");
}
