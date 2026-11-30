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

With [uv](https://docs.astral.sh/uv/):

```bash
uv tool install fico-cli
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

## Getting started

If the CLI is installed correctly, open a new shell and run:

```bash
fico --help
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[Apache License, Version 2.0](LICENSE).
