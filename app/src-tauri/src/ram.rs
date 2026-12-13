//! Memory per app, polite closing, gaming mode and the startup list.

use crate::now;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use sysinfo::{MemoryRefreshKind, Pid, ProcessRefreshKind, RefreshKind, System, UpdateKind};
use tauri::{AppHandle, Manager};
use wsm_core::owners::{self, Owner, path_key};
use wsm_core::startup::{self, Startup};

/// Processes of one app.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    /// The app's name without its version, or the program's file name: both survive updates.
    /// Locked ones use the full path, so they never mix with a program of the same name.
    key: String,
    name: String,
    /// The program that started the rest.
    exe: String,
    /// Install folder, for the icon. Empty when unknown.
    root: String,
    bytes: u64,
    #[serde(skip)]
    pids: HashSet<u32>,
    count: usize,
    /// Windows, services, other users' programs and this app: never closed.
    locked: bool,
    /// Worth closing for a game: big, and not a game launcher or voice chat.
    suggested: bool,
}

fn snapshot() -> Result<System, String> {
    let what = RefreshKind::nothing()
        .with_memory(MemoryRefreshKind::nothing().with_ram())
        .with_processes(ProcessRefreshKind::nothing().with_memory().with_exe(UpdateKind::Always));
    System::new_with_specifics(what).map_err(|e| e.to_string())
}

/// Installed apps with a folder, as (comparable folder, app).
// shortcut: read once per run, so an app installed meanwhile shows under its program name; refresh if that confuses anyone.
fn apps() -> &'static [(String, Owner)] {
    static APPS: OnceLock<Vec<(String, Owner)>> = OnceLock::new();
    APPS.get_or_init(|| owners::detect().into_iter().filter(|o| !o.root.is_empty()).map(|o| (path_key(Path::new(&o.root)) + "\\", o)).collect())
}

/// The installed app whose folder holds `exe` (a comparable path), the most specific one.
fn owner_of<'a>(exe: &str, apps: &'a [(String, Owner)]) -> Option<&'a Owner> {
    apps.iter().filter(|(root, _)| exe.starts_with(root.as_str())).max_by_key(|(root, _)| root.len()).map(|(_, o)| o)
}

/// `exe` is a comparable path.
fn is_locked(exe: &str, session: Option<u32>, me: &str) -> bool {
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase() + "\\";
    // WebView2 draws this very window, among others.
    exe.is_empty() || session == Some(0) || exe == me || exe.starts_with(&windir) || exe.ends_with("\\msedgewebview2.exe")
}

/// "Opera GX Stable 141.0.6089.72" without the version.
fn plain(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| !(w.starts_with(|c: char| c.is_ascii_digit()) && w.contains('.'))).collect();
    if words.is_empty() { name.into() } else { words.join(" ") }
}

fn groups(sys: &System) -> Vec<Group> {
    const KEEP: [&str; 6] = ["steam", "epic games", "battle.net", "discord", "nvidia", "razer synapse"];
    let me = std::env::current_exe().map(|p| path_key(&p)).unwrap_or_default();
    let mut map: HashMap<String, Group> = HashMap::new();
    for (pid, p) in sys.processes() {
        let exe = p.exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let low = path_key(Path::new(&exe));
        let locked = is_locked(&low, p.session_id().map(Pid::as_u32), &me);
        let owner = if locked { None } else { owner_of(&low, apps()) };
        let program = p.name().to_string_lossy().into_owned();
        let key = match owner {
            Some(o) => plain(&o.name),
            None if locked => format!("locked:{low}:{program}"),
            None => program.to_lowercase(),
        };
        let g = map.entry(key.clone()).or_insert_with(|| Group {
            key,
            name: owner.map_or_else(|| program.trim_end_matches(".exe").to_string(), |o| plain(&o.name)),
            exe: exe.clone(),
            root: owner.map_or_else(String::new, |o| o.root.clone()),
            bytes: 0,
            pids: HashSet::new(),
            count: 0,
            locked,
            suggested: false,
        });
        g.bytes += p.memory();
        g.count += 1;
        g.locked |= locked;
        g.pids.insert(pid.as_u32());
    }
    let mut v: Vec<Group> = map.into_values().collect();
    for g in &mut v {
        // The first process is the one no other process of the group started.
        let first = g.pids.iter().filter_map(|&p| sys.process(Pid::from_u32(p))).find(|p| p.parent().is_none_or(|q| !g.pids.contains(&q.as_u32())));
        if let Some(exe) = first.and_then(|p| p.exe()) {
            g.exe = exe.to_string_lossy().into();
        }
        let name = g.name.to_lowercase();
        g.suggested = !g.locked && g.bytes >= 150 << 20 && !KEEP.iter().any(|k| name.contains(k));
    }
    v.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    v
}

/// Whether a program with this file name is running.
pub fn running(name: &str) -> bool {
    snapshot().is_ok_and(|s| s.processes().values().any(|p| p.name().eq_ignore_ascii_case(name)))
}

