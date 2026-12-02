use std::{fs::File, io::ErrorKind, path::Path, time::Duration};

use anyhow::{Context, Result, ensure};
use rubato::{FftFixedInOut, Resampler};
use symphonia::{
    core::{
        audio::{Channels, SampleBuffer},
        codecs::{CODEC_TYPE_AAC, CodecParameters, Decoder},
        errors::Error,
        formats::{FormatReader, SeekMode, SeekTo},
        io::{
            BitReaderLtr, FiniteBitStream, MediaSource, MediaSourceStream, ReadBitsLtr, ReadBytes,
            SeekBuffered,
        },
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
    /// Number of interleaved output channels after an optional surround fold-down.
    pub channels: usize,
    pub source_channels: usize,
    mix: Option<StereoMix>,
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
        Self::from_stream(stream, &hint)
    }

    fn from_stream(mut stream: MediaSourceStream, hint: &Hint) -> Result<Self> {
        let seekable_ogg =
            stream.is_seekable() && stream.read_quad_bytes().is_ok_and(|tag| tag == *b"OggS");
        stream.seek_buffered(0);
        let opts = symphonia::core::formats::FormatOptions {
            enable_gapless: true,
            ..Default::default()
        };
        let mut format = get_probe()
            .format(hint, stream, &opts, &Default::default())?
            .format;
        let track = format.default_track().context("no audio track")?;
        let params = &track.codec_params;
        let (decoder, codec) = make_decoder(params)?;
        let time_base = params.time_base;
        let duration = params.n_frames.zip(time_base).map(|(frames, base)| {
            let t = base.calc_time(frames);
            Duration::from_secs(t.seconds) + Duration::from_secs_f64(t.frac)
        });
        let id = track.id;
        if seekable_ogg {
            rewind_ogg_link(format.as_mut())?;
        }
        let mut reader = Self {
            format,
            decoder,
            id,
            rate: 0,
            channels: 0,
            source_channels: 0,
            mix: None,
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
        // A damaged frame is local to its packet. Bound the work even for a
        // file made entirely of bad packets or empty chained streams.
        const MAX_RECOVERIES: usize = 8;
        let mut recoveries = 0;
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
                Err(Error::ResetRequired) if recoveries < MAX_RECOVERIES => {
                    let track = self
                        .format
                        .default_track()
                        .context("no audio in chained stream")?;
                    (self.decoder, self.codec) = make_decoder(&track.codec_params)?;
                    self.id = track.id;
                    self.time_base = track.codec_params.time_base;
                    self.duration = None; // This track's n_frames covers only its link.
                    self.discard = 0;
                    // The Ogg demuxer is the 0.5.5 format reader that returns
                    // ResetRequired. A local file can seek back to this link.
                    rewind_ogg_link(self.format.as_mut())?;
                    recoveries += 1;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            if packet.track_id() != self.id {
                continue;
            }
            let audio = match self.decoder.decode(&packet) {
                Ok(audio) => audio,
                Err(Error::DecodeError(_) | Error::IoError(_)) if recoveries < MAX_RECOVERIES => {
                    recoveries += 1;
                    continue;
                }
                Err(Error::ResetRequired) if recoveries < MAX_RECOVERIES => {
                    self.decoder.reset();
                    self.duration = None;
                    recoveries += 1;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            let spec = *audio.spec();
            self.source_channels = spec.channels.count();
            ensure!(
                spec.rate > 0 && self.source_channels > 0,
                "empty signal layout"
            );
            self.rate = spec.rate;
            self.channels = self.source_channels.min(2);
            let count = audio.frames();
            let skip = self.discard.min(count);
            self.discard -= skip;
            if skip == count {
                continue;
            }
            let mut buffer = SampleBuffer::<f32>::new(count as u64, spec);
            buffer.copy_interleaved_ref(audio);
            let samples = &buffer.samples()[skip * self.source_channels..];
            if self.source_channels <= 2 {
                return Ok(Some(samples.to_vec()));
            }
            if self.mix.as_ref().is_none_or(|m| m.layout != spec.channels) {
                self.mix = Some(StereoMix::new(spec.channels));
            }
            return Ok(Some(self.mix.as_ref().unwrap().convert(samples)));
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

/// Symphonia interleaves channels in mask-bit order. Preserve front L/R, fold
/// the centre and surrounds down at -3 dB, and leave out the effects channel.
struct StereoMix {
    layout: Channels,
    weights: Vec<[f32; 2]>,
}
impl StereoMix {
    fn new(layout: Channels) -> Self {
        let side = std::f32::consts::FRAC_1_SQRT_2;
        let left = Channels::SIDE_LEFT
            | Channels::REAR_LEFT
            | Channels::FRONT_LEFT_CENTRE
            | Channels::TOP_FRONT_LEFT
            | Channels::TOP_REAR_LEFT
            | Channels::REAR_LEFT_CENTRE
            | Channels::FRONT_LEFT_WIDE
            | Channels::FRONT_LEFT_HIGH;
        let right = Channels::SIDE_RIGHT
            | Channels::REAR_RIGHT
            | Channels::FRONT_RIGHT_CENTRE
            | Channels::TOP_FRONT_RIGHT
            | Channels::TOP_REAR_RIGHT
            | Channels::REAR_RIGHT_CENTRE
            | Channels::FRONT_RIGHT_WIDE
            | Channels::FRONT_RIGHT_HIGH;
        let mut weights: Vec<_> = layout
            .iter()
            .map(|ch| {
                if ch == Channels::FRONT_LEFT {
                    [1., 0.]
                } else if ch == Channels::FRONT_RIGHT {
                    [0., 1.]
                } else if left.contains(ch) {
                    [side, 0.]
                } else if right.contains(ch) {
                    [0., side]
                } else if ch.intersects(Channels::LFE1 | Channels::LFE2) {
                    [0., 0.]
                } else {
                    [side, side]
                }
            })
            .collect();
        let left_sum: f32 = weights.iter().map(|s| s[0]).sum();
        let right_sum: f32 = weights.iter().map(|s| s[1]).sum();
        let gain = 1. / left_sum.max(right_sum).max(1.);
        for w in &mut weights {
            w[0] *= gain;
            w[1] *= gain;
        }
        Self { layout, weights }
    }
    fn convert(&self, samples: &[f32]) -> Vec<f32> {
        let mut output = Vec::with_capacity(samples.len() / self.weights.len() * 2);
        for frame in samples.chunks_exact(self.weights.len()) {
            let mut stereo = [0., 0.];
            for (sample, weight) in frame.iter().zip(&self.weights) {
                stereo[0] += sample * weight[0];
                stereo[1] += sample * weight[1];
            }
            output.extend(stereo);
        }
        output
    }
}
fn make_decoder(params: &CodecParameters) -> Result<(Box<dyn Decoder>, &'static str)> {
    if params.codec == CODEC_TYPE_AAC
        && let Some(config) = params.extra_data.as_deref()
    {
        ensure!(!signals_sbr(config)?, "unsupported HE-AAC (SBR/PS)");
    }
    let codec = get_codecs()
        .get_codec(params.codec)
        .context("unsupported audio codec")?;
    Ok((
        get_codecs().make(params, &Default::default())?,
        codec.short_name,
    ))
}

fn rewind_ogg_link(format: &mut dyn FormatReader) -> Result<()> {
    // 0.5.5 probes for the end of this link and restores the byte cursor, but
    // its page cursor can still refer to a different serial in chained Ogg.
    // Re-select the first page before consuming the demuxer's buffered packets.
    let track = format.default_track().context("no audio in Ogg link")?;
    let start = SeekTo::TimeStamp {
        ts: track.codec_params.start_ts,
        track_id: track.id,
    };
    format.seek(SeekMode::Accurate, start)?;
    Ok(())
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

    /// Finish the old resampling filter when a chained stream changes signal format.
    pub fn convert_packet(
        &mut self,
        rate: u32,
        channels: usize,
        samples: &[f32],
    ) -> Result<Vec<f32>> {
        if self.input_rate == rate && self.source_channels == channels {
            return self.convert(samples);
        }
        let mut output = self.finish()?;
        *self = Self::new(rate, channels, self.output_rate, self.sink_channels)?;
        output.extend(self.convert(samples)?);
        Ok(output)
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
    use super::*;
    use std::io::Cursor;

    #[test]
    fn aac_core_and_signalled_sbr_are_distinct() {
        assert!(!signals_sbr(&[0x12, 0x10]).unwrap());
        assert!(signals_sbr(&[0x2b, 0x92, 0x08]).unwrap());
        assert!(signals_sbr(&[0x13, 0x90, 0x56, 0xe5, 0xa0]).unwrap());
        assert!(!signals_sbr(&[0x13, 0x90, 0x56, 0xe5, 0x00]).unwrap());
    }

    #[test]
    fn surround_fold_down_preserves_sides_centres_and_headroom() {
        let mix = StereoMix::new(
            Channels::FRONT_LEFT
                | Channels::FRONT_RIGHT
                | Channels::FRONT_CENTRE
                | Channels::LFE1
                | Channels::REAR_LEFT
                | Channels::REAR_RIGHT,
        );
        let left = mix.convert(&[0., 0., 0., 0., 1., 0.]);
        let right = mix.convert(&[0., 0., 0., 0., 0., 1.]);
        let centre = mix.convert(&[0., 0., 1., 0., 0., 0.]);
        assert!(left[0] > 0. && left[1] == 0. && right[0] == 0. && right[1] == left[0]);
        assert_eq!(centre, [left[0], right[1]]);
        assert_eq!(mix.convert(&[0., 0., 0., 1., 0., 0.]), [0., 0.]);
        assert!(
            mix.convert(&[1.; 6])
                .iter()
                .all(|x| (*x - 1.).abs() < 0.00001)
        );
    }
    fn open_bytes(data: Vec<u8>, ext: &str) -> AudioReader {
        let stream = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
        AudioReader::from_stream(stream, Hint::new().with_extension(ext)).unwrap()
    }

    #[test]
    fn skips_isolated_bad_aac_packets_and_limits_consecutive_errors() {
        // AAC-LC silent stereo, one ADTS frame. A zeroed payload describes a
        // single-channel element instead of the existing stereo pair.
        let clean = [
            0xff, 0xf1, 0x50, 0x80, 0x01, 0xbf, 0xfc, 0x21, 0x10, 0x04, 0x60, 0x8c, 0x1c,
        ];
        let mut damaged = clean;
        damaged[7..].fill(0);
        let mut reader = open_bytes([clean, damaged, clean, damaged, clean].concat(), "aac");
        for _ in 0..3 {
            assert_eq!(reader.next_samples().unwrap().unwrap().len(), 1024 * 2);
        }
        assert!(reader.next_samples().unwrap().is_none());
        let mut packets = vec![clean];
        packets.extend([damaged; 9]);
        packets.push(clean);
        let mut reader = open_bytes(packets.concat(), "aac");
        assert!(reader.next_samples().unwrap().is_some());
        let error = reader.next_samples().unwrap_err();
        assert!(matches!(
            error.downcast_ref::<Error>(),
            Some(Error::DecodeError(_))
        ));
    }

    #[test]
    fn chained_ogg_changes_track_and_resampler_without_losing_audio() {
        let data = [
            include_bytes!("../tests/fixtures/mono-44100.oga").as_slice(),
            include_bytes!("../tests/fixtures/stereo-48000.oga").as_slice(),
        ]
        .concat();
        let mut reader = open_bytes(data, "ogg");
        let mut converter = Converter::new(reader.rate, reader.channels, 48000, 2).unwrap();
        let mut source_frames = [0usize; 2];
        let mut output_samples = 0;
        while let Some(packet) = reader.next_samples().unwrap() {
            let group = match (reader.rate, reader.channels) {
                (44100, 1) => 0,
                (48000, 2) => 1,
                signal => panic!("unexpected signal {signal:?}"),
            };
            source_frames[group] += packet.len() / reader.channels;
            output_samples += converter
                .convert_packet(reader.rate, reader.channels, &packet)
                .unwrap()
                .len();
        }
        output_samples += converter.finish().unwrap().len();
        assert_eq!(source_frames, [4410, 4800]);
        assert_eq!(output_samples, 9600 * 2);
        assert_eq!(reader.duration, None);
    }
}
