#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use slint::{ComponentHandle, Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use weiwan_library::TrackFile;
use weiwan_playback::{Player, Status};
use weiwan_windows_app::{clock, DesktopWindow, LibraryView};

struct Transport {
    ui: slint::Weak<DesktopWindow>,
    library: Rc<LibraryView>,
    player: Player,
    queue: RefCell<Vec<usize>>,
    index: Cell<usize>,
    timer: Timer,
}

fn update_play_button(ui: &DesktopWindow, status: Status) {
    ui.set_playback_loading(status == Status::Loading);
    if status != Status::Loading {
        ui.set_playing(status == Status::Playing);
    }
}

impl Transport {
    fn open(self: &Rc<Self>, index: usize) {
        let Some(&id) = self.queue.borrow().get(index) else {
            return;
        };
        let ui = self.ui.unwrap();
        self.index.set(index);
        ui.set_current_id(id as i32);
        ui.set_current(self.library.row(id).unwrap());
        ui.set_problem(false);
        ui.set_fraction(0.0);
        ui.set_elapsed("0:00".into());
        ui.set_total(ui.get_current().time);
        self.player.open(self.library.path(id));
        self.watch();
    }

    fn next(self: &Rc<Self>, direction: i32) {
        if let Some(index) = self.index.get().checked_add_signed(direction as isize) {
            self.open(index);
        }
    }

    fn watch(self: &Rc<Self>) {
        // Publish the command's initial state before the next 250 ms poll.
        update_play_button(&self.ui.unwrap(), self.player.state().status);
        if self.timer.running() {
            return;
        }
        let weak = Rc::downgrade(self);
        self.timer
            .start(TimerMode::Repeated, Duration::from_millis(250), move || {
                let Some(transport) = weak.upgrade() else {
                    return;
                };
                let state = transport.player.state();
                let ui = transport.ui.unwrap();
                if state.status == Status::Ended
                    && transport.index.get() + 1 < transport.queue.borrow().len()
                {
                    transport.next(1);
                    return;
                }
                let stopped = matches!(
                    state.status,
                    Status::Idle | Status::Paused | Status::Ended | Status::Error
                );
                if !ui.window().is_minimized() || stopped {
                    update_play_button(&ui, state.status);
                    ui.set_problem(state.status == Status::Error);
                    ui.set_elapsed(clock(state.position.as_secs()).into());
                    if let Some(duration) = state.duration {
                        ui.set_total(clock(duration.as_secs()).into());
                        if !duration.is_zero() {
                            ui.set_seek_step((5.0 / duration.as_secs_f32()).min(1.0));
                            ui.set_fraction(
                                (state.position.as_secs_f64() / duration.as_secs_f64()) as f32,
                            );
                        }
                    }
                }
                if stopped {
                    transport.timer.stop();
                }
            });
    }

    fn bind(ui: &DesktopWindow, library: Rc<LibraryView>) -> Rc<Self> {
        let transport = Rc::new(Self {
            ui: ui.as_weak(),
            library,
            player: Player::new(),
            queue: RefCell::new(vec![]),
            index: Cell::new(0),
            timer: Timer::default(),
        });
        let ctl = transport.clone();
        ui.on_play_song(move |id| {
            let queue = ctl.library.visible_ids();
            if let Some(start) = queue.iter().position(|&item| item == id as usize) {
                *ctl.queue.borrow_mut() = queue;
                ctl.open(start);
            }
        });
        let ctl = transport.clone();
        ui.on_toggle_play(move || {
            let status = ctl.player.state().status;
            match status {
                Status::Playing | Status::Paused => {
                    ctl.player.set_paused(status == Status::Playing);
                    ctl.watch();
                }
                Status::Ended | Status::Error => ctl.open(ctl.index.get()),
                Status::Loading | Status::Idle => {}
            }
        });
        let ctl = transport.clone();
        ui.on_skip(move |direction| ctl.next(direction));
        let ctl = transport.clone();
        ui.on_seek(move |fraction| {
            if let Some(duration) = ctl.player.state().duration {
                let fraction = fraction.clamp(0., 1.);
                let position = duration.mul_f64(f64::from(fraction));
                let ui = ctl.ui.unwrap();
                ui.set_fraction(fraction);
                ui.set_elapsed(clock(position.as_secs()).into());
                ctl.player.seek(position);
                ctl.watch();
            }
        });
        let ctl = transport.clone();
        ui.on_volume_changed(move |v| ctl.player.set_volume(v));
        transport
    }

