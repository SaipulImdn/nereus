# Releasing

NEREUS follows [Semantic Versioning](https://semver.org). Releases are cut by a
maintainer by hand. **No workflow publishes anything automatically.**

## What the release workflow does

`.github/workflows/release.yml` runs only when started manually from the
Actions tab (`workflow_dispatch`). Its inputs are:

- `version`: for example `0.2.0`, without the leading `v`. It must equal the
  version in `Cargo.toml`, or the workflow fails.
- `create-draft-release`: defaults to `false`.

Steps:

1. Validate the version input.
2. Run the tests and build release binaries for `x86_64-apple-darwin` and
   `aarch64-apple-darwin`.
3. Package each binary with `LICENSE` and `README.md` as
   `nereus-v<version>-<target>.tar.gz`, with a `.sha256` file.
4. Verify the checksums, write `SHA256SUMS`, and render the Homebrew formula
   `nereus.rb` with `scripts/homebrew-formula.sh`.
5. Upload everything as the `nereus-release` workflow artifact.
6. Only if `create-draft-release` is `true`: create a **draft** GitHub Release
   `v<version>` with the tarballs and `SHA256SUMS`. A draft is visible only to
   maintainers until someone publishes it.

## Checklist

1. Update `version` in `[workspace.package]` in `Cargo.toml` and run
   `cargo check` so `Cargo.lock` is updated.
2. Move the `Unreleased` entries in `CHANGELOG.md` under the new version.
3. Commit, open a pull request, and merge once CI is green.
4. Run the Release workflow with `create-draft-release: false` and check the
   artifacts.
5. Run it again with `create-draft-release: true`.
6. Edit the draft release notes using `CHANGELOG.md`, then publish. Publishing
   creates the `v<version>` tag.

## Homebrew

The plan is a tap repository, `SaipulImdn/homebrew-tap`, so users can run:

```sh
brew install SaipulImdn/tap/nereus
```

After publishing a GitHub Release, copy the rendered `nereus.rb` from the
workflow artifact to `Formula/nereus.rb` in the tap, and check it with
`brew audit --strict --online nereus` and `brew test nereus`. Automating this
step needs a token with write access to the tap. That will be added once the
tap exists, and it will stay a manual opt-in.

## Code signing

Binaries are not yet signed or notarized. Homebrew installs work because
Homebrew does not set the quarantine attribute. Users who download a tarball
directly may need `xattr -d com.apple.quarantine nereus`. Signing and
notarization are planned for a future release.
