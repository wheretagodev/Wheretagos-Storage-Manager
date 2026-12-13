//! Moves an installed app or game to another drive: copy, verify, rename the original to
//! `*.sm-old`, then leave a junction at the old path so shortcuts, the registry and the launcher
//! still find it. Until the user confirms the app works, everything can be rolled back.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

#[derive(Default)]
pub struct Progress {
    pub copied: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// Copied and linked; the original waits as `old` until the user confirms.
    Linked,
    /// The user confirmed; the original is deleted.
    Done,
    /// Put back as it was.
    RolledBack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Migration {
    pub id: String,
    pub name: String,
    /// The original path; a junction once linked.
    pub from: String,
    pub to: String,
    /// The original folder, renamed.
    pub old: String,
    pub size: u64,
    pub at: u64,
    pub state: State,
    /// Steam games: the game's manifest before and after. No junction then: Steam reads the new library.
    #[serde(default)]
    pub manifest: Option<(String, String)>,
}

/// Relative path to size for every file under `dir`. Links are refused: copying through one
/// could pull in a whole other folder.
fn listing(dir: &Path) -> io::Result<BTreeMap<PathBuf, u64>> {
    fn go(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, u64>) -> io::Result<()> {
        for e in fs::read_dir(dir)? {
            let e = e?;
            let md = e.path().symlink_metadata()?;
            let rel = e.path().strip_prefix(base).map_err(|_| Error::other("path outside the app"))?.to_path_buf();
            if md.file_type().is_symlink() || is_reparse(&md) {
                return Err(Error::other(format!("{} is a link; move this app with its launcher instead", rel.display())));
            } else if md.is_dir() {
                go(base, &e.path(), out)?;
            } else {
                out.insert(rel, md.len());
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    go(dir, dir, &mut out)?;
    Ok(out)
}

fn is_reparse(md: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        md.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = md;
        false
    }
}

fn drive(p: &Path) -> String {
    crate::owners::path_key(p).chars().take(2).collect()
}

pub(crate) fn hash(p: &Path) -> io::Result<blake3::Hash> {
    let mut h = blake3::Hasher::new();
    io::copy(&mut fs::File::open(p)?, &mut h)?;
    Ok(h.finalize())
}

/// Copies `src` to `dest` and compares every file byte for byte (by hash). A failed or cancelled copy leaves nothing behind.
fn copy_verified(src: &Path, dest: &Path, p: &Progress) -> io::Result<u64> {
    let files = listing(src)?;
    p.total.store(files.values().sum(), Relaxed);
    let copy = || -> io::Result<()> {
        for rel in files.keys() {
            if p.cancel.load(Relaxed) {
                return Err(Error::new(ErrorKind::Interrupted, "cancelled"));
            }
            let to = dest.join(rel);
            fs::create_dir_all(to.parent().unwrap_or(dest))?;
            let n = fs::copy(src.join(rel), &to)?;
            if hash(&src.join(rel))? != hash(&to)? {
                return Err(Error::other(format!("{} did not copy correctly", rel.display())));
            }
            p.copied.fetch_add(n, Relaxed);
        }
        // Empty folders count too: some apps expect them.
        copy_dirs(src, dest)?;
        if listing(dest)? != files {
            return Err(Error::other("the copy does not match the original"));
        }
        Ok(())
    };
    if let Err(e) = copy() {
        let _ = fs::remove_dir_all(dest);
        return Err(e);
    }
    Ok(files.values().sum())
}

/// Moves a Steam game between Steam libraries the way Steam does: game folder plus manifest.
/// Steam must be closed. The old folder and manifest are kept, renamed, until `finish`.
// shortcut: workshop mods are not moved, Steam downloads them again; move `workshop\content\<id>` too if that hurts.
pub fn steam_move(name: &str, src: &Path, app_id: &str, library: &Path, journal: &Path, now: u64, p: &Progress) -> io::Result<Migration> {
    let folder = src.file_name().ok_or_else(|| Error::other("not a game folder"))?;
    let apps = src.parent().and_then(Path::parent).ok_or_else(|| Error::other("not in a Steam library"))?;
    let file = format!("appmanifest_{app_id}.acf");
    let (manifest, new_manifest) = (apps.join(&file), library.join("steamapps").join(&file));
    let dest = library.join("steamapps").join("common").join(folder);
    let old = PathBuf::from(format!("{}.sm-old", src.display()));
    let old_manifest = PathBuf::from(format!("{}.sm-old", manifest.display()));
    let flags = crate::owners::steam_state(&fs::read_to_string(&manifest)?);
    // 4: fully installed. 256, 512 and 1024: an update is running, paused or starting.
    if flags & 4 == 0 || flags & (256 | 512 | 1024) != 0 {
        return Err(Error::other("Steam is still installing or updating this game; let it finish first"));
    }
    if let Some(p) = [&dest, &old, &new_manifest, &old_manifest].into_iter().find(|p| p.exists()) {
        return Err(Error::new(ErrorKind::AlreadyExists, format!("{} already exists", p.display())));
    }
    let size = copy_verified(src, &dest, p)?;
    let undo = |e: Error| {
        let _ = fs::remove_file(&new_manifest);
        if old.exists() {
            let _ = fs::rename(&old, src);
        }
        let _ = fs::remove_dir_all(&dest);
        let _ = fs::remove_file(journal.join(format!("{now}.json")));
        e
    };
    let m = Migration {
        id: now.to_string(),
        name: name.into(),
        from: src.to_string_lossy().into(),
        to: dest.to_string_lossy().into(),
        old: old.to_string_lossy().into(),
        size,
        at: now,
        state: State::Linked,
        manifest: Some((manifest.to_string_lossy().into(), new_manifest.to_string_lossy().into())),
    };
    // Written before anything is renamed: a crash or power cut from here on can still be undone.
    save(&m, journal).map_err(undo)?;
    fs::rename(src, &old).map_err(|e| undo(Error::new(e.kind(), format!("close the game first ({e})"))))?;
    fs::copy(&manifest, &new_manifest).map_err(undo)?;
    fs::rename(&manifest, &old_manifest).map_err(undo)?;
    Ok(m)
}

/// Moves `src` into `dest_root` (on another drive). Run elevated for apps under Program Files.
pub fn migrate(name: &str, src: &Path, dest_root: &Path, journal: &Path, now: u64, p: &Progress) -> io::Result<Migration> {
    let dest = dest_root.join(src.file_name().ok_or_else(|| Error::other("not an app folder"))?);
    let old = PathBuf::from(format!("{}.sm-old", src.display()));
    if drive(src) == drive(dest_root) {
        return Err(Error::other("pick a different drive"));
    }
    if dest.exists() || old.exists() {
        return Err(Error::new(ErrorKind::AlreadyExists, format!("{} already exists", if dest.exists() { &dest } else { &old }.display())));
    }
    let size = copy_verified(src, &dest, p)?;
    let undo = |e: Error| {
        let _ = fs::remove_dir_all(&dest);
        let _ = fs::remove_file(journal.join(format!("{now}.json")));
        e
    };
    let m = Migration {
        id: now.to_string(),
        name: name.into(),
        from: src.to_string_lossy().into(),
        to: dest.to_string_lossy().into(),
        old: old.to_string_lossy().into(),
        size,
        at: now,
        state: State::Linked,
        manifest: None,
    };
    // Written before anything is renamed: a crash or power cut from here on can still be undone.
    save(&m, journal).map_err(undo)?;
    // A running app holds its files open: the rename fails and nothing has changed yet.
    fs::rename(src, &old).map_err(|e| undo(Error::new(e.kind(), format!("close the app first ({e})"))))?;
    if let Err(e) = junction(src, &dest).and_then(|_| reaches(src, &dest)) {
        let _ = fs::remove_dir(src); // the junction, if it was made
        fs::rename(&old, src)?;
        return Err(undo(e));
    }
    Ok(m)
}

/// Whether the old path really leads to the copy: same entries through both.
fn reaches(link: &Path, dest: &Path) -> io::Result<()> {
    let names = |d: &Path| -> io::Result<std::collections::BTreeSet<_>> { fs::read_dir(d)?.map(|e| Ok(e?.file_name())).collect() };
    if names(link)? == names(dest)? { Ok(()) } else { Err(Error::other("the old place does not lead to the copy")) }
}

/// Why moving the app at `root` could break it, or None when it is safe. `services` are the
/// program paths of all Windows services and drivers (see `service_paths`).
pub fn blocker(name: &str, root: &Path, services: &[String]) -> Option<&'static str> {
    let key = crate::owners::path_key(root);
    let inside = format!("{key}\\");
    let low = name.to_lowercase();
    if key.contains("\\common files") || key.contains("\\windows") && !key.contains("\\windowsapps") && key.matches('\\').count() < 3 {
        return Some("Windows shares this folder between programs.");
    }
    // Anti-cheat drivers and click-to-run installs check their own path.
    const FIXED: &[&str] = &["riot", "valorant", "vanguard", "league of legends", "microsoft 365", "microsoft office", "visual studio", "microsoft edge", "webview2", "onedrive", "google drive", "antivirus", "nvidia", "driver", "cable", "voicemeeter", "asio", "autodesk", "acad", "play games"];
    if FIXED.iter().any(|f| low.contains(f)) {
        return Some("It checks where it is installed, and can stop working from another drive.");
    }
    if services.iter().any(|s| s.starts_with(&inside)) {
        return Some("Part of it starts together with Windows, before other drives are ready.");
    }
    None
}

/// Program paths of every Windows service and driver, lower case.
pub fn service_paths() -> Vec<String> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_LOCAL_MACHINE;
        let Ok(all) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SYSTEM\CurrentControlSet\Services") else { return vec![] };
        all.enum_keys()
            .flatten()
            .filter_map(|k| all.open_subkey(k).ok()?.get_value::<String, _>("ImagePath").ok())
            .map(|p| p.trim_start_matches('"').trim_start_matches(r"\??\").replace('/', "\\").to_lowercase())
            .collect()
    }
    #[cfg(not(windows))]
    vec![]
}

fn copy_dirs(src: &Path, dest: &Path) -> io::Result<()> {
    for e in fs::read_dir(src)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            let d = dest.join(e.file_name());
            fs::create_dir_all(&d)?;
            copy_dirs(&e.path(), &d)?;
        }
    }
    Ok(())
}

