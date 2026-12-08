use std::path::Path;

use crate::cli::{Cancel, Git, Progress};
use crate::error::Result;

pub fn init_repo(git: &Git, path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    git.run(path, ["init", "--quiet"])?;
    Ok(())
}

/// Clones `url` into `dest`, reporting git's progress output.
pub fn clone_repo(
    git: &Git,
    url: &str,
    dest: &Path,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<()> {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let args = [
        "clone".as_ref(),
        "--progress".as_ref(),
        "--".as_ref(),
        url.as_ref(),
        dest.as_os_str(),
    ];
    let existed = dest.exists();
    let result = git.run_progress(parent, args, cancel, on_progress);
    // A killed clone cannot clean up after itself.
    if result.is_err() && cancel.is_cancelled() && !existed {
        let _ = std::fs::remove_dir_all(dest);
    }
    result.map(drop)
}
