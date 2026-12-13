//! What suggestions and autosort may touch: never Windows, Program Files, AppData or the
//! inside of an app; only loose files and whole apps.

use crate::scan::{Kind, Node, ScanResult};
use std::path::{Path, PathBuf};

/// Folders and files that are never suggested or moved, whatever is inside.
pub fn protected(path: &Path) -> bool {
    let key = crate::owners::path_key(path);
    let parts: Vec<&str> = key.split('\\').filter(|s| !s.is_empty()).collect();
    match parts.as_slice() {
        [_, top, ..] if top.starts_with('$') => true,
        [_, top, ..]
            if matches!(
                *top,
                "windows"
                    | "program files"
                    | "program files (x86)"
                    | "programdata"
                    | "system volume information"
                    | "recovery"
                    | "windowsapps"
                    | "xboxgames"
                    | "perflogs"
                    | "msocache"
                    | "config.msi"
                    | "pagefile.sys"
                    | "hiberfil.sys"
                    | "swapfile.sys"
                    | "dumpstack.log"
                    | "dumpstack.log.tmp"
            ) =>
        {
            true
        }
        // App data belongs to apps (the junk cleaner handles caches); Default is the template profile.
        [_, "users", _, "appdata", ..] | [_, "users", "default" | "default user" | "all users", ..] => true,
        // Everything in a Steam library belongs to a game or the workshop, registered or not;
        // dot folders (.android, .gradle, .git...) hold tools' own files.
        _ => parts.iter().any(|p| *p == "steamapps" || (p.starts_with('.') && p.len() > 1)),
    }
}

/// The user's profile and its standard folders: a stray `.vscode` or a downloaded .dll in there
/// never makes them a program.
fn personal(path: &Path) -> bool {
    let key = crate::owners::path_key(path);
    let parts: Vec<&str> = key.split('\\').filter(|s| !s.is_empty()).collect();
    match parts.as_slice() {
        [_, "users"] | [_, "users", _] => true,
        [_, "users", _, f] => {
            f.starts_with("onedrive") || matches!(*f, "desktop" | "documents" | "downloads" | "pictures" | "videos" | "music")
        }
        _ => false,
    }
}

/// Project files point at the videos, pictures and sounds beside them by path: moving those breaks the project.
const PROJECTS: [&str; 17] = [
    ".sln", ".csproj", ".uproject", ".xcodeproj", ".prproj", ".aep", ".drp", ".veg", ".kdenlive", ".mlt", ".blend", ".als", ".flp", ".tex", ".aup3", ".indd", "project.godot",
];

/// Whether `path` is one of the `kept` paths, inside one, or holds one.
pub fn touches(path: &Path, kept: &[String]) -> bool {
    let p = crate::owners::path_key(path);
    kept.iter().any(|k| {
        let k = crate::owners::path_key(Path::new(k));
        p == k || p.starts_with(&format!("{}\\", k.trim_end_matches('\\'))) || k.starts_with(&format!("{}\\", p.trim_end_matches('\\')))
    })
}

/// Whether `path` lies inside one of the `kept` folders.
pub fn within(path: &Path, kept: &[String]) -> bool {
    path.parent().is_some_and(|d| d.ancestors().any(|a| kept.iter().any(|k| crate::owners::path_key(a) == crate::owners::path_key(Path::new(k)))))
}

/// A folder that looks like a program or a code project: its files only make sense together.
pub fn is_bundle(path: &Path, dir: &Node) -> bool {
    if personal(path) {
        return false;
    }
    // A saved web page: its .html beside it needs these.
    if dir.name.ends_with("_files") {
        return true;
    }
    let (mut exe, mut dll) = (0, 0);
    for c in &dir.children {
        let name = c.name.to_lowercase();
        if matches!(
            name.as_str(),
            ".git" | "node_modules" | "package.json" | "manifest.json" | "cargo.toml" | "pyproject.toml" | "cmakelists.txt" | ".vscode" | ".idea" | "venv" | ".venv" | "cachedir.tag"
        ) || PROJECTS.iter().any(|e| name.ends_with(e))
        {
            return true;
        }
        exe += usize::from(c.kind == Kind::File && name.ends_with(".exe"));
        dll += usize::from(c.kind == Kind::File && name.ends_with(".dll"));
    }
    // More programs than libraries is a pile of downloads, not one program.
    exe > 0 && dll >= exe
}

/// Where a node sits, for the walkers below.
pub enum Place {
    /// A whole app or game, or an app's data folder: one unit, never looked inside.
    App,
    /// A folder (`bundle` when it is an unregistered program or project) or a loose file.
    Free { bundle: bool },
}

