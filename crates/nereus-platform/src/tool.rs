//! Locating and running external programs.
//!
//! Programs are always started directly with an explicit argument list. No
//! shell is involved, so no argument is ever interpreted as shell syntax.

use std::env;
use std::ffi::OsStr;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Directories searched after `PATH`, because GUI-launched shells and some
/// terminals do not include Homebrew in `PATH`.
const EXTRA_DIRS: [&str; 3] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/local/go/bin"];

/// Finds an executable named `name` in `PATH` and well-known install locations.
pub fn find(name: &str) -> Option<PathBuf> {
    find_in(name, env::var_os("PATH").as_deref())
}

fn find_in(name: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    if name.contains('/') {
        return None;
    }
    let from_path = path_var.into_iter().flat_map(env::split_paths);
    from_path
        .chain(EXTRA_DIRS.iter().map(PathBuf::from))
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Runs `program` with `args`, capturing stdout and stderr.
pub fn output(program: &Path, args: &[&str]) -> io::Result<Output> {
    tracing::debug!(program = %program.display(), ?args, "running tool");
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
}

/// Runs `program` with `args`, letting it write directly to the terminal.
pub fn status(program: &Path, args: &[&str]) -> io::Result<std::process::ExitStatus> {
    tracing::debug!(program = %program.display(), ?args, "running tool");
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .status()
}

/// Runs `program` and returns trimmed stdout if it exits successfully.
pub fn stdout(program: &Path, args: &[&str]) -> Option<String> {
    let out = output(program, args).ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs_in_path() {
        let found = find_in("sh", Some(OsStr::new("/nonexistent:/bin")));
        assert_eq!(found, Some(PathBuf::from("/bin/sh")));
    }

    #[test]
    fn rejects_names_with_slashes() {
        assert_eq!(find_in("../bin/sh", Some(OsStr::new("/bin"))), None);
    }

    #[test]
    fn ignores_relative_path_entries() {
        assert_eq!(find_in("sh", Some(OsStr::new("relative"))), None);
    }

    #[test]
    fn captures_stdout() {
        let echo = Path::new("/bin/echo");
        assert_eq!(
            stdout(echo, &["hello; rm -rf /"]).as_deref(),
            Some("hello; rm -rf /")
        );
    }

    #[test]
    fn failing_program_yields_none() {
        assert_eq!(stdout(Path::new("/usr/bin/false"), &[]), None);
    }
}
