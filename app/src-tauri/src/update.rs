//! Updates: every few hours the app asks GitHub for the newest version, downloads its installer, and
//! runs it when nobody is looking (window closed, nothing in progress) or when the user says so.
//! Trust is the same as for the first install: HTTPS and the GitHub repository.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const RELEASES: &str = "https://github.com/wheretagodev/Wheretagos-Storage-Manager/releases/latest";
const SETUP: &str = "Wheretagos-Storage-Manager-Setup.exe";

/// The downloaded version and its installer.
static READY: Mutex<Option<(String, PathBuf)>> = Mutex::new(None);

fn parts(v: &str) -> Option<Vec<u32>> {
    let p: Option<Vec<u32>> = v.split('.').map(|n| n.parse().ok()).collect();
    p.filter(|p| p.len() == 3)
}

/// The version behind the address GitHub sends `releases/latest` to, when it is newer than `now`.
fn newer(address: &str, now: &str) -> Option<String> {
    let v = address.trim().rsplit_once("/releases/tag/v")?.1;
    (parts(v)? > parts(now)?).then(|| v.into())
}

/// Windows' own curl: no extra code in the app.
fn curl(args: &[&str]) -> Option<String> {
    let mut c = Command::new(format!(r"{}\System32\curl.exe", std::env::var("SystemRoot").ok()?));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // no console window
    let out = c.args(["--silent", "--fail", "--proto", "=https", "--proto-redir", "=https"]).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The folder this copy was installed in; None for one that was built or copied by hand.
fn installed() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    dir.join("uninstall.exe").is_file().then_some(dir)
}

fn fetch(app: &AppHandle) -> Option<()> {
    let v = newer(&curl(&["-o", "NUL", "-w", "%{redirect_url}", RELEASES])?, &app.package_info().version.to_string())?;
    if READY.lock().unwrap().as_ref().is_some_and(|r| r.0 == v) {
        return None;
    }
    let dir = app.path().app_local_data_dir().ok()?.join("update");
    std::fs::create_dir_all(&dir).ok()?;
    let (part, to) = (dir.join("setup.part"), dir.join(SETUP));
    curl(&["-L", "--max-time", "900", "-o", part.to_str()?, &format!("{}/download/v{v}/{SETUP}", RELEASES.trim_end_matches("/latest"))])?;
    std::fs::rename(part, &to).ok()?;
    *READY.lock().unwrap() = Some((v.clone(), to));
    let _ = app.emit("update", v);
    Some(())
}

pub fn watch(app: &AppHandle) {
    if installed().is_none() {
        return;
    }
    let mut asked: Option<Instant> = None;
    loop {
        std::thread::sleep(Duration::from_secs(60));
        if !crate::watch::settings(app).updates {
            continue;
        }
        if asked.is_none_or(|t| t.elapsed() > Duration::from_secs(4 * 3600)) {
            asked = Some(Instant::now());
            fetch(app);
        }
        let away = app.get_webview_window("main").is_some_and(|w| !w.is_visible().unwrap_or(true));
        if away && READY.lock().unwrap().is_some() {
            let _ = install(app, true);
        }
    }
}

/// Runs the installer, which replaces this copy and opens the new one (in the tray when `hidden`).
fn install(app: &AppHandle, hidden: bool) -> Result<(), String> {
    let setup = READY.lock().unwrap().clone().ok_or("There is no update.")?.1;
    let dir = installed().ok_or("There is no update.")?;
    // Held until the app is gone, so nothing starts moving files now.
    let Some(_still) = crate::idle(app) else { return Err("Something is still running. Try again when it is done.".into()) };
    run(&setup, &dir, hidden)?;
    app.exit(0);
    std::thread::sleep(Duration::from_secs(5));
    Ok(())
}

fn run(setup: &Path, dir: &Path, hidden: bool) -> Result<(), String> {
    let mut c = Command::new(setup);
    c.args(["/S", "/UPDATE", "/R"]);
    if hidden {
        c.args(["/ARGS", "--hidden"]);
    }
    // NSIS wants /D last and without quotes.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::raw_arg(&mut c, format!("/D={}", dir.display()));
    c.spawn().map(drop).map_err(|e| e.to_string())
}

/// The version waiting to be installed.
#[tauri::command]
pub fn update_ready() -> Option<String> {
    READY.lock().unwrap().as_ref().map(|r| r.0.clone())
}

#[tauri::command]
pub async fn update_now(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || install(&app, false)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_newer_version() {
        let at = |v: &str| format!("https://github.com/a/b/releases/tag/v{v}");
        assert_eq!(newer(&at("0.3.10"), "0.3.9"), Some("0.3.10".into()));
        for old in ["0.3.9", "0.3.2", "0.2.99", "1.0", "1.0.x"] {
            assert_eq!(newer(&at(old), "0.3.9"), None, "{old}");
        }
        assert_eq!(newer("", "0.3.9"), None);
    }
}
