mod error;
mod settings;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use error::IpcError;
use git_core::{
    Blame, BlobContent, CommitDetails, FileDiff, FileHistoryEntry, Git, GraphOptions, GraphRow,
    GraphSummary, Progress, RefList, RepoSummary, Session,
};
use serde::Serialize;
use settings::{RecentRepo, Settings};
use tauri::Manager;
use tauri::ipc::Channel;
use tauri_specta::{Builder, collect_commands};

/// Most rows a single `graph_rows` call returns.
const MAX_PAGE: u32 = 1000;

struct AppState {
    git: Result<Git, String>,
    sessions: Mutex<HashMap<u32, Arc<Session>>>,
    next_id: AtomicU32,
    settings: Settings,
}

impl AppState {
    fn git(&self) -> Result<Git, IpcError> {
        self.git.clone().map_err(IpcError::git_unavailable)
    }

    fn session(&self, id: u32) -> Result<Arc<Session>, IpcError> {
        self.sessions
            .lock()
            .expect("sessions lock")
            .get(&id)
            .cloned()
            .ok_or_else(|| IpcError::internal(format!("no open repository with id {id}")))
    }

    fn open(&self, path: &Path) -> Result<OpenedRepo, IpcError> {
        let (session, summary) = Session::open(self.git()?, path)?;
        let root = session.dir().to_owned();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.sessions
            .lock()
            .expect("sessions lock")
            .insert(id, Arc::new(session));
        self.settings.add_recent(&root);
        Ok(OpenedRepo {
            session_id: id,
            name: root.file_name().map_or_else(
                || root.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            path: root,
            summary,
        })
    }
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct GitInfo {
    version: String,
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct OpenedRepo {
    session_id: u32,
    name: String,
    path: PathBuf,
    summary: RepoSummary,
}

/// Runs blocking git work off the async runtime's worker threads.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, IpcError> + Send + 'static,
) -> Result<T, IpcError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| IpcError::internal(e.to_string()))?
}

type State<'a> = tauri::State<'a, AppState>;

#[tauri::command]
#[specta::specta]
fn git_info(state: State<'_>) -> Result<GitInfo, IpcError> {
    Ok(GitInfo {
        version: state.git()?.version().to_string(),
    })
}

/// Repository paths given on the command line, e.g. `trellis C:/src/repo`.
#[tauri::command]
#[specta::specta]
fn startup_paths() -> Vec<PathBuf> {
    std::env::args_os().skip(1).map(PathBuf::from).collect()
}

#[tauri::command]
#[specta::specta]
fn recent_repos(state: State<'_>) -> Vec<RecentRepo> {
    state.settings.recent()
}

#[tauri::command]
#[specta::specta]
fn remove_recent_repo(state: State<'_>, path: PathBuf) {
    state.settings.remove_recent(&path);
}

#[tauri::command]
#[specta::specta]
async fn open_repo(app: tauri::AppHandle, path: PathBuf) -> Result<OpenedRepo, IpcError> {
    blocking(move || app.state::<AppState>().open(&path)).await
}

#[tauri::command]
#[specta::specta]
async fn init_repo(app: tauri::AppHandle, path: PathBuf) -> Result<OpenedRepo, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        git_core::init_repo(&state.git()?, &path)?;
        state.open(&path)
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn clone_repo(
    app: tauri::AppHandle,
    url: String,
    dest: PathBuf,
    on_progress: Channel<Progress>,
) -> Result<OpenedRepo, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        git_core::clone_repo(&state.git()?, &url, &dest, |p| {
            let _ = on_progress.send(p);
        })?;
        state.open(&dest)
    })
    .await
}

#[tauri::command]
#[specta::specta]
fn close_repo(state: State<'_>, session_id: u32) {
    state
        .sessions
        .lock()
        .expect("sessions lock")
        .remove(&session_id);
}

/// Defines an async command that runs `$body` with the session on a blocking thread.
macro_rules! session_command {
    ($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty, |$s:ident| $body:expr) => {
        #[tauri::command]
        #[specta::specta]
        async fn $name(app: tauri::AppHandle, session_id: u32, $($arg: $ty),*) -> Result<$ret, IpcError> {
            blocking(move || {
                let $s = app.state::<AppState>().session(session_id)?;
                Ok($body?)
            })
            .await
        }
    };
}

session_command!(refs() -> RefList, |s| s.refs());
session_command!(load_graph(options: GraphOptions) -> GraphSummary, |s| s
    .load_graph(&options));
session_command!(graph_rows(start: u32, count: u32) -> Vec<GraphRow>, |s| s
    .graph_rows(start, count.min(MAX_PAGE)));
session_command!(row_of(oid: String) -> Option<u32>, |s| s.row_of(&oid));
session_command!(search(query: String) -> Vec<u32>, |s| s.search(&query));
session_command!(commit_details(oid: String) -> CommitDetails, |s| s
    .commit_details(&oid));
session_command!(
    file_diff(oid: String, path: String, old_path: Option<String>) -> FileDiff,
    |s| s.file_diff(&oid, &path, old_path.as_deref())
);
session_command!(file_at(oid: String, path: String) -> BlobContent, |s| s
    .file_at(&oid, &path));
session_command!(
    file_history(oid: String, path: String) -> Vec<FileHistoryEntry>,
    |s| s.file_history(&oid, &path)
);
session_command!(blame(oid: String, path: String) -> Blame, |s| s
    .blame(&oid, &path));

fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new().commands(collect_commands![
        git_info,
        startup_paths,
        recent_repos,
        remove_recent_repo,
        open_repo,
        init_repo,
        clone_repo,
        close_repo,
        refs,
        load_graph,
        graph_rows,
        row_of,
        search,
        commit_details,
        file_diff,
        file_at,
        file_history,
        blame,
    ])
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
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(builder.invoke_handler())
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            app.manage(AppState {
                git: Git::discover().map_err(|e| e.to_string()),
                sessions: Mutex::default(),
                next_id: AtomicU32::new(1),
                settings: Settings::load(&config_dir),
            });
            Ok(())
        })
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
