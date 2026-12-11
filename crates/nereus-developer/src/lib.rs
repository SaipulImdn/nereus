//! Developer environment cleanup.
//!
//! Two kinds of cleanup are supported:
//!
//! - **Path cleanup** for caches and build output that tools recreate on
//!   demand: Rust `target` directories, npm/Yarn/pnpm/Bun caches, the Go
//!   build cache and Xcode DerivedData. These become a [`Plan`] that the
//!   caller executes through `nereus_platform::Remover`.
//! - **Tool cleanup** for Docker and Homebrew, whose data must be cleaned by
//!   the tools themselves. These become [`ToolAction`]s: a fixed program and
//!   argument list (never a shell string), plus an optional read-only
//!   preview command.
//!
//! Everything in this crate is read-only.

use std::fs;
use std::path::{Path, PathBuf};

use nereus_core::{Plan, par_map};
use nereus_platform::{UserDirs, disk_usage, tool};

/// A supported developer ecosystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ecosystem {
    /// Rust `target` directories.
    Rust,
    /// npm, Yarn, pnpm and Bun caches.
    Node,
    /// The Go build cache.
    Go,
    /// Xcode DerivedData.
    Xcode,
    /// Docker images, containers, networks and build cache.
    Docker,
    /// Homebrew downloads and old versions.
    Homebrew,
}

impl Ecosystem {
    /// Every ecosystem, in display order.
    pub const ALL: [Self; 6] = [
        Self::Rust,
        Self::Node,
        Self::Go,
        Self::Xcode,
        Self::Docker,
        Self::Homebrew,
    ];

    /// Display name, also used as the plan category.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rust => "Rust build artifacts",
            Self::Node => "Node.js package caches",
            Self::Go => "Go build cache",
            Self::Xcode => "Xcode DerivedData",
            Self::Docker => "Docker",
            Self::Homebrew => "Homebrew",
        }
    }
}

/// Options for [`scan`].
#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Directories searched for Rust projects.
    pub project_roots: Vec<PathBuf>,
    /// Maximum directory depth searched below each project root.
    pub max_depth: usize,
}

/// A cleanup performed by an external tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolAction {
    /// Which ecosystem this belongs to.
    pub ecosystem: Ecosystem,
    /// What the action does, in one sentence.
    pub description: &'static str,
    /// Absolute path of the program.
    pub program: PathBuf,
    /// Arguments for the cleanup.
    pub args: &'static [&'static str],
    /// Read-only command that shows what would be cleaned, if the tool has one.
    pub preview_args: Option<&'static [&'static str]>,
}

