//! `nereus uninstall`

use std::io::Write;
use std::process::ExitCode;

use anyhow::bail;
use nereus_monitor::Monitor;
use nereus_uninstaller::{self as uninstaller, App};

use crate::cli::RemovalArgs;
use crate::commands::execute;
use crate::context::Context;
use crate::ui;

pub(crate) fn run(
    ctx: &Context,
    query: Option<&str>,
    args: RemovalArgs,
    out: &mut dyn Write,
) -> anyhow::Result<ExitCode> {
    let apps = uninstaller::discover(&uninstaller::search_dirs(&ctx.dirs));
    let Some(query) = query else {
        return list(ctx, &apps, out);
    };

    let app = match uninstaller::find(&apps, query).as_slice() {
        [] => {
            bail!("no installed application matches `{query}`; run `nereus uninstall` to list them")
        }
        [app] => *app,
        many => {
            writeln!(out, "`{query}` matches several applications:")?;
            for app in many {
                writeln!(
                    out,
                    "  {}  ({})",
                    app.name,
                    app.bundle_id.as_deref().unwrap_or("no bundle id")
                )?;
            }
            bail!("be more specific, for example use the full name or bundle identifier");
        }
    };

    if app.is_protected() {
        bail!("{} is part of macOS and cannot be uninstalled", app.name);
    }
    let running = Monitor::new()?.processes_in(&app.path);
    if !running.is_empty() {
        bail!(
            "{} is running (pid {}); quit it first",
            app.name,
            running[0].pid
        );
    }

    writeln!(out, "{} {}", app.name, describe(app))?;
    let Some(plan) = uninstaller::plan(app, &ctx.dirs) else {
        bail!("{} cannot be uninstalled", app.name);
    };
    execute::confirm_and_remove(ctx, &plan, uninstaller::allowed_roots(&ctx.dirs), args, out)
}

fn describe(app: &App) -> String {
    let mut parts = Vec::new();
    if let Some(version) = &app.version {
        parts.push(format!("version {version}"));
    }
    if let Some(id) = &app.bundle_id {
        parts.push(id.clone());
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("({})", parts.join(", "))
    }
}

/// Shortens `text` to at most `max` characters, marking the cut with `…`.
fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut short: String = text.chars().take(max.saturating_sub(1)).collect();
    short.push('…');
    short
}

fn list(ctx: &Context, apps: &[App], out: &mut dyn Write) -> anyhow::Result<ExitCode> {
    let home = ctx.dirs.home();
    writeln!(
        out,
        "{} applications. Run `nereus uninstall <APP>` to remove one.\n",
        apps.len()
    )?;
    for app in apps {
        let note = if app.is_protected() {
            "  [macOS, protected]"
        } else {
            ""
        };
        writeln!(
            out,
            "  {:<32} {:<12} {}{note}",
            app.name,
            truncate(app.version.as_deref().unwrap_or("-"), 12),
            ui::tilde(&app.path, home)
        )?;
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_long_versions() {
        assert_eq!(truncate("1.2.3", 12), "1.2.3");
        assert_eq!(truncate("0.6.71-beta.20261115.1", 12), "0.6.71-beta…");
    }
}
