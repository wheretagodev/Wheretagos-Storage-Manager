//! Delete suggestions: whole apps and games nobody has used in a while, and big loose files
//! (videos, archives, disk images, old installers). Never a file from inside an app.

use crate::owners::Source;
use crate::scan::{Kind, Node, ScanResult};
use crate::zones::{self, Place};
use serde::Serialize;
use std::collections::HashMap;

const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;
const DAY: u64 = 86_400;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub path: String,
    /// The app's name, or the file or folder name.
    pub name: String,
    /// game, app, video, archive, image, installer, program, file
    pub category: &'static str,
    /// Bytes freed: an app counts its data folders too.
    pub size: u64,
    /// Unix seconds: last played when the launcher says, else the newest change.
    pub last_used: u64,
    /// One line on why, e.g. "Last played 14 months ago".
    pub reason: String,
    /// Index into `ScanResult::owners` for apps and games: removed with their uninstaller.
    pub owner: Option<u32>,
    /// The app has an uninstaller (or launcher link) we can start.
    pub can_uninstall: bool,
    /// Folders go to the Recycle Bin whole.
    pub is_dir: bool,
    #[serde(skip)]
    score: f64,
}

/// "14 months", "2 years".
fn age(secs: u64) -> String {
    let days = secs / DAY;
    match days {
        0..60 => format!("{} days", days.max(1)),
        60..730 => format!("{} months", days / 30),
        _ => format!("{} years", days / 365),
    }
}

/// System parts nobody should uninstall to free space.
fn essential(name: &str) -> bool {
    let n = name.to_lowercase();
    ["redistributable", "runtime", "driver", "sdk", ".net", "framework", "visual c++", "webview2", "update", "chipset", "build tools", "directx"]
        .iter()
        .any(|w| n.contains(w))
}

fn file_category(name: &str) -> Option<(&'static str, u64)> {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase())?;
    Some(match ext.as_str() {
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "flv" | "m4v" | "mpg" | "mpeg" | "ts" => ("video", 200 * MB),
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" => ("archive", 100 * MB),
        "iso" | "img" => ("image", 500 * MB),
        "exe" | "msi" => ("installer", 20 * MB),
        _ => ("file", 2 * GB),
    })
}

