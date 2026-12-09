# FICO® CLI

Official command line interface for the FICO® platform: `fico`.

## Install

On Linux and macOS (Apple Silicon):

```bash
curl -fsSL https://github.com/fico-dev/cli/releases/latest/download/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://github.com/fico-dev/cli/releases/latest/download/install.ps1 | iex
```

With [Homebrew](https://brew.sh/), on macOS (Apple Silicon) and Linux:

```bash
brew install fico-dev/tap/fico
```

With [winget](https://learn.microsoft.com/windows/package-manager/winget/), on
Windows:

```powershell
winget install FICO.CLI
```

With [uv](https://docs.astral.sh/uv/):

```bash
uv tool install fico-cli
```

With [cargo-binstall](https://github.com/cargo-bins/cargo-binstall), which
installs the release's binary:

```bash
cargo binstall fico-cli
```

On Debian or Ubuntu, and on Fedora or RHEL, download the `.deb` or `.rpm` for
your architecture, `amd64` or `arm64`, from the
[latest release](https://github.com/fico-dev/cli/releases/latest), then
install it:

```bash
sudo apt install ./fico-<version>-linux-amd64.deb
sudo dnf install ./fico-<version>-linux-amd64.rpm
```

### Downloaded by hand

The ways above install `fico` ready to run. An archive that a browser
downloads from the [releases](https://github.com/fico-dev/cli/releases) is
flagged as coming from the internet: macOS blocks the `fico` in it, and
Windows warns before running `fico.exe`. Clear the flag once, where you
extracted it:

```bash
xattr -d com.apple.quarantine fico
```

```powershell
Unblock-File .\fico.exe
```

### Verify a download

Each release's archives, wheels and packages have a
[build provenance attestation](https://docs.github.com/en/actions/security-for-github-actions/using-artifact-attestations/using-artifact-attestations-to-establish-provenance-for-builds),
which ties the file to the commit and the workflow run that built it. Check
one with the [GitHub CLI](https://cli.github.com/):

```bash
gh attestation verify fico-<version>-linux-amd64.deb --repo fico-dev/cli
```

### Install from source

Building needs:

- `git`
- [Rust](https://www.rust-lang.org/tools/install) (via `rustup`)
- [`just`](https://github.com/casey/just)
- A C compiler: Xcode's command line tools on macOS, `build-essential` on
  Debian or Ubuntu, or the MSVC build tools on Windows, where the commands run
  in Git Bash.

```bash
git clone git@github.com:fico-dev/cli.git && cd cli
just install
```

`just install` builds a release binary and copies it to `$HOME/.fico/bin`, or
to `$FICO_HOME/bin` when `FICO_HOME` is set. Add that directory to your `PATH`.

### Update

```bash
fico update
```

It updates a `fico` that the install script installed to the latest release.
`fico update --version 0.1.0` installs that version instead. Any other `fico`
updates the way it was installed, as `fico update` says:

- Homebrew: `brew upgrade fico`
- winget: `winget upgrade FICO.CLI`
- uv: `uv tool upgrade fico-cli`
- cargo-binstall: `cargo binstall fico-cli`
- `.deb` or `.rpm`: install the latest release's package, as above

### Tab completion

```bash
fico completion install
```

It sets up tab completion of `fico`'s commands and options for your shell,
from `SHELL`, in its startup file: bash, zsh, fish or PowerShell.
`fico completion install zsh` sets up zsh, say, instead. Open a new shell to
use it. It loads the completions of the `fico` that runs the first time you
press Tab after `fico`, so your shell starts as fast as before, the
completions follow `fico update`, and the setup does nothing once `fico` is
gone. Homebrew, apt and dnf
install the completions for bash, zsh and fish with `fico`, so for their
`fico` it only sets up PowerShell.

`fico completion uninstall` takes it out, as `fico uninstall` does. Homebrew,
winget, uv, pip and cargo can't, so run `fico completion uninstall` before you
uninstall `fico` with them.

To set it up yourself instead, as in a dotfiles repository, load the script of
`fico completion generate` in your shell's startup file. These lines load it
each time the shell starts, which takes bash and zsh some tens of
milliseconds. `fico uninstall` names them, but leaves them for you to remove.

```bash
# bash, in ~/.bashrc
if command -v fico >/dev/null 2>&1; then eval "$(fico completion generate bash)"; fi
# zsh, in ~/.zshrc, after compinit
if (( $+commands[fico] )); then eval "$(fico completion generate zsh)"; fi
```

```fish
# fish, in ~/.config/fish/completions/fico.fish
if command -q fico; fico completion generate fish | source; end
```

```powershell
# PowerShell, in $PROFILE
if (Get-Command fico -ErrorAction SilentlyContinue) { fico completion generate powershell | Out-String | Invoke-Expression }
```

For Elvish, add `eval (fico completion generate elvish | slurp)` to `rc.elv`.

### Uninstall

```bash
fico uninstall
```

It deletes `fico`, takes it out of your `PATH`, takes out the tab completion
that `fico completion install` set up, and keeps your profiles in
`$HOME/.fico`. `fico uninstall --all` deletes them too, but not other files in
that directory. Any other `fico` uninstalls the way it was installed, as
`fico uninstall` says, after `fico completion uninstall` if you set up tab
completion:

- Homebrew: `brew uninstall fico`
- winget: `winget uninstall FICO.CLI`
- uv: `uv tool uninstall fico-cli`
- cargo-binstall: `cargo uninstall fico-cli`
- `.deb`: `sudo apt remove fico-cli`
- `.rpm`: `sudo dnf remove fico-cli`

## Getting started

If the CLI is installed correctly, open a new shell and run:

```bash
fico --help
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[Apache License, Version 2.0](LICENSE).
