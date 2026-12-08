use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

const MAX_RECENT: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecentRepo {
    pub path: PathBuf,
    pub name: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Data {
    recent: Vec<RecentRepo>,
}

/// App settings persisted as JSON in the app config directory.
pub struct Settings {
    file: PathBuf,
    data: Mutex<Data>,
}

impl Settings {
    pub fn load(dir: &Path) -> Self {
        let file = dir.join("settings.json");
        let data = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            file,
            data: Mutex::new(data),
        }
    }

    pub fn recent(&self) -> Vec<RecentRepo> {
        self.data.lock().expect("settings lock").recent.clone()
    }

    pub fn add_recent(&self, path: &Path) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        self.update(|d| {
            d.recent.retain(|r| r.path != path);
            d.recent.insert(
                0,
                RecentRepo {
                    path: path.to_owned(),
                    name,
                },
            );
            d.recent.truncate(MAX_RECENT);
        });
    }

    pub fn remove_recent(&self, path: &Path) {
        self.update(|d| d.recent.retain(|r| r.path != path));
    }

    fn update(&self, f: impl FnOnce(&mut Data)) {
        let mut data = self.data.lock().expect("settings lock");
        f(&mut data);
        // Settings are a convenience; failing to save must not fail the command.
        if let Some(dir) = self.file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(&*data) {
            let _ = std::fs::write(&self.file, json);
        }
    }
}
