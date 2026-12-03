#![cfg(target_os = "android")]
mod actions;
mod logic;
mod runtime;
mod scanner;
mod view;
use jni::{
    JNIEnv, JavaVM,
    objects::{JObject, JString, JValue},
    sys::{jboolean, jfloat, jint, jlong, jstring},
};
use runtime::{available, state};
use slint::{ComponentHandle, android::AndroidApp};
use std::{cell::RefCell, rc::Rc, sync::Arc};
slint::include_modules!();

static PLATFORM: std::sync::OnceLock<(JavaVM, jni::objects::GlobalRef)> =
    std::sync::OnceLock::new();
fn probe_codec(file: &mut weiwan_library::TrackFile) {
    use weiwan_library::tags::FileStatus;
    if file.tags.status != FileStatus::Available {
        return;
    }
    let Some((vm, bridge)) = PLATFORM.get() else {
        return;
    };
    let result = (|| -> jni::errors::Result<String> {
        let mut env = vm.attach_current_thread()?;
        env.with_local_frame(8, |env| {
            let path = env.new_string(file.path.to_string_lossy())?;
            let codec = env.new_string(&file.tags.codec)?;
            let value = env
                .call_method(
                    bridge,
                    "decoder",
                    "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(&path), JValue::Object(&codec)],
                )?
                .l()?;
            Ok(String::from(env.get_string(&JString::from(value))?))
        })
    })();
    match result {
        Ok(name) if name.is_empty() => file.tags.status = FileStatus::Unsupported,
        Ok(name) => file.tags.codec = name,
        Err(_) => file.tags.status = FileStatus::Error,
    }
}

fn notify_catalog_changed() {
    if let Some((vm, bridge)) = PLATFORM.get()
        && let Ok(mut env) = vm.attach_current_thread()
        && let Err(e) = env.call_method(bridge, "catalogChanged", "()V", &[])
    {
        runtime::failure(&e.into());
    }
}

