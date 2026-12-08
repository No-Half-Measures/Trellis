mod error;

use std::path::PathBuf;

use error::IpcError;
use git_core::{Git, RepoSummary};
use serde::Serialize;
use tauri_specta::{Builder, collect_commands};

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct GitInfo {
    version: String,
}

#[tauri::command]
#[specta::specta]
fn git_info() -> Result<GitInfo, IpcError> {
    let git = Git::discover()?;
    Ok(GitInfo {
        version: git.version().to_string(),
    })
}

#[tauri::command]
#[specta::specta]
fn open_repo(path: PathBuf) -> Result<RepoSummary, IpcError> {
    Ok(git_core::open_repo(&path)?)
}

fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new().commands(collect_commands![git_info, open_repo])
}

/// Writes `src/bindings.ts`. Runs on debug startup and via
/// `cargo test -p trellis export_bindings`, which CI checks for drift.
#[cfg(debug_assertions)]
fn export_bindings(builder: &Builder<tauri::Wry>) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/bindings.ts");
    builder
        .export(specta_typescript::Typescript::default(), path)
        .expect("failed to export TypeScript bindings");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = specta_builder();
    #[cfg(debug_assertions)]
    export_bindings(&builder);

    tauri::Builder::default()
        .invoke_handler(builder.invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    #[test]
    fn export_bindings() {
        super::export_bindings(&super::specta_builder());
    }
}
