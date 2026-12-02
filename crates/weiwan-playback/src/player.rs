use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackErrorKind {
    Missing,
    Permission,
    Decode,
    Output,
    Disconnected,
    Seek,
}
#[derive(Clone, Debug, Default)]
pub struct PlaybackState {
    pub status: Status,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub error: Option<String>,
    pub error_kind: Option<PlaybackErrorKind>,
    pub output_id: Option<String>,
    pub output_rate: Option<u32>,
    /// Announced when the output callback consumes the first frame of a prepared occurrence.
    pub transition: Option<(u64, u128)>,
}

pub(crate) enum Command {
    Open(u64, PathBuf, Duration),
    Pause(u64, bool),
    Seek(u64, Duration),
    Stop(u64),
    Shutdown,
    Successor(u64),
    Prepared(u64, u128, PathBuf, Box<AudioReader>),
    DefaultChanged,
    Disconnected(String),
}

#[derive(Clone, Copy)]
enum Pending {
    Open(Duration),
    Seek(Duration),
    Stop,
    Pause,
}

#[derive(Default)]
struct Requests {
    serial: u64,
    pending: Option<Pending>,
}

impl Requests {
    fn finish(&mut self, serial: u64) {
        if self.serial == serial {
            self.pending = None;
        }
    }
}

#[derive(Default)]
struct Prefetch {
    state: Mutex<PrefetchState>,
    wake: Condvar,
}
#[derive(Default)]
struct PrefetchState {
    generation: u64,
    next: Option<(u128, PathBuf)>,
    closed: bool,
}
impl Prefetch {
    fn run(&self, tx: Sender<Command>) {
        loop {
            let mut state = self.state.lock().unwrap();
            state = self
                .wake
                .wait_while(state, |s| s.next.is_none() && !s.closed)
                .unwrap();
            if state.closed {
                return;
            }
            let generation = state.generation;
            let (id, path) = state.next.take().unwrap();
            drop(state);
            if let Ok(reader) = AudioReader::open(&path) {
                let state = self.state.lock().unwrap();
                if !state.closed && state.generation == generation {
                    let _ = tx.send(Command::Prepared(generation, id, path, Box::new(reader)));
                }
            }
        }
    }
}

