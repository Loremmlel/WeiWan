use super::{
    browse::{self, Group, Location},
    native::{Native, Placement},
    update_play_button,
};
use anyhow::{Context, Result};
use futures_util::StreamExt;
use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;
use weiwan_domain::{Queue, Repeat};
use weiwan_library::lyrics::Lyrics;
use weiwan_persistence::{Playlist, Record, Root, ScanReport, Store, backup::Backup};
use weiwan_playback::{PlaybackErrorKind, Player, Status};
use weiwan_windows_app::{
    Desk, DesktopWindow, GroupRow, LibraryView, LyricRow, QueueRow, Theme, clock,
};

pub const DEFAULT_ROOT: &str = r"E:\音乐";
pub fn data_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().context("executable directory")?;
    Ok(if dir.join("weiwan.portable").is_file() {
        dir.join("data")
    } else {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA")?).join("Weiwan")
    })
}
pub fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub tray: bool,
    pub restore: bool,
    pub startup: bool,
    pub monitor: bool,
    pub theme: i32,
    pub motion: Option<bool>,
    pub cache: i32,
    pub sorts: HashMap<String, (i32, bool)>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            tray: true,
            restore: true,
            startup: true,
            monitor: true,
            theme: 0,
            motion: None,
            cache: 128,
            sorts: HashMap::new(),
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    queue: Queue,
    ms: u64,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Volume {
    pub value: f32,
    pub previous: f32,
}
impl Default for Volume {
    fn default() -> Self {
        Self {
            value: 1.,
            previous: 1.,
        }
    }
}

#[derive(Default)]
struct ScanControl {
    state: Mutex<(bool, bool)>,
    wake: Condvar,
}
impl ScanControl {
    fn check(&self) -> bool {
        let state = self.state.lock().unwrap();
        let state = self.wake.wait_while(state, |s| s.0 && !s.1).unwrap();
        !state.1
    }
    fn cancel(&self) {
        self.state.lock().unwrap().1 = true;
        self.wake.notify_all();
    }
}
enum ScanMessage {
    Progress(usize, Vec<Record>),
    Done(Result<ScanReport>),
}
pub enum Undo {
    Queue(Queue),
    Playlist(Playlist),
}
pub struct App {
    pub ui: slint::Weak<DesktopWindow>,
    pub library: Rc<LibraryView>,
    pub db: RefCell<Store>,
    pub dir: PathBuf,
    pub prefs: RefCell<Preferences>,
    pub rows: RefCell<Vec<Record>>,
    pub index: RefCell<HashMap<Uuid, usize>>,
    pub lists: RefCell<Vec<Playlist>>,
    pub roots: RefCell<Vec<Root>>,
    pub groups: RefCell<Vec<Group>>,
    pub location: RefCell<Location>,
    pub imported_list: RefCell<Option<Location>>,
    pub stack: RefCell<Vec<(Location, String, i32)>>,
    pub selection: RefCell<HashSet<usize>>,
    pub anchor: Cell<Option<usize>>,
    pub queue: RefCell<Queue>,
    pub player: Player,
    pub position: Cell<u64>,
    pub active: Cell<bool>,
    next_hint: Cell<Option<(u128, u128)>>,
    transition: Cell<Option<(u64, u128)>>,
    pub native: RefCell<Option<Native>>,
    pub lyrics: RefCell<Lyrics>,
    pub undo: RefCell<Option<Undo>>,
    pub problem_track: Cell<Option<Uuid>>,
    pub pending_ids: RefCell<Vec<Uuid>>,
    pub pending_root: RefCell<Option<PathBuf>>,
    pub pending_backup: RefCell<Option<Backup>>,
    pub lyric_timer: Timer,
    pub note_timer: Timer,
    pub volume: Cell<Volume>,
    play_timer: Timer,
    search_timer: Timer,
    save_timer: Timer,
    watcher_timer: Timer,
    watcher: RefCell<Option<notify::RecommendedWatcher>>,
    control: RefCell<Option<Arc<ScanControl>>>,
    lyrics_generation: Cell<u64>,
    last_status: Cell<Status>,
    failures: Cell<u8>,
    played: Cell<u64>,
    recorded: Cell<bool>,
    last_tick: Cell<Instant>,
    last_save: Cell<Instant>,
    reload_id: Cell<u64>,
    pub art_cache: Rc<super::artwork::Cache>,
}

