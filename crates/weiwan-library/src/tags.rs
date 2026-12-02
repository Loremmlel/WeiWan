use caseless::Caseless;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use unicode_script::{Script, UnicodeScript};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileStatus {
    #[default]
    Available,
    Missing,
    Unsupported,
    Error,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    pub artists: Vec<String>,
    pub album_artists: Vec<String>,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub year: Option<u16>,
    pub genre: String,
    pub compilation: bool,
    pub title_sort: String,
    pub artist_sort: String,
    pub album_sort: String,
    pub rate: Option<u32>,
    pub bits: Option<u8>,
    pub bitrate: Option<u32>,
    pub codec: String,
    pub status: FileStatus,
    pub embedded_lyrics: String,
    pub encoding_fixed: bool,
    pub original_spellings: Vec<String>,
    pub order: [(u8, String); 3],
    #[serde(skip)]
    pub album_display: String,
    pub cover_override: bool,
    pub embedded_cover: Option<bool>,
}

pub fn norm(s: &str) -> String {
    let folded: String = s.nfkc().default_case_fold().collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn sort_key(tag: &str, name: &str) -> (u8, String) {
    let value = norm(if tag.trim().is_empty() { name } else { tag });
    let value = value
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .to_owned();
    let class = match value.chars().next() {
        Some(c) if c.is_numeric() => 0,
        Some(c) if c.script() == Script::Latin => 1,
        Some(_) => 2,
        None => 3,
    };
    (class, value)
}

pub fn index_order(f: &mut super::TrackFile) {
    f.tags.order = [
        sort_key(&f.tags.title_sort, &f.title),
        sort_key(&f.tags.artist_sort, &f.artist),
        sort_key(&f.tags.album_sort, &f.album),
    ];
}

pub fn album_name(file: &super::TrackFile) -> &str {
    if file.tags.album_display.is_empty() {
        &file.album
    } else {
        &file.tags.album_display
    }
}
pub fn album_artist(file: &super::TrackFile) -> &str {
    let artist = file
        .tags
        .album_artists
        .first()
        .or(file.tags.artists.first())
        .map_or(file.artist.as_str(), String::as_str);
    if file.tags.compilation || matches!(norm(artist).as_str(), "various artists" | "群星") {
        "群星"
    } else {
        artist
    }
}

pub fn album_key(file: &super::TrackFile) -> (String, String) {
    if file.album.trim().is_empty() {
        return Default::default();
    }
    (norm(album_artist(file)), norm(&file.album))
}

pub fn album_id(file: &super::TrackFile) -> String {
    let (artist, title) = album_key(file);
    format!("{artist}\u{1f}{title}")
}

pub fn artists(values: &[String]) -> Vec<String> {
    if values.len() != 1 {
        return values
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    }
    let text = values[0].trim();
    let ascii = text.to_ascii_lowercase();
    let mut names = Vec::new();
    let (mut start, mut index) = (0, 0);
    while index < text.len() {
        let rest = &ascii[index..];
        if let Some(name) = ["ac/dc", "simon & garfunkel", "earth, wind & fire"]
            .iter()
            .find(|n| rest.starts_with(**n))
        {
            index += name.len();
            continue;
        }
        if let Some(separator) = [" feat. ", " ft. ", " & ", "/", ";", "、", "\0"]
            .iter()
            .find(|s| rest.starts_with(**s))
        {
            let part = text[start..index].trim();
            if !part.is_empty() {
                names.push(part.to_owned());
            }
            index += separator.len();
            start = index;
        } else {
            index += text[index..].chars().next().unwrap().len_utf8();
        }
    }
    if !text[start..].trim().is_empty() {
        names.push(text[start..].trim().to_owned());
    }
    names
}

fn cjk(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '\u{3040}'..='\u{30ff}')
}

pub fn repair_latin1(text: &str) -> Option<String> {
    let bytes: Vec<u8> = text
        .chars()
        .map(|c| u8::try_from(c as u32))
        .collect::<Result<_, _>>()
        .ok()?;
    if bytes.iter().filter(|&&b| b >= 128).count() < 4 {
        return None;
    }
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(&bytes, true);
    let (detected, confident) = detector.guess_assess(None, false);
    let encoding = if confident
        && [
            encoding_rs::BIG5,
            encoding_rs::SHIFT_JIS,
            encoding_rs::GBK,
            encoding_rs::GB18030,
        ]
        .contains(&detected)
    {
        detected
    } else {
        return None;
    };
    let result = encoding.decode_without_bom_handling_and_without_replacement(&bytes)?;
    (result.chars().filter(|&c| cjk(c)).count() >= 2).then(|| result.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalization_artists_and_grouping() {
        assert_eq!(norm(" ＡＢ  Straße "), "ab strasse");
        assert_eq!(
            artists(&["AC/DC / Simon & Garfunkel feat. 李白".into()]),
            ["AC/DC", "Simon & Garfunkel", "李白"]
        );
        assert_eq!(artists(&["A/B".into(), "C".into()]), ["A/B", "C"]);
        let mut file = super::super::TrackFile {
            artist: "甲".into(),
            album: " A ".into(),
            ..Default::default()
        };
        assert_eq!(album_key(&file), ("甲".into(), "a".into()));
        file.tags.compilation = true;
        assert_eq!(album_artist(&file), "群星");
        let bytes = encoding_rs::GBK.encode("晴天青花瓷").0;
        assert_eq!(
            repair_latin1(&bytes.iter().map(|&b| char::from(b)).collect::<String>()).as_deref(),
            Some("晴天青花瓷")
        );
        assert_eq!(repair_latin1("Björk"), None);
        assert_eq!(sort_key("", "Édith").0, 1);
        assert_eq!(sort_key("", "Łódź").0, 1);
        for (encoding, text) in [
            (encoding_rs::BIG5, "清晨的臺灣繁體中文歌詞"),
            (encoding_rs::SHIFT_JIS, "夜に駆ける青い空の歌"),
        ] {
            let (bytes, _, bad) = encoding.encode(text);
            assert!(!bad);
            let tag = bytes.iter().map(|&b| char::from(b)).collect::<String>();
            assert_eq!(repair_latin1(&tag).as_deref(), Some(text));
        }
        assert!(
            sort_key("", "(12)") < sort_key("", "AB") && sort_key("", "AB") < sort_key("", "歌")
        );
    }
}
