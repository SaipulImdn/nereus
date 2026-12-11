//! User configuration.
//!
//! NEREUS reads an optional TOML file. When no file exists, built-in defaults
//! apply, so a fresh install works without any setup. Unknown keys are
//! rejected, which catches typos early instead of silently ignoring them.
//!
//! Lookup order, first match wins:
//!
//! 1. An explicit path (the CLI's `--config` flag). It must exist.
//! 2. `$XDG_CONFIG_HOME/nereus/config.toml`, if `XDG_CONFIG_HOME` is absolute.
//! 3. `$HOME/.config/nereus/config.toml`.
//!
//! Paths from steps 2 and 3 are optional: a missing file means defaults.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::ConfigError;

/// Directory name used under the user's config directory.
const APP_DIR: &str = "nereus";
/// File name of the configuration file.
const FILE_NAME: &str = "config.toml";

/// The complete NEREUS configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Logging settings.
    pub log: LogConfig,
    /// Settings shared by every command that removes files.
    pub safety: SafetyConfig,
    /// `nereus clean` settings.
    pub clean: CleanConfig,
    /// `nereus analyze` settings.
    pub analyze: AnalyzeConfig,
    /// `nereus dev` settings.
    pub dev: DevConfig,
}

/// Logging settings (`[log]` table).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LogConfig {
    /// Minimum level of diagnostic messages written to stderr.
    pub level: LogLevel,
}

/// Verbosity of diagnostic logging, from least to most verbose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Only errors.
    Error,
    /// Errors and warnings. This is the default.
    #[default]
    Warn,
    /// General progress information.
    Info,
    /// Detailed information for troubleshooting.
    Debug,
    /// Very detailed tracing output.
    Trace,
}

impl LogLevel {
    /// Returns the level `steps` positions more verbose, saturating at [`LogLevel::Trace`].
    pub fn more_verbose(self, steps: u8) -> Self {
        const ORDER: [LogLevel; 5] = [
            LogLevel::Error,
            LogLevel::Warn,
            LogLevel::Info,
            LogLevel::Debug,
            LogLevel::Trace,
        ];
        let current = ORDER.iter().position(|level| *level == self).unwrap_or(0);
        let target = (current + usize::from(steps)).min(ORDER.len() - 1);
        ORDER[target]
    }
}

/// Settings for every command that removes files (`[safety]` table).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SafetyConfig {
    /// How files are removed. Defaults to moving them to the Trash.
    pub removal: RemovalMode,
}

/// How NEREUS removes files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemovalMode {
    /// Move to the user's Trash, so removal can be undone. This is the default.
    #[default]
    Trash,
    /// Delete permanently. Frees space immediately but cannot be undone.
    Permanent,
}

/// `nereus clean` settings (`[clean]` table).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CleanConfig {
    /// Names of entries in `~/Library/Caches` or `~/Library/Logs` that are
    /// never proposed for removal, for example `"com.example.App"`.
    pub exclude: Vec<String>,
}

/// `nereus analyze` settings (`[analyze]` table).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnalyzeConfig {
    /// How many entries and large files to list.
    pub top: usize,
}

impl Default for AnalyzeConfig {
    fn default() -> Self {
        Self { top: 15 }
    }
}

/// `nereus dev` settings (`[dev]` table).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DevConfig {
    /// Directories searched for Rust projects. A leading `~/` means the home
    /// directory. Empty means the home directory.
    pub project_roots: Vec<PathBuf>,
    /// How many directory levels below each root are searched.
    pub max_depth: usize,
}

impl Default for DevConfig {
    fn default() -> Self {
        Self {
            project_roots: Vec::new(),
            max_depth: 6,
        }
    }
}

/// Where a loaded configuration came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigSource {
    /// Read from this file.
    File(PathBuf),
    /// No file was found; built-in defaults are in use.
    Defaults,
}

impl Config {
    /// Parses a configuration from TOML text. `origin` is used in error messages.
    pub fn from_toml_str(text: &str, origin: &Path) -> Result<Self, ConfigError> {
        toml::from_str(text).map_err(|source| ConfigError::Parse {
            path: origin.to_path_buf(),
            source: Box::new(source),
        })
    }

    /// Loads configuration following the documented lookup order.
    ///
    /// `explicit` is a user-supplied path that must exist. `xdg_config_home`
    /// and `home` are the values of the corresponding environment variables;
    /// they are passed in rather than read here so callers and tests control
    /// the environment.
    pub fn load(
        explicit: Option<&Path>,
        xdg_config_home: Option<&OsStr>,
        home: Option<&OsStr>,
    ) -> Result<(Self, ConfigSource), ConfigError> {
        if let Some(path) = explicit {
            let config = Self::read_file(path)?;
            return Ok((config, ConfigSource::File(path.to_path_buf())));
        }

        let Some(path) = default_config_path(xdg_config_home, home) else {
            return Ok((Self::default(), ConfigSource::Defaults));
        };

        match fs::read_to_string(&path) {
            Ok(text) => {
                let config = Self::from_toml_str(&text, &path)?;
                Ok((config, ConfigSource::File(path)))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok((Self::default(), ConfigSource::Defaults))
            }
            Err(source) => Err(ConfigError::Read { path, source }),
        }
    }

