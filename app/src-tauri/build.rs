fn main() {
    // Without this a new icon never reaches an .exe that was built before.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
