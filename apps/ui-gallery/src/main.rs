use serde::Deserialize;
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::Cell,
    env,
    error::Error,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    time::{Duration, Instant},
};
use weiwan_library::TrackFile;
use weiwan_windows_app::{DesktopWindow, LibraryView, Theme as DesktopTheme};

slint::include_modules!();
#[cfg(test)]
mod interaction_tests;
#[cfg(windows)]
mod private_desktop;

mod desktop_fixture;
mod mobile_fixture;
const DESKTOP: &[&str] = &[
    "components",
    "songs",
    "albums",
    "first-run",
    "songs-scanning",
    "folder-inaccessible",
    "search-results",
    "search-empty",
    "player-bar-idle",
    "sidebar-rail",
    "songs-multiselect",
    "album-detail",
    "album-detail-2disc",
    "album-detail-compilation",
    "artists",
    "artist-detail",
    "folders-root",
    "folder-sub",
    "favorites",
    "favorites-empty",
    "recent",
    "playlists",
    "playlists-empty",
    "playlist-detail",
    "playlist-empty",
    "now-playing-lrc",
    "now-playing-plain",
    "now-playing-no-lyrics",
    "now-playing-narrow",
    "queue-drawer",
    "queue-empty",
    "context-menu",
    "context-menu-submenu",
    "dialog-edit-metadata",
    "dialog-confirm-delete",
    "dialog-new-playlist",
    "dialog-db-error",
    "toast-undo",
    "settings",
];
const MOBILE: &[&str] = &[
    "components",
    "first-run",
    "permission-denied",
    "folder-picker",
    "folder-inaccessible",
    "library-songs",
    "library-scanning",
    "library-albums",
    "library-artists",
    "library-folders",
    "album-detail",
    "artist-detail",
    "search-idle",
    "search-results",
    "playlists",
    "playlist-detail",
    "full-player",
    "full-player-lyrics",
    "full-player-no-lyrics",
    "queue-sheet",
    "action-sheet",
    "dialog-confirm",
    "snackbar",
    "settings",
];

#[derive(Deserialize)]
struct Sample {
    title: String,
    artist: String,
    album: String,
    seconds: u64,
}

fn fixtures(n: usize) -> Vec<TrackFile> {
    let sample: Vec<Sample> =
        serde_json::from_str(include_str!("../../../tests/fixtures/ui/tracks.json"))
            .expect("UI fixture");
    (0..n)
        .map(|i| {
            let s = &sample[i % sample.len()];
            let group = i / sample.len();
            let album = if group == 0 {
                s.album.clone()
            } else {
                format!("{} · {group:04}", sample[group % sample.len()].album)
            };
            TrackFile {
                path: PathBuf::new(),
                title: s.title.clone(),
                artist: s.artist.clone(),
                album,
                tags: weiwan_library::tags::Details {
                    album_artists: if group == 0 {
                        Vec::new()
                    } else {
                        vec![sample[group % sample.len()].artist.clone()]
                    },
                    ..Default::default()
                },
                duration_ms: Some(s.seconds * 1000),
                cover: (i == 0).then(|| {
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ui/cover.png")
                }),
                lrc: None,
            }
        })
        .collect()
}

fn all(out: &Path, layout_filter: Option<&str>) -> Result<(), Box<dyn Error>> {
    let exe = env::current_exe()?;
    let child = || {
        let mut command = Command::new(&exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command
    };
    for (layout, screens, matrix) in [
        (
            "desktop",
            DESKTOP,
            &[
                ("860x560", "1"),
                ("1200x760", "1"),
                ("1600x1000", "1"),
                ("1200x760", "1.5"),
            ][..],
        ),
        ("mobile", MOBILE, &[("360x780", "2"), ("412x915", "2")][..]),
    ] {
        if layout_filter.is_some_and(|filter| filter != layout) {
            continue;
        }
        for (size, scale) in matrix {
            for theme in ["light", "dark"] {
                for screen in screens {
                    let file = out.join(format!("{layout}-{screen}-{theme}-{size}@{scale}.png"));
                    let status = child()
                        .args([
                            "--layout", layout, "--screen", screen, "--size", size, "--scale",
                            scale, "--theme", theme, "--out",
                        ])
                        .arg(&file)
                        .status()?;
                    if !status.success() {
                        return Err(format!("capture failed: {}", file.display()).into());
                    }
                }
            }
        }
    }
    if layout_filter == Some("mobile") {
        return Ok(());
    }
    for state in ["focus", "hover", "pressed", "drag"] {
        let file = out.join(format!("desktop-components-{state}-light-1200x760@1.png"));
        let status = child()
            .args(["--screen", "components", "--interaction", state, "--out"])
            .arg(&file)
            .status()?;
        if !status.success() {
            return Err(format!("capture failed: {}", file.display()).into());
        }
    }
    Ok(())
}

fn render<T: ComponentHandle + 'static>(
    ui: T,
    size: slint::LogicalSize,
    out: Option<&str>,
    interactive: bool,
    scale: f32,
) -> Result<(), Box<dyn Error>> {
    ui.show()?;
    if interactive {
        ui.window().set_size(size);
        if env::args().any(|s| s == "--measure-idle") {
            println!("measure_ready_pid={}", std::process::id());
            Timer::single_shot(Duration::from_secs(120), || {
                let _ = slint::quit_event_loop();
            });
        }
        return Ok(slint::run_event_loop()?);
    }
    // The testing adapter owns only a pixel buffer and treats set_size as unscaled.
    // Set its physical buffer first, then supply the framework's logical geometry.
    ui.window().set_size(size.to_physical(scale));
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::Resized { size });
    ui.window().take_snapshot()?; // Instantiate the visible rows and request their thumbnails.
    let file = PathBuf::from(out.ok_or("expected --out PNG")?);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(180), move || {
        let ui = weak.unwrap();
        let image = ui.window().take_snapshot().expect("Slint snapshot");
        let expected = size.to_physical(ui.window().scale_factor());
        assert_eq!(
            (image.width(), image.height()),
            (expected.width, expected.height),
            "unexpected PNG dimensions"
        );
        image::save_buffer(
            file,
            image.as_bytes(),
            image.width(),
            image.height(),
            image::ColorType::Rgba8,
        )
        .expect("write PNG");
        slint::quit_event_loop().unwrap();
    });
    Ok(slint::run_event_loop()?)
}