    fn read_file(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_toml_str(&text, path)
    }
}

/// Expands a leading `~/` (or a lone `~`) to `home`. Other paths are returned unchanged.
pub fn expand_home(path: &Path, home: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => home.join(rest),
        Err(_) => path.to_path_buf(),
    }
}

/// Returns the default configuration file path, or `None` if neither
/// `XDG_CONFIG_HOME` (absolute) nor `HOME` is usable.
pub fn default_config_path(
    xdg_config_home: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Option<PathBuf> {
    let xdg = xdg_config_home
        .map(Path::new)
        .filter(|path| path.is_absolute());
    let base = match xdg {
        Some(path) => path.to_path_buf(),
        None => home
            .map(Path::new)
            .filter(|path| path.is_absolute())?
            .join(".config"),
    };
    Some(base.join(APP_DIR).join(FILE_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin() -> &'static Path {
        Path::new("test.toml")
    }

    #[test]
    fn empty_file_yields_defaults() {
        let config = Config::from_toml_str("", origin()).unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.log.level, LogLevel::Warn);
        assert_eq!(config.safety.removal, RemovalMode::Trash);
        assert_eq!(config.analyze.top, 15);
        assert_eq!(config.dev.max_depth, 6);
    }

    #[test]
    fn parses_every_section() {
        let text = r#"
            [log]
            level = "debug"
            [safety]
            removal = "permanent"
            [clean]
            exclude = ["com.example.App"]
            [analyze]
            top = 5
            [dev]
            project_roots = ["~/code"]
            max_depth = 3
        "#;
        let config = Config::from_toml_str(text, origin()).unwrap();
        assert_eq!(config.log.level, LogLevel::Debug);
        assert_eq!(config.safety.removal, RemovalMode::Permanent);
        assert_eq!(config.clean.exclude, ["com.example.App"]);
        assert_eq!(config.analyze.top, 5);
        assert_eq!(config.dev.project_roots, [PathBuf::from("~/code")]);
        assert_eq!(config.dev.max_depth, 3);
    }

    #[test]
    fn rejects_unknown_keys() {
        let error = Config::from_toml_str("[log]\nlevle = \"debug\"\n", origin()).unwrap_err();
        assert!(matches!(error, ConfigError::Parse { .. }));
    }

    #[test]
    fn rejects_unknown_values() {
        for text in [
            "[log]\nlevel = \"loud\"\n",
            "[safety]\nremoval = \"shred\"\n",
        ] {
            let error = Config::from_toml_str(text, origin()).unwrap_err();
            assert!(matches!(error, ConfigError::Parse { .. }), "{text}");
        }
    }

    #[test]
    fn example_config_in_repository_is_valid() {
        let text = include_str!("../../../configs/nereus.example.toml");
        let config = Config::from_toml_str(text, Path::new("configs/nereus.example.toml")).unwrap();
        assert_eq!(
            config,
            Config::default(),
            "example must document the defaults"
        );
    }

    #[test]
    fn expands_home_prefix_only() {
        let home = Path::new("/Users/me");
        assert_eq!(
            expand_home(Path::new("~/code"), home),
            PathBuf::from("/Users/me/code")
        );
        assert_eq!(
            expand_home(Path::new("~"), home),
            PathBuf::from("/Users/me")
        );
        assert_eq!(
            expand_home(Path::new("/opt/x"), home),
            PathBuf::from("/opt/x")
        );
        assert_eq!(
            expand_home(Path::new("~other/x"), home),
            PathBuf::from("~other/x")
        );
    }

    #[test]
    fn default_path_prefers_absolute_xdg_config_home() {
        let path = default_config_path(Some(OsStr::new("/xdg")), Some(OsStr::new("/home/u")));
        assert_eq!(path, Some(PathBuf::from("/xdg/nereus/config.toml")));
    }

    #[test]
    fn default_path_ignores_relative_xdg_config_home() {
        let path = default_config_path(Some(OsStr::new("relative")), Some(OsStr::new("/home/u")));
        assert_eq!(
            path,
            Some(PathBuf::from("/home/u/.config/nereus/config.toml"))
        );
    }

    #[test]
    fn default_path_is_none_without_usable_environment() {
        assert_eq!(default_config_path(None, None), None);
        assert_eq!(
            default_config_path(None, Some(OsStr::new("relative"))),
            None
        );
    }

    #[test]
    fn missing_default_file_falls_back_to_defaults() {
        let home = std::env::temp_dir().join("nereus-test-home-that-does-not-exist");
        let (config, source) = Config::load(None, None, Some(home.as_os_str())).unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(source, ConfigSource::Defaults);
    }

    #[test]
    fn missing_explicit_file_is_an_error() {
        let path = std::env::temp_dir().join("nereus-test-missing-config.toml");
        let error = Config::load(Some(&path), None, None).unwrap_err();
        assert!(matches!(error, ConfigError::Read { .. }));
    }

    #[test]
    fn verbosity_saturates_at_trace() {
        assert_eq!(LogLevel::Warn.more_verbose(0), LogLevel::Warn);
        assert_eq!(LogLevel::Warn.more_verbose(1), LogLevel::Info);
        assert_eq!(LogLevel::Warn.more_verbose(200), LogLevel::Trace);
    }
}
