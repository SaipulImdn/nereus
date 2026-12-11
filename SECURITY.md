# Security Policy

NEREUS is a system utility that will remove files on users' machines, so we
take security and safety bugs seriously.

## Supported versions

Security fixes are applied to the latest release and to the `master` branch.

## How NEREUS protects your data

- Every removal is previewed, confirmed (or explicitly `--yes`), and by
  default moved to the Trash.
- Every path is checked against allowed roots and a list of protected macOS
  and personal locations immediately before it is removed; symlinks are never
  followed. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#safety-model).
- Data read from applications (such as bundle identifiers) is validated
  before it is used to build paths.
- NEREUS never runs as root, never asks for a password, and never passes
  arguments through a shell.

## Reporting a vulnerability

**Please do not report security issues in public GitHub issues, discussions or
pull requests.**

Report privately through GitHub's
[private vulnerability reporting](https://github.com/SaipulImdn/nereus/security/advisories/new).

Please include:

- a description of the issue and its impact,
- steps to reproduce, or a proof of concept,
- the affected version or commit, and your macOS version and architecture.

We aim to acknowledge reports within 3 business days and to share a plan for a
fix within 14 days. We will credit you in the advisory unless you prefer to
stay anonymous.

## In scope

- Deletion or modification of files outside what the user approved, including
  through symlinks, path traversal or race conditions.
- Bypassing dry-run or confirmation prompts.
- Command injection through invoked external tools.
- Privilege escalation, or unnecessary use of elevated privileges.
- Leaking sensitive information in logs or output.
- Vulnerabilities in dependencies that affect NEREUS.

## Safety bugs

A bug where NEREUS would remove something it should not is treated as a
security issue even without an attacker. Please report it privately as
described above.