/// Visits every app, data folder, free folder and free file under the scan root with its
/// full path. Protected zones are skipped; apps, data folders and bundles are not entered.
pub fn walk<'a>(r: &'a ScanResult, f: &mut impl FnMut(&Path, &'a Node, Place)) {
    fn go<'a>(n: &'a Node, path: &mut PathBuf, f: &mut impl FnMut(&Path, &'a Node, Place)) {
        for c in &n.children {
            path.push(&*c.name);
            match c.kind {
                // An owner that holds other owners (Steam and its games) is entered for those only.
                Kind::Data(_) => f(path, c, Place::App),
                Kind::Owner(_) => {
                    if c.children.is_empty() {
                        f(path, c, Place::App);
                    } else {
                        inside_app(c, path, f);
                    }
                }
                // Protected folders still hold whole apps (Program Files, Steam libraries): look for those only.
                Kind::Dir if protected(path) => inside_app(c, path, f),
                _ if protected(path) => {}
                Kind::Dir => {
                    let bundle = is_bundle(path, c);
                    f(path, c, Place::Free { bundle });
                    if !bundle {
                        go(c, path, f);
                    }
                }
                Kind::File => f(path, c, Place::Free { bundle: false }),
            }
            path.pop();
        }
    }
    fn inside_app<'a>(n: &'a Node, path: &mut PathBuf, f: &mut impl FnMut(&Path, &'a Node, Place)) {
        for c in n.children.iter().filter(|c| c.kind != Kind::File) {
            path.push(&*c.name);
            match c.kind {
                Kind::Data(_) => f(path, c, Place::App),
                Kind::Owner(_) if c.children.is_empty() => f(path, c, Place::App),
                _ => inside_app(c, path, f),
            }
            path.pop();
        }
    }
    go(&r.root, &mut PathBuf::from(&r.root_path), f);
}

/// Whether `path` is the user's own file or folder, free to leave this PC whole: not an app, not
/// part of one, not a standard Windows folder and not holding an app.
pub fn own(r: &ScanResult, path: &Path) -> bool {
    fn has_app(n: &Node) -> bool {
        matches!(n.kind, Kind::Owner(_) | Kind::Data(_)) || n.children.iter().any(has_app)
    }
    let key = crate::owners::path_key(path);
    let mut ok = false;
    walk(r, &mut |p, n, place| {
        if matches!(place, Place::Free { .. }) && n.size > 0 && crate::owners::path_key(p) == key {
            ok = !personal(p) && !has_app(n);
        }
    });
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_folders_are_never_a_program() {
        let file = |n: &str| Node { name: n.into(), size: 1, files: 1, modified: 1, kind: Kind::File, children: vec![] };
        let dir = |children| Node { name: "d".into(), size: 1, files: 1, modified: 1, kind: Kind::Dir, children };
        let app = dir(vec![file("a.exe"), file("b.dll"), file(".git")]);
        for p in [r"C:\Users\me", r"C:\Users\me\Downloads", r"C:\Users\me\OneDrive"] {
            assert!(!is_bundle(Path::new(p), &app), "{p}");
        }
        assert!(is_bundle(Path::new(r"D:\Tool"), &dir(vec![file("a.exe"), file("b.dll")])));
        assert!(!is_bundle(Path::new(r"D:\stuff"), &dir(vec![file("a.exe"), file("c.exe"), file("b.dll")])));
    }

    #[test]
    fn knows_what_the_user_locked() {
        let kept = vec![r"C:\Users\me\Desktop\Important".to_string()];
        let p = |s: &str| (touches(Path::new(s), &kept), within(Path::new(s), &kept));
        assert_eq!(p(r"C:\users\me\desktop\important"), (true, false));
        assert_eq!(p(r"C:\Users\me\Desktop\Important\a\b.pdf"), (true, true));
        assert_eq!(p(r"C:\Users\me\Desktop"), (true, false));
        assert_eq!(p(r"C:\Users\me\Desktop\Important2"), (false, false));
    }

    #[test]
    fn protects_system_and_app_data() {
        for p in [r"C:\Windows\x.dll", r"C:\Program Files\App", r"D:\SteamLibrary\steamapps\workshop\content\1\a.mp4", r"C:\Users\me\.android\x.png", r"C:\pagefile.sys", r"D:\$Recycle.Bin\a", r"C:\Users\me\AppData\Local\x.iso"] {
            assert!(protected(Path::new(p)), "{p}");
        }
        for p in [r"C:\Users\me\Downloads\x.iso", r"D:\Movies\a.mkv", r"D:\Games\windows.txt"] {
            assert!(!protected(Path::new(p)), "{p}");
        }
    }
}
