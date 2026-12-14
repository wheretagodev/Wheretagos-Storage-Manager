//! Tray icon, low-space alerts and start with Windows.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WindowEvent};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_notification::NotificationExt as _;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Warn when a drive has less free space than this share (0..1)...
    pub alert_share: f64,
    /// ...or less than this many GB.
    pub alert_gb: u64,
    pub alerts: bool,
    /// Closing the window keeps the app in the tray.
    pub tray: bool,
    /// Starts with Windows, in the tray.
    pub autostart: bool,
    /// New files in Downloads are sorted by themselves.
    pub autosort: bool,
    /// When that was switched on (Unix seconds): older files are left alone.
    pub autosort_since: u64,
    /// One folder per kind instead of one per year, for the automatic sort.
    pub flat: bool,
    /// Where each kind of file goes, when the user chose a place: see `sort_dest`.
    pub dests: HashMap<String, String>,
    /// New versions are installed by themselves.
    pub updates: bool,
    /// The folder everything else is sorted into, once the user chose it: see `root`.
    pub root: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { alert_share: 0.1, alert_gb: 10, alerts: true, tray: true, autostart: false, autosort: false, autosort_since: 0, flat: false, dests: HashMap::new(), updates: true, root: None }
    }
}

pub struct WatchState {
    pub settings: Mutex<Settings>,
    /// Last alert per drive (Unix seconds), so a full drive warns once a day, not every check.
    last: Mutex<HashMap<String, u64>>,
}

fn file(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_local_data_dir().ok().map(|d| d.join("settings.json"))
}

pub fn load(app: &AppHandle) -> WatchState {
    let settings = file(app).and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    WatchState { settings: Mutex::new(settings), last: Mutex::new(HashMap::new()) }
}

#[tauri::command]
pub fn get_settings(app: AppHandle) -> Settings {
    let mut s = app.state::<WatchState>().settings.lock().unwrap().clone();
    s.autostart = app.autolaunch().is_enabled().unwrap_or(false);
    s
}

#[tauri::command]
pub fn set_settings(settings: Settings, app: AppHandle) -> Result<(), String> {
    let auto = app.autolaunch();
    if settings.autostart != auto.is_enabled().unwrap_or(false) {
        if settings.autostart { auto.enable() } else { auto.disable() }.map_err(|e| e.to_string())?;
    }
    change(&app, |s| {
        let since = if settings.autosort && !s.autosort { crate::now() } else { s.autosort_since };
        // The folders have their own command, which checks them.
        *s = Settings { autosort_since: since, dests: std::mem::take(&mut s.dests), root: s.root.take(), ..settings };
    })
}

pub fn settings(app: &AppHandle) -> Settings {
    app.state::<WatchState>().settings.lock().unwrap().clone()
}

/// Changes the settings in memory and on disk.
pub fn change(app: &AppHandle, f: impl FnOnce(&mut Settings)) -> Result<(), String> {
    let st = app.state::<WatchState>();
    let mut s = st.settings.lock().unwrap();
    f(&mut s);
    let path = file(app).ok_or("No app data folder.")?;
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(path, serde_json::to_vec_pretty(&*s).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

pub fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Tray icon with Open and Quit; closing the window hides it when the tray setting is on.
pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Storage Manager", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main").tooltip("Wheretago's Storage Manager").menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(|app, e| match e.id.as_ref() {
        "open" => show(app),
        "quit" => app.exit(0),
        _ => {}
    })
    .on_tray_icon_event(|t, e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            show(t.app_handle());
        }
    })
    .build(app)?;

    if let Some(w) = app.get_webview_window("main") {
        let handle = app.clone();
        w.on_window_event(move |e| {
            if let WindowEvent::CloseRequested { api, .. } = e {
                if handle.state::<WatchState>().settings.lock().unwrap().tray {
                    api.prevent_close();
                    if let Some(w) = handle.get_webview_window("main") {
                        let _ = w.hide();
                    }
                }
            }
        });
        // Started with Windows: stay in the tray.
        if std::env::args().any(|a| a == "--hidden") {
            let _ = w.hide();
        }
    }

    let handle = app.clone();
    std::thread::spawn(move || crate::cloud::watch(&handle));
    let handle = app.clone();
    std::thread::spawn(move || crate::update::watch(&handle));
    let handle = app.clone();
    std::thread::spawn(move || {
        loop {
            check(&handle);
            std::thread::sleep(Duration::from_secs(600));
        }
    });
    let handle = app.clone();
    std::thread::spawn(move || {
        let mut tried = HashSet::new();
        loop {
            autosort(&handle, &mut tried);
            std::thread::sleep(Duration::from_secs(60));
        }
    });
    Ok(())
}

