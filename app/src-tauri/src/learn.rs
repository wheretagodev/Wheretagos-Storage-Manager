//! Remembers the user's corrections: see `wsm_core::lessons`.

use crate::{fit, journal};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Manager};
use wsm_core::lessons::{Lesson, Lessons};
use wsm_core::sort::{self, Move};

pub struct LearnState(Mutex<Lessons>);

fn file(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_local_data_dir().ok().map(|d| d.join("lessons.json"))
}

pub fn load(app: &AppHandle) -> LearnState {
    LearnState(Mutex::new(file(app).and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()))
}

fn save(app: &AppHandle, l: &Lessons) -> Result<(), String> {
    let f = file(app).ok_or("No app data folder.")?;
    std::fs::create_dir_all(f.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(f, serde_json::to_vec_pretty(l).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// The lessons, with what the user moved since the last look.
fn now(app: &AppHandle) -> MutexGuard<'_, Lessons> {
    let mut l = app.state::<LearnState>().inner().0.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(dir) = journal(app)
        && l.look(&sort::history(&dir))
    {
        let _ = save(app, &l);
    }
    l
}

/// Sends files like the corrected ones where those went.
pub fn apply(app: &AppHandle, plan: &mut Vec<Move>) {
    now(app).apply(plan);
}

#[tauri::command]
pub async fn lessons(app: AppHandle) -> Vec<Lesson> {
    tauri::async_runtime::spawn_blocking(move || now(&app).list.clone()).await.unwrap_or_default()
}

#[tauri::command]
pub fn lesson_forget(lesson: Lesson, app: AppHandle) -> Result<(), String> {
    let state = app.state::<LearnState>();
    let mut l = state.0.lock().unwrap_or_else(|e| e.into_inner());
    l.list.retain(|x| *x != lesson);
    save(&app, &l)
}

/// Files like `path` go to `folder` from now on.
#[tauri::command]
pub fn lesson_teach(path: String, folder: String, app: AppHandle) -> Result<(), String> {
    fit(Path::new(&folder))?;
    let state = app.state::<LearnState>();
    let mut l = state.0.lock().unwrap_or_else(|e| e.into_inner());
    if !l.teach(Path::new(&path), &folder) {
        return Err("Nothing in its name or where it came from tells which files are like it.".into());
    }
    save(&app, &l)
}
