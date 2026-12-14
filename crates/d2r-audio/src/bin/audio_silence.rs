//! sound: one real-device open/close with silence only (proves the WASAPI path of mix).
//! The mixer has no voices, so every buffer the device asks for is zeros. Prints one JSON line.
#[cfg(feature = "device")]
fn main() {
    use d2r_audio::mix::{Mixer, Output};
    use std::sync::{Arc, Mutex, atomic::Ordering};
    let run = || -> Result<serde_json::Value, String> {
        let (device, config, name) = Output::probe()?;
        let mixer = Arc::new(Mutex::new(Mixer::new(config.sample_rate, [4, 40])));
        let t = std::time::Instant::now();
        let mut out = Output::open(device, config, name, mixer.clone())?;
        std::thread::sleep(std::time::Duration::from_millis(500));
        let callbacks = out.callbacks.load(Ordering::Relaxed);
        out.close();
        let m = mixer.lock().map_err(|_| "mixer poisoned")?;
        Ok(serde_json::json!({
            "device": out.name, "rate": out.rate, "channels": out.channels, "openMs": t.elapsed().as_millis() as u64,
            "callbacks": callbacks, "errors": out.errors.load(Ordering::Relaxed), "renderedFrames": m.stats.rendered_frames,
            "voicesStarted": m.stats.started, "clippedSamples": m.stats.clipped_samples, "silenceOnly": m.stats.started == 0,
        }))
    };
    match run() {
        Ok(v) => println!("{v}"),
        Err(e) => {
            println!("{}", serde_json::json!({"error": e}));
            std::process::exit(1);
        }
    }
}
#[cfg(not(feature = "device"))]
fn main() {
    eprintln!("audio_silence needs the `device` feature");
    std::process::exit(2);
}