fn string(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(String::from).unwrap_or_default()
}
fn output(env: &JNIEnv, s: Option<String>) -> jstring {
    s.and_then(|s| env.new_string(s).ok())
        .map(JString::into_raw)
        .unwrap_or_default()
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_initialize(
    mut env: JNIEnv,
    bridge: JObject,
    dir: JString,
    storage: JString,
) -> jstring {
    if let (Ok(vm), Ok(reference)) = (env.get_java_vm(), env.new_global_ref(bridge)) {
        let _ = PLATFORM.set((vm, reference));
    }
    let result = runtime::initialize(
        string(&mut env, &dir).into(),
        string(&mut env, &storage).into(),
    );
    output(&env, result.err().map(|e| e.to_string()))
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_state(
    _: JNIEnv,
    _: JObject,
    p: jboolean,
    d: jboolean,
    scale: jfloat,
    motion: jboolean,
) {
    if available() {
        runtime::permission(p != 0, d != 0, scale, motion != 0);
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_visible(_: JNIEnv, _: JObject, v: jboolean) {
    if available() {
        let mut rt = state();
        rt.visible = v != 0;
        rt.changed();
        if !rt.visible
            && let Some(w) = &rt.waker
        {
            w.wake();
        }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_back(_: JNIEnv, _: JObject) {
    if available() {
        let mut rt = state();
        rt.back = true;
        rt.changed();
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_window(
    env: JNIEnv,
    _: JObject,
    version: jlong,
    center: jint,
) -> jstring {
    if !available() {
        return std::ptr::null_mut();
    }
    output(
        &env,
        runtime::mirror(version, center).and_then(|w| serde_json::to_string(&w).ok()),
    )
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_artwork(
    env: JNIEnv,
    _: JObject,
    version: jlong,
    index: jint,
) -> jstring {
    if !available() {
        return std::ptr::null_mut();
    }
    let art = (|| {
        let rt = state();
        if rt.version as i64 != version || !rt.permitted {
            return None;
        }
        let file = &rt
            .catalog
            .record(rt.snapshot.queue.items().get(index as usize)?.track)?
            .file;
        let (path, cover, preferred, cache) = (
            file.path.clone(),
            file.cover.clone(),
            file.tags.cover_override,
            rt.cache_handle(),
        );
        drop(rt);
        cache
            .picture(&path, cover.as_deref(), preferred, 320)
            .or_else(|| cache.placeholder())
    })();
    output(&env, art.map(|p| p.to_string_lossy().into_owned()))
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_playback(
    _: JNIEnv,
    _: JObject,
    v: jlong,
    i: jint,
    ms: jlong,
    d: jlong,
    p: jboolean,
    b: jboolean,
    e: jboolean,
    previous: jboolean,
    discontinuity: jboolean,
) {
    if available() {
        state().playback(runtime::PlaybackSample {
            version: v as u64,
            index: i as usize,
            ms: ms.max(0) as u64,
            duration: d.max(0) as u64,
            playing: p != 0,
            buffering: b != 0,
            ended: e != 0,
            finished_previous: previous != 0,
            discontinuity: discontinuity != 0,
        });
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_step(
    _: JNIEnv,
    _: JObject,
    v: jlong,
    d: jint,
    auto: jboolean,
    ms: jlong,
) -> jint {
    if !available() {
        return -1;
    }
    let mut rt = state();
    if rt.version != v as u64 || !rt.permitted {
        return -1;
    }
    let before = rt.snapshot.queue.cursor();
    let moved = if d < 0 {
        rt.snapshot.queue.previous(ms.max(0) as u64)
    } else {
        rt.snapshot.queue.advance(auto != 0)
    };
    if !moved {
        return -1;
    }
    let index = rt.snapshot.queue.cursor();
    if before != index {
        rt.reset_history();
        rt.duration = 0;
    }
    rt.snapshot.ms = 0;
    rt.position_at = std::time::Instant::now();
    rt.persist();
    rt.changed();
    index as jint
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_problem(
    mut env: JNIEnv,
    _: JObject,
    v: jlong,
    i: jint,
    msg: JString,
) {
    if !available() {
        return;
    }
    let mut rt = state();
    if rt.version as i64 != v {
        return;
    }
    let title = rt
        .snapshot
        .queue
        .items()
        .get(i as usize)
        .and_then(|q| rt.catalog.record(q.track))
        .map(|r| r.file.title.clone())
        .unwrap_or_default();
    rt.message(format!("{} · {}", title, string(&mut env, &msg)));
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_save(_: JNIEnv, _: JObject) {
    if available() {
        state().persist();
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_note(
    mut env: JNIEnv,
    _: JObject,
    msg: JString,
) {
    if available() {
        state().message(string(&mut env, &msg));
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_weiwan_player_Native_document(
    mut env: JNIEnv,
    _: JObject,
    action: JString,
    local: JString,
) {
    if !available() {
        return;
    }
    let mut rt = state();
    rt.document = Some((string(&mut env, &action), string(&mut env, &local).into()));
    rt.changed();
}
fn dispatch(app: &AndroidApp, name: &str, value: i64) -> jni::errors::Result<()> {
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast())? };
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    env.with_local_frame(8, |env| {
        let name = env.new_string(name)?;
        env.call_method(
            &activity,
            "command",
            "(Ljava/lang/String;J)V",
            &[JValue::Object(&name), JValue::Long(value)],
        )?;
        Ok(())
    })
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
    if !available() {
        return;
    }
    let controller: Rc<RefCell<Option<Rc<view::View>>>> = Rc::default();
    let current = controller.clone();
    let waker = Arc::new(app.create_waker());
    let event_waker = waker.clone();
    if slint::android::init_with_event_listener(app.clone(), move |_| {
        let v = current.borrow().clone();
        let Some(v) = v else { return };
        let mut rt = state();
        if !rt
            .waker
            .as_ref()
            .is_some_and(|w| Arc::ptr_eq(w, &event_waker))
        {
            return;
        }
        if !rt.visible {
            drop(rt);
            v.stop_lyrics();
            return;
        }
        if !std::mem::take(&mut rt.dirty) {
            return;
        }
        let back = std::mem::take(&mut rt.back);
        let doc = rt.document.take();
        let events = std::mem::take(&mut rt.ui_events);
        drop(rt);
        if back {
            v.action("back", 0);
        }
        if let Some((kind, path)) = doc {
            v.document(&kind, &path);
        }
        for event in events {
            match event {
                runtime::UiEvent::Action(name) => v.action(&name, 0),
                runtime::UiEvent::Open(location) => v.open(location),
            }
        }
        v.refresh();
    })
    .is_err()
    {
        return;
    }
    configure_system_cjk_fallbacks();
    let Ok(ui) = MobileWindow::new() else { return };
    ui.global::<Theme>().set_mobile(true);
    let view = view::View::bind(&ui, app);
    controller.replace(Some(view.clone()));
    {
        let mut rt = state();
        rt.waker = Some(waker.clone());
        rt.changed();
    }
    view.refresh();
    let _ = ui.run();
    controller.take();
    let mut rt = state();
    if rt.waker.as_ref().is_some_and(|w| Arc::ptr_eq(w, &waker)) {
        rt.waker = None;
    }
}
