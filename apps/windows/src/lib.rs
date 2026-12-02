use slint::{
    ComponentHandle, Image, Model, ModelNotify, ModelRc, ModelTracker, SharedPixelBuffer, VecModel,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use weiwan_library::TrackFile;
use weiwan_library::tags::{FileStatus, album_key, norm};

slint::include_modules!();
pub use weiwan_persistence::artwork;

pub fn clock(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

struct Entry {
    row: TrackData,
    path: PathBuf,
    sidecar: Option<PathBuf>,
    search: String,
    album_key: (String, String),
    album_display: slint::SharedString,
    album_artist: slint::SharedString,
    has_art: bool,
    revision: u64,
    preferred: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct CoverKey {
    id: usize,
    side: u32,
}

struct CoverJob {
    key: CoverKey,
    generation: u64,
    revision: u64,
    path: PathBuf,
    sidecar: Option<PathBuf>,
    preferred: bool,
}

fn cover_worker(
    ui: slint::Weak<DesktopWindow>,
    generation: Arc<AtomicU64>,
    cache: Option<Arc<artwork::CacheFiles>>,
) -> Sender<CoverJob> {
    let (sender, receiver) = channel::<CoverJob>();
    std::thread::spawn(move || {
        for job in receiver {
            if job.generation != generation.load(Ordering::Relaxed) {
                continue;
            }
            let pixels = if let Some(cache) = &cache {
                cache
                    .picture(
                        &job.path,
                        job.sidecar.as_deref(),
                        job.preferred,
                        job.key.side,
                    )
                    .and_then(|p| image::open(p).ok())
                    .map(|p| p.into_rgba8())
            } else {
                weiwan_library::load_embedded_cover(&job.path)
                    .and_then(|bytes| image::load_from_memory(&bytes).ok())
                    .or_else(|| job.sidecar.and_then(|path| image::open(path).ok()))
                    .map(|img| img.thumbnail(job.key.side, job.key.side).into_rgba8())
            };
            let _ = ui.upgrade_in_event_loop(move |ui| {
                let model = ui.get_songs();
                let Some(Songs(library)) = model.as_any().downcast_ref::<Songs>() else {
                    return;
                };
                library.cover_ready(&ui, job.generation, job.revision, job.key, pixels);
            });
        }
    });
    sender
}

pub struct LibraryView {
    tracks: RefCell<Vec<Entry>>,
    filtered: RefCell<Vec<usize>>,
    albums: RefCell<Vec<usize>>,
    grid_rows: RefCell<HashMap<usize, Weak<VecModel<TrackData>>>>,
    columns: Cell<usize>,
    song_updates: ModelNotify,
    album_updates: ModelNotify,
    generation: Arc<AtomicU64>,
    covers: RefCell<VecDeque<(CoverKey, Image)>>,
    unavailable_covers: RefCell<HashSet<usize>>,
    pending: RefCell<HashSet<CoverKey>>,
    loader: Sender<CoverJob>,
}

impl LibraryView {
    pub fn replace_files(&self, ui: &DesktopWindow, files: Vec<TrackFile>) {
        self.replace_catalog(ui, files.iter());
    }
    pub fn replace_catalog<'a>(
        &self,
        ui: &DesktopWindow,
        files: impl Iterator<Item = &'a TrackFile>,
    ) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.covers.borrow_mut().clear();
        self.unavailable_covers.borrow_mut().clear();
        self.pending.borrow_mut().clear();
        let tracks = Self::entries(files, 0);
        self.tracks.replace(tracks);
        self.filtered.borrow_mut().clear();
        self.albums.borrow_mut().clear();
        self.grid_rows.borrow_mut().clear();
        self.song_updates.reset();
        self.album_updates.reset();
        self.filter(ui, &ui.get_query());
    }

    /// Reconcile stable database rows in place so ListView retains its viewport and selection.
    pub fn update_catalog<'a>(&self, changes: impl Iterator<Item = (usize, &'a TrackFile)>) {
        let mut changed = HashSet::new();
        let mut entries = self.tracks.borrow_mut();
        for (id, file) in changes {
            let mut entry = Self::entries(std::iter::once(file), id).pop().unwrap();
            entry.row.marked = entries[id].row.marked;
            entry.revision = entries[id].revision.wrapping_add(1);
            entries[id] = entry;
            changed.insert(id);
        }
        drop(entries);
        if changed.is_empty() {
            return;
        }
        self.covers
            .borrow_mut()
            .retain(|(k, _)| !changed.contains(&k.id));
        self.unavailable_covers
            .borrow_mut()
            .retain(|id| !changed.contains(id));
        self.pending
            .borrow_mut()
            .retain(|k| !changed.contains(&k.id));
        for (row, id) in self.filtered.borrow().iter().enumerate() {
            if changed.contains(id) {
                self.song_updates.row_changed(row);
            }
        }
        let mut grid = HashSet::new();
        for (n, id) in self.albums.borrow().iter().enumerate() {
            if changed.contains(id) {
                grid.insert(n / self.columns.get());
            }
        }
        for row in grid {
            self.grid_rows.borrow_mut().remove(&row);
            self.album_updates.row_changed(row);
        }
    }
    fn entries<'a>(files: impl Iterator<Item = &'a TrackFile>, offset: usize) -> Vec<Entry> {
        files
            .into_iter()
            .enumerate()
            .map(|(id, file)| {
                let id = id + offset;
                let key = album_key(file);
                let status = match file.tags.status {
                    FileStatus::Available => 0,
                    FileStatus::Missing => 1,
                    FileStatus::Unsupported => 2,
                    FileStatus::Error => 3,
                };
                let title = file.title.as_str();
                let artist = file.artist.as_str();
                let album = file.album.as_str();
                let search = norm(&format!(
                    "{title}\n{artist}\n{album}\n{}",
                    file.tags.original_spellings.join("\n")
                ));
                let glyph = album
                    .chars()
                    .next()
                    .or_else(|| title.chars().next())
                    .unwrap_or('♪')
                    .to_uppercase()
                    .to_string();
                let tint = album
                    .bytes()
                    .fold(0_u32, |v, b| v.wrapping_mul(31) + u32::from(b))
                    % 4;
                Entry {
                    row: TrackData {
                        id: id as i32,
                        title: title.into(),
                        artist: artist.into(),
                        album: album.into(),
                        time: file
                            .duration_ms
                            .map(|ms| clock(ms / 1000))
                            .unwrap_or_else(|| "—".into())
                            .into(),
                        glyph: glyph.into(),
                        tint: tint as i32,
                        art: Image::default(),
                        status,
                        marked: false,
                        disc: file.tags.disc.unwrap_or(1) as i32,
                        played_at: Default::default(),
                        track_number: file.tags.number.unwrap_or(0) as i32,
                    },
                    path: file.path.clone(),
                    sidecar: file.cover.clone(),
                    album_display: weiwan_library::tags::album_name(file).into(),
                    album_artist: weiwan_library::tags::album_artist(file).into(),
                    has_art: file.may_have_art(),
                    revision: 0,
                    search,
                    album_key: key,
                    preferred: file.tags.cover_override,
                }
            })
            .collect()
    }
    pub fn append_files(&self, files: Vec<TrackFile>) {
        let offset = self.tracks.borrow().len();
        self.tracks
            .borrow_mut()
            .extend(Self::entries(files.iter(), offset));
    }

    pub fn install(ui: &DesktopWindow, files: Vec<TrackFile>) -> Rc<Self> {
        Self::install_with_cache(ui, files, None)
    }
    pub fn install_with_cache(
        ui: &DesktopWindow,
        files: Vec<TrackFile>,
        cache: Option<Arc<artwork::CacheFiles>>,
    ) -> Rc<Self> {
        let generation = Arc::new(AtomicU64::new(0));
        let data = Rc::new(Self {
            tracks: RefCell::default(),
            filtered: RefCell::new(Vec::new()),
            albums: RefCell::new(Vec::new()),
            grid_rows: RefCell::default(),
            columns: Cell::new(ui.get_columns().max(1) as usize),
            song_updates: ModelNotify::default(),
            album_updates: ModelNotify::default(),
            covers: RefCell::default(),
            unavailable_covers: RefCell::default(),
            pending: RefCell::default(),
            loader: cover_worker(ui.as_weak(), generation.clone(), cache),
            generation,
        });
        let thumbnails = data.clone();
        ui.global::<Desk>().on_thumbnail(move |id, _| {
            thumbnails
                .row(id as usize)
                .map(|row| row.art)
                .unwrap_or_default()
        });
        ui.set_songs(ModelRc::from(Rc::new(Songs(data.clone()))));
        ui.set_grids(ModelRc::from(Rc::new(AlbumGrid(data.clone()))));
        let weak = ui.as_weak();
        let model = data.clone();
        ui.on_filter(move |term| model.filter(&weak.unwrap(), &term));
        let model = data.clone();
        ui.on_resize_grid(move |n| {
            if model.columns.replace(n.max(1) as usize) != n.max(1) as usize {
                model.grid_rows.borrow_mut().clear();
                model.album_updates.reset();
            }
        });
        data.replace_files(ui, files);
        data
    }

    fn cover_ready(
        &self,
        ui: &DesktopWindow,
        generation: u64,
        revision: u64,
        key: CoverKey,
        pixels: Option<image::RgbaImage>,
    ) {
        if self.generation.load(Ordering::Relaxed) != generation
            || self
                .tracks
                .borrow()
                .get(key.id)
                .is_none_or(|e| e.revision != revision)
        {
            return;
        }
        let id = key.id;
        self.pending.borrow_mut().remove(&key);
        let Some(pixels) = pixels else {
            self.unavailable_covers.borrow_mut().insert(id);
            return;
        };
        let buffer =
            SharedPixelBuffer::clone_from_slice(pixels.as_raw(), pixels.width(), pixels.height());
        let art = Image::from_rgba8(buffer);
        {
            let mut cache = self.covers.borrow_mut();
            if cache.len() == 80 {
                cache.pop_front();
            }
            cache.push_back((key, art.clone()));
        }
        if key.side == 320 {
            if matches!(ui.get_page(), 9 | 11) && ui.get_detail_track().id == id as i32 {
                let mut row = ui.get_detail_track();
                row.art = art.clone();
                ui.set_detail_track(row);
            }
            let preview = ui.get_album_preview();
            for (index, mut row) in preview.iter().enumerate() {
                if row.id == id as i32 {
                    row.art = art.clone();
                    preview.set_row_data(index, row);
                }
            }
            if let Some(row) = self.albums.borrow().iter().position(|&v| v == id) {
                let grid_row = row / self.columns.get();
                self.grid_rows.borrow_mut().remove(&grid_row);
                self.album_updates.row_changed(grid_row);
            }
            return;
        }
        let desk = ui.global::<Desk>();
        if desk.get_overlay() == "queue" {
            desk.set_cover_generation(desk.get_cover_generation().wrapping_add(1));
        }
        if let Some(row) = self.filtered.borrow().iter().position(|&v| v == id) {
            self.song_updates.row_changed(row);
        }
        if ui.get_current_id() == id as i32 {
            let mut current = ui.get_current();
            current.art = art;
            ui.set_current(current);
        }
    }

    pub fn filter(&self, ui: &DesktopWindow, query: &str) {
        let query = norm(query);
        let tracks = self.tracks.borrow();
        let filtered: Vec<_> = tracks
            .iter()
            .enumerate()
            .filter(|(_, e)| e.search.contains(&query))
            .map(|(id, _)| id)
            .collect();
        drop(tracks);
        self.show_ids(ui, filtered);
    }

    pub fn show_ids(&self, ui: &DesktopWindow, filtered: Vec<usize>) {
        let tracks = self.tracks.borrow();
        let mut by_album = HashMap::new();
        let mut albums: Vec<usize> = vec![];
        for &id in &filtered {
            let entry = &tracks[id];
            match by_album.entry(&entry.album_key) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(albums.len());
                    albums.push(id);
                }
                std::collections::hash_map::Entry::Occupied(slot) => {
                    let representative = &mut albums[*slot.get()];
                    if !tracks[*representative].has_art && entry.has_art {
                        *representative = id;
                    }
                }
            }
        }
        ui.set_song_count(filtered.len() as i32);
        ui.set_album_count(albums.len() as i32);
        ui.set_song_count_text(group_count(filtered.len()).into());
        ui.set_album_count_text(group_count(albums.len()).into());
        drop(tracks);
        let old = self.filtered.borrow();
        let mut cursor = 0;
        let mut inserts = Vec::new();
        let mut start = None;
        for (n, &id) in filtered.iter().enumerate() {
            if old.get(cursor) == Some(&id) {
                if let Some(first) = start.take() {
                    inserts.push(first..n);
                }
                cursor += 1;
            } else {
                start.get_or_insert(n);
            }
        }
        if let Some(first) = start {
            inserts.push(first..filtered.len());
        }
        let append_only = cursor == old.len();
        drop(old);
        if append_only {
            for range in inserts {
                self.filtered.borrow_mut().splice(
                    range.start..range.start,
                    filtered[range.clone()].iter().copied(),
                );
                self.song_updates.row_added(range.start, range.len());
            }
        } else {
            self.filtered.replace(filtered);
            self.song_updates.reset();
        }
        if *self.albums.borrow() != albums {
            self.albums.replace(albums);
            self.grid_rows.borrow_mut().clear();
            self.album_updates.reset();
        }
    }

    pub fn visible_ids(&self) -> Vec<usize> {
        self.filtered.borrow().clone()
    }
    pub fn recent(&self, id: usize, date: slint::SharedString) {
        self.tracks.borrow_mut()[id].row.played_at = date;
    }
    pub fn mark(&self, selected: &HashSet<usize>) {
        let mut changed = HashSet::new();
        for (id, entry) in self.tracks.borrow_mut().iter_mut().enumerate() {
            let mark = selected.contains(&id);
            if entry.row.marked != mark {
                entry.row.marked = mark;
                changed.insert(id);
            }
        }
        for (row, id) in self.filtered.borrow().iter().enumerate() {
            if changed.contains(id) {
                self.song_updates.row_changed(row);
            }
        }
    }
    pub fn path(&self, id: usize) -> PathBuf {
        self.tracks.borrow()[id].path.clone()
    }

    pub fn detail(&self, id: usize) -> Option<TrackData> {
        self.row_with_cover(CoverKey { id, side: 320 })
    }
    pub fn row(&self, id: usize) -> Option<TrackData> {
        self.row_with_cover(CoverKey { id, side: 96 })
    }

    fn row_with_cover(&self, key: CoverKey) -> Option<TrackData> {
        let tracks = self.tracks.borrow();
        let entry = tracks.get(key.id)?;
        let mut row = entry.row.clone();
        if key.side == 320 {
            row.album = entry.album_display.clone();
            row.artist = entry.album_artist.clone();
        }
        let mut cache = self.covers.borrow_mut();
        if let Some(i) = cache.iter().position(|(cached, _)| *cached == key) {
            let hit = cache.remove(i).unwrap();
            row.art = hit.1.clone();
            cache.push_back(hit);
        } else if entry.has_art
            && !self.unavailable_covers.borrow().contains(&key.id)
            // Bound work for the current library. Superseded jobs already in the
            // worker queue must not consume slots for newly visible rows.
            && self.pending.borrow().len() < 48
            && !self.pending.borrow().contains(&key)
            && self
                .loader
                .send(CoverJob {
                    key,
                    revision: entry.revision,
                    generation: self.generation.load(Ordering::Relaxed),
                    path: entry.path.clone(),
                    sidecar: entry.sidecar.clone(),
                    preferred:entry.preferred,
                })
                .is_ok()
        {
            self.pending.borrow_mut().insert(key);
        }
        Some(row)
    }
}

