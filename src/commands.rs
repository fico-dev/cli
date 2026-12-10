//! The command tree, with clap's derive API: one
//! `Subcommand` enum per group, one `Args` struct per command, and dispatch
//! by `match` on the enums, so the compiler checks that every command has
//! its `run`.
//!
//! Each group has its own file, which holds the group's enum
//! and each command's struct (its options and help) and `run` method.

use clap::{Command, CommandFactory, Parser, Subcommand};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::{Error, Result};

pub(crate) mod auth;
pub(crate) mod cache;
pub(crate) mod completion;
pub(crate) mod configuration;
pub(crate) mod decision;
pub(crate) mod docs;
pub(crate) mod mcp;
pub(crate) mod uninstall;
pub(crate) mod update;
pub(crate) mod version;

/// The FICO® Command Line Interface (CLI).
///
/// Build, run and deploy decision models, on this machine and on the FICO
/// platform. Commands print their result as JSON on stdout, and their
/// messages on stderr.
#[derive(Parser)]
#[command(name = "fico")]
pub(crate) struct Cli {
    /// Print the version, as `fico version` does.
    #[arg(long, short = 'v')]
    pub(crate) version: bool,
    #[command(subcommand)]
    pub(crate) command: Option<Root>,
}

/// The root's commands and groups.
#[derive(Subcommand)]
pub(crate) enum Root {
    #[command(subcommand)]
    Auth(auth::Auth),
    #[command(subcommand)]
    Cache(cache::Cache),
    #[command(subcommand)]
    Completion(completion::Completion),
    #[command(subcommand)]
    Configuration(configuration::Configuration),
    // Boxed, since its commands' options make it much larger than the
    // other variants.
    #[command(subcommand)]
    Decision(Box<decision::Decision>),
    Docs(docs::Docs),
    #[command(subcommand)]
    Mcp(mcp::Mcp),
    Uninstall(uninstall::Uninstall),
    Update(update::Update),
    Version(version::Version),
}

/// The line that ends the root's help, and that follows the title of
/// `fico docs`'s reference.
pub(crate) const MADE_BY: &str = "Made by FICO® with ❤️";

/// The root command, `fico`, as the derive types build it, with its
/// epilog, dim and italic: a `--` line, an empty line, and [`MADE_BY`].
pub(crate) fn command() -> Command {
    Cli::command().after_long_help(crate::message::epilog(&format!("--\n\n{MADE_BY}")))
}

/// Runs `command`.
pub(crate) async fn run(command: Root) -> Result<Value> {
    match command {
        Root::Auth(command) => command.run().await,
        Root::Cache(command) => command.run().await,
        Root::Completion(command) => command.run().await,
        Root::Configuration(command) => command.run().await,
        Root::Decision(command) => command.run().await,
        Root::Docs(command) => command.run(),
        Root::Mcp(command) => command.run().await,
        Root::Uninstall(command) => command.run().await,
        Root::Update(command) => command.run().await,
        Root::Version(command) => command.run(),
    }
}

/// The SDK's `result` as the JSON that the command prints: an object or an
/// array as it is, `()` as `{"ok": true}`, and anything else as
/// `{"result": …}`.
///
/// # Errors
///
/// A failure if `result` can't be turned into JSON.
pub(crate) fn json(result: impl Serialize) -> Result<Value> {
    let value = serde_json::to_value(result)
        .map_err(|e| Error::Failed(format!("Could not encode the result as JSON: {e}")))?;
    Ok(match value {
        Value::Object(_) | Value::Array(_) => value,
        Value::Null => done(),
        value => Value::Object(Map::from_iter([("result".to_owned(), value)])),
    })
}

/// The result of a command that did what it was asked and has no value to
/// print, after its ✅ line: `{"ok": true}`.
pub(crate) fn done() -> Value {
    json!({"ok": true})
}

/// The result of a command whose confirmation was declined, after its 💡
/// line: `{"ok": false}`, with exit 0.
pub(crate) fn declined() -> Value {
    json!({"ok": false})
}

/// The error of a failed SDK call, with `text` for a 404: the command's
/// own words for what was not found, such as "Run `burrow-123` of workspace
/// `hare` was not found."
pub(crate) fn not_found(error: fico_sdk::Error, text: &str) -> Error {
    described(error, 404, text)
}

/// The error of a failed SDK call, with `text` for a 409: the command's
/// own words for what already exists, such as "Workspace `hare` already
/// exists."
pub(crate) fn already_exists(error: fico_sdk::Error, text: &str) -> Error {
    described(error, 409, text)
}

/// `error`, with `text` when its status is `status`.
fn described(error: fico_sdk::Error, status: u16, text: &str) -> Error {
    match &error {
        fico_sdk::Error::Status { status: actual, .. } if *actual == status => Error::Described {
            text: text.to_owned(),
            error,
        },
        _ => Error::Sdk(error),
    }
}
