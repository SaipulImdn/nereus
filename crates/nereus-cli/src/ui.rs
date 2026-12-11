//! Plain-text output helpers shared by commands.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;

use anyhow::{Context as _, bail};
use nereus_core::{Plan, RemovalMode, format_bytes};

/// Shows `path` with the home directory abbreviated to `~`.
pub(crate) fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// A horizontal bar `width` characters wide, filled to `fraction` (0 to 1).
pub(crate) fn bar(fraction: f64, width: usize) -> String {
    let fraction = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let filled = ((fraction * width as f64).round() as usize).min(width);
    format!("{}{}", "█".repeat(filled), "░".repeat(width - filled))
}

/// `part / whole` as a fraction, 0 when `whole` is 0.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn fraction(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64
    }
}

/// Formats temperatures, for example "CPU 62°C · battery 35°C".
pub(crate) fn temperatures(t: &nereus_monitor::Temperatures) -> String {
    let mut parts = Vec::new();
    if let Some(cpu) = t.cpu {
        parts.push(format!("CPU {cpu:.0}°C"));
    }
    if let Some(battery) = t.battery {
        parts.push(format!("battery {battery:.0}°C"));
    }
    if parts.is_empty() {
        "not available".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// Prints a plan grouped by category, with subtotals and a total.
pub(crate) fn print_plan(out: &mut dyn Write, plan: &Plan, home: &Path) -> io::Result<()> {
    let mut current: Option<&str> = None;
    for item in &plan.items {
        if current != Some(item.category.as_str()) {
            let subtotal: u64 = plan
                .items
                .iter()
                .filter(|i| i.category == item.category)
                .map(|i| i.size)
                .sum();
            writeln!(out, "\n{}  ({})", item.category, format_bytes(subtotal))?;
            current = Some(item.category.as_str());
        }
        writeln!(
            out,
            "  {:>9}  {}",
            format_bytes(item.size),
            tilde(&item.path, home)
        )?;
    }
    writeln!(
        out,
        "\nTotal: {} item{}, {}",
        plan.len(),
        if plan.len() == 1 { "" } else { "s" },
        format_bytes(plan.total_size())
    )
}

/// Describes where removed items go.
pub(crate) fn removal_phrase(mode: RemovalMode) -> &'static str {
    match mode {
        RemovalMode::Trash => "moved to the Trash",
        RemovalMode::Permanent => "deleted permanently (this cannot be undone)",
    }
}

/// Asks a yes/no question on the terminal. `assume_yes` skips the prompt.
///
/// Refuses to continue without `--yes` when stdin is not a terminal, so a
/// script can never remove files by accident.
pub(crate) fn confirm(
    out: &mut dyn Write,
    question: &str,
    assume_yes: bool,
) -> anyhow::Result<bool> {
    if assume_yes {
        return Ok(true);
    }
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        bail!("not running in a terminal; pass --yes to confirm, or --dry-run to preview");
    }
    write!(out, "{question} [y/N] ")?;
    out.flush()?;
    let mut answer = String::new();
    stdin
        .lock()
        .read_line(&mut answer)
        .context("failed to read answer")?;
    Ok(parse_yes(&answer))
}

fn parse_yes(answer: &str) -> bool {
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abbreviates_home() {
        let home = Path::new("/Users/me");
        assert_eq!(tilde(Path::new("/Users/me/Library"), home), "~/Library");
        assert_eq!(tilde(home, home), "~");
        assert_eq!(
            tilde(Path::new("/Applications/X.app"), home),
            "/Applications/X.app"
        );
    }

    #[test]
    fn formats_temperatures() {
        let mut t = nereus_monitor::Temperatures::default();
        assert_eq!(temperatures(&t), "not available");
        t.cpu = Some(61.6);
        t.battery = Some(35.2);
        assert_eq!(temperatures(&t), "CPU 62°C · battery 35°C");
    }

    #[test]
    fn draws_bars() {
        assert_eq!(bar(0.5, 4), "██░░");
        assert_eq!(bar(2.0, 3), "███");
        assert_eq!(bar(f64::NAN, 2), "░░");
    }

    #[test]
    fn only_explicit_yes_confirms() {
        assert!(parse_yes("y\n"));
        assert!(parse_yes(" YES "));
        assert!(!parse_yes("\n"));
        assert!(!parse_yes("n"));
        assert!(!parse_yes("yep"));
    }

    #[test]
    fn prints_grouped_plan() {
        let mut plan = Plan::new();
        plan.push("/Users/me/Library/Caches/a".into(), 2000, "User caches");
        plan.push("/Users/me/Library/Logs/b".into(), 1000, "User logs");
        let mut out = Vec::new();
        print_plan(&mut out, &plan, Path::new("/Users/me")).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("User caches  (2.0 KB)"));
        assert!(text.contains("~/Library/Caches/a"));
        assert!(text.contains("Total: 2 items, 3.0 KB"));
    }
}
