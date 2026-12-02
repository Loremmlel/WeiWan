use crate::{
    EditField, Phone,
    runtime::{self, Catalog, Prefs, state},
    view::*,
};
use anyhow::{Context, Result, ensure};
use rand::seq::IteratorRandom;
use slint::{ComponentHandle, Model, Timer};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use uuid::Uuid;
use weiwan_library::tags::{self, FileStatus};
use weiwan_persistence::{Playlist, backup::Backup, browse};

impl View {
    pub fn action(self: &Rc<Self>, name: &str, i: i32) {
        if let Err(e) = self.run(name, i) {
            runtime::failure(&e);
        }
    }
    fn run(self: &Rc<Self>, name: &str, i: i32) -> Result<()> {
        let ui = self.ui.unwrap();
        let p = ui.global::<Phone>();
        match name {
            "back" => {
                if !p.get_dialog().is_empty() {
                    p.set_dialog("".into());
                    self.confirm.take();
                    return Ok(());
                }
                if !p.get_sheet().is_empty() {
                    p.set_sheet("".into());
                    return Ok(());
                }
                if p.get_queue_open() {
                    p.set_queue_open(false);
                    return Ok(());
                }
                if p.get_full() {
                    p.set_full(false);
                    self.stop_lyrics();
                    return Ok(());
                }
                if self.loc().page == 13 && self.search_section.replace(0) != 0 {
                    self.present();
                    return Ok(());
                }
                if self.loc().page == 16 {
                    self.cover_input.take();
                }
                let tab = self.tab.get();
                if self.stacks.borrow()[tab].len() > 1 {
                    self.stacks.borrow_mut()[tab].pop();
                    self.present();
                    self.restore_scroll();
                } else if tab != 0 {
                    self.switch_tab(0);
                } else {
                    self.call("background", 0);
                }
            }
            "tab" => self.switch_tab(i.clamp(0, 2) as usize),
            "library-tab" => {
                let page = [0, 1, 3, 4][i.clamp(0, 3) as usize];
                self.stacks.borrow_mut()[0] = vec![Trail {
                    loc: route(page, "", "音乐库"),
                    scroll: 0.,
                }];
                self.present();
                ui.invoke_top();
            }
            "search" => self.search(),
            "search-songs" | "search-artists" | "search-albums" => {
                self.search_section.set(if name == "search-songs" {
                    1
                } else if name == "search-albums" {
                    2
                } else {
                    3
                });
                self.present();
            }
            "row" | "more" => {
                let target = self
                    .targets
                    .borrow()
                    .get(i as usize)
                    .cloned()
                    .context("项目已变化")?;
                self.target(target, name == "more")?;
            }
            "settings" => self.open(route(8, "", "设置")),
            "grant" => {
                let mut rt = state();
                rt.asked = true;
                rt.submit(|db| db.set("asked", &true));
                rt.changed();
                drop(rt);
                self.call("grant", 0);
            }
            "scan" => {
                if !state().permitted {
                    self.action("grant", 0)
                } else {
                    runtime::scan();
                }
            }
            "pause-scan" => {
                let mut rt = state();
                if let Some(s) = &rt.scan {
                    s.pause();
                }
                rt.changed();
            }
            "cancel-scan" => {
                if let Some(s) = &state().scan {
                    s.cancel();
                }
            }
            "folders" | "exclude" | "relocate" | "import-list" => {
                if !state().permitted {
                    self.action("grant", 0);
                    return Ok(());
                }
                self.picker.replace(name.into());
                self.folder.replace(state().storage.clone());
                self.picked.borrow_mut().clear();
                self.open(route(
                    14,
                    "",
                    match name {
                        "relocate" => "重新定位",
                        "import-list" => "导入 M3U8",
                        "exclude" => "排除文件夹",
                        _ => "选择音乐文件夹",
                    },
                ));
            }
            "artist-albums" => {
                let loc = self.loc();
                self.open(route(18, loc.key, format!("{}的专辑", loc.name)));
            }
            "crumb" => {
                let loc = self.loc();
                let base = state().storage.clone();
                let dir = if loc.page == 14 {
                    self.folder.borrow().clone()
                } else {
                    PathBuf::from(&loc.key)
                };
                let next = base.join(
                    dir.strip_prefix(&base)?
                        .components()
                        .take(i.max(0) as usize)
                        .collect::<PathBuf>(),
                );
                if loc.page == 14 {
                    self.folder.replace(next);
                    self.present();
                } else if next == base {
                    self.stacks.borrow_mut()[self.tab.get()].truncate(1);
                    self.present();
                } else {
                    let name = next.file_name().unwrap_or_default().to_string_lossy();
                    self.open(route(12, next.to_string_lossy(), name));
                }
            }
            "up" => {
                if self.loc().page == 14 {
                    let path = self.folder.borrow().clone();
                    if path != state().storage
                        && let Some(parent) = path.parent()
                    {
                        self.folder.replace(parent.to_owned());
                        self.present();
                    }
                } else {
                    self.action("back", 0);
                }
            }
            "check" => {
                let target = self.targets.borrow().get(i as usize).cloned();
                if let Some(Target::Folder(path) | Target::Recommended(path)) = target {
                    let mut picked = self.picked.borrow_mut();
                    if let Some(at) = picked.iter().position(|p| p == &path) {
                        picked.remove(at);
                    } else {
                        picked.push(path);
                    }
                    drop(picked);
                    self.present();
                }
            }
            "add-picked" => {
                let picked = self.picked.borrow().clone();
                ensure!(!picked.is_empty(), "请选择文件夹");
                let exclude = self.picker.borrow().as_str() == "exclude";
                runtime::work(move |db| {
                    if exclude {
                        let mut excluded: Vec<PathBuf> = db.get("excluded")?.unwrap_or_default();
                        for p in picked {
                            if !excluded.contains(&p) {
                                excluded.push(p);
                            }
                        }
                        db.set("excluded", &excluded)?;
                    } else {
                        for p in picked {
                            db.root(&p, true)?;
                        }
                    }
                    runtime::reload(db)?;
                    runtime::scan();
                    Ok(())
                });
                self.action("back", 0);
            }
            "toggle" | "previous" | "next" | "homepage" => self.call(name, 0),
            "seek" => {
                let d = {
                    let rt = state();
                    rt.duration.max(
                        rt.current()
                            .and_then(|r| r.file.duration_ms)
                            .unwrap_or_default(),
                    )
                };
                self.call(
                    "seek",
                    (d as f64 * i.clamp(0, 100000) as f64 / 100000.) as i64,
                );
            }
            "play-all" | "random" => {
                let ids = self.ids.borrow().clone();
                let cat = state().catalog.clone();
                let mut playable = (0..ids.len()).filter(|&i| cat.playable(ids[i]));
                let start = if name == "random" {
                    playable.choose(&mut rand::rng())
                } else {
                    playable.next()
                };
                if let Some(start) = start {
                    self.play(&ids, start, name == "random")?;
                }
            }
            "full" => {
                p.set_full(p.get_has_current());
                self.refresh();
            }
            "lyrics" => {
                p.set_lyrics_mode(!p.get_lyrics_mode());
                self.refresh();
            }
            "line" => {
                let offset = state().current().map_or(0, |r| r.offset);
                if let Some(ms) = self.lyrics.borrow().target_ms(i as usize, offset) {
                    self.call("seek", ms as i64);
                }
            }
            "shuffle" | "repeat" => {
                let mut rt = state();
                let ms = rt.position();
                if name == "shuffle" {
                    let enable = !rt.snapshot.queue.shuffle;
                    rt.snapshot.queue.set_shuffle(enable);
                } else {
                    rt.snapshot.queue.repeat = rt.snapshot.queue.repeat.cycle();
                }
                rt.queue_changed(ms);
                let v = rt.version;
                drop(rt);
                self.call("keep", v as i64);
            }
            "queue" => {
                p.set_queue_open(true);
                self.queue_ui();
            }
            "queue-jump" => {
                let mut rt = state();
                if rt.snapshot.queue.jump(i as usize) {
                    rt.reset_history();
                    rt.queue_changed(0);
                    let v = rt.version;
                    drop(rt);
                    self.call("sync", v as i64);
                }
            }
            "queue-menu" => {
                let (id, can_remove) = {
                    let rt = state();
                    let item = rt
                        .snapshot
                        .queue
                        .items()
                        .get(i as usize)
                        .context("队列已变化")?;
                    (item.track, i as usize > rt.snapshot.queue.cursor())
                };
                self.selected.replace(vec![id]);
                let mut opts = vec![("添加到歌单", "pick-list"), ("前往专辑", "to-album")]
                    .into_iter()
                    .map(cmd)
                    .collect::<Vec<_>>();
                if can_remove {
                    opts.push(("移除".into(), OptionAction::Index("queue-remove".into(), i)));
                }
                self.sheet("队列操作", opts);
            }
            "clear-queue" | "queue-remove" => {
                let mut rt = state();
                let before = rt.snapshot.queue.clone();
                let ms = rt.position();
                if name == "clear-queue" {
                    rt.snapshot.queue.clear_upcoming();
                } else {
                    rt.snapshot.queue.remove(i as usize);
                }
                rt.queue_changed(ms);
                let v = rt.version;
                rt.message("已更新播放队列".into());
                self.undo.replace(Some((rt.note_id, Undo::Queue(before))));
                drop(rt);
                self.call("keep", v as i64);
            }
            "current-menu" | "current-favorite" => {
                let id = state()
                    .current()
                    .map(|r| r.id)
                    .context("还没有正在播放的歌曲")?;
                self.selected.replace(vec![id]);
                if name == "current-menu" {
                    self.song_menu(true)?;
                } else {
                    self.action("favorite", 0);
                }
            }
            "favorite" => {
                let ids = self.selected.borrow().clone();
                let enable = {
                    let rt = state();
                    ids.iter()
                        .any(|id| rt.catalog.record(*id).is_some_and(|r| r.favorite.is_none()))
                };
                runtime::edit(move |db| db.favorites(&ids, enable));
            }
            "insert" | "append" => {
                let ids = self.selected.borrow().clone();
                let mut rt = state();
                let empty = rt.snapshot.queue.items().is_empty();
                let ms = rt.position();
                rt.snapshot.queue.add(&ids, name == "insert");
                rt.queue_changed(ms);
                let v = rt.version;
                rt.message(if name == "insert" {
                    "将在下一首播放".into()
                } else {
                    format!("已添加 {} 首到播放队列", ids.len())
                });
                drop(rt);
                self.call(if empty { "paused" } else { "keep" }, v as i64);
            }
            "selected-play" => {
                let ids = self.selected.borrow().clone();
                if let Some(first) = ids.first() {
                    let view = self.ids.borrow().clone();
                    if ids.len() == 1
                        && let Some(at) = view.iter().position(|id| id == first)
                    {
                        self.play(&view, at, state_shuffle())?;
                    } else {
                        self.play(&ids, 0, false)?;
                    }
                }
            }
            "to-album" | "to-artist" => {
                let r = self.selected_record()?;
                p.set_full(false);
                p.set_queue_open(false);
                let (page, key, title) = if name == "to-album" {
                    (9, r.album, tags::album_name(&r.file).to_owned())
                } else {
                    let artist = r.file.tags.artists.first().cloned().unwrap_or_default();
                    (10, tags::norm(&artist), artist)
                };
                self.open(route(
                    page,
                    key,
                    if title.is_empty() {
                        if page == 9 {
                            "未知专辑"
                        } else {
                            "未知歌手"
                        }
                        .into()
                    } else {
                        title
                    },
                ));
            }
            "pick-list" => {
                let mut options = vec![cmd(("新建歌单…", "new-with-selected"))];
                for l in &state().catalog.lists {
                    options.push((l.name.clone(), OptionAction::List(l.id)));
                }
                self.sheet("添加到歌单", options);
            }
            "new-list" | "new-with-selected" => self.dialog(
                "新建歌单",
                "",
                Confirm::New(if name == "new-list" {
                    vec![]
                } else {
                    self.selected.borrow().clone()
                }),
            ),
            "rename-list" | "delete-list" => {
                let list = self.context_list()?;
                if name == "rename-list" {
                    self.dialog("重命名歌单", "", Confirm::Rename(list.id));
                    p.set_input(list.name.into());
                } else {
                    self.dialog(
                        "删除歌单",
                        &format!("删除“{}”？音乐文件会保留。", list.name),
                        Confirm::Delete(list.id),
                    );
                }
            }
            "remove-from-list" => {
                let mut list = self.context_list()?;
                let before = list.clone();
                let ids = self.selected.borrow();
                list.tracks.retain(|id| !ids.contains(id));
                runtime::edit(move |db| db.save_playlist(&list));
                let mut rt = state();
                rt.message("已从歌单移除".into());
                self.undo.replace(Some((rt.note_id, Undo::List(before))));
            }
            "undo" => {
                match self.undo.take().map(|(_, change)| change) {
                    Some(Undo::List(list)) => runtime::edit(move |db| db.save_playlist(&list)),
                    Some(Undo::Queue(mut q)) => {
                        let mut rt = state();
                        let ms = rt.position();
                        if let Some(current) = rt.snapshot.queue.current()
                            && let Some(pos) = q.items().iter().position(|v| v.id == current.id)
                        {
                            q.jump(pos);
                            rt.snapshot.queue = q;
                            rt.queue_changed(ms);
                            let v = rt.version;
                            drop(rt);
                            self.call("keep", v as i64);
                        }
                    }
                    None => {}
                }
                p.set_note("".into());
            }
            "collection-menu" => {
                if self.loc().page == 11 {
                    self.sheet(
                        "歌单操作",
                        vec![
                            cmd(("排序", "sort")),
                            cmd(("重命名…", "rename-list")),
                            cmd(("导出 M3U8…", "write-list")),
                            cmd(("删除歌单…", "delete-list")),
                        ],
                    );
                } else {
                    self.selected.replace(self.ids.borrow().clone());
                    self.sheet(
                        "专辑操作",
                        vec![
                            cmd(("播放下一首", "insert")),
                            cmd(("添加到队列", "append")),
                            cmd(("添加到歌单", "pick-list")),
                            cmd(("更换专辑封面…", "read-album-cover")),
                            cmd(("还原专辑封面", "reset-album-cover")),
                            cmd(("前往专辑歌手", "album-artist")),
                        ],
                    );
                }
            }
            "album-artist" => {
                let r = self.selected_record()?;
                let name = tags::album_artist(&r.file);
                p.set_full(false);
                self.open(route(
                    10,
                    tags::norm(name),
                    if name.is_empty() {
                        "未知歌手"
                    } else {
                        name
                    },
                ));
            }
            "sort" => {
                let page = self.loc().page;
                let sorts: Vec<(&str, i32)> = match page {
                    1 => vec![("专辑名", 2), ("歌手", 1), ("年份", 5), ("添加时间", 4)],
                    3 => vec![("名称", 0), ("歌曲数", 3)],
                    11 => vec![("自定义顺序", -1), ("标题", 0), ("歌手", 1), ("时长", 3)],
                    _ => vec![
                        ("标题", 0),
                        ("歌手", 1),
                        ("专辑", 2),
                        ("时长", 3),
                        ("添加时间", 4),
                    ],
                };
                let mut options: Vec<_> = sorts
                    .into_iter()
                    .map(|(s, v)| (s.into(), OptionAction::Index("set-sort".into(), v)))
                    .collect();
                options.push(cmd(("切换升序 / 降序", "sort-direction")));
                self.sheet("排序", options);
            }
            "set-sort" | "sort-direction" => {
                let mut rt = state();
                let sort = rt.prefs.sorts.entry(self.loc().page).or_insert((-1, false));
                if name == "set-sort" {
                    sort.0 = i;
                } else {
                    sort.1 = !sort.1;
                }
                rt.save_prefs();
                drop(rt);
                self.present();
            }
            "info" => {
                let r = self.selected_record()?;
                self.dialog(
                    "文件信息",
                    &format!(
                        "{}\n{} · {} Hz\n{}",
                        r.file.title,
                        r.file.tags.codec,
                        r.file.tags.rate.unwrap_or(0),
                        r.file.path.display()
                    ),
                    Confirm::Info,
                );
            }
            "edit" => {
                let r = self.selected_record()?;
                self.edit_id.set(Some(r.id));
                self.cover_input.take();
                self.edit_cover
                    .replace(r.fields.get("cover").map(PathBuf::from));
                let vals = values(&r.file);
                let original = values(&r.original);
                p.set_fields(model(
                    vals.into_iter()
                        .zip(original)
                        .map(|((key, label, value), (_, _, source))| EditField {
                            key: key.into(),
                            label: label.into(),
                            value: value.into(),
                            original: source.into(),
                        })
                        .collect(),
                ));
                p.set_full(false);
                p.set_queue_open(false);
                self.open(route(16, "", "编辑歌曲信息"));
            }
            "save-edit" => {
                let id = self.edit_id.get().context("曲目已变化")?;
                let mut fields = weiwan_persistence::Fields::new();
                for f in p.get_fields().iter() {
                    let v = f.value.trim();
                    if f.key == "title" {
                        ensure!(!v.is_empty(), "请输入歌曲标题");
                    }
                    if matches!(f.key.as_str(), "number" | "disc" | "year") && !v.is_empty() {
                        ensure!(
                            v.parse::<u32>().is_ok()
                                && (f.key != "year" || v.parse::<u16>().is_ok()),
                            "请输入有效的数字"
                        );
                    }
                    if v != f.original.as_str() {
                        fields.insert(f.key.to_string(), v.to_owned());
                    }
                }
                let existing = self.edit_cover.borrow().clone();
                let input = self.cover_input.take();
                runtime::edit(move |db| {
                    let cover = match input {
                        Some(path) => Some(db.keep_cover(&path)?),
                        None => existing,
                    };
                    if let Some(path) = cover {
                        fields.insert("cover".into(), path.to_string_lossy().into_owned());
                    }
                    db.edit(id, &fields)
                });
                self.action("back", 0);
            }
            "reset-cover" => {
                self.cover_input.take();
                self.edit_cover.take();
                state().message("保存后恢复原封面".into());
            }
            "reset-album-cover" => {
                let album = self.selected_record()?.album;
                runtime::edit(move |db| {
                    let mut c: std::collections::HashMap<String, PathBuf> =
                        db.get("album_covers")?.unwrap_or_default();
                    c.remove(&album);
                    db.set("album_covers", &c)
                });
            }
            "offset-menu" => {
                let r = self.selected_record()?;
                self.sheet(
                    &format!("歌词偏移 · {:+.1} 秒", r.offset as f64 / 1000.),
                    vec![
                        (
                            "提前 0.5 秒".into(),
                            OptionAction::Index("offset".into(), 1),
                        ),
                        (
                            "延后 0.5 秒".into(),
                            OptionAction::Index("offset".into(), -1),
                        ),
                        ("重置".into(), OptionAction::Index("offset".into(), 0)),
                    ],
                );
            }
            "offset" => {
                let r = self.selected_record()?;
                let offset = if i == 0 { 0 } else { r.offset + 500 * i as i64 };
                runtime::edit(move |db| db.set_lyric(r.id, r.lyric.as_deref(), offset));
            }
            "read-cover" | "read-album-cover" | "read-lyrics" => {
                let id = if name == "read-cover" {
                    self.edit_id.get().context("未选择歌曲")?
                } else {
                    self.selected_record()?.id
                };
                self.call(&format!("{name}/{id}"), 0);
            }
            "read-backup" => self.call(name, 0),
            "write-backup" | "write-list" | "write-log" => self.export(name)?,
            "launch-backup" => self.call("write-backup", 0),
            "launch-list" => self.call("write-list", 0),
            "launch-log" => self.call("write-log", 0),
            "backup-ready" => {
                let b = state().backup.take().context("备份已失效")?;
                let info = format!(
                    "{} 首歌曲 · {} 个歌单 · {} 个收藏 · {} 项修正",
                    b.count(),
                    b.playlists.len(),
                    b.favorites(),
                    b.corrections()
                );
                self.pending_backup.replace(Some(b));
                self.sheet(
                    &info,
                    vec![
                        cmd(("合并到当前音乐库", "merge-backup")),
                        cmd(("替换歌单、收藏与修正…", "replace-backup")),
                    ],
                );
            }
            "merge-backup" | "replace-backup" => self.dialog(
                "导入备份",
                if name == "replace-backup" {
                    "将先备份当前数据库，再替换歌单、收藏和修正。"
                } else {
                    "合并备份并保留本机已有修正。"
                },
                Confirm::Backup(name == "replace-backup"),
            ),
            "clear-history" => {
                self.dialog("清除最近播放", "清除全部最近播放记录？", Confirm::History)
            }
            "startup" | "restore" | "motion" => {
                let mut rt = state();
                match name {
                    "startup" => rt.prefs.startup = !rt.prefs.startup,
                    "restore" => rt.prefs.restore = !rt.prefs.restore,
                    _ => rt.prefs.motion = Some(!rt.prefs.motion.unwrap_or(rt.reduce_motion)),
                }
                rt.save_prefs();
                rt.changed();
                drop(rt);
                self.present();
            }
            "theme" | "cache" => {
                let opts = if name == "theme" {
                    vec![("跟随系统", 0), ("浅色", 1), ("深色", 2)]
                } else {
                    vec![
                        ("64 MB", 64),
                        ("128 MB", 128),
                        ("256 MB", 256),
                        ("512 MB", 512),
                    ]
                };
                self.sheet(
                    if name == "theme" {
                        "主题"
                    } else {
                        "封面缓存上限"
                    },
                    opts.into_iter()
                        .map(|(s, i)| (s.into(), OptionAction::Index(format!("set-{name}"), i)))
                        .collect(),
                );
            }
            "set-theme" | "set-cache" => {
                let mut rt = state();
                if name == "set-theme" {
                    rt.prefs.theme = i;
                } else {
                    rt.prefs.cache = i;
                    rt.cache.set_limit(i);
                }
                rt.save_prefs();
                rt.changed();
                drop(rt);
                self.present();
            }
            "clear-cache" => {
                state().cache.clear();
                self.clear_art();
                self.present();
            }
            "clear-log" => {
                let dir = state().dir.clone();
                for name in ["diagnostic.log", "diagnostic.previous.log"] {
                    let path = dir.join(name);
                    if path.exists() {
                        std::fs::remove_file(path)?;
                    }
                }
            }
            "issues" => {
                self.detail_lines.replace(state().issues.clone());
                self.open(route(17, "", "扫描详情"));
            }
            "about" => self.open(route(15, "", "关于未完")),
            "licenses" => {
                use std::io::Read;
                let mut text = String::new();
                if let Some(mut asset) = self.app.asset_manager().open(c"licenses/index.txt") {
                    asset.read_to_string(&mut text)?;
                } else {
                    text = include_str!("../../../apps/android/NOTICES.txt").into();
                }
                self.detail_lines
                    .replace(text.lines().map(str::to_owned).collect());
                self.open(route(17, "", "开源许可"));
            }
            "option" => {
                let choice = self.choices.borrow().get(i as usize).cloned();
                p.set_sheet("".into());
                match choice {
                    Some(OptionAction::Cmd(c)) => self.action(&c, 0),
                    Some(OptionAction::Index(c, i)) => self.action(&c, i),
                    Some(OptionAction::List(id)) => {
                        let tracks = self.selected.borrow().clone();
                        runtime::edit(move |db| {
                            let mut list = db
                                .playlists()?
                                .into_iter()
                                .find(|l| l.id == id)
                                .context("歌单已删除")?;
                            let before = list.tracks.len();
                            let mut seen: std::collections::HashSet<_> =
                                list.tracks.iter().copied().collect();
                            list.tracks
                                .extend(tracks.into_iter().filter(|id| seen.insert(*id)));
                            let count = list.tracks.len() - before;
                            if count > 0 {
                                db.save_playlist(&list)?;
                            }
                            state().message(if count == 0 {
                                "已在歌单中".into()
                            } else {
                                format!("已添加 {count} 首到“{}”", list.name)
                            });
                            Ok(())
                        });
                    }
                    None => {}
                }
            }
            "confirm" => self.confirm_action()?,
            "resync" => {
                let v = state().version;
                self.call("keep", v as i64);
            }
            _ => {}
        }
        Ok(())
    }
    fn switch_tab(&self, i: usize) {
        self.remember();
        if self.tab.replace(i) == i {
            self.stacks.borrow_mut()[i].truncate(1);
            self.stacks.borrow_mut()[i][0].scroll = 0.;
        }
        self.present();
        self.restore_scroll();
        if self.loc().page == 13 {
            let weak = self.ui.clone();
            Timer::single_shot(Duration::ZERO, move || {
                if let Some(u) = weak.upgrade() {
                    u.invoke_focus_search();
                }
            });
        }
    }
    fn play(&self, ids: &[Uuid], at: usize, shuffle: bool) -> Result<()> {
        let mut rt = state();
        ensure!(rt.permitted, "需要文件访问权限");
        let r = rt
            .catalog
            .record(*ids.get(at).context("没有歌曲")?)
            .context("找不到歌曲")?;
        if r.file.tags.status != FileStatus::Available {
            let id = r.id;
            drop(rt);
            self.selected.replace(vec![id]);
            self.song_menu(false)?;
            return Ok(());
        }
        let loc = self.loc();
        rt.snapshot.queue.replace(
            ids,
            at,
            shuffle,
            if loc.page == 0 {
                "歌曲".into()
            } else {
                loc.name
            },
        );
        rt.reset_history();
        rt.playing = false;
        rt.duration = 0;
        rt.queue_changed(0);
        let v = rt.version;
        drop(rt);
        self.call("sync", v as i64);
        Ok(())
    }
    fn selected_record(&self) -> Result<weiwan_persistence::Record> {
        let id = *self.selected.borrow().first().context("请选择歌曲")?;
        state().catalog.record(id).cloned().context("歌曲已变化")
    }
    fn context_list(&self) -> Result<Playlist> {
        let loc = self.loc();
        let id = Uuid::parse_str(&loc.key)?;
        state()
            .catalog
            .lists
            .iter()
            .find(|l| l.id == id)
            .cloned()
            .context("歌单已删除")
    }
    fn target(self: &Rc<Self>, t: Target, more: bool) -> Result<()> {
        match t {
            Target::Track(id) => {
                self.selected.replace(vec![id]);
                if more {
                    self.song_menu(false)?;
                } else {
                    let ids = self.ids.borrow().clone();
                    let at = ids.iter().position(|v| *v == id).context("歌曲已变化")?;
                    self.play(&ids, at, state_shuffle())?;
                }
            }
            Target::Group(g) => {
                let page = match g.kind {
                    "artist" => 10,
                    "folder" => 12,
                    _ => 9,
                };
                let name = if g.name.is_empty() {
                    if page == 9 {
                        "未知专辑"
                    } else {
                        "未知歌手"
                    }
                    .into()
                } else {
                    g.name
                };
                let loc = route(page, g.key, name);
                if more && page == 9 {
                    let cat = state().catalog.clone();
                    let (ids, _) =
                        browse::contents(&cat.rows, &cat.lists, &cat.roots, &loc, "", -1, false);
                    self.selected
                        .replace(ids.iter().map(|&i| cat.rows[i].id).collect());
                    self.sheet(
                        "专辑操作",
                        vec![
                            cmd(("播放", "selected-play")),
                            cmd(("播放下一首", "insert")),
                            cmd(("添加到歌单", "pick-list")),
                            cmd(("更换专辑封面", "read-album-cover")),
                            cmd(("前往专辑歌手", "album-artist")),
                        ],
                    );
                } else {
                    self.open(loc);
                }
            }
            Target::List(id) => {
                let list = state()
                    .catalog
                    .lists
                    .iter()
                    .find(|l| l.id == id)
                    .cloned()
                    .context("歌单已删除")?;
                self.open(route(11, id.to_string(), list.name));
                if more {
                    self.action("collection-menu", 0);
                }
            }
            Target::Page(page) => self.open(route(page, "", label(page))),
            Target::Command(c) => self.action(&c, 0),
            Target::Recommended(path) => {
                let mut picked = self.picked.borrow_mut();
                if let Some(at) = picked.iter().position(|p| p == &path) {
                    picked.remove(at);
                } else {
                    picked.push(path);
                }
                drop(picked);
                self.present();
            }
            Target::Folder(path) => {
                self.folder.replace(path);
                self.present();
                self.ui.unwrap().invoke_top();
            }
            Target::Root(path) => self.dialog(
                "移除音乐文件夹",
                &format!("移除“{}”？收藏和歌单保留歌曲引用。", path.display()),
                Confirm::RemoveRoot(path),
            ),
            Target::Exclude(path) => {
                runtime::work(move |db| {
                    let mut q: Vec<PathBuf> = db.get("excluded")?.unwrap_or_default();
                    q.retain(|p| p != &path);
                    db.set("excluded", &q)?;
                    runtime::reload(db)?;
                    runtime::scan();
                    Ok(())
                });
            }
            Target::File(path) => {
                if self.picker.borrow().as_str() == "relocate" {
                    let id = self.selected_record()?.id;
                    runtime::edit(move |db| {
                        if let Some(old) = db.relocate(id, &path)? {
                            let mut rt = state();
                            rt.snapshot.queue.replace_track(old, id);
                            let ms = rt.position();
                            rt.queue_changed(ms);
                            rt.ui_event = Some("resync".into());
                        }
                        Ok(())
                    });
                } else {
                    let storage = state().storage.clone();
                    runtime::edit(move |db| {
                        let text = weiwan_library::lyrics::decode(&std::fs::read(&path)?);
                        weiwan_persistence::m3u::import(
                            db,
                            &text,
                            path.parent().context("缺少目录")?,
                            path.file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            |p| {
                                p.starts_with(&storage)
                                    && p.ancestors()
                                        .find(|parent| parent.exists())
                                        .and_then(|parent| parent.canonicalize().ok())
                                        .is_some_and(|real| real.starts_with(&storage))
                            },
                        )?;
                        state().message("已导入歌单".into());
                        Ok(())
                    });
                }
                self.action("back", 0);
            }
            Target::None => {}
        }
        Ok(())
    }
    fn song_menu(&self, current: bool) -> Result<()> {
        let r = self.selected_record()?;
        let mut opts = vec![];
        if r.file.tags.status == FileStatus::Missing {
            opts.push(cmd(("重新定位…", "relocate")));
        }
        if !current && r.file.tags.status == FileStatus::Available {
            opts.extend([
                cmd(("播放", "selected-play")),
                cmd(("播放下一首", "insert")),
                cmd(("添加到队列", "append")),
            ]);
        }
        opts.extend([
            cmd(("添加到歌单", "pick-list")),
            cmd((
                if r.favorite.is_some() {
                    "取消收藏"
                } else {
                    "收藏"
                },
                "favorite",
            )),
            cmd(("前往专辑", "to-album")),
            cmd(("前往歌手", "to-artist")),
            cmd(("编辑信息…", "edit")),
            cmd(("查看文件信息", "info")),
            cmd(("导入歌词文件…", "read-lyrics")),
            cmd(("歌词偏移", "offset-menu")),
        ]);
        if self.loc().page == 11 && !current {
            opts.push(cmd(("从歌单移除", "remove-from-list")));
        }
        self.sheet(&r.file.title, opts);
        Ok(())
    }
    fn sheet(&self, title: &str, opts: Vec<(String, OptionAction)>) {
        let ui = self.ui.unwrap();
        let p = ui.global::<Phone>();
        p.set_options(model(
            opts.iter().map(|(s, _)| row("option", s, "")).collect(),
        ));
        self.choices
            .replace(opts.into_iter().map(|(_, a)| a).collect());
        p.set_sheet(title.into());
    }
    fn dialog(&self, title: &str, detail: &str, action: Confirm) {
        let ui = self.ui.unwrap();
        let p = ui.global::<Phone>();
        p.set_detail(detail.into());
        p.set_input("".into());
        p.set_dialog(title.into());
        self.confirm.replace(Some(action));
    }
    fn confirm_action(self: &Rc<Self>) -> Result<()> {
        let ui = self.ui.unwrap();
        let p = ui.global::<Phone>();
        let name = p.get_input().trim().to_owned();
        if matches!(
            self.confirm.borrow().as_ref(),
            Some(Confirm::New(_) | Confirm::Rename(_))
        ) && name.is_empty()
        {
            state().message("请输入歌单名称".into());
            return Ok(());
        }
        p.set_dialog("".into());
        match self.confirm.take() {
            Some(Confirm::New(tracks)) => {
                let list = Playlist {
                    id: Uuid::new_v4(),
                    name,
                    tracks,
                };
                let loc = route(11, list.id.to_string(), list.name.clone());
                runtime::edit(move |db| db.save_playlist(&list));
                self.open(loc);
            }
            Some(Confirm::Rename(id)) => {
                let new = name.clone();
                runtime::edit(move |db| {
                    let mut list = db
                        .playlists()?
                        .into_iter()
                        .find(|l| l.id == id)
                        .context("歌单已删除")?;
                    list.name = new;
                    db.save_playlist(&list)
                });
                self.stacks.borrow_mut()[self.tab.get()]
                    .last_mut()
                    .unwrap()
                    .loc
                    .name = name;
                self.present();
            }
            Some(Confirm::Delete(id)) => {
                runtime::edit(move |db| db.delete_playlist(id));
                self.action("back", 0);
            }
            Some(Confirm::RemoveRoot(path)) => runtime::edit(move |db| db.root(&path, false)),
            Some(Confirm::History) => runtime::edit(|db| db.clear_history()),
            Some(Confirm::Backup(replace)) => {
                let backup = self.pending_backup.take().context("备份已失效")?;
                runtime::edit(move |db| {
                    backup.import(db, replace)?;
                    state().message("已导入备份".into());
                    Ok(())
                });
            }
            _ => {}
        }
        Ok(())
    }
    pub fn reorder(&self, queue: bool, from: i32, delta: i32) -> Result<()> {
        if from < 0 || delta == 0 {
            return Ok(());
        }
        if queue {
            let mut rt = state();
            let q = &mut rt.snapshot.queue;
            let first = q.cursor() + 1;
            if from as usize >= q.items().len() || (from as usize) < first {
                return Ok(());
            }
            let to = (from + delta).clamp(first as i32, q.items().len() as i32 - 1) as usize;
            q.move_item(from as usize, to);
            let ms = rt.position();
            rt.queue_changed(ms);
            let v = rt.version;
            drop(rt);
            self.call("keep", v as i64);
        } else {
            let mut list = self.context_list()?;
            if state()
                .prefs
                .sorts
                .get(&11)
                .is_some_and(|(sort, _)| *sort >= 0)
            {
                return Ok(());
            }
            let target = self.targets.borrow().get(from as usize).cloned();
            if let Some(Target::Track(id)) = target
                && let Some(at) = list.tracks.iter().position(|i| *i == id)
            {
                let to = (at as i32 + delta).clamp(0, list.tracks.len() as i32 - 1) as usize;
                if at != to {
                    list.tracks.remove(at);
                    list.tracks.insert(to, id);
                    runtime::edit(move |db| db.save_playlist(&list));
                }
            }
        }
        Ok(())
    }
    pub fn settings_rows(&self, cat: &Catalog, prefs: &Prefs, v: &mut PageRows) {
        v.section("音乐库");
        v.command(
            "文件访问权限",
            if state().permitted {
                "已授权"
            } else {
                "未授权 · 去设置"
            },
            "grant",
        );
        for root in cat.roots.iter().filter(|r| r.enabled) {
            let n = cat
                .rows
                .iter()
                .filter(|r| r.enabled && r.file.path.starts_with(&root.path))
                .count();
            v.push(
                row(
                    "setting",
                    root.path.to_string_lossy(),
                    if root.available {
                        format!("{n} 首 · 移除")
                    } else {
                        "无法访问 · 移除".into()
                    },
                ),
                Target::Root(root.path.clone()),
            );
        }
        v.command("添加文件夹", "", "folders");
        v.command("重新扫描", "", "scan");
        v.command("启动时检查变化", on(prefs.startup), "startup");
        for path in &cat.excluded {
            v.push(
                row("setting", path.to_string_lossy(), "已排除 · 点击恢复"),
                Target::Exclude(path.clone()),
            );
        }
        v.command("排除文件夹", "", "exclude");
        if !state().issues.is_empty() {
            v.command("查看扫描详情", "", "issues");
        }
        v.section("播放");
        v.command("恢复上次队列", on(prefs.restore), "restore");
        v.command("清除最近播放", "", "clear-history");
        v.section("外观");
        v.command(
            "主题",
            ["跟随系统", "浅色", "深色"][prefs.theme.clamp(0, 2) as usize],
            "theme",
        );
        v.command(
            "减少动态效果",
            prefs.motion.map(on).unwrap_or("跟随系统"),
            "motion",
        );
        v.section("存储");
        v.command(
            "封面缓存",
            &format!(
                "已使用 {} MB，上限 {} MB",
                state().cache.used() / 1048576,
                prefs.cache
            ),
            "cache",
        );
        v.command("清除封面缓存", "", "clear-cache");
        v.section("数据");
        v.command("导出备份…", "歌单、收藏、歌词和显示修正", "write-backup");
        v.command("导入备份…", "先预览再导入", "read-backup");
        v.command("导入 M3U8 歌单…", "", "import-list");
        v.section("诊断");
        v.command("导出诊断日志…", "", "write-log");
        v.command("清除诊断日志", "", "clear-log");
        v.command("关于未完", "0.3.0 · MIT License", "about");
    }
    pub fn breadcrumbs(&self, path: &Path) {
        let base = state().storage.clone();
        let mut names = vec!["内部存储".into()];
        if let Ok(suffix) = path.strip_prefix(base) {
            names.extend(
                suffix
                    .components()
                    .map(|p| p.as_os_str().to_string_lossy().as_ref().into()),
            );
        }
        self.ui.unwrap().global::<Phone>().set_crumbs(model(names));
    }
    pub fn picker_rows(&self, cat: &Catalog, v: &mut PageRows) {
        let ui = self.ui.unwrap();
        let p = ui.global::<Phone>();
        let storage = state().storage.clone();
        let folder = self.folder.borrow().clone();
        let kind = self.picker.borrow().clone();
        let multiple = matches!(kind.as_str(), "folders" | "exclude");
        p.set_pick_folders(multiple);
        self.breadcrumbs(&folder);
        p.set_picked(self.picked.borrow().len() as i32);
        p.set_locator(
            if kind == "exclude" {
                "排除并扫描"
            } else {
                "添加并扫描"
            }
            .into(),
        );
        if !state().permitted {
            v.command("需要文件访问权限", "去设置", "grant");
            return;
        }
        let Ok(folder) = runtime::safe_dir(&storage, &folder) else {
            v.push(row("info", "无法访问目录", "请返回上一级"), Target::None);
            return;
        };
        let chosen = self.picked.borrow();
        if multiple && kind == "folders" && folder == storage {
            let recommended: Vec<_> = ["Music", "音乐"]
                .iter()
                .map(|n| storage.join(n))
                .filter(|p| p.is_dir() && !cat.roots.iter().any(|r| r.enabled && r.path == *p))
                .collect();
            if !recommended.is_empty() {
                v.section("推荐文件夹");
                for path in recommended {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let mut r = row("recommend", &name, format!("内部存储/{name}"));
                    r.checked = chosen.contains(&path);
                    v.push(r, Target::Recommended(path));
                }
            }
        }
        v.section("浏览");
        let mut dirs = vec![];
        let mut files = vec![];
        if let Ok(entries) = std::fs::read_dir(&folder) {
            for e in entries.flatten() {
                if e.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let Ok(t) = e.file_type() else { continue };
                if t.is_dir() {
                    dirs.push(e.path());
                } else if t.is_file() && !multiple {
                    let path = e.path();
                    let ext = path
                        .extension()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_ascii_lowercase();
                    if if kind == "relocate" {
                        ["wav", "mp3", "flac", "m4a", "aac", "ogg", "oga", "opus"]
                            .contains(&ext.as_str())
                    } else {
                        ["m3u8", "m3u"].contains(&ext.as_str())
                    } {
                        files.push(path);
                    }
                }
            }
        }
        dirs.sort();
        files.sort();
        for path in dirs {
            let mut r = row(
                if multiple { "pick" } else { "folder" },
                path.file_name().unwrap_or_default().to_string_lossy(),
                "",
            );
            r.checked = chosen.contains(&path);
            v.push(r, Target::Folder(path));
        }
        for path in files {
            v.push(
                row(
                    "file",
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    "",
                ),
                Target::File(path),
            );
        }
    }
    fn export(&self, kind: &str) -> Result<()> {
        let list = if kind == "write-list" {
            Some(self.context_list()?)
        } else {
            None
        };
        let kind = kind.to_owned();
        let dir = state().dir.clone();
        runtime::work(move |db| {
            let bytes = match kind.as_str() {
                "write-backup" => serde_json::to_vec(&Backup::export(db)?)?,
                "write-list" => {
                    let cat = state().catalog.clone();
                    weiwan_persistence::m3u::export(&list.unwrap(), &cat.rows, &cat.index, None)
                        .into_bytes()
                }
                _ => {
                    let mut log =
                        std::fs::read(dir.join("diagnostic.previous.log")).unwrap_or_default();
                    log.extend(std::fs::read(dir.join("diagnostic.log")).unwrap_or_default());
                    log
                }
            };
            let destination = dir.parent().context("缺少缓存目录")?.join("cache/exchange");
            std::fs::write(destination, bytes)?;
            let mut rt = state();
            rt.ui_event = Some(kind.replacen("write", "launch", 1));
            rt.changed();
            Ok(())
        });
        Ok(())
    }
    pub fn document(self: &Rc<Self>, action: &str, path: &Path) {
        if path.as_os_str().is_empty() {
            return;
        }
        let (kind, id) = action.split_once('/').map_or((action, None), |(kind, id)| {
            (kind, Uuid::parse_str(id).ok())
        });
        let path = path.to_owned();
        if kind == "read-cover" {
            match tempfile::TempPath::try_from_path(path) {
                Ok(input) => {
                    let Some(id) = id else {
                        return;
                    };
                    if self.loc().page != 16 || self.edit_id.get() != Some(id) {
                        self.selected.replace(vec![id]);
                        self.action("edit", 0);
                    }
                    if self.edit_id.get() == Some(id) {
                        self.cover_input.replace(Some(input));
                        state().message("封面已选，保存后生效".into());
                    }
                }
                Err(error) => runtime::failure(&error.into()),
            }
            return;
        }
        let kind = kind.to_owned();
        runtime::work(move |db| {
            let result = (|| -> Result<()> {
                match kind.as_str() {
                    "read-backup" => {
                        let backup = Backup::parse(&std::fs::read(&path)?)?;
                        let mut rt = state();
                        rt.backup = Some(backup);
                        rt.ui_event = Some("backup-ready".into());
                        rt.changed();
                    }
                    "read-lyrics" => {
                        let id = id.context("未选择歌曲")?;
                        let offset = state().catalog.record(id).context("歌曲已变化")?.offset;
                        let text = weiwan_library::lyrics::decode(&std::fs::read(&path)?);
                        db.set_lyric(id, Some(&text), offset)?;
                        runtime::reload(db)?;
                    }
                    "read-album-cover" => {
                        let id = id.context("未选择专辑")?;
                        let album = state()
                            .catalog
                            .record(id)
                            .context("歌曲已变化")?
                            .album
                            .clone();
                        let mut covers: std::collections::HashMap<String, PathBuf> =
                            db.get("album_covers")?.unwrap_or_default();
                        covers.insert(album, db.keep_cover(&path)?);
                        db.set("album_covers", &covers)?;
                        runtime::reload(db)?;
                    }
                    _ => {}
                }
                Ok(())
            })();
            let _ = std::fs::remove_file(path);
            result
        });
    }
}
fn cmd((label, action): (&str, &str)) -> (String, OptionAction) {
    (label.into(), OptionAction::Cmd(action.into()))
}
fn state_shuffle() -> bool {
    state().snapshot.queue.shuffle
}
fn on(b: bool) -> &'static str {
    if b { "开启" } else { "关闭" }
}
fn values(f: &weiwan_library::TrackFile) -> Vec<(&'static str, &'static str, String)> {
    vec![
        ("title", "标题", f.title.clone()),
        ("artist", "歌手", f.artist.clone()),
        ("album", "专辑", f.album.clone()),
        ("album_artist", "专辑歌手", f.tags.album_artists.join(" / ")),
        (
            "number",
            "曲号",
            f.tags.number.map(|n| n.to_string()).unwrap_or_default(),
        ),
        (
            "disc",
            "碟号",
            f.tags.disc.map(|n| n.to_string()).unwrap_or_default(),
        ),
        (
            "year",
            "年份",
            f.tags.year.map(|n| n.to_string()).unwrap_or_default(),
        ),
        ("genre", "流派", f.tags.genre.clone()),
    ]
}
