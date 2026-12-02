//! `fico`, the FICO® CLI: parses the arguments, runs the command on a tokio
//! runtime, prints its result or its error, and exits with its code: 0, 1
//! when it failed or its answer is no, 2 on a usage error, 130 on Ctrl-C,
//! and 1 after a panic.

use std::env;
use std::ffi::OsString;
use std::future::{Future, poll_fn};
use std::io::{self, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::pin::pin;
use std::process::ExitCode;
use std::task::Poll;

use clap::builder::{TypedValueParser, ValueParser};
use clap::parser::ValueSource;
use clap::{Arg, ArgAction, ArgMatches, Command, FromArgMatches};
use dialoguer::console::Term;
use serde_json::Value;

mod browser;
mod commands;
mod installation;
mod message;
mod options;

use commands::Cli;

/// Exit code after Ctrl-C.
const INTERRUPTED: u8 = 130;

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
    ExitCode::from(INTERRUPTED)
}

/// Makes a panic print the bug message, and Rust's own panic message with
/// `--debug` or `FICO_DEBUG`.
fn report_panics() {
    let default = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        message::error(
            "This is a bug in the FICO CLI. Please report it, with the output of `--debug`.",
        );
        if debug() {
            default(info);
        }
    }));
}

/// Whether `--debug` is given, or `FICO_DEBUG` is set to a true value.
fn debug() -> bool {
    let falsey = |value: &str| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "" | "0" | "false" | "no" | "off"
        )
    };
    env::args_os().any(|arg| arg == "--debug")
        || env::var("FICO_DEBUG").is_ok_and(|value| !falsey(&value))
}

/// Exit code of a usage error, and of a bare `fico`.
const USAGE_ERROR: u8 = 2;

/// A `Result` whose error is the CLI's [`Error`].
type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a command failed, which sets its message and its exit code.
#[derive(Debug)]
enum Error {
    /// An SDK call failed: exit 1, with its text.
    Sdk(fico_sdk::Error),
    /// An SDK call failed, and the command says what failed, such as "Run
    /// `burrow-123` of workspace `hare` was not found." for a 404: exit 1,
    /// with this text.
    Described {
        /// The command's text.
        text: String,
        /// The SDK's error, for `--debug`.
        error: fico_sdk::Error,
    },
    /// The command failed: exit 1, with this message.
    Failed(String),
    /// A usage-style error, such as a JSON value that does not parse: exit
    /// 2, with this message, which never quotes the value.
    Usage(String),
    /// Ctrl-C at a question: exit 130, as Ctrl-C anywhere else.
    Interrupted,
    /// The answer of a check is no, as `exists` when it doesn't: print the
    /// value, then exit 1.
    No(Value),
    /// The command failed and printed its error already, with [`report`],
    /// as `decision init` does before it lists the commands that ran: exit
    /// 1, with nothing more.
    Reported,
}

impl From<fico_sdk::Error> for Error {
    fn from(error: fico_sdk::Error) -> Error {
        Error::Sdk(error)
    }
}

/// Builds the root command, `fico`, with every subcommand, from the
/// commands' derive types.
///
/// Every command gets `-h/--help`, which prints its long help on stdout and
/// exits 0 before any other check, and every group needs a command: run
/// without one, it is a usage error.
fn command() -> Command {
    finish(commands::command(), true)
}

/// The ID of the `--profile` of `configuration create` and `configuration
/// delete`, which names the profile to write or delete, not the one to use.
/// A set `FICO_PROFILE` only fills it in when it is missing, as clap does,
/// so `FICO_PROFILE=prod fico configuration delete -p staging` deletes
/// `staging`; `env_first` and the warning skip it.
const TARGET_PROFILE: &str = "target_profile";

/// The IDs of the general options, which the help lists under
/// "General".
const GENERAL: [&str; 7] = [
    "version", "output", "quiet", "profile", "debug", "yes", "help",
];