/// A directory junction at `link` pointing to `target` (no admin needed, unlike symlinks).
fn junction(link: &Path, target: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("cmd")
            .raw_arg(format!(r#"/C mklink /J "{}" "{}""#, link.display(), target.display()))
            .creation_flags(0x0800_0000) // no console window
            .output()?;
        if out.status.success() { Ok(()) } else { Err(Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string())) }
    }
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(target, link)
}

fn save(m: &Migration, dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join(format!("{}.json", m.id)), serde_json::to_vec_pretty(m)?)
}

pub fn load(id: &str, dir: &Path) -> io::Result<Migration> {
    Ok(serde_json::from_slice(&fs::read(dir.join(format!("{id}.json")))?)?)
}

/// Past migrations, newest first.
pub fn history(dir: &Path) -> Vec<Migration> {
    let mut v: Vec<Migration> =
        fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| serde_json::from_slice(&fs::read(e.path()).ok()?).ok()).collect();
    v.sort_by(|a, b| b.at.cmp(&a.at));
    v
}

/// The app works from its new place: delete the original copy for good.
pub fn finish(id: &str, dir: &Path) -> io::Result<Migration> {
    let mut m = load(id, dir)?;
    if m.state != State::Linked {
        return Err(Error::other("this move is already settled"));
    }
    // The only other copy: never delete it unless the moved one is there and reachable.
    let to = Path::new(&m.to);
    match &m.manifest {
        Some((_, new)) if !Path::new(new).is_file() || !to.is_dir() => return Err(Error::other("the moved game is not there; undo the move instead")),
        None => reaches(Path::new(&m.from), to).map_err(|e| Error::new(e.kind(), format!("the moved app is not reachable ({e}); undo the move instead")))?,
        _ => {}
    }
    fs::remove_dir_all(&m.old)?;
    if let Some((from, _)) = &m.manifest {
        let _ = fs::remove_file(format!("{from}.sm-old"));
    }
    m.state = State::Done;
    save(&m, dir)?;
    Ok(m)
}

