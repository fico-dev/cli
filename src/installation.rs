//! How the running `fico` was installed, which `fico update` and `fico
//! uninstall` read from where it is: by the install script, `just install`,
//! uv, pip, cargo or cargo-binstall, Homebrew, winget, or a `.deb` or `.rpm`
//! package. The install script puts `fico` in the `bin` directory of its
//! FICO home, and writes `install.json` there, with the channel
//! `install-script`.
//!
//! It also holds what both commands share with the install scripts: where
//! the releases are, the versions they take, and the comment above the PATH
//! lines that `install.sh` adds.

use std::cmp::Ordering;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use fico_sdk::config;
use serde_json::Value;

use crate::{Error, Result};

/// Where the latest release's assets are, as in the install scripts.
const INSTALL_BASE_URL: &str = "https://github.com/fico-dev/cli/releases/latest/download";

/// The env var that replaces [`INSTALL_BASE_URL`], as for the install
/// scripts: for tests and mirrors.
const BASE_URL_ENV: &str = "FICO_INSTALL_BASE_URL";

/// The file in the FICO home where the install script records the install.
pub(crate) const INSTALL_JSON: &str = "install.json";

/// The channel of the install script, in `install.json`.
const SCRIPT_CHANNEL: &str = "install-script";

/// The Homebrew formula, in the `fico-dev/tap` tap, which installs `fico`
/// as `<prefix>/Cellar/fico/<version>/bin/fico`.
const FORMULA: &str = "fico";

/// The winget package, which installs `fico` as
/// `WinGet\Packages\FICO.CLI_<source>\fico.exe`.
const WINGET_PACKAGE: &str = "FICO.CLI";

/// The `.deb` and `.rpm` packages, which install `fico` as `/usr/bin/fico`.
const SYSTEM_PACKAGE: &str = "fico-cli";

/// The page of the latest release, with its `.deb` and `.rpm` packages.
const LATEST_RELEASE: &str = "https://github.com/fico-dev/cli/releases/latest";

/// The start of the comment that `install.sh` writes above the PATH line in
/// a shell's startup file.
#[cfg(not(windows))]
pub(crate) const MARKER: &str = "# Added by the FICO CLI installer.";

/// The platforms of the release archives, as `scripts/build.sh` names them.
const PLATFORMS: [&str; 7] = [
    "linux-amd64-gnu",
    "linux-amd64-musl",
    "linux-arm64-gnu",
    "linux-arm64-musl",
    "darwin-arm64",
    "windows-amd64",
    "windows-arm64",
];

/// How the running `fico` was installed.
pub(crate) enum Installation {
    /// By the install script, as `exe` in the `bin` directory of the FICO
    /// home `home`.
    Script {
        /// The FICO home, with `install.json`.
        home: PathBuf,
        /// The binary.
        exe: PathBuf,
    },
    /// By `just install`, as `exe` in the `bin` directory of the FICO home
    /// `home`, which has no `install.json`.
    Source {
        /// The FICO home.
        home: PathBuf,
        /// The binary.
        exe: PathBuf,
    },
    /// By `uv tool install fico-cli`.
    Uv,
    /// By pip, in the Python environment `env`.
    Pip {
        /// The environment's directory, with `pyvenv.cfg`.
        env: PathBuf,
    },
    /// By `cargo install fico-cli` or `cargo binstall fico-cli`.
    Cargo,
    /// By `brew install fico-dev/tap/fico`.
    Homebrew,
    /// By `winget install FICO.CLI`.
    Winget,
    /// By the `.deb` package of a release.
    Deb,
    /// By the `.rpm` package of a release.
    Rpm,
    /// Some other way, such as a build in `target/`, as `exe`.
    Other {
        /// The binary.
        exe: PathBuf,
    },
}

impl Installation {
    /// How the running `fico` was installed.
    ///
    /// # Errors
    ///
    /// A failure when the path of the running binary can't be found.
    pub(crate) fn detect() -> Result<Installation> {
        let exe = env::current_exe()
            .map_err(|e| Error::Failed(format!("Could not find where this `fico` is: {e}.")))?;
        let fico_home = config::home_dir().ok().map(|home| resolve(&home));
        Ok(Installation::of(resolve(&exe), fico_home.as_deref()))
    }