fn benchmark(
    ui: DesktopWindow,
    data: Rc<LibraryView>,
    size: slint::LogicalSize,
    started: Instant,
) -> Result<(), Box<dyn Error>> {
    let frames = Rc::new(Cell::new(0_u32));
    let count = frames.clone();
    let first_render = Cell::new(true);
    let notified = ui
        .window()
        .set_rendering_notifier(move |state, _| {
            if matches!(state, slint::RenderingState::AfterRendering) {
                count.set(count.get() + 1);
                if first_render.replace(false) {
                    println!(
                        "entry_to_first_after_rendering_ms={:.2}",
                        started.elapsed().as_secs_f64() * 1000.0
                    );
                }
            }
        })
        .is_ok();
    ui.show()?;
    ui.window().set_size(size);
    let weak = ui.as_weak();
    let timer = Rc::new(Timer::default());
    let keep_timer = timer.clone();
    // Leave the first native draw undisturbed on backends exposing a render notifier.
    let settle = if notified {
        Duration::from_millis(100)
    } else {
        Duration::ZERO
    };
    slint::Timer::single_shot(settle, move || {
        let ui = weak.unwrap();
        let can_snapshot = ui.window().take_snapshot().is_ok();
        println!(
            "snapshot_supported={can_snapshot}, tracks={}, albums={}",
            ui.get_song_count(),
            ui.get_album_count()
        );
        if can_snapshot {
            println!(
                "entry_to_first_snapshot_ms={:.2}",
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
        let mut model = Vec::new();
        let mut rendered = Vec::new();
        for term in [
            "夜",
            "Moon",
            "700",
            "七里",
            "00",
            "不存在",
            "钱",
            "",
            "English",
            "Book",
        ]
        .into_iter()
        .cycle()
        .take(40)
        {
            let instant = Instant::now();
            data.filter(&ui, term);
            model.push(instant.elapsed().as_secs_f64() * 1000.0);
            if can_snapshot {
                ui.window().take_snapshot().expect("search snapshot");
                rendered.push(instant.elapsed().as_secs_f64() * 1000.0);
            }
        }
        model.sort_by(f64::total_cmp);
        rendered.sort_by(f64::total_cmp);
        println!("search_trials=40, search_model_p95_ms={:.2}", model[37]);
        if can_snapshot {
            println!("search_including_snapshot_p95_ms={:.2}", rendered[37]);
        }
        data.filter(&ui, "");
        let warmup = Instant::now();
        let mut snapshot_times = Vec::with_capacity(60);
        if can_snapshot {
            for index in 0..60 {
                let instant = Instant::now();
                ui.invoke_bench_scroll(16 * index);
                ui.window().take_snapshot().expect("scroll snapshot");
                snapshot_times.push(instant.elapsed().as_secs_f64() * 1000.0);
            }
            snapshot_times.sort_by(f64::total_cmp);
            println!(
                "scroll_snapshots=60, scroll_snapshot_p95_ms={:.2}, scroll_snapshot_total_ms={:.2}",
                snapshot_times[56],
                warmup.elapsed().as_secs_f64() * 1000.0
            );
        }
        let started = Instant::now();
        let ticks = Cell::new(0);
        frames.set(0);
        let weak = ui.as_weak();
        keep_timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
            let ui = weak.unwrap();
            ticks.set(ticks.get() + 1);
            ui.invoke_bench_scroll((1000 + ticks.get() * 13) % ui.get_song_count().max(1));
            if started.elapsed() >= Duration::from_secs(4) {
                let secs = started.elapsed().as_secs_f64();
                println!("scroll_s={secs:.2}, scroll_events={}, render_notifier={notified}, after_rendering_frames={}, submitted_fps={}", ticks.get(), frames.get(), if notified { format!("{:.2}", f64::from(frames.get()) / secs) } else { "n/a".into() });
                slint::quit_event_loop().unwrap();
            }
        });
    });
    Ok(slint::run_event_loop()?)
}

