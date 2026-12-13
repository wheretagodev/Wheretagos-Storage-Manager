//! Duplicate finder: loose files with identical content. Same size first, then a hash of the
//! first and last 64 KB, then a full blake3 hash. Files inside apps are never compared.

use crate::scan::{Kind, Node, ScanResult};
use crate::zones::{self, Place};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub size: u64,
    /// Newest change first: the default copy to keep is the first one.
    pub files: Vec<Copy>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Copy {
    pub path: String,
    pub modified: u64,
}

#[derive(Default)]
pub struct Progress {
    /// Bytes read so far / bytes that may need reading.
    pub read: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

const EDGE: u64 = 64 << 10;

fn edges(path: &Path, size: u64) -> io::Result<[u8; 32]> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; EDGE.min(size) as usize];
    f.read_exact(&mut buf)?;
    h.update(&buf);
    if size > EDGE {
        f.seek(SeekFrom::Start(size - EDGE.min(size - EDGE)))?;
        let mut tail = vec![0u8; EDGE.min(size - EDGE) as usize];
        f.read_exact(&mut tail)?;
        h.update(&tail);
    }
    Ok(*h.finalize().as_bytes())
}

fn full(path: &Path, p: &Progress) -> io::Result<[u8; 32]> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if p.cancel.load(Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        p.read.fetch_add(n as u64, Relaxed);
    }
    Ok(*h.finalize().as_bytes())
}

/// Groups of identical loose files of at least `min_size` bytes, biggest waste first.
pub fn find(r: &ScanResult, min_size: u64, p: &Progress) -> Vec<Group> {
    let mut by_size: HashMap<u64, Vec<(PathBuf, u64)>> = HashMap::new();
    zones::walk(r, &mut |path, n: &Node, place| {
        if matches!(place, Place::Free { .. }) && n.kind == Kind::File && n.size >= min_size.max(1) {
            by_size.entry(n.size).or_default().push((path.to_path_buf(), n.modified));
        }
    });
    let candidates: Vec<(u64, Vec<(PathBuf, u64)>)> = by_size.into_iter().filter(|(_, v)| v.len() > 1).collect();
    p.total.store(candidates.iter().map(|(s, v)| s * v.len() as u64).sum(), Relaxed);

    let mut groups: Vec<Group> = candidates
        .into_par_iter()
        .flat_map_iter(|(size, files)| {
            let split = |files: Vec<(PathBuf, u64)>, key: &dyn Fn(&Path) -> io::Result<[u8; 32]>| {
                let mut m: HashMap<[u8; 32], Vec<(PathBuf, u64)>> = HashMap::new();
                for f in files {
                    if let Ok(k) = key(&f.0) {
                        m.entry(k).or_default().push(f);
                    }
                }
                m.into_values().filter(|v| v.len() > 1).collect::<Vec<_>>()
            };
            let mut out = vec![];
            for same_edges in split(files, &|f| edges(f, size)) {
                // Small files are fully covered by the edge hash.
                let fulls = if size <= 2 * EDGE { vec![same_edges] } else { split(same_edges, &|f| full(f, p)) };
                for mut v in fulls {
                    v.sort_by(|a, b| b.1.cmp(&a.1));
                    out.push(Group { size, files: v.into_iter().map(|(f, m)| Copy { path: f.to_string_lossy().into(), modified: m }).collect() });
                }
            }
            out
        })
        .collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.size * (g.files.len() as u64 - 1)));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::walk_scan;
    use std::fs;

    #[test]
    fn finds_identical_files_only() {
        let tmp = tempfile::Builder::new().prefix("dupes-test").tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let mut other = big.clone();
        other[150_000] ^= 1; // same size and edges, different middle
        for (name, body) in [("a/x.bin", &big), ("b/y.bin", &big), ("c/z.bin", &other)] {
            let p = tmp.path().join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
        let r = walk_scan(tmp.path(), vec![], &Default::default());
        let g = find(&r, 1, &Progress::default());
        assert_eq!(g.len(), 1, "{g:?}");
        assert_eq!(g[0].files.len(), 2);
        assert!(g[0].files.iter().all(|c| !c.path.ends_with("z.bin")));
    }
}
