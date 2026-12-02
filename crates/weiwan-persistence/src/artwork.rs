//! On-demand album artwork shared by the desktop and mobile views.
use image::codecs::jpeg::JpegEncoder;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};

pub struct Cache(Arc<CacheFiles>);
#[derive(serde::Serialize)]
struct Source {
    audio: Option<(u64, i128)>,
    cover: Option<PathBuf>,
    cover_stamp: Option<(u64, i128)>,
    preferred: bool,
}
fn stamp(path: &Path) -> Option<(u64, i128)> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or_else(
            |before| -(before.duration().as_nanos() as i128),
            |after| after.as_nanos() as i128,
        );
    Some((meta.len(), modified))
}
pub struct CacheFiles {
    sources: Mutex<Option<Connection>>,
    dir: PathBuf,
    limit: AtomicU64,
    used: AtomicU64,
    write: Mutex<()>,
}
impl Cache {
    pub fn new(dir: PathBuf, limit: i32) -> Self {
        let sources = (|| {
            fs::create_dir_all(&dir).ok()?;
            let db = Connection::open(dir.join("sources.sqlite3")).ok()?;
            db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
                CREATE TABLE IF NOT EXISTS sources(path TEXT PRIMARY KEY, revision TEXT NOT NULL, hash TEXT);").ok()?;
            Some(db)
        })();
        let cache = Self(Arc::new(CacheFiles {
            dir,
            sources: Mutex::new(sources),
            limit: AtomicU64::new(limit as u64 * 1048576),
            used: AtomicU64::default(),
            write: Mutex::default(),
        }));
        cache.0.trim(false);
        cache
    }
    pub fn handle(&self) -> Arc<CacheFiles> {
        self.0.clone()
    }
    pub fn used(&self) -> u64 {
        self.0.used.load(Ordering::Relaxed)
    }
    pub fn set_limit(&self, mb: i32) {
        self.0.limit.store(mb as u64 * 1048576, Ordering::Relaxed);
        self.0.trim(false);
    }
    pub fn clear(&self) {
        self.0.trim(true);
    }
}
fn bytes(path: &Path, cover: Option<&Path>, preferred: bool) -> Option<Vec<u8>> {
    if preferred && let Some(b) = cover.and_then(|p| fs::read(p).ok()) {
        return Some(b);
    }
    weiwan_library::load_embedded_cover(path).or_else(|| cover.and_then(|p| fs::read(p).ok()))
}
fn touch(path: &Path) -> bool {
    if let Ok(file) = fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
        return true;
    }
    false
}
impl CacheFiles {
    pub fn placeholder(&self) -> Option<PathBuf> {
        fs::create_dir_all(&self.dir).ok()?;
        let path = self.dir.join("weiwan.png");
        if !path.is_file() {
            let mut tmp = tempfile::NamedTempFile::new_in(&self.dir).ok()?;
            tmp.write_all(include_bytes!("../../../ui/shared/weiwan.png"))
                .ok()?;
            if tmp.persist_noclobber(&path).is_err() && !path.is_file() {
                return None;
            }
        }
        Some(path)
    }
    pub fn picture(
        &self,
        path: &Path,
        cover: Option<&Path>,
        preferred: bool,
        side: u32,
    ) -> Option<PathBuf> {
        let source = Source {
            audio: stamp(path),
            cover: cover.map(Path::to_owned),
            cover_stamp: cover.and_then(stamp),
            preferred,
        };
        let thumbnail = |hash: &str| self.dir.join(format!("{hash}-{side}-v2.jpg"));
        let revision = serde_json::to_string(&source).ok()?;
        let key = weiwan_library::paths::key(path);
        let cached = self.sources.lock().unwrap().as_ref().and_then(|db| {
            db.query_row(
                "SELECT hash FROM sources WHERE path=? AND revision=?",
                params![key.to_string_lossy(), revision],
                |r| r.get::<_, Option<String>>(0),
            )
            .ok()
        });
        if let Some(hash) = cached {
            let hash = hash?;
            if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                let file = thumbnail(&hash);
                if touch(&file) {
                    return Some(file);
                }
            }
        }
        let bytes = bytes(path, cover, preferred);
        let hash = bytes
            .as_ref()
            .map(|bytes| format!("{:x}", Sha256::digest(bytes)));
        if let Some(db) = self.sources.lock().unwrap().as_ref() {
            let _ = db.execute("INSERT INTO sources VALUES(?,?,?) ON CONFLICT(path) DO UPDATE SET revision=excluded.revision,hash=excluded.hash",params![key.to_string_lossy(),revision,hash]);
        }
        let file = thumbnail(&hash?);
        let b = bytes?;
        if touch(&file) {
            return Some(file);
        }
        let resized = image::load_from_memory(&b).ok()?.thumbnail(side, side);
        let thumb = if resized.color().has_alpha() {
            let mut background = image::RgbImage::from_pixel(
                resized.width(),
                resized.height(),
                image::Rgb([255; 3]),
            );
            for (pixel, source) in background.pixels_mut().zip(resized.into_rgba8().pixels()) {
                let alpha = u32::from(source[3]);
                for (channel, value) in pixel.0.iter_mut().zip(source.0) {
                    *channel = ((u32::from(value) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
                }
            }
            background
        } else {
            resized.into_rgb8()
        };
        fs::create_dir_all(&self.dir).ok()?;
        let mut tmp = tempfile::NamedTempFile::new_in(&self.dir).ok()?;
        JpegEncoder::new_with_quality(tmp.as_file_mut(), 85)
            .encode_image(&thumb)
            .ok()?;
        tmp.flush().ok()?;
        let size = tmp.as_file().metadata().ok()?.len();
        {
            let _locked = self.write.lock().unwrap();
            if !file.is_file() {
                tmp.persist(&file).ok()?;
                self.used.fetch_add(size, Ordering::Relaxed);
            }
        }
        if self.used.load(Ordering::Relaxed) > self.limit.load(Ordering::Relaxed) {
            self.trim(false);
        }
        Some(file)
    }
    fn trim(&self, clear: bool) {
        let _locked = self.write.lock().unwrap();
        if clear && let Some(db) = self.sources.lock().unwrap().as_ref() {
            let _ = db.execute_batch("DELETE FROM sources; VACUUM;");
        }
        let mut list = vec![];
        let mut total = 0;
        if let Ok(entries) = fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                if entry.path().extension().is_some_and(|e| e == "jpg")
                    && let Ok(m) = entry.metadata()
                {
                    total += m.len();
                    list.push((
                        m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                        m.len(),
                        entry.path(),
                    ));
                }
            }
        }
        list.sort_unstable();
        let limit = if clear {
            0
        } else {
            self.limit.load(Ordering::Relaxed)
        };
        for (_, size, path) in list {
            if total <= limit {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total -= size;
            }
        }
        self.used.store(total, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disk_hit_skips_original_bytes_and_source_changes_invalidate_it() {
        let temp = tempfile::tempdir().unwrap();
        let audio = temp.path().join("track.wav");
        let cover = temp.path().join("cover.png");
        let cache = Cache::new(temp.path().join("cache"), 16).handle();
        let original = include_bytes!("../../../ui/shared/weiwan.png");
        fs::write(&cover, original).unwrap();
        let jpg = cache.picture(&audio, Some(&cover), true, 96).unwrap();
        let stamp = fs::metadata(&cover).unwrap().modified().unwrap();
        fs::write(&cover, vec![0; original.len()]).unwrap();
        fs::File::options()
            .write(true)
            .open(&cover)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        drop(cache);
        let cache = Cache::new(temp.path().join("cache"), 16).handle();
        assert_eq!(
            cache.picture(&audio, Some(&cover), true, 96),
            Some(jpg.clone())
        );
        image::RgbaImage::new(4, 4).save(&cover).unwrap();
        let next = cache.picture(&audio, Some(&cover), true, 96).unwrap();
        assert_ne!(next, jpg);
        let transparent = image::open(next).unwrap().into_rgb8();
        assert_eq!(transparent.get_pixel(0, 0).0, [255; 3]);
    }
}
