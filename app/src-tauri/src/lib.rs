//! Tauri commands: thin glue between the UI and `wsm-core`.

mod ai;
mod cloud;
mod grown;
mod icons;
mod keep;
mod learn;
mod preview;
mod ram;
mod single;
mod tools;
mod update;
mod watch;

use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Manager, State};
use wsm_core::owners::{self, Owner};
use wsm_core::scan::{self, Kind, Method, Node, Progress, ScanResult};
use wsm_core::sort::{self, Move, Run};
use wsm_core::suggest::{self, Suggestion};

#[derive(Default)]
pub(crate) struct AppState(pub(crate) Mutex<Inner>);

#[derive(Default)]
pub(crate) struct Inner {
    result: Option<Arc<ScanResult>>,
    progress: Arc<Progress>,
    running: bool,
    started: Option<Instant>,
    elapsed_ms: u64,
    path: String,
    /// When the result shown was read.
    read_at: Option<Instant>,
    /// The last read of each drive.
    drives: HashMap<String, Arc<Look>>,
    /// Last suggestions shown: only these may be recycled or uninstalled.
    suggestions: Vec<Suggestion>,
    /// Last autosort plan shown: runs pick from it by index.
    plan: Vec<Move>,
    /// What each sort preset would move: on every drive (key ""), and in each cloud folder read so far.
    plans: HashMap<String, HashMap<&'static str, Vec<Move>>>,
    /// Paths shown as duplicates or leftovers: the Recycle Bin command accepts only these
    /// (and suggested files).
    pub(crate) allowed: std::collections::HashSet<String>,
    pub(crate) junk: Vec<wsm_core::junk::Junk>,
    pub(crate) dupes: Option<Vec<wsm_core::dupes::Group>>,
    pub(crate) dupes_running: bool,
    pub(crate) dupes_progress: Arc<wsm_core::dupes::Progress>,
    pub(crate) move_running: bool,
    pub(crate) move_name: String,
    pub(crate) move_progress: Arc<wsm_core::migrate::Progress>,
    pub(crate) move_done: Option<Result<wsm_core::migrate::Migration, String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Drive {
    mount: String,
    label: String,
    fs: String,
    total: u64,
    free: u64,
    removable: bool,
    /// Google Drive's own drive letter: it shows the cloud, not a disk.
    cloud: bool,
}

/// Google Drive mounts as a local disk and repeats the size of the one holding its cache.
pub(crate) fn is_cloud_drive(d: &sysinfo::Disk) -> bool {
    d.name() == "Google Drive"
}

#[tauri::command(async)]
fn list_drives() -> Result<Vec<Drive>, String> {
    let disks = sysinfo::Disks::new_with_refreshed_list().map_err(|e| e.to_string())?;
    let mut v: Vec<Drive> = disks
        .iter()
        .map(|d| Drive {
            mount: d.mount_point().to_string_lossy().into(),
            label: d.name().to_string_lossy().into(),
            fs: d.file_system().to_string_lossy().into(),
            total: d.total_space(),
            free: d.available_space(),
            removable: d.is_removable(),
            cloud: is_cloud_drive(d),
        })
        .collect();
    v.sort_by(|a, b| a.mount.cmp(&b.mount));
    Ok(v)
}

/// One read of a folder or drive, kept so every page that needs it uses the same one.
struct Look {
    result: Arc<ScanResult>,
    progress: Arc<Progress>,
    elapsed_ms: u64,
    at: Instant,
}

/// Older reads of a drive are done again when a page asks for that drive.
const FRESH: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

/// Whole drives are kept; single folders are quick to read again.
fn is_drive(path: &Path) -> bool {
    path.parent().is_none()
}

fn recent(app: &AppHandle, root: &Path) -> Option<Arc<Look>> {
    app.state::<AppState>().0.lock().unwrap().drives.get(&owners::path_key(root)).filter(|l| l.at.elapsed() < FRESH).cloned()
}

/// Reads `root`, or hands out the last read of that drive unless `fresh`. None when cancelled.
fn look(app: &AppHandle, root: &Path, progress: &Arc<Progress>, fresh: bool) -> Option<Arc<Look>> {
    // Two pages asking for drives: the second waits and finds the first one's read.
    static READING: Mutex<()> = Mutex::new(());
    let _one = is_drive(root).then(|| READING.lock().unwrap_or_else(|e| e.into_inner()));
    if let Some(l) = (!fresh).then(|| recent(app, root)).flatten() {
        return Some(l);
    }
    if progress.cancel.load(Relaxed) {
        return None;
    }
    let at = Instant::now();
    let result = scan::scan(root, owners::detect(), progress);
    if progress.cancel.load(Relaxed) {
        return None;
    }
    grown::remember(app, &result);
    let l = Arc::new(Look { result: Arc::new(result), progress: progress.clone(), elapsed_ms: at.elapsed().as_millis() as u64, at: Instant::now() });
    if is_drive(root) {
        let state = app.state::<AppState>();
        let mut s = state.0.lock().unwrap();
        s.plans.remove("");
        let old = s.drives.insert(owners::path_key(root), l.clone());
        drop(s);
        drop(old); // a million files: not while others wait for the lock
    }
    Some(l)
}

impl Inner {
    fn show(&mut self, l: &Look) {
        self.running = false;
        self.progress = l.progress.clone();
        self.elapsed_ms = l.elapsed_ms;
        self.read_at = Some(l.at);
        self.result = Some(l.result.clone());
    }
}

/// `fresh`: read the disk again even when this drive was read before.
#[tauri::command(async)]
fn start_scan(path: String, fresh: bool, app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let root = PathBuf::from(&path);
    if !root.is_dir() {
        return Err(format!("{path} is not a folder."));
    }
    let known = (!fresh).then(|| recent(&app, &root)).flatten();
    let mut s = state.0.lock().unwrap();
    if s.running {
        return Err("A scan is already running.".into());
    }
    if let (Some(l), Some(r)) = (&known, &s.result) {
        if Arc::ptr_eq(&l.result, r) {
            return Ok(());
        }
    }
    let progress = Arc::new(Progress::default());
    // Everything that came from the result shown goes with it; what was read of the drives stays.
    let next = Inner { progress: progress.clone(), running: true, started: Some(Instant::now()), path, plans: std::mem::take(&mut s.plans), drives: std::mem::take(&mut s.drives), ..Default::default() };
    let old = std::mem::replace(&mut *s, next);
    if let Some(l) = &known {
        s.show(l);
    }
    drop(s);
    drop(old);
    if known.is_some() {
        return Ok(());
    }

    std::thread::spawn(move || {
        let found = look(&app, &root, &progress, fresh);
        let state = app.state::<AppState>();
        let mut s = state.0.lock().unwrap();
        s.running = false;
        if let Some(l) = found {
            s.show(&l);
        }
    });
    Ok(())
}

#[tauri::command]
fn cancel_scan(state: State<AppState>) {
    state.0.lock().unwrap().progress.cancel.store(true, Relaxed);
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    running: bool,
    path: String,
    files: u64,
    bytes: u64,
    skipped: u64,
    elapsed_ms: u64,
    has_result: bool,
    /// Minutes since the result shown was read.
    age: u64,
    /// How the last finished scan read the disk.
    method: Option<Method>,
    /// Running elevated: the fast MFT scan is available.
    admin: bool,
    /// Why the fast scan was not used, when it was tried and failed.
    fallback: Option<String>,
}

#[tauri::command]
fn scan_status(state: State<AppState>) -> Status {
    let s = state.0.lock().unwrap();
    let p = &s.progress;
    Status {
        running: s.running,
        path: s.path.clone(),
        files: p.files.load(Relaxed),
        bytes: p.bytes.load(Relaxed),
        skipped: p.skipped.load(Relaxed),
        elapsed_ms: if s.running { s.started.map_or(0, |t| t.elapsed().as_millis() as u64) } else { s.elapsed_ms },
        has_result: s.result.is_some(),
        age: s.read_at.map_or(0, |t| t.elapsed().as_secs() / 60),
        method: s.result.as_ref().map(|r| r.method),
        admin: is_admin(),
        fallback: s.result.as_ref().and_then(|r| r.fallback.clone()),
    }
}

pub(crate) fn is_admin() -> bool {
    #[cfg(windows)]
    // SAFETY: no arguments; only reads the process token.
    return unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 };
    #[cfg(not(windows))]
    false
}

