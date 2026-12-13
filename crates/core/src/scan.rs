//! Parallel directory walk that builds an in-memory size tree.
//! Folders that belong to an installed app or game ("owners") are collapsed into one node.

use crate::owners::{Owner, path_key};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::{self, Metadata};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "owner", rename_all = "lowercase")]
pub enum Kind {
    File,
    Dir,
    /// An installed app or game. Index into `ScanResult::owners`.
    Owner(u32),
    /// A data folder (AppData, ProgramData, saved games) that belongs to that owner.
    Data(u32),
}

#[derive(Debug)]
pub struct Node {
    pub name: Box<str>,
    /// Bytes, summed over the subtree. Sparse, compressed and cloud-only files count their size on disk.
    // shortcut: hard links are counted once per link (inflates C:\Windows). Fix with the MFT fast scan.
    pub size: u64,
    pub files: u64,
    /// Newest modification time in the subtree (Unix seconds).
    pub modified: u64,
    pub kind: Kind,
    /// Sorted by size, largest first. Empty for files and collapsed owners.
    pub children: Vec<Node>,
}

pub struct ScanResult {
    pub root_path: String,
    pub root: Node,
    pub owners: Vec<Owner>,
    pub method: Method,
    /// Why the fast scan was not used, when it was tried and failed.
    pub fallback: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// Read the NTFS Master File Table directly (admin only, seconds per drive).
    Mft,
    /// Listed folder by folder (no admin needed, slower, skips folders it cannot read).
    Walk,
}

#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    /// Folders that could not be read (usually access denied).
    pub skipped: AtomicU64,
    pub cancel: AtomicBool,
}

pub(crate) struct Ctx<'a> {
    owners: HashMap<String, u32>,
    /// Every proper ancestor of an owner root. An owner listed here holds other owners
    /// (e.g. Steam holding its games), so it is walked instead of collapsed.
    holds_owner: HashSet<String>,
    pub progress: &'a Progress,
}

impl<'a> Ctx<'a> {
    pub fn new(owners: &[Owner], progress: &'a Progress) -> Self {
        let mut map = HashMap::new();
        let mut holds_owner = HashSet::new();
        for (i, o) in owners.iter().enumerate().filter(|(_, o)| !o.root.is_empty()) {
            let key = path_key(Path::new(&o.root));
            let mut p = Path::new(&o.root).parent();
            while let Some(a) = p {
                holds_owner.insert(path_key(a));
                p = a.parent();
            }
            map.entry(key).or_insert(i as u32);
        }
        Ctx { owners: map, holds_owner, progress }
    }

    /// The owner whose root is `path`, and whether to collapse it into one node.
    pub fn owner_at(&self, path: &Path) -> Option<(u32, bool)> {
        let key = path_key(path);
        self.owners.get(&key).map(|&id| (id, !self.holds_owner.contains(&key)))
    }
}

/// Scans `root`: the MFT fast path when it can open the volume (admin, NTFS), else a folder walk.
pub fn scan(root: &Path, owners: Vec<Owner>, progress: &Progress) -> ScanResult {
    #[cfg(windows)]
    let (owners, fallback) = match fast_scan(root, owners, progress) {
        Ok(r) => return r,
        Err((owners, e)) => (owners, Some(e.to_string())),
    };
    #[cfg(not(windows))]
    let fallback = None;
    // A failed MFT attempt may have counted records already.
    progress.files.store(0, Relaxed);
    progress.bytes.store(0, Relaxed);
    let mut r = walk_scan(root, owners, progress);
    r.fallback = fallback;
    r
}

/// Scans `root` from the NTFS Master File Table only. Gives the owners back on failure.
#[cfg(windows)]
pub fn fast_scan(root: &Path, owners: Vec<Owner>, progress: &Progress) -> Result<ScanResult, (Vec<Owner>, std::io::Error)> {
    match crate::mft::scan(root, &Ctx::new(&owners, progress)) {
        Ok(node) => Ok(finish(root, node, owners, Method::Mft)),
        Err(e) => Err((owners, e)),
    }
}

/// Scans `root` folder by folder.
pub fn walk_scan(root: &Path, owners: Vec<Owner>, progress: &Progress) -> ScanResult {
    let node = walk(root, root.to_string_lossy().into(), &Ctx::new(&owners, progress), true);
    finish(root, node, owners, Method::Walk)
}

fn finish(root: &Path, mut node: Node, owners: Vec<Owner>, method: Method) -> ScanResult {
    crate::data::attribute(&mut node, root, &owners);
    ScanResult { root_path: root.to_string_lossy().into_owned(), root: node, owners, method, fallback: None }
}

fn mtime(md: &Metadata) -> u64 {
    md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// Symlinks and junctions are never followed: they would double-count or loop.
fn is_link(md: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if md.is_dir() && md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    md.file_type().is_symlink()
}

/// Size of a file. Sparse, compressed and cloud placeholder files report a logical size far
/// above what they use (a 550 GB sparse emulator image may hold 20 GB), so ask for the size on disk.
fn file_size(e: &fs::DirEntry, md: &Metadata) -> u64 {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::*;
        const ON_DISK_DIFFERS: u32 = FILE_ATTRIBUTE_SPARSE_FILE
            | FILE_ATTRIBUTE_COMPRESSED
            | FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
        if md.file_attributes() & ON_DISK_DIFFERS != 0 {
            let wide: Vec<u16> = e.path().as_os_str().encode_wide().chain([0]).collect();
            let mut high = 0u32;
            // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call.
            let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
            if low != INVALID_FILE_SIZE || std::io::Error::last_os_error().raw_os_error() == Some(0) {
                return (u64::from(high) << 32) | u64::from(low);
            }
        }
    }
    let _ = e;
    md.len()
}

