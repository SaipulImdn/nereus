//! Command-line interface definition.

use std::path::PathBuf;

use clap::{ArgAction, Args, Parser, Subcommand};

const ABOUT: &str = "NEREUS — Explore. Inspect. Optimize.\n\
A macOS system and developer toolkit.";

const AFTER_HELP: &str = "\
Run `nereus` without a command in a terminal to open the interactive dashboard.

Commands that remove files always show what they will do first and ask for \
confirmation. Removed items go to the Trash unless you choose permanent removal.";

/// Top-level command-line arguments.
#[derive(Debug, Parser)]
#[command(name = "nereus", version, about = ABOUT, after_help = AFTER_HELP)]
pub(crate) struct Cli {
    /// Global options shared by every command.
    #[command(flatten)]
    pub(crate) global: GlobalArgs,

    /// The command to run. Without one, opens the dashboard (or prints help
    /// when not in a terminal).
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
}

/// Options accepted by every command.
#[derive(Debug, Args)]
pub(crate) struct GlobalArgs {
    /// Use this configuration file instead of the default location.
    #[arg(long, global = true, value_name = "PATH")]
    pub(crate) config: Option<PathBuf>,

    /// Increase log verbosity (-v info, -vv debug, -vvv trace).
    #[arg(short, long, global = true, action = ArgAction::Count, conflicts_with = "quiet")]
    pub(crate) verbose: u8,

    /// Only log errors.
    #[arg(short, long, global = true)]
    pub(crate) quiet: bool,
}

/// Options for commands that remove files.
#[derive(Debug, Args, Clone, Copy)]
pub(crate) struct RemovalArgs {
    /// Show what would be removed, then stop without changing anything.
    #[arg(long)]
    pub(crate) dry_run: bool,

    /// Do not ask for confirmation. Required when not running in a terminal.
    #[arg(short, long, conflicts_with = "dry_run")]
    pub(crate) yes: bool,

    /// Delete permanently instead of moving to the Trash.
    #[arg(long)]
    pub(crate) permanent: bool,
}

/// NEREUS commands.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Remove caches and logs that are provably safe to remove
    ///
    /// An entry is removed only when its contents prove it is a cache or a log
    /// (for example Apple's Cache.db layout, a browser disk cache, the Go build
    /// cache README, or only .log files). Developer caches are kept unless you
    /// add --include developer. Unrecognized entries are never removed.
    Clean {
        /// Also remove these kept categories.
        #[arg(long, value_enum, value_name = "CATEGORY")]
        include: Vec<IncludeCategory>,

        #[command(flatten)]
        removal: RemovalArgs,
    },

    /// Show what uses disk space in a directory
    Analyze {
        /// Directory to analyze. Defaults to your home directory.
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,

        /// How many entries and files to list. Defaults to the config value (15).
        #[arg(long, value_name = "N")]
        top: Option<usize>,
    },

    /// Open the live system monitor
    Monitor,

    /// Print a one-shot system status overview
    Status {
        /// How many processes to list.
        #[arg(long, value_name = "N", default_value_t = 5)]
        top: usize,
    },

    /// Uninstall an application and its related files
    Uninstall {
        /// Application name or bundle identifier. Without it, lists installed applications.
        #[arg(value_name = "APP")]
        app: Option<String>,

        #[command(flatten)]
        removal: RemovalArgs,
    },

    /// Run macOS maintenance tasks
    Optimize {
        /// Tasks to run (see `nereus optimize --list`). Defaults to all tasks
        /// that do not need administrator rights.
        #[arg(value_name = "TASK")]
        tasks: Vec<String>,

        /// List available tasks and exit.
        #[arg(long)]
        list: bool,

        /// Show what would run, then stop.
        #[arg(long)]
        dry_run: bool,

        /// Do not ask for confirmation.
        #[arg(short, long, conflicts_with = "dry_run")]
        yes: bool,
    },

    /// Developer environment cleanup
    #[command(subcommand)]
    Dev(DevCommand),

    /// Check your system and NEREUS setup for problems
    Doctor,

    /// Show NEREUS in the macOS menu bar
    Menubar {
        /// Stay attached to this terminal instead of running in the background.
        #[arg(long)]
        foreground: bool,

        /// Stop starting the menu bar at login, then exit.
        #[arg(long, conflicts_with = "foreground")]
        disable_login: bool,
    },
}

