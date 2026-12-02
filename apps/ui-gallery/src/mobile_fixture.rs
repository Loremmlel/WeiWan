use super::{fixtures, MobileGrid, MobileRow, MobileWindow, Phone};
use slint::{ComponentHandle, ModelRc, VecModel};
fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}
fn row(kind: &str, title: &str, detail: &str) -> MobileRow {
    MobileRow {
        kind: kind.into(),
        title: title.into(),
        detail: detail.into(),
        art: -1,
        extra: title.chars().next().unwrap_or('♪').to_string().into(),
        ..Default::default()
    }
}
pub fn show(ui: &MobileWindow, screen: &str, count: usize) {
    let p = ui.global::<Phone>();
    p.set_title("音乐库".into());
    p.set_permitted(true);
    p.set_has_roots(true);
    p.set_has_songs(true);
    p.set_sort_label("↕ 标题".into());
    let songs: Vec<_> = fixtures(count.max(8))
        .into_iter()
        .enumerate()
        .map(|(i, t)| {
            let mut r = row(
                "song",
                &t.title,
                &format!(
                    "{} · {}",
                    if t.artist.is_empty() {
                        "未知歌手"
                    } else {
                        &t.artist
                    },
                    if t.album.is_empty() {
                        "未知专辑"
                    } else {
                        &t.album
                    }
                ),
            );
            r.id = i as i32;
            r.extra = t.album.chars().next().unwrap_or('♪').to_string().into();
            r
        })
        .collect();
    let current = songs[1].clone();
    p.set_current(current.clone());
    p.set_context_name("专辑《七里香》".into());
    p.set_has_current(true);
    p.set_playing(true);
    p.set_fraction(0.23);
    p.set_mini_fraction(0.23);
    p.set_elapsed("1:02".into());
    p.set_total("4:59".into());
    let albums = [
        row("album", "七里香", "周杰伦"),
        row("album", "THE BOOK", "YOASOBI"),
        row("album", "现场录音", "群星"),
        row("album", "Midnight Rain", "月の庭"),
    ];
    let mut rows = songs.clone();
    match screen {
        "first-run" | "permission-denied" => {
            p.set_permitted(false);
            p.set_has_roots(false);
            p.set_has_current(false);
            p.set_denied(screen == "permission-denied");
            p.set_empty(
                "还没有音乐\n需要文件访问权限来扫描手机里的音乐文件夹和同目录歌词。".into(),
            );
            rows.clear();
        }
        "folder-picker" => {
            p.set_page(14);
            p.set_title("选择音乐文件夹".into());
            p.set_crumbs(model(vec!["内部存储".into()]));
            p.set_pick_folders(true);
            p.set_picked(1);
            p.set_locator("添加并扫描".into());
            let mut music = row("pick", "音乐", "内部存储/音乐");
            music.checked = true;
            rows = vec![
                row("section", "推荐文件夹", ""),
                row("pick", "Music", "内部存储/Music"),
                music,
                row("section", "浏览", ""),
                row("pick", "Download", ""),
                row("pick", "Music", ""),
                row("pick", "音乐", ""),
            ];
        }
        "folder-inaccessible" => p.set_problem("无法访问“音乐”".into()),
        "library-scanning" => {
            p.set_scanning(true);
            p.set_discovered(1024);
        }
        "library-albums" => {
            p.set_page(1);
            p.set_grid_mode(true);
            p.set_grid(model(
                albums
                    .chunks(2)
                    .map(|a| MobileGrid {
                        cells: model(a.to_vec()),
                    })
                    .collect(),
            ));
            rows.clear();
        }
        "library-artists" => {
            p.set_page(3);
            rows = vec![
                row("artist", "周杰伦", "5 首"),
                row("artist", "YOASOBI", "3 首"),
                row("artist", "高橋洋子", "2 首"),
            ];
        }
        "library-folders" => {
            p.set_page(4);
            rows = vec![
                row("folder", "Music", "72 首"),
                row("folder", "音乐", "18 首"),
            ];
        }
        "album-detail" | "artist-detail" | "playlist-detail" => {
            let artist = screen == "artist-detail";
            p.set_page(if artist {
                10
            } else if screen == "album-detail" {
                9
            } else {
                11
            });
            p.set_title(
                if artist {
                    "周杰伦"
                } else if screen == "album-detail" {
                    "七里香"
                } else {
                    "回家的路上"
                }
                .into(),
            );
            p.set_subtitle(
                if artist {
                    "2 张专辑 · 5 首参与歌曲"
                } else {
                    "8 首 · 34 分钟"
                }
                .into(),
            );
            p.set_hero(current);
            p.set_custom_order(screen == "playlist-detail");
            rows.insert(0, row("hero", "", ""));
            if artist {
                p.set_preview(model(albums[..2].to_vec()));
                rows.insert(1, row("section", "专辑", ""));
                rows.insert(2, row("strip", "", ""));
            }
        }
        "search-idle" | "search-results" => {
            p.set_page(13);
            p.set_tab(1);
            p.set_title("搜索".into());
            rows.clear();
            if screen == "search-idle" {
                p.set_empty("搜索歌曲、专辑或歌手".into());
            } else {
                p.set_query("夜".into());
                rows.push(row("section", "歌曲", ""));
                rows.extend(songs[..2].to_vec());
                rows.push(row("section", "专辑", ""));
                rows.push(row("strip", "", ""));
                p.set_preview(model(albums[..2].to_vec()));
                rows.push(row("section", "歌手", ""));
                rows.push(row("artist", "月の庭", "3 首"));
            }
        }
        "playlists" => {
            p.set_page(7);
            p.set_tab(2);
            p.set_title("歌单".into());
            rows = vec![
                row("favorite", "收藏", "32 首"),
                row("recent", "最近播放", ""),
                row("section", "我的歌单", ""),
                row("playlist", "回家的路上", "18 首"),
                row("playlist", "日语练习", "12 首"),
            ];
        }
        "full-player" | "full-player-lyrics" | "full-player-no-lyrics" => {
            p.set_full(true);
            p.set_lyrics_mode(screen != "full-player");
            if screen == "full-player-lyrics" {
                p.set_active_line(1);
                p.set_lyric_source("歌词来源：同目录 LRC 文件".into());
                p.set_lyrics(model(vec![
                    row("lyric", "风经过窗台", ""),
                    row("lyric", "抬头看见微光", "Look up to the light"),
                    row("lyric", "慢慢走向清晨", ""),
                ]));
            }
        }
        "queue-sheet" => {
            p.set_queue_open(true);
            p.set_queue(model(songs[..5].to_vec()));
        }
        "action-sheet" => {
            p.set_sheet(songs[0].title.clone());
            p.set_options(model(
                [
                    "播放下一首",
                    "添加到队列",
                    "添加到歌单",
                    "收藏",
                    "前往专辑",
                    "编辑信息…",
                    "查看文件信息",
                ]
                .map(|s| row("option", s, ""))
                .into(),
            ));
        }
        "dialog-confirm" => {
            p.set_dialog("移除音乐文件夹".into());
            p.set_detail("移除“音乐”？收藏和歌单保留歌曲引用。".into());
        }
        "snackbar" => {
            p.set_note("已从歌单移除".into());
            p.set_undoable(true);
        }
        "settings" => {
            p.set_page(8);
            p.set_title("设置".into());
            rows = vec![
                row("section", "音乐库", ""),
                row("setting", "文件访问权限", "已授权"),
                row("setting", "内部存储/音乐", "72 首 · 移除"),
                row("setting", "添加文件夹", ""),
                row("setting", "重新扫描", ""),
                row("setting", "启动时检查变化", "开启"),
                row("section", "播放", ""),
                row("setting", "恢复上次队列", "开启"),
                row("section", "外观", ""),
                row("setting", "主题", "跟随系统"),
            ];
        }
        _ => {}
    }
    p.set_rows(model(rows));
}