/// `command` and its subcommands, each with our `-h/--help`, which prints
/// the long help, the general options under "General", and without clap's
/// help subcommand and version flag; groups other than the root need a
/// command.
fn finish(command: Command, root: bool) -> Command {
    let group = command.has_subcommands();
    command
        .disable_help_flag(true)
        .disable_help_subcommand(true)
        .disable_version_flag(true)
        .subcommand_required(group && !root)
        .arg(
            Arg::new("help")
                .short('h')
                .long("help")
                .action(ArgAction::HelpLong)
                .help("Show this help and exit"),
        )
        .mut_args(|arg| match GENERAL.contains(&arg.get_id().as_str()) {
            true => env_first(arg.help_heading("General")),
            false => env_first(arg),
        })
        .mut_subcommands(|sub| finish(sub, false))
}

/// The value parser of an option with an env var, which takes the env var's
/// value when it is set, over the command line's: `inner` parses
/// whichever wins.
#[derive(Clone)]
struct EnvFirst<P> {
    /// The env var.
    env: OsString,
    /// The option's own parser.
    inner: P,
}

impl<P: TypedValueParser> TypedValueParser for EnvFirst<P> {
    type Value = P::Value;

    fn parse_ref(
        &self,
        cmd: &Command,
        arg: Option<&Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<Self::Value, clap::Error> {
        match env_value(&self.env) {
            Some(set) => self.inner.parse_ref(cmd, arg, &set),
            None => self.inner.parse_ref(cmd, arg, value),
        }
    }
}

/// The value of the env var `name`, unless it is unset, empty or blank, as
/// the SDK reads its own.
fn env_value(name: &std::ffi::OsStr) -> Option<OsString> {
    env::var_os(name).filter(|value| !value.to_string_lossy().trim().is_empty())
}

/// `arg` with its env var first, when it is an option with an env var
/// and a string or path value.
fn env_first(arg: Arg) -> Arg {
    let Some(env) = arg.get_env().map(ToOwned::to_owned) else {
        return arg;
    };
    if arg.get_id() == TARGET_PROFILE {
        return arg;
    }
    let parser = arg.get_value_parser().type_id();
    if parser == ValueParser::string().type_id() {
        let inner = clap::builder::StringValueParser::new();
        arg.value_parser(EnvFirst { env, inner })
    } else if parser == ValueParser::path_buf().type_id() {
        let inner = clap::builder::PathBufValueParser::new();
        arg.value_parser(EnvFirst { env, inner })
    } else {
        arg
    }
}

/// Warns, before the command runs, about each option of `command` that is
/// given on the command line and whose env var is set to another value,
/// which wins, such as `FICO_PROFILE` and `--profile`.
fn warn_env_overrides(command: &Command, matches: &ArgMatches, quiet: bool) {
    for arg in command.get_arguments() {
        let (Some(env), Some(long)) = (arg.get_env(), arg.get_long()) else {
            continue;
        };
        // An option that names its target, not what to use, keeps its value.
        if arg.get_id() == TARGET_PROFILE {
            continue;
        }
        // Flags, such as `--quiet`, only turn something on.
        if !matches!(arg.get_action(), ArgAction::Set | ArgAction::Append) {
            continue;
        }
        if matches.value_source(arg.get_id().as_str()) != Some(ValueSource::CommandLine) {
            continue;
        }
        let Some(set) = env_value(env) else {
            continue;
        };
        let given = matches
            .get_raw(arg.get_id().as_str())
            .into_iter()
            .flatten()
            .any(|value| value != set);
        if given {
            message::warning(
                quiet,
                &format!(
                    "`{}` is set, and its value differs from `--{long}`. This may cause \
                     unexpected behavior. The env var takes precedence.",
                    env.to_string_lossy()
                ),
            );
        }
    }
}

/// Parses `args`, the program name first, runs the command and returns the
/// exit code: 0 on success; 1 when the command fails or its answer is no; 2
/// on a usage error or a bare `fico`, which prints the root help on stderr.
async fn run<I, T>(args: I) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let mut root = command();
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
    warn_env_overrides(leaf_command, leaf, quiet);
    // `--version` is eager: it runs instead of any command.
    if cli.version {
        return print(commands::version::result(), output, quiet, debug);
    }
    let Some(command) = cli.command else {
        let help = root.render_long_help();
        let _ = write!(anstream::stderr(), "{}", help.ansi());
        return ExitCode::from(USAGE_ERROR);
    };
    // Boxed, since the commands' futures together are large.
    let result = Box::pin(commands::run(command)).await;
    let result = result.map_err(|error| needs_login(error, profile.as_deref()));
    print(result, output, quiet, debug)
}

