// Include in client/critter_frames.rs to reuse the real host and DX12 readback.
#[test]
#[ignore = "DX12 headless, installed D2R_GAME_FILES and new D2R_PILLAR_FRAMES directory"]
fn loot_pillar_drop_pickup_frames() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(pillar_frames)
        .expect("world thread")
        .join()
        .expect("world thread panicked")
        .expect("loot pillar frames");
}

fn pillar_frames() -> Result<(), String> {
    use crate::ground_actors::{GroundItemHost, GroundItemInput, ground_key};
    const FX: &str =
        "data/hd/vfx/particles/overlays/object/horadric_light/FX_Horadric_Light.particles";
    let out = PathBuf::from(std::env::var_os("D2R_PILLAR_FRAMES").ok_or("set D2R_PILLAR_FRAMES")?);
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
            code: "gld",
            table: None,
            ground_hd: host.plan_to_act_hd(start),
            dropped: true,
            arrival: 1,
            gold: Some(500),
            origin_hd: None,
        };
        let absent = |h: &WorldScene| {
            let s = &h.scene.p_streamer;
            !s.casts
                .iter()
                .any(|fx| fx.report.program == FX && !fx.report.finished)
                && !s.instances.values().any(|i| i.key == FX)
        };
        let snapshot = |h: &WorldScene, name: &str| save(&grab, h.device(), &out.join(name));
        host.ground_item_actors(&[(key, item)]);
        GroundItemHost::loot_pillars(&mut host, &[key]);
        // The drop uses Instant, even with fixed dt. Capture before rendering,
        // decide which frame to keep from its actual post-render state.
        let mut airborne: Option<([f32; 3], u64)> = None;
        let deadline = Instant::now() + Duration::from_secs(45);
        let (anchor, serial) = loop {
            if Instant::now() >= deadline {
                return Err("no landing within 45 s".into());
            }
            grab.borrow_mut().want = true;
            host.frame(&mut present)?;
            let actors = host
                .scene
                .ground_item_actors
                .as_ref()
                .ok_or("no ground actors")?;
            let live_pillars = || {
                host.scene
                    .p_streamer
                    .casts
                    .iter()
                    .filter(|fx| fx.report.program == FX && !fx.report.finished)
            };
            if let Some((arrival, at)) = actors.landed_item(key) {
                snapshot(&host, "02-landing.png")?;
                let Some((flight_at, flight_serial)) = airborne else {
                    return Err("no observed fresh flight before landing".into());
                };
                if arrival != 1 || flight_at != at {
                    return Err("landing arrival or anchor diverged from flight destination".into());
                }
                let mut live = live_pillars();
                let fx = live.next().ok_or("no pillar at first landing")?;
                if live.next().is_some() || fx.report.origin != at || fx.serial() != flight_serial {
                    return Err("duplicate, restarted, or misplaced pillar at landing".into());
                }
                break (at, fx.serial());
            }
            if let Some((arrival, at)) = actors.destination_item(key) {
                if arrival != 1 {
                    return Err("unexpected flight arrival".into());
                }
                let mut live = live_pillars();
                let fx = live.next().ok_or("no pillar during visible drop flight")?;
                if live.next().is_some() || fx.report.origin != at {
                    return Err("duplicate or misplaced pillar during flight".into());
                }
                if let Some((first_at, first_serial)) = airborne {
                    if first_at != at || fx.serial() != first_serial {
                        return Err("pillar restarted or moved during flight".into());
                    }
                    grab.borrow_mut().pending.take();
                } else if host.ground_item_flights().contains(&(key, 1)) {
                    snapshot(&host, "01-flight.png")?;
                    airborne = Some((at, fx.serial()));
                } else {
                    grab.borrow_mut().pending.take();
                }
            } else {
                if !absent(&host) {
                    return Err("pillar before item destination resolved".into());
                }
                grab.borrow_mut().pending.take();
            }
        };
        // Let the ordinary landing gleam finish. Keep the same item and serial.
        frames(&mut host, &mut present, 24)?;
        grab.borrow_mut().want = true;
        host.frame(&mut present)?;
        snapshot(&host, "03-standing.png")?;
        let bounds = host
            .ground_item_bounds()
            .into_iter()
            .find(|r| r.0 == key)
            .ok_or("item off screen")?
            .1;
        let s = &host.scene.p_streamer;
        let fx = s
            .casts
            .iter()
            .find(|fx| fx.serial() == serial && !fx.report.finished)
            .ok_or("pillar ended early")?;
        let (at, records) = fx.probe();
        if at != anchor
            || records.is_empty()
            || !fx.report.errors.is_empty()
            || !s.instances.contains_key(&serial)
        {
            return Err(format!(
                "pillar missing render records at {anchor:?}: {:?}",
                fx.report.errors
            ));
        }
        println!(
            "loot pillar {serial} at {anchor:?}, item box {bounds:?}, {} live records",
            records.len()
        );
        let instance = &s.instances[&serial];
        for (record, ..) in &records {
            if instance.key != FX || !host.scene.p_gpu.has_prepared_record(&instance.key, *record) {
                return Err(format!(
                    "pillar {serial} key {} record {record} missing GPU preparation for {FX}",
                    instance.key
                ));
            }
        }
        // Keep selection unchanged. Pickup alone must remove the cast and draw instance.
        host.ground_item_actors(&[]);
        for name in ["04-pickup.png", "05-after.png"] {
            grab.borrow_mut().want = true;
            host.frame(&mut present)?;
            snapshot(&host, name)?;
            if !absent(&host) || host.ground_item_bounds().iter().any(|r| r.0 == key) {
                return Err(format!("{name}: stale item or pillar"));
            }
            frames(&mut host, &mut present, 4)?;
        }
        Ok(())
    })();
    let closed = host.close();
    result.and(closed)
}

