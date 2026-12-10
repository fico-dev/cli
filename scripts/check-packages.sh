#!/usr/bin/env bash
set -euo pipefail

###### README ######
# Checks the .deb and .rpm packages in DIR, which `scripts/build.sh --deb
# --rpm` writes: dpkg and rpm read each one back, as they would to install it,
# and each must hold `fico` and its completion scripts for bash, zsh and fish,
# none of them empty. The release workflow and CI run it after the build.

usage() {
    cat <<'EOF'
Usage: scripts/check-packages.sh DIR

  DIR  The directory with the .deb and .rpm packages, such as dist.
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
[ $# -eq 1 ] || usage_error "It takes a DIR."
DIR="$1"
[ -d "$DIR" ] || error "'$DIR' does not exist."

# What each package installs, as Cargo.toml's assets say. zsh's directory is
# Debian's in the .deb and Fedora's in the .rpm.
DEB_FILES=(
    /usr/bin/fico
    /usr/share/bash-completion/completions/fico
    /usr/share/zsh/vendor-completions/_fico
    /usr/share/fish/vendor_completions.d/fico.fish
)
RPM_FILES=(
    /usr/bin/fico
    /usr/share/bash-completion/completions/fico
    /usr/share/zsh/site-functions/_fico
    /usr/share/fish/vendor_completions.d/fico.fish
)

shopt -s nullglob
DEBS=("$DIR"/*.deb)
RPMS=("$DIR"/*.rpm)
[ ${#DEBS[@]} -gt 0 ] || error "'$DIR' has no .deb package."
[ ${#RPMS[@]} -gt 0 ] || error "'$DIR' has no .rpm package."

for deb in "${DEBS[@]}"; do
    dpkg-deb --info "$deb"
    contents="$(dpkg-deb --contents "$deb")"
    printf '%s\n' "$contents"
    # Each line is `<mode> <owner> <size> <date> <time> ./<path>`.
    for file in "${DEB_FILES[@]}"; do
        awk -v path=".$file" '$NF == path && $3 > 0 { found = 1 } END { exit !found }' <<< "$contents" ||
            error "'$deb' has no '$file', or it is empty."
    done
done

for rpm in "${RPMS[@]}"; do
    rpm --query --info --list --package "$rpm"
    # Each line is `<path> <size> …`.
    dump="$(rpm --query --dump --package "$rpm")"
    for file in "${RPM_FILES[@]}"; do
        awk -v path="$file" '$1 == path && $2 > 0 { found = 1 } END { exit !found }' <<< "$dump" ||
            error "'$rpm' has no '$file', or it is empty."
    done
done

echo "✅ The packages hold fico and its completion scripts."
