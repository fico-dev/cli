default:
    @just --list

setup:
    bash scripts/setup.sh

build:
    bash scripts/build.sh

check:
    cargo check

# The unit, doc and integration tests; extra arguments go to `cargo test`, such as `-q`
test *args:
    cargo test {{args}}

fmt:
    cargo fmt

fmt-check:
    cargo fmt --check

lint:
    cargo clippy --all-targets -- -D warnings

doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --document-private-items

deny:
    cargo deny check

# Checks the workflows and the Dependabot config for security issues. With a
# GitHub token, from `GH_TOKEN` or `gh`, it also runs the audits that ask
# GitHub, such as for impostor commits; without one, only the offline audits.
zizmor:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -z "${GH_TOKEN:-}" ] && token=$(gh auth token 2>/dev/null); then
        export GH_TOKEN="$token"
    fi
    uv run zizmor --no-progress .

clean:
    cargo clean

clean-stale:
    bash scripts/clean.sh

hooks:
    uv run pre-commit run --all-files --hook-stage pre-push

verify: fmt-check lint build test doc deny zizmor

[positional-arguments]
run *args:
    #!/usr/bin/env bash
    set -euo pipefail
    # just passes a leading `--` on to the recipe, so drop it.
    if [ "${1:-}" = "--" ]; then shift; fi
    cargo run --quiet -- "$@"

install:
    bash scripts/build.sh --release --install
