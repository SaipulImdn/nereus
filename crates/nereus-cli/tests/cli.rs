//! End-to-end tests that run the compiled `nereus` binary.
//!
//! Every test runs with `HOME` pointing at a temporary directory, so the real
//! user's files, configuration and Trash are never touched. Tests never pass
//! `--yes` to commands that act outside `HOME` (uninstall, Docker, Homebrew).

#![allow(
    clippy::expect_used,
    reason = "test helpers report setup failures by panicking"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Sandbox {
    _dir: tempfile::TempDir,
    home: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let home = fs::canonicalize(dir.path()).expect("canonical temp dir");
        Self { _dir: dir, home }
    }

    fn write(&self, relative: &str, bytes: usize) -> PathBuf {
        let path = self.home.join(relative);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(&path, vec![7u8; bytes]).expect("write");
        path
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nereus"))
            .args(args)
            .env("HOME", &self.home)
            .env_remove("XDG_CONFIG_HOME")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .output()
            .expect("failed to run the nereus binary")
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn repo_file(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

#[test]
fn version_prints_package_version() {
    let output = Sandbox::new().run(&["--version"]);
    assert!(output.status.success());
    assert_eq!(
        stdout(&output).trim(),
        format!("nereus {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn help_lists_every_command() {
    let output = Sandbox::new().run(&["--help"]);
    assert!(output.status.success());
    let text = stdout(&output);
    for command in [
        "clean",
        "analyze",
        "monitor",
        "status",
        "uninstall",
        "optimize",
        "dev",
        "doctor",
    ] {
        assert!(text.contains(command), "help is missing `{command}`");
    }
    assert!(text.contains("Explore. Inspect. Optimize."));
}

#[test]
fn no_arguments_without_terminal_prints_help() {
    let output = Sandbox::new().run(&[]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("Usage: nereus"));
}

#[test]
fn clean_dry_run_lists_items_and_changes_nothing() {
    let sandbox = Sandbox::new();
    let cache = sandbox.write("Library/Caches/com.example.app/Cache.db", 40_000);
    sandbox.write("Library/Caches/com.apple.Safari/blob", 40_000);

    sandbox.write("Library/Caches/com.unknown.app/settings.json", 40_000);
    let output = sandbox.run(&["clean", "--dry-run"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("~/Library/Caches/com.example.app"), "{text}");
    assert!(!text.contains("com.apple.Safari"), "{text}");
    assert!(text.contains("Dry run: nothing was changed"), "{text}");
    let kept = text.split("Kept (not removed)").nth(1).unwrap_or_default();
    assert!(
        kept.contains("~/Library/Caches/com.unknown.app"),
        "unrecognized entries are listed as kept: {text}"
    );
    assert!(cache.exists());
}

#[test]
fn clean_refuses_without_yes_when_not_interactive() {
    let sandbox = Sandbox::new();
    let cache = sandbox.write("Library/Caches/com.example.app/Cache.db", 40_000);

    let output = sandbox.run(&["clean"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("pass --yes"),
        "{}",
        stderr(&output)
    );
    assert!(cache.exists());
}

#[test]
fn clean_with_yes_moves_items_to_trash() {
    let sandbox = Sandbox::new();
    sandbox.write("Library/Caches/com.example.app/Cache.db", 40_000);
    sandbox.write("Library/Logs/SomeApp/app.log", 10_000);
    let kept = sandbox.write("Library/Caches/com.apple.kept/blob", 10_000);

    let output = sandbox.run(&["clean", "--yes"]);
    assert!(
        output.status.success(),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    assert!(!sandbox.home.join("Library/Caches/com.example.app").exists());
    assert!(!sandbox.home.join("Library/Logs/SomeApp").exists());
    assert!(
        sandbox
            .home
            .join(".Trash/com.example.app/Cache.db")
            .exists()
    );
    assert!(sandbox.home.join(".Trash/SomeApp/app.log").exists());
    assert!(kept.exists());
    assert!(
        sandbox.home.join("Library/Caches").is_dir(),
        "the folder itself stays"
    );
}

#[test]
fn clean_permanent_deletes_without_trash() {
    let sandbox = Sandbox::new();
    sandbox.write("Library/Caches/com.example.app/Cache.db", 40_000);

    let output = sandbox.run(&["clean", "--yes", "--permanent"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!sandbox.home.join("Library/Caches/com.example.app").exists());
    assert!(!sandbox.home.join(".Trash/com.example.app").exists());
}

#[test]
fn clean_with_nothing_to_do() {
    let output = Sandbox::new().run(&["clean", "--dry-run"]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("Nothing to remove"));
}

#[test]
fn analyze_reports_largest_entries_and_files() {
    let sandbox = Sandbox::new();
    sandbox.write("data/big/huge.bin", 500_000);
    sandbox.write("data/small/tiny.bin", 5_000);

    let path = sandbox.home.join("data");
    let output = sandbox.run(&["analyze", path.to_str().expect("utf-8"), "--top", "5"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("Largest entries"), "{text}");
    assert!(text.contains("big/"), "{text}");
    assert!(text.contains("~/data/big/huge.bin"), "{text}");
}

#[test]
fn analyze_missing_path_fails() {
    let output = Sandbox::new().run(&["analyze", "/nonexistent/nereus/path"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("cannot read"));
}

#[test]
fn dev_rust_removes_only_cargo_targets() {
    let sandbox = Sandbox::new();
    sandbox.write("code/app/Cargo.toml", 10);
    sandbox.write("code/app/target/CACHEDIR.TAG", 10);
    sandbox.write("code/app/target/debug/big", 100_000);
    let source = sandbox.write("code/app/src/main.rs", 100);
    let unrelated = sandbox.write("code/other/target/keep", 100);

    let root = sandbox.home.join("code");
    let root = root.to_str().expect("utf-8");
    let preview = sandbox.run(&["dev", "rust", "--path", root, "--dry-run"]);
    assert!(
        stdout(&preview).contains("~/code/app/target"),
        "{}",
        stdout(&preview)
    );
    assert!(!stdout(&preview).contains("other"));

    let output = sandbox.run(&["dev", "rust", "--path", root, "--yes"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!sandbox.home.join("code/app/target").exists());
    assert!(source.exists());
    assert!(unrelated.exists());
}

#[test]
fn dev_node_and_xcode_dry_run() {
    let sandbox = Sandbox::new();
    sandbox.write(".npm/_cacache/index/x", 20_000);
    sandbox.write("Library/Developer/Xcode/DerivedData/App-abc/x", 20_000);
    for args in [["dev", "node", "--dry-run"], ["dev", "xcode", "--dry-run"]] {
        let output = sandbox.run(&args);
        assert!(output.status.success(), "{}", stderr(&output));
        assert!(stdout(&output).contains("Dry run"), "{}", stdout(&output));
    }
    assert!(sandbox.home.join(".npm/_cacache").exists());
}

#[test]
fn uninstall_lists_applications_and_rejects_unknown_names() {
    let sandbox = Sandbox::new();
    let list = sandbox.run(&["uninstall"]);
    assert!(list.status.success(), "{}", stderr(&list));
    assert!(stdout(&list).contains("applications"));

    let missing = sandbox.run(&["uninstall", "definitely-not-an-installed-app", "--dry-run"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stderr(&missing).contains("no installed application matches"));
}

#[test]
fn optimize_lists_and_previews_tasks() {
    let sandbox = Sandbox::new();
    let list = sandbox.run(&["optimize", "--list"]);
    assert!(stdout(&list).contains("quicklook"));

    let preview = sandbox.run(&["optimize", "--dry-run"]);
    assert!(preview.status.success());
    let text = stdout(&preview);
    assert!(text.contains("Dry run: nothing was run"), "{text}");
    assert!(text.contains("sudo /usr/bin/dscacheutil"), "{text}");

    let unknown = sandbox.run(&["optimize", "warp-speed"]);
    assert_eq!(unknown.status.code(), Some(1));
}

#[test]
fn status_prints_system_overview() {
    let output = Sandbox::new().run(&["status", "--top", "3"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    for section in ["CPU", "Memory", "Disks", "Top processes"] {
        assert!(text.contains(section), "missing {section}: {text}");
    }
}

#[test]
fn doctor_runs_checks() {
    let output = Sandbox::new().run(&["doctor"]);
    let text = stdout(&output);
    assert!(text.contains("macOS version"), "{text}");
    assert!(text.contains("problem(s)"), "{text}");
}

#[test]
fn monitor_requires_a_terminal() {
    let output = Sandbox::new().run(&["monitor"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("interactive terminal"));
}

#[test]
fn unknown_command_is_a_usage_error() {
    let output = Sandbox::new().run(&["definitely-not-a-command"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn explicit_config_file_is_loaded() {
    let sandbox = Sandbox::new();
    let config = repo_file("configs/nereus.example.toml");
    let config = config.to_str().expect("repository path is valid UTF-8");
    let output = sandbox.run(&["--config", config, "-vv", "clean", "--dry-run"]);
    assert!(output.status.success());
    assert!(stderr(&output).contains("loaded config"));
}

#[test]
fn config_permanent_mode_is_respected() {
    let sandbox = Sandbox::new();
    sandbox.write("Library/Caches/com.example.app/Cache.db", 40_000);
    let config = sandbox.home.join("nereus.toml");
    fs::write(&config, "[safety]\nremoval = \"permanent\"\n").expect("write config");

    let output = sandbox.run(&[
        "--config",
        config.to_str().expect("utf-8"),
        "clean",
        "--dry-run",
    ]);
    assert!(
        stdout(&output).contains("deleted permanently"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn missing_explicit_config_file_fails_clearly() {
    let output = Sandbox::new().run(&["--config", "/nonexistent/nereus.toml", "status"]);
    assert_eq!(output.status.code(), Some(1));
    let message = stderr(&output);
    assert!(
        message.contains("could not load configuration"),
        "{message}"
    );
    assert!(message.contains("/nonexistent/nereus.toml"), "{message}");
}
