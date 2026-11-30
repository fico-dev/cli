//! The browser opener: opens a URL or a file with the operating
//! system's opener, `open` on macOS, `xdg-open` on Linux and `explorer.exe`
//! on Windows, found through `PATH` and run without a shell, so nothing in
//! the URL is ever read as a command. Never `cmd /c start`.

use std::ffi::OsStr;
use std::io;
use std::process::{Command, Stdio};

/// The program that opens URLs and files with their default application.
#[cfg(target_os = "macos")]
const OPENER: &str = "open";
/// The program that opens URLs and files with their default application.
#[cfg(windows)]
const OPENER: &str = "explorer.exe";
/// The program that opens URLs and files with their default application.
#[cfg(not(any(target_os = "macos", windows)))]
const OPENER: &str = "xdg-open";

/// Opens `target`, a URL or a path, in the browser, without waiting for it.
///
/// The caller always prints `target` too, for machines without a browser,
/// and decides whether a failure is worth a warning. The opener's own output
/// is dropped, since stdout holds the command's JSON.
///
/// # Errors
///
/// The error of starting the opener, e.g. when it is not installed. An
/// opener that starts and then fails is not reported.
pub(crate) fn open(target: impl AsRef<OsStr>) -> io::Result<()> {
    Command::new(OPENER)
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}
