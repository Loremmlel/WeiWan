use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use cpal::{
    FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::{AudioReader, Converter, endpoint::Monitor};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
    Ended,
    Error,
}

#[derive(Clone, Debug, Default)]
pub struct PlaybackState {
    pub status: Status,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub error: Option<String>,
    pub output_id: Option<String>,
    pub output_rate: Option<u32>,
}

pub(crate) enum Command {
    Open(PathBuf),
    Pause(bool),
    Seek(Duration),
    Stop,
    Shutdown,
    DefaultChanged,
    Disconnected(String),
}

struct Handle {
    sender: Sender<Command>,
    state: Arc<Mutex<PlaybackState>>,
    volume: Arc<AtomicU32>,
}
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.sender.send(Command::Shutdown);
    }
}

#[derive(Clone)]
pub struct Player(Arc<Handle>);
impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}
impl Player {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(PlaybackState::default()));
        let volume = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let handle = Handle {
            sender: tx.clone(),
            state: state.clone(),
            volume: volume.clone(),
        };
        thread::spawn(move || {
            let monitor = Monitor::new(tx);
            Worker {
                state,
                volume,
                monitor,
                path: None,
                session: None,
            }
            .run(rx);
        });
        Self(Arc::new(handle))
    }
    pub fn open(&self, path: PathBuf) {
        let _ = self.0.sender.send(Command::Open(path));
    }
    pub fn set_paused(&self, paused: bool) {
        let _ = self.0.sender.send(Command::Pause(paused));
    }
    pub fn seek(&self, to: Duration) {
        let _ = self.0.sender.send(Command::Seek(to));
    }
    pub fn stop(&self) {
        let _ = self.0.sender.send(Command::Stop);
    }
    pub fn set_volume(&self, slider: f32) {
        if slider.is_finite() {
            let gain = slider.clamp(0.0, 1.0).powi(3);
            self.0.volume.store(gain.to_bits(), Relaxed);
        }
    }
    pub fn state(&self) -> PlaybackState {
        self.0.state.lock().unwrap().clone()
    }
}

struct Worker {
    state: Arc<Mutex<PlaybackState>>,
    volume: Arc<AtomicU32>,
    monitor: windows::core::Result<Monitor>,
    path: Option<PathBuf>,
    session: Option<Session>,
}

impl Worker {
    fn run(mut self, rx: Receiver<Command>) {
        loop {
            let active =
                self.session.is_some() && self.state.lock().unwrap().status == Status::Playing;
            let result = if active {
                match rx.recv_timeout(Duration::from_millis(8)) {
                    Ok(c) => Some(c),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => break,
                }
            };
            if matches!(result, Some(Command::Shutdown)) {
                break;
            }
            let action = match result {
                Some(c) => self.command(c),
                None => self.pump(),
            };
            if let Err(e) = action {
                eprintln!("Weiwan audio: {e:#}");
                self.session = None;
                let mut state = self.state.lock().unwrap();
                state.status = Status::Error;
                state.output_id = None;
                state.output_rate = None;
                state.error = Some(
                    match e.downcast_ref::<OutputError>() {
                        Some(_) => "没有可用的音频输出设备",
                        None => "无法播放这首歌，请检查文件或音频格式",
                    }
                    .into(),
                );
            }
        }
    }

