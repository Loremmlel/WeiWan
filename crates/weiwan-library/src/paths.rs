//! File identities follow the host filesystem convention. Keep the original spelling for display.
use std::path::{Path, PathBuf};

pub fn key(path: &Path) -> PathBuf {
    let normalized: PathBuf = path.components().collect();
    #[cfg(windows)]
    {
        // Windows compares case without expanding a character into several characters.
        let folded: String = normalized
            .to_string_lossy()
            .chars()
            .map(|c| {
                let mut upper = c.to_uppercase();
                let first = upper.next().unwrap_or(c);
                if upper.next().is_none() { first } else { c }
            })
            .collect();
        PathBuf::from(folded)
    }
    #[cfg(not(windows))]
    normalized
}

pub fn same(a: &Path, b: &Path) -> bool {
    a == b || key(a) == key(b)
}

pub fn strip_prefix<'a>(path: &'a Path, base: &Path) -> Option<&'a Path> {
    if let Ok(suffix) = path.strip_prefix(base) {
        return Some(suffix);
    }
    let mut parts = path.components();
    for parent in base.components() {
        let child = parts.next()?;
        if child != parent && !same(Path::new(child.as_os_str()), Path::new(parent.as_os_str())) {
            return None;
        }
    }
    Some(parts.as_path())
}

pub fn within(path: &Path, base: &Path) -> bool {
    strip_prefix(path, base).is_some()
}