struct Handle {
    sender: Sender<Command>,
    state: Arc<Mutex<PlaybackState>>,
    volume: Arc<AtomicU32>,
    requests: Arc<Mutex<Requests>>,
    prefetch: Arc<Prefetch>,
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.prefetch.state.lock().unwrap().closed = true;
        self.prefetch.wake.notify_one();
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
        let requests = Arc::new(Mutex::new(Requests::default()));
        let prefetch = Arc::new(Prefetch::default());
        let worker = prefetch.clone();
        let prepared = tx.clone();
        thread::spawn(move || worker.run(prepared));
        let handle = Handle {
            sender: tx.clone(),
            state: state.clone(),
            volume: volume.clone(),
            requests: requests.clone(),
            prefetch,
        };
        thread::spawn(move || {
            let monitor = Monitor::new(tx);
            Worker {
                state,
                volume,
                requests,
                monitor,
                hint: 0,
                path: None,
                session: None,
            }
            .run(rx);
        });
        Self(Arc::new(handle))
    }
    pub fn open(&self, path: PathBuf) {
        self.open_at(path, Duration::ZERO);
    }
    pub fn open_at(&self, path: PathBuf, position: Duration) {
        self.request(Pending::Open(position), |serial| {
            Command::Open(serial, path, position)
        });
    }
    pub fn prepare_next(&self, next: Option<(u128, PathBuf)>) {
        let mut state = self.0.prefetch.state.lock().unwrap();
        state.generation = state.generation.wrapping_add(1);
        state.next = next;
        let _ = self.0.sender.send(Command::Successor(state.generation));
        self.0.prefetch.wake.notify_one();
    }
    pub fn set_paused(&self, paused: bool) {
        self.request(Pending::Pause, |serial| Command::Pause(serial, paused));
    }
    pub fn seek(&self, to: Duration) {
        self.request(Pending::Seek(to), |serial| Command::Seek(serial, to));
    }
    pub fn stop(&self) {
        self.request(Pending::Stop, Command::Stop);
    }
    fn request(&self, pending: Pending, command: impl FnOnce(u64) -> Command) {
        let _prefetch = matches!(pending, Pending::Open(_) | Pending::Stop | Pending::Seek(_))
            .then(|| {
                let mut state = self.0.prefetch.state.lock().unwrap();
                state.generation = state.generation.wrapping_add(1);
                state.next = None;
                state
            });
        let mut requests = self.0.requests.lock().unwrap();
        requests.serial = requests.serial.wrapping_add(1);
        if self.0.sender.send(command(requests.serial)).is_ok() {
            // A pause/resume queued behind a seek still displays that seek target.
            requests.pending = Some(match (pending, requests.pending) {
                (Pending::Pause, Some(previous @ (Pending::Seek(_) | Pending::Open(_)))) => {
                    previous
                }
                _ => pending,
            });
        }
    }
    pub fn set_volume(&self, slider: f32) {
        if slider.is_finite() {
            let gain = slider.clamp(0.0, 1.0).powi(3);
            self.0.volume.store(gain.to_bits(), Relaxed);
        }
    }
    pub fn state(&self) -> PlaybackState {
        let requests = self.0.requests.lock().unwrap();
        match requests.pending {
            Some(Pending::Open(position)) => PlaybackState {
                status: Status::Loading,
                position,
                ..Default::default()
            },
            Some(pending @ (Pending::Seek(_) | Pending::Pause)) => {
                let mut state = self.0.state.lock().unwrap().clone();
                state.status = Status::Loading;
                state.error = None;
                state.error_kind = None;
                if let Pending::Seek(to) = pending {
                    state.position = to;
                }
                state
            }
            Some(Pending::Stop) => PlaybackState::default(),
            None => self.0.state.lock().unwrap().clone(),
        }
    }
}

