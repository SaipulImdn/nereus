//! Diagnostic logging setup.
//!
//! Logs go to stderr so they never mix with command output on stdout.

use std::io::{self, IsTerminal};

use nereus_core::LogLevel;
use tracing::level_filters::LevelFilter;

/// Chooses the effective log level.
///
/// `--quiet` wins, then each `-v` raises the configured level by one step.
pub(crate) fn effective_level(configured: LogLevel, verbose: u8, quiet: bool) -> LogLevel {
    if quiet {
        LogLevel::Error
    } else {
        configured.more_verbose(verbose)
    }
}

/// Installs the global `tracing` subscriber writing to stderr.
pub(crate) fn init(level: LogLevel) {
    let ansi = io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let result = tracing_subscriber::fmt()
        .with_max_level(to_filter(level))
        .with_writer(io::stderr)
        .with_ansi(ansi)
        .with_target(false)
        .without_time()
        .try_init();

    // Only fails if a subscriber is already installed, which is harmless.
    if let Err(error) = result {
        tracing::debug!(%error, "logging was already initialized");
    }
}

fn to_filter(level: LogLevel) -> LevelFilter {
    match level {
        LogLevel::Error => LevelFilter::ERROR,
        LogLevel::Warn => LevelFilter::WARN,
        LogLevel::Info => LevelFilter::INFO,
        LogLevel::Debug => LevelFilter::DEBUG,
        LogLevel::Trace => LevelFilter::TRACE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_overrides_configuration() {
        assert_eq!(effective_level(LogLevel::Trace, 0, true), LogLevel::Error);
    }

    #[test]
    fn verbose_raises_configured_level() {
        assert_eq!(effective_level(LogLevel::Warn, 2, false), LogLevel::Debug);
    }

    #[test]
    fn defaults_to_configured_level() {
        assert_eq!(effective_level(LogLevel::Info, 0, false), LogLevel::Info);
    }
}
