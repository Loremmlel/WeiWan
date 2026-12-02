use crate::{
    MobileGrid, MobileRow, MobileWindow, Phone, Theme, dispatch,
    runtime::{self, Catalog, state},
};
use slint::{
    ComponentHandle, Image, Model, ModelRc, Timer, TimerMode, VecModel, android::AndroidApp,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashSet, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use uuid::Uuid;
use weiwan_domain::{Queue, Repeat};
use weiwan_library::{
    lyrics::Lyrics,
    tags::{self, FileStatus},
};
use weiwan_persistence::{
    Playlist, Record,
    backup::Backup,
    browse::{self, Group, Location},
};

pub fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}
pub fn route(page: i32, key: impl Into<String>, name: impl Into<String>) -> Location {
    Location {
        page,
        key: key.into(),
        name: name.into(),
    }
}
pub fn label(page: i32) -> &'static str {
    match page {
        0 | 1 | 3 | 4 => "音乐库",
        5 => "收藏",
        6 => "最近播放",
        7 => "歌单",
        8 => "设置",
        13 => "搜索",
        14 => "选择音乐文件夹",
        15 => "关于未完",
        16 => "编辑歌曲信息",
        _ => "",
    }
}
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
pub fn row(kind: &str, title: impl AsRef<str>, detail: impl AsRef<str>) -> MobileRow {
    MobileRow {
        kind: kind.into(),
        title: title.as_ref().into(),
        detail: detail.as_ref().into(),
        art: -1,
        id: -1,
        ..Default::default()
    }
}
pub fn song(i: usize, r: &Record) -> MobileRow {
    let f = &r.file;
    let status = match f.tags.status {
        FileStatus::Available => 0,
        FileStatus::Missing => 1,
        FileStatus::Unsupported => 2,
        FileStatus::Error => 3,
    };
    let detail = [
        if f.artist.is_empty() {
            "未知歌手"
        } else {
            &f.artist
        },
        if f.album.is_empty() {
            "未知专辑"
        } else {
            tags::album_name(f)
        },
    ]
    .join(" · ");
    let mut v = row(
        "song",
        &f.title,
        if status == 0 {
            detail
        } else {
            format!(
                "{} · {detail}",
                ["", "不可用", "不支持", "无法读取"][status]
            )
        },
    );
    v.art = i as i32;
    v.status = status as i32;
    v.extra = f
        .album
        .chars()
        .next()
        .or(f.title.chars().next())
        .unwrap_or('♪')
        .to_string()
        .into();
    v.checked = r.favorite.is_some();
    v
}
#[derive(Clone)]
pub enum Target {
    Track(Uuid),
    Group(Group),
    List(Uuid),
    Page(i32),
    Command(String),
    Folder(PathBuf),
    Recommended(PathBuf),
    File(PathBuf),
    Root(PathBuf),
    Exclude(PathBuf),
    None,
}
#[derive(Clone)]
pub enum OptionAction {
    Cmd(String),
    Index(String, i32),
    List(Uuid),
}
pub enum Confirm {
    New(Vec<Uuid>),
    Rename(Uuid),
    Delete(Uuid),
    RemoveRoot(PathBuf),
    History,
    Backup(bool),
    Info,
}
pub enum Undo {
    List(Playlist),
    Queue(Queue),
}
#[derive(Clone)]
pub struct Trail {
    pub loc: Location,
    pub scroll: f32,
}
#[derive(Clone, PartialEq, Eq, Hash)]
struct ArtKey {
    id: Uuid,
    side: u32,
    revision: (i64, i64, Option<(i64, i64)>),
    path: PathBuf,
    cover: Option<PathBuf>,
    preferred: bool,
}
type Pixels = Arc<Mutex<Vec<(ArtKey, Option<image::RgbaImage>)>>>;
pub struct View {
    pub ui: slint::Weak<MobileWindow>,
    pub app: AndroidApp,
    pub tab: Cell<usize>,
    pub stacks: RefCell<[Vec<Trail>; 3]>,
    pub targets: RefCell<Vec<Target>>,
    pub ids: RefCell<Vec<Uuid>>,
    pub selected: RefCell<Vec<Uuid>>,
    pub choices: RefCell<Vec<OptionAction>>,
    pub confirm: RefCell<Option<Confirm>>,
    pub undo: RefCell<Option<(u64, Undo)>>,
    pub picker: RefCell<String>,
    pub folder: RefCell<PathBuf>,
    pub picked: RefCell<Vec<PathBuf>>,
    pub edit_id: Cell<Option<Uuid>>,
    pub edit_cover: RefCell<Option<PathBuf>>,
    pub cover_input: RefCell<Option<tempfile::TempPath>>,
    pub pending_backup: RefCell<Option<Backup>>,
    pub search_section: Cell<i32>,
    pub lyrics: RefCell<Lyrics>,
    lyric_timer: Timer,
    lyric_timing: Cell<Option<(u64, bool, i64)>>,
    time_labels: Cell<Option<(u64, u64)>>,
    search_timer: Timer,
    note_timer: Timer,
    pub detail_lines: RefCell<Vec<String>>,
    catalog_version: Cell<u64>,
    queue_version: Cell<u64>,
    current: Cell<Option<Uuid>>,
    restored: Cell<bool>,
    query: RefCell<String>,
    note: Cell<u64>,
    rows: Rc<VecModel<MobileRow>>,
    cached: RefCell<VecDeque<(ArtKey, Image)>>,
    none: RefCell<HashSet<ArtKey>>,
    pending: RefCell<HashSet<ArtKey>>,
    sender: mpsc::SyncSender<ArtKey>,
    ready: Pixels,
    lyric_result: Arc<Mutex<Option<(u64, Lyrics, String)>>>,
    lyric_generation: Cell<u64>,
}
impl View {
    pub fn bind(ui: &MobileWindow, app: AndroidApp) -> Rc<Self> {
        let (sender, rx) = mpsc::sync_channel::<ArtKey>(48);
        let ready: Pixels = Arc::default();
        let output = ready.clone();
        let cache = state().cache_handle();
        std::thread::spawn(move || {
            for key in rx {
                let pixels = cache
                    .picture(&key.path, key.cover.as_deref(), key.preferred, key.side)
                    .and_then(|p| image::open(p).ok())
                    .map(|p| p.into_rgba8());
                output.lock().unwrap().push((key, pixels));
                state().changed();
            }
        });
        let v = Rc::new(Self {
            ui: ui.as_weak(),
            app,
            tab: Cell::new(0),
            stacks: RefCell::new([0, 13, 7].map(|p| {
                vec![Trail {
                    loc: route(p, "", label(p)),
                    scroll: 0.,
                }]
            })),
            targets: RefCell::default(),
            ids: RefCell::default(),
            selected: RefCell::default(),
            choices: RefCell::default(),
            confirm: RefCell::default(),
            undo: RefCell::default(),
            picker: RefCell::default(),
            folder: RefCell::default(),
            picked: RefCell::default(),
            edit_id: Cell::default(),
            cover_input: RefCell::default(),
            edit_cover: RefCell::default(),
            pending_backup: RefCell::default(),
            search_section: Cell::new(0),
            lyrics: RefCell::default(),
            lyric_timer: Timer::default(),
            lyric_timing: Cell::default(),
            time_labels: Cell::default(),
            search_timer: Timer::default(),
            note_timer: Timer::default(),
            detail_lines: RefCell::default(),
            catalog_version: Cell::new(u64::MAX),
            queue_version: Cell::new(0),
            current: Cell::default(),
            restored: Cell::default(),
            query: RefCell::default(),
            note: Cell::new(0),
            rows: Rc::default(),
            cached: RefCell::default(),
            none: RefCell::default(),
            pending: RefCell::default(),
            sender,
            ready,
            lyric_result: Arc::default(),
            lyric_generation: Cell::new(0),
        });
        let weak = Rc::downgrade(&v);
        ui.global::<Phone>().on_act(move |s, i| {
            if let Some(v) = weak.upgrade() {
                v.action(&s, i)
            }
        });
        let weak = Rc::downgrade(&v);
        ui.global::<Phone>().on_reorder(move |q, from, d| {
            if let Some(v) = weak.upgrade()
                && let Err(e) = v.reorder(q, from, d)
            {
                runtime::failure(&e)
            }
        });
        let weak = Rc::downgrade(&v);
        ui.global::<Phone>().on_picture(move |i, size, _| {
            weak.upgrade()
                .map_or_else(Image::default, |v| v.picture(i, size))
        });
        ui.global::<Phone>().set_rows(ModelRc::from(v.rows.clone()));
        v
    }
    fn picture(&self, i: i32, side: i32) -> Image {
        let rt = state();
        let Some(r) = rt
            .catalog
            .rows
            .get(i as usize)
            .filter(|r| rt.permitted && r.file.may_have_art())
        else {
            return Image::default();
        };
        let key = ArtKey {
            id: r.id,
            side: side as u32,
            revision: r.art_revision,
            path: r.file.path.clone(),
            cover: r.file.cover.clone(),
            preferred: r.file.tags.cover_override,
        };
        drop(rt);
        let mut cache = self.cached.borrow_mut();
        if let Some(at) = cache.iter().position(|(k, _)| *k == key) {
            let pair = cache.remove(at).unwrap();
            let art = pair.1.clone();
            cache.push_back(pair);
            return art;
        }
        if !self.none.borrow().contains(&key)
            && !self.pending.borrow().contains(&key)
            && self.sender.try_send(key.clone()).is_ok()
        {
            self.pending.borrow_mut().insert(key);
        }
        Image::default()
    }
    pub fn clear_art(&self) {
        self.cached.borrow_mut().clear();
        self.none.borrow_mut().clear();
        let ui = self.ui.unwrap();
        let p = ui.global::<Phone>();
        p.set_art_revision(p.get_art_revision().wrapping_add(1));
    }
    pub fn call(&self, name: &str, value: i64) {
        if let Err(e) = dispatch(&self.app, name, value) {
            state().message(format!("系统操作失败 · {e}"));
        }
    }
    pub fn loc(&self) -> Location {
        self.stacks.borrow()[self.tab.get()]
            .last()
            .unwrap()
            .loc
            .clone()
    }
    pub fn open(&self, loc: Location) {
        self.remember();
        let ui = self.ui.unwrap();
        let p = ui.global::<Phone>();
        p.set_full(false);
        p.set_queue_open(false);
        p.set_sheet("".into());
        self.stacks.borrow_mut()[self.tab.get()].push(Trail { loc, scroll: 0. });
        self.present();
        self.ui.unwrap().invoke_top();
    }
    pub fn remember(&self) {
        self.stacks.borrow_mut()[self.tab.get()]
            .last_mut()
            .unwrap()
            .scroll = self.ui.unwrap().invoke_scroll_at();
    }
    pub fn restore_scroll(&self) {
        let y = self.stacks.borrow()[self.tab.get()].last().unwrap().scroll;
        let weak = self.ui.clone();
        Timer::single_shot(Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade() {
                ui.invoke_restore_scroll(y);
            }
        });
    }
    pub fn search(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.search_timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(150),
            move || {
                if let Some(v) = weak.upgrade() {
                    let ui = v.ui.unwrap();
                    v.query
                        .replace(ui.global::<Phone>().get_query().to_string());
                    v.search_section.set(0);
                    v.present();
                    ui.invoke_top();
                }
            },
        );
    }
    pub fn refresh(self: &Rc<Self>) {
        let ui = self.ui.unwrap();
        let p = ui.global::<Phone>();
        let (
            cat,
            prefs,
            cv,
            qv,
            seek_revision,
            entry,
            ms,
            mut duration,
            playing,
            loading,
            ready,
            visible,
            dark,
            scale,
            motion,
            note,
            note_id,
            permitted,
            asked,
            visited,
            scanning,
            paused,
            shuffle,
            repeat,
            context,
        ) = {
            let rt = state();
            (
                rt.catalog.clone(),
                rt.prefs.clone(),
                rt.catalog_version,
                rt.version,
                rt.seek_revision,
                rt.snapshot.queue.current(),
                rt.position(),
                rt.duration,
                rt.playing,
                rt.buffering,
                rt.ready,
                rt.visible,
                rt.dark,
                rt.scale,
                rt.reduce_motion,
                rt.note.clone(),
                rt.note_id,
                rt.permitted,
                rt.asked,
                rt.visited,
                rt.scan.is_some(),
                rt.scan.as_ref().is_some_and(|s| s.paused()),
                rt.snapshot.queue.shuffle,
                rt.snapshot.queue.repeat,
                rt.snapshot.queue.context.clone(),
            )
        };
        let theme = ui.global::<Theme>();
        theme.set_dark(match prefs.theme {
            1 => false,
            2 => true,
            _ => dark,
        });
        theme.set_font_scale(scale.max(0.5));
        theme.set_reduce_motion(prefs.motion.unwrap_or(motion));
        let permission_changed = p.get_permitted() != permitted;
        p.set_permitted(permitted);
        p.set_denied(!permitted && asked);
        p.set_scanning(scanning);
        p.set_paused_scan(paused);
        p.set_discovered(visited as i32);
        p.set_playing(playing);
        p.set_loading(loading);
        p.set_shuffle(shuffle);
        p.set_repeat_mode(match repeat {
            Repeat::Off => 0,
            Repeat::All => 1,
            Repeat::One => 2,
        });
        p.set_context_name(context.into());
        let changed = self.catalog_version.replace(cv) != cv;
        let queue = self.queue_version.replace(qv) != qv;
        let curr = self.current.replace(entry.map(|q| q.id)) != entry.map(|q| q.id);
        if changed || permission_changed {
            self.present();
        }
        if let Some(item) = entry
            && let Some(&i) = cat.index.get(&item.track)
        {
            let r = &cat.rows[i];
            if duration == 0 {
                duration = r.file.duration_ms.unwrap_or(0);
            }
            p.set_has_current(true);
            if changed || curr || queue {
                let mut now = song(i, r);
                now.detail = (if r.file.artist.is_empty() {
                    "未知歌手"
                } else {
                    &r.file.artist
                })
                .into();
                p.set_current(now);
            }
            if curr || changed {
                self.load_lyrics(r);
            }
        } else {
            p.set_has_current(false);
            p.set_full(false);
        }
        if (queue || curr || changed) && p.get_queue_open() {
            self.queue_ui();
        }
        let fraction = if duration > 0 {
            (ms as f32 / duration as f32).clamp(0., 1.)
        } else {
            0.
        };
        let seconds = Some((ms / 1000, duration / 1000));
        if self.time_labels.replace(seconds) != seconds {
            p.set_mini_fraction(fraction);
            p.set_elapsed(clock(ms).into());
            p.set_total(clock(duration).into());
        }
        p.set_fraction(fraction);
        let mut new_art = false;
        for (key, pixels) in self.ready.lock().unwrap().drain(..) {
            self.pending.borrow_mut().remove(&key);
            if let Some(img) = pixels {
                let art = Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                    img.as_raw(),
                    img.width(),
                    img.height(),
                ));
                let mut cache = self.cached.borrow_mut();
                if cache.len() >= 80 {
                    cache.pop_front();
                }
                cache.push_back((key, art));
                new_art = true;
            } else {
                self.none.borrow_mut().insert(key);
            }
        }
        if new_art {
            p.set_art_revision(p.get_art_revision().wrapping_add(1));
        }
        if let Some((generation, lyrics, source)) = self.lyric_result.lock().unwrap().take()
            && generation == self.lyric_generation.get()
        {
            p.set_lyrics(model(
                lyrics
                    .lines
                    .iter()
                    .map(|l| row("lyric", &l.text, &l.translation))
                    .collect(),
            ));
            p.set_plain(lyrics.plain.as_str().into());
            p.set_lyric_source(source.into());
            self.lyrics.replace(lyrics);
            self.lyric_timing.take();
        }
        if visible && p.get_full() && p.get_lyrics_mode() {
            let offset = entry
                .and_then(|q| cat.record(q.track))
                .map_or(0, |r| r.offset);
            let timing = Some((seek_revision, playing, offset));
            if self.lyric_timing.replace(timing) != timing {
                self.sync_lyrics();
            }
        } else {
            self.stop_lyrics();
        }
        if self.note.replace(note_id) != note_id {
            p.set_note(note.into());
            if self
                .undo
                .borrow()
                .as_ref()
                .is_some_and(|(id, _)| *id != note_id)
            {
                self.undo.take();
            }
            p.set_undoable(self.undo.borrow().is_some());
            let weak = Rc::downgrade(self);
            self.note_timer
                .start(TimerMode::SingleShot, Duration::from_secs(4), move || {
                    if let Some(view) = weak.upgrade() {
                        view.undo.take();
                        if let Some(ui) = view.ui.upgrade() {
                            let phone = ui.global::<Phone>();
                            phone.set_undoable(false);
                            phone.set_note("".into());
                        }
                    }
                });
        }
        if ready && permitted && !self.restored.get() {
            if let Some(item) = entry {
                if cat.playable(item.track) {
                    self.restored.set(true);
                    self.call("restore", qv as i64);
                }
            } else {
                self.restored.set(true);
            }
        }
    }
    fn load_lyrics(&self, r: &Record) {
        let path = r.file.lrc.clone();
        let imported = r.lyric.clone();
        let embedded = r.file.tags.embedded_lyrics.clone();
        let generation = self.lyric_generation.get() + 1;
        self.lyric_generation.set(generation);
        let output = self.lyric_result.clone();
        std::thread::spawn(move || {
            let (text, source) = if let Some(t) = imported {
                (t, "手动导入")
            } else if let Some(bytes) = path.and_then(|p| std::fs::read(p).ok()) {
                (weiwan_library::lyrics::decode(&bytes), "同目录 LRC 文件")
            } else {
                (embedded, "音频内嵌")
            };
            let lyrics = Lyrics::parse(&text);
            let source = if text.trim().is_empty() {
                String::new()
            } else {
                format!("歌词来源：{source}")
            };
            let mut out = output.lock().unwrap();
            if out.as_ref().is_none_or(|(g, _, _)| *g < generation) {
                *out = Some((generation, lyrics, source));
            }
            drop(out);
            state().changed();
        });
    }
    pub fn stop_lyrics(&self) {
        self.lyric_timer.stop();
        self.lyric_timing.take();
    }
    fn sync_lyrics(self: &Rc<Self>) {
        self.lyric_timer.stop();
        let rt = state();
        if !rt.visible {
            return;
        }
        let pos = rt.position();
        let playing = rt.playing;
        let offset = rt.current().map_or(0, |r| r.offset);
        drop(rt);
        let l = self.lyrics.borrow();
        let active = l.active(pos, offset);
        self.ui
            .unwrap()
            .global::<Phone>()
            .set_active_line(active.map_or(-1, |i| i as i32));
        if playing && let Some(next) = l.target_ms(active.map_or(0, |i| i + 1), offset) {
            let v = Rc::downgrade(self);
            self.lyric_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(next.saturating_sub(pos).max(10)),
                move || {
                    if let Some(v) = v.upgrade() {
                        v.sync_lyrics()
                    }
                },
            );
        }
    }
    pub fn queue_ui(&self) {
        let rt = state();
        let q = &rt.snapshot.queue;
        let rows = q
            .items()
            .iter()
            .enumerate()
            .skip(q.cursor())
            .filter_map(|(index, item)| {
                let &i = rt.catalog.index.get(&item.track)?;
                let mut r = song(i, &rt.catalog.rows[i]);
                r.id = index as i32;
                if index == q.cursor() {
                    r.detail = format!("正在播放 · {}", r.detail).into();
                }
                Some(r)
            })
            .collect();
        drop(rt);
        self.ui.unwrap().global::<Phone>().set_queue(model(rows));
    }
    pub fn present(&self) {
        let ui = self.ui.unwrap();
        let p = ui.global::<Phone>();
        let loc = self.loc();
        let (cat, prefs, permitted, ready) = {
            let rt = state();
            (rt.catalog.clone(), rt.prefs.clone(), rt.permitted, rt.ready)
        };
        let roots = cat.roots.iter().any(|r| r.enabled);
        p.set_page(loc.page);
        p.set_tab(self.tab.get() as i32);
        p.set_has_roots(roots);
        p.set_title(if loc.name.is_empty() {
            label(loc.page).into()
        } else {
            loc.name.as_str().into()
        });
        p.set_problem(
            cat.roots
                .iter()
                .find(|r| r.enabled && !r.available)
                .map(|r| format!("无法访问“{}”", r.path.display()))
                .unwrap_or_default()
                .into(),
        );
        let mut view = PageRows::default();
        let (sort, desc) = prefs.sorts.get(&loc.page).copied().unwrap_or((-1, false));
        p.set_custom_order(sort < 0);
        p.set_sort_label(
            format!(
                "↕ {}",
                match sort {
                    1 => "歌手",
                    2 => "专辑",
                    3 => "时长",
                    4 => "添加时间",
                    5 => "年份",
                    _ => "排序",
                }
            )
            .into(),
        );
        let query = self.query.borrow().clone();
        p.set_grid_mode(
            loc.page == 1 || loc.page == 18 || (loc.page == 13 && self.search_section.get() == 2),
        );
        let mut empty = String::new();
        let mut preview = vec![];
        let mut tiles = vec![];
        let mut ids = vec![];
        if loc.page == 8 {
            self.settings_rows(&cat, &prefs, &mut view);
        } else if loc.page == 14 {
            self.picker_rows(&cat, &mut view);
        } else if loc.page == 17 {
            for text in self.detail_lines.borrow().iter() {
                view.push(row("info", text, ""), Target::None);
            }
        } else if loc.page == 7 {
            view.push(
                row(
                    "favorite",
                    "收藏",
                    format!(
                        "{} 首",
                        cat.rows.iter().filter(|r| r.favorite.is_some()).count()
                    ),
                ),
                Target::Page(5),
            );
            view.push(row("recent", "最近播放", ""), Target::Page(6));
            view.section("我的歌单");
            for list in &cat.lists {
                let mut r = row("playlist", &list.name, format!("{} 首", list.tracks.len()));
                if let Some(i) = list.tracks.first().and_then(|id| cat.index.get(id)) {
                    r.art = *i as i32;
                }
                view.push(r, Target::List(list.id));
            }
            if cat.lists.is_empty() {
                view.command("新建歌单", "", "new-list");
            }
        } else if loc.page == 13 && query.trim().is_empty() {
            empty = "搜索歌曲、专辑或歌手".into();
        } else if !matches!(loc.page, 15 | 16) && ((!permitted || !roots) && loc.page < 5) {
            empty = if !permitted {
                "还没有音乐\n需要文件访问权限来扫描手机里的音乐文件夹和同目录歌词。"
            } else {
                "还没有音乐\n选择存放音乐的文件夹。"
            }
            .into();
        } else if !matches!(loc.page, 15 | 16) {
            let source_loc = if loc.page == 18 {
                route(10, loc.key.clone(), loc.name.clone())
            } else {
                loc.clone()
            };
            let (songs, groups) = browse::contents(
                &cat.rows,
                &cat.lists,
                &cat.roots,
                &source_loc,
                if loc.page == 13 { &query } else { "" },
                sort,
                desc,
            );
            ids = songs.iter().map(|&i| cat.rows[i].id).collect();
            if matches!(loc.page, 9..=12) {
                let first = songs
                    .first()
                    .map(|&i| song(i, &cat.rows[i]))
                    .unwrap_or_else(|| row("album", &loc.name, ""));
                p.set_hero(first);
                let minutes = songs
                    .iter()
                    .filter_map(|&i| cat.rows[i].file.duration_ms)
                    .sum::<u64>()
                    / 60000;
                p.set_subtitle(
                    if loc.page == 10 {
                        format!("{} 张专辑 · {} 首参与歌曲", groups.len(), songs.len())
                    } else {
                        format!("{} 首 · {} 分钟", songs.len(), minutes)
                    }
                    .into(),
                );
                view.push(row("hero", "", ""), Target::None);
                if loc.page == 12 {
                    self.breadcrumbs(std::path::Path::new(&loc.key));
                }
            }
            if loc.page == 18 {
                for g in groups.iter().filter(|g| g.kind == "album") {
                    tiles.push(view.target(group_row(g, &cat), Target::Group(g.clone())));
                }
            } else if loc.page == 1 {
                let mut seen = HashSet::new();
                for &i in &songs {
                    let r = &cat.rows[i];
                    if seen.insert(r.album.clone()) {
                        let g = Group {
                            kind: "album",
                            key: r.album.clone(),
                            name: tags::album_name(&r.file).into(),
                            row: i,
                            count: 0,
                            available: true,
                        };
                        tiles.push(view.target(group_row(&g, &cat), Target::Group(g)));
                    }
                }
            } else if loc.page == 13 {
                let section = self.search_section.get();
                if section == 0 || section == 1 {
                    if !songs.is_empty() {
                        view.section("歌曲");
                    }
                    for &i in songs.iter().take(if section == 0 { 5 } else { usize::MAX }) {
                        view.track(i, &cat);
                    }
                    if section == 0 && songs.len() > 5 {
                        view.command("查看全部歌曲", "", "search-songs");
                    }
                }
                if section == 0 || section == 2 {
                    let albums: Vec<_> = groups.iter().filter(|g| g.kind == "album").collect();
                    for &g in albums
                        .iter()
                        .take(if section == 0 { 5 } else { usize::MAX })
                    {
                        let r = view.target(group_row(g, &cat), Target::Group(g.clone()));
                        if section == 2 {
                            tiles.push(r);
                        } else {
                            preview.push(r);
                        }
                    }
                    if !preview.is_empty() {
                        view.section("专辑");
                        view.push(row("strip", "", ""), Target::None);
                        if albums.len() > 5 {
                            view.command("查看全部专辑", "", "search-albums");
                        }
                    }
                }
                if section == 0 || section == 3 {
                    let artists: Vec<_> = groups.iter().filter(|g| g.kind == "artist").collect();
                    if !artists.is_empty() {
                        view.section("歌手");
                    }
                    for g in artists
                        .iter()
                        .take(if section == 0 { 5 } else { usize::MAX })
                    {
                        view.push(group_row(g, &cat), Target::Group((*g).clone()));
                    }
                    if section == 0 && artists.len() > 5 {
                        view.command("查看全部歌手", "", "search-artists");
                    }
                }
            } else {
                let mut more_albums = false;
                for g in groups {
                    if loc.page == 10 && g.kind == "album" {
                        if preview.len() < 5 {
                            preview.push(view.target(group_row(&g, &cat), Target::Group(g)));
                        } else {
                            more_albums = true;
                        }
                    } else {
                        view.push(group_row(&g, &cat), Target::Group(g));
                    }
                }
                if !preview.is_empty() {
                    view.section("专辑");
                    view.push(row("strip", "", ""), Target::None);
                    if more_albums {
                        view.command("查看全部专辑", "", "artist-albums");
                    }
                }
                if loc.page == 10 && !songs.is_empty() {
                    view.section("参与歌曲");
                }
                for &i in &songs {
                    view.track(i, &cat);
                }
            }
            if view.rows.is_empty() && tiles.is_empty() {
                empty = match loc.page {
                    13 => "没有找到相关内容",
                    5 => "还没有收藏的歌曲",
                    6 => "暂无最近播放",
                    _ => "暂无歌曲",
                }
                .into();
            }
            if loc.page == 11 && songs.is_empty() {
                view.push(
                    row("info", "歌单中还没有歌曲", "从歌曲的更多菜单添加"),
                    Target::None,
                );
            }
        }
        if !ready && empty.is_empty() && loc.page < 5 {
            empty = "正在打开音乐库…".into();
        }
        p.set_empty(empty.into());
        p.set_has_songs(permitted && ids.iter().any(|&id| cat.playable(id)));
        self.ids.replace(ids);
        self.targets.replace(view.targets);
        let columns = ui.get_columns().max(1) as usize;
        p.set_grid(model(
            tiles
                .chunks(columns)
                .map(|chunk| MobileGrid {
                    cells: model(chunk.to_vec()),
                })
                .collect(),
        ));
        p.set_preview(model(preview));
        let count = self.rows.row_count();
        let new_count = view.rows.len();
        for (i, r) in view.rows.into_iter().enumerate() {
            if i >= count {
                self.rows.push(r);
            } else if self.rows.row_data(i).as_ref() != Some(&r) {
                self.rows.set_row_data(i, r);
            }
        }
        for i in (new_count..count).rev() {
            self.rows.remove(i);
        }
    }
}
#[derive(Default)]
pub struct PageRows {
    pub rows: Vec<MobileRow>,
    pub targets: Vec<Target>,
}
impl PageRows {
    pub fn target(&mut self, mut row: MobileRow, t: Target) -> MobileRow {
        row.id = self.targets.len() as i32;
        self.targets.push(t);
        row
    }
    pub fn push(&mut self, row: MobileRow, t: Target) {
        let r = self.target(row, t);
        self.rows.push(r);
    }
    pub fn command(&mut self, title: &str, detail: &str, cmd: &str) {
        self.push(row("setting", title, detail), Target::Command(cmd.into()));
    }
    pub fn section(&mut self, title: &str) {
        self.push(row("section", title, ""), Target::None);
    }
    fn track(&mut self, i: usize, cat: &Catalog) {
        self.push(song(i, &cat.rows[i]), Target::Track(cat.rows[i].id));
    }
}
fn group_row(g: &Group, cat: &Catalog) -> MobileRow {
    let name = if g.name.is_empty() {
        if g.kind == "album" {
            "未知专辑"
        } else {
            "未知歌手"
        }
    } else {
        &g.name
    };
    let mut r = row(
        g.kind,
        name,
        if !g.available {
            "无法访问".into()
        } else if g.kind == "album" {
            cat.rows
                .get(g.row)
                .map(|r| tags::album_artist(&r.file).into())
                .unwrap_or_default()
        } else {
            format!("{} 首", g.count)
        },
    );
    r.extra = name.chars().next().unwrap_or('♪').to_string().into();
    if g.kind == "album" {
        r.art = g.row as i32;
    }
    r
}
