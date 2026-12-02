use anyhow::Result;
use std::{fs, time::Instant};
use tempfile::tempdir;
use uuid::Uuid;
use weiwan_library::{lyrics::Lyrics, tags::FileStatus};
use weiwan_persistence::{Fields, Playlist, Store, backup::Backup};

#[test]
fn explicit_roots_and_relative_playlist_links_survive_permission_loss() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("音乐");
    let lists = dir.path().join("Download");
    fs::create_dir(&root)?;
    fs::create_dir(&lists)?;
    fs::write(root.join("夜.wav"), wave("夜", "山"))?;
    let mut store = Store::open_unconfigured(&dir.path().join("library.sqlite3"))?;
    assert!(store.roots()?.is_empty());
    store.root(&root, true)?;
    store.scan(|| true, |_| {})?;
    let id = store.records()?[0].id;
    let list = weiwan_persistence::m3u::import(
        &mut store,
        "#EXTM3U\n../音乐/夜.wav\n../音乐/夜.wav\n../音乐/缺失.wav\n../../outside.wav",
        &lists,
        "夜航".into(),
        |p| p.starts_with(dir.path()),
    )?;
    assert_eq!(list.tracks.len(), 2);
    assert_eq!(list.tracks[0], id);
    store.favorites(&[id], true)?;
    store.mark_storage_unavailable()?;
    assert!(!store.roots()?[0].available);
    assert!(
        store
            .records()?
            .iter()
            .all(|r| r.file.tags.status == FileStatus::Missing)
    );
    store.scan(|| true, |_| {})?;
    assert!(store.roots()?[0].available);
    let rows = store.records()?;
    let restored = rows.iter().find(|r| r.id == id).unwrap();
    assert_eq!(restored.file.tags.status, FileStatus::Available);
    assert!(restored.favorite.is_some());
    assert_eq!(store.playlists()?[0].tracks, list.tracks);
    Ok(())
}

fn wave(album: &str, artist: &str) -> Vec<u8> {
    fn chunk(bytes: &mut Vec<u8>, key: &[u8; 4], data: &[u8]) {
        bytes.extend(key);
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(data);
        if data.len() % 2 == 1 {
            bytes.push(0);
        }
    }
    let mut out = Vec::from(&b"RIFF\0\0\0\0WAVE"[..]);
    let mut fmt = vec![1, 0, 1, 0];
    fmt.extend(44100u32.to_le_bytes());
    fmt.extend(88200u32.to_le_bytes());
    fmt.extend([2, 0, 16, 0]);
    chunk(&mut out, b"fmt ", &fmt);
    let mut list = b"INFO".to_vec();
    chunk(&mut list, b"IPRD", format!("{album}\0").as_bytes());
    chunk(&mut list, b"IART", format!("{artist}\0").as_bytes());
    chunk(&mut out, b"LIST", &list);
    chunk(&mut out, b"data", &vec![0; 882]);
    let size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    out
}
#[cfg(windows)]
#[test]
fn case_only_rename_keeps_id_spelling_exclusions_and_playlist_links() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("Music");
    let album = root.join("Album");
    fs::create_dir_all(&album)?;
    let old = album.join("Écho.wav");
    fs::write(&old, wave("A", "B"))?;
    let mut store = Store::open(&dir.path().join("library.sqlite3"), &root)?;
    let id = store.hint(&root.join("ALBUM").join("ÉCHO.WAV"))?;
    store.favorites(&[id], true)?;
    store.save_playlist(&Playlist {
        id: Uuid::new_v4(),
        name: "LIST".into(),
        tracks: vec![id],
    })?;
    store.scan(|| true, |_| {})?;
    let new = album.join("éCHO.wav");
    fs::rename(&old, &new)?;
    let scan = store.scan(|| true, |_| {})?;
    assert_eq!((scan.updated, scan.missing), (1, 0));
    assert_eq!(store.scan(|| true, |_| {})?.reused, 1);
    let records = store.records()?;
    assert_eq!(records.len(), 1);
    let r = &records[0];
    assert_eq!(r.file.path.as_os_str(), new.as_os_str());
    assert_eq!(r.file.title, "éCHO");
    assert_eq!(r.id, id);
    assert!(r.favorite.is_some());
    assert_eq!(store.playlists()?[0].tracks, [id]);
    assert_eq!(store.hint(&old)?, id);
    store.root(&dir.path().join("mUSIC"), true)?;
    assert_eq!(store.roots()?.len(), 1);
    store.set("excluded", &[root.join("aLBUM")])?;
    assert_eq!(store.scan(|| true, |_| {})?.visited, 0);
    assert!(!store.records()?[0].enabled);
    assert!(!weiwan_library::paths::within(&root.join("Album2"), &album));
    Ok(())
}

