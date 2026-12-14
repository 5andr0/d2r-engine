//! idle: the idle trim on a D3D12 WARP device (CPU). Ignored by default (needs the WARP
//! adapter): `cargo test -p d2r-render --features map-viewer --lib idle -- --ignored`.
use super::*;

struct Healthy;
unsafe impl DeviceHealth for Healthy {
    fn check(&self) -> Result<()> {
        Ok(())
    }
}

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
        std::thread::park_timeout(Duration::from_millis(5));
    }
}

fn warp() -> (wgpu::Device, wgpu::Queue) {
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
    block(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap()
}

fn limits() -> Limits {
    Limits { destination_bytes: 1 << 30, staging_bytes: 64 << 20, resources: 64, windows: 4, chunk_bytes: 4 << 20, batch_copies: 4, copy_estimate_ns: 1000 }
}

#[test]
#[ignore = "D3D12 WARP device (CPU)"]
fn idle_trim_empties_the_pool_and_wholly_free_arena_chunks_once_per_idle_stretch() {
    let (device, queue) = warp();
    let up = unsafe { UploadQueue::new(device.clone(), queue, 1, Arc::new(Healthy), limits()) }.unwrap();
    let s = &up.store;
    let usage = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
    // One chunk in use (two ranges) and one wholly free prewarmed chunk (keep 2, as prewarm_buffers sets it).
    let (a, b) = (s.arena_range(usage, 1024).unwrap(), s.arena_range(usage, 1024).unwrap());
    {
        let mut arenas = s.arenas.lock().unwrap();
        let x = &mut arenas[0];
        let bytes = x.chunk_bytes;
        x.chunks.push(ArenaChunk::new(&s.device, usage, bytes));
        x.keep = 2;
    }
    // Two retired buffers in the pool.
    for _ in 0..2 {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("idle pooled"), size: 4096, usage, mapped_at_creation: false });
        s.pool_return(Raw::Buffer(BufferRange { buffer, offset: 0, size: 4096, arena: false }));
    }
    assert_eq!(up.pool_stats()[0], 2);
    assert_eq!(up.arena_stats()[0], 2);

    // Idle shorter than IDLE_TRIM_S: nothing; a pending upload resets the stretch.
    assert!(up.idle_tick(true).is_none());
    assert!(up.idle_tick(false).is_none());
    assert!(up.idle_tick(true).is_none());
    std::thread::sleep(idle_trim_after() + Duration::from_millis(100));
    let t = up.idle_tick(true).expect("trim after the idle time");
    assert_eq!((t["pool_entries"].as_u64(), t["pool_bytes"].as_u64()), (Some(2), Some(8192)));
    assert_eq!(t["arena_chunks"].as_u64(), Some(1), "the wholly free prewarmed chunk; the used chunk stays");
    assert_eq!((up.pool_stats()[0], up.arena_stats()[0]), (0, 1));
    assert!(up.idle_tick(true).is_none(), "once per idle stretch");

    // The used chunk becomes wholly free: free() keeps one wholly free chunk; the next trim releases it.
    s.free_range(&a, false);
    s.free_range(&b, false);
    assert_eq!(up.arena_stats()[0], 1);
    let t = up.trim_idle(true, true);
    assert_eq!((t["arena_chunks"].as_u64(), up.arena_stats()[0]), (Some(1), 0));

    // Switches off: nothing released.
    let _c = s.arena_range(usage, 1024).unwrap();
    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("idle pooled"), size: 4096, usage, mapped_at_creation: false });
    s.pool_return(Raw::Buffer(BufferRange { buffer, offset: 0, size: 4096, arena: false }));
    let t = up.trim_idle(false, false);
    assert_eq!((t["pool_entries"].as_u64(), t["arena_chunks"].as_u64()), (Some(0), Some(0)));
    assert_eq!((up.pool_stats()[0], up.arena_stats()[0]), (1, 1));
}

#[test]
#[ignore = "D3D12 WARP device (CPU)"]
fn idle_pressure_reclaims_delayed_returns_without_reclaiming_shared_live_ranges() {
    let (device, queue) = warp();
    let up = unsafe { UploadQueue::new(device.clone(), queue, 1, Arc::new(Healthy), limits()) }.unwrap();
    let store = &up.store;
    let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
    let window = store.next.fetch_add(1, Ordering::AcqRel);
    let asset = |range: BufferRange, owner| Arc::new(Asset {
        owner_epoch: UploadOwner::default(),
        key: Key::Texture(format!("test-window-{owner}")),
        raw: Mutex::new(Some(Raw::Buffer(range))), charge: Mutex::new(None),
        store: store.clone(), owner, ready: AtomicBool::new(true),
        cancelled: AtomicBool::new(false), outstanding: AtomicUsize::new(0),
        queued_all: AtomicBool::new(true), resident: None,
    });
    let dedicated = || BufferRange {
        buffer: device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pressure reclaim"), size: 4096, usage, mapped_at_creation: false,
        }), offset: 0, size: 4096, arena: false,
    };
    let wait = |condition: &dyn Fn()->bool| {
        let start=std::time::Instant::now();
        while !condition() {
            assert!(start.elapsed()<Duration::from_secs(8), "upload worker retirement timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let first = asset(store.arena_range(usage, 1024).unwrap(), window);
    let old_dedicated = asset(dedicated(), window);
    let shared = first.clone();
    store.pool_return(Raw::Buffer(dedicated()));
    up.reclaim_under_pressure();
    wait(&|| up.pool_stats()[0] == 0);
    let next = store.next.fetch_add(1, Ordering::AcqRel);
    let later = asset(store.arena_range(usage, 1024).unwrap(), next);
    drop(first);
    drop(old_dedicated);
    assert!(shared.raw.lock().unwrap().is_some(), "foreground lease stays valid");
    drop(shared);
    drop(asset(dedicated(), next));
    wait(&|| up.pool_stats()[0] == 1);
    assert_eq!(up.arena_stats()[0], 1, "newer live span keeps its chunk");
    drop(later);
    wait(&|| up.arena_stats()[0] == 0);
    assert_eq!(up.pool_stats()[0], 1, "only the later window can repopulate the pool");
}
