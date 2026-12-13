//! Dev check: moves a dummy app from this folder to another drive, rolls back, moves again, finishes.
//! `cargo run -p wsm-core --example migtest -- D:\some\folder`
use std::fs;
use std::path::Path;
use wsm_core::migrate::*;

fn main() {
    let dest_root = std::env::args().nth(1).expect("destination folder on another drive");
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("migtest-app");
    let app = base.join("DummyApp");
    let journal = base.join("journal");
    fs::create_dir_all(app.join("bin/empty")).unwrap();
    fs::write(app.join("bin/app.exe"), vec![7u8; 1 << 20]).unwrap();
    fs::create_dir_all(&dest_root).unwrap();
    let m = migrate("Dummy", &app, Path::new(&dest_root), &journal, 1, &Progress::default()).unwrap();
    assert!(fs::read(app.join("bin/app.exe")).unwrap().len() == 1 << 20, "reads through the junction");
    rollback(&m.id, &journal).unwrap();
    assert!(!Path::new(&m.to).exists() && app.join("bin/empty").is_dir());
    let m = migrate("Dummy", &app, Path::new(&dest_root), &journal, 2, &Progress::default()).unwrap();
    finish(&m.id, &journal).unwrap();
    assert!(!Path::new(&m.old).exists() && app.join("bin/app.exe").is_file() && Path::new(&m.to).join("bin/empty").is_dir());
    println!("ok: {} -> {}", m.from, m.to);
    fs::remove_dir(&app).unwrap(); // the junction
    fs::remove_dir_all(&base).unwrap();
    fs::remove_dir_all(&m.to).unwrap();
}
