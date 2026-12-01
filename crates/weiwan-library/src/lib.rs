use lofty::config::ParseOptions;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::Accessor;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A local audio candidate. Decoder support is determined by each playback engine.
#[derive(Clone, Debug)]
pub struct TrackFile {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: Option<u64>,
    pub lrc: Option<PathBuf>,
    pub cover: Option<PathBuf>,
}

/// Read the selected tree on a worker thread. Directory links are never traversed.
pub fn scan(root: &Path) -> io::Result<Vec<TrackFile>> {
    let mut tracks = Vec::new();
    let mut directories = vec![root.to_owned()];
    while let Some(directory) = directories.pop() {
        let mut audio = Vec::new();
        let mut lyrics = HashMap::new();
        let mut covers = HashMap::new();
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(err) if directory == root => return Err(err),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                // DirEntry doesn't follow symlinks or Windows junctions. Cloud
                // directories can be ordinary directories with a reparse tag.
                directories.push(entry.path());
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let path = entry.path();
            let extension = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default();
            match extension.to_ascii_lowercase().as_str() {
                "mp3" | "flac" | "m4a" | "aac" | "wav" | "ogg" | "oga" | "opus" => audio.push(path),
                "lrc" => {
                    if let Some(stem) = path.file_stem() {
                        lyrics.insert(stem_key(stem), path);
                    }
                }
                "jpg" | "png" => {
                    covers.insert(
                        entry.file_name().to_string_lossy().to_ascii_lowercase(),
                        path,
                    );
                }
                _ => {}
            }
        }
        let cover = [
            "cover.jpg",
            "cover.png",
            "folder.jpg",
            "folder.png",
            "front.jpg",
            "front.png",
        ]
        .iter()
        .find_map(|name| covers.get(*name));
        for path in audio {
            let stem = path.file_stem().unwrap_or_default();
            let lrc = lyrics.get(&stem_key(stem)).cloned();
            let mut track = TrackFile {
                title: stem.to_string_lossy().into_owned(),
                artist: String::new(),
                album: String::new(),
                duration_ms: None,
                cover: cover.cloned(),
                lrc,
                path,
            };
            read_metadata(&mut track);
            tracks.push(track);
        }
    }
    tracks.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(tracks)
}

fn stem_key(stem: &std::ffi::OsStr) -> OsString {
    #[cfg(windows)]
    return OsString::from(stem.to_string_lossy().to_lowercase());
    #[cfg(not(windows))]
    return stem.to_owned();
}

fn read_tagged(path: &Path, options: ParseOptions) -> Option<TaggedFile> {
    Probe::open(path)
        .ok()?
        .options(options)
        .guess_file_type()
        .ok()?
        .read()
        .ok()
}

fn read_metadata(track: &mut TrackFile) {
    let Some(file) = read_tagged(&track.path, ParseOptions::new().read_cover_art(false)) else {
        return;
    };
    let duration = file.properties().duration();
    if !duration.is_zero() {
        track.duration_ms = Some(duration.as_millis() as u64);
    }
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        if let Some(title) = tag.title().filter(|s| !s.trim().is_empty()) {
            track.title = title.into_owned();
        }
        track.artist = tag.artist().unwrap_or_default().into_owned();
        track.album = tag.album().unwrap_or_default().into_owned();
    }
}

/// Read only when a visible row requests its thumbnail, off the UI thread.
pub fn load_embedded_cover(path: &Path) -> Option<Vec<u8>> {
    let file = read_tagged(path, ParseOptions::new().read_properties(false))?;
    let mut pictures = file.tags().iter().flat_map(|tag| tag.pictures());
    let picture = pictures
        .clone()
        .find(|picture| picture.pic_type() == PictureType::CoverFront)
        .or_else(|| pictures.next())?;
    Some(picture.data().to_vec())
}
