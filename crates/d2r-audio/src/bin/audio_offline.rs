//! Opt-in external fixture verification. No device module is linked.
use d2r_audio::{
    catalog::{ELM, ICE_BOLT_AUDITION},
    decode,
    voice::*,
};
use std::{fs, path::PathBuf, sync::Arc};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 3 {
        return Err(
            "usage: audio_offline EXTRACTED_ROOT RETAINED_AUDIO_ROOT NEW_OUTPUT_DIR".into(),
        );
    }
    let data = PathBuf::from(&args[0]);
    let oracle = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[2]);
    if out.exists() {
        return Err("output already exists; preserve previous evidence".into());
    }
    fs::create_dir_all(&out)?;
    let mut records = vec![];
    for cue in ICE_BOLT_AUDITION {
        let source = decode::decode(fs::read(data.join(cue.path))?, cue.sha256)?;
        let reference =
            fs::read(oracle.join(format!("macos/proof02/{}-reference.f32", cue.id)))?;
        let raw: Vec<u8> = source
            .samples()
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        if raw != reference {
            return Err(format!("{} source PCM differs from retained oracle", cue.id).into());
        }
        let old_wave = fs::read(oracle.join(format!("macos/proof02/{}-original.wav", cue.id)))?;
        let decoded_wave = decode::decode(old_wave.clone(), &decode::hash(&old_wave))?;
        if source.samples() != decoded_wave.samples() {
            return Err("PCM WAVE decoding differs".into());
        }
        fs::write(out.join(format!("{}-decoded.f32", cue.id)), &raw)?;
        records.push(serde_json::json!({"cue":cue.id,"sourceSHA256":cue.sha256,"pcmSHA256":decode::hash(&raw),"frames":source.frames(),"rate":source.rate(),"channels":source.channels(),"retainedExact":true,"waveExact":true,"pitchPercentPreservedNotRendered":cue.pitch_percent,"selectedVolume":cue.selected_volume,"diagnosticChannelProduct":cue.diagnostic_channel_product}));
    }
    let elm = decode::decode(fs::read(data.join(ELM.path))?, ELM.sha256)?;
    let mut mixer = Mixer::new(elm.rate(), 1, 1.0, "explicit offline HOST identity fixture")?;
    let guard = Guard {
        authority: Arc::new(Authority::default()),
        generation: 1,
    };
    let binding = Binding {
        session: "offline-rust".into(),
        emitter: "actual-elm-static-fixture".into(),
        actor: "explicit-static-listener".into(),
        member_generation: 1,
        actor_generation: 1,
        tick: 0,
        publication: 1,
    };
    let position = Position {
        frame: "static-fixture-not-map".into(),
        relative: [0.0; 3],
        listener: [0.0; 3],
        matrix: [1.0, 0.0, 0.0, 1.0],
    };
    let voice = mixer
        .start(elm.clone(), 100, 14.0f32 / 255.0, binding, guard, position)
        .map_err(|e| format!("start {e:?}"))?;
    let mut output = vec![0.0; elm.frames() * 2];
    mixer.render_offline(&mut output)?;
    let first = mixer.poll().ok_or("missing start")?;
    let last = mixer.poll().ok_or("missing end")?;
    if first.voice != voice
        || first.kind != Kind::Started
        || last.kind != Kind::Ended(Reason::Natural)
        || last.cursor != 418950
        || mixer.poll().is_some()
    {
        return Err("native event endpoint parity failed".into());
    }
    let native_receipt = fs::read(oracle.join("standalone/device01/receipt.json"))?;
    if decode::hash(&native_receipt)
        != "15ab41283ce8707f393c083e7f0044650743018d53852b6503973ce22be783b4"
    {
        return Err("retained native event oracle hash changed".into());
    }
    let native: serde_json::Value = serde_json::from_slice(&native_receipt)?;
    if native["startedEvents"] != 1
        || native["naturalEndEvents"] != 1
        || native["failureEvents"] != 0
        || native["lastRenderCursor"] != last.cursor
        || native["events"][0]["renderCursor"] != first.cursor
    {
        return Err("retained actual callback event endpoint differs".into());
    }
    let wave = fs::read(oracle.join("portable/elm-offline-final.wav"))?;
    let expected = decode::decode(wave.clone(), &decode::hash(&wave))?;
    if output
        .iter()
        .map(|v| v.to_bits())
        .ne(expected.samples().iter().map(|v| v.to_bits()))
    {
        return Err("elm output differs from frozen full stream".into());
    }
    let raw: Vec<u8> = output.iter().flat_map(|v| v.to_le_bytes()).collect();
    fs::write(out.join("elm-offline.f32"), &raw)?;
    mixer.close();
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"status":"PASS","iceBolt":records,"elmFrames":elm.frames(),"elmPCMExact":true,"retainedEventEndpointExact":true,"nativeEventOracleSHA256":decode::hash(&native_receipt),"elmOutputSHA256":decode::hash(&raw),"events":["started","ended-natural"],"startCursor":first.cursor,"endCursor":last.cursor,"deviceCalls":0,"originalSpatialDSP":false,"originalAmbientAdmission":false,"runtimeSourceSelectionRNGPorted":false,"MacCompiled":false,"nonunityPitchRendererSupported":false}),
        )?,
    )?;
    println!(
        "PASS five original IceBolt FLAC/WAVE streams + full elm PCM/event parity; no device"
    );
    Ok(())
}
