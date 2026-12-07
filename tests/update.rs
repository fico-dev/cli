//! `fico update`, through a copy of the `fico` binary installed in a
//! temporary FICO home as the install script installs it, against a mock
//! server for the release's assets, whose install script only records how
//! it runs.

mod mock_server;
mod support;

use std::path::{Path, PathBuf};

use mock_server::{MockResponse, MockServer};
use serde_json::json;
use support::{Fico, install, temp_dir};

/// The version of the binary under test.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The install script that `fico update` runs here.
const SCRIPT: &str = if cfg!(windows) {
    "install.ps1"
} else {
    "install.sh"
};

/// The `SHA256SUMS` of release `version`.
fn sums(version: &str) -> MockResponse {
    MockResponse::new(200).body(format!(
        "aaaa  fico-{version}-darwin-arm64.tar.gz\nbbbb  fico-{version}-linux-amd64-gnu.tar.gz\n\
         cccc  fico-{version}-windows-amd64.zip\n"
    ))
}

/// An install script that writes its arguments in `args` in the FICO
/// home, one per line, prints `error` as the install scripts print theirs,
/// if any, then exits with `code`.
fn script(error: Option<&str>, code: i32) -> MockResponse {
    let mut script = match cfg!(windows) {
        true => "$args | Set-Content -LiteralPath (Join-Path $env:FICO_HOME 'args')\n".to_owned(),
        false => "printf '%s\\n' \"$@\" > \"$FICO_HOME/args\"\n".to_owned(),
    };
    if let Some(error) = error {
        script += &match cfg!(windows) {
            true => format!("Write-Host 'X Error: {error}'\n"),
            false => format!("printf '%s\\n' '❌ Error: {error}' >&2\n"),
        };
    }
    script += &format!("exit {code}\n");
    MockResponse::new(200).body(script)
}

/// The arguments that the install script got to install `version`.
fn script_args(version: &str) -> Vec<String> {
    let args = match cfg!(windows) {
        true => ["-NoModifyPath", "-Version", version],
        false => ["--no-modify-path", "--version", version],
    };
    args.map(str::to_owned).to_vec()
}

/// A FICO home with `fico` installed by the install script, deleted when
/// dropped.
struct Installed {
    /// The FICO home.
    home: PathBuf,
    /// The binary.
    exe: PathBuf,
}

impl Installed {
    fn new() -> Installed {
        let home = temp_dir("update").join("home");
        let exe = install(&home, Some("install-script"));
        Installed { home, exe }
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.home.parent().unwrap());
    }
}

/// Runs the binary `exe` with `args`, with the FICO home `home`, against a
/// mock server with `responses`, and returns the run and the server.
async fn update(
    home: &Path,
    exe: &Path,
    responses: Vec<MockResponse>,
    args: &[&str],
) -> (support::Run, MockServer) {
    let server = MockServer::start(responses).await;
    let fico = Fico::binary(exe, args)
        .env("FICO_HOME", home.to_str().unwrap())
        .env("FICO_INSTALL_BASE_URL", server.url());
    let run = tokio::task::spawn_blocking(move || fico.run())
        .await
        .unwrap();
    (run, server)
}

/// The paths that `server` was asked for.
fn targets(server: &MockServer) -> Vec<String> {
    server.requests().into_iter().map(|r| r.target).collect()
}