struct Worker {
    state: Arc<Mutex<PlaybackState>>,
    volume: Arc<AtomicU32>,
    requests: Arc<Mutex<Requests>>,
    monitor: windows::core::Result<Monitor>,
    hint: u64,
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
            let completed = match &result {
                Some(
                    Command::Open(id, _, _)
                    | Command::Seek(id, _)
                    | Command::Pause(id, _)
                    | Command::Stop(id),
                ) => Some(*id),
                _ => None,
            };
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
                state.error_kind = Some(if e.is::<OutputError>() {
                    PlaybackErrorKind::Output
                } else {
                    match e.downcast_ref::<std::io::Error>().map(std::io::Error::kind) {
                        Some(std::io::ErrorKind::NotFound) => PlaybackErrorKind::Missing,
                        Some(std::io::ErrorKind::PermissionDenied) => PlaybackErrorKind::Permission,
                        _ => PlaybackErrorKind::Decode,
                    }
                });
                state.error = Some(
                    match e.downcast_ref::<OutputError>() {
                        Some(_) => "没有可用的音频输出设备",
                        None => "无法播放这首歌，请检查文件或音频格式",
                    }
                    .into(),
                );
            }
            if let Some(serial) = completed {
                self.requests.lock().unwrap().finish(serial);
            }
        }
    }

    fn command(&mut self, cmd: Command) -> Result<()> {
        self.update_boundary();
        if let Some(session) = &self.session {
            self.state.lock().unwrap().position = session.position();
        }
        let state = self.state.lock().unwrap().clone();
        match cmd {
            Command::Open(_, path, position) => {
                self.hint = 0;
                self.session = None;
                self.path = Some(path);
                *self.state.lock().unwrap() = PlaybackState {
                    status: Status::Loading,
                    position,
                    ..Default::default()
                };
                self.rebuild(position, false)?;
            }
            Command::Successor(hint) => {
                self.hint = hint;
                if self.session.as_ref().is_some_and(|s| s.boundary.is_some()) {
                    // Superseded samples are already buffered. Recreate the ring at the audible position.
                    self.rebuild(state.position, state.status == Status::Paused)?;
                }
                if let Some(s) = &mut self.session {
                    s.next = None;
                }
            }
            Command::Prepared(hint, id, path, reader) if hint == self.hint => {
                if let Some(s) = &mut self.session {
                    s.next = Some((hint, id, path, reader));
                }
            }
            Command::Seek(_, to) if self.path.is_some() => {
                self.hint = 0;
                let paused = state.status != Status::Playing;
                if state.duration.is_some_and(|d| to >= d) {
                    self.session = None;
                    let mut st = self.state.lock().unwrap();
                    st.position = st.duration.unwrap();
                    st.status = Status::Ended;
                    st.error = None;
                    st.error_kind = None;
                } else if let Err(error) = self.rebuild(to, paused) {
                    if self.session.is_none() {
                        self.state.lock().unwrap().position = to;
                        return Err(error);
                    }
                    eprintln!("Weiwan seek: {error:#}");
                    let mut state = self.state.lock().unwrap();
                    state.error_kind = Some(PlaybackErrorKind::Seek);
                    state.error = Some("无法跳转到这个位置".into());
                }
            }
            Command::Pause(_, paused) if self.path.is_some() => {
                if let Some(current) = &self.session {
                    if paused {
                        current.stream.pause().context(OutputError)?;
                    } else {
                        current.stream.play().context(OutputError)?;
                    }
                    let mut state = self.state.lock().unwrap();
                    state.error = None;
                    state.error_kind = None;
                    state.status = if paused {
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
            Command::Stop(_) => {
                self.hint = 0;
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
        state.error_kind = Some(PlaybackErrorKind::Disconnected);
        state.error = Some("音频设备已断开，播放已暂停".into());
    }

    fn rebuild(&mut self, at: Duration, paused: bool) -> Result<()> {
        let mut reader = AudioReader::open(self.path.as_ref().unwrap())?;
        if !at.is_zero() {
            reader.seek(at)?;
        }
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
            if let Some(old) = &self.session {
                old.stream.pause().context(OutputError)?;
            }
            if let Err(error) = session.stream.play() {
                if let Some(old) = &self.session {
                    old.stream.play().context(OutputError)?;
                }
                return Err(error).context(OutputError);
            }
        }
        let transition = self.state.lock().unwrap().transition;
        *self.state.lock().unwrap() = PlaybackState {
            transition,
            status: if paused {
                Status::Paused
            } else {
                Status::Playing
            },
            position: at,
            duration: session.duration,
            error: None,
            error_kind: None,
            output_id: Some(session.endpoint_id.clone()),
            output_rate: Some(session.rate),
        };
        self.session = Some(session);
        Ok(())
    }

    fn update_boundary(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if let Some(b) = &session.boundary
            && session.played.load(Relaxed) > b.at
        {
            let boundary = session.boundary.take().unwrap();
            session.start_sample = boundary.at;
            session.base = Duration::ZERO;
            session.duration = session.reader.duration;
            self.path = Some(boundary.path);
            let mut state = self.state.lock().unwrap();
            state.transition = Some((boundary.hint, boundary.id));
            state.duration = session.duration;
            state.position = session.position();
        }
    }
    fn pump(&mut self) -> Result<()> {
        let session = self.session.as_mut().unwrap();
        if session.failed.load(Relaxed) {
            self.disconnected();
            return Ok(());
        }
        session.fill()?;
        self.update_boundary();
        let session = self.session.as_mut().unwrap();
        let mut state = self.state.lock().unwrap();
        state.position = session.position();
        state.duration = session.duration;
        if session.eof
            && session.pending.is_empty()
            && session.presented.load(Relaxed) == session.sent
        {
            self.session = None;
            state.status = Status::Ended;
            state.error = None;
            state.error_kind = None;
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

struct Boundary {
    hint: u64,
    id: u128,
    path: PathBuf,
    at: u64,
}
struct Session {
    next: Option<(u64, u128, PathBuf, Box<AudioReader>)>,
    boundary: Option<Boundary>,
    start_sample: u64,
    duration: Option<Duration>,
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
            next: None,
            boundary: None,
            start_sample: 0,
            duration: reader.duration,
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
        while self.ring.slots() >= self.channels {
            if self.offset < self.pending.len() {
                let written =
                    write_frames(&mut self.ring, &self.pending[self.offset..], self.channels);
                self.offset += written;
                self.sent += written as u64;
                if self.offset < self.pending.len() {
                    break;
                }
            }
            self.pending.clear();
            self.offset = 0;
            if self.eof {
                let Some((hint, id, path, reader)) = self.next.take() else {
                    break;
                };
                self.converter =
                    Converter::new(reader.rate, reader.channels, self.rate, self.channels)?;
                self.reader = *reader;
                self.eof = false;
                self.boundary = Some(Boundary {
                    hint,
                    id,
                    path,
                    at: self.sent,
                });
            }
            self.pending = match self.reader.next_samples()? {
                Some(samples) => self.converter.convert_packet(
                    self.reader.rate,
                    self.reader.channels,
                    &samples,
                )?,
                None => {
                    self.eof = true;
                    self.converter.finish()?
                }
            };
        }
        Ok(())
    }
    fn position(&self) -> Duration {
        let frames =
            self.played.load(Relaxed).saturating_sub(self.start_sample) / self.channels as u64;
        let position = self.base + Duration::from_secs_f64(frames as f64 / self.rate as f64);
        self.duration
            .map_or(position, |length| position.min(length))
    }
}

fn write_frames(ring: &mut Producer<f32>, input: &[f32], channels: usize) -> usize {
    let n = ring.slots().min(input.len()) / channels * channels;
    if n > 0 && ring.push_entire_slice(&input[..n]).is_ok() {
        n
    } else {
        0
    }
}

fn render_frames<T: SizedSample + FromSample<f32>>(
    ring: &mut Consumer<f32>,
    output: &mut [T],
    channels: usize,
    gain: f32,
) -> usize {
    let n = ring.slots().min(output.len()) / channels * channels;
    if n > 0
        && let Ok(chunk) = ring.read_chunk(n)
    {
        let (head, tail) = chunk.as_slices();
        for (out, &sample) in output.iter_mut().zip(head.iter().chain(tail)) {
            *out = T::from_sample((sample * gain).clamp(-1.0, 1.0));
        }
        chunk.commit_all();
        output[n..].fill(T::EQUILIBRIUM);
        return n;
    }
    output.fill(T::EQUILIBRIUM);
    0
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
    let channels = usize::from(config.channels);
    let mut last_audio_end = None;
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], info| {
            let volume = f32::from_bits(gain.load(Relaxed));
            let n = render_frames(&mut consumer, data, channels, volume) as u64;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn underrun_and_wrap_preserve_interleaved_frames() {
        for channels in [2, 6] {
            let (mut producer, mut consumer) = RingBuffer::new(channels * 3 + 1);
            let frame: Vec<_> = (0..channels).map(|i| (i + 1) as f32 / 10.).collect();
            let source = frame.repeat(5);
            assert_eq!(write_frames(&mut producer, &source, channels), channels * 3);
            let mut first = vec![0.; channels + 1];
            assert_eq!(
                render_frames(&mut consumer, &mut first, channels, 1.),
                channels
            );
            assert_eq!(&first[..channels], frame);
            assert_eq!(first[channels], 0.);
            assert_eq!(write_frames(&mut producer, &source, channels), channels);
            let mut output = vec![1.; channels * 4];
            assert_eq!(
                render_frames(&mut consumer, &mut output, channels, 1.),
                channels * 3
            );
            assert_eq!(&output[..channels * 3], frame.repeat(3));
            assert!(output[channels * 3..].iter().all(|s| *s == 0.));
            assert_eq!(write_frames(&mut producer, &frame, channels), channels);
            assert_eq!(
                render_frames(&mut consumer, &mut output, channels, 1.),
                channels
            );
            assert_eq!(&output[..channels], frame);
        }
    }

    #[test]
    fn open_and_stop_cancel_superseded_prefetch_jobs() {
        let (sender, rx) = mpsc::channel();
        let player = Player(Arc::new(Handle {
            sender,
            state: Arc::default(),
            volume: Arc::default(),
            requests: Arc::default(),
            prefetch: Arc::default(),
        }));
        for i in 1..=50 {
            player.prepare_next(Some((i, "next.wav".into())));
        }
        let generation = player.0.prefetch.state.lock().unwrap().generation;
        assert_eq!(
            player
                .0
                .prefetch
                .state
                .lock()
                .unwrap()
                .next
                .as_ref()
                .unwrap()
                .0,
            50
        );
        let target = Duration::from_secs(7);
        player.open_at("other.wav".into(), target);
        assert_eq!(player.state().position, target);
        let state = player.0.prefetch.state.lock().unwrap();
        assert!(state.generation > generation && state.next.is_none());
        drop(state);
        player.prepare_next(Some((51, "new.wav".into())));
        player.stop();
        assert!(player.0.prefetch.state.lock().unwrap().next.is_none());
        assert!(matches!(rx.try_iter().last(), Some(Command::Stop(_))));
    }

    #[test]
    fn a_failed_endpoint_open_preserves_the_requested_retry_position() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/audio/silence-44100.flac");
        let at = Duration::from_millis(350);
        let (tx, rx) = mpsc::channel();
        tx.send(Command::Open(1, path, at)).unwrap();
        tx.send(Command::Shutdown).unwrap();
        let state = Arc::new(Mutex::new(PlaybackState::default()));
        Worker {
            state: state.clone(),
            volume: Arc::default(),
            requests: Arc::default(),
            monitor: Err(windows::core::Error::empty()),
            hint: 0,
            path: None,
            session: None,
        }
        .run(rx);
        let state = state.lock().unwrap();
        assert_eq!(
            (state.status, state.error_kind, state.position),
            (Status::Error, Some(PlaybackErrorKind::Output), at)
        );
    }

    #[test]
    fn only_latest_request_can_expose_terminal_state_or_finish_a_seek() {
        let (sender, rx) = mpsc::channel();
        let requests = Arc::new(Mutex::new(Requests::default()));
        let state = Arc::new(Mutex::new(PlaybackState {
            status: Status::Ended,
            position: Duration::from_secs(10),
            duration: Some(Duration::from_secs(10)),
            ..Default::default()
        }));
        let player = Player(Arc::new(Handle {
            sender,
            state: state.clone(),
            requests: requests.clone(),
            volume: Arc::default(),
            prefetch: Arc::default(),
        }));
        // Hold the worker queue stalled while the UI polls or the previous item completes.
        player.open("next.wav".into());
        assert_eq!(player.state().status, Status::Loading);
        let Command::Open(open, _, _) = rx.recv().unwrap() else {
            panic!("expected open")
        };
        let target = Duration::from_secs(3);
        player.seek(target);
        let Command::Seek(seek, _) = rx.recv().unwrap() else {
            panic!("expected seek")
        };
        state.lock().unwrap().status = Status::Paused;
        requests.lock().unwrap().finish(open);
        let pending = player.state();
        assert_eq!(
            (pending.status, pending.position),
            (Status::Loading, target)
        );
        assert_eq!(pending.duration, Some(Duration::from_secs(10)));
        state.lock().unwrap().position = target;
        requests.lock().unwrap().finish(seek);
        assert_eq!(player.state().status, Status::Paused);
        assert_eq!(player.state().position, target);
        player.set_paused(false);
        assert_eq!(player.state().status, Status::Loading);
        let Command::Pause(resume, false) = rx.recv().unwrap() else {
            panic!("expected resume")
        };
        state.lock().unwrap().status = Status::Playing;
        requests.lock().unwrap().finish(resume);
        assert_eq!(player.state().status, Status::Playing);
        player.open("missing.wav".into());
        let Command::Open(open, _, _) = rx.recv().unwrap() else {
            panic!("expected open")
        };
        player.stop();
        state.lock().unwrap().status = Status::Error;
        requests.lock().unwrap().finish(open);
        assert_eq!(player.state().status, Status::Idle);
    }
}
