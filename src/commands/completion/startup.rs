//! The startup files where `fico completion install` sets up completion,
//! and where `fico completion uninstall` and `fico uninstall` take it out.
//!
//! A setup is two lines: a comment that starts with [`MARKER`], and the
//! shell's line. The line registers a stand-in completion for `fico`,
//! which, the first time it completes in a shell, loads the script of
//! `fico completion generate` and completes with it: the script is large,
//! and parsing it at each start would slow every shell down. So it follows
//! `fico update`, and does nothing once `fico` is gone. Only those two
//! lines are ever removed. Any other
//! line that runs `fico completion` is the user's, which is only reported,
//! since removing a line of theirs could break their file. fish's setup is
//! a file of its own, `completions/fico.fish`, which fish loads the first
//! time it completes `fico`, and which is deleted once nothing else is in
//! it.
//!
//! Files are written in place, so that a startup file that is a symlink, as
//! into a dotfiles repository, stays one. Their line endings stay as they
//! are, and a PowerShell profile in UTF-16, as Windows PowerShell writes
//! files, stays in UTF-16.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::ValueEnum;

use crate::message;
use crate::{Error, Result};

/// The start of the comment above each setup line.
pub(crate) const MARKER: &str = "# Added by fico completion install.";

/// What a line holds when it runs `fico completion`.
const COMMAND: &[u8] = b"fico completion";

/// The env var that replaces the Documents folder of Windows, which holds
/// the PowerShell profiles: for tests, which must not touch the real ones.
#[cfg(windows)]
const DOCUMENTS_ENV: &str = "FICO_DOCUMENTS_DIR";

/// bash's line, only in an interactive shell, since `~/.bashrc` is also
/// read by some that are not, such as `ssh host command`. The stand-in
/// `_fico` loads the script, which replaces it, then calls the script's
/// `_fico`; without a script, as once fico is gone, it completes nothing,
/// rather than call itself again.
const BASH_LINE: &str = r#"if [[ $- == *i* ]] && command -v fico >/dev/null 2>&1; then _fico() { local script; script="$(fico completion generate bash 2>/dev/null)" || return; eval "$script" && _fico "$@"; }; complete -F _fico -o bashdefault -o default fico; fi"#;

/// zsh's line, with a stand-in `_fico` as bash's. It must call the
/// script's `_fico` itself: in `eval`, the script sees `(eval)` atop the
/// function stack, so it only registers itself. Registering needs
/// `compdef`, which `compinit` defines; when a plugin manager runs
/// `compinit` later, as zinit's turbo mode and zsh-defer do, a `precmd`
/// hook registers it before the first prompt that has it, then removes
/// itself.
const ZSH_LINE: &str = r#"if (( $+commands[fico] )); then _fico() { local script; script="$(fico completion generate zsh 2>/dev/null)" || return; eval "$script" && _fico "$@"; }; __fico_completion() { (( $+functions[compdef] )) || return 0; add-zsh-hook -d precmd __fico_completion; compdef _fico fico; }; autoload -Uz add-zsh-hook; add-zsh-hook precmd __fico_completion; __fico_completion; fi"#;

/// fish's line, in its own file, which fish loads the first time it
/// completes `fico`.
const FISH_LINE: &str = "if command -q fico; fico completion generate fish | source; end";

/// PowerShell's line, in a profile. The stand-in completer loads the
/// script, which registers the script's completer in its place, then
/// completes the command again, which runs that one. The command's text
/// ends before a space that follows it, where the cursor may be, so it is
/// padded to the cursor.
const POWERSHELL_LINE: &str = "if (Get-Command fico -CommandType Application -ErrorAction SilentlyContinue) { Register-ArgumentCompleter -Native -CommandName fico -ScriptBlock { param($word, $ast, $cursor) $code = fico completion generate powershell 2>$null | Out-String; if (-not $code.Trim()) { return }; Invoke-Expression $code; $at = $cursor - $ast.Extent.StartOffset; [System.Management.Automation.CommandCompletion]::CompleteInput($ast.Extent.Text.PadRight($at), $at, $null).CompletionMatches } }";

