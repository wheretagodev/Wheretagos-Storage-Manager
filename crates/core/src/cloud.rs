//! Moves files into the OneDrive or Google Drive desktop app's folder, waits until the app has
//! uploaded them, and only then lets go of the space on this PC. No network code here.

use serde::{Deserialize, Serialize};
use std::fs::{self, Metadata};
use std::io::{self, Error, ErrorKind, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    OneDrive,
    Google,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cloud {
    pub provider: Provider,
    /// The folder the desktop app keeps in sync.
    pub root: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Copying,
    /// In the cloud folder; the desktop app is uploading it. The original is untouched
    /// (or the file itself moved, when the cloud folder is on the same drive).
    Uploading,
    /// Uploaded, and the space on this PC is free (for a recycled original: once the bin is emptied).
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    pub id: String,
    pub name: String,
    pub provider: Provider,
    pub from: String,
    pub to: String,
    pub size: u64,
    pub at: u64,
    pub state: State,
    /// The original still exists beside the cloud copy and goes to the Recycle Bin after the upload.
    pub copied: bool,
    pub error: Option<String>,
}

#[cfg(windows)]
const PINNED: u32 = 0x8_0000;
#[cfg(windows)]
const UNPINNED: u32 = 0x10_0000;
/// The content is only in the cloud: reading it downloads it.
const CLOUD_ONLY: u32 = 0x40_0000 | 0x1000;

fn attributes(md: &Metadata) -> u32 {
    #[cfg(windows)]
    return std::os::windows::fs::MetadataExt::file_attributes(md);
    #[cfg(not(windows))]
    {
        let _ = md;
        0
    }
}

/// The OneDrive folders of this user (personal and work).
pub fn onedrive() -> Vec<Cloud> {
    let mut seen = std::collections::HashSet::new();
    ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .filter(|p| Path::new(p).is_dir() && seen.insert(crate::owners::path_key(Path::new(p))))
        .map(|root| Cloud { provider: Provider::OneDrive, root })
        .collect()
}

/// "My Drive" inside Google Drive's own drive letter, whatever language named it.
pub fn google(mount: &Path) -> Option<Cloud> {
    let dirs: Vec<PathBuf> = fs::read_dir(mount).ok()?.flatten().filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && attributes(&m) & 2 == 0)).map(|e| e.path()).collect();
    let named = |p: &&PathBuf| p.file_name().is_some_and(|n| ["My Drive", "Mi unidad"].iter().any(|x| n == *x));
    let root = dirs.iter().find(named).or(dirs.first())?;
    Some(Cloud { provider: Provider::Google, root: root.to_string_lossy().into() })
}

/// Puts `from` into `<cloud>\Storage Manager`. On the same drive it is moved (no extra space,
/// nothing to delete later); otherwise copied and compared byte for byte.
pub fn place(from: &Path, cloud: &Cloud) -> io::Result<(PathBuf, bool)> {
    let dir = Path::new(&cloud.root).join("Storage Manager");
    fs::create_dir_all(&dir)?;
    let name = from.file_name().ok_or_else(|| Error::other("not a file or folder"))?.to_string_lossy();
    let to = crate::sort::free_name(&dir, &name, &mut Default::default());
    match fs::rename(from, &to) {
        Ok(()) => return Ok((to, false)),
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {}
        Err(e) => return Err(e),
    }
    if let Err(e) = copy(from, &to) {
        let _ = if to.is_dir() { fs::remove_dir_all(&to) } else { fs::remove_file(&to) };
        return Err(e);
    }
    Ok((to, true))
}

pub(crate) fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let md = from.symlink_metadata()?;
    if md.file_type().is_symlink() {
        return Err(Error::other(format!("{} is a link", from.display())));
    }
    if md.is_dir() {
        fs::create_dir_all(to)?;
        for e in fs::read_dir(from)? {
            let e = e?;
            copy(&e.path(), &to.join(e.file_name()))?;
        }
        return Ok(());
    }
    fs::copy(from, to)?;
    if hash(from)? != hash(to)? {
        return Err(Error::other("the copy does not match the original"));
    }
    Ok(())
}

fn hash(p: &Path) -> io::Result<blake3::Hash> {
    let mut f = fs::File::open(p)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0; 1 << 20];
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(h.finalize()),
            n => _ = h.update(&buf[..n]),
        }
    }
}

/// Every file at or under `p`.
fn files(p: &Path) -> io::Result<Vec<PathBuf>> {
    if !p.is_dir() {
        p.metadata()?; // gone: an error, not "nothing left to upload"
        return Ok(vec![p.into()]);
    }
    let mut out = vec![];
    for e in fs::read_dir(p)? {
        out.extend(files(&e?.path())?);
    }
    Ok(out)
}