/// `error`, with its own text when it needs a login: a PKCE session that
/// is not logged in, which the SDK reports at the first request, since
/// building a client makes none, or a profile whose credentials the
/// platform rejects. It names `profile`, the one `--profile` or
/// `FICO_PROFILE` gave, if any.
fn needs_login(error: Error, profile: Option<&str>) -> Error {
    let profile = profile.map(str::trim).filter(|profile| !profile.is_empty());
    let text = match (&error, profile) {
        (Error::Sdk(fico_sdk::Error::NotLoggedIn { session, .. }), Some(profile)) => format!(
            "Session `{session}` of profile `{profile}` is not logged in. Run `fico auth login \
             --profile {profile}`."
        ),
        (Error::Sdk(fico_sdk::Error::NotLoggedIn { session, .. }), None) => {
            format!("Session `{session}` is not logged in. Run `fico auth login`.")
        }
        // Without a profile, `sdk_text` has the text: the default profile's.
        (Error::Sdk(fico_sdk::Error::Status { status: 401, .. }), Some(profile))
            if !api_key_env() =>
        {
            format!(
                "The credentials of profile `{profile}` are missing or expired. Run `fico auth \
                 login --profile {profile}`."
            )
        }
        _ => return error,
    };
    match error {
        Error::Sdk(error) => Error::Described { text, error },
        error => error,
    }
}

/// Prints the failure `error` with ❌, as the CLI prints any failure,
/// for a command that prints more after it, such as `decision init`, which
/// then returns [`Error::Reported`]. `--debug` and `FICO_DEBUG` add the
/// details, and an error that needs a login gets its own text, naming
/// `FICO_PROFILE`'s profile, if any.
fn report(error: Error) {
    let profile = env::var(fico_sdk::config::PROFILE_ENV).ok();
    let error = needs_login(error, profile.as_deref());
    fail(&error, debug());
}

/// Prints a usage error on stderr, or `--help` on stdout, and returns its
/// exit code: 2, or 0 for `--help`.
fn usage_error(err: &clap::Error) -> ExitCode {
    let _ = err.print();
    ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(USAGE_ERROR))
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
        Err(error) => return fail(&error, debug),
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
        Err(error) => fail(&error, debug),
        Ok(()) if no => ExitCode::FAILURE,
        Ok(()) => ExitCode::SUCCESS,
    }
}

/// Prints `error` with ❌, and with `--debug` an SDK error's request and
/// source chain, and returns its exit code.
fn fail(error: &Error, debug: bool) -> ExitCode {
    let text = match error {
        Error::Sdk(error) => sdk_text(error),
        Error::Described { text, .. } | Error::Failed(text) | Error::Usage(text) => text.clone(),
        Error::Interrupted => "Operation cancelled by user.".to_owned(),
        Error::No(_) => unreachable!("`print` prints the value of a no"),
        Error::Reported => unreachable!("`print` prints nothing for a reported error"),
    };
    message::error(&text);
    if let (Error::Sdk(error) | Error::Described { error, .. }, true) = (error, debug) {
        details(error);
    }
    match error {
        Error::Usage(_) => ExitCode::from(USAGE_ERROR),
        Error::Interrupted => ExitCode::from(INTERRUPTED),
        _ => ExitCode::FAILURE,
    }
}

