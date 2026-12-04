//! Why a command failed, which sets its message and its exit code, and the
//! texts of the SDK's errors, with their details for `--debug`.

use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

use serde_json::Value;

use crate::message;

/// Exit code after Ctrl-C.
pub(crate) const INTERRUPTED: u8 = 130;

/// Exit code of a usage error.
pub(crate) const USAGE_ERROR: u8 = 2;

/// A `Result` whose error is the CLI's [`Error`].
pub(crate) type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a command failed, which sets its message and its exit code.
#[derive(Debug)]
pub(crate) enum Error {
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

/// Whether `--debug` is given, or `FICO_DEBUG` is set to a true value.
pub(crate) fn debug() -> bool {
    let falsey = |value: &str| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "" | "0" | "false" | "no" | "off"
        )
    };
    env::args_os().any(|arg| arg == "--debug")
        || env::var("FICO_DEBUG").is_ok_and(|value| !falsey(&value))
}

/// `error`, with its own text when it needs a login: a PKCE session that
/// is not logged in, which the SDK reports at the first request, since
/// building a client makes none, or a profile whose credentials the
/// platform rejects. It names `profile`, the one `--profile` or
/// `FICO_PROFILE` gave, if any.
pub(crate) fn needs_login(error: Error, profile: Option<&str>) -> Error {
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
pub(crate) fn report(error: Error) {
    let profile = env::var(fico_sdk::config::PROFILE_ENV).ok();
    let error = needs_login(error, profile.as_deref());
    // The command then returns `Error::Reported`, which sets the exit code.
    let _ = fail(&error, debug());
}

/// Prints `error` with ❌, and with `--debug` an SDK error's request and
/// source chain, and returns its exit code.
pub(crate) fn fail(error: &Error, debug: bool) -> ExitCode {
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
                Some(reason) => {
                    message::sentence(&format!("The platform rejected the request: {reason}"))
                }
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
            _ => message::sentence(&message::capitalize(&error.to_string())),
        },
        Sdk::Connect { url, .. } => {
            let cause =
                std::iter::successors(std::error::Error::source(error), |cause| cause.source())
                    .last()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "the connection failed".to_owned());
            message::sentence(&format!("Could not reach `{}`: {cause}", origin(url)))
        }
        Sdk::Timeout { url, after, .. } => format!(
            "Could not reach `{}`: the request timed out after {after:?}.",
            origin(url)
        ),
        // Every other variant, and any the SDK adds: the SDK's message.
        _ => message::sentence(&message::capitalize(&error.to_string())),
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
