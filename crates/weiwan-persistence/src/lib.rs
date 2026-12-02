//! SQLite catalogue and user-owned library data.
use anyhow::{Context, Result, anyhow, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;
use weiwan_library::{
    TrackFile, paths,
    tags::{self, FileStatus},
};

pub type Fields = BTreeMap<String, String>;

#[derive(Clone, Debug)]
pub struct Record {
    pub id: Uuid,
    pub file: TrackFile,
    pub original: TrackFile,
    pub fields: Fields,
    pub added: i64,
    pub favorite: Option<i64>,
    pub recent: Option<i64>,
    pub enabled: bool,
    pub lyric: Option<String>,
    pub offset: i64,
    pub search: String,
    pub album: String,
    pub art_revision: (i64, i64, Option<(i64, i64)>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Playlist {
    pub id: Uuid,
    pub name: String,
    pub tracks: Vec<Uuid>,
}

#[derive(Clone, Debug)]
pub struct Root {
    pub path: PathBuf,
    pub enabled: bool,
    pub available: bool,
}

#[derive(Default, Clone, Debug)]
pub struct ScanReport {
    pub added: usize,
    pub updated: usize,
    pub missing: usize,
    pub failed: usize,
    pub reused: usize,
    pub visited: usize,
    pub issues: Vec<(PathBuf, &'static str)>,
    pub cancelled: bool,
}
impl ScanReport {
    fn issue(&mut self, path: &Path, reason: &'static str) {
        self.failed += 1;
        self.issues.push((path.to_owned(), reason));
    }
}

pub struct Store {
    conn: Connection,
    data_dir: PathBuf,
    codec_probe: Option<fn(&mut TrackFile)>,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn signature(metadata: &std::fs::Metadata) -> (i64, i64) {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(-1, |t| t.as_nanos() as i64);
    (metadata.len() as i64, modified)
}

#[cfg(windows)]
fn probe_windows_codec(file: &mut TrackFile) {
    match file.tags.codec.as_str() {
        "Opus" => file.tags.status = FileStatus::Unsupported,
        "M4A" | "AAC" => match weiwan_playback::AudioReader::open(&file.path) {
            Ok(audio) => {
                file.tags.codec = audio.codec.into();
                file.tags.rate = Some(audio.rate);
            }
            Err(_) => file.tags.status = FileStatus::Unsupported,
        },
        _ => {}
    }
}

fn uuid(value: String) -> rusqlite::Result<Uuid> {
    Uuid::parse_str(&value).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}
fn json<T: DeserializeOwned>(s: String) -> rusqlite::Result<T> {
    serde_json::from_str(&s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn merge_track(tx: &rusqlite::Transaction<'_>, target: &str, old: &str) -> Result<()> {
    tx.execute("INSERT INTO user_data(track,fields,lyric,offset) SELECT ?1,fields,lyric,offset FROM user_data WHERE track=?2 ON CONFLICT(track) DO UPDATE SET fields=json_patch(excluded.fields,user_data.fields),lyric=COALESCE(user_data.lyric,excluded.lyric),offset=CASE WHEN user_data.offset=0 THEN excluded.offset ELSE user_data.offset END",params![target,old])?;
    tx.execute(
        "INSERT OR IGNORE INTO favorites SELECT ?1,time FROM favorites WHERE track=?2",
        params![target, old],
    )?;
    tx.execute(
        "UPDATE history SET track=?1 WHERE track=?2",
        params![target, old],
    )?;
    tx.execute("DELETE FROM playlist_items WHERE track=?2 AND list IN (SELECT list FROM playlist_items WHERE track=?1)",params![target,old])?;
    tx.execute(
        "UPDATE playlist_items SET track=?1 WHERE track=?2",
        params![target, old],
    )?;
    for table in ["user_data", "favorites"] {
        tx.execute(&format!("DELETE FROM {table} WHERE track=?"), [old])?;
    }
    if let Some(mut saved) = tx
        .query_row("SELECT value FROM settings WHERE key='playback'", [], |r| {
            json::<serde_json::Value>(r.get(0)?)
        })
        .optional()?
        && let Some(items) = saved
            .pointer_mut("/queue/items")
            .and_then(|v| v.as_array_mut())
    {
        for item in items {
            if item.get("track").and_then(|v| v.as_str()) == Some(old) {
                item["track"] = target.into();
            }
        }
        tx.execute(
            "UPDATE settings SET value=? WHERE key='playback'",
            [serde_json::to_string(&saved)?],
        )?;
    }
    tx.execute("DELETE FROM tracks WHERE id=?", [old])?;
    Ok(())
}

impl Store {
    pub fn set_codec_probe(&mut self, probe: fn(&mut TrackFile)) {
        self.codec_probe = Some(probe);
    }
    fn read_metadata(&self, file: &mut TrackFile) {
        weiwan_library::read_metadata(file);
        if let Some(probe) = self.codec_probe {
            probe(file);
        }
    }
    pub fn open(path: &Path, default_root: &Path) -> Result<Self> {
        Self::open_with_root(path, Some(default_root))
    }

    /// The mobile user explicitly selects the first library folders.
    pub fn open_unconfigured(path: &Path) -> Result<Self> {
        Self::open_with_root(path, None)
    }

    fn open_with_root(path: &Path, default_root: Option<&Path>) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(3))?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        let version: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        ensure!(version <= 2, "database requires a newer application");
        if version == 0 {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let version: u32 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
            ensure!(version <= 2, "database requires a newer application");
            if version == 0 {
                let populated:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%')",[],|r|r.get(0))?;
                if populated {
                    tx.rollback()?;
                    let backup = path.with_extension(format!("pre-migration-{}.sqlite3", now()));
                    conn.backup(rusqlite::MAIN_DB, &backup, None)?;
                    anyhow::bail!("unrecognized database schema; backup saved");
                }
                let schema = include_str!("schema.sql");
                if cfg!(windows) {
                    tx.execute_batch(schema)?;
                } else {
                    tx.execute_batch(&schema.replace("COLLATE NOCASE", "COLLATE BINARY"))?;
                }
                if let Some(default_root) = default_root {
                    tx.execute(
                        "INSERT INTO roots(path,id) VALUES (?1,?2)",
                        params![default_root.to_string_lossy(), Uuid::new_v4().to_string()],
                    )?;
                }
            }
            tx.commit()?;
        }
        if version == 1 {
            conn.backup(
                rusqlite::MAIN_DB,
                path.with_extension(format!("pre-migration-{}.sqlite3", now())),
                None,
            )?;
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            if tx.pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0))? == 1 {
                tx.execute_batch("ALTER TABLE tracks ADD COLUMN path_key TEXT;")?;
                let old = tx
                    .prepare("SELECT id,path FROM tracks ORDER BY missing,(size < 0),added,rowid")?
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            PathBuf::from(r.get::<_, String>(1)?),
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let mut identities = HashMap::<PathBuf, String>::new();
                for (id, path) in old {
                    let key = paths::key(&path);
                    if let Some(target) = identities.get(&key) {
                        merge_track(&tx, target, &id)?;
                    } else {
                        tx.execute(
                            "UPDATE tracks SET path_key=? WHERE id=?",
                            params![key.to_string_lossy(), id],
                        )?;
                        identities.insert(key, id);
                    }
                }
                #[cfg(windows)]
                {
                    // v1 relocation stored the container tag without checking the Windows decoder.
                    let unprobed = tx.prepare("SELECT id,tags FROM tracks WHERE size>=0 AND missing=0 AND json_extract(tags,'$.tags.status')='Available' AND json_extract(tags,'$.tags.codec') IN ('Opus','M4A','AAC')")?
                        .query_map([], |r| Ok((r.get::<_,String>(0)?,json::<TrackFile>(r.get(1)?)?)))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    for (id, mut file) in unprobed {
                        if file.path.is_file() {
                            probe_windows_codec(&mut file);
                            tx.execute(
                                "UPDATE tracks SET tags=? WHERE id=?",
                                params![serde_json::to_string(&file)?, id],
                            )?;
                        } else {
                            tx.execute("UPDATE tracks SET missing=1 WHERE id=?", [id])?;
                        }
                    }
                }
                covers::adopt_legacy(&tx, path.parent().unwrap_or(Path::new(".")))?;
                tx.execute_batch(
                    "CREATE UNIQUE INDEX track_path_keys ON tracks(path_key); PRAGMA user_version=2;",
                )?;
            }
            tx.commit()?;
        }
        conn.execute_batch("PRAGMA journal_mode=WAL;")?;
        Ok(Self {
            conn,
            #[cfg(windows)]
            codec_probe: Some(probe_windows_codec),
            #[cfg(not(windows))]
            codec_probe: None,
            data_dir: path.parent().unwrap_or(Path::new(".")).to_owned(),
        })
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
                json(r.get(0)?)
            })
            .optional()?)
    }
    pub fn last_row(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COALESCE(MAX(rowid),0) FROM tracks", [], |r| {
                r.get(0)
            })?)
    }
    pub fn hint(&self, path: &Path) -> Result<Uuid> {
        let key = paths::key(path);
        let key = key.to_string_lossy();
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        if let Some(id) = tx
            .query_row(
                "SELECT id FROM tracks WHERE path_key=?",
                [key.as_ref()],
                |r| uuid(r.get(0)?),
            )
            .optional()?
        {
            tx.commit()?;
            return Ok(id);
        }
        let file = TrackFile {
            title: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path: path.to_owned(),
            ..Default::default()
        };
        let id = Uuid::new_v4();
        tx.execute("INSERT INTO tracks(id,path,path_key,tags,size,modified,added,missing) VALUES(?,?,?,?,-1,-1,?,1)",params![id.to_string(),path.to_string_lossy(),key,serde_json::to_string(&file)?,now()])?;
        tx.commit()?;
        Ok(id)
    }
    pub fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.conn.execute("INSERT INTO settings VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,serde_json::to_string(value)?])?;
        Ok(())
    }
    pub fn mark_storage_unavailable(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE roots SET available=0 WHERE enabled=1", [])?;
        tx.execute("UPDATE tracks SET missing=1 WHERE missing=0", [])?;
        tx.commit()?;
        Ok(())
    }
    pub fn roots(&self) -> Result<Vec<Root>> {
        Ok(self
            .conn
            .prepare("SELECT path,enabled,available FROM roots ORDER BY length(path),path")?
            .query_map([], |r| {
                Ok(Root {
                    path: PathBuf::from(r.get::<_, String>(0)?),
                    enabled: r.get(1)?,
                    available: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn root(&self, path: &Path, enabled: bool) -> Result<()> {
        let path = self
            .roots()?
            .into_iter()
            .find(|r| paths::same(&r.path, path))
            .map_or_else(|| path.to_owned(), |r| r.path);
        self.conn.execute("INSERT INTO roots(path,id,enabled) VALUES (?1,?2,?3) ON CONFLICT(path) DO UPDATE SET enabled=excluded.enabled",params![path.to_string_lossy(),Uuid::new_v4().to_string(),enabled])?;
        Ok(())
    }
    pub fn records(&self) -> Result<Vec<Record>> {
        let mut rows: Vec<_> = self.records_after(0)?.into_iter().map(|(_, r)| r).collect();
        let mut counts: HashMap<&str, BTreeMap<&str, usize>> = HashMap::new();
        for r in rows.iter().filter(|r| r.enabled) {
            *counts
                .entry(&r.album)
                .or_default()
                .entry(&r.file.album)
                .or_default() += 1;
        }
        let names: HashMap<String, String> = counts
            .into_iter()
            .filter_map(|(k, forms)| {
                forms
                    .into_iter()
                    .max_by_key(|(_, n)| *n)
                    .map(|(s, _)| (k.to_owned(), s.to_owned()))
            })
            .collect();
        for r in &mut rows {
            if let Some(name) = names.get(&r.album)
                && name != &r.file.album
            {
                r.file.tags.album_display = name.clone();
            }
        }
        Ok(rows)
    }
    pub fn records_after(&self, after: i64) -> Result<Vec<(i64, Record)>> {
        let covers: HashMap<String, PathBuf> = self.get("album_covers")?.unwrap_or_default();
        let excluded: Vec<PathBuf> = self.get("excluded")?.unwrap_or_default();
        let mut cover_stamps = HashMap::new();
        let mut stmt=self.conn.prepare("SELECT t.id,t.tags,t.missing,t.added,f.time,h.time,COALESCE(r.enabled,t.size>=0),u.fields,u.lyric,u.offset,t.rowid,t.size,t.modified FROM tracks t LEFT JOIN roots r ON r.path=t.root LEFT JOIN favorites f ON f.track=t.id LEFT JOIN (SELECT track,MAX(time) AS time FROM history GROUP BY track) h ON h.track=t.id LEFT JOIN user_data u ON u.track=t.id WHERE t.rowid>?1 ORDER BY t.rowid")?;
        Ok(stmt
            .query_map([after], |r| {
                let original: TrackFile = json(r.get(1)?)?;
                let mut file = original.clone();
                let fields: Fields = r
                    .get::<_, Option<String>>(7)?
                    .map(json)
                    .transpose()?
                    .unwrap_or_default();
                apply_fields(&mut file, &fields);
                if !fields.is_empty() || file.tags.order[0].1.is_empty() {
                    tags::index_order(&mut file);
                }
                let album = tags::album_id(&file);
                let search = tags::norm(&format!(
                    "{}\n{}\n{}\n{}",
                    file.title,
                    file.artist,
                    file.album,
                    file.tags.original_spellings.join("\n")
                ));
                if !file.tags.cover_override
                    && let Some(cover) = covers.get(&album)
                {
                    file.cover = Some(cover.clone());
                    file.tags.cover_override = true;
                }
                if file.tags.cover_override
                    && let Some(cover) = &mut file.cover
                {
                    *cover = self.resolve_cover(cover);
                }
                let cover_stamp = file.cover.as_ref().and_then(|p| {
                    *cover_stamps
                        .entry(p.clone())
                        .or_insert_with(|| std::fs::metadata(p).ok().map(|m| signature(&m)))
                });
                let enabled =
                    r.get::<_, bool>(6)? && !excluded.iter().any(|p| paths::within(&file.path, p));
                if r.get::<_, bool>(2)? || !enabled {
                    file.tags.status = FileStatus::Missing;
                }
                Ok((
                    r.get(10)?,
                    Record {
                        id: uuid(r.get(0)?)?,
                        art_revision: (r.get(11)?, r.get(12)?, cover_stamp),
                        original,
                        file,
                        fields,
                        search,
                        album,
                        added: r.get(3)?,
                        favorite: r.get(4)?,
                        recent: r.get(5)?,
                        enabled,
                        lyric: r.get(8)?,
                        offset: r.get::<_, Option<i64>>(9)?.unwrap_or_default(),
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn scan(
        &mut self,
        mut checkpoint: impl FnMut() -> bool,
        mut progress: impl FnMut(&ScanReport),
    ) -> Result<ScanReport> {
        let excluded: Vec<PathBuf> = self.get("excluded")?.unwrap_or_default();
        let mut report = ScanReport::default();
        let mut last = Instant::now();
        let roots = self.roots()?;
        for root in roots.iter().filter(|r| r.enabled) {
            let mut excluded = excluded.clone();
            excluded.extend(
                roots
                    .iter()
                    .filter(|child| {
                        child.enabled
                            && !paths::same(&child.path, &root.path)
                            && paths::within(&child.path, &root.path)
                    })
                    .map(|r| r.path.clone()),
            );
            let locator = root.path.to_string_lossy();
            let mut cached: HashMap<PathBuf, (i64, i64, String, bool, PathBuf)> = self
                .conn
                .prepare("SELECT path,size,modified,tags,missing FROM tracks WHERE root=?1")?
                .query_map([locator.as_ref()], |r| {
                    Ok((
                        paths::key(Path::new(&r.get::<_, String>(0)?)),
                        (
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            PathBuf::from(r.get::<_, String>(0)?),
                        ),
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut batch = Vec::new();
            let walk = weiwan_library::visit_controlled(
                &root.path,
                &excluded,
                &mut checkpoint,
                |mut file| {
                    report.visited += 1;
                    let previous = cached.remove(&paths::key(&file.path));
                    let Ok(metadata) = std::fs::metadata(&file.path) else {
                        report.issue(&file.path, "unreadable");
                        return Ok(());
                    };
                    let (size, mtime) = signature(&metadata);
                    let unchanged = previous.as_ref().is_some_and(|(s, m, _, _, old_path)| {
                        old_path.as_os_str() == file.path.as_os_str()
                            && *s == size
                            && *m == mtime
                            && mtime >= 0
                    });
                    if unchanged {
                        let (_, _, raw, missing, _) = previous.unwrap();
                        let mut old: TrackFile =
                            serde_json::from_str(&raw).map_err(std::io::Error::other)?;
                        if missing || old.cover != file.cover || old.lrc != file.lrc {
                            old.cover = file.cover;
                            old.lrc = file.lrc;
                            batch.push((old, size, mtime));
                            report.updated += 1;
                        } else {
                            report.reused += 1;
                        }
                    } else {
                        self.read_metadata(&mut file);
                        match file.tags.status {
                            FileStatus::Error => report.issue(&file.path, "corrupt"),
                            FileStatus::Unsupported => report.issue(&file.path, "unsupported"),
                            _ => {}
                        }
                        if previous.is_some() {
                            report.updated += 1;
                        } else {
                            report.added += 1;
                        }
                        batch.push((file, size, mtime));
                    }
                    if batch.len() >= 500 || last.elapsed() >= Duration::from_secs(1) {
                        self.flush(&locator, &mut batch)
                            .map_err(std::io::Error::other)?;
                        progress(&report);
                        last = Instant::now();
                    }
                    Ok(())
                },
            );
            self.flush(&locator, &mut batch)?;
            let unreadable = match walk {
                Ok(skipped) => skipped,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {
                    report.cancelled = true;
                    progress(&report);
                    return Ok(report);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Other => return Err(e.into()),
                Err(_) => {
                    self.conn.execute(
                        "UPDATE roots SET available=0 WHERE path=?1",
                        [locator.as_ref()],
                    )?;
                    report.issue(&root.path, "unreadable");
                    report.missing += self.conn.execute(
                        "UPDATE tracks SET missing=1 WHERE root=?1 AND missing=0",
                        [locator.as_ref()],
                    )?;
                    continue;
                }
            };
            for path in &unreadable {
                report.issue(path, "unreadable");
            }
            let tx = self.conn.transaction()?;
            tx.execute(
                "UPDATE roots SET available=1 WHERE path=?1",
                [locator.as_ref()],
            )?;
            {
                let mut missing =
                    tx.prepare("UPDATE tracks SET missing=1 WHERE path=?1 AND missing=0")?;
                for (_, (_, _, _, was_missing, path)) in cached {
                    if !was_missing && !unreadable.iter().any(|p| paths::within(&path, p)) {
                        report.missing += missing.execute([path.to_string_lossy().as_ref()])?;
                    }
                }
            }
            tx.commit()?;
        }
        // A single relocated file outside the roots authorizes only that file.
        let standalone = self
            .conn
            .prepare(
                "SELECT id,path,size,modified,missing FROM tracks WHERE root IS NULL AND size>=0",
            )?
            .query_map([], |r| {
                Ok((
                    uuid(r.get(0)?)?,
                    PathBuf::from(r.get::<_, String>(1)?),
                    (r.get(2)?, r.get(3)?),
                    r.get::<_, bool>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, path, old, missing) in standalone {
            if !checkpoint() {
                report.cancelled = true;
                break;
            }
            if excluded.iter().any(|p| paths::within(&path, p)) {
                continue;
            }
            report.visited += 1;
            match std::fs::metadata(&path) {
                Ok(meta) if !missing && signature(&meta) == old => report.reused += 1,
                Ok(_) if self.relocate(id, &path).is_ok() => report.updated += 1,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    report.missing += self.conn.execute(
                        "UPDATE tracks SET missing=1 WHERE id=? AND missing=0",
                        [id.to_string()],
                    )?;
                }
                _ => report.issue(&path, "unreadable"),
            }
        }
        progress(&report);
        Ok(report)
    }
    fn flush(&mut self, root: &str, batch: &mut Vec<(TrackFile, i64, i64)>) -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut write=tx.prepare("INSERT INTO tracks(id,path,root,size,modified,tags,added,path_key,missing) VALUES(?,?,?,?,?,?,?,?,0) ON CONFLICT(path_key) DO UPDATE SET path=excluded.path,root=excluded.root,size=excluded.size,modified=excluded.modified,tags=excluded.tags,missing=0")?;
            for (mut file, size, mtime) in batch.drain(..) {
                let key = paths::key(&file.path);
                tags::index_order(&mut file);
                write.execute(params![
                    Uuid::new_v4().to_string(),
                    file.path.to_string_lossy(),
                    root,
                    size,
                    mtime,
                    serde_json::to_string(&file)?,
                    now(),
                    key.to_string_lossy()
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn relocate(&mut self, id: Uuid, path: &Path) -> Result<Option<Uuid>> {
        let metadata = std::fs::metadata(path)?;
        ensure!(
            metadata.is_file(),
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "not an audio file")
        );
        let mut file = TrackFile {
            path: path.to_owned(),
            title: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            ..Default::default()
        };
        self.read_metadata(&mut file);
        ensure!(
            matches!(
                file.tags.status,
                FileStatus::Available | FileStatus::Unsupported
            ),
            std::io::Error::new(std::io::ErrorKind::InvalidData, "unreadable audio metadata")
        );
        let lrc = path.with_extension("lrc");
        file.lrc = lrc.is_file().then_some(lrc);
        let parent = path.parent().context("missing parent")?;
        file.cover = [
            "cover.jpg",
            "cover.png",
            "folder.jpg",
            "folder.png",
            "front.jpg",
            "front.png",
        ]
        .iter()
        .map(|n| parent.join(n))
        .find(|p| p.is_file());
        let root = self
            .roots()?
            .into_iter()
            .rfind(|r| r.enabled && paths::within(path, &r.path))
            .map(|r| r.path.to_string_lossy().into_owned());
        let (size, modified) = signature(&metadata);
        tags::index_order(&mut file);
        let tx = self.conn.transaction()?;
        let target = id.to_string();
        ensure!(
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?)",
                [&target],
                |r| r.get::<_, bool>(0)
            )?,
            "song disappeared"
        );
        let duplicate = tx
            .query_row(
                "SELECT id FROM tracks WHERE path_key=? AND id<>?",
                params![paths::key(path).to_string_lossy(), target],
                |r| uuid(r.get(0)?),
            )
            .optional()?;
        if let Some(old) = duplicate {
            merge_track(&tx, &target, &old.to_string())?;
        }
        tx.execute(
            "UPDATE tracks SET path=?1,root=?2,tags=?3,size=?5,modified=?6,path_key=?7,missing=0 WHERE id=?4",
            params![
                path.to_string_lossy(),
                root,
                serde_json::to_string(&file)?,
                target,
                size,
                modified,
                paths::key(path).to_string_lossy()
            ],
        )?;
        tx.commit()?;
        Ok(duplicate)
    }
    pub fn favorites(&mut self, ids: &[Uuid], enabled: bool) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            if enabled {
                tx.execute(
                    "INSERT OR IGNORE INTO favorites VALUES(?1,?2)",
                    params![id.to_string(), now()],
                )?;
            } else {
                tx.execute("DELETE FROM favorites WHERE track=?1", [id.to_string()])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn history(&self, id: Uuid, played: u64, completed: bool) -> Result<()> {
        self.conn.execute(
            "INSERT INTO history(track,time,played,completed) VALUES(?,?,?,?)",
            params![id.to_string(), now(), played, completed],
        )?;
        Ok(())
    }
    pub fn clear_history(&self) -> Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        Ok(())
    }
    pub fn edit(&self, id: Uuid, fields: &Fields) -> Result<()> {
        self.conn.execute("INSERT INTO user_data(track,fields) VALUES (?1,?2) ON CONFLICT(track) DO UPDATE SET fields=excluded.fields",params![id.to_string(),serde_json::to_string(fields)?])?;
        Ok(())
    }
    pub fn set_lyric(&self, id: Uuid, lyric: Option<&str>, offset: i64) -> Result<()> {
        self.conn.execute("INSERT INTO user_data(track,lyric,offset) VALUES (?1,?2,?3) ON CONFLICT(track) DO UPDATE SET lyric=excluded.lyric,offset=excluded.offset",params![id.to_string(),lyric,offset])?;
        Ok(())
    }
    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        let mut lists = self
            .conn
            .prepare("SELECT id,name FROM playlists ORDER BY rowid")?
            .query_map([], |r| {
                Ok(Playlist {
                    id: uuid(r.get(0)?)?,
                    name: r.get(1)?,
                    tracks: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut items = self
            .conn
            .prepare("SELECT track FROM playlist_items WHERE list=?1 ORDER BY position")?;
        for list in &mut lists {
            list.tracks = items
                .query_map([list.id.to_string()], |r| uuid(r.get(0)?))?
                .collect::<rusqlite::Result<_>>()?;
        }
        Ok(lists)
    }
    pub fn save_playlist(&mut self, list: &Playlist) -> Result<()> {
        let tx = self.conn.transaction()?;
        write_playlist(&tx, list)?;
        tx.commit()?;
        Ok(())
    }
    pub fn delete_playlist(&self, id: Uuid) -> Result<()> {
        self.conn
            .execute("DELETE FROM playlists WHERE id=?1", [id.to_string()])?;
        Ok(())
    }
}

fn write_playlist(conn: &Connection, list: &Playlist) -> Result<()> {
    ensure!(!list.name.trim().is_empty(), "empty playlist name");
    conn.execute("INSERT INTO playlists(id,name) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET name=excluded.name",params![list.id.to_string(),list.name.trim()])?;
    conn.execute(
        "DELETE FROM playlist_items WHERE list=?1",
        [list.id.to_string()],
    )?;
    let mut insert =
        conn.prepare("INSERT OR IGNORE INTO playlist_items(list,track,position) VALUES(?,?,?)")?;
    for (i, id) in list.tracks.iter().enumerate() {
        insert.execute(params![list.id.to_string(), id.to_string(), i as i64])?;
    }
    Ok(())
}

pub fn apply_fields(file: &mut TrackFile, fields: &Fields) {
    for (key, val) in fields {
        match key.as_str() {
            "title" => file.title = val.clone(),
            "artist" => {
                file.tags.artists = tags::artists(std::slice::from_ref(val));
                file.artist = file.tags.artists.join(" / ");
            }
            "album" => file.album = val.clone(),
            "album_artist" => file.tags.album_artists = tags::artists(std::slice::from_ref(val)),
            "disc" => file.tags.disc = val.parse().ok(),
            "number" => file.tags.number = val.parse().ok(),
            "year" => file.tags.year = val.parse().ok(),
            "genre" => file.tags.genre = val.clone(),
            "cover" => {
                file.cover = Some(PathBuf::from(val));
                file.tags.cover_override = true;
            }
            _ => {}
        }
    }
}

pub mod artwork;
pub mod backup;
pub mod browse;
mod covers;
pub mod m3u;
