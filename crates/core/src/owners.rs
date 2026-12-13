//! Finds installed apps and games ("owners"), so each one is treated as a single item.

use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Steam,
    Epic,
    Gog,
    /// The Windows "Uninstall" registry list (most installed programs).
    Registry,
    /// Microsoft Store apps. Windows owns their folder: never moved, removed through Settings.
    Store,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub name: String,
    /// Install folder. Empty for apps whose uninstall entry names none: those are only used
    /// to recognise their data folders and show their icon.
    pub root: String,
    pub source: Source,
    pub uninstall: Option<String>,
    /// Unix seconds: last played (launcher) or last opened (Windows' own record), when known.
    pub last_used: Option<u64>,
    /// An .exe or .ico holding the app's icon, when the source names one.
    pub icon: Option<String>,
    pub publisher: Option<String>,
}

/// Comparable form of a path: separators unified, no trailing separator, case folded on Windows.
pub fn path_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    let s = s.trim_end_matches('\\');
    if cfg!(windows) { s.to_lowercase() } else { s.to_string() }
}

/// Roots that hold many unrelated things. An owner there would swallow half the disk.
fn too_broad(key: &str) -> bool {
    let parts: Vec<&str> = key.split('\\').filter(|s| !s.is_empty()).collect();
    match parts.as_slice() {
        [] | [_] => true,
        [_, top] => matches!(*top, "windows" | "program files" | "program files (x86)" | "programdata" | "users"),
        [_, "windows", ..] => true,
        [_, "users", _] => true,
        [_, "users", _, rest @ ..] => matches!(rest, ["appdata"] | ["appdata", _] | ["appdata", _, "programs"] | ["desktop"] | ["documents"] | ["downloads"]),
        [.., "steamapps"] | [.., "steamapps", "common"] => true,
        _ => false,
    }
}

/// All owners on this machine. Launcher entries come first, so they win over a registry
/// entry for the same folder. Folders that no longer exist are dropped.
pub fn detect() -> Vec<Owner> {
    let mut found = vec![];
    #[cfg(windows)]
    {
        windows::steam(&mut found);
        windows::epic(&mut found);
        windows::gog(&mut found);
        windows::registry(&mut found);
        windows::store(&mut found);
    }
    #[allow(unused_mut)]
    let mut owners = dedupe(found);
    #[cfg(windows)]
    mark_opened(&mut owners, &windows::opened());
    owners
}

/// Raises `last_used` to the newest time any program in the app's folder was opened.
/// `opened` holds comparable paths, or `<package family>!<app>` for Store apps.
pub fn mark_opened(owners: &mut [Owner], opened: &[(String, u64)]) {
    for o in owners.iter_mut().filter(|o| !o.root.is_empty()) {
        let key = if o.source == Source::Store {
            // Name_1.2_x64__publisher opens as name_publisher!App.
            let full = o.root.rsplit('\\').next().unwrap_or_default().to_lowercase();
            format!("{}_{}!", full.split('_').next().unwrap_or_default(), full.rsplit('_').next().unwrap_or_default())
        } else {
            path_key(Path::new(&o.root)) + "\\"
        };
        // A Start menu or desktop shortcut counts when it carries the app's name ("Discord.lnk").
        let name = crate::data::norm(&o.name);
        let by_shortcut = |p: &str| {
            let Some(stem) = p.strip_suffix(".lnk").and_then(|p| p.rsplit('\\').next()) else { return false };
            let stem = crate::data::norm(stem);
            stem == name || (stem.len() >= 5 && name.starts_with(&stem))
        };
        let newest = opened.iter().filter(|(p, _)| p.starts_with(&key) || by_shortcut(p)).map(|(_, t)| *t).max();
        o.last_used = o.last_used.max(newest);
    }
}

/// Install folder for an app that registers none: where its icon or uninstaller lives.
fn guess_root(programs: &[String]) -> Option<String> {
    for p in programs {
        let path = Path::new(p);
        if !path.is_absolute() || !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            continue;
        }
        let mut dir = path.parent()?;
        while dir.file_name().is_some_and(|n| {
            matches!(n.to_string_lossy().to_lowercase().as_str(), "bin" | "bin64" | "uninstall" | "uninstaller" | "_uninst" | "installer" | "setup")
        }) {
            dir = dir.parent()?;
        }
        let key = path_key(dir);
        // Shared installer caches hold every app's uninstaller.
        let shared = ["\\package cache", "\\common files", "installshield installation information", "\\windows\\", "\\temp\\"];
        if !too_broad(&key) && !shared.iter().any(|s| key.contains(s)) {
            return Some(dir.to_string_lossy().into());
        }
    }
    None
}

