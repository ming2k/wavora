//! One packet decoder for catalog evidence, playback and queue prefetch.
use crate::AudioError;
use std::{fs::File, path::Path, time::Duration};
use symphonia::core::{
    audio::{Channels, SampleBuffer, SignalSpec},
    codecs::{
        CODEC_TYPE_AAC, CODEC_TYPE_ALAC, CODEC_TYPE_FLAC, CODEC_TYPE_MP3, CODEC_TYPE_OPUS,
        CODEC_TYPE_VORBIS, CodecType, Decoder, DecoderOptions,
    },
    errors::Error,
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
    io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions},
    meta::MetadataOptions,
    probe::{Hint, ProbeResult},
    units::{Time, TimeBase},
};
use symphonia_adapter_libopus::OpusDecoder;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamFormat {
    pub codec: &'static str,
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: Option<u32>,
    /// Container bytes divided by the declared playing time, including tags.
    pub average_kbps: Option<u64>,
    pub duration_ms: u64,
    pub(crate) mask: u32,
}

pub(crate) fn codec_name(codec: CodecType) -> &'static str {
    match codec {
        CODEC_TYPE_AAC => "AAC",
        CODEC_TYPE_ALAC => "ALAC",
        CODEC_TYPE_FLAC => "FLAC",
        CODEC_TYPE_MP3 => "MP3",
        CODEC_TYPE_OPUS => "Opus",
        CODEC_TYPE_VORBIS => "Ogg Vorbis",
        _ => "PCM",
    }
}

pub(crate) struct FileDecoder {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    id: u32,
    time_base: Option<TimeBase>,
    pcm: Option<SampleBuffer<f32>>,
    cursor: usize,
    opus_remaining: Option<u64>,
    pub format: StreamFormat,
}

fn decode_error(error: impl std::fmt::Display) -> AudioError {
    AudioError::Decode(error.to_string())
}

// Ogg granules count the encoder pre-skip. The adapter trims the first
// packet but the final packet can still include samples beyond the granule.
fn opus_pre_skip(params: &symphonia::core::codecs::CodecParameters) -> Option<u64> {
    if params.codec != CODEC_TYPE_OPUS {
        return None;
    }
    let header = params.extra_data.as_deref()?;
    let n = u16::from_le_bytes(header.get(10..12)?.try_into().ok()?);
    Some(u64::from(n))
}

pub(crate) fn probed_duration_ms(format: &dyn FormatReader) -> Option<u64> {
    let track = format.default_track()?;
    let n_frames = track
        .codec_params
        .n_frames?
        .saturating_sub(opus_pre_skip(&track.codec_params).unwrap_or(0));
    if let Some(time_base) = track.codec_params.time_base {
        let time = time_base.calc_time(n_frames);
        let secs_ms = time.seconds.checked_mul(1_000)?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let frac_ms = (time.frac * 1_000.0).round() as u64;
        return Some(secs_ms.saturating_add(frac_ms));
    }
    let sample_rate = u64::from(track.codec_params.sample_rate?);
    (sample_rate > 0).then(|| n_frames.saturating_mul(1_000) / sample_rate)
}

pub(crate) fn probe(source: Box<dyn MediaSource>, hint: &Hint) -> Result<ProbeResult, AudioError> {
    let stream = MediaSourceStream::new(source, MediaSourceStreamOptions::default());
    let options = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    symphonia::default::get_probe()
        .format(hint, stream, &options, &MetadataOptions::default())
        .map_err(decode_error)
}

impl FileDecoder {
    pub fn open(path: &Path) -> Result<Self, AudioError> {
        let file = File::open(path).map_err(|error| AudioError::Open {
            path: path.to_owned(),
            message: error.to_string(),
            missing: error.kind() == std::io::ErrorKind::NotFound,
        })?;
        Self::from_source(Box::new(file))
    }

    pub(crate) fn from_source(source: Box<dyn MediaSource>) -> Result<Self, AudioError> {
        let bytes = source.byte_len();
        Self::from_probe(probe(source, &Hint::default())?, bytes)
    }

