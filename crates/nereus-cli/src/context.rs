//! State shared by every command.

use anyhow::Context as _;
use nereus_core::{Config, RemovalMode};
use nereus_platform::UserDirs;

use crate::cli::RemovalArgs;

/// Configuration and environment resolved once at startup.
pub(crate) struct Context {
    /// Loaded configuration.
    pub(crate) config: Config,
    /// The current user's directories.
    pub(crate) dirs: UserDirs,
}

impl Context {
    /// Builds the context from configuration and the `HOME` variable.
    pub(crate) fn new(config: Config) -> anyhow::Result<Self> {
        let dirs = UserDirs::from_home_var(std::env::var_os("HOME").as_deref())
            .context("HOME is not set to an absolute path")?;
        Ok(Self { config, dirs })
    }

    /// The removal mode for this run: `--permanent` wins over the config.
    pub(crate) fn removal_mode(&self, args: RemovalArgs) -> RemovalMode {
        if args.permanent {
            RemovalMode::Permanent
        } else {
            self.config.safety.removal
        }
    }
}
