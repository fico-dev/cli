#!/usr/bin/env bash
set -euo pipefail

###### README ######
# Builds the `fico` binary, for contributors and CI, without
# dev-dependencies. Run it with `--help` for its options.

usage() {
    cat <<'EOF'
Usage: scripts/build.sh [--release] [--target TRIPLE] [--sdk PATH] [--install] [--package] [--no-build]

  --release        Optimized build. Default: debug.
  --target TRIPLE  Build for TRIPLE. Default: the host.
  --sdk PATH       Build against a local rust-sdk checkout instead of crates.io's fico-sdk.
  --install        Copy the binary to $FICO_HOME/bin (default: $HOME/.fico/bin).
  --package        Write dist/fico-<version>-<os>-<arch>.tar.gz (.zip on Windows) and its .sha256.
  --no-build       Don't build: install or package the binary that an earlier build left.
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

# Git Bash, MSYS2 and Cygwin on Windows: the binary is `fico.exe`, and cargo
# reads Windows paths.
case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) WINDOWS=true ;;
    *) WINDOWS=false ;;
esac

# Parse the options before leaving the caller's directory, which `--sdk PATH`
# is relative to.
RELEASE=false
TARGET=""
SDK=""
INSTALL=false
PACKAGE=false
NO_BUILD=false
while [ $# -gt 0 ]; do
    case "$1" in
        --release) RELEASE=true ;;
        --target)
            [ $# -ge 2 ] && [ -n "$2" ] || usage_error "'--target' needs a TRIPLE."
            TARGET="$2"
            shift
            ;;
        --sdk)
            [ $# -ge 2 ] && [ -n "$2" ] || usage_error "'--sdk' needs a PATH."
            [ -f "$2/Cargo.toml" ] || error "'$2' is not a rust-sdk checkout: it has no Cargo.toml."
            SDK="$(cd "$2" && pwd)"
            if [ "$WINDOWS" = true ]; then
                SDK="$(cygpath -m "$SDK")"
            fi
            shift
            ;;
        --install) INSTALL=true ;;
        --package) PACKAGE=true ;;
        --no-build) NO_BUILD=true ;;
        -h|--help)
            usage
            exit 0
            ;;
        *) usage_error "Unknown option '$1'." ;;
    esac
    shift
done
if [ "$NO_BUILD" = true ]; then
    [ "$INSTALL" = true ] || [ "$PACKAGE" = true ] || usage_error "'--no-build' needs '--install' or '--package'."
    [ -z "$SDK" ] || usage_error "'--sdk' does nothing with '--no-build'."
fi

# Ensure we are operating from the root of the repository.
REPO_ROOT="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
cd "$REPO_ROOT"

# Cargo prints its artifacts as JSON on stdout, to find the binary: the
# target dir and the triple can also come from cargo's config
# (`build.target-dir`, `build.target`, or their `CARGO_BUILD_*` variables).
CARGO_ARGS=(build --message-format=json-render-diagnostics)
if [ "$RELEASE" = true ]; then
    CARGO_ARGS+=(--release)
fi
if [ -n "$TARGET" ]; then
    CARGO_ARGS+=(--target "$TARGET")
fi
if [ -n "$SDK" ]; then
    # The patch rewrites Cargo.lock, which `--locked` refuses, so build
    # without it and put Cargo.lock back on exit.
    SDK="${SDK//\\/\\\\}"
    SDK="${SDK//\"/\\\"}"
    CARGO_ARGS+=(--config "patch.crates-io.fico-sdk.path=\"$SDK\"")
    LOCK_BACKUP="$(mktemp)"
    cp Cargo.lock "$LOCK_BACKUP"
    trap 'cp "$LOCK_BACKUP" Cargo.lock && rm -f "$LOCK_BACKUP"' EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
else
    CARGO_ARGS+=(--locked)
fi

# `--package` names the archive after the crate's version, and `--no-build`
# looks for the binary in cargo's target dir, which `build.target-dir` or
# CARGO_TARGET_DIR can move. JSON escapes the backslashes of Windows paths.
if [ "$PACKAGE" = true ] || [ "$NO_BUILD" = true ]; then
    METADATA="$(cargo metadata --no-deps --format-version 1)" || error "Could not read the crate's metadata."
    VERSION="$(printf '%s\n' "$METADATA" | sed -n 's/.*"name":"fico-cli","version":"\([^"]*\)".*/\1/p')"
    TARGET_DIR="$(printf '%s\n' "$METADATA" | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
    TARGET_DIR="${TARGET_DIR//\\\\/\\}"
    if [ "$WINDOWS" = true ] && [ -n "$TARGET_DIR" ]; then
        TARGET_DIR="$(cygpath -u "$TARGET_DIR")"
    fi
    [ -n "$VERSION" ] && [ -n "$TARGET_DIR" ] || error "The crate's metadata has no version or target directory."
fi

# Before the build, so that a target without an archive fails early.
if [ "$PACKAGE" = true ]; then
    # The archive's name gives the platform the install scripts look for, e.g.
    # fico-0.1.0-linux-amd64-gnu.tar.gz or fico-0.1.0-windows-arm64.zip.
    TRIPLE="$TARGET"
    if [ -z "$TRIPLE" ]; then
        TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
    fi
    case "$TRIPLE" in
        x86_64-unknown-linux-gnu) PLATFORM=linux-amd64-gnu ;;
        x86_64-unknown-linux-musl) PLATFORM=linux-amd64-musl ;;
        aarch64-unknown-linux-gnu) PLATFORM=linux-arm64-gnu ;;
        aarch64-unknown-linux-musl) PLATFORM=linux-arm64-musl ;;
        aarch64-apple-darwin) PLATFORM=darwin-arm64 ;;
        x86_64-pc-windows-msvc) PLATFORM=windows-amd64 ;;
        aarch64-pc-windows-msvc) PLATFORM=windows-arm64 ;;
        *) error "There is no release archive for target '$TRIPLE'." ;;
    esac
    case "$PLATFORM" in
        windows-*) ARCHIVE="fico-$VERSION-$PLATFORM.zip" ;;
        *) ARCHIVE="fico-$VERSION-$PLATFORM.tar.gz" ;;
    esac
