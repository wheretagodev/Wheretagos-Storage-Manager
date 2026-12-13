//! Keeps the folder sizes of past scans (one look per drive and day) to show what got bigger.

use crate::{AppState, now, result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, State};
use wsm_core::grown::{self, Grown, Sizes};
use wsm_core::scan::{Method, ScanResult};

const KEEP: usize = 30;

#[derive(Serialize, Deserialize)]
struct Look {
    /// The fast scan reads folders the other cannot: only looks of the same kind compare.
    fast: bool,
    sizes: Sizes,
}

/// Looks at this drive with their time, newest first. Files are `sizes\C-<time>.json`.
fn looks(app: &AppHandle, root: &str) -> Vec<(u64, PathBuf)> {
    let Ok(dir) = app.path().app_local_data_dir() else { return vec![] };
    let letter = root.get(..1).unwrap_or("_").to_uppercase();
    let mut v: Vec<_> = std::fs::read_dir(dir.join("sizes"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let at = name.strip_prefix(&format!("{letter}-"))?.strip_suffix(".json")?.parse().ok()?;
            Some((at, e.path()))
        })
        .collect();
    v.sort_by(|a, b| b.cmp(a));
    v
}

fn read(path: &Path) -> Option<Look> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Called after every scan of a whole drive. The first look of a day is the one kept.
pub fn remember(app: &AppHandle, r: &ScanResult) {
    if r.root_path.trim_end_matches('\\').len() != 2 {
        return;
    }
    let fast = r.method == Method::Mft;
    let old = looks(app, &r.root_path);
    if old.iter().any(|(at, p)| at / 86_400 == now() / 86_400 && read(p).is_some_and(|l| l.fast == fast)) {
        return;
    }
    let Ok(dir) = app.path().app_local_data_dir().map(|d| d.join("sizes")) else { return };
    let letter = r.root_path.get(..1).unwrap_or("_").to_uppercase();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(b) = serde_json::to_vec(&Look { fast, sizes: grown::sizes(r) }) {
        let _ = std::fs::write(dir.join(format!("{letter}-{}.json", now())), b);
    }
    for (_, p) in old.iter().skip(KEEP) {
        let _ = std::fs::remove_file(p);
    }
}

#[derive(Serialize)]
pub struct Growth {
    /// Times of the looks to compare with, newest first.
    looks: Vec<u64>,
    since: Option<u64>,
    items: Vec<Grown>,
}

/// What grew on the scanned drive since the look at `since`, or since the last one before this scan.
#[tauri::command]
pub async fn grown(since: Option<u64>, app: AppHandle, state: State<'_, AppState>) -> Result<Growth, String> {
    let r = result(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let fast = r.method == Method::Mft;
        let mut all: Vec<_> = looks(&app, &r.root_path).into_iter().filter_map(|(at, p)| Some((at, read(&p)?))).filter(|(_, l)| l.fast == fast).collect();
        // The look made by this very scan says nothing.
        let here = grown::sizes(&r);
        all.retain(|(_, l)| l.sizes != here);
        let pick = all.iter().position(|(at, _)| Some(*at) == since).unwrap_or(0);
        Growth { looks: all.iter().map(|(at, _)| *at).collect(), since: all.get(pick).map(|(at, _)| *at), items: all.get(pick).map(|(_, l)| grown::since(&r, &l.sizes)).unwrap_or_default() }
    })
    .await
    .map_err(|e| e.to_string())
}
