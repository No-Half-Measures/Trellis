use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn detect() -> Option<PathBuf> {
    [
        env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs")),
        env::var_os("ProgramFiles").map(PathBuf::from),
    ]
    .into_iter()
    .flatten()
    .map(|dir| dir.join("Microsoft VS Code").join("Code.exe"))
    .find(|path| path.is_absolute() && path.is_file())
}

fn validate(program: &Path) -> io::Result<()> {
    if !program.is_absolute()
        || !program
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        || !program.is_file()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose an absolute path to an existing editor .exe file in Settings.",
        ));
    }
    Ok(())
}

pub fn open(program: &Path, file: &Path) -> io::Result<()> {
    validate(program)?;
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .arg(file)
        .current_dir(program.parent().expect("absolute executable path"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_an_existing_absolute_exe() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["edit.cmd", "edit.bat", "edit.ExE"] {
            let path = dir.path().join(name);
            std::fs::write(&path, "").unwrap();
            assert_eq!(validate(&path).is_ok(), name == "edit.ExE");
        }
        assert!(validate(Path::new("edit.exe")).is_err());
        assert!(validate(&dir.path().join("missing.exe")).is_err());
    }
}
