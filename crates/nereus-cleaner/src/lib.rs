//! Discovery of caches and logs, sorted by how safe they are to remove.
//!
//! [`scan`] only reads the file system. It returns every candidate together
//! with a [`Category`]; callers build a [`Plan`] from the categories the user
//! wants, show it, ask, and hand it to `nereus_platform::Remover`.
//!
//! Not every cache is equally unimportant, so entries are classified:
//!
//! | Category | Removed by default | Why |
//! |---|---|---|
//! | Logs & crash reports | yes | Only used for troubleshooting |
//! | Updater leftovers | yes | Installers and update downloads already applied |
//! | Browser caches | yes | Pages and images are downloaded again as needed |
//! | App caches | yes | Applications recreate their caches |
//! | Developer caches | **no** | Safe, but builds and installs get slow until rebuilt |
//! | Media & offline content | **no** | May hold downloaded music, video or chat media |
//!
//! Never proposed at all: entries owned by macOS (names starting with
//! `com.apple.` and a list of system services that use other names), entries
//! in the user's `[clean] exclude` setting, and empty entries.

use std::fs;
use std::path::{Path, PathBuf};

use nereus_core::{Plan, PlanItem, par_map};
use nereus_platform::{UserDirs, disk_usage};

/// How safe an entry is to remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    /// Entries in `~/Library/Logs`.
    Logs,
    /// Installer and auto-update leftovers.
    Updaters,
    /// Web browser caches.
    Browsers,
    /// Caches of other applications.
    Apps,
    /// Build, package-manager and toolchain caches.
    Developer,
    /// Caches that may hold downloaded media or offline content.
    Media,
}

impl Category {
    /// Every category, safest first.
    pub const ALL: [Self; 6] = [
        Self::Logs,
        Self::Updaters,
        Self::Browsers,
        Self::Apps,
        Self::Developer,
        Self::Media,
    ];

    /// Categories removed when the user does not ask for more.
    pub const DEFAULT: [Self; 4] = [Self::Logs, Self::Updaters, Self::Browsers, Self::Apps];

    /// Display name, also used as the plan category.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Logs => "Logs & crash reports",
            Self::Updaters => "Updater leftovers",
            Self::Browsers => "Browser caches",
            Self::Apps => "App caches",
            Self::Developer => "Developer caches",
            Self::Media => "Media & offline content",
        }
    }

    /// What removing entries of this category means for the user.
    pub const fn impact(self) -> &'static str {
        match self {
            Self::Logs => "only used for troubleshooting",
            Self::Updaters => "installers and updates that were already applied",
            Self::Browsers => "websites load a little slower the first time",
            Self::Apps => "applications recreate them when needed",
            Self::Developer => "safe, but builds and installs are slower until caches are rebuilt",
            Self::Media => "may contain downloaded music, video or chat media",
        }
    }

    /// Whether the category is removed by default.
    pub fn is_default(self) -> bool {
        Self::DEFAULT.contains(&self)
    }
}

/// One candidate found by [`scan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// How safe it is to remove.
    pub category: Category,
    /// Path and size.
    pub item: PlanItem,
}

/// Everything [`scan`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    /// Candidates, sorted by category and then by size.
    pub found: Vec<Found>,
}

impl Scan {
    /// A plan with the candidates in `categories`.
    pub fn plan(&self, categories: &[Category]) -> Plan {
        let mut plan = Plan::new();
        for found in self
            .found
            .iter()
            .filter(|f| categories.contains(&f.category))
        {
            plan.items.push(found.item.clone());
        }
        plan
    }

    /// Item count and total size per category that has candidates.
    pub fn totals(&self) -> Vec<(Category, usize, u64)> {
        Category::ALL
            .iter()
            .filter_map(|&category| {
                let (count, bytes) = self
                    .found
                    .iter()
                    .filter(|f| f.category == category)
                    .fold((0, 0), |(n, b), f| (n + 1, b + f.item.size));
                (count > 0).then_some((category, count, bytes))
            })
            .collect()
    }

