#!/usr/bin/env bash
set -euo pipefail

###### README ######
# Prints the Homebrew formula of release VERSION, `Formula/fico.rb` in the
# fico-dev/homebrew-tap tap, with the hashes of its archives from the
# release's SHA256SUMS. The release workflow pushes it to the tap with each
# stable release.

usage() {
    cat <<'EOF'
Usage: scripts/homebrew-formula.sh VERSION SHA256SUMS

  VERSION     The release's version, such as 0.1.0.
  SHA256SUMS  The release's SHA256SUMS file.
EOF
}

error() {
    echo "❌ Error: $1" >&2
    exit 1
}

usage_error() {
    echo "❌ Error: $1" >&2
    usage >&2
    exit 2
}

case "${1:-}" in
    -h|--help)
        usage
        exit 0
        ;;
esac
[ $# -eq 2 ] || usage_error "It takes a VERSION and a SHA256SUMS file."
VERSION="${1#v}"
SUMS="$2"
case "$VERSION" in
    ""|*[!0-9A-Za-z.-]*) usage_error "'$1' is not a version, such as 0.1.0." ;;
esac
[ -f "$SUMS" ] || error "'$SUMS' does not exist."

# The SHA-256 of the release archive for platform $1, from SHA256SUMS.
hash_of() {
    local file="fico-$VERSION-$1.tar.gz"
    local hash
    hash="$(awk -v file="$file" '$2 == file { print $1 }' "$SUMS")"
    [[ "$hash" =~ ^[0-9a-f]{64}$ ]] || error "'$SUMS' has no SHA-256 for '$file'."
    printf '%s' "$hash"
}

DARWIN_ARM64="$(hash_of darwin-arm64)"
LINUX_AMD64="$(hash_of linux-amd64-musl)"
LINUX_ARM64="$(hash_of linux-arm64-musl)"
URL="https://github.com/fico-dev/cli/releases/download/v$VERSION"

cat <<EOF
# Written by the release workflow of https://github.com/fico-dev/cli, which
# replaces this file with each stable release.
class Fico < Formula
  desc "Official CLI for the FICO® platform"
  homepage "https://github.com/fico-dev/cli"
  version "$VERSION"
  license "Apache-2.0"

  # There is no build for Intel Macs.
  on_macos do
    on_arm do
      url "$URL/fico-$VERSION-darwin-arm64.tar.gz"
      sha256 "$DARWIN_ARM64"
    end
  end

  # The static musl builds, which need no particular glibc.
  on_linux do
    on_intel do
      url "$URL/fico-$VERSION-linux-amd64-musl.tar.gz"
      sha256 "$LINUX_AMD64"
    end

    on_arm do
      url "$URL/fico-$VERSION-linux-arm64-musl.tar.gz"
      sha256 "$LINUX_ARM64"
    end
  end

  def install
    bin.install "fico"
  end

  test do
    assert_match "\"version\": \"#{version}\"", shell_output("#{bin}/fico version")
  end
end
EOF
