//! Well-known per-user macOS directories.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The current user's macOS directories, derived from the home directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDirs {
    home: PathBuf,
}

impl UserDirs {
    /// Uses `home` as the home directory. Returns `None` if it is not absolute.
    pub fn new(home: impl Into<PathBuf>) -> Option<Self> {
        let home = home.into();
        home.is_absolute().then_some(Self { home })
    }

    /// Reads the home directory from a `HOME` value.
    pub fn from_home_var(home: Option<&OsStr>) -> Option<Self> {
        Self::new(PathBuf::from(home?))
    }

    /// `~`
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// `~/Library`
    pub fn library(&self) -> PathBuf {
        self.home.join("Library")
    }

    /// `~/Library/Caches`
    pub fn caches(&self) -> PathBuf {
        self.library().join("Caches")
    }

    /// `~/Library/Logs`
    pub fn logs(&self) -> PathBuf {
        self.library().join("Logs")
    }

    /// `~/.Trash`
    pub fn trash(&self) -> PathBuf {
        self.home.join(".Trash")
    }

    /// `~/Applications`
    pub fn applications(&self) -> PathBuf {
        self.home.join("Applications")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_absolute_home() {
        assert!(UserDirs::new("relative").is_none());
        assert!(UserDirs::from_home_var(None).is_none());
    }

    #[test]
    fn derives_library_paths() {
        let dirs = UserDirs::new("/Users/me").unwrap();
        assert_eq!(dirs.caches(), PathBuf::from("/Users/me/Library/Caches"));
        assert_eq!(dirs.logs(), PathBuf::from("/Users/me/Library/Logs"));
        assert_eq!(dirs.trash(), PathBuf::from("/Users/me/.Trash"));
    }
}