/// A shell that `fico completion install` sets up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Shell {
    /// bash.
    Bash,
    /// zsh.
    Zsh,
    /// fish.
    Fish,
    /// Windows PowerShell and PowerShell 7.
    Powershell,
}

impl Shell {
    /// The shell's name on the command line and in the result.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Shell::Bash => "bash",
            Shell::Zsh => "zsh",
            Shell::Fish => "fish",
            Shell::Powershell => "powershell",
        }
    }

    /// The shell's name in messages.
    pub(crate) fn title(self) -> &'static str {
        match self {
            Shell::Powershell => "PowerShell",
            shell => shell.name(),
        }
    }

    /// The shell in `SHELL`, or PowerShell on Windows without it, as
    /// clap_complete reads it. `Err` holds the name of a shell that
    /// `fico completion install` doesn't set up, `None` when there is
    /// none.
    pub(crate) fn from_env() -> Result<Shell, Option<&'static str>> {
        match clap_complete::Shell::from_env() {
            Some(clap_complete::Shell::Bash) => Ok(Shell::Bash),
            Some(clap_complete::Shell::Zsh) => Ok(Shell::Zsh),
            Some(clap_complete::Shell::Fish) => Ok(Shell::Fish),
            Some(clap_complete::Shell::PowerShell) => Ok(Shell::Powershell),
            Some(clap_complete::Shell::Elvish) => Err(Some("Elvish")),
            _ => Err(None),
        }
    }

    /// The line that `fico completion install` writes below the comment.
    pub(crate) fn line(self) -> &'static str {
        self.lines()[0]
    }

    /// Every line that a release has written below the comment, the
    /// current one first, which uninstall removes. When the line changes,
    /// the old one stays in this list.
    fn lines(self) -> &'static [&'static str] {
        match self {
            Shell::Bash => &[BASH_LINE],
            Shell::Zsh => &[ZSH_LINE],
            Shell::Fish => &[FISH_LINE],
            Shell::Powershell => &[POWERSHELL_LINE],
        }
    }

    /// The comment above the line.
    fn comment(self) -> String {
        match self {
            Shell::Fish => format!("{MARKER} Delete this file to undo."),
            _ => format!("{MARKER} Remove these two lines to undo."),
        }
    }
}

/// A startup file of a shell.
#[derive(Clone, Debug)]
pub(crate) struct StartupFile {
    /// Its path.
    pub(crate) path: PathBuf,
    /// The shell that reads it.
    pub(crate) shell: Shell,
    /// Whether the file is fico's own, fish's `completions/fico.fish`,
    /// which is deleted rather than left empty.
    own: bool,
}

impl StartupFile {
    /// The file `path` of `shell`.
    fn new(path: PathBuf, shell: Shell) -> StartupFile {
        StartupFile {
            path,
            shell,
            own: false,
        }
    }
}

/// A PowerShell, and the directory of its profiles.
#[derive(Clone, Debug)]
pub(crate) struct PowerShell {
    /// The program that runs it.
    #[cfg_attr(not(windows), allow(dead_code, reason = "Windows reads it"))]
    program: &'static str,
    /// Its name in messages.
    #[cfg_attr(not(windows), allow(dead_code, reason = "Windows reads it"))]
    title: &'static str,
    /// The directory of its profiles.
    dir: PathBuf,
}

/// Where the startup files are.
pub(crate) struct Places {
    /// The user's home directory.
    user: PathBuf,
    /// zsh's, `ZDOTDIR` or the home directory.
    zsh: PathBuf,
    /// The config directory, `XDG_CONFIG_HOME` or `~/.config`.
    config: PathBuf,
    /// The PowerShells: on Windows, Windows PowerShell and PowerShell 7,
    /// whose profiles are in the Documents folder; elsewhere, PowerShell
    /// 7, whose profiles are in the config directory.
    powershells: Vec<PowerShell>,
}

