#!/bin/sh

###### README ######
# Installs the FICO CLI, `fico`, from a GitHub Release into $FICO_HOME/bin
# (default: $HOME/.fico/bin): it checks the archive against SHA256SUMS,
# clears macOS's quarantine flag, adds the directory to PATH and writes
# $FICO_HOME/install.json. Run it with `--help` for its options:
#
#     curl -fsSL https://github.com/fico-dev/cli/releases/latest/download/install.sh | sh
#
# It is POSIX sh, not bash: `curl ... | sh` runs it with /bin/sh, which is
# dash on Debian and Ubuntu, and BusyBox on Alpine. Nothing runs until the
# last line calls `main`, so a download cut short does nothing.

set -u

# Where the latest release's assets are: the one place to change once FICO
# hosts the scripts. FICO_INSTALL_BASE_URL overrides it, for tests and
# mirrors.
INSTALL_BASE_URL="https://github.com/fico-dev/cli/releases/latest/download"
# Where release v<version>'s assets are, for `--version`. With
# FICO_INSTALL_BASE_URL, they are in its v<version>/ instead.
RELEASES_URL="https://github.com/fico-dev/cli/releases/download"

# The start of the comment above the PATH line in a shell's startup file,
# which tells that the installer already added it.
MARKER="# Added by the FICO CLI installer."

usage() {
    cat <<EOF
Installs the FICO CLI, fico, into \$FICO_HOME/bin (default: \$HOME/.fico/bin).

Usage: curl -fsSL $INSTALL_BASE_URL/install.sh | sh -s -- [OPTIONS]

Options:
  --version VERSION  Install VERSION, such as 0.1.0. Default: the latest release.
  --no-modify-path   Don't add the install directory to PATH.
  -h, --help         Print this help.

Environment variables:
  FICO_HOME              Install into \$FICO_HOME/bin instead of \$HOME/.fico/bin.
  FICO_INSTALL_BASE_URL  Download the latest release from this URL instead of
                         GitHub, and version V from its v<V>/.

To update, run: fico update
To uninstall, run: fico uninstall. It keeps your profiles, unless --all.
EOF
}

say() {
    printf '%s\n' "$1" >&2
}

error() {
    say "❌ Error: $1"
    exit 1
}

usage_error() {
    say "❌ Error: $1"
    usage >&2
    exit 2
}

cleanup() {
    rm -rf "$TMP_DIR"
    if [ -n "$TMP_BIN" ]; then
        rm -f "$TMP_BIN"
    fi
}

# Sets PLATFORM, the platform in the archive's name, such as linux-amd64-gnu,
# and TARGET, its Rust target triple, which install.json records.
detect_platform() {
    OS="$(uname -s)"
    ARCH="$(uname -m)"
    case "$OS" in
        Linux) OS=linux ;;
        Darwin) OS=darwin ;;
        MINGW*|MSYS*|CYGWIN*)
            error "This script installs fico on Linux and macOS. On Windows, run this in PowerShell instead: irm $INSTALL_BASE_URL/install.ps1 | iex"
            ;;
        *) error "The operating system \`$OS\` is not supported: fico ships for Linux, macOS and Windows." ;;
    esac
    case "$ARCH" in
        x86_64|amd64) ARCH=amd64 ;;
        aarch64|arm64) ARCH=arm64 ;;
        *) error "The architecture \`$ARCH\` is not supported: fico ships for amd64 and arm64." ;;
    esac

    if [ "$OS" = darwin ]; then
        # A shell under Rosetta says x86_64 on an Apple Silicon Mac, so ask
        # sysctl, as uv's installer does.
        if [ "$ARCH" = amd64 ] && [ "$(sysctl -n hw.optional.arm64 2> /dev/null)" != 1 ]; then
            error "Intel Macs are not supported: fico ships for Apple Silicon only."
        fi
        PLATFORM=darwin-arm64
        TARGET=aarch64-apple-darwin
        return
    fi

    # As uv's installer: the musl build when ldd says musl (Alpine's prints it
    # on stderr, and exits 1); else the glibc build, when the system's glibc
    # is as new as that build needs; else the musl build, which is static and
    # runs on any Linux.
    if [ "$ARCH" = amd64 ]; then
        CPU=x86_64
        MIN_GLIBC_MINOR=17
    else
        CPU=aarch64
        MIN_GLIBC_MINOR=28
    fi
    LIBC=gnu
    if ldd --version 2>&1 | grep -q musl; then
        LIBC=musl
    else
        # The version is the last field of the first line, as in
        # "ldd (Ubuntu GLIBC 2.39-0ubuntu8.4) 2.39". Without ldd, it is empty.
        GLIBC="$(ldd --version 2> /dev/null | awk 'NR == 1 { print $NF }')"
        case "$GLIBC" in
            2.[0-9]*)
                GLIBC_MINOR="${GLIBC#2.}"
                GLIBC_MINOR="${GLIBC_MINOR%%[!0-9]*}"
                if [ "$GLIBC_MINOR" -lt "$MIN_GLIBC_MINOR" ]; then
                    LIBC=musl
                    say "💡 The system's glibc (\`$GLIBC\`) is older than 2.$MIN_GLIBC_MINOR, so the musl build will be installed."
                fi
                ;;
            *)
                LIBC=musl
                say "💡 Could not find the system's glibc, so the musl build will be installed."
                ;;
        esac
    fi
    PLATFORM="linux-$ARCH-$LIBC"
    TARGET="$CPU-unknown-linux-$LIBC"
}