// The test-only client resolve hook samples this on the world thread, not at
// readback completion. Other captures and every ordinary frame keep their clock.
std::thread_local! {
    static DROP_MOVIE_NOW: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

pub(super) fn drop_movie_now() -> Option<Instant> {
    DROP_MOVIE_NOW.with(|clock| clock.get())
}

#[test]
#[ignore = "installed DX12 under gpu_run, fresh absolute D2R_DROP_MOVIE directory"]
fn loot_glow_drop_movie() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(record_glow_drop)
        .expect("world thread")
        .join()
        .expect("world thread panicked")
        .expect("loot glow movie");
}

fn record_glow_drop() -> Result<(), String> {
    use crate::map_particles::{cast, castapi::castoverlay};
    let out = PathBuf::from(std::env::var_os("D2R_DROP_MOVIE").ok_or("set D2R_DROP_MOVIE")?);
    if !out.is_absolute() {
        return Err("require absolute D2R_DROP_MOVIE".into());
    }
    std::fs::create_dir(&out).map_err(|e| format!("fresh movie directory: {e}"))?;
    let files = d2r_assets::gamefiles::require();
    let asset = crate::world_frame::unit_overlay::OVERLAY_ASSETS.iter()
        .find(|a| a.id == 165 && a.name == "valkyriestart").ok_or("missing overlay 165")?;
    let json = cast::json_of(&|rel| files.read(rel).map_err(|e| e.to_string()), asset.definition)?;
    let (burst, _, _) = castoverlay::overlay_program(&json, asset.definition)?;
    let mut host = WorldScene::open(WorldOpenOptions {
        root: d2r_assets::casc::CascSource::locate_game(),
        extent: [1920, 1080],
        backend: "dx12".into(),
        seed: 688935003,
        level: "40".into(),
        difficulty: "0".into(),
    })?;
    let recorded = glow_sequence(&mut host, &out, &burst);
    let closed = host.close();
    recorded.and(closed)?;
    println!("DROP_MOVIE verified=180 fps=30 drop=30 pickup=150");
    Ok(())
}

