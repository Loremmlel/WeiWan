#![cfg(windows)]
use anyhow::{Context, Result, anyhow, ensure};
use std::{
    ffi::OsStr,
    fs,
    mem::size_of,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
    ptr, thread,
    time::{Duration, Instant},
};
use weiwan_domain::Queue;
use weiwan_persistence::Store;
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as Sessions,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::{
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        UI::Accessibility::*,
    },
};
use windows_sys::Win32::{
    Foundation::*,
    System::{ProcessStatus::*, StationsAndDesktops::*, Threading::*},
    UI::WindowsAndMessaging::*,
};

static SHELL_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}
fn poll<T>(label: &str, mut f: impl FnMut() -> Option<T>) -> Result<T> {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if let Some(value) = f() {
            return Ok(value);
        }
        ensure!(Instant::now() < deadline, "timed out: {label}");
        thread::sleep(Duration::from_millis(40));
    }
}
struct Desktop {
    handle: HDESK,
    previous: HDESK,
    name: Vec<u16>,
}
impl Desktop {
    fn new() -> Result<Self> {
        let name = wide(OsStr::new(&format!(
            "Weiwan-M1-test-{}",
            std::process::id()
        )));
        unsafe {
            let previous = GetThreadDesktop(GetCurrentThreadId());
            let handle = CreateDesktopW(
                name.as_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                GENERIC_ALL,
                ptr::null(),
            );
            ensure!(
                !handle.is_null(),
                "CreateDesktop: {}",
                std::io::Error::last_os_error()
            );
            if SetThreadDesktop(handle) == 0 {
                CloseDesktop(handle);
                anyhow::bail!("private desktop unavailable");
            }
            Ok(Self {
                handle,
                previous,
                name,
            })
        }
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        unsafe {
            SetThreadDesktop(self.previous);
            CloseDesktop(self.handle);
        }
    }
}
struct Child(HANDLE);
impl Child {
    fn start(exe: &Path, desktop: &Desktop) -> Result<Self> {
        let log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(exe.with_extension("stderr"))?;
        let output = log.as_raw_handle();
        unsafe {
            SetHandleInformation(output, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
        }
        let exe = wide(exe.as_os_str());
        let mut name = desktop.name.clone();
        let info = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: name.as_mut_ptr(),
            dwFlags: STARTF_USESTDHANDLES,
            hStdOutput: output,
            hStdError: output,
            ..Default::default()
        };
        let mut child = PROCESS_INFORMATION::default();
        unsafe {
            ensure!(
                CreateProcessW(
                    exe.as_ptr(),
                    ptr::null_mut(),
                    ptr::null(),
                    ptr::null(),
                    1,
                    CREATE_NO_WINDOW,
                    ptr::null(),
                    ptr::null(),
                    &info,
                    &mut child
                ) != 0,
                "CreateProcess: {}",
                std::io::Error::last_os_error()
            );
            CloseHandle(child.hThread);
        }
        Ok(Self(child.hProcess))
    }
    fn wait(&self) -> Result<()> {
        let mut code = 1;
        unsafe {
            ensure!(
                WaitForSingleObject(self.0, 8000) == WAIT_OBJECT_0
                    && GetExitCodeProcess(self.0, &mut code) != 0
                    && code == 0,
                "application did not exit cleanly ({code})"
            );
        }
        Ok(())
    }
    fn memory(&self) -> usize {
        let mut m = PROCESS_MEMORY_COUNTERS::default();
        unsafe {
            GetProcessMemoryInfo(self.0, &mut m, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
        }
        m.WorkingSetSize
    }
    fn cpu(&self) -> u64 {
        let (mut start, mut end, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        unsafe {
            GetProcessTimes(self.0, &mut start, &mut end, &mut kernel, &mut user);
        }
        let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
        ticks(kernel) + ticks(user)
    }
}
impl Drop for Child {
    fn drop(&mut self) {
        unsafe {
            if WaitForSingleObject(self.0, 0) != WAIT_OBJECT_0 {
                TerminateProcess(self.0, 1);
                WaitForSingleObject(self.0, 5000);
            }
            CloseHandle(self.0);
        }
    }
}
unsafe extern "system" fn find_window(hwnd: HWND, result: LPARAM) -> i32 {
    if !unsafe { GetPropW(hwnd, wide(OsStr::new("Weiwan.Player.Window")).as_ptr()) }.is_null() {
        unsafe { *(result as *mut HWND) = hwnd };
        return 0;
    }
    1
}
fn window(desktop: &Desktop) -> Option<HWND> {
    let mut hwnd: HWND = ptr::null_mut();
    unsafe {
        EnumDesktopWindows(
            desktop.handle,
            Some(find_window),
            &mut hwnd as *mut HWND as LPARAM,
        );
    }
    (!hwnd.is_null()).then_some(hwnd)
}
fn find_accessible(
    walker: &IUIAutomationTreeWalker,
    node: &IUIAutomationElement,
    name: &str,
) -> Option<IUIAutomationElement> {
    find_element(walker, node, &|e| unsafe {
        e.CurrentName().is_ok_and(|s| s == name)
    })
}
fn find_element(
    walker: &IUIAutomationTreeWalker,
    node: &IUIAutomationElement,
    matches: &impl Fn(&IUIAutomationElement) -> bool,
) -> Option<IUIAutomationElement> {
    unsafe {
        if matches(node) {
            return Some(node.clone());
        }
        let mut child = walker.GetFirstChildElement(node).ok();
        while let Some(item) = child {
            if let Some(hit) = find_element(walker, &item, matches) {
                return Some(hit);
            }
            child = walker.GetNextSiblingElement(&item).ok();
        }
    }
    None
}
fn stage_portable(target: &Path) -> Result<std::path::PathBuf> {
    let exe = target.join("Weiwan.exe");
    if let Some(source) = std::env::var_os("WEIWAN_TEST_PORTABLE_DIR") {
        let source = Path::new(&source);
        for name in ["Weiwan.exe", "vcruntime140.dll", "weiwan.portable"] {
            fs::copy(source.join(name), target.join(name))?;
        }
    } else {
        fs::copy(env!("CARGO_BIN_EXE_Weiwan"), &exe)?;
        fs::write(target.join("weiwan.portable"), "")?;
    }
    Ok(exe)
}
mod support;
use support::wave;

#[test]
#[ignore = "Release acceptance: launches the portable executable on an isolated desktop with WASAPI, SMTC and UI Automation"]
fn native_portable_shell_and_media() -> Result<()> {
    let _serial = SHELL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let mutex = OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            0,
            wide(OsStr::new("Local\\Weiwan.Player")).as_ptr(),
        );
        if !mutex.is_null() {
            CloseHandle(mutex);
            anyhow::bail!("a Weiwan instance is already running");
        }
    }
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("音乐");
    fs::create_dir(&root)?;
    let exe = stage_portable(temp.path())?;
    for i in 0..1000 {
        let album = format!("Album {i:04}");
        let folder = root.join(&album);
        fs::create_dir(&folder)?;
        let short = wave(80, &album);
        for j in 0..10 {
            if i == 0 && j < 2 {
                fs::write(
                    folder.join(format!("Weiwan-验收-{j}.wav")),
                    wave(8000 * 35, &album),
                )?;
            } else {
                fs::write(folder.join(format!("夜空-{j}.wav")), &short)?;
            }
        }
    }
    fs::write(
        root.join("Album 0000").join("Weiwan-验收-0.lrc"),
        "[00:00]起句\n[00:05]换行\n[00:09]末句",
    )?;
    let data = temp.path().join("data");
    let path = data.join("library.sqlite3");
    let mut db = Store::open(&path, &root)?;
    ensure!(db.scan(|| true, |_| {})?.added == 10000, "native corpus");
    let mut songs: Vec<_> = db
        .records()?
        .into_iter()
        .filter(|r| r.file.title.starts_with("Weiwan-"))
        .collect();
    songs.sort_by_key(|r| r.file.title.clone());
    let mut queue = Queue::default();
    queue.replace(
        &songs.iter().map(|r| r.id).collect::<Vec<_>>(),
        0,
        false,
        "测试".into(),
    );
    db.set("playback", &serde_json::json!({"queue":queue,"ms":1000}))?;
    db.set(
        "preferences",
        &serde_json::json!({"startup":false,"monitor":false}),
    )?;
    db.set("volume", &serde_json::json!({"value":0.0,"previous":1.0}))?;
    drop(db);
    let desktop = Desktop::new()?;
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                RoUninitialize();
            }
        }
    }
    let _com = Com;
    let started = Instant::now();
    let child = Child::start(&exe, &desktop)?;
    let hwnd = poll("native window", || window(&desktop)).with_context(|| {
        let mut code = 0;
        unsafe {
            GetExitCodeProcess(child.0, &mut code);
        }
        format!(
            "process status={code}, diagnostic={:?}, stderr={:?}",
            fs::read_to_string(data.join("diagnostic.log")),
            fs::read_to_string(exe.with_extension("stderr"))
        )
    })?;
    let window_ms = started.elapsed().as_millis();
    let uia: IUIAutomation2 =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)? };
    // The automation client targets the private desktop without activating its controls.
    unsafe {
        uia.SetAutoSetFocus(false)?;
    }
    let page = unsafe { uia.ElementFromHandle(windows::Win32::Foundation::HWND(hwnd))? };
    let walker = unsafe { uia.ControlViewWalker()? };
    poll("restored track accessible", || {
        find_accessible(&walker, &page, "Weiwan-验收-0")
    })?;
    let loaded = started.elapsed();
    let button = poll("restored paused play control", || {
        find_accessible(&walker, &page, "播放")
    })?;
    let cpu = child.cpu();
    let start = Instant::now();
    thread::sleep(Duration::from_secs(3));
    println!(
        "10k native: window={window_ms} ms, accessible catalog={:.0} ms, idle working set={:.2} MiB, idle machine CPU={:.3}%",
        loaded.as_secs_f64() * 1000.,
        child.memory() as f64 / 1048576.,
        (child.cpu() - cpu) as f64 / 10000000. / start.elapsed().as_secs_f64() * 100.
            / thread::available_parallelism()?.get() as f64
    );
    let search = poll("search input", || {
        find_element(&walker, &page, &|e| unsafe {
            e.CurrentControlType()
                .is_ok_and(|v| v == UIA_EditControlTypeId)
                && e.CurrentName().is_ok_and(|v| v == "搜索")
        })
    })?;
    let value: IUIAutomationValuePattern = unsafe {
        search
            .GetCurrentPatternAs(UIA_ValuePatternId)
            .context("editable search Value pattern")?
    };
    unsafe {
        value.SetValue(&windows::core::BSTR::from("夜空-1"))?;
    }
    let mut first = poll("initial search result", || {
        find_accessible(&walker, &page, "夜空-1")
    })?;
    let mut times = vec![];
    let mut set_times = vec![];
    for term in ["夜空-2", "夜空-7", "夜空-5", "夜空-4"]
        .into_iter()
        .cycle()
        .take(24)
    {
        let condition = unsafe {
            uia.CreatePropertyCondition(
                UIA_NamePropertyId,
                &windows::Win32::System::Variant::VARIANT::from(term),
            )?
        };
        let start = Instant::now();
        unsafe {
            value.SetValue(&windows::core::BSTR::from(term))?;
        }
        set_times.push(start.elapsed().as_secs_f64() * 1000.);
        // Observe the same visible result node across queries. Searching the whole
        // accessibility tree while the previous result is still present measures a tree walk.
        poll("debounced search result", || {
            match unsafe { first.CurrentName() } {
                Ok(name) => (name == term).then_some(()),
                Err(_) => {
                    first = unsafe { page.FindFirst(TreeScope_Descendants, &condition) }.ok()?;
                    Some(())
                }
            }
        })?;
        times.push(start.elapsed().as_secs_f64() * 1000.);
    }
    set_times.sort_by(f64::total_cmp);
    println!("UIA SetValue p95={:.2} ms", set_times[22]);
    times.sort_by(f64::total_cmp);
    println!(
        "native search input-to-accessible-result incl. 150 ms debounce, trials=24 p95={:.2} ms",
        times[22]
    );
    unsafe {
        value.SetValue(&windows::core::BSTR::new())?;
    }
    let invoke: IUIAutomationInvokePattern =
        unsafe { button.GetCurrentPatternAs(UIA_InvokePatternId)? };
    unsafe {
        invoke.Invoke()?;
    }
    poll("first playback", || find_accessible(&walker, &page, "暂停"))?;
    let manager = Sessions::RequestAsync()?.get()?;
    let session = manager.GetSessions()?.into_iter().find(|s| {
        s.TryGetMediaPropertiesAsync()
            .and_then(|op| op.get())
            .and_then(|p| p.Title())
            .is_ok_and(|t| t == "Weiwan-验收-0")
    });
    let invoke = |name: &str| -> Result<()> {
        let e = poll(name, || find_accessible(&walker, &page, name))?;
        let p: IUIAutomationInvokePattern = unsafe { e.GetCurrentPatternAs(UIA_InvokePatternId)? };
        unsafe {
            p.Invoke()?;
        }
        Ok(())
    };
    invoke("正在播放")?;
    poll("initial active lyric", || {
        find_accessible(&walker, &page, "当前歌词：起句")
    })?;
    unsafe {
        ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE);
    }
    poll("taskbar minimize", || {
        (unsafe { IsIconic(hwnd) } != 0).then_some(())
    })?;
    thread::sleep(Duration::from_secs(5));
    unsafe {
        ShowWindowAsync(hwnd, SW_RESTORE);
    }
    poll("lyric clock after taskbar restore", || {
        find_accessible(&walker, &page, "当前歌词：换行")
            .or_else(|| find_accessible(&walker, &page, "当前歌词：末句"))
    })?;
    poll("restored timer reaches last lyric", || {
        find_accessible(&walker, &page, "当前歌词：末句")
    })?;
    invoke("返回")?;
    unsafe {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    poll("close hides to tray", || {
        (unsafe { IsWindowVisible(hwnd) } == 0).then_some(())
    })?;
    if let Some(s) = &session {
        ensure!(
            s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing,
            "hiding stopped playback"
        );
        ensure!(s.TrySkipNextAsync()?.get()?, "SMTC next");
    }
    let second = Child::start(&exe, &desktop)?;
    second.wait()?;
    poll("second launch restores hidden window", || {
        (unsafe { IsWindowVisible(hwnd) } != 0).then_some(())
    })?;
    poll("playback survived hide", || {
        find_accessible(&walker, &page, "暂停")
    })?;
    if session.is_none() {
        invoke("下一首")?;
    }
    poll("next track", || {
        let mut t = [0u16; 128];
        let size = unsafe { GetWindowTextW(hwnd, t.as_mut_ptr(), 128) };
        String::from_utf16_lossy(&t[..size as usize])
            .contains("Weiwan-验收-1")
            .then_some(())
    })?;
    println!(
        "native playback working set={:.2} MiB; private desktop global media session={}",
        child.memory() as f64 / 1048576.,
        session.is_some()
    );
    unsafe {
        PostMessageW(hwnd, WM_POWERBROADCAST, 4, 0);
    }
    poll("suspend pauses", || find_accessible(&walker, &page, "播放"))?;
    if let Some(s) = &session {
        ensure!(s.TryPlayAsync()?.get()?, "SMTC resume");
        poll("resume", || find_accessible(&walker, &page, "暂停"))?;
        ensure!(s.TryPauseAsync()?.get()?, "SMTC pause");
        poll("pause", || find_accessible(&walker, &page, "播放"))?;
    }
    for name in ["设置", "隐藏到托盘并继续播放"] {
        let e = poll(name, || find_accessible(&walker, &page, name))?;
        let invoke: IUIAutomationInvokePattern =
            unsafe { e.GetCurrentPatternAs(UIA_InvokePatternId) }
                .with_context(|| format!("{name} Invoke pattern"))?;
        unsafe {
            invoke.Invoke()?;
        }
    }
    poll("close preference committed", || {
        Store::open(&path, &root)
            .ok()?
            .get::<serde_json::Value>("preferences")
            .ok()??
            .get("tray")?
            .as_bool()?
            .eq(&false)
            .then_some(())
    })?;
    unsafe {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    child.wait()?;
    ensure!(
        fs::read_to_string(data.join("diagnostic.log"))
            .context("portable diagnostic")?
            .contains("SMTC attached"),
        "media integration missing"
    );
    let restored = Store::open(&path, &root)?
        .get::<serde_json::Value>("playback")?
        .ok_or_else(|| anyhow!("lost snapshot"))?;
    ensure!(
        restored["queue"]["cursor"] == 1,
        "system commands did not reach persistent queue"
    );
    Ok(())
}

#[test]
#[ignore = "Short portable playback check: cycles silent WAV and FLAC on a private desktop"]
fn hidden_portable_mixed_queue_soak() -> Result<()> {
    let _serial = SHELL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let mutex = OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            0,
            wide(OsStr::new("Local\\Weiwan.Player")).as_ptr(),
        );
        if !mutex.is_null() {
            CloseHandle(mutex);
            anyhow::bail!("a Weiwan instance is already running");
        }
    }
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("音乐");
    fs::create_dir(&root)?;
    let exe = stage_portable(temp.path())?;
    fs::write(root.join("一.wav"), wave(8000 * 4, "Album"))?;
    fs::write(
        root.join("二.flac"),
        include_bytes!("../../../tests/fixtures/audio/silence-44100.flac"),
    )?;
    let data = temp.path().join("data");
    let path = data.join("library.sqlite3");
    let mut db = Store::open(&path, &root)?;
    db.scan(|| true, |_| {})?;
    let tracks: Vec<_> = db.records()?.iter().map(|r| r.id).collect();
    ensure!(tracks.len() == 2);
    let mut queue = Queue::default();
    queue.replace(&tracks, 0, false, "M1".into());
    queue.repeat = weiwan_domain::Repeat::All;
    db.set("playback", &serde_json::json!({"queue":queue,"ms":0}))?;
    db.set(
        "preferences",
        &serde_json::json!({"startup":false,"monitor":false}),
    )?;
    db.set("volume", &serde_json::json!({"value":0.0,"previous":1.0}))?;
    drop(db);
    let desktop = Desktop::new()?;
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                RoUninitialize();
            }
        }
    }
    let _com = Com;
    let child = Child::start(&exe, &desktop)?;
    let hwnd = poll("native window", || window(&desktop))?;
    let uia: IUIAutomation2 =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)? };
    // The automation client targets the private desktop without activating its controls.
    unsafe {
        uia.SetAutoSetFocus(false)?;
    }
    let page = unsafe { uia.ElementFromHandle(windows::Win32::Foundation::HWND(hwnd))? };
    let walker = unsafe { uia.ControlViewWalker()? };
    let invoke = |name: &str| -> Result<()> {
        let e = poll(name, || find_accessible(&walker, &page, name))?;
        unsafe {
            e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?
                .Invoke()?;
        }
        Ok(())
    };
    poll("loaded", || find_accessible(&walker, &page, "一"))?;
    invoke("播放")?;
    poll("playing", || find_accessible(&walker, &page, "暂停"))?;
    unsafe {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    poll("background", || {
        (unsafe { IsWindowVisible(hwnd) } == 0).then_some(())
    })?;
    let reader =
        rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let start = Instant::now();
    let cpu = child.cpu();
    let mut memory = vec![];
    let mut previous = 0;
    for _ in 0..3 {
        thread::sleep(Duration::from_secs(6));
        ensure!(
            unsafe { WaitForSingleObject(child.0, 0) } == WAIT_TIMEOUT,
            "player exited"
        );
        let count: i64 = reader.query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))?;
        ensure!(count > previous, "queue did not advance ({count})");
        previous = count;
        memory.push(child.memory());
        println!(
            "t={:.0}s history={count} working_set={:.2}MiB",
            start.elapsed().as_secs_f64(),
            child.memory() as f64 / 1048576.
        );
    }
    let played: i64 = reader.query_row("SELECT COUNT(DISTINCT track) FROM history", [], |r| {
        r.get(0)
    })?;
    ensure!(played == 2, "expected playback of both WAV and FLAC");
    println!(
        "mixed queue {:.1}s, events={previous}, working set min/max={:.2}/{:.2}MiB, machine CPU={:.3}%",
        start.elapsed().as_secs_f64(),
        *memory.iter().min().unwrap() as f64 / 1048576.,
        *memory.iter().max().unwrap() as f64 / 1048576.,
        (child.cpu() - cpu) as f64 / 10000000. / start.elapsed().as_secs_f64() * 100.
            / thread::available_parallelism()?.get() as f64
    );
    Child::start(&exe, &desktop)?.wait()?;
    poll("restored", || {
        (unsafe { IsWindowVisible(hwnd) } != 0).then_some(())
    })?;
    invoke("暂停")?;
    invoke("设置")?;
    invoke("隐藏到托盘并继续播放")?;
    poll("exit selected", || {
        Store::open(&path, &root)
            .ok()?
            .get::<serde_json::Value>("preferences")
            .ok()??
            .get("tray")?
            .as_bool()?
            .eq(&false)
            .then_some(())
    })?;
    unsafe {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    child.wait()?;
    Ok(())
}
