//! Path protection.
//!
//! [`SafetyGuard`] is the single gate every removal passes through. A path is
//! accepted only if, after resolving symlinks in its parent directories:
//!
//! 1. it is absolute and contains no `..` components,
//! 2. it exists (a dangling symlink counts: the link itself is removed),
//! 3. it lies strictly inside one of the guard's allowed roots, never equal to
//!    a root, and
//! 4. it is not, does not contain, and is not inside a protected location.
//!
//! Resolving the parent defeats symlink tricks such as
//! `~/Library/Caches/evil -> /System`: the parent resolves to the real
//! directory, and the final component is never followed, so removing a
//! symlink removes only the link.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Why a path was refused.
#[derive(Debug, thiserror::Error)]
pub enum GuardError {
    /// The path is relative or contains `..`.
    #[error("refusing `{}`: path must be absolute and normalized", .0.display())]
    NotNormalized(PathBuf),
    /// The path does not exist or its parent cannot be resolved.
    #[error("refusing `{}`: path cannot be resolved", path.display())]
    Unresolvable {
        /// The path.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// The path is not strictly inside any allowed root.
    #[error("refusing `{}`: outside the locations this command may change", .0.display())]
    OutsideAllowedRoots(PathBuf),
    /// The path is, contains, or is inside a protected location.
    #[error("refusing `{}`: protected location `{}`", path.display(), protected.display())]
    Protected {
        /// The path.
        path: PathBuf,
        /// The protected location it conflicts with.
        protected: PathBuf,
    },
}

/// Locations that are never removed.
#[derive(Debug, Clone, Default)]
pub struct Protection {
    /// Nothing at or below these paths may be removed.
    pub trees: Vec<PathBuf>,
    /// These exact paths may not be removed (but their contents may, if allowed).
    pub exact: Vec<PathBuf>,
}

impl Protection {
    /// The default macOS protection list for the user with home directory `home`.
    pub fn macos(home: &Path) -> Self {
        let system_trees = [
            "/System",
            "/bin",
            "/sbin",
            "/usr",
            "/Library",
            "/cores",
            "/dev",
            "/opt",
            "/private/etc",
            "/private/var/db",
            "/private/var/root",
            "/private/var/log",
            "/private/var/vm",
            "/Volumes",
        ];
        let user_trees = [
            "Library/Keychains",
            "Library/Mail",
            "Library/Messages",
            "Library/Mobile Documents",
            "Library/CloudStorage",
            "Library/Photos",
            "Library/Accounts",
            ".ssh",
            ".gnupg",
        ];
        let system_exact = ["/", "/Applications", "/Users", "/private", "/var", "/tmp"];
        let user_exact = [
            "",
            "Library",
            "Library/Caches",
            "Library/Logs",
            "Library/Application Support",
            "Library/Preferences",
            "Library/Containers",
            "Library/Group Containers",
            "Library/Developer",
            "Applications",
            "Desktop",
            "Documents",
            "Downloads",
            "Movies",
            "Music",
            "Pictures",
            "Public",
            ".Trash",
        ];

        let mut trees: Vec<PathBuf> = system_trees.iter().map(PathBuf::from).collect();
        trees.extend(user_trees.iter().map(|p| home.join(p)));
        let mut exact: Vec<PathBuf> = system_exact.iter().map(PathBuf::from).collect();
        exact.extend(user_exact.iter().map(|p| home.join(p)));
        Self { trees, exact }
    }
}

/// Decides whether a path may be removed.
#[derive(Debug, Clone)]
pub struct SafetyGuard {
    allowed_roots: Vec<PathBuf>,
    protection: Protection,
}

impl SafetyGuard {
    /// Creates a guard that allows paths strictly inside `allowed_roots`,
    /// minus everything in `protection`.
    ///
    /// Roots and protected paths are canonicalized when they exist, so they
    /// compare correctly with resolved paths (`/tmp` is `/private/tmp` on
    /// macOS). Roots that do not exist are dropped: nothing inside them can
    /// be removed anyway.
    pub fn new(allowed_roots: impl IntoIterator<Item = PathBuf>, protection: Protection) -> Self {
        let allowed_roots = allowed_roots
            .into_iter()
            .filter_map(|root| fs::canonicalize(root).ok())
            .collect();
        let canonical = |paths: Vec<PathBuf>| -> Vec<PathBuf> {
            let mut out = Vec::with_capacity(paths.len() * 2);
            for path in paths {
                if let Ok(resolved) = fs::canonicalize(&path)
                    && resolved != path
                {
                    out.push(resolved);
                }
                out.push(path);
            }
            out
        };
        Self {
            allowed_roots,
            protection: Protection {
                trees: canonical(protection.trees),
                exact: canonical(protection.exact),
            },
        }
    }

    /// A guard with the default macOS protection list.
    pub fn macos(home: &Path, allowed_roots: impl IntoIterator<Item = PathBuf>) -> Self {
        Self::new(allowed_roots, Protection::macos(home))
    }

    /// The canonical allowed roots.
    pub fn allowed_roots(&self) -> &[PathBuf] {
        &self.allowed_roots
    }

