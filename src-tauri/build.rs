fn main() {
    // Rebuild the embedded window and executable icons after `tauri icon`.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