impl Places {
    /// Where the startup files are for the user who runs fico.
    ///
    /// # Errors
    ///
    /// A failure when the home directory can't be found.
    pub(crate) async fn find() -> Result<Places> {
        let user = user_home().ok_or_else(|| {
            Error::Failed("Could not find your home directory: set `HOME`.".to_owned())
        })?;
        let zsh = var_dir("ZDOTDIR").unwrap_or_else(|| user.clone());
        let config = var_dir("XDG_CONFIG_HOME").unwrap_or_else(|| user.join(".config"));
        let powershells = powershells(&user, &config).await;
        Ok(Places {
            user,
            zsh,
            config,
            powershells,
        })
    }

    /// `path` for messages: under the home directory, as `~/…`.
    pub(crate) fn shown(&self, path: &Path) -> String {
        match path.strip_prefix(&self.user) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        }
    }

    /// The files where `fico completion install` writes the setup of
    /// `shell`, but for PowerShell, whose profiles depend on which
    /// PowerShells run: see [`powershell_files`]. bash's `~/.bash_profile`
    /// gets it only when it exists, as with `install.sh`: macOS's Terminal
    /// starts bash as a login shell, which reads only that file, and
    /// creating it would hide `~/.profile`.
    pub(crate) fn install_files(&self, shell: Shell) -> Vec<StartupFile> {
        let mut files = self.setup_files(shell);
        if shell == Shell::Bash {
            files.retain(|file| !file.path.ends_with(".bash_profile") || file.path.is_file());
        }
        files
    }

    /// Every file where `fico completion install` may have written the
    /// setup of `shell`.
    fn setup_files(&self, shell: Shell) -> Vec<StartupFile> {
        match shell {
            Shell::Bash => vec![
                StartupFile::new(self.user.join(".bashrc"), shell),
                StartupFile::new(self.user.join(".bash_profile"), shell),
            ],
            Shell::Zsh => vec![StartupFile::new(self.zsh.join(".zshrc"), shell)],
            Shell::Fish => vec![StartupFile {
                path: self.fish().join("completions").join("fico.fish"),
                shell,
                own: true,
            }],
            Shell::Powershell => self
                .powershells
                .iter()
                .map(|powershell| StartupFile::new(powershell.dir.join("profile.ps1"), shell))
                .collect(),
        }
    }

    /// Every file where `fico completion install` may have written, for
    /// any shell.
    fn all_setup_files(&self) -> Vec<StartupFile> {
        Shell::value_variants()
            .iter()
            .flat_map(|&shell| self.setup_files(shell))
            .collect()
    }

    /// The files to look for other lines that run `fico completion` in:
    /// those of the setups, and the other startup files where people set
    /// completion up by hand, such as the profile of the PowerShell
    /// console, which `$PROFILE` names.
    fn scanned_files(&self) -> Vec<StartupFile> {
        let mut files = self.all_setup_files();
        files.push(StartupFile::new(self.user.join(".profile"), Shell::Bash));
        files.push(StartupFile::new(self.zsh.join(".zprofile"), Shell::Zsh));
        files.push(StartupFile::new(self.zsh.join(".zshenv"), Shell::Zsh));
        files.push(StartupFile::new(
            self.fish().join("config.fish"),
            Shell::Fish,
        ));
        for powershell in &self.powershells {
            let profile = powershell.dir.join("Microsoft.PowerShell_profile.ps1");
            files.push(StartupFile::new(profile, Shell::Powershell));
        }
        files
    }

    /// fish's config directory.
    fn fish(&self) -> PathBuf {
        self.config.join("fish")
    }
}

/// The user's home directory, where bash, zsh and fish look: `HOME`, which
/// Git Bash sets on Windows too, else the system's.
fn user_home() -> Option<PathBuf> {
    var_dir("HOME")
        .or_else(env::home_dir)
        .filter(|user| !user.as_os_str().is_empty())
}