/// Opens `file` with `params` through the shell, which shows the elevation prompt when the program needs it.
#[cfg(windows)]
pub(crate) fn shell_open(verb: &str, file: &std::ffi::OsStr, params: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain([0]).collect() };
    let (verb, file, params) = (wide(verb.as_ref()), wide(file), wide(params.as_ref()));
    // SAFETY: all strings are NUL-terminated and outlive the call.
    let r = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    // Values up to 32 are errors; the user saying no to the prompt is one of them.
    if r as usize <= 32 { Err("Windows did not start it.".into()) } else { Ok(()) }
}

/// Starts this app again elevated (Windows asks the user) and closes this copy.
#[tauri::command]
fn relaunch_as_admin(app: AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        shell_open("runas", exe.as_os_str(), single::REPLACE)?;
        app.exit(0);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("Only available on Windows.".into())
    }
}

pub(crate) fn result(state: &State<AppState>) -> Result<Arc<ScanResult>, String> {
    state.0.lock().unwrap().result.clone().ok_or_else(|| "No scan yet.".into())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NodeView<'a> {
    name: &'a str,
    size: u64,
    files: u64,
    modified: u64,
    kind: Kind,
    owner: Option<&'a Owner>,
    has_children: bool,
    children: Vec<NodeView<'a>>,
    /// Children left out of `children` (too many to draw).
    hidden: usize,
}

