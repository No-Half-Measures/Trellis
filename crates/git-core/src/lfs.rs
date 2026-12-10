//! Git LFS: tracked patterns, files, locks, and the pointers stored in git in
//! place of file contents.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cli::{Cancel, Git, Progress};
use crate::error::{Error, Result};

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LfsInfo {
    /// `None` when Git LFS is not installed; nothing else is known then.
    pub version: Option<String>,
    /// Git's config has the LFS filter, without which files stay pointers.
    pub configured: bool,
    pub patterns: Vec<LfsPattern>,
    /// LFS files in HEAD.
    pub files: Vec<LfsFile>,
}

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LfsPattern {
    pub pattern: String,
    /// The attributes file it is in. Only those in the root file can be
    /// untracked from here.
    pub source: String,
    pub lockable: bool,
}

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LfsFile {
    pub path: String,
    #[specta(type = i32)]
    pub size: u64,
    pub downloaded: bool,
}

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LfsLock {
    pub id: String,
    pub path: String,
    pub owner: Option<String>,
    /// Held by the signed-in user.
    pub ours: bool,
}

/// Whether the repository seems to use LFS. Cheap enough for every refresh.
pub(crate) fn in_use(dir: &Path, common_dir: &Path) -> bool {
    common_dir.join("lfs").is_dir()
        || std::fs::read_to_string(dir.join(".gitattributes"))
            .is_ok_and(|text| text.contains("filter=lfs"))
}

pub(crate) fn info(git: &Git, dir: &Path) -> Result<LfsInfo> {
    let mut info = LfsInfo {
        version: None,
        configured: false,
        patterns: Vec::new(),
        files: Vec::new(),
    };
    let Ok(out) = git.run(dir, ["lfs", "version"]) else {
        return Ok(info);
    };
    // `git-lfs/3.8.0 (GitHub; windows amd64; …)`
    let text = String::from_utf8_lossy(&out.stdout);
    let version = text.split(' ').next().unwrap_or_default().trim();
    info.version = Some(version.trim_start_matches("git-lfs/").to_owned());
    info.configured = git
        .run(dir, ["config", "--get", "filter.lfs.process"])
        .is_ok();

    // Even listing would install hooks.
    let no_hooks = [("GIT_LFS_TRACK_NO_INSTALL_HOOKS", OsStr::new("1"))];
    let out = git.run_env(dir, &["lfs", "track", "--json"], &no_hooks, None)?;
    info.patterns = parse_patterns(&String::from_utf8_lossy(&out.stdout))?;
    let out = git.run(dir, ["lfs", "ls-files", "--json"])?;
    info.files = parse_files(&String::from_utf8_lossy(&out.stdout))?;
    Ok(info)
}

/// Reads the JSON value `text` starts with, ignoring messages after it.
fn json<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T> {
    serde_json::Deserializer::from_str(text)
        .into_iter()
        .next()
        .and_then(std::result::Result::ok)
        .ok_or_else(|| Error::Gix(format!("unexpected output from git lfs: {text}")))
}

fn parse_patterns(text: &str) -> Result<Vec<LfsPattern>> {
    #[derive(Deserialize)]
    struct List {
        patterns: Option<Vec<Item>>,
    }
    #[derive(Deserialize)]
    struct Item {
        pattern: String,
        source: String,
        lockable: bool,
        tracked: bool,
    }
    Ok(json::<List>(text)?
        .patterns
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.tracked)
        .map(|p| LfsPattern {
            // How .gitattributes spells these; `git lfs` takes them plain.
            pattern: p.pattern.replace("[[:space:]]", " ").replace("\\#", "#"),
            source: p.source.replace('\\', "/"),
            lockable: p.lockable,
        })
        .collect())
}

fn parse_files(text: &str) -> Result<Vec<LfsFile>> {
    #[derive(Deserialize)]
    struct List {
        files: Option<Vec<Item>>,
    }
    #[derive(Deserialize)]
    struct Item {
        name: String,
        size: u64,
        downloaded: bool,
    }
    Ok(json::<List>(text)?
        .files
        .unwrap_or_default()
        .into_iter()
        .map(|f| LfsFile {
            path: f.name,
            size: f.size,
            downloaded: f.downloaded,
        })
        .collect())
}