/// Total size of `p`, and when anything in it last changed (Unix seconds).
pub fn measure(p: &Path) -> io::Result<(u64, u64)> {
    let mut t = (0, 0);
    for f in files(p)? {
        let md = f.metadata()?;
        t.0 += md.len();
        t.1 = t.1.max(md.modified()?.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    }
    Ok(t)
}

/// Bytes and files under a cloud folder, as they count in the cloud (nothing is downloaded).
pub fn used(dir: &Path) -> (u64, u64) {
    use rayon::prelude::*;
    let Ok(rd) = fs::read_dir(dir) else { return (0, 0) };
    rd.flatten()
        .collect::<Vec<_>>()
        .par_iter()
        .map(|e| match e.metadata() {
            Ok(m) if m.file_type().is_symlink() => (0, 0),
            Ok(m) if m.is_dir() => used(&e.path()),
            Ok(m) => (m.len(), 1),
            Err(_) => (0, 0),
        })
        .reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

/// Whether the desktop app has finished uploading `p` (and, for OneDrive, freed its space).
/// OneDrive frees a file only after uploading it, so cloud-only is proof of both.
pub fn uploaded(p: &Path, provider: Provider) -> io::Result<bool> {
    for f in files(p)? {
        let ok = match provider {
            Provider::OneDrive => {
                let md = f.metadata()?;
                // Empty files have nothing to free.
                md.len() == 0 || attributes(&md) & CLOUD_ONLY != 0
            }
            // Drive for desktop gives a file its real id once it exists in the cloud.
            Provider::Google => fs::read_to_string(format!("{}:user.drive.id", f.display())).is_ok_and(|id| real_id(&id)),
        };
        if !ok {
            return Ok(false);
        }
    }
    Ok(true)
}

fn real_id(id: &str) -> bool {
    !id.trim().is_empty() && !id.starts_with("local")
}

/// Asks OneDrive to keep `p` only in the cloud (`local` false) or also on this PC: Explorer's
/// "Free up space" and "Always keep on this device".
pub fn keep_local(p: &Path, local: bool) -> io::Result<()> {
    for f in files(p)? {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            let a = attributes(&f.metadata()?) & !(PINNED | UNPINNED) & 0x27; // read-only, hidden, system, archive
            let wide: Vec<u16> = f.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: `wide` is NUL-terminated and outlives the call.
            if unsafe { windows_sys::Win32::Storage::FileSystem::SetFileAttributesW(wide.as_ptr(), a | if local { PINNED } else { UNPINNED }) } == 0 {
                return Err(Error::last_os_error());
            }
        }
        #[cfg(not(windows))]
        let _ = (f, local);
    }
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified: u64,
    pub is_dir: bool,
    pub cloud_only: bool,
}

/// What a cloud folder holds. Listing never downloads anything.
pub fn list(dir: &Path) -> io::Result<Vec<Item>> {
    let mut v: Vec<Item> = fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| {
            let md = e.metadata().ok()?;
            let a = attributes(&md);
            (a & 6 == 0).then(|| Item {
                name: e.file_name().to_string_lossy().into(),
                path: e.path().to_string_lossy().into(),
                size: if md.is_dir() { 0 } else { md.len() },
                modified: md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()),
                is_dir: md.is_dir(),
                cloud_only: a & CLOUD_ONLY != 0,
            })
        })
        .collect();
    v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

/// `path` is the cloud folder or inside it, with no way out (`..`).
pub fn inside(path: &Path, cloud: &Cloud) -> bool {
    let (p, root) = (crate::owners::path_key(path), crate::owners::path_key(Path::new(&cloud.root)));
    !path.components().any(|c| c == std::path::Component::ParentDir) && (p == root || p.starts_with(&(root + "\\")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_without_overwriting_and_waits_for_the_upload() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("OneDrive");
        fs::create_dir_all(&root).unwrap();
        let cloud = Cloud { provider: Provider::OneDrive, root: root.to_string_lossy().into() };
        for body in ["one", "two"] {
            let f = tmp.path().join("a.txt");
            fs::write(&f, body).unwrap();
            let (to, copied) = place(&f, &cloud).unwrap();
            assert!(!copied && !f.exists() && inside(&to, &cloud));
            assert_eq!(fs::read_to_string(&to).unwrap(), body);
            assert!(!uploaded(&to, Provider::OneDrive).unwrap() && !uploaded(&to, Provider::Google).unwrap());
        }
        assert_eq!(list(&root.join("Storage Manager")).unwrap().iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["a (2).txt", "a.txt"]);
        assert!(uploaded(&root.join("gone.txt"), Provider::OneDrive).is_err(), "a missing file is never `uploaded`");
        assert!(!inside(&root.join("..").join("x"), &cloud) && !inside(&tmp.path().join("OneDrive2"), &cloud));
        assert!(real_id("1AbC") && !real_id("local-12") && !real_id(""));
    }

    #[test]
    fn copies_whole_folders() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("a/sub")).unwrap();
        fs::write(tmp.path().join("a/sub/x"), "x").unwrap();
        copy(&tmp.path().join("a"), &tmp.path().join("b")).unwrap();
        assert_eq!(fs::read_to_string(tmp.path().join("b/sub/x")).unwrap(), "x");
    }
}
