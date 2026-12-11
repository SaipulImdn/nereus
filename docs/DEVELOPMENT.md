# Development

## Prerequisites

- macOS 12 or later (Intel or Apple Silicon)
- Xcode Command Line Tools: `xcode-select --install`
- [rustup](https://rustup.rs)

`rust-toolchain.toml` pins the stable channel with `rustfmt` and `clippy` and
both macOS targets. rustup installs them the first time you run `cargo` in the
repository. If your rustup does not install them automatically, run
`rustup toolchain install`.

The minimum supported Rust version (MSRV) is **1.95**, recorded as
`rust-version` in `Cargo.toml` and checked by CI. It follows the newest
dependency (sysinfo 0.40); NEREUS ships as a binary, so current dependencies
matter more than old compilers.

Optional: `cargo install cargo-audit --locked` to run `make audit`.

## Everyday commands

| Command | What it does |
|---|---|
| `make ci` | Format check, Clippy, type check and tests, the same as CI |
| `make fmt` | Format all code |
| `make lint` | Clippy with warnings as errors |
| `make test` | All unit and integration tests |
| `make release` | Release binaries for `x86_64-apple-darwin` and `aarch64-apple-darwin` |
| `make audit` | Check dependencies against the RustSec advisory database |
| `cargo run -- <args>` | Run the CLI, for example `cargo run -- clean --dry-run` |

## Build targets

| Target | Hardware |
|---|---|
| `x86_64-apple-darwin` | Intel Macs |
| `aarch64-apple-darwin` | Apple Silicon Macs |

Either architecture can build both targets with Xcode's toolchain. Binaries
target macOS 12.0, set through `MACOSX_DEPLOYMENT_TARGET` in
`.cargo/config.toml`. To verify a binary:

```sh
file target/aarch64-apple-darwin/release/nereus
otool -l target/aarch64-apple-darwin/release/nereus | grep -A4 LC_BUILD_VERSION
```

## Code standards

The workspace lint table in `Cargo.toml` enforces most of these:

- `unsafe` is forbidden.
- `unwrap`, `expect` and `panic!` are denied in production code and allowed in
  tests (`clippy.toml`).
- Public items need doc comments (`missing_docs`).
- Libraries return typed errors (`thiserror`). The binary adds context with
  `anyhow`.
- Diagnostics go through `tracing` to stderr. Command output goes to stdout.
- Do not add a dependency without explaining why in the pull request.

## Tests

- **Unit tests** sit next to the code in `#[cfg(test)]` modules.
- **CLI end-to-end tests** in `crates/nereus-cli/tests/` run the binary with `HOME` set to a temporary
  directory, so `clean --yes` and `dev rust --yes` act only on the sandbox.
  They never pass `--yes` to `uninstall`, `dev docker`, `dev brew` or
  `dev clean`, which act outside `HOME`.
- **Dashboard tests** render every tab with ratatui's `TestBackend`.
- Tests must never modify the real system. Code that touches the filesystem
  takes paths as parameters so tests can point it at a temporary directory.

To try removal commands by hand without risk, build first and then run the
binary with `HOME` pointing at a scratch directory (running `cargo` itself
with a different `HOME` would hide your Rust toolchain):

```sh
cargo build
HOME=$(mktemp -d) target/debug/nereus clean --dry-run
```

## Logging

Use `-v`, `-vv` or `-vvv` for info, debug or trace output, and `-q` for errors
only. The default comes from `[log] level` in the configuration file.
`NO_COLOR=1` disables colored output.