/// The arguments that the install script wrote in the FICO home `home`.
fn written_args(home: &Path) -> Vec<String> {
    let args = std::fs::read_to_string(home.join("args")).expect("the script ran");
    args.lines().map(|line| line.trim().to_owned()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_the_install_script_for_a_newer_release() {
    let installed = Installed::new();
    let (home, exe) = (&installed.home, &installed.exe);
    let responses = vec![sums("99.0.0"), script(None, 0)];
    let (run, server) = update(home, exe, responses, &["update"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json(),
        json!({"previous_version": VERSION, "updated": true, "version": "99.0.0"})
    );
    assert_eq!(
        run.stderr(),
        format!(
            "⏳ Checking the latest version of fico...\n⏳ Updating fico from {VERSION} to \
             99.0.0...\n✅ Updated fico from {VERSION} to 99.0.0.\n"
        )
    );
    assert_eq!(targets(&server), ["/SHA256SUMS", &format!("/{SCRIPT}")]);
    // The exact version, without touching PATH, into the install's FICO
    // home.
    assert_eq!(written_args(home), script_args("99.0.0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_the_latest_version_as_it_is() {
    let installed = Installed::new();
    let (home, exe) = (&installed.home, &installed.exe);
    let (run, server) = update(home, exe, vec![sums(VERSION)], &["update"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json(),
        json!({"previous_version": VERSION, "updated": false, "version": VERSION})
    );
    assert!(
        run.stderr().ends_with(&format!(
            "💡 fico {VERSION} is the latest version already.\n"
        )),
        "{}",
        run.stderr()
    );
    assert_eq!(targets(&server), ["/SHA256SUMS"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn does_not_downgrade_to_an_older_release() {
    let installed = Installed::new();
    let (home, exe) = (&installed.home, &installed.exe);
    let (run, server) = update(home, exe, vec![sums("0.0.0")], &["update"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["updated"], false);
    assert!(
        run.stderr().contains("`fico update --version 0.0.0`"),
        "{}",
        run.stderr()
    );
    assert_eq!(targets(&server), ["/SHA256SUMS"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn installs_the_version_asked_for() {
    let installed = Installed::new();
    let (home, exe) = (&installed.home, &installed.exe);
    let args = ["update", "--version", "v0.0.1"];
    let (run, server) = update(home, exe, vec![script(None, 0)], &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json(),
        json!({"previous_version": VERSION, "updated": true, "version": "0.0.1"})
    );
    assert_eq!(targets(&server), [format!("/{SCRIPT}")]);
    assert_eq!(written_args(home), script_args("0.0.1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn fails_with_the_error_of_the_install_script() {
    let installed = Installed::new();
    let (home, exe) = (&installed.home, &installed.exe);
    let error = "Could not download `x`.";
    let responses = vec![sums("99.0.0"), script(Some(error), 1)];
    let (run, _server) = update(home, exe, responses, &["update"]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr()
            .ends_with("❌ Error: The install script failed: Could not download `x`.\n"),
        "{}",
        run.stderr()
    );
}

/// The real `install.ps1`, run with `-File` as `fico update` runs it, gets
/// `-Version` as a parameter, not as positional text: it asks the server for
/// that version's `SHA256SUMS`, which answers 404 here.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn the_real_install_script_binds_its_arguments() {
    let installed = Installed::new();
    let (home, exe) = (&installed.home, &installed.exe);
    let real = MockResponse::new(200).body(include_str!("../scripts/install.ps1"));
    let responses = vec![real, MockResponse::new(404)];
    let args = ["update", "--version", "0.0.0"];
    let (run, server) = update(home, exe, responses, &args).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    let url = format!("{}/v0.0.0/SHA256SUMS", server.url());
    assert!(run.stderr().contains(&url), "{}", run.stderr());
}

#[tokio::test(flavor = "multi_thread")]
async fn names_a_download_that_fails() {
    let installed = Installed::new();
    let (home, exe) = (&installed.home, &installed.exe);
    let (run, server) = update(home, exe, vec![MockResponse::new(404)], &["update"]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    let url = format!("{}/SHA256SUMS", server.url());
    assert!(
        run.stderr().ends_with(&format!(
            "❌ Error: Could not download `{url}`: it answered 404.\n"
        )),
        "{}",
        run.stderr()
    );
}

#[test]
fn a_version_that_is_not_one_is_a_usage_error() {
    let installed = Installed::new();
    let (home, exe) = (&installed.home, &installed.exe);
    let run = Fico::binary(exe, &["update", "--version", "1.0; rm"])
        .env("FICO_HOME", home.to_str().unwrap())
        .run();
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert!(
        run.stderr().contains("is not a version"),
        "{}",
        run.stderr()
    );
}

#[test]
fn says_how_to_update_what_the_install_script_did_not_install() {
    // A build in `target/`.
    let run = Fico::new(&["update"]).run();
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr()
            .contains("was not installed by the install script"),
        "{}",
        run.stderr()
    );

    // A uv tool.
    let tool = temp_dir("update-uv").join("fico-cli");
    let exe = install(&tool, None);
    std::fs::write(tool.join("pyvenv.cfg"), "").unwrap();
    std::fs::write(tool.join("uv-receipt.toml"), "").unwrap();
    let run = Fico::binary(&exe, &["update"]).run();
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr().contains("`uv tool upgrade fico-cli`"),
        "{}",
        run.stderr()
    );

    // `just install`: the FICO home, without `install.json`.
    let home = temp_dir("update-source").join("home");
    let exe = install(&home, None);
    let run = Fico::binary(&exe, &["update"])
        .env("FICO_HOME", home.to_str().unwrap())
        .run();
    assert_eq!(run.code(), Some(1));
    assert!(run.stderr().contains("`just install`"), "{}", run.stderr());

    // A Homebrew keg.
    let cellar = temp_dir("update-brew").join("Cellar");
    let exe = install(&cellar.join("fico").join("0.0.1"), None);
    let run = Fico::binary(&exe, &["update"]).run();
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr().contains("`brew upgrade fico`"),
        "{}",
        run.stderr()
    );

    for dir in [tool, home, cellar] {
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
