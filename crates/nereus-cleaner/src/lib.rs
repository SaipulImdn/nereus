//! Discovery of caches and logs that are *provably* safe to remove.
//!
//! NEREUS does not guess from folder names. An entry is proposed for removal
//! only when its contents prove what it is, and every [`Found`] records that
//! proof in [`Found::evidence`]:
//!
//! | Evidence | Category | Removed by default |
//! |---|---|---|
//! | Every file is a log or crash report (`.log`, `.ips`, `.diag`, …) | Logs & crash reports | yes |
//! | Only Squirrel updater state (`ShipItState.plist`, `ShipIt_*.log`) | Updater leftovers | yes |
//! | Firefox disk cache (`cache2/` with `entries/`) or Chromium disk cache (`Cache/` with `index`) | Web caches (browsers and apps built on Chromium) | yes |
//! | Only Apple's URL cache (`Cache.db`, `fsCachedData`), or a valid `CACHEDIR.TAG` | App caches | yes |
//! | Go build cache (`README` written by the Go toolchain and `trim.txt`), or pip's cache layout | Developer caches | no: opt in |
//! | Anything else | Unrecognized | **never** |
//!
//! [`scan`] only reads the file system. [`Scan::plan`] never includes
//! unrecognized entries, whatever categories it is given. Entries owned by
//! macOS and entries in the user's `[clean] exclude` setting are not even
//! listed.

use std::fs;
use std::path::{Path, PathBuf};

use nereus_core::{Plan, PlanItem, par_map};
use nereus_platform::{UserDirs, disk_usage, walk};

/// What an entry is, as far as its contents prove.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    /// Only log and crash report files.
    Logs,
    /// Only state of updates that were already applied.
    Updaters,
    /// A Firefox or Chromium disk cache, also inside apps built on them.
    Browsers,
    /// Apple's URL cache, or a directory marked with `CACHEDIR.TAG`.
    Apps,
    /// Build and package caches of developer tools.
    Developer,
    /// No proof that it holds only cache data. Never removed.
    Unrecognized,
}

impl Category {
    /// Every category, safest first.
    pub const ALL: [Self; 6] = [
        Self::Logs,
        Self::Updaters,
        Self::Browsers,
        Self::Apps,
        Self::Developer,
        Self::Unrecognized,
    ];

    /// Categories removed when the user does not ask for more.
    pub const DEFAULT: [Self; 4] = [Self::Logs, Self::Updaters, Self::Browsers, Self::Apps];

    /// Every category that can be removed at all.
    pub const REMOVABLE: [Self; 5] = [
        Self::Logs,
        Self::Updaters,
        Self::Browsers,
        Self::Apps,
        Self::Developer,
    ];

    /// Display name, also used as the plan category.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Logs => "Logs & crash reports",
            Self::Updaters => "Updater leftovers",
            Self::Browsers => "Web caches",
            Self::Apps => "App caches",
            Self::Developer => "Developer caches",
            Self::Unrecognized => "Unrecognized",
        }
    }

    /// What removing entries of this category means for the user.
    pub const fn impact(self) -> &'static str {
        match self {
            Self::Logs => "only used for troubleshooting",
            Self::Updaters => "state of updates that were already applied",
            Self::Browsers => "web pages and images load from the network again the first time",
            Self::Apps => "the app downloads the data again when needed",
            Self::Developer => "safe, but builds and installs are slower until caches are rebuilt",
            Self::Unrecognized => "never removed: no proof that it holds only cache data",
        }
    }

    /// Whether the category is removed by default.
    pub fn is_default(self) -> bool {
        Self::DEFAULT.contains(&self)
    }
}

/// One entry found by [`scan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// What the entry is.
    pub category: Category,
    /// The proof behind `category`, for example "Apple URL cache: only Cache.db and fsCachedData".
    pub evidence: &'static str,
    /// Path and size.
    pub item: PlanItem,
}

/// Everything [`scan`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    /// Entries, sorted by category and then by size.
    pub found: Vec<Found>,
}

