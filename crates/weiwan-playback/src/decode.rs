use std::{fs::File, io::ErrorKind, path::Path, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use rubato::{FftFixedInOut, Resampler};
use symphonia::{
    core::{
        audio::SampleBuffer,
        codecs::{CODEC_TYPE_AAC, Decoder},
        errors::Error,
        formats::{FormatReader, SeekMode, SeekTo},
        io::{BitReaderLtr, FiniteBitStream, MediaSourceStream, ReadBitsLtr},
        probe::Hint,
        units::{Time, TimeBase},
    },
    default::{get_codecs, get_probe},
};

pub struct AudioReader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    id: u32,
    pub rate: u32,
    pub channels: usize,
    pub duration: Option<Duration>,
    pub codec: &'static str,
    time_base: Option<TimeBase>,
    first: Option<Vec<f32>>,
    discard: usize,
}

impl AudioReader {
    pub fn open(path: &Path) -> Result<Self> {
        let stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|v| v.to_str()) {
            hint.with_extension(extension);
        }
        let opts = symphonia::core::formats::FormatOptions {
            enable_gapless: true,
            ..Default::default()
        };
        let format = get_probe()
            .format(&hint, stream, &opts, &Default::default())?
            .format;
        let track = format.default_track().context("no audio track")?;
        let params = &track.codec_params;
        if params.codec == CODEC_TYPE_AAC
            && let Some(config) = params.extra_data.as_deref()
        {
            ensure!(!signals_sbr(config)?, "unsupported HE-AAC (SBR/PS)");
        }
        let codec = get_codecs()
            .get_codec(params.codec)
            .context("unsupported audio codec")?
            .short_name;
        let decoder = get_codecs().make(params, &Default::default())?;
        let time_base = params.time_base;
        let duration = params.n_frames.zip(time_base).map(|(frames, base)| {
            let t = base.calc_time(frames);
            Duration::from_secs(t.seconds) + Duration::from_secs_f64(t.frac)
        });
        let id = track.id;
        let mut reader = Self {
            format,
            decoder,
            id,
            rate: 0,
            channels: 0,
            duration,
            codec,
            time_base,
            first: None,
            discard: 0,
        };
        reader.first = Some(reader.read_packet()?.context("empty audio track")?);
        Ok(reader)
    }

    fn read_packet(&mut self) -> Result<Option<Vec<f32>>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
                Err(e) => return Err(e.into()),
            };
            if packet.track_id() != self.id {
                continue;
            }
            let audio = self.decoder.decode(&packet)?;
            let spec = *audio.spec();
            ensure!(
                spec.rate > 0 && (1..=2).contains(&spec.channels.count()),
                "expected mono or stereo audio"
            );
            if self.rate != 0 && (self.rate != spec.rate || self.channels != spec.channels.count())
            {
                bail!("audio signal format changed within track");
            }
            self.rate = spec.rate;
            self.channels = spec.channels.count();
            let count = audio.frames();
            let skip = self.discard.min(count);
            self.discard -= skip;
            if skip == count {
                continue;
            }
            let mut buffer = SampleBuffer::<f32>::new(count as u64, spec);
            buffer.copy_interleaved_ref(audio);
            return Ok(Some(buffer.samples()[skip * self.channels..].to_vec()));
        }
    }

    pub fn next_samples(&mut self) -> Result<Option<Vec<f32>>> {
        if let Some(first) = self.first.take() {
            return Ok(Some(first));
        }
        self.read_packet()
    }

    pub fn seek(&mut self, position: Duration) -> Result<()> {
        let time = Time::new(position.as_secs(), position.subsec_nanos() as f64 / 1e9);
        let landed = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time,
                track_id: Some(self.id),
            },
        )?;
        self.decoder.reset();
        self.first = None;
        let delta = landed.required_ts.saturating_sub(landed.actual_ts);
        self.discard = self
            .time_base
            .map(|base| {
                let t = base.calc_time(delta);
                ((t.seconds as f64 + t.frac) * f64::from(self.rate)).round() as usize
            })
            .unwrap_or(0);
        Ok(())
    }
}

