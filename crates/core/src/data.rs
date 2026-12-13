//! Labels data folders (AppData, ProgramData, saved games) with the app they belong to,
//! so a 300 GB AppData splits into "Chrome", "Discord", "Google Play Games"... instead of one blob.

use crate::owners::{Owner, Source, path_key};
use crate::scan::{Kind, Node, ScanResult};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

/// Lowercase letters and digits only: "Battle.net" and "Battle net" both become "battlenet".
pub(crate) fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

struct Index {
    exact: HashMap<String, u32>,
    names: Vec<(String, u32)>,
}

impl Index {
    fn new(owners: &[Owner]) -> Self {
        let mut exact = HashMap::new();
        let mut names = vec![];
        for (i, o) in owners.iter().enumerate() {
            let i = i as u32;
            let name = norm(&o.name);
            // Store packages are Name_version_arch__publisher: only the name is shared with their data folder.
            let folder = Path::new(&o.root).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
            let folder = norm(if o.source == Source::Store { folder.split('_').next().unwrap_or_default() } else { &folder });
            for key in [name.clone(), folder] {
                if key.len() >= 3 {
                    exact.entry(key).or_insert(i);
                }
            }
            names.push((name, i));
        }
        Index { exact, names }
    }

    /// Stricter, for Documents: people keep their own folders there ("roblox-game"), so the folder's
    /// name must be the app's, or the start of it.
    fn find_in_documents(&self, dir: &str) -> Option<u32> {
        let k = norm(dir);
        self.exact.get(&k).copied().or_else(|| self.names.iter().find(|(n, _)| k.len() >= 6 && n.starts_with(&k)).map(|&(_, i)| i))
    }

    /// The owner a data folder named `dir` belongs to: an exact name first, else a name that starts
    /// or ends with the other ("Roblox" for "Roblox Player", "FortniteGame" for "Fortnite").
    /// Publisher and system folders never match loosely, so "Microsoft" never picks a random
    /// Microsoft app, and short names need an exact match.
    fn find(&self, dir: &str) -> Option<u32> {
        let k = norm(dir);
        if k.len() < 3 {
            return None;
        }
        if let Some(&i) = self.exact.get(&k) {
            return Some(i);
        }
        if GENERIC.contains(&k.as_str()) {
            return None;
        }
        self.names
            .iter()
            .filter(|(n, _)| {
                (k.len() >= 5 && n.starts_with(&k)) || (n.len() >= 5 && k.starts_with(n.as_str())) || (k.len() >= 6 && n.ends_with(&k))
            })
            .min_by_key(|(n, _)| n.len().abs_diff(k.len()))
            .map(|&(_, i)| i)
    }
}

const GENERIC: [&str; 24] = [
    "microsoft", "google", "nvidia", "intel", "amd", "razer", "adobe", "apple", "windows", "packages", "programs", "temp",
    "cache", "logs", "common", "steam", "mozilla", "jetbrains", "logitech", "autodesk", "corsair", "realtek", "package",
    "crashdumps",
];

/// Folders whose subfolders are each some app's data.
fn is_data_root(parts: &[String]) -> bool {
    let p: Vec<&str> = parts.iter().map(String::as_str).collect();
    matches!(
        p.as_slice(),
        [_, "programdata"]
            | [_, "users", _, "appdata", "local" | "roaming" | "locallow"]
            | [_, "users", _, "saved games"]
            | [_, "users", _, "documents"]
            | [_, "users", _, "documents", "my games"]
            | [_, "users", _, "onedrive", "documents"]
    )
}

pub(crate) fn attribute(root: &mut Node, root_path: &Path, owners: &[Owner]) {
    if owners.is_empty() {
        return;
    }
    let index = Index::new(owners);
    let parts = path_key(root_path).split('\\').filter(|s| !s.is_empty()).map(str::to_string).collect();
    visit(root, parts, &index);
}