impl ToolAction {
    /// The command line, for display.
    pub fn command_line(&self) -> String {
        let name = self.program.file_name().map_or_else(
            || self.program.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        std::iter::once(name)
            .chain(self.args.iter().map(|a| (*a).to_owned()))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Result of a developer scan.
#[derive(Debug, Clone, Default)]
pub struct Scan {
    /// Paths proposed for removal.
    pub plan: Plan,
    /// Directories inside which `plan` items live. Pass these to the
    /// `SafetyGuard` that executes the plan.
    pub allowed_roots: Vec<PathBuf>,
    /// Cleanups performed by external tools.
    pub tools: Vec<ToolAction>,
    /// Ecosystems whose tool is not installed.
    pub missing_tools: Vec<Ecosystem>,
}

/// Scans the requested ecosystems.
pub fn scan(ecosystems: &[Ecosystem], dirs: &UserDirs, options: &ScanOptions) -> Scan {
    let mut out = Scan::default();
    let mut candidates: Vec<(PathBuf, Ecosystem)> = Vec::new();

    for &eco in ecosystems {
        match eco {
            Ecosystem::Rust => {
                for root in &options.project_roots {
                    out.allowed_roots.push(root.clone());
                    candidates.extend(
                        rust_targets(root, options.max_depth)
                            .into_iter()
                            .map(|p| (p, eco)),
                    );
                }
            }
            Ecosystem::Node => {
                for (cache, root) in node_caches(dirs) {
                    out.allowed_roots.push(root);
                    candidates.push((cache, eco));
                }
            }
            Ecosystem::Go => {
                let gocache = tool::find("go")
                    .and_then(|go| tool::stdout(&go, &["env", "GOCACHE"]))
                    .map(PathBuf::from)
                    .unwrap_or_else(|| dirs.caches().join("go-build"));
                // Only a cache inside the home directory is ever proposed.
                if let Some(parent) = gocache.parent()
                    && gocache.starts_with(dirs.home())
                    && is_go_build_cache(&gocache)
                {
                    out.allowed_roots.push(parent.to_path_buf());
                    candidates.push((gocache, eco));
                }
            }
            Ecosystem::Xcode => {
                let derived = dirs.library().join("Developer/Xcode/DerivedData");
                out.allowed_roots.push(derived.clone());
                candidates.extend(children(&derived).into_iter().map(|p| (p, eco)));
            }
            Ecosystem::Docker => match tool::find("docker") {
                Some(program) => out.tools.push(ToolAction {
                    ecosystem: eco,
                    description: "Remove stopped containers, unused networks, dangling images and build cache (volumes are kept)",
                    program,
                    args: &["system", "prune", "--force"],
                    preview_args: Some(&["system", "df"]),
                }),
                None => out.missing_tools.push(eco),
            },
            Ecosystem::Homebrew => match tool::find("brew") {
                Some(program) => out.tools.push(ToolAction {
                    ecosystem: eco,
                    description: "Remove old versions and stale downloads",
                    program,
                    args: &["cleanup"],
                    preview_args: Some(&["cleanup", "--dry-run"]),
                }),
                None => out.missing_tools.push(eco),
            },
        }
    }

    let sizes = par_map(&candidates, |(path, _)| disk_usage(path).bytes);
    for ((path, eco), size) in candidates.into_iter().zip(sizes) {
        if size > 0 {
            out.plan.push(path, size, eco.label());
        }
    }
    out.plan.sort();
    out.allowed_roots.sort();
    out.allowed_roots.dedup();
    out
}

/// Finds Rust `target` directories below `root`.
///
/// A directory qualifies only if its parent has a `Cargo.toml` and it
/// contains the `CACHEDIR.TAG` file Cargo writes, so a folder that merely
/// happens to be called `target` is never proposed.
pub fn rust_targets(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let target = dir.join("target");
        if dir.join("Cargo.toml").is_file()
            && target.join("CACHEDIR.TAG").is_file()
            && !is_symlink(&target)
        {
            found.push(target);
        }
        if depth >= max_depth {
            continue;
        }
        for child in children(&dir) {
            let Some(name) = child.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let skip = name.starts_with('.')
                || matches!(name, "target" | "node_modules" | "Library" | "Applications");
            if !skip && child.is_dir() && !is_symlink(&child) {
                stack.push((child, depth + 1));
            }
        }
    }
    found.sort();
    found
}

/// Whether `dir` is a Go build cache. Go writes a `trim.txt` and a `README`
/// that starts with a fixed sentence into every build cache, so a
/// misconfigured `GOCACHE` pointing at a project folder is never proposed.
pub fn is_go_build_cache(dir: &Path) -> bool {
    dir.is_dir()
        && !is_symlink(dir)
        && dir.join("trim.txt").is_file()
        && fs::read_to_string(dir.join("README")).is_ok_and(|text| {
            text.starts_with(
                "This directory holds cached build artifacts from the Go build system.",
            )
        })
}

/// Existing Node.js package caches, each with the directory that contains it.
fn node_caches(dirs: &UserDirs) -> Vec<(PathBuf, PathBuf)> {
    let home = dirs.home();
    let caches = dirs.caches();
    let candidates = [
        (home.join(".npm/_cacache"), home.join(".npm")),
        (caches.join("Yarn"), caches.clone()),
        (
            dirs.library().join("pnpm/store"),
            dirs.library().join("pnpm"),
        ),
        (home.join(".bun/install/cache"), home.join(".bun/install")),
    ];
    candidates
        .into_iter()
        .filter(|(cache, _)| cache.is_dir() && !is_symlink(cache))
        .collect()
}

fn children(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|read| read.filter_map(Result::ok).map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1u8; bytes]).unwrap();
    }

    fn cargo_project(dir: &Path) {
        write(dir.join("Cargo.toml"), 10);
        write(dir.join("target/CACHEDIR.TAG"), 10);
        write(dir.join("target/debug/big"), 50_000);
    }

    #[test]
    fn finds_only_real_cargo_targets() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        cargo_project(&root.join("a"));
        cargo_project(&root.join("nested/deep/b"));
        write(root.join("not-rust/target/file"), 10);
        write(root.join("no-tag/Cargo.toml"), 10);
        write(root.join("no-tag/target/file"), 10);
        cargo_project(&root.join(".hidden/c"));

        let found = rust_targets(root, 6);
        assert_eq!(
            found,
            [root.join("a/target"), root.join("nested/deep/b/target")]
        );
    }

    #[test]
    fn respects_max_depth() {
        let tmp = tempfile::tempdir().unwrap();
        cargo_project(&tmp.path().join("one/two/three"));
        assert!(rust_targets(tmp.path(), 2).is_empty());
        assert_eq!(rust_targets(tmp.path(), 3).len(), 1);
    }

    #[test]
    fn scan_builds_guarded_plan_for_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(tmp.path()).unwrap();
        let dirs = UserDirs::new(home.clone()).unwrap();
        cargo_project(&home.join("code/app"));
        write(home.join(".npm/_cacache/index"), 20_000);
        write(
            dirs.library()
                .join("Developer/Xcode/DerivedData/App-abc/Build/x"),
            30_000,
        );

        let options = ScanOptions {
            project_roots: vec![home.join("code")],
            max_depth: 4,
        };
        let scan = scan(
            &[Ecosystem::Rust, Ecosystem::Node, Ecosystem::Xcode],
            &dirs,
            &options,
        );
        let categories: Vec<_> = scan
            .plan
            .items
            .iter()
            .map(|i| i.category.as_str())
            .collect();
        assert_eq!(
            categories,
            [
                Ecosystem::Node.label(),
                Ecosystem::Rust.label(),
                Ecosystem::Xcode.label()
            ]
        );

        let guard = nereus_platform::SafetyGuard::macos(&home, scan.allowed_roots.clone());
        for item in &scan.plan.items {
            guard.check(&item.path).unwrap();
        }
    }

    #[test]
    fn recognizes_only_real_go_build_caches() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join("go-build");
        write(cache.join("trim.txt"), 10);
        assert!(!is_go_build_cache(&cache), "README is required");
        fs::write(
            cache.join("README"),
            "This directory holds cached build artifacts from the Go build system.\n",
        )
        .unwrap();
        assert!(is_go_build_cache(&cache));
        assert!(!is_go_build_cache(tmp.path()));
    }

    #[test]
    fn tool_command_line_is_readable() {
        let action = ToolAction {
            ecosystem: Ecosystem::Docker,
            description: "",
            program: PathBuf::from("/usr/local/bin/docker"),
            args: &["system", "prune", "--force"],
            preview_args: None,
        };
        assert_eq!(action.command_line(), "docker system prune --force");
    }
}
