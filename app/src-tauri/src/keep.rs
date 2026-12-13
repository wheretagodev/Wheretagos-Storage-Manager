//! What the user told the app to leave alone. Starred things stay listed, at the bottom and never
//! ticked; locked ones are also refused by every command that moves or deletes.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use wsm_core::zones::touches;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Keep {
    pub starred: Vec<String>,
    /// Files, apps and whole folders.
    pub locked: Vec<String>,
}

pub struct KeepState(Mutex<Keep>);

fn file(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("keep.json"))
}

pub fn load(app: &AppHandle) -> KeepState {
    KeepState(Mutex::new(file(app).ok().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()))
}

pub fn get(app: &AppHandle) -> Keep {
    app.state::<KeepState>().0.lock().unwrap().clone()
}

/// An error when the user locked `path`, a folder around it or something in it.
pub fn check(app: &AppHandle, path: &str) -> Result<(), String> {
    if touches(Path::new(path), &get(app).locked) { Err(format!("{path} is locked. Unlock it first.")) } else { Ok(()) }
}

#[tauri::command]
pub fn keep_get(app: AppHandle) -> Keep {
    get(&app)
}

#[tauri::command]
pub fn keep_set(keep: Keep, app: AppHandle) -> Result<(), String> {
    let f = file(&app)?;
    std::fs::create_dir_all(f.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(f, serde_json::to_vec_pretty(&keep).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    *app.state::<KeepState>().0.lock().unwrap() = keep;
    Ok(())
}

/// Windows' own folder picker. None when the user closed it.
#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    app.dialog().file().blocking_pick_folder()?.into_path().ok().map(|p| p.to_string_lossy().into_owned())
}