fn visit(node: &mut Node, parts: Vec<String>, index: &Index) {
    if parts.last().is_some_and(|p| p == "documents") && is_data_root(&parts) {
        for child in node.children.iter_mut().filter(|c| c.kind == Kind::Dir) {
            if child.name.eq_ignore_ascii_case("my games") {
                visit(child, [parts.clone(), vec!["my games".into()]].concat(), index);
            } else if let Some(id) = index.find_in_documents(&child.name) {
                child.kind = Kind::Data(id);
            }
        }
        return;
    }
    if is_data_root(&parts) {
        for child in node.children.iter_mut().filter(|c| c.kind == Kind::Dir) {
            match index.find(&child.name) {
                Some(id) => child.kind = Kind::Data(id),
                // A publisher folder ("Google") holding the app's own folder ("Play Games").
                None => {
                    let store = child.name.eq_ignore_ascii_case("packages");
                    for grand in child.children.iter_mut().filter(|c| c.kind == Kind::Dir) {
                        let name = if store { grand.name.split('_').next().unwrap_or_default() } else { &grand.name };
                        if let Some(id) = index.find(name) {
                            grand.kind = Kind::Data(id);
                        }
                    }
                }
            }
        }
        return;
    }
    // Data roots sit at most 5 levels deep (c:\users\me\appdata\local).
    if parts.len() >= 5 {
        return;
    }
    for child in node.children.iter_mut().filter(|c| c.kind == Kind::Dir) {
        let mut p = parts.clone();
        p.push(child.name.to_lowercase());
        visit(child, p, index);
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Leftover {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub modified: u64,
    /// high: preselected; medium and low: shown, not picked.
    pub confidence: &'static str,
    pub reason: String,
}

/// System and shared folders that are never leftovers, whatever their age.
const SHARED: [&str; 26] = [
    "comms", "connecteddevicesplatform", "d3dscache", "virtualstore", "publishers", "packagecache", "squirreltemp",
    "nvidiacorporation", "ati", "dell", "hp", "lenovo", "asus", "msi", "softwaredistribution", "ssh", "usoshared",
    "usoprivate", "regidcommicrosoft", "history", "applicationdata", "desktop", "documents", "startmenu", "templates",
    "fontcache",
];

/// AppData and ProgramData folders that no installed app claims: likely left by apps that are gone.
/// Saved-game folders are never listed (saves outlive the game on purpose).
pub fn leftovers(r: &ScanResult, now: u64) -> Vec<Leftover> {
    let names: Vec<String> = r.owners.iter().map(|o| norm(&o.name)).collect();
    let publishers: Vec<String> = r.owners.iter().filter_map(|o| o.publisher.as_deref().map(norm)).filter(|p| p.len() >= 3).collect();
    let mut out = vec![];
    let mut path = std::path::PathBuf::from(&r.root_path);
    let parts = path_key(&path).split('\\').filter(|s| !s.is_empty()).map(str::to_string).collect();
    walk_left(&r.root, parts, &mut path, &mut |path, n| {
        let k = norm(&n.name);
        let age = now.saturating_sub(n.modified);
        let skip = k.len() < 3
            || n.name.starts_with(['.', '{', '$'])
            || GENERIC.contains(&k.as_str())
            || SHARED.contains(&k.as_str())
            || n.modified == 0
            || age < 30 * 86_400
            || n.size < 1 << 20
            || n.children.iter().any(|c| matches!(c.kind, Kind::Data(_) | Kind::Owner(_)))
            || publishers.iter().any(|p| p == &k || p.starts_with(&k));
        if skip {
            return;
        }
        let has_exe = n.children.iter().any(|c| c.kind == Kind::File && c.name.to_lowercase().ends_with(".exe"));
        let similar = names.iter().find(|a| k.len() >= 4 && (a.contains(&k) || (a.len() >= 4 && k.contains(a.as_str()))));
        let months = age / (30 * 86_400);
        let (confidence, reason) = if has_exe {
            ("low", "Holds its own programs: it may be a portable app".to_string())
        } else if similar.is_some() {
            ("low", "Its name looks like an installed app's".to_string())
        } else if age >= 180 * 86_400 {
            ("high", format!("No installed app uses it; untouched for {months} months"))
        } else {
            ("medium", format!("No installed app uses it; untouched for {months} months"))
        };
        out.push(Leftover { path: path.to_string_lossy().into(), name: n.name.to_string(), size: n.size, modified: n.modified, confidence, reason });
    });
    out.sort_by(|a, b| (a.confidence != "high").cmp(&(b.confidence != "high")).then(b.size.cmp(&a.size)));
    out
}

fn walk_left(node: &Node, parts: Vec<String>, path: &mut std::path::PathBuf, f: &mut impl FnMut(&Path, &Node)) {
    let p: Vec<&str> = parts.iter().map(String::as_str).collect();
    if matches!(p.as_slice(), [_, "programdata"] | [_, "users", _, "appdata", "local" | "roaming" | "locallow"]) {
        for c in node.children.iter().filter(|c| c.kind == Kind::Dir) {
            path.push(&*c.name);
            f(path, c);
            path.pop();
        }
        return;
    }
    if parts.len() >= 5 {
        return;
    }
    for c in node.children.iter().filter(|c| c.kind == Kind::Dir) {
        let mut next = parts.clone();
        next.push(c.name.to_lowercase());
        path.push(&*c.name);
        walk_left(c, next, path, f);
        path.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::owners::Source;

    fn dir(name: &str, children: Vec<Node>) -> Node {
        Node { name: name.into(), size: 0, files: 0, modified: 0, kind: Kind::Dir, children }
    }
    fn owner(name: &str, root: &str) -> Owner {
        Owner { name: name.into(), root: root.into(), source: Source::Registry, uninstall: None, last_used: None, icon: None, publisher: None }
    }

    #[test]
    fn labels_appdata_folders_with_their_app() {
        let mut root = dir(
            r"C:\",
            vec![dir(
                "Users",
                vec![dir(
                    "me",
                    vec![dir(
                        "AppData",
                        vec![dir(
                            "Local",
                            vec![
                                dir("Discord", vec![]),
                                dir("Roblox", vec![]),
                                dir("Microsoft", vec![]),
                                dir("Google", vec![dir("Play Games", vec![]), dir("Data", vec![])]),
                                dir("Temp", vec![]),
                            ],
                        )],
                    )],
                )],
            )],
        );
        let owners = vec![
            owner("Discord", r"C:\Program Files\Discord"),
            owner("Google Play Games", r"C:\Program Files\Google\Play Games"),
            owner("Roblox Player for me", ""),
            owner("Microsoft Edge", r"C:\Program Files\Microsoft\Edge"),
        ];
        attribute(&mut root, Path::new(r"C:\"), &owners);
        let local = &root.children[0].children[0].children[0].children[0];
        assert_eq!(local.children[0].kind, Kind::Data(0));
        assert_eq!(local.children[1].kind, Kind::Data(2), "prefix of a longer app name");
        assert_eq!(local.children[2].kind, Kind::Dir, "publisher folder never matches loosely");
        let google = &local.children[3];
        assert_eq!(google.kind, Kind::Dir, "publisher folder stays a folder");
        assert_eq!(google.children[0].kind, Kind::Data(1));
        assert_eq!(google.children[1].kind, Kind::Dir);
        assert_eq!(local.children[4].kind, Kind::Dir);
    }

    #[test]
    fn documents_match_apps_strictly() {
        let mut root = dir(r"C:\", vec![dir("Users", vec![dir("me", vec![dir("Documents", vec![dir("MuseScore4", vec![]), dir("roblox-game", vec![]), dir("My Games", vec![dir("Terraria", vec![])])])])])]);
        let owners = [owner("MuseScore Studio 4", r"C:\Program Files\MuseScore 4"), owner("Roblox", r"C:\R\Roblox"), owner("Terraria", r"C:\G\Terraria")];
        attribute(&mut root, Path::new(r"C:\"), &owners);
        let docs = &root.children[0].children[0].children[0].children;
        assert_eq!((docs[0].kind, docs[1].kind, docs[2].children[0].kind), (Kind::Data(0), Kind::Dir, Kind::Data(2)));
    }

    #[test]
    fn finds_folders_of_removed_apps() {
        let day = 86_400;
        let now = 1000 * day;
        let mk = |name: &str, modified: u64, kind: Kind, children: Vec<Node>| Node { name: name.into(), size: 5 << 20, files: 1, modified, kind, children };
        let old = now - 400 * day;
        let local = mk(
            "Local",
            now,
            Kind::Dir,
            vec![
                mk("OldGame", old, Kind::Dir, vec![]),
                mk("Discord", old, Kind::Data(0), vec![]),
                mk("Razer", old, Kind::Dir, vec![]),
                mk("Fresh", now, Kind::Dir, vec![]),
                mk("Portable", old, Kind::Dir, vec![mk("run.exe", old, Kind::File, vec![])]),
            ],
        );
        let root = dir(r"C:\", vec![dir("Users", vec![dir("me", vec![dir("AppData", vec![local])])])]);
        let mut razer = owner("Razer Synapse", r"C:\Razer");
        razer.publisher = Some("Razer Inc.".into());
        let r = ScanResult { root_path: r"C:\".into(), root, owners: vec![owner("Discord", r"C:\D"), razer], method: crate::scan::Method::Walk, fallback: None };
        let got: Vec<_> = leftovers(&r, now).into_iter().map(|l| (l.name, l.confidence)).collect();
        assert_eq!(got, vec![("OldGame".to_string(), "high"), ("Portable".to_string(), "low")]);
    }
}
