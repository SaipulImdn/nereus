//! Disk usage measurement.
//!
//! Sizes are allocated blocks (like `du`), not apparent file lengths, so
//! sparse files and APFS compression are reported realistically. Walks never
//! follow symlinks, never cross into another volume, and count hard-linked
//! files once.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Totals gathered by a walk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Allocated bytes.
    pub bytes: u64,
    /// Number of files and symlinks.
    pub files: u64,
    /// Number of directories, including the root when it is one.
    pub dirs: u64,
    /// Entries that could not be read (usually permission denied).
    pub errors: u64,
}

impl Usage {
    /// Adds another usage to this one.
    pub fn add(&mut self, other: Usage) {
        self.bytes += other.bytes;
        self.files += other.files;
        self.dirs += other.dirs;
        self.errors += other.errors;
    }
}

/// Allocated size of an entry, from its metadata.
pub fn allocated(metadata: &Metadata) -> u64 {
    metadata.blocks().saturating_mul(512)
}

/// Walks `root` and calls `visit` for every file and symlink with its path and
/// metadata. Returns totals for the whole tree.
pub fn walk(root: &Path, mut visit: impl FnMut(&Path, &Metadata)) -> Usage {
    let mut usage = Usage::default();
    let Ok(root_meta) = fs::symlink_metadata(root) else {
        usage.errors += 1;
        return usage;
    };
    let device = root_meta.dev();
    let mut seen_inodes = HashSet::new();
    let mut stack: Vec<(PathBuf, Metadata)> = vec![(root.to_path_buf(), root_meta)];

    while let Some((path, metadata)) = stack.pop() {
        if metadata.is_dir() {
            usage.dirs += 1;
            usage.bytes += allocated(&metadata);
            let Ok(entries) = fs::read_dir(&path) else {
                usage.errors += 1;
                continue;
            };
            for entry in entries {
                let Ok(entry) = entry else {
                    usage.errors += 1;
                    continue;
                };
                let child = entry.path();
                match fs::symlink_metadata(&child) {
                    // Do not descend into other volumes (mount points).
                    Ok(meta) if meta.is_dir() && meta.dev() != device => {}
                    Ok(meta) => stack.push((child, meta)),
                    Err(_) => usage.errors += 1,
                }
            }
        } else {
            if metadata.nlink() > 1 && !seen_inodes.insert((metadata.dev(), metadata.ino())) {
                continue;
            }
            usage.files += 1;
            usage.bytes += allocated(&metadata);
            visit(&path, &metadata);
        }
    }
    usage
}

/// Total disk usage of `path`.
pub fn disk_usage(path: &Path) -> Usage {
    walk(path, |_, _| {})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn counts_files_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("a/b")).unwrap();
        fs::write(dir.path().join("a/one"), vec![0u8; 10_000]).unwrap();
        fs::write(dir.path().join("a/b/two"), vec![0u8; 20_000]).unwrap();

        let usage = disk_usage(dir.path());
        assert_eq!(usage.files, 2);
        assert_eq!(usage.dirs, 3);
        assert!(usage.bytes >= 30_000, "{usage:?}");
        assert_eq!(usage.errors, 0);
    }

    #[test]
    fn does_not_follow_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("big");
        fs::create_dir(&big).unwrap();
        fs::write(big.join("data"), vec![0u8; 100_000]).unwrap();
        let measured = dir.path().join("measured");
        fs::create_dir(&measured).unwrap();
        symlink(&big, measured.join("link")).unwrap();

        let usage = disk_usage(&measured);
        assert_eq!(usage.files, 1, "the symlink itself counts as one entry");
        assert!(usage.bytes < 100_000, "{usage:?}");
    }

    #[test]
    fn counts_hard_links_once() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a"), vec![0u8; 50_000]).unwrap();
        fs::hard_link(dir.path().join("a"), dir.path().join("b")).unwrap();
        let usage = disk_usage(dir.path());
        assert_eq!(usage.files, 1);
    }

    #[test]
    fn missing_root_is_an_error_not_a_panic() {
        let usage = disk_usage(Path::new("/nonexistent/nereus/path"));
        assert_eq!(usage.errors, 1);
        assert_eq!(usage.bytes, 0);
    }

    #[test]
    fn visit_sees_every_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("x"), b"1").unwrap();
        fs::write(dir.path().join("y"), b"2").unwrap();
        let mut names = Vec::new();
        walk(dir.path(), |path, _| {
            names.push(path.file_name().unwrap().to_owned())
        });
        names.sort();
        assert_eq!(names, ["x", "y"]);
    }
}
