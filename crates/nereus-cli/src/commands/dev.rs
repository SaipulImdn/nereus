//! `nereus dev ...`

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use nereus_core::config::expand_home;
use nereus_developer::{Ecosystem, ScanOptions, ToolAction};
use nereus_platform::tool;

use crate::cli::{DevCommand, RemovalArgs};
use crate::commands::execute;
use crate::context::Context;
use crate::ui;

pub(crate) fn run(
    ctx: &Context,
    command: DevCommand,
    out: &mut dyn Write,
) -> anyhow::Result<ExitCode> {
    let (ecosystems, paths, args): (&[Ecosystem], Vec<PathBuf>, RemovalArgs) = match command {
        DevCommand::Clean { paths, removal } => (&Ecosystem::ALL, paths, removal),
        DevCommand::Rust { paths, removal } => (&[Ecosystem::Rust], paths, removal),
        DevCommand::Node { removal } => (&[Ecosystem::Node], Vec::new(), removal),
        DevCommand::Go { removal } => (&[Ecosystem::Go], Vec::new(), removal),
        DevCommand::Xcode { removal } => (&[Ecosystem::Xcode], Vec::new(), removal),
        DevCommand::Docker { removal } => (&[Ecosystem::Docker], Vec::new(), removal),
        DevCommand::Brew { removal } => (&[Ecosystem::Homebrew], Vec::new(), removal),
    };

    let options = ScanOptions {
        project_roots: project_roots(ctx, paths)?,
        max_depth: ctx.config.dev.max_depth,
    };
    if ecosystems.contains(&Ecosystem::Rust) {
        let shown: Vec<_> = options
            .project_roots
            .iter()
            .map(|p| ui::tilde(p, ctx.dirs.home()))
            .collect();
        writeln!(
            out,
            "Searching for Rust projects in {} (depth {})...",
            shown.join(", "),
            options.max_depth
        )?;
    }
    let scan = nereus_developer::scan(ecosystems, &ctx.dirs, &options);

    for eco in &scan.missing_tools {
        writeln!(out, "{}: not installed, skipped.", eco.label())?;
    }

    // Path-based cleanup first, then tool-based cleanup.
    let code = if scan.plan.is_empty() && !scan.tools.is_empty() {
        ExitCode::SUCCESS
    } else {
        execute::confirm_and_remove(ctx, &scan.plan, scan.allowed_roots.clone(), args, out)?
    };
    if scan.tools.is_empty() {
        return Ok(code);
    }
    let tools_code = run_tools(&scan.tools, args, out)?;
    Ok(if code == ExitCode::SUCCESS {
        tools_code
    } else {
        code
    })
}

fn project_roots(ctx: &Context, paths: Vec<PathBuf>) -> anyhow::Result<Vec<PathBuf>> {
    let home = ctx.dirs.home();
    let roots = if paths.is_empty() {
        ctx.config
            .dev
            .project_roots
            .iter()
            .map(|p| expand_home(p, home))
            .collect()
    } else {
        paths
    };
    let mut roots: Vec<PathBuf> = roots
        .into_iter()
        .map(|p| std::path::absolute(&p))
        .collect::<Result<_, _>>()?;
    if roots.is_empty() {
        roots.push(home.to_path_buf());
    }
    Ok(roots)
}

fn run_tools(
    tools: &[ToolAction],
    args: RemovalArgs,
    out: &mut dyn Write,
) -> anyhow::Result<ExitCode> {
    for action in tools {
        writeln!(
            out,
            "\n{}: {}\n  $ {}",
            action.ecosystem.label(),
            action.description,
            action.command_line()
        )?;
        if args.dry_run
            && let Some(preview) = action.preview_args
        {
            match tool::output(&action.program, preview) {
                Ok(o) if o.status.success() => {
                    for line in String::from_utf8_lossy(&o.stdout).lines() {
                        writeln!(out, "    {line}")?;
                    }
                }
                _ => writeln!(
                    out,
                    "    (preview unavailable; is {} running?)",
                    action.ecosystem.label()
                )?,
            }
        }
    }
    if args.dry_run {
        writeln!(out, "\nDry run: no tool was run.")?;
        return Ok(ExitCode::SUCCESS);
    }
    if !ui::confirm(out, "\nRun the commands above?", args.yes)? {
        writeln!(out, "Cancelled. No tool was run.")?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut failed = false;
    for action in tools {
        out.flush()?;
        let ok = tool::status(&action.program, action.args).is_ok_and(|s| s.success());
        writeln!(
            out,
            "  {}  {}",
            if ok { "done  " } else { "FAILED" },
            action.command_line()
        )?;
        failed |= !ok;
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}
