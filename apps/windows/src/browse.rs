use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};
use uuid::Uuid;
use weiwan_library::paths;
use weiwan_library::tags::{album_artist, norm, sort_key};
use weiwan_persistence::{Playlist, Record, Root};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Location {
    pub page: i32,
    pub key: String,
    pub name: String,
}
#[derive(Clone)]
pub struct Group {
    pub kind: &'static str,
    pub key: String,
    pub name: String,
    pub count: i32,
    pub row: usize,
    pub available: bool,
}
pub fn album(record: &Record) -> String {
    record.album.clone()
}

pub fn contents(
    rows: &[Record],
    lists: &[Playlist],
    roots: &[Root],
    loc: &Location,
    term: &str,
    sort: i32,
    desc: bool,
) -> (Vec<usize>, Vec<Group>) {
    let query = norm(term);
    let mut songs = Vec::new();
    if query.is_empty() && loc.page == 7 {
        return (
            songs,
            lists
                .iter()
                .map(|l| Group {
                    kind: "playlist",
                    key: l.id.to_string(),
                    name: l.name.clone(),
                    count: l.tracks.len() as i32,
                    row: 0,
                    available: true,
                })
                .collect(),
        );
    }
    if query.is_empty() && loc.page == 11 {
        let index = occurrence_index(rows);
        if let Some(l) = lists.iter().find(|l| l.id.to_string() == loc.key) {
            songs.extend(l.tracks.iter().filter_map(|id| index.get(id).copied()));
        }
        if sort < 0 {
            return (songs, vec![]);
        }
    }
    let mut groups = BTreeMap::new();
    let mut group = |kind: &'static str, key: String, name: String, row| {
        groups
            .entry((
                kind,
                if kind == "folder" {
                    paths::key(Path::new(&key)).to_string_lossy().into_owned()
                } else {
                    key.clone()
                },
            ))
            .or_insert(Group {
                kind,
                key,
                name,
                count: 0,
                row,
                available: true,
            })
            .count += 1;
    };
    for (i, r) in rows.iter().enumerate() {
        let f = &r.file;
        if !query.is_empty() {
            if !r.enabled || !r.search.contains(&query) {
                continue;
            }
            songs.push(i);
            if norm(&f.album).contains(&query) {
                group(
                    "album",
                    r.album.clone(),
                    weiwan_library::tags::album_name(f).to_owned(),
                    i,
                );
            }
            for a in &f.tags.artists {
                if norm(a).contains(&query) {
                    group("artist", norm(a), a.clone(), i);
                }
            }
            continue;
        }
        if !r.enabled && !matches!(loc.page, 5 | 6) {
            continue;
        }
        match loc.page {
            0 | 1 => songs.push(i),
            3 => {
                let mut seen = HashSet::new();
                if f.tags.artists.is_empty() {
                    group("artist", String::new(), String::new(), i);
                }
                for a in &f.tags.artists {
                    let key = norm(a);
                    if seen.insert(key.clone()) {
                        group("artist", key, a.to_owned(), i);
                    }
                }
            }
            4 => {
                if let Some(root) = roots
                    .iter()
                    .rev()
                    .find(|v| v.enabled && paths::within(&f.path, &v.path))
                {
                    let path = root.path.to_string_lossy();
                    group("folder", path.to_string(), path.into_owned(), i);
                }
            }
            5 if r.favorite.is_some() => songs.push(i),
            6 if r.recent.is_some() => songs.push(i),
            9 if r.album == loc.key => songs.push(i),
            10 => {
                if f.tags.artists.iter().any(|a| norm(a) == loc.key)
                    || (loc.key.is_empty() && f.tags.artists.is_empty())
                {
                    songs.push(i);
                }
                if norm(album_artist(f)) == loc.key && !f.album.is_empty() {
                    group(
                        "album",
                        r.album.clone(),
                        weiwan_library::tags::album_name(f).to_owned(),
                        i,
                    );
                }
            }
            12 => {
                let folder = Path::new(&loc.key);
                if f.path.parent().is_some_and(|p| paths::same(p, folder)) {
                    songs.push(i);
                } else if let Some(rel) = paths::strip_prefix(&f.path, folder)
                    && let Some(next) = rel.components().next()
                {
                    group(
                        "folder",
                        folder.join(next.as_os_str()).to_string_lossy().into_owned(),
                        next.as_os_str().to_string_lossy().into_owned(),
                        i,
                    );
                }
            }
            _ => {}
        }
    }
    if loc.page == 4 && query.is_empty() {
        for root in roots.iter().filter(|r| r.enabled) {
            let p = root.path.to_string_lossy().into_owned();
            groups
                .entry((
                    "folder",
                    paths::key(&root.path).to_string_lossy().into_owned(),
                ))
                .or_insert(Group {
                    kind: "folder",
                    key: p.clone(),
                    name: p,
                    count: 0,
                    row: 0,
                    available: true,
                })
                .available = root.available;
        }
    }
    if query.is_empty() && loc.page == 5 {
        songs.sort_by_key(|&i| std::cmp::Reverse(rows[i].favorite));
    } else if query.is_empty() && loc.page == 6 {
        songs.sort_by_key(|&i| std::cmp::Reverse(rows[i].recent));
        songs.truncate(500);
    } else if query.is_empty() && loc.page == 9 {
        songs.sort_by_key(|&i| {
            let t = &rows[i].file.tags;
            (
                t.disc.unwrap_or(1),
                t.number.unwrap_or(u32::MAX),
                &t.order[0],
            )
        });
    } else {
        let sort = if loc.page == 1 && sort < 0 { 2 } else { sort };
        match sort {
            3 => songs.sort_by_key(|&i| rows[i].file.duration_ms.unwrap_or(u64::MAX)),
            4 => songs.sort_by_key(|&i| rows[i].added),
            5 => songs.sort_by_key(|&i| rows[i].file.tags.year.unwrap_or(u16::MAX)),
            _ => songs.sort_by_key(|&i| {
                &rows[i].file.tags.order[match sort {
                    1 => 1,
                    2 => 2,
                    _ => 0,
                }]
            }),
        }
        if desc {
            songs.reverse();
        }
        if sort == 3 {
            songs.sort_by_key(|&i| rows[i].file.duration_ms.is_none());
        }
        if sort == 5 {
            songs.sort_by_key(|&i| rows[i].file.tags.year.is_none());
        }
        if sort == 2 || loc.page == 1 {
            songs.sort_by_key(|&i| rows[i].file.album.is_empty());
        }
    }
    let mut groups: Vec<_> = groups.into_values().collect();
    groups.sort_by_cached_key(|g| (g.kind, sort_key("", &g.name)));
    if loc.page == 3 && sort == 3 {
        groups.sort_by_key(|g| g.count);
    }
    if loc.page == 3 && desc {
        groups.reverse();
    }
    (songs, groups)
}
pub fn occurrence_index(rows: &[Record]) -> HashMap<Uuid, usize> {
    rows.iter().enumerate().map(|(i, r)| (r.id, i)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use weiwan_library::{TrackFile, tags};

    #[test]
    fn compilations_keep_album_ownership_separate_and_missing_sort_values_last() {
        let rows: Vec<_> = ["Lin", "Mei", "Guest"]
            .iter()
            .enumerate()
            .map(|(i, &name)| {
                let mut file = TrackFile {
                    artist: name.into(),
                    album: if i == 2 {
                        String::new()
                    } else {
                        "Sampler".into()
                    },
                    ..Default::default()
                };
                file.tags.artists = vec![name.into(), name.to_uppercase()];
                file.tags.compilation = true;
                file.tags.year = [Some(2010), None, Some(2020)][i];
                file.duration_ms = [None, Some(10), Some(20)][i];
                Record {
                    id: Uuid::new_v4(),
                    original: file.clone(),
                    album: tags::album_id(&file),
                    file,
                    fields: Default::default(),
                    added: 0,
                    favorite: None,
                    recent: None,
                    enabled: true,
                    lyric: None,
                    offset: 0,
                    search: String::new(),
                    art_revision: (0, 0, None),
                }
            })
            .collect();
        let view = |page, key: &str, sort, desc| {
            contents(
                &rows,
                &[],
                &[],
                &Location {
                    page,
                    key: key.into(),
                    ..Default::default()
                },
                "",
                sort,
                desc,
            )
        };
        let (_, artists) = view(3, "", 0, false);
        assert_eq!(artists.len(), 3);
        assert!(artists.iter().all(|g| g.count == 1 && g.name != "群星"));
        let (songs, albums) = view(10, "群星", 0, false);
        assert!(songs.is_empty());
        assert_eq!((albums.len(), albums[0].count), (1, 2));
        assert_eq!(view(10, "lin", 0, false).0, [0]);
        assert_eq!(view(0, "", 5, true).0, [2, 0, 1]);
        assert_eq!(view(0, "", 3, true).0, [2, 1, 0]);
        assert_eq!(view(1, "", 5, true).0, [0, 1, 2]);
    }
}
