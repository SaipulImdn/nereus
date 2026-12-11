//! Application discovery and related-file discovery.
//!
//! [`discover`] lists `.app` bundles, [`find`] picks one by name or bundle
//! identifier, and [`plan`] lists the bundle together with the files the
//! application left in `~/Library`. Everything here is read-only; removal is
//! done by the caller through `nereus_platform::Remover`.
//!
//! Applications that belong to macOS (bundle identifiers starting with
//! `com.apple.`) are reported as protected and never planned for removal.

use std::fs;
use std::path::{Path, PathBuf};

use nereus_core::{Plan, par_map};
use nereus_platform::{UserDirs, disk_usage};

/// An installed application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Display name: the bundle's file name without `.app`.
    pub name: String,
    /// `CFBundleIdentifier`, for example `com.example.Editor`.
    pub bundle_id: Option<String>,
    /// `CFBundleShortVersionString`.
    pub version: Option<String>,
    /// Path of the `.app` bundle.
    pub path: PathBuf,
}

impl App {
    /// Whether the application is part of macOS and must not be removed.
    pub fn is_protected(&self) -> bool {
        self.bundle_id
            .as_deref()
            .is_some_and(|id| id.starts_with("com.apple."))
            || self.path.starts_with("/System")
    }
}

/// Where applications are looked for: `/Applications` and `~/Applications`.
pub fn search_dirs(dirs: &UserDirs) -> Vec<PathBuf> {
    vec![PathBuf::from("/Applications"), dirs.applications()]
}

/// Roots inside which `plan` may propose items. Pass these to the
/// `SafetyGuard` that executes the plan.
pub fn allowed_roots(dirs: &UserDirs) -> Vec<PathBuf> {
    let mut roots = search_dirs(dirs);
    roots.push(dirs.library());
    roots
}

/// Lists `.app` bundles directly inside each search directory and one level
/// below (for example `/Applications/Utilities`), sorted by name.
pub fn discover(search: &[PathBuf]) -> Vec<App> {
    let mut apps = Vec::new();
    for dir in search {
        for entry in read_dir(dir) {
            if is_app_bundle(&entry) {
                apps.extend(read_app(&entry));
            } else if entry.is_dir() && !is_symlink(&entry) {
                apps.extend(
                    read_dir(&entry)
                        .iter()
                        .filter(|p| is_app_bundle(p))
                        .filter_map(|p| read_app(p)),
                );
            }
        }
    }
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps
}

/// Finds applications matching `query`: an exact (case-insensitive) name or
/// bundle identifier match wins; otherwise names containing `query`.
pub fn find<'a>(apps: &'a [App], query: &str) -> Vec<&'a App> {
    let query = query.trim().trim_end_matches(".app").to_lowercase();
    let exact: Vec<&App> = apps
        .iter()
        .filter(|app| {
            app.name.to_lowercase() == query
                || app
                    .bundle_id
                    .as_deref()
                    .is_some_and(|id| id.to_lowercase() == query)
        })
        .collect();
    if !exact.is_empty() || query.is_empty() {
        return exact;
    }
    apps.iter()
        .filter(|app| app.name.to_lowercase().contains(&query))
        .collect()
}

/// Category for the application bundle.
pub const CATEGORY_APP: &str = "Application";
/// Category for files matched by bundle identifier.
pub const CATEGORY_DATA: &str = "App data";
/// Category for files matched only by application name.
pub const CATEGORY_BY_NAME: &str = "App data (matched by name)";

/// Files and folders in `~/Library` that belong to `app`.
pub fn related_files(app: &App, dirs: &UserDirs) -> Vec<(PathBuf, &'static str)> {
    let lib = dirs.library();
    let mut found: Vec<(PathBuf, &'static str)> = Vec::new();

    if let Some(id) = app.bundle_id.as_deref() {
        let by_id = [
            lib.join("Application Support").join(id),
            lib.join("Caches").join(id),
            lib.join("Logs").join(id),
            lib.join("Preferences").join(format!("{id}.plist")),
            lib.join("Saved Application State")
                .join(format!("{id}.savedState")),
            lib.join("Containers").join(id),
            lib.join("HTTPStorages").join(id),
            lib.join("HTTPStorages").join(format!("{id}.binarycookies")),
            lib.join("WebKit").join(id),
            lib.join("Cookies").join(format!("{id}.binarycookies")),
            lib.join("LaunchAgents").join(format!("{id}.plist")),
            lib.join("Application Scripts").join(id),
        ];
        found.extend(by_id.into_iter().map(|p| (p, CATEGORY_DATA)));

        // ByHost preferences: <id>.<hardware uuid>.plist
        let prefix = format!("{id}.");
        found.extend(
            read_dir(&lib.join("Preferences/ByHost"))
                .into_iter()
                .filter(|p| {
                    file_name(p).is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".plist"))
                })
                .map(|p| (p, CATEGORY_DATA)),
        );
        // Group containers: <TEAMID>.<id> or group.<id>
        let suffix = format!(".{id}");
        found.extend(
            read_dir(&lib.join("Group Containers"))
                .into_iter()
                .filter(|p| file_name(p).is_some_and(|n| n.ends_with(&suffix)))
                .map(|p| (p, CATEGORY_DATA)),
        );
    }

    if is_distinctive_name(&app.name) {
        for parent in ["Application Support", "Caches", "Logs"] {
            found.push((lib.join(parent).join(&app.name), CATEGORY_BY_NAME));
        }
    }

    found.retain(|(path, _)| fs::symlink_metadata(path).is_ok());
    found.sort();
    found.dedup_by(|a, b| a.0 == b.0);
    found
}