fn main() -> Result<(), Box<dyn Error>> {
    #[cfg(windows)]
    if let Some(code) = private_desktop::launch_if_needed()? {
        std::process::exit(code);
    }
    let started = Instant::now();
    let args: Vec<String> = env::args().collect();
    let arg = |key: &str| args.windows(2).find(|a| a[0] == key).map(|a| a[1].as_str());
    let flag = |key: &str| args.iter().any(|a| a == key);
    if flag("--all") {
        return all(
            Path::new(arg("--out").ok_or("expected --out DIRECTORY")?),
            arg("--layout"),
        );
    }
    let interactive = flag("--interactive") || flag("--measure-idle");
    if flag("--benchmark") {
        env::set_var("SLINT_DEBUG_PERFORMANCE", "refresh_lazy,console");
    } else if !interactive {
        let backend = i_slint_backend_testing::TestingBackend::new(
            i_slint_backend_testing::TestingBackendOptions {
                mock_time: false,
                threading: true,
                renderer_name: Some("software".into()),
            },
        );
        slint::platform::set_platform(Box::new(backend))?;
    }
    let scale: f32 = arg("--scale").unwrap_or("1").parse()?;
    if !scale.is_finite() || scale <= 0. {
        return Err("invalid scale".into());
    }
    let font_scale: f32 = arg("--font-scale").unwrap_or("1").parse()?;
    if !font_scale.is_finite() || font_scale <= 0. {
        return Err("invalid font scale".into());
    }
    env::set_var("SLINT_SCALE_FACTOR", scale.to_string());
    let (w, h) = arg("--size")
        .unwrap_or("1200x760")
        .split_once('x')
        .ok_or("invalid size")?;
    let size = slint::LogicalSize::new(w.parse()?, h.parse()?);
    let layout = arg("--layout").unwrap_or("desktop");
    let screen = arg("--screen").unwrap_or("songs");
    let dark = match arg("--theme").unwrap_or("light") {
        "dark" => true,
        "light" => false,
        _ => return Err("invalid theme".into()),
    };
    let allowed = match layout {
        "desktop" => DESKTOP,
        "mobile" => MOBILE,
        _ => return Err("invalid layout".into()),
    };
    if !allowed.contains(&screen) {
        return Err(format!("unknown Gallery screen: {screen}").into());
    }
    let tracks: usize = arg("--tracks")
        .unwrap_or(if flag("--benchmark") || flag("--measure-idle") {
            "10000"
        } else {
            "80"
        })
        .parse()?;
    if screen == "components" {
        let ui = ComponentGallery::new()?;
        ui.global::<Theme>().set_font_scale(font_scale);
        ui.global::<Theme>().set_dark(dark);
        ui.global::<Theme>().set_mobile(layout == "mobile");
        if let Some(state) = arg("--interaction") {
            if !["focus", "hover", "pressed", "drag"].contains(&state) {
                return Err("unknown component interaction".into());
            }
            let weak = ui.as_weak();
            let state = state.to_owned();
            slint::Timer::single_shot(Duration::from_millis(80), move || {
                use slint::platform::{PointerEventButton, WindowEvent};
                let ui = weak.unwrap();
                if state == "focus" {
                    ui.invoke_focus_search();
                    return;
                }
                let position = if state == "drag" {
                    slint::LogicalPosition::new(ui.get_slider_x(), ui.get_slider_y())
                } else {
                    slint::LogicalPosition::new(ui.get_button_x(), ui.get_button_y())
                };
                ui.window()
                    .dispatch_event(WindowEvent::PointerMoved { position });
                if state != "hover" {
                    ui.window().dispatch_event(WindowEvent::PointerPressed {
                        position,
                        button: PointerEventButton::Left,
                    });
                }
            });
        }
        return render(ui, size, arg("--out"), interactive, scale);
    }
    if layout == "mobile" {
        let ui = MobileWindow::new()?;
        ui.global::<Theme>().set_font_scale(font_scale);
        ui.global::<Theme>().set_mobile(true);
        ui.global::<Theme>().set_dark(dark);
        ui.global::<Theme>().set_reduce_motion(!interactive);
        mobile_fixture::show(&ui, screen, tracks);
        return render(ui, size, arg("--out"), interactive, scale);
    }
    let ui = DesktopWindow::new()?;
    ui.global::<DesktopTheme>().set_font_scale(font_scale);
    ui.global::<DesktopTheme>().set_dark(dark);
    let data = desktop_fixture::show(&ui, screen, tracks);
    if flag("--benchmark") {
        return benchmark(ui, data, size, started);
    }
    render(ui, size, arg("--out"), interactive, scale)
}
