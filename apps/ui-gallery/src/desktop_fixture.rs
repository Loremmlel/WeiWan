use super::{fixtures, DesktopWindow, LibraryView};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{rc::Rc, time::Duration};
use weiwan_library::tags::{artists, FileStatus};
use weiwan_windows_app::{Desk, FieldRow, GroupRow, LyricRow, QueueRow};

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}
fn group(kind: &str, name: &str, n: i32) -> GroupRow {
    GroupRow {
        kind: kind.into(),
        name: name.into(),
        detail: name.chars().next().unwrap_or('♪').to_string().into(),
        count: n,
        index: 0,
        available: true,
    }
}

pub fn show(ui: &DesktopWindow, screen: &str, tracks: usize) -> Rc<LibraryView> {
    let desk = ui.global::<Desk>();
    let empty = matches!(
        screen,
        "first-run"
            | "folder-inaccessible"
            | "favorites-empty"
            | "playlists-empty"
            | "playlist-empty"
            | "artists"
            | "folders-root"
            | "playlists"
    );
    let detail = screen.starts_with("album-detail");
    let mut files = fixtures(if empty {
        0
    } else if detail {
        if screen == "album-detail-2disc" {
            30
        } else {
            10
        }
    } else {
        tracks
    });
    for (i, f) in files.iter_mut().enumerate() {
        if detail {
            f.album = "回声集".into();
            if screen != "album-detail-compilation" {
                f.artist = "陈青".into();
            }
            f.tags.compilation = screen == "album-detail-compilation";
        }
        f.tags.number = Some(i as u32 % 15 + 1);
        f.tags.disc = Some(if screen == "album-detail-2disc" && i >= 15 {
            2
        } else {
            1
        });
        f.tags.artists = artists(std::slice::from_ref(&f.artist));
        if screen == "playlist-detail" || screen == "songs-multiselect" {
            f.tags.status = match i {
                3 => FileStatus::Missing,
                5 => FileStatus::Unsupported,
                _ => FileStatus::Available,
            };
        }
    }
    let data = LibraryView::install(ui, files);
    ui.set_locator(r"E:\音乐".into());
    let lists = if screen == "playlists-empty" {
        vec![]
    } else if screen == "sidebar-rail" {
        (1..=40).map(|i| format!("歌单 {i}").into()).collect()
    } else {
        vec![
            "回家的路上".into(),
            "适合在下雨天听的一张很长很长的歌单".into(),
            "日语练习".into(),
        ]
    };
    desk.set_playlists(model(lists));
    desk.set_folders(model(vec![r"E:\音乐".into()]));
    desk.set_cache_used("12 MB".into());
    desk.set_cache_limit(128);
    if matches!(
        screen,
        "songs" | "songs-multiselect" | "queue-drawer" | "toast-undo"
    ) || screen.starts_with("now-playing")
    {
        if let Some(row) = data.row(1) {
            ui.set_current_id(1);
            desk.set_artist(row.artist.clone());
            desk.set_album(row.album.clone());
            ui.set_current(row);
            ui.set_fraction(62. / 299.);
            ui.set_elapsed("1:02".into());
            ui.set_total("4:59".into());
            ui.set_playing(true);
        }
    }
    if detail {
        ui.set_page(9);
        desk.set_heading("回声集".into());
        desk.set_subtitle(desk.invoke_message(
            "collection-info".into(),
            "49:23".into(),
            ui.get_song_count(),
        ));
        desk.set_detail_artist(
            if screen == "album-detail-compilation" {
                "群星"
            } else {
                "陈青"
            }
            .into(),
        );
        desk.set_multiple_discs(screen == "album-detail-2disc");
        desk.set_compilation(screen == "album-detail-compilation");
        if let Some(r) = data.detail(0) {
            ui.set_detail_track(r);
        }
    }
    if screen.starts_with("now-playing") {
        if screen == "now-playing-narrow" {
            ui.set_compact(true);
        }
        desk.set_overlay("now".into());
        desk.set_technical("FLAC · 44.1 kHz · 16 bit · 820 kbps".into());
        desk.set_offset("+0.0 s".into());
        let cover = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui/cover.png");
        desk.set_artwork(slint::Image::load_from_path(&cover).unwrap());
        if screen == "now-playing-plain" {
            desk.set_plain(
                "晚风穿过林间\n我们听见雨落的声音\n路灯一盏一盏亮起来\n这段旋律慢慢走远".into(),
            );
        } else if screen != "now-playing-no-lyrics" {
            desk.set_lyrics(model(
                [
                    "窗边落下第一滴雨",
                    "夜の風に耳をすませて",
                    "沿着这条路慢慢走",
                    "等天光越过山岗",
                ]
                .into_iter()
                .enumerate()
                .map(|(i, s)| LyricRow {
                    text: s.into(),
                    translation: if i == 1 { "倾听夜风的声音" } else { "" }.into(),
                })
                .collect(),
            ));
            desk.set_active_line(1);
        }
    }
    match screen {
        "songs-scanning" => {
            desk.set_scanning(true);
            desk.set_discovered(tracks as i32);
        }
        "songs-multiselect" => {
            data.mark(&[0, 2, 4].into_iter().collect());
            desk.set_selection_count(3);
        }
        "albums" => ui.set_page(1),
        "sidebar-rail" => ui.set_compact(true),
        "artists" => {
            ui.set_page(3);
            desk.set_groups(model(vec![
                group("artist", "YOASOBI", 12),
                group("artist", "周杰伦", 27),
                group("artist", "高橋洋子", 3),
            ]));
        }
        "artist-detail" => {
            ui.set_page(10);
            desk.set_heading("周杰伦".into());
            desk.set_subtitle(desk.invoke_message("artist-info".into(), "5".into(), 2));
            data.show_ids(ui, vec![0, 1, 3, 4, 5]);
            desk.set_search_albums(2);
            ui.set_album_preview(model(
                [1, 4].into_iter().filter_map(|i| data.detail(i)).collect(),
            ));
        }
        "folders-root" | "folder-sub" => {
            ui.set_page(if screen == "folder-sub" { 12 } else { 4 });
            if screen == "folder-sub" {
                desk.set_crumbs(model(vec![r"E:\音乐".into(), "现场".into()]));
            }
            desk.set_heading("音乐".into());
            desk.set_subtitle(r"E:\音乐".into());
            desk.set_groups(model(if screen == "folder-sub" {
                vec![group("folder", "现场录音", 18)]
            } else {
                vec![
                    group("folder", r"E:\音乐", 72),
                    GroupRow {
                        available: false,
                        ..group("folder", r"D:\现场录音", 18)
                    },
                ]
            }));
        }
        "folder-inaccessible" => ui.set_library_state(2),
        "favorites" | "favorites-empty" => ui.set_page(5),
        "recent" => {
            ui.set_page(6);
            for i in 0..tracks.min(8) {
                data.recent(
                    i,
                    desk.invoke_recent_date((i.min(3)) as i32, "14:20".into(), 2025, 11, 28),
                );
            }
            data.show_ids(ui, (0..tracks.min(8)).collect());
        }
        "playlists" | "playlists-empty" => {
            ui.set_page(7);
            if screen == "playlists" {
                desk.set_groups(model(vec![
                    group("playlist", "回家的路上", 18),
                    group("playlist", "适合在下雨天听的一张很长很长的歌单", 35),
                    group("playlist", "日语练习", 0),
                ]));
            }
        }
        "playlist-detail" | "playlist-empty" => {
            ui.set_page(11);
            desk.set_heading("回家的路上".into());
            desk.set_in_playlist(true);
            desk.set_sort(-1);
            desk.set_subtitle(format!("{} 首", ui.get_song_count()).into());
            if let Some(row) = data.detail(0) {
                ui.set_detail_track(row);
            }
        }
        "search-results" | "search-empty" => {
            let q = if screen == "search-results" {
                "夜"
            } else {
                "无此项目"
            };
            ui.set_query(q.into());
            ui.set_search_open(true);
            data.filter(ui, q);
            if screen == "search-results" {
                desk.set_search_albums(1);
                desk.set_search_artists(1);
                desk.set_artist_preview(model(vec![group("artist", "深夜食堂", 2)]));
                ui.set_album_preview(model(data.detail(0).into_iter().collect()));
            }
        }
        "queue-drawer" | "queue-empty" => {
            desk.set_overlay("queue".into());
            if let Some(row) = data.row(0).filter(|_| screen == "queue-empty") {
                ui.set_current_id(row.id);
                ui.set_current(row.clone());
                desk.set_context("歌曲".into());
                desk.set_queue(model(vec![QueueRow {
                    index: 0,
                    track: row.id,
                    glyph: row.glyph,
                    title: row.title,
                    artist: row.artist,
                    time: row.time,
                }]));
            }
            if screen == "queue-drawer" {
                desk.set_context("回家的路上".into());
                desk.set_queue(model(
                    (1..8)
                        .filter_map(|i| {
                            data.row(i).map(|r| QueueRow {
                                index: i as i32,
                                track: r.id,
                                glyph: r.glyph,
                                title: r.title,
                                artist: r.artist,
                                time: r.time,
                            })
                        })
                        .collect(),
                ));
            }
        }
        "context-menu" | "context-menu-submenu" => {
            let weak = ui.as_weak();
            let submenu = screen == "context-menu-submenu";
            slint::Timer::single_shot(Duration::from_millis(75), move || {
                let ui = weak.unwrap();
                ui.set_selected_id(0);
                let d = ui.global::<Desk>();
                d.set_submenu(submenu);
                d.set_menu_track(0);
                d.set_menu_request(1);
            });
        }
        "dialog-new-playlist" => {
            desk.set_modal("new".into());
            desk.set_name("窗边的歌".into());
        }
        "dialog-confirm-delete" => {
            desk.set_modal("delete-list".into());
            desk.set_detail(desk.invoke_message("confirm-list".into(), "回家的路上".into(), 0));
        }
        "dialog-db-error" => {
            desk.set_modal("database".into());
            desk.set_detail(desk.invoke_message("database".into(), r"D:\未完\data".into(), 0));
        }
        "dialog-edit-metadata" => {
            desk.set_modal("edit".into());
            desk.set_edit_dirty(true);
            desk.set_edit_art(
                slint::Image::load_from_path(
                    &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../tests/fixtures/ui/cover.png"),
                )
                .unwrap(),
            );
            desk.set_fields(model(
                [
                    ("title", "夜に駆ける"),
                    ("artist", "YOASOBI"),
                    ("album", "THE BOOK"),
                    ("album_artist", "YOASOBI"),
                    ("disc", "1"),
                    ("number", "3"),
                    ("year", "2021"),
                    ("genre", "Pop"),
                ]
                .into_iter()
                .map(|(k, v)| FieldRow {
                    key: k.into(),
                    value: v.into(),
                    original: if k == "title" { "track03" } else { v }.into(),
                })
                .collect(),
            ));
        }
        "toast-undo" => {
            desk.set_note("已从歌单中移除 1 首".into());
            desk.set_undoable(true);
        }
        "settings" => ui.set_page(8),
        _ => {}
    }
    if screen == "album-detail-2disc" {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(85), move || {
            weak.unwrap().invoke_bench_scroll(16)
        });
    }
    data
}