#[cfg(windows)]
#[test]
fn scan_and_relocation_report_the_same_decoder_capabilities() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("library");
    fs::create_dir(&root)?;
    let mut store = Store::open(&dir.path().join("db.sqlite3"), &root)?;
    for (name, bytes, status, codec) in [
        (
            "sample.opus",
            &include_bytes!("../../../tests/fixtures/audio/silence.opus")[..],
            FileStatus::Unsupported,
            "opus",
        ),
        (
            "sample.m4a",
            &include_bytes!("../../../tests/fixtures/audio/silence-alac.m4a")[..],
            FileStatus::Available,
            "alac",
        ),
    ] {
        let path = root.join(name);
        fs::write(&path, bytes)?;
        store.scan(|| true, |_| {})?;
        let scanned = store
            .records()?
            .into_iter()
            .find(|r| r.file.path == path)
            .unwrap();
        let outside = dir.path().join(name);
        fs::rename(path, &outside)?;
        store.relocate(scanned.id, &outside)?;
        let file = store
            .records()?
            .into_iter()
            .find(|r| r.id == scanned.id)
            .unwrap()
            .file;
        assert_eq!(file.tags.status, status);
        assert!(file.tags.codec.eq_ignore_ascii_case(codec));
        assert_eq!(
            (file.tags.status, file.tags.codec),
            (scanned.file.tags.status, scanned.file.tags.codec)
        );
    }
    Ok(())
}

#[test]
fn v1_upgrade_backfills_paths_and_preserves_legacy_cover_and_favorites() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("tracks");
    fs::create_dir(&root)?;
    let song = root.join("Öld.wav");
    fs::write(&song, wave("Album", "Artist"))?;
    let db_path = dir.path().join("data").join("store.sqlite3");
    let external = dir.path().join("old.png");
    let bytes = include_bytes!("../../../ui/shared/weiwan.png");
    fs::write(&external, bytes)?;
    let mut store = Store::open(&db_path, &root)?;
    store.scan(|| true, |_| {})?;
    let row = store.records()?.remove(0);
    store.edit(
        row.id,
        &Fields::from([("cover".into(), external.to_string_lossy().into_owned())]),
    )?;
    store.set(
        "album_covers",
        &std::collections::HashMap::from([(row.album.clone(), external.clone())]),
    )?;
    store.favorites(&[row.id], true)?;
    drop(store);
    let db = rusqlite::Connection::open(&db_path)?;
    db.execute_batch("DROP INDEX track_path_keys; ALTER TABLE tracks DROP COLUMN path_key; PRAGMA user_version=1;")?;
    #[cfg(windows)]
    {
        let old = Uuid::new_v4().to_string();
        db.execute("INSERT INTO tracks(id,path,root,size,modified,tags,added,missing) SELECT ?1,?2,root,size,modified,tags,added,1 FROM tracks WHERE id=?3",
            rusqlite::params![old,root.join("öld.WAV").to_string_lossy(),row.id.to_string()])?;
        db.execute(
            "INSERT INTO history(track,time,played,completed) VALUES(?,5,500,0)",
            [old],
        )?;
    }
    drop(db);
    let store = Store::open(&db_path, &root)?;
    fs::remove_file(external)?;
    assert_eq!(store.hint(&song)?, row.id);
    let migrated = store.records()?.remove(0);
    assert!(migrated.favorite.is_some());
    #[cfg(windows)]
    assert_eq!((store.records()?.len(), migrated.recent), (1, Some(5)));
    assert_eq!(fs::read(migrated.file.cover.unwrap())?, bytes);
    let albums: std::collections::HashMap<String, std::path::PathBuf> =
        store.get("album_covers")?.unwrap();
    assert_eq!(fs::read(store.resolve_cover(&albums[&row.album]))?, bytes);
    assert!(
        fs::read_dir(db_path.parent().unwrap())?
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains("pre-migration"))
    );
    Ok(())
}

