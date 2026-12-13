//! Dev tool: `cargo run --release -p wsm-core --example tools -- D:\`
//! Read-only: lists junk, leftovers and duplicates for a scan. Deletes nothing.

use std::time::{Instant, SystemTime, UNIX_EPOCH};
use wsm_core::{data, dupes, junk, owners, scan};

fn main() {
    let root = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    for j in junk::find() {
        println!("junk {:<32} {:>8.2} GB {:>7} files admin={}", j.label, j.size as f64 / 1e9, j.files, j.admin);
    }
    let r = scan::scan(root.as_ref(), owners::detect(), &scan::Progress::default());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    for l in data::leftovers(&r, now).iter().take(10) {
        println!("left {:?} {:>8.2} GB {} ({})", l.confidence, l.size as f64 / 1e9, l.path, l.reason);
    }
    let t = Instant::now();
    let g = dupes::find(&r, 10 << 20, &dupes::Progress::default());
    let waste: u64 = g.iter().map(|g| g.size * (g.files.len() as u64 - 1)).sum();
    println!("dupes: {} sets, {:.2} GB wasted, {:?}", g.len(), waste as f64 / 1e9, t.elapsed());
    for x in g.iter().take(5) {
        println!("  {:.1} MB x{}: {}", x.size as f64 / 1e6, x.files.len(), x.files[0].path);
    }
}
