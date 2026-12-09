//! `fico completion`: tab completion for fico, in bash, zsh, fish,
//! PowerShell and Elvish.

use std::io::{self, Write};

use clap::{Args, Subcommand};
use serde_json::{Value, json};

use crate::installation::Installation;
use crate::message;
use crate::options::{self, Quiet};
use crate::{Error, Result};

pub(crate) mod startup;

use startup::{Added, Places, Shell};

/// Set up tab completion for fico in your shell.
///
/// Tab completion completes fico's commands, options and their values as
/// you type them. `fico completion install` sets it up in your shell's
/// startup file, and `fico completion uninstall` takes it out, as `fico
/// uninstall` does too. `fico completion generate` prints the completion
/// script, to set it up yourself. Homebrew, apt and dnf install completion
/// for bash, zsh and fish with fico, and remove it with fico.
#[derive(Subcommand)]
pub(crate) enum Completion {
    Generate(Generate),
    Install(Install),
    Uninstall(Uninstall),
}

impl Completion {
    /// Runs the `fico completion` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Completion::Generate(command) => command.run(),
            Completion::Install(command) => command.run().await,
            Completion::Uninstall(command) => command.run().await,
        }
    }
}

/// Print the completion script of a shell.
///
/// Prints the script that completes fico's commands and options in SHELL,
/// on stdout, as plain text rather than JSON. `fico completion install`
/// sets up your shell to load it each time it starts. Use this command to
/// set it up yourself instead, as in a dotfiles repository; `fico
/// uninstall` then leaves your lines as they are.
#[derive(Args)]
#[command(after_long_help = "\
Examples:

  - Load the completions for zsh in the current shell.

      $ eval \"$(fico completion generate zsh)\"

  - Load the completions for PowerShell in the current session.

      PS> fico completion generate powershell | Out-String | Invoke-Expression

  - Load the completions for Elvish in the current shell.

      ~> eval (fico completion generate elvish | slurp)
")]
pub(crate) struct Generate {
    /// The shell to print the script of.
    #[arg(value_enum)]
    shell: clap_complete::Shell,
}

impl Generate {
    /// Runs `fico completion generate`. The script is written at once, so
    /// that a reader that stops early, as `head` does, ends it quietly.
    pub(crate) fn run(self) -> Result<Value> {
        let mut script = Vec::new();
        clap_complete::generate(self.shell, &mut crate::cli::command(), "fico", &mut script);
        let mut stdout = io::stdout().lock();
        match stdout.write_all(&script).and_then(|()| stdout.flush()) {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(Error::Failed(format!(
                "Could not write the completion script: {e}."
            ))),
            _ => Ok(Value::Null),
        }
    }
}

/// Set up tab completion for fico in your shell.
///
/// Adds two lines to the startup file of SHELL: a comment, and a line that
/// loads fico's completion script the first time you press Tab after
/// `fico` in a shell, so that starting the shell stays as fast, the
/// completions follow `fico update`, and the line does nothing once fico is
/// gone. Without
/// SHELL, it sets up the shell in `SHELL`, which is your login shell, or
/// PowerShell on Windows. A file with the lines already stays as it is.
///
/// For bash, the lines go in `~/.bashrc`, and in `~/.bash_profile` when it
/// exists. For zsh, in `~/.zshrc`, or `$ZDOTDIR/.zshrc`; they need zsh's
/// completion system, `compinit`, and wait for it when a plugin manager
/// starts it later. For fish, in a file of their own,
/// `completions/fico.fish` in fish's config directory. For PowerShell, in
/// the profile for all hosts, `profile.ps1`, of Windows PowerShell and of
/// PowerShell 7; one whose execution policy runs no profile is left out.
///
/// Homebrew, apt and dnf install completion for bash, zsh and fish with
/// fico, so for a fico they installed, only PowerShell is set up. Open a
/// new shell to use the completions. Prints the shell and the files that
/// the command changed.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Set up completion for your shell.

      $ fico completion install

  - Set up completion for zsh.

      $ fico completion install zsh