// ISO/IEC 14496-3 AudioSpecificConfig, for the mono/stereo AAC-LC configurations
// this decoder accepts. A 0.5.x decoder otherwise silently emits only the AAC core.
fn signals_sbr(config: &[u8]) -> std::io::Result<bool> {
    let mut bits = BitReaderLtr::new(config);
    let object_type = bits.read_bits_leq32(5)?;
    if object_type == 5 || object_type == 29 {
        return Ok(true);
    }
    if object_type != 2 {
        return Ok(false);
    }
    if bits.read_bits_leq32(4)? == 15 {
        bits.ignore_bits(24)?;
    }
    let channels = bits.read_bits_leq32(4)?;
    if !(1..=2).contains(&channels) {
        return Ok(false);
    }
    bits.ignore_bits(1)?; // frameLengthFlag
    if bits.read_bool()? {
        bits.ignore_bits(14)?;
    }
    if bits.read_bool()? {
        bits.ignore_bits(1)?;
    } // extensionFlag3
    Ok(bits.bits_left() >= 17
        && bits.read_bits_leq32(11)? == 0x2b7
        && bits.read_bits_leq32(5)? == 5
        && bits.read_bool()?)
}

/// Bounded, packet-by-packet FFT resampling. Trim filter delay and flush the tail exactly once.
pub struct Converter {
    input_rate: u32,
    output_rate: u32,
    source_channels: usize,
    sink_channels: usize,
    fft: Option<FftFixedInOut<f32>>,
    input: Vec<Vec<f32>>,
    delay: usize,
    input_frames: u64,
    output_frames: u64,
}

impl Converter {
    pub fn new(
        input_rate: u32,
        input_channels: usize,
        output_rate: u32,
        output_channels: usize,
    ) -> Result<Self> {
        ensure!(
            input_rate > 0
                && output_rate > 0
                && (1..=2).contains(&input_channels)
                && output_channels > 0,
            "invalid signal format"
        );
        let fft = if input_rate == output_rate {
            None
        } else {
            Some(FftFixedInOut::new(
                input_rate as usize,
                output_rate as usize,
                512,
                input_channels,
            )?)
        };
        let delay = fft.as_ref().map_or(0, |f| f.output_delay());
        Ok(Self {
            input_rate,
            output_rate,
            source_channels: input_channels,
            sink_channels: output_channels,
            fft,
            input: vec![Vec::new(); input_channels],
            delay,
            input_frames: 0,
            output_frames: 0,
        })
    }

    pub fn convert(&mut self, samples: &[f32]) -> Result<Vec<f32>> {
        ensure!(
            samples.len().is_multiple_of(self.source_channels),
            "incomplete input frame"
        );
        self.input_frames += (samples.len() / self.source_channels) as u64;
        let mut out = Vec::new();
        for frame in samples.chunks_exact(self.source_channels) {
            if self.fft.is_none() {
                write_frame(
                    &mut out,
                    self.sink_channels,
                    frame[0],
                    *frame.last().unwrap(),
                );
                self.output_frames += 1;
            } else {
                for (channel, value) in self.input.iter_mut().zip(frame) {
                    channel.push(*value);
                }
                if self.input[0].len() == self.fft.as_ref().unwrap().input_frames_next() {
                    self.process_block(&mut out, u64::MAX)?;
                }
            }
        }
        Ok(out)
    }

    fn process_block(&mut self, out: &mut Vec<f32>, limit: u64) -> Result<()> {
        let channels = self.fft.as_mut().unwrap().process(&self.input, None)?;
        for buf in &mut self.input {
            buf.clear();
        }
        for (&left, &right) in channels[0].iter().zip(channels.last().unwrap()) {
            if self.delay > 0 {
                self.delay -= 1;
                continue;
            }
            if self.output_frames == limit {
                break;
            }
            write_frame(out, self.sink_channels, left, right);
            self.output_frames += 1;
        }
        Ok(())
    }

    pub fn finish(&mut self) -> Result<Vec<f32>> {
        let target = (self.input_frames * u64::from(self.output_rate)
            + u64::from(self.input_rate / 2))
            / u64::from(self.input_rate);
        let mut out = Vec::new();
        while self.output_frames < target {
            let size = self
                .fft
                .as_ref()
                .context("invalid resampler state")?
                .input_frames_next();
            for buf in &mut self.input {
                buf.resize(size, 0.0);
            }
            self.process_block(&mut out, target)?;
        }
        Ok(out)
    }
}

fn write_frame(out: &mut Vec<f32>, channels: usize, left: f32, right: f32) {
    if channels == 1 {
        out.push((left + right) * 0.5);
    } else {
        out.extend_from_slice(&[left, right]);
        out.resize(out.len() + channels - 2, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::signals_sbr;

    #[test]
    fn aac_core_and_signalled_sbr_are_distinct() {
        assert!(!signals_sbr(&[0x12, 0x10]).unwrap());
        assert!(signals_sbr(&[0x2b, 0x92, 0x08]).unwrap());
        assert!(signals_sbr(&[0x13, 0x90, 0x56, 0xe5, 0xa0]).unwrap());
        assert!(!signals_sbr(&[0x13, 0x90, 0x56, 0xe5, 0x00]).unwrap());
    }
}