/// Categories that `nereus clean` keeps unless asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum IncludeCategory {
    /// Build, package-manager and toolchain caches (go-build, pip, npm, ...).
    Developer,
    /// Every removable category (the same as `developer` today).
    All,
}

/// Developer toolkit commands (`nereus dev ...`).
#[derive(Debug, Subcommand)]
pub(crate) enum DevCommand {
    /// Clean everything below at once
    Clean {
        /// Directories to search for Rust projects (overrides the config).
        #[arg(long = "path", value_name = "PATH")]
        paths: Vec<PathBuf>,
        #[command(flatten)]
        removal: RemovalArgs,
    },
    /// Remove Rust `target` directories
    Rust {
        /// Directories to search for Rust projects (overrides the config).
        #[arg(long = "path", value_name = "PATH")]
        paths: Vec<PathBuf>,
        #[command(flatten)]
        removal: RemovalArgs,
    },
    /// Clear npm, Yarn, pnpm and Bun caches
    Node {
        #[command(flatten)]
        removal: RemovalArgs,
    },
    /// Clear the Go build cache
    Go {
        #[command(flatten)]
        removal: RemovalArgs,
    },
    /// Clear Xcode DerivedData
    Xcode {
        #[command(flatten)]
        removal: RemovalArgs,
    },
    /// Prune unused Docker data (keeps volumes)
    Docker {
        #[command(flatten)]
        removal: RemovalArgs,
    },
    /// Run Homebrew cleanup
    Brew {
        #[command(flatten)]
        removal: RemovalArgs,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_clean_flags() {
        let cli = Cli::try_parse_from(["nereus", "clean", "--dry-run"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Clean {
                removal: RemovalArgs {
                    dry_run: true,
                    yes: false,
                    permanent: false
                },
                ..
            })
        ));
        let cli = Cli::try_parse_from([
            "nereus",
            "clean",
            "--include",
            "developer",
            "--include",
            "all",
        ])
        .unwrap();
        assert!(
            matches!(cli.command, Some(Command::Clean { ref include, .. }) if include.len() == 2)
        );
    }

    #[test]
    fn dry_run_and_yes_conflict() {
        assert!(Cli::try_parse_from(["nereus", "clean", "--dry-run", "--yes"]).is_err());
    }

    #[test]
    fn parses_analyze_with_path() {
        let cli = Cli::try_parse_from(["nereus", "analyze", "/tmp", "--top", "3"]).unwrap();
        match cli.command {
            Some(Command::Analyze { path, top }) => {
                assert_eq!(path, Some(PathBuf::from("/tmp")));
                assert_eq!(top, Some(3));
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn parses_dev_rust_paths() {
        let cli =
            Cli::try_parse_from(["nereus", "dev", "rust", "--path", "/a", "--path", "/b"]).unwrap();
        match cli.command {
            Some(Command::Dev(DevCommand::Rust { paths, .. })) => assert_eq!(paths.len(), 2),
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn dev_requires_a_subcommand() {
        assert!(Cli::try_parse_from(["nereus", "dev"]).is_err());
    }

    #[test]
    fn global_flags_work_after_subcommand() {
        let cli = Cli::try_parse_from(["nereus", "status", "-vv"]).unwrap();
        assert_eq!(cli.global.verbose, 2);
    }

    #[test]
    fn parses_menubar_flags() {
        let cli = Cli::try_parse_from(["nereus", "menubar", "--foreground"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Menubar {
                foreground: true,
                disable_login: false
            })
        ));
        assert!(
            Cli::try_parse_from(["nereus", "menubar", "--foreground", "--disable-login"]).is_err()
        );
    }

    #[test]
    fn verbose_and_quiet_conflict() {
        assert!(Cli::try_parse_from(["nereus", "-v", "-q"]).is_err());
    }
}