fn dedupe(found: Vec<Owner>) -> Vec<Owner> {
    let (rooted, rootless): (Vec<Owner>, Vec<Owner>) = found
        .into_iter()
        .map(|mut o| {
            o.name = o.name.trim().to_string();
            o
        })
        .filter(|o| !o.name.is_empty())
        .partition(|o| !o.root.is_empty());
    let mut seen = HashSet::new();
    let mut out: Vec<Owner> = rooted
        .into_iter()
        .filter(|o| {
            let key = path_key(Path::new(&o.root));
            !too_broad(&key) && Path::new(&o.root).is_dir() && seen.insert(key)
        })
        .collect();
    let mut names: HashSet<String> = out.iter().map(|o| o.name.to_lowercase()).collect();
    out.extend(rootless.into_iter().filter(|o| o.icon.is_some() && names.insert(o.name.to_lowercase())));
    out
}

/// `"key" "value"` pairs from a Valve KeyValues (.vdf/.acf) file, in file order.
/// Nesting is ignored: callers only need flat lookups.
pub fn vdf_pairs(text: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in text.lines() {
        let mut tokens = vec![];
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c != '"' {
                continue;
            }
            let mut tok = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => tok.extend(chars.next()),
                    c => tok.push(c),
                }
            }
            tokens.push(tok);
        }
        if let [k, v] = tokens.as_slice() {
            out.push((k.to_lowercase(), v.clone()));
        }
    }
    out
}

fn vdf_get<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// `StateFlags` of a Steam manifest (0 when missing).
pub fn steam_state(manifest: &str) -> u32 {
    vdf_get(&vdf_pairs(manifest), "stateflags").and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// The program part of a command line: `"C:\a b\x.exe" /S` becomes `C:\a b\x.exe`.
pub fn program(cmd: &str) -> &str {
    let cmd = cmd.trim();
    match cmd.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => cmd.to_ascii_lowercase().find(".exe").map_or(cmd, |i| &cmd[..i + 4]),
    }
}

/// `"C:\App\app.exe",0` becomes `C:\App\app.exe` (the registry DisplayIcon format).
pub fn icon_path(v: &str) -> String {
    let v = v.trim();
    let v = match v.rfind(',') {
        Some(i) if v[i + 1..].trim().parse::<i32>().is_ok() => &v[..i],
        _ => v,
    };
    v.trim().trim_matches('"').to_string()
}

#[cfg(windows)]
pub use windows::{steam_game_running, steam_libraries};

#[cfg(windows)]
mod windows {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    /// Every folder Steam installs games into, Steam's own first.
    pub fn steam_libraries() -> Vec<PathBuf> {
        let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam") else { return vec![] };
        let Ok(steam) = key.get_value::<String, _>("SteamPath") else { return vec![] };
        let steam = PathBuf::from(steam);
        let mut libs = vec![steam.clone()];
        if let Ok(text) = fs::read_to_string(steam.join(r"steamapps\libraryfolders.vdf")) {
            libs.extend(vdf_pairs(&text).into_iter().filter(|(k, _)| k == "path").map(|(_, v)| PathBuf::from(v)));
        }
        let mut seen = HashSet::new();
        libs.retain(|l| seen.insert(path_key(l)));
        libs
    }

    /// Whether a game started by Steam is running now.
    pub fn steam_game_running() -> bool {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam").and_then(|k| k.get_value::<u32, _>("RunningAppID")).is_ok_and(|id| id != 0)
    }

