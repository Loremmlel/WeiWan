use super::*;
use anyhow::Result;
use slint::{Model, Timer};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use weiwan_persistence::Store;
#[path = "../tests/support/mod.rs"]
mod support;

async fn frame() {
    let (tx, rx) = futures_channel::oneshot::channel();
    Timer::single_shot(Duration::from_millis(5), move || {
        let _ = tx.send(());
    });
    rx.await.unwrap();
}
#[test]
#[ignore = "Release acceptance: times the real desktop controller, debounced queries, and software-rendered results on a 10k catalog"]
fn real_search_and_sort_frame() -> Result<()> {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: false,
            threading: true,
            renderer_name: Some("software".into()),
        },
    )))
    .unwrap();
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("音乐");
    std::fs::create_dir(&root)?;
    for i in 0..1000 {
        let album = format!("专辑 {i:04}");
        let p = root.join(&album);
        std::fs::create_dir(&p)?;
        let bytes = support::wave(80, &album);
        for n in 0..10 {
            std::fs::write(p.join(format!("夜空-{n}.wav")), &bytes)?;
        }
    }
    let mut db = Store::open(&temp.path().join("library.sqlite3"), &root)?;
    db.scan(|| true, |_| {})?;
    let ui = DesktopWindow::new()?;
    let app = crate::app::App::bind(&ui, temp.path().to_owned(), db)?;
    ui.show()?;
    ui.window().set_size(slint::LogicalSize::new(1200., 760.));
    let completed = Rc::new(Cell::new(false));
    let ok = completed.clone();
    let view = ui.clone_strong();
    let _run = slint::spawn_local(async move {
        app.reload(false);
        while view.get_song_count() != 10000 {
            frame().await;
        }
        view.window().take_snapshot().unwrap();
        let mut search = Vec::new();
        for term in ["夜空-2", "夜空-7", "夜空-5", "夜空-4"]
            .into_iter()
            .cycle()
            .take(24)
        {
            let start = Instant::now();
            view.set_query(term.into());
            while view.get_song_count() != 1000
                || !view
                    .get_songs()
                    .row_data(0)
                    .is_some_and(|r| r.title == term)
            {
                frame().await;
            }
            view.window().take_snapshot().unwrap();
            search.push(start.elapsed().as_secs_f64() * 1000.);
        }
        view.set_query("".into());
        while view.get_song_count() != 10000 {
            frame().await;
        }
        let mut sort = vec![];
        for n in (0..5).cycle().take(25) {
            let t = Instant::now();
            view.global::<Desk>().invoke_act("sort".into(), n);
            view.window().take_snapshot().unwrap();
            sort.push(t.elapsed().as_secs_f64() * 1000.);
        }
        search.sort_by(f64::total_cmp);
        sort.sort_by(f64::total_cmp);
        println!(
            "10k/1k albums desktop command to painted pixels: search incl. 150ms debounce, n=24 p95={:.2}ms; sort incl. settings write, n=25 p95={:.2}ms",
            search[22], sort[23]
        );
        ok.set(true);
        slint::quit_event_loop().unwrap();
    })?;
    Timer::single_shot(Duration::from_secs(45), || {
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop_until_quit()?;
    assert!(completed.get());
    Ok(())
}
