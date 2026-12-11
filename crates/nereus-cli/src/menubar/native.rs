//! Native macOS dialogs, notifications and Finder integration.
//!
//! These use `osascript` and `open`, which ship with macOS, so no extra
//! dependency is needed. Text is passed as script *arguments* (`argv`), never
//! spliced into the script source, so file names cannot inject AppleScript.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

const OSASCRIPT: &str = "/usr/bin/osascript";

/// Shows a modal confirmation dialog. Returns `true` only if the user chose
/// `confirm_button`; Cancel, Escape or closing the dialog return `false`.
pub(crate) fn confirm(title: &str, message: &str, confirm_button: &str) -> io::Result<bool> {
    let script = [
        "on run argv",
        "activate",
        "set answer to display dialog (item 2 of argv) with title (item 1 of argv) \
         buttons {\"Cancel\", (item 3 of argv)} default button \"Cancel\" \
         cancel button \"Cancel\" with icon caution",
        "return button returned of answer",
        "end run",
    ];
    let output = osascript(&script, &[title, message, confirm_button])?;
    // Cancel makes `display dialog` fail with error -128 and a non-zero exit.
    Ok(output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == confirm_button)
}

/// Posts a notification in Notification Center.
pub(crate) fn notify(title: &str, message: &str) -> io::Result<()> {
    let script = [
        "on run argv",
        "display notification (item 2 of argv) with title (item 1 of argv)",
        "end run",
    ];
    osascript(&script, &[title, message]).map(|_| ())
}

/// Opens a Finder window with `path` selected.
pub(crate) fn reveal_in_finder(path: &Path) -> io::Result<()> {
    Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|_| ())
}

fn osascript(lines: &[&str], args: &[&str]) -> io::Result<std::process::Output> {
    let mut command = Command::new(OSASCRIPT);
    for line in lines {
        command.arg("-e").arg(line);
    }
    command.args(args).stdin(Stdio::null()).output()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_data_not_script() {
        // A hostile "file name" is echoed back verbatim instead of executing.
        let hostile = "\" & (do shell script \"echo pwned\") & \"";
        let out = osascript(
            &["on run argv", "return item 1 of argv", "end run"],
            &[hostile],
        )
        .unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), hostile);
    }
}
