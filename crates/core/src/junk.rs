//! Junk cleaner: caches and temp folders that apps and Windows rebuild on their own.
//! Only the contents go, never the folder itself; files in use are skipped.

use serde::Serialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Junk {
    pub id: String,
    pub label: String,
    /// What it is and what happens after cleaning.
    pub note: String,
    pub paths: Vec<String>,
    pub size: u64,
    pub files: u64,
    /// Needs the app to run as administrator.
    pub admin: bool,
}

struct Spot {
    id: &'static str,
    label: &'static str,
    note: &'static str,
    admin: bool,
    /// Path patterns: `%VAR%` expands, a `*` part matches every folder at that level.
    paths: &'static [&'static str],
}

const SPOTS: &[Spot] = &[
    Spot { id: "temp", label: "Temporary files", note: "Leftovers from installers and apps. Files used in the last day are kept.", admin: false, paths: &[r"%TEMP%"] },
    Spot { id: "wintemp", label: "Windows temporary files", note: "Windows' own temp folder.", admin: true, paths: &[r"%SystemRoot%\Temp"] },
    Spot {
        id: "shaders",
        label: "GPU shader caches",
        note: "NVIDIA, AMD and DirectX rebuild these; games may stutter briefly on first launch.",
        admin: false,
        paths: &[
            r"%LOCALAPPDATA%\NVIDIA\DXCache",
            r"%LOCALAPPDATA%\NVIDIA\GLCache",
            r"%LOCALAPPDATA%\NVIDIA Corporation\NV_Cache",
            r"%LOCALAPPDATA%\AMD\DxCache",
            r"%LOCALAPPDATA%\AMD\GLCache",
            r"%LOCALAPPDATA%\AMD\DxcCache",
            r"%LOCALAPPDATA%\D3DSCache",
        ],
    },
    Spot {
        id: "browsers",
        label: "Browser caches",
        note: "Cached web pages and images. Logins, history and bookmarks are kept.",
        admin: false,
        paths: &[
            r"%LOCALAPPDATA%\Google\Chrome\User Data\*\Cache",
            r"%LOCALAPPDATA%\Google\Chrome\User Data\*\Code Cache",
            r"%LOCALAPPDATA%\Google\Chrome\User Data\*\GPUCache",
            r"%LOCALAPPDATA%\Microsoft\Edge\User Data\*\Cache",
            r"%LOCALAPPDATA%\Microsoft\Edge\User Data\*\Code Cache",
            r"%LOCALAPPDATA%\Microsoft\Edge\User Data\*\GPUCache",
            r"%LOCALAPPDATA%\BraveSoftware\Brave-Browser\User Data\*\Cache",
            r"%LOCALAPPDATA%\Opera Software\*\Cache",
            r"%LOCALAPPDATA%\Mozilla\Firefox\Profiles\*\cache2",
        ],
    },
    Spot {
        id: "apps",
        label: "App caches",
        note: "Discord, Spotify, Teams and VS Code caches. They fill up again as you use the apps.",
        admin: false,
        paths: &[
            r"%APPDATA%\discord\Cache",
            r"%APPDATA%\discord\Code Cache",
            r"%LOCALAPPDATA%\Spotify\Data",
            r"%APPDATA%\Microsoft\Teams\Cache",
            r"%APPDATA%\Code\Cache",
            r"%APPDATA%\Code\CachedData",
            r"%LOCALAPPDATA%\pip\cache",
            r"%LOCALAPPDATA%\npm-cache",
        ],
    },
    Spot {
        id: "crash",
        label: "Crash dumps and error reports",
        note: "Only useful to send to a developer after a crash.",
        admin: false,
        paths: &[r"%LOCALAPPDATA%\CrashDumps", r"%LOCALAPPDATA%\Microsoft\Windows\WER\ReportArchive", r"%LOCALAPPDATA%\Microsoft\Windows\WER\ReportQueue"],
    },
    Spot {
        id: "updates",
        label: "Windows Update downloads",
        note: "Update files already installed. Windows downloads again whatever it still needs.",
        admin: true,
        paths: &[r"%SystemRoot%\SoftwareDistribution\Download", r"%SystemRoot%\ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache"],
    },
];

/// `%NAME%` parts replaced from the environment; None when a variable is missing.
fn expand(pattern: &str) -> Option<String> {
    let mut out = String::new();
    let mut parts = pattern.split('%');
    out.push_str(parts.next()?);
    while let (Some(var), Some(rest)) = (parts.next(), parts.next()) {
        out.push_str(&std::env::var(var).ok()?);
        out.push_str(rest);
    }
    Some(out)
}