pub fn group_count(value: usize) -> String {
    let digits = value.to_string();
    let mut result = String::new();
    for (i, digit) in digits.bytes().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(char::from(digit));
    }
    result
}

struct Songs(Rc<LibraryView>);
impl Model for Songs {
    type Data = TrackData;
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn row_count(&self) -> usize {
        self.0.filtered.borrow().len()
    }
    fn row_data(&self, row: usize) -> Option<TrackData> {
        self.0.row(*self.0.filtered.borrow().get(row)?)
    }
    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.0.song_updates
    }
}

struct AlbumGrid(Rc<LibraryView>);
impl Model for AlbumGrid {
    type Data = ModelRc<TrackData>;
    fn row_count(&self) -> usize {
        self.0.albums.borrow().len().div_ceil(self.0.columns.get())
    }
    fn row_data(&self, row: usize) -> Option<Self::Data> {
        // A visible row must keep the same nested ModelRc between Slint layout passes.
        if let Some(model) = self.0.grid_rows.borrow().get(&row).and_then(Weak::upgrade) {
            return Some(ModelRc::from(model));
        }
        let columns = self.0.columns.get();
        let ids = self.0.albums.borrow();
        let start = row * columns;
        if start >= ids.len() {
            return None;
        }
        let cells: Vec<_> = ids[start..(start + columns).min(ids.len())]
            .iter()
            .filter_map(|&id| self.0.row_with_cover(CoverKey { id, side: 320 }))
            .collect();
        let model = Rc::new(VecModel::from(cells));
        self.0
            .grid_rows
            .borrow_mut()
            .insert(row, Rc::downgrade(&model));
        Some(ModelRc::from(model))
    }
    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.0.album_updates
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rescan_reusing_row_zero_discards_the_previous_cover() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = DesktopWindow::new().unwrap();
        let song = |name: &str| TrackFile {
            path: PathBuf::default(),
            title: name.into(),
            artist: String::new(),
            album: name.into(),
            duration_ms: None,
            cover: None,
            lrc: None,
            ..Default::default()
        };
        let model = LibraryView::install(&ui, vec![song("first")]);
        let old = model.generation.load(Ordering::Relaxed);
        model.replace_files(&ui, vec![song("second")]);
        let new = model.generation.load(Ordering::Relaxed);
        assert!(Rc::ptr_eq(
            &model,
            &ui.get_songs().as_any().downcast_ref::<Songs>().unwrap().0
        ));
        let small = CoverKey { id: 0, side: 96 };
        let album = CoverKey { id: 0, side: 320 };
        model.pending.borrow_mut().insert(small);
        model.cover_ready(&ui, old, 0, small, Some(image::RgbaImage::new(1, 1)));
        assert!(
            model.row(0).unwrap().art.size().width == 0 && model.pending.borrow().contains(&small)
        );
        model.cover_ready(&ui, new, 0, album, Some(image::RgbaImage::new(320, 320)));
        model.cover_ready(&ui, new, 0, small, Some(image::RgbaImage::new(96, 96)));
        model.update_catalog(std::iter::empty());
        assert_eq!(model.row(0).unwrap().art.size().width, 96);
        assert_eq!(
            ui.get_grids()
                .row_data(0)
                .unwrap()
                .row_data(0)
                .unwrap()
                .art
                .size()
                .width,
            320
        );
        model.append_files(vec![song("third")]);
        let other = CoverKey { id: 1, side: 96 };
        model.pending.borrow_mut().insert(other);
        model.update_catalog(std::iter::once((0, &song("changed"))));
        assert!(model.pending.borrow().contains(&other));
        model.cover_ready(&ui, new, 0, small, Some(image::RgbaImage::new(96, 96)));
        assert_eq!(model.row(0).unwrap().art.size().width, 0);
        model.cover_ready(&ui, new, 0, other, Some(image::RgbaImage::new(96, 96)));
        assert_eq!(model.row(1).unwrap().art.size().width, 96);
    }

    #[test]
    fn cold_album_previews_receive_completed_art_in_place() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = DesktopWindow::new().unwrap();
        let files = ["First album", "Second album"].map(|album| TrackFile {
            album: album.into(),
            ..Default::default()
        });
        let library = LibraryView::install(&ui, files.into());
        let generation = library.generation.load(Ordering::Relaxed);
        for (page, id) in [(0, 1), (10, 0)] {
            ui.set_page(page);
            ui.set_query(if page == 0 { "album".into() } else { "".into() });
            let preview = ModelRc::new(VecModel::from(vec![
                library.detail(1 - id).unwrap(),
                library.detail(id).unwrap(),
            ]));
            ui.set_album_preview(preview.clone());
            let other = preview.row_data(0).unwrap().art;
            assert_eq!(preview.row_data(1).unwrap().art.size().width, 0);
            library.cover_ready(
                &ui,
                generation,
                0,
                CoverKey { id, side: 320 },
                Some(image::RgbaImage::new(320, 320)),
            );
            assert_eq!(preview.row_data(1).unwrap().art.size().width, 320);
            assert_eq!(preview.row_data(0).unwrap().art, other);
        }
    }

    #[test]
    fn counts_group_digits_from_the_right() {
        assert_eq!(group_count(0), "0");
        assert_eq!(group_count(999), "999");
        assert_eq!(group_count(10000), "10,000");
        assert_eq!(group_count(1000000), "1,000,000");
    }
}