    fn scan(self: &Rc<Self>, root: PathBuf) {
        let ui = self.ui.unwrap();
        if ui.get_library_state() == 1 {
            return;
        }
        ui.set_library_state(1);
        let (tx, rx) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(weiwan_library::scan(&root));
        });
        let weak = Rc::downgrade(self);
        slint::spawn_local(async move {
            let result = rx.await;
            let Some(transport) = weak.upgrade() else {
                return;
            };
            let Some(ui) = transport.ui.upgrade() else {
                return;
            };
            match result {
                Ok(Ok(tracks)) => {
                    transport.replace_library(&ui, tracks);
                    ui.set_library_state(0);
                }
                _ => ui.set_library_state(2),
            }
        })
        .expect("scanner runs on the Slint event loop");
    }

    fn replace_library(&self, ui: &DesktopWindow, tracks: Vec<TrackFile>) {
        let by_path: HashMap<_, _> = tracks
            .iter()
            .enumerate()
            .map(|(id, t)| (t.path.as_path(), id))
            .collect();
        let remap = |id| by_path.get(self.library.path(id).as_path()).copied();
        let selection = usize::try_from(ui.get_selected_id()).ok().and_then(remap);
        let queue = remap_queue(&self.queue.borrow(), self.index.get(), remap);
        // Clear the old row identity before rebinding models and their covers.
        ui.set_current_id(-1);
        self.library.replace_files(ui, tracks);
        ui.set_selected_id(selection.map_or(-1, |id| id as i32));
        if let Some((items, current)) = queue {
            let id = items[current];
            self.queue.replace(items);
            self.index.set(current);
            ui.set_current_id(id as i32);
            ui.set_current(self.library.row(id).unwrap());
        } else {
            if !self.queue.borrow().is_empty() {
                self.player.stop();
            }
            self.timer.stop();
            self.queue.borrow_mut().clear();
            self.index.set(0);
            ui.set_current(Default::default());
            update_play_button(ui, Status::Idle);
            ui.set_problem(false);
            ui.set_fraction(0.0);
            ui.set_elapsed("0:00".into());
            ui.set_total("0:00".into());
        }
    }
}

fn remap_queue(
    queue: &[usize],
    current: usize,
    lookup: impl Fn(usize) -> Option<usize>,
) -> Option<(Vec<usize>, usize)> {
    let mut items = Vec::with_capacity(queue.len());
    let mut index = None;
    for (i, &id) in queue.iter().enumerate() {
        if let Some(new_id) = lookup(id) {
            if i == current {
                index = Some(items.len());
            }
            items.push(new_id);
        }
    }
    index.map(|i| (items, i))
}

fn main() -> Result<(), slint::PlatformError> {
    if std::env::var_os("SLINT_BACKEND").is_none() {
        std::env::set_var("SLINT_BACKEND", "winit-software");
    }
    let ui = DesktopWindow::new()?;
    let root = PathBuf::from(r"E:\音乐");
    ui.set_locator(root.to_string_lossy().as_ref().into());
    let transport = Transport::bind(&ui, LibraryView::install(&ui, Vec::new()));
    let retry_root = root.clone();
    let ctl = transport.clone();
    ui.on_rescan(move || ctl.scan(retry_root.clone()));
    transport.scan(root);
    ui.run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use i_slint_backend_testing::{TestingBackend, TestingBackendOptions};
    use slint::platform::{PointerEventButton, WindowEvent};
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

    #[test]
    fn rescan_preserves_the_playing_occurrence_and_drops_missing_files() {
        let lookup = |old: usize| [Some(4), None, Some(0)][old];
        assert_eq!(
            remap_queue(&[0, 1, 2, 0], 3, lookup),
            Some((vec![4, 0, 4], 2))
        );
        assert_eq!(remap_queue(&[0, 1, 2], 1, lookup), None);
        assert_eq!(remap_queue(&[], 0, lookup), None);
    }
}
