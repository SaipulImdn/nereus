//! Executes removal plans after confirmation.

use std::io::Write;
use std::process::ExitCode;

use nereus_core::{Plan, RemovalMode, format_bytes};
use nereus_platform::{Remover, SafetyGuard};

use crate::cli::RemovalArgs;
use crate::context::Context;
use crate::ui;

/// Shows `plan`, and unless this is a dry run, asks and removes it.
///
/// `allowed_roots` bounds what the [`SafetyGuard`] accepts; every item is
/// re-checked immediately before removal.
pub(crate) fn confirm_and_remove(
    ctx: &Context,
    plan: &Plan,
    allowed_roots: Vec<std::path::PathBuf>,
    args: RemovalArgs,
    out: &mut dyn Write,
) -> anyhow::Result<ExitCode> {
    let home = ctx.dirs.home();
    if plan.is_empty() {
        writeln!(out, "Nothing to remove.")?;
        return Ok(ExitCode::SUCCESS);
    }
    ui::print_plan(out, plan, home)?;

    let mode = ctx.removal_mode(args);
    if args.dry_run {
        writeln!(
            out,
            "\nDry run: nothing was changed. Without --dry-run these items would be {}.",
            ui::removal_phrase(mode)
        )?;
        return Ok(ExitCode::SUCCESS);
    }

    let question = format!(
        "\nThese items will be {}. Continue?",
        ui::removal_phrase(mode)
    );
    if !ui::confirm(out, &question, args.yes)? {
        writeln!(out, "Cancelled. Nothing was changed.")?;
        return Ok(ExitCode::SUCCESS);
    }

    let guard = SafetyGuard::macos(home, allowed_roots);
    let remover = Remover::new(guard, mode, ctx.dirs.trash());
    let summary = remove_all(&remover, plan, home, out)?;
    summary.print(mode, out)?;
    Ok(if summary.failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Outcome of executing a plan.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    pub(crate) removed: usize,
    pub(crate) bytes: u64,
    pub(crate) failed: usize,
}

impl Summary {
    fn print(&self, mode: RemovalMode, out: &mut dyn Write) -> std::io::Result<()> {
        let verb = match mode {
            RemovalMode::Trash => "Moved to the Trash",
            RemovalMode::Permanent => "Deleted",
        };
        writeln!(
            out,
            "\n{verb}: {} item(s), {}.",
            self.removed,
            format_bytes(self.bytes)
        )?;
        if mode == RemovalMode::Trash && self.removed > 0 {
            writeln!(
                out,
                "Empty the Trash to free the space, or put items back from it if needed."
            )?;
        }
        if self.failed > 0 {
            writeln!(
                out,
                "{} item(s) could not be removed; see the messages above.",
                self.failed
            )?;
        }
        Ok(())
    }
}

/// Removes every item, continuing past failures.
pub(crate) fn remove_all(
    remover: &Remover,
    plan: &Plan,
    home: &std::path::Path,
    out: &mut dyn Write,
) -> std::io::Result<Summary> {
    let mut summary = Summary::default();
    for item in &plan.items {
        let shown = ui::tilde(&item.path, home);
        match remover.remove(&item.path) {
            Ok(_) => {
                summary.removed += 1;
                summary.bytes += item.size;
                writeln!(out, "  removed  {shown}")?;
            }
            Err(error) => {
                summary.failed += 1;
                tracing::warn!(path = %item.path.display(), "removal failed");
                writeln!(out, "  FAILED   {shown}: {:#}", anyhow::Error::from(error))?;
            }
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nereus_platform::Protection;
    use std::fs;

    #[test]
    fn removes_items_and_reports_failures() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let allowed = root.join("allowed");
        fs::create_dir_all(allowed.join("a")).unwrap();
        fs::write(allowed.join("a/f"), b"x").unwrap();
        fs::write(root.join("outside"), b"x").unwrap();

        let mut plan = Plan::new();
        plan.push(allowed.join("a"), 10, "Test");
        plan.push(root.join("outside"), 5, "Test");

        let guard = SafetyGuard::new([allowed.clone()], Protection::default());
        let remover = Remover::new(guard, RemovalMode::Permanent, root.join("Trash"));
        let mut out = Vec::new();
        let summary = remove_all(&remover, &plan, &root, &mut out).unwrap();

        assert_eq!(
            summary,
            Summary {
                removed: 1,
                bytes: 10,
                failed: 1
            }
        );
        assert!(!allowed.join("a").exists());
        assert!(root.join("outside").exists());
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("FAILED"), "{text}");
    }
}
