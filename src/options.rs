//! The options that several commands share: the general options, the
//! option groups that commands flatten in, the value parsers of the SDK's
//! enums, and the readers of option values.
//!
//! Everything else about a command, its help text included, is written in
//! the command's own file.

use std::collections::BTreeMap;
use std::io::{self, IsTerminal, Read};
use std::path::PathBuf;

use clap::builder::{FalseyValueParser, PossibleValuesParser, TypedValueParser};
use clap::{Arg, ArgAction, Args, value_parser};
use fico_sdk::decision::{
    ContentFormat, LocalWorkspaceRef, ManifestType, PollingOptions, RunQueuing, RunStatus, RunType,
    StopIntent, TrackedRunStatus,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_path_to_error::Segment;

use crate::{Error, Result};

// General options. Commands add them with `#[command(args = …)]`,
// and `main.rs` reads them from the matches.

/// `--output/-o FILE`.
pub(crate) fn output() -> Arg {
    Arg::new("output")
        .long("output")
        .short('o')
        .value_name("FILE")
        .value_parser(value_parser!(PathBuf))
        .help("Write the JSON result to FILE instead of stdout")
}

/// `--debug`.
pub(crate) fn debug() -> Arg {
    flag_with_env("debug", "FICO_DEBUG")
        .help("Print the full error chain and the HTTP details of a failure")
}

/// A flag that its env var can also set: true unless the variable is empty,
/// `0`, `false`, `no` or `off`.
fn flag_with_env(name: &'static str, env: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .action(ArgAction::SetTrue)
        .env(env)
        .value_parser(FalseyValueParser::new())
}

/// The general options of every command that `main.rs` reads: `--output`
/// and `--debug`. `--help` is added to every command by `command` in
/// `main.rs`.
pub(crate) fn general() -> [Arg; 2] {
    [output(), debug()]
}

/// `--quiet/-q`, on every command: it drops the command's messages but
/// errors and questions. The command passes it to `message.rs`.
#[derive(Debug, Clone, Args)]
pub(crate) struct Quiet {
    /// Print no informational messages. Errors still print.
    #[arg(
        long,
        short = 'q',
        env = "FICO_QUIET",
        value_parser = FalseyValueParser::new()
    )]
    pub(crate) quiet: bool,
}

/// `--profile/-p PROFILE`, on the commands that reach the platform. A set
/// `FICO_PROFILE` beats it, as every env var beats its option.
#[derive(Debug, Clone, Args)]
pub(crate) struct Profile {
    /// Profile to use. Manage profiles with `fico configuration`.
    #[arg(long, short = 'p', env = "FICO_PROFILE", value_name = "PROFILE")]
    pub(crate) profile: Option<String>,
}

/// `--yes/-y`, on the commands that ask for a confirmation. It has no
/// env var, on purpose: a variable left set would confirm every delete.
#[derive(Debug, Clone, Args)]
pub(crate) struct Yes {
    /// Skip the confirmation. Required without a terminal.
    #[arg(long, short = 'y')]
    pub(crate) yes: bool,
}

// Option groups.

/// `--workspace-id/-w`: the platform workspace that a command acts on.
#[derive(Debug, Clone, Args)]
pub(crate) struct Workspace {
    /// ID of the workspace.
    #[arg(
        long,
        short = 'w',
        env = "FICO_WORKSPACE_ID",
        value_name = "WORKSPACE_ID"
    )]
    pub(crate) workspace_id: String,
}

/// `--workspace-id/-w` and `--src/-s`: the local workspace that a command
/// acts on, by its ID, its source directory or both.
#[derive(Debug, Clone, Args)]
pub(crate) struct LocalWorkspace {
    /// ID of the workspace.
    #[arg(
        long,
        short = 'w',
        env = "FICO_WORKSPACE_ID",
        value_name = "WORKSPACE_ID"
    )]
    pub(crate) workspace_id: Option<String>,
    /// Source directory of the local workspace: the directory with its
    /// `workspace.yaml`. Defaults to the current directory when
    /// `--workspace-id` is not given.
    #[arg(long, short = 's', env = "FICO_SRC", value_name = "DIR")]
    pub(crate) src: Option<PathBuf>,
}

impl LocalWorkspace {
    /// The workspace for the SDK: the current directory when neither option
    /// is given.
    pub(crate) fn reference(&self) -> LocalWorkspaceRef {
        let src = match (&self.workspace_id, &self.src) {
            (None, None) => Some(PathBuf::from(".")),
            (_, src) => src.clone(),
        };
        LocalWorkspaceRef {
            workspace_id: self.workspace_id.clone(),
            src,
        }
    }

    /// The workspace, for messages: its ID, else its directory.
    pub(crate) fn name(&self) -> String {
        match (&self.workspace_id, &self.src) {
            (Some(id), _) => id.clone(),
            (None, Some(src)) => src.display().to_string(),
            (None, None) => ".".to_owned(),
        }
    }
}