fn glow_sequence(host: &mut WorldScene, out: &Path, burst: &str) -> Result<(), String> {
    use crate::ground_actors::{GroundItemHost, GroundItemInput, ground_key};
    use crate::map_particles::cast::CastFx;
    const PILLAR: &str =
        "data/hd/vfx/particles/overlays/object/horadric_light/FX_Horadric_Light.particles";
    const DROP: usize = 30;
    const PICKUP: usize = 150;
    const COUNT: usize = 180;
    let info = &host.scene.dev.info;
    if info.backend != wgpu::Backend::Dx12 || info.device_type == wgpu::DeviceType::Cpu {
        return Err("expected hardware DX12".into());
    }
    host.set_fixed_dt(Some(1. / 30.));
    host.install_monsters(&[], 16)?;
    let start = crate::world_host::generated::plan_start().ok_or("no plan start")?;
    let focus = host.plan_to_act_hd([start[0] + 5., start[1]]);
    host.set_focus(focus);
    host.set_local_hero(None);
    let grab = std::rc::Rc::new(std::cell::RefCell::new(Grab::default()));
    let mut present = present_into(grab.clone());

    // Load the installed Crystal Sword model and skin before the take. The
    // unselected, already-settled warmup key is never the recorded arrival.
    let warm = ground_key(1, 6).ok_or("warm key")?;
    let key = ground_key(2, 7).ok_or("drop key")?;
    let item = GroundItemInput {
        code: "crs", table: None, ground_hd: start, dropped: true, arrival: 1,
        gold: None, origin_hd: None,
    };
    let ground_hd = host.plan_to_act_hd(start);
    host.ground_item_actors(&[(warm, GroundItemInput {
        ground_hd, dropped: false, ..item
    })]);
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let frame = host.frame(&mut present)?;
        if frame.presented && host.resident()
            && host.ground_item_bounds().iter().any(|r| r.0 == warm)
            && CastFx::unit_overlay_ready(&host.scene.p_streamer.catalogue, 165)
        {
            break;
        }
        if Instant::now() >= deadline {
            return Err("waiting for resident terrain, sword or overlay 165".into());
        }
    }
    host.ground_item_actors(&[]);
    frames(host, &mut present, SETTLE)?;
    let mut arrival = None;
    let mut landing = None;
    let mut burst_ticks = 0;
    let mut last_withheld = [0; 2];
    let mut prepared = [None; 2];
    let mut previous: Option<u64> = None;
    let mut burst_ended = false;
    let epoch = Instant::now();
    for i in 0..COUNT {
        let now = epoch + Duration::from_secs_f64(i as f64 / 30.);
        if i == DROP {
            GroundItemHost::loot_pillars(host, &[key]);
            GroundItemHost::loot_arrivals(host, &[key]);
            // sync takes plan coordinates. Bypass only the host's act-to-plan
            // conversion and wall-clock stamp, using the exact resolve instant.
            host.scene.ground_item_actors.as_mut().ok_or("no ground actors")?
                .sync(&[(key, item)], now);
        } else if i == PICKUP {
            // Leave selection intact so loss of the actor itself must retire both effects.
            host.ground_item_actors(&[]);
        }
        grab.borrow_mut().want = true;
        let frame = {
            struct Restore(Option<Instant>);
            impl Drop for Restore {
                fn drop(&mut self) {
                    DROP_MOVIE_NOW.with(|clock| clock.set(self.0));
                }
            }
            let _restore = Restore(DROP_MOVIE_NOW.with(|clock| clock.replace(Some(now))));
            host.frame(&mut present)?
        };
        if !frame.presented || !host.resident() || previous.is_some_and(|p| frame.frame != p + 1)
            || host.local_hero.is_some() || host.hero_clip().is_some()
        {
            return Err(format!("invalid presentation or unexpected hero at {i}"));
        }
        previous = Some(frame.frame);
        if !grab.borrow().pending.as_ref().is_some_and(|(_, w, h, ..)| (*w, *h) == (1920, 1080)) {
            return Err(format!("missing native readback at {i}"));
        }
        let actors = host.scene.ground_item_actors.as_ref().ok_or("lost ground actors")?;
        let streamer = &host.scene.p_streamer;
        let burst_id = host.loot_pillars.burst_serial(key);
        let tracked_pillar = host.loot_pillars.pillar_serial(key);
        let landed = actors.landed_item(key);
        let present_item = (DROP..PICKUP).contains(&i);
        if actors.has_ground_item(key) != present_item
            || host.ground_item_bounds().iter().any(|r| r.0 == key) != present_item
        {
            return Err(format!("unexpected item presence at {i}"));
        }
        let relevant = |program: &str| program == PILLAR || program == burst;
        let live: Vec<_> = streamer.casts.iter()
            .filter(|fx| !fx.report.finished && relevant(&fx.report.program)).collect();
        let destination = actors.destination_item(key);
        if !present_item {
            if burst_id.is_some() || tracked_pillar.is_some() || landed.is_some()
                || destination.is_some() || !live.is_empty()
                || streamer.instances.values().any(|v| relevant(&v.key))
            {
                return Err(format!("effect outside item lifetime at {i}"));
            }
        } else {
            let (revision, anchor) = destination.ok_or("missing visible drop destination")?;
            let id = burst_id.ok_or("no early burst serial")?;
            let flying = actors.flights().contains(&(key, revision));
            let mut pillars = live.iter().filter(|fx| fx.report.program == PILLAR);
            let pillar = pillars.next().map(|fx| fx.serial());
            if pillars.next().is_some() {
                return Err(format!("duplicate pillar at {i}"));
            }
            let pillar_serial = pillar.ok_or_else(|| format!("missing live pillar at {i}"))?;
            if tracked_pillar != Some(pillar_serial)
                || revision != 1
                || !anchor.iter().all(|v| v.is_finite())
                || id == 0
                || pillar_serial == 0
                || pillar_serial == id
            {
                return Err(format!("invalid arrival at {i}"));
            }
            if i == DROP {
                arrival = Some((anchor, id, pillar_serial));
            }
            if arrival != Some((anchor, id, pillar_serial)) {
                return Err(format!("destination, burst serial, or pillar serial changed at {i}"));
            }
            if let Some(at) = landed {
                if flying || at != (revision, anchor) || i <= DROP
                    || prepared[0].is_none() || prepared[1].is_none()
                {
                    return Err(format!(
                        "landing before visible prepared pillar/burst or wrong anchor at {i}"
                    ));
                }
                if landing.is_none() {
                    println!("DROP_STAGE landing={i} pillar={pillar_serial} burst={id}");
                    landing = Some(i);
                }
            } else {
                if !flying || landing.is_some() {
                    return Err(format!("missing flight or unexpected airborne state at {i}"));
                }
                if i == DROP {
                    println!("DROP_STAGE flight=30 item=crs");
                    println!("DROP_STAGE airborne=30 pillar={pillar_serial} burst={id}");
                }
            }
            let mut seen_burst = false;
            for fx in &live {
                let slot = usize::from(fx.report.program == burst);
                let serial = fx.serial();
                if fx.report.origin != anchor || !fx.report.errors.is_empty()
                    || (slot == 1 && (serial != id || burst_ended || seen_burst
                        || fx.report.skill != "valkyriestart"))
                {
                    return Err(format!("unexpected effect at {i}: {:?}", fx.report.errors));
                }
                if slot == 1 {
                    seen_burst = true;
                    if flying && fx.report.live_ticks <= burst_ticks {
                        return Err(format!("airborne burst did not advance at {i}"));
                    }
                    burst_ticks = fx.report.live_ticks;
                }
                let (emitter, records) = fx.probe();
                let withheld = fx.report.degenerate_plane5_withheld
                    .checked_sub(last_withheld[slot]).ok_or("cast counters reset")?;
                last_withheld[slot] = fx.report.degenerate_plane5_withheld;
                let Some(instance) = streamer.instances.get(&serial) else {
                    if !records.is_empty() {
                        return Err(format!("missing live instance at {i}"));
                    }
                    continue;
                };
                if instance.key != fx.report.program || instance.serial != serial
                    || instance.world != crate::map_particles::translate(anchor)
                    || !emitter.iter().all(|v| v.is_finite())
                {
                    return Err(format!("unexpected effect transform at {i}"));
                }
                // Mirror cast::select's bounds predicate with this frame's combined matrix.
                let visible = crate::map_particles::visible(&instance.world_bounds,
                    &crate::map_particles::ident(), &host.view_projection);
                if prepared[slot].is_none() && visible && records.len() > withheld
                    && fx.report.drawn_max > 0 && records.iter().all(|(record, ..)| {
                        host.scene.p_gpu.has_prepared_record(&instance.key, *record)
                    })
                {
                    prepared[slot] = Some(i);
                    println!("DROP_TRACE frame={i} serial={serial} anchor={anchor:?} emitter={emitter:?} ticks={} records={} sword={:?}",
                        fx.report.live_ticks, records.len() - withheld, host.ground_bounds.iter().find(|r| r.0 == key));
                }
            }
            if !seen_burst {
                if prepared[1].is_none() || streamer.instances.values().any(|v| v.key == burst) {
                    return Err(format!("unobserved burst or stale instance at {i}"));
                }
                burst_ended = true;
            }
        }
        save(&grab, host.device(), &out.join(format!("drop-{i:04}.png")))?;
    }
    let [Some(p), Some(b)] = prepared else {
        return Err("missing prepared live records for pillar or burst".into());
    };
    let Some(land_frame) = landing else {
        return Err("drop never landed".into());
    };
    if p != b || p >= land_frame {
        return Err(format!(
            "pillar and burst did not become visible together during flight: prepared_pillar={p} prepared_burst={b} landing={land_frame}"
        ));
    }
    println!("DROP_STAGE prepared_pillar={p} prepared_burst={b}");
    println!("DROP_STAGE pickup=150 cleared=30");
    Ok(())
}
