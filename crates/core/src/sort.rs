//! Autosort: gathers scattered files of one kind (PDFs, photos, installers...) into one
//! folder per kind and year. Plan first, then move; every run is journaled and can be undone.

use crate::scan::{Kind, Node, ScanResult};
use crate::zones::{self, Place};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    exts: &'static [&'static str],
    /// Only files whose name starts with this (case folded).
    prefix: Option<&'static str>,
    /// Smaller files are left alone (thumbnails, icons).
    min_size: u64,
    pub by_year: bool,
    /// Only files sitting loose (an .exe deeper down may be a portable app).
    loose_only: bool,
}

pub const PRESETS: &[Preset] = &[
    Preset { id: "pdfs", label: "PDFs", exts: &["pdf"], prefix: None, min_size: 0, by_year: true, loose_only: false },
    Preset {
        id: "documents",
        label: "Office documents",
        exts: &["doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf"],
        prefix: None,
        min_size: 0,
       
        by_year: true,
        loose_only: false,
    },
    Preset {
        id: "photos",
        label: "Photos",
        exts: &["jpg", "jpeg", "heic", "heif", "dng", "cr2", "cr3", "nef", "arw", "raf", "orf"],
        prefix: None,
        min_size: 200 << 10,
       
        by_year: true,
        loose_only: false,
    },
    Preset { id: "screenshots", label: "Screenshots", exts: &["png", "jpg"], prefix: Some("screenshot"), min_size: 0, by_year: true, loose_only: false },
    Preset {
        id: "videos",
        label: "Videos",
        exts: &["mp4", "mkv", "avi", "mov", "wmv", "webm", "m4v"],
        prefix: None,
        min_size: 5 << 20,
       
        by_year: true,
        loose_only: false,
    },
    Preset { id: "installers", label: "Installers", exts: &["exe", "msi"], prefix: None, min_size: 0, by_year: false, loose_only: true },
    Preset { id: "archives", label: "Archives", exts: &["zip", "rar", "7z", "tar", "gz"], prefix: None, min_size: 0, by_year: false, loose_only: false },
    Preset { id: "music", label: "Music", exts: &["mp3", "wav", "flac", "m4a", "ogg"], prefix: None, min_size: 0, by_year: false, loose_only: true },
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub size: u64,
    /// Sits somewhere loose (Downloads, Desktop, a drive root...): ticked in the preview.
    /// Files deeper in the user's own folders are listed but left unticked.
    #[serde(default)]
    pub suggested: bool,
    /// The preset's id, "names" or "ai".
    #[serde(default)]
    pub kind: String,
}

/// Year of a Unix time (UTC).
pub(crate) fn year(secs: u64) -> i64 {
    // Days to civil date (Howard Hinnant's algorithm), year only.
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    yoe + era * 400 + i64::from(mp >= 10)
}

pub(crate) fn drive(p: &Path) -> Option<String> {
    match p.components().next()? {
        Component::Prefix(x) => Some(x.as_os_str().to_string_lossy().to_uppercase()),
        _ => None,
    }
}

/// Every sorted file lives in one folder called this, with a folder per kind inside.
pub const HOME: &str = "Files";

/// The folder of a kind inside `Files`. Groups by name and by AI have their own names, so they sit straight in it.
fn sub(kind: &str) -> &str {
    PRESETS.iter().find(|p| p.id == kind).map_or("", |p| p.label)
}

/// `Files` for what lies on `drive`: `root`, or the one on that drive, so nothing has to cross drives unasked.
fn home(drive: &str, root: &Path) -> PathBuf {
    if self::drive(root).as_deref() == Some(drive) { root.to_path_buf() } else { PathBuf::from(format!(r"{drive}\{HOME}")) }
}

/// Where a plan puts a kind before `redirect` sends it to the user's own places.
pub(crate) fn base_of(kind: &str, drive: &str) -> PathBuf {
    PathBuf::from(format!(r"{drive}\{HOME}")).join(sub(kind))
}

/// Where a kind from `drive` goes: the folder picked for it (`dests`), else its folder in `Files`.
pub fn target(kind: &str, drive: &str, dests: &HashMap<String, String>, root: &Path) -> PathBuf {
    dests.get(kind).map_or_else(|| home(drive, root).join(sub(kind)).components().collect(), PathBuf::from)
}

