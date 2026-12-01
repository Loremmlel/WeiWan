use slint::{
    ComponentHandle, Image, Model, ModelNotify, ModelRc, ModelTracker, SharedPixelBuffer, VecModel,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::mpsc::{sync_channel, SyncSender};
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

struct CoverJob {
    id: usize,
    path: PathBuf,
    sidecar: Option<PathBuf>,
}

fn cover_worker(ui: slint::Weak<DesktopWindow>) -> SyncSender<CoverJob> {
    let (sender, receiver) = sync_channel::<CoverJob>(48);
    std::thread::spawn(move || {
        for job in receiver {
            let pixels = weiwan_library::load_embedded_cover(&job.path)
                .and_then(|bytes| image::load_from_memory(&bytes).ok())
                .or_else(|| job.sidecar.and_then(|path| image::open(path).ok()))
                .map(|img| img.thumbnail(320, 320).into_rgba8());
            let _ = ui.upgrade_in_event_loop(move |ui| {
                let image = pixels
                    .map(|p| {
                        let buffer =
                            SharedPixelBuffer::clone_from_slice(p.as_raw(), p.width(), p.height());
                        Image::from_rgba8(buffer)
                    })
                    .unwrap_or_default();
                ui.invoke_cover_ready(job.id as i32, image);
            });
        }
    });
    sender
}

pub struct LibraryView {
    tracks: Vec<Entry>,
    filtered: RefCell<Vec<usize>>,
    albums: RefCell<Vec<usize>>,
    grid_rows: RefCell<HashMap<usize, Weak<VecModel<TrackData>>>>,
    columns: Cell<usize>,
    song_updates: ModelNotify,
    album_updates: ModelNotify,
    covers: RefCell<VecDeque<(usize, Image)>>,
    unavailable_covers: RefCell<HashSet<usize>>,
    pending: RefCell<HashSet<usize>>,
    loader: SyncSender<CoverJob>,
}

impl LibraryView {
    pub fn install(ui: &DesktopWindow, files: Vec<TrackFile>) -> Rc<Self> {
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
        let data = Rc::new(Self {
            tracks,
            filtered: RefCell::new(Vec::new()),
            albums: RefCell::new(Vec::new()),
            grid_rows: RefCell::default(),
            columns: Cell::new(ui.get_columns().max(1) as usize),
            song_updates: ModelNotify::default(),
            album_updates: ModelNotify::default(),
            covers: RefCell::default(),
            unavailable_covers: RefCell::default(),
            pending: RefCell::default(),
            loader: cover_worker(ui.as_weak()),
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
        let model = data.clone();
        let weak = ui.as_weak();
        ui.on_cover_ready(move |idx, art| {
            let id = idx as usize;
            model.pending.borrow_mut().remove(&id);
            if art.size().width == 0 {
                model.unavailable_covers.borrow_mut().insert(id);
                return;
            }
            {
                let mut cache = model.covers.borrow_mut();
                if cache.len() == 80 {
                    cache.pop_front();
                }
                cache.push_back((id, art.clone()));
            }
            if let Some(row) = model.filtered.borrow().iter().position(|&v| v == id) {
                model.song_updates.row_changed(row);
            }
            if let Some(row) = model.albums.borrow().iter().position(|&v| v == id) {
                let grid_row = row / model.columns.get();
                model.grid_rows.borrow_mut().remove(&grid_row);
                model.album_updates.row_changed(grid_row);
            }
            let ui = weak.unwrap();
            if ui.get_current_id() == idx {
                let mut current = ui.get_current();
                current.art = art;
                ui.set_current(current);
            }
        });
        data.filter(ui, &ui.get_query());
        data
    }

    pub fn filter(&self, ui: &DesktopWindow, query: &str) {
        let query = query.trim().to_lowercase();
        let filtered: Vec<_> = self
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, e)| e.search.contains(&query))
            .map(|(id, _)| id)
            .collect();
        let mut distinct = HashSet::new();
        let albums: Vec<_> = filtered
            .iter()
            .copied()
            .filter(|&id| distinct.insert(self.tracks[id].row.album.as_str()))
            .collect();
        ui.set_song_count(filtered.len() as i32);
        ui.set_album_count(albums.len() as i32);
        *self.filtered.borrow_mut() = filtered;
        *self.albums.borrow_mut() = albums;
        self.grid_rows.borrow_mut().clear();
        self.song_updates.reset();
        self.album_updates.reset();
    }

    pub fn visible_ids(&self) -> Vec<usize> {
        self.filtered.borrow().clone()
    }
    pub fn path(&self, id: usize) -> &std::path::Path {
        &self.tracks[id].path
    }

    pub fn row(&self, id: usize) -> Option<TrackData> {
        let entry = self.tracks.get(id)?;
        let mut row = entry.row.clone();
        let mut cache = self.covers.borrow_mut();
        if let Some(i) = cache.iter().position(|(key, _)| *key == id) {
            let hit = cache.remove(i).unwrap();
            row.art = hit.1.clone();
            cache.push_back(hit);
        } else if (!entry.path.as_os_str().is_empty() || entry.sidecar.is_some())
            && !self.unavailable_covers.borrow().contains(&id)
            && !self.pending.borrow().contains(&id)
            && self
                .loader
                .try_send(CoverJob {
                    id,
                    path: entry.path.clone(),
                    sidecar: entry.sidecar.clone(),
                })
                .is_ok()
        {
            self.pending.borrow_mut().insert(id);
        }
        Some(row)
    }
}

struct Songs(Rc<LibraryView>);
impl Model for Songs {
    type Data = TrackData;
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
            .filter_map(|&id| self.0.row(id))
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
