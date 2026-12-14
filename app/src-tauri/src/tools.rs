//! Commands for the junk cleaner, duplicate finder, leftover detector and app migration.

use crate::{AppState, now, result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use tauri::{AppHandle, Manager, State};
use wsm_core::data::{self, Leftover};
use wsm_core::dupes::{self, Group};
use wsm_core::junk::{self, Cleaned, Junk};
use wsm_core::migrate::{self, Migration};
use wsm_core::owners::Source;
use wsm_core::scan::{Kind, Node};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn data_dir(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(err)?.join(name))
}

// ---- Junk ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JunkView {
    spots: Vec<Junk>,
    /// Bytes and items in the Recycle Bins of all drives.
    bin: (u64, u64),
    admin: bool,
}

#[tauri::command]
pub async fn junk_find(state: State<'_, AppState>) -> Result<JunkView, String> {
    let spots = tauri::async_runtime::spawn_blocking(junk::find).await.map_err(err)?;
    state.0.lock().unwrap().junk = spots.clone();
    Ok(JunkView { spots, bin: recycle_bin_size(), admin: crate::is_admin() })
}

/// Empties the chosen spots (by id from the last `junk_find`) for good.
#[tauri::command]
pub async fn junk_clean(ids: Vec<String>, app: AppHandle, state: State<'_, AppState>) -> Result<Cleaned, String> {
    let admin = crate::is_admin();
    let mut paths: Vec<String> = {
        let s = state.0.lock().unwrap();
        s.junk.iter().filter(|j| ids.contains(&j.id) && (admin || !j.admin)).flat_map(|j| j.paths.clone()).collect()
    };
    paths.retain(|p| crate::keep::check(&app, p).is_ok());
    tauri::async_runtime::spawn_blocking(move || junk::clean(&paths)).await.map_err(err)
}

/// Size and item count of the Recycle Bin on all drives. Gives up after 3 s: some drives
/// (cloud and network ones) can keep the query waiting, and the Junk tab must not hang on it.
fn recycle_bin_size() -> (u64, u64) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(query_recycle_bin());
    });
    rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or((0, 0))
}

fn query_recycle_bin() -> (u64, u64) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
        let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, i64Size: 0, i64NumItems: 0 };
        // SAFETY: a null root means all drives; `info` is sized as the API requires.
        if unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) } == 0 {
            return (info.i64Size as u64, info.i64NumItems as u64);
        }
    }
    (0, 0)
}

/// Empties the Recycle Bin. Windows asks the user first.
#[tauri::command]
pub fn empty_recycle_bin() -> Result<(), String> {
    #[cfg(windows)]
    {
        // SAFETY: null window and root: all drives, with Windows' own confirmation.
        let r = unsafe { windows_sys::Win32::UI::Shell::SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), 0) };
        // S_OK, or the user said no / the bin was already empty.
        if r != 0 && r != 0x8000_FFFFu32 as i32 && r != 0x8007_04C7u32 as i32 {
            return Err(format!("Windows could not empty the Recycle Bin (0x{r:08X})."));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    Err("Only available on Windows.".into())
}

// ---- Duplicates ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DupeStatus {
    running: bool,
    read: u64,
    total: u64,
    groups: Option<Vec<Group>>,
}

#[tauri::command]
pub fn dupes_start(min_mb: u64, app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let r = result(&state)?;
    let mut s = state.0.lock().unwrap();
    if s.dupes_running {
        return Err("Already looking for duplicates.".into());
    }
    let p = Arc::new(dupes::Progress::default());
    s.dupes_progress = p.clone();
    s.dupes_running = true;
    s.dupes = None;
    drop(s);
    std::thread::spawn(move || {
        let groups = dupes::find(&r, min_mb << 20, &p);
        let state = app.state::<AppState>();
        let mut s = state.0.lock().unwrap();
        s.dupes_running = false;
        if !p.cancel.load(Relaxed) {
            s.allowed.extend(groups.iter().flat_map(|g| g.files.iter().map(|c| c.path.clone())));
            s.dupes = Some(groups);
        }
    });
    Ok(())
}

#[tauri::command]
pub fn dupes_status(state: State<AppState>) -> DupeStatus {
    let s = state.0.lock().unwrap();
    DupeStatus { running: s.dupes_running, read: s.dupes_progress.read.load(Relaxed), total: s.dupes_progress.total.load(Relaxed), groups: s.dupes.clone() }
}

#[tauri::command]
pub fn dupes_cancel(state: State<AppState>) {
    state.0.lock().unwrap().dupes_progress.cancel.store(true, Relaxed);
}

// ---- Leftovers ----

#[tauri::command(async)]
pub fn leftovers(state: State<AppState>) -> Result<Vec<Leftover>, String> {
    let mut list = data::leftovers(&*result(&state)?, now());
    list.retain(|l| Path::new(&l.path).exists());
    state.0.lock().unwrap().allowed.extend(list.iter().map(|l| l.path.clone()));
    Ok(list)
}

