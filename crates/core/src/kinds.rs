//! The scan seen by kind (games, apps, photos...) instead of by folder.

use crate::owners::Source;
use crate::scan::{Kind, Node, ScanResult};
use crate::zones;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const KINDS: [&str; 10] = ["games", "apps", "videos", "photos", "music", "documents", "archives", "projects", "other", "system"];

pub struct Item<'a> {
    pub node: &'a Node,
    pub path: String,
    /// Child indexes from the scan root to the node.
    pub at: Vec<u32>,
    /// For apps and games: every folder of theirs in this scan, data included.
    pub size: u64,
}

pub fn file_kind(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_lowercase());
    match ext.as_str() {
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "flv" | "m4v" | "mpg" | "mpeg" => "videos",
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "bmp" | "tif" | "tiff" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "raf" | "orf" | "psd" | "svg" => "photos",
        "mp3" | "wav" | "flac" | "m4a" | "ogg" | "aac" | "wma" => "music",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "rtf" | "txt" | "md" | "csv" | "epub" => "documents",
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" | "img" | "exe" | "msi" | "apk" => "archives",
        _ => "other",
    }
}

struct Walk<'a> {
    r: &'a ScanResult,
    out: HashMap<&'static str, Vec<Item<'a>>>,
    apps: HashMap<u32, Item<'a>>,
}

impl<'a> Walk<'a> {
    fn push(&mut self, kind: &'static str, node: &'a Node, path: &Path, at: &[u32]) {
        if node.size > 0 {
            self.out.entry(kind).or_default().push(Item { node, path: path.to_string_lossy().into(), at: at.to_vec(), size: node.size });
        }
    }

    fn app(&mut self, i: u32, node: &'a Node, size: u64, path: &Path, at: &[u32]) {
        let e = self.apps.entry(i).or_insert_with(|| Item { node, path: path.to_string_lossy().into(), at: at.to_vec(), size: 0 });
        e.size += size;
        // The install folder stands for the app, not the data folder that happened to come first.
        if matches!(node.kind, Kind::Owner(_)) && !matches!(e.node.kind, Kind::Owner(_)) {
            (e.node, e.path, e.at) = (node, path.to_string_lossy().into(), at.to_vec());
        }
    }

    fn visit(&mut self, n: &'a Node, path: &mut PathBuf, at: &mut Vec<u32>) {
        for (i, c) in n.children.iter().enumerate() {
            path.push(&*c.name);
            at.push(i as u32);
            match c.kind {
                Kind::Data(o) => self.app(o, c, c.size, path, at),
                Kind::Owner(o) => {
                    // Steam holds its games: those are counted on their own.
                    let nested = nested(c);
                    self.app(o, c, c.size.saturating_sub(nested), path, at);
                    if nested > 0 {
                        self.inside(c, path, at);
                    }
                }
                Kind::File if zones::protected(path) => self.push("system", c, path, at),
                Kind::File => self.push(file_kind(&c.name), c, path, at),
                Kind::Dir if zones::protected(path) => {
                    if nested(c) > 0 {
                        self.visit(c, path, at);
                    } else {
                        self.push("system", c, path, at);
                    }
                }
                Kind::Dir if zones::is_bundle(path, c) => self.push("projects", c, path, at),
                Kind::Dir => self.visit(c, path, at),
            }
            at.pop();
            path.pop();
        }
    }

    /// Only the apps inside another app.
    fn inside(&mut self, n: &'a Node, path: &mut PathBuf, at: &mut Vec<u32>) {
        for (i, c) in n.children.iter().enumerate().filter(|(_, c)| c.kind != Kind::File) {
            path.push(&*c.name);
            at.push(i as u32);
            if let Kind::Owner(o) | Kind::Data(o) = c.kind {
                self.app(o, c, c.size.saturating_sub(nested(c)), path, at);
            }
            self.inside(c, path, at);
            at.pop();
            path.pop();
        }
    }
}

/// Bytes of the apps held by `n`, not counting `n` itself.
fn nested(n: &Node) -> u64 {
    n.children.iter().map(|c| if matches!(c.kind, Kind::Owner(_) | Kind::Data(_)) { c.size } else { nested(c) }).sum()
}

/// Every kind with something in it and its items, biggest first. Each byte is counted once.
pub fn by_kind(r: &ScanResult) -> Vec<(&'static str, u64, Vec<Item<'_>>)> {
    let mut w = Walk { r, out: HashMap::new(), apps: HashMap::new() };
    w.visit(&r.root, &mut PathBuf::from(&r.root_path), &mut vec![]);
    for (i, item) in std::mem::take(&mut w.apps) {
        let game = w.r.owners.get(i as usize).is_some_and(|o| !matches!(o.source, Source::Registry | Source::Store));
        w.out.entry(if game { "games" } else { "apps" }).or_default().push(item);
    }
    let mut v: Vec<(&str, u64, Vec<Item>)> = KINDS
        .iter()
        .filter_map(|k| {
            let mut items = w.out.remove(k)?;
            items.sort_by(|a, b| b.size.cmp(&a.size));
            Some((*k, items.iter().map(|i| i.size).sum(), items))
        })
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::owners::Owner;
    use crate::scan::Method;

    #[test]
    fn counts_every_byte_once() {
        fn node(name: &str, size: u64, kind: Kind, children: Vec<Node>) -> Node {
            let size = size + children.iter().map(|c| c.size).sum::<u64>();
            Node { name: name.into(), size, files: 1, modified: 1, kind, children }
        }
        let f = |n: &str, s| node(n, s, Kind::File, vec![]);
        let d = |n: &str, c| node(n, 0, Kind::Dir, c);
        let games = node("common", 0, Kind::Dir, vec![node("Game", 50, Kind::Owner(1), vec![])]);
        let root = d(
            r"D:\",
            vec![
                node("Steam", 5, Kind::Owner(0), vec![games]),
                d("Windows", vec![f("a.dll", 7)]),
                d("Users", vec![d("me", vec![d("AppData", vec![node("GameData", 3, Kind::Data(1), vec![]), f("x.bin", 2)]), d("Pictures", vec![f("a.jpg", 4)])])]),
                d("Proj", vec![f("package.json", 1), f("b.mp4", 1)]),
                f("film.mkv", 9),
            ],
        );
        let total = root.size;
        let owner = |name: &str, source| Owner { name: name.into(), root: "x".into(), source, uninstall: None, last_used: None, icon: None, publisher: None };
        let r = ScanResult { root_path: r"D:\".into(), root, owners: vec![owner("Steam", Source::Registry), owner("Game", Source::Steam)], method: Method::Walk, fallback: None };
        let got = by_kind(&r);
        let size = |k| got.iter().find(|g| g.0 == k).map_or(0, |g| g.1);
        assert_eq!((size("games"), size("apps"), size("system"), size("photos"), size("projects"), size("videos")), (53, 5, 9, 4, 2, 9));
        assert_eq!(got.iter().map(|g| g.1).sum::<u64>(), total);
        let game = &got[0].2[0];
        assert_eq!((&*game.node.name, &game.at), ("Game", &vec![0, 0, 0]));
    }
}
