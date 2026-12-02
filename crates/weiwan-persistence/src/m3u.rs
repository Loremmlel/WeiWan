use super::*;
use std::collections::HashSet;

/// Preserve unavailable entries in playlist order. A caller can restrict which paths are probed.
pub fn import(
    store: &mut Store,
    source: &str,
    directory: &Path,
    name: String,
    allowed: impl Fn(&Path) -> bool,
) -> Result<Playlist> {
    let existing: HashMap<_, _> = store
        .records()?
        .into_iter()
        .map(|r| {
            (
                paths::key(&r.file.path),
                (
                    r.id,
                    r.art_revision.0 < 0
                        || (r.enabled && r.file.tags.status == FileStatus::Missing),
                ),
            )
        })
        .collect();
    let mut seen = HashSet::new();
    let mut tracks = vec![];
    for line in source
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains("://"))
    {
        let mut file = PathBuf::new();
        for part in std::path::absolute(directory.join(line))?.components() {
            if part == std::path::Component::ParentDir {
                file.pop();
            } else {
                file.push(part);
            }
        }
        if !allowed(&file) {
            continue;
        }
        let (id, probe) = match existing.get(&paths::key(&file)) {
            Some(&entry) => entry,
            None => (store.hint(&file)?, true),
        };
        if !seen.insert(id) {
            continue;
        }
        if probe
            && let Err(error) = store.relocate(id, &file)
            && !error.is::<std::io::Error>()
        {
            return Err(error);
        }
        tracks.push(id);
    }
    let list = Playlist {
        id: Uuid::new_v4(),
        name,
        tracks,
    };
    store.save_playlist(&list)?;
    Ok(list)
}
pub fn export(
    list: &Playlist,
    rows: &[Record],
    index: &HashMap<Uuid, usize>,
    directory: Option<&Path>,
) -> String {
    let mut text = String::from("#EXTM3U\r\n");
    for id in &list.tracks {
        if let Some(r) = index.get(id).and_then(|i| rows.get(*i)) {
            let path = directory
                .and_then(|p| paths::strip_prefix(&r.file.path, p))
                .unwrap_or(&r.file.path);
            text.push_str(&path.to_string_lossy());
            text.push_str("\r\n");
        }
    }
    text
}
