//! `nereus clean`

use std::io::Write;
use std::process::ExitCode;

use nereus_cleaner::{Category, Scan};
use nereus_core::format_bytes;

use crate::cli::{IncludeCategory, RemovalArgs};
use crate::commands::execute;
use crate::context::Context;

pub(crate) fn run(
    ctx: &Context,
    include: &[IncludeCategory],
    args: RemovalArgs,
    out: &mut dyn Write,
) -> anyhow::Result<ExitCode> {
    writeln!(out, "Scanning caches and logs...")?;
    let scan = nereus_cleaner::scan(&ctx.dirs, &ctx.config.clean.exclude);
    let selected = selected_categories(include);
    let plan = scan.plan(&selected);
    let code = execute::confirm_and_remove(
        ctx,
        &plan,
        nereus_cleaner::allowed_roots(&ctx.dirs),
        args,
        out,
    )?;
    print_kept(&scan, &selected, out)?;
    Ok(code)
}

/// The default categories plus whatever `--include` adds.
pub(crate) fn selected_categories(include: &[IncludeCategory]) -> Vec<Category> {
    let mut selected = Category::DEFAULT.to_vec();
    for extra in include {
        match extra {
            IncludeCategory::Developer => selected.push(Category::Developer),
            IncludeCategory::Media => selected.push(Category::Media),
            IncludeCategory::All => selected.extend(Category::ALL),
        }
    }
    selected.sort();
    selected.dedup();
    selected
}

/// Lists the categories that were found but kept, and how to include them.
fn print_kept(scan: &Scan, selected: &[Category], out: &mut dyn Write) -> std::io::Result<()> {
    let kept: Vec<_> = scan
        .totals()
        .into_iter()
        .filter(|(category, _, _)| !selected.contains(category))
        .collect();
    if kept.is_empty() {
        return Ok(());
    }
    writeln!(out, "\nKept (not removed):")?;
    for (category, count, bytes) in kept {
        let flag = match category {
            Category::Developer => "--include developer",
            Category::Media => "--include media",
            _ => "--include all",
        };
        writeln!(
            out,
            "  {:<26} {:>9}  {count} item(s): {}. Add {flag} to remove.",
            category.label(),
            format_bytes(bytes),
            category.impact()
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_selection_keeps_developer_and_media() {
        let selected = selected_categories(&[]);
        assert_eq!(selected, Category::DEFAULT);
        assert!(selected_categories(&[IncludeCategory::Developer]).contains(&Category::Developer));
        assert!(!selected_categories(&[IncludeCategory::Developer]).contains(&Category::Media));
        assert_eq!(selected_categories(&[IncludeCategory::All]), Category::ALL);
    }
}