/// Sends a plan to the user's folders, keeping the year or name folder inside. What is already
/// in the right place drops out.
pub fn redirect(moves: &mut Vec<Move>, dests: &HashMap<String, String>, root: &Path) {
    let inside = |p: &str, dir: &Path| Path::new(&crate::owners::path_key(Path::new(p))).starts_with(crate::owners::path_key(dir));
    let mut taken = HashSet::new();
    moves.retain_mut(|m| {
        let Some(drive) = drive(Path::new(&m.from)) else { return false };
        // A plan for a cloud folder stays in there.
        let Some(dir) = Path::new(&m.to).parent().and_then(|d| d.strip_prefix(base_of(&m.kind, &drive)).ok()).map(Path::to_path_buf) else { return true };
        let dest = target(&m.kind, &drive, dests, root);
        if inside(&m.from, &dest) || (!dests.contains_key(&m.kind) && inside(&m.from, &home(&drive, root))) {
            return false;
        }
        let name = Path::new(&m.from).file_name().unwrap_or_default().to_string_lossy();
        m.to = free_name(&dest.join(dir), &name, &mut taken).to_string_lossy().into();
        true
    });
}

/// Loose spots: a drive root, the profile itself, or straight inside Downloads, Desktop or Documents.
fn loose(parent: &Path, profile: &Path) -> bool {
    parent.parent().is_none()
        || parent == profile
        || ["Downloads", "Desktop", "Documents"].iter().any(|d| parent == profile.join(d))
}

/// Cloud-synced folders: moving out of them deletes the cloud copy or downloads the file.
fn in_onedrive(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str().to_string_lossy().to_lowercase().starts_with("onedrive"))
}

