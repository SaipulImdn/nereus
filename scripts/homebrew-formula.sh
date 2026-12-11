#!/usr/bin/env bash
# Render the Homebrew formula for a NEREUS release to stdout.
#
# Usage: scripts/homebrew-formula.sh VERSION SHA256_X86_64 SHA256_AARCH64
#
# The release workflow runs this after building both tarballs. The output is
# meant for a Homebrew tap repository; see docs/RELEASING.md.
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 VERSION SHA256_X86_64 SHA256_AARCH64" >&2
  exit 2
fi

version=$1
sha_x86_64=$2
sha_aarch64=$3

if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "error: '$version' is not a semantic version" >&2
  exit 2
fi
for sha in "$sha_x86_64" "$sha_aarch64"; do
  if ! [[ "$sha" =~ ^[0-9a-f]{64}$ ]]; then
    echo "error: '$sha' is not a SHA-256 hex digest" >&2
    exit 2
  fi
done

base="https://github.com/SaipulImdn/nereus/releases/download/v${version}"

cat <<FORMULA
class Nereus < Formula
  desc "macOS system and developer toolkit: explore, inspect, optimize"
  homepage "https://github.com/SaipulImdn/nereus"
  version "${version}"
  license "MIT"

  depends_on macos: :monterey

  on_arm do
    url "${base}/nereus-v${version}-aarch64-apple-darwin.tar.gz"
    sha256 "${sha_aarch64}"
  end

  on_intel do
    url "${base}/nereus-v${version}-x86_64-apple-darwin.tar.gz"
    sha256 "${sha_x86_64}"
  end

  def install
    bin.install "nereus"
  end

  test do
    assert_match "nereus #{version}", shell_output("#{bin}/nereus --version")
  end
end
FORMULA