impl Scan {
    /// A plan with the entries in `categories`. Unrecognized entries are
    /// never included.
    pub fn plan(&self, categories: &[Category]) -> Plan {
        let mut plan = Plan::new();
        for found in self
            .found
            .iter()
            .filter(|f| f.category != Category::Unrecognized && categories.contains(&f.category))
        {
            plan.items.push(found.item.clone());
        }
        plan
    }

    /// Entries in `category`.
    pub fn in_category(&self, category: Category) -> impl Iterator<Item = &Found> {
        self.found.iter().filter(move |f| f.category == category)
    }

    /// Item count and total size per category that has entries.
    pub fn totals(&self) -> Vec<(Category, usize, u64)> {
        Category::ALL
            .iter()
            .filter_map(|&category| {
                let (count, bytes) = self
                    .in_category(category)
                    .fold((0, 0), |(n, b), f| (n + 1, b + f.item.size));
                (count > 0).then_some((category, count, bytes))
            })
            .collect()
    }

    /// Total size of the entries in `categories`.
    pub fn size_of(&self, categories: &[Category]) -> u64 {
        self.found
            .iter()
            .filter(|f| categories.contains(&f.category))
            .map(|f| f.item.size)
            .sum()
    }
}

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

/// Finds caches and logs and records what each one provably is.
pub fn scan(dirs: &UserDirs, exclude: &[String]) -> Scan {
    let mut roots: Vec<(PathBuf, bool)> = Vec::new();
    for (root, is_log) in [(dirs.caches(), false), (dirs.logs(), true)] {
        roots.extend(
            entries(&root, exclude)
                .into_iter()
                .map(|path| (path, is_log)),
        );
    }
    let mut found: Vec<Found> = par_map(&roots, |(path, is_log)| recognize(path, *is_log))
        .into_iter()
        .flatten()
        .filter(|found| found.item.size > 0)
        .collect();
    found.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then(b.item.size.cmp(&a.item.size))
            .then_with(|| a.item.path.cmp(&b.item.path))
    });
    Scan { found }
}

fn found(path: PathBuf, size: u64, category: Category, evidence: &'static str) -> Found {
    Found {
        category,
        evidence,
        item: PlanItem {
            path,
            size,
            category: category.label().to_owned(),
        },
    }
}

const NO_PROOF: &str = "no cache marker found";

/// Classifies one top-level entry, possibly splitting it into a removable
/// part (such as a browser's disk cache) and an unrecognized remainder.
fn recognize(path: &Path, is_log: bool) -> Vec<Found> {
    if is_log {
        let (size, all_logs) = log_files_only(path);
        return vec![if all_logs {
            found(
                path.to_path_buf(),
                size,
                Category::Logs,
                "only log and crash report files",
            )
        } else {
            found(
                path.to_path_buf(),
                size,
                Category::Unrecognized,
                "contains files that are not logs",
            )
        }];
    }

    let size = || disk_usage(path).bytes;
    if !path.is_dir() || path.is_symlink() {
        return vec![found(
            path.to_path_buf(),
            size(),
            Category::Unrecognized,
            NO_PROOF,
        )];
    }
    if has_cachedir_tag(path) {
        return vec![found(
            path.to_path_buf(),
            size(),
            Category::Apps,
            "marked as a cache with CACHEDIR.TAG",
        )];
    }
    if is_go_build_cache(path) {
        return vec![found(
            path.to_path_buf(),
            size(),
            Category::Developer,
            "Go build cache: README and trim.txt written by the Go toolchain",
        )];
    }
    if is_pip_cache(path) {
        return vec![found(
            path.to_path_buf(),
            size(),
            Category::Developer,
            "pip cache: only http, http-v2, wheels and selfcheck",
        )];
    }
    if only_children(
        path,
        &[
            "Cache.db",
            "Cache.db-shm",
            "Cache.db-wal",
            "Cache.db-journal",
            "fsCachedData",
        ],
    ) && path.join("Cache.db").is_file()
    {
        return vec![found(
            path.to_path_buf(),
            size(),
            Category::Apps,
            "Apple URL cache: only Cache.db and fsCachedData",
        )];
    }
    if only_children(
        path,
        &[
            "ShipItState.plist",
            "ShipIt_stderr.log",
            "ShipIt_stdout.log",
        ],
    ) && path.join("ShipItState.plist").is_file()
    {
        return vec![found(
            path.to_path_buf(),
            size(),
            Category::Updaters,
            "Squirrel updater state (ShipIt) only",
        )];
    }

    // Browser disk caches may sit a few levels down, next to other data.
    let mut results = Vec::new();
    let mut cached = 0;
    for (cache, evidence) in browser_caches(path) {
        let bytes = disk_usage(&cache).bytes;
        cached += bytes;
        results.push(found(cache, bytes, Category::Browsers, evidence));
    }
    let rest = size().saturating_sub(cached);
    let evidence = if results.is_empty() {
        NO_PROOF
    } else {
        "the rest of the folder, next to the browser cache"
    };
    results.push(found(
        path.to_path_buf(),
        rest,
        Category::Unrecognized,
        evidence,
    ));
    results
}