/// The directory in the env var `name`, unless it is unset or empty.
fn var_dir(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The PowerShells, with the directories of their profiles: on Windows,
/// in the Documents folder, which may be elsewhere, as in OneDrive.
#[cfg(windows)]
async fn powershells(user: &Path, _config: &Path) -> Vec<PowerShell> {
    let documents = documents(user).await;
    vec![
        PowerShell {
            program: "powershell.exe",
            title: "Windows PowerShell",
            dir: documents.join("WindowsPowerShell"),
        },
        PowerShell {
            program: "pwsh",
            title: "PowerShell 7",
            dir: documents.join("PowerShell"),
        },
    ]
}

/// The PowerShells, with the directories of their profiles: PowerShell 7,
/// in the config directory, as `$PROFILE` has it on macOS and Linux.
#[cfg(not(windows))]
async fn powershells(_user: &Path, config: &Path) -> Vec<PowerShell> {
    vec![PowerShell {
        program: "pwsh",
        title: "PowerShell",
        dir: config.join("powershell"),
    }]
}

/// The Documents folder of Windows: [`DOCUMENTS_ENV`], or the one that
/// PowerShell reports, in UTF-8, or `Documents` in the home directory when
/// PowerShell can't run.
#[cfg(windows)]
async fn documents(user: &Path) -> PathBuf {
    if let Some(dir) = var_dir(DOCUMENTS_ENV) {
        return dir;
    }
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
        [Environment]::GetFolderPath('MyDocuments')";
    if let Ran::Output(dir) = run_powershell("powershell.exe", script).await
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }
    user.join("Documents")
}

/// The result of running a script in a PowerShell.
#[cfg(windows)]
enum Ran {
    /// What the script printed, trimmed.
    Output(String),
    /// The PowerShell is not installed.
    Missing,
    /// The PowerShell is installed but could not run the script.
    Failed,
}

/// Runs `script` in the PowerShell `program`.
#[cfg(windows)]
async fn run_powershell(program: &str, script: &str) -> Ran {
    let output = match tokio::process::Command::new(program)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(std::process::Stdio::null())
        // Another PowerShell's module path can keep this one from loading
        // its own modules (`Get-ExecutionPolicy` is in one), so it builds
        // its default.
        .env_remove("PSModulePath")
        .output()
        .await
    {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ran::Missing,
        Err(_) => return Ran::Failed,
    };
    if output.status.success() {
        Ran::Output(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Ran::Failed
    }
}

/// Whether the execution policy `policy`, as `Get-ExecutionPolicy` prints
/// it, runs a profile that no one signed. `Restricted`, the default of
/// Windows PowerShell, runs no script, and `AllSigned` only signed ones,
/// so a profile there would fail at each start.
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "Windows and the tests read it")
)]
fn runs_profiles(policy: &str) -> bool {
    let policy = policy.trim();
    !policy.eq_ignore_ascii_case("Restricted") && !policy.eq_ignore_ascii_case("AllSigned")
}

/// The profiles where `fico completion install powershell` writes. On
/// Windows, those of each PowerShell that runs and runs profiles; a
/// PowerShell that isn't installed is left out, and so is one whose execution
/// policy runs none or that can't run, with a warning that says what to do.
/// Elsewhere, PowerShell's, whose execution policy does nothing.
///
/// # Errors
///
/// A failure when no PowerShell is left.
#[cfg(windows)]
pub(crate) async fn powershell_files(places: &Places, quiet: bool) -> Result<Vec<StartupFile>> {
    let mut files = Vec::new();
    let mut blocked = Vec::new();
    for powershell in &places.powershells {
        let policy = match run_powershell(powershell.program, "Get-ExecutionPolicy").await {
            Ran::Output(policy) => policy,
            // Not installed: a stock Windows has no PowerShell 7.
            Ran::Missing => continue,
            Ran::Failed => {
                blocked.push(format!(
                    "Could not run {} to read its execution policy, so its completions were \
                     not set up. Once it runs, run `fico completion install powershell` again.",
                    powershell.title
                ));
                continue;
            }
        };
        let profile = powershell.dir.join("profile.ps1");
        if runs_profiles(&policy) {
            files.push(StartupFile::new(profile, Shell::Powershell));
        } else {
            blocked.push(format!(
                "The execution policy of {}, `{policy}`, runs no profile, so its completions \
                 were not set up. To allow profiles, run `Set-ExecutionPolicy -Scope \
                 CurrentUser RemoteSigned` there, then `fico completion install powershell` \
                 again.",
                powershell.title
            ));
        }
    }
    if files.is_empty() {
        return Err(Error::Failed(blocked.into_iter().next().unwrap_or_else(
            || "Could not run PowerShell: neither `powershell.exe` nor `pwsh` runs.".to_owned(),
        )));
    }
    for text in blocked {
        message::warning(quiet, &text);
    }
    Ok(files)
}

