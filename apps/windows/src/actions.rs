use crate::{
    app::{App, Undo, model},
    browse::{self, Location},
};
use anyhow::{Context, Result, ensure};
use slint::{ComponentHandle, Model};
use std::{
    collections::HashSet,
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
};
use uuid::Uuid;
use weiwan_library::{TrackFile, tags};
use weiwan_persistence::{Playlist, backup::Backup};
use weiwan_playback::Status;
use weiwan_windows_app::{Desk, FieldRow};

impl App {
    fn in_background<T: Send + 'static>(
        self: &Rc<Self>,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        done: impl FnOnce(&Rc<Self>, T) -> Result<()> + 'static,
    ) {
        let (tx, rx) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        let weak = Rc::downgrade(self);
        slint::spawn_local(async move {
            let Some(app) = weak.upgrade() else { return };
            if let Ok(result) = rx.await
                && let Err(e) = result.and_then(|v| done(&app, v))
            {
                app.error(&e);
            }
        })
        .expect("Slint main thread");
    }
    fn message(&self, key: &str, name: &str, n: i32) -> String {
        self.ui
            .unwrap()
            .global::<Desk>()
            .invoke_message(key.into(), name.into(), n)
            .to_string()
    }
    fn dialog(&self, key: &str, detail: String, name: &str) {
        let ui = self.ui.unwrap();
        let d = ui.global::<Desk>();
        d.set_detail(detail.into());
        d.set_name(name.into());
        d.set_modal(key.into());
    }
    fn current_list(&self) -> Result<Playlist> {
        let loc = self.location.borrow();
        self.lists
            .borrow()
            .iter()
            .find(|l| l.id.to_string() == loc.key)
            .cloned()
            .context("playlist disappeared")
    }
    fn row_id(&self, i: i32) -> Result<Uuid> {
        self.rows
            .borrow()
            .get(i as usize)
            .map(|r| r.id)
            .context("song not in view")
    }
    fn lists_changed(&self) -> Result<()> {
        self.lists.replace(self.db.borrow().playlists()?);
        self.configure()?;
        self.present();
        Ok(())
    }
    fn add_to_list(&self, mut list: Playlist, ids: &[Uuid]) -> Result<()> {
        let mut existing: HashSet<_> = list.tracks.iter().copied().collect();
        let old = list.tracks.len();
        list.tracks
            .extend(ids.iter().copied().filter(|id| existing.insert(*id)));
        let added = list.tracks.len() - old;
        if added > 0 {
            self.db.borrow_mut().save_playlist(&list)?;
            self.lists_changed()?;
        }
        self.flash(
            if added == 0 { "duplicate" } else { "added" },
            &list.name,
            added as i32,
        );
        Ok(())
    }
    fn favorites(&self, ids: &[Uuid]) -> Result<()> {
        let indexes = self.index.borrow();
        let mut rows = self.rows.borrow_mut();
        let enable = ids
            .iter()
            .filter_map(|id| indexes.get(id))
            .any(|&i| rows[i].favorite.is_none());
        self.db.borrow_mut().favorites(ids, enable)?;
        for id in ids {
            if let Some(&i) = indexes.get(id) {
                rows[i].favorite = enable.then(weiwan_persistence::now);
            }
        }
        drop(rows);
        drop(indexes);
        self.current_ui();
        self.present();
        self.selection_ui();
        Ok(())
    }
    pub fn action(self: &Rc<Self>, action: &str, i: i32) -> Result<()> {
        let ui = self.ui.unwrap();
        let d = ui.global::<Desk>();
        match action {
            "licenses" => {
                let path = std::env::current_exe()?
                    .with_file_name("licenses")
                    .join("index.txt");
                let text=std::fs::read_to_string(path).unwrap_or_else(|_|"Slint · Slint Royalty-Free 2.0\nSymphonia · MPL-2.0\nCPAL · Apache-2.0\nrubato · MIT\nrusqlite · MIT\nSQLite · Public Domain\nLofty / image / tray-icon / rtrb · MIT OR Apache-2.0\nsouvlaki / rfd / caseless · MIT\nnotify · CC0-1.0\nencoding_rs · (Apache-2.0 OR MIT) AND BSD-3-Clause\nLucide · ISC / MIT".into());
                d.set_notices(text.into());
            }
            "homepage" => {
                std::process::Command::new("explorer.exe")
                    .arg("https://github.com/Loremmlel/WeiWan")
                    .spawn()?;
            }
            "nav" => {
                self.go(
                    Location {
                        page: i,
                        ..Default::default()
                    },
                    true,
                );
            }
            "search" => {
                if self.location.borrow().page != 0 {
                    let old = self.location.replace(Location::default());
                    self.stack.borrow_mut().push((old, String::new(), 0));
                    d.set_overlay("".into());
                    ui.set_page(0);
                    self.imported_list.take();
                    self.clear_selection();
                    if ui.get_query().is_empty() {
                        self.present();
                    }
                }
                ui.set_search_open(true);
            }
            "search-section" => {
                d.set_search_section(i);
                self.clear_selection();
                self.present();
            }
            "selected-pick" | "selected-append" | "selected-favorite" => {
                if let Some(id) = self
                    .library
                    .visible_ids()
                    .iter()
                    .find(|id| self.selection.borrow().contains(id))
                {
                    self.action(action.trim_start_matches("selected-"), *id as i32)?;
                }
            }
            "play-album" => {
                self.action("to-album", i)?;
                self.start_view(None, None);
            }
            "breadcrumb" => {
                let loc = self.location.borrow().clone();
                let path = Path::new(&loc.key);
                let root = self
                    .roots
                    .borrow()
                    .iter()
                    .rev()
                    .find(|r| r.enabled && weiwan_library::paths::within(path, &r.path))
                    .context("folder disappeared")?
                    .path
                    .clone();
                let p = root.join(
                    weiwan_library::paths::strip_prefix(path, &root)
                        .context("folder disappeared")?
                        .components()
                        .take(i.max(0) as usize)
                        .collect::<PathBuf>(),
                );
                let name = p
                    .file_name()
                    .unwrap_or(p.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                self.go(
                    Location {
                        page: 12,
                        key: p.to_string_lossy().into_owned(),
                        name,
                    },
                    true,
                );
            }
            "back" => {
                let (loc, query, section) = self.stack.borrow_mut().pop().unwrap_or_default();
                self.go(loc, false);
                if !query.is_empty() {
                    ui.set_query(query.into());
                    ui.set_search_open(true);
                    d.set_search_section(section);
                    self.present();
                }
            }
            "group" => {
                let group = self
                    .groups
                    .borrow()
                    .get(i as usize)
                    .cloned()
                    .context("group disappeared")?;
                let page = match group.kind {
                    "album" => 9,
                    "artist" => 10,
                    "folder" => 12,
                    "playlist" => 11,
                    _ => return Ok(()),
                };
                self.go(
                    Location {
                        page,
                        key: group.key,
                        name: if group.name.is_empty() {
                            self.message("unknown-artist", "", 0)
                        } else {
                            group.name
                        },
                    },
                    true,
                );
            }
            "playlist" => {
                let list = self
                    .lists
                    .borrow()
                    .get(i as usize)
                    .cloned()
                    .context("playlist disappeared")?;
                self.go(
                    Location {
                        page: 11,
                        key: list.id.to_string(),
                        name: list.name,
                    },
                    true,
                );
            }
            "to-album" | "to-artist" | "album-artist" => {
                let rows = self.rows.borrow();
                let r = rows.get(i as usize).context("song disappeared")?;
                let loc = if action == "to-album" {
                    Location {
                        page: 9,
                        key: browse::album(r),
                        name: if r.file.album.is_empty() {
                            self.message("unknown-album", "", 0)
                        } else {
                            tags::album_name(&r.file).to_owned()
                        },
                    }
                } else {
                    let name = if action == "album-artist" {
                        tags::album_artist(&r.file).to_owned()
                    } else {
                        r.file.tags.artists.first().cloned().unwrap_or_default()
                    };
                    Location {
                        page: 10,
                        key: tags::norm(&name),
                        name: if name.is_empty() {
                            self.message("unknown-artist", "", 0)
                        } else {
                            name
                        },
                    }
                };
                drop(rows);
                self.go(loc, true);
            }
            "collection-append" | "collection-pick" => {
                let rows = self.rows.borrow();
                let ids: Vec<_> = self
                    .library
                    .visible_ids()
                    .iter()
                    .map(|&i| rows[i].id)
                    .collect();
                drop(rows);
                if action == "collection-append" {
                    self.queue.borrow_mut().add(&ids, false);
                    self.current_ui();
                    self.queue_ui();
                    self.refresh_lyrics();
                    self.save_soon();
                    self.flash("appended", "", ids.len() as i32);
                } else {
                    self.pending_ids.replace(ids);
                    self.dialog("pick", String::new(), "");
                }
            }
            "sort-direction" => {
                let page = self.location.borrow().page;
                let key = page.to_string();
                let mut pref = self.prefs.borrow_mut();
                let order = pref
                    .sorts
                    .entry(key)
                    .or_insert((if page == 1 { 2 } else { 0 }, false));
                order.1 = !order.1;
                drop(pref);
                self.save_prefs()?;
                self.present();
            }
            "sort" => {
                let key = self.location.borrow().page.to_string();
                let descending = self.prefs.borrow().sorts.get(&key).is_some_and(|s| s.1);
                self.prefs.borrow_mut().sorts.insert(key, (i, descending));
                self.save_prefs()?;
                self.present();
            }
            "select-all" => {
                let ids = self.library.visible_ids();
                self.selection.replace(ids.into_iter().collect());
                self.selection_ui();
            }
            "deselect" => self.clear_selection(),
            "play-all" | "random-all" => self.start_view(None, Some(action == "random-all")),
            "shuffle" => {
                let enabled = !self.queue.borrow().shuffle;
                self.queue.borrow_mut().set_shuffle(enabled);
                self.queue_ui();
                self.save_soon();
            }
            "repeat" => {
                let mode = self.queue.borrow().repeat.cycle();
                self.queue.borrow_mut().repeat = mode;
                self.queue_ui();
                self.save_soon();
            }
            "next-insert" | "append" => {
                let ids = self.ids_for(i);
                let empty = self.queue.borrow().items().is_empty();
                self.queue.borrow_mut().add(&ids, action == "next-insert");
                if empty {
                    self.current_ui();
                    self.refresh_lyrics();
                }
                self.queue_ui();
                self.save_soon();
                self.flash(
                    if action == "append" {
                        "appended"
                    } else {
                        "inserted"
                    },
                    "",
                    ids.len() as i32,
                );
            }
            "queue" => {
                d.set_overlay(
                    if d.get_overlay() == "queue" {
                        ""
                    } else {
                        "queue"
                    }
                    .into(),
                );
                self.queue_ui();
                self.lyric_timer.stop();
            }
            "queue-jump" => {
                if self.queue.borrow_mut().jump(i as usize) {
                    self.open(0, true);
                }
            }
            "queue-clear" | "queue-remove" | "queue-up" | "queue-down" => {
                let mut q = self.queue.borrow_mut();
                if matches!(action, "queue-clear" | "queue-remove") {
                    self.undo.replace(Some(Undo::Queue(q.clone())));
                }
                match action {
                    "queue-clear" => q.clear_upcoming(),
                    "queue-remove" => q.remove(i as usize),
                    "queue-up" => q.move_item(i as usize, (i - 1) as usize),
                    _ => q.move_item(i as usize, (i + 1) as usize),
                }
                drop(q);
                self.queue_ui();
                self.save_soon();
                if matches!(action, "queue-clear" | "queue-remove") {
                    self.flash("undo", &self.message("queue", "", 0), 0);
                }
            }
            "lyrics" => {
                if self.current().is_some() {
                    let show = d.get_overlay() != "now";
                    d.set_overlay(if show { "now" } else { "" }.into());
                    if show {
                        self.refresh_lyrics();
                    }
                    self.sync_lyric(show && self.player.state().status == Status::Playing);
                }
            }
            "line" => {
                if let Some(r) = self.current() {
                    let t = self.lyrics.borrow().target_ms(i as usize, r.offset);
                    if let Some(ms) = t {
                        self.seek(ms);
                    }
                }
            }
            "offset" => {
                if let Some(r) = self.current() {
                    let offset = r.offset.saturating_add(i as i64 * 500);
                    self.db
                        .borrow()
                        .set_lyric(r.id, r.lyric.as_deref(), offset)?;
                    let idx = self.index.borrow()[&r.id];
                    self.rows.borrow_mut()[idx].offset = offset;
                    self.current_ui();
                    self.sync_lyric(self.player.state().status == Status::Playing);
                }
            }
            "favorite-current" => {
                if let Some(item) = self.queue.borrow().current() {
                    self.favorites(&[item.track])?;
                }
            }
            "favorite" => self.favorites(&self.ids_for(i))?,
            "new" => {
                self.pending_ids.borrow_mut().clear();
                self.dialog("new", String::new(), "");
            }
            "rename" => {
                let l = self.current_list()?;
                self.dialog("rename", String::new(), &l.name);
            }
            "delete-list" => {
                let l = self.current_list()?;
                self.dialog(action, self.message("confirm-list", &l.name, 0), "");
            }
            "pick" => {
                self.pending_ids.replace(self.ids_for(i));
                self.dialog("pick", String::new(), "");
            }
            "add-to-list" => {
                let list = self
                    .lists
                    .borrow()
                    .get(i as usize)
                    .cloned()
                    .context("playlist disappeared")?;
                self.add_to_list(list, &self.pending_ids.borrow())?;
                d.set_modal("".into());
            }
            "playlist-remove" | "playlist-up" | "playlist-down" => {
                let mut list = self.current_list()?;
                let ids = self.ids_for(i);
                if action == "playlist-remove" {
                    self.undo.replace(Some(Undo::Playlist(list.clone())));
                    list.tracks.retain(|id| !ids.contains(id));
                } else if let Some(p) = list.tracks.iter().position(|id| ids.first() == Some(id)) {
                    let to = if action == "playlist-up" {
                        p.saturating_sub(1)
                    } else {
                        (p + 1).min(list.tracks.len() - 1)
                    };
                    list.tracks.swap(p, to);
                }
                self.db.borrow_mut().save_playlist(&list)?;
                self.lists_changed()?;
                self.clear_selection();
                if action == "playlist-remove" {
                    self.flash("undo", &list.name, 0);
                }
            }
            "undo" => {
                let undo = self.undo.borrow_mut().take();
                match undo {
                    Some(Undo::Playlist(l)) => {
                        self.db.borrow_mut().save_playlist(&l)?;
                        self.lists_changed()?;
                    }
                    Some(Undo::Queue(mut q)) => {
                        let current = self.queue.borrow().current();
                        if let Some(current) = current
                            && let Some(at) = q.items().iter().position(|it| it.id == current.id)
                        {
                            q.jump(at);
                            self.queue.replace(q);
                        }
                        self.queue_ui();
                        self.save_soon();
                    }
                    _ => {}
                }
                d.set_note("".into());
                d.set_undoable(false);
            }
            "edit-art" => self.editor_art()?,
            "edit-changed" => {
                if let Some(&id) = self.pending_ids.borrow().first()
                    && let Some(&i) = self.index.borrow().get(&id)
                {
                    let rows = self.rows.borrow();
                    let before = edit_values(&rows[i].file);
                    d.set_edit_dirty(
                        d.get_edit_cover() != d.get_original_cover()
                            || d.get_fields()
                                .iter()
                                .zip(before)
                                .any(|(f, (_, v))| f.value.trim() != v),
                    );
                }
            }
            "edit" => {
                d.set_edit_dirty(false);
                let rows = self.rows.borrow();
                let r = rows.get(i as usize).context("song disappeared")?;
                let cover = r.fields.get("cover").map(String::as_str).unwrap_or("");
                d.set_edit_cover(cover.into());
                d.set_original_cover(cover.into());
                self.pending_ids.replace(vec![r.id]);
                let values = edit_values(&r.file);
                let originals = edit_values(&r.original);
                d.set_fields(model(
                    values
                        .into_iter()
                        .zip(originals)
                        .map(|((key, val), (_, original))| FieldRow {
                            key: key.into(),
                            value: val.into(),
                            original: original.into(),
                        })
                        .collect(),
                ));
                d.set_repaired_tag(r.file.tags.encoding_fixed);
                drop(rows);
                self.dialog("edit", String::new(), "");
                self.editor_art()?;
            }
            "note-action" => {
                if d.get_note_action() == "relocate" {
                    if let Some(id) = self.problem_track.get() {
                        self.select_file("relocate", Some(id));
                    }
                } else {
                    self.toggle();
                }
                d.set_note("".into());
            }
            "scan" => self.scan(),
            "fs-change" => self.file_changed(),
            "pause-scan" => self.pause_scan(),
            "cancel-scan" => self.cancel_scan(),
            "remove-root" => {
                let path = self
                    .roots
                    .borrow()
                    .iter()
                    .filter(|r| r.enabled)
                    .nth(i as usize)
                    .context("root disappeared")?
                    .path
                    .clone();
                self.dialog(
                    action,
                    self.message("confirm-root", &path.to_string_lossy(), 0),
                    "",
                );
                self.pending_root.replace(Some(path));
            }
            "clear-history" => self.dialog(action, self.message("confirm-history", "", 0), ""),
            "cancel-dialog" => {
                if d.get_modal() == "database" {
                    self.quit();
                } else {
                    d.set_modal("".into());
                    self.pending_backup.borrow_mut().take();
                }
            }
            "confirm" => self.confirm()?,
            "add-root" | "exclude" | "import" | "export" | "import-m3u" | "export-m3u"
            | "export-log" => self.select_file(action, None),
            "relocate" | "cover" | "album-cover" => self.select_file(action, Some(self.row_id(i)?)),
            "edit-cover" => self.select_file(action, self.pending_ids.borrow().first().copied()),
            "reset-album-cover" => {
                let id = self.row_id(i)?;
                self.album_cover(id, None)?;
            }
            "import-lyrics" => {
                if let Some(item) = self.queue.borrow().current() {
                    self.select_file(action, Some(item.track));
                }
            }
            "reveal" => {
                if let Some(r) = self.rows.borrow().get(i as usize) {
                    std::process::Command::new("explorer.exe")
                        .arg(format!("/select,{}", r.file.path.display()))
                        .spawn()?;
                }
            }
            "include" => {
                let mut v: Vec<PathBuf> = self.db.borrow().get("excluded")?.unwrap_or_default();
                if (i as usize) < v.len() {
                    v.remove(i as usize);
                    self.db.borrow().set("excluded", &v)?;
                    self.configure()?;
                    self.scan();
                }
            }
            "startup" | "monitor" | "restore" | "tray" | "theme" | "motion" | "cache-limit" => {
                {
                    let mut p = self.prefs.borrow_mut();
                    match action {
                        "startup" => p.startup = !p.startup,
                        "monitor" => p.monitor = !p.monitor,
                        "restore" => p.restore = !p.restore,
                        "tray" => {
                            if let Some(native) = self.native.borrow_mut().as_mut() {
                                native.set_tray(!p.tray)?;
                            }
                            p.tray = !p.tray;
                        }
                        "theme" => p.theme = i.clamp(0, 2),
                        "motion" => {
                            p.motion =
                                Some(!ui.global::<weiwan_windows_app::Theme>().get_reduce_motion())
                        }
                        _ => {
                            p.cache = match p.cache {
                                64 => 128,
                                128 => 256,
                                256 => 512,
                                _ => 64,
                            };
                            self.art_cache.set_limit(p.cache);
                        }
                    }
                }
                self.save_prefs()?;
                self.configure()?;
                if action == "monitor" {
                    self.configure_watch();
                }
            }
            "clear-cache" => {
                self.art_cache.clear();
                self.configure()?;
            }
            "clear-log" => {
                for n in ["diagnostic.log", "diagnostic.previous.log"] {
                    let p = self.dir.join(n);
                    if p.is_file() {
                        std::fs::remove_file(p)?;
                    }
                }
            }
            "show" | "window-restored" => {
                if action == "show"
                    && let Some(n) = self.native.borrow().as_ref()
                {
                    n.show();
                }
                self.current_ui();
                let status = self.player.state().status;
                crate::update_play_button(&ui, status);
                self.sync_lyric(status == Status::Playing);
            }
            "system-play" => {
                if self.player.state().status != Status::Playing {
                    self.toggle();
                }
            }
            "system-pause" => {
                if self.active.get() {
                    self.player.set_paused(true);
                    self.watch();
                }
            }
            "system-toggle" => self.toggle(),
            "system-skip" => self.skip(i),
            "system-seek" => self.seek(i.max(0) as u64),
            "quit" => self.quit(),
            _ => {}
        }
        Ok(())
    }
    fn album_cover(self: &Rc<Self>, id: Uuid, path: Option<&Path>) -> Result<()> {
        let index = *self.index.borrow().get(&id).context("song disappeared")?;
        let key = browse::album(&self.rows.borrow()[index]);
        let mut covers: std::collections::HashMap<String, PathBuf> =
            self.db.borrow().get("album_covers")?.unwrap_or_default();
        if let Some(path) = path {
            covers.insert(key, self.db.borrow().keep_cover(path)?);
        } else {
            covers.remove(&key);
        }
        self.db.borrow().set("album_covers", &covers)?;
        self.reload(false);
        Ok(())
    }
    pub fn move_item(self: &Rc<Self>, kind: &str, from: i32, to: i32) -> Result<()> {
        if from == to {
            return Ok(());
        }
        if kind == "queue" {
            let mut q = self.queue.borrow_mut();
            if from <= q.cursor() as i32 || from as usize >= q.items().len() {
                return Ok(());
            }
            let to = to.clamp(q.cursor() as i32 + 1, q.items().len() as i32 - 1);
            if from == to {
                return Ok(());
            }
            q.move_item(from as usize, to as usize);
            drop(q);
            self.queue_ui();
            self.save_soon();
        } else if kind == "playlist" && self.ui.unwrap().global::<Desk>().get_sort() < 0 {
            let mut list = self.current_list()?;
            if from < 0 || from as usize >= list.tracks.len() {
                return Ok(());
            }
            let to = to.clamp(0, list.tracks.len() as i32 - 1) as usize;
            if to == from as usize {
                return Ok(());
            }
            let id = list.tracks.remove(from as usize);
            list.tracks.insert(to, id);
            self.db.borrow_mut().save_playlist(&list)?;
            self.lists_changed()?;
        }
        Ok(())
    }
    fn editor_art(self: &Rc<Self>) -> Result<()> {
        let id = *self
            .pending_ids
            .borrow()
            .first()
            .context("no edit target")?;
        let ui = self.ui.unwrap();
        let d = ui.global::<Desk>();
        let chosen = d.get_edit_cover().to_string();
        let rows = self.rows.borrow();
        let record = &rows[*self.index.borrow().get(&id).context("song disappeared")?];
        let path = record.file.path.clone();
        let album_covers = self
            .db
            .borrow()
            .get::<std::collections::HashMap<String, PathBuf>>("album_covers")?
            .unwrap_or_default();
        let override_path = if chosen.is_empty() {
            album_covers.get(&record.album).cloned()
        } else {
            Some(PathBuf::from(&chosen))
        };
        let preferred = override_path.is_some();
        let cover = override_path
            .map(|p| self.db.borrow().resolve_cover(&p))
            .or_else(|| record.original.cover.clone());
        d.set_edit_art(Default::default());
        if cover.is_none() && !record.original.may_have_art() {
            return Ok(());
        }
        let cache = self.art_cache.handle();
        self.in_background(
            move || {
                Ok(cache
                    .picture(&path, cover.as_deref(), preferred, 320)
                    .and_then(|p| image::open(p).ok())
                    .map(|img| img.into_rgba8()))
            },
            move |a, art| {
                let u = a.ui.unwrap();
                let d = u.global::<Desk>();
                if d.get_modal() == "edit"
                    && d.get_edit_cover() == chosen
                    && a.pending_ids.borrow().first() == Some(&id)
                    && let Some(p) = art
                {
                    d.set_edit_art(slint::Image::from_rgba8(
                        slint::SharedPixelBuffer::clone_from_slice(
                            p.as_raw(),
                            p.width(),
                            p.height(),
                        ),
                    ));
                }
                Ok(())
            },
        );
        Ok(())
    }
    fn save_prefs(&self) -> Result<()> {
        self.db.borrow().set("preferences", &*self.prefs.borrow())
    }
    fn confirm(self: &Rc<Self>) -> Result<()> {
        let ui = self.ui.unwrap();
        let d = ui.global::<Desk>();
        let mode = d.get_modal();
        let name = d.get_name().trim().to_string();
        match mode.as_str() {
            "new" | "rename" => {
                if name.is_empty() {
                    self.flash("name", "", 0);
                    return Ok(());
                }
                let mut list = if mode == "rename" {
                    self.current_list()?
                } else {
                    Playlist {
                        id: Uuid::new_v4(),
                        name: String::new(),
                        tracks: self.pending_ids.borrow().clone(),
                    }
                };
                list.name = name.clone();
                self.db.borrow_mut().save_playlist(&list)?;
                self.lists_changed()?;
                self.go(
                    Location {
                        page: 11,
                        key: list.id.to_string(),
                        name: name.clone(),
                    },
                    true,
                );
                self.flash("created", &name, 0);
            }
            "pick" => {
                self.dialog("new", String::new(), "");
                return Ok(());
            }
            "delete-list" => {
                let l = self.current_list()?;
                self.db.borrow().delete_playlist(l.id)?;
                self.lists_changed()?;
                self.go(
                    Location {
                        page: 7,
                        ..Default::default()
                    },
                    false,
                );
            }
            "clear-history" => {
                self.db.borrow().clear_history()?;
                self.reload(false);
            }
            "remove-root" => {
                if let Some(path) = self.pending_root.borrow_mut().take() {
                    self.db.borrow().root(&path, false)?;
                    self.refresh_roots()?;
                    self.reload(false);
                }
            }
            "import" => {
                if let Some(backup) = self.pending_backup.borrow_mut().take() {
                    let replace = d.get_replace_import();
                    let path = self.config_path();
                    self.in_background(
                        move || {
                            backup.import(
                                &mut weiwan_persistence::Store::open(
                                    &path,
                                    Path::new(crate::app::DEFAULT_ROOT),
                                )?,
                                replace,
                            )
                        },
                        |a, ()| {
                            a.reload(false);
                            a.flash("saved", "", 0);
                            Ok(())
                        },
                    );
                }
            }
            "edit" => {
                if !d.get_edit_dirty() {
                    return Ok(());
                }
                let id = *self
                    .pending_ids
                    .borrow()
                    .first()
                    .context("no edit target")?;
                let index = *self.index.borrow().get(&id).context("song disappeared")?;
                let mut fields = self.rows.borrow()[index].fields.clone();
                for f in d.get_fields().iter() {
                    let value = f.value.trim();
                    if f.key == "title" && value.is_empty() {
                        self.flash("empty-title", "", 0);
                        return Ok(());
                    }
                    if matches!(f.key.as_str(), "year" | "number" | "disc")
                        && !value.is_empty()
                        && (value.parse::<u32>().is_err()
                            || (f.key == "year" && value.parse::<u16>().is_err()))
                    {
                        self.flash("bad-number", "", 0);
                        return Ok(());
                    }
                    if value == f.original.as_str() {
                        fields.remove(f.key.as_str());
                    } else {
                        fields.insert(f.key.to_string(), value.to_owned());
                    }
                }
                let cover = d.get_edit_cover();
                if cover.is_empty() {
                    fields.remove("cover");
                } else if cover != d.get_original_cover() {
                    fields.insert(
                        "cover".into(),
                        self.db
                            .borrow()
                            .keep_cover(Path::new(cover.as_str()))?
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
                self.db.borrow().edit(id, &fields)?;
                self.reload(false);
            }
            _ => {}
        }
        d.set_modal("".into());
        Ok(())
    }
    fn refresh_roots(self: &Rc<Self>) -> Result<()> {
        self.roots.replace(self.db.borrow().roots()?);
        self.configure()?;
        self.configure_watch();
        Ok(())
    }
    fn select_file(self: &Rc<Self>, action: &str, track: Option<Uuid>) {
        let action = action.to_string();
        let weak = Rc::downgrade(self);
        let list = if action == "export-m3u" {
            self.current_list().ok()
        } else {
            None
        };
        slint::spawn_local(async move {
            let picker = rfd::AsyncFileDialog::new();
            let choice = match action.as_str() {
                "add-root" | "exclude" => picker.pick_folder().await,
                "export" => {
                    picker
                        .set_file_name("Weiwan.json")
                        .add_filter("JSON", &["json"])
                        .save_file()
                        .await
                }
                "import" => picker.add_filter("JSON", &["json"]).pick_file().await,
                "export-m3u" => {
                    picker
                        .set_file_name("Weiwan.m3u8")
                        .add_filter("M3U8", &["m3u8"])
                        .save_file()
                        .await
                }
                "import-m3u" => {
                    picker
                        .add_filter("M3U8", &["m3u8", "m3u"])
                        .pick_file()
                        .await
                }
                "export-log" => {
                    picker
                        .set_file_name("Weiwan.log")
                        .add_filter("Log", &["log"])
                        .save_file()
                        .await
                }
                "cover" | "album-cover" | "edit-cover" => {
                    picker
                        .add_filter("JPEG / PNG", &["jpg", "jpeg", "png"])
                        .pick_file()
                        .await
                }
                "import-lyrics" => {
                    picker
                        .add_filter("LRC / TXT", &["lrc", "txt"])
                        .pick_file()
                        .await
                }
                _ => {
                    picker
                        .add_filter(
                            "Audio",
                            &["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus"],
                        )
                        .pick_file()
                        .await
                }
            };
            if let Some(p) = choice
                && let Some(a) = weak.upgrade()
                && let Err(e) = a.file_action(&action, p.path(), track, list)
            {
                a.error(&e);
            }
        })
        .expect("Slint main thread");
    }
    pub(crate) fn file_action(
        self: &Rc<Self>,
        action: &str,
        path: &Path,
        track: Option<Uuid>,
        list: Option<Playlist>,
    ) -> Result<()> {
        match action {
            "add-root" => {
                self.db.borrow().root(path, true)?;
                self.refresh_roots()?;
                self.scan();
            }
            "exclude" => {
                let mut v: Vec<PathBuf> = self.db.borrow().get("excluded")?.unwrap_or_default();
                if !v.iter().any(|p| weiwan_library::paths::same(p, path)) {
                    v.push(path.to_owned());
                }
                self.db.borrow().set("excluded", &v)?;
                self.configure()?;
                self.scan();
            }
            "relocate" => {
                let id = track.context("missing track")?;
                if let Some(old) = self.db.borrow_mut().relocate(id, path)? {
                    self.queue.borrow_mut().replace_track(old, id);
                }
                self.reload(false);
            }
            "edit-cover" => {
                if self.ui.unwrap().global::<Desk>().get_modal() == "edit"
                    && self.pending_ids.borrow().first().copied() == track
                {
                    self.ui
                        .unwrap()
                        .global::<Desk>()
                        .set_edit_cover(path.to_string_lossy().as_ref().into());
                }
            }
            "album-cover" => self.album_cover(track.context("missing track")?, Some(path))?,
            "cover" => {
                let id = track.context("missing track")?;
                let mut fields = self.rows.borrow()
                    [*self.index.borrow().get(&id).context("song disappeared")?]
                .fields
                .clone();
                fields.insert(
                    "cover".into(),
                    self.db
                        .borrow()
                        .keep_cover(path)?
                        .to_string_lossy()
                        .into_owned(),
                );
                self.db.borrow().edit(id, &fields)?;
                self.reload(false);
                self.refresh_lyrics();
            }
            "import-lyrics" => {
                let id = track.context("missing track")?;
                let text = weiwan_library::lyrics::decode(&std::fs::read(path)?);
                let idx = *self.index.borrow().get(&id).context("song disappeared")?;
                let offset = self.rows.borrow()[idx].offset;
                self.db.borrow().set_lyric(id, Some(&text), offset)?;
                self.rows.borrow_mut()[idx].lyric = Some(text);
                self.refresh_lyrics();
            }
            "export" => {
                let destination = path.to_owned();
                let source = self.config_path();
                self.in_background(
                    move || {
                        let db = weiwan_persistence::Store::open(
                            &source,
                            Path::new(crate::app::DEFAULT_ROOT),
                        )?;
                        atomic_write(
                            &destination,
                            "json",
                            &serde_json::to_vec_pretty(&Backup::export(&db)?)?,
                        )
                    },
                    |a, ()| {
                        a.flash("saved", "", 0);
                        Ok(())
                    },
                );
            }
            "import" => {
                let path = path.to_owned();
                self.in_background(
                    move || Backup::parse(&std::fs::read(path)?),
                    |a, b| {
                        let ui = a.ui.unwrap();
                        let d = ui.global::<Desk>();
                        d.set_replace_import(false);
                        a.dialog(
                            "import",
                            d.invoke_backup_summary(
                                b.count() as i32,
                                b.playlists.len() as i32,
                                b.favorites() as i32,
                                b.corrections() as i32,
                            )
                            .to_string(),
                            "",
                        );
                        a.pending_backup.replace(Some(b));
                        Ok(())
                    },
                );
            }
            "export-m3u" => {
                let list = list.context("no playlist")?;
                let rows = self.rows.borrow();
                let indexes = self.index.borrow();
                let mut text = String::from("#EXTM3U\r\n");
                for id in list.tracks {
                    if let Some(&i) = indexes.get(&id) {
                        let f = &rows[i].file;
                        let p = weiwan_library::paths::strip_prefix(
                            &f.path,
                            path.parent().unwrap_or(Path::new("")),
                        )
                        .unwrap_or(&f.path);
                        text.push_str(&p.to_string_lossy());
                        text.push_str("\r\n");
                    }
                }
                atomic_write(path, "m3u8", text.as_bytes())?;
            }
            "import-m3u" => {
                let origin = self.location.borrow().clone();
                let query = self.ui.unwrap().get_query();
                let path = path.to_owned();
                let db_path = self.config_path();
                self.in_background(
                    move || {
                        let mut db = weiwan_persistence::Store::open(
                            &db_path,
                            Path::new(crate::app::DEFAULT_ROOT),
                        )?;
                        let existing = db
                            .records()?
                            .into_iter()
                            .map(|r| {
                                (
                                    weiwan_library::paths::key(&r.file.path),
                                    (
                                        r.id,
                                        r.art_revision.0 < 0
                                            || (r.enabled
                                                && r.file.tags.status == tags::FileStatus::Missing),
                                    ),
                                )
                            })
                            .collect::<std::collections::HashMap<_, _>>();
                        let source = weiwan_library::lyrics::decode(&std::fs::read(&path)?);
                        let mut tracks = vec![];
                        let mut seen = HashSet::new();
                        for line in source
                            .trim_start_matches('\u{feff}')
                            .lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains("://"))
                        {
                            let file = std::path::absolute(
                                path.parent().context("no parent directory")?.join(line),
                            )?;
                            let (id, needs_probe) =
                                match existing.get(&weiwan_library::paths::key(&file)) {
                                    Some(&track) => track,
                                    None => (db.hint(&file)?, true),
                                };
                            if !seen.insert(id) {
                                continue;
                            }
                            // A failed file read leaves the missing track in its playlist position.
                            if needs_probe
                                && let Err(error) = db.relocate(id, &file)
                                && !error.is::<std::io::Error>()
                            {
                                return Err(error);
                            }
                            tracks.push(id);
                        }
                        let list = Playlist {
                            id: Uuid::new_v4(),
                            name: path
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            tracks,
                        };
                        db.save_playlist(&list)?;
                        Ok(list)
                    },
                    move |a, list| {
                        if *a.location.borrow() == origin && a.ui.unwrap().get_query() == query {
                            a.imported_list.replace(Some(Location {
                                page: 11,
                                key: list.id.to_string(),
                                name: list.name,
                            }));
                        }
                        a.reload(false);
                        Ok(())
                    },
                );
            }
            "export-log" => {
                let mut bytes = Vec::new();
                for n in ["diagnostic.previous.log", "diagnostic.log"] {
                    if let Ok(b) = std::fs::read(self.dir.join(n)) {
                        bytes.extend(b);
                    }
                }
                atomic_write(path, "log", &bytes)?;
            }
            _ => {}
        }
        Ok(())
    }
}
fn atomic_write(path: &Path, extension: &str, bytes: &[u8]) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(extension)),
        "unexpected export extension"
    );
    let mut f = tempfile::NamedTempFile::new_in(path.parent().context("no parent directory")?)?;
    f.write_all(bytes)?;
    f.as_file().sync_all()?;
    f.persist(path)?;
    Ok(())
}
fn edit_values(f: &TrackFile) -> Vec<(&'static str, String)> {
    vec![
        ("title", f.title.clone()),
        ("artist", f.artist.clone()),
        ("album", f.album.clone()),
        ("album_artist", f.tags.album_artists.join(" / ")),
        (
            "disc",
            f.tags.disc.map(|n| n.to_string()).unwrap_or_default(),
        ),
        (
            "number",
            f.tags.number.map(|n| n.to_string()).unwrap_or_default(),
        ),
        (
            "year",
            f.tags.year.map(|n| n.to_string()).unwrap_or_default(),
        ),
        ("genre", f.tags.genre.clone()),
    ]
}
