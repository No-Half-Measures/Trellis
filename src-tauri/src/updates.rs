//! Updates from the project's release page. Only release builds know its
//! address and the key updates are signed with; see `scripts/release.mjs`.

use std::sync::Mutex;

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::error::{ErrorKind, IpcError};
use crate::{AppState, State};

/// The update found last, until it is installed.
#[derive(Default)]
pub struct Found(Mutex<Option<Update>>);

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    version: String,
    /// Whether this build can update itself.
    updates: bool,
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AvailableUpdate {
    version: String,
    notes: String,
}

impl From<tauri_plugin_updater::Error> for IpcError {
    fn from(err: tauri_plugin_updater::Error) -> Self {
        Self::internal(err.to_string())
    }
}

#[tauri::command]
#[specta::specta]
pub fn app_info(app: AppHandle) -> AppInfo {
    let config = app.config().plugins.0.get("updater");
    AppInfo {
        version: app.package_info().version.to_string(),
        updates: config.is_some_and(|c| c["pubkey"].as_str().is_some_and(|k| !k.is_empty())),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn check_for_update(app: AppHandle) -> Result<Option<AvailableUpdate>, IpcError> {
    let update = app.updater()?.check().await?;
    let available = update.as_ref().map(|u| AvailableUpdate {
        version: u.version.clone(),
        notes: u.body.clone().unwrap_or_default(),
    });
    *app.state::<Found>().0.lock().expect("update lock") = update;
    Ok(available)
}

/// Downloads the update found last, reporting percentages, and installs it.
/// That ends the app, and the installer starts the new version.
#[tauri::command]
#[specta::specta]
pub async fn install_update(app: AppHandle, on_progress: Channel<u32>) -> Result<(), IpcError> {
    let update = app.state::<Found>().0.lock().expect("update lock").clone();
    let update = update.ok_or_else(|| IpcError::internal("no update was found"))?;
    let (mut done, mut shown) = (0, 0);
    let progress = |chunk: usize, total: Option<u64>| {
        done += chunk as u64;
        let percent = total.map_or(0, |t| (done * 100 / t.max(1)) as u32);
        if percent > shown {
            shown = percent;
            let _ = on_progress.send(percent);
        }
    };
    let installer = update.download(progress, || {}).await?;
    let state: State<'_> = app.state();
    while_idle(&state, || Ok(update.install(installer)?))
}

/// Runs `f` unless a git operation is running, and keeps new ones from
/// starting meanwhile.
fn while_idle(state: &AppState, f: impl FnOnce() -> Result<(), IpcError>) -> Result<(), IpcError> {
    let busy = || IpcError {
        kind: ErrorKind::Refused,
        message: "Git is still working in an open repository. Try again when it is done.".into(),
        stderr: None,
    };
    // Network operations register here first, and wait for this lock.
    let ops = state.ops.lock().expect("ops lock");
    if !ops.is_empty() {
        return Err(busy());
    }
    let sessions: Vec<_> = {
        let open = state.sessions.lock().expect("sessions lock");
        open.values().map(|r| r.session.clone()).collect()
    };
    let _paused = sessions
        .iter()
        .map(|s| s.pause().ok_or_else(busy))
        .collect::<Result<Vec<_>, _>>()?;
    f()
}
