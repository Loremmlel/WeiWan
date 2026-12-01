#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use slint::{ComponentHandle, Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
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
        self.player.open(self.library.path(id).to_owned());
        self.watch();
    }

    fn next(self: &Rc<Self>, direction: i32) {
        if let Some(index) = self.index.get().checked_add_signed(direction as isize) {
            self.open(index);
        }
    }

    fn watch(self: &Rc<Self>) {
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
                if !ui.window().is_minimized() {
                    ui.set_playing(state.status == Status::Playing);
                    ui.set_problem(state.status == Status::Error);
                    ui.set_elapsed(clock(state.position.as_secs()).into());
                    if let Some(duration) = state.duration {
                        ui.set_total(clock(duration.as_secs()).into());
                        if !duration.is_zero() {
                            ui.set_fraction(
                                (state.position.as_secs_f64() / duration.as_secs_f64()) as f32,
                            );
                        }
                    }
                    if matches!(state.status, Status::Paused | Status::Ended | Status::Error) {
                        transport.timer.stop();
                    }
                }
            });
    }

    fn bind(ui: &DesktopWindow, library: Rc<LibraryView>) {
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
            if matches!(status, Status::Ended | Status::Error) {
                ctl.open(ctl.index.get());
            } else {
                ctl.player.set_paused(status == Status::Playing);
                ctl.watch();
            }
        });
        let ctl = transport.clone();
        ui.on_skip(move |direction| ctl.next(direction));
        let ctl = transport.clone();
        ui.on_seek(move |fraction| {
            if let Some(duration) = ctl.player.state().duration {
                ctl.player
                    .seek(duration.mul_f64(f64::from(fraction.clamp(0., 1.))));
                ctl.watch();
            }
        });
        ui.on_volume_changed(move |v| transport.player.set_volume(v));
    }
}

fn scan(ui: slint::Weak<DesktopWindow>, root: PathBuf) {
    if let Some(ui) = ui.upgrade() {
        ui.set_library_state(1);
    }
    std::thread::spawn(move || {
        let result = weiwan_library::scan(&root);
        let _ = ui.upgrade_in_event_loop(move |ui| match result {
            Ok(tracks) => {
                let library = LibraryView::install(&ui, tracks);
                Transport::bind(&ui, library);
                ui.set_library_state(0);
            }
            Err(_) => ui.set_library_state(2),
        });
    });
}

fn main() -> Result<(), slint::PlatformError> {
    if std::env::var_os("SLINT_BACKEND").is_none() {
        std::env::set_var("SLINT_BACKEND", "winit-software");
    }
    let ui = DesktopWindow::new()?;
    let root = PathBuf::from(r"E:\音乐");
    ui.set_locator(root.to_string_lossy().as_ref().into());
    let weak = ui.as_weak();
    let retry_root = root.clone();
    ui.on_rescan(move || scan(weak.clone(), retry_root.clone()));
    scan(ui.as_weak(), root);
    ui.run()
}
