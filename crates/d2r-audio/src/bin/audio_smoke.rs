//! Local original-file smoke CLI. Playback is an explicit opt-in subcommand.
use d2r_audio::{
    catalog::{ELM, ICE_BOLT_AUDITION},
    decode,
    notice::LifecycleNotice,
    prepare::{Clip, PitchPolicy},
    stream::SharedMixer,
    voice::*,
};
#[cfg(feature = "device")]
use std::time::{Duration, Instant};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
type AnyError = Box<dyn std::error::Error>;
fn require(ok: bool, why: &str) -> Result<(), AnyError> {
    if ok {
        Ok(())
    } else {
        Err(why.into())
    }
}
#[derive(Debug, PartialEq)]
enum Mode {
    Inspect,
    Decode,
    Play,
}
struct Options {
    mode: Mode,
    file: PathBuf,
    out: PathBuf,
    profile: String,
    sha: String,
    pitch: u32,
    gain: f32,
    gain_origin: String,
    volume: Option<u8>,
    channel: Option<f64>,
    policy: Option<PitchPolicy>,
    master: Option<f32>,
    matrix: Option<[f32; 4]>,
    identity_stereo: bool,
    max_seconds: Option<f64>,
    drain_ms: Option<u64>,
}
fn parse(args: Vec<OsString>) -> Result<Options, AnyError> {
    let mode = match args.first().and_then(|s| s.to_str()) {
        Some("inspect") => Mode::Inspect,
        Some("decode") => Mode::Decode,
        Some("play") => Mode::Play,
        _ => return Err("explicit inspect|decode|play subcommand required".into()),
    };
    let mut fields = BTreeMap::new();
    let mut allow = false;
    let mut i = 1;
    while i < args.len() {
        let k = args[i].to_str().ok_or("invalid option name")?.to_owned();
        i += 1;
        if k == "--allow-playback" {
            require(!allow, "duplicate playback opt-in")?;
            allow = true;
            continue;
        }
        require(
            [
                "--file",
                "--output",
                "--profile",
                "--sha256",
                "--source-gain",
                "--pitch-percent",
                "--gain-provenance",
                "--pitch-policy",
                "--host-master",
                "--host-matrix",
                "--max-seconds",
                "--drain-ms",
            ]
            .contains(&k.as_str()),
            "unknown option",
        )?;
        let value = args.get(i).ok_or("missing option value")?.clone();
        i += 1;
        require(fields.insert(k, value).is_none(), "duplicate option")?;
    }
    let text = |key: &str| -> Result<String, AnyError> {
        Ok(fields
            .get(key)
            .ok_or_else(|| format!("missing {key}"))?
            .to_str()
            .ok_or("option requires UTF-8 text")?
            .into())
    };
    let file = PathBuf::from(fields.get("--file").ok_or("--file required")?);
    let out = PathBuf::from(fields.get("--output").ok_or("fresh --output required")?);
    let (profile, sha, pitch, gain, gain_origin, volume, channel) = if fields
        .contains_key("--profile")
    {
        for key in [
            "--sha256",
            "--source-gain",
            "--pitch-percent",
            "--gain-provenance",
        ] {
            require(
                !fields.contains_key(key),
                "profile conflicts with caller-supplied source controls",
            )?;
        }
        let id = text("--profile")?;
        let cue = ICE_BOLT_AUDITION
            .iter()
            .chain(std::iter::once(&ELM))
            .find(|c| c.id == id)
            .ok_or("unknown audited profile")?;
        (
            id,
            cue.sha256.into(),
            cue.pitch_percent,
            cue.diagnostic_gain(),
            if cue.id == ELM.id {
                "proved initial14/255; no sustained global chain".into()
            } else {
                "retained source volume times qualified diagnostic linear channel product; no full channel DSP".into()
            },
            Some(cue.selected_volume),
            Some(cue.diagnostic_channel_product),
        )
    } else {
        (
            "caller-supplied-original-file".into(),
            text("--sha256")?,
            text("--pitch-percent")?.parse()?,
            text("--source-gain")?.parse()?,
            text("--gain-provenance")?,
            None,
            None,
        )
    };
    require(
        sha.len() == 64
            && sha
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
        "lowercase SHA256 required",
    )?;
    require(
        (25..=400).contains(&pitch) && gain.is_finite() && (0.0..=4.0).contains(&gain),
        "bounded source pitch/gain required",
    )?;
    require(
        !gain_origin.is_empty()
            && gain_origin.len() <= 1024
            && !gain_origin.chars().any(char::is_control),
        "explicit gain provenance required",
    )?;
    let (mut policy, mut master, mut matrix) = (None, None, None);
    let mut identity_stereo = false;
    if mode != Mode::Inspect {
        policy = Some(match text("--pitch-policy")?.as_str() {
            "exact" => PitchPolicy::ExactRateOnly,
            "retained" => PitchPolicy::RetainedHostLinear,
            _ => return Err("explicit exact|retained pitch policy required".into()),
        });
        let m: f32 = text("--host-master")?.parse()?;
        require(
            m.is_finite() && (0.0..=1.0).contains(&m),
            "explicit host master0..1 required",
        )?;
        master = Some(m);
        let v = text("--host-matrix")?;
        let a = if v == "identity-stereo" {
            identity_stereo = true;
            [1.0, 0.0, 0.0, 1.0]
        } else {
            let v = v
                .split(',')
                .map(str::parse::<f32>)
                .collect::<Result<Vec<_>, _>>()?;
            require(
                v.len() == 4,
                "matrix requires four source-major coefficients",
            )?;
            [v[0], v[1], v[2], v[3]]
        };
        require(
            a.iter().all(|x| x.is_finite() && x.abs() <= 4.0),
            "finite bounded host matrix required",
        )?;
        matrix = Some(a);
    } else {
        for key in ["--pitch-policy", "--host-master", "--host-matrix"] {
            require(
                !fields.contains_key(key),
                "inspect does not apply playback controls",
            )?;
        }
    }
    let (mut max_seconds, mut drain_ms) = (None, None);
    if mode == Mode::Play {
        require(allow, "play requires explicit --allow-playback")?;
        let max: f64 = text("--max-seconds")?.parse()?;
        let drain: u64 = text("--drain-ms")?.parse()?;
        require(
            max.is_finite() && (1.0..=15.0).contains(&max) && drain <= 1000,
            "max1..15seconds/drain0..1000ms required",
        )?;
        max_seconds = Some(max);
        drain_ms = Some(drain);
    } else {
        require(
            !allow && !fields.contains_key("--max-seconds") && !fields.contains_key("--drain-ms"),
            "playback controls forbidden on offline modes",
        )?;
    }
    Ok(Options {
        mode,
        file,
        out,
        profile,
        sha,
        pitch,
        gain,
        gain_origin,
        volume,
        channel,
        policy,
        master,
        matrix,
        identity_stereo,
        max_seconds,
        drain_ms,
    })
}
fn wav(path: PathBuf, rate: u32, channels: usize, samples: &[f32]) -> Result<(), AnyError> {
    let bytes: u32 = (samples.len() * 4).try_into()?;
    let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&3u16.to_le_bytes())?;
    f.write_all(&(channels as u16).to_le_bytes())?;
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * channels as u32 * 4).to_le_bytes())?;
    f.write_all(&(channels as u16 * 4).to_le_bytes())?;
    f.write_all(&32u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&bytes.to_le_bytes())?;
    for v in samples {
        f.write_all(&v.to_le_bytes())?;
    }
    Ok(())
}
fn drain(
    shared: &SharedMixer,
    id: VoiceId,
    notices: &mut Vec<LifecycleNotice>,
) -> Result<(), AnyError> {
    while let Some(e) = shared.poll()? {
        require(e.voice == id, "unexpected voice identity")?;
        require(notices.len() < 4, "duplicate/excess events")?;
        notices.push(LifecycleNotice::from_event(&e));
    }
    Ok(())
}
fn endpoint(notices: &[LifecycleNotice], frames: usize) -> Result<(), AnyError> {
    require(
        notices.len() == 2
            && notices[0].event == Kind::Started
            && notices[0].output_cursor_frames == 0
            && notices[1].event == Kind::Ended(Reason::Natural)
            && notices[1].output_cursor_frames == frames,
        "exactly one full natural endpoint required",
    )
}
#[cfg(feature = "device")]
fn play(
    shared: &SharedMixer,
    id: VoiceId,
    frames: usize,
    o: &Options,
    r: &mut serde_json::Value,
    notices: &mut Vec<LifecycleNotice>,
) -> Result<(), AnyError> {
    let began = Instant::now();
    r["deviceRequestInvoked"] = true.into();
    let mut device = None;
    let result = (|| -> Result<(), AnyError> {
        let d = d2r_audio::device::Device::open(shared)?;
        let health = d.health();
        r["backend"] = d.backend().into();
        r["deviceOpened"] = true.into();
        device = Some(d);
        let mut done_at = None;
        loop {
            drain(shared, id, notices)?;
            health.check()?;
            require(
                began.elapsed().as_secs_f64() < o.max_seconds.unwrap(),
                "cooperative playback deadline exceeded",
            )?;
            require(
                !notices.iter().any(|n| {
                    matches!(
                        n.event,
                        Kind::Failed(_)
                            | Kind::Ended(
                                Reason::Cancelled
                                    | Reason::Stopped
                                    | Reason::Revoked
                                    | Reason::DeviceClosed
                                    | Reason::DeviceFailure
                                    | Reason::OwnerClosed
                            )
                    )
                }),
                "voice/device failed or interrupted",
            )?;
            if notices
                .iter()
                .any(|n| n.event == Kind::Ended(Reason::Natural))
            {
                endpoint(notices, frames)?;
                let at = done_at.get_or_insert_with(Instant::now);
                if at.elapsed() >= Duration::from_millis(o.drain_ms.unwrap()) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    })();
    let close: Result<(), AnyError> = if let Some(d) = &mut device {
        let closed = d.close();
        let health = d.health().check();
        r["backendFailureObserved"] = health.is_err().into();
        closed.and(health).map_err(|e| e.into())
    } else {
        Ok(())
    };
    drop(device);
    r["deviceCloseAttemptCompleted"] = true.into();
    r["deviceWallSeconds"] = began.elapsed().as_secs_f64().into();
    drain(shared, id, notices)?;
    result?;
    close?;
    require(
        began.elapsed().as_secs_f64() < o.max_seconds.unwrap(),
        "close exceeded cooperative deadline",
    )?;
    Ok(())
}
#[cfg(not(feature = "device"))]
fn play(
    _: &SharedMixer,
    _: VoiceId,
    _: usize,
    _: &Options,
    _: &mut serde_json::Value,
    _: &mut Vec<LifecycleNotice>,
) -> Result<(), AnyError> {
    Err("play requires a build with --features device; no fallback".into())
}
fn execute(o: Options) -> Result<(), AnyError> {
    #[cfg(not(feature = "device"))]
    if o.mode == Mode::Play {
        return Err("play requires --features device; no output/device created".into());
    }
    require(!o.out.exists(), "output exists; choose a fresh directory")?;
    fs::create_dir_all(&o.out)?;
    let mut receipt = serde_json::json!({"schema":"d2r-rust-audio-smoke03/v1","status":"FAIL","mode":format!("{:?}",o.mode).to_lowercase(),"profile":o.profile,"file":o.file.to_string_lossy(),"expectedSHA256":o.sha,"sourcePitchPercent":o.pitch,"appliedVoiceGain":o.gain,"gainProvenance":o.gain_origin,"selectedVolume":o.volume,"diagnosticChannelProduct":o.channel,"hostMaster":o.master,"hostMatrix":o.matrix,"platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,"pid":std::process::id(),"deviceRequestInvoked":false,"deviceOpened":false,"backend":null,"deviceWallSeconds":null,"deviceCloseAttemptCompleted":false,"maximumCooperativeSeconds":o.max_seconds,"hostDrainMilliseconds":o.drain_ms,"events":[],"deviceBusCapture":false,"sourceMetadataIsAdmission":false,"gameplayEventMeaning":false,"runtimePythonOrCppAudioProcess":false,"graphicsInitialized":false,"originalSpatialOrSustainedDSPParity":false,"qualification":"Explicit supplied host diagnostic; renderer matches notices to its request via opaque VoiceId. No source event timing/RNG/ambient/current-map binding.15s is cooperative, not a hard bound on blocking vendor calls. Callback endpoint is not proof of physical listening."});
    let work = (|| -> Result<(), AnyError> {
        let file = File::open(&o.file)?;
        require(
            file.metadata()?.is_file() && file.metadata()?.len() <= 256 * 1024 * 1024,
            "bounded regular original file required",
        )?;
        let mut bytes = Vec::new();
        file.take(256 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
        require(bytes.len() <= 256 * 1024 * 1024, "file grew beyond bound")?;
        receipt["encodedBytes"] = bytes.len().into();
        receipt["encodedContainer"] = if bytes.starts_with(b"fLaC") {
            "FLAC"
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
            "WAVE"
        } else {
            "unsupported"
        }
        .into();
        let source = decode::decode(bytes, &o.sha)?;
        receipt["sourceVerified"] = true.into();
        receipt["sourceFrames"] = source.frames().into();
        receipt["sourceSampleRate"] = source.rate().into();
        receipt["sourceChannels"] = source.channels().into();
        receipt["decodedRepresentation"] = "interleaved-f32-original-rate-and-channels".into();
        if o.mode == Mode::Inspect {
            return Ok(());
        }
        require(
            !o.identity_stereo || source.channels() == 2,
            "identity-stereo profile requires stereo; mono needs explicit coefficients",
        )?;
        let clip = Clip::prepare(source.clone(), o.pitch, o.policy.unwrap())?;
        receipt["renderFrames"] = clip.frames().into();
        receipt["pitchPolicy"] = match clip.policy() {
            PitchPolicy::ExactRateOnly => "ExactRateOnly",
            PitchPolicy::RetainedHostLinear => "RetainedHostLinear",
        }
        .into();
        if o.mode == Mode::Play {
            require(
                clip.frames() as f64 / clip.rate() as f64 + o.drain_ms.unwrap() as f64 / 1000.0
                    < o.max_seconds.unwrap(),
                "full sample plus host drain does not fit playback bound; never trim",
            )?;
        }
        let shared = SharedMixer::new(Mixer::new(
            clip.rate(),
            1,
            o.master.unwrap(),
            "explicit CLI host master/matrix",
        )?);
        let authority = Arc::new(Authority::default());
        let session = format!(
            "rust-audio-smoke03-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        );
        receipt["diagnosticSession"] = session.clone().into();
        let binding = Binding {
            session,
            emitter: format!("direct-source-fixture/{}", o.sha),
            actor: "supplied-static-listener".into(),
            member_generation: 1,
            actor_generation: 1,
            tick: 0,
            publication: 1,
        };
        let position = Position {
            frame: "explicit-host-static-fixture".into(),
            relative: [0.0; 3],
            listener: [0.0; 3],
            matrix: o.matrix.unwrap(),
        };
        let id = shared
            .start_prepared(
                clip.clone(),
                o.gain,
                binding,
                Guard {
                    authority: authority.clone(),
                    generation: 1,
                },
                position,
            )
            .map_err(|e| format!("explicit start rejected: {e:?}"))?;
        let mut notices = Vec::with_capacity(4);
        let attempt = if o.mode == Mode::Decode {
            when_decode(&o, &source, &clip, &shared, id, &mut notices, &mut receipt)
        } else {
            play(&shared, id, clip.frames(), &o, &mut receipt, &mut notices)
        };
        // play closes its OS stream before returning, including failed open/play.
        authority.revoke();
        let close = shared.close();
        let draining = drain(&shared, id, &mut notices);
        receipt["events"] = serde_json::to_value(&notices)?;
        receipt["ownerClosed"] = close.is_ok().into();
        attempt?;
        close?;
        draining?;
        endpoint(&notices, clip.frames())?;
        Ok(())
    })();
    match &work {
        Ok(()) => receipt["status"] = "PASS".into(),
        Err(e) => receipt["error"] = e.to_string().into(),
    };
    let path = o.out.join("receipt.json");
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    f.write_all(&serde_json::to_vec_pretty(&receipt)?)?;
    f.write_all(b"\n")?;
    println!("{}: {}", receipt["status"], path.display());
    work
}
fn when_decode(
    o: &Options,
    source: &decode::Pcm,
    clip: &Clip,
    shared: &SharedMixer,
    id: VoiceId,
    notices: &mut Vec<LifecycleNotice>,
    receipt: &mut serde_json::Value,
) -> Result<(), AnyError> {
    let mut pcm = vec![0.0; clip.frames() * 2];
    shared.render_offline(&mut pcm)?;
    drain(shared, id, notices)?;
    endpoint(notices, clip.frames())?;
    wav(
        o.out.join("decoded-original.wav"),
        source.rate(),
        source.channels(),
        source.samples(),
    )?;
    wav(o.out.join("offline-host-monitor.wav"), clip.rate(), 2, &pcm)?;
    receipt["offlinePeak"] = pcm.iter().map(|x| x.abs()).fold(0.0f32, f32::max).into();
    Ok(())
}
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--help" {
        println!("audio_smoke inspect|decode|play --file ORIGINAL --output FRESH --profile elm-initial176|ice-cast|ice-flight|ice-impact-1|ice-impact-2|ice-impact-3\nCustom source: --sha256 HASH --source-gain N --pitch-percent N --gain-provenance TEXT (instead of profile)\nDecode/play require --pitch-policy exact|retained --host-master 0..1 --host-matrix identity-stereo|a,b,c,d\nPlay also requires --allow-playback --max-seconds 15 --drain-ms 250 and feature device.15s cooperative only; no auto retry. Inspect/decode never enumerate/open/play.");
        return;
    }
    if let Err(e) = parse(args).and_then(execute) {
        eprintln!("audio_smoke: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(s: &str) -> Vec<OsString> {
        s.split_whitespace().map(OsString::from).collect()
    }
    #[test]
    fn inspect_requires_source_identity() {
        assert!(parse(args("inspect --file x --output y")).is_err());
        assert_eq!(
            parse(args("inspect --file x --output y --profile elm-initial176"))
                .unwrap()
                .mode,
            Mode::Inspect
        );
    }
    #[test]
    fn no_play_default_or_implicit_permission() {
        assert!(parse(args("--file x")).is_err());
        assert!(parse(args("play --file x --output y --profile elm-initial176 --pitch-policy exact --host-master 1 --host-matrix identity-stereo --max-seconds 15 --drain-ms 250")).is_err());
    }
    #[test]
    fn strict_offline_flags() {
        assert!(parse(args(
            "inspect --file x --output y --profile elm-initial176 --allow-playback"
        ))
        .is_err());
        assert!(parse(args("decode --file x --output y --profile elm-initial176")).is_err());
        assert!(parse(args(
            "inspect --file x --file z --output y --profile elm-initial176"
        ))
        .is_err());
    }
    #[test]
    fn explicit_controls_and_conflicts() {
        assert!(parse(args("decode --file x --output y --profile elm-initial176 --pitch-policy exact --host-master NaN --host-matrix identity-stereo")).is_err());
        assert!(parse(args(
            "inspect --file x --output y --profile elm-initial176 --source-gain 1"
        ))
        .is_err());
        let o=parse(args("decode --file x --output y --profile ice-cast --pitch-policy retained --host-master 1 --host-matrix identity-stereo")).unwrap();
        assert_eq!(o.pitch, 102);
        assert_eq!(o.policy, Some(PitchPolicy::RetainedHostLinear));
    }
    #[test]
    fn bound_and_matrix_rejection() {
        assert!(parse(args("play --file x --output y --profile elm-initial176 --pitch-policy exact --host-master 1 --host-matrix identity-stereo --allow-playback --max-seconds 16 --drain-ms 250")).is_err());
        assert!(parse(args("decode --file x --output y --profile elm-initial176 --pitch-policy exact --host-master 1 --host-matrix 1,1,1")).is_err());
    }
}