/// The profiles where `fico completion install powershell` writes. On
/// Windows, those of each PowerShell that runs and runs profiles; a
/// PowerShell whose execution policy runs none is left out, with a warning
/// that says how to allow them. Elsewhere, PowerShell's, whose execution
/// policy does nothing.
///
/// # Errors
///
/// A failure when no PowerShell is left, on Windows.
#[cfg(not(windows))]
pub(crate) async fn powershell_files(places: &Places, _quiet: bool) -> Result<Vec<StartupFile>> {
    Ok(places.setup_files(Shell::Powershell))
}

/// How a startup file is encoded: as it is, in UTF-8 or the system's code
/// page, or in UTF-16 after a BOM, as Windows PowerShell's `Out-File`
/// writes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Encoding {
    /// As it is.
    Bytes,
    /// UTF-16, little-endian.
    Utf16Le,
    /// UTF-16, big-endian.
    Utf16Be,
}

/// The text of a startup file: its bytes, or, for UTF-16, its text in
/// UTF-8, without the BOM.
#[derive(Debug, PartialEq)]
struct Text {
    /// How the file is encoded.
    encoding: Encoding,
    /// Its bytes.
    bytes: Vec<u8>,
}

impl Text {
    /// The text of the file's bytes `raw`, or `None` when they are UTF-16
    /// that doesn't decode.
    fn decode(raw: Vec<u8>) -> Option<Text> {
        let (encoding, rest) = match raw.as_slice() {
            [0xFF, 0xFE, rest @ ..] => (Encoding::Utf16Le, rest),
            [0xFE, 0xFF, rest @ ..] => (Encoding::Utf16Be, rest),
            _ => {
                return Some(Text {
                    encoding: Encoding::Bytes,
                    bytes: raw,
                });
            }
        };
        if rest.len() % 2 != 0 {
            return None;
        }
        let units = rest.as_chunks::<2>().0.iter().map(|&pair| match encoding {
            Encoding::Utf16Be => u16::from_be_bytes(pair),
            _ => u16::from_le_bytes(pair),
        });
        let text: String = char::decode_utf16(units).collect::<Result<_, _>>().ok()?;
        Some(Text {
            encoding,
            bytes: text.into_bytes(),
        })
    }

    /// The text as the file's bytes, in its encoding.
    fn encode(&self) -> Vec<u8> {
        let (bom, big) = match self.encoding {
            Encoding::Bytes => return self.bytes.clone(),
            Encoding::Utf16Le => ([0xFF, 0xFE], false),
            Encoding::Utf16Be => ([0xFE, 0xFF], true),
        };
        // UTF-8, since it decoded from UTF-16, with only fico's lines added.
        let text = String::from_utf8_lossy(&self.bytes);
        let mut raw = bom.to_vec();
        for unit in text.encode_utf16() {
            match big {
                true => raw.extend(unit.to_be_bytes()),
                false => raw.extend(unit.to_le_bytes()),
            }
        }
        raw
    }

    /// The same encoding, with `bytes`.
    fn with(&self, bytes: Vec<u8>) -> Text {
        Text {
            encoding: self.encoding,
            bytes,
        }
    }
}

/// The lines of `text`, each with its line ending.
fn lines(text: &[u8]) -> Vec<&[u8]> {
    text.split_inclusive(|&byte| byte == b'\n').collect()
}

/// Whether `line` is the comment of a setup.
fn is_comment(line: &[u8]) -> bool {
    line.starts_with(MARKER.as_bytes())
}

