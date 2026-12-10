//! Platform facts the Go port takes from its standard library.

use std::env;
use std::path::{Path, PathBuf};

/// The catalog's platform name: darwin, linux or windows.
pub fn goos() -> &'static str {
    match env::consts::OS {
        "macos" => "darwin",
        "windows" => "windows",
        _ => "linux",
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The user's home folder: USERPROFILE on Windows, HOME elsewhere.
pub fn home_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env_path("USERPROFILE")
    } else {
        env_path("HOME")
    }
}

/// The user's cache folder, as Go's os.UserCacheDir.
pub fn cache_dir() -> Option<PathBuf> {
    match goos() {
        "windows" => env_path("LOCALAPPDATA"),
        "darwin" => home_dir().map(|h| h.join("Library").join("Caches")),
        _ => env_path("XDG_CACHE_HOME")
            .filter(|p| p.is_absolute())
            .or_else(|| home_dir().map(|h| h.join(".cache"))),
    }
}

/// The executable PATH resolves name to, without running it.
pub fn look_path(name: &str) -> Option<PathBuf> {
    let candidate = Path::new(name);
    let exts: Vec<String> = if cfg!(windows) {
        let pathext = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let mut v: Vec<String> = pathext
            .split(';')
            .filter(|e| !e.is_empty())
            .map(str::to_string)
            .collect();
        v.insert(0, String::new());
        v
    } else {
        vec![String::new()]
    };
    let probe = |base: &Path| -> Option<PathBuf> {
        exts.iter()
            .map(|e| PathBuf::from(format!("{}{e}", base.display())))
            .find(|p| is_executable(p))
    };
    if name.contains('/') || (cfg!(windows) && name.contains('\\')) {
        return probe(candidate);
    }
    env::split_paths(&env::var_os("PATH")?)
        .filter(|d| !d.as_os_str().is_empty())
        .find_map(|d| probe(&d.join(name)))
}

fn is_executable(p: &Path) -> bool {
    let Ok(meta) = p.metadata() else { return false };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    true
}

/// Whether two paths name the same file after following links.
pub fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

pub fn exists(p: &Path) -> bool {
    p.metadata().is_ok()
}

/// Go's filepath.IsLocal for a relative path written with slashes or the native separator.
pub fn is_local(p: &str) -> bool {
    if p.is_empty() || Path::new(p).is_absolute() || p.starts_with('/') || p.starts_with('\\') {
        return false;
    }
    if cfg!(windows) && p.contains(':') {
        return false;
    }
    !p.split(['/', '\\']).any(|part| part == "..")
}

/// A slash-separated relative path joined onto base.
pub fn join_slash(base: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .filter(|s| !s.is_empty())
        .fold(base.to_path_buf(), |acc, part| acc.join(part))
}
