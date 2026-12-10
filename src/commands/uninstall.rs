//! `fico uninstall`: deletes `fico` and undoes what the install script
//! did.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::Args;
use fico_sdk::config;
use serde_json::{Value, json};

use crate::commands;
use crate::commands::completion::startup::{self, Places};
use crate::installation::{self, Installation};
use crate::message;
use crate::options::{self, Quiet, Yes};
use crate::{Error, Result};

/// The leftovers of the install scripts in the `bin` directory: the binary
/// they copy before they rename it, and the one that `install.ps1` moves
/// aside, which Windows can't delete while it runs.
const LEFTOVERS: [&str; 3] = ["fico.tmp", "fico.exe.tmp", "fico.exe.old"];

/// What the CLI and its SDK keep in the FICO home besides `bin` and
/// `install.json`, which `--all` deletes: the configuration with the
/// profiles (`config.yaml`), the session tokens (`auth`), the caches
/// (`cache`) and the local runs (`decision`). Nothing else in the directory
/// is deleted, since `FICO_HOME` can be a shared one, such as `~/.local`.
/// Keep it in step with what fico-sdk writes there.
const DATA: [&str; 4] = ["config.yaml", "auth", "cache", "decision"];

/// Uninstall the FICO CLI.
///
/// Deletes `fico` from the `bin` directory of its FICO home, with the `uv`
/// that the CLI keeps there for pushes, and the install script's
/// `install.json`. It also takes that `bin` directory out of PATH, where
/// the install script put it: from `~/.bashrc`, `~/.bash_profile` and
/// `~/.zshrc`, it removes the two lines that the script added, and it
/// deletes fish's `conf.d/fico.fish`; on Windows, it removes the directory
/// from the user Path. `--no-modify-path` leaves PATH as it is. It also
/// takes out the tab completion that `fico completion install` set up, as
/// `fico completion uninstall` does, even with `--no-modify-path`.
///
/// The rest of the FICO home, `$HOME/.fico` or `FICO_HOME`, stays: your
/// profiles, credentials and cache, for a later install. `--all` deletes
/// those too, but not other files that are in the directory, which may be
/// shared (`FICO_HOME=~/.local`). The command asks for a confirmation that `--yes` skips; without a
/// terminal, `--yes` is required. This cannot be undone. Prints what it
/// deleted and the startup files it changed.
///
/// Only a `fico` that the install script or `just install` installed
/// uninstalls itself. One that uv, pip, cargo, Homebrew, winget, apt or dnf
/// installed uninstalls with them: the command says how, and, when `fico
/// completion install` set up completion, to run `fico completion
/// uninstall` first, since they leave it.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Uninstall fico, after a confirmation, and keep your profiles.

      $ fico uninstall

  - Uninstall fico and delete your profiles, credentials and cache, without
    asking for confirmation.

      $ fico uninstall --all --yes