    fn command(&mut self, cmd: Command) -> Result<()> {
        if let Some(session) = &self.session {
            self.state.lock().unwrap().position = session.position();
        }
        let state = self.state.lock().unwrap().clone();
        match cmd {
            Command::Open(path) => {
                self.path = Some(path);
                *self.state.lock().unwrap() = PlaybackState {
                    status: Status::Loading,
                    ..Default::default()
                };
                self.rebuild(Duration::ZERO, false)?;
            }
            Command::Seek(to) if self.path.is_some() => {
                let paused = state.status != Status::Playing;
                if state.duration.is_some_and(|d| to >= d) {
                    self.session = None;
                    let mut st = self.state.lock().unwrap();
                    st.position = st.duration.unwrap();
                    st.status = Status::Ended;
                } else {
                    self.rebuild(to, paused)?;
                }
            }
            Command::Pause(paused) if self.path.is_some() => {
                if let Some(current) = &self.session {
                    if paused {
                        current.stream.pause()?;
                    } else {
                        current.stream.play()?;
                    }
                    self.state.lock().unwrap().status = if paused {
                        Status::Paused
                    } else {
                        Status::Playing
                    };
                } else if !paused {
                    let at = if state.status == Status::Ended {
                        Duration::ZERO
                    } else {
                        state.position
                    };
                    self.rebuild(at, false)?;
                }
            }
            Command::Stop => {
                self.session = None;
                self.path = None;
                *self.state.lock().unwrap() = PlaybackState::default();
            }
            Command::DefaultChanged if self.session.is_some() => {
                let monitor = self.monitor.as_ref().unwrap();
                let current = &self.session.as_ref().unwrap().endpoint_id;
                if !monitor.active(current) {
                    self.disconnected();
                } else if monitor.default_id().ok().as_ref() != Some(current) {
                    self.rebuild(state.position, state.status == Status::Paused)?;
                }
            }
            Command::Disconnected(id)
                if self.session.as_ref().is_some_and(|s| s.endpoint_id == id) =>
            {
                self.disconnected()
            }
            _ => {}
        }
        Ok(())
    }

    fn disconnected(&mut self) {
        self.session = None;
        let mut state = self.state.lock().unwrap();
        state.status = Status::Paused;
        state.output_id = None;
        state.output_rate = None;
        state.error = Some("音频设备已断开，播放已暂停".into());
    }

    fn rebuild(&mut self, at: Duration, paused: bool) -> Result<()> {
        self.session = None;
        let mut reader = AudioReader::open(self.path.as_ref().unwrap())?;
        if !at.is_zero() {
            reader.seek(at)?;
        }
        let duration = reader.duration;
        let endpoint_id = self
            .monitor
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))
            .context(OutputError)?
            .default_id()
            .context(OutputError)?;
        let mut session =
            Session::new(reader, at, self.volume.clone(), endpoint_id).context(OutputError)?;
        session.fill()?;
        if !paused {
            session.stream.play().context(OutputError)?;
        }
        *self.state.lock().unwrap() = PlaybackState {
            status: if paused {
                Status::Paused
            } else {
                Status::Playing
            },
            position: at,
            duration,
            error: None,
            output_id: Some(session.endpoint_id.clone()),
            output_rate: Some(session.rate),
        };
        self.session = Some(session);
        Ok(())
    }

    fn pump(&mut self) -> Result<()> {
        let session = self.session.as_mut().unwrap();
        let position = session.position();
        self.state.lock().unwrap().position = position;
        if session.failed.load(Relaxed) {
            self.disconnected();
            return Ok(());
        }
        session.fill()?;
        if session.eof
            && session.pending.is_empty()
            && session.presented.load(Relaxed) == session.sent
        {
            self.session = None;
            self.state.lock().unwrap().status = Status::Ended;
        }
        Ok(())
    }
}

#[derive(Debug)]
struct OutputError;
impl std::fmt::Display for OutputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("opening Windows output")
    }
}
impl std::error::Error for OutputError {}