    /// Checks `path` and returns its resolved form, which callers must use
    /// for the actual operation.
    pub fn check(&self, path: &Path) -> Result<PathBuf, GuardError> {
        let resolved = resolve(path)?;

        let inside_allowed = self
            .allowed_roots
            .iter()
            .any(|root| resolved.starts_with(root) && resolved != *root);
        if !inside_allowed {
            return Err(GuardError::OutsideAllowedRoots(resolved));
        }

        let protected = |p: &PathBuf| -> GuardError {
            GuardError::Protected {
                path: resolved.clone(),
                protected: p.clone(),
            }
        };
        for tree in &self.protection.trees {
            if resolved.starts_with(tree) || tree.starts_with(&resolved) {
                return Err(protected(tree));
            }
        }
        for exact in &self.protection.exact {
            if exact.starts_with(&resolved) {
                return Err(protected(exact));
            }
        }
        Ok(resolved)
    }
}

/// Resolves symlinks in the parent of `path`, keeping the final component as is.
fn resolve(path: &Path) -> Result<PathBuf, GuardError> {
    let normalized = path.is_absolute()
        && path
            .components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(GuardError::NotNormalized(path.to_path_buf()));
    };
    if !normalized {
        return Err(GuardError::NotNormalized(path.to_path_buf()));
    }

    let unresolvable = |source| GuardError::Unresolvable {
        path: path.to_path_buf(),
        source,
    };
    let parent = fs::canonicalize(parent).map_err(unresolvable)?;
    let resolved = parent.join(name);
    // The item itself must exist; `symlink_metadata` does not follow links.
    fs::symlink_metadata(&resolved).map_err(unresolvable)?;
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        allowed: PathBuf,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let allowed = root.join("allowed");
        fs::create_dir_all(allowed.join("cache/sub")).unwrap();
        fs::create_dir_all(root.join("outside")).unwrap();
        fs::create_dir_all(allowed.join("keep/inner")).unwrap();
        fs::write(allowed.join("file.bin"), b"x").unwrap();
        Fixture {
            _dir: dir,
            root,
            allowed,
        }
    }

    fn guard(f: &Fixture) -> SafetyGuard {
        SafetyGuard::new(
            [f.allowed.clone()],
            Protection {
                trees: vec![f.allowed.join("keep")],
                exact: vec![f.allowed.join("cache")],
            },
        )
    }

    #[test]
    fn accepts_paths_inside_allowed_root() {
        let f = fixture();
        let g = guard(&f);
        assert_eq!(
            g.check(&f.allowed.join("file.bin")).unwrap(),
            f.allowed.join("file.bin")
        );
        assert!(g.check(&f.allowed.join("cache/sub")).is_ok());
    }

    #[test]
    fn refuses_allowed_root_itself() {
        let f = fixture();
        assert!(matches!(
            guard(&f).check(&f.allowed),
            Err(GuardError::OutsideAllowedRoots(_))
        ));
    }

    #[test]
    fn refuses_paths_outside_allowed_roots() {
        let f = fixture();
        assert!(matches!(
            guard(&f).check(&f.root.join("outside")),
            Err(GuardError::OutsideAllowedRoots(_))
        ));
    }

    #[test]
    fn refuses_relative_and_dotdot_paths() {
        let f = fixture();
        let g = guard(&f);
        assert!(matches!(
            g.check(Path::new("allowed/file.bin")),
            Err(GuardError::NotNormalized(_))
        ));
        let sneaky = f.allowed.join("cache/../../outside");
        assert!(matches!(
            g.check(&sneaky),
            Err(GuardError::NotNormalized(_))
        ));
    }

    #[test]
    fn refuses_missing_paths() {
        let f = fixture();
        assert!(matches!(
            guard(&f).check(&f.allowed.join("missing")),
            Err(GuardError::Unresolvable { .. })
        ));
    }

    #[test]
    fn refuses_protected_trees_and_exact_paths() {
        let f = fixture();
        let g = guard(&f);
        assert!(matches!(
            g.check(&f.allowed.join("keep")),
            Err(GuardError::Protected { .. })
        ));
        assert!(matches!(
            g.check(&f.allowed.join("keep/inner")),
            Err(GuardError::Protected { .. })
        ));
        assert!(matches!(
            g.check(&f.allowed.join("cache")),
            Err(GuardError::Protected { .. })
        ));
    }

    #[test]
    fn refuses_ancestors_of_protected_paths() {
        let f = fixture();
        let g = SafetyGuard::new(
            [f.root.clone()],
            Protection {
                trees: vec![],
                exact: vec![f.allowed.join("cache")],
            },
        );
        assert!(matches!(
            g.check(&f.allowed),
            Err(GuardError::Protected { .. })
        ));
    }

    #[test]
    fn symlinked_parent_is_resolved_before_checking() {
        let f = fixture();
        // allowed/link -> ../outside, so allowed/link/x really lives outside.
        symlink(f.root.join("outside"), f.allowed.join("link")).unwrap();
        fs::write(f.root.join("outside/x"), b"x").unwrap();
        assert!(matches!(
            guard(&f).check(&f.allowed.join("link/x")),
            Err(GuardError::OutsideAllowedRoots(_))
        ));
    }

    #[test]
    fn symlink_itself_is_accepted_but_not_followed() {
        let f = fixture();
        symlink(f.root.join("outside"), f.allowed.join("link")).unwrap();
        let resolved = guard(&f).check(&f.allowed.join("link")).unwrap();
        assert_eq!(resolved, f.allowed.join("link"));
    }

    #[test]
    fn macos_protection_covers_system_and_personal_folders() {
        let home = Path::new("/Users/me");
        let p = Protection::macos(home);
        assert!(p.trees.contains(&PathBuf::from("/System")));
        assert!(p.trees.contains(&home.join("Library/Keychains")));
        assert!(p.exact.contains(&home.join("Documents")));
        assert!(p.exact.contains(&home.to_path_buf()));
    }
}