#[test]
fn managed_art_survives_source_removal_portable_move_and_json_restore() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("music");
    fs::create_dir(&root)?;
    fs::write(root.join("one.wav"), wave("Album", "Singer"))?;
    let data = dir.path().join("data");
    let source = dir.path().join("desktop.png");
    let image = include_bytes!("../../../ui/shared/weiwan.png");
    fs::write(&source, image)?;
    let mut store = Store::open(&data.join("catalog"), &root)?;
    store.scan(|| true, |_| {})?;
    let r = store.records()?.remove(0);
    let name = store.keep_cover(&source)?;
    assert!(name.is_relative());
    assert_eq!(store.keep_cover(&source)?, name);
    store.edit(
        r.id,
        &Fields::from([("cover".into(), name.to_string_lossy().into_owned())]),
    )?;
    store.set(
        "album_covers",
        &std::collections::HashMap::from([(r.album, name.clone())]),
    )?;
    fs::remove_file(source)?;
    drop(store);
    let moved = dir.path().join("portable");
    fs::rename(data, &moved)?;
    let store = Store::open(&moved.join("catalog"), &root)?;
    assert_eq!(
        fs::read(store.records()?[0].file.cover.as_ref().unwrap())?,
        image
    );
    let backup = Backup::parse(&serde_json::to_vec(&Backup::export(&store)?)?)?;
    let mut restore = Store::open(&dir.path().join("new").join("catalog"), &root)?;
    backup.merge(&mut restore)?;
    assert_eq!(fs::read(restore.resolve_cover(&name))?, image);
    Ok(())
}

#[test]
fn missing_managed_cover_keeps_other_art_and_user_data_in_backup() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("music");
    let mut store = Store::open(&dir.path().join("data/catalog"), &root)?;
    let id = store.hint(&root.join("one.wav"))?;
    let missing = format!("user-covers/{}.png", "0".repeat(64));
    let fields = Fields::from([
        ("title".into(), "修正标题".into()),
        ("cover".into(), missing),
    ]);
    store.edit(id, &fields)?;
    store.favorites(&[id], true)?;
    store.save_playlist(&Playlist {
        id: Uuid::new_v4(),
        name: "通勤".into(),
        tracks: vec![id],
    })?;

    let source = dir.path().join("album.png");
    let image = include_bytes!("../../../ui/shared/weiwan.png");
    fs::write(&source, image)?;
    let available = store.keep_cover(&source)?;
    store.set(
        "album_covers",
        &std::collections::HashMap::from([("album", &available)]),
    )?;

    let backup = Backup::parse(&serde_json::to_vec(&Backup::export(&store)?)?)?;
    let mut restored = Store::open(&dir.path().join("restored/catalog"), &root)?;
    backup.merge(&mut restored)?;
    let row = restored.records()?.remove(0);
    assert_eq!(row.fields, fields);
    assert!(row.favorite.is_some());
    assert_eq!(restored.playlists()?[0].tracks, [id]);
    assert_eq!(fs::read(restored.resolve_cover(&available))?, image);
    Ok(())
}