/// Whether any program from this folder is running.
pub fn running_in(dir: &Path) -> bool {
    let dir = path_key(dir) + "\\";
    snapshot().is_ok_and(|s| s.processes().values().any(|p| p.exe().is_some_and(|e| path_key(e).starts_with(&dir))))
}

/// Starts a program through Explorer, so it runs as the normal user even when this app is elevated.
pub fn launch(target: &str) -> Result<(), String> {
    std::process::Command::new("explorer.exe").arg(target).spawn().map(drop).map_err(|e| e.to_string())
}

// ---- Closing ----

#[cfg(windows)]
mod win {
    use std::collections::HashSet;
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
    use windows_sys::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> i32 {
        // SAFETY: `out` is the Vec passed by `windows`, alive for the whole EnumWindows call.
        unsafe { (*(out as *mut Vec<HWND>)).push(h) };
        1
    }

    /// Top-level windows of these processes, with whether the user can see them.
    pub fn windows(pids: &HashSet<u32>) -> Vec<(HWND, bool)> {
        let mut all: Vec<HWND> = vec![];
        // SAFETY: the callback only runs during the call; every handle is only passed back to Windows.
        unsafe {
            EnumWindows(Some(each), &mut all as *mut _ as LPARAM);
            all.into_iter()
                .filter_map(|h| {
                    let mut pid = 0;
                    GetWindowThreadProcessId(h, &mut pid);
                    let mut r: RECT = std::mem::zeroed();
                    let seen = IsWindowVisible(h) != 0 && GetWindowRect(h, &mut r) != 0 && r.right > r.left && r.bottom > r.top;
                    pids.contains(&pid).then_some((h, seen))
                })
                .collect()
        }
    }

    /// The X button.
    pub fn press_x(h: HWND) {
        // SAFETY: a stale handle only makes the call fail.
        unsafe { PostMessageW(h, WM_CLOSE, 0, 0) };
    }

    /// What Windows tells apps when it updates them: "may I?", then "now".
    /// Apps with something unsaved say no and stay open.
    pub fn ask_to_end(windows: &[HWND]) {
        const CLOSE_APP: isize = 1; // ENDSESSION_CLOSEAPP
        let send = |h: HWND, msg: u32, w: usize| {
            let mut answer = 0usize;
            // SAFETY: `answer` outlives the call; the timeout keeps a hung app from blocking this one.
            unsafe { SendMessageTimeoutW(h, msg, w, CLOSE_APP, SMTO_ABORTIFHUNG, 1000, &mut answer) != 0 && answer != 0 }
        };
        if !windows.is_empty() && windows.iter().all(|&h| send(h, WM_QUERYENDSESSION, 0)) {
            windows.iter().for_each(|&h| _ = send(h, WM_ENDSESSION, 1));
        }
    }

    /// The Store id of a running app (`family!app`): Store programs cannot be started by path.
    pub fn store_id(pid: u32) -> Option<String> {
        // SAFETY: the buffer and its length match; the handle is closed.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            let r = GetApplicationUserModelId(h, &mut len, buf.as_mut_ptr());
            CloseHandle(h);
            (r == 0 && len > 1).then(|| String::from_utf16_lossy(&buf[..len as usize - 1]))
        }
    }
}

