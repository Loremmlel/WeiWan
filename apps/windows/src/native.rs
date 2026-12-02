use anyhow::{Context, Result, ensure};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use slint::ComponentHandle;
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};
use std::{mem::size_of, path::Path, ptr, time::Duration};
use tray_icon::{
    Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};
use weiwan_windows_app::{Desk, DesktopWindow};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::Threading::*,
    UI::{Shell::*, WindowsAndMessaging::*},
};

const SHOW: u32 = WM_APP + 71;
pub fn reduce_motion() -> bool {
    let mut animations = 1i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut animations as *mut i32).cast(),
            0,
        );
    }
    animations == 0
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
const PROPERTY: &str = "Weiwan.Player.Window";
pub struct Instance(HANDLE);
impl Instance {
    pub fn take() -> Result<Option<Self>> {
        unsafe {
            SetCurrentProcessExplicitAppUserModelID(wide("app.weiwan.player").as_ptr());
            let handle = CreateMutexW(ptr::null(), 0, wide("Local\\Weiwan.Player").as_ptr());
            ensure!(!handle.is_null(), "cannot create instance mutex");
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                for _ in 0..40 {
                    let mut found: HWND = ptr::null_mut();
                    EnumWindows(Some(find), &mut found as *mut HWND as isize);
                    if !found.is_null() {
                        let mut pid = 0;
                        GetWindowThreadProcessId(found, &mut pid);
                        AllowSetForegroundWindow(pid);
                        PostMessageW(found, SHOW, 0, 0);
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                return Ok(None);
            }
            Ok(Some(Self(handle)))
        }
    }
}
unsafe extern "system" fn find(hwnd: HWND, param: LPARAM) -> i32 {
    if !unsafe { GetPropW(hwnd, wide(PROPERTY).as_ptr()) }.is_null() {
        unsafe { *(param as *mut HWND) = hwnd };
        return 0;
    }
    1
}
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn attach_media(
    hwnd: HWND,
    handler: impl Fn(souvlaki::MediaControlEvent) + Send + 'static,
) -> Result<MediaControls> {
    let mut media = MediaControls::new(PlatformConfig {
        display_name: "未完",
        dbus_name: "Weiwan",
        hwnd: Some(hwnd),
    })?;
    media.attach(handler)?;
    Ok(media)
}
fn post(weak: &slint::Weak<DesktopWindow>, action: &'static str, index: i32) {
    let _ =
        weak.upgrade_in_event_loop(move |ui| ui.global::<Desk>().invoke_act(action.into(), index));
}
#[derive(Default)]
struct WindowCallback {
    ui: slint::Weak<DesktopWindow>,
    minimized: std::cell::Cell<bool>,
}
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let callback = unsafe { &*(data as *const WindowCallback) };
    let weak = &callback.ui;
    match msg {
        SHOW => {
            post(weak, "show", 0);
            return 0;
        }
        WM_SIZE => {
            let minimized = w == SIZE_MINIMIZED as usize;
            if callback.minimized.replace(minimized) && !minimized {
                post(weak, "window-restored", 0);
            }
        }
        WM_POWERBROADCAST if matches!(w, 4 | 7 | 18) => post(weak, "system-pause", 0),
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Placement {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    maximized: bool,
}
pub struct Native {
    hwnd: HWND,
    // The HWND subclass borrows this pointer until Drop removes it.
    _callback: Box<WindowCallback>,
    tray: Option<TrayIcon>,
    pub media: Option<MediaControls>,
    pub media_error: Option<String>,
}
impl Native {
    pub fn new(ui: &DesktopWindow) -> Result<Self> {
        let window = ui.window().window_handle();
        let RawWindowHandle::Win32(win) = window.window_handle()?.as_raw() else {
            anyhow::bail!("missing Win32 window")
        };
        let hwnd = win.hwnd.get() as HWND;
        let weak = Box::new(WindowCallback {
            ui: ui.as_weak(),
            minimized: Default::default(),
        });
        unsafe {
            ensure!(
                SetWindowSubclass(hwnd, Some(window_proc), 1, (&*weak as *const _) as usize) != 0,
                "cannot subclass window"
            );
            SetPropW(hwnd, wide(PROPERTY).as_ptr(), 1 as HANDLE);
        }
        let ui_events = ui.as_weak();
        let session = attach_media(hwnd, move |event| {
            let ui = &ui_events;
            match event {
                MediaControlEvent::Play => post(ui, "system-play", 0),
                MediaControlEvent::Pause | MediaControlEvent::Stop => post(ui, "system-pause", 0),
                MediaControlEvent::Toggle => post(ui, "system-toggle", 0),
                MediaControlEvent::Next => post(ui, "system-skip", 1),
                MediaControlEvent::Previous => post(ui, "system-skip", -1),
                MediaControlEvent::SetPosition(pos) => post(
                    ui,
                    "system-seek",
                    pos.0.as_millis().min(i32::MAX as u128) as i32,
                ),
                _ => {}
            }
        });
        let media_error = session.as_ref().err().map(ToString::to_string);
        let tray_ui = ui.as_weak();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                post(&tray_ui, "show", 0);
            }
        }));
        let menu_ui = ui.as_weak();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| match event.id.0.as_str() {
            "toggle" => post(&menu_ui, "system-toggle", 0),
            "prev" => post(&menu_ui, "system-skip", -1),
            "next" => post(&menu_ui, "system-skip", 1),
            "show" => post(&menu_ui, "show", 0),
            "quit" => post(&menu_ui, "quit", 0),
            _ => {}
        }));
        Ok(Self {
            hwnd,
            _callback: weak,
            tray: None,
            media: session.ok(),
            media_error,
        })
    }
    pub fn set_tray(&mut self, enabled: bool) -> Result<()> {
        if enabled == self.tray.is_some() {
            return Ok(());
        }
        if !enabled {
            self.tray.take();
            return Ok(());
        }
        let menu = Menu::new();
        for (key, label) in [
            ("toggle", "播放 / 暂停"),
            ("prev", "上一首"),
            ("next", "下一首"),
            ("show", "显示主窗口"),
            ("quit", "退出"),
        ] {
            menu.append(&MenuItem::with_id(key, label, true, None))?;
        }
        let pixels = image::load_from_memory(include_bytes!("../../../ui/shared/weiwan.png"))?
            .thumbnail(32, 32)
            .into_rgba8()
            .into_raw();
        self.tray = Some(
            TrayIconBuilder::new()
                .with_icon(Icon::from_rgba(pixels, 32, 32)?)
                .with_tooltip("未完")
                .with_menu(Box::new(menu))
                .build()?,
        );
        Ok(())
    }
    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 }
    }
    pub fn hide(&self) -> bool {
        if self.tray.is_none() {
            return false;
        }
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
        true
    }
    pub fn show(&self) {
        unsafe {
            ShowWindow(
                self.hwnd,
                if IsIconic(self.hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(self.hwnd);
        }
    }
    pub fn placement(&self) -> Option<Placement> {
        let mut p = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if unsafe { GetWindowPlacement(self.hwnd, &mut p) } == 0 {
            return None;
        }
        let r = p.rcNormalPosition;
        Some(Placement {
            left: r.left,
            right: r.right,
            top: r.top,
            bottom: r.bottom,
            maximized: p.showCmd == SW_SHOWMAXIMIZED as u32,
        })
    }
    pub fn restore(&self, p: Placement) {
        let mut rect = RECT {
            left: p.left,
            top: p.top,
            right: p.right,
            bottom: p.bottom,
        };
        unsafe {
            if MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_null() {
                let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
                rect.left = (GetSystemMetrics(SM_CXSCREEN) - w).max(0) / 2;
                rect.top = (GetSystemMetrics(SM_CYSCREEN) - h).max(0) / 2;
                rect.right = rect.left + w;
                rect.bottom = rect.top + h;
            }
            let placement = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                rcNormalPosition: rect,
                showCmd: if p.maximized {
                    SW_SHOWMAXIMIZED
                } else {
                    SW_SHOWNORMAL
                } as u32,
                ..Default::default()
            };
            SetWindowPlacement(self.hwnd, &placement);
        }
    }
    pub fn metadata(
        &mut self,
        file: &weiwan_library::TrackFile,
        cover: Option<&Path>,
    ) -> Result<()> {
        if let Some(media) = &mut self.media {
            let cover = cover
                .filter(|p| p.is_file())
                .map(|p| format!("file://{}", p.display()));
            media
                .set_metadata(MediaMetadata {
                    title: Some(&file.title),
                    artist: Some(&file.artist),
                    album: Some(&file.album),
                    duration: file.duration_ms.map(Duration::from_millis),
                    cover_url: cover.as_deref(),
                })
                .context("SMTC metadata")?;
        }
        Ok(())
    }
    pub fn playback(&mut self, playing: bool, ms: u64, stopped: bool) {
        if let Some(media) = &mut self.media {
            let progress = Some(MediaPosition(Duration::from_millis(ms)));
            let _ = media.set_playback(if stopped {
                MediaPlayback::Stopped
            } else if playing {
                MediaPlayback::Playing { progress }
            } else {
                MediaPlayback::Paused { progress }
            });
        }
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        unsafe {
            RemoveWindowSubclass(self.hwnd, Some(window_proc), 1);
            RemovePropW(self.hwnd, wide(PROPERTY).as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{
        Media::{
            Control::GlobalSystemMediaTransportControlsSessionManager, MediaPlaybackStatus,
            SystemMediaTransportControls,
        },
        Win32::System::WinRT::{
            ISystemMediaTransportControlsInterop, RO_INIT_MULTITHREADED, RoInitialize,
            RoUninitialize,
        },
    };
    #[test]
    #[ignore = "uses the local Windows media broker; the test window stays invisible"]
    fn hidden_window_system_media_controls() -> Result<()> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                wide("STATIC").as_ptr(),
                wide("Weiwan media integration").as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        ensure!(!hwnd.is_null(), "test HWND unavailable");
        struct Guard(HWND);
        impl Drop for Guard {
            fn drop(&mut self) {
                unsafe {
                    DestroyWindow(self.0);
                    RoUninitialize();
                }
            }
        }
        let _guard = Guard(hwnd);
        let (tx, rx) = std::sync::mpsc::channel();
        let media = attach_media(hwnd, move |e| {
            let _ = tx.send(e);
        })?;
        let mut native = Native {
            hwnd,
            _callback: Box::default(),
            media: Some(media),
            media_error: None,
            tray: None,
        };
        let file = weiwan_library::TrackFile {
            title: "Weiwan SMTC 验收".into(),
            album: "Windows".into(),
            artist: "Weiwan".into(),
            duration_ms: Some(35000),
            ..Default::default()
        };
        native.metadata(&file, None)?;
        native.playback(true, 1000, false);
        let interop: ISystemMediaTransportControlsInterop =
            windows::core::factory::<SystemMediaTransportControls, _>()?;
        let actual: SystemMediaTransportControls =
            unsafe { interop.GetForWindow(windows::Win32::Foundation::HWND(hwnd))? };
        ensure!(
            actual.IsEnabled()?
                && actual.IsPlayEnabled()?
                && actual.IsNextEnabled()?
                && actual.IsPreviousEnabled()?
        );
        ensure!(actual.PlaybackStatus()? == MediaPlaybackStatus::Playing);
        let music = actual.DisplayUpdater()?.MusicProperties()?;
        ensure!(
            music.Title()? == file.title.as_str()
                && music.Artist()? == file.artist.as_str()
                && music.AlbumTitle()? == file.album.as_str()
        );
        let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.get()?;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut remote = false;
        while std::time::Instant::now() < deadline {
            let session = manager.GetSessions()?.into_iter().find(|s| {
                s.TryGetMediaPropertiesAsync()
                    .and_then(|op| op.get())
                    .and_then(|p| p.Title())
                    .is_ok_and(|s| s == file.title.as_str())
            });
            if let Some(session) = session {
                ensure!(session.TrySkipNextAsync()?.get()?);
                ensure!(matches!(
                    rx.recv_timeout(Duration::from_secs(3))?,
                    MediaControlEvent::Next
                ));
                remote = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        native.playback(false, 1200, false);
        ensure!(actual.PlaybackStatus()? == MediaPlaybackStatus::Paused);
        ensure!(unsafe { IsWindowVisible(hwnd) } == 0);
        println!(
            "WinRT read-back: metadata, buttons, playing, paused; global broker command round trip={remote}"
        );
        Ok(())
    }
}
