use super::*;
use anyhow::Result;
use slint::{Model, Timer};
use std::time::{Duration, Instant};
use weiwan_persistence::Store;
use weiwan_windows_app::FieldRow;

async fn until(mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "timed out waiting for desktop state"
        );
        let (tx, rx) = futures_channel::oneshot::channel();
        Timer::single_shot(Duration::from_millis(20), move || {
            let _ = tx.send(());
        });
        rx.await.unwrap();
    }
}
fn silence() -> Vec<u8> {
    let samples = 44100u32 * 4;
    let mut wave = b"RIFF".to_vec();
    wave.extend((36 + samples * 2).to_le_bytes());
    wave.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wave.extend(44100u32.to_le_bytes());
    wave.extend(88200u32.to_le_bytes());
    wave.extend([2, 0, 16, 0]);
    wave.extend(b"data");
    wave.extend((samples * 2).to_le_bytes());
    wave.resize(44 + samples as usize * 2, 0);
    wave
}
#[test]
fn desktop_commands_survive_rescan_restart_and_missing_files() -> Result<()> {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: false,
            threading: true,
            renderer_name: Some("software".into()),
        },
    )))
    .unwrap();
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("音乐");
    std::fs::create_dir(&root)?;
    for name in ["第一首", "第二首"] {
        std::fs::write(root.join(format!("{name}.wav")), silence())?;
    }
    std::fs::write(
        root.join("第一首.lrc"),
        "[00:00.00]抬头\n[00:00.00]Look up\n[00:01.20]看星星",
    )?;
    let dbpath = dir.path().join("library.sqlite3");
    let mut db = Store::open(&dbpath, &root)?;
    db.scan(|| true, |_| {})?;
    let ui = DesktopWindow::new()?;
    let app = app::App::bind(&ui, dir.path().to_owned(), db)?;
    ui.show()?;
    ui.window().set_size(slint::LogicalSize::new(1200., 760.));
    let runner = ui.clone_strong();
    let data_dir = dir.path().to_owned();
    let finished = std::rc::Rc::new(std::cell::Cell::new(false));
    let ok = finished.clone();
    let _result = slint::spawn_local(async move {
        let ui = runner;
        let d = ui.global::<Desk>();
        let action = |s: &str, i| d.invoke_act(s.into(), i);
        app.reload(false);
        until(|| ui.get_song_count() == 2).await;
        let id = app
            .rows
            .borrow()
            .iter()
            .position(|r| r.file.title == "第一首")
            .unwrap() as i32;
        ui.set_query("第一".into());
        until(|| ui.get_song_count() == 1).await;
        action("search-section", 1);
        action("to-album", id);
        action("back", 0);
        assert_eq!(ui.get_query(), "第一");
        assert_eq!(d.get_search_section(), 1);
        assert_eq!(ui.get_song_count(), 1);
        ui.set_query("".into());
        until(|| ui.get_song_count() == 2).await;
        d.invoke_select(id, false, false);
        action("favorite", id);
        action("nav", 5);
        assert_eq!(ui.get_song_count(), 1);
        ui.invoke_open_search();
        assert_eq!(ui.get_song_count(), 2);
        let other = 1 - id;
        d.invoke_select(other, false, false);
        d.invoke_select(id, true, false);
        assert!(!d.get_row_favorite());
        action("selected-favorite", 0);
        assert!(d.get_row_favorite());
        action("nav", 5);
        d.invoke_select(id, false, false);
        action("pick", id);
        action("confirm", 0);
        d.set_name("通勤".into());
        action("confirm", 0);
        assert_eq!(ui.get_page(), 11);
        assert_eq!(ui.get_song_count(), 1);
        action("pick", id);
        action("add-to-list", 0);
        assert_eq!(ui.get_song_count(), 1);
        action("edit", id);
        let fields = d.get_fields();
        let first = fields.row_data(0).unwrap();
        action("confirm", 0);
        assert_eq!(d.get_modal(), "edit");
        fields.set_row_data(
            0,
            FieldRow {
                value: "".into(),
                ..first.clone()
            },
        );
        action("edit-changed", 0);
        action("confirm", 0);
        assert_eq!(d.get_modal(), "edit");
        assert!(d.get_note().contains("标题"));
        fields.set_row_data(
            0,
            FieldRow {
                value: "新标题".into(),
                ..first
            },
        );
        action("edit-changed", 0);
        action("confirm", 0);
        until(|| {
            app.library
                .row(id as usize)
                .is_some_and(|r| r.title == "新标题")
        })
        .await;
        action("append", id);
        action("append", id);
        action("queue", 0);
        assert_eq!(d.get_queue().row_count(), 2);
        action("queue-clear", 0);
        assert_eq!(d.get_queue().row_count(), 1);
        action("undo", 0);
        assert_eq!(d.get_queue().row_count(), 2);
        action("lyrics", 0);
        until(|| d.get_lyrics().row_count() == 2).await;
        assert_eq!(d.get_lyrics().row_data(0).unwrap().translation, "Look up");
        action("offset", 1);
        action("line", 1);
        assert_eq!(app.position.get(), 700);
        action("theme", 2);
        ui.window().take_snapshot().unwrap();
        app.persist();
        let saved = Store::open(&dbpath, &root).unwrap();
        let second = DesktopWindow::new().unwrap();
        let restored = crate::app::App::bind(&second, data_dir, saved).unwrap();
        restored.reload(false);
        until(|| second.get_current_id() >= 0).await;
        assert_eq!(restored.player.state().status, Status::Idle);
        assert!(!second.get_playing());
        assert_eq!(restored.position.get(), 700);
        assert_eq!(restored.queue.borrow().items().len(), 2);
        assert_eq!(second.global::<Desk>().get_theme_mode(), 2);
        std::fs::remove_file(root.join("第一首.wav")).unwrap();
        restored.scan();
        until(|| {
            restored
                .rows
                .borrow()
                .iter()
                .any(|r| r.file.tags.status == weiwan_library::tags::FileStatus::Missing)
        })
        .await;
        second.global::<Desk>().invoke_act("playlist".into(), 0);
        assert_eq!(second.get_song_count(), 1);
        let record = restored.current().unwrap();
        assert_eq!(record.file.title, "新标题");
        assert!(record.favorite.is_some());
        let import = root.join("新歌单.m3u8");
        let added = root.join("新曲.wav");
        std::fs::write(&record.file.path, b"damaged audio").unwrap();
        std::fs::write(&added, silence()).unwrap();
        std::fs::write(&import, "#EXTM3U\n第一首.wav\n新曲.wav\n新曲.WAV\n").unwrap();
        restored
            .file_action("import-m3u", &import, None, None)
            .unwrap();
        until(|| second.global::<Desk>().get_heading() == "新歌单").await;
        assert_eq!(second.get_song_count(), 2);
        let songs = second.get_songs();
        let missing = songs.row_data(0).unwrap();
        assert_eq!((missing.title.as_str(), missing.status), ("新标题", 1));
        let added = songs.row_data(1).unwrap();
        assert_eq!((added.title.as_str(), added.status), ("新曲", 0));
        restored.action("rename", 0).unwrap();
        assert_eq!(second.global::<Desk>().get_modal(), "rename");
        drop(restored);
        drop(second);
        drop(app);
        ok.set(true);
        slint::quit_event_loop().unwrap();
    })?;
    // Stop the testing event loop if the task panics so the harness can report it.
    Timer::single_shot(Duration::from_secs(15), || {
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop_until_quit()?;
    assert!(finished.get(), "desktop flow did not finish");
    Ok(())
}

#[test]
#[ignore = "local release acceptance using the configured Windows music folder read-only"]
fn actual_default_music_index_and_decode() -> Result<()> {
    let root = Path::new(crate::app::DEFAULT_ROOT);
    let temp = tempfile::tempdir()?;
    let mut store = Store::open(&temp.path().join("library.sqlite3"), root)?;
    let start = Instant::now();
    let report = store.scan(|| true, |_| {})?;
    let elapsed = start.elapsed();
    let records = store.records()?;
    let mut playable = 0;
    let mut surround = 0;
    let mut formats = std::collections::BTreeMap::new();
    for r in &records {
        *formats.entry(r.file.tags.codec.as_str()).or_insert(0) += 1;
        if r.file.tags.status == weiwan_library::tags::FileStatus::Available {
            let mut reader = weiwan_playback::AudioReader::open(&r.file.path)?;
            assert!(!reader.next_samples()?.unwrap_or_default().is_empty());
            playable += 1;
            surround += usize::from(reader.source_channels > 2);
        }
    }
    assert!(playable > 0);
    println!(
        "default root: {} tracks, {} first packets decoded, {} scan errors, elapsed={elapsed:?}, multichannel={surround}, formats={formats:?}",
        records.len(),
        playable,
        report.failed
    );
    Ok(())
}