",
)]
pub(crate) struct Uninstall {
    /// Also delete your profiles, credentials and cache in the FICO home.
    #[arg(long)]
    all: bool,
    /// Leave PATH as it is.
    #[arg(long)]
    no_modify_path: bool,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

/// What the command deleted and changed, for its result.
#[derive(Default)]
struct Done {
    /// The files and directories it deleted, in order.
    deleted: Vec<String>,
    /// The startup files it changed, or on Windows the registry key of the
    /// user Path.
    modified: Vec<String>,
}

impl Done {
    /// Records that `path` was deleted.
    fn record_deleted(&mut self, path: &Path) {
        self.deleted.push(path.display().to_string());
    }
}

impl Uninstall {
    /// Runs `fico uninstall`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let (home, exe) = match Installation::detect()? {
            Installation::Script { home, exe } | Installation::Source { home, exe } => (home, exe),
            other => return Err(cannot_uninstall(&other).await),
        };
        let bin = home.join("bin");
        // The FICO home of the profiles, which is the one of the install
        // unless `FICO_HOME` changed since.
        let data = match self.all {
            true => Some(data_home()?),
            false => None,
        };
        let question = match &data {
            None => format!(
                "Uninstall fico from `{}`? Your profiles and cache stay in `{}`.",
                bin.display(),
                home.display()
            ),
            Some(data) => format!(
                "Uninstall fico from `{}`, and delete your profiles, credentials and cache in \
                 `{}`? This cannot be undone.",
                bin.display(),
                data.display()
            ),
        };
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(quiet, "Did not uninstall fico.");
            return Ok(commands::declined());
        }

        let mut done = Done::default();
        // The completions, before anything is deleted, so that a startup
        // file that can't be written stops the command first. Even with
        // `--no-modify-path`, which is only about PATH: the lines do
        // nothing once fico is gone, but they are fico's to take out.
        if let Ok(places) = Places::find().await {
            let removed = startup::remove(&places, quiet)?;
            done.deleted.extend(
                removed
                    .deleted
                    .iter()
                    .map(|path| path.display().to_string()),
            );
            done.modified.extend(
                removed
                    .modified
                    .iter()
                    .map(|path| path.display().to_string()),
            );
        }
        // While `bin` exists, so that the paths in the PATH lines, which
        // may go through symlinks, resolve to it.
        if !self.no_modify_path {
            remove_from_path(&bin, quiet, &mut done).await?;
        }
        // Best effort: a leftover that can't be deleted stays.
        for name in LEFTOVERS {
            let leftover = bin.join(name);
            if fs::remove_file(&leftover).is_ok() {
                done.record_deleted(&leftover);
            }
        }
        for uv in uv_dirs(&bin) {
            delete_dir(&uv, &mut done)?;
        }
        delete_file(&home.join(installation::INSTALL_JSON), &mut done)?;
        delete_file(&home.join("install.json.tmp"), &mut done)?;
        delete_running(&exe, &mut done)?;
        if let Some(data) = &data {
            for name in DATA {
                delete_entry(&data.join(name), &mut done)?;
            }
        }
        // Once the binary is gone: on Windows, when this process exits.
        let mut empty = vec![bin.clone(), home.clone()];
        empty.extend(data.clone());
        delete_when_empty(&exe, &empty, &mut done)?;
        message::success(
            quiet,
            &format!("Uninstalled fico from `{}`.", bin.display()),
        );
        let gone = |dir: &Path| done.deleted.contains(&dir.display().to_string());
        match &data {
            Some(data) if gone(data) => message::success(
                quiet,
                &format!(
                    "Deleted `{}`, with your profiles, credentials and cache.",
                    data.display()
                ),
            ),
            Some(data) => message::success(
                quiet,
                &format!(
                    "Deleted your profiles, credentials and cache in `{}`. It stays, with the \
                     files that fico did not create.",
                    data.display()
                ),
            ),
            None if home.is_dir() => message::info(
                quiet,
                &format!(
                    "Your profiles and cache stay in `{}`: delete it to remove them too.",
                    home.display()
                ),
            ),
            None => {}
        }
        Ok(json!({"deleted": done.deleted, "modified": done.modified}))
    }
}

/// The error of `fico uninstall` for an installation that it doesn't
/// uninstall, with, when `fico completion install` set up completion, how
/// to take it out first, since the package manager leaves it.
async fn cannot_uninstall(installation: &Installation) -> Error {
    let set_up = match Places::find().await {
        Ok(places) => startup::is_set_up(&places),
        Err(_) => false,
    };
    match installation.cannot_uninstall() {
        Error::Failed(text) if set_up => Error::Failed(format!(
            "{text} First, run `fico completion uninstall`, which takes out the completions \
             that `fico completion install` set up in your startup files."
        )),
        error => error,
    }
}

/// The FICO home of the profiles, where `--all` deletes what fico keeps:
/// `FICO_HOME`, or `$HOME/.fico`.
///
/// # Errors
///
/// A failure when it can't be found, and when it is the root or holds the
/// user's home directory, as a `FICO_HOME` set by mistake would.
fn data_home() -> Result<PathBuf> {
    let home = installation::resolve(&config::home_dir()?);
    let user = env::home_dir().map(|user| installation::resolve(&user));
    let holds_user = user.is_some_and(|user| user.starts_with(&home));
    if holds_user || home.parent().is_none() {
        return Err(Error::Failed(format!(
            "The FICO home `{}` holds your home directory, so `--all` does not touch it. Check \
             `FICO_HOME`.",
            home.display()
        )));
    }
    Ok(home)
}

/// The directories of the `uv` that the SDK installs in `bin`,
/// `uv-<version>`.
fn uv_dirs(bin: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(bin) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("uv-"))
        .map(|entry| entry.path())
        .collect();
    dirs.sort();
    dirs
}

/// Deletes the file `path`, if it exists.
///
/// # Errors
///
/// A failure when it exists and can't be deleted.
fn delete_file(path: &Path, done: &mut Done) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => {
            done.record_deleted(path);
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(cannot_delete(path, &e)),
    }
}

/// Deletes the directory `path` and all it holds, if it exists.
///
/// # Errors
///
/// A failure when it exists and can't be deleted.
fn delete_dir(path: &Path, done: &mut Done) -> Result<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => {
            done.record_deleted(path);
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(cannot_delete(path, &e)),
    }
}