impl App {
    pub fn bind(ui: &DesktopWindow, dir: PathBuf, db: Store) -> Result<Rc<Self>> {
        let prefs = db.get::<Preferences>("preferences")?.unwrap_or_default();
        let volume = db.get::<Volume>("volume")?.unwrap_or_default();
        let snapshot = if prefs.restore {
            db.get::<Snapshot>("playback")?.unwrap_or_default()
        } else {
            Snapshot::default()
        };
        let roots = db.roots()?;
        let lists = db.playlists()?;
        let cache = Rc::new(super::artwork::Cache::new(dir.join("covers"), prefs.cache));
        let library = LibraryView::install_with_cache(ui, vec![], Some(cache.handle()));
        let app = Rc::new(Self {
            ui: ui.as_weak(),
            library,
            db: RefCell::new(db),
            dir,
            prefs: RefCell::new(prefs),
            volume: Cell::new(volume),
            rows: RefCell::default(),
            index: RefCell::default(),
            lists: RefCell::new(lists),
            roots: RefCell::new(roots),
            groups: RefCell::default(),
            location: RefCell::default(),
            imported_list: RefCell::default(),
            stack: RefCell::default(),
            selection: RefCell::default(),
            anchor: Cell::new(None),
            queue: RefCell::new(snapshot.queue),
            position: Cell::new(snapshot.ms),
            player: Player::new(),
            active: Cell::new(false),
            next_hint: Cell::new(None),
            transition: Cell::new(None),
            native: RefCell::default(),
            lyrics: RefCell::default(),
            undo: RefCell::default(),
            problem_track: Cell::new(None),
            pending_ids: RefCell::default(),
            pending_root: RefCell::default(),
            pending_backup: RefCell::default(),
            play_timer: Timer::default(),
            lyric_timer: Timer::default(),
            note_timer: Timer::default(),
            search_timer: Timer::default(),
            save_timer: Timer::default(),
            watcher_timer: Timer::default(),
            watcher: RefCell::default(),
            control: RefCell::default(),
            lyrics_generation: Cell::new(0),
            last_status: Cell::new(Status::Idle),
            failures: Cell::new(0),
            played: Cell::new(0),
            recorded: Cell::new(false),
            last_tick: Cell::new(Instant::now()),
            last_save: Cell::new(Instant::now()),
            reload_id: Cell::new(0),
            art_cache: cache,
        });
        ui.set_volume(volume.value);
        ui.set_previous_volume(volume.previous);
        app.player.set_volume(volume.value);
        ui.set_locator(DEFAULT_ROOT.into());
        app.configure()?;
        let a = app.clone();
        ui.on_rescan(move || a.scan());
        let a = app.clone();
        ui.on_filter(move |q| {
            a.imported_list.take();
            let weak = Rc::downgrade(&a);
            a.search_timer.stop();
            a.clear_selection();
            if q.is_empty() {
                a.present();
            } else {
                a.search_timer.start(
                    TimerMode::SingleShot,
                    Duration::from_millis(150),
                    move || {
                        if let Some(a) = weak.upgrade() {
                            a.present();
                        }
                    },
                );
            }
        });
        let a = app.clone();
        ui.on_play_song(move |id| a.start_view(Some(id as usize), None));
        let a = app.clone();
        ui.on_skip(move |dir| a.skip(dir));
        let a = app.clone();
        ui.on_seek(move |fraction| {
            if let Some(r) = a.current()
                && let Some(d) = r.file.duration_ms
            {
                a.seek((fraction.clamp(0., 1.) as f64 * d as f64) as u64);
            }
        });
        let a = app.clone();
        ui.on_toggle_play(move || a.toggle());
        let a = app.clone();
        ui.on_volume_changed(move |v| {
            a.player.set_volume(v);
            a.volume.set(Volume {
                value: v,
                previous: if v > 0. { v } else { a.volume.get().previous },
            });
            a.save_soon();
        });
        let a = app.clone();
        ui.global::<Desk>().on_act(move |action, i| {
            if let Err(e) = a.action(&action, i) {
                a.error(&e);
            }
        });
        let a = app.clone();
        ui.global::<Desk>()
            .on_select(move |i, c, s| a.select(i as usize, c, s));
        let a = app.clone();
        ui.global::<Desk>().on_move(move |kind, from, to| {
            if let Err(e) = a.move_item(&kind, from, to) {
                a.error(&e);
            }
        });
        let a = app.clone();
        ui.window().on_close_requested(move || {
            if a.prefs.borrow().tray && a.native.borrow().as_ref().is_some_and(|n| n.hide()) {
                a.persist();
                a.lyric_timer.stop();
            } else {
                a.quit();
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
        Ok(app)
    }
    pub fn start(self: &Rc<Self>) -> Result<()> {
        let ui = self.ui.unwrap();
        let mut native = Native::new(&ui)?;
        if let Some(p) = self.db.borrow().get::<Placement>("placement")? {
            native.restore(p);
        }
        if self.prefs.borrow().tray
            && let Err(e) = native.set_tray(true)
        {
            self.error(&e);
        }
        if let Some(err) = &native.media_error {
            self.log(&format!("SMTC unavailable: {err}"));
        } else {
            self.log("SMTC attached");
        }
        *self.native.borrow_mut() = Some(native);
        self.configure_watch();
        self.reload(true);
        Ok(())
    }
    pub fn config_path(&self) -> PathBuf {
        self.dir.join("library.sqlite3")
    }
    pub fn error(&self, e: &anyhow::Error) {
        self.log(&format!("{e:#}"));
        self.flash("error", "", 0);
    }
    pub fn log(&self, msg: &str) {
        use std::io::Write;
        let file = self.dir.join("diagnostic.log");
        if file.metadata().is_ok_and(|m| m.len() > 5 * 1024 * 1024) {
            let _ = std::fs::rename(&file, self.dir.join("diagnostic.previous.log"));
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
        {
            let _ = writeln!(f, "{} {msg}", weiwan_persistence::now());
        }
    }
    pub fn flash(&self, code: &str, name: &str, n: i32) {
        let ui = self.ui.unwrap();
        let d = ui.global::<Desk>();
        d.set_note_action(
            if code == "missing" && self.problem_track.get().is_some() {
                "relocate"
            } else if code == "no-output" {
                "retry"
            } else {
                ""
            }
            .into(),
        );
        d.set_note(d.invoke_message(code.into(), name.into(), n));
        d.set_undoable(code == "undo");
        d.set_show_issues(code == "scanned" && d.get_scan_issues().row_count() > 0);
        let weak = ui.as_weak();
        self.note_timer
            .start(TimerMode::SingleShot, Duration::from_secs(3), move || {
                if let Some(ui) = weak.upgrade() {
                    ui.global::<Desk>().set_note("".into());
                }
            });
    }
    pub fn configure(&self) -> Result<()> {
        let ui = self.ui.unwrap();
        let d = ui.global::<Desk>();
        let p = self.prefs.borrow();
        d.set_tray(p.tray);
        d.set_restore(p.restore);
        d.set_startup(p.startup);
        d.set_monitor(p.monitor);
        d.set_theme_mode(p.theme);
        let theme = ui.global::<Theme>();
        theme.set_mode(p.theme);
        theme.set_reduce_motion(p.motion.unwrap_or_else(crate::native::reduce_motion));
        d.set_cache_limit(p.cache);
        d.set_cache_used(format!("{} MB", self.art_cache.used() / 1048576).into());
        d.set_playlists(model(
            self.lists
                .borrow()
                .iter()
                .map(|p| p.name.as_str().into())
                .collect(),
        ));
        d.set_folders(model(
            self.roots
                .borrow()
                .iter()
                .filter(|r| r.enabled)
                .map(|r| r.path.to_string_lossy().as_ref().into())
                .collect(),
        ));
        d.set_excluded(model(
            self.db
                .borrow()
                .get::<Vec<PathBuf>>("excluded")?
                .unwrap_or_default()
                .iter()
                .map(|p| p.to_string_lossy().as_ref().into())
                .collect(),
        ));
        Ok(())
    }
    pub fn configure_watch(self: &Rc<Self>) {
        self.watcher.borrow_mut().take();
        if !self.prefs.borrow().monitor {
            return;
        }
        let weak = self.ui.clone();
        let result = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if let Ok(e) = event
                && !e.kind.is_access()
            {
                let _ = weak.upgrade_in_event_loop(|ui| {
                    ui.global::<Desk>().invoke_act("fs-change".into(), 0)
                });
            }
        });
        if let Ok(mut w) = result {
            for r in self.roots.borrow().iter().filter(|r| r.enabled) {
                let _ = w.watch(&r.path, RecursiveMode::Recursive);
            }
            *self.watcher.borrow_mut() = Some(w);
        }
    }
    pub fn file_changed(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.watcher_timer
            .start(TimerMode::SingleShot, Duration::from_secs(1), move || {
                if let Some(a) = weak.upgrade() {
                    if a.control.borrow().is_some() {
                        a.file_changed();
                    } else {
                        a.scan();
                    }
                }
            });
    }
    pub fn reload(self: &Rc<Self>, startup: bool) {
        let generation = self.reload_id.get() + 1;
        self.reload_id.set(generation);
        let path = self.config_path();
        let weak = Rc::downgrade(self);
        let (tx, rx) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let result = (|| -> Result<_> {
                let db = Store::open(&path, Path::new(DEFAULT_ROOT))?;
                Ok((db.records()?, db.playlists()?, db.roots()?))
            })();
            let _ = tx.send(result);
        });
        slint::spawn_local(async move {
            let Ok(result) = rx.await else { return };
            let Some(a) = weak.upgrade() else { return };
            if a.reload_id.get() != generation {
                return;
            }
            match result {
                Ok((records, lists, roots)) => {
                    let ui = a.ui.unwrap();
                    let old = a.rows.borrow();
                    let selected: Vec<_> = a
                        .selection
                        .borrow()
                        .iter()
                        .filter_map(|i| old.get(*i).map(|r| r.id))
                        .collect();
                    let anchor = a.anchor.get().and_then(|i| old.get(i)).map(|r| r.id);
                    if old.len() == records.len()
                        && old.iter().zip(&records).all(|(old, new)| old.id == new.id)
                    {
                        a.library.update_catalog(
                            old.iter()
                                .zip(&records)
                                .enumerate()
                                .filter(|(_, (old, new))| {
                                    old.file != new.file || old.art_revision != new.art_revision
                                })
                                .map(|(i, (_, new))| (i, &new.file)),
                        );
                    } else {
                        a.library
                            .replace_catalog(&ui, records.iter().map(|r| &r.file));
                    }
                    drop(old);
                    a.index.replace(browse::occurrence_index(&records));
                    a.rows.replace(records);
                    a.lists.replace(lists);
                    a.roots.replace(roots);
                    let index = a.index.borrow();
                    a.selection.replace(
                        selected
                            .iter()
                            .filter_map(|id| index.get(id).copied())
                            .collect(),
                    );
                    a.anchor.set(anchor.and_then(|id| index.get(&id).copied()));
                    ui.set_selected_id(a.anchor.get().map_or(-1, |i| i as i32));
                    a.selection_ui();
                    drop(index);
                    if let Err(e) = a.configure() {
                        a.error(&e);
                    }
                    let imported = a.imported_list.take();
                    if let Some(loc) = imported
                        && a.lists
                            .borrow()
                            .iter()
                            .any(|list| list.id.to_string() == loc.key)
                    {
                        a.go(loc, true);
                    } else {
                        a.present();
                    }
                    a.current_ui();
                    a.queue_ui();
                    a.sync_media_state();
                    if startup && a.prefs.borrow().startup {
                        a.scan();
                    }
                    a.refresh_lyrics();
                }
                Err(e) => a.error(&e),
            }
        })
        .expect("Slint main thread");
    }
    pub fn scan(self: &Rc<Self>) {
        if self.control.borrow().is_some() {
            return;
        }
        let ctrl = Arc::new(ScanControl::default());
        self.control.replace(Some(ctrl.clone()));
        let ui = self.ui.unwrap();
        ui.global::<Desk>().set_scanning(true);
        ui.global::<Desk>().set_scan_paused(false);
        ui.global::<Desk>().set_discovered(0);
        ui.set_library_state(if self.rows.borrow().is_empty() { 1 } else { 0 });
        let (tx, mut rx) = futures_channel::mpsc::unbounded();
        let path = self.config_path();
        std::thread::spawn(move || {
            let result = (|| -> Result<_> {
                let mut db = Store::open(&path, Path::new(DEFAULT_ROOT))?;
                let reader = Store::open(&path, Path::new(DEFAULT_ROOT))?;
                let mut after = reader.last_row()?;
                db.scan(
                    || ctrl.check(),
                    |r| {
                        let added = reader.records_after(after).unwrap_or_default();
                        if let Some((last, _)) = added.last() {
                            after = *last;
                        }
                        let _ = tx.unbounded_send(ScanMessage::Progress(
                            r.visited,
                            added.into_iter().map(|(_, r)| r).collect(),
                        ));
                    },
                )
            })();
            let _ = tx.unbounded_send(ScanMessage::Done(result));
        });
        let weak = Rc::downgrade(self);
        slint::spawn_local(async move {
            while let Some(msg) = rx.next().await {
                let Some(a) = weak.upgrade() else { return };
                let ui = a.ui.unwrap();
                let d = ui.global::<Desk>();
                match msg {
                    ScanMessage::Progress(r, added) => {
                        d.set_discovered(r as i32);
                        let mut rows = a.rows.borrow_mut();
                        let mut idx = a.index.borrow_mut();
                        let mut files = vec![];
                        for record in added {
                            if idx.contains_key(&record.id) {
                                continue;
                            }
                            idx.insert(record.id, rows.len());
                            files.push(record.file.clone());
                            rows.push(record);
                        }
                        drop(rows);
                        drop(idx);
                        if !files.is_empty() {
                            a.library.append_files(files);
                            ui.set_library_state(0);
                            a.present();
                        }
                    }
                    ScanMessage::Done(result) => {
                        a.control.borrow_mut().take();
                        d.set_scanning(false);
                        match result {
                            Ok(r) => {
                                d.set_scan_issues(model(
                                    r.issues
                                        .iter()
                                        .map(|(path, reason)| {
                                            d.invoke_message(
                                                (*reason).into(),
                                                path.file_name()
                                                    .unwrap_or(path.as_os_str())
                                                    .to_string_lossy()
                                                    .as_ref()
                                                    .into(),
                                                0,
                                            )
                                        })
                                        .collect(),
                                ));
                                a.flash(
                                    if r.cancelled {
                                        "cancel-scan"
                                    } else {
                                        "scanned"
                                    },
                                    &format!("{} / {} / {}", r.updated, r.missing, r.failed),
                                    r.added as i32,
                                );
                            }
                            Err(e) => a.error(&e),
                        }
                        a.reload(false);
                    }
                }
            }
        })
        .expect("Slint main thread");
    }
    pub fn pause_scan(&self) {
        if let Some(c) = self.control.borrow().as_ref() {
            let mut s = c.state.lock().unwrap();
            s.0 = !s.0;
            self.ui.unwrap().global::<Desk>().set_scan_paused(s.0);
            c.wake.notify_all();
        }
    }
    pub fn cancel_scan(&self) {
        if let Some(c) = self.control.borrow().as_ref() {
            c.cancel();
        }
    }
    pub fn present(&self) {
        let ui = self.ui.unwrap();
        let d = ui.global::<Desk>();
        let loc = self.location.borrow();
        let query = ui.get_query();
        let roots = self.roots.borrow();
        let active_root = (loc.page == 12)
            .then(|| {
                roots.iter().rev().find(|r| {
                    r.enabled && weiwan_library::paths::within(Path::new(&loc.key), &r.path)
                })
            })
            .flatten();
        let offline = active_root.map_or_else(
            || roots.iter().any(|r| r.enabled) && !roots.iter().any(|r| r.enabled && r.available),
            |r| !r.available,
        );
        ui.set_library_state(
            if self.control.borrow().is_some() && self.rows.borrow().is_empty() {
                1
            } else if offline {
                2
            } else {
                0
            },
        );
        if let Some(root) = active_root.or_else(|| roots.iter().find(|r| r.enabled)) {
            ui.set_locator(root.path.to_string_lossy().as_ref().into());
        }
        drop(roots);
        if loc.page == 12 {
            let path = Path::new(&loc.key);
            let root = self
                .roots
                .borrow()
                .iter()
                .rev()
                .find(|r| r.enabled && weiwan_library::paths::within(path, &r.path))
                .map(|r| r.path.clone());
            let mut crumbs = vec![];
            if let Some(root) = root {
                crumbs.push(root.to_string_lossy().as_ref().into());
                if let Some(rel) = weiwan_library::paths::strip_prefix(path, &root) {
                    crumbs.extend(
                        rel.components()
                            .map(|c| c.as_os_str().to_string_lossy().as_ref().into()),
                    );
                }
            }
            d.set_crumbs(model(crumbs));
        }
        let p = self.prefs.borrow();
        let (sort, desc) = p
            .sorts
            .get(&loc.page.to_string())
            .copied()
            .unwrap_or((-1, false));
        let (mut ids, groups) = browse::contents(
            &self.rows.borrow(),
            &self.lists.borrow(),
            &self.roots.borrow(),
            &loc,
            &query,
            sort,
            desc,
        );
        if loc.page == 6 {
            use chrono::{Datelike, Local, TimeZone};
            let today = Local::now().date_naive();
            let rows = self.rows.borrow();
            for &i in &ids {
                if let Some(date) = rows[i]
                    .recent
                    .and_then(|ms| Local.timestamp_millis_opt(ms).single())
                {
                    let day = date.date_naive();
                    let kind = if day == today {
                        0
                    } else if Some(day) == today.pred_opt() {
                        1
                    } else if day.year() == today.year() {
                        2
                    } else {
                        3
                    };
                    self.library.recent(
                        i,
                        d.invoke_recent_date(
                            kind,
                            date.format("%H:%M").to_string().into(),
                            day.year(),
                            day.month() as i32,
                            day.day() as i32,
                        ),
                    );
                }
            }
        }
        if (9..=12).contains(&loc.page) {
            let first = ids
                .first()
                .and_then(|&id| self.library.detail(id))
                .unwrap_or_default();
            ui.set_detail_track(first);
            let rows = self.rows.borrow();
            let records = ids.iter().map(|&i| &rows[i]);
            let seconds = records
                .clone()
                .filter_map(|r| r.file.duration_ms)
                .sum::<u64>()
                / 1000;
            let mut discs = records.clone().map(|r| r.file.tags.disc.unwrap_or(1));
            let first_disc = discs.next().unwrap_or(1);
            d.set_multiple_discs(discs.any(|disc| disc != first_disc));
            let artist = records
                .clone()
                .next()
                .map(|r| weiwan_library::tags::album_artist(&r.file))
                .unwrap_or("");
            d.set_detail_artist(if artist.is_empty() {
                d.invoke_message("unknown-artist".into(), "".into(), 0)
            } else {
                artist.into()
            });
            d.set_album_cover_active(
                loc.page == 9
                    && self
                        .db
                        .borrow()
                        .get::<HashMap<String, PathBuf>>("album_covers")
                        .ok()
                        .flatten()
                        .is_some_and(|m| m.contains_key(&loc.key)),
            );
            d.set_compilation(
                records
                    .clone()
                    .any(|r| r.file.tags.compilation || r.file.artist != artist),
            );
            let year = records
                .clone()
                .filter_map(|r| r.file.tags.year)
                .min()
                .filter(|_| loc.page == 9);
            let info = d.invoke_message(
                "collection-info".into(),
                d.invoke_duration((seconds / 60) as i32),
                ids.len() as i32,
            );
            let info = if loc.page == 10 {
                d.invoke_message(
                    "artist-info".into(),
                    ids.len().to_string().into(),
                    groups.iter().filter(|g| g.kind == "album").count() as i32,
                )
            } else {
                info
            };
            d.set_subtitle(year.map(|y| format!("{y} · {info}").into()).unwrap_or(info));
        }
        d.set_sort(sort);
        d.set_descending(desc);
        d.set_heading(loc.name.as_str().into());
        d.set_in_playlist(loc.page == 11);
        let group_row = |(i, g): (usize, &Group)| GroupRow {
            name: if g.name.is_empty() {
                d.invoke_message("unknown-artist".into(), "".into(), 0)
            } else {
                g.name.as_str().into()
            },
            kind: g.kind.into(),
            count: g.count,
            index: i as i32,
            available: g.available,
            detail: g
                .name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string().into())
                .unwrap_or_else(|| "♪".into()),
        };
        let mut visible_groups = groups.iter().enumerate().map(group_row).collect::<Vec<_>>();
        if !query.is_empty() || loc.page == 10 {
            let albums: Vec<_> = groups
                .iter()
                .filter(|g| g.kind == "album")
                .map(|g| g.row)
                .collect();
            let artists: Vec<_> = groups
                .iter()
                .enumerate()
                .filter(|(_, g)| g.kind == "artist")
                .map(group_row)
                .collect();
            d.set_search_artists(artists.len() as i32);
            d.set_search_albums(albums.len() as i32);
            d.set_artist_preview(model(artists.iter().take(5).cloned().collect()));
            ui.set_album_preview(model(
                albums
                    .iter()
                    .take(ui.get_columns().max(1) as usize)
                    .filter_map(|&i| self.library.detail(i))
                    .collect(),
            ));
            match d.get_search_section() {
                2 if !query.is_empty() => {
                    ids = albums;
                    visible_groups.clear();
                }
                3 if !query.is_empty() => {
                    ids.clear();
                    visible_groups = artists;
                }
                _ => visible_groups.clear(),
            }
        }
        d.set_groups(model(visible_groups));
        self.groups.replace(groups);
        self.library.show_ids(&ui, ids);
    }
    pub fn go(&self, loc: Location, remember: bool) {
        self.imported_list.take();
        if remember && *self.location.borrow() != loc {
            let ui = self.ui.unwrap();
            self.stack.borrow_mut().push((
                self.location.borrow().clone(),
                ui.get_query().into(),
                ui.global::<Desk>().get_search_section(),
            ));
        }
        let ui = self.ui.unwrap();
        ui.global::<Desk>().set_overlay("".into());
        ui.set_query("".into());
        ui.set_page(loc.page);
        ui.set_search_open(false);
        ui.global::<Desk>().set_search_section(0);
        self.location.replace(loc);
        self.clear_selection();
        self.present();
    }
    pub fn clear_selection(&self) {
        self.selection.borrow_mut().clear();
        self.anchor.set(None);
        let u = self.ui.unwrap();
        u.set_selected_id(-1);
        self.selection_ui();
    }
    pub fn select(&self, id: usize, ctrl: bool, shift: bool) {
        let mut selected = self.selection.borrow_mut();
        let ids = self.library.visible_ids();
        if shift
            && let (Some(a), Some(b)) = (
                ids.iter().position(|i| Some(*i) == self.anchor.get()),
                ids.iter().position(|i| *i == id),
            )
        {
            if !ctrl {
                selected.clear();
            }
            selected.extend(&ids[a.min(b)..=a.max(b)]);
        } else if ctrl {
            if !selected.remove(&id) {
                selected.insert(id);
            }
            self.anchor.set(Some(id));
        } else {
            selected.clear();
            selected.insert(id);
            self.anchor.set(Some(id));
        }
        drop(selected);
        self.selection_ui();
    }
    pub fn selection_ui(&self) {
        let selected = self.selection.borrow();
        let rows = self.rows.borrow();
        let ui = self.ui.unwrap();
        let desk = ui.global::<Desk>();
        desk.set_selection_count(selected.len() as i32);
        desk.set_row_favorite(
            !selected.is_empty()
                && selected
                    .iter()
                    .all(|&i| rows.get(i).is_some_and(|r| r.favorite.is_some())),
        );
        self.library.mark(&selected);
    }
    pub fn ids_for(&self, id: i32) -> Vec<Uuid> {
        let selected = self.selection.borrow();
        let rows = self.rows.borrow();
        if selected.contains(&(id as usize)) {
            self.library
                .visible_ids()
                .iter()
                .filter(|i| selected.contains(i))
                .map(|&i| rows[i].id)
                .collect()
        } else {
            rows.get(id as usize)
                .map(|r| vec![r.id])
                .unwrap_or_default()
        }
    }
    pub fn current(&self) -> Option<Record> {
        let id = self.queue.borrow().current()?.track;
        let i = *self.index.borrow().get(&id)?;
        self.rows.borrow().get(i).cloned()
    }
    pub fn current_ui(&self) {
        let ui = self.ui.unwrap();
        let d = ui.global::<Desk>();
        let Some(r) = self.current() else {
            ui.set_current_id(-1);
            ui.set_current(Default::default());
            d.set_favorite(false);
            return;
        };
        let i = self.index.borrow()[&r.id];
        ui.set_current_id(i as i32);
        ui.set_current(self.library.row(i).unwrap());
        ui.set_total(clock(r.file.duration_ms.unwrap_or(0) / 1000).into());
        ui.set_elapsed(clock(self.position.get() / 1000).into());
        let duration = r.file.duration_ms.unwrap_or(0);
        ui.set_fraction(if duration == 0 {
            0.
        } else {
            self.position.get() as f32 / duration as f32
        });
        ui.set_seek_step(if duration == 0 {
            0.
        } else {
            5000. / duration as f32
        });
        d.set_favorite(r.favorite.is_some());
        d.set_artist(r.file.artist.as_str().into());
        d.set_album(r.file.album.as_str().into());
        let mut parts = vec![r.file.tags.codec.clone()];
        if let Some(v) = r.file.tags.rate {
            parts.push(format!("{} kHz", v as f32 / 1000.));
        }
        if let Some(v) = r.file.tags.bits {
            parts.push(format!("{v} bit"));
        }
        if let Some(k) = r.file.tags.bitrate {
            parts.push(format!(
                "{} kbps",
                weiwan_windows_app::group_count(k as usize)
            ));
        }
        d.set_technical(parts.join(" · ").into());
        d.set_offset(format!("{:+.1} s", r.offset as f64 / 1000.).into());
    }
    fn prepare_next(&self, force: bool) {
        if !self.active.get() {
            return;
        }
        let q = self.queue.borrow();
        let rows = self.rows.borrow();
        let ids = self.index.borrow();
        let prepared = (|| {
            let current = q.current()?;
            let next = *q.items().get(q.next_index(true)?)?;
            for track in [current.track, next.track] {
                let r = rows.get(*ids.get(&track)?)?;
                if r.file.tags.status != weiwan_library::tags::FileStatus::Available
                    || !matches!(r.file.tags.codec.as_str(), "FLAC" | "WAV")
                    || r.file.duration_ms.unwrap_or(0) < 1000
                {
                    return None;
                }
            }
            Some((
                (current.id.as_u128(), next.id.as_u128()),
                rows[*ids.get(&next.track)?].file.path.clone(),
            ))
        })();
        let key = prepared.as_ref().map(|p| p.0);
        if self.next_hint.replace(key) != key || force {
            self.player
                .prepare_next(prepared.map(|((_, id), p)| (id, p)));
        }
    }
    pub fn queue_ui(&self) {
        self.prepare_next(false);
        let ui = self.ui.unwrap();
        let d = ui.global::<Desk>();
        let q = self.queue.borrow();
        let rows = self.rows.borrow();
        let ids = self.index.borrow();
        d.set_shuffle(q.shuffle);
        d.set_repeat_mode(match q.repeat {
            Repeat::Off => 0,
            Repeat::All => 1,
            Repeat::One => 2,
        });
        d.set_context(q.context.as_str().into());
        if d.get_overlay() == "queue" {
            d.set_queue(model(
                q.items()
                    .iter()
                    .enumerate()
                    .skip(q.cursor())
                    .filter_map(|(index, item)| {
                        let r = rows.get(*ids.get(&item.track)?)?;
                        Some(QueueRow {
                            index: index as i32,
                            track: ids[&item.track] as i32,
                            glyph: r
                                .file
                                .album
                                .chars()
                                .next()
                                .or_else(|| r.file.title.chars().next())
                                .unwrap_or('♪')
                                .to_string()
                                .into(),
                            title: r.file.title.as_str().into(),
                            artist: r.file.artist.as_str().into(),
                            time: clock(r.file.duration_ms.unwrap_or(0) / 1000).into(),
                        })
                    })
                    .collect(),
            ));
        }
    }
    pub fn start_view(self: &Rc<Self>, index: Option<usize>, shuffle: Option<bool>) {
        let mut visible = self.library.visible_ids();
        let rows = self.rows.borrow();
        if index.is_none() && self.location.borrow().page == 12 {
            let loc = self.location.borrow();
            let folder = Path::new(&loc.key);
            visible = rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| {
                    (r.enabled && weiwan_library::paths::within(&r.file.path, folder)).then_some(i)
                })
                .collect();
            visible.sort_by(|&a, &b| rows[a].file.path.cmp(&rows[b].file.path));
        }
        if let Some(i) = index
            && let Some(record) = rows.get(i)
            && record.file.tags.status != weiwan_library::tags::FileStatus::Available
        {
            self.problem_track.set(Some(record.id));
            self.flash(
                match record.file.tags.status {
                    weiwan_library::tags::FileStatus::Missing => "missing",
                    weiwan_library::tags::FileStatus::Error => "corrupt",
                    _ => "unsupported",
                },
                &record.file.title,
                0,
            );
            return;
        }
        let ids: Vec<_> = visible.iter().map(|&i| rows[i].id).collect();
        drop(rows);
        if ids.is_empty() {
            return;
        }
        let random = shuffle.unwrap_or(self.queue.borrow().shuffle);
        let at = index
            .and_then(|n| visible.iter().position(|&i| i == n))
            .unwrap_or_else(|| {
                if random {
                    rand::random_range(0..ids.len())
                } else {
                    0
                }
            });
        let ui = self.ui.unwrap();
        let location = self.location.borrow();
        let context = if !location.name.is_empty() {
            location.name.clone()
        } else {
            ui.global::<Desk>()
                .invoke_section(location.page)
                .to_string()
        };
        drop(location);
        self.queue.borrow_mut().replace(&ids, at, random, context);
        self.open(0, true);
    }
    pub fn open(self: &Rc<Self>, ms: u64, user: bool) {
        if user {
            self.failures.set(0);
        }
        let record = loop {
            match self.current() {
                Some(record)
                    if record.file.tags.status == weiwan_library::tags::FileStatus::Available =>
                {
                    break record;
                }
                record => self.problem_track.set(record.map(|r| r.id)),
            }
            self.failures.set(self.failures.get() + 1);
            if self.failures.get() >= 5 || !self.queue.borrow_mut().advance(false) {
                self.player.stop();
                self.watch();
                self.active.set(false);
                self.position.set(0);
                self.current_ui();
                self.queue_ui();
                self.flash(
                    if self.failures.get() >= 5 {
                        "five-errors"
                    } else {
                        "missing"
                    },
                    "",
                    0,
                );
                self.persist();
                return;
            }
            self.flash("missing", "", 0);
        };
        self.position.set(ms);
        self.active.set(true);
        self.transition.set(None);
        self.played.set(0);
        self.recorded.set(false);
        self.last_tick.set(Instant::now());
        self.player
            .open_at(record.file.path, Duration::from_millis(ms));
        self.prepare_next(true);
        self.current_ui();
        self.queue_ui();
        self.refresh_lyrics();
        self.sync_media();
        self.watch();
        self.save_soon();
    }
    pub fn toggle(self: &Rc<Self>) {
        if self.current().is_none() {
            return;
        }
        if !self.active.get() {
            self.open(self.position.get(), true);
            return;
        }
        let state = self.player.state();
        match state.status {
            Status::Playing => self.player.set_paused(true),
            Status::Paused => self.player.set_paused(false),
            Status::Ended | Status::Error => {
                let at = if state.error_kind == Some(PlaybackErrorKind::Output) {
                    state.position.as_millis() as u64
                } else {
                    0
                };
                self.open(at, true);
                return;
            }
            _ => return,
        }
        self.watch();
        self.save_soon();
    }
    pub fn skip(self: &Rc<Self>, dir: i32) {
        let changed = if dir < 0 {
            self.queue.borrow_mut().previous(self.position.get())
        } else {
            self.queue.borrow_mut().advance(false)
        };
        if changed {
            self.open(0, true);
        }
    }
    pub fn seek(self: &Rc<Self>, ms: u64) {
        let Some(record) = self.current() else { return };
        let ms = ms.min(record.file.duration_ms.unwrap_or(u64::MAX));
        self.position.set(ms);
        if self.active.get() {
            self.player.seek(Duration::from_millis(ms));
            self.prepare_next(true);
            self.watch();
        }
        self.current_ui();
        self.sync_media_state();
        self.sync_lyric(self.player.state().status == Status::Playing);
        self.save_soon();
    }
    pub(crate) fn watch(self: &Rc<Self>) {
        let status = self.player.state().status;
        if status == Status::Loading {
            self.last_status.set(status);
        }
        update_play_button(&self.ui.unwrap(), status);
        if self.play_timer.running() {
            return;
        }
        let weak = Rc::downgrade(self);
        self.play_timer
            .start(TimerMode::Repeated, Duration::from_millis(250), move || {
                if let Some(a) = weak.upgrade() {
                    a.tick();
                }
            });
    }
    fn record_history(&self, id: Uuid, ended: bool) {
        match self.db.borrow().history(id, self.played.get(), ended) {
            Ok(()) => {
                self.recorded.set(true);
                if let Some(&i) = self.index.borrow().get(&id) {
                    self.rows.borrow_mut()[i].recent = Some(weiwan_persistence::now());
                }
                if self.location.borrow().page == 6 {
                    self.present();
                }
            }
            Err(e) => self.log(&e.to_string()),
        }
    }
    fn tick(self: &Rc<Self>) {
        let s = self.player.state();
        let ui = self.ui.unwrap();
        let previous = self.last_status.replace(s.status);
        if let Some((serial, entry)) = s.transition
            && self.transition.replace(s.transition) != Some((serial, entry))
        {
            if !self.recorded.get()
                && let Some(item) = self.queue.borrow().current()
            {
                self.record_history(item.track, true);
            }
            let next = self
                .queue
                .borrow()
                .items()
                .iter()
                .position(|i| i.id.as_u128() == entry);
            let Some(next) = next else {
                self.open(0, true);
                return;
            };
            self.queue.borrow_mut().jump(next);
            self.position.set(s.position.as_millis() as u64);
            self.played.set(0);
            self.recorded.set(false);
            self.last_tick.set(Instant::now());
            self.current_ui();
            self.prepare_next(true);
            self.queue_ui();
            self.refresh_lyrics();
            self.sync_media();
            self.save_soon();
        }
        let elapsed = self.last_tick.replace(Instant::now()).elapsed().as_millis() as u64;
        if previous == Status::Playing {
            self.played.set(self.played.get() + elapsed.min(1000));
        }
        if s.status != Status::Loading {
            self.position.set(s.position.as_millis() as u64);
        }
        if s.status == Status::Playing {
            self.failures.set(0);
        }
        if s.status == Status::Paused && s.error_kind == Some(PlaybackErrorKind::Disconnected) {
            self.flash("disconnected", "", 0);
        }
        if !self.recorded.get()
            && (s.status == Status::Ended
                || self.played.get()
                    >= s.duration
                        .map_or(30000, |d| (d.as_millis() as u64 / 2).clamp(1, 30000)))
            && let Some(item) = self.queue.borrow().current()
        {
            self.record_history(item.track, s.status == Status::Ended);
        }
        if s.status == Status::Ended {
            if self.queue.borrow_mut().advance(true) {
                self.open(0, false);
                return;
            }
            self.active.set(false);
            self.position.set(0);
            self.current_ui();
        }
        if s.status == Status::Error {
            self.failures.set(self.failures.get() + 1);
            if let Some(r) = self.current() {
                self.problem_track.set(Some(r.id));
                self.flash(
                    match s.error_kind {
                        Some(PlaybackErrorKind::Output) => "no-output",
                        Some(PlaybackErrorKind::Missing) => "missing",
                        Some(PlaybackErrorKind::Permission) => "unreadable",
                        _ => "corrupt",
                    },
                    &r.file.title,
                    0,
                );
            }
            if self.failures.get() < 5
                && s.error_kind != Some(PlaybackErrorKind::Output)
                && self.queue.borrow_mut().advance(false)
            {
                self.open(0, false);
                return;
            }
            self.active.set(false);
            if s.error_kind != Some(PlaybackErrorKind::Output) {
                self.position.set(0);
            }
            if self.failures.get() >= 5 {
                self.flash("five-errors", "", 0);
            }
        }
        let stopped = matches!(
            s.status,
            Status::Idle | Status::Paused | Status::Ended | Status::Error
        );
        if stopped || self.native.borrow().as_ref().is_none_or(Native::visible) {
            update_play_button(&ui, s.status);
            ui.set_problem(s.status == Status::Error);
            ui.set_elapsed(clock(self.position.get() / 1000).into());
            if let Some(d) = s.duration
                && !d.is_zero()
            {
                ui.set_fraction(self.position.get() as f32 / d.as_millis() as f32);
                ui.set_seek_step((5. / d.as_secs_f32()).min(1.));
            }
        }
        if previous != s.status {
            self.sync_media_state();
            self.sync_lyric(s.status == Status::Playing);
        }
        if stopped {
            self.play_timer.stop();
            self.lyric_timer.stop();
            self.persist();
        } else if self.last_save.get().elapsed() >= Duration::from_secs(10) {
            self.persist();
        }
    }
    pub fn refresh_lyrics(self: &Rc<Self>) {
        let request = self.lyrics_generation.get() + 1;
        self.lyrics_generation.set(request);
        self.lyric_timer.stop();
        let Some(r) = self.current() else { return };
        let (tx, rx) = futures_channel::oneshot::channel();
        let weak = Rc::downgrade(self);
        let cache = self.art_cache.handle();
        let show_art = self.ui.unwrap().global::<Desk>().get_overlay() == "now";
        std::thread::spawn(move || {
            let (text, source) = if let Some(text) = r.lyric {
                (text, "lyric-user")
            } else if let Some(bytes) = r.file.lrc.as_ref().and_then(|p| std::fs::read(p).ok()) {
                (weiwan_library::lyrics::decode(&bytes), "lyric-lrc")
            } else {
                (r.file.tags.embedded_lyrics.clone(), "lyric-embedded")
            };
            let has_art = r.file.may_have_art();
            let cover = has_art
                .then(|| {
                    cache.picture(
                        &r.file.path,
                        r.file.cover.as_deref(),
                        r.file.tags.cover_override,
                        96,
                    )
                })
                .flatten()
                .or_else(|| cache.placeholder());
            let large = (show_art && has_art)
                .then(|| {
                    cache
                        .picture(
                            &r.file.path,
                            r.file.cover.as_deref(),
                            r.file.tags.cover_override,
                            800,
                        )
                        .and_then(|p| image::open(p).ok())
                        .map(|img| img.into_rgba8())
                })
                .flatten();
            let _ = tx.send((Lyrics::parse(&text), cover, large, source));
        });
        slint::spawn_local(async move {
            let Ok((lyrics, cover, large, source)) = rx.await else {
                return;
            };
            let Some(a) = weak.upgrade() else { return };
            if request != a.lyrics_generation.get() {
                return;
            }
            let ui = a.ui.unwrap();
            let d = ui.global::<Desk>();
            d.set_lyric_source(if lyrics.lines.is_empty() && lyrics.plain.is_empty() {
                Default::default()
            } else {
                d.invoke_message(source.into(), "".into(), 0)
            });
            d.set_plain(lyrics.plain.as_str().into());
            d.set_lyrics(model(
                lyrics
                    .lines
                    .iter()
                    .map(|l| LyricRow {
                        text: l.text.as_str().into(),
                        translation: l.translation.as_str().into(),
                    })
                    .collect(),
            ));
            d.set_artwork(
                large
                    .map(|p| {
                        slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                            p.as_raw(),
                            p.width(),
                            p.height(),
                        ))
                    })
                    .unwrap_or_default(),
            );
            a.lyrics.replace(lyrics);
            if let Some(r) = a.current()
                && let Some(n) = a.native.borrow_mut().as_mut()
                && let Err(error) = n.metadata(&r.file, cover.as_deref())
            {
                a.log(&error.to_string());
            }
            a.sync_media_state();
            a.sync_lyric(a.player.state().status == Status::Playing);
        })
        .expect("Slint main thread");
    }
    pub fn sync_lyric(self: &Rc<Self>, playing: bool) {
        self.lyric_timer.stop();
        let ui = self.ui.unwrap();
        if ui.global::<Desk>().get_overlay() != "now"
            || self.native.borrow().as_ref().is_some_and(|n| !n.visible())
        {
            return;
        }
        let Some(r) = self.current() else { return };
        let s = self.player.state();
        let position = if playing && s.status == Status::Playing {
            s.position.as_millis() as u64
        } else {
            self.position.get()
        };
        let lyrics = self.lyrics.borrow();
        let active = lyrics.active(position, r.offset);
        ui.global::<Desk>()
            .set_active_line(active.map_or(-1, |i| i as i32));
        if playing && let Some(next) = lyrics.target_ms(active.map_or(0, |i| i + 1), r.offset) {
            let weak = Rc::downgrade(self);
            self.lyric_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(next.saturating_sub(position).max(10)),
                move || {
                    if let Some(a) = weak.upgrade() {
                        a.sync_lyric(a.player.state().status == Status::Playing);
                    }
                },
            );
        }
    }
    fn sync_media(&self) {
        if let Some(r) = self.current()
            && let Some(n) = self.native.borrow_mut().as_mut()
        {
            let _ = n.metadata(&r.file, None);
        }
        self.sync_media_state();
    }
    fn sync_media_state(&self) {
        if let Some(n) = self.native.borrow_mut().as_mut() {
            n.playback(
                self.player.state().status == Status::Playing,
                self.position.get(),
                self.queue.borrow().current().is_none(),
            );
        }
    }
    pub fn save_soon(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.save_timer
            .start(TimerMode::SingleShot, Duration::from_secs(1), move || {
                if let Some(a) = weak.upgrade() {
                    a.persist();
                }
            });
    }
    pub fn persist(&self) {
        self.last_save.set(Instant::now());
        let db = self.db.borrow();
        let result = (|| -> Result<()> {
            db.set(
                "playback",
                &Snapshot {
                    queue: self.queue.borrow().clone(),
                    ms: self.position.get(),
                },
            )?;
            db.set("volume", &self.volume.get())?;
            if let Some(p) = self.native.borrow().as_ref().and_then(Native::placement) {
                db.set("placement", &p)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.log(&e.to_string());
        }
    }
    pub fn quit(&self) {
        self.cancel_scan();
        self.persist();
        self.player.stop();
        let _ = slint::quit_event_loop();
    }
}