/// Whether `line` is a line that a release wrote for `shell`, below the
/// comment: exactly, but for its line ending and trailing spaces, so that
/// a line that someone changed, or moved into a block, stays.
fn is_setup_line(line: &[u8], shell: Shell) -> bool {
    let line = line.trim_ascii_end();
    shell.lines().iter().any(|known| line == known.as_bytes())
}

/// Whether the lines from `i` are a setup of `shell`.
fn setup_at(lines: &[&[u8]], i: usize, shell: Shell) -> bool {
    lines.get(i).is_some_and(|line| is_comment(line))
        && lines
            .get(i + 1)
            .is_some_and(|line| is_setup_line(line, shell))
}

/// What a startup file holds.
#[derive(Debug, Default, PartialEq)]
struct Found {
    /// Whether it has a setup.
    set_up: bool,
    /// The numbers, from 1, of the other lines that run `fico completion`.
    others: Vec<usize>,
}

/// What `text`, a startup file of `shell`, holds.
fn find(text: &[u8], shell: Shell) -> Found {
    let lines = lines(text);
    let mut found = Found::default();
    let mut i = 0;
    while let Some(line) = lines.get(i) {
        if setup_at(&lines, i, shell) {
            found.set_up = true;
            i += 2;
            continue;
        }
        if !is_comment(line) && line.windows(COMMAND.len()).any(|part| part == COMMAND) {
            found.others.push(i + 1);
        }
        i += 1;
    }
    found
}

/// `text`, a startup file of `shell`, without its setups, or `None` when it
/// has none.
fn without_setup(text: &[u8], shell: Shell) -> Option<Vec<u8>> {
    let lines = lines(text);
    let mut rest = Vec::with_capacity(text.len());
    let mut changed = false;
    let mut i = 0;
    while let Some(line) = lines.get(i) {
        if setup_at(&lines, i, shell) {
            changed = true;
            i += 2;
        } else {
            rest.extend_from_slice(line);
            i += 1;
        }
    }
    changed.then_some(rest)
}

/// `text`, a startup file of `shell`, with a setup at its end, with the
/// file's line endings: `\r\n` when it has them.
fn with_setup(text: &[u8], shell: Shell) -> Vec<u8> {
    let newline: &[u8] = match text.windows(2).any(|pair| pair == b"\r\n") {
        true => b"\r\n",
        false => b"\n",
    };
    let mut lines = text.to_vec();
    // A file that doesn't end in a newline gets one first.
    if !lines.is_empty() && !lines.ends_with(b"\n") {
        lines.extend_from_slice(newline);
    }
    lines.extend_from_slice(shell.comment().as_bytes());
    lines.extend_from_slice(newline);
    lines.extend_from_slice(shell.line().as_bytes());
    lines.extend_from_slice(newline);
    lines
}

/// The text of the startup file `path`, or `None` when it doesn't exist.
///
/// # Errors
///
/// A failure when it can't be read, or is UTF-16 that doesn't decode.
fn read(path: &Path, shown: &str) -> Result<Option<Text>> {
    match fs::read(path) {
        Ok(raw) => Text::decode(raw).map(Some).ok_or_else(|| {
            Error::Failed(format!(
                "Could not read `{shown}`: it starts as UTF-16, but is not."
            ))
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::Failed(format!("Could not read `{shown}`: {e}."))),
    }
}

/// Writes `text` to the startup file `path`, in place, creating its
/// directory.
///
/// # Errors
///
/// A failure when it can't be written.
fn write(path: &Path, text: &Text, shown: &str) -> Result<()> {
    let cannot_write = |e: io::Error| Error::Failed(format!("Could not write `{shown}`: {e}."));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(cannot_write)?;
    }
    fs::write(path, text.encode()).map_err(cannot_write)
}

/// Whether [`add`] added the setup.
#[derive(Debug, PartialEq)]
pub(crate) enum Added {
    /// It added it.
    Added,
    /// The file has it already.
    Already,
}

