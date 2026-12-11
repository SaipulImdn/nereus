//! `nereus clean`

use std::io::Write;
use std::process::ExitCode;

use nereus_cleaner::{Category, Scan};
use nereus_core::format_bytes;

use crate::cli::{IncludeCategory, RemovalArgs};
use crate::commands::execute;
use crate::context::Context;
use crate::ui;

/// Unrecognized entries listed by name before summarizing the rest.
const KEPT_LISTED: usize = 10;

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
    if args.dry_run {
        print_evidence(&scan, &selected, out)?;
    }
    let code = execute::confirm_and_remove(
        ctx,
        &plan,
        nereus_cleaner::allowed_roots(&ctx.dirs),
        args,
        out,
    )?;
    print_kept(&scan, &selected, ctx.dirs.home(), out)?;
    Ok(code)
}

/// The default categories plus whatever `--include` adds. Never includes
/// unrecognized entries.
pub(crate) fn selected_categories(include: &[IncludeCategory]) -> Vec<Category> {
    let mut selected = Category::DEFAULT.to_vec();
    for extra in include {
        match extra {
            IncludeCategory::Developer => selected.push(Category::Developer),
            IncludeCategory::All => selected.extend(Category::REMOVABLE),
        }
    }
    selected.sort();
    selected.dedup();
    selected
}

/// How each selected entry was recognized, grouped by evidence.
fn print_evidence(scan: &Scan, selected: &[Category], out: &mut dyn Write) -> std::io::Result<()> {
    let mut groups: Vec<(&str, usize)> = Vec::new();
    for found in scan.found.iter().filter(|f| selected.contains(&f.category)) {
        match groups
            .iter_mut()
            .find(|(evidence, _)| *evidence == found.evidence)
        {
            Some((_, count)) => *count += 1,
            None => groups.push((found.evidence, 1)),
        }
    }
    if groups.is_empty() {
        return Ok(());
    }
    writeln!(out, "\nHow each item was recognized:")?;
    for (evidence, count) in groups {
        writeln!(out, "  {count:>3} × {evidence}")?;
    }
    Ok(())
}

/// Lists what was found but kept, and why.
fn print_kept(
    scan: &Scan,
    selected: &[Category],
    home: &std::path::Path,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    let developer: Vec<_> = if selected.contains(&Category::Developer) {
        Vec::new()
    } else {
        scan.in_category(Category::Developer).collect()
    };
    let unrecognized: Vec<_> = scan.in_category(Category::Unrecognized).collect();
    if developer.is_empty() && unrecognized.is_empty() {
        return Ok(());
    }
    writeln!(out, "\nKept (not removed):")?;
    if !developer.is_empty() {
        let bytes: u64 = developer.iter().map(|f| f.item.size).sum();
        writeln!(
            out,
            "  {} {} ({} item(s)): {}. Add --include developer to remove.",
            Category::Developer.label(),
            format_bytes(bytes),
            developer.len(),
            Category::Developer.impact()
        )?;
    }
    if !unrecognized.is_empty() {
        let bytes: u64 = unrecognized.iter().map(|f| f.item.size).sum();
        writeln!(
            out,
            "  {} {} ({} item(s)): NEREUS never removes these, because it cannot prove they hold only cache data:",
            Category::Unrecognized.label(),
            format_bytes(bytes),
            unrecognized.len()
        )?;
        let mut largest = unrecognized.clone();
        largest.sort_by_key(|f| std::cmp::Reverse(f.item.size));
        for found in largest.iter().take(KEPT_LISTED) {
            writeln!(
                out,
                "    {:>10}  {}",
                format_bytes(found.item.size),
                ui::tilde(&found.item.path, home)
            )?;
        }
        if largest.len() > KEPT_LISTED {
            writeln!(out, "    …and {} more", largest.len() - KEPT_LISTED)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_never_contains_unrecognized() {
        assert_eq!(selected_categories(&[]), Category::DEFAULT);
        assert!(selected_categories(&[IncludeCategory::Developer]).contains(&Category::Developer));
        let all = selected_categories(&[IncludeCategory::All]);
        assert_eq!(all, Category::REMOVABLE);
        assert!(!all.contains(&Category::Unrecognized));
    }
}
