#!/usr/bin/env bash
set -euo pipefail

###### README ######
# Prints the Homebrew formula of release VERSION, `Formula/fico.rb` in the
# fico-dev/homebrew-tap tap: the template packaging/homebrew/fico.rb, with
# its placeholders filled in from VERSION and the release's SHA256SUMS. The
# release workflow pushes it to the tap with each stable release.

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

TEMPLATE="$(dirname "$0")/../packaging/homebrew/fico.rb"
[ -f "$TEMPLATE" ] || error "'$TEMPLATE' does not exist."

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

# The values are a version or hex digits, which hold nothing that bash's
# replacement reads specially.
FORMULA="$(< "$TEMPLATE")"
FORMULA="${FORMULA//@VERSION@/$VERSION}"
FORMULA="${FORMULA//@DARWIN_ARM64_SHA256@/$DARWIN_ARM64}"
FORMULA="${FORMULA//@LINUX_AMD64_SHA256@/$LINUX_AMD64}"
FORMULA="${FORMULA//@LINUX_ARM64_SHA256@/$LINUX_ARM64}"
if [[ "$FORMULA" =~ @[A-Z0-9_]+@ ]]; then
    error "'$TEMPLATE' has a placeholder that this script doesn't fill in: ${BASH_REMATCH[0]}."
fi
printf '%s\n' "$FORMULA"