    pub(crate) fn from_probe(probed: ProbeResult, bytes: Option<u64>) -> Result<Self, AudioError> {
        let reader = probed.format;
        let track = reader
            .default_track()
            .ok_or_else(|| decode_error("no audio track"))?;
        let params = &track.codec_params;

        let opts = DecoderOptions::default();
        let decoder: Box<dyn Decoder> = if params.codec == CODEC_TYPE_OPUS {
            Box::new(OpusDecoder::try_new(params, &opts).map_err(decode_error)?)
        } else {
            symphonia::default::get_codecs()
                .make(params, &opts)
                .map_err(decode_error)?
        };
        let duration_ms = probed_duration_ms(reader.as_ref()).unwrap_or(0);
        let format = StreamFormat {
            codec: codec_name(params.codec),
            sample_rate: 0,
            channels: 0,
            mask: 0,
            bits: params.bits_per_sample.or(params.bits_per_coded_sample),
            average_kbps: bytes.and_then(|size| size.saturating_mul(8).checked_div(duration_ms)),
            duration_ms,
        };
        let opus_remaining = opus_pre_skip(params)
            .and_then(|skip| params.n_frames?.checked_sub(skip))
            .map(|n| n.saturating_mul(params.channels.map_or(1, Channels::count) as u64));
        let mut result = Self {
            opus_remaining,
            id: track.id,
            time_base: params.time_base,
            reader,
            decoder,
            pcm: None,
            cursor: 0,
            format,
        };
        // Establish the actual decoded layout and preroll the first packet.
        if !result.refill()? {
            return Err(decode_error("no decodable audio"));
        }
        Ok(result)
    }

    fn refill(&mut self) -> Result<bool, AudioError> {
        loop {
            let packet = match self.reader.next_packet() {
                Ok(packet) if packet.track_id() == self.id => packet,
                Ok(_) => continue,
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false);
                }
                Err(e) => return Err(decode_error(e)),
            };
            let decoded = match self.decoder.decode(&packet) {
                Ok(buf) if buf.frames() > 0 => buf,
                Ok(_) | Err(Error::DecodeError(_)) => continue,
                Err(e) => return Err(decode_error(e)),
            };
            let spec = *decoded.spec();
            let channels = spec.channels.count();
            if spec.rate == 0 || channels == 0 || channels > 8 {
                return Err(decode_error("unsupported sample rate or channel count"));
            }
            if self.format.sample_rate != 0
                && (spec.rate != self.format.sample_rate
                    || spec.channels.bits() != self.format.mask)
            {
                return Err(decode_error("audio layout changed inside a track"));
            }
            self.format.sample_rate = spec.rate;
            self.format.channels = u16::try_from(channels).map_err(decode_error)?;
            self.format.mask = spec.channels.bits();
            let frames = decoded.frames();
            if self
                .pcm
                .as_ref()
                .is_none_or(|buf| buf.capacity() < frames * channels)
            {
                self.pcm = Some(sample_buffer(frames, spec));
            }
            self.pcm
                .as_mut()
                .expect("PCM allocated")
                .copy_interleaved_ref(decoded);
            self.cursor = 0;
            return Ok(true);
        }
    }

    pub fn read_into(&mut self, dst: &mut Vec<f32>, count: usize) -> Result<(), AudioError> {
        let count = self.opus_remaining.map_or(count, |remaining| {
            count.min(usize::try_from(remaining).unwrap_or(usize::MAX))
        });
        dst.clear();
        while dst.len() < count {
            if self.pcm.as_ref().is_none_or(|buf| self.cursor >= buf.len()) && !self.refill()? {
                break;
            }
            let pcm = self.pcm.as_ref().expect("decoded packet").samples();
            let n = (count - dst.len()).min(pcm.len() - self.cursor);
            dst.extend_from_slice(&pcm[self.cursor..self.cursor + n]);
            self.cursor += n;
        }
        if let Some(left) = &mut self.opus_remaining {
            *left -= dst.len() as u64;
        }
        Ok(())
    }

    pub fn try_seek(&mut self, position: Duration) -> Result<(), AudioError> {
        let seek = self
            .reader
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: Time::from(position),
                    track_id: Some(self.id),
                },
            )
            .map_err(|e| AudioError::Seek(e.to_string()))?;
        self.decoder.reset();
        self.pcm = None;
        let delta = seek.required_ts.saturating_sub(seek.actual_ts);
        let frames = self.time_base.map_or(delta, |base| {
            let time = base.calc_time(delta);
            let rate = u64::from(self.format.sample_rate);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let extra = (time.frac * f64::from(self.format.sample_rate)).round() as u64;
            time.seconds.saturating_mul(rate).saturating_add(extra)
        });
        // reset() resets libopus but does not restore the adapter's
        // one-shot pre-skip. Include it in the resynchronization distance.
        let params = self.decoder.codec_params();
        let skip = opus_pre_skip(params).unwrap_or(0);
        if params.codec == CODEC_TYPE_OPUS {
            self.opus_remaining = params.n_frames.map(|n| {
                n.saturating_sub(skip)
                    .saturating_sub(seek.required_ts)
                    .saturating_mul(u64::from(self.format.channels))
            });
        }
        let mut remaining = frames
            .saturating_add(skip)
            .saturating_mul(u64::from(self.format.channels));
        while remaining > 0 && self.refill()? {
            let n = self.pcm.as_ref().expect("decoded").len();
            self.cursor = n.min(usize::try_from(remaining).unwrap_or(usize::MAX));
            remaining -= self.cursor as u64;
        }
        Ok(())
    }
}

