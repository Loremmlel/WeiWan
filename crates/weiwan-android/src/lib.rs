#![cfg(target_os = "android")]

mod logic;

use std::cell::RefCell;
use std::io::Read;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

use jni::objects::{JObject, JString, JValue};
use jni::sys::{jboolean, jfloat, jint, jlong, jstring};
use jni::{JNIEnv, JavaVM};
use logic::{first_lyric_line, mirror_range};
use serde::Serialize;
use slint::android::{AndroidApp, android_activity::AndroidAppWaker};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

slint::include_modules!();

#[derive(Serialize)]
struct Song {
    path: String,
    title: String,
    artist: String,
    lrc: Option<String>,
    cover: Option<String>,
}

#[derive(Default)]
struct Core {
    library: Arc<Vec<Song>>,
    queue: Arc<Vec<Song>>,
    queue_len: usize,
    queue_version: u32,
    library_version: u64,
    current: Option<usize>,
    lyric_line: String,
    playing: bool,
    playback_error: bool,
    scan_error: bool,
    scanning: bool,
    scanned: bool,
    permitted: bool,
    dark: bool,
    font_scale: f32,
    back: bool,
    dirty: bool,
    visible: bool,
    waker: Option<Arc<AndroidAppWaker>>,
}

impl Core {
    fn changed(&mut self) {
        self.dirty = true;
        if self.visible
            && let Some(waker) = &self.waker
        {
            waker.wake();
        }
    }
}

