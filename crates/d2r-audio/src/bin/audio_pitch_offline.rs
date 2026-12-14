//! Explicit retained diagnostic interpolation oracle. Never opens a device.
use d2r_audio::{
    catalog::ICE_BOLT_AUDITION,
    decode,
    prepare::{Clip, PitchPolicy},
    voice::*,
};
use std::{fs, path::PathBuf, sync::Arc};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 3 {
        return Err("usage: audio_pitch_offline EXTRACTED_ROOT AUDIO_ORACLES NEW_OUTPUT".into());
    }
    let data = PathBuf::from(&args[0]);
    let oracle = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[2]);
    if out.exists() {
        return Err("output already exists".into());
    }
    fs::create_dir_all(&out)?;
    let mut records = vec![];
    for cue in ICE_BOLT_AUDITION {
        let source = decode::decode(fs::read(data.join(cue.path))?, cue.sha256)?;
        let clip = Clip::prepare(
            source.clone(),
            cue.pitch_percent,
            PitchPolicy::RetainedHostLinear,
        )?;
        let mut mixer = Mixer::new(
            source.rate(),
            1,
            1.0,
            "explicit host monitor identity; retained diagnostic comparison",
        )?;
        let binding = Binding {
            session: "rust-pitch-offline".into(),
            emitter: format!("fixed-audition/{}", cue.id),
            actor: "supplied-static-fixture".into(),
            member_generation: 1,
            actor_generation: 1,
            tick: 0,
            publication: 1,
        };
        let guard = Guard {
            authority: Arc::new(Authority::default()),
            generation: 1,
        };
        let position = Position {
            frame: "host-static-fixture".into(),
            relative: [0.0; 3],
            listener: [0.0; 3],
            matrix: [1.0, 0.0, 0.0, 1.0],
        };
        mixer
            .start_prepared(
                clip.clone(),
                cue.diagnostic_gain(),
                binding,
                guard,
                position,
            )
            .map_err(|e| format!("{e:?}"))?;
        let mut output = vec![0.0; clip.frames() * 2];
        mixer.render_offline(&mut output)?;
        let start = mixer.poll().ok_or("missing start")?;
        let end = mixer.poll().ok_or("missing end")?;
        if start.kind != Kind::Started
            || end.kind != Kind::Ended(Reason::Natural)
            || end.cursor != clip.frames()
            || mixer.poll().is_some()
        {
            return Err("lifecycle mismatch".into());
        }
        let wave = fs::read(oracle.join(format!("macos/proof02/{}-audition.wav", cue.id)))?;
        let wave_sha = decode::hash(&wave);
        let expected = decode::decode(wave, &wave_sha)?;
        if expected.rate() != clip.rate()
            || expected.channels() != 2
            || output
                .iter()
                .map(|v| v.to_bits())
                .ne(expected.samples().iter().map(|v| v.to_bits()))
        {
            return Err(format!("{} retained full audition mismatch", cue.id).into());
        }
        let raw: Vec<u8> = output.iter().flat_map(|v| v.to_le_bytes()).collect();
        fs::write(out.join(format!("{}-diagnostic.f32", cue.id)), &raw)?;
        records.push(serde_json::json!({"cue":cue.id,"sourceSHA256":cue.sha256,"sourceFrames":source.frames(),"renderFrames":clip.frames(),"pitchPercent":cue.pitch_percent,"sourceSelectedVolume":cue.selected_volume,"diagnosticLinearChannelProduct":cue.diagnostic_channel_product,"diagnosticGain":cue.diagnostic_gain(),"hostMaster":1,"matrix":[1,0,0,1],"pcmSHA256":decode::hash(&raw),"retainedWaveSHA256":wave_sha,"byteExact":true,"events":["started","ended-natural"]}));
    }
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"status":"PASS","policy":"RetainedHostLinear","originalResamplerParity":false,"miniaudioResamplerParity":false,"fullOriginalRetained":true,"records":records,"deviceEnumerationCalls":0,"deviceOpenCalls":0,"devicePlayCalls":0,"runtimeSelectorPorted":false}),
        )?,
    )?;
    println!(
        "PASS5 full retained original audition streams; explicit host policy; zero device calls"
    );
    Ok(())
}
