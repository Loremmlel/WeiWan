use jni::objects::JString;
use slint::fontique_012::{
    fontique::{Collection, FamilyId, Script, SourceKind},
    shared_collection,
};
use std::path::{Path, PathBuf};

fn android_han_faces() -> Vec<(PathBuf, u32)> {
    let Some((vm, bridge)) = crate::PLATFORM.get() else {
        return Vec::new();
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return Vec::new();
    };
    let json = env.with_local_frame(4, |env| -> jni::errors::Result<String> {
        let value = env
            .call_method(bridge, "hanFonts", "()Ljava/lang/String;", &[])?
            .l()?;
        Ok(String::from(env.get_string(&JString::from(value))?))
    });
    match json {
        Ok(json) => serde_json::from_str(&json).unwrap_or_default(),
        Err(_) => {
            let _ = env.exception_clear();
            Vec::new()
        }
    }
}

fn family_for_face(collection: &mut Collection, path: &Path, index: u32) -> Option<FamilyId> {
    let ids: Vec<_> = collection.family_ids().collect();
    ids.into_iter().find(|&id| {
        collection.family(id).is_some_and(|family| {
            family.fonts().iter().any(|font| {
                font.index() == index
                    && matches!(font.source().kind(), SourceKind::Path(p) if p.as_ref() == path)
            })
        })
    })
}

pub fn configure() {
    let mut collection = shared_collection();
    let mut han = Vec::new();
    for (path, index) in android_han_faces() {
        // Fontique scans /system/fonts. Updated and OEM faces can live elsewhere.
        let family = family_for_face(&mut collection, &path, index).or_else(|| {
            collection.load_fonts_from_paths([&path]);
            family_for_face(&mut collection, &path, index)
        });
        if let Some(id) = family
            && !han.contains(&id)
        {
            han.push(id);
        }
    }
    for (script, name, mut families) in [
        (*b"Hani", "Noto Sans CJK SC", han),
        (*b"Hira", "Noto Sans CJK JP", Vec::new()),
        (*b"Kana", "Noto Sans CJK JP", Vec::new()),
    ] {
        let script = Script::from_bytes(script);
        let noto = collection.family_id(name);
        for id in noto.into_iter().chain(collection.fallback_families(script)) {
            if !families.contains(&id) {
                families.push(id);
            }
        }
        collection.set_fallbacks(script, families.into_iter());
    }
}
