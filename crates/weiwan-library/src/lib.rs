use lofty::config::ParseOptions;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::Accessor;
use lofty::tag::{ItemKey, TagType};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
pub mod lyrics;
pub mod paths;
pub mod tags;

/// A local audio candidate. Decoder support is determined by each playback engine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackFile {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: Option<u64>,
    pub lrc: Option<PathBuf>,
    pub cover: Option<PathBuf>,
    pub tags: tags::Details,
}

impl TrackFile {
    pub fn may_have_art(&self) -> bool {
        self.cover.is_some()
            || (!self.path.as_os_str().is_empty()
                && self.tags.status != tags::FileStatus::Missing
                && self.tags.embedded_cover != Some(false))
    }
}

/// Read the selected tree on a worker thread. Directory links are never traversed.
pub fn scan(root: &Path) -> io::Result<Vec<TrackFile>> {
    let mut tracks = Vec::new();
    visit(root, &[], |mut file| {
        read_metadata(&mut file);
        tracks.push(file);
        Ok(())
    })?;
    tracks.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(tracks)
}

/// Enumerate before opening tags so an incremental index can reuse unchanged files.
/// Inaccessible subtrees must be excluded from missing-file reconciliation.
pub fn visit(
    root: &Path,
    excluded: &[PathBuf],
    found: impl FnMut(TrackFile) -> io::Result<()>,
) -> io::Result<Vec<PathBuf>> {
    visit_controlled(root, excluded, || true, found)
}

pub fn visit_controlled(
    root: &Path,
    excluded: &[PathBuf],
    mut proceed: impl FnMut() -> bool,
    mut found: impl FnMut(TrackFile) -> io::Result<()>,
) -> io::Result<Vec<PathBuf>> {
    let mut unreadable = Vec::new();
    let mut directories = vec![root.to_owned()];
    while let Some(directory) = directories.pop() {
        if !proceed() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if excluded.iter().any(|p| paths::within(&directory, p)) {
            continue;
        }
        let mut audio = Vec::new();
        let mut lyrics = HashMap::new();
        let mut covers = HashMap::new();
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(err) if directory == root => return Err(err),
            Err(_) => {
                unreadable.push(directory);
                continue;
            }
        };
        for (index, entry) in entries.enumerate() {
            if index % 128 == 0 && !proceed() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let Ok(entry) = entry else {
                unreadable.push(directory.clone());
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                unreadable.push(entry.path());
                continue;
            };
            if kind.is_dir() {
                // DirEntry doesn't follow symlinks or Windows junctions. Cloud
                // directories can be ordinary directories with a reparse tag.
                if !excluded.iter().any(|p| paths::within(&entry.path(), p)) {
                    directories.push(entry.path());
                }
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
            if !proceed() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let stem = path.file_stem().unwrap_or_default();
            let lrc = lyrics.get(&stem_key(stem)).cloned();
            found(TrackFile {
                title: stem.to_string_lossy().into_owned(),
                artist: String::new(),
                album: String::new(),
                duration_ms: None,
                cover: cover.cloned(),
                lrc,
                path,
                ..Default::default()
            })?;
        }
    }
    Ok(unreadable)
}

