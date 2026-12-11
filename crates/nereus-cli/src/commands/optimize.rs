//! `nereus optimize`

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use anyhow::bail;
use nereus_optimizer::{TASKS, Task};
use nereus_platform::tool;

use crate::ui;

pub(crate) fn run(
    ids: &[String],
    list: bool,
    dry_run: bool,
    yes: bool,
    out: &mut dyn Write,
) -> anyhow::Result<ExitCode> {
    if list {
        for task in &TASKS {
            let admin = if task.requires_admin {
                "  [needs administrator]"
            } else {
                ""
            };
            writeln!(
                out,
                "{:<16} {}{admin}\n{:<16} {}",
                task.id, task.title, "", task.description
            )?;
        }
        return Ok(ExitCode::SUCCESS);
    }

    let selected = select(ids)?;
    let (admin, user): (Vec<&Task>, Vec<&Task>) =
        selected.into_iter().partition(|t| t.requires_admin);

    for task in &user {
        writeln!(out, "• {}\n  {}", task.title, task.description)?;
        for line in task.command_lines() {
            writeln!(out, "  $ {line}")?;
        }
    }
    if !admin.is_empty() {
        writeln!(
            out,
            "\nThese tasks need administrator rights. NEREUS never asks for your password; run them yourself if needed:"
        )?;
        for task in &admin {
            writeln!(out, "• {}", task.title)?;
            for line in task.command_lines() {
                writeln!(out, "  $ {line}")?;
            }
        }
    }
    if user.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    if dry_run {
        writeln!(out, "\nDry run: nothing was run.")?;
        return Ok(ExitCode::SUCCESS);
    }
    if !ui::confirm(out, "\nRun the tasks above?", yes)? {
        writeln!(out, "Cancelled. Nothing was run.")?;
        return Ok(ExitCode::SUCCESS);
    }

    let mut failed = 0;
    for task in &user {
        let ok = task.commands.iter().all(|(program, args)| {
            tool::output(Path::new(program), args).is_ok_and(|o| o.status.success())
        });
        writeln!(
            out,
            "  {}  {}",
            if ok { "done  " } else { "FAILED" },
            task.title
        )?;
        if !ok {
            failed += 1;
        }
    }
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// The tasks named in `ids`, or every task when `ids` is empty.
fn select(ids: &[String]) -> anyhow::Result<Vec<&'static Task>> {
    if ids.is_empty() {
        return Ok(TASKS.iter().collect());
    }
    ids.iter()
        .map(|id| match nereus_optimizer::task(id) {
            Some(task) => Ok(task),
            None => bail!("unknown task `{id}`; run `nereus optimize --list`"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_all_or_named_tasks() {
        assert_eq!(select(&[]).unwrap().len(), TASKS.len());
        assert_eq!(select(&["dns".into()]).unwrap()[0].id, "dns");
        assert!(select(&["nope".into()]).is_err());
    }
}
