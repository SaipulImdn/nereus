//! Disk usage analysis.
//!
//! [`analyze`] measures every entry directly inside a directory and finds the
//! largest individual files below it, in a single read-only pass. Entries are
//! walked in parallel. Symlinks are never followed and other volumes are not
//! entered, so analyzing `/` does not wander into external drives.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use nereus_core::par_map;
use nereus_platform::usage::{Usage, allocated, walk};

/// Why an analysis could not start.
#[derive(Debug, thiserror::Error)]
pub enum AnalyzeError {
    /// The path cannot be read.
    #[error("cannot read `{}`", path.display())]
    Unreadable {
        /// The path.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
}

/// One entry directly inside the analyzed directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Full path.
    pub path: PathBuf,
    /// Allocated bytes, including everything below a directory.
    pub size: u64,
    /// Whether the entry is a directory.
    pub is_dir: bool,
    /// Number of files below the entry (1 for a file).
    pub files: u64,
}

/// One large file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LargeFile {
    /// Allocated bytes.
    pub size: u64,
    /// Full path.
    pub path: PathBuf,
}

/// The result of an analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The analyzed directory.
    pub root: PathBuf,
    /// Totals for the whole tree.
    pub total: Usage,
    /// Every entry directly inside `root`, largest first.
    pub entries: Vec<Entry>,
    /// The largest files anywhere below `root`, largest first.
    pub largest_files: Vec<LargeFile>,
}

/// Analyzes `root`, keeping the `top` largest files.
pub fn analyze(root: &Path, top: usize) -> Result<Report, AnalyzeError> {
    let unreadable = |source| AnalyzeError::Unreadable {
        path: root.to_path_buf(),
        source,
    };
    let metadata = fs::symlink_metadata(root).map_err(unreadable)?;
    if !metadata.is_dir() {
        let size = allocated(&metadata);
        return Ok(Report {
            root: root.to_path_buf(),
            total: Usage {
                bytes: size,
                files: 1,
                ..Usage::default()
            },
            entries: Vec::new(),
            largest_files: vec![LargeFile {
                size,
                path: root.to_path_buf(),
            }],
        });
    }

    let children: Vec<PathBuf> = fs::read_dir(root)
        .map_err(unreadable)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();

    let root_device = std::os::unix::fs::MetadataExt::dev(&metadata);
    let measured = par_map(&children, |child| measure(child, root_device, top));

    let mut total = Usage {
        bytes: allocated(&metadata),
        dirs: 1,
        ..Usage::default()
    };
    let mut entries = Vec::with_capacity(measured.len());
    let mut largest = TopN::new(top);
    for (entry, usage, files) in measured.into_iter().flatten() {
        total.add(usage);
        for file in files {
            largest.offer(file);
        }
        entries.push(entry);
    }
    entries.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));

    Ok(Report {
        root: root.to_path_buf(),
        total,
        entries,
        largest_files: largest.into_sorted_vec(),
    })
}

/// Measures one child. Returns `None` for other volumes (mount points).
fn measure(child: &Path, root_device: u64, top: usize) -> Option<(Entry, Usage, Vec<LargeFile>)> {
    let metadata = fs::symlink_metadata(child).ok()?;
    let is_dir = metadata.is_dir();
    if is_dir && std::os::unix::fs::MetadataExt::dev(&metadata) != root_device {
        return None;
    }
    let mut largest = TopN::new(top);
    let usage = walk(child, |path, meta| {
        largest.offer(LargeFile {
            size: allocated(meta),
            path: path.to_path_buf(),
        });
    });
    let entry = Entry {
        path: child.to_path_buf(),
        size: usage.bytes,
        is_dir,
        files: usage.files,
    };
    Some((entry, usage, largest.into_sorted_vec()))
}

/// Keeps the `n` largest files seen, using a min-heap of size `n`.
struct TopN {
    n: usize,
    heap: BinaryHeap<Reverse<LargeFile>>,
}

impl TopN {
    fn new(n: usize) -> Self {
        Self {
            n,
            heap: BinaryHeap::with_capacity(n + 1),
        }
    }

    fn offer(&mut self, file: LargeFile) {
        if self.n == 0 {
            return;
        }
        if self.heap.len() < self.n {
            self.heap.push(Reverse(file));
        } else if self.heap.peek().is_some_and(|smallest| file > smallest.0) {
            self.heap.pop();
            self.heap.push(Reverse(file));
        }
    }

    fn into_sorted_vec(self) -> Vec<LargeFile> {
        // Ascending order of Reverse is descending order of size.
        self.heap
            .into_sorted_vec()
            .into_iter()
            .map(|r| r.0)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1u8; bytes]).unwrap();
    }

    #[test]
    fn ranks_entries_and_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root.join("big/a.bin"), 400_000);
        write(root.join("big/nested/b.bin"), 300_000);
        write(root.join("small/c.bin"), 20_000);
        write(root.join("loose.bin"), 100_000);

        let report = analyze(root, 2).unwrap();
        let names: Vec<_> = report
            .entries
            .iter()
            .map(|e| e.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["big", "loose.bin", "small"]);
        assert!(report.entries[0].is_dir);
        assert_eq!(report.entries[0].files, 2);
        assert_eq!(report.total.files, 4);

        let files: Vec<_> = report
            .largest_files
            .iter()
            .map(|f| f.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(files, ["a.bin", "b.bin"]);
    }

    #[test]
    fn analyzing_a_file_reports_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        write(file.clone(), 5000);
        let report = analyze(&file, 5).unwrap();
        assert_eq!(report.total.files, 1);
        assert!(report.entries.is_empty());
        assert_eq!(report.largest_files.len(), 1);
    }

    #[test]
    fn missing_path_is_an_error() {
        assert!(analyze(Path::new("/nonexistent/nereus"), 5).is_err());
    }

    #[test]
    fn top_n_keeps_largest() {
        let mut top = TopN::new(3);
        for size in [5, 1, 9, 3, 7, 2] {
            top.offer(LargeFile {
                size,
                path: PathBuf::from(size.to_string()),
            });
        }
        let sizes: Vec<_> = top.into_sorted_vec().iter().map(|f| f.size).collect();
        assert_eq!(sizes, [9, 7, 5]);
    }

    #[test]
    fn zero_top_keeps_nothing() {
        let mut top = TopN::new(0);
        top.offer(LargeFile {
            size: 1,
            path: PathBuf::new(),
        });
        assert!(top.into_sorted_vec().is_empty());
    }
}
