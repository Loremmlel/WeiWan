#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod actions;
mod app;
use weiwan_persistence::browse;
#[cfg(test)]
mod flow_test;
mod native;
#[cfg(test)]
mod search_benchmark;
use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;
use std::path::Path;
use weiwan_playback::Status;
use weiwan_windows_app::{Desk, DesktopWindow, artwork};

fn update_play_button(ui: &DesktopWindow, status: Status) {
    ui.set_playback_loading(status == Status::Loading);
    if status != Status::Loading {
        ui.set_playing(status == Status::Playing);
    }
}

fn main() -> anyhow::Result<()> {
    if std::env::var_os("SLINT_BACKEND").is_none() {
        // Set before creating the window or starting any worker thread.
        unsafe { std::env::set_var("SLINT_BACKEND", "winit-software") };
    }
    let Some(_instance) = native::Instance::take()? else {
        return Ok(());
    };
    let ui = DesktopWindow::new()?;
    let dir = app::data_dir()?;
    let db = loop {
        match weiwan_persistence::Store::open(
            &dir.join("library.sqlite3"),
            Path::new(app::DEFAULT_ROOT),
        ) {
            Ok(store) => break store,
            Err(error) => {
                let d = ui.global::<Desk>();
                d.set_detail(d.invoke_message(
                    "database".into(),
                    dir.to_string_lossy().as_ref().into(),
                    0,
                ));
                d.set_modal("database".into());
                let retry = std::rc::Rc::new(std::cell::Cell::new(false));
                let choice = retry.clone();
                let folder = dir.clone();
                let detail = error.to_string();
                d.on_act(move |action, _| match action.as_str() {
                    "data-folder" => {
                        let _ = std::process::Command::new("explorer.exe")
                            .arg(&folder)
                            .spawn();
                    }
                    "copy-error" => {
                        if let Ok(mut clipboard) = arboard::Clipboard::new() {
                            let _ = clipboard.set_text(&detail);
                        }
                    }
                    "retry-db" => {
                        choice.set(true);
                        let _ = slint::quit_event_loop();
                    }
                    "cancel-dialog" => {
                        let _ = slint::quit_event_loop();
                    }
                    _ => {}
                });
                ui.run()?;
                if !retry.get() {
                    return Ok(());
                }
                d.set_modal("".into());
            }
        }
    };
    let app = app::App::bind(&ui, dir, db)?;
    ui.show()?;
    let started_ui = ui.clone_strong();
    let controller = app.clone();
    slint::spawn_local(async move {
        let result = async {
            let _window = started_ui.window().winit_window().await?;
            controller.start()
        }
        .await;
        if let Err(error) = result {
            controller.error(&error);
            controller.reload(true);
        }
    })?;
    slint::run_event_loop_until_quit()?;
    app.persist();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use i_slint_backend_testing::{TestingBackend, TestingBackendOptions};
    use slint::platform::{PointerEventButton, WindowEvent};
    use std::{cell::Cell, rc::Rc};
    use weiwan_windows_app::{Theme, TrackData};

    fn desktop() -> DesktopWindow {
        let backend = TestingBackend::new(TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        });
        slint::platform::set_platform(Box::new(backend)).unwrap();
        let ui = DesktopWindow::new().unwrap();
        ui.global::<Theme>().set_dark(false);
        ui.show().unwrap();
        ui.window().set_size(slint::LogicalSize::new(1200., 760.));
        ui
    }

    #[test]
    fn loading_keeps_the_previous_icon_and_blocks_play_button_clicks() {
        let ui = desktop();
        ui.set_current_id(0);
        let toggled = Rc::new(Cell::new(false));
        let observed = toggled.clone();
        ui.on_toggle_play(move || observed.set(true));
        let click = || {
            ui.window().take_snapshot().unwrap();
            let position = slint::LogicalPosition::new(600., 710.);
            let button = PointerEventButton::Left;
            ui.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
            toggled.replace(false)
        };
        for status in [Status::Playing, Status::Paused] {
            update_play_button(&ui, status);
            assert!(click());
            update_play_button(&ui, Status::Loading);
            assert_eq!(ui.get_playing(), status == Status::Playing);
            assert!(
                !click(),
                "Loading accepted a play/pause toggle after {status:?}"
            );
        }
    }

    #[test]
    fn cached_songs_do_not_restore_the_table_or_a_second_primary_button() {
        let ui = desktop();
        ui.set_songs([TrackData::default()].as_slice().into());
        ui.set_song_count_text("1".into());
        ui.set_current_id(0);
        ui.set_playing(true);
        for state in [1, 2] {
            ui.set_library_state(state);
            ui.set_song_count(0);
            let empty = ui.window().take_snapshot().unwrap();
            ui.set_song_count(1);
            let populated = ui.window().take_snapshot().unwrap();
            assert!(
                empty.as_bytes() == populated.as_bytes(),
                "stale song controls in state {state}"
            );
        }

        let theme = ui.global::<Theme>();
        let accent = theme.get_accent();
        for current in [0, -1] {
            ui.set_current_id(current);
            let image = ui.window().take_snapshot().unwrap();
            let content_height = image.height() as usize - theme.get_player_height() as usize;
            let green_in_content = image
                .as_slice()
                .chunks_exact(image.width() as usize)
                .take(content_height)
                .any(|row| {
                    row[theme.get_sidebar_width() as usize..]
                        .iter()
                        .any(|p| (p.r, p.g, p.b) == (accent.red(), accent.green(), accent.blue()))
                });
            assert_eq!(
                green_in_content,
                current < 0,
                "retry emphasis with current track {current}"
            );
        }
    }
}