    /// Total size of the candidates in `categories`.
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

/// Names (lowercase, exact or followed by `.`/`-`) of developer caches.
const DEVELOPER: [&str; 38] = [
    "go-build",
    "gopls",
    "goimports",
    "golangci-lint",
    "staticcheck",
    "pip",
    "pip-tools",
    "pypoetry",
    "uv",
    "puccinialin",
    "typescript",
    "yarn",
    "node-gyp",
    "ms-playwright",
    "homebrew",
    "cocoapods",
    "org.carthage.carthagekit",
    "jetbrains",
    "deno",
    "bun",
    "pnpm",
    "electron",
    "electron-builder",
    "sbt",
    "coursier",
    "bazel",
    "composer",
    "ccache",
    "sccache",
    "claude-cli-nodejs",
    "copilot",
    "com.github.copilot",
    "com.microsoft.vscode",
    "com.todesktop.230313mzl4w4u92",
    "dev.zed.zed",
    "com.jetbrains",
    "cargo",
    "rustup",
];

/// Names (lowercase, exact or followed by `.`/`-`) of browser caches.
const BROWSERS: [&str; 12] = [
    "firefox",
    "mozilla",
    "org.mozilla.firefox",
    "google",
    "com.google.chrome",
    "com.brave.browser",
    "com.microsoft.edgemac",
    "company.thebrowser.browser",
    "com.operasoftware.opera",
    "com.vivaldi.vivaldi",
    "chromium",
    "org.chromium.chromium",
];

/// Names (lowercase, exact or followed by `.`/`-`) of caches that may hold
/// media or offline content the user cares about.
const MEDIA: [&str; 16] = [
    "com.spotify.client",
    "spotify",
    "com.tinyspeck.slackmacgap",
    "slack",
    "com.hnc.discord",
    "discord",
    "ru.keepcoder.telegram",
    "net.whatsapp.whatsapp",
    "whatsapp",
    "org.whispersystems.signal-desktop",
    "us.zoom.xos",
    "com.microsoft.teams",
    "com.microsoft.teams2",
    "tidal",
    "com.netflix.netflix",
    "com.plexapp.plexmediaserver",
];

/// Classifies an entry of `~/Library/Caches` (or `~/Library/Logs` when `is_log`).
pub fn classify(name: &str, is_log: bool) -> Category {
    if is_log {
        return Category::Logs;
    }
    let lower = name.to_lowercase();
    // "go-build" matches "go-build" and "go-build.tmp"; "google" matches
    // "google" but not "google-sdks-events".
    let matches = |list: &[&str], separators: &[char]| {
        list.iter().any(|known| {
            lower == *known
                || lower
                    .strip_prefix(known)
                    .is_some_and(|rest| rest.starts_with(separators))
        })
    };
    // Updater leftovers first: "com.spotify.client.installer" is an
    // installer, not Spotify's media cache.
    if lower.ends_with(".shipit")
        || lower.ends_with(".installer")
        || lower.contains("autoupdate")
        || lower.contains("updater")
        || lower.contains("squirrel")
        || lower.contains("crashpad")
    {
        Category::Updaters
    } else if matches(&MEDIA, &['.', '-']) {
        Category::Media
    } else if matches(&DEVELOPER, &['.', '-']) {
        Category::Developer
    } else if matches(&BROWSERS, &['.']) {
        Category::Browsers
    } else {
        Category::Apps
    }
}

/// The directories whose entries `scan` may propose. Pass these to the
/// `SafetyGuard` that executes the plan.
pub fn allowed_roots(dirs: &UserDirs) -> Vec<PathBuf> {
    vec![dirs.caches(), dirs.logs()]
}

/// Finds and classifies the user's caches and logs.
pub fn scan(dirs: &UserDirs, exclude: &[String]) -> Scan {
    let mut candidates: Vec<(PathBuf, Category)> = Vec::new();
    for (root, is_log) in [(dirs.caches(), false), (dirs.logs(), true)] {
        for path in entries(&root, exclude) {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            candidates.push((path, classify(&name, is_log)));
        }
    }

    let sizes = par_map(&candidates, |(path, _)| disk_usage(path).bytes);
    let mut found: Vec<Found> = candidates
        .into_iter()
        .zip(sizes)
        .filter(|(_, size)| *size > 0)
        .map(|((path, category), size)| Found {
            category,
            item: PlanItem {
                path,
                size,
                category: category.label().to_owned(),
            },
        })
        .collect();
    found.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then(b.item.size.cmp(&a.item.size))
            .then_with(|| a.item.path.cmp(&b.item.path))
    });
    Scan { found }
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
    fn classifies_entries() {
        let cases = [
            ("go-build", Category::Developer),
            ("pip", Category::Developer),
            ("com.microsoft.VSCode.ShipIt", Category::Updaters),
            ("com.microsoft.VSCode", Category::Developer),
            ("com.spotify.client", Category::Media),
            ("com.spotify.client.installer", Category::Updaters),
            ("Firefox", Category::Browsers),
            ("Google", Category::Browsers),
            ("com.google.Chrome.helper", Category::Browsers),
            ("com.microsoft.autoupdate2", Category::Updaters),
            ("chrome_crashpad_handler", Category::Updaters),
            ("com.dbx.app", Category::Apps),
            ("google-sdks-events", Category::Apps),
            ("pipeline-app", Category::Apps),
            ("yarnish", Category::Apps),
        ];
        for (name, expected) in cases {
            assert_eq!(classify(name, false), expected, "{name}");
        }
        assert_eq!(classify("com.spotify.client", true), Category::Logs);
    }

    #[test]
    fn developer_and_media_are_not_default() {
        assert!(!Category::Developer.is_default());
        assert!(!Category::Media.is_default());
        assert!(Category::Apps.is_default());
    }

    #[test]
    fn scan_classifies_and_default_plan_keeps_important_caches() {
        let (_tmp, dirs) = home();
        write(dirs.caches().join("com.example.app/data"), 50_000);
        write(dirs.caches().join("go-build/aa/blob"), 80_000);
        write(dirs.caches().join("com.spotify.client/Storage/x"), 90_000);
        write(dirs.caches().join("Firefox/Profiles/c"), 20_000);
        write(dirs.logs().join("SomeApp/app.log"), 5_000);

        let scan = scan(&dirs, &[]);
        let categories: Vec<_> = scan.totals().iter().map(|(c, _, _)| *c).collect();
        assert_eq!(
            categories,
            [
                Category::Logs,
                Category::Browsers,
                Category::Apps,
                Category::Developer,
                Category::Media
            ]
        );

        let plan = scan.plan(&Category::DEFAULT);
        let names: Vec<_> = plan
            .items
            .iter()
            .map(|i| i.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["SomeApp", "Firefox", "com.example.app"]);
        assert!(scan.size_of(&[Category::Developer, Category::Media]) >= 170_000);
        assert_eq!(scan.plan(&Category::ALL).len(), 5);
    }

    #[test]
    fn skips_apple_excluded_and_empty_entries() {
        let (_tmp, dirs) = home();
        write(dirs.caches().join("com.apple.Safari/data"), 10_000);
        write(dirs.caches().join("com.keep.me/data"), 10_000);
        fs::create_dir_all(dirs.caches().join("empty")).unwrap();
        write(dirs.caches().join("com.remove.me/data"), 10_000);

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
        write(dirs.caches().join("com.example.app/data"), 10_000);
        let guard = nereus_platform::SafetyGuard::macos(dirs.home(), allowed_roots(&dirs));
        for item in scan(&dirs, &[]).plan(&Category::ALL).items {
            guard.check(&item.path).unwrap();
        }
        assert!(
            guard.check(&dirs.caches()).is_err(),
            "the Caches folder itself is protected"
        );
    }
}