fn stem_key(stem: &std::ffi::OsStr) -> PathBuf {
    paths::key(Path::new(stem))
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

/// Generic tags omit frame encoding. Inspect the concrete tag only for a plausible fix.
fn latin1_fields(
    path: &Path,
    kind: lofty::file::FileType,
) -> Option<std::collections::HashSet<(String, String)>> {
    use lofty::{TextEncoding, file::FileType, id3::v2::Frame};
    let mut reader = std::io::BufReader::new(fs::File::open(path).ok()?);
    let options = ParseOptions::new()
        .read_properties(false)
        .read_cover_art(false);
    let tag = match kind {
        FileType::Mpeg => lofty::mpeg::MpegFile::read_from(&mut reader, options)
            .ok()?
            .remove_id3v2(),
        FileType::Aac => lofty::aac::AacFile::read_from(&mut reader, options)
            .ok()?
            .remove_id3v2(),
        FileType::Wav => lofty::iff::wav::WavFile::read_from(&mut reader, options)
            .ok()?
            .remove_id3v2(),
        FileType::Flac => lofty::flac::FlacFile::read_from(&mut reader, options)
            .ok()?
            .remove_id3v2(),
        _ => None,
    }?;
    let mut fields = std::collections::HashSet::new();
    for frame in tag {
        let (id, value) = match &frame {
            Frame::Text(f) if f.encoding == TextEncoding::Latin1 => {
                (f.id().as_str(), f.value.as_ref())
            }
            Frame::UserText(f) if f.encoding == TextEncoding::Latin1 => {
                ("TXXX", f.content.as_ref())
            }
            Frame::UnsynchronizedText(f) if f.encoding == TextEncoding::Latin1 => {
                ("USLT", f.content.as_ref())
            }
            _ => continue,
        };
        for part in value.split('\0') {
            fields.insert((id.to_owned(), part.to_owned()));
        }
    }
    Some(fields)
}

pub fn read_metadata(track: &mut TrackFile) {
    track.tags.embedded_cover = None;
    let Some(mut file) = read_tagged(&track.path, ParseOptions::new().read_cover_art(false)) else {
        track.tags.status = tags::FileStatus::Error;
        return;
    };
    use lofty::file::FileType;
    let p = file.properties();
    track.tags.codec = match file.file_type() {
        FileType::Flac => "FLAC",
        FileType::Mpeg => "MP3",
        FileType::Mp4 => "M4A",
        FileType::Aac => "AAC",
        FileType::Wav => "WAV",
        FileType::Vorbis => "Vorbis",
        FileType::Opus => "Opus",
        _ => "Unknown",
    }
    .into();
    track.tags.status = if track.tags.codec == "Unknown" {
        tags::FileStatus::Unsupported
    } else {
        tags::FileStatus::Available
    };
    track.tags.rate = p.sample_rate();
    track.tags.bits = p.bit_depth();
    track.tags.bitrate = p.audio_bitrate();
    let duration = file.properties().duration();
    if !duration.is_zero() {
        track.duration_ms = Some(duration.as_millis() as u64);
    }
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        let allow_repair = matches!(tag.tag_type(), TagType::Id3v1 | TagType::Id3v2);
        let legacy = std::cell::OnceCell::new();
        let mut field = |frame: &str, value: &str| {
            if allow_repair
                && let Some(fixed) = tags::repair_latin1(value)
                && (tag.tag_type() == TagType::Id3v1
                    || legacy
                        .get_or_init(|| latin1_fields(&track.path, file.file_type()))
                        .as_ref()
                        .is_some_and(|fields| {
                            fields.contains(&(frame.to_owned(), value.to_owned()))
                        }))
            {
                track.tags.encoding_fixed = true;
                track.tags.original_spellings.push(value.to_owned());
                return fixed;
            }
            value.trim().to_owned()
        };
        if let Some(title) = tag.title().filter(|s| !s.trim().is_empty()) {
            track.title = field("TIT2", &title);
        }
        let mut names = |plural, single, frame: &str| {
            let mut values: Vec<_> = tag.get_strings(plural).map(|s| field("TXXX", s)).collect();
            if values.is_empty() {
                values = tag.get_strings(single).map(|s| field(frame, s)).collect();
            }
            tags::artists(&values)
        };
        track.tags.artists = names(ItemKey::TrackArtists, ItemKey::TrackArtist, "TPE1");
        track.tags.album_artists = names(ItemKey::AlbumArtists, ItemKey::AlbumArtist, "TPE2");
        track.artist = track.tags.artists.join(" / ");
        track.album = tag.album().map(|v| field("TALB", &v)).unwrap_or_default();
        track.tags.disc = tag.disk();
        track.tags.number = tag.track();
        track.tags.year = tag.date().map(|d| d.year);
        track.tags.genre = tag.genre().map(|s| field("TCON", &s)).unwrap_or_default();
        track.tags.compilation = tag
            .get_string(ItemKey::FlagCompilation)
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        track.tags.title_sort = tag
            .get_string(ItemKey::TrackTitleSortOrder)
            .unwrap_or_default()
            .to_owned();
        track.tags.artist_sort = tag
            .get_string(ItemKey::TrackArtistSortOrder)
            .unwrap_or_default()
            .to_owned();
        track.tags.album_sort = tag
            .get_string(ItemKey::AlbumTitleSortOrder)
            .unwrap_or_default()
            .to_owned();
        let lyric = tag
            .get_string(ItemKey::Lyrics)
            .or_else(|| tag.get_string(ItemKey::UnsyncLyrics))
            .unwrap_or_default();
        track.tags.embedded_lyrics = if allow_repair
            && let Some(fixed) = tags::repair_latin1(lyric)
            && legacy
                .get_or_init(|| latin1_fields(&track.path, file.file_type()))
                .as_ref()
                .is_some_and(|fields| fields.contains(&("USLT".into(), lyric.into())))
        {
            track.tags.encoding_fixed = true;
            fixed
        } else {
            lyric.to_owned()
        };
    }
    if let Some(tag) = file.remove(TagType::Id3v2)
        && tag.has_format_specific_items()
    {
        use lofty::id3::v2::{Frame, Id3v2Tag, SynchronizedTextFrame, TimestampFormat};
        for frame in Id3v2Tag::from(tag) {
            if let Frame::Binary(raw) = frame
                && raw.id().as_str() == "SYLT"
                && let Ok(synced) = SynchronizedTextFrame::parse(&raw.data, raw.flags())
            {
                let samples = if track.tags.rate.unwrap_or(44100) >= 32000 {
                    1152u64
                } else {
                    576
                };
                let rate = u64::from(track.tags.rate.unwrap_or(44100)).max(1);
                let mut lrc = String::new();
                for (time, line) in synced.content {
                    use std::fmt::Write;
                    let ms = match synced.timestamp_format {
                        TimestampFormat::MS => u64::from(time),
                        TimestampFormat::MPEG => u64::from(time) * samples * 1000 / rate,
                    };
                    let repaired = (synced.encoding == lofty::TextEncoding::Latin1)
                        .then(|| tags::repair_latin1(&line))
                        .flatten();
                    track.tags.encoding_fixed |= repaired.is_some();
                    for line in repaired
                        .as_deref()
                        .unwrap_or(&line)
                        .split(['\r', '\n'])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        let _ = writeln!(
                            lrc,
                            "[{:02}:{:02}.{:03}]{}",
                            ms / 60000,
                            (ms / 1000) % 60,
                            ms % 1000,
                            line
                        );
                    }
                }
                if !lrc.is_empty() {
                    track.tags.embedded_lyrics = lrc;
                    break;
                }
            }
        }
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