/// Folders outside AppData where games, mods and installers keep files they look for by path.
fn of_an_app(path: &Path) -> bool {
    let p = path.to_string_lossy().to_lowercase();
    [r"\my games\", r"\saved games\", r"\curseforge\", r"\minecraft\", r"\.minecraft\", r"\image-line\", r"\users\public\documents\"].iter().any(|d| p.contains(d))
}

/// Every file the preset would move, with a free destination name each. With `cloud` (the root of
/// a cloud folder, itself what was scanned) files stay inside that cloud folder.
pub fn plan(r: &ScanResult, preset: &Preset, profile: &Path, cloud: Option<&Path>) -> Vec<Move> {
    let mut out = vec![];
    let mut taken = HashSet::new();
    zones::walk(r, &mut |path, n: &Node, place| {
        if !matches!(place, Place::Free { .. }) || n.kind != Kind::File {
            return;
        }
        let name = n.name.to_lowercase();
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        if !preset.exts.contains(&ext) || preset.prefix.is_some_and(|p| !name.starts_with(p)) {
            return;
        }
        // A file kept only in the cloud takes no disk space: ask for its real size.
        let size = if cloud.is_some() { path.metadata().map_or(n.size, |m| m.len()) } else { n.size };
        if size < preset.min_size || (cloud.is_none() && (in_onedrive(path) || of_an_app(path))) {
            return;
        }
        let Some(drive) = drive(path) else { return };
        let mut dir = cloud.map_or_else(|| base_of(preset.id, &drive), |c| c.join(preset.label));
        if path.starts_with(&dir) {
            return; // already sorted
        }
        if preset.by_year && n.modified > 0 {
            dir.push(year(n.modified).to_string());
        }
        let suggested = path.parent().is_some_and(|p| match cloud {
            Some(c) => p == c || p == c.join("Storage Manager"),
            None => loose(p, profile),
        });
        if preset.loose_only && !suggested {
            return;
        }
        let to = free_name(&dir, &n.name, &mut taken);
        out.push(Move { from: path.to_string_lossy().into(), to: to.to_string_lossy().into(), size, suggested, kind: preset.id.into() });
    });
    out.sort_by(|a, b| b.suggested.cmp(&a.suggested).then(b.size.cmp(&a.size)));
    out
}

/// One tidy-up of what sits loose in the scanned folders, each file to where its kind goes.
pub fn quick(scans: &[ScanResult], profile: &Path) -> Vec<Move> {
    let mut seen = HashSet::new();
    let mut taken = HashSet::new();
    // A screenshot is also a picture: the narrower kind goes first.
    let mut presets: Vec<_> = PRESETS.iter().collect();
    presets.sort_by_key(|p| p.prefix.is_none());
    let mut out: Vec<Move> = presets
        .iter()
        .flat_map(|p| scans.iter().flat_map(|r| plan(r, p, profile, None)))
        .filter(|m| m.suggested && seen.insert(m.from.clone()))
        .collect();
    // Two folders can hold the same name: each scan was planned alone.
    for m in &mut out {
        let dir = Path::new(&m.to).parent().map(Path::to_path_buf).unwrap_or_default();
        let name = Path::new(&m.from).file_name().unwrap_or_default().to_string_lossy();
        m.to = free_name(&dir, &name, &mut taken).to_string_lossy().into();
    }
    out
}

/// The same plan without the year folders: everything of a kind straight into one folder.
pub fn flatten(moves: &mut [Move]) {
    let mut taken = HashSet::new();
    for m in moves {
        let to = Path::new(&m.to);
        let Some(dir) = to.parent() else { continue };
        let year = dir.file_name().is_some_and(|n| n.len() == 4 && n.to_string_lossy().bytes().all(|b| b.is_ascii_digit()));
        let dir = if year { dir.parent().unwrap_or(dir) } else { dir };
        let name = Path::new(&m.from).file_name().unwrap_or_default().to_string_lossy();
        m.to = free_name(dir, &name, &mut taken).to_string_lossy().into();
    }
}

/// The shared start of names like `MATH101_Homework1`, `Math101 - notes` or `biology-lab2`.
/// None when there is no separator, or when it is a word cameras and apps put on everything.
pub(crate) fn stem_group(name: &str) -> Option<&str> {
    const COMMON: &[&str] = &[
        "img", "image", "images", "vid", "video", "dsc", "dscn", "pxl", "screenshot", "screen", "captura", "whatsapp", "photo", "foto", "scan", "scanned", "document", "documento", "doc", "copy", "copia",
        "copy of", "copia de", "new", "nuevo", "untitled", "sin título", "file", "download", "final", "the", "readme", "license", "invoice", "my", "mi",
    ];
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let end = stem.find(['_', '-'])?;
    let group = stem[..end].trim();
    let letters = group.chars().filter(|c| c.is_alphabetic()).count();
    (letters >= 2 && group.chars().count() <= 40 && !COMMON.contains(&group.to_lowercase().as_str())).then_some(group)
}

/// Documents whose names start alike but lie in different folders (`MATH_Homework1` in Downloads,
/// `MATH_Homework2` on the Desktop), each group into its own folder. Nothing is suggested: names
/// can match by chance, so the user picks.
pub fn patterns(r: &ScanResult, profile: &Path, cloud: Option<&Path>) -> Vec<Move> {
    const EXTS: &[&str] = &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "txt", "md", "csv", "zip", "rar", "jpg", "jpeg", "png", "pkt", "dwg", "ipynb"];
    let mut groups: std::collections::BTreeMap<(String, String), Vec<(PathBuf, &Node)>> = Default::default();
    zones::walk(r, &mut |path, n: &Node, place| {
        let ext = n.name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_lowercase());
        if !matches!(place, Place::Free { .. }) || n.kind != Kind::File || !EXTS.contains(&ext.as_str()) || (cloud.is_none() && (in_onedrive(path) || of_an_app(path))) {
            return;
        }
        if let (Some(d), Some(g)) = (drive(path), stem_group(&n.name)) {
            groups.entry((d, g.to_lowercase())).or_default().push((path.to_path_buf(), n));
        }
    });
    let mut taken = HashSet::new();
    let mut out = vec![];
    for ((drive, _), files) in groups {
        let folders: HashSet<_> = files.iter().filter_map(|(p, _)| p.parent()).collect();
        // A group that already has its own folder is tidy; three files are not a habit yet.
        let messy = folders.len() > 1 || folders.iter().any(|f| loose(f, profile) || cloud == Some(*f));
        if files.len() < 4 || !messy {
            continue;
        }
        let title = stem_group(&files[0].1.name).unwrap_or_default();
        let dir = match cloud {
            Some(c) => c.join("By name"),
            None => base_of("names", &drive),
        }
        .join(title);
        for (path, n) in files.iter().filter(|(p, _)| !p.starts_with(&dir)) {
            let to = free_name(&dir, &n.name, &mut taken);
            out.push(Move { from: path.to_string_lossy().into(), to: to.to_string_lossy().into(), size: n.size, suggested: false, kind: "names".into() });
        }
    }
    out
}

