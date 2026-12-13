//! Dev tool: `cargo run --release -p wsm-core --example scan -- C:\`
//! Prints detected owners, scan time and the largest items.

use std::time::Instant;
use wsm_core::{owners, scan};

fn main() {
    let root = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let t = Instant::now();
    let owners = owners::detect();
    println!("{} owners in {:?}", owners.len(), t.elapsed());
    let progress = scan::Progress::default();
    let t = Instant::now();
    // `--fast`: MFT only, to see why it fails instead of falling back.
    let r = if std::env::args().any(|a| a == "--fast") {
        match scan::fast_scan(root.as_ref(), owners, &progress) {
            Ok(r) => r,
            Err((_, e)) => return println!("fast scan failed: {e:?}"),
        }
    } else {
        scan::scan(root.as_ref(), owners, &progress)
    };
    println!(
        "{:?}: {} files, {:.1} GB, {} unreadable folders, {:?}",
        r.method,
        r.root.files,
        r.root.size as f64 / 1e9,
        progress.skipped.load(std::sync::atomic::Ordering::Relaxed),
        t.elapsed()
    );
    if let Some(why) = &r.fallback {
        println!("fast scan not used: {why}");
    }
    for c in r.root.children.iter().take(15) {
        let label = match c.kind {
            scan::Kind::Owner(i) => format!("[{:?}] {}", r.owners[i as usize].source, r.owners[i as usize].name),
            scan::Kind::Data(i) => format!("{} [data of {}]", c.name, r.owners[i as usize].name),
            _ => c.name.to_string(),
        };
        println!("{:>9.2} GB  {label}", c.size as f64 / 1e9);
    }
    // `--suggest`: delete suggestions (6 months) and the PDF autosort plan.
    // `--apps`: every app found in the tree, and the data folders matched in Documents.
    if std::env::args().any(|a| a == "--apps") {
        let mut sizes = std::collections::BTreeMap::<u32, u64>::new();
        fn go(n: &scan::Node, path: &str, r: &scan::ScanResult, sizes: &mut std::collections::BTreeMap<u32, u64>) {
            if let scan::Kind::Owner(i) | scan::Kind::Data(i) = n.kind {
                *sizes.entry(i).or_default() += n.size;
                if path.to_lowercase().contains("documents") {
                    println!("data {path} -> {}", r.owners[i as usize].name);
                }
            }
            for c in &n.children {
                go(c, &format!("{path}\\{}", c.name), r, sizes);
            }
        }
        go(&r.root, &r.root_path, &r, &mut sizes);
        println!("{} apps in this scan", sizes.len());
        let mut v: Vec<_> = sizes.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        for (i, size) in v {
            let o = &r.owners[i as usize];
            println!("app {:>8.2} GB {:?} {} used={:?} {}", size as f64 / 1e9, o.source, o.name, o.last_used.map(|t| (1_797_100_000u64.saturating_sub(t)) / 86_400), o.root);
        }
    }
    if std::env::args().any(|a| a == "--suggest") {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        for s in wsm_core::suggest::suggest(&r, now, 182).iter().take(25) {
            println!("{:>9.2} GB  {:<9} {}  ({})", s.size as f64 / 1e9, s.category, s.path, s.reason);
        }
        let profile = std::path::PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default());
        for p in wsm_core::sort::PRESETS {
            let plan = wsm_core::sort::plan(&r, p, &profile, None);
            let ticked = plan.iter().filter(|m| m.suggested).count();
            println!("sort {}: {} files, {} ticked{}", p.label, plan.len(), ticked, plan.first().map(|m| format!(", e.g. {} -> {}", m.from, m.to)).unwrap_or_default());
        }
    }
}