/// Adds the setup of its shell to `file`, unless it has it.
///
/// # Errors
///
/// A failure when the file can't be read or written, and when it is fish's
/// `completions/fico.fish` and something else wrote it, since it would
/// replace that.
pub(crate) fn add(places: &Places, file: &StartupFile) -> Result<Added> {
    let shown = places.shown(&file.path);
    let text = read(&file.path, &shown)?.unwrap_or(Text {
        encoding: Encoding::Bytes,
        bytes: Vec::new(),
    });
    if find(&text.bytes, file.shell).set_up {
        return Ok(Added::Already);
    }
    if file.own && !text.bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(Error::Failed(format!(
            "`{shown}` exists, and `fico completion install` did not write it, so it stays as \
             it is. Delete it, then run `fico completion install fish` again."
        )));
    }
    let text = text.with(with_setup(&text.bytes, file.shell));
    write(&file.path, &text, &shown)?;
    Ok(Added::Added)
}

/// What [`remove`] did.
#[derive(Debug, Default)]
pub(crate) struct Removed {
    /// The files it deleted: fish's `completions/fico.fish`.
    pub(crate) deleted: Vec<PathBuf>,
    /// The startup files it changed.
    pub(crate) modified: Vec<PathBuf>,
}

/// Removes the setups from every startup file where `fico completion
/// install` writes, and says what it removed, then warns about the other
/// lines that run `fico completion`, which stay.
///
/// # Errors
///
/// A failure when a startup file can't be read or written: it stops there.
pub(crate) fn remove(places: &Places, quiet: bool) -> Result<Removed> {
    let mut removed = Removed::default();
    for file in places.all_setup_files() {
        let shown = places.shown(&file.path);
        let Some(text) = read(&file.path, &shown)? else {
            continue;
        };
        let Some(rest) = without_setup(&text.bytes, file.shell) else {
            continue;
        };
        if file.own && rest.iter().all(u8::is_ascii_whitespace) {
            fs::remove_file(&file.path)
                .map_err(|e| Error::Failed(format!("Could not delete `{shown}`: {e}.")))?;
            removed.deleted.push(file.path);
            message::success(
                quiet,
                &format!("Deleted `{shown}`, which set up the completions for fish."),
            );
        } else {
            write(&file.path, &text.with(rest), &shown)?;
            removed.modified.push(file.path);
            message::success(
                quiet,
                &format!(
                    "Removed the completions for {} from `{shown}`.",
                    file.shell.title()
                ),
            );
        }
    }
    for other in others(places) {
        message::warning(quiet, &other);
    }
    Ok(removed)
}

/// Whether a startup file has a setup.
pub(crate) fn is_set_up(places: &Places) -> bool {
    places.all_setup_files().iter().any(|file| {
        let shown = places.shown(&file.path);
        read(&file.path, &shown)
            .ok()
            .flatten()
            .is_some_and(|text| find(&text.bytes, file.shell).set_up)
    })
}