/// The text of an SDK error, after "❌ Error:".
fn sdk_text(error: &fico_sdk::Error) -> String {
    use fico_sdk::Error as Sdk;
    match error {
        Sdk::Status { status, body, .. } => match status {
            400 => match rejection(body) {
                Some(reason) => sentence(&format!("The platform rejected the request: {reason}")),
                None => "The platform rejected the request.".to_owned(),
            },
            401 if api_key_env() => "The API key in `FICO_API_KEY` is not valid.".to_owned(),
            // Without `--profile` or `FICO_PROFILE`, the default profile;
            // `needs_login` names a given one.
            401 => "The credentials of the default profile are missing or expired. Run `fico \
                    auth login`."
                .to_owned(),
            403 => "You do not have permission to do this.".to_owned(),
            // The command's own text, with what was not found, is
            // `Error::Described` (`commands::not_found`).
            404 => "The requested resource was not found.".to_owned(),
            409 => "The resource already exists.".to_owned(),
            429 => {
                "The platform is rate limiting requests. Wait a moment and try again.".to_owned()
            }
            500..=599 => "The FICO platform had an unexpected error. Try again later.".to_owned(),
            _ => sentence(&capitalize(&error.to_string())),
        },
        Sdk::Connect { url, .. } => {
            let cause =
                std::iter::successors(std::error::Error::source(error), |cause| cause.source())
                    .last()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "the connection failed".to_owned());
            sentence(&format!("Could not reach `{}`: {cause}", origin(url)))
        }
        Sdk::Timeout { url, after, .. } => format!(
            "Could not reach `{}`: the request timed out after {after:?}.",
            origin(url)
        ),
        // Every other variant, and any the SDK adds: the SDK's message.
        _ => sentence(&capitalize(&error.to_string())),
    }
}

/// Whether `FICO_API_KEY` is set, which makes it the credential.
fn api_key_env() -> bool {
    env::var(fico_sdk::config::API_KEY_ENV).is_ok_and(|key| !key.trim().is_empty())
}

/// The reason in the body of a 400: its `error` field, as the platform
/// sends it, else the body itself, at most 1 KiB of it.
fn rejection(body: &str) -> Option<String> {
    let reason = match serde_json::from_str::<Value>(body) {
        Ok(Value::Object(object)) => match object.get("error") {
            Some(Value::String(reason)) => reason.clone(),
            _ => body.to_owned(),
        },
        _ => body.to_owned(),
    };
    let reason = reason.trim();
    (!reason.is_empty()).then(|| truncate(reason).into_owned())
}

/// The scheme, host and port of `url`, where the request went.
fn origin(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(parsed) => parsed.origin().ascii_serialization(),
        Err(_) => url.to_owned(),
    }
}

/// The most of a response body that `--debug` and messages show.
const MAX_BODY: usize = 1024;

/// `text`, cut to its first [`MAX_BODY`] bytes, with `…` when it was cut.
fn truncate(text: &str) -> std::borrow::Cow<'_, str> {
    if text.len() <= MAX_BODY {
        return text.into();
    }
    let end = text.floor_char_boundary(MAX_BODY);
    format!("{}…", &text[..end]).into()
}

/// Prints the details of `error` for `--debug`: the request's URL, the
/// status and up to 1 KiB of the response body, then the error's source
/// chain.
fn details(error: &fico_sdk::Error) {
    use fico_sdk::Error as Sdk;
    let mut stderr = io::stderr();
    match error {
        Sdk::Status {
            status, url, body, ..
        } => {
            let _ = writeln!(stderr, "    URL: {url}");
            let _ = writeln!(stderr, "    Status: {status}");
            if !body.is_empty() {
                let _ = writeln!(stderr, "    Body: {}", truncate(body));
            }
        }
        Sdk::Redirect { status, url, .. } => {
            let _ = writeln!(stderr, "    URL: {url}");
            let _ = writeln!(stderr, "    Status: {status}");
        }
        Sdk::Connect { url, .. }
        | Sdk::Timeout { url, .. }
        | Sdk::Request { url, .. }
        | Sdk::Decode { url, .. } => {
            let _ = writeln!(stderr, "    URL: {url}");
        }
        _ => {}
    }
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        let _ = writeln!(stderr, "    Caused by: {cause}");
        source = cause.source();
    }
}

/// `text` ending as a sentence: with a final period unless it ends with
/// `.`, `!`, `?` or `…`.
fn sentence(text: &str) -> String {
    let text = text.trim_end();
    match text.chars().last() {
        None | Some('.' | '!' | '?' | '…') => text.to_owned(),
        Some(_) => format!("{text}."),
    }
}

/// `text` with its first letter in uppercase.
fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
