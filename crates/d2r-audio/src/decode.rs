use crate::Error;
use sha2::{Digest, Sha256};
use std::{io::Cursor, sync::Arc};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error as CodecError,
    formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
};

pub const MAX_SAMPLES: usize = 64 * 1024 * 1024;
#[derive(Debug)]
pub struct Pcm {
    rate: u32,
    channels: usize,
    samples: Arc<[f32]>,
    sha256: String,
}
impl Pcm {
    pub fn rate(&self) -> u32 {
        self.rate
    }
    pub fn channels(&self) -> usize {
        self.channels
    }
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }
    pub fn source_sha256(&self) -> &str {
        &self.sha256
    }
    fn checked(
        rate: u32,
        channels: usize,
        samples: Vec<f32>,
        sha256: String,
    ) -> Result<Self, Error> {
        if !(8000..=192000).contains(&rate)
            || !(1..=2).contains(&channels)
            || samples.is_empty()
            || samples.len() > MAX_SAMPLES
            || samples.len() % channels != 0
            || samples.iter().any(|v| !v.is_finite() || v.abs() > 16.0)
        {
            return Err(Error::Input("bounded finite mono/stereo PCM"));
        }
        Ok(Self {
            rate,
            channels,
            samples: samples.into(),
            sha256,
        })
    }
    #[cfg(test)]
    pub(crate) fn fixture(samples: Vec<f32>) -> Arc<Self> {
        Arc::new(Self::checked(44100, 2, samples, "fixture-not-original".into()).unwrap())
    }
}
pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
/// SHA is mandatory. Only FLAC and RIFF/WAVE are exposed in this milestone.
/// MP3 and unknown formats fail explicitly, even if a transitive codec exists.
pub fn decode(bytes: Vec<u8>, expected_sha256: &str) -> Result<Arc<Pcm>, Error> {
    if bytes.is_empty() || bytes.len() > 256 * 1024 * 1024 || expected_sha256.len() != 64 {
        return Err(Error::Input("encoded byte/hash bound"));
    }
    let sha = hash(&bytes);
    if sha != expected_sha256 {
        return Err(Error::Hash);
    }
    let extension = if bytes.starts_with(b"fLaC") {
        "flac"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
        "wav"
    } else {
        return Err(Error::Input("only source FLAC/PCM WAVE supported"));
    };
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(extension);
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| Error::Codec(e.to_string()))?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or(Error::Input("no default audio track"))?;
    let id = track.id;
    let expected_frames = track.codec_params.n_frames;
    if expected_frames.is_some_and(|n| n > MAX_SAMPLES as u64) {
        return Err(Error::Input("declared frame bound"));
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions { verify: true })
        .map_err(|e| Error::Codec(e.to_string()))?;
    let mut samples = Vec::new();
    let mut spec = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(CodecError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(Error::Codec(e.to_string())),
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = decoder
            .decode(&packet)
            .map_err(|e| Error::Codec(e.to_string()))?;
        let current = (decoded.spec().rate, decoded.spec().channels.count());
        if !(8000..=192000).contains(&current.0)
            || !(1..=2).contains(&current.1)
            || spec.is_some_and(|s| s != current)
        {
            return Err(Error::Input("channel/rate change unsupported"));
        }
        if decoded.capacity() > MAX_SAMPLES / current.1 {
            return Err(Error::Input("packet sample capacity bound"));
        }
        spec = Some(current);
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
        buffer.copy_interleaved_ref(decoded);
        if buffer.len() > MAX_SAMPLES - samples.len() {
            return Err(Error::Input("decoded sample bound"));
        }
        samples.extend_from_slice(buffer.samples());
    }
    if decoder.finalize().verify_ok == Some(false) {
        return Err(Error::Input("codec integrity failure"));
    }
    let (rate, channels) = spec.ok_or(Error::Input("no decoded frames"))?;
    if expected_frames.is_some_and(|n| n != samples.len() as u64 / channels as u64) {
        return Err(Error::Input("truncated or inconsistent full frame count"));
    }
    Ok(Arc::new(Pcm::checked(rate, channels, samples, sha)?))
}
/// Assets owner supplies bytes. This function never scans disks, loads metadata
/// into world ownership, starts voices, or initializes graphics/audio devices.
pub fn load(
    mut read: impl FnMut(&str) -> Result<Vec<u8>, Error>,
    path: &str,
    sha: &str,
) -> Result<Arc<Pcm>, Error> {
    decode(read(path)?, sha)
}