fn sample_buffer(frames: usize, spec: SignalSpec) -> SampleBuffer<f32> {
    SampleBuffer::new(frames as u64, spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flac_44100_seeks_resume_at_the_correct_sample_across_packet_boundaries() {
        // The fixture has 1,200 blocks of 4,096 stereo frames. Block i contains
        // (i, -i) as signed 16-bit PCM. No seek table, so both directions
        // exercise the demuxer's packet search as well as our partial reads.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/seek-44100.flac");
        let mut decoder = FileDecoder::open(&path).unwrap();
        let format = decoder.format;
        assert_eq!(
            (
                format.codec,
                format.bits,
                format.sample_rate,
                format.channels
            ),
            ("FLAC", Some(16), 44_100, 2)
        );
        let mut pcm = Vec::new();
        for second in [39, 106, 37, 37, 0] {
            decoder.try_seek(Duration::from_secs(second)).unwrap();
            let mut frame = second * 44_100;
            for count in [1024, 2048, 8192] {
                decoder.read_into(&mut pcm, count).unwrap();
                assert_eq!(pcm.len(), count);
                for &pair in pcm.as_chunks::<2>().0 {
                    let marker = f32::from(i16::try_from(frame / 4096).unwrap()) / 32768.0;
                    assert_eq!(pair, [marker, -marker], "seek {second}s, frame {frame}");
                    frame += 1;
                }
            }
        }
    }

    #[test]
    fn decodes_opus_and_alac_including_last_partial_packet() {
        for (ext, codec) in [("opus", "Opus"), ("m4a", "ALAC")] {
            let path =
                Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/silence.{ext}"));
            let mut decoder = FileDecoder::open(&path).unwrap();
            let info = decoder.format;
            assert_eq!(
                (info.codec, info.channels, info.sample_rate),
                (codec, 2, 48000)
            );
            let mut samples = Vec::new();
            decoder.read_into(&mut samples, 48000).unwrap();
            assert_eq!(samples.len(), 24000, "{codec} length");
            assert!(samples.iter().all(|s| s.is_finite() && s.abs() < 0.001));
            decoder.try_seek(Duration::ZERO).unwrap();
            decoder.read_into(&mut samples, 48000).unwrap();
            assert_eq!(samples.len(), 24000, "{codec} after seek");
            decoder.try_seek(Duration::from_millis(100)).unwrap();
            decoder.read_into(&mut samples, 48000).unwrap();
            assert_eq!(samples.len(), 14400, "{codec} after partial seek");
        }
    }
}