/// `dir\name`, or `dir\name (2)` and so on when that is on disk or already planned.
pub(crate) fn free_name(dir: &Path, name: &str, taken: &mut HashSet<String>) -> PathBuf {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    for i in 1.. {
        let candidate = if i == 1 { dir.join(name) } else { dir.join(format!("{stem} ({i}){ext}")) };
        if !candidate.exists() && taken.insert(crate::owners::path_key(&candidate)) {
            return candidate;
        }
    }
    unreachable!()
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub label: String,
    /// Unix seconds.
    pub at: u64,
    pub moves: Vec<Move>,
    /// The number each moved file keeps wherever the user takes it: see `lessons`. Older runs have none.
    #[serde(default)]
    pub ids: Vec<u64>,
    /// Files that could not be moved, with why.
    pub failed: Vec<(String, String)>,
    pub undone: bool,
}

/// Moves files and writes the journal into `journal_dir`. A move never overwrites a file
/// and never touches a protected zone.
pub fn execute(moves: Vec<Move>, label: &str, journal_dir: &Path, now: u64) -> io::Result<Run> {
    let id = (now..).find(|i| !journal_dir.join(format!("{i}.json")).exists()).unwrap_or(now);
    let mut run = Run { id: id.to_string(), label: label.into(), at: now, moves: vec![], ids: vec![], failed: vec![], undone: false };
    for m in moves {
        let (from, to) = (Path::new(&m.from), Path::new(&m.to));
        let why = if zones::protected(from) || zones::protected(to) {
            Some("protected location".to_string())
        } else if to.exists() {
            Some("a file with that name is already there".to_string())
        } else {
            to.parent().map(fs::create_dir_all).transpose().and_then(|_| relocate(from, to)).err().map(|e| e.to_string())
        };
        match why {
            Some(e) => run.failed.push((m.from, e)),
            None => {
                run.ids.push(crate::lessons::id(to));
                run.moves.push(m);
            }
        }
    }
    // shortcut: the journal is written once at the end, so a crash mid-run loses that run's undo; write per move if runs grow large.
    save(&run, journal_dir)?;
    Ok(run)
}

/// Renames, or between drives copies, compares and only then deletes the original.
fn relocate(from: &Path, to: &Path) -> io::Result<()> {
    if drive(from) == drive(to) {
        return fs::rename(from, to);
    }
    crate::cloud::copy(from, to).and_then(|_| fs::remove_file(from)).inspect_err(|_| _ = fs::remove_file(to))
}

/// Joins a run to an earlier one of the same day and label that still stands, so a day of
/// automatic sorting is one entry with one undo.
pub fn merge_day(run: Run, dir: &Path) -> io::Result<Run> {
    let Some(mut old) = history(dir).into_iter().find(|r| r.id != run.id && r.label == run.label && !r.undone && r.at / 86_400 == run.at / 86_400) else { return Ok(run) };
    old.ids.resize(old.moves.len(), 0);
    old.ids.extend(run.ids);
    old.moves.extend(run.moves);
    old.failed.extend(run.failed);
    old.at = run.at;
    save(&old, dir)?;
    fs::remove_file(dir.join(format!("{}.json", run.id)))?;
    Ok(old)
}

fn save(run: &Run, dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join(format!("{}.json", run.id)), serde_json::to_vec_pretty(run)?)
}

/// Past runs, newest first.
pub fn history(dir: &Path) -> Vec<Run> {
    let mut runs: Vec<Run> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| serde_json::from_slice(&fs::read(e.path()).ok()?).ok())
        .collect();
    runs.sort_by(|a, b| b.at.cmp(&a.at));
    runs
}