    /// How the binary `exe` was installed, with `fico_home` the FICO home,
    /// both resolved.
    fn of(exe: PathBuf, fico_home: Option<&Path>) -> Installation {
        let dir = exe.parent();
        let Some(root) = dir.and_then(Path::parent).map(Path::to_path_buf) else {
            return Installation::Other { exe };
        };
        // A Python environment's scripts are in `bin`, or `Scripts` on
        // Windows; uv's tools are Python environments with a receipt.
        if root.join("uv-receipt.toml").is_file() {
            return Installation::Uv;
        }
        if root.join("pyvenv.cfg").is_file() {
            return Installation::Pip { env: root };
        }
        // winget unpacks a portable package in
        // `WinGet\Packages\<package>_<source>`, which `WinGet\Links\fico.exe`
        // or the user Path point to.
        let package = dir.and_then(Path::file_name).and_then(OsStr::to_str);
        let prefix = format!("{WINGET_PACKAGE}_");
        if names(&root, &["Packages", "WinGet"]) && package.is_some_and(|p| starts_with(p, &prefix))
        {
            return Installation::Winget;
        }
        if dir.and_then(Path::file_name) != Some("bin".as_ref()) {
            return Installation::Other { exe };
        }
        // Homebrew links `<prefix>/bin/fico` to the formula's keg,
        // `<prefix>/Cellar/fico/<version>`.
        if root
            .parent()
            .is_some_and(|formula| names(formula, &[FORMULA, "Cellar"]))
        {
            return Installation::Homebrew;
        }
        if let Some(package) = system_package(&exe) {
            return package;
        }
        // cargo-binstall records what it installs as cargo does.
        if root.join(".crates.toml").is_file() || root.join(".crates2.json").is_file() {
            return Installation::Cargo;
        }
        match channel(&root) {
            Some(channel) if channel == SCRIPT_CHANNEL => Installation::Script { home: root, exe },
            None if fico_home == Some(root.as_path()) => Installation::Source { home: root, exe },
            _ => Installation::Other { exe },
        }
    }

    /// The error of `fico update` for an installation that the install
    /// script did not make, with what updates it instead.
    pub(crate) fn cannot_update(&self) -> Error {
        Error::Failed(match self {
            Installation::Uv => {
                "This `fico` was installed with uv, which updates it: run `uv tool upgrade \
                 fico-cli`."
                    .to_owned()
            }
            Installation::Pip { env } => format!(
                "This `fico` was installed with pip, in the Python environment `{}`, which \
                 updates it: run `pip install --upgrade fico-cli` there.",
                env.display()
            ),
            Installation::Cargo => {
                "This `fico` was installed with cargo, which updates it: run `cargo binstall \
                 fico-cli`, or `cargo install fico-cli` without cargo-binstall."
                    .to_owned()
            }
            Installation::Homebrew => format!(
                "This `fico` was installed with Homebrew, which updates it: run `brew upgrade \
                 {FORMULA}`."
            ),
            Installation::Winget => format!(
                "This `fico` was installed with winget, which updates it: run `winget upgrade \
                 {WINGET_PACKAGE}`."
            ),
            Installation::Deb => format!(
                "This `fico` was installed with a .deb package. To update it, download the .deb \
                 of the latest release, from {LATEST_RELEASE}, and run `sudo apt install \
                 ./<file>.deb`."
            ),
            Installation::Rpm => format!(
                "This `fico` was installed with an .rpm package. To update it, download the .rpm \
                 of the latest release, from {LATEST_RELEASE}, and run `sudo dnf install \
                 ./<file>.rpm`."
            ),
            Installation::Source { .. } => {
                "This `fico` was built from source with `just install`. To update it, pull the \
                 latest changes and run `just install` again."
                    .to_owned()
            }
            Installation::Script { exe, .. } | Installation::Other { exe } => format!(
                "This `fico`, `{}`, was not installed by the install script, so it can't update \
                 itself. Update it the way you installed it.",
                exe.display()
            ),
        })
    }

    /// The error of `fico uninstall` for an installation that neither the
    /// install script nor `just install` made, with what uninstalls it
    /// instead.
    pub(crate) fn cannot_uninstall(&self) -> Error {
        Error::Failed(match self {
            Installation::Uv => {
                "This `fico` was installed with uv, which uninstalls it: run `uv tool uninstall \
                 fico-cli`."
                    .to_owned()
            }
            Installation::Pip { env } => format!(
                "This `fico` was installed with pip, in the Python environment `{}`, which \
                 uninstalls it: run `pip uninstall fico-cli` there.",
                env.display()
            ),
            Installation::Cargo => {
                "This `fico` was installed with cargo, which uninstalls it: run `cargo uninstall \
                 fico-cli`."
                    .to_owned()
            }
            Installation::Homebrew => format!(
                "This `fico` was installed with Homebrew, which uninstalls it: run `brew \
                 uninstall {FORMULA}`."
            ),
            Installation::Winget => format!(
                "This `fico` was installed with winget, which uninstalls it: run `winget \
                 uninstall {WINGET_PACKAGE}`."
            ),
            Installation::Deb => format!(
                "This `fico` was installed with a .deb package, which apt uninstalls: run `sudo \
                 apt remove {SYSTEM_PACKAGE}`."
            ),
            Installation::Rpm => format!(
                "This `fico` was installed with an .rpm package, which dnf uninstalls: run `sudo \
                 dnf remove {SYSTEM_PACKAGE}`."
            ),
            Installation::Script { exe, .. }
            | Installation::Source { exe, .. }
            | Installation::Other { exe } => format!(
                "This `fico`, `{}`, was not installed by the install script, so it can't \
                 uninstall itself. Uninstall it the way you installed it.",
                exe.display()
            ),
        })
    }
}

