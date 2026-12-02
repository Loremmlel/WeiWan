use anyhow::Result;
use serde::{Deserialize, Serialize};
use slint::android::android_activity::AndroidAppWaker;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, mpsc},
    time::{Duration, Instant},
};
use uuid::Uuid;
use weiwan_domain::{Queue, Repeat};
use weiwan_library::tags::FileStatus;
use weiwan_persistence::{
    Playlist, Record, Root, ScanReport, Store,
    artwork::{Cache, CacheFiles},
    now,
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub startup: bool,
    pub restore: bool,
    pub theme: i32,
    pub motion: Option<bool>,
    pub cache: i32,
    pub sorts: HashMap<i32, (i32, bool)>,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            startup: true,
            restore: true,
            theme: 0,
            motion: None,
            cache: 128,
            sorts: HashMap::new(),
        }
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub queue: Queue,
    pub ms: u64,
    #[serde(default)]
    version: u64,
}
#[derive(Serialize, Deserialize)]
struct Checkpoint {
    version: u64,
    item: Uuid,
    index: usize,
    ms: u64,
}
#[derive(Clone, Default)]
pub struct Catalog {
    pub rows: Vec<Record>,
    pub index: HashMap<Uuid, usize>,
    pub roots: Vec<Root>,
    pub lists: Vec<Playlist>,
    pub excluded: Vec<PathBuf>,
}
impl Catalog {
    fn read(db: &Store) -> Result<Self> {
        let rows = db.records()?;
        Ok(Self {
            index: weiwan_persistence::browse::occurrence_index(&rows),
            rows,
            roots: db.roots()?,
            lists: db.playlists()?,
            excluded: db.get("excluded")?.unwrap_or_default(),
        })
    }
    pub fn record(&self, id: Uuid) -> Option<&Record> {
        self.rows.get(*self.index.get(&id)?)
    }
    pub fn playable(&self, id: Uuid) -> bool {
        self.record(id)
            .is_some_and(|r| r.file.tags.status == FileStatus::Available)
    }
}
type Job = Box<dyn FnOnce(&mut Store) -> Result<()> + Send>;
#[derive(Default)]
pub struct ScanControl {
    flags: Mutex<(bool, bool)>,
    wake: Condvar,
}
impl ScanControl {
    pub fn pause(&self) {
        let mut f = self.flags.lock().unwrap();
        f.0 = !f.0;
        self.wake.notify_all();
    }
    pub fn paused(&self) -> bool {
        self.flags.lock().unwrap().0
    }
    pub fn cancel(&self) {
        self.flags.lock().unwrap().1 = true;
        self.wake.notify_all();
    }
    fn proceed(&self) -> bool {
        let f = self
            .wake
            .wait_while(self.flags.lock().unwrap(), |f| f.0 && !f.1)
            .unwrap();
        !f.1
    }
}
pub struct PlaybackSample {
    pub version: u64,
    pub index: usize,
    pub ms: u64,
    pub duration: u64,
    pub playing: bool,
    pub buffering: bool,
    pub ended: bool,
    pub finished_previous: bool,
    pub discontinuity: bool,
}
pub struct Runtime {
    pub dir: PathBuf,
    pub storage: PathBuf,
    jobs: mpsc::Sender<Job>,
    pub cache: Cache,
    pub catalog: Arc<Catalog>,
    pub prefs: Prefs,
    pub snapshot: Snapshot,
    pub version: u64,
    pub catalog_version: u64,
    pub seek_revision: u64,
    pub scan: Option<Arc<ScanControl>>,
    pub visited: usize,
    pub issues: Vec<String>,
    pub permitted: bool,
    permission_seen: bool,
    pub asked: bool,
    pub dark: bool,
    pub scale: f32,
    pub reduce_motion: bool,
    pub visible: bool,
    pub waker: Option<Arc<AndroidAppWaker>>,
    pub dirty: bool,
    pub back: bool,
    pub playing: bool,
    pub buffering: bool,
    pub duration: u64,
    pub position_at: Instant,
    pub note: String,
    pub note_id: u64,
    pub last_scan: i64,
    pub ready: bool,
    played: u64,
    recorded: bool,
    last_save: Instant,
    saved_version: Option<u64>,
    pub ui_event: Option<String>,
    pub backup: Option<weiwan_persistence::backup::Backup>,
    pub document: Option<(String, PathBuf)>,
}
static STATE: OnceLock<Mutex<Runtime>> = OnceLock::new();
pub fn state() -> std::sync::MutexGuard<'static, Runtime> {
    STATE
        .get()
        .expect("Android application initialized")
        .lock()
        .unwrap()
}
pub fn available() -> bool {
    STATE.get().is_some()
}
pub fn initialize(dir: PathBuf, storage: PathBuf) -> Result<()> {
    if available() {
        return Ok(());
    }
    let mut db = Store::open_unconfigured(&dir.join("library.sqlite3"))?;
    db.set_codec_probe(crate::probe_codec);
    let prefs: Prefs = db.get("preferences")?.unwrap_or_default();
    let mut snapshot: Snapshot = if prefs.restore {
        db.get("playback")?.unwrap_or_default()
    } else {
        Snapshot::default()
    };
    if prefs.restore
        && let Some(point) = db.get::<Checkpoint>("playback_cursor")?
        && point.version == snapshot.version
        && snapshot
            .queue
            .items()
            .get(point.index)
            .is_some_and(|q| q.id == point.item)
    {
        snapshot.queue.jump(point.index);
        snapshot.ms = point.ms;
    }
    let version = snapshot.version;
    let (jobs, rx) = mpsc::channel::<Job>();
    let rt = Runtime {
        cache: Cache::new(dir.join("covers"), prefs.cache),
        asked: db.get("asked")?.unwrap_or(false),
        last_scan: db.get("last_scan")?.unwrap_or(0),
        dir,
        storage,
        jobs,
        prefs,
        snapshot,
        catalog: Arc::default(),
        version,
        catalog_version: 0,
        seek_revision: 0,
        scan: None,
        visited: 0,
        issues: vec![],
        permitted: false,
        permission_seen: false,
        dark: false,
        scale: 1.,
        reduce_motion: false,
        visible: false,
        waker: None,
        dirty: true,
        back: false,
        playing: false,
        buffering: false,
        duration: 0,
        position_at: Instant::now(),
        note: String::new(),
        note_id: 0,
        ready: false,
        played: 0,
        recorded: false,
        last_save: Instant::now(),
        saved_version: Some(version),
        document: None,
        ui_event: None,
        backup: None,
    };
    if STATE.set(Mutex::new(rt)).is_err() {
        return Ok(());
    }
    std::thread::spawn(move || {
        if let Err(e) = reload(&db) {
            failure(&e);
        }
        for job in rx {
            if let Err(e) = job(&mut db) {
                failure(&e);
            }
        }
    });
    Ok(())
}
pub fn failure(e: &anyhow::Error) {
    let mut rt = state();
    let dir = rt.dir.clone();
    let detail = e.to_string();
    let message = if let Some(io) = e.downcast_ref::<std::io::Error>() {
        match io.kind() {
            std::io::ErrorKind::NotFound => "找不到文件，请检查位置后重试",
            std::io::ErrorKind::PermissionDenied => "文件不可访问，请检查目录权限",
            _ => "文件读写失败，请重试",
        }
    } else if detail.starts_with(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        &detail
    } else {
        "操作失败，详情可在设置中导出诊断日志"
    };
    rt.message(message.to_owned());
    drop(rt);
    use std::io::Write;
    let log = dir.join("diagnostic.log");
    if log.metadata().is_ok_and(|m| m.len() > 512_000) {
        let _ = std::fs::rename(&log, dir.join("diagnostic.previous.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
    {
        let _ = writeln!(f, "{} {e:#}", now());
    }
}
pub fn reload(db: &Store) -> Result<()> {
    let cat = Catalog::read(db)?;
    let mut rt = state();
    rt.catalog = Arc::new(cat);
    rt.ready = true;
    rt.catalog_version += 1;
    rt.changed();
    Ok(())
}
pub fn work(f: impl FnOnce(&mut Store) -> Result<()> + Send + 'static) {
    state().submit(f);
}
pub fn edit(f: impl FnOnce(&mut Store) -> Result<()> + Send + 'static) {
    work(move |db| {
        f(db)?;
        reload(db)
    })
}
impl Runtime {
    pub fn submit(&self, f: impl FnOnce(&mut Store) -> Result<()> + Send + 'static) {
        let _ = self.jobs.send(Box::new(f));
    }
    pub fn changed(&mut self) {
        self.dirty = true;
        if self.visible
            && let Some(w) = &self.waker
        {
            w.wake();
        }
    }
    pub fn message(&mut self, text: String) {
        self.note = text;
        self.note_id += 1;
        self.changed();
    }
    pub fn position(&self) -> u64 {
        let p = self.snapshot.ms
            + if self.playing {
                self.position_at.elapsed().as_millis() as u64
            } else {
                0
            };
        if self.duration > 0 {
            p.min(self.duration)
        } else {
            p
        }
    }
    pub fn persist(&mut self) {
        let ms = self.position();
        let version = self.version;
        self.last_save = Instant::now();
        if self.saved_version != Some(version) {
            self.saved_version = Some(version);
            self.snapshot.version = version;
            let mut saved = self.snapshot.clone();
            saved.ms = ms;
            self.submit(move |db| {
                let result = db.set("playback", &saved);
                if result.is_err() {
                    let mut rt = state();
                    if rt.saved_version == Some(version) {
                        rt.saved_version = None;
                    }
                }
                result
            });
        } else if let Some(item) = self.snapshot.queue.current() {
            let point = Checkpoint {
                version,
                item: item.id,
                index: self.snapshot.queue.cursor(),
                ms,
            };
            self.submit(move |db| db.set("playback_cursor", &point));
        }
    }
    pub fn save_prefs(&self) {
        let p = self.prefs.clone();
        self.submit(move |db| db.set("preferences", &p));
    }
    pub fn queue_changed(&mut self, ms: u64) {
        self.version = self.version.wrapping_add(1);
        self.snapshot.ms = ms;
        self.position_at = Instant::now();
        self.persist();
        self.changed();
    }
    pub fn current(&self) -> Option<&Record> {
        self.catalog.record(self.snapshot.queue.current()?.track)
    }
    pub fn cache_handle(&self) -> Arc<CacheFiles> {
        self.cache.handle()
    }
    fn history(&mut self, ended: bool) {
        if !self.recorded
            && let Some(item) = self.snapshot.queue.current()
            && (ended
                || self.played
                    >= if self.duration == 0 {
                        30_000
                    } else {
                        (self.duration / 2).clamp(1, 30_000)
                    })
        {
            let played = self.played;
            self.recorded = true;
            self.submit(move |db| {
                db.history(item.track, played, ended)?;
                let mut rt = state();
                let cat = Arc::make_mut(&mut rt.catalog);
                if let Some(&i) = cat.index.get(&item.track) {
                    cat.rows[i].recent = Some(now());
                }
                rt.catalog_version += 1;
                rt.changed();
                Ok(())
            });
        }
    }
    pub fn reset_history(&mut self) {
        self.played = 0;
        self.recorded = false;
    }
    pub fn playback(&mut self, sample: PlaybackSample) {
        let PlaybackSample {
            version,
            index,
            ms,
            duration,
            playing,
            buffering,
            ended,
            finished_previous,
            discontinuity,
        } = sample;
        if version != self.version || index >= self.snapshot.queue.items().len() {
            return;
        }
        let transition = index != self.snapshot.queue.cursor();
        if self.playing {
            self.played += self.position_at.elapsed().as_millis() as u64;
        }
        if finished_previous && !transition {
            self.history(true);
            self.reset_history();
        }
        if transition {
            self.history(finished_previous);
            self.snapshot.queue.jump(index);
            self.reset_history();
        }
        if discontinuity {
            self.seek_revision = self.seek_revision.wrapping_add(1);
        }
        let changed = self.playing != playing || transition || ended || discontinuity;
        self.snapshot.ms = if ended { 0 } else { ms };
        self.duration = duration;
        self.position_at = Instant::now();
        self.playing = playing;
        self.buffering = buffering;
        self.history(ended);
        if changed || self.last_save.elapsed() >= Duration::from_secs(10) {
            self.persist();
        }
        self.changed();
    }
}
pub fn scan() {
    let mut rt = state();
    if !rt.permitted || rt.scan.is_some() {
        return;
    }
    let control = Arc::new(ScanControl::default());
    rt.scan = Some(control.clone());
    rt.visited = 0;
    rt.changed();
    let path = rt.dir.join("library.sqlite3");
    rt.submit(move |db| {
        let scan_result = (|| -> Result<ScanReport> {
            let reader = Store::open_unconfigured(&path)?;
            let mut cursor = reader.last_row()?;
            db.scan(
                || control.proceed(),
                |r| {
                    let new = reader.records_after(cursor).unwrap_or_default();
                    let mut rt = state();
                    rt.visited = r.visited;
                    if !new.is_empty() && rt.permitted {
                        let cat = Arc::make_mut(&mut rt.catalog);
                        for (next, record) in new {
                            cursor = next;
                            cat.index.insert(record.id, cat.rows.len());
                            cat.rows.push(record);
                        }
                        rt.catalog_version += 1;
                    }
                    rt.changed();
                },
            )
        })();
        {
            let mut rt = state();
            rt.scan = None;
            rt.changed();
        }
        let report = scan_result?;
        reload(db)?;
        let mut rt = state();
        if !report.cancelled && rt.permitted {
            rt.last_scan = now();
            db.set("last_scan", &rt.last_scan)?;
        }
        rt.issues = report
            .issues
            .iter()
            .map(|(p, reason)| {
                let label = match *reason {
                    "unsupported" => "不支持这种格式",
                    "corrupt" => "文件已损坏",
                    _ => "文件或目录不可读取",
                };
                format!("{} · {label}", p.display())
            })
            .collect();
        rt.message(if report.cancelled {
            "扫描已取消".into()
        } else {
            format!(
                "扫描完成 · 新增 {}，更新 {}，缺失 {}，失败 {}",
                report.added, report.updated, report.missing, report.failed
            )
        });
        Ok(())
    });
}
pub fn permission(granted: bool, dark: bool, scale: f32, motion: bool) {
    let mut rt = state();
    let previous = rt.permitted;
    let first = !std::mem::replace(&mut rt.permission_seen, true);
    rt.permitted = granted;
    rt.dark = dark;
    rt.scale = scale;
    rt.reduce_motion = motion;
    if !granted && let Some(s) = &rt.scan {
        s.cancel();
    }
    let regain = !first && !previous && granted;
    let due = rt.prefs.startup && now() - rt.last_scan >= 600_000;
    rt.changed();
    drop(rt);
    if !granted && (previous || first) {
        work(|db| {
            db.mark_storage_unavailable()?;
            reload(db)
        });
    } else if granted && (regain || first || due) {
        work(move |db| {
            if db
                .roots()?
                .iter()
                .any(|r| r.enabled && (regain || due || !r.available))
            {
                scan();
            }
            Ok(())
        });
    }
}
#[derive(Serialize)]
pub struct WindowSong {
    pub id: Uuid,
    pub path: PathBuf,
    pub codec: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<PathBuf>,
    pub unavailable: bool,
}
#[derive(Serialize)]
pub struct Mirror {
    pub version: u64,
    pub index: usize,
    pub total: usize,
    pub start: usize,
    pub position: u64,
    pub repeat: i32,
    pub songs: Vec<WindowSong>,
}
pub fn mirror(expected: i64, center: i32) -> Option<Mirror> {
    let rt = state();
    if expected >= 0 && expected as u64 != rt.version {
        return None;
    }
    let q = &rt.snapshot.queue;
    let index = if center < 0 {
        q.cursor()
    } else {
        center as usize
    };
    if q.items().is_empty() || index >= q.items().len() {
        return None;
    }
    let range = crate::logic::mirror_range(q.items().len(), index);
    Some(Mirror {
        version: rt.version,
        index,
        total: q.items().len(),
        start: range.start,
        position: rt.position(),
        repeat: match q.repeat {
            Repeat::Off => 0,
            Repeat::All => 1,
            Repeat::One => 2,
        },
        songs: range
            .map(|i| {
                let item = q.items()[i];
                let row = rt.catalog.record(item.track);
                WindowSong {
                    id: item.id,
                    path: row.map(|r| r.file.path.clone()).unwrap_or_default(),
                    codec: row.map(|r| r.file.tags.codec.clone()).unwrap_or_default(),
                    title: row
                        .map(|r| r.file.title.clone())
                        .unwrap_or_else(|| "不可用".into()),
                    artist: row.map(|r| r.file.artist.clone()).unwrap_or_default(),
                    album: row.map(|r| r.file.album.clone()).unwrap_or_default(),
                    cover: row.and_then(|r| r.file.cover.clone()),
                    unavailable: !rt.permitted
                        || row.is_none_or(|r| r.file.tags.status != FileStatus::Available),
                }
            })
            .collect(),
    })
}
pub fn safe_dir(storage: &Path, path: &Path) -> Result<PathBuf> {
    let root = storage.canonicalize()?;
    let dir = path.canonicalize()?;
    anyhow::ensure!(dir.starts_with(&root) && dir.is_dir(), "目录不可访问");
    Ok(dir)
}
