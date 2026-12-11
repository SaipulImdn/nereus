//! Command implementations. Each module renders results for one command;
//! the work itself is done by the feature crates.

mod analyze;
mod clean;
mod dev;
mod doctor;
pub(crate) mod execute;
mod optimize;
mod status;
mod uninstall;

use std::io::Write;
use std::process::ExitCode;

use crate::cli::Command;
use crate::context::Context;

/// Runs a command and returns the process exit code.
pub(crate) fn run(
    command: Command,
    ctx: &Context,
    out: &mut dyn Write,
) -> anyhow::Result<ExitCode> {
    match command {
        Command::Clean { include, removal } => clean::run(ctx, &include, removal, out),
        Command::Analyze { path, top } => analyze::run(ctx, path, top, out),
        Command::Monitor => {
            crate::tui::run(ctx, crate::tui::Tab::Overview).map(|()| ExitCode::SUCCESS)
        }
        Command::Status { top } => status::run(top, out),
        Command::Uninstall { app, removal } => uninstall::run(ctx, app.as_deref(), removal, out),
        Command::Optimize {
            tasks,
            list,
            dry_run,
            yes,
        } => optimize::run(&tasks, list, dry_run, yes, out),
        Command::Dev(dev) => dev::run(ctx, dev, out),
        Command::Doctor => doctor::run(ctx, out),
        Command::Menubar {
            disable_login: true,
            ..
        } => {
            crate::menubar::disable_login(&ctx.dirs)?;
            writeln!(out, "The menu bar will no longer start at login.")?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Menubar { foreground, .. } => {
            crate::menubar::run(ctx, foreground)?;
            if !foreground {
                writeln!(
                    out,
                    "NEREUS is now in the menu bar. Use its menu to quit or to launch it at login."
                )?;
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}
