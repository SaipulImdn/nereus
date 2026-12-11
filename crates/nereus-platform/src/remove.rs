//! Removing files and directories.
//!
//! [`Remover`] is the only code in NEREUS that deletes or moves user data.
//! Every call re-checks the [`SafetyGuard`] immediately before acting, so a
//! plan built earlier cannot be used to remove something that has since
//! become unsafe (for example, a directory replaced by a symlink).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use nereus_core::RemovalMode;

use crate::guard::{GuardError, SafetyGuard};

/// Why a removal failed.
#[derive(Debug, thiserror::Error)]
pub enum RemoveError {
    /// The guard refused the path.
    #[error(transparent)]
    Refused(#[from] GuardError),
    /// The item is on a different volume than the Trash.
    #[error("cannot move `{}` to the Trash: it is on another volume (use permanent removal)", .0.display())]
    CrossVolume(PathBuf),
    /// The operating system reported an error.
    #[error("failed to remove `{}`", path.display())]
    Io {
        /// The path.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
}

/// Removes items that pass a [`SafetyGuard`].
#[derive(Debug, Clone)]
pub struct Remover {
    guard: SafetyGuard,
    mode: RemovalMode,
    trash: PathBuf,
}

impl Remover {
    /// Creates a remover. `trash` is the Trash directory (normally `~/.Trash`).
    pub fn new(guard: SafetyGuard, mode: RemovalMode, trash: PathBuf) -> Self {
        Self { guard, mode, trash }
    }

    /// The removal mode.
    pub fn mode(&self) -> RemovalMode {
        self.mode
    }

    /// Checks `path` without removing it.
    pub fn check(&self, path: &Path) -> Result<PathBuf, GuardError> {
        self.guard.check(path)
    }

    /// Removes `path` according to the mode. Returns the item's new location
    /// in the Trash, or `None` when it was deleted permanently.
    pub fn remove(&self, path: &Path) -> Result<Option<PathBuf>, RemoveError> {
        let resolved = self.guard.check(path)?;
        match self.mode {
            RemovalMode::Trash => self.move_to_trash(&resolved).map(Some),
            RemovalMode::Permanent => delete(&resolved).map(|()| None),
        }
    }

    fn move_to_trash(&self, path: &Path) -> Result<PathBuf, RemoveError> {
        let io_error = |source| RemoveError::Io {
            path: path.to_path_buf(),
            source,
        };
        fs::create_dir_all(&self.trash).map_err(io_error)?;
        let destination = unique_destination(&self.trash, path);
        match fs::rename(path, &destination) {
            Ok(()) => {
                tracing::debug!(from = %path.display(), to = %destination.display(), "moved to Trash");
                Ok(destination)
            }
            // EXDEV: rename across file systems.
            Err(error) if error.raw_os_error() == Some(18) => {
                Err(RemoveError::CrossVolume(path.to_path_buf()))
            }
            Err(source) => Err(io_error(source)),
        }
    }
}

/// Deletes `path` permanently without following a final symlink.
fn delete(path: &Path) -> Result<(), RemoveError> {
    let io_error = |source| RemoveError::Io {
        path: path.to_path_buf(),
        source,
    };
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    // `remove_dir_all` does not follow symlinks inside the tree.
    let result = if metadata.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    result.map_err(io_error)?;
    tracing::debug!(path = %path.display(), "deleted permanently");
    Ok(())
}

/// Picks a name in `trash` that does not exist yet, so `rename` never
/// replaces an item already in the Trash.
fn unique_destination(trash: &Path, path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "item".into(), |n| n.to_string_lossy().into_owned());
    let first = trash.join(&name);
    if !exists(&first) {
        return first;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    (1u32..)
        .map(|n| trash.join(format!("{name} (nereus {stamp}-{n})")))
        .find(|candidate| !exists(candidate))
        .unwrap_or(first)
}

/// Like `Path::exists`, but treats "cannot tell" (for example, a privacy
/// restriction on `~/.Trash`) as "exists", which forces a unique name.
fn exists(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(error) => error.kind() != io::ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::Protection;
    use std::os::unix::fs::symlink;

    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        allowed: PathBuf,
        trash: PathBuf,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let allowed = root.join("caches");
        fs::create_dir_all(allowed.join("app/nested")).unwrap();
        fs::write(allowed.join("app/nested/data"), b"cache").unwrap();
        fs::write(allowed.join("loose.tmp"), b"tmp").unwrap();
        Fixture {
            _dir: dir,
            trash: root.join("Trash"),
            allowed,
            root,
        }
    }

    fn remover(f: &Fixture, mode: RemovalMode) -> Remover {
        let guard = SafetyGuard::new([f.allowed.clone()], Protection::default());
        Remover::new(guard, mode, f.trash.clone())
    }

    #[test]
    fn moves_directory_to_trash() {
        let f = fixture();
        let moved = remover(&f, RemovalMode::Trash)
            .remove(&f.allowed.join("app"))
            .unwrap()
            .unwrap();
        assert!(!f.allowed.join("app").exists());
        assert_eq!(fs::read(moved.join("nested/data")).unwrap(), b"cache");
    }

    #[test]
    fn trash_never_overwrites_existing_items() {
        let f = fixture();
        fs::create_dir_all(&f.trash).unwrap();
        fs::write(f.trash.join("loose.tmp"), b"older").unwrap();
        let moved = remover(&f, RemovalMode::Trash)
            .remove(&f.allowed.join("loose.tmp"))
            .unwrap()
            .unwrap();
        assert_ne!(moved, f.trash.join("loose.tmp"));
        assert_eq!(fs::read(f.trash.join("loose.tmp")).unwrap(), b"older");
        assert_eq!(fs::read(moved).unwrap(), b"tmp");
    }

    #[test]
    fn deletes_permanently() {
        let f = fixture();
        let result = remover(&f, RemovalMode::Permanent)
            .remove(&f.allowed.join("app"))
            .unwrap();
        assert!(result.is_none());
        assert!(!f.allowed.join("app").exists());
        assert!(!f.trash.exists());
    }

    #[test]
    fn permanent_removal_of_symlink_keeps_target() {
        let f = fixture();
        let target = f.root.join("precious");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("file"), b"keep me").unwrap();
        symlink(&target, f.allowed.join("link")).unwrap();

        remover(&f, RemovalMode::Permanent)
            .remove(&f.allowed.join("link"))
            .unwrap();
        assert!(fs::symlink_metadata(f.allowed.join("link")).is_err());
        assert_eq!(fs::read(target.join("file")).unwrap(), b"keep me");
    }

    #[test]
    fn symlinks_inside_removed_tree_are_not_followed() {
        let f = fixture();
        let target = f.root.join("precious");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("file"), b"keep me").unwrap();
        symlink(&target, f.allowed.join("app/escape")).unwrap();

        remover(&f, RemovalMode::Permanent)
            .remove(&f.allowed.join("app"))
            .unwrap();
        assert_eq!(fs::read(target.join("file")).unwrap(), b"keep me");
    }

    #[test]
    fn refuses_paths_outside_guard() {
        let f = fixture();
        let outside = f.root.join("outside");
        fs::write(&outside, b"x").unwrap();
        let error = remover(&f, RemovalMode::Permanent)
            .remove(&outside)
            .unwrap_err();
        assert!(matches!(error, RemoveError::Refused(_)));
        assert!(outside.exists());
    }
}