fn core() -> &'static Mutex<Core> {
    static CORE: OnceLock<Mutex<Core>> = OnceLock::new();
    CORE.get_or_init(Mutex::default)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_visible(
    _: JNIEnv,
    _: JObject,
    visible: jboolean,
) {
    let mut state = core().lock().unwrap();
    state.visible = visible != 0;
    state.changed();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_state(
    _: JNIEnv,
    _: JObject,
    permitted: jboolean,
    dark: jboolean,
    scale: jfloat,
) -> jboolean {
    let mut state = core().lock().unwrap();
    state.permitted = permitted != 0;
    state.dark = dark != 0;
    state.font_scale = scale;
    if !state.permitted {
        state.scanned = false;
        state.library = Arc::default();
        state.library_version += 1;
    }
    state.changed();
    (!state.scanned && !state.scanning && state.permitted).into()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_scan(
    mut env: JNIEnv,
    _: JObject,
    storage: JString,
) {
    let storage: String = match env.get_string(&storage) {
        Ok(s) => s.into(),
        Err(_) => return,
    };
    {
        let mut state = core().lock().unwrap();
        if state.scanning || !state.permitted {
            return;
        }
        state.scanning = true;
        state.changed();
    }
    let mut songs = Vec::new();
    let mut error = false;
    for name in ["Music", "音乐"] {
        let dir = Path::new(&storage).join(name);
        if !dir.exists() {
            continue;
        }
        match weiwan_library::scan(&dir) {
            Ok(files) => songs.extend(files.into_iter().map(|file| Song {
                path: file.path.to_string_lossy().into_owned(),
                title: file.title,
                artist: file.artist,
                lrc: file.lrc.map(|p| p.to_string_lossy().into_owned()),
                cover: file.cover.map(|p| p.to_string_lossy().into_owned()),
            })),
            Err(_) => error = true,
        }
    }
    let mut state = core().lock().unwrap();
    state.scanning = false;
    if state.permitted {
        state.library = Arc::new(songs);
        state.library_version += 1;
        state.scan_error = error;
        state.scanned = true;
    }
    state.changed();
}

// A service-local JNI call transfers the mirror without sending file paths over Binder.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_mirror(
    env: JNIEnv,
    _: JObject,
    stress_size: jint,
    center: jint,
    full: jboolean,
    library_version: jlong,
) -> jstring {
    let (songs, version) = {
        let state = core().lock().unwrap();
        if !state.permitted
            || library_version != state.library_version as i64
            || center < 0
            || center as usize >= state.library.len()
        {
            return std::ptr::null_mut();
        }
        (state.library.clone(), state.queue_version.wrapping_add(1))
    };
    let total = if stress_size == 10000 {
        10000
    } else {
        songs.len()
    };
    encode_window(env, &songs, version as i64, total, center, full != 0)
}

// Publish only after the service has accepted this selection on the player thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_activate(
    _: JNIEnv,
    _: JObject,
    library_version: jlong,
    version: jlong,
    total: jint,
) -> jboolean {
    let mut state = core().lock().unwrap();
    if !state.permitted
        || library_version != state.library_version as i64
        || version != state.queue_version.wrapping_add(1) as i64
    {
        return 0;
    }
    state.queue = state.library.clone();
    state.queue_len = total as usize;
    state.queue_version = version as u32;
    state.current = None;
    state.lyric_line.clear();
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_window(
    env: JNIEnv,
    _: JObject,
    version: jlong,
    center: jint,
) -> jstring {
    let (songs, total) = {
        let state = core().lock().unwrap();
        if state.queue_version as i64 != version {
            return std::ptr::null_mut();
        }
        (state.queue.clone(), state.queue_len)
    };
    encode_window(env, &songs, version, total, center, false)
}

fn encode_window(
    env: JNIEnv,
    songs: &[Song],
    version: i64,
    total: usize,
    center: i32,
    full: bool,
) -> jstring {
    let range = mirror_range(total, center.max(0) as usize, full);
    #[derive(Serialize)]
    struct Mirror<'a> {
        version: i64,
        total: usize,
        start: usize,
        songs: Vec<&'a Song>,
    }
    let json = serde_json::to_string(&Mirror {
        version,
        total,
        start: range.start,
        songs: range.map(|index| &songs[index % songs.len()]).collect(),
    })
    .unwrap();
    env.new_string(json)
        .map(JString::into_raw)
        .unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_playback(
    _: JNIEnv,
    _: JObject,
    version: jlong,
    index: jint,
    playing: jboolean,
    error: jboolean,
) {
    let mut state = core().lock().unwrap();
    if state.queue_version as i64 != version {
        return;
    }
    let current = usize::try_from(index).ok().filter(|&i| i < state.queue_len);
    if current != state.current {
        state.lyric_line.clear();
    }
    state.current = current;
    state.playing = playing != 0;
    state.playback_error = error != 0;
    state.changed();
}

// Executed on the service worker, including transitions with no Activity attached.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_loadSidecars(
    _: JNIEnv,
    _: JObject,
    version: jlong,
    index: jint,
    probe: jboolean,
) {
    let songs = {
        let state = core().lock().unwrap();
        if version != state.queue_version as i64 || index < 0 || index as usize >= state.queue_len {
            return;
        }
        state.queue.clone()
    };
    let song = &songs[index as usize % songs.len()];
    let mut text = Vec::new();
    let lrc_read = song.lrc.as_ref().and_then(|path| {
        std::fs::File::open(path)
            .ok()?
            .take(8192)
            .read_to_end(&mut text)
            .ok()
    });
    if probe != 0 {
        let cover_read = song.cover.as_ref().and_then(|path| {
            let mut magic = [0_u8; 8];
            std::fs::File::open(path)
                .ok()?
                .read_exact(&mut magic)
                .ok()?;
            Some(magic.starts_with(&[0xff, 0xd8]) || magic.starts_with(b"\x89PNG"))
        });
        eprintln!("WeiwanM0 sidecar lrcBytes={lrc_read:?} coverSignature={cover_read:?}");
    }
    let lyric = String::from_utf8_lossy(&text);
    let line = first_lyric_line(&lyric);
    let mut state = core().lock().unwrap();
    if version == state.queue_version as i64 && state.current == Some(index as usize) {
        state.lyric_line = line.to_owned();
        state.changed();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_back(_: JNIEnv, _: JObject) {
    let mut state = core().lock().unwrap();
    state.back = true;
    state.changed();
}

fn dispatch(app: &AndroidApp, name: &str, index: i32, version: u64) -> jni::errors::Result<()> {
    // AndroidApp owns the VM and the Activity reference for this native entry point.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast())? };
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    env.with_local_frame(8, |env| {
        let command = env.new_string(name)?;
        env.call_method(
            &activity,
            "command",
            "(Ljava/lang/String;IJ)V",
            &[
                JValue::Object(&command),
                JValue::Int(index),
                JValue::Long(version as i64),
            ],
        )?;
        Ok(())
    })
}

fn filter(ui: &MobileProbe, indices: &RefCell<(u64, Vec<usize>)>, songs: &[Song], version: u64) {
    let query = ui.get_query().trim().to_lowercase();
    let matching: Vec<_> = songs
        .iter()
        .enumerate()
        .filter(|(_, song)| {
            query.is_empty()
                || song.title.to_lowercase().contains(&query)
                || song.artist.to_lowercase().contains(&query)
        })
        .collect();
    indices.replace((version, matching.iter().map(|(n, _)| *n).collect()));
    let titles = matching
        .iter()
        .map(|(_, s)| SharedString::from(s.title.as_str()))
        .collect::<Vec<_>>();
    ui.set_titles(ModelRc::new(VecModel::from(titles)));
}

fn configure_system_cjk_fallbacks() {
    use slint::fontique_012::{
        fontique::{GenericFamily, Script},
        shared_collection,
    };

    // Older Android fonts.xml entries name a TTC file and index, without the
    // postScriptName fontique uses to connect those faces to fallback scripts.
    let mut collection = shared_collection();
    let default_sans = collection.generic_families(GenericFamily::SansSerif).next();
    for (script, name) in [
        (*b"Hani", "Noto Sans CJK SC"),
        (*b"Hira", "Noto Sans CJK JP"),
        (*b"Kana", "Noto Sans CJK JP"),
    ] {
        let script = Script::from_bytes(script);
        let existing = collection.fallback_families(script).next();
        if (existing.is_none() || existing == default_sans)
            && let Some(face) = collection.family_id(name)
        {
            collection.set_fallbacks(script, std::iter::once(face));
        }
    }
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let ui_ref = Rc::new(RefCell::new(None::<slint::Weak<MobileProbe>>));
    let indices = Rc::new(RefCell::new((u64::MAX, Vec::new())));
    let waker = Arc::new(app.create_waker());
    let refresh = {
        let ui_ref = ui_ref.clone();
        let indices = indices.clone();
        let waker = waker.clone();
        move || {
            let Some(ui) = ui_ref.borrow().as_ref().and_then(slint::Weak::upgrade) else {
                return;
            };
            let mut state = core().lock().unwrap();
            if !state.visible
                || !state
                    .waker
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(active, &waker))
                || !std::mem::take(&mut state.dirty)
            {
                return;
            }
            let back = std::mem::take(&mut state.back);
            let library = (indices.borrow().0 != state.library_version)
                .then(|| (state.library.clone(), state.library_version));
            ui.set_permitted(state.permitted);
            ui.set_scanning(state.scanning);
            ui.set_scan_error(state.scan_error);
            ui.set_playback_error(state.playback_error);
            ui.set_playing(state.playing);
            let song = state
                .current
                .and_then(|i| state.queue.get(i % state.queue.len().max(1)));
            ui.set_current_title(song.map(|s| s.title.as_str()).unwrap_or("").into());
            ui.set_lyric_line(state.lyric_line.as_str().into());
            ui.global::<Theme>()
                .set_font_scale(state.font_scale.max(0.5));
            ui.global::<Theme>().set_dark(state.dark);
            drop(state);
            if let Some((songs, version)) = library {
                filter(&ui, &indices, &songs, version);
            }
            if back {
                ui.invoke_handle_back();
            }
        }
    };
    if slint::android::init_with_event_listener(app.clone(), move |_| refresh()).is_err() {
        return;
    }
    configure_system_cjk_fallbacks();
    let Ok(ui) = MobileProbe::new() else { return };
    ui.global::<Theme>().set_mobile(true);
    ui_ref.replace(Some(ui.as_weak()));
    let weak = ui.as_weak();
    let search_indices = indices.clone();
    ui.on_search(move |_| {
        if let Some(ui) = weak.upgrade() {
            let (songs, version) = {
                let state = core().lock().unwrap();
                (state.library.clone(), state.library_version)
            };
            filter(&ui, &search_indices, &songs, version);
        }
    });
    let activity = app.clone();
    ui.on_command(move |name, row| {
        let view = indices.borrow();
        let index = if name == "select" {
            let Some(index) = view.1.get(row as usize).copied() else {
                return;
            };
            index as i32
        } else {
            row
        };
        if let Err(error) = dispatch(&activity, name.as_str(), index, view.0) {
            eprintln!("Android command: {error}");
        }
    });
    {
        let mut state = core().lock().unwrap();
        state.waker = Some(waker.clone());
        state.changed();
    }
    let _ = ui.run();
    let mut state = core().lock().unwrap();
    if state
        .waker
        .as_ref()
        .is_some_and(|active| Arc::ptr_eq(active, &waker))
    {
        state.waker = None;
    }
}
