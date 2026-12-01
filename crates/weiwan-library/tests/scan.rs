use std::{fs, io};
use tempfile::tempdir;
use weiwan_library::{load_embedded_cover, scan};

#[test]
fn scans_unicode_audio_reads_properties_and_resolves_local_sidecars() -> io::Result<()> {
    let root = tempdir()?;
    let album = root.path().join("音楽 🌙");
    fs::create_dir(&album)?;
    // One second of mono, unsigned 8-bit PCM at 8000 Hz.
    let mut wav = Vec::from(&b"RIFF"[..]);
    wav.extend(8036_u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(8000_u32.to_le_bytes());
    wav.extend(8000_u32.to_le_bytes());
    wav.extend([1, 0, 8, 0]);
    wav.extend(b"data");
    wav.extend(8000_u32.to_le_bytes());
    wav.resize(8044, 128);
    let song = album.join("夜に駆ける.WAV");
    fs::write(&song, &wav)?;
    fs::write(root.path().join("mislabeled.flac"), &wav)?;
    let lrc = album.join("夜に駆ける.LRC");
    fs::write(&lrc, "[00:00.00]歌词")?;
    let cover = album.join("Cover.JPG");
    fs::write(&cover, b"sidecar")?;
    fs::write(root.path().join("unrelated.txt"), b"")?;
    fs::write(root.path().join("missing-tags.flac"), b"")?;

    let tracks = scan(root.path())?;
    assert_eq!(tracks.len(), 3);
    assert_eq!(
        tracks
            .iter()
            .find(|track| track.title == "mislabeled")
            .unwrap()
            .duration_ms,
        Some(1000)
    );
    let track = tracks.iter().find(|track| track.path == song).unwrap();
    assert_eq!(track.title, "夜に駆ける");
    assert_eq!(track.duration_ms, Some(1000));
    assert_eq!(track.lrc.as_ref(), Some(&lrc));
    assert_eq!(track.cover.as_ref(), Some(&cover));
    assert!(load_embedded_cover(&song).is_none());
    assert_eq!(fs::read(song)?, wav);
    let other = tracks
        .iter()
        .find(|track| track.title == "missing-tags")
        .unwrap();
    assert!(other.cover.is_none() && other.lrc.is_none() && other.duration_ms.is_none());
    Ok(())
}

#[test]
fn distinguishes_empty_and_inaccessible_roots() -> io::Result<()> {
    let root = tempdir()?;
    assert!(scan(root.path())?.is_empty());
    assert_eq!(
        scan(&root.path().join("missing")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    Ok(())
}