/// Whether the directory `path` and the ones above it have the names
/// `names`, in order, ignoring ASCII case, as Windows does.
fn names(path: &Path, names: &[&str]) -> bool {
    let mut ancestors = path.ancestors();
    names.iter().all(|name| {
        ancestors
            .next()
            .and_then(Path::file_name)
            .and_then(OsStr::to_str)
            .is_some_and(|found| found.eq_ignore_ascii_case(name))
    })
}

/// Whether `text` starts with `prefix`, ignoring ASCII case.
fn starts_with(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// The `.deb` or `.rpm` package that installed the binary `exe`, on Linux,
/// where both install it as `/usr/bin/fico`: dpkg keeps a list of each
/// package's files, and rpm can name the package that owns a file.
fn system_package(exe: &Path) -> Option<Installation> {
    if !cfg!(target_os = "linux") || exe != Path::new("/usr/bin/fico") {
        return None;
    }
    let dpkg = format!("/var/lib/dpkg/info/{SYSTEM_PACKAGE}.list");
    if Path::new(&dpkg).is_file() {
        return Some(Installation::Deb);
    }
    rpm_owns(exe).then_some(Installation::Rpm)
}

/// Whether rpm says that the `fico-cli` package owns the file `exe`. A
/// missing `rpm` counts as no.
fn rpm_owns(exe: &Path) -> bool {
    Command::new("rpm")
        .args(["-qf", "--queryformat", "%{NAME}"])
        .arg(exe)
        .output()
        .is_ok_and(|out| out.status.success() && out.stdout == SYSTEM_PACKAGE.as_bytes())
}

/// The channel in `install.json` in `home`, if it has one.
fn channel(home: &Path) -> Option<String> {
    let text = fs::read_to_string(home.join(INSTALL_JSON)).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value.get("channel")?.as_str().map(str::to_owned)
}

/// `path` with its symlinks resolved, as `fs::canonicalize` does, so that
/// two paths to the same place compare equal, such as `/tmp` and
/// `/private/tmp` on macOS. Only the part of `path` that exists can be
/// resolved, so the rest follows it as it is. On Windows, without the
/// `\\?\` that `fs::canonicalize` adds, which the install script's paths
/// don't have.
pub(crate) fn resolve(path: &Path) -> PathBuf {
    let mut existing = path;
    let mut rest = Vec::new();
    let resolved = loop {
        if let Ok(resolved) = fs::canonicalize(existing) {
            break resolved;
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name);
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    };
    #[cfg(windows)]
    let resolved = match resolved
        .to_str()
        .and_then(|path| path.strip_prefix(r"\\?\"))
    {
        Some(plain) if !plain.starts_with(r"UNC\") => PathBuf::from(plain),
        _ => resolved,
    };
    rest.iter()
        .rev()
        .fold(resolved, |path, name| path.join(name))
}

/// Where the latest release's assets are, without a final `/`:
/// `FICO_INSTALL_BASE_URL` when it is set and not blank, else GitHub.
pub(crate) fn base_url() -> String {
    let url = env::var(BASE_URL_ENV)
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| INSTALL_BASE_URL.to_owned());
    url.trim().trim_end_matches('/').to_owned()
}

/// The version of the release whose `SHA256SUMS` is `sums`: the one in the
/// names of its archives, `fico-<version>-<platform>.tar.gz` or `.zip`.
pub(crate) fn release_version(sums: &str) -> Option<String> {
    sums.lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .find_map(archive_version)
}

/// The version in the name of the release archive `file`.
fn archive_version(file: &str) -> Option<String> {
    let name = file.strip_prefix("fico-")?;
    let name = name
        .strip_suffix(".tar.gz")
        .or_else(|| name.strip_suffix(".zip"))?;
    PLATFORMS
        .iter()
        .find_map(|platform| name.strip_suffix(platform)?.strip_suffix('-'))
        .filter(|version| is_version(version))
        .map(str::to_owned)
}

/// Whether `text` is a version as the install scripts take it: letters,
/// digits, dots and dashes.
fn is_version(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// The value parser of `fico update --version`: a version, such as `0.1.0`,
/// without the `v` it may start with, as the install scripts take it.
///
/// # Errors
///
/// The text of clap's usage error, for a value that is not a version.
pub(crate) fn version(value: &str) -> Result<String, String> {
    let version = value.strip_prefix('v').unwrap_or(value);
    match is_version(version) {
        true => Ok(version.to_owned()),
        false => Err("it is not a version, such as 0.1.0".to_owned()),
    }
}

/// An identifier of a pre-release, such as `rc` or `1` in `0.2.0-rc.1`. A
/// number comes before any text, as semver orders them.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Identifier<'a> {
    /// Digits only, compared as numbers.
    Number(u64),
    /// Anything else, compared as ASCII.
    Text(&'a str),
}

/// The order of the versions `a` and `b`, as semver orders them: by their
/// numbers, then a pre-release, such as `0.2.0-rc.1`, before its release,
/// and pre-releases by their identifiers. Build metadata, after `+`, is
/// ignored.
pub(crate) fn compare(a: &str, b: &str) -> Ordering {
    let (a_numbers, a_pre) = parts(a);
    let (b_numbers, b_pre) = parts(b);
    a_numbers
        .cmp(&b_numbers)
        .then_with(|| match (a_pre, b_pre) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => pre_release(a).cmp(pre_release(b)),
        })
}

/// The numbers of `version`, and its pre-release, if any.
fn parts(version: &str) -> (Vec<u64>, Option<&str>) {
    let version = version
        .split_once('+')
        .map_or(version, |(version, _)| version);
    let (numbers, pre) = match version.split_once('-') {
        Some((numbers, pre)) => (numbers, Some(pre)),
        None => (version, None),
    };
    let numbers = numbers
        .split('.')
        .map(|number| number.parse().unwrap_or(0))
        .collect();
    (numbers, pre)
}

/// The identifiers of the pre-release `pre`.
fn pre_release(pre: &str) -> impl Iterator<Item = Identifier<'_>> {
    pre.split('.')
        .map(|id| id.parse().map_or(Identifier::Text(id), Identifier::Number))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_versions_as_semver() {
        let ordered = [
            "0.0.2",
            "0.0.10",
            "0.1.0-alpha",
            "0.1.0-alpha.1",
            "0.1.0-alpha.beta",
            "0.1.0-beta.2",
            "0.1.0-beta.11",
            "0.1.0-rc.1",
            "0.1.0",
            "1.0.0",
        ];
        for (i, a) in ordered.iter().enumerate() {
            for (j, b) in ordered.iter().enumerate() {
                assert_eq!(compare(a, b), i.cmp(&j), "{a} vs {b}");
            }
        }
        assert_eq!(compare("0.1.0+build.5", "0.1.0"), Ordering::Equal);
    }

    #[test]
    fn reads_the_version_of_a_release() {
        let sums = "\
aaaa  fico-0.2.0-rc.1-darwin-arm64.tar.gz
bbbb  fico-0.2.0-rc.1-windows-amd64.zip
";
        assert_eq!(release_version(sums).as_deref(), Some("0.2.0-rc.1"));
        assert_eq!(release_version("aaaa  LICENSE\n"), None);
        assert_eq!(
            release_version("aaaa  fico-0.1.0-plan9-amd64.tar.gz\n"),
            None
        );
    }

    #[test]
    fn finds_homebrew_and_winget_by_their_paths() {
        let of = |exe: &str| Installation::of(PathBuf::from(exe), None);
        assert!(matches!(
            of("/opt/homebrew/Cellar/fico/0.1.0/bin/fico"),
            Installation::Homebrew
        ));
        assert!(matches!(
            of("/home/linuxbrew/.linuxbrew/Cellar/fico/0.1.0_1/bin/fico"),
            Installation::Homebrew
        ));
        assert!(matches!(
            of("/opt/homebrew/Cellar/other/0.1.0/bin/fico"),
            Installation::Other { .. }
        ));
        // With `/`, which Windows reads as `\`, so this runs on every OS.
        let packages = "C:/Users/hare/AppData/Local/Microsoft/WinGet/Packages";
        let source = "Microsoft.Winget.Source_8wekyb3d8bbwe";
        assert!(matches!(
            of(&format!("{packages}/FICO.CLI_{source}/fico.exe")),
            Installation::Winget
        ));
        assert!(matches!(
            of(&format!("{packages}/fico.cli_{source}/fico.exe")),
            Installation::Winget
        ));
        assert!(matches!(
            of(&format!("{packages}/FICO.CLIX_{source}/fico.exe")),
            Installation::Other { .. }
        ));
    }

    #[test]
    fn takes_a_version_with_or_without_v() {
        assert_eq!(version("v0.1.0").as_deref(), Ok("0.1.0"));
        assert_eq!(version("0.2.0-rc.1").as_deref(), Ok("0.2.0-rc.1"));
        assert!(version("0.1.0; rm").is_err());
        assert!(version("v").is_err());
    }
}