#[test]
fn refresh_restart_relocation_and_backup_preserve_user_data() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("音乐");
    fs::create_dir(&root)?;
    let path = root.join("旧名.wav");
    fs::write(&path, wave("Album", "Artist"))?;
    let path_db = dir.path().join("library.sqlite3");
    let mut db = Store::open(&path_db, &root)?;
    assert_eq!(db.scan(|| true, |_| {})?.added, 1);
    let r = db.records()?.pop().unwrap();
    assert_eq!(r.file.album, "Album");
    let id = r.id;
    let fields = Fields::from([("title".into(), "修正值".into())]);
    db.edit(id, &fields)?;
    db.favorites(&[id], true)?;
    db.set_lyric(id, Some("[00:01.00]正文"), 500)?;
    let list = Playlist {
        id: Uuid::new_v4(),
        name: "通勤".into(),
        tracks: vec![id, id],
    };
    db.save_playlist(&list)?;
    assert_eq!(db.playlists()?[0].tracks, [id]);
    assert_eq!(db.scan(|| true, |_| {})?.reused, 1);
    fs::write(&path, wave("New Album", "New Artist"))?;
    assert_eq!(db.scan(|| true, |_| {})?.updated, 1);
    let new = root.join("新名.wav");
    fs::rename(&path, &new)?;
    db.root(&root, false)?;
    assert!(!db.records()?[0].enabled);
    db.root(&root, true)?;
    db.scan(|| true, |_| {})?;
    let duplicate = db
        .records()?
        .into_iter()
        .find(|r| r.file.path == new)
        .unwrap()
        .id;
    let other = Playlist {
        id: Uuid::new_v4(),
        name: "新路径".into(),
        tracks: vec![duplicate],
    };
    db.save_playlist(&other)?;
    db.edit(duplicate, &Fields::from([("genre".into(), "音轨".into())]))?;
    assert_eq!(db.relocate(id, &new)?, Some(duplicate));
    assert!(db.playlists()?.iter().all(|p| p.tracks == [id]));
    db.history(id, 5, true)?;
    drop(db);
    let mut db = Store::open(&path_db, &root)?;
    let r = db.records()?.pop().unwrap();
    assert_eq!(
        (r.id, r.file.title.as_str(), r.file.path.as_path()),
        (id, "修正值", new.as_path())
    );
    assert!(r.favorite.is_some() && r.recent.is_some());
    assert_eq!(
        Lyrics::parse(r.lyric.as_deref().unwrap()).target_ms(0, r.offset),
        Some(500)
    );
    fs::remove_file(new)?;
    assert_eq!(db.scan(|| true, |_| {})?.missing, 1);
    assert_eq!(db.records()?[0].file.tags.status, FileStatus::Missing);
    let backup = Backup::parse(&serde_json::to_vec(&Backup::export(&db)?)?)?;
    let canonical = dir.path().join("variants");
    fs::create_dir(&canonical)?;
    for (song, name) in [("1", "Echo"), ("2", "Echo"), ("3", "ECHO")] {
        fs::write(canonical.join(format!("{song}.wav")), wave(name, "A"))?;
    }
    let mut spelling = Store::open(&dir.path().join("spellings.sqlite3"), &canonical)?;
    spelling.scan(|| true, |_| {})?;
    assert!(
        spelling
            .records()?
            .iter()
            .all(|r| weiwan_library::tags::album_name(&r.file) == "Echo")
    );
    let mut merged = Store::open(&dir.path().join("import.sqlite3"), &root)?;
    backup.merge(&mut merged)?;
    backup.merge(&mut merged)?;
    assert_eq!(merged.playlists()?.len(), 2);
    let r = &merged.records()?[0];
    assert_eq!(r.fields["title"], "修正值");
    assert_eq!(r.fields["genre"], "音轨");
    Ok(())
}
#[test]
fn interrupted_scan_does_not_mark_unvisited_files_missing_and_future_schema_is_preserved()
-> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("Music");
    fs::create_dir(&root)?;
    fs::write(root.join("one.wav"), wave("A", "B"))?;
    let path = dir.path().join("lib.sqlite3");
    let mut db = Store::open(&path, &root)?;
    db.scan(|| true, |_| {})?;
    db.scan(|| false, |_| {})?;
    assert_eq!(db.records()?[0].file.tags.status, FileStatus::Available);
    drop(db);
    let c = rusqlite::Connection::open(&path)?;
    c.pragma_update(None, "user_version", 99)?;
    drop(c);
    assert!(Store::open(&path, &root).is_err());
    let c = rusqlite::Connection::open(&path)?;
    assert_eq!(
        c.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get::<_, u64>(0))?,
        1
    );
    Ok(())
}
#[test]
#[ignore = "M1 release corpus: writes 10,000 short PCM tracks in a temporary directory"]
fn ten_thousand_files() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("Music");
    fs::create_dir(&root)?;
    for album in 0..1000 {
        let name = format!("Album {album:04}");
        let folder = root.join(&name);
        fs::create_dir(&folder)?;
        let bytes = wave(&name, &format!("Artist {}", album % 53));
        for n in 0..10 {
            let name = ["夜に駆ける", "青花瓷", "Midnight", "🌙"][n % 4];
            fs::write(folder.join(format!("{n:02}-{name}.wav")), &bytes)?;
        }
    }
    let path = dir.path().join("lib.sqlite3");
    let mut db = Store::open(&path, &root)?;
    let start = Instant::now();
    let mut batches = 0;
    let first = db.scan(|| true, |_| batches += 1)?;
    let scan = start.elapsed();
    let start = Instant::now();
    let second = db.scan(|| true, |_| {})?;
    let incremental = start.elapsed();
    assert_eq!(
        (first.added, first.failed, second.reused),
        (10000, 0, 10000)
    );
    drop(db);
    let start = Instant::now();
    let db = Store::open(&path, &root)?;
    let rows = db.records()?;
    let load = start.elapsed();
    assert_eq!(rows.len(), 10000);
    assert_eq!(
        rows.iter()
            .map(|r| &r.file.album)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        1000
    );
    #[cfg(windows)]
    for r in rows.iter().step_by(10) {
        let mut reader = weiwan_playback::AudioReader::open(&r.file.path)?;
        assert!(!reader.next_samples()?.unwrap().is_empty());
    }
    println!(
        "10000 indexed / 1000 albums / 1000 distinct files decoded; batches={batches}, scan={scan:?}, incremental={incremental:?}, restart_records={load:?}, db_bytes={}",
        path.metadata()?.len()
    );
    Ok(())
}

