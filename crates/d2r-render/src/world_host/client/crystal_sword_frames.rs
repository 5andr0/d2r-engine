// Include in client/critter_frames.rs to reuse the real host and DX12 readback.
#[test]
#[ignore = "DX12 headless, installed D2R_GAME_FILES and new D2R_CRYSTAL_SWORD_FRAMES directory"]
fn settled_crystal_sword_glass_pixels() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(crystal_sword_frames)
        .expect("world thread")
        .join()
        .expect("world thread panicked")
        .expect("Crystal Sword frames");
}

fn crystal_sword_frames() -> Result<(), String> {
    use crate::ground_actors::{GroundItemHost, GroundItemInput, ground_key};
    let out = PathBuf::from(std::env::var_os("D2R_CRYSTAL_SWORD_FRAMES").ok_or("set D2R_CRYSTAL_SWORD_FRAMES")?);
    std::fs::create_dir(&out)
        .map_err(|e| format!("new output directory {}: {e}", out.display()))?;
    d2r_assets::gamefiles::require();
    let mut host = WorldScene::open(WorldOpenOptions {
        root: d2r_assets::casc::CascSource::locate_game(),
        extent: [1920, 1080],
        backend: "dx12".into(),
        seed: 688935003,
        level: "40".into(),
        difficulty: "0".into(),
    })?;
    let result = (|| -> Result<(), String> {
        host.set_fixed_dt(Some(DT));
        host.install_monsters(&[], 16)?;
        let start = crate::world_host::generated::plan_start().ok_or("no plan start")?;
        place(&mut host, [start[0] + 5., start[1]]);
        let grab = std::rc::Rc::new(std::cell::RefCell::new(Grab::default()));
        let mut present = present_into(grab.clone());
        let deadline = Instant::now() + Duration::from_secs(90);
        host.frame(&mut present)?;
        while !host.resident() {
            if Instant::now() >= deadline {
                return Err("world residency timeout".into());
            }
            host.frame(&mut present)?;
        }
        frames(&mut host, &mut present, SETTLE)?;
        let key = ground_key(1, 7).unwrap();
        let item = GroundItemInput {
            code: "crs",
            table: None,
            ground_hd: host.plan_to_act_hd(start),
            dropped: false,
            arrival: 1,
            gold: None,
            origin_hd: None,
        };

        host.ground_item_actors(&[(key, item)]);
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            host.frame(&mut present)?;
            let landed = host.scene.ground_item_actors.as_ref().and_then(|a| a.landed_item(key));
            if landed.is_some() && host.scene.glass.pass.is_some() {
                break;
            }
            if Instant::now() >= deadline {
                return Err("settled Crystal Sword or glass pass unavailable".into());
            }
        }
        frames(&mut host, &mut present, 25)?;
        grab.borrow_mut().want = true;
        host.frame(&mut present)?;
        save(&grab, host.device(), &out.join("crystal-sword.png"))?;
        let bounds = |h: &WorldScene| {
            h.ground_item_bounds().into_iter().find(|r| r.0 == key).map(|r| r.1)
        };
        bounds(&host).ok_or("settled sword is off screen")?;
        host.scene.glass.blade_probe = Some(Default::default());
        host.frame(&mut present)?;
        let (buffer, w, h, bytes) = host.scene.glass.blade_probe.take()
            .and_then(|p| p.samples).ok_or("missing blade-only glass samples")?;
        let [x, y, width, height] = bounds(&host).ok_or("lost settled sword")?;
        if (w, h) != (1920, 1080) {
            return Err(format!("non-native glass target: {w}x{h}"));
        }
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            host.device().poll(wgpu::PollType::Poll).map_err(|e| e.to_string())?;
            match rx.try_recv() {
                Ok(r) => {
                    r.map_err(|e| e.to_string())?;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => return Err(format!("glass readback: {e}")),
            }
        }
        let data = slice.get_mapped_range().map_err(|e| e.to_string())?;
        let (before, after) = data.split_at(data.len() / 2);
        let stride = before.len() / h as usize;
        let rgb = bytes.min(6); // Ignore the alpha channel of RGBA16F.
        let mut changed = 0;
        for j in (y.floor() as u32)..((y + height).ceil() as u32).min(h) {
            for i in (x.floor() as u32)..((x + width).ceil() as u32).min(w) {
                let k = j as usize * stride + i as usize * bytes;
                if before[k..k + rgb] != after[k..k + rgb] {
                    changed += 1;
                }
            }
        }
        drop(data);
        buffer.unmap();
        println!("Crystal Sword at {x},{y} {width}x{height}: {changed} glass RGB pixels");
        if changed == 0 {
            return Err("blade changed no HDR colour pixels inside the settled item bounds".into());
        }
        Ok(())
    })();
    let closed = host.close();
    result.and(closed)
}
