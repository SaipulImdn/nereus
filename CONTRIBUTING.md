# Contributing to NEREUS

Thank you for your interest in NEREUS. Bug reports, ideas, documentation and
code are all welcome.

By participating you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Before you start

- **Security issues** must not be reported in public issues. See
  [SECURITY.md](SECURITY.md).
- For anything larger than a small fix, **open an issue first** so the approach
  can be discussed before you spend time on it.
- Check the roadmap in the [README](README.md#roadmap). Work that belongs to a
  later phase may be deferred.

## Setup

Follow [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). In short:

```sh
git clone https://github.com/SaipulImdn/nereus.git
cd nereus
make ci
```

Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) to see where code belongs.

## Making a change

1. Fork the repository and create a branch from `master`.
2. Keep each pull request focused on one change.
3. Add or update tests. Bug fixes should include a test that fails without the
   fix.
4. Update documentation when behavior changes. The README must never claim a
   feature that is not implemented.
5. Add an entry under `Unreleased` in [CHANGELOG.md](CHANGELOG.md) for
   user-visible changes.
6. Run `make ci` and make sure it passes.
7. Open a pull request and fill in the template.

## Safety rules for code that touches the system

NEREUS deletes files on users' machines, so these rules are not optional:

- Every destructive operation must support dry-run and must not run without an
  explicit user decision.
- Validate every path against protected macOS locations before acting on it.
- Never build shell command strings from input. Use `std::process::Command`
  with explicit arguments.
- Do not require root for normal operation.
- Do not log personal file contents. Avoid logging full paths in user home
  directories above `debug` level.
- Tests must never modify the real system. Use temporary directories.

## Style

- `cargo fmt` formatting and zero Clippy warnings (`make lint`).
- No `unwrap`, `expect` or `panic!` outside tests. Workspace lints enforce
  this.
- Document public items.
- New dependencies need a short justification in the pull request.

## Commit messages

Use short, imperative subjects, for example `Add disk size formatter`. Explain
the *why* in the body when it is not obvious. Conventional Commits prefixes
(`feat:`, `fix:` and so on) are welcome but not required.

## License

By contributing, you agree that your contributions are licensed under the
[MIT License](LICENSE).
