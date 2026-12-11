//! macOS maintenance tasks.
//!
//! Each [`Task`] is a fixed, well-known macOS maintenance command with an
//! absolute program path and a static argument list. Nothing is built from
//! user input. Tasks that need administrator rights are never run by NEREUS;
//! they are shown to the user as commands to run themselves, so NEREUS never
//! asks for or handles a password.

/// A maintenance task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Task {
    /// Short identifier used on the command line, for example `quicklook`.
    pub id: &'static str,
    /// One-line title.
    pub title: &'static str,
    /// What the task does and when it helps.
    pub description: &'static str,
    /// Commands to run, in order: absolute program path and arguments.
    pub commands: &'static [(&'static str, &'static [&'static str])],
    /// Whether the task needs administrator rights (`sudo`).
    pub requires_admin: bool,
}

impl Task {
    /// The commands as they would be typed in a terminal.
    pub fn command_lines(&self) -> Vec<String> {
        self.commands
            .iter()
            .map(|(program, args)| {
                let prefix = if self.requires_admin { "sudo " } else { "" };
                let mut line = format!("{prefix}{program}");
                for arg in *args {
                    line.push(' ');
                    line.push_str(arg);
                }
                line
            })
            .collect()
    }
}

const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Versions/A/Frameworks/LaunchServices.framework/Versions/A/Support/lsregister";

/// Every task NEREUS knows.
pub const TASKS: [Task; 3] = [
    Task {
        id: "quicklook",
        title: "Reset Quick Look thumbnail cache",
        description: "Fixes missing or stale file previews and thumbnails in Finder.",
        commands: &[("/usr/bin/qlmanage", &["-r", "cache"])],
        requires_admin: false,
    },
    Task {
        id: "launchservices",
        title: "Re-register applications with Launch Services",
        description: "Fixes duplicate entries in \"Open With\" menus and wrong default apps.",
        commands: &[(LSREGISTER, &["-r", "-domain", "local", "-domain", "user"])],
        requires_admin: false,
    },
    Task {
        id: "dns",
        title: "Flush the DNS cache",
        description: "Fixes websites that fail to resolve after a network or DNS change.",
        commands: &[
            ("/usr/bin/dscacheutil", &["-flushcache"]),
            ("/usr/bin/killall", &["-HUP", "mDNSResponder"]),
        ],
        requires_admin: true,
    },
];

/// Looks up a task by id.
pub fn task(id: &str) -> Option<&'static Task> {
    TASKS.iter().find(|t| t.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::path::Path;

    #[test]
    fn ids_are_unique() {
        let ids: HashSet<_> = TASKS.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), TASKS.len());
    }

    #[test]
    fn programs_are_absolute() {
        for task in TASKS {
            for (program, _) in task.commands {
                assert!(Path::new(program).is_absolute(), "{program}");
            }
        }
    }

    #[test]
    fn user_level_programs_exist_on_this_mac() {
        for task in TASKS.iter().filter(|t| !t.requires_admin) {
            for (program, _) in task.commands {
                assert!(Path::new(program).exists(), "{program}");
            }
        }
    }

    #[test]
    fn admin_command_lines_show_sudo() {
        let dns = task("dns").unwrap();
        assert_eq!(
            dns.command_lines()[0],
            "sudo /usr/bin/dscacheutil -flushcache"
        );
        assert!(task("quicklook").unwrap().command_lines()[0].starts_with("/usr/bin/qlmanage"));
        assert!(task("missing").is_none());
    }
}