/// Size of `path`, and whether every file in it is a log or crash report.
fn log_files_only(path: &Path) -> (u64, bool) {
    let mut all_logs = true;
    let usage = walk(path, |file, metadata| {
        if !metadata.is_file() || !is_log_file(file) {
            all_logs = false;
        }
    });
    (usage.bytes, all_logs && usage.errors == 0)
}

/// `app.log`, `app.log.1`, `app.log.old`, crash and diagnostic reports.
fn is_log_file(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    const EXTENSIONS: [&str; 7] = [
        ".log", ".ips", ".crash", ".diag", ".spin", ".hang", ".panic",
    ];
    EXTENSIONS.iter().any(|ext| name.ends_with(ext)) || name.contains(".log.")
}

/// Whether `dir` has children and every child name is in `allowed`.
fn only_children(dir: &Path, allowed: &[&str]) -> bool {
    let Ok(read) = fs::read_dir(dir) else {
        return false;
    };
    let mut any = false;
    for entry in read {
        let Ok(entry) = entry else {
            return false;
        };
        let name = entry.file_name();
        if !allowed.iter().any(|a| name.to_str() == Some(a)) {
            return false;
        }
        any = true;
    }
    any
}

/// A `CACHEDIR.TAG` with the standard signature (<https://bford.info/cachedir/>).
fn has_cachedir_tag(dir: &Path) -> bool {
    const SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";
    fs::read(dir.join("CACHEDIR.TAG")).is_ok_and(|tag| tag.starts_with(SIGNATURE))
}

/// The layout the Go toolchain writes (also used by tools built on it, such
/// as staticcheck): a README with a fixed first sentence, and `trim.txt`.
fn is_go_build_cache(dir: &Path) -> bool {
    const README: &str = "This directory holds cached build artifacts from ";
    dir.join("trim.txt").is_file()
        && fs::read_to_string(dir.join("README")).is_ok_and(|readme| readme.starts_with(README))
}

/// pip's cache directory: named `pip`, holding only pip's own subfolders.
fn is_pip_cache(dir: &Path) -> bool {
    dir.file_name().is_some_and(|n| n == "pip")
        && only_children(
            dir,
            &["http", "http-v2", "wheels", "selfcheck", "selfcheck.json"],
        )
}

/// Firefox (`cache2` with `entries/`) and Chromium (`Cache`/`Code Cache`
/// with an `index` file or `Cache_Data/`) disk caches up to four levels
/// below `root`.
fn browser_caches(root: &Path) -> Vec<(PathBuf, &'static str)> {
    let mut caches = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.filter_map(Result::ok) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_dir() {
                continue;
            }
            let path = entry.path();
            let name = entry.file_name();
            if name == "cache2" && path.join("entries").is_dir() {
                caches.push((path, "Firefox disk cache: cache2 with entries"));
            } else if (name == "Cache" || name == "Code Cache")
                && (path.join("index").is_file() || path.join("Cache_Data").is_dir())
            {
                caches.push((path, "Chromium disk cache: Cache with index"));
            } else if depth < 4 {
                stack.push((path, depth + 1));
            }
        }
    }
    caches
}