#[test]
fn unknown_legacy_schema_and_replacement_import_keep_recoverable_copies() -> Result<()> {
    let temp = tempdir()?;
    let root = temp.path().join("音乐");
    fs::create_dir(&root)?;
    let old = temp.path().join("legacy.sqlite3");
    let raw = rusqlite::Connection::open(&old)?;
    raw.execute_batch(
        "CREATE TABLE old_library(name TEXT); INSERT INTO old_library VALUES('保留');",
    )?;
    drop(raw);
    assert!(Store::open(&old, &root).is_err());
    let backup = fs::read_dir(temp.path())?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().contains("pre-migration"))
        .unwrap();
    for p in [old, backup] {
        assert_eq!(
            rusqlite::Connection::open(p)?
                .query_row("SELECT name FROM old_library", [], |r| r
                    .get::<_, String>(0))?,
            "保留"
        );
    }
    let mut db = Store::open(&temp.path().join("library.sqlite3"), &root)?;
    let id = db.hint(&root.join("one.wav"))?;
    db.favorites(&[id], true)?;
    let exported = Backup::export(&db)?;
    let list = Playlist {
        id: Uuid::new_v4(),
        name: "已有".into(),
        tracks: vec![id],
    };
    db.save_playlist(&list)?;
    exported.merge(&mut db)?;
    assert_eq!(db.playlists()?.len(), 1);
    exported.import(&mut db, true)?;
    assert!(db.playlists()?.is_empty());
    assert!(db.records()?[0].favorite.is_some());
    let saved = fs::read_dir(temp.path())?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().contains("pre-import"))
        .unwrap();
    assert_eq!(Store::open(&saved, &root)?.playlists()?[0].tracks, [id]);
    Ok(())
}

#[test]
fn an_external_relocation_only_follows_the_selected_file() -> Result<()> {
    let t = tempdir()?;
    let root = t.path().join("库");
    let outside = t.path().join("移动");
    fs::create_dir(&root)?;
    fs::create_dir(&outside)?;
    let old = root.join("原.wav");
    let new = outside.join("新.wav");
    let bytes = wave("A", "B");
    fs::write(&old, &bytes)?;
    fs::write(outside.join("别的.wav"), &bytes)?;
    let mut store = Store::open(&t.path().join("db.sqlite3"), &root)?;
    store.scan(|| true, |_| {})?;
    let id = store.records()?[0].id;
    fs::rename(old, &new)?;
    store.relocate(id, &new)?;
    assert_eq!(store.roots()?.len(), 1);
    assert_eq!(store.scan(|| true, |_| {})?.reused, 1);
    assert_eq!(store.records()?.len(), 1);
    fs::remove_file(&new)?;
    assert_eq!(store.scan(|| true, |_| {})?.missing, 1);
    assert!(store.records()?[0].enabled);
    assert_eq!(store.records()?[0].file.tags.status, FileStatus::Missing);
    let hint = store.hint(&outside.join("未知.wav"))?;
    assert!(
        !store
            .records()?
            .iter()
            .find(|r| r.id == hint)
            .unwrap()
            .enabled
    );
    fs::write(new, bytes)?;
    assert_eq!(store.scan(|| true, |_| {})?.updated, 1);
    assert_eq!(store.records()?[0].id, id);
    Ok(())
}