/// The warnings about what runs `fico completion` in the startup files
/// without `fico completion install`: each line, and fish's
/// `completions/fico.fish` when something else wrote it. A file that can't
/// be read is skipped.
fn others(places: &Places) -> Vec<String> {
    let mut warnings = Vec::new();
    for file in places.scanned_files() {
        let shown = places.shown(&file.path);
        let Ok(Some(text)) = read(&file.path, &shown) else {
            continue;
        };
        let found = find(&text.bytes, file.shell);
        if file.own {
            if !found.set_up && !text.bytes.iter().all(u8::is_ascii_whitespace) {
                warnings.push(format!(
                    "`{shown}` loads completions for fish, but `fico completion install` did \
                     not write it, so it stays. Delete it to remove them."
                ));
            }
            continue;
        }
        for line in found.others {
            warnings.push(format!(
                "`{shown}:{line}` runs `fico completion`, but `fico completion install` did not \
                 add it, so it stays. Remove it yourself."
            ));
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A setup of `shell`, as `with_setup` writes it with `newline`.
    fn setup(shell: Shell, newline: &str) -> String {
        format!("{}{newline}{}{newline}", shell.comment(), shell.line())
    }

    #[test]
    fn adds_the_setup_at_the_end_with_a_newline_first() {
        let text = with_setup(b"alias ll='ls -l'", Shell::Zsh);
        let expected = format!("alias ll='ls -l'\n{}", setup(Shell::Zsh, "\n"));
        assert_eq!(String::from_utf8(text).unwrap(), expected);
        assert_eq!(
            String::from_utf8(with_setup(b"", Shell::Fish)).unwrap(),
            setup(Shell::Fish, "\n")
        );
    }

    #[test]
    fn keeps_the_line_endings_of_the_file() {
        let text = with_setup(b"Set-Alias ll Get-ChildItem\r\n", Shell::Powershell);
        let expected = format!(
            "Set-Alias ll Get-ChildItem\r\n{}",
            setup(Shell::Powershell, "\r\n")
        );
        assert_eq!(String::from_utf8(text.clone()).unwrap(), expected);
        assert!(find(&text, Shell::Powershell).set_up);
        assert_eq!(
            without_setup(&text, Shell::Powershell).unwrap(),
            b"Set-Alias ll Get-ChildItem\r\n"
        );
    }

    #[test]
    fn removes_only_its_own_lines() {
        let text = format!(
            "export EDITOR=vim\n{}eval \"$(fico completion generate bash)\"\n{MARKER} Remove \
             these two lines to undo.\n  {}\n",
            setup(Shell::Bash, "\n"),
            Shell::Bash.line()
        );
        let rest = without_setup(text.as_bytes(), Shell::Bash).unwrap();
        // The line moved into a block, with spaces before it, stays.
        let expected = format!(
            "export EDITOR=vim\neval \"$(fico completion generate bash)\"\n{MARKER} Remove \
             these two lines to undo.\n  {}\n",
            Shell::Bash.line()
        );
        assert_eq!(String::from_utf8(rest).unwrap(), expected);
        assert_eq!(without_setup(expected.as_bytes(), Shell::Bash), None);
    }

    #[test]
    fn removes_only_the_lines_of_its_shell() {
        let text = setup(Shell::Zsh, "\n");
        assert_eq!(without_setup(text.as_bytes(), Shell::Bash), None);
        assert!(!find(text.as_bytes(), Shell::Bash).set_up);
    }

    #[test]
    fn finds_the_other_lines_that_run_fico_completion() {
        let text = format!(
            "{}if command -v fico; then\n  eval \"$(fico completion zsh)\"\nfi\n",
            setup(Shell::Zsh, "\n")
        );
        let found = find(text.as_bytes(), Shell::Zsh);
        assert_eq!(
            found,
            Found {
                set_up: true,
                others: vec![4]
            }
        );
    }

    #[test]
    fn reads_and_writes_utf_16() {
        let mut raw = vec![0xFF, 0xFE];
        for unit in "Set-Alias ll Get-ChildItem\r\n".encode_utf16() {
            raw.extend(unit.to_le_bytes());
        }
        let text = Text::decode(raw.clone()).unwrap();
        assert_eq!(text.encoding, Encoding::Utf16Le);
        assert_eq!(text.bytes, b"Set-Alias ll Get-ChildItem\r\n");
        assert_eq!(text.encode(), raw);
        let added = text.with(with_setup(&text.bytes, Shell::Powershell));
        let back = Text::decode(added.encode()).unwrap();
        assert!(find(&back.bytes, Shell::Powershell).set_up);
        // A BOM, then an odd number of bytes, is not UTF-16.
        assert_eq!(Text::decode(vec![0xFF, 0xFE, 0x41]), None);
        // Bytes that are not UTF-8 stay as they are.
        let latin = Text::decode(vec![0xE9, b'\n']).unwrap();
        assert_eq!(latin.encode(), vec![0xE9, b'\n']);
    }

    #[test]
    fn skips_the_powershells_that_run_no_profile() {
        assert!(runs_profiles("RemoteSigned\r\n"));
        assert!(runs_profiles("Unrestricted"));
        assert!(runs_profiles("Bypass"));
        assert!(!runs_profiles("Restricted"));
        assert!(!runs_profiles("allsigned"));
    }
}