// ---- Migration ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Movable {
    owner: u32,
    name: String,
    root: String,
    source: Source,
    size: u64,
    last_used: u64,
    /// Epic moves its own games: the app guides instead of moving.
    launcher: bool,
    /// Why moving it could break it: then it is not offered.
    blocked: Option<&'static str>,
    /// Suggested by the balancer to bring this drive under the target fill.
    suggested: bool,
}

fn installs(root: &Node, out: &mut Vec<(u32, u64, u64)>) {
    if let Kind::Owner(i) = root.kind {
        if root.children.is_empty() {
            out.push((i, root.size, root.modified));
            return;
        }
    }
    root.children.iter().filter(|c| c.kind != Kind::File).for_each(|c| installs(c, out));
}

/// Installed apps in the scan that could move, biggest first, with the balancer's picks
/// for bringing the scanned drive down to `target` fill (0..1).
#[tauri::command(async)]
pub fn movable(target: f64, app: AppHandle, state: State<AppState>) -> Result<Vec<Movable>, String> {
    let r = result(&state)?;
    let mut apps = vec![];
    installs(&r.root, &mut apps);
    let services = migrate::service_paths();
    let blocked = |i: u32| migrate::blocker(&r.owners[i as usize].name, Path::new(&r.owners[i as usize].root), &services);
    apps.retain(|a| r.owners.get(a.0 as usize).is_some_and(|o| !o.root.is_empty() && o.source != Source::Store && Path::new(&o.root).exists()));
    for a in apps.iter_mut() {
        a.2 = r.owners[a.0 as usize].last_used.unwrap_or(a.2);
    }
    let disks = sysinfo::Disks::new_with_refreshed_list().map_err(err)?;
    let drive = r.root_path.chars().take(2).collect::<String>().to_uppercase();
    let free_to_go: Vec<_> = apps.iter().copied().filter(|a| blocked(a.0).is_none() && crate::keep::check(&app, &r.owners[a.0 as usize].root).is_ok()).collect();
    let picks = disks
        .iter()
        .find(|d| d.mount_point().to_string_lossy().to_uppercase().starts_with(&drive))
        .map(|d| migrate::balance(&free_to_go, d.available_space(), d.total_space(), target))
        .unwrap_or_default();
    let mut out: Vec<Movable> = apps
        .iter()
        .map(|&(i, size, used)| {
            let o = &r.owners[i as usize];
            Movable {
                owner: i,
                name: o.name.clone(),
                root: o.root.clone(),
                source: o.source,
                size,
                last_used: used,
                launcher: o.source == Source::Epic,
                blocked: blocked(i),
                suggested: picks.contains(&i),
            }
        })
        .collect();
    out.sort_by(|a, b| b.suggested.cmp(&a.suggested).then(b.size.cmp(&a.size)));
    Ok(out)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveStatus {
    running: bool,
    name: String,
    copied: u64,
    total: u64,
    /// The finished move, or why it failed.
    done: Option<Result<Migration, String>>,
}

/// The Steam library on the drive of `dest`.
fn steam_library_on(dest: &str) -> Result<PathBuf, String> {
    let drive = dest.chars().take(2).collect::<String>().to_lowercase();
    #[cfg(windows)]
    let libs = wsm_core::owners::steam_libraries();
    #[cfg(not(windows))]
    let libs: Vec<PathBuf> = vec![];
    libs.into_iter()
        .find(|l| l.to_string_lossy().to_lowercase().starts_with(&drive))
        .ok_or_else(|| format!("Steam has no library on {}. Add one in Steam: Settings, Storage.", drive.to_uppercase()))
}

/// Closes Steam, runs `f`, and opens Steam again if it was open. Steam rewrites its game list
/// while running, so a game can only change library with Steam closed.
fn without_steam<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    #[cfg(windows)]
    {
        if wsm_core::owners::steam_game_running() {
            return Err("Close the game you are playing first.".into());
        }
        let exe = wsm_core::owners::steam_libraries().first().map(|l| l.join("steam.exe")).ok_or("Steam was not found.")?;
        let was_open = crate::ram::running("steam.exe");
        if was_open {
            crate::shell_open("open", exe.as_os_str(), "-shutdown")?;
            let t = std::time::Instant::now();
            while crate::ram::running("steam.exe") {
                if t.elapsed().as_secs() > 60 {
                    return Err("Steam did not close. Close it and try again.".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }
        let r = f();
        if was_open {
            // Explorer needs backslashes; Steam records its path with forward ones.
            let _ = crate::ram::launch(&exe.to_string_lossy().replace('/', "\\"));
        }
        r
    }
    #[cfg(not(windows))]
    f()
}

#[tauri::command]
pub fn migrate_start(owner: u32, dest: String, app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let r = result(&state)?;
    let o = r.owners.get(owner as usize).ok_or("App not found.")?.clone();
    if o.root.is_empty() || matches!(o.source, Source::Store | Source::Epic) {
        return Err("Move this one with its launcher.".into());
    }
    crate::keep::check(&app, &o.root)?;
    if let Some(why) = migrate::blocker(&o.name, Path::new(&o.root), &migrate::service_paths()) {
        return Err(format!("This app is safer where it is. {why}"));
    }
    if crate::ram::running_in(Path::new(&o.root)) {
        return Err(format!("{} is open. Close it first.", o.name));
    }
    let steam_library = (o.source == Source::Steam).then(|| steam_library_on(&dest)).transpose()?;
    let mut apps = vec![];
    installs(&r.root, &mut apps);
    let size = apps.iter().find(|a| a.0 == owner).map(|a| a.1).ok_or("That app is not in this scan.")?;
    let dest_root = PathBuf::from(&dest);
    let disks = sysinfo::Disks::new_with_refreshed_list().map_err(err)?;
    let disk = disks
        .iter()
        .find(|d| dest.to_uppercase().starts_with(&d.mount_point().to_string_lossy().to_uppercase()))
        .ok_or("Pick a folder on one of your drives.")?;
    if disk.is_removable() || crate::is_cloud_drive(disk) {
        return Err("Pick a drive that is always connected: apps stop working without theirs.".into());
    }
    let free = disk.available_space();
    if free < size + (2 << 30) {
        return Err(format!("Not enough room there: {} GB free, the app needs {} GB plus 2 GB spare.", free >> 30, (size >> 30) + 1));
    }
    let journal = data_dir(&app, "migrations")?;
    let mut s = state.0.lock().unwrap();
    if s.move_running {
        return Err("Another move is running.".into());
    }
    let p = Arc::new(migrate::Progress::default());
    s.move_progress = p.clone();
    s.move_running = true;
    s.move_name = o.name.clone();
    s.move_done = None;
    drop(s);
    std::thread::spawn(move || {
        let r = match steam_library {
            Some(lib) => without_steam(|| {
                let id = o.uninstall.as_deref().and_then(|u| u.rsplit('/').next()).unwrap_or_default();
                migrate::steam_move(&o.name, Path::new(&o.root), id, &lib, &journal, now(), &p).map_err(err)
            }),
            None => migrate::migrate(&o.name, Path::new(&o.root), &dest_root, &journal, now(), &p).map_err(err),
        };
        let state = app.state::<AppState>();
        let mut s = state.0.lock().unwrap();
        s.move_running = false;
        s.move_done = Some(r);
    });
    Ok(())
}

#[tauri::command]
pub fn migrate_status(state: State<AppState>) -> MoveStatus {
    let s = state.0.lock().unwrap();
    MoveStatus {
        running: s.move_running,
        name: s.move_name.clone(),
        copied: s.move_progress.copied.load(Relaxed),
        total: s.move_progress.total.load(Relaxed),
        done: s.move_done.clone(),
    }
}

#[tauri::command]
pub fn migrate_cancel(state: State<AppState>) {
    state.0.lock().unwrap().move_progress.cancel.store(true, Relaxed);
}

#[tauri::command]
pub fn migrate_history(app: AppHandle) -> Result<Vec<Migration>, String> {
    Ok(migrate::history(&data_dir(&app, "migrations")?))
}

/// Starts a moved app from its new place, to see that it works.
#[tauri::command]
pub fn migrate_try(id: String, app: AppHandle) -> Result<(), String> {
    let m = migrate::load(&id, &data_dir(&app, "migrations")?).map_err(err)?;
    if let Some((manifest, _)) = &m.manifest {
        let game = Path::new(manifest).file_stem().and_then(|s| s.to_str()).and_then(|s| s.strip_prefix("appmanifest_")).ok_or("Steam was not found.")?;
        return crate::ram::launch(&format!("steam://rungameid/{game}"));
    }
    // Through the old place, as its shortcuts do.
    let exe = crate::icons::main_exe(Path::new(&m.from)).ok_or("No program found there. Start it the way you always do.")?;
    crate::ram::launch(&exe)
}

#[tauri::command]
pub async fn migrate_finish(id: String, app: AppHandle) -> Result<Migration, String> {
    let dir = data_dir(&app, "migrations")?;
    tauri::async_runtime::spawn_blocking(move || migrate::finish(&id, &dir)).await.map_err(err)?.map_err(err)
}

#[tauri::command]
pub async fn migrate_rollback(id: String, app: AppHandle) -> Result<Migration, String> {
    let dir = data_dir(&app, "migrations")?;
    tauri::async_runtime::spawn_blocking(move || {
        let go = || migrate::rollback(&id, &dir).map_err(err);
        if migrate::load(&id, &dir).map_err(err)?.manifest.is_some() { without_steam(go) } else { go() }
    })
    .await
    .map_err(err)?
}
