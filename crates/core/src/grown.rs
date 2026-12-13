//! What got bigger between two looks at a drive. Each folder remembers only what is its own
//! (its small contents), so growth shows up where it happened and not in every folder above.

use crate::scan::{Kind, Node, ScanResult};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;

/// Things this big are remembered by themselves; smaller ones count for the folder they are in.
const OWN: u64 = 50 << 20;
/// Folders with less of their own are not worth remembering.
const NOTE: u64 = 10 << 20;

pub type Sizes = HashMap<String, u64>;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Grown {
    pub path: String,
    /// The app or game, when it is one.
    pub app: Option<String>,
    pub size: u64,
    pub by: u64,
    pub is_dir: bool,
}

fn walk(r: &ScanResult, f: &mut impl FnMut(String, &Node, u64)) {
    fn go(n: &Node, path: &mut PathBuf, f: &mut impl FnMut(String, &Node, u64)) {
        let mut own = n.size;
        for c in n.children.iter().filter(|c| c.size >= NOTE) {
            path.push(&*c.name);
            if c.size >= OWN {
                own = own.saturating_sub(c.size);
                go(c, path, f);
            } else {
                // Noted whole, so it is not taken for new the day it passes `OWN`.
                f(path.to_string_lossy().into(), c, c.size);
            }
            path.pop();
        }
        f(path.to_string_lossy().into(), n, own);
    }
    go(&r.root, &mut PathBuf::from(&r.root_path), f);
}

pub fn sizes(r: &ScanResult) -> Sizes {
    let mut out = Sizes::new();
    walk(r, &mut |path, _, own| {
        if own >= NOTE {
            out.insert(path, own);
        }
    });
    out
}

/// What grew by `OWN` or more since `before`, most first.
pub fn since(r: &ScanResult, before: &Sizes) -> Vec<Grown> {
    let mut out = vec![];
    walk(r, &mut |path, n, own| {
        let by = own.saturating_sub(before.get(&path).copied().unwrap_or(0));
        if by >= OWN {
            let app = if let Kind::Owner(i) | Kind::Data(i) = n.kind { r.owners.get(i as usize).map(|o| o.name.clone()) } else { None };
            out.push(Grown { path, app, size: own, by, is_dir: n.kind != Kind::File });
        }
    });
    out.sort_by(|a, b| b.by.cmp(&a.by));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::Method;

    fn node(name: &str, kind: Kind, mb: u64, children: Vec<Node>) -> Node {
        let size = (mb << 20) + children.iter().map(|c| c.size).sum::<u64>();
        Node { name: name.into(), size, files: 1, modified: 0, kind, children }
    }
    fn disk(video: u64, small: u64) -> ScanResult {
        let videos = node("Videos", Kind::Dir, small, vec![node("new.mp4", Kind::File, video, vec![])]);
        let root = node("", Kind::Dir, 20, vec![node("me", Kind::Dir, 0, vec![videos])]);
        ScanResult { root_path: r"Q:\".into(), root, owners: vec![], method: Method::Walk, fallback: None }
    }

    #[test]
    fn growth_shows_where_it_happened() {
        let before = sizes(&disk(0, 30));
        let got = since(&disk(900, 130), &before);
        let want: Vec<_> = got.iter().map(|g| (g.path.as_str(), g.by >> 20, g.is_dir)).collect();
        assert_eq!(want, [(r"Q:\me\Videos\new.mp4", 900, false), (r"Q:\me\Videos", 130, true)]);
        assert!(since(&disk(900, 130), &sizes(&disk(900, 130))).is_empty());
        assert!(since(&disk(51, 30), &sizes(&disk(49, 30))).is_empty(), "passing the limit is not growing");
    }
}
