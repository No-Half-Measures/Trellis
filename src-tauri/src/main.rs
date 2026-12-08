// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // git and ssh run this executable to ask for credentials and edits.
    if let Some(code) = trellis_lib::git_helper() {
        std::process::exit(code);
    }
    trellis_lib::run()
}
