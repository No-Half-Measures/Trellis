use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use git_core::Identity;
use serde::{Deserialize, Serialize};

use crate::accounts::Account;

const MAX_RECENT: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecentRepo {
    pub path: PathBuf,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenTabs {
    pub paths: Vec<PathBuf>,
    pub active: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub label: String,
    pub identity: Identity,
    /// Ids of the hosting accounts to prefer in repositories using it.
    #[serde(default)]
    pub accounts: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ThemeChoice {
    /// Follow Windows.
    System,
    Light,
    #[default]
    Dark,
}

/// What the Settings dialog changes.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub theme: ThemeChoice,
    /// Size of the whole interface in percent.
    pub zoom: u32,
    /// Minutes between background fetches; 0 turns them off.
    pub auto_fetch_minutes: u32,
    /// Look for a new version of the app at startup and once a day.
    pub check_updates: bool,
    pub editor: Option<PathBuf>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            zoom: 100,
            auto_fetch_minutes: 10,
            check_updates: true,
            editor: None,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Data {
    preferences: Preferences,
    recent: Vec<RecentRepo>,
    open_tabs: OpenTabs,
    profiles: Vec<Profile>,
    /// Profile id by repository path.
    repo_profiles: BTreeMap<PathBuf, String>,
    accounts: Vec<Account>,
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

    pub fn preferences(&self) -> Preferences {
        self.data.lock().expect("settings lock").preferences.clone()
    }

    pub fn save_preferences(&self, preferences: Preferences) -> io::Result<()> {
        self.update(|d| d.preferences = preferences)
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

    pub fn open_tabs(&self) -> OpenTabs {
        self.data.lock().expect("settings lock").open_tabs.clone()
    }

    pub fn save_open_tabs(&self, tabs: OpenTabs) {
        let _ = self.update(|d| d.open_tabs = tabs);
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

    pub fn accounts(&self) -> Vec<Account> {
        self.data.lock().expect("settings lock").accounts.clone()
    }

    /// Adds `account`, or replaces the one with its id.
    pub fn save_account(&self, account: Account) -> io::Result<()> {
        self.update(
            |d| match d.accounts.iter_mut().find(|a| a.id == account.id) {
                Some(a) => *a = account,
                None => d.accounts.push(account),
            },
        )
    }

    pub fn delete_account(&self, id: &str) -> io::Result<()> {
        self.update(|d| {
            d.accounts.retain(|a| a.id != id);
            for p in &mut d.profiles {
                p.accounts.retain(|a| a != id);
            }
        })
    }

    /// The account to use in `repo` for the server `remote` is on: one its
    /// profile links, else the first that was added.
    pub fn account_for(&self, repo: &Path, remote: &hosting::RemoteRepo) -> Option<Account> {
        let preferred = self.repo_profile(repo).map_or(Vec::new(), |p| p.accounts);
        let mut accounts = self.accounts();
        accounts.retain(|a| remote.is_on(&a.url));
        accounts.sort_by_key(|a| !preferred.contains(&a.id));
        accounts.into_iter().next()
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
            accounts: Vec::new(),
        }
    }

    #[test]
    fn preferences_persist_and_have_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"preferences":{"zoom":120}}"#,
        )
        .unwrap();
        let s = Settings::load(dir.path());
        let mut preferences = s.preferences();
        assert_eq!(
            preferences,
            Preferences {
                zoom: 120,
                ..Preferences::default()
            }
        );
        assert_eq!(preferences.theme, ThemeChoice::Dark);
        assert_eq!(preferences.editor, None);
        preferences.editor = Some(dir.path().join("Editor.exe"));
        preferences.theme = ThemeChoice::System;
        s.save_preferences(preferences.clone()).unwrap();
        assert_eq!(Settings::load(dir.path()).preferences(), preferences);
    }

    #[test]
    fn open_tabs_persist_and_default_to_empty() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"preferences":{"zoom":120}}"#,
        )
        .unwrap();
        let s = Settings::load(dir.path());
        assert_eq!(s.preferences().zoom, 120);
        assert_eq!(s.open_tabs(), OpenTabs::default());

        let tabs = OpenTabs {
            paths: vec!["C:/b".into(), "C:/a".into()],
            active: Some("C:/b".into()),
        };
        s.save_open_tabs(tabs.clone());
        assert_eq!(Settings::load(dir.path()).open_tabs(), tabs);
    }

    #[test]
    fn profiles_choose_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Path::new("C:/a");
        let s = Settings::load(dir.path());
        for login in ["first", "second"] {
            s.save_account(Account {
                id: format!("{login}@github.com"),
                provider: hosting::Provider::GitHub,
                url: "https://github.com".into(),
                login: login.into(),
            })
            .unwrap();
        }
        let login = |url: &str| {
            let remote = hosting::parse_remote(url).unwrap();
            s.account_for(repo, &remote).map(|a| a.login)
        };
        let url = "git@github.com:o/r";
        assert_eq!(login(url).as_deref(), Some("first"));
        assert_eq!(login("git@gitlab.com:o/r"), None);

        let mut work = profile("work", "w@example.invalid");
        work.accounts = vec!["second@github.com".into()];
        s.save_profile(work).unwrap();
        s.set_repo_profile(repo, Some("work".into())).unwrap();
        assert_eq!(login(url).as_deref(), Some("second"));

        s.delete_account("second@github.com").unwrap();
        assert_eq!(login(url).as_deref(), Some("first"));
        assert!(s.profiles()[0].accounts.is_empty());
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