/// Every existing folder a pattern names (`*` parts match every subfolder).
fn resolve(pattern: &str) -> Vec<PathBuf> {
    let Some(path) = expand(pattern) else { return vec![] };
    let mut found = vec![PathBuf::new()];
    for part in Path::new(&path).components() {
        let part = part.as_os_str();
        if part == "*" {
            found = found.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.path())).collect();
        } else {
            found.iter_mut().for_each(|d| d.push(part));
        }
    }
    found.retain(|p| p.is_dir());
    found
}

/// Size and file count of a folder, links not followed.
fn measure(dir: &Path) -> (u64, u64) {
    let (mut size, mut files) = (0, 0);
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(md) = e.path().symlink_metadata() else { continue };
        if md.is_dir() {
            let (s, f) = measure(&e.path());
            size += s;
            files += f;
        } else if md.is_file() {
            size += md.len();
            files += 1;
        }
    }
    (size, files)
}

/// What each junk spot on this machine holds now. Spots that are empty or missing are left out.
pub fn find() -> Vec<Junk> {
    SPOTS
        .iter()
        .filter_map(|s| {
            let paths: Vec<PathBuf> = s.paths.iter().flat_map(|p| resolve(p)).collect();
            let (size, files) = paths.iter().map(|p| measure(p)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
            (files > 0).then(|| Junk {
                id: s.id.into(),
                label: s.label.into(),
                note: s.note.into(),
                paths: paths.iter().map(|p| p.to_string_lossy().into()).collect(),
                size,
                files,
                admin: s.admin,
            })
        })
        .collect()
}

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cleaned {
    pub freed: u64,
    pub removed: u64,
    /// Files in use or not ours to delete: left where they are.
    pub skipped: u64,
}

/// Deletes the contents of the given junk spots for good. `paths` must come from `find()`.
pub fn clean(paths: &[String]) -> Cleaned {
    let mut c = Cleaned::default();
    let day_ago = SystemTime::now() - Duration::from_secs(86_400);
    for p in paths {
        // Temp folders: recent files may belong to an installer that is running right now.
        let keep_recent = p.to_lowercase().contains("temp");
        empty(Path::new(p), keep_recent.then_some(day_ago), &mut c);
    }
    c
}

fn empty(dir: &Path, newer_kept: Option<SystemTime>, c: &mut Cleaned) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        let Ok(md) = path.symlink_metadata() else { continue };
        if md.is_dir() && !md.file_type().is_symlink() {
            empty(&path, newer_kept, c);
            let _ = fs::remove_dir(&path); // only once empty
        } else if newer_kept.is_some_and(|t| md.modified().is_ok_and(|m| m > t)) {
            c.skipped += 1;
        } else {
            match remove(&path, md.is_dir()) {
                Ok(()) => {
                    c.freed += md.len();
                    c.removed += 1;
                }
                Err(_) => c.skipped += 1,
            }
        }
    }
}

/// Links are removed as links, never followed.
fn remove(path: &Path, dir_link: bool) -> io::Result<()> {
    if dir_link { fs::remove_dir(path) } else { fs::remove_file(path) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_and_resolves() {
        // SAFETY: tests in this module are the only readers of this variable.
        unsafe { std::env::set_var("WSM_TEST_HOME", env!("CARGO_MANIFEST_DIR")) };
        assert_eq!(expand(r"%WSM_TEST_HOME%\src").unwrap(), format!(r"{}\src", env!("CARGO_MANIFEST_DIR")));
        assert!(expand(r"%WSM_NOT_SET_X%\a").is_none());
        let found = resolve(r"%WSM_TEST_HOME%\*\src");
        assert!(found.is_empty() || found.iter().all(|p| p.ends_with("src")));
    }

    #[test]
    fn cleans_contents_not_the_folder() {
        // Not under %TEMP%: temp folders keep files from the last day.
        let tmp = tempfile::Builder::new().prefix("junk-test").tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let cache = tmp.path().join("Cache");
        fs::create_dir_all(cache.join("sub")).unwrap();
        fs::write(cache.join("a.bin"), vec![0u8; 100]).unwrap();
        fs::write(cache.join("sub").join("b.bin"), vec![0u8; 50]).unwrap();
        let c = clean(&[cache.to_string_lossy().into()]);
        assert_eq!((c.freed, c.removed), (150, 2));
        assert!(cache.is_dir() && fs::read_dir(&cache).unwrap().next().is_none());
    }
}
