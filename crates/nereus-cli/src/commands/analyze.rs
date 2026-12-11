//! `nereus analyze`

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context as _;
use nereus_core::format_bytes;

use crate::context::Context;
use crate::ui;

pub(crate) fn run(
    ctx: &Context,
    path: Option<PathBuf>,
    top: Option<usize>,
    out: &mut dyn Write,
) -> anyhow::Result<ExitCode> {
    let home = ctx.dirs.home();
    let path = path.unwrap_or_else(|| home.to_path_buf());
    let path =
        std::path::absolute(&path).with_context(|| format!("invalid path `{}`", path.display()))?;
    let top = top.unwrap_or(ctx.config.analyze.top);

    writeln!(out, "Analyzing {}...", ui::tilde(&path, home))?;
    let report = nereus_analyzer::analyze(&path, top)?;
    let total = report.total.bytes;

    writeln!(
        out,
        "\n{}: {} in {} files and {} folders",
        ui::tilde(&report.root, home),
        format_bytes(total),
        report.total.files,
        report.total.dirs
    )?;
    if report.total.errors > 0 {
        writeln!(
            out,
            "{} item(s) could not be read (permission denied). Granting Full Disk Access to your terminal makes results complete.",
            report.total.errors
        )?;
    }

    if !report.entries.is_empty() {
        writeln!(out, "\nLargest entries")?;
        for entry in report.entries.iter().take(top) {
            let share = ui::fraction(entry.size, total);
            let name = entry.path.file_name().map_or_else(
                || entry.path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            writeln!(
                out,
                "  {:>9}  {:>5.1}%  {}  {}{}",
                format_bytes(entry.size),
                share * 100.0,
                ui::bar(share, 20),
                name,
                if entry.is_dir { "/" } else { "" }
            )?;
        }
        let rest = report.entries.len().saturating_sub(top);
        if rest > 0 {
            writeln!(out, "  ... and {rest} more")?;
        }
    }

    if !report.largest_files.is_empty() {
        writeln!(out, "\nLargest files")?;
        for file in &report.largest_files {
            writeln!(
                out,
                "  {:>9}  {}",
                format_bytes(file.size),
                ui::tilde(&file.path, home)
            )?;
        }
    }
    Ok(ExitCode::SUCCESS)
}