/// The failure to delete `path`.
fn cannot_delete(path: &Path, error: &io::Error) -> Error {
    Error::Failed(format!("Could not delete `{}`: {error}.", path.display()))
}

/// Deletes the running binary `exe`. Unix deletes a running binary's file
/// at once. Windows can't, so a hidden PowerShell waits for this process to
/// exit, then deletes it, in [`delete_when_empty`].
///
/// # Errors
///
/// A failure when it can't be deleted.
fn delete_running(exe: &Path, done: &mut Done) -> Result<()> {
    if cfg!(windows) {
        done.record_deleted(exe);
        return Ok(());
    }
    delete_file(exe, done)
}

/// Deletes `path`, a file or a directory with all it holds, if it exists.
///
/// # Errors
///
/// A failure when it exists and can't be deleted.
fn delete_entry(path: &Path, done: &mut Done) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => delete_dir(path, done),
        Ok(_) => delete_file(path, done),
        Err(_) => Ok(()),
    }
}

/// Deletes each of `dirs` that is empty, in order, once the running binary
/// `exe` is gone. On Windows, that is when this process exits, so a hidden
/// PowerShell, which outlives it, waits for that, then deletes `exe` and
/// the directories.
///
/// # Errors
///
/// A failure when PowerShell can't start, on Windows.
fn delete_when_empty(exe: &Path, dirs: &[PathBuf], done: &mut Done) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        /// No console window, and not in this console's group, so Ctrl-C
        /// there doesn't stop it.
        const FLAGS: u32 = 0x0800_0000 | 0x0000_0200;
        // The paths come in env vars, so nothing in them is read as code.
        // `|` can't be in a Windows path.
        const SCRIPT: &str = "$ErrorActionPreference = 'SilentlyContinue'; \
            Wait-Process -Id $env:FICO_UNINSTALL_PID -Timeout 60; \
            for ($i = 0; $i -lt 40 -and (Test-Path -LiteralPath $env:FICO_UNINSTALL_EXE); $i++) { \
                Remove-Item -LiteralPath $env:FICO_UNINSTALL_EXE -Force; \
                if (Test-Path -LiteralPath $env:FICO_UNINSTALL_EXE) { Start-Sleep -Milliseconds 250 } \
            }; \
            foreach ($dir in $env:FICO_UNINSTALL_DIRS -split '\\|') { \
                if ($dir -and (Test-Path -LiteralPath $dir) -and -not (Get-ChildItem -LiteralPath $dir -Force)) { \
                    Remove-Item -LiteralPath $dir -Force \
                } \
            }";
        let joined: Vec<String> = dirs.iter().map(|dir| dir.display().to_string()).collect();
        Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("FICO_UNINSTALL_PID", std::process::id().to_string())
            .env("FICO_UNINSTALL_EXE", exe)
            .env("FICO_UNINSTALL_DIRS", joined.join("|"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(FLAGS)
            .spawn()
            .map_err(|e| {
                Error::Failed(format!(
                    "Could not start PowerShell to delete `{}`: {e}.",
                    exe.display()
                ))
            })?;
        for dir in dirs {
            if !done.deleted.contains(&dir.display().to_string()) && will_be_empty(dir, exe) {
                done.record_deleted(dir);
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        for dir in dirs {
            // Only an empty directory is deleted; one that is not, or not
            // there, stays as it is.
            if fs::remove_dir(dir).is_ok() {
                done.record_deleted(dir);
            }
        }
        Ok(())
    }
}

/// Whether the directory `dir` holds nothing but `exe`, or the directories
/// above it, which PowerShell then deletes.
#[cfg(windows)]
fn will_be_empty(dir: &Path, exe: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().all(|entry| {
        let path = entry.path();
        path == exe || (exe.starts_with(&path) && will_be_empty(&path, exe))
    })
}

/// Takes `bin` out of PATH where `install.sh` put it: the two lines it
/// added to `~/.bashrc`, `~/.bash_profile` and `~/.zshrc`
/// (`$ZDOTDIR/.zshrc`), and fish's `conf.d/fico.fish`, which is deleted
/// once nothing else is in it. Lines for another directory stay.
///
/// # Errors
///
/// A failure when a startup file can't be written.
#[cfg(not(windows))]
async fn remove_from_path(bin: &Path, quiet: bool, done: &mut Done) -> Result<()> {
    let Some(user) = env::home_dir().filter(|user| !user.as_os_str().is_empty()) else {
        return Ok(());
    };
    let dir = |name: &str| {
        env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let zsh = dir("ZDOTDIR").unwrap_or_else(|| user.clone());
    let config = dir("XDG_CONFIG_HOME").unwrap_or_else(|| user.join(".config"));
    let files = [
        (user.join(".bashrc"), Shell::Sh),
        (user.join(".bash_profile"), Shell::Sh),
        (zsh.join(".zshrc"), Shell::Sh),
        (
            config.join("fish").join("conf.d").join("fico.fish"),
            Shell::Fish,
        ),
    ];
    let bin = installation::resolve(bin);
    for (file, shell) in files {
        let Ok(text) = fs::read(&file) else {
            continue;
        };
        let Some(rest) = without_path_lines(&text, shell, &bin, &user) else {
            continue;
        };
        let shown = match file.strip_prefix(&user) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => file.display().to_string(),
        };
        let cannot_write = |e: io::Error| Error::Failed(format!("Could not write `{shown}`: {e}."));
        // Written in place, not renamed over, so that a startup file that
        // is a symlink, as into a dotfiles repository, stays one.
        if shell == Shell::Fish && rest.iter().all(u8::is_ascii_whitespace) {
            fs::remove_file(&file).map_err(cannot_write)?;
            done.record_deleted(&file);
        } else {
            fs::write(&file, rest).map_err(cannot_write)?;
            done.modified.push(file.display().to_string());
        }
        message::success(
            quiet,
            &format!("Removed `{}` from PATH in `{shown}`.", bin.display()),
        );
    }
    Ok(())
}

/// Removes `bin` from the user Path, as `install.ps1` added it: an entry
/// that is `bin`, or the same directory by the unresolved path that
/// `install.ps1` wrote (through a junction, a symlink or a mapped drive),
/// once its variables are expanded, with or without a final `\`.
///
/// # Errors
///
/// A failure when PowerShell can't run or fails.
#[cfg(windows)]
async fn remove_from_path(bin: &Path, quiet: bool, done: &mut Done) -> Result<()> {
    /// The registry key of the user Path.
    const KEY: &str = r"HKEY_CURRENT_USER\Environment";
    // As in install.ps1: the registry's value, not [Environment]'s, which
    // would expand the other entries and write them back expanded; then
    // setting a variable through [Environment] tells running programs, such
    // as Explorer, that the environment changed. Prints `removed` when it
    // removed the entry.
    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
        $key = 'registry::HKEY_CURRENT_USER\\Environment'; \
        $bins = @($env:FICO_UNINSTALL_BIN, $env:FICO_UNINSTALL_BIN_UNRESOLVED | \
            Where-Object { $_ } | ForEach-Object { $_.TrimEnd('\\') }); \
        $current = (Get-Item -LiteralPath $key).GetValue('Path', '', 'DoNotExpandEnvironmentNames'); \
        $entries = @($current -split ';' | Where-Object { $_ }); \
        $kept = @($entries | Where-Object { \
            $bins -notcontains $_.TrimEnd('\\') -and \
            $bins -notcontains [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\\') \
        }); \
        if ($kept.Count -ne $entries.Count) { \
            Set-ItemProperty -LiteralPath $key -Name Path -Value ($kept -join ';') -Type ExpandString; \
            $dummy = 'fico-uninstall-' + [Guid]::NewGuid().ToString(); \
            [Environment]::SetEnvironmentVariable($dummy, 'x', 'User'); \
            [Environment]::SetEnvironmentVariable($dummy, [NullString]::Value, 'User'); \
            'removed' \
        }";
    // The path of `bin` as the install script wrote it, which is not
    // resolved, when it is the same directory.
    let unresolved = config::home_dir()
        .map(|home| home.join("bin"))
        .ok()
        .filter(|path| installation::resolve(path) == installation::resolve(bin))
        .unwrap_or_default();
    let output = tokio::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("FICO_UNINSTALL_BIN", bin)
        .env("FICO_UNINSTALL_BIN_UNRESOLVED", unresolved)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| Error::Failed(format!("Could not run PowerShell: {e}.")))?;
    if !output.status.success() {
        let printed = String::from_utf8_lossy(&output.stderr);
        return Err(Error::Failed(format!(
            "Could not remove `{}` from the user Path: {}",
            bin.display(),
            printed.trim()
        )));
    }
    if String::from_utf8_lossy(&output.stdout).trim() == "removed" {
        done.modified.push(KEY.to_owned());
        message::success(
            quiet,
            &format!("Removed `{}` from your user Path.", bin.display()),
        );
    } else {
        message::info(
            quiet,
            &format!(
                "Did not find `{}` in your user Path: check it, in case it is there by another \
                 name.",
                bin.display()
            ),
        );
    }
    Ok(())
}

/// The shell of a startup file, which sets how `install.sh` wrote its PATH
/// line.
#[cfg(not(windows))]
#[derive(Clone, Copy, PartialEq)]
enum Shell {
    /// `export PATH="<dir>:$PATH"`, for bash and zsh.
    Sh,
    /// `fish_add_path -g "<dir>"`.
    Fish,
}

/// `text`, a startup file, without the lines that `install.sh` added for
/// `bin`: each line that starts with [`installation::MARKER`], with the
/// PATH line after it. `None` when it has none. `user` is the user's home
/// directory, which `$HOME` in a line stands for.
#[cfg(not(windows))]
fn without_path_lines(text: &[u8], shell: Shell, bin: &Path, user: &Path) -> Option<Vec<u8>> {
    let lines: Vec<&[u8]> = text.split_inclusive(|&byte| byte == b'\n').collect();
    let mut rest = Vec::with_capacity(text.len());
    let mut changed = false;
    let mut i = 0;
    while let Some(line) = lines.get(i) {
        let ours = line.starts_with(installation::MARKER.as_bytes())
            && lines
                .get(i + 1)
                .and_then(|next| path_line_dir(next, shell, user))
                .is_some_and(|dir| installation::resolve(&dir) == bin);
        if ours {
            changed = true;
            i += 2;
        } else {
            rest.extend_from_slice(line);
            i += 1;
        }
    }
    changed.then_some(rest)
}

/// The directory that the PATH line `line` of `install.sh` adds, if it is
/// one: unescaped, and with a leading `$HOME` as `user`.
#[cfg(not(windows))]
fn path_line_dir(line: &[u8], shell: Shell, user: &Path) -> Option<PathBuf> {
    let line = std::str::from_utf8(line).ok()?.trim_end();
    let quoted = match shell {
        Shell::Sh => line
            .strip_prefix("export PATH=\"")?
            .strip_suffix(":$PATH\"")?,
        Shell::Fish => line
            .strip_prefix("fish_add_path -g \"")?
            .strip_suffix('"')?,
    };
    // `install.sh` writes the default directory as `$HOME/.fico/bin`, and
    // escapes `\`, `"`, `$` and, for sh, `` ` `` in any other.
    if let Some(rest) = quoted.strip_prefix("$HOME/") {
        return Some(user.join(rest));
    }
    let mut dir = String::with_capacity(quoted.len());
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => dir.extend(chars.next()),
            c => dir.push(c),
        }
    }
    Some(PathBuf::from(dir))
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn removes_the_lines_for_the_directory_only() {
        let user = Path::new("/home/hare");
        // As `remove_from_path` passes it: `/home` is a symlink on macOS.
        let bin = &installation::resolve(Path::new("/home/hare/.fico/bin"));
        let text = format!(
            "alias ll='ls -l'\n{marker} Remove these two lines to undo.\nexport \
             PATH=\"$HOME/.fico/bin:$PATH\"\n{marker} Remove these two lines to \
             undo.\nexport PATH=\"/opt/fico/bin:$PATH\"\nexport EDITOR=vim\n",
            marker = installation::MARKER
        );
        let rest = without_path_lines(text.as_bytes(), Shell::Sh, bin, user).unwrap();
        let expected = format!(
            "alias ll='ls -l'\n{marker} Remove these two lines to undo.\nexport \
             PATH=\"/opt/fico/bin:$PATH\"\nexport EDITOR=vim\n",
            marker = installation::MARKER
        );
        assert_eq!(String::from_utf8(rest).unwrap(), expected);
        let other = &installation::resolve(Path::new("/srv/fico/bin"));
        assert_eq!(
            without_path_lines(text.as_bytes(), Shell::Sh, other, user),
            None
        );
    }

    #[test]
    fn reads_an_escaped_directory() {
        let user = Path::new("/home/hare");
        let line = br#"export PATH="/tmp/a \"b\" \$c \`d\`/bin:$PATH""#;
        let dir = path_line_dir(line, Shell::Sh, user).unwrap();
        assert_eq!(dir, Path::new("/tmp/a \"b\" $c `d`/bin"));
        let line = br#"fish_add_path -g "$HOME/.fico/bin""#;
        let dir = path_line_dir(line, Shell::Fish, user).unwrap();
        assert_eq!(dir, Path::new("/home/hare/.fico/bin"));
    }
}