fn walk(path: &Path, name: Box<str>, ctx: &Ctx, is_root: bool) -> Node {
    let owner = if is_root { None } else { ctx.owner_at(path) };
    if let Some((id, true)) = owner {
        let (size, files, modified) = total(path, ctx);
        return Node { name, size, files, modified, kind: Kind::Owner(id), children: vec![] };
    }
    let owner = owner.map(|(id, _)| id);

    let mut node = Node {
        name,
        size: 0,
        files: 0,
        modified: 0,
        kind: owner.map_or(Kind::Dir, Kind::Owner),
        children: vec![],
    };
    let Ok(rd) = fs::read_dir(path) else {
        ctx.progress.skipped.fetch_add(1, Relaxed);
        return node;
    };
    let mut dirs = vec![];
    for e in rd.flatten() {
        if ctx.progress.cancel.load(Relaxed) {
            break;
        }
        // On Windows this metadata comes from the directory listing itself: no extra syscall.
        let Ok(md) = e.metadata() else { continue };
        if is_link(&md) {
            continue;
        }
        let child_name: Box<str> = e.file_name().to_string_lossy().into();
        if md.is_dir() {
            dirs.push((e.path(), child_name));
        } else {
            let size = file_size(&e, &md);
            ctx.progress.files.fetch_add(1, Relaxed);
            ctx.progress.bytes.fetch_add(size, Relaxed);
            node.children.push(Node {
                name: child_name,
                size,
                files: 1,
                modified: mtime(&md),
                kind: Kind::File,
                children: vec![],
            });
        }
    }
    let subdirs: Vec<Node> = dirs.into_par_iter().map(|(p, n)| walk(&p, n, ctx, false)).collect();
    node.children.extend(subdirs);
    for c in &node.children {
        node.size += c.size;
        node.files += c.files;
        node.modified = node.modified.max(c.modified);
    }
    node.children.sort_unstable_by(|a, b| b.size.cmp(&a.size));
    node
}

/// Size, file count and newest mtime of a folder, without keeping its files.
fn total(path: &Path, ctx: &Ctx) -> (u64, u64, u64) {
    let Ok(rd) = fs::read_dir(path) else {
        ctx.progress.skipped.fetch_add(1, Relaxed);
        return (0, 0, 0);
    };
    let (mut size, mut files, mut modified) = (0, 0, 0);
    let mut dirs = vec![];
    for e in rd.flatten() {
        if ctx.progress.cancel.load(Relaxed) {
            break;
        }
        let Ok(md) = e.metadata() else { continue };
        if is_link(&md) {
            continue;
        }
        if md.is_dir() {
            dirs.push(e.path());
        } else {
            size += file_size(&e, &md);
            files += 1;
            modified = modified.max(mtime(&md));
        }
    }
    ctx.progress.files.fetch_add(files, Relaxed);
    ctx.progress.bytes.fetch_add(size, Relaxed);
    dirs.into_par_iter()
        .map(|p| total(&p, ctx))
        .collect::<Vec<_>>()
        .into_iter()
        .fold((size, files, modified), |a, b| (a.0 + b.0, a.1 + b.1, a.2.max(b.2)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::owners::Source;

    fn owner(root: &Path, name: &str) -> Owner {
        Owner { name: name.into(), root: root.to_string_lossy().into(), source: Source::Steam, uninstall: None, last_used: None, icon: None, publisher: None }
    }

    #[test]
    fn collapses_owners_and_walks_owners_that_hold_owners() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        let w = |p: &str, n: usize| {
            let p = r.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, vec![0u8; n]).unwrap();
        };
        w("launcher/launcher.exe", 10);
        w("launcher/games/game/game.exe", 100);
        w("launcher/games/game/data/pak0", 1000);
        w("docs/a.pdf", 5);

        let owners = vec![owner(&r.join("launcher"), "Launcher"), owner(&r.join("launcher/games/game"), "Game")];
        let res = walk_scan(r, owners, &Progress::default());

        assert_eq!(res.root.size, 1115);
        assert_eq!(res.root.files, 4);
        let launcher = &res.root.children[0];
        assert_eq!(launcher.kind, Kind::Owner(0));
        assert_eq!(launcher.children.len(), 2, "launcher holds a game, so it is walked");
        let game = &launcher.children[0].children[0];
        assert_eq!((game.kind, game.size, game.files), (Kind::Owner(1), 1100, 2));
        assert!(game.children.is_empty(), "game is collapsed");
        assert_eq!(res.root.children[1].children[0].kind, Kind::File);
    }

    #[test]
    fn scanned_root_is_never_collapsed() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("x.bin"), [0u8; 3]).unwrap();
        let res = walk_scan(t.path(), vec![owner(t.path(), "Self")], &Progress::default());
        assert_eq!(res.root.children.len(), 1);
    }
}
