//! Commands for moving files to OneDrive or Google Drive and browsing what is there.

use crate::{AppState, now, result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager, State as TauriState};
use wsm_core::cloud::{self, Cloud, Item, Provider, State, Upload};
use wsm_core::quota::{self, Quota};

/// Guards `uploads.json`.
static FILE: Mutex<()> = Mutex::new(());
/// One copy at a time.
pub(crate) static COPYING: Mutex<()> = Mutex::new(());

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn file(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_local_data_dir().ok().map(|d| d.join("uploads.json"))
}

fn read(app: &AppHandle) -> Vec<Upload> {
    file(app).and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Changes the upload list on disk and returns what `f` returns.
fn change<T>(app: &AppHandle, f: impl FnOnce(&mut Vec<Upload>) -> T) -> Result<T, String> {
    let _guard = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = read(app);
    let out = f(&mut list);
    let path = file(app).ok_or("No app data folder.")?;
    std::fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
    std::fs::write(path, serde_json::to_vec_pretty(&list).map_err(err)?).map_err(err)?;
    Ok(out)
}

pub(crate) fn clouds() -> Vec<Cloud> {
    let mut v = cloud::onedrive();
    if let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() {
        v.extend(disks.iter().filter(|d| crate::is_cloud_drive(d)).filter_map(|d| cloud::google(d.mount_point())));
    }
    v
}

#[derive(Serialize)]
pub struct Found {
    #[serde(flatten)]
    cloud: Cloud,
    quota: Option<Quota>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudStatus {
    clouds: Vec<Found>,
    /// Newest first.
    uploads: Vec<Upload>,
}

#[tauri::command]
pub async fn cloud_status(app: AppHandle) -> Result<CloudStatus, String> {
    tauri::async_runtime::spawn_blocking(move || CloudStatus { clouds: clouds().into_iter().map(|cloud| Found { quota: quota::of(cloud.provider), cloud }).collect(), uploads: read(&app).into_iter().rev().collect() }).await.map_err(err)
}

/// Moves one of the user's own files or folders into the cloud folder `root`. The space comes
/// back later, once `watch` sees the upload finished.
#[tauri::command]
pub async fn cloud_upload(path: String, root: String, app: AppHandle, state: TauriState<'_, AppState>) -> Result<(), String> {
    // What Sort listed was already checked to be the user's own; anything else needs the scan to tell.
    let listed = state.0.lock().unwrap().plan.iter().any(|m| m.from == path);
    let r = if listed { None } else { Some(result(&state)?) };
    crate::keep::check(&app, &path)?;
    tauri::async_runtime::spawn_blocking(move || {
        let from = PathBuf::from(&path);
        let all = clouds();
        let target = all.iter().find(|c| c.root == root).ok_or("That cloud folder is not available. Is its app running?")?.clone();
        if all.iter().any(|c| cloud::inside(&from, c)) {
            return Err("That is already in the cloud folder.".into());
        }
        if r.is_some_and(|r| !wsm_core::zones::own(&r, &from)) {
            return Err("Only your own files can go to the cloud: this belongs to an app, a project or Windows.".into());
        }
        let (size, _) = cloud::measure(&from).map_err(err)?;
        let same_drive = path.get(..2).map(str::to_uppercase) == root.get(..2).map(str::to_uppercase);
        if !same_drive {
            // The copy waits on this PC until it is uploaded (Google Drive's letter reports the disk holding its cache).
            let disks = sysinfo::Disks::new_with_refreshed_list().map_err(err)?;
            let free = disks.iter().find(|d| root.to_uppercase().starts_with(&d.mount_point().to_string_lossy().to_uppercase())).map_or(0, |d| d.available_space());
            if free < size + (2 << 30) {
                return Err(format!("Uploading needs {} GB free for a while; there are {} GB.", (size >> 30) + 3, free >> 30));
            }
        }
        let name = from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let id = change(&app, |list| {
            let id = format!("{}-{}", now(), list.len());
            list.push(Upload {
                id: id.clone(),
                name,
                provider: target.provider,
                from: path,
                to: String::new(),
                size,
                at: now(),
                state: State::Copying,
                copied: !same_drive,
                error: None,
            });
            id
        })?;
        std::thread::spawn(move || {
            let _one = COPYING.lock().unwrap_or_else(|e| e.into_inner());
            let placed = cloud::place(&from, &target);
            let _ = change(&app, |list| {
                let Some(u) = list.iter_mut().find(|u| u.id == id) else { return };
                match placed {
                    Ok((to, copied)) => {
                        u.to = to.to_string_lossy().into();
                        u.copied = copied;
                        u.state = State::Uploading;
                    }
                    Err(e) => fail(u, e),
                }
            });
            check(&app);
        });
        Ok(())
    })
    .await
    .map_err(err)?
}

fn fail(u: &mut Upload, e: impl std::fmt::Display) {
    u.state = State::Failed;
    u.error = Some(e.to_string());
}

/// Moves every finished upload on: recycles the original, or sees that OneDrive freed the space.
fn check(app: &AppHandle) {
    static ONE: Mutex<()> = Mutex::new(());
    let Ok(_one) = ONE.try_lock() else { return };
    for mut u in read(app).into_iter().filter(|u| u.state == State::Uploading) {
        step(&mut u);
        if u.state != State::Uploading {
            let _ = change(app, |list| list.iter_mut().filter(|x| x.id == u.id).for_each(|x| *x = u.clone()));
        }
    }
}

fn step(u: &mut Upload) {
    let to = Path::new(&u.to);
    match cloud::uploaded(to, u.provider) {
        // The cloud folder itself is away (its app is closed): wait. Otherwise the file was removed.
        Err(_) if !to.parent().is_some_and(Path::exists) => return,
        Err(e) => return fail(u, e),
        Ok(false) => {
            // OneDrive frees the space itself once the file is uploaded and marked cloud-only.
            // A file it holds open right now is marked on the next round.
            if u.provider == Provider::OneDrive {
                let _ = cloud::keep_local(to, false);
            }
            return;
        }
        Ok(true) => {}
    }
    if u.copied && Path::new(&u.from).exists() {
        match cloud::measure(Path::new(&u.from)) {
            Ok((size, changed)) if size == u.size && changed <= u.at => {
                if let Err(e) = crate::to_recycle_bin(&[u.from.clone()]) {
                    return fail(u, format!("Uploaded, but the original is still here: {e}"));
                }
            }
            Ok(_) => return fail(u, "Uploaded, but the original changed meanwhile, so it was kept."),
            Err(e) => return fail(u, e),
        }
    }
    u.state = State::Done;
}

/// Runs for the app's lifetime.
pub fn watch(app: &AppHandle) {
    // A copy cut short by closing the app: the original is untouched.
    if read(app).iter().any(|u| u.state == State::Copying) {
        let _ = change(app, |list| list.iter_mut().filter(|u| u.state == State::Copying).for_each(|u| fail(u, "Interrupted. The original is where it was.")));
    }
    loop {
        check(app);
        std::thread::sleep(Duration::from_secs(10));
    }
}

fn in_cloud(path: &str) -> Result<Cloud, String> {
    clouds().into_iter().find(|c| cloud::inside(Path::new(path), c)).ok_or_else(|| "That is not in a cloud folder.".into())
}

#[tauri::command]
pub async fn cloud_list(path: String) -> Result<Vec<Item>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        in_cloud(&path)?;
        cloud::list(Path::new(&path)).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Keeps a OneDrive item on this PC too, or only in the cloud.
#[tauri::command]
pub async fn cloud_keep(path: String, local: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        if in_cloud(&path)?.provider != Provider::OneDrive {
            return Err("Google Drive manages its own space.".into());
        }
        cloud::keep_local(Path::new(&path), local).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Deletes from the cloud folder. The cloud app deletes them everywhere and keeps them in its own bin for a while.
#[tauri::command]
pub async fn cloud_delete(paths: Vec<String>, app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let key = |p: &str| wsm_core::owners::path_key(Path::new(p));
        for p in &paths {
            if key(&in_cloud(p)?.root) == key(p) {
                return Err("That is the whole cloud folder.".into());
            }
            crate::keep::check(&app, p)?;
        }
        crate::to_recycle_bin(&paths)
    })
    .await
    .map_err(err)?
}

/// Bytes and files in a cloud folder. Reads every folder name in it, which takes a while.
#[tauri::command]
pub async fn cloud_used(root: String) -> Result<(u64, u64), String> {
    tauri::async_runtime::spawn_blocking(move || in_cloud(&root).map(|c| cloud::used(Path::new(&c.root)))).await.map_err(err)?
}

/// Forgets finished and failed uploads. Files are not touched.
#[tauri::command]
pub fn cloud_clear(app: AppHandle) -> Result<(), String> {
    change(&app, |list| list.retain(|u| matches!(u.state, State::Copying | State::Uploading)))
}