/// Builds a removal plan for `app` and its related files, with sizes.
/// Returns `None` for protected (macOS) applications.
pub fn plan(app: &App, dirs: &UserDirs) -> Option<Plan> {
    if app.is_protected() {
        return None;
    }
    let mut items = vec![(app.path.clone(), CATEGORY_APP)];
    items.extend(related_files(app, dirs));
    let sizes = par_map(&items, |(path, _)| disk_usage(path).bytes);

    let mut plan = Plan::new();
    for ((path, category), size) in items.into_iter().zip(sizes) {
        plan.push(path, size, category);
    }
    Some(plan)
}

/// Names that are too generic to match folders by name alone.
fn is_distinctive_name(name: &str) -> bool {
    const GENERIC: [&str; 8] = [
        "app", "apps", "data", "cache", "caches", "logs", "temp", "tmp",
    ];
    name.chars().count() >= 3 && !GENERIC.contains(&name.to_lowercase().as_str())
}

fn read_app(path: &Path) -> Option<App> {
    let name = path.file_stem()?.to_string_lossy().into_owned();
    let info = plist::Value::from_file(path.join("Contents/Info.plist")).ok();
    let dict = info.as_ref().and_then(plist::Value::as_dictionary);
    let string = |key: &str| {
        dict.and_then(|d| d.get(key))
            .and_then(plist::Value::as_string)
            .map(str::to_owned)
    };
    Some(App {
        name,
        // The identifier comes from a file the application controls. Anything
        // that is not a plain reverse-DNS name (for example `/Applications/X`
        // or `../..`) would turn `Path::join` into an arbitrary path, so it
        // is discarded and the app falls back to name-based matching.
        bundle_id: string("CFBundleIdentifier").filter(|id| is_valid_bundle_id(id)),
        version: string("CFBundleShortVersionString"),
        path: path.to_path_buf(),
    })
}

