//! `fico update`: updates `fico` with the install script of the latest
//! release, as `uv self update` does with uv's.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, io};

use clap::Args;
use fico_sdk::Client;
use serde_json::{Value, json};

use crate::installation::{self, Installation};
use crate::message;
use crate::options::{self, Quiet};
use crate::{Error, Result};

/// The install script that `fico update` runs on this platform.
#[cfg(not(windows))]
const SCRIPT: &str = "install.sh";
/// The install script that `fico update` runs on this platform.
#[cfg(windows)]
const SCRIPT: &str = "install.ps1";

/// The most redirects that a download follows.
const MAX_REDIRECTS: usize = 5;

/// Update the FICO CLI to its latest version.
///
/// Updates `fico` to the latest release, or to the version that `--version`
/// gives, older ones included. It runs the install script of the latest
/// release, as installing it does: the script checks the download against
/// the release's `SHA256SUMS`, and checks that it runs, before it replaces
/// `fico`. PATH is left as it is. A `fico` that is the latest version
/// already, or a pre-release newer than the latest release, is left as it
/// is. Prints the version before and after, and whether it changed.
///
/// Only a `fico` that the install script installed updates itself. One that
/// uv, pip, cargo, Homebrew or winget installed updates with them, one from
/// a `.deb` or `.rpm` package with the latest release's package, and one
/// that `just install` built updates from its checkout: the command says
/// how.
/// `FICO_INSTALL_BASE_URL` downloads the latest release from a mirror, as
/// for the install scripts.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Update fico to the latest version.

      $ fico update

  - Install version 0.1.0 of fico, older or newer than this one.

      $ fico update --version 0.1.0
",
)]
pub(crate) struct Update {
    /// Version to install, such as `0.1.0`. Defaults to the latest release.
    #[arg(
        id = "target_version",
        long = "version",
        value_name = "VERSION",
        value_parser = installation::version
    )]
    target_version: Option<String>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let home = match Installation::detect()? {
            Installation::Script { home, .. } => home,
            other => return Err(other.cannot_update()),
        };
        let current = env!("CARGO_PKG_VERSION");
        let base = installation::base_url();
        let version = match self.target_version {
            Some(version) if version == current => {
                message::info(quiet, &format!("fico {current} is installed already."));
                return Ok(result(current, current));
            }
            Some(version) => version,
            None => {
                message::in_progress(quiet, "Checking the latest version of fico...");
                let latest = latest_version(&base).await?;
                match installation::compare(&latest, current) {
                    Ordering::Greater => latest,
                    Ordering::Equal => {
                        let text = format!("fico {current} is the latest version already.");
                        message::info(quiet, &text);
                        return Ok(result(current, current));
                    }
                    Ordering::Less => {
                        let text = format!(
                            "fico {current} is newer than the latest release, {latest}. To \
                             install that one, run `fico update --version {latest}`."
                        );
                        message::info(quiet, &text);
                        return Ok(result(current, current));
                    }
                }
            }
        };
        message::in_progress(
            quiet,
            &format!("Updating fico from {current} to {version}..."),
        );
        install(&base, &home, &version).await?;
        message::success(quiet, &format!("Updated fico from {current} to {version}."));
        Ok(result(current, &version))
    }
}

/// The result of `fico update`: the version before and after, and whether
/// it changed.
fn result(previous: &str, version: &str) -> Value {
    json!({
        "previous_version": previous,
        "updated": previous != version,
        "version": version,
    })
}

/// The version of the latest release, from its `SHA256SUMS` at `base`.
///
/// # Errors
///
/// A failure when the download fails, or `SHA256SUMS` lists no archive.
async fn latest_version(base: &str) -> Result<String> {
    let url = format!("{base}/SHA256SUMS");
    let sums = download(&url).await?;
    installation::release_version(&String::from_utf8_lossy(&sums))
        .ok_or_else(|| Error::Failed(format!("`{url}` lists no archive of fico.")))
}

/// Installs `version` into the FICO home `home` with the latest release's
/// install script, from `base`, without changing PATH. The script's
/// messages are for a first install, so they are dropped, but for its
/// error.
///
/// # Errors
///
/// A failure when the script can't be downloaded or run, or fails.
async fn install(base: &str, home: &Path, version: &str) -> Result<()> {
    let script = download(&format!("{base}/{SCRIPT}")).await?;
    let dir = TempDir::new()?;
    let path = dir.0.join(SCRIPT);
    fs::write(&path, script)
        .map_err(|e| Error::Failed(format!("Could not write `{}`: {e}.", path.display())))?;
    let output = script_command(&path, version)
        .env("FICO_HOME", home)
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| Error::Failed(format!("Could not run the install script: {e}.")))?;
    if output.status.success() {
        return Ok(());
    }
    // Its error is the line with `❌ Error:`, on stderr from install.sh and
    // on stdout from install.ps1, whose emoji the console's code page can
    // garble.
    let printed = [output.stderr, output.stdout].concat();
    let printed = String::from_utf8_lossy(&printed);
    let reason = printed
        .lines()
        .find_map(|line| line.split_once("Error: ").map(|(_, reason)| reason.trim()))
        .filter(|reason| !reason.is_empty());
    Err(Error::Failed(match (reason, output.status.code()) {
        (Some(reason), _) => format!("The install script failed: {reason}"),
        (None, Some(code)) => format!("The install script failed with exit code {code}."),
        (None, None) => "The install script was stopped by a signal.".to_owned(),
    }))
}

/// The command that runs the install script `path` to install `version`,
/// with `sh`, or Windows PowerShell on Windows, which every Windows has.
fn script_command(path: &Path, version: &str) -> tokio::process::Command {
    #[cfg(windows)]
    {
        let mut command = tokio::process::Command::new("powershell.exe");
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
            ])
            .arg("-File")
            .arg(path)
            .args(["-NoModifyPath", "-Version", version]);
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = tokio::process::Command::new("sh");
        command
            .arg(path)
            .args(["--no-modify-path", "--version", version]);
        command
    }
}

/// The body of `url`, a public download: without a token, and following
/// redirects to other origins, as GitHub sends its release downloads to a
/// CDN.
///
/// # Errors
///
/// A failure that names `url` when it answers an error status, and the
/// SDK's error when it can't be reached.
async fn download(url: &str) -> Result<Vec<u8>> {
    let mut url = url.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        let client = Client::builder(&url).build()?;
        match client.get(&url).no_auth().send().await {
            Ok(response) => return Ok(response.into_bytes()),
            Err(fico_sdk::Error::Redirect { location, .. }) => url = location,
            Err(error @ fico_sdk::Error::Status { status, .. }) => {
                return Err(Error::Described {
                    text: format!("Could not download `{url}`: it answered {status}."),
                    error,
                });
            }
            Err(error) => return Err(error.into()),
        }
    }
    Err(Error::Failed(format!(
        "Could not download `{url}`: it redirected more than {MAX_REDIRECTS} times."
    )))
}

/// A new directory in the system's temporary directory, deleted with what
/// it holds when dropped.
struct TempDir(PathBuf);

impl TempDir {
    /// Creates the directory, with a name no other directory has.
    ///
    /// # Errors
    ///
    /// A failure when it can't be created.
    fn new() -> Result<TempDir> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.subsec_nanos());
        let mut attempt = 0;
        loop {
            let name = format!("fico-update-{}-{nanos}-{attempt}", std::process::id());
            let dir = env::temp_dir().join(name);
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(TempDir(dir)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => {
                    attempt += 1;
                }
                Err(e) => {
                    return Err(Error::Failed(format!(
                        "Could not create a temporary directory: {e}."
                    )));
                }
            }
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
