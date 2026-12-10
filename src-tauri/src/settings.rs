use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use git_core::Identity;
use serde::{Deserialize, Serialize};

const MAX_RECENT: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecentRepo {
    pub path: PathBuf,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub label: String,
    pub identity: Identity,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Data {
    recent: Vec<RecentRepo>,
    profiles: Vec<Profile>,
    /// Profile id by repository path.
    repo_profiles: BTreeMap<PathBuf, String>,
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
        // The recent list is a convenience; failing to save it must not fail
        // the command.
        let _ = self.update(|d| {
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
        let _ = self.update(|d| d.recent.retain(|r| r.path != path));
    }

    pub fn profiles(&self) -> Vec<Profile> {
        self.data.lock().expect("settings lock").profiles.clone()
    }

    /// Adds `profile`, or replaces the one with its id.
    pub fn save_profile(&self, profile: Profile) -> io::Result<()> {
        self.update(
            |d| match d.profiles.iter_mut().find(|p| p.id == profile.id) {
                Some(p) => *p = profile,
                None => d.profiles.push(profile),
            },
        )
    }

    /// Deletes a profile; repositories using it go back to git's config.
    pub fn delete_profile(&self, id: &str) -> io::Result<()> {
        self.update(|d| {
            d.profiles.retain(|p| p.id != id);
            d.repo_profiles.retain(|_, p| p != id);
        })
    }

    pub fn repo_profile(&self, repo: &Path) -> Option<Profile> {
        let data = self.data.lock().expect("settings lock");
        let id = data.repo_profiles.get(&repo_key(repo))?;
        data.profiles.iter().find(|p| p.id == *id).cloned()
    }

    pub fn set_repo_profile(&self, repo: &Path, id: Option<String>) -> io::Result<()> {
        self.update(|d| match id {
            Some(id) => {
                d.repo_profiles.insert(repo_key(repo), id);
            }
            None => {
                d.repo_profiles.remove(&repo_key(repo));
            }
        })
    }

    fn update(&self, f: impl FnOnce(&mut Data)) -> io::Result<()> {
        let mut data = self.data.lock().expect("settings lock");
        f(&mut data);
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Replace the file in one step so a crash cannot truncate it.
        let tmp = self.file.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&*data)?)?;
        std::fs::rename(&tmp, &self.file)
    }
}

/// Resolves spellings of the same folder (`e:/repo`, `E:\Repo`) to one key.
fn repo_key(repo: &Path) -> PathBuf {
    repo.canonicalize().unwrap_or_else(|_| repo.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(id: &str, email: &str) -> Profile {
        Profile {
            id: id.into(),
            label: id.into(),
            identity: Identity {
                name: "Ann".into(),
                email: email.into(),
                signing: None,
            },
        }
    }

    #[test]
    fn profiles_persist_per_repo() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (Path::new("C:/a"), Path::new("C:/b"));
        let s = Settings::load(dir.path());
        s.add_recent(a);
        s.save_profile(profile("work", "old@example.invalid"))
            .unwrap();
        s.save_profile(profile("home", "home@example.invalid"))
            .unwrap();
        s.set_repo_profile(a, Some("work".into())).unwrap();
        s.set_repo_profile(b, Some("home".into())).unwrap();
        s.save_profile(profile("work", "new@example.invalid"))
            .unwrap();

        let s = Settings::load(dir.path());
        assert_eq!(s.recent().len(), 1);
        assert_eq!(s.profiles().len(), 2);
        assert_eq!(
            s.repo_profile(a).unwrap().identity.email,
            "new@example.invalid"
        );

        s.set_repo_profile(dir.path(), Some("home".into())).unwrap();
        let shouted = PathBuf::from(dir.path().to_string_lossy().to_uppercase());
        assert_eq!(
            s.repo_profile(&shouted).map(|p| p.id).as_deref(),
            Some("home")
        );

        s.delete_profile("work").unwrap();
        s.set_repo_profile(b, None).unwrap();
        let s = Settings::load(dir.path());
        assert_eq!(s.repo_profile(a), None);
        assert_eq!(s.repo_profile(b), None);
        assert_eq!(s.profiles().len(), 1);
    }
}
