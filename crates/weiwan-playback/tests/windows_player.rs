#![cfg(windows)]

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use weiwan_playback::{PlaybackState, Player, Status};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("weiwan-playback-{}-{now}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn silent_wave(path: &Path, frames: u32, channels: u16) {
    let bytes = frames * 2 * u32::from(channels);
    let mut file = b"RIFF".to_vec();
    file.extend((36 + bytes).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend(1u16.to_le_bytes()); // PCM
    file.extend(channels.to_le_bytes());
    file.extend(48_000u32.to_le_bytes());
    file.extend((96_000u32 * u32::from(channels)).to_le_bytes());
    file.extend((2 * channels).to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend(bytes.to_le_bytes());
    file.resize(44 + bytes as usize, 0);
    fs::write(path, file).unwrap();
}

fn wait(player: &Player, condition: impl Fn(&PlaybackState) -> bool) -> PlaybackState {
    let start = Instant::now();
    loop {
        let state = player.state();
        if condition(&state) {
            return state;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out: {state:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "uses the Windows shared endpoint and silent PCM"]
fn queued_pcm_reuses_the_stream_and_reports_the_audible_occurrence() {
    let temp = Scratch::new();
    let a = temp.0.join("一.wav");
    let b = temp.0.join("二.flac");
    silent_wave(&a, 48000, 1);
    fs::write(
        &b,
        include_bytes!("../../../tests/fixtures/audio/silence-44100.flac"),
    )
    .unwrap();
    let p = Player::new();
    p.set_volume(0.);
    p.open(a);
    let first = wait(&p, |s| s.status == Status::Playing);
    p.prepare_next(Some((12, b)));
    let next = wait(&p, |s| s.transition.is_some_and(|(_, id)| id == 12));
    assert_eq!(next.status, Status::Playing);
    assert_eq!(next.output_id, first.output_id);
    assert!(next.position < Duration::from_millis(240));
    assert_eq!(next.duration, Some(Duration::from_millis(1500)));
    let last = wait(&p, |s| s.status == Status::Ended);
    assert_eq!(last.position, Duration::from_millis(1500));
}
#[test]
#[ignore = "real WASAPI endpoint and a silent six-channel WAV"]
fn six_channel_source_finishes_on_the_default_output() {
    let tmp = Scratch::new();
    let path = tmp.0.join("surround.wav");
    silent_wave(&path, 24000, 6);
    let reader = weiwan_playback::AudioReader::open(&path).unwrap();
    assert_eq!((reader.source_channels, reader.channels), (6, 2));
    let p = Player::new();
    p.set_volume(0.);
    p.open(path);
    let end = wait(&p, |s| s.status == Status::Ended);
    assert_eq!(end.position, Duration::from_millis(500));
}

#[test]
fn failed_open_reaches_error_and_stop_clears_it() {
    let scratch = Scratch::new();
    let player = Player::new();
    player.open(scratch.0.join("missing.wav"));
    assert!(wait(&player, |s| s.status == Status::Error).error.is_some());
    player.stop();
    assert_eq!(player.state().status, Status::Idle);
    assert!(player.state().error.is_none());
}

#[test]
#[ignore = "uses an available Windows shared output; all samples are silent"]
fn failed_seek_keeps_live_session_paused_or_playing_until_natural_end() {
    let scratch = Scratch::new();
    let path = scratch.0.join("song.wav");
    silent_wave(&path, 48_000 * 2, 1);
    let player = Player::new();
    player.set_volume(0.);
    player.open(path.clone());
    wait(&player, |s| {
        s.status == Status::Playing && !s.position.is_zero()
    });
    player.set_paused(true);
    wait(&player, |s| s.status == Status::Paused);
    player.seek(Duration::from_millis(150));
    let paused = wait(&player, |s| {
        s.status == Status::Paused && s.position == Duration::from_millis(150)
    });

    // The playing session owns the original handle. A reopen finds a valid
    // shorter WAV whose demuxer cannot seek to the requested position.
    fs::rename(&path, scratch.0.join("original.wav")).unwrap();
    silent_wave(&path, 480, 1);
    player.seek(Duration::from_secs(1));
    let failed = wait(&player, |s| s.error.is_some());
    assert_eq!(
        (failed.status, failed.position),
        (Status::Paused, paused.position)
    );
    assert_eq!(failed.output_id, paused.output_id);
    player.set_paused(false);
    wait(&player, |s| {
        s.status == Status::Playing && s.error.is_none()
    });
    player.seek(Duration::from_secs(1));
    let failed = wait(&player, |s| {
        s.status == Status::Playing && s.error.is_some()
    });
    wait(&player, |s| {
        s.position > failed.position + Duration::from_millis(75)
    });
    let ended = wait(&player, |s| s.status == Status::Ended);
    assert_eq!(ended.position, Duration::from_secs(2));
}