/// Undo a move that is not finished yet: junction out, original back, copy deleted.
pub fn rollback(id: &str, dir: &Path) -> io::Result<Migration> {
    let mut m = load(id, dir)?;
    if m.state != State::Linked {
        return Err(Error::other("only a move that is not finished can be undone"));
    }
    let from = Path::new(&m.from);
    if from.symlink_metadata().is_ok_and(|md| is_reparse(&md) || md.file_type().is_symlink()) {
        fs::remove_dir(from)?; // removes the junction only, never what it points to
    }
    if Path::new(&m.old).exists() {
        fs::rename(&m.old, from)?;
    } else if !from.is_dir() {
        // Cut short before the rename leaves the original in place; anything else needs a person.
        return Err(Error::other("the old copy is gone, so the moved one was kept"));
    }
    if let Some((from, to)) = &m.manifest {
        let old = format!("{from}.sm-old");
        if Path::new(&old).exists() {
            fs::rename(old, from)?;
        }
        let _ = fs::remove_file(to);
    }
    if Path::new(&m.to).exists() {
        fs::remove_dir_all(&m.to)?;
    }
    m.state = State::RolledBack;
    save(&m, dir)?;
    Ok(m)
}

/// Which apps to move off a drive so it ends at or under `target` fill (0..1): the least
/// recently used big ones first. `apps` are (id, size, last used).
pub fn balance(apps: &[(u32, u64, u64)], free: u64, total: u64, target: f64) -> Vec<u32> {
    let need = ((total as f64 * (1.0 - target)) as u64).saturating_sub(free);
    let mut sorted: Vec<_> = apps.iter().filter(|a| a.1 >= 1 << 30).collect();
    sorted.sort_by_key(|a| a.2);
    let mut got = 0;
    let mut out = vec![];
    for a in sorted {
        if got >= need {
            break;
        }
        got += a.1;
        out.push(a.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balances_oldest_first() {
        let gb = 1 << 30;
        let apps = [(1, 10 * gb, 300), (2, 20 * gb, 100), (3, 5 * gb, 200), (4, gb / 2, 1)];
        // 100 GB drive, 5 GB free, target 80% full: needs 15 GB more free.
        assert_eq!(balance(&apps, 5 * gb, 100 * gb, 0.8), vec![2]);
        assert_eq!(balance(&apps, 30 * gb, 100 * gb, 0.8), Vec::<u32>::new());
    }

    #[test]
    fn knows_what_not_to_move() {
        let sv = vec![r"d:\tool\svc.exe -run".to_string()];
        assert!(blocker("Tool", Path::new(r"D:\Tool"), &sv).is_some());
        assert!(blocker("Tool 2", Path::new(r"D:\Tool2"), &sv).is_none());
        assert!(blocker("VALORANT", Path::new(r"C:\Riot Games\VALORANT"), &[]).is_some());
        assert!(blocker("Krita", Path::new(r"C:\Program Files\Krita"), &[]).is_none());
    }

    #[test]
    fn undoes_a_move_cut_short() {
        let tmp = tempfile::tempdir().unwrap();
        let p = |n: &str| tmp.path().join(n);
        let m = |id: &str| Migration {
            id: id.into(),
            name: "App".into(),
            from: p("App").to_string_lossy().into(),
            to: p("Copy").to_string_lossy().into(),
            old: p("App.sm-old").to_string_lossy().into(),
            size: 0,
            at: 1,
            state: State::Linked,
            manifest: None,
        };
        let copy = || {
            fs::create_dir_all(p("Copy")).unwrap();
            fs::write(p("Copy").join("a"), "a").unwrap();
        };
        fs::create_dir_all(p("App")).unwrap();
        fs::write(p("App").join("a"), "a").unwrap();
        // Stopped before the rename.
        copy();
        save(&m("1"), &p("j")).unwrap();
        rollback("1", &p("j")).unwrap();
        assert!(p("App").join("a").is_file() && !p("Copy").exists());
        // Stopped between the rename and the link: the old copy must survive "it works".
        copy();
        fs::rename(p("App"), p("App.sm-old")).unwrap();
        save(&m("2"), &p("j")).unwrap();
        assert!(finish("2", &p("j")).is_err() && p("App.sm-old").join("a").is_file());
        rollback("2", &p("j")).unwrap();
        assert!(p("App").join("a").is_file() && !p("Copy").exists());
    }

    #[test]
    fn moves_a_steam_game_and_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b, j) = (tmp.path().join("a"), tmp.path().join("b"), tmp.path().join("j"));
        let game = a.join("steamapps").join("common").join("Game");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(b.join("steamapps")).unwrap();
        fs::write(game.join("game.exe"), b"exe").unwrap();
        let manifest = a.join("steamapps").join("appmanifest_5.acf");
        let state = |n: u32| format!("\"AppState\"\n{{\n\"appid\" \"5\"\n\"StateFlags\" \"{n}\"\n}}");
        let go = |now| steam_move("Game", &game, "5", &b, &j, now, &Progress::default());

        fs::write(&manifest, state(1028)).unwrap();
        assert!(go(1).is_err(), "mid-update");
        fs::write(&manifest, state(4)).unwrap();
        let m = go(2).unwrap();
        assert!(!game.exists() && !manifest.exists() && Path::new(&m.to).join("game.exe").is_file() && b.join("steamapps").join("appmanifest_5.acf").is_file());
        rollback("2", &j).unwrap();
        assert!(game.join("game.exe").is_file() && manifest.is_file() && !Path::new(&m.to).exists() && !b.join("steamapps").join("appmanifest_5.acf").exists());
        go(3).unwrap();
        finish("3", &j).unwrap();
        assert_eq!(fs::read_dir(a.join("steamapps")).unwrap().count(), 1, "only `common` is left");
    }

    #[cfg(windows)]
    #[test]
    fn moves_links_and_rolls_back() {
        // Both ends on the same drive is refused, so this exercises the parts that need no second drive.
        let tmp = tempfile::Builder::new().prefix("mig-test").tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let app = tmp.path().join("App");
        fs::create_dir_all(app.join("data/empty")).unwrap();
        fs::write(app.join("app.exe"), b"exe").unwrap();
        fs::write(app.join("data/x.pak"), vec![1u8; 4096]).unwrap();
        let p = Progress::default();
        let err = migrate("App", &app, tmp.path(), &tmp.path().join("j"), 1, &p).unwrap_err();
        assert!(err.to_string().contains("different drive"));
        assert_eq!(listing(&app).unwrap().len(), 2);

        // Link and roll back by hand, the way `migrate` would.
        let dest = tmp.path().join("Moved");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("app.exe"), b"exe").unwrap();
        let old = tmp.path().join("App.sm-old");
        fs::rename(&app, &old).unwrap();
        junction(&app, &dest).unwrap();
        assert_eq!(fs::read(app.join("app.exe")).unwrap(), b"exe", "the junction leads to the copy");
        let m = Migration {
            id: "7".into(),
            name: "App".into(),
            from: app.to_string_lossy().into(),
            to: dest.to_string_lossy().into(),
            old: old.to_string_lossy().into(),
            size: 0,
            at: 7,
            state: State::Linked,
            manifest: None,
        };
        let j = tmp.path().join("j");
        save(&m, &j).unwrap();
        let back = rollback("7", &j).unwrap();
        assert_eq!(back.state, State::RolledBack);
        assert!(app.join("data/x.pak").is_file() && !dest.exists() && !old.exists());
    }
}