fi

if [ "$NO_BUILD" = true ]; then
    # Where cargo leaves the binary, without `build.target` in cargo's config.
    PROFILE=debug
    if [ "$RELEASE" = true ]; then
        PROFILE=release
    fi
    EXE=""
    case "$TARGET" in
        *-windows-*) EXE=".exe" ;;
        "") if [ "$WINDOWS" = true ]; then EXE=".exe"; fi ;;
    esac
    BINARY="$TARGET_DIR/${TARGET:+$TARGET/}$PROFILE/fico$EXE"
    [ -f "$BINARY" ] || error "'${BINARY#"$REPO_ROOT"/}' does not exist: build it first, with the same '--release' and '--target'."
else
    if ! ARTIFACTS="$(cargo "${CARGO_ARGS[@]}")"; then
        error "The build failed."
    fi

    # The build has no tests or examples, so the binary is the only artifact
    # with an executable. JSON escapes the backslashes of Windows paths.
    BINARY="$(printf '%s\n' "$ARTIFACTS" | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -n 1)"
    BINARY="${BINARY//\\\\/\\}"
    if [ "$WINDOWS" = true ] && [ -n "$BINARY" ]; then
        BINARY="$(cygpath -u "$BINARY")"
    fi
    [ -n "$BINARY" ] && [ -f "$BINARY" ] || error "The build did not report the 'fico' binary."
    EXE=""
    case "$BINARY" in
        *.exe) EXE=".exe" ;;
    esac
    echo "✅ Built ${BINARY#"$REPO_ROOT"/}."
fi

if [ "$INSTALL" = true ]; then
    FICO_DIR="${FICO_HOME:-${HOME:-}/.fico}"
    [ "$FICO_DIR" != "/.fico" ] || error "Neither FICO_HOME nor HOME is set."
    BIN_DIR="$FICO_DIR/bin"
    DEST="$BIN_DIR/fico$EXE"
    mkdir -p "$BIN_DIR" || error "Could not create '$BIN_DIR'."
    # Copy to a temporary name, then rename it over the old binary, so that a
    # running `fico` keeps its file. Windows can't replace a running binary,
    # but it can rename it, so move the old one aside first.
    TMP="$BIN_DIR/.fico$EXE.$$.tmp"
    cp "$BINARY" "$TMP" || error "Could not copy '$BINARY' to '$BIN_DIR'."
    if [ "$WINDOWS" = true ] && [ -f "$DEST" ]; then
        OLD="$BIN_DIR/.fico$EXE.$$.old"
        mv -f "$DEST" "$OLD" || { rm -f "$TMP"; error "Could not move the old '$DEST' aside."; }
        rm -f "$OLD" 2> /dev/null || true
    fi
    mv -f "$TMP" "$DEST" || { rm -f "$TMP"; error "Could not write '$DEST'."; }
    echo "✅ Installed fico to $DEST."
fi

if [ "$PACKAGE" = true ]; then
    mkdir -p dist || error "Could not create 'dist'."
    rm -f "dist/$ARCHIVE" "dist/$ARCHIVE.sha256"

    # The files sit at the archive's root, with no top directory, as the
    # install scripts expect: each one is added by its bare name, from its
    # own directory. macOS's tar would add `._` files for extended attributes
    # without COPYFILE_DISABLE.
    case "$ARCHIVE" in
        *.zip)
            command -v 7z > /dev/null || error "Packaging a Windows build needs 7-Zip ('7z')."
            ZIP="$REPO_ROOT/dist/$ARCHIVE"
            if [ "$WINDOWS" = true ]; then
                ZIP="$(cygpath -w "$ZIP")"
            fi
            { (cd "$(dirname "$BINARY")" && 7z a -tzip -bso0 -bsp0 "$ZIP" "fico$EXE") &&
                7z a -tzip -bso0 -bsp0 "$ZIP" LICENSE README.md; } ||
                error "Could not write 'dist/$ARCHIVE'."
            ;;
        *)
            COPYFILE_DISABLE=1 tar -czf "dist/$ARCHIVE" -C "$(dirname "$BINARY")" "fico$EXE" -C "$REPO_ROOT" LICENSE README.md ||
                error "Could not write 'dist/$ARCHIVE'."
            ;;
    esac
    echo "✅ Packaged dist/$ARCHIVE."

    # Written by hand as `<hash>  <file>`, since Git Bash's sha256sum marks the
    # file with `*`.
    if command -v sha256sum > /dev/null; then
        HASH="$(sha256sum "dist/$ARCHIVE")"
    else
        HASH="$(shasum -a 256 "dist/$ARCHIVE")"
    fi
    [ -n "$HASH" ] || error "Could not hash 'dist/$ARCHIVE'."
    printf '%s  %s\n' "${HASH%% *}" "$ARCHIVE" > "dist/$ARCHIVE.sha256" ||
        error "Could not write 'dist/$ARCHIVE.sha256'."
    echo "✅ Wrote dist/$ARCHIVE.sha256."
fi