/// `--wait` and `--timeout`: the SDK's polling.
#[derive(Debug, Clone, Args)]
pub(crate) struct Polling {
    /// Wait until it finishes, then return it.
    #[arg(long)]
    pub(crate) wait: bool,
    /// Wait at most SECONDS for it to finish. Implies `--wait`.
    #[arg(long, value_name = "SECONDS", value_parser = value_parser!(u32).range(1..))]
    pub(crate) timeout: Option<u32>,
}

impl Polling {
    /// The SDK's polling: on when `--wait` or `--timeout` is given, with
    /// `--timeout` as the maximum duration.
    pub(crate) fn options(&self) -> Option<PollingOptions> {
        (self.wait || self.timeout.is_some()).then(|| self.limit())
    }

    /// The SDK's polling for what always waits, such as `--tail`: its
    /// defaults, with `--timeout` as the maximum duration.
    pub(crate) fn limit(&self) -> PollingOptions {
        PollingOptions {
            max_duration: self.timeout.map(f64::from),
            ..PollingOptions::default()
        }
    }
}

/// `--queuing`, `--no-queuing` and `--priority`: the queuing of runs.
#[derive(Debug, Clone, Args)]
pub(crate) struct Queuing {
    /// Queue the runs, as the platform does by default.
    #[arg(long, conflicts_with = "no_queuing")]
    pub(crate) queuing: bool,
    /// Start the runs without queuing them.
    #[arg(long)]
    pub(crate) no_queuing: bool,
    /// Priority in the queue, from 1 (the highest) to 9 (the lowest).
    #[arg(long, value_name = "PRIORITY")]
    pub(crate) priority: Option<u32>,
}

impl Queuing {
    /// The SDK's queuing, when any of the options is given.
    pub(crate) fn options(&self) -> Option<RunQueuing> {
        let disabled = either(self.no_queuing, self.queuing);
        (self.priority.is_some() || disabled.is_some()).then_some(RunQueuing {
            priority: self.priority,
            disabled,
        })
    }
}

/// An optional boolean from `--x` and `--no-x`: `Some(true)` for
/// `yes`, `Some(false)` for `no`, and `None` for neither, the platform's
/// default. clap rejects both.
pub(crate) fn either(yes: bool, no: bool) -> Option<bool> {
    match (yes, no) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    }
}

// The SDK's enums, as options: clap lists and checks their values, and
// the SDK reads them, through its own names.
// The SDK's enums, as options: clap lists and checks their values, and
// the SDK reads them, through its own names.

/// One of `values`, as the SDK's enum `T`.
fn sdk_enum<T>(values: &'static [&'static str]) -> impl TypedValueParser<Value = T>
where
    T: DeserializeOwned + Clone + Send + Sync + 'static,
{
    PossibleValuesParser::new(values).try_map(|value| serde_json::from_value(Value::String(value)))
}

/// `json` or `multi-file`.
pub(crate) fn content_format() -> impl TypedValueParser<Value = ContentFormat> {
    sdk_enum(&["json", "multi-file"])
}

/// A run's status.
pub(crate) fn run_status() -> impl TypedValueParser<Value = RunStatus> {
    sdk_enum(&[
        "canceled",
        "failed",
        "none",
        "queued",
        "running",
        "succeeded",
    ])
}

/// How a tracked run ended.
pub(crate) fn tracked_run_status() -> impl TypedValueParser<Value = TrackedRunStatus> {
    sdk_enum(&["succeeded", "failed"])
}

/// A kind of run.
pub(crate) fn run_type() -> impl TypedValueParser<Value = RunType> {
    sdk_enum(&["standard", "external", "ensemble", "ensemble-child"])
}

/// How a shadow or switchback test stops.
pub(crate) fn stop_intent() -> impl TypedValueParser<Value = StopIntent> {
    sdk_enum(&["complete", "cancel"])
}

/// The type of a workspace.
pub(crate) fn manifest_type() -> impl TypedValueParser<Value = ManifestType> {
    sdk_enum(&["python", "go", "java", "binary"])
}

// Values.

/// The `KEY=VALUE` values of the repeatable option `--<option>`, each split
/// at its first `=`. clap splits the option's values at commas first, as
/// its `value_delimiter` says.
///
/// # Errors
///
/// A usage error for a value without `=`, which never echoes the value.
pub(crate) fn map(option: &str, values: &[String]) -> Result<BTreeMap<String, String>> {
    values
        .iter()
        .map(|value| match value.split_once('=') {
            Some((key, value)) => Ok((key.to_owned(), value.to_owned())),
            None => Err(Error::Usage(format!(
                "`--{option}` takes `KEY=VALUE`, and one of its values has no `=`."
            ))),
        })
        .collect()
}