/// Asks an app to close and waits for it. True when every process is gone. Nothing is ever killed:
/// an app that shows a question (unsaved work) keeps running.
fn close(g: &Group) -> bool {
    #[cfg(windows)]
    {
        let wait = |secs: u64| {
            let t = Instant::now();
            loop {
                let gone = snapshot().is_ok_and(|s| !g.pids.iter().any(|&p| s.process(Pid::from_u32(p)).is_some()));
                if gone || t.elapsed() > Duration::from_secs(secs) {
                    return gone;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        };
        let seen: Vec<_> = win::windows(&g.pids).into_iter().filter(|w| w.1).collect();
        seen.iter().for_each(|w| win::press_x(w.0));
        if !seen.is_empty() && wait(4) {
            return true;
        }
        // Hidden in the tray, or never had a window. With one still on screen it may be asking something: leave it.
        let left = win::windows(&g.pids);
        if left.iter().any(|w| w.1) {
            return false;
        }
        win::ask_to_end(&left.iter().map(|w| w.0).collect::<Vec<_>>());
        wait(4)
    }
    #[cfg(not(windows))]
    {
        let _ = (g, Instant::now(), Duration::ZERO);
        false
    }
}

/// What to hand to `launch` to start the app again.
fn relaunch_target(g: &Group) -> String {
    #[cfg(windows)]
    if let Some(id) = g.pids.iter().find_map(|&p| win::store_id(p)).filter(|_| g.exe.to_lowercase().contains("windowsapps")) {
        return format!(r"shell:AppsFolder\{id}");
    }
    g.exe.clone()
}

// ---- Commands ----

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Closed {
    key: String,
    name: String,
    target: String,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gaming {
    /// Apps (by key) the user wants closed while playing.
    list: Vec<String>,
    /// On: what it closed, to open again.
    closed: Option<Vec<Closed>>,
}

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("gaming.json"))
}

fn load(app: &AppHandle) -> Gaming {
    file(app).ok().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(app: &AppHandle, g: &Gaming) -> Result<(), String> {
    let f = file(app)?;
    std::fs::create_dir_all(f.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(f, serde_json::to_vec_pretty(g).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ram {
    total: u64,
    available: u64,
    apps: Vec<Group>,
    gaming: Gaming,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ram_list(app: AppHandle) -> Result<Ram, String> {
    blocking(move || {
        let s = snapshot()?;
        Ok(Ram { total: s.total_memory(), available: s.available_memory(), apps: groups(&s), gaming: load(&app) })
    })
    .await
}

/// Politely closes one app. False when it stayed open.
#[tauri::command]
pub async fn ram_close(key: String) -> Result<bool, String> {
    blocking(move || {
        let g = groups(&snapshot()?).into_iter().find(|g| g.key == key && !g.locked).ok_or("That app is not running, or it belongs to Windows.")?;
        Ok(close(&g))
    })
    .await
}

#[tauri::command]
pub fn gaming_set(list: Vec<String>, app: AppHandle) -> Result<(), String> {
    save(&app, &Gaming { list, ..load(&app) })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Toggled {
    on: bool,
    /// Names closed (on) or opened again (off).
    done: Vec<String>,
    /// Names that stayed open.
    stayed: Vec<String>,
    freed: u64,
}

/// On: closes the user's list and remembers what closed. Off: opens those again.
#[tauri::command]
pub async fn gaming_toggle(app: AppHandle) -> Result<Toggled, String> {
    blocking(move || {
        let mut state = load(&app);
        let sys = snapshot()?;
        let all = groups(&sys);
        if let Some(closed) = state.closed.take() {
            // The user may have opened some of them meanwhile.
            let todo: Vec<Closed> = closed.into_iter().filter(|c| !all.iter().any(|g| g.key == c.key)).collect();
            for c in &todo {
                launch(&c.target)?;
            }
            save(&app, &state)?;
            return Ok(Toggled { on: false, done: todo.into_iter().map(|c| c.name).collect(), stayed: vec![], freed: 0 });
        }
        let jobs: Vec<_> = all
            .into_iter()
            .filter(|g| !g.locked && state.list.contains(&g.key))
            .map(|g| {
                std::thread::spawn(move || {
                    let target = relaunch_target(&g);
                    (close(&g), Closed { key: g.key, name: g.name, target })
                })
            })
            .collect();
        let (mut closed, mut stayed) = (vec![], vec![]);
        for (gone, c) in jobs.into_iter().filter_map(|j| j.join().ok()) {
            if gone { closed.push(c) } else { stayed.push(c.name) }
        }
        state.closed = Some(closed.clone());
        save(&app, &state)?;
        let freed = snapshot()?.available_memory().saturating_sub(sys.available_memory());
        Ok(Toggled { on: true, done: closed.into_iter().map(|c| c.name).collect(), stayed, freed })
    })
    .await
}

#[tauri::command]
pub fn startup_list() -> Vec<Startup> {
    #[cfg(windows)]
    return startup::list();
    #[cfg(not(windows))]
    vec![]
}

#[tauri::command]
pub fn startup_set(id: String, on: bool) -> Result<(), String> {
    #[cfg(windows)]
    return startup::set(&id, on, now()).map_err(|e| e.to_string());
    #[cfg(not(windows))]
    {
        let _ = (id, on, now());
        Err("Only available on Windows.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_windows_and_itself() {
        let win = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
        let me = r"d:\sm\storage-manager.exe";
        assert!(is_locked(&format!(r"{win}\explorer.exe"), Some(1), me) && is_locked("", Some(1), me) && is_locked(me, Some(1), me));
        assert!(is_locked(r"c:\program files\x\service.exe", Some(0), me) && is_locked(r"c:\e\msedgewebview2.exe", Some(1), me));
        assert!(!is_locked(r"c:\program files\x\app.exe", Some(1), me));
    }

    #[test]
    fn keys_survive_updates() {
        assert_eq!(plain("Opera GX Stable 141.0.6089.72"), "Opera GX Stable");
        assert_eq!((plain("FL Studio 2026"), plain("7.1")), ("FL Studio 2026".into(), "7.1".into()));
    }

    #[cfg(windows)]
    #[test]
    fn never_kills() {
        // A console program without a window cannot be asked: it must be left running.
        let mut child = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let g = Group {
            key: "ping".into(),
            name: "ping".into(),
            exe: String::new(),
            root: String::new(),
            bytes: 0,
            pids: HashSet::from([child.id()]),
            count: 1,
            locked: false,
            suggested: false,
        };
        let closed = close(&g);
        let alive = child.try_wait().unwrap().is_none();
        child.kill().unwrap();
        assert!(!closed && alive);
    }
}