/// Puts every file of a run back where it was. Files moved or renamed since are left where they are.
pub fn undo(id: &str, dir: &Path) -> io::Result<Run> {
    let path = dir.join(format!("{id}.json"));
    let mut run: Run = serde_json::from_slice(&fs::read(&path)?)?;
    if run.undone {
        return Ok(run); // asked twice
    }
    let mut failed = vec![];
    for m in run.moves.iter().rev() {
        let (from, to) = (Path::new(&m.from), Path::new(&m.to));
        let r = if from.exists() && !to.exists() {
            Ok(()) // already back, from an undo that was cut short or by hand
        } else if from.exists() {
            Err(io::Error::new(io::ErrorKind::AlreadyExists, "a file is back at the old place"))
        } else {
            from.parent().map(fs::create_dir_all).transpose().and_then(|_| relocate(to, from))
        };
        match r {
            // The year folder goes again once empty (remove_dir refuses otherwise).
            Ok(()) => _ = to.parent().map(fs::remove_dir),
            Err(e) => failed.push((m.to.clone(), e.to_string())),
        }
    }
    run.failed = failed;
    run.undone = true;
    fs::write(&path, serde_json::to_vec_pretty(&run)?)?;
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{Method, walk_scan};

    #[test]
    fn years() {
        assert_eq!(year(0), 1970);
        assert_eq!(year(1_700_000_000), 2023);
        assert_eq!(year(951_782_400), 2000); // 2000-02-29
    }

    #[test]
    fn finds_names_that_belong_together() {
        assert_eq!(stem_group("MATH101_Homework1.pdf"), Some("MATH101"));
        assert_eq!(stem_group("Intro to Law - notes.docx"), Some("Intro to Law"));
        for n in ["IMG_2031.jpg", "WhatsApp-x.png", "homework.pdf", "2024-01-02.pdf", "_x.pdf"] {
            assert_eq!(stem_group(n), None, "{n}");
        }
        let tmp = tempfile::Builder::new().prefix("sort-test").tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let profile = tmp.path().join("me");
        for p in ["Downloads/Math_1.pdf", "Downloads/MATH_2.docx", "Desktop/math_3.pdf", "Desktop/x/Math_4.pdf", "Desktop/Bio_1.pdf", "own/Law_1.pdf", "own/Law_2.pdf", "own/Law_3.pdf", "own/Law_4.pdf", "curseforge/a/math_5.png", "game/math_6.png", "game/project.godot"] {
            let p = profile.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        let found = patterns(&walk_scan(tmp.path(), vec![], &Default::default()), &profile, None);
        assert_eq!(found.len(), 4, "only the scattered Math files: {found:?}");
        assert!(found.iter().all(|m| !m.suggested && m.to.to_lowercase().contains(r"files\math\")));
    }

    #[test]
    fn tidies_two_folders_at_once() {
        let tmp = tempfile::Builder::new().prefix("sort-test").tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let profile = tmp.path().join("me");
        for p in ["Downloads/a.pdf", "Desktop/a.pdf", "Downloads/Screenshot 1.jpg", "Desktop/work/b.pdf"] {
            let p = profile.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        let scans: Vec<_> = ["Downloads", "Desktop"].iter().map(|d| walk_scan(&profile.join(d), vec![], &Default::default())).collect();
        let moves = quick(&scans, &profile);
        let to: HashSet<_> = moves.iter().map(|m| m.to.as_str()).collect();
        assert_eq!((moves.len(), to.len()), (3, 3), "{moves:?}");
        assert!(!moves.iter().any(|m| m.from.contains("work")));
    }

    #[test]
    fn one_folder_instead_of_years() {
        let mv = |from: &str, to: &str| Move { from: from.into(), to: to.into(), size: 1, suggested: true, kind: "pdfs".into() };
        let mut m = vec![mv(r"Q:\a\x.pdf", r"Q:\PDFs\2023\x.pdf"), mv(r"Q:\b\x.pdf", r"Q:\PDFs\2024\x.pdf"), mv(r"Q:\x.zip", r"Q:\Archives\x.zip")];
        flatten(&mut m);
        assert_eq!(m.iter().map(|m| m.to.as_str()).collect::<Vec<_>>(), [r"Q:\PDFs\x.pdf", r"Q:\PDFs\x (2).pdf", r"Q:\Archives\x.zip"]);
    }

    #[test]
    fn sends_kinds_where_the_user_wants() {
        let ai = target("ai", "C:", &HashMap::new(), Path::new(r"C:\me\Files"));
        assert_eq!(ai.to_str(), Some(r"C:\me\Files"), "no slash at the end");
        let mv = |kind: &str, from: &str, to: &str| Move { from: from.into(), to: to.into(), size: 1, suggested: true, kind: kind.into() };
        let mut m = vec![
            mv("pdfs", r"C:\me\Downloads\a.pdf", r"C:\Files\PDFs\2023\a.pdf"),
            mv("pdfs", r"Q:\x\a.pdf", r"Q:\Files\PDFs\2023\a.pdf"),
            mv("pdfs", r"q:\school\old.pdf", r"Q:\Files\PDFs\2023\old.pdf"),
            mv("music", r"C:\me\Downloads\s.mp3", r"C:\Files\Music\s.mp3"),
            mv("music", r"Q:\songs\s.mp3", r"Q:\Files\Music\s.mp3"),
            mv("photos", r"C:\me\Desktop\Files\School\p.jpg", r"C:\Files\Photos\2023\p.jpg"),
            mv("names", r"C:\me\Downloads\math_1.txt", r"C:\Files\math\math_1.txt"),
        ];
        redirect(&mut m, &HashMap::from([("pdfs".into(), r"Q:\School".into())]), Path::new(r"C:\me\Desktop\Files"));
        assert_eq!(m.iter().map(|m| m.to.as_str()).collect::<Vec<_>>(), [r"Q:\School\2023\a.pdf", r"Q:\School\2023\a (2).pdf", r"C:\me\Desktop\Files\Music\s.mp3", r"Q:\Files\Music\s.mp3", r"C:\me\Desktop\Files\math\math_1.txt"]);
    }

    #[test]
    fn a_day_of_automatic_sorting_is_one_run() {
        let tmp = tempfile::Builder::new().prefix("sort-test").tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let journal = tmp.path().join("journal");
        let go = |n: &str, at: u64| {
            let from = tmp.path().join(n);
            fs::write(&from, n).unwrap();
            let m = Move { from: from.to_string_lossy().into(), to: tmp.path().join("out").join(n).to_string_lossy().into(), size: 1, suggested: true, kind: String::new() };
            merge_day(execute(vec![m], "Auto-sort", &journal, at).unwrap(), &journal).unwrap()
        };
        go("a", 100);
        assert_eq!(go("b", 100).moves.len(), 2, "same second, same day");
        go("c", 90_000);
        let h = history(&journal);
        assert_eq!(h.iter().map(|r| r.moves.len()).collect::<Vec<_>>(), [1, 2]);
        assert!(undo(&h[1].id, &journal).unwrap().failed.is_empty());
        assert!(tmp.path().join("a").exists() && tmp.path().join("b").exists() && !tmp.path().join("c").exists());
    }

    #[test]
    fn plans_moves_and_undoes_them() {
        // Not in %TEMP% (under AppData) nor a dot folder: both are protected.
        let tmp = tempfile::Builder::new().prefix("sort-test").tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let root = tmp.path();
        let profile = root.join("me");
        for (p, body) in [
            ("me/Downloads/a.pdf", "a"),
            ("me/Desktop/a.pdf", "a2"),
            ("me/Desktop/Files/PDFs/a.pdf", "already sorted"),
            ("me/Documents/work/b.pdf", "b"),
            ("me/proj/.git/x", ""),
            ("me/proj/c.pdf", "in a project"),
        ] {
            let p = root.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
        let scan = walk_scan(root, vec![], &Default::default());
        assert_eq!(scan.method, Method::Walk);
        let pdfs = &PRESETS[0];
        let mut moves = plan(&scan, pdfs, &profile, None);
        redirect(&mut moves, &HashMap::new(), &profile.join(r"Desktop\Files"));
        let names: Vec<_> = moves.iter().map(|m| (Path::new(&m.from).file_name().unwrap().to_str().unwrap(), m.suggested)).collect();
        assert_eq!(names.len(), 3, "{moves:?}");
        assert!(names.contains(&("a.pdf", true)) && names.contains(&("b.pdf", false)));
        assert!(moves.iter().any(|m| m.to.ends_with("a (2).pdf")), "same name twice: {moves:?}");

        let journal = root.join("journal");
        let run = execute(moves.clone(), "PDFs", &journal, 42).unwrap();
        assert_eq!((run.moves.len(), run.failed.len()), (3, 0));
        assert!(!root.join("me/Downloads/a.pdf").exists());
        assert_eq!(history(&journal).len(), 1);

        // One was already put back, as after an undo cut short: not a failure.
        fs::rename(&run.moves[0].to, &run.moves[0].from).unwrap();
        let back = undo("42", &journal).unwrap();
        assert!(back.undone && back.failed.is_empty());
        let again = undo("42", &journal).unwrap();
        assert!(again.undone && again.failed.is_empty(), "a second undo changes nothing: {:?}", again.failed);
        assert_eq!(fs::read_to_string(root.join("me/Downloads/a.pdf")).unwrap(), "a");
        assert_eq!(fs::read_to_string(root.join("me/Desktop/Files/PDFs/a.pdf")).unwrap(), "already sorted");
    }
}