/// The JSON-valued option `--<option>`, decoded: inline JSON, or `@FILE`.
///
/// # Errors
///
/// A usage error when the value is not JSON or does not decode, which names
/// where in the JSON it fails and never echoes the value; a failure when its
/// file can't be read.
pub(crate) fn json<T: DeserializeOwned>(option: &str, value: Option<&str>) -> Result<Option<T>> {
    value
        .map(|raw| decode(option, None, read_json(option, raw)?))
        .transpose()
}

/// The JSON-valued, repeatable option `--<option>` of a list of objects,
/// decoded: each value is one object, or an array whose items are flattened
/// in, as inline JSON or `@FILE`.
///
/// # Errors
///
/// As [`json`]. Where it fails starts with the item's index in the whole
/// list, across the values, as the SDK numbers them.
pub(crate) fn json_list<T: DeserializeOwned>(option: &str, values: &[String]) -> Result<Vec<T>> {
    let mut items = Vec::new();
    for raw in values {
        match read_json(option, raw)? {
            Value::Array(values) => {
                for value in values {
                    items.push(decode(option, Some(items.len()), value)?);
                }
            }
            value => items.push(decode(option, Some(items.len()), value)?),
        }
    }
    Ok(items)
}

/// The JSON of a value of `--<option>`: inline, or the content of `@FILE`.
fn read_json(option: &str, raw: &str) -> Result<Value> {
    let text = match raw.strip_prefix('@') {
        Some(path) => std::fs::read_to_string(path)
            .map_err(|e| Error::Failed(format!("Could not read `{path}` for `--{option}`: {e}")))?,
        None => raw.to_owned(),
    };
    // A syntax error's message says where it is, never what is there.
    serde_json::from_str(&text)
        .map_err(|e| Error::Usage(format!("`--{option}` is not valid JSON: {e}.")))
}

/// `value` as the SDK's type: the item `index` of a list, or the whole
/// value.
///
/// # Errors
///
/// A usage error that names where `value` fails, such as
/// `[0].params.tolerance.value`. serde's own messages can quote the value,
/// which may be a secret, so only a missing field's, which quotes the
/// field's name, is used.
fn decode<T: DeserializeOwned>(option: &str, index: Option<usize>, value: Value) -> Result<T> {
    serde_path_to_error::deserialize(value).map_err(|error| {
        let mut path = index.map(|i| format!("[{i}]")).unwrap_or_default();
        for segment in error.path() {
            if !matches!(segment, Segment::Seq { .. }) && !path.is_empty() {
                path.push('.');
            }
            path.push_str(&segment.to_string());
        }
        let text = error.inner().to_string();
        let missing = text
            .strip_prefix("missing field `")
            .and_then(|field| field.strip_suffix('`'));
        Error::Usage(match (missing, path.is_empty()) {
            (Some(field), true) => format!("`--{option}` is missing `{field}`."),
            (Some(field), false) => format!("`--{option}` is missing `{path}.{field}`."),
            (None, true) => format!("`--{option}` has an invalid value."),
            (None, false) => format!("`--{option}` has an invalid value at `{path}`."),
        })
    })
}

/// A run's input, as the SDK takes it: at most one of its fields is
/// set.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RunInput {
    /// JSON read from stdin: the SDK's `input`.
    pub(crate) input: Option<Value>,
    /// A path that is not a directory, a JSON file or a tar.gz, which the
    /// SDK reads and tells apart: the SDK's `input_file`.
    pub(crate) input_file: Option<PathBuf>,
    /// A directory: the SDK's `input_dir`.
    pub(crate) input_dir: Option<PathBuf>,
}

/// The run input: `--input FILE_OR_DIR`, else stdin's JSON when stdin
/// is not a terminal and not empty, else none. stdin is left alone when
/// `other_input` says another option gives the input. The CLI never reads
/// the file.
///
/// # Errors
///
/// A failure when stdin can't be read or is not JSON: stdin is not an
/// option, so it is not a usage error.
pub(crate) fn run_input(input: Option<PathBuf>, other_input: bool) -> Result<RunInput> {
    if let Some(path) = input {
        return Ok(match path.is_dir() {
            true => RunInput {
                input_dir: Some(path),
                ..RunInput::default()
            },
            false => RunInput {
                input_file: Some(path),
                ..RunInput::default()
            },
        });
    }
    if other_input || io::stdin().is_terminal() {
        return Ok(RunInput::default());
    }
    let mut text = String::new();
    io::stdin()
        .read_to_string(&mut text)
        .map_err(|e| Error::Failed(format!("Could not read stdin: {e}")))?;
    if text.trim().is_empty() {
        return Ok(RunInput::default());
    }
    let input = serde_json::from_str(&text)
        .map_err(|e| Error::Failed(format!("The input on stdin is not valid JSON: {e}.")))?;
    Ok(RunInput {
        input: Some(input),
        ..RunInput::default()
    })
}
