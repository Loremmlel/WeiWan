use std::fs;
use tempfile::tempdir;
use weiwan_library::{TrackFile, lyrics::Lyrics, read_metadata, tags::FileStatus};

fn frame(target: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
    target.extend(id);
    let n = payload.len() as u32;
    target.extend([
        (n >> 21) as u8,
        (n >> 14 & 127) as u8,
        (n >> 7 & 127) as u8,
        (n & 127) as u8,
        0,
        0,
    ]);
    target.extend(payload);
}
#[test]
fn legacy_id3_and_embedded_synchronized_lyrics_are_read_from_audio() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("夜空.mp3");
    let mut body = vec![];
    let mut title = vec![0];
    title.extend(encoding_rs::GBK.encode("晴天青花瓷").0.as_ref());
    frame(&mut body, b"TIT2", &title);
    let unicode = title[1..]
        .iter()
        .map(|&b| char::from(b))
        .collect::<String>();
    let mut genre = vec![3];
    genre.extend(unicode.as_bytes());
    frame(&mut body, b"TCON", &genre);
    frame(&mut body, b"TPE1", b"\x03AC/DC / Simon & Garfunkel");
    frame(&mut body, b"TALB", "\x03 Ａｌｂｕｍ ".as_bytes());
    frame(&mut body, b"USLT", "\x03zho\0普通歌词".as_bytes());
    let mut sync = b"\x03zho\x02\x01\0".to_vec();
    for (time, line) in [
        (1000u32, "\r\n夜の風\n"),
        (1000, "\n夜风"),
        (3500, "灯光\rLights"),
    ] {
        sync.extend(line.as_bytes());
        sync.push(0);
        sync.extend(time.to_be_bytes());
    }
    frame(&mut body, b"SYLT", &sync);
    let mut art = b"\x03image/png\0\x03\0".to_vec();
    art.extend(include_bytes!("../../../ui/shared/weiwan.png"));
    frame(&mut body, b"APIC", &art);
    fs::write(&path, tagged_mp3(body)).unwrap();
    let mut track = TrackFile {
        path,
        ..Default::default()
    };
    read_metadata(&mut track);
    assert!(track.tags.embedded_cover.is_none() && track.may_have_art());
    assert_eq!(
        weiwan_library::load_embedded_cover(&track.path).unwrap(),
        include_bytes!("../../../ui/shared/weiwan.png")
    );
    check_metadata(&track, &unicode);
}

fn tagged_mp3(body: Vec<u8>) -> Vec<u8> {
    let n = body.len();
    let mut audio = b"ID3\x04\0\0".to_vec();
    audio.extend([
        (n >> 21) as u8,
        (n >> 14 & 127) as u8,
        (n >> 7 & 127) as u8,
        (n & 127) as u8,
    ]);
    audio.extend(body);
    audio.extend(include_bytes!("../../../tests/fixtures/audio/silence.mp3"));
    audio
}

fn check_metadata(track: &TrackFile, unicode: &str) {
    assert_eq!(track.tags.status, FileStatus::Available);
    assert_eq!(track.title, "晴天青花瓷");
    assert_eq!(track.tags.genre, unicode);
    assert!(track.tags.encoding_fixed);
    assert!(!track.tags.original_spellings.is_empty());
    assert_eq!(track.tags.artists, ["AC/DC", "Simon & Garfunkel"]);
    let lyrics = Lyrics::parse(&track.tags.embedded_lyrics);
    assert_eq!(lyrics.lines.len(), 2);
    assert_eq!(lyrics.lines[0].text, "夜の風");
    assert_eq!(lyrics.lines[0].translation, "夜风");
    assert_eq!(lyrics.lines[1].translation, "Lights");
    assert_eq!(lyrics.target_ms(1, 0), Some(3500));
}

#[test]
fn misdeclared_gbk_lyrics_are_repaired_only_in_latin1_frames() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("lyrics.mp3");
    let raw = encoding_rs::GBK.encode("晴天青花瓷").0;
    let latin = raw.iter().map(|&b| char::from(b)).collect::<String>();
    for (sync, encoding, bytes, expected) in [
        (false, 0, raw.as_ref(), "晴天青花瓷"),
        (true, 0, raw.as_ref(), "晴天青花瓷"),
        (false, 3, latin.as_bytes(), latin.as_str()),
        (true, 3, latin.as_bytes(), latin.as_str()),
    ] {
        let mut body = vec![];
        let mut payload = vec![encoding];
        payload.extend(b"zho");
        if sync {
            payload.extend([2, 1]);
        }
        payload.push(0);
        if sync {
            payload.push(b'\n');
        }
        payload.extend(bytes);
        if sync {
            payload.push(0);
            payload.extend(1200u32.to_be_bytes());
        }
        frame(&mut body, if sync { b"SYLT" } else { b"USLT" }, &payload);
        fs::write(&path, tagged_mp3(body)).unwrap();
        let mut track = TrackFile {
            path: path.clone(),
            ..Default::default()
        };
        read_metadata(&mut track);
        let lyric = Lyrics::parse(&track.tags.embedded_lyrics);
        if sync {
            assert_eq!(lyric.lines[0].text, expected);
        } else {
            assert_eq!(lyric.plain, expected);
        }
    }
}
