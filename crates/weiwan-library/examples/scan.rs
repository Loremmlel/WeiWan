use std::{env, io, path::PathBuf, time::Instant};
use weiwan_library::scan;

fn main() -> io::Result<()> {
    let root = env::args_os().nth(1).map(PathBuf::from).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "usage: scan <music-directory>")
    })?;
    let started = Instant::now();
    let tracks = scan(&root)?;
    println!(
        "tracks={} with_artist={} with_album={} with_duration={} sidecar_lrc={} folder_cover={} scan_ms={}",
        tracks.len(),
        tracks.iter().filter(|t| !t.artist.is_empty()).count(),
        tracks.iter().filter(|t| !t.album.is_empty()).count(),
        tracks.iter().filter(|t| t.duration_ms.is_some()).count(),
        tracks.iter().filter(|t| t.lrc.is_some()).count(),
        tracks.iter().filter(|t| t.cover.is_some()).count(),
        started.elapsed().as_millis()
    );
    Ok(())
}