/// Entries directly inside `root` that may be listed.
fn entries(root: &Path, exclude: &[String]) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(root) else {
        return Vec::new();
    };
    read.filter_map(Result::ok)
        .filter(|entry| !is_skipped(&entry.file_name().to_string_lossy(), exclude))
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
        fs::write(path, vec![b'x'; bytes]).unwrap();
    }

    fn write_text(path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn category_of(scan: &Scan, name: &str) -> Vec<Category> {
        scan.found
            .iter()
            .filter(|f| f.item.path.ends_with(name))
            .map(|f| f.category)
            .collect()
    }

    #[test]
    fn apple_url_cache_needs_its_exact_layout() {
        let (_tmp, dirs) = home();
        write(dirs.caches().join("com.example.app/Cache.db"), 20_000);
        write(
            dirs.caches().join("com.example.app/fsCachedData/A1B2"),
            20_000,
        );
        write(dirs.caches().join("com.mixed.app/Cache.db"), 20_000);
        write(dirs.caches().join("com.mixed.app/managed-settings"), 20_000);
        let scan = scan(&dirs, &[]);
        assert_eq!(category_of(&scan, "com.example.app"), [Category::Apps]);
        assert_eq!(
            category_of(&scan, "com.mixed.app"),
            [Category::Unrecognized]
        );
    }

    #[test]
    fn go_build_cache_needs_the_toolchain_readme_and_trim() {
        let (_tmp, dirs) = home();
        let go = dirs.caches().join("go-build");
        write_text(
            go.join("README"),
            "This directory holds cached build artifacts from the Go build system.\n",
        );
        write(go.join("trim.txt"), 10);
        write(go.join("00/abc-d"), 50_000);
        let fake = dirs.caches().join("go-build-ish");
        write_text(fake.join("README"), "My important notes\n");
        write(fake.join("trim.txt"), 10);
        let scan = scan(&dirs, &[]);
        assert_eq!(category_of(&scan, "go-build"), [Category::Developer]);
        assert_eq!(category_of(&scan, "go-build-ish"), [Category::Unrecognized]);
    }

    #[test]
    fn cachedir_tag_needs_the_signature() {
        let (_tmp, dirs) = home();
        write_text(
            dirs.caches().join("tagged/CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55\n",
        );
        write(dirs.caches().join("tagged/blob"), 10_000);
        write_text(dirs.caches().join("forged/CACHEDIR.TAG"), "trust me\n");
        write(dirs.caches().join("forged/blob"), 10_000);
        let scan = scan(&dirs, &[]);
        assert_eq!(category_of(&scan, "tagged"), [Category::Apps]);
        assert_eq!(category_of(&scan, "forged"), [Category::Unrecognized]);
    }

    #[test]
    fn firefox_only_its_disk_cache_is_removable() {
        let (_tmp, dirs) = home();
        let profile = dirs.caches().join("Firefox/Profiles/abc.default-release");
        write(profile.join("cache2/entries/0A1B"), 100_000);
        write(profile.join("cache2/index"), 1_000);
        write(profile.join("ads-client.sqlite"), 30_000);
        let scan = scan(&dirs, &[]);
        let plan = scan.plan(&Category::REMOVABLE);
        assert_eq!(plan.items.len(), 1);
        assert!(plan.items[0].path.ends_with("abc.default-release/cache2"));
        assert_eq!(
            category_of(&scan, "Firefox"),
            [Category::Unrecognized],
            "the rest of Firefox's folder is kept"
        );
    }

    #[test]
    fn chromium_cache_with_index() {
        let (_tmp, dirs) = home();
        write(
            dirs.caches()
                .join("Google/Chrome/Default/Cache/Cache_Data/index"),
            50_000,
        );
        write(
            dirs.caches().join("Google/Chrome/Default/Cache/index"),
            1_000,
        );
        write(dirs.caches().join("Other/Cache/notes.txt"), 1_000);
        let scan = scan(&dirs, &[]);
        assert_eq!(category_of(&scan, "Default/Cache"), [Category::Browsers]);
        assert_eq!(category_of(&scan, "Other"), [Category::Unrecognized]);
    }

    #[test]
    fn logs_must_be_only_log_files() {
        let (_tmp, dirs) = home();
        write(dirs.logs().join("VPN/agent.log"), 10_000);
        write(dirs.logs().join("VPN/agent.log.old"), 10_000);
        write(dirs.logs().join("DiagnosticReports/App-2026.ips"), 10_000);
        write(dirs.logs().join("Mixed/run.log"), 10_000);
        write(dirs.logs().join("Mixed/settings.plist"), 10_000);
        let scan = scan(&dirs, &[]);
        assert_eq!(category_of(&scan, "VPN"), [Category::Logs]);
        assert_eq!(category_of(&scan, "DiagnosticReports"), [Category::Logs]);
        assert_eq!(category_of(&scan, "Mixed"), [Category::Unrecognized]);
    }

    #[test]
    fn shipit_and_pip_layouts() {
        let (_tmp, dirs) = home();
        write(
            dirs.caches().join("com.example.ShipIt/ShipItState.plist"),
            5_000,
        );
        write(
            dirs.caches().join("com.example.ShipIt/ShipIt_stderr.log"),
            5_000,
        );
        write(dirs.caches().join("pip/http-v2/a"), 5_000);
        write(dirs.caches().join("pip/wheels/b"), 5_000);
        let scan = scan(&dirs, &[]);
        assert_eq!(
            category_of(&scan, "com.example.ShipIt"),
            [Category::Updaters]
        );
        assert_eq!(category_of(&scan, "pip"), [Category::Developer]);
    }

    #[test]
    fn unknown_names_are_never_planned() {
        let (_tmp, dirs) = home();
        write(dirs.caches().join("copilot/managed-settings"), 10_000);
        write(dirs.caches().join("com.spotify.client/Storage/x"), 10_000);
        let scan = scan(&dirs, &[]);
        assert_eq!(scan.found.len(), 2);
        assert!(
            scan.found
                .iter()
                .all(|f| f.category == Category::Unrecognized)
        );
        assert!(
            scan.plan(&Category::ALL).is_empty(),
            "even when asked for every category"
        );
    }

    #[test]
    fn developer_caches_are_not_default() {
        assert!(!Category::Developer.is_default());
        assert!(!Category::REMOVABLE.contains(&Category::Unrecognized));
    }

    #[test]
    fn skips_apple_excluded_and_empty_entries() {
        let (_tmp, dirs) = home();
        write(dirs.caches().join("com.apple.Safari/Cache.db"), 10_000);
        write(dirs.caches().join("com.keep.me/Cache.db"), 10_000);
        fs::create_dir_all(dirs.caches().join("empty")).unwrap();
        write(dirs.caches().join("com.remove.me/Cache.db"), 10_000);
        let scan = scan(&dirs, &["com.keep.me".to_owned()]);
        assert_eq!(scan.found.len(), 1, "{scan:?}");
        assert!(scan.found[0].item.path.ends_with("com.remove.me"));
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
    fn missing_directories_yield_empty_scan() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = UserDirs::new(dir.path().to_path_buf()).unwrap();
        assert!(scan(&dirs, &[]).found.is_empty());
    }

    #[test]
    fn plan_items_pass_the_default_guard() {
        let (_tmp, dirs) = home();
        write(dirs.caches().join("com.example.app/Cache.db"), 10_000);
        write(
            dirs.caches().join("Firefox/Profiles/p/cache2/entries/x"),
            10_000,
        );
        let guard = nereus_platform::SafetyGuard::macos(dirs.home(), allowed_roots(&dirs));
        let plan = scan(&dirs, &[]).plan(&Category::REMOVABLE);
        assert_eq!(plan.len(), 2);
        for item in plan.items {
            guard.check(&item.path).unwrap();
        }
    }
}
