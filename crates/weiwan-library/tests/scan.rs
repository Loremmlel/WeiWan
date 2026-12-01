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

#[test]
fn directory_link_to_parent_is_not_traversed() -> io::Result<()> {
    let root = tempdir()?;
    let child = root.path().join("album");
    fs::create_dir(&child)?;
    fs::write(child.join("one.mp3"), [])?;
    let link = child.join("back");
    #[cfg(windows)]
    {
        // Junctions work on Windows without developer mode or elevation.
        let result = std::process::Command::new("pwsh.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command",
                "New-Item -ItemType Junction -Path $env:WEIWAN_TEST_LINK -Target $env:WEIWAN_TEST_ROOT -ErrorAction Stop | Out-Null"])
            .env("WEIWAN_TEST_LINK", &link).env("WEIWAN_TEST_ROOT", root.path()).output()?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.path(), &link)?;
    let tracks = scan(root.path())?;
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].path, child.join("one.mp3"));
    Ok(())
}

#[test]
fn unreadable_subtree_keeps_accessible_siblings() -> io::Result<()> {
    let root = tempdir()?;
    let denied = root.path().join("denied");
    fs::create_dir(&denied)?;
    fs::write(denied.join("hidden.wav"), [])?;
    fs::write(root.path().join("accessible.wav"), [])?;
    #[cfg(windows)]
    let set_access = |deny: bool| -> io::Result<()> {
        let mut cmd = std::process::Command::new("icacls.exe");
        cmd.arg(&denied);
        if deny {
            cmd.args(["/deny", "*S-1-1-0:(RD)"]);
        } else {
            cmd.args(["/remove:d", "*S-1-1-0"]);
        }
        let result = cmd.output()?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(())
    };
    #[cfg(unix)]
    let set_access = |deny: bool| {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            &denied,
            fs::Permissions::from_mode(if deny { 0 } else { 0o700 }),
        )
    };
    set_access(true)?;
    let inaccessible = fs::read_dir(&denied).is_err();
    let result = scan(root.path());
    set_access(false)?;
    #[cfg(unix)]
    if !inaccessible {
        return Ok(());
    } // Privileged Unix test runners bypass mode bits.
    assert!(inaccessible);
    let tracks = result?;
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].title, "accessible");
    Ok(())
}
