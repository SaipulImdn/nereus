# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **`nereus clean` no longer guesses from folder names.** An entry is
  removed only when its contents prove what it is: only log and crash report
  files; only Squirrel updater state; a Firefox or Chromium disk cache; only
  Apple's URL cache (`Cache.db`, `fsCachedData`) or a valid `CACHEDIR.TAG`;
  the Go build cache or pip's cache layout (developer caches, opt in with
  `--include developer`). Everything else is reported as **Unrecognized** and
  is never removed, with any flag.
- Web caches are found inside larger folders, so only the cache is removed:
  for example a Firefox profile's `cache2` or Spotify's Chromium `Cache`,
  never Spotify's other data.
- `nereus clean --dry-run` shows how each item was recognized and lists the
  unrecognized entries it keeps.
- `--include media` is removed; `--include all` now means every removable
  category.
- The menu bar shows the unrecognized size as "never removed".

### Fixed

- The menu bar's login item restarts NEREUS after a crash, and a second copy
  exits successfully so launchd does not loop.

## [1.0.0] - 2026-12-11

First feature-complete version, covering roadmap phases 0 to 7.

### Added

- **Dashboard** (`nereus`, `nereus monitor`): interactive terminal UI with
  Overview, Processes, Disks and a read-only Cleanup preview.
- **Menu bar** (`nereus menubar`): live CPU usage next to a trident icon; a
  menu with CPU, memory, disk, battery, temperature, top processes, the
  largest items in the home folder (revealed in Finder on click) and cache
  sizes by category. **Clean Safe Caches…** and **Clean Developer Caches…**
  confirm with a native dialog, remove through the same guarded remover as
  `nereus clean` and report with a notification; media and offline content is
  never removed from the menu bar; nothing opens Terminal. Optional Launch at
  Login.
- **Temperatures**: CPU and battery temperature in `nereus status`, the
  dashboard, the menu bar and `nereus doctor` (from SMC sensors on Intel and
  IOHID sensors on Apple silicon; shown as "not available" when absent).
- **`nereus status`**: CPU, memory, swap, temperature, battery, disks and
  top processes.
- **`nereus clean`**: removes entries in `~/Library/Caches` and
  `~/Library/Logs`, sorted into six categories by how safe they are to
  remove. Developer caches and media/offline content are kept unless added
  with `--include developer|media|all`. macOS system services and configured
  exclusions are always skipped.
- **`nereus analyze [PATH]`**: largest entries and files, walked in parallel.
- **`nereus uninstall [APP]`**: lists applications, or removes one with its
  related files in `~/Library`. Refuses macOS and running applications.
- **`nereus dev`**: `rust`, `node`, `go`, `xcode`, `docker`, `brew` and
  `clean` (all of them).
- **`nereus optimize`**: Quick Look cache reset and Launch Services
  re-registration; DNS flush shown as commands to run with `sudo`.
- **`nereus doctor`**: checks macOS version, disk space, memory, developer
  tools and Full Disk Access.
- Safety model: preview, `--dry-run`, confirmation or `--yes`, Trash by
  default, `--permanent` opt-in, protected locations re-checked before every
  removal, symlinks never followed.
- Configuration sections `[safety]`, `[clean]`, `[analyze]` and `[dev]`.
- Crates `nereus-platform`, `nereus-monitor`, `nereus-cleaner`,
  `nereus-analyzer`, `nereus-uninstaller`, `nereus-developer` and
  `nereus-optimizer`.

### Changed

- Minimum supported Rust version raised to 1.95 to use current releases of
  `sysinfo`, `ratatui` and `plist`.
- Exit code 69 ("not available yet") is gone: every command is implemented.

### Security

- Bundle identifiers read from `Info.plist` are validated, so a hostile
  application cannot make `uninstall` remove paths outside its own data.
- `dev go` only proposes a `GOCACHE` that carries Go's cache markers.

## [0.1.0] - not released

- Phase 0 foundation: workspace, CLI skeleton, configuration, logging, CI,
  security auditing, release workflow and project documentation.
