//! Opening NEREUS commands in Terminal, and the login item.
//!
//! The menu bar never removes files itself. Actions such as "Clean Caches…"
//! open Terminal running the normal command, which shows the full plan and
//! asks for confirmation.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use nereus_platform::{UserDirs, tool};

/// launchd label of the login item.
pub(crate) const LOGIN_LABEL: &str = "io.github.saipulimdn.nereus.menubar";

/// The `nereus` executable to launch later: the copy on `PATH` when it is the
/// same program (its path survives Homebrew upgrades), otherwise this one.
pub(crate) fn nereus_executable() -> io::Result<PathBuf> {
    let current = std::env::current_exe()?;
    let canonical = fs::canonicalize(&current)?;
    if let Some(on_path) = tool::find("nereus")
        && fs::canonicalize(&on_path).is_ok_and(|p| p == canonical)
    {
        return Ok(on_path);
    }
    Ok(canonical)
}

/// `~/Library/Application Support/nereus`
pub(crate) fn support_dir(dirs: &UserDirs) -> PathBuf {
    dirs.library().join("Application Support/nereus")
}

/// Opens a new Terminal window running `nereus <args>`.
///
/// A small `.command` script is written to NEREUS's support folder and opened
/// with Terminal. Only fixed arguments are used and the executable path is
/// shell-quoted, so nothing from outside can be injected into the script.
pub(crate) fn open_in_terminal(dirs: &UserDirs, name: &str, args: &[&str]) -> io::Result<()> {
    let dir = support_dir(dirs);
    fs::create_dir_all(&dir)?;
    let script = dir.join(format!("{name}.command"));
    fs::write(&script, command_script(&nereus_executable()?, args))?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
    Command::new("/usr/bin/open")
        .args(["-a", "Terminal"])
        .arg(&script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .and_then(|status| {
            if status.success() {
                Ok(())
            } else {
                Err(io::Error::other("`open -a Terminal` failed"))
            }
        })
}

/// The contents of a `.command` script that runs `program args...`.
pub(crate) fn command_script(program: &Path, args: &[&str]) -> String {
    let mut line = format!("exec {}", shell_quote(&program.to_string_lossy()));
    for arg in args {
        line.push(' ');
        line.push_str(&shell_quote(arg));
    }
    format!("#!/bin/sh\n# Opened by the NEREUS menu bar.\nclear\n{line}\n")
}

/// Quotes `text` for POSIX `sh` using single quotes.
pub(crate) fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Path of the login item's launchd property list.
pub(crate) fn login_item_path(dirs: &UserDirs) -> PathBuf {
    dirs.library()
        .join(format!("LaunchAgents/{LOGIN_LABEL}.plist"))
}

/// Whether the login item is installed.
pub(crate) fn login_item_enabled(dirs: &UserDirs) -> bool {
    login_item_path(dirs).is_file()
}

/// Installs or removes the login item. Takes effect at the next login.
pub(crate) fn set_login_item(dirs: &UserDirs, enabled: bool) -> io::Result<()> {
    let path = login_item_path(dirs);
    if !enabled {
        return match fs::remove_file(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    login_plist(&nereus_executable()?)
        .to_file_xml(&path)
        .map_err(io::Error::other)
}

/// The launchd property list that starts the menu bar at login.
pub(crate) fn login_plist(program: &Path) -> plist::Value {
    let mut dict = plist::Dictionary::new();
    dict.insert("Label".into(), LOGIN_LABEL.into());
    dict.insert(
        "ProgramArguments".into(),
        plist::Value::Array(vec![
            program.to_string_lossy().into_owned().into(),
            "menubar".into(),
            "--foreground".into(),
        ]),
    );
    dict.insert("RunAtLoad".into(), true.into());
    dict.insert("KeepAlive".into(), false.into());
    dict.insert("ProcessType".into(), "Interactive".into());
    dict.insert("LimitLoadToSessionType".into(), "Aqua".into());
    plist::Value::Dictionary(dict)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_for_sh() {
        assert_eq!(shell_quote("plain"), "'plain'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote("$(rm -rf ~); `x`"), "'$(rm -rf ~); `x`'");
    }

    #[test]
    fn script_runs_the_program_with_quoted_arguments() {
        let script = command_script(Path::new("/opt/My Apps/nereus"), &["clean"]);
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(
            script.contains("exec '/opt/My Apps/nereus' 'clean'\n"),
            "{script}"
        );
    }

    #[test]
    fn script_is_valid_sh() {
        let script = command_script(Path::new("/bin/echo"), &["it's", "$HOME"]);
        let out = Command::new("/bin/sh")
            .arg("-c")
            .arg(&script)
            .output()
            .unwrap();
        // `clear` prints terminal escape codes first; the echo output comes last.
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.ends_with("it's $HOME\n"), "{stdout:?}");
    }

    #[test]
    fn login_item_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let dirs = UserDirs::new(tmp.path().to_path_buf()).unwrap();
        assert!(!login_item_enabled(&dirs));
        set_login_item(&dirs, true).unwrap();
        assert!(login_item_enabled(&dirs));

        let value = plist::Value::from_file(login_item_path(&dirs)).unwrap();
        let dict = value.as_dictionary().unwrap();
        assert_eq!(
            dict.get("Label").and_then(plist::Value::as_string),
            Some(LOGIN_LABEL)
        );
        let args = dict
            .get("ProgramArguments")
            .and_then(plist::Value::as_array)
            .unwrap();
        assert_eq!(args[1].as_string(), Some("menubar"));
        assert_eq!(args[2].as_string(), Some("--foreground"));

        set_login_item(&dirs, false).unwrap();
        assert!(!login_item_enabled(&dirs));
        set_login_item(&dirs, false).unwrap();
    }
}
