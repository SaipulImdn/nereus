//! Discovery of caches and logs that are safe to remove.
//!
//! [`scan`] only reads the file system and returns a [`Plan`]. Nothing is
//! removed here: the caller shows the plan, asks the user, and hands the
//! items to `nereus_platform::Remover`.
//!
//! What is proposed:
//!
//! - **User caches**: each entry directly inside `~/Library/Caches`.
//!   Applications recreate their caches as needed.
//! - **User logs**: each entry directly inside `~/Library/Logs`.
//!
//! What is never proposed:
//!
//! - entries owned by macOS itself (names starting with `com.apple.` and a
//!   list of system services that use other names), whose caches are managed
//!   by the system and some of which are protected by privacy controls,
//! - entries listed in the user's `[clean] exclude` setting,
//! - empty entries.

use std::fs;
use std::path::{Path, PathBuf};

use nereus_core::{Plan, par_map};
use nereus_platform::{UserDirs, disk_usage};

/// Category label for cache entries.
pub const CATEGORY_CACHES: &str = "User caches";
/// Category label for log entries.
pub const CATEGORY_LOGS: &str = "User logs";

/// Entry names that are never proposed, in addition to `com.apple.*`.
///
/// These belong to macOS system services that do not use the `com.apple.`
/// prefix. Their data is managed by the system and some of it is protected
/// by privacy controls.
const ALWAYS_SKIPPED: [&str; 16] = [
    ".DS_Store",
    "AddressBook",
    "Animoji",
    "askpermissiond",
    "CloudKit",
    "FamilyCircle",
    "familycircled",
    "GameKit",
    "GeoServices",
    "Maps",
    "Metadata",
    "PassKit",
    "SiriTTS",
    "storeassetd",
    "TemporaryItems",
    "WebKit",
];

/// The directories whose entries `scan` may propose. Pass these to the
/// `SafetyGuard` that executes the plan.
pub fn allowed_roots(dirs: &UserDirs) -> Vec<PathBuf> {
    vec![dirs.caches(), dirs.logs()]
}

/// Builds a cleanup plan for the user's caches and logs.
pub fn scan(dirs: &UserDirs, exclude: &[String]) -> Plan {
    let mut candidates = Vec::new();
    for (root, category) in [
        (dirs.caches(), CATEGORY_CACHES),
        (dirs.logs(), CATEGORY_LOGS),
    ] {
        candidates.extend(
            entries(&root, exclude)
                .into_iter()
                .map(|path| (path, category)),
        );
    }

    let sizes = par_map(&candidates, |(path, _)| disk_usage(path).bytes);
    let mut plan = Plan::new();
    for ((path, category), size) in candidates.into_iter().zip(sizes) {
        if size > 0 {
            plan.push(path, size, category);
        }
    }
    plan.sort();
    plan
}

/// Entries directly inside `root` that may be proposed.
fn entries(root: &Path, exclude: &[String]) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(root) else {
        return Vec::new();
    };
    read.filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            !is_skipped(&name, exclude)
        })
        .map(|entry| entry.path())
        .collect()
}

/// Whether an entry name is never proposed.
pub fn is_skipped(name: &str, exclude: &[String]) -> bool {
    name.starts_with("com.apple.")
        // Apple Photos and other system components write `*.aapbz` logs.
        || name.ends_with(".aapbz")
        || ALWAYS_SKIPPED.contains(&name)
        || exclude.iter().any(|excluded| excluded == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> (tempfile::TempDir, UserDirs) {
        let dir = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(dir.path()).unwrap();
        let dirs = UserDirs::new(home).unwrap();
        fs::create_dir_all(dirs.caches()).unwrap();
        fs::create_dir_all(dirs.logs()).unwrap();
        (dir, dirs)
    }

    fn write(path: PathBuf, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1u8; bytes]).unwrap();
    }

    #[test]
    fn proposes_cache_and_log_entries() {
        let (_tmp, dirs) = home();
        write(dirs.caches().join("com.example.app/data"), 50_000);
        write(dirs.caches().join("org.other/blob"), 10_000);
        write(dirs.logs().join("SomeApp/app.log"), 5_000);

        let plan = scan(&dirs, &[]);
        let names: Vec<_> = plan
            .items
            .iter()
            .map(|i| {
                (
                    i.category.as_str(),
                    i.path.file_name().unwrap().to_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            names,
            [
                (CATEGORY_CACHES, "com.example.app"),
                (CATEGORY_CACHES, "org.other"),
                (CATEGORY_LOGS, "SomeApp"),
            ]
        );
        assert!(plan.total_size() >= 65_000);
    }

    #[test]
    fn skips_apple_excluded_and_empty_entries() {
        let (_tmp, dirs) = home();
        write(dirs.caches().join("com.apple.Safari/data"), 10_000);
        write(dirs.caches().join("com.keep.me/data"), 10_000);
        fs::create_dir_all(dirs.caches().join("empty")).unwrap();
        write(dirs.caches().join("com.remove.me/data"), 10_000);

        let plan = scan(&dirs, &["com.keep.me".to_owned()]);
        assert_eq!(plan.len(), 1, "{plan:?}");
        assert!(plan.items[0].path.ends_with("com.remove.me"));
    }

    #[test]
    fn skips_system_services_without_apple_prefix() {
        for name in [
            "GeoServices",
            "PassKit",
            "PhotosUpgrade.aapbz",
            "com.apple.x",
        ] {
            assert!(is_skipped(name, &[]), "{name}");
        }
        assert!(!is_skipped("com.spotify.client", &[]));
    }

    #[test]
    fn missing_directories_yield_empty_plan() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = UserDirs::new(dir.path().to_path_buf()).unwrap();
        assert!(scan(&dirs, &[]).is_empty());
    }

    #[test]
    fn plan_items_pass_the_default_guard() {
        let (_tmp, dirs) = home();
        write(dirs.caches().join("com.example.app/data"), 10_000);
        let guard = nereus_platform::SafetyGuard::macos(dirs.home(), allowed_roots(&dirs));
        for item in scan(&dirs, &[]).items {
            guard.check(&item.path).unwrap();
        }
        assert!(
            guard.check(&dirs.caches()).is_err(),
            "the Caches folder itself is protected"
        );
    }
}
