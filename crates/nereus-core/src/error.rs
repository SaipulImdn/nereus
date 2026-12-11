//! Error types for `nereus-core`.

use std::io;
use std::path::PathBuf;

/// Errors that can occur while locating, reading or parsing configuration.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The configuration file exists but could not be read.
    #[error("failed to read config file `{}`", path.display())]
    Read {
        /// Path that was being read.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },

    /// The configuration file was read but is not valid NEREUS TOML.
    #[error("invalid config file `{}`", path.display())]
    Parse {
        /// Path whose contents failed to parse.
        path: PathBuf,
        /// Underlying TOML error, including line and column information.
        #[source]
        source: Box<toml::de::Error>,
    },
}