# Downloads URL $1 to file $2.
download() {
    if [ "$DOWNLOADER" = curl ]; then
        curl -fsSL -o "$2" "$1"
    else
        wget -qO "$2" "$1"
    fi
}

# Sets HASH to the SHA-256 of file $1, or to nothing when it can't be read.
hash_file() {
    HASH=""
    case "$HASHER" in
        sha256sum) HASH="$(sha256sum "$1")" ;;
        shasum) HASH="$(shasum -a 256 "$1")" ;;
        # openssl prints "SHA2-256(<file>)= <hash>".
        openssl) HASH="$(openssl dgst -sha256 "$1")" && HASH="${HASH##* }" ;;
    esac || HASH=""
    HASH="${HASH%% *}"
}

# Adds the bin directory to PATH in startup file $1, of shell $2 (sh or
# fish), once: a file with the marker already is left as it is.
add_to_path() {
    RC_FILE="$1"
    SHOWN="$RC_FILE"
    case "$RC_FILE" in
        "$HOME"/*) SHOWN="~${RC_FILE#"$HOME"}" ;;
    esac
    PATH_FILES=$((PATH_FILES + 1))
    if [ -f "$RC_FILE" ] && grep -qF "$MARKER" "$RC_FILE"; then
        say "💡 \`$BIN_DIR\` is already in \`$SHOWN\`."
        return
    fi

    # The default directory stays unexpanded, so the line follows HOME. In a
    # double-quoted string, sh reads \, ", $ and ` specially, and fish \, "
    # and $.
    if [ "$BIN_DIR" = "$HOME/.fico/bin" ]; then
        # shellcheck disable=SC2016
        DIR='$HOME/.fico/bin'
    elif [ "$2" = fish ]; then
        DIR="$(printf '%s\n' "$BIN_DIR" | sed 's/[\\"$]/\\&/g')"
    else
        DIR="$(printf '%s\n' "$BIN_DIR" | sed 's/[\\"$`]/\\&/g')"
    fi
    if [ "$2" = fish ]; then
        mkdir -p "${RC_FILE%/*}" || error "Could not create \`${SHOWN%/*}\`."
        LINES="$MARKER Delete this file to undo.
fish_add_path -g \"$DIR\""
    else
        LINES="$MARKER Remove these two lines to undo.
export PATH=\"$DIR:\$PATH\""
    fi

    # A file that doesn't end in a newline gets one first.
    if [ -s "$RC_FILE" ] && [ -n "$(tail -c 1 "$RC_FILE")" ]; then
        printf '\n' >> "$RC_FILE" || error "Could not write \`$SHOWN\`."
    fi
    printf '%s\n' "$LINES" >> "$RC_FILE" || error "Could not write \`$SHOWN\`."
    say "✅ Added \`$BIN_DIR\` to PATH in \`$SHOWN\`."
}

main() {
    VERSION=""
    MODIFY_PATH=true
    while [ $# -gt 0 ]; do
        case "$1" in
            --version)
                if [ $# -lt 2 ] || [ -z "$2" ]; then
                    usage_error "\`--version\` needs a VERSION."
                fi
                VERSION="${2#v}"
                case "$VERSION" in
                    ""|*[!0-9A-Za-z.-]*) usage_error "\`$2\` is not a version, such as 0.1.0." ;;
                esac
                shift
                ;;
            --no-modify-path) MODIFY_PATH=false ;;
            -h|--help)
                usage
                exit 0
                ;;
            *) usage_error "Unknown option \`$1\`." ;;
        esac
        shift
    done

    detect_platform

    if command -v curl > /dev/null 2>&1; then
        DOWNLOADER=curl
    elif command -v wget > /dev/null 2>&1; then
        DOWNLOADER=wget
    else
        error "Installing fico needs \`curl\` or \`wget\`."
    fi
    if command -v sha256sum > /dev/null 2>&1; then
        HASHER=sha256sum
    elif command -v shasum > /dev/null 2>&1; then
        HASHER=shasum
    elif command -v openssl > /dev/null 2>&1; then
        HASHER=openssl
    else
        error "Installing fico needs \`sha256sum\`, \`shasum\` or \`openssl\`, to check the download."
    fi

    HOME="${HOME:-}"
    FICO_DIR="${FICO_HOME:-$HOME/.fico}"
    [ "$FICO_DIR" != "/.fico" ] || error "Neither FICO_HOME nor HOME is set."
    case "$FICO_DIR" in
        /*) ;;
        *) FICO_DIR="$(pwd)/$FICO_DIR" ;;
    esac
    BIN_DIR="$FICO_DIR/bin"

    if [ -z "$VERSION" ]; then
        URL="${FICO_INSTALL_BASE_URL:-$INSTALL_BASE_URL}"
    elif [ -n "${FICO_INSTALL_BASE_URL:-}" ]; then
        URL="${FICO_INSTALL_BASE_URL%/}/v$VERSION"
    else
        URL="$RELEASES_URL/v$VERSION"
    fi
    URL="${URL%/}"

    TMP_BIN=""
    TMP_DIR="$(mktemp -d)" || error "Could not create a temporary directory."
    trap cleanup EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM

    # The archive's name has the version, and latest/download/ URLs need the
    # exact name, so read it from SHA256SUMS: its one archive for PLATFORM,
    # or with `--version`, fico-<VERSION>-<PLATFORM>.tar.gz.
    if ! download "$URL/SHA256SUMS" "$TMP_DIR/SHA256SUMS"; then
        if [ -n "$VERSION" ]; then
            error "Could not download \`$URL/SHA256SUMS\`. Check that fico $VERSION exists."
        fi
        error "Could not download \`$URL/SHA256SUMS\`."
    fi
    ARCHIVE=""
    EXPECTED=""
    while read -r SUM_HASH SUM_FILE || [ -n "$SUM_HASH" ]; do
        case "$SUM_FILE" in
            fico-*-"$PLATFORM".tar.gz) ;;
            *) continue ;;
        esac
        if [ -n "$VERSION" ] && [ "$SUM_FILE" != "fico-$VERSION-$PLATFORM.tar.gz" ]; then
            continue
        fi
        [ -z "$ARCHIVE" ] || error "\`$URL/SHA256SUMS\` lists more than one archive for $PLATFORM."
        ARCHIVE="$SUM_FILE"
        EXPECTED="$SUM_HASH"
    done < "$TMP_DIR/SHA256SUMS"
    if [ -z "$ARCHIVE" ]; then
        if [ -n "$VERSION" ]; then
            error "fico $VERSION has no build for $PLATFORM."
        fi
        error "The latest release of fico has no build for $PLATFORM."
    fi
    VERSION="${ARCHIVE#fico-}"
    VERSION="${VERSION%-"$PLATFORM".tar.gz}"
    case "$VERSION" in
        ""|*[!0-9A-Za-z.-]*) error "\`$ARCHIVE\` in \`$URL/SHA256SUMS\` has no version." ;;
    esac

    say "⏳ Downloading fico $VERSION for $PLATFORM..."
    download "$URL/$ARCHIVE" "$TMP_DIR/$ARCHIVE" || error "Could not download \`$URL/$ARCHIVE\`."
    hash_file "$TMP_DIR/$ARCHIVE"
    [ "$HASH" = "$EXPECTED" ] || error "The checksum of \`$ARCHIVE\` does not match \`SHA256SUMS\`."
    { mkdir "$TMP_DIR/archive" && tar -xzf "$TMP_DIR/$ARCHIVE" -C "$TMP_DIR/archive"; } ||
        error "Could not extract \`$ARCHIVE\`."
    [ -f "$TMP_DIR/archive/fico" ] || error "\`$ARCHIVE\` has no \`fico\`."

    # Run the new binary before it replaces the old one, so that a build that
    # can't run here never does. Then a rename replaces the old one in one
    # step, even while it runs.
    mkdir -p "$BIN_DIR" || error "Could not create \`$BIN_DIR\`."
    TMP_BIN="$BIN_DIR/fico.tmp"
    { cp "$TMP_DIR/archive/fico" "$TMP_BIN" && chmod 755 "$TMP_BIN"; } || error "Could not write \`$TMP_BIN\`."
    # curl and wget set no quarantine flag, but Gatekeeper would block a
    # binary that another tool flagged, so clear it, best effort.
    if [ "$OS" = darwin ]; then
        xattr -d com.apple.quarantine "$TMP_BIN" 2> /dev/null || true
    fi
    if ! OUTPUT="$("$TMP_BIN" version 2>&1 < /dev/null)"; then
        error "fico $VERSION does not run on this system. \`fico version\` printed: $OUTPUT"
    fi
    mv -f "$TMP_BIN" "$BIN_DIR/fico" || error "Could not write \`$BIN_DIR/fico\`."
    TMP_BIN=""

    # Keys sorted, with a 2-space indent, as the CLI writes JSON.
    if ! printf '{\n  "channel": "install-script",\n  "date": "%s",\n  "target": "%s",\n  "version": "%s"\n}\n' \
        "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$TARGET" "$VERSION" > "$FICO_DIR/install.json.tmp" ||
        ! mv -f "$FICO_DIR/install.json.tmp" "$FICO_DIR/install.json"; then
        error "Could not write \`$FICO_DIR/install.json\`."
    fi
    say "✅ Installed fico $VERSION to \`$BIN_DIR/fico\`."

    PATH_FILES=0
    if [ "$MODIFY_PATH" = true ] && [ -n "$HOME" ]; then
        SHELL_NAME="${SHELL:-}"
        SHELL_NAME="${SHELL_NAME##*/}"
        if [ -f "$HOME/.bashrc" ] || [ "$SHELL_NAME" = bash ]; then
            add_to_path "$HOME/.bashrc" sh
        fi
        # macOS's Terminal starts bash as a login shell, which reads only
        # ~/.bash_profile. Creating it would hide ~/.profile, so only an
        # existing one gets the line.
        if [ -f "$HOME/.bash_profile" ]; then
            add_to_path "$HOME/.bash_profile" sh
        fi
        ZSHRC="${ZDOTDIR:-$HOME}/.zshrc"
        if [ -f "$ZSHRC" ] || [ "$SHELL_NAME" = zsh ]; then
            add_to_path "$ZSHRC" sh
        fi
        FISH_CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}/fish"
        if [ -d "$FISH_CONFIG" ] || command -v fish > /dev/null 2>&1; then
            add_to_path "$FISH_CONFIG/conf.d/fico.fish" fish
        fi
    fi
    if [ "$PATH_FILES" -eq 0 ]; then
        say "💡 Add \`$BIN_DIR\` to your PATH to run fico."
    fi
    say "✨ Next, open a new shell, then run: fico configuration create"
    say "✨ To turn on tab completion for fico, run: fico completion install"
}

main "$@"