fn parse_locks(text: &str) -> Result<Vec<LfsLock>> {
    #[derive(Deserialize)]
    struct List {
        ours: Option<Vec<Item>>,
        theirs: Option<Vec<Item>>,
    }
    #[derive(Deserialize)]
    struct Item {
        id: String,
        path: String,
        owner: Option<Owner>,
    }
    #[derive(Deserialize)]
    struct Owner {
        name: String,
    }
    let list: List = json(text)?;
    let side = |items: Option<Vec<Item>>, ours| {
        items.unwrap_or_default().into_iter().map(move |l| LfsLock {
            id: l.id,
            path: l.path,
            owner: l.owner.map(|o| o.name),
            ours,
        })
    };
    let mut locks: Vec<_> = side(list.ours, true)
        .chain(side(list.theirs, false))
        .collect();
    locks.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(locks)
}

/// Sets up the LFS filter and hooks in this repository only.
pub(crate) fn install(git: &Git, dir: &Path) -> Result<()> {
    git.run(dir, ["lfs", "install", "--local"])?;
    Ok(())
}

/// Adds `pattern` to the root `.gitattributes`.
pub(crate) fn track(git: &Git, dir: &Path, pattern: &str, lockable: bool) -> Result<()> {
    let lockable = if lockable {
        "--lockable"
    } else {
        "--not-lockable"
    };
    git.run(dir, ["lfs", "track", lockable, "--", pattern])?;
    Ok(())
}

pub(crate) fn untrack(git: &Git, dir: &Path, pattern: &str) -> Result<()> {
    git.run(dir, ["lfs", "untrack", "--", pattern])?;
    Ok(())
}

/// Downloads the contents of HEAD's LFS files and puts them in place.
pub(crate) fn pull(
    git: &Git,
    dir: &Path,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<String> {
    git.run_progress(dir, ["lfs", "pull"], cancel, on_progress)
}

pub(crate) fn locks(
    git: &Git,
    dir: &Path,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<Vec<LfsLock>> {
    let args = ["lfs", "locks", "--verify", "--json"];
    parse_locks(&git.run_progress(dir, args, cancel, on_progress)?)
}

pub(crate) fn lock(
    git: &Git,
    dir: &Path,
    path: &str,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<String> {
    git.run_progress(dir, ["lfs", "lock", "--", path], cancel, on_progress)
}

/// Releases a lock; `force` is needed for one held by someone else.
pub(crate) fn unlock(
    git: &Git,
    dir: &Path,
    id: &str,
    force: bool,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<String> {
    let id = format!("--id={id}");
    let mut args = vec!["lfs", "unlock", id.as_str()];
    if force {
        args.push("--force");
    }
    git.run_progress(dir, args, cancel, on_progress)
}

/// What git stores in place of an LFS file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pointer {
    oid: String,
    pub size: u64,
}

impl Pointer {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() > 1024 || !data.starts_with(b"version https://git-lfs.github.com/spec/v1") {
            return None;
        }
        let text = std::str::from_utf8(data).ok()?;
        let field = |key: &str| text.lines().find_map(|l| l.strip_prefix(key));
        let oid = field("oid sha256:")?;
        if oid.len() != 64 || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self {
            oid: oid.to_owned(),
            size: field("size ")?.parse().ok()?,
        })
    }

    /// Where the contents are, once downloaded.
    pub fn object(&self, repo: &gix::Repository) -> PathBuf {
        let storage = repo
            .config_snapshot()
            .string("lfs.storage")
            .map_or_else(|| "lfs".to_owned(), |s| s.to_string());
        repo.common_dir()
            .join(storage)
            .join("objects")
            .join(&self.oid[..2])
            .join(&self.oid[2..4])
            .join(&self.oid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pointers() {
        let oid = "25d420ac5e347d680dc761cbece69308fbbfe53da9480ec3850c094f767f36e1";
        let pointer = |oid: &str, size: &str| {
            let text = format!(
                "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {size}\n"
            );
            Pointer::parse(text.as_bytes())
        };
        assert_eq!(pointer(oid, "3000").unwrap().size, 3000);
        assert_eq!(pointer(oid, "x"), None);
        assert_eq!(pointer("../../../secret", "1"), None);
        assert_eq!(Pointer::parse(b"size 3\n"), None);
    }

    #[test]
    fn parses_locks_before_other_output() {
        let text = r#"{"ours":[{"id":"2","path":"b.psd","owner":{"name":"Me"},"locked_at":"x"}],
            "theirs":[{"id":"1","path":"a.psd","locked_at":"x"}]}
            a message"#;
        let lock = |id: &str, path: &str, owner: Option<&str>, ours| LfsLock {
            id: id.into(),
            path: path.into(),
            owner: owner.map(Into::into),
            ours,
        };
        assert_eq!(
            parse_locks(text).unwrap(),
            [
                lock("1", "a.psd", None, false),
                lock("2", "b.psd", Some("Me"), true)
            ]
        );
        assert!(parse_locks("Error").is_err());
    }
}
