//! `nereus doctor`

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use nereus_core::format_bytes;
use nereus_monitor::{Monitor, ProcessOrder};
use nereus_platform::{system, tool};

use crate::context::Context;

/// Result of one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Ok,
    Info,
    Warn,
    Fail,
}

struct Check {
    level: Level,
    name: &'static str,
    detail: String,
}

pub(crate) fn run(ctx: &Context, out: &mut dyn Write) -> anyhow::Result<ExitCode> {
    let checks = collect(ctx);
    for check in &checks {
        let mark = match check.level {
            Level::Ok => "  ok  ",
            Level::Info => " info ",
            Level::Warn => " warn ",
            Level::Fail => " FAIL ",
        };
        writeln!(out, "[{mark}] {:<22} {}", check.name, check.detail)?;
    }
    let failures = checks.iter().filter(|c| c.level == Level::Fail).count();
    let warnings = checks.iter().filter(|c| c.level == Level::Warn).count();
    writeln!(out, "\n{failures} problem(s), {warnings} warning(s).")?;
    Ok(if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn collect(ctx: &Context) -> Vec<Check> {
    let mut checks = Vec::new();
    let mut add = |level, name, detail: String| {
        checks.push(Check {
            level,
            name,
            detail,
        })
    };

    match system::macos_version() {
        Some(v) if major(&v).is_some_and(|m| m >= 12) => add(Level::Ok, "macOS version", v),
        Some(v) => add(
            Level::Fail,
            "macOS version",
            format!("{v}; NEREUS supports macOS 12 or later"),
        ),
        None => add(
            Level::Warn,
            "macOS version",
            "could not be determined".into(),
        ),
    }
    add(Level::Info, "Architecture", std::env::consts::ARCH.into());
    add(Level::Ok, "Configuration", "valid".into());

    let trash = ctx.dirs.trash();
    if trash.is_dir() {
        add(Level::Ok, "Trash", "available".into());
    } else {
        add(
            Level::Warn,
            "Trash",
            format!(
                "{} not found; it will be created when needed",
                trash.display()
            ),
        );
    }

    match Monitor::new() {
        Ok(monitor) => {
            let s = monitor.snapshot(0, ProcessOrder::Cpu);
            if let Some(root) = s.disks.iter().find(|d| d.mount_point == Path::new("/")) {
                let free = crate::ui::fraction(root.available, root.total);
                let detail = format!(
                    "{} free ({:.0}%)",
                    format_bytes(root.available),
                    free * 100.0
                );
                let level = if free < 0.05 {
                    Level::Fail
                } else if free < 0.10 {
                    Level::Warn
                } else {
                    Level::Ok
                };
                add(level, "Startup disk space", detail);
            }
            match s.temperatures.cpu {
                Some(cpu) => {
                    let level = if cpu >= 95.0 { Level::Warn } else { Level::Ok };
                    add(level, "CPU temperature", format!("{cpu:.0}°C"));
                }
                None => add(Level::Info, "CPU temperature", "no sensor available".into()),
            }
            let used = crate::ui::fraction(s.memory.used, s.memory.total);
            let level = if used > 0.95 { Level::Warn } else { Level::Ok };
            add(level, "Memory", format!("{:.0}% in use", used * 100.0));
        }
        Err(error) => add(Level::Warn, "System information", format!("{error:#}")),
    }

    match tool::stdout(Path::new("/usr/bin/xcode-select"), &["-p"]) {
        Some(path) => add(Level::Ok, "Command Line Tools", path),
        None => add(
            Level::Info,
            "Command Line Tools",
            "not installed (xcode-select --install)".into(),
        ),
    }
    for (name, label) in [
        ("brew", "Homebrew"),
        ("docker", "Docker"),
        ("cargo", "Cargo"),
        ("go", "Go"),
        ("npm", "npm"),
    ] {
        match tool::find(name) {
            Some(path) => add(Level::Ok, label, path.display().to_string()),
            None => add(Level::Info, label, "not installed".into()),
        }
    }

    // Reading a TCC-protected folder tells whether Full Disk Access is granted.
    let protected = ctx.dirs.library().join("Safari");
    let fda = std::fs::read_dir(&protected).is_ok();
    add(
        Level::Info,
        "Full Disk Access",
        if fda {
            "granted".into()
        } else {
            "not granted; some sizes may be incomplete (optional)".into()
        },
    );
    checks
}

fn major(version: &str) -> Option<u32> {
    version.split('.').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_major_version() {
        assert_eq!(major("15.2"), Some(15));
        assert_eq!(major("12"), Some(12));
        assert_eq!(major("x"), None);
    }
}
