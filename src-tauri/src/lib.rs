use std::path::PathBuf;

use git_core::{Git, RepoSummary};
use serde::Serialize;

/// Errors cross IPC as plain messages until typed bindings land (Phase 0).
type CmdResult<T> = Result<T, String>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GitInfo {
    version: String,
}

#[tauri::command]
fn git_info() -> CmdResult<GitInfo> {
    let git = Git::discover().map_err(|e| e.to_string())?;
    Ok(GitInfo {
        version: git.version().to_string(),
    })
}

#[tauri::command]
fn open_repo(path: PathBuf) -> CmdResult<RepoSummary> {
    git_core::open_repo(&path).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![git_info, open_repo])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
