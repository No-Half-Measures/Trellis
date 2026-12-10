use std::path::PathBuf;

/// A shell that can run in a terminal.
#[derive(Debug, Clone)]
pub struct Shell {
    pub id: &'static str,
    pub name: &'static str,
    pub(crate) path: PathBuf,
    pub(crate) args: &'static [&'static str],
}

/// The shells installed on this machine, preferred ones first.
pub fn shells() -> Vec<Shell> {
    let found = [
        (
            "pwsh",
            "PowerShell",
            which::which("pwsh").ok(),
            &["-NoLogo"][..],
        ),
        (
            "powershell",
            "Windows PowerShell",
            which::which("powershell").ok(),
            &["-NoLogo"][..],
        ),
        ("bash", "Git Bash", git_bash(), &["--login", "-i"][..]),
        ("cmd", "Command Prompt", which::which("cmd").ok(), &[][..]),
    ];
    found
        .into_iter()
        .filter_map(|(id, name, path, args)| {
            Some(Shell {
                id,
                name,
                path: path?,
                args,
            })
        })
        .collect()
}

/// Git for Windows' bash. `bash` on PATH is often WSL's instead.
fn git_bash() -> Option<PathBuf> {
    let git = which::which("git").ok()?;
    git.ancestors()
        .skip(1)
        .map(|dir| dir.join("bin").join("bash.exe"))
        .find(|bash| bash.is_file())
}
