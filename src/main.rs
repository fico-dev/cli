//! `fico`, the FICO® CLI: parses the arguments, runs the command on a tokio
//! runtime, prints its result or its error, and exits with its code: 0, 1
//! when it failed or its answer is no, 2 on a usage error, 130 on Ctrl-C,
//! and 1 after a panic.

use std::env;
use std::ffi::OsString;
use std::future::{Future, poll_fn};
use std::io::{self, IsTerminal, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::pin::pin;
use std::process::ExitCode;
use std::task::Poll;

use clap::FromArgMatches;
use dialoguer::console::Term;
use serde_json::Value;

mod browser;
mod cli;
mod commands;
mod error;
mod installation;
mod message;
mod options;

use commands::Cli;
use error::{Error, Result};

fn main() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            message::error(&format!("Could not start the async runtime: {err}."));
            return ExitCode::FAILURE;
        }
    };
    report_panics();
    let code = panic::catch_unwind(AssertUnwindSafe(|| {
        runtime.block_on(until_interrupted(run(env::args_os())))
    }));
    // A question waits for the terminal on a blocking thread, which nothing
    // can stop: don't wait for it.
    runtime.shutdown_background();
    match code {
        Ok(Some(code)) => code,
        Ok(None) => interrupted(),
        Err(_) => ExitCode::FAILURE,
    }
}

/// Runs `command` until it ends, or until Ctrl-C, which drops it, so that
/// what the SDK started stops too, and returns `None`.
async fn until_interrupted(command: impl Future<Output = ExitCode>) -> Option<ExitCode> {
    let mut command = pin!(command);
    let mut ctrl_c = pin!(tokio::signal::ctrl_c());
    // Without a Ctrl-C handler, the default one ends the process.
    let mut listening = true;
    poll_fn(|cx| {
        if let Poll::Ready(code) = command.as_mut().poll(cx) {
            return Poll::Ready(Some(code));
        }
        if listening && let Poll::Ready(result) = ctrl_c.as_mut().poll(cx) {
            match result {
                Ok(()) => return Poll::Ready(None),
                Err(_) => listening = false,
            }
        }
        Poll::Pending
    })
    .await
}

/// Shows the cursor again, which a question hides, and returns the exit
/// code of Ctrl-C.
fn interrupted() -> ExitCode {
    let term = Term::stderr();
    if term.is_term() {
        let _ = term.show_cursor();
    }
    eprintln!();
    message::error("Operation cancelled by user.");
    ExitCode::from(error::INTERRUPTED)
}

/// Makes a panic print the bug message, and Rust's own panic message with
/// `--debug` or `FICO_DEBUG`.
fn report_panics() {
    let default = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        message::error(
            "This is a bug in the FICO CLI. Please report it, with the output of `--debug`.",
        );
        if error::debug() {
            default(info);
        }
    }));
}

/// Parses `args`, the program name first, runs the command and returns the
/// exit code: 0 on success, and for a bare `fico`, which prints the banner
/// and the root help on stderr; 1 when the command fails or its answer is
/// no; 2 on a usage error.
async fn run<I, T>(args: I) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let mut root = cli::command();
    let matches = match root.try_get_matches_from_mut(args) {
        Ok(matches) => matches,
        Err(err) => return usage_error(&err),
    };
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => return usage_error(&err),
    };
    // The general options, from the matches of the command that runs.
    let mut leaf = &matches;
    let mut leaf_command = &root;
    while let Some((name, sub)) = leaf.subcommand() {
        leaf = sub;
        leaf_command = leaf_command
            .find_subcommand(name)
            .expect("clap matched this subcommand");
    }
    let flag = |id: &str| leaf.try_get_one::<bool>(id).ok().flatten() == Some(&true);
    // `--quiet` is each command's own option; the line that `--output`
    // prints follows it too.
    let quiet = flag("quiet");
    let output = leaf
        .try_get_one::<PathBuf>("output")
        .ok()
        .flatten()
        .cloned();
    let debug = flag("debug");
    // `--profile` or `FICO_PROFILE`, for the text of a session that is not
    // logged in.
    let profile = leaf
        .try_get_one::<String>("profile")
        .ok()
        .flatten()
        .cloned();
    // Before the command does anything, so that a delete's question names
    // the env var's ID.
    cli::warn_env_overrides(leaf_command, leaf, quiet);
    // `--version` is eager: it runs instead of any command.
    if cli.version {
        return print(commands::version::result(), output, quiet, debug);
    }
    let Some(command) = cli.command else {
        message::banner();
        let help = root.render_long_help();
        let _ = write!(anstream::stderr(), "{}", help.ansi());
        return ExitCode::SUCCESS;
    };
    // Boxed, since the commands' futures together are large.
    let result = Box::pin(commands::run(command)).await;
    let result = result.map_err(|error| error::needs_login(error, profile.as_deref()));
    print(result, output, quiet, debug)
}

/// Prints a usage error on stderr, or `--help` on stdout, and returns its
/// exit code: 2, or 0 for `--help`. The root's `--help` prints the banner
/// first, as a bare `fico` does, when its help goes to a terminal.
fn usage_error(err: &clap::Error) -> ExitCode {
    let root_help = matches!(
        env::args_os()
            .nth(1)
            .as_deref()
            .and_then(|arg| arg.to_str()),
        Some("-h" | "--help")
    );
    if err.kind() == clap::error::ErrorKind::DisplayHelp && root_help && io::stdout().is_terminal()
    {
        message::banner();
    }
    let _ = err.print();
    ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(error::USAGE_ERROR))
}

/// Prints the command's result on stdout, or in `output` (`--output`), or
/// its error, and returns its exit code. A command without a result, such
/// as `mcp serve`, whose stdout is the protocol, returns `null`: it prints
/// nothing.
fn print(result: Result<Value>, output: Option<PathBuf>, quiet: bool, debug: bool) -> ExitCode {
    let (value, no) = match result {
        Ok(Value::Null) => return ExitCode::SUCCESS,
        Ok(value) => (value, false),
        Err(Error::No(value)) => (value, true),
        Err(Error::Reported) => return ExitCode::FAILURE,
        Err(error) => return error::fail(&error, debug),
    };
    let printed = match output {
        Some(path) => serde_json::to_string_pretty(&value)
            .map_err(|e| Error::Failed(format!("Could not encode the result as JSON: {e}")))
            .and_then(|text| {
                std::fs::write(&path, format!("{text}\n")).map_err(|e| {
                    Error::Failed(format!(
                        "Could not write the result to `{}`: {e}",
                        path.display()
                    ))
                })
            })
            .map(|()| {
                let text = format!("Saved the result to `{}`.", path.display());
                message::success(quiet, &text);
            }),
        None => message::print_json(&value),
    };
    match printed {
        Err(error) => error::fail(&error, debug),
        Ok(()) if no => ExitCode::FAILURE,
        Ok(()) => ExitCode::SUCCESS,
    }
}
