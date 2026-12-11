# Architecture

This document describes how NEREUS is organized. It is updated together with
the code: if they disagree, that is a bug.

## Goals that shape the design

1. **Safety first.** Code that can remove files is small, audited in one
   place, testable without touching a real system, and unreachable without an
   explicit user decision.
2. **Front ends are thin.** The CLI and the dashboard parse input and render
   output. Business logic lives in libraries that know nothing about
   terminals.
3. **Platform code is isolated.** Operating-system access lives in
   `nereus-platform`, behind small interfaces that take paths as parameters,
   so tests run against temporary directories.
4. **Discovery is read-only.** Feature crates only *find* things and return
   plain data. Acting on that data is a separate, guarded step.

## Workspace

```text
crates/
├── nereus-cli/          binary `nereus`: arguments, config, logging, commands, dashboard, menu bar
├── nereus-core/         config, removal plans, byte formatting, par_map
├── nereus-platform/     safety guard, remover, disk usage, user dirs, tools, battery
├── nereus-monitor/      CPU, memory, disks, processes (sysinfo) + battery
├── nereus-cleaner/      discovery and safety classification of caches and logs
├── nereus-analyzer/     directory sizes and largest files
├── nereus-uninstaller/  application and related-file discovery
├── nereus-developer/    Rust, Node.js, Go, Xcode paths; Docker and Homebrew actions
└── nereus-optimizer/    fixed macOS maintenance tasks
```

## Dependency direction

```text
                         nereus-cli
                             │
  ┌──────────┬───────────┬───┴────────┬─────────────┬────────────┐
  ▼          ▼           ▼            ▼             ▼            ▼
monitor   cleaner    analyzer    uninstaller    developer    optimizer
  │          │           │            │             │
  └──────────┴─────┬─────┴────────────┴─────────────┘
                   ▼
           nereus-platform
                   │
                   ▼
             nereus-core
```

Rules:

- `nereus-core` depends on no other NEREUS crate.
- Feature crates depend on `nereus-core` and `nereus-platform` only. They
  never depend on each other, on the CLI or on terminal libraries.
  (`nereus-optimizer` is pure data and depends on nothing.)
- Only `nereus-cli` depends on `clap`, `ratatui`, `tao`, `tray-icon` and
  `tracing-subscriber`.
- When a command needs two features (for example, `uninstall` refuses to
  remove a running application), the CLI combines them.

## Data flow of a removal

```text
discovery (feature crate) ──► Plan ──► print plan ──► --dry-run? stop
                                              │
                                     confirm (or --yes)
                                              │
                                              ▼
              Remover::remove(path) ──► SafetyGuard::check(path) ──► rename to Trash
                                                                  or delete
```

A `Plan` (`nereus-core`) is inert data: paths, sizes and categories. The
same plan is printed and executed, so the preview and the real run cannot
disagree.

## Safety model

Safety has two layers: *what* is proposed, and *where* removal is allowed.

**What is proposed.** Commands propose an item only on evidence from its
contents, never from its name alone. `nereus-cleaner` recognizes Apple's URL
cache layout, Firefox and Chromium disk caches, Squirrel updater state,
`CACHEDIR.TAG`, the Go build cache README and pip's layout, and directories
that hold only log files; everything else is `Unrecognized`, which
`Scan::plan` never includes. `nereus dev` follows the same rule (Cargo
`target` directories need `CACHEDIR.TAG` next to a `Cargo.toml`; the Go cache
needs its README and `trim.txt`).

**Where removal is allowed.**

All removals go through `nereus_platform::Remover`, the only code that moves
or deletes user data. Before every single item it calls `SafetyGuard::check`,
which accepts a path only if:

1. it is absolute and has no `..` components;
2. after resolving symlinks in its **parent** directories, it lies strictly
   inside one of the command's allowed roots (for example
   `~/Library/Caches` for `clean`), never equal to a root;
