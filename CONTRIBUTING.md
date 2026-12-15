# Contributing

## Prerequisites

Install these tools before setting up the project. `just setup` needs `just`
to run; it then checks for the other tools and stops if any is missing.

- [Rust](https://www.rust-lang.org/tools/install), via `rustup`. `just setup`
  installs the exact toolchain pinned in `rust-toolchain.toml`.
- [`just`](https://github.com/casey/just): `cargo install --locked just@1.58.0`,
  the version CI installs.
- [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny):
  `cargo install --locked cargo-deny@0.20.2`, the version CI installs. Other
  versions can give `just deny` a different result.
- [`uv`](https://docs.astral.sh/uv/). It manages `pre-commit` and `zizmor`,
  pinned in `pyproject.toml`. On a FICO® Corporate machine, also let `uv` use the
  company's TLS certificates (consider adding this to your shell profile):

  ```bash
  export UV_SYSTEM_CERTS=true
  ```

- `git`.
- A C compiler: the SDK's TLS stack builds `aws-lc-sys`. On macOS, Xcode's
  command line tools (`xcode-select --install`); on Debian or Ubuntu,
  `build-essential`; on Windows, the MSVC build tools.

## Local rust-sdk checkout

To build against a local checkout of
[`fico-dev/rust-sdk`](https://github.com/fico-dev/rust-sdk) instead of
`fico-sdk` from crates.io:

```bash
scripts/build.sh --sdk ../rust-sdk
```

It patches `fico-sdk` to that path for the build only, and leaves
`Cargo.lock` as it was.

## Setup

Set up the project. Safe to run any number of times:

```bash
just setup
```

## Common tasks

```bash
just build        # scripts/build.sh → target/debug/fico
just check        # cargo check (fast type-check, no codegen)
just test         # cargo test; extra arguments go to cargo test
just fmt          # cargo fmt (rewrites files)
just fmt-check    # cargo fmt --check
just lint         # cargo clippy
just doc          # cargo doc, failing on rustdoc warnings
just deny         # cargo deny check (licenses, advisories, bans, sources)
just zizmor       # zizmor (security issues in the GitHub workflows)
just verify       # fmt-check + lint + build + test + doc + deny + zizmor
just clean        # cargo clean (deletes target/)
just clean-stale  # cargo clean, only when target/ is old or large
just hooks        # run all pre-push hooks manually
just run version  # cargo run -- version; `just run -- <args>` works too
just install      # scripts/build.sh --release --install → $HOME/.fico/bin/fico
```

`scripts/build.sh --help` lists its options: `--release`, `--target`,
`--sdk`, `--install`, `--package`, `--deb`, `--rpm` and `--no-build`.

## Pre-push hooks

`just setup` installs [`pre-commit`](https://pre-commit.com) hooks that run on
every push: stale-artifact cleanup, formatting, clippy, build, tests, docs,
`cargo deny` and `zizmor`. They are configured in `.pre-commit-config.yaml`.
Run them manually with `just hooks`, or run the same seven checks without
pre-commit with `just verify`. Never push with `--no-verify`.

The hook is in the git dir that all worktrees of a clone share, so `just setup`
installs `pre-commit` for it in `.git/pre-commit-venv`, not in the worktree's
`.venv`. The hook keeps working after you remove the worktree that ran
`just setup`, and a branch without `.pre-commit-config.yaml` skips it. If a
push fails with `` `pre-commit` not found ``, run `just setup` again.

A hook prints its output only when it fails, except the cleanup, which always
says whether it cleaned. The tests run with `just test -q`, which prints a dot
per passing test and a failing test's output in full.

CI (`.github/workflows/ci.yml`) runs the same `just` recipes on every pull
request, one job per hook, except the cleanup and zizmor, on Ubuntu. The `build`
and `test` jobs also run on macOS and Windows. zizmor runs on every pull request
from the organization's shared workflow, [`zizmor.yml` in
`fico-dev/.github`](https://github.com/fico-dev/.github/blob/main/.github/workflows/zizmor.yml),
which an organization ruleset requires. harden-runner blocks the Ubuntu jobs'
outbound connections to any host outside the job's `allowed-endpoints`; on macOS
and Windows, it can only audit them.

A clean Windows has no Visual C++ runtime, so `.cargo/config.toml` links it
into `fico.exe`. On Windows, CI's `build` job and the release's builds check
that `fico.exe` needs none of its DLLs, with `scripts/check-c-runtime.ps1`.

`Cargo.lock` is committed, so CI builds the exact dependency versions you
tested. Dependabot updates them, the pinned actions, and the Python tools in
`pyproject.toml`, in weekly PRs. The shared workflow's zizmor comes from its
action, so it can differ from `pyproject.toml`'s, which `just zizmor` runs.

## Cleaning build artifacts

Cargo never deletes old artifacts, so `target/` keeps growing. The first
pre-push hook runs `just clean-stale`, which runs `cargo clean` when the last
clean is older than `CLEAN_MAX_AGE_DAYS` days (default 7) or `target/` exceeds
`CLEAN_MAX_SIZE_GIB` GiB (default 10).

## Releasing

The `release` workflow (`.github/workflows/release.yml`) runs when a push
changes `Cargo.toml`. If the version there has no `v<version>` tag yet, it
builds `fico` for every platform that the install scripts serve, publishes the
crate to crates.io and the wheels to PyPI, then tags the commit and creates a
GitHub release with generated notes. The release holds what the
[install scripts](README.md#install) download: the archives, `SHA256SUMS`,
`install.sh` and `install.ps1`. It also holds the `.deb` and `.rpm`
packages, which `SHA256SUMS` lists too. `fico update` reads the same assets: it
finds the latest version in `SHA256SUMS`, then runs the latest `install.sh`
or `install.ps1` with `--version`, so keep their names and options working.
To retry a failed release, re-run the run's
failed jobs. Re-running all of them, or pushing again, publishes again, which
fails once crates.io or PyPI has the version.

Before anything is published, the `attest` job attests each archive, wheel
and package with [`actions/attest`](https://github.com/actions/attest): a
signed record of the commit and the run that built it, which
`gh attestation verify <file> --repo fico-dev/cli` checks. It runs in its own
job, since the build jobs have no token. The macOS build also checks that the
binary's code signature is valid, without which Apple Silicon doesn't run it.

`pyproject.toml` is the `fico-cli` package on PyPI, which
`uv tool install fico-cli` installs. maturin builds a wheel per platform that
holds only the `fico` binary, with the version from `Cargo.toml`: `0.2.0-rc.1`
becomes `0.2.0rc1` on PyPI.

To bump the version:

1. Set `version` in `Cargo.toml`, such as `0.2.0` or `0.2.0-rc.1`.
2. Update the crate's entry in `Cargo.lock` with Cargo, not by hand:

   ```bash
   cargo update -p fico-cli
   ```

3. Check that `git diff` shows only the two version lines, then commit both
   files.

Then release it:

- **Stable release**: open a PR against `main` with a stable version, such as
  `0.2.0`. The release runs when the PR is merged, with no further approval:
  the PR's approval is its review. Its notes cover every change since the last
  stable release, and it becomes the latest release, which the install scripts
  pick.
- **Pre-release**: on any other branch, bump to a pre-release version, such as
  `0.2.0-rc.1`, and push. The publish job
  waits until a member of `@fico-dev/dev` other than you approves it in the
  `prerelease` environment. Before approving, check the run's version and the
  branch's code. The GitHub release is marked as a pre-release, so the install
  scripts install it only when asked for its version, and so does uv
  (`uv tool install fico-cli==0.2.0rc1`).

A stable version on another branch, or a pre-release version on `main`, isn't
released.

Each build job builds the binary once, with maturin, into the wheel, and packs
the same binary into the archive. On Linux, maturin links with zig against
glibc 2.17 (x86_64) and 2.28 (aarch64), the oldest that `install.sh` installs
the glibc builds on. maturin and zig come from the `release` group in
`pyproject.toml`, which `just setup` doesn't install. To build a wheel and an
archive as the workflow does, on Linux or macOS:

```bash
rustup target add x86_64-unknown-linux-gnu
uv run --group release maturin build --locked --release --target x86_64-unknown-linux-gnu --zig --compatibility manylinux2014 --out dist
scripts/build.sh --release --target x86_64-unknown-linux-gnu --no-build --package
```

The musl builds also go into the `.deb` and `.rpm` packages, which install
`fico` to `/usr/bin`, and its completion scripts for bash, zsh and fish where
each shell finds them. The musl binary is static, so they depend on no other
package. `[package.metadata.deb]` and `[package.metadata.generate-rpm]` in
`Cargo.toml` describe them, and `scripts/build.sh --deb --rpm` builds them
with [cargo-deb](https://github.com/kornelski/cargo-deb) and
[cargo-generate-rpm](https://github.com/cat-in-136/cargo-generate-rpm), at the
versions that the workflow installs, which Dependabot doesn't update. It runs
the binary first, `fico completion generate`, to write the completion
scripts, so each package builds on a machine of its architecture: the arm64
Linux builds run on `ubuntu-24.04-arm`. An rpm version can't have `-`, so
`0.2.0-rc.1` becomes `0.2.0~rc.1` in both packages, which orders it before
`0.2.0`. After building a musl wheel as above:

```bash
cargo install --locked cargo-deb@3.8.0 cargo-generate-rpm@0.21.1
scripts/build.sh --release --target x86_64-unknown-linux-musl --no-build --deb --rpm
scripts/check-packages.sh dist
```

`scripts/check-packages.sh` reads each package back with dpkg and rpm and
checks that it holds `fico` and the three completion scripts. The release runs
it, and so does CI's `packages` job on every PR, on both architectures.

### Homebrew and winget

Once the GitHub release exists, a stable release also goes to Homebrew and
winget. Pre-releases don't, since both would offer one as the latest version.

- `publish-homebrew` pushes the formula to `Formula/fico.rb` in
  [`fico-dev/homebrew-tap`](https://github.com/fico-dev/homebrew-tap), which
  is generated, so it's only edited here. `packaging/homebrew/fico.rb` is its
  template, valid Ruby with placeholders such as `@VERSION@`, and
  `scripts/homebrew-formula.sh` fills them in from the release's
  `SHA256SUMS`, failing if any is left. It uses the macOS build and, on
  Linux, the static musl builds. To see the formula of a release:
  `scripts/homebrew-formula.sh 0.1.0 SHA256SUMS`.
- `publish-winget` runs [komac](https://github.com/russellbanks/Komac), which
  writes the version's manifests from the last version's and the Windows
  zips, and opens a PR to
  [`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs) from a
  bot account's fork. Microsoft's checks then scan the zips, and a moderator
  merges the PR. It skips with a warning while `FICO.CLI` isn't in winget-pkgs (a 404), and
  fails on any other error from that check, such as an expired token.

Their credentials are in the `release` environment, which only `main` may
use. Each job skips with a warning until its credentials exist:

| Name | Kind | What |
| --- | --- | --- |
| `HOMEBREW_APP_CLIENT_ID` | Variable | The client ID of the GitHub App that pushes to the tap. |
| `HOMEBREW_APP_PRIVATE_KEY` | Secret | A private key of that App. |
| `WINGET_TOKEN` | Secret | The bot account's classic token, with only the `public_repo` scope: komac can't open the PR with a fine-grained token. |

The workflow downloads komac by version and SHA-256, which Dependabot doesn't
update. To update it, set `KOMAC_VERSION` and `KOMAC_SHA256` in
`publish-winget` to the new release and the SHA-256 of its
`komac-<version>-x86_64-unknown-linux-gnu.tar.gz`.

## Style

- Follow standard Rust idioms and `rustfmt` defaults.
- Public items must have doc comments (`///` or `//!`), enforced by the
  `missing_docs` lint in `Cargo.toml`.
- A public function that returns a `Result` has an `# Errors` section, and one
  that can panic a `# Panics` section, enforced by clippy's
  `missing_errors_doc` and `missing_panics_doc` lints in `Cargo.toml`.
- Docs build without rustdoc warnings, private items included (`just doc`), so
  every intra-doc link resolves.
- No `unsafe` code, enforced for all targets by `unsafe_code = "forbid"` in
  `Cargo.toml`.
- New dependencies must pass `cargo deny check` (permissive license, no known
  advisories), and each one is justified in [Dependencies](#dependencies).
- `Cargo.lock` is committed, since `fico` is a binary.

## Dependencies

The team keeps them few, so each one says why it can't be written in-house.
Prefer a crate that is already in the tree, through the SDK or another
dependency, and add a row here with the crate.

| Crate | Why |
| --- | --- |
| `fico-sdk` | The SDK, which holds the product: the CLI is a thin wrapper around it. |
| `clap` 4.6 | Parsing, the help and the usage errors, "did you mean" suggestions and env var fallback. `default-features = false` with `std`, `color`, `help`, `usage`, `error-context`, `suggestions`, `env`, `derive` and `wrap_help`; `color` and `wrap_help` bring `anstream` and `terminal_size`, for the help's colors and width. |
| `tokio` (`process`, `rt`, `signal`) | The SDK is async. `signal` stops cleanly on Ctrl-C, and restores the cursor that a picker hides; `process` runs the build command of `decision init`'s local run, killed when Ctrl-C drops it. |
| `serde` | `Serialize`, to print the SDK's results. Already in the tree, under `serde_json`. |
| `serde_json` | Tool arguments and results. |
| `serde_path_to_error` | Where a JSON-valued option fails to decode, such as `` `--metrics` has an invalid value at `[0].params.tolerance.value`. ``, since serde's own messages can quote the value. Its dependencies are already in the tree. |
| `anstream` | The colors of the stderr messages, respecting `NO_COLOR`, `CLICOLOR_FORCE`, non-terminals and the Windows console. `anstyle` is already in the tree. |
| `url` | The origin of a request that could not reach the platform, for its message. Already in the tree, through the SDK's `reqwest`. |
| `percent-encoding` | Decodes the run ID in a failed request's URL, for the 404 texts of `run clone` and `run compare`. Already in the tree, through `url`. |
| `dialoguer` 0.12 (`default-features = false`, `password`) | Arrow-key pickers for questions, and hidden input for API keys. Reading arrow keys needs the terminal's raw mode, which `unsafe_code = "forbid"` rules out in-house. It draws on stderr. |
| `zeroize` | `Zeroizing<String>` for the API key typed at the hidden prompt. |
| `comfy-table` 8 | The tables on stderr: column widths with Unicode widths, the box, and cell styles. |
| `rustix` (Unix, `termios`) | Puts the terminal's settings back after Ctrl-C at the hidden prompt, which leaves echo off otherwise. Already in the tree, through `terminal_size`; `tcsetattr` in-house would need `unsafe`. The tests also use `pty`, to answer questions in a pseudo-terminal. |
| `jiff` 1 (`default-features = false`, `std`) | The UTC time in push's descriptions. It replaced `chrono`, which is unmaintained (RUSTSEC-2026-0543). `chrono` stays in the tree through the SDK's `rmcp` and `schemars`, so `deny.toml` ignores that advisory until `rmcp` makes it optional (modelcontextprotocol/rust-sdk#1474). |
| `tar` 0.4.46 (`default-features = false`) and `flate2` 1 | `decision init` unpacks its example from a tar.gz, and the tests build the tar.gz files that the mock server serves as multi-file run input and output. Both are already in the tree, through the SDK. |
| `shell-words` 1 | Quotes the paths in the commands that `decision init` lists in its summary, so they can be pasted into a shell. Already in the tree, through `dialoguer`. |

Written in-house: the browser opener (`open`, `xdg-open`, `explorer.exe`) and
the tests' mock server.
