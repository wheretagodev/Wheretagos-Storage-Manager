//! Finding files by name in what a scan read.

use crate::scan::{Kind, Node, ScanResult};
use std::path::Path;

pub struct Hit<'a> {
    pub node: &'a Node,
    pub path: String,
    /// Child indexes from the scan root.
    pub at: Vec<u32>,
    good: u8,
}

/// Small letters without accents: "canción" is found by "cancion".
fn plain(s: &str, out: &mut String) {
    out.clear();
    out.extend(s.chars().flat_map(char::to_lowercase).map(|c| match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c => c,
    }));
}

/// How many names hold every word of `query`, and the best `most`: names that start with it, then the biggest.
pub fn find<'a>(r: &'a ScanResult, query: &str, most: usize) -> (usize, Vec<Hit<'a>>) {
    let mut q = String::new();
    plain(query, &mut q);
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() {
        return (0, vec![]);
    }
    let mut found: Vec<(u8, &Node, Vec<u32>)> = vec![];
    let mut count = 0;
    let mut name = String::new();
    let mut at = vec![];
    fn walk<'a>(n: &'a Node, at: &mut Vec<u32>, see: &mut impl FnMut(&'a Node, &[u32])) {
        for (i, c) in n.children.iter().enumerate() {
            at.push(i as u32);
            see(c, at);
            walk(c, at, see);
            at.pop();
        }
    }
    let trim = |found: &mut Vec<(u8, &Node, Vec<u32>)>| {
        found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.size.cmp(&a.1.size)));
        found.truncate(most);
    };
    walk(&r.root, &mut at, &mut |n, at| {
        plain(&n.name, &mut name);
        // An app is also found by its own name, not only its folder's.
        if let Kind::Owner(o) = n.kind
            && let Some(o) = r.owners.get(o as usize)
        {
            name += " ";
            name += &o.name.to_lowercase();
        }
        if !words.iter().all(|w| name.contains(w)) {
            return;
        }
        count += 1;
        found.push((u8::from(name.starts_with(words[0])), n, at.to_vec()));
        if found.len() > most * 50 {
            trim(&mut found);
        }
    });
    trim(&mut found);
    let hits = found.into_iter().map(|(good, node, at)| {
        let mut path = Path::new(&r.root_path).to_path_buf();
        let mut n = &r.root;
        for &i in &at {
            n = &n.children[i as usize];
            path.push(&*n.name);
        }
        Hit { node, path: path.to_string_lossy().into(), at, good }
    });
    let mut hits: Vec<_> = hits.collect();
    // Files before the folders that only share the name.
    hits.sort_by_key(|h| (std::cmp::Reverse(h.good), h.node.kind == Kind::Dir));
    (count, hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{Method, Progress};

    #[test]
    fn finds_by_any_word_without_accents() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("Música")).unwrap();
        std::fs::write(t.path().join("Música").join("Mi canción.mp3"), "123").unwrap();
        std::fs::write(t.path().join("notes.txt"), "1").unwrap();
        let r = crate::scan::walk_scan(t.path(), vec![], &Progress::default());
        assert_eq!(r.method, Method::Walk);
        let (n, hits) = find(&r, "CANCION mi", 10);
        assert_eq!((n, hits.len()), (1, 1));
        assert!(hits[0].path.ends_with(r"Música\Mi canción.mp3") && hits[0].at.len() == 2);
        assert_eq!(find(&r, " ", 10).0, 0);
        assert_eq!(find(&r, "nothing", 10).0, 0);
    }
}
