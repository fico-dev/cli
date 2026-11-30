#!/usr/bin/env bash
set -e

###### README ######
# This script is meant to be executed once after a fresh clone of the repo.
# It is safe to run any number of times.

# Ensure we are operating from the root of the repository.
REPO_ROOT="$(git rev-parse --show-toplevel)"
cd "$REPO_ROOT"

# Verify that the required tools are installed on the developer's system.
# `cc` is the C compiler that the SDK's TLS stack (aws-lc-sys) needs; on
# Windows, the MSVC build tools take its place.
TOOLS="rustup cargo just cargo-deny uv git"
case "$(uname -s)" in
    Linux|Darwin) TOOLS="$TOOLS cc" ;;
esac
for tool in $TOOLS; do
    echo "⚙️ Checking if '$tool' is installed..."
    if ! command -v "$tool" &> /dev/null; then
        echo "❌ Error: '$tool' is not installed or not in your PATH. See the prerequisites in CONTRIBUTING.md." >&2
        exit 1
    fi
    echo "✨ '$tool' found: $("$tool" --version 2>/dev/null | head -n 1)"
done

# Install the toolchain pinned in rust-toolchain.toml, with its components.
echo "💾 Installing the pinned Rust toolchain."
rustup toolchain install

# Fetch the dependencies.
echo "💾 Fetching the dependencies."
if ! cargo fetch --locked; then
    echo "❌ Error: Could not fetch the dependencies." >&2
    exit 1
fi

# The pre-push hook is in the git dir that all worktrees share, and
# pre-commit hard-codes the Python that installs it. Install it from a venv in
# that dir, so it outlives the worktree that runs this script, and let a
# branch without .pre-commit-config.yaml skip it.
HOOKS_VENV="$(git rev-parse --path-format=absolute --git-common-dir)/pre-commit-venv"

# Sync the Python dev tooling (pre-commit) pinned in pyproject.toml.
echo "💾 Syncing the Python dev tooling."
UV_PROJECT_ENVIRONMENT="$HOOKS_VENV" uv sync

# Set up pre-push hooks (using the pre-commit tool framework).
echo "⚙️ Setting up pre-push hooks."
UV_PROJECT_ENVIRONMENT="$HOOKS_VENV" uv run pre-commit install --hook-type pre-push --allow-missing-config
echo "✨ Successfully set up pre-push hooks."

# Run the validation checks as a simulation.
echo "⚙️ Doing a dry-run of pre-push hooks to make sure they work."
UV_PROJECT_ENVIRONMENT="$HOOKS_VENV" uv run pre-commit run --all-files --hook-stage pre-push
echo "✨ Successfully did a dry-run of pre-push hooks."

echo "✅ Successfully set up the project."