/// Everything worth deleting in `r`, best first. Loose files and apps count as stale when
/// untouched for `stale_days`; installers in Downloads or on the Desktop after 30 days.
pub fn suggest(r: &ScanResult, now: u64, stale_days: u64) -> Vec<Suggestion> {
    let stale = stale_days * DAY;
    let mut out = vec![];
    // An app's size is its install folder plus its data folders.
    let mut apps: HashMap<u32, (u64, u64, String)> = HashMap::new();
    let mut data: HashMap<u32, u64> = HashMap::new();
    zones::walk(r, &mut |path, n: &Node, place| {
        let idle = now.saturating_sub(n.modified);
        let mut push = |category, reason: String, weight: f64| {
            out.push(Suggestion {
                path: path.to_string_lossy().into(),
                name: n.name.to_string(),
                category,
                size: n.size,
                last_used: n.modified,
                reason,
                owner: None,
                can_uninstall: false,
                is_dir: n.kind != Kind::File,
                score: n.size as f64 * (idle as f64 / stale.max(1) as f64).min(4.0) * weight,
            })
        };
        match (place, n.kind) {
            (Place::App, Kind::Owner(i)) => {
                let e = apps.entry(i).or_insert((0, 0, path.to_string_lossy().into()));
                e.0 += n.size;
                e.1 = e.1.max(n.modified);
            }
            (Place::App, Kind::Data(i)) => *data.entry(i).or_default() += n.size,
            (Place::Free { bundle: true }, _) if n.modified > 0 && idle >= stale && n.size >= GB => {
                push("program", format!("Program or project nothing has registered, files unchanged for {}", age(idle)), 0.6)
            }
            (Place::Free { .. }, Kind::File) if n.modified > 0 => {
                let Some((category, min)) = file_category(&n.name) else { return };
                let lower = path.to_string_lossy().to_lowercase();
                let installer = category == "installer";
                let loose = lower.contains("\\downloads\\") || lower.contains("\\desktop\\");
                // An .exe elsewhere may be a portable app: only installers that were downloaded.
                if n.size < min || (installer && !loose) {
                    return;
                }
                let limit = if installer { stale.min(30 * DAY) } else { stale };
                if idle < limit {
                    return;
                }
                let reason = match category {
                    "installer" => format!("Downloaded program, {} old: most likely an installer", age(idle)),
                    "file" => format!("Large file, not changed in {}", age(idle)),
                    _ => format!("Not changed in {}", age(idle)),
                };
                push(category, reason, if installer { 1.5 } else if category == "file" { 0.5 } else { 1.0 });
            }
            _ => {}
        }
    });
    for (i, (size, modified, path)) in apps {
        let Some(o) = r.owners.get(i as usize) else { continue };
        let used = o.last_used.unwrap_or(modified);
        let idle = now.saturating_sub(used);
        let total = size + data.get(&i).copied().unwrap_or(0);
        // With the unused filter off (0 days) every app is listed, whatever its size.
        if idle < stale || (stale > 0 && (used == 0 || total < 500 * MB)) || essential(&o.name) {
            continue;
        }
        let game = !matches!(o.source, Source::Registry | Source::Store);
        out.push(Suggestion {
            path,
            name: o.name.clone(),
            category: if game { "game" } else { "app" },
            size: total,
            last_used: used,
            reason: match o.last_used {
                Some(_) if game => format!("Last played {} ago", age(idle)),
                Some(_) => format!("Last opened {} ago", age(idle)),
                None => format!("Not updated in {}", age(idle)),
            },
            owner: Some(i),
            can_uninstall: o.uninstall.is_some(),
            is_dir: true,
            score: total as f64 * (idle as f64 / stale.max(1) as f64).min(4.0),
        });
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out.truncate(500);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::owners::Owner;
    use crate::scan::Method;

    fn node(name: &str, size: u64, modified: u64, kind: Kind, children: Vec<Node>) -> Node {
        Node { name: name.into(), size, files: 1, modified, kind, children }
    }

    #[test]
    fn suggests_whole_apps_and_loose_files_only() {
        let now = 1000 * DAY;
        let old = now - 400 * DAY;
        let file = |name: &str, size| node(name, size, old, Kind::File, vec![]);
        let root = node(
            r"D:\",
            0,
            0,
            Kind::Dir,
            vec![
                node("SteamLibrary", 0, now, Kind::Dir, vec![node("steamapps", 0, now, Kind::Dir, vec![node("common", 0, now, Kind::Dir, vec![
                    node("Game", 50 * GB, now, Kind::Owner(0), vec![]),
                ])])]),
                node("Movies", 0, old, Kind::Dir, vec![file("a.mkv", GB), file("tiny.mp4", MB)]),
                node("Tool", 3 * GB, old, Kind::Dir, vec![file("tool.exe", MB), file("core.dll", MB), file("big.pak", 3 * GB)]),
                node("Downloads", 0, old, Kind::Dir, vec![file("setup.exe", 100 * MB)]),
                node("Windows", 0, old, Kind::Dir, vec![file("huge.iso", 5 * GB)]),
            ],
        );
        let owner = Owner {
            name: "Game".into(),
            root: r"D:\Game".into(),
            source: Source::Steam,
            uninstall: None,
            last_used: Some(old),
            icon: None,
            publisher: None,
        };
        let r = ScanResult { root_path: r"D:\".into(), root, owners: vec![owner], method: Method::Walk, fallback: None };
        let got: Vec<_> = suggest(&r, now, 180).into_iter().map(|s| (s.name, s.category)).collect();
        assert_eq!(got[0], ("Game".into(), "game"));
        assert!(got.contains(&("a.mkv".into(), "video")));
        assert!(got.contains(&("setup.exe".into(), "installer")));
        assert!(got.contains(&("Tool".into(), "program")), "unregistered program offered whole");
        assert!(!got.iter().any(|(n, _)| n == "big.pak" || n == "tiny.mp4" || n == "huge.iso"), "{got:?}");
    }
}