struct Session {
    reader: AudioReader,
    converter: Converter,
    endpoint_id: String,
    stream: Stream,
    ring: Producer<f32>,
    sent: u64,
    pending: Vec<f32>,
    offset: usize,
    eof: bool,
    played: Arc<AtomicU64>,
    presented: Arc<AtomicU64>,
    failed: Arc<AtomicBool>,
    channels: usize,
    rate: u32,
    base: Duration,
}
impl Session {
    fn new(
        reader: AudioReader,
        base: Duration,
        volume: Arc<AtomicU32>,
        endpoint_id: String,
    ) -> Result<Self> {
        let device = cpal::default_host()
            .default_output_device()
            .context("no default output")?;
        let supported = device.default_output_config()?;
        let config = supported.config();
        let rate = config.sample_rate.0;
        let channels = usize::from(config.channels);
        let capacity = (rate as usize / 5) * channels;
        let converter = Converter::new(reader.rate, reader.channels, rate, channels)?;
        let (ring, consumer) = RingBuffer::new(capacity);
        let played = Arc::new(AtomicU64::new(0));
        let presented = Arc::new(AtomicU64::new(0));
        let failed = Arc::new(AtomicBool::new(false));
        macro_rules! build {
            ($sample:ty) => {
                build_stream::<$sample>(
                    &device,
                    &config,
                    consumer,
                    volume,
                    played.clone(),
                    presented.clone(),
                    failed.clone(),
                )?
            };
        }
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build!(f32),
            SampleFormat::F64 => build!(f64),
            SampleFormat::I16 => build!(i16),
            SampleFormat::I24 => build!(cpal::I24),
            SampleFormat::I32 => build!(i32),
            SampleFormat::U16 => build!(u16),
            f => bail!("unsupported endpoint mix format {f}"),
        };
        Ok(Self {
            reader,
            converter,
            endpoint_id,
            stream,
            ring,
            sent: 0,
            pending: Vec::new(),
            offset: 0,
            eof: false,
            played,
            presented,
            failed,
            channels,
            rate,
            base,
        })
    }

    fn fill(&mut self) -> Result<()> {
        while self.ring.slots() > 0 {
            if self.offset < self.pending.len() {
                let (written, _) = self.ring.push_partial_slice(&self.pending[self.offset..]);
                self.offset += written.len();
                self.sent += written.len() as u64;
                if self.offset < self.pending.len() {
                    break;
                }
            }
            self.pending.clear();
            self.offset = 0;
            if self.eof {
                break;
            }
            self.pending = match self.reader.next_samples()? {
                Some(samples) => self.converter.convert(&samples)?,
                None => {
                    self.eof = true;
                    self.converter.finish()?
                }
            };
        }
        Ok(())
    }
    fn position(&self) -> Duration {
        let frames = self.played.load(Relaxed) / self.channels as u64;
        let position = self.base + Duration::from_secs_f64(frames as f64 / self.rate as f64);
        self.reader
            .duration
            .map_or(position, |length| position.min(length))
    }
}

fn build_stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut consumer: Consumer<f32>,
    gain: Arc<AtomicU32>,
    played: Arc<AtomicU64>,
    presented: Arc<AtomicU64>,
    failed: Arc<AtomicBool>,
) -> Result<Stream> {
    let samples_per_second = f64::from(config.sample_rate.0) * f64::from(config.channels);
    let mut last_audio_end = None;
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], info| {
            let volume = f32::from_bits(gain.load(Relaxed));
            let mut n = 0;
            for sample in data {
                if let Ok(v) = consumer.pop() {
                    *sample = T::from_sample((v * volume).clamp(-1.0, 1.0));
                    n += 1;
                } else {
                    *sample = T::EQUILIBRIUM;
                }
            }
            let clock = info.timestamp();
            if n > 0 {
                played.fetch_add(n, Relaxed);
                let length = Duration::from_secs_f64(n as f64 / samples_per_second);
                last_audio_end = clock.playback.add(length);
            } else if last_audio_end.is_some_and(|end| clock.callback >= end) {
                // The last samples have reached the endpoint. Dropping the stream any
                // earlier would discard samples already queued in the WASAPI buffer.
                presented.store(played.load(Relaxed), Relaxed);
                last_audio_end = None;
            }
        },
        move |_| {
            failed.store(true, Relaxed);
        },
        None,
    )?)
}
