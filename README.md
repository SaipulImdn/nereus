# NEREUS

**Explore. Inspect. Optimize.**

NEREUS is an open-source macOS system utility and developer toolkit written in
Rust. It brings system cleanup, disk analysis, application uninstallation,
system monitoring and developer environment cleanup together in one small,
fast command-line tool with an interactive terminal dashboard.

[![CI](https://github.com/SaipulImdn/nereus/actions/workflows/ci.yml/badge.svg)](https://github.com/SaipulImdn/nereus/actions/workflows/ci.yml)
[![Security](https://github.com/SaipulImdn/nereus/actions/workflows/security.yml/badge.svg)](https://github.com/SaipulImdn/nereus/actions/workflows/security.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

## Safety first

NEREUS removes files on your Mac, so it is built to be predictable:

- **Preview before anything happens.** Every command that removes files
  prints the complete list with sizes first. `--dry-run` stops there.
- **Explicit confirmation.** NEREUS asks before removing anything. In scripts
  it refuses to run without `--yes`.
- **Trash by default.** Removed items are moved to the Trash, so you can put
  them back. Permanent deletion is opt-in (`--permanent`, or
  `removal = "permanent"` in the config).
- **Protected locations.** System folders (`/System`, `/usr`, `/Library` and
  others), your personal folders, Keychains, Mail, Messages and iCloud Drive
  are never removed. Each item is checked again immediately before removal,
  and symlinks are never followed.
- **No root, no shell.** NEREUS runs as your user, never asks for your
  password, and starts external tools without a shell.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#safety-model) for details.

## Features

| Command | What it does |
|---|---|
| `nereus` | Interactive dashboard: overview, processes, disks and a cleanup preview |
| `nereus monitor` | The dashboard, live |
| `nereus menubar` | NEREUS in the macOS menu bar: live CPU, memory, disk, battery, temperature, top processes, largest home items, and cache cleanup with a native confirmation |
| `nereus status` | One-shot overview: CPU, memory, temperature, battery, disks and top processes |
| `nereus clean` | Remove caches (`~/Library/Caches`) and logs (`~/Library/Logs`) whose contents prove they are safe to remove; developer caches only with `--include developer` |
| `nereus analyze [PATH]` | Largest folders and files below a directory |
| `nereus uninstall [APP]` | List applications, or remove one together with its files in `~/Library` |
| `nereus dev rust` | Remove Rust `target` directories (only real Cargo build output) |
| `nereus dev node` | Clear npm, Yarn, pnpm and Bun caches |
| `nereus dev go` | Clear the Go build cache |
| `nereus dev xcode` | Clear Xcode DerivedData |
| `nereus dev docker` | `docker system prune` (keeps volumes) |
| `nereus dev brew` | `brew cleanup` |
| `nereus dev clean` | All of the developer cleanups above |
| `nereus optimize` | Maintenance: reset Quick Look cache, re-register apps with Launch Services; shows DNS flush commands to run yourself |
| `nereus doctor` | Check macOS version, disk space, installed tools and permissions |

`nereus clean` does not guess from folder names. It removes an entry only
when the entry's contents prove what it is:

| Proof found on disk | Category | Removed |
|---|---|---|
| Every file is a log or crash report (`.log`, `.ips`, `.diag`, …) | Logs & crash reports | by default |
| Only Squirrel updater state (`ShipItState.plist`, `ShipIt_*.log`) | Updater leftovers | by default |
| A Firefox (`cache2/entries`) or Chromium (`Cache/index`, `Cache_Data/`) disk cache | Web caches | by default |
| Only Apple's URL cache (`Cache.db`, `fsCachedData`), or a valid `CACHEDIR.TAG` | App caches | by default |
| The Go build cache (`README` from the Go toolchain and `trim.txt`), or pip's cache layout | Developer caches | with `--include developer` |
| Anything else | Unrecognized | **never** |

Web caches are found inside other folders too: for Firefox only the
profile's `cache2` folder is removed, and for an app built on Chromium (such
as Spotify) only its `Cache` folder, never its other data.

`nereus clean --dry-run` shows how each item was recognized and lists the
unrecognized entries it keeps. It never touches caches of macOS itself
(`com.apple.*` and other system services), empty entries, or anything you
list in `[clean] exclude`.

## Screenshots

_A screenshot or recording of the dashboard will be added here._

## Requirements

- macOS 12 (Monterey) or later
- Intel (`x86_64-apple-darwin`) or Apple Silicon (`aarch64-apple-darwin`)

## Installation

**Homebrew**:

```sh
brew install SaipulImdn/tap/nereus
```

**GitHub Releases**: download `nereus-v<version>-<target>.tar.gz` for your
architecture from the [releases page](https://github.com/SaipulImdn/nereus/releases),
check it against `SHA256SUMS`, and put `nereus` on your `PATH`.

**From source** (requires [Rust](https://rustup.rs) 1.95 or later):

```sh
git clone https://github.com/SaipulImdn/nereus.git
cd nereus
cargo install --path crates/nereus-cli --locked
```

## Usage

```sh
nereus                              # dashboard (press q to quit)
nereus status                       # quick overview

nereus clean --dry-run              # see what would be removed
nereus clean                        # review, confirm, move to Trash

nereus analyze ~/Downloads --top 20
nereus uninstall                    # list applications
nereus uninstall "Some App" --dry-run

nereus dev rust --path ~/code --dry-run
nereus dev clean                    # every developer cleanup, one confirmation each
nereus optimize --list
nereus doctor
```

Global options: `--config <PATH>`, `-v` / `-vv` / `-vvv` for more logging,
`-q` for errors only. Removal options: `--dry-run`, `-y/--yes`, `--permanent`.

### Menu bar

```sh
nereus menubar                      # adds the icon and returns; closing the terminal keeps it
nereus menubar --disable-login      # stop starting it at login
```

The menu shows live CPU, memory, disk, battery and temperature figures, the busiest
processes, the largest items in your home folder (click one to reveal it in
Finder) and how much space caches use. Nothing opens Terminal.

**Clean Safe Caches…** removes the default categories of `nereus clean`
(logs, updater leftovers, web and app caches). **Clean Developer
Caches…** is separate. Both show a native confirmation dialog with totals per
category and the largest items, remove only after you confirm (to the Trash by
default), and report the result in a notification. Unrecognized entries are
never removed.

**Launch at Login** installs a login item
(`~/Library/LaunchAgents/io.github.saipulimdn.nereus.menubar.plist`) that
starts NEREUS whenever you log in, including after a restart or shutdown.
If NEREUS crashes, launchd starts it again; choosing **Quit NEREUS** stops it
until the next login. The login item points at the `nereus` you are running;
toggle it off and on again after
moving or reinstalling NEREUS. macOS may show a "background item added"
notification the first time.

### Exit codes

| Code | Meaning |
|---|---|
| `0` | Success, including a dry run or a cancelled confirmation |
| `1` | Error, or some items could not be removed |
| `2` | Invalid command-line usage |

### Configuration

NEREUS works without a configuration file. To customize it, copy
[`configs/nereus.example.toml`](configs/nereus.example.toml) to
`~/.config/nereus/config.toml` (or `$XDG_CONFIG_HOME/nereus/config.toml`), or
pass `--config <PATH>`. It controls the removal mode, excluded cache names,
the number of entries `analyze` lists, and where `dev rust` searches. Unknown
keys are rejected so typos are reported.

### Full Disk Access

NEREUS works without special permissions. Some folders are protected by macOS
privacy controls, so without Full Disk Access a few sizes may be incomplete;
`nereus analyze` tells you when that happens. You can grant your terminal
Full Disk Access in System Settings → Privacy & Security.

## Building

```sh
cargo build --release               # for your Mac
make release                        # Intel and Apple Silicon binaries
```

Binaries target macOS 12.0 and are written to `target/<target>/release/nereus`.

## Development

```sh
make ci      # format check, Clippy, type check and tests, the same as CI
make help    # list all developer shortcuts
```

See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) and
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Roadmap

All phases of the initial roadmap are implemented:

| Phase | Focus | Status |
|---|---|---|
| 0 | Foundation: workspace, CLI, configuration, logging, CI, docs | ✅ |
| 1 | CLI and TUI: interactive dashboard, navigation, status overview | ✅ |
| 2 | System inspection: CPU, memory, disks, processes, battery | ✅ |
| 3 | Cleaner engine: caches, logs, dry-run, safety checks | ✅ |
| 4 | Disk analyzer: directory sizes, large files | ✅ |
| 5 | Application uninstaller: discovery, related files, safe removal | ✅ |
| 6 | Developer toolkit: Rust, Node.js, Go, Xcode, Docker, Homebrew | ✅ |
| 7 | Hardening, packaging, Homebrew formula, v1.0.0 | ✅ code ready; release not yet published |

Ideas for later: JSON output for scripting, code signing and notarization,
more developer ecosystems (Python, Gradle, CocoaPods), and an interactive
selection of individual cleanup items.

## Contributing

Contributions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) and
the [Code of Conduct](CODE_OF_CONDUCT.md). To report a security issue, see
[SECURITY.md](SECURITY.md) and do not open a public issue.

## Acknowledgements

NEREUS is inspired by [Mole](https://github.com/tw93/mole). It is an
independent project with its own design and implementation.

## License

[MIT](LICENSE)
