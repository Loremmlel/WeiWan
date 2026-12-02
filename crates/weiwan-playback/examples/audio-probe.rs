//! `audio-probe decode|play|smoke|route <file>...`, or `audio-probe devices`.
use anyhow::{Result, bail, ensure};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use weiwan_playback::{AudioReader, Converter};

fn decode(path: &Path, deadline: Instant) -> Result<()> {
    let mut reader = AudioReader::open(path)?;
    let mut convert = Converter::new(reader.rate, reader.channels, 48000, 2)?;
    let mut source_frames = 0usize;
    let mut output_frames = 0usize;
    let mut signal = (reader.rate, reader.channels);
    let mut frames_in_signal = 0usize;
    let mut expected = 0usize;
    let frames_at_48k =
        |frames: usize, rate: u32| (frames as f64 * 48000.0 / f64::from(rate)).round() as usize;
    let mut peak = 0f32;
    while let Some(data) = reader.next_samples()? {
        ensure!(
            Instant::now() < deadline,
            "three-minute probe limit reached"
        );
        if signal != (reader.rate, reader.channels) {
            expected += frames_at_48k(frames_in_signal, signal.0);
            frames_in_signal = 0;
            signal = (reader.rate, reader.channels);
        }
        let frames = data.len() / reader.channels;
        source_frames += frames;
        frames_in_signal += frames;
        let out = convert.convert_packet(reader.rate, reader.channels, &data)?;
        ensure!(out.iter().all(|v| v.is_finite()), "invalid PCM");
        for value in &out {
            peak = peak.max(value.abs());
        }
        output_frames += out.len() / 2;
    }
    output_frames += convert.finish()?.len() / 2;
    expected += frames_at_48k(frames_in_signal, signal.0);
    ensure!(
        expected == output_frames && expected > 0,
        "wrong decoded duration"
    );
    println!(
        "codec={} source={} Hz x {} frames={} output=48000 Hz x 2 frames={} peak={:.4}",
        reader.codec, reader.rate, reader.channels, source_frames, output_frames, peak
    );
    Ok(())
}

#[cfg(windows)]
fn play(
    player: &weiwan_playback::Player,
    path: &Path,
    mode: &std::ffi::OsStr,
    deadline: Instant,
) -> Result<()> {
    use std::thread::sleep;
    use weiwan_playback::{PlaybackState, Status};
    fn wait(
        player: &weiwan_playback::Player,
        until: Instant,
        check: impl Fn(&PlaybackState) -> bool,
    ) -> Result<PlaybackState> {
        loop {
            let state = player.state();
            ensure!(Instant::now() < until, "timeout in {:?}", state.status);
            if check(&state) {
                return Ok(state);
            }
            if state.status == Status::Error {
                bail!("{:?}", state.error);
            }
            sleep(Duration::from_millis(15).min(until.saturating_duration_since(Instant::now())));
        }
    }
    let step_deadline = || deadline.min(Instant::now() + Duration::from_secs(10));
    player.stop();
    wait(player, step_deadline(), |s| s.status == Status::Idle)?;
    player.open(path.to_owned());
    let started = wait(player, step_deadline(), |s| {
        s.status == Status::Playing && !s.position.is_zero()
    })?;
    println!(
        "playing on {:?}, {} Hz, duration {:?}",
        started.output_id,
        started.output_rate.unwrap(),
        started.duration
    );
    if mode == "route" {
        let moved = wait(player, step_deadline(), |s| {
            s.status == Status::Playing
                && s.output_id.is_some()
                && s.output_id != started.output_id
                && s.position > started.position
        })?;
        player.set_paused(true);
        let paused = wait(player, step_deadline(), |s| s.status == Status::Paused)?;
        println!(
            "switched playing to {:?} at {:.3}s; paused, restore original output",
            moved.output_id,
            moved.position.as_secs_f64()
        );
        let restored = wait(player, step_deadline(), |s| {
            s.status == Status::Paused && s.output_id == started.output_id
        })?;
        ensure!(
            paused.position.abs_diff(restored.position) < Duration::from_millis(100),
            "position lost on switch"
        );
        player.set_paused(false);
        wait(player, step_deadline(), |s| {
            s.position > restored.position + Duration::from_millis(120)
        })?;
        println!(
            "restored original output while paused at {:.3}s and resumed",
            restored.position.as_secs_f64()
        );
    } else if mode == "smoke" {
        player.set_paused(true);
        let paused = wait(player, step_deadline(), |s| s.status == Status::Paused)?;
        sleep(Duration::from_millis(120).min(deadline.saturating_duration_since(Instant::now())));
        ensure!(
            player.state().position == paused.position,
            "paused position advanced"
        );
        let to = Duration::from_millis(250);
        player.seek(to);
        wait(player, step_deadline(), |s| {
            s.status == Status::Paused && s.position == to
        })?;
        player.set_paused(false);
        wait(player, step_deadline(), |s| {
            s.position > to + Duration::from_millis(150)
        })?;
        player.stop();
        wait(player, step_deadline(), |s| s.status == Status::Idle)?;
        println!("pause, seek, resume, stop verified");
    } else {
        let now = Instant::now();
        let until = if let Some(duration) = started.duration {
            let remaining = duration.saturating_sub(started.position);
            ensure!(
                remaining <= deadline.saturating_duration_since(now),
                "use a shorter sample for the three-minute playback test"
            );
            deadline.min(now + remaining + Duration::from_secs(10))
        } else {
            deadline
        };
        let end = wait(player, until, |s| s.status == Status::Ended)?;
        println!(
            "ended at {:.3}s, output {:?}",
            end.position.as_secs_f64(),
            end.output_id
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().unwrap_or_default();
    #[cfg(windows)]
    if mode == "devices" {
        use cpal::traits::{DeviceTrait, HostTrait};
        let host = cpal::default_host();
        println!(
            "default: {:?}",
            host.default_output_device().and_then(|d| d.name().ok())
        );
        for device in host.output_devices()? {
            println!("{} {:?}", device.name()?, device.default_output_config()?);
        }
        return Ok(());
    }
    let files: Vec<_> = args.collect();
    ensure!(
        !files.is_empty(),
        "audio-probe decode|play|smoke|route <file>... or audio-probe devices"
    );
    #[cfg(windows)]
    let player = (mode == "play" || mode == "smoke" || mode == "route").then(|| {
        let p = weiwan_playback::Player::new();
        p.set_volume(if mode == "route" {
            0.0
        } else {
            0.025_f32.cbrt()
        });
        p
    });
    let mut errors = 0;
    for path in files {
        ensure!(
            Instant::now() < deadline,
            "three-minute probe limit reached"
        );
        let path = Path::new(&path);
        print!("{}: ", path.display());
        let result = if mode == "decode" {
            decode(path, deadline)
        } else {
            #[cfg(windows)]
            if let Some(p) = &player {
                play(p, path, &mode, deadline)
            } else {
                bail!("unknown mode");
            }
            #[cfg(not(windows))]
            bail!("playback probe requires Windows");
        };
        if let Err(e) = result {
            println!("error: {e:#}");
            errors += 1;
        }
    }
    ensure!(errors == 0, "{errors} failed");
    Ok(())
}
