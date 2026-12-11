//! Locating the `nereus` executable and managing the login item.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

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
    // Restart after a crash, but not after Quit (which exits successfully).
    let mut keep_alive = plist::Dictionary::new();
    keep_alive.insert("SuccessfulExit".into(), false.into());
    dict.insert("KeepAlive".into(), plist::Value::Dictionary(keep_alive));
    // Wait at least this many seconds between restarts.
    dict.insert("ThrottleInterval".into(), 30.into());
    dict.insert("ProcessType".into(), "Interactive".into());
    dict.insert("LimitLoadToSessionType".into(), "Aqua".into());
    plist::Value::Dictionary(dict)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(
            dict.get("RunAtLoad").and_then(plist::Value::as_boolean),
            Some(true)
        );
        let keep_alive = dict
            .get("KeepAlive")
            .and_then(plist::Value::as_dictionary)
            .unwrap();
        assert_eq!(
            keep_alive
                .get("SuccessfulExit")
                .and_then(plist::Value::as_boolean),
            Some(false),
            "Quit must not trigger a restart"
        );

        set_login_item(&dirs, false).unwrap();
        assert!(!login_item_enabled(&dirs));
        set_login_item(&dirs, false).unwrap();
    }
}
