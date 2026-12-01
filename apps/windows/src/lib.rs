use slint::{
    ComponentHandle, Image, Model, ModelNotify, ModelRc, ModelTracker, SharedPixelBuffer, VecModel,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use weiwan_library::TrackFile;

slint::include_modules!();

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
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct CoverKey {
    id: usize,
    side: u32,
}

struct CoverJob {
    key: CoverKey,
    generation: u64,
    path: PathBuf,
    sidecar: Option<PathBuf>,
}

fn cover_worker(ui: slint::Weak<DesktopWindow>, generation: Arc<AtomicU64>) -> Sender<CoverJob> {
    let (sender, receiver) = channel::<CoverJob>();
    std::thread::spawn(move || {
        for job in receiver {
            if job.generation != generation.load(Ordering::Relaxed) {
                continue;
            }
            let pixels = weiwan_library::load_embedded_cover(&job.path)
                .and_then(|bytes| image::load_from_memory(&bytes).ok())
                .or_else(|| job.sidecar.and_then(|path| image::open(path).ok()))
                .map(|img| img.thumbnail(job.key.side, job.key.side).into_rgba8());
            let _ = ui.upgrade_in_event_loop(move |ui| {
                let model = ui.get_songs();
                let Some(Songs(library)) = model.as_any().downcast_ref::<Songs>() else {
                    return;
                };
                library.cover_ready(&ui, job.generation, job.key, pixels);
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
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.covers.borrow_mut().clear();
        self.unavailable_covers.borrow_mut().clear();
        self.pending.borrow_mut().clear();
        let tracks = files
            .into_iter()
            .enumerate()
            .map(|(id, file)| {
                let title = file.title;
                let artist = file.artist;
                let album = file.album;
                let search = format!("{title}\n{artist}\n{album}").to_lowercase();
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
                    },
                    path: file.path,
                    sidecar: file.cover,
                    search,
                }
            })
            .collect();
        self.tracks.replace(tracks);
        self.filter(ui, &ui.get_query());
    }

    pub fn install(ui: &DesktopWindow, files: Vec<TrackFile>) -> Rc<Self> {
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
            loader: cover_worker(ui.as_weak(), generation.clone()),
            generation,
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
        key: CoverKey,
        pixels: Option<image::RgbaImage>,
    ) {
        if self.generation.load(Ordering::Relaxed) != generation {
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
            if let Some(row) = self.albums.borrow().iter().position(|&v| v == id) {
                let grid_row = row / self.columns.get();
                self.grid_rows.borrow_mut().remove(&grid_row);
                self.album_updates.row_changed(grid_row);
            }
            return;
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
        let query = query.trim().to_lowercase();
        let tracks = self.tracks.borrow();
        let filtered: Vec<_> = tracks
            .iter()
            .enumerate()
            .filter(|(_, e)| e.search.contains(&query))
            .map(|(id, _)| id)
            .collect();
        let mut distinct = HashSet::new();
        let albums: Vec<_> = filtered
            .iter()
            .copied()
            .filter(|&id| distinct.insert(tracks[id].row.album.as_str()))
            .collect();
        ui.set_song_count(filtered.len() as i32);
        ui.set_album_count(albums.len() as i32);
        ui.set_song_count_text(group_count(filtered.len()).into());
        ui.set_album_count_text(group_count(albums.len()).into());
        *self.filtered.borrow_mut() = filtered;
        *self.albums.borrow_mut() = albums;
        self.grid_rows.borrow_mut().clear();
        self.song_updates.reset();
        self.album_updates.reset();
    }

    pub fn visible_ids(&self) -> Vec<usize> {
        self.filtered.borrow().clone()
    }
    pub fn path(&self, id: usize) -> PathBuf {
        self.tracks.borrow()[id].path.clone()
    }

    pub fn row(&self, id: usize) -> Option<TrackData> {
        self.row_with_cover(CoverKey { id, side: 96 })
    }

    fn row_with_cover(&self, key: CoverKey) -> Option<TrackData> {
        let tracks = self.tracks.borrow();
        let entry = tracks.get(key.id)?;
        let mut row = entry.row.clone();
        let mut cache = self.covers.borrow_mut();
        if let Some(i) = cache.iter().position(|(cached, _)| *cached == key) {
            let hit = cache.remove(i).unwrap();
            row.art = hit.1.clone();
            cache.push_back(hit);
        } else if (!entry.path.as_os_str().is_empty() || entry.sidecar.is_some())
            && !self.unavailable_covers.borrow().contains(&key.id)
            // Bound work for the current library. Superseded jobs already in the
            // worker queue must not consume slots for newly visible rows.
            && self.pending.borrow().len() < 48
            && !self.pending.borrow().contains(&key)
            && self
                .loader
                .send(CoverJob {
                    key,
                    generation: self.generation.load(Ordering::Relaxed),
                    path: entry.path.clone(),
                    sidecar: entry.sidecar.clone(),
                })
                .is_ok()
        {
            self.pending.borrow_mut().insert(key);
        }
        Some(row)
    }
}

fn group_count(value: usize) -> String {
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
        model.cover_ready(&ui, old, small, Some(image::RgbaImage::new(1, 1)));
        assert!(
            model.row(0).unwrap().art.size().width == 0 && model.pending.borrow().contains(&small)
        );
        model.cover_ready(&ui, new, album, Some(image::RgbaImage::new(320, 320)));
        model.cover_ready(&ui, new, small, Some(image::RgbaImage::new(96, 96)));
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
    }

    #[test]
    fn counts_group_digits_from_the_right() {
        assert_eq!(group_count(0), "0");
        assert_eq!(group_count(999), "999");
        assert_eq!(group_count(10000), "10,000");
        assert_eq!(group_count(1000000), "1,000,000");
    }
}