3. it is not inside a protected tree (`/System`, `/usr`, `/bin`, `/sbin`,
   `/Library`, `/opt`, `/Volumes`, parts of `/private`, `~/Library/Keychains`,
   `~/Library/Mail`, `~/Library/Messages`, iCloud Drive and others);
4. it is not a protected folder itself, nor an ancestor of one (`/`,
   `/Applications`, `~`, `~/Library`, `~/Library/Caches`, `~/Documents`,
   `~/Desktop`, `~/Downloads` and others).

The final path component is never followed, so removing a symlink removes
only the link. `std::fs::remove_dir_all` does not follow symlinks inside the
tree. Moving to the Trash uses `rename` into `~/.Trash` with a name that does
not exist yet, so an item already in the Trash is never replaced; across
volumes it fails with a clear message instead of copying.

Discovery adds its own, feature-specific checks:

| Feature | What qualifies |
|---|---|
| `clean` | Entries directly in `~/Library/Caches` and `~/Library/Logs`, except macOS system services, excluded names and empty entries |
| `uninstall` | The `.app` bundle plus `~/Library` items named after a validated bundle identifier (or a distinctive app name). macOS apps (`com.apple.*`) and running apps are refused. Bundle identifiers that are not plain reverse-DNS names are discarded, because they come from a file the app controls |
| `dev rust` | A `target` directory next to a `Cargo.toml` that contains Cargo's `CACHEDIR.TAG` |
| `dev node` | The npm `_cacache`, Yarn, pnpm store and Bun install caches |
| `dev go` | `GOCACHE` inside the home directory, and only if it has Go's `README` and `trim.txt` markers |
| `dev xcode` | Entries in `~/Library/Developer/Xcode/DerivedData` |
| `dev docker`, `dev brew` | Run by the tools themselves: `docker system prune --force`, `brew cleanup` |
| `optimize` | Fixed commands with absolute program paths; tasks that need `sudo` are only displayed |

External programs are started with `std::process::Command` and static
argument lists. Nothing is passed through a shell.

## The dashboard

`nereus` (in a terminal) and `nereus monitor` open a `ratatui` dashboard
with four tabs: Overview, Processes, Disks and Cleanup preview. It refreshes
once per second, runs the cleanup scan on a background thread, and is
**read-only**: it never removes anything. Its state (`tui::app`) is separate
from rendering (`tui::view`), so key handling and every tab are unit-tested
with ratatui's `TestBackend`.

## The menu bar

`nereus menubar` (module `menubar` in `nereus-cli`) shows a status item using
`tray-icon` on a `tao` event loop with the *accessory* activation policy, so
there is no Dock icon. It refreshes its figures every two seconds, measures
reclaimable cache space every fifteen minutes and analyzes the home folder
every hour on background threads. A lock
file in `~/Library/Application Support/nereus` keeps a single instance.

Nothing in the menu bar opens Terminal. **Clean Safe Caches…** and
**Clean Developer Caches…** run on a
background thread: it scans, asks with a native dialog (`osascript display
dialog`, with all text passed as script arguments so file names cannot inject
AppleScript), removes through the same guarded `Remover` as `nereus clean`,
and posts a notification. "Largest in Home" rows reveal items in Finder with
`open -R`. The optional login item is a user LaunchAgent that runs
`nereus menubar --foreground`.

## Concurrency

NEREUS has no async runtime. Measuring disk usage is dominated by file system
latency, so `nereus_core::par_map` walks independent directories on scoped
standard-library threads (one per CPU core). This is used by `clean`,
`analyze`, `uninstall` and `dev`. The dashboard uses one background thread
for its cleanup scan.

## Disk usage semantics

Sizes are allocated blocks (like `du`), not file lengths. Walks do not follow
symlinks, do not enter other volumes, and count hard-linked files once. APFS
clones share blocks, so sizes of cloned files can overstate what removal
frees.
