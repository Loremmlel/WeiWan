use super::*;
use sha2::{Digest, Sha256};
use std::io::Write;

fn reference(bytes: &[u8]) -> Result<PathBuf> {
    let ext = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpg"
    } else {
        anyhow::bail!("expected a PNG or JPEG cover");
    };
    Ok(PathBuf::from(format!(
        "user-covers/{:x}.{ext}",
        Sha256::digest(bytes)
    )))
}

pub(super) fn managed(path: &Path) -> bool {
    path.parent() == Some(Path::new("user-covers"))
        && path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        && matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("jpg" | "png")
        )
}

fn save(dir: &Path, bytes: &[u8], name: &Path) -> Result<()> {
    let dest = dir.join(name);
    if !dest.is_file() {
        let parent = dest.parent().context("missing cover directory")?;
        std::fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        tmp.write_all(bytes)?;
        if let Err(e) = tmp.persist_noclobber(&dest)
            && !dest.is_file()
        {
            return Err(e.error.into());
        }
    }
    Ok(())
}

fn copy_source(dir: &Path, source: &Path) -> Result<PathBuf> {
    let bytes = std::fs::read(source)?;
    let name = reference(&bytes)?;
    save(dir, &bytes, &name)?;
    Ok(name)
}

pub(super) fn adopt_legacy(tx: &rusqlite::Transaction<'_>, dir: &Path) -> Result<()> {
    let mut seen = HashMap::new();
    let mut adopt = |path: &Path| -> Option<PathBuf> {
        if !path.is_absolute() {
            return None;
        }
        seen.entry(path.to_owned())
            .or_insert_with(|| copy_source(dir, path).ok())
            .clone()
    };
    let edited = tx
        .prepare("SELECT track,fields FROM user_data WHERE json_type(fields,'$.cover')='text'")?
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, json::<Fields>(r.get(1)?)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, mut fields) in edited {
        if let Some(name) = fields.get("cover").and_then(|s| adopt(Path::new(s))) {
            fields.insert("cover".into(), name.to_string_lossy().into_owned());
            tx.execute(
                "UPDATE user_data SET fields=? WHERE track=?",
                params![serde_json::to_string(&fields)?, id],
            )?;
        }
    }
    if let Some(mut covers) = tx
        .query_row(
            "SELECT value FROM settings WHERE key='album_covers'",
            [],
            |r| json::<HashMap<String, PathBuf>>(r.get(0)?),
        )
        .optional()?
    {
        for path in covers.values_mut() {
            if let Some(name) = adopt(path) {
                *path = name;
            }
        }
        tx.execute(
            "UPDATE settings SET value=? WHERE key='album_covers'",
            [serde_json::to_string(&covers)?],
        )?;
    }
    Ok(())
}
impl Store {
    pub fn resolve_cover(&self, path: &Path) -> PathBuf {
        if managed(path) {
            self.data_dir.join(path)
        } else {
            path.to_owned()
        }
    }
    pub fn keep_cover(&self, source: &Path) -> Result<PathBuf> {
        if managed(source) && self.resolve_cover(source).is_file() {
            return Ok(source.to_owned());
        }
        copy_source(&self.data_dir, source)
    }
    pub(super) fn restore_cover(&self, name: &Path, bytes: &[u8]) -> Result<()> {
        ensure!(reference(bytes)? == name, "invalid backup cover");
        save(&self.data_dir, bytes, name)
    }
}