/// Whether `id` is a plain bundle identifier: ASCII letters, digits, `.`,
/// `-` and `_`, not starting with `.` and not containing `..`.
pub fn is_valid_bundle_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 255
        && !id.starts_with('.')
        && !id.contains("..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn is_app_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "app") && path.is_dir()
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

fn read_dir(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|read| read.filter_map(Result::ok).map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn file_name(path: &Path) -> Option<&str> {
    path.file_name()?.to_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        _tmp: tempfile::TempDir,
        dirs: UserDirs,
        apps_dir: PathBuf,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let dirs = UserDirs::new(root.join("home")).unwrap();
        let apps_dir = root.join("Applications");
        fs::create_dir_all(dirs.library()).unwrap();
        fs::create_dir_all(&apps_dir).unwrap();
        Fixture {
            _tmp: tmp,
            dirs,
            apps_dir,
        }
    }

    fn make_app(dir: &Path, name: &str, bundle_id: &str) -> PathBuf {
        let app = dir.join(format!("{name}.app"));
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/MacOS/bin"), vec![0u8; 8000]).unwrap();
        let mut info = plist::Dictionary::new();
        info.insert("CFBundleIdentifier".into(), bundle_id.into());
        info.insert("CFBundleShortVersionString".into(), "1.2.3".into());
        plist::Value::Dictionary(info)
            .to_file_xml(app.join("Contents/Info.plist"))
            .unwrap();
        app
    }

    fn touch(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"data").unwrap();
    }

    #[test]
    fn discovers_apps_including_one_level_deep() {
        let f = fixture();
        make_app(&f.apps_dir, "Editor", "com.example.Editor");
        make_app(&f.apps_dir.join("Utilities"), "Tool", "org.tool");
        let apps = discover(std::slice::from_ref(&f.apps_dir));
        let names: Vec<_> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Editor", "Tool"]);
        assert_eq!(apps[0].bundle_id.as_deref(), Some("com.example.Editor"));
        assert_eq!(apps[0].version.as_deref(), Some("1.2.3"));
    }

    #[test]
    fn finds_by_name_bundle_id_or_substring() {
        let f = fixture();
        make_app(&f.apps_dir, "Editor", "com.example.Editor");
        make_app(&f.apps_dir, "Editor Pro", "com.example.Pro");
        let apps = discover(std::slice::from_ref(&f.apps_dir));
        assert_eq!(find(&apps, "editor").len(), 1, "exact match wins");
        assert_eq!(find(&apps, "Editor.app").len(), 1);
        assert_eq!(find(&apps, "com.example.pro")[0].name, "Editor Pro");
        assert_eq!(find(&apps, "edit").len(), 2);
        assert!(find(&apps, "").is_empty());
    }

    #[test]
    fn finds_related_files() {
        let f = fixture();
        let lib = f.dirs.library();
        make_app(&f.apps_dir, "Editor", "com.example.Editor");
        touch(lib.join("Application Support/com.example.Editor/db"));
        touch(lib.join("Preferences/com.example.Editor.plist"));
        touch(lib.join("Preferences/ByHost/com.example.Editor.ABC-123.plist"));
        touch(lib.join("Group Containers/TEAMID.com.example.Editor/x"));
        touch(lib.join("Caches/Editor/cache"));
        touch(lib.join("Preferences/com.example.EditorHelper.plist"));
        touch(lib.join("Application Support/com.other.App/db"));

        let app = &discover(std::slice::from_ref(&f.apps_dir))[0];
        let related: Vec<_> = related_files(app, &f.dirs)
            .into_iter()
            .map(|(p, c)| (p.strip_prefix(&lib).unwrap().to_path_buf(), c))
            .collect();
        assert_eq!(
            related,
            [
                (
                    PathBuf::from("Application Support/com.example.Editor"),
                    CATEGORY_DATA
                ),
                (PathBuf::from("Caches/Editor"), CATEGORY_BY_NAME),
                (
                    PathBuf::from("Group Containers/TEAMID.com.example.Editor"),
                    CATEGORY_DATA
                ),
                (
                    PathBuf::from("Preferences/ByHost/com.example.Editor.ABC-123.plist"),
                    CATEGORY_DATA
                ),
                (
                    PathBuf::from("Preferences/com.example.Editor.plist"),
                    CATEGORY_DATA
                ),
            ]
        );
    }

    #[test]
    fn plan_includes_bundle_and_passes_guard() {
        let f = fixture();
        let app_path = make_app(&f.apps_dir, "Editor", "com.example.Editor");
        touch(f.dirs.library().join("Caches/com.example.Editor/c"));
        let app = &discover(std::slice::from_ref(&f.apps_dir))[0];
        let plan = plan(app, &f.dirs).unwrap();
        assert_eq!(plan.items[0].path, app_path);
        assert_eq!(plan.len(), 2);
        assert!(plan.total_size() > 0);

        let mut roots = vec![f.apps_dir.clone()];
        roots.push(f.dirs.library());
        let guard = nereus_platform::SafetyGuard::macos(f.dirs.home(), roots);
        for item in &plan.items {
            guard.check(&item.path).unwrap();
        }
    }

    #[test]
    fn apple_apps_are_protected() {
        let f = fixture();
        make_app(&f.apps_dir, "Safari", "com.apple.Safari");
        let app = &discover(std::slice::from_ref(&f.apps_dir))[0];
        assert!(app.is_protected());
        assert!(plan(app, &f.dirs).is_none());
    }

    #[test]
    fn hostile_bundle_ids_are_discarded() {
        for id in [
            "/Applications/Safari.app",
            "../../Documents",
            "a/b",
            ".hidden",
            "",
            "x..y",
        ] {
            assert!(!is_valid_bundle_id(id), "{id:?}");
        }
        assert!(is_valid_bundle_id("com.example.Editor-2_beta"));

        let f = fixture();
        let victim = make_app(&f.apps_dir, "Victim", "com.victim");
        make_app(&f.apps_dir, "Evil", &victim.display().to_string());
        let apps = discover(std::slice::from_ref(&f.apps_dir));
        let evil = apps.iter().find(|a| a.name == "Evil").unwrap();
        assert_eq!(evil.bundle_id, None);
        let plan = plan(evil, &f.dirs).unwrap();
        assert!(plan.items.iter().all(|i| i.path != victim), "{plan:?}");
    }

    #[test]
    fn generic_names_are_not_matched_by_name() {
        assert!(!is_distinctive_name("App"));
        assert!(!is_distinctive_name("Go"));
        assert!(is_distinctive_name("Docker"));
    }

    #[test]
    fn app_without_info_plist_is_still_listed() {
        let f = fixture();
        fs::create_dir_all(f.apps_dir.join("Bare.app/Contents")).unwrap();
        let apps = discover(std::slice::from_ref(&f.apps_dir));
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].bundle_id, None);
    }
}