",
)]
pub(crate) struct Install {
    /// The shell to set up. Default: the one in `SHELL`, or PowerShell on
    /// Windows.
    #[arg(value_enum)]
    shell: Option<Shell>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Install {
    /// Runs `fico completion install`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let shell = match self.shell {
            Some(shell) => shell,
            None => from_env()?,
        };
        if shell != Shell::Powershell
            && let Some(text) = packaged(&Installation::detect()?)
        {
            message::info(quiet, &text);
            return Ok(json!({"shell": shell.name(), "modified": []}));
        }
        let places = Places::find().await?;
        let files = match shell {
            Shell::Powershell => startup::powershell_files(&places, quiet).await?,
            _ => places.install_files(shell),
        };
        let mut modified = Vec::new();
        for file in &files {
            let shown = places.shown(&file.path);
            match startup::add(&places, file)? {
                Added::Already => message::info(
                    quiet,
                    &format!(
                        "The completions for {} are already set up in `{shown}`.",
                        shell.title()
                    ),
                ),
                Added::Added => {
                    message::success(
                        quiet,
                        &format!("Set up the completions for {} in `{shown}`.", shell.title()),
                    );
                    modified.push(file.path.display().to_string());
                }
            }
        }
        if !modified.is_empty() {
            let tip = match shell {
                Shell::Zsh => {
                    "Open a new shell to use them. They need zsh's completion system, \
                     `compinit`, which most setups start."
                }
                _ => "Open a new shell to use them.",
            };
            message::info(quiet, tip);
        }
        Ok(json!({"shell": shell.name(), "modified": modified}))
    }
}

/// The shell in `SHELL`, or PowerShell on Windows.
///
/// # Errors
///
/// A usage error when there is none, or it is one that `fico completion
/// install` doesn't set up.
fn from_env() -> Result<Shell> {
    Shell::from_env().map_err(|shell| {
        Error::Usage(match shell {
            Some(shell) => format!(
                "Your shell, {shell}, is not one that `fico completion install` sets up: bash, \
                 zsh, fish or powershell. Run `fico completion generate --help` to set it up \
                 yourself."
            ),
            None => "Could not tell your shell from `SHELL`. Name it, as in `fico completion \
                     install zsh`: bash, zsh, fish or powershell."
                .to_owned(),
        })
    })
}

/// What to say for a fico that a package manager installed with its
/// completions for bash, zsh and fish, or `None` for another one.
fn packaged(installation: &Installation) -> Option<String> {
    let (manager, setup) = match installation {
        Installation::Homebrew => (
            "Homebrew",
            "If they don't complete, set up Homebrew's completion for your shell: \
             https://docs.brew.sh/Shell-Completion",
        ),
        Installation::Deb => (
            "apt",
            "bash needs the `bash-completion` package, and zsh its completion system, \
             `compinit`.",
        ),
        Installation::Rpm => (
            "dnf",
            "bash needs the `bash-completion` package, and zsh its completion system, \
             `compinit`.",
        ),
        _ => return None,
    };
    Some(format!(
        "This `fico` was installed with {manager}, which also installed its completions for \
         bash, zsh and fish, so there is nothing to set up. {setup}"
    ))
}

/// Take tab completion for fico out of your shell.
///
/// Removes the lines that `fico completion install` added to the startup
/// files of bash, zsh and PowerShell, and deletes fish's
/// `completions/fico.fish` once nothing else is in it. Other lines that run
/// `fico completion`, which you added yourself, stay as they are: the
/// command names each one, for you to remove. `fico uninstall` does the
/// same. Prints the files that it deleted and changed.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Take tab completion for fico out of your shells.

      $ fico completion uninstall
",
)]
pub(crate) struct Uninstall {
    #[command(flatten)]
    quiet: Quiet,
}

impl Uninstall {
    /// Runs `fico completion uninstall`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let places = Places::find().await?;
        let removed = startup::remove(&places, quiet)?;
        if removed.deleted.is_empty() && removed.modified.is_empty() {
            message::info(
                quiet,
                "No startup file has completions that `fico completion install` set up.",
            );
        }
        let paths = |paths: Vec<std::path::PathBuf>| -> Vec<String> {
            paths
                .iter()
                .map(|path| path.display().to_string())
                .collect()
        };
        Ok(json!({
            "deleted": paths(removed.deleted),
            "modified": paths(removed.modified),
        }))
    }
}