/// Children shown for a node at `depth` that is the `rank`-th largest among its siblings:
/// the full list at the top, then three treemap levels for the big items only.
fn limit(depth: usize, rank: usize) -> usize {
    match depth {
        0 => 300,
        1 if rank < 60 => 24,
        2 if rank < 12 => 10,
        _ => 0,
    }
}

fn node_view<'a>(n: &'a Node, owners: &'a [Owner], depth: usize, rank: usize) -> NodeView<'a> {
    let limit = limit(depth, rank);
    NodeView {
        name: &n.name,
        size: n.size,
        files: n.files,
        modified: n.modified,
        kind: n.kind,
        owner: match n.kind {
            Kind::Owner(i) | Kind::Data(i) => owners.get(i as usize),
            _ => None,
        },
        has_children: !n.children.is_empty(),
        children: n.children.iter().take(limit).enumerate().map(|(r, c)| node_view(c, owners, depth + 1, r)).collect(),
        hidden: n.children.len().saturating_sub(limit),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    /// Full filesystem path of the node shown.
    full_path: String,
    /// Names from the scan root down to the node shown.
    crumbs: Vec<String>,
    node: serde_json::Value,
}

/// The node reached by following child indexes from the scan root, two levels deep.
#[tauri::command(async)]
fn view(path: Vec<u32>, state: State<AppState>) -> Result<View, String> {
    let r = result(&state)?;
    let mut n = &r.root;
    let mut full = PathBuf::from(&r.root_path);
    let mut crumbs = vec![r.root.name.to_string()];
    for &i in &path {
        n = n.children.get(i as usize).ok_or("That folder is no longer in the scan.")?;
        full.push(&*n.name);
        crumbs.push(n.name.to_string());
    }
    let node = serde_json::to_value(node_view(n, &r.owners, 0, 0)).map_err(|e| e.to_string())?;
    Ok(View { full_path: full.to_string_lossy().into(), crumbs, node })
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct OwnerRow<'a> {
    owner: Option<&'a Owner>,
    /// Install folder size.
    size: u64,
    /// AppData, ProgramData and saved-game folders of this app.
    data_size: u64,
    files: u64,
    modified: u64,
    /// Child indexes from the scan root to the install folder (else its largest data folder), for `view`.
    path: Vec<u32>,
}

/// Every app and game found in the scan with its install and data sizes, largest first.
#[tauri::command(async)]
fn owner_list(state: State<AppState>) -> Result<serde_json::Value, String> {
    fn collect<'a>(n: &'a Node, path: &mut Vec<u32>, rows: &mut BTreeMap<u32, OwnerRow<'a>>) {
        if let Kind::Owner(i) | Kind::Data(i) = n.kind {
            let row = rows.entry(i).or_default();
            if let Kind::Owner(_) = n.kind {
                row.size += n.size;
                row.path = path.clone();
            } else {
                if row.size == 0 && n.size > row.data_size {
                    row.path = path.clone();
                }
                row.data_size += n.size;
            }
            row.files += n.files;
            row.modified = row.modified.max(n.modified);
        }
        for (i, c) in n.children.iter().enumerate().filter(|(_, c)| c.kind != Kind::File) {
            path.push(i as u32);
            collect(c, path, rows);
            path.pop();
        }
    }
    let r = result(&state)?;
    let mut rows = BTreeMap::new();
    collect(&r.root, &mut vec![], &mut rows);
    let mut rows: Vec<OwnerRow> = rows
        .into_iter()
        .map(|(i, mut row)| {
            row.owner = r.owners.get(i as usize);
            row
        })
        .collect();
    rows.sort_by(|a, b| (b.size + b.data_size).cmp(&(a.size + a.data_size)));
    serde_json::to_value(rows).map_err(|e| e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KindRow<'a> {
    kind: &'static str,
    size: u64,
    count: usize,
    /// The biggest ones.
    items: Vec<KindItem<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KindItem<'a> {
    name: &'a str,
    path: String,
    /// For `view`.
    at: Vec<u32>,
    size: u64,
    files: u64,
    modified: u64,
    kind: Kind,
    owner: Option<&'a Owner>,
}

impl<'a> KindItem<'a> {
    fn new(r: &'a ScanResult, n: &'a Node, path: String, at: Vec<u32>, size: u64) -> Self {
        let owner = match n.kind {
            Kind::Owner(o) | Kind::Data(o) => r.owners.get(o as usize),
            _ => None,
        };
        KindItem { name: &n.name, path, at, size, files: n.files, modified: n.modified, kind: n.kind, owner }
    }
}

/// How many things in the last scan have `query` in their name, and the best ones.
#[tauri::command]
async fn find_files(query: String, app: AppHandle) -> Result<serde_json::Value, String> {
    let r = result(&app.state())?;
    tauri::async_runtime::spawn_blocking(move || {
        let (count, hits) = wsm_core::find::find(&r, &query, 200);
        let items: Vec<_> = hits.into_iter().map(|h| KindItem::new(&r, h.node, h.path, h.at, h.node.size)).collect();
        serde_json::json!({ "count": count, "items": items })
    })
    .await
    .map_err(|e| e.to_string())
}

/// The scan by kind (games, apps, photos...) instead of by folder.
#[tauri::command]
async fn by_kind(app: AppHandle) -> Result<serde_json::Value, String> {
    let r = result(&app.state())?;
    tauri::async_runtime::spawn_blocking(move || {
        let rows: Vec<KindRow> = wsm_core::kinds::by_kind(&r)
            .into_iter()
            .map(|(kind, size, items)| KindRow {
                kind,
                size,
                count: items.len(),
                items: items
                    .into_iter()
                    .take(200)
                    .map(|i| KindItem::new(&r, i.node, i.path, i.at, i.size))
                    .collect(),
            })
            .collect();
        serde_json::to_value(rows).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Apps, games and loose files worth deleting, best first.
#[tauri::command(async)]
fn suggestions(stale_days: u64, app: AppHandle, state: State<AppState>) -> Result<Vec<Suggestion>, String> {
    let mut list = suggest::suggest(&*result(&state)?, now(), stale_days);
    let locked = keep::get(&app).locked;
    // The read may be older than the last clean up.
    list.retain(|s| !wsm_core::zones::within(Path::new(&s.path), &locked) && Path::new(&s.path).exists());
    state.0.lock().unwrap().suggestions = list.clone();
    Ok(list)
}

/// Sends suggested files and folders to the Recycle Bin. Windows asks before deleting
/// anything too big for the bin for good.
#[tauri::command]
async fn recycle(paths: Vec<String>, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    paths.iter().try_for_each(|p| keep::check(&app, p))?;
    {
        let s = state.0.lock().unwrap();
        // Only what was suggested: never an app's own files, never a protected zone.
        let ok = |p: &String| s.allowed.contains(p) || s.suggestions.iter().any(|x| x.owner.is_none() && &x.path == p);
        if let Some(p) = paths.iter().find(|p| !ok(p) || wsm_core::zones::protected(Path::new(p)) && !s.allowed.contains(*p)) {
            return Err(format!("{p} is not on the suggestion list."));
        }
    }
    let done = paths.clone();
    tauri::async_runtime::spawn_blocking(move || to_recycle_bin(&paths)).await.map_err(|e| e.to_string())??;
    let mut s = state.0.lock().unwrap();
    s.suggestions.retain(|x| !done.contains(&x.path));
    s.allowed.retain(|x| !done.contains(x));
    Ok(())
}

#[cfg(windows)]
pub(crate) fn to_recycle_bin(paths: &[String]) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW};
    // A list of NUL-terminated paths, ended by one more NUL.
    let mut from: Vec<u16> = paths.iter().flat_map(|p| p.encode_utf16().chain([0])).collect();
    from.push(0);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: std::ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        pTo: std::ptr::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_WANTNUKEWARNING) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: std::ptr::null(),
    };
    // SAFETY: `from` is double-NUL-terminated and outlives the call.
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 {
        Err(format!("Windows could not move them to the Recycle Bin (code {r})."))
    } else if op.fAnyOperationsAborted != 0 {
        Err("Cancelled.".into())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub(crate) fn to_recycle_bin(_: &[String]) -> Result<(), String> {
    Err("Only available on Windows.".into())
}

/// Runs a suggested app's own uninstaller (Steam's for its games).
#[tauri::command]
fn uninstall(owner: u32, app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let s = state.0.lock().unwrap();
    if !s.suggestions.iter().any(|x| x.owner == Some(owner)) {
        return Err("That app is not on the suggestion list.".into());
    }
    let o = s.result.as_ref().and_then(|r| r.owners.get(owner as usize)).ok_or("App not found.")?;
    keep::check(&app, &o.root)?;
    let cmd = o.uninstall.as_deref().ok_or_else(|| format!("{} has no uninstaller. Remove it from its launcher.", o.name))?;
    let (file, params) = split_command(cmd);
    #[cfg(windows)]
    return shell_open("open", file.as_ref(), params);
    #[cfg(not(windows))]
    Err(format!("Only available on Windows ({file} {params})."))
}

/// `"C:\a b\x.exe" /S` or `MsiExec.exe /X{..}` into program and arguments.
fn split_command(cmd: &str) -> (&str, &str) {
    let cmd = cmd.trim();
    if let Some(rest) = cmd.strip_prefix('"') {
        let end = rest.find('"').unwrap_or(rest.len());
        return (&rest[..end], rest.get(end + 1..).unwrap_or("").trim());
    }
    match cmd.to_ascii_lowercase().find(".exe") {
        Some(i) => (&cmd[..i + 4], cmd[i + 4..].trim()),
        None => (cmd, ""),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PresetView {
    id: &'static str,
    label: &'static str,
    /// Where files go. Those on another drive stay there, in its own `Files`, unless `chosen`.
    folder: String,
    chosen: bool,
}

pub(crate) fn profile() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()
}

/// The one folder everything is sorted into: the user's pick, else `Files` on the Desktop. A Desktop
/// that OneDrive uploads is no place for gigabytes: then it is `Files` on the drive itself.
pub(crate) fn root(app: &AppHandle) -> PathBuf {
    watch::settings(app).root.map(PathBuf::from).unwrap_or_else(|| {
        let desktop = app.path().desktop_dir().unwrap_or_else(|_| profile().join("Desktop"));
        if desktop.to_string_lossy().to_lowercase().contains("onedrive") {
            return PathBuf::from(profile().to_string_lossy().get(..3).unwrap_or(r"C:\")).join(sort::HOME);
        }
        desktop.join(sort::HOME)
    })
}

#[tauri::command]
fn sort_presets(app: AppHandle) -> Vec<PresetView> {
    let (root, dests) = (root(&app), watch::settings(&app).dests);
    let drive = root.to_string_lossy().get(..2).map(str::to_uppercase).unwrap_or_default();
    (sort::PRESETS.iter().map(|p| (p.id, p.label)))
        .chain([("names", "By name"), ("ai", "Ask an AI")])
        .map(|(id, label)| PresetView { id, label, folder: sort::target(id, &drive, &dests, &root).to_string_lossy().into(), chosen: dests.contains_key(id) })
        .collect()
}

#[derive(Serialize)]
struct Root {
    folder: String,
    /// False until the user said where files should go.
    chosen: bool,
}

#[tauri::command]
fn sort_root(app: AppHandle) -> Root {
    Root { folder: root(&app).to_string_lossy().into(), chosen: watch::settings(&app).root.is_some() }
}

/// Sorts everything into `folder` from now on, and makes it if it is not there.
#[tauri::command]
fn sort_root_set(folder: String, app: AppHandle) -> Result<(), String> {
    let path = Path::new(&folder);
    fit(path)?;
    std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
    watch::change(&app, |s| s.root = Some(folder))
}

/// An error when sorted files have no business in `path`.
pub(crate) fn fit(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || wsm_core::zones::protected(path) || path.parent().is_none() {
        return Err("Windows or an app needs that folder for itself. Pick another one.".into());
    }
    Ok(())
}

/// Where a kind goes from now on; None: back to its folder in `Files`.
#[tauri::command]
fn sort_dest(kind: String, folder: Option<String>, app: AppHandle) -> Result<(), String> {
    if let Some(f) = &folder {
        fit(Path::new(f))?;
        if !Path::new(f).is_dir() {
            return Err("That folder is not there.".into());
        }
    }
    watch::change(&app, |s| {
        match folder {
            Some(f) => s.dests.insert(kind, f),
            None => s.dests.remove(&kind),
        };
    })
}

/// Makes a raw plan ready to show: only files still there and not locked, sent where the user
/// wants them. Moved since (or put back by an undo): the disk decides, so no new read is needed.
pub(crate) fn prepare(app: &AppHandle, plan: &mut Vec<Move>, flat: bool) {
    let kept = keep::get(app);
    plan.retain(|m| !wsm_core::zones::within(Path::new(&m.from), &kept.locked) && Path::new(&m.from).exists());
    for m in plan.iter_mut() {
        m.suggested &= !wsm_core::zones::touches(Path::new(&m.from), &kept.starred) && keep::check(app, &m.from).is_ok();
    }
    if flat {
        sort::flatten(plan);
    }
    sort::redirect(plan, &watch::settings(app).dests, &root(app));
}

/// Every preset's plan plus the one by name, for one scan.
fn plans_of(r: &ScanResult, cloud: Option<&Path>, all: &mut HashMap<&'static str, Vec<Move>>) {
    for p in sort::PRESETS {
        all.entry(p.id).or_default().extend(sort::plan(r, p, &profile(), cloud));
    }
    all.entry("names").or_default().extend(sort::patterns(r, &profile(), cloud));
}

/// What a preset would move on all drives, or inside the cloud folder `cloud`. The first call
/// reads every drive the last scan did not cover. `quick` only reads Downloads and the Desktop.
/// `flat`: everything into one folder, not one per year.
#[tauri::command]
async fn sort_plan(preset: String, flat: bool, cloud: Option<String>, app: AppHandle) -> Result<Vec<Move>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // One reader at a time: a second click waits for the first and uses its result.
        static READING: Mutex<()> = Mutex::new(());
        let _one = READING.lock().unwrap_or_else(|e| e.into_inner());
        let state = app.state::<AppState>();
        let key = cloud.clone().unwrap_or_default();
        let mut plans = state.0.lock().unwrap().plans.get(&key).cloned();
        if preset == "quick" {
            let scans: Vec<_> = ["Downloads", "Desktop"].iter().map(|d| profile().join(d)).filter(|d| d.is_dir()).map(|d| scan::scan(&d, vec![], &Progress::default())).collect();
            plans = Some(HashMap::from([("quick", sort::quick(&scans, &profile()))]));
        } else if let (None, Some(root)) = (&plans, &cloud) {
            if !cloud::clouds().iter().any(|c| &c.root == root) {
                return Err("That cloud folder is not available. Is its app running?".into());
            }
            let root = Path::new(root);
            let mut all = HashMap::new();
            plans_of(&scan::scan(root, vec![], &Progress::default()), Some(root), &mut all);
            state.0.lock().unwrap().plans.insert(key, all.clone());
            plans = Some(all);
        } else if plans.is_none() {
            let disks = sysinfo::Disks::new_with_refreshed_list().map_err(|e| e.to_string())?;
            let mut all: HashMap<&'static str, Vec<Move>> = HashMap::new();
            for d in disks.iter().filter(|d| !d.is_removable() && !is_cloud_drive(d)) {
                if let Some(l) = look(&app, d.mount_point(), &Default::default(), false) {
                    plans_of(&l.result, None, &mut all);
                }
            }
            state.0.lock().unwrap().plans.insert(key, all.clone());
            plans = Some(all);
        }
        let mut plan = plans.unwrap_or_default().remove(preset.as_str()).ok_or("Unknown preset.")?;
        prepare(&app, &mut plan, flat);
        if cloud.is_none() && preset != "names" {
            learn::apply(&app, &mut plan);
        }
        state.0.lock().unwrap().plan = plan.clone();
        Ok(plan)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Installed apps and games: the enemies of the game shown while scanning.
#[tauri::command]
async fn game_apps() -> Vec<Owner> {
    tauri::async_runtime::spawn_blocking(|| owners::detect().into_iter().filter(|o| !o.root.is_empty() && o.source != owners::Source::Store).collect())
        .await
        .unwrap_or_default()
}

/// The game keys held down right now, asked from Windows itself: the page does not always get them.
/// Nothing while another program is in front.
#[tauri::command(async)]
fn game_keys() -> Vec<&'static str> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_DOWN, VK_LEFT, VK_LWIN, VK_MENU, VK_RIGHT, VK_RWIN, VK_SPACE, VK_UP};
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        const KEYS: [(u16, &str); 9] = [
            (b'W' as u16, "KeyW"),
            (b'A' as u16, "KeyA"),
            (b'S' as u16, "KeyS"),
            (b'D' as u16, "KeyD"),
            (VK_UP, "ArrowUp"),
            (VK_LEFT, "ArrowLeft"),
            (VK_DOWN, "ArrowDown"),
            (VK_RIGHT, "ArrowRight"),
            (VK_SPACE, "Space"),
        ];
        let mut pid = 0;
        // SAFETY: plain reads of the window in front and of the keyboard; `pid` outlives the call.
        let held = |k: u16| unsafe { GetAsyncKeyState(k as i32) } < 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
        if pid != std::process::id() || [VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(held) {
            return vec![];
        }
        KEYS.into_iter().filter(|k| held(k.0)).map(|k| k.1).collect()
    }
    #[cfg(not(windows))]
    vec![]
}

/// Opens the Recycle Bin in Explorer, to look before emptying it.
#[tauri::command]
fn open_recycle_bin() -> Result<(), String> {
    #[cfg(windows)]
    return shell_open("open", "shell:RecycleBinFolder".as_ref(), "");
    #[cfg(not(windows))]
    Err("Only available on Windows.".into())
}

pub(crate) fn journal(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("journal"))
}

/// One run or undo at a time: a second click waits and then finds the work done.
pub(crate) static MOVING: Mutex<()> = Mutex::new(());

/// Nothing is being read, moved or copied; nothing can start moving while the answer is held.
pub(crate) fn idle(app: &AppHandle) -> Option<[std::sync::MutexGuard<'static, ()>; 2]> {
    let held = [MOVING.try_lock().ok()?, cloud::COPYING.try_lock().ok()?];
    let s = app.state::<AppState>();
    let s = s.0.lock().unwrap();
    (!s.running && !s.dupes_running && !s.move_running).then_some(held)
}

/// Moves the chosen files of the last plan (by index) and journals the run.
#[tauri::command]
async fn sort_run(picked: Vec<usize>, label: String, app: AppHandle, state: State<'_, AppState>) -> Result<Run, String> {
    let moves: Vec<Move> = {
        let s = state.0.lock().unwrap();
        picked.iter().filter_map(|&i| s.plan.get(i).cloned()).collect()
    };
    moves.iter().try_for_each(|m| keep::check(&app, &m.from))?;
    let dir = journal(&app)?;
    let run = tauri::async_runtime::spawn_blocking(move || {
        let _one = MOVING.lock().unwrap_or_else(|e| e.into_inner());
        sort::execute(moves, &label, &dir, now())
    })
    .await.map_err(|e| e.to_string())?;
    state.0.lock().unwrap().plan.clear();
    run.map_err(|e| e.to_string())
}

#[tauri::command]
async fn sort_history(app: AppHandle) -> Result<Vec<Run>, String> {
    let dir = journal(&app)?;
    tauri::async_runtime::spawn_blocking(move || sort::history(&dir)).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn sort_undo(id: String, app: AppHandle) -> Result<Run, String> {
    let dir = journal(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _one = MOVING.lock().unwrap_or_else(|e| e.into_inner());
        sort::undo(&id, &dir)
    })
    .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[tauri::command]
fn is_dir(path: String) -> bool {
    Path::new(&path).is_dir()
}

/// One thread runs all icon jobs: the shell's icon calls are not safe to run side by side.
fn icon_worker() -> std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>> {
    static TX: std::sync::OnceLock<Mutex<std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>>> = std::sync::OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
        std::thread::spawn(move || rx.into_iter().for_each(|job| job()));
        Mutex::new(tx)
    })
    .lock()
    .unwrap()
    .clone()
}

/// `/owner/<install root>`, `/file/<path>` or `/ext/<extension>` to a PNG (404 when there is none).
fn icon_response(app: &AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    let mut parts = path.trim_start_matches('/').splitn(2, '/');
    let (kind, value) = (parts.next().unwrap_or(""), icons::decode(parts.next().unwrap_or("")));
    let png = match kind {
        "owner" => {
            let named = app.state::<AppState>().0.lock().unwrap().result.as_ref().and_then(|r| {
                // Apps without an install folder are addressed by name.
                r.owners.iter().find(|o| o.root.eq_ignore_ascii_case(&value) || (o.root.is_empty() && o.name == value)).and_then(|o| o.icon.clone())
            });
            let exe = named.filter(|p| Path::new(p).is_file()).or_else(|| icons::main_exe(Path::new(&value)));
            exe.and_then(|p| icons::png("file", &p)).or_else(|| icons::png("ext", "folder"))
        }
        "file" | "ext" => icons::png(kind, &value),
        _ => None,
    };
    let builder = tauri::http::Response::builder().header("Access-Control-Allow-Origin", "*");
    match png {
        Some(bytes) => builder.header("Content-Type", "image/png").header("Cache-Control", "max-age=86400").body(bytes),
        None => builder.status(404).body(vec![]),
    }
    .unwrap()
}

/// `/preview/<path>`: a PNG or plain text.
fn preview_response(path: &str) -> tauri::http::Response<Vec<u8>> {
    let builder = tauri::http::Response::builder().header("Access-Control-Allow-Origin", "*").header("Cache-Control", "no-store");
    match preview::get(path) {
        Some(b) => builder.header("Content-Type", if b.starts_with(b"\x89PNG") { "image/png" } else { "text/plain; charset=utf-8" }).body(b),
        None => builder.status(404).body(vec![]),
    }
    .unwrap()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // A copy of this program that only reads the start of documents: see `ai::peek`.
    if std::env::args().nth(1).as_deref() == Some("--peek") {
        return ai::peek_here();
    }
    if let (Some(preview::ARG), Some(path)) = (std::env::args().nth(1).as_deref(), std::env::args_os().nth(2)) {
        return preview::here(Path::new(&path));
    }
    let Some(only) = single::claim(r"Local\com.wheretago.storagemanager-show", &std::env::args().collect::<Vec<_>>()) else { return };
    tauri::Builder::default()
        // First: opening the app again shows the copy already running (often in the tray).
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .manage(AppState::default())
        .setup(move |app| {
            let handle = app.handle().clone();
            app.manage(watch::load(&handle));
            app.manage(keep::load(&handle));
            app.manage(learn::load(&handle));
            watch::setup(&handle)?;
            single::listen(only, &handle);
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("icon", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            let path = req.uri().path().to_string();
            if let Some(file) = path.strip_prefix("/preview/").map(icons::decode) {
                std::thread::spawn(move || responder.respond(preview_response(&file)));
                return;
            }
            icon_worker().send(Box::new(move || responder.respond(icon_response(&app, &path)))).ok();
        })
        .invoke_handler(tauri::generate_handler![
            list_drives,
            start_scan,
            cancel_scan,
            scan_status,
            view,
            owner_list,
            by_kind,
            keep::keep_get,
            keep::keep_set,
            keep::pick_folder,
            is_dir,
            relaunch_as_admin,
            update::update_ready,
            update::update_now,
            suggestions,
            recycle,
            uninstall,
            sort_presets,
            sort_dest,
            sort_root,
            sort_root_set,
            sort_plan,
            ai::ai_ready,
            ai::ai_file,
            ai::ai_run,
            ai::ai_answer,
            ai::ai_login,
            learn::lessons,
            learn::lesson_forget,
            learn::lesson_teach,
            find_files,
            grown::grown,
            game_apps,
            game_keys,
            open_recycle_bin,
            ram::ram_list,
            ram::ram_close,
            ram::gaming_set,
            ram::gaming_toggle,
            ram::startup_list,
            ram::startup_set,
            cloud::cloud_status,
            cloud::cloud_upload,
            cloud::cloud_list,
            cloud::cloud_keep,
            cloud::cloud_clear,
            cloud::cloud_delete,
            cloud::cloud_used,
            sort_run,
            sort_history,
            sort_undo,
            tools::junk_find,
            tools::junk_clean,
            tools::empty_recycle_bin,
            tools::dupes_start,
            tools::dupes_status,
            tools::dupes_cancel,
            tools::leftovers,
            tools::movable,
            tools::migrate_start,
            tools::migrate_status,
            tools::migrate_cancel,
            tools::migrate_try,
            tools::migrate_history,
            tools::migrate_finish,
            tools::migrate_rollback,
            watch::get_settings,
            watch::set_settings
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    #[test]
    fn splits_uninstall_commands() {
        use super::split_command as s;
        assert_eq!(s(r#""C:\Program Files (x86)\Steam\steam.exe" steam://uninstall/230410"#), (r"C:\Program Files (x86)\Steam\steam.exe", "steam://uninstall/230410"));
        assert_eq!(s("MsiExec.exe /X{1234}"), ("MsiExec.exe", "/X{1234}"));
        assert_eq!(s(r"C:\App\unins000.exe"), (r"C:\App\unins000.exe", ""));
    }
}