/// New files rest this long before they are sorted: a download can be used first, and is surely finished.
const REST: u64 = 86_400;

/// One pass of the automatic sort: what came into Downloads since it was switched on.
fn autosort(app: &AppHandle, tried: &mut HashSet<std::path::PathBuf>) {
    let s = settings(app);
    if !s.autosort {
        return;
    }
    let downloads = crate::profile().join("Downloads");
    let secs = |t: std::io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let now = crate::now();
    let ready: HashSet<_> = std::fs::read_dir(&downloads)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.path(), e.metadata().ok()?)))
        .filter(|(p, m)| m.is_file() && secs(m.created()) >= s.autosort_since && secs(m.created()).max(secs(m.modified())) + REST <= now && !tried.contains(p))
        .map(|(p, _)| p)
        .collect();
    if ready.is_empty() {
        return;
    }
    tried.extend(ready.iter().cloned());
    let Ok(dir) = crate::journal(app) else { return };
    let _one = crate::MOVING.lock().unwrap_or_else(|e| e.into_inner());
    // What the user put back once stays put.
    let back: HashSet<String> = wsm_core::sort::history(&dir).into_iter().filter(|r| r.undone).flat_map(|r| r.moves).map(|m| m.from).collect();
    let scan = wsm_core::scan::scan(&downloads, vec![], &Default::default());
    let mut moves = wsm_core::sort::quick(&[scan], &crate::profile());
    moves.retain(|m| ready.contains(std::path::Path::new(&m.from)) && !back.contains(&m.from));
    crate::prepare(app, &mut moves, s.flat);
    crate::learn::apply(app, &mut moves);
    moves.retain(|m| m.suggested);
    if moves.is_empty() {
        return;
    }
    let Ok(run) = wsm_core::sort::execute(moves, "Auto-sort", &dir, now) else { return };
    let n = run.moves.len();
    let name = |p: &str| p.rsplit('\\').next().unwrap_or_default().to_string();
    let body = run.moves.iter().take(3).map(|m| format!("{} → {}", name(&m.from), m.to.rsplit_once('\\').map_or("", |(d, _)| d))).collect::<Vec<_>>().join("\n");
    let _ = wsm_core::sort::merge_day(run, &dir);
    if n > 0 {
        let _ = app.notification().builder().title(if n == 1 { "Sorted 1 new file".into() } else { format!("Sorted {n} new files") }).body(body).show();
    }
}

/// One pass of the low-space watch.
fn check(app: &AppHandle) {
    let st = app.state::<WatchState>();
    let s = st.settings.lock().unwrap().clone();
    if !s.alerts {
        return;
    }
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else { return };
    let now = crate::now();
    for d in disks.iter().filter(|d| !d.is_removable() && d.total_space() > 0 && !crate::is_cloud_drive(d)) {
        let (free, total) = (d.available_space(), d.total_space());
        if free as f64 / total as f64 >= s.alert_share && free >= s.alert_gb << 30 {
            continue;
        }
        let mount = d.mount_point().to_string_lossy().trim_end_matches('\\').to_string();
        let mut last = st.last.lock().unwrap();
        if last.get(&mount).is_some_and(|&t| now - t < 86_400) {
            continue;
        }
        last.insert(mount.clone(), now);
        let _ = app
            .notification()
            .builder()
            .title(format!("{mount} is almost full"))
            .body(format!("{:.1} GB free of {} GB. Open Storage Manager to free space.", free as f64 / (1u64 << 30) as f64, total >> 30))
            .show();
    }
}