    pub fn steam(out: &mut Vec<Owner>) {
        for lib in steam_libraries() {
            let apps = lib.join("steamapps");
            let Ok(rd) = fs::read_dir(&apps) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                    continue;
                }
                let Ok(text) = fs::read_to_string(e.path()) else { continue };
                let kv = vdf_pairs(&text);
                let (Some(title), Some(dir)) = (vdf_get(&kv, "name"), vdf_get(&kv, "installdir")) else { continue };
                out.push(Owner {
                    name: title.into(),
                    root: apps.join("common").join(dir).to_string_lossy().into(),
                    source: Source::Steam,
                    uninstall: vdf_get(&kv, "appid").map(|id| format!("steam://uninstall/{id}")),
                    last_used: vdf_get(&kv, "lastplayed").and_then(|v| v.parse().ok()).filter(|&t| t > 0),
                    icon: None,
                    publisher: None,
                });
            }
        }
    }

    pub fn epic(out: &mut Vec<Owner>) {
        let data = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
        let Ok(rd) = fs::read_dir(Path::new(&data).join(r"Epic\EpicGamesLauncher\Data\Manifests")) else { return };
        for e in rd.flatten() {
            let Ok(text) = fs::read_to_string(e.path()) else { continue };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
            let (Some(name), Some(root)) = (v["DisplayName"].as_str(), v["InstallLocation"].as_str()) else { continue };
            let icon = v["LaunchExecutable"].as_str().map(|exe| Path::new(root).join(exe).to_string_lossy().into_owned());
            out.push(Owner { name: name.into(), root: root.into(), source: Source::Epic, uninstall: None, last_used: None, icon, publisher: None });
        }
    }

    /// Store apps of this user. Frameworks and Windows' own parts (under C:\Windows) are left out.
    pub fn store(out: &mut Vec<Owner>) {
        const REPO: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
        let Ok(list) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(REPO) else { return };
        for id in list.enum_keys().flatten() {
            let Ok(k) = list.open_subkey(&id) else { continue };
            let Ok(root) = k.get_value::<String, _>("PackageRootFolder") else { continue };
            let package = id.split('_').next().unwrap_or(&id);
            let lower = package.to_lowercase();
            let part = ["vclibs", ".net.native", "ui.xaml", "directxruntime", "winappruntime", "windowsappruntime", "languageexperiencepack", "services.store.engagement"];
            if id.contains("_split.") || !root.to_lowercase().contains("windowsapps") || part.iter().any(|p| lower.contains(p)) {
                continue;
            }
            // `@{...ms-resource...}` names need Windows to translate them: the package's own name is clear enough.
            let name = k.get_value::<String, _>("DisplayName").ok().filter(|n| !n.is_empty() && !n.starts_with('@') && !n.starts_with("ms-resource"));
            let name = name.unwrap_or_else(|| package.rsplit('.').next().unwrap_or(package).to_string());
            out.push(Owner {
                name,
                root,
                source: Source::Store,
                uninstall: Some("ms-settings:appsfeatures".into()),
                last_used: None,
                icon: None,
                publisher: None,
            });
        }
    }

    /// Programs Explorer has opened, with the last time (Windows' UserAssist record).
    pub fn opened() -> Vec<(String, u64)> {
        let mut out = vec![];
        let Ok(root) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist") else { return out };
        for id in root.enum_keys().flatten() {
            let Ok(k) = root.open_subkey(format!(r"{id}\Count")) else { continue };
            for (name, v) in k.enum_values().flatten() {
                // Names are ROT13; bytes 60..68 hold the last run as a FILETIME.
                let Some(ft) = v.bytes.get(60..68).map(|b| u64::from_le_bytes(b.try_into().unwrap())).filter(|&t| t > 0) else { continue };
                let name: String = name
                    .chars()
                    .map(|c| match c {
                        'a'..='z' => ((c as u8 - b'a' + 13) % 26 + b'a') as char,
                        'A'..='Z' => ((c as u8 - b'A' + 13) % 26 + b'A') as char,
                        _ => c,
                    })
                    .collect();
                let mut name = name.to_lowercase();
                for (guid, var) in [("{6d809377-6af0-444b-8957-a3773f02200e}", "ProgramW6432"), ("{7c5a40ef-a0fb-4bfc-874a-c0f2e0b9fa8e}", "ProgramFiles(x86)")] {
                    if let (Some(rest), Ok(dir)) = (name.strip_prefix(guid), std::env::var(var)) {
                        name = dir.to_lowercase() + rest;
                    }
                }
                out.push((name, (ft / 10_000_000).saturating_sub(11_644_473_600)));
            }
        }
        out
    }

    pub fn gog(out: &mut Vec<Owner>) {
        let Ok(games) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\WOW6432Node\GOG.com\Games") else { return };
        for id in games.enum_keys().flatten() {
            let Ok(k) = games.open_subkey(&id) else { continue };
            let (Ok(name), Ok(root)) = (k.get_value::<String, _>("gameName"), k.get_value::<String, _>("path")) else { continue };
            out.push(Owner {
                name,
                root,
                source: Source::Gog,
                uninstall: k.get_value("uninstallCommand").ok(),
                last_used: None,
                icon: k.get_value("exe").ok(),
                publisher: None,
            });
        }
    }

    pub fn registry(out: &mut Vec<Owner>) {
        const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
        for (hive, path) in [(HKEY_LOCAL_MACHINE, UNINSTALL), (HKEY_LOCAL_MACHINE, UNINSTALL_32), (HKEY_CURRENT_USER, UNINSTALL)] {
            let Ok(list) = RegKey::predef(hive).open_subkey(path) else { continue };
            for id in list.enum_keys().flatten() {
                // Steam's own entries for its games name steam.exe as the program; the manifests cover them.
                if id.starts_with("Steam App ") {
                    continue;
                }
                let Ok(k) = list.open_subkey(&id) else { continue };
                let Ok(name) = k.get_value::<String, _>("DisplayName") else { continue };
                let root: String = k.get_value("InstallLocation").unwrap_or_default();
                let mut root = root.trim().trim_matches('"').to_string();
                // Runtimes and updates hidden from Windows' own app list would only add noise.
                if root.is_empty() && k.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1 {
                    continue;
                }
                let icon = k.get_value::<String, _>("DisplayIcon").ok().map(|v| icon_path(&v)).filter(|v| !v.is_empty());
                let uninstall = k.get_value::<String, _>("UninstallString").ok();
                if root.is_empty() {
                    let programs = [icon.clone(), uninstall.as_deref().map(|u| crate::owners::program(u).to_string())];
                    root = guess_root(&programs.into_iter().flatten().collect::<Vec<_>>()).unwrap_or_default();
                }
                out.push(Owner {
                    name,
                    root,
                    source: Source::Registry,
                    uninstall,
                    last_used: None,
                    icon,
                    publisher: k.get_value("Publisher").ok(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vdf_pairs_and_unescapes() {
        let text = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t\t\"Name\" \"x\"\n\t}\n}";
        let kv = vdf_pairs(text);
        assert_eq!(kv, vec![("path".into(), r"D:\SteamLibrary".into()), ("name".into(), "x".into())]);
    }

    #[test]
    fn guesses_install_folders() {
        let g = |p: &str| guess_root(&[p.to_string()]);
        assert_eq!(g(r"D:\Tools\App\bin\app.exe").as_deref(), Some(r"D:\Tools\App"));
        assert_eq!(g(r"C:\Program Files\uninstall.exe"), None, "would own all of Program Files");
        assert_eq!(g(r"C:\ProgramData\Package Cache\{1}\setup.exe"), None);
        assert_eq!(g("MsiExec.exe"), None);
        assert_eq!(program(r#""C:\a b\x.exe" /S"#), r"C:\a b\x.exe");
    }

    #[test]
    fn opened_programs_count_as_use() {
        let o = |root: &str, source| Owner { name: "x".into(), root: root.into(), source, uninstall: None, last_used: Some(5), icon: None, publisher: None };
        let mut v = vec![o(r"C:\Apps\Foo", Source::Registry), o(r"C:\Apps\Fo", Source::Registry), o(r"C:\Program Files\WindowsApps\Spot.Music_1.2_x64__zpd", Source::Store)];
        mark_opened(&mut v, &[(r"c:\apps\foo\foo.exe".into(), 9), ("spot.music_zpd!app".into(), 8), (r"{1}\other.lnk".into(), 99)]);
        assert_eq!(v.iter().map(|o| o.last_used.unwrap()).collect::<Vec<_>>(), [9, 5, 8]);
    }

    #[test]
    fn strips_icon_index_and_quotes() {
        assert_eq!(icon_path(r#""C:\A b\app.exe",0"#), r"C:\A b\app.exe");
        assert_eq!(icon_path(r"C:\x\a.ico"), r"C:\x\a.ico");
        assert_eq!(icon_path(r"C:\x\a,b.exe,-101"), r"C:\x\a,b.exe");
    }

    #[test]
    fn rejects_roots_that_hold_unrelated_things() {
        for p in [r"C:\", r"C:\Program Files", r"C:\Windows\System32", r"C:\Users\me", r"C:\Users\me\AppData\Local", r"D:\Steam\steamapps\common"] {
            assert!(too_broad(&path_key(Path::new(p))), "{p}");
        }
        for p in [r"C:\Program Files\Foo", r"D:\Games\Witcher", r"C:\Users\me\AppData\Local\Discord", r"D:\Steam\steamapps\common\Portal"] {
            assert!(!too_broad(&path_key(Path::new(p))), "{p}");
        }
    }
}
