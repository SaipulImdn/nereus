//! `nereus`: the NEREUS command-line entry point.
//!
//! Responsibilities are limited to parsing arguments, loading configuration,
//! setting up logging and routing to a command. Business logic lives in the
//! feature crates.

mod cli;
mod commands;
mod context;
mod logging;
mod menubar;
mod tui;
mod ui;

use std::env;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use anyhow::Context as _;
use clap::{CommandFactory, Parser};
use nereus_core::{Config, ConfigSource};

use crate::cli::Cli;
use crate::context::Context;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(error) if is_broken_pipe(&error) => ExitCode::SUCCESS,
        Err(error) => {
            // `{:#}` prints the full context chain on one line.
            let _ = writeln!(io::stderr(), "error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    let (config, source) = Config::load(
        cli.global.config.as_deref(),
        env::var_os("XDG_CONFIG_HOME").as_deref(),
        env::var_os("HOME").as_deref(),
    )
    .context("could not load configuration")?;

    logging::init(logging::effective_level(
        config.log.level,
        cli.global.verbose,
        cli.global.quiet,
    ));
    match &source {
        ConfigSource::File(path) => tracing::debug!(path = %path.display(), "loaded config"),
        ConfigSource::Defaults => tracing::debug!("no config file found, using defaults"),
    }

    let ctx = Context::new(config)?;
    let stdout = io::stdout();
    match cli.command {
        Some(command) => {
            let mut out = stdout.lock();
            let code = commands::run(command, &ctx, &mut out)?;
            out.flush()?;
            Ok(code)
        }
        None if stdout.is_terminal() && io::stdin().is_terminal() => {
            tui::run(&ctx, tui::Tab::Overview)?;
            Ok(ExitCode::SUCCESS)
        }
        None => {
            Cli::command()
                .print_help()
                .context("failed to write help")?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// `nereus analyze | head` closes the pipe early; that is not an error.
fn is_broken_pipe(error: &anyhow::Error) -> bool {
    error
        .chain()
        .filter_map(|e| e.downcast_ref::<io::Error>())
        .any(|e| e.kind() == io::ErrorKind::BrokenPipe)
}
