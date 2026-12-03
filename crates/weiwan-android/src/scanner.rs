use anyhow::Result;
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
};
use weiwan_library::TrackFile;
use weiwan_persistence::{Record, ScanReport, Store};

#[derive(Default)]
pub struct ScanControl {
    flags: Mutex<(bool, bool)>,
    wake: Condvar,
}
impl ScanControl {
    pub fn pause(&self) {
        let mut flags = self.flags.lock().unwrap();
        flags.0 = !flags.0;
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
        let flags = self
            .wake
            .wait_while(self.flags.lock().unwrap(), |f| f.0 && !f.1)
            .unwrap();
        !flags.1
    }
}

pub fn start(
    path: PathBuf,
    control: Arc<ScanControl>,
    probe: fn(&mut TrackFile),
    mut progress: impl FnMut(usize, Vec<(i64, Record)>) + Send + 'static,
    done: impl FnOnce(Result<ScanReport>) + Send + 'static,
) {
    std::thread::spawn(move || {
        let result = (|| {
            let mut scanner = Store::open_unconfigured(&path)?;
            scanner.set_codec_probe(probe);
            let reader = Store::open_unconfigured(&path)?;
            let mut cursor = reader.last_row()?;
            scanner.scan(
                || control.proceed(),
                |report| {
                    let added = reader.records_after(cursor).unwrap_or_default();
                    if let Some((last, _)) = added.last() {
                        cursor = *last;
                    }
                    progress(report.visited, added);
                },
            )
        })();
        done(result);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::mpsc, time::Duration};

    #[test]
    fn paused_scan_allows_favorites_and_playback_to_be_saved() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("library.sqlite3");
        let root = temp.path().join("音乐");
        fs::create_dir(&root)?;
        let track = root.join("夜航.flac");
        fs::write(
            &track,
            include_bytes!("../../../tests/fixtures/audio/silence-44100.flac"),
        )?;
        let mut writer = Store::open_unconfigured(&path)?;
        writer.root(&root, true)?;
        let id = writer.hint(&track)?;
        let control = Arc::new(ScanControl::default());
        control.pause();
        let (tx, rx) = mpsc::channel();
        start(
            path.clone(),
            control.clone(),
            |f| f.tags.codec = "test decoder".into(),
            |_, _| {},
            move |result| {
                let _ = tx.send(result);
            },
        );

        writer.favorites(&[id], true)?;
        writer.set("playback_cursor", &1234_u64)?;
        let reader = Store::open_unconfigured(&path)?;
        assert!(reader.records()?[0].favorite.is_some());
        assert_eq!(reader.get::<u64>("playback_cursor")?, Some(1234));
        assert!(control.paused() && matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));

        control.pause();
        assert!(!rx.recv_timeout(Duration::from_secs(5))??.cancelled);
        let saved = reader.records()?.pop().unwrap();
        assert_eq!(saved.id, id);
        assert_eq!(saved.file.tags.codec, "test decoder");
        assert!(saved.favorite.is_some());
        Ok(())
    }
}
