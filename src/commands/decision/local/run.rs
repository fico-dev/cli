//! `fico decision local run`: runs on this machine, and the hidden command
//! that executes them.

use std::io::Read;
use std::path::PathBuf;

use clap::{Args, Subcommand};
use fico_sdk::decision::local::{
    Local, RunCloneParams, RunCompareParams, RunCreateParams, RunGetParams, RunInputGetParams,
    RunListParams, RunLogsFollowParams, RunLogsGetParams,
};
use fico_sdk::decision::{ContentFormat, LocalWorkspaceRef, PollingOptions, RunCreated, RunStatus};
use serde_json::Value;

use super::registered_now;
use crate::browser;
use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, LocalWorkspace, Polling, Quiet, RunInput};
use crate::{Error, Result};

/// Create and manage local runs.
///
/// A local run executes a local workspace's decision model on this machine:
/// it takes an input, processes it with the decision model, and produces an
/// output. Each run lives in its workspace, in `<src>/.fico/runs/<run_id>/`,
/// with its input, output, logs and information.
///
/// A run starts in a process of its own and goes on after `fico decision
/// local run create` returns. Use `--wait` to wait for it, there or with
/// `fico decision local run get`.
#[derive(Subcommand)]
pub(crate) enum Run {
    Clone(Clone),
    Compare(Compare),
    Create(Create),
    Execute(Execute),
    Get(Get),
    Information(Information),
    Input(Input),
    List(List),
    Logs(Logs),
    Visuals(Visuals),
}

impl Run {
    /// Runs the `fico decision local run` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Run::Clone(command) => command.run().await,
            Run::Compare(command) => command.run().await,
            Run::Create(command) => command.run().await,
            Run::Execute(command) => command.run().await,
            Run::Get(command) => command.run().await,
            Run::Information(command) => command.run().await,
            Run::Input(command) => command.run().await,
            Run::List(command) => command.run().await,
            Run::Logs(command) => command.run().await,
            Run::Visuals(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--src`, which address a local workspace, and
/// `--run-id`, its run.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: LocalWorkspace,
    /// ID of the run.
    #[arg(long, short = 'r', env = "FICO_RUN_ID", value_name = "RUN_ID")]
    run_id: String,
}

/// The options of a new local run: its input, format, name, description and
/// options.
#[derive(Debug, Args)]
pub(crate) struct NewRun {
    /// Input: a JSON file, for the `json` content format, or a directory of
    /// files, for `multi-file`. Without it, a JSON input is read from stdin
    /// when stdin is not a terminal.
    #[arg(long, short = 'i', value_name = "FILE_OR_DIR")]
    input: Option<PathBuf>,
    /// Content format of the input and output.
    #[arg(long, short = 'c', value_name = "FORMAT", value_parser = options::content_format())]
    content_format: Option<ContentFormat>,
    /// Name of the local run.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the local run.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Option (parameter) of the decision model, as `KEY=VALUE`. Repeat it
    /// for each one, or separate them with commas, as `a=1,b=2`.
    #[arg(long, short = 'k', value_name = "KEY=VALUE", value_delimiter = ',')]
    options: Vec<String>,
}

/// Start a local run with the input and configuration of an existing one.
///
/// The new run gets the cloned run's input, format and options, unless
/// `--input`, the JSON on stdin, `--content-format` or `--options` replace
/// them. Its name is the cloned run's followed by ` clone`, and its
/// description `Clone of ` and the cloned run's, unless `--name` and
/// `--description` set them. The new run records the ID of the run it
/// clones.
///
/// As with `fico decision local run create`, the command prints the new
/// run's ID and returns while the run goes on. With `--wait`, it waits for
/// the run and prints its result instead; with `--tail`, it follows its logs
/// on stderr; with `--logs`, it saves them.
#[derive(Args)]
#[command(
    args = [options::debug()],
    after_long_help = "\
Examples:

  - Clone the local run `local-3k9x0q2a` of the workspace in `routing`, with its
    input and options.

      $ fico decision local run clone --src ./routing --run-id local-3k9x0q2a

  - Clone the run with the option `solve.duration`, and wait for its result.

      $ fico decision local run clone --src ./routing --run-id local-3k9x0q2a \\
          --options solve.duration=30s --wait

  - Clone the run of the registered workspace `routing` on `input.json`, and
    follow its logs.

      $ fico decision local run clone --workspace-id routing \\
          --run-id local-3k9x0q2a --input input.json --tail

  - Clone a multi-file run on the files in `inputs`, wait for it, and save its
    output files into `outputs`.

      $ fico decision local run clone --src ./routing --run-id local-3k9x0q2a \\
          --input inputs --wait --output-dir outputs
",
)]
pub(crate) struct Clone {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    new: NewRun,
    // The general `--output`, declared here to know whether it is given;
    // `main.rs` still writes the file.
    /// Write the JSON result to FILE instead of stdout, with the run's
    /// assets, which stdout leaves out.
    #[arg(long, short = 'o', value_name = "FILE")]
    output: Option<PathBuf>,
    #[command(flatten)]
    polling: Polling,
    /// Follow the run's logs on stderr until it finishes.
    #[arg(long, short = 't')]
    tail: bool,
    /// Wait for the run to finish, then save its logs to FILE, created or
    /// overwritten.
    #[arg(long, short = 'l', value_name = "FILE")]
    logs: Option<PathBuf>,
    /// Directory to save the run's output files into, for multi-file
    /// output, by default `<RUN_ID>-output`. Files with the same names are
    /// overwritten. Used with `--wait`.
    #[arg(long, value_name = "DIR")]
    output_dir: Option<PathBuf>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Clone {
    /// Runs `fico decision local run clone`: `clone_run`, with its
    /// messages, then the follow-ups of `local run create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        // Unlike `create`, no input is fine: the clone gets the cloned run's.
        let input = options::run_input(self.new.input, false)?;
        let params = RunCloneParams {
            input: input.input,
            input_file: input.input_file,
            input_dir: input.input_dir,
            content_format: self.new.content_format,
            name: self.new.name,
            description: self.new.description,
            options: options::map("options", &self.new.options)?,
        };
        let follow_ups = FollowUps {
            polling: self.polling.options(),
            tail: self.tail.then(|| self.polling.limit()),
            logs: self.logs,
            output_dir: self.output_dir,
        };
        let local = configuration::local()?;
        let workspace = workspace.reference();
        let quiet = self.quiet.quiet;
        message::in_progress(quiet, &format!("Cloning run `{run_id}`..."));
        let created = local.clone_run(&workspace, &run_id, params).await?;
        registered_now(&local, &workspace, created.workspace_registered, quiet).await;
        message::success(
            quiet,
            &format!("Cloned run `{}` from run `{run_id}`.", created.run_id),
        );
        let stdout = self.output.is_none();
        self::follow_ups(&local, &workspace, created, follow_ups, stdout, quiet).await
    }
}

/// Compare local runs field by field.
///
/// Compares the runs' information, metadata, metrics and options. Each
/// field has the value of every run, by run ID, and whether the values
/// differ. The comparison prints as JSON, and as tables on stderr, one per
/// section, with the fields that differ highlighted. Give `--run-id` once
/// per run, or once with the IDs separated by commas, up to 20 runs.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Compare the local runs `local-3k9x0q2a` and `local-7m2c1d9e` of the
    registered workspace `routing`.

      $ fico decision local run compare --workspace-id routing \\
          --run-id local-3k9x0q2a --run-id local-7m2c1d9e

  - Compare three runs of the workspace in `routing`, and save the comparison to
    `comparison.json`.

      $ fico decision local run compare --src ./routing \\
          --run-id local-3k9x0q2a,local-7m2c1d9e,local-5p8w4n6b \\
          --output comparison.json
",
)]
pub(crate) struct Compare {
    #[command(flatten)]
    workspace: LocalWorkspace,
    /// ID of a run to compare. Repeat it for each one, or separate them with
    /// commas, as `local-1,local-2`.
    #[arg(
        long,
        short = 'r',
        value_name = "RUN_ID",
        required = true,
        value_delimiter = ','
    )]
    run_id: Vec<String>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Compare {
    /// Runs `fico decision local run compare`: the comparison on stdout,
    /// and its tables on stderr.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = RunCompareParams {
            run_ids: self.run_id,
        };
        message::in_progress(self.quiet.quiet, "Comparing runs...");
        let result = configuration::local()?
            .compare_runs(&self.workspace.reference(), params)
            .await?;
        message::comparison_tables(self.quiet.quiet, &result);
        commands::json(result)
    }
}

/// Start a local run of a workspace.
///
/// Address the workspace with `--src`, its directory, or with
/// `--workspace-id` once it is registered; without either, it is the
/// current directory. A workspace that is not registered yet is registered
/// first.
///
/// The input is `--input`, a JSON file or a directory of files, or else the
/// JSON on stdin. The run starts in a process of its own, and the command
/// prints its ID and returns while the run goes on. With `--wait`, it waits
/// for the run and prints its result instead; a multi-file output is saved
/// into `--output-dir`. With `--tail`, it follows the run's logs on stderr
/// until it finishes. With `--logs`, it waits for the run and saves its
/// logs.
#[derive(Args)]
#[command(
    args = [options::debug()],
    after_long_help = "\
Examples:

  - Start a local run of the workspace in `routing` on `input.json`.

      $ fico decision local run create --src ./routing --input input.json

  - Start a local run of the registered workspace `routing` on the JSON on
    stdin.

      $ cat input.json | fico decision local run create --workspace-id routing

  - Start a local run on the files in `inputs`, wait for it, and save its output
    files into `outputs`.

      $ fico decision local run create --src ./routing --input inputs \\
          --content-format multi-file --wait --output-dir outputs

  - Start a local run with the option `solve.duration`, wait for it, and save
    its logs to `logs.log`.

      $ fico decision local run create --src ./routing --input input.json \\
          --options solve.duration=10s --wait --logs logs.log

  - Start a local run on `input.json`, follow its logs on stderr, then print its
    result.

      $ fico decision local run create --src ./routing --input input.json \\
          --tail --wait
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: LocalWorkspace,
    #[command(flatten)]
    new: NewRun,
    // The general `--output`, declared here to know whether it is given;
    // `main.rs` still writes the file.
    /// Write the JSON result to FILE instead of stdout, with the run's
    /// assets, which stdout leaves out.
    #[arg(long, short = 'o', value_name = "FILE")]
    output: Option<PathBuf>,
    #[command(flatten)]
    polling: Polling,
    /// Follow the run's logs on stderr until it finishes.
    #[arg(long, short = 't')]
    tail: bool,
    /// Wait for the run to finish, then save its logs to FILE, created or
    /// overwritten.
    #[arg(long, short = 'l', value_name = "FILE")]
    logs: Option<PathBuf>,
    /// Directory to save the run's output files into, for multi-file
    /// output, by default `<RUN_ID>-output`. Files with the same names are
    /// overwritten. Used with `--wait`.
    #[arg(long, value_name = "DIR")]
    output_dir: Option<PathBuf>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision local run create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let input = options::run_input(self.new.input, false)?;
        if input == RunInput::default() {
            return Err(Error::Failed(
                "Input data must be provided with `--input` or stdin.".to_owned(),
            ));
        }
        let params = RunCreateParams {
            input: input.input,
            input_file: input.input_file,
            input_dir: input.input_dir,
            content_format: self.new.content_format,
            name: self.new.name,
            description: self.new.description,
            options: options::map("options", &self.new.options)?,
        };
        let follow_ups = FollowUps {
            polling: self.polling.options(),
            tail: self.tail.then(|| self.polling.limit()),
            logs: self.logs,
            output_dir: self.output_dir,
        };
        let local = configuration::local()?;
        let workspace = self.workspace.reference();
        let stdout = self.output.is_none();
        create_flow(
            &local,
            &workspace,
            params,
            follow_ups,
            stdout,
            self.quiet.quiet,
        )
        .await
    }
}

/// Execute the local run that the SDK writes to stdin.
///
/// The SDK starts this command in its own process for each local run, so
/// that the run goes on after the command that started it exits. It reads
/// the run from stdin, runs the workspace and records the outcome. It is not
/// meant to be run by hand.
#[derive(Args)]
#[command(
    hide = true,
    args = options::general(),
    after_long_help = "\
Examples:

  - Execute the local run that the SDK writes to stdin.

      $ fico decision local run execute
",
)]
pub(crate) struct Execute {
    #[command(flatten)]
    quiet: Quiet,
}

impl Execute {
    /// Runs `fico decision local run execute`.
    pub(crate) async fn run(self) -> Result<Value> {
        let mut payload = String::new();
        std::io::stdin()
            .read_to_string(&mut payload)
            .map_err(|e| Error::Failed(format!("Could not read the run from stdin: {e}")))?;
        configuration::local()?.execute_run(&payload).await?;
        Ok(commands::done())
    }
}

/// Get a local run, including its output.
///
/// Gets the status, information and metrics of a run, and its output once
/// it succeeded. Use `--wait` to wait until the run finishes. JSON output
/// comes back in the result, without its assets on stdout; `--output` saves
/// the full result. Multi-file output is saved into `--output-dir`.
#[derive(Args)]
#[command(
    args = [options::debug()],
    after_long_help = "\
Examples:

  - Get the local run `local-3k9x0q2a` of the workspace in `routing`.

      $ fico decision local run get --src ./routing --run-id local-3k9x0q2a

  - Wait at most 60 seconds for the run to finish, then get it.

      $ fico decision local run get --workspace-id routing \\
          --run-id local-3k9x0q2a --wait --timeout 60

  - Wait for the run to finish, then save the full result to `result.json`.

      $ fico decision local run get --src ./routing --run-id local-3k9x0q2a \\
          --wait --output result.json
",
)]
pub(crate) struct Get {
    #[command(flatten)]
    address: Address,
    // The general `--output`, declared here to know whether it is given;
    // `main.rs` still writes the file.
    /// Write the JSON result to FILE instead of stdout, with the run's
    /// assets, which stdout leaves out.
    #[arg(long, short = 'o', value_name = "FILE")]
    output: Option<PathBuf>,
    #[command(flatten)]
    polling: Polling,
    /// Directory to save the run's output files into, for multi-file
    /// output, by default `<RUN_ID>-output`. Files with the same names are
    /// overwritten.
    #[arg(long, value_name = "DIR")]
    output_dir: Option<PathBuf>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Get {
    /// Runs `fico decision local run get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let local = configuration::local()?;
        let polling = self.polling.options();
        let stdout = self.output.is_none();
        let workspace = workspace.reference();
        get_flow(
            &local,
            &workspace,
            &run_id,
            polling,
            self.output_dir,
            stdout,
            self.quiet.quiet,
        )
        .await
    }
}

/// Get a local run's information and metadata, without its output.
///
/// Gets the run's name, description, status, format, durations, sizes,
/// options and metrics, with the platform's field names. It does not wait
/// for the run.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the information of the local run `local-3k9x0q2a` of the workspace in
    `routing`.

      $ fico decision local run information --src ./routing \\
          --run-id local-3k9x0q2a

  - Save the information of the run to `information.json`.

      $ fico decision local run information --workspace-id routing \\
          --run-id local-3k9x0q2a --output information.json
",
)]
pub(crate) struct Information {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    quiet: Quiet,
}

impl Information {
    /// Runs `fico decision local run information`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting the information of run `{run_id}`..."),
        );
        let result = configuration::local()?
            .get_run_information(&workspace.reference(), &run_id)
            .await?;
        commands::json(result)
    }
}

/// Get the input of a local run.
///
/// A JSON input prints as it is. The files of a multi-file input are saved
/// into `--output-dir`, and the command prints `{"ok": true}`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the input of the local run `local-3k9x0q2a` of the workspace in
    `routing`.

      $ fico decision local run input --src ./routing --run-id local-3k9x0q2a

  - Save the input files of a multi-file run into `inputs`.

      $ fico decision local run input --workspace-id routing \\
          --run-id local-3k9x0q2a --output-dir inputs
",
)]
pub(crate) struct Input {
    #[command(flatten)]
    address: Address,
    /// Directory to save the run's input files into, for multi-file input,
    /// by default `<RUN_ID>-input`. Files with the same names are
    /// overwritten.
    #[arg(long, value_name = "DIR")]
    output_dir: Option<PathBuf>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Input {
    /// Runs `fico decision local run input`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let output_dir = self
            .output_dir
            .unwrap_or_else(|| PathBuf::from(format!("{run_id}-input")));
        let params = RunInputGetParams {
            output_dir: Some(output_dir.clone()),
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting the input of run `{run_id}`..."),
        );
        let result = configuration::local()?
            .get_run_input(&workspace.reference(), &run_id, params)
            .await?;
        // The SDK copies a multi-file input, and returns no value then.
        if result.is_none() && output_dir.is_dir() {
            message::success(
                self.quiet.quiet,
                &format!("Saved the input files to `{}`.", output_dir.display()),
            );
        }
        commands::json(result)
    }
}

/// List the local runs of a workspace.
///
/// The newest runs come first, each with its ID, name, description, status
/// and creation time, without its output or metrics. A workspace without
/// runs lists none, as `[]`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the local runs of the workspace in `routing`.

      $ fico decision local run list --src ./routing

  - List the local runs of the workspace in `routing` that failed.

      $ fico decision local run list --src ./routing --status failed
",
)]
pub(crate) struct List {
    #[command(flatten)]
    workspace: LocalWorkspace,
    /// List only the runs with this status.
    #[arg(long, value_name = "STATUS", value_parser = options::run_status())]
    status: Option<RunStatus>,
    #[command(flatten)]
    quiet: Quiet,
}

impl List {
    /// Runs `fico decision local run list`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = RunListParams {
            status: self.status,
        };
        message::in_progress(self.quiet.quiet, "Listing runs...");
        let result = configuration::local()?
            .list_runs(&self.workspace.reference(), params)
            .await?;
        commands::json(result)
    }
}

/// Get the logs of a local run.
///
/// The logs are what the run wrote to stderr so far, printed as JSON, as
/// `{"log": "…"}`. Use `--wait` to wait until the run finishes first, or
/// `--tail` to follow the logs on stderr, line by line, until the run
/// finishes, then print them.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the logs of the local run `local-3k9x0q2a` of the workspace in
    `routing`.

      $ fico decision local run logs --src ./routing --run-id local-3k9x0q2a

  - Wait for the run to finish, then save its logs to `logs.json`.

      $ fico decision local run logs --workspace-id routing \\
          --run-id local-3k9x0q2a --wait --output logs.json

  - Follow the logs of the run on stderr until it finishes.

      $ fico decision local run logs --workspace-id routing \\
          --run-id local-3k9x0q2a --tail
",
)]
pub(crate) struct Logs {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    polling: Polling,
    /// Follow the run's logs on stderr until it finishes, then print them.
    #[arg(long, short = 't')]
    tail: bool,
    #[command(flatten)]
    quiet: Quiet,
}

impl Logs {
    /// Runs `fico decision local run logs`. With `--tail`, it follows the
    /// logs on stderr until the run is final, then prints them all.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let local = configuration::local()?;
        let workspace = workspace.reference();
        let quiet = self.quiet.quiet;
        let mut polling = self.polling.options();
        if self.tail {
            tail(&local, &workspace, &run_id, self.polling.limit(), quiet).await?;
            // The run is final, so its logs are complete.
            polling = None;
        } else {
            let text = match polling {
                Some(_) => format!("Waiting for run `{run_id}` to finish..."),
                None => format!("Getting the logs of run `{run_id}`..."),
            };
            message::in_progress(quiet, &text);
        }
        let params = RunLogsGetParams { polling };
        let result = local.get_run_logs(&workspace, &run_id, params).await?;
        commands::json(result)
    }
}

/// Get the HTML files that show a local run's visuals, and open them.
///
/// A finished run has an HTML file for each Plotly chart and GeoJSON map in
/// its assets, in `<src>/.fico/runs/<run_id>/visuals/`. The command opens
/// each one in the browser, unless `--no-open`, and prints their paths, as
/// a JSON list. A run that has not finished has no visuals yet.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Open the visuals of the local run `local-3k9x0q2a` of the registered
    workspace `routing`.

      $ fico decision local run visuals --workspace-id routing \\
          --run-id local-3k9x0q2a

  - Print the paths of the visuals of the run in `routing`, without opening
    them.

      $ fico decision local run visuals --src ./routing \\
          --run-id local-3k9x0q2a --no-open
",
)]
pub(crate) struct Visuals {
    #[command(flatten)]
    address: Address,
    /// Don't open the visuals in the browser, only print their paths.
    #[arg(long)]
    no_open: bool,
    #[command(flatten)]
    quiet: Quiet,
}

impl Visuals {
    /// Runs `fico decision local run visuals`: `get_run_visuals`, then each
    /// file opened in the browser, unless `--no-open`, then the paths, which
    /// always print, for machines without a browser.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let quiet = self.quiet.quiet;
        message::in_progress(quiet, &format!("Getting the visuals of run `{run_id}`..."));
        let paths = configuration::local()?
            .get_run_visuals(&workspace.reference(), &run_id)
            .await?;
        if paths.is_empty() {
            message::info(quiet, &format!("Run `{run_id}` has no visuals."));
        }
        if !self.no_open {
            for path in &paths {
                if let Err(e) = browser::open(path) {
                    message::warning(
                        quiet,
                        &format!("Could not open `{}` in the browser: {e}.", path.display()),
                    );
                }
            }
        }
        commands::json(paths)
    }
}

/// What `--wait`, `--timeout`, `--tail`, `--logs` and `--output-dir` ask
/// for after a local run starts.
#[derive(Debug, Clone, Default)]
pub(crate) struct FollowUps {
    /// Wait for the run to finish, then get its result.
    pub(crate) polling: Option<PollingOptions>,
    /// Follow the run's logs on stderr until it finishes, with these limits,
    /// before the other follow-ups.
    pub(crate) tail: Option<PollingOptions>,
    /// Wait for the run to finish, then save its logs to this file.
    pub(crate) logs: Option<PathBuf>,
    /// Where `get_run` saves a multi-file output, by default
    /// `<run_id>-output`.
    pub(crate) output_dir: Option<PathBuf>,
}

/// Starts a local run of `workspace` with `params`, with its messages,
/// then does what `follow_ups` asks for: the body of `local run create`
/// `stdout` says whether the result goes to stdout, which drops its
/// assets.
///
/// # Errors
///
/// The SDK's errors of `create_run`, and those of [`follow_ups`].
pub(crate) async fn create_flow(
    local: &Local,
    workspace: &LocalWorkspaceRef,
    params: RunCreateParams,
    follow_ups: FollowUps,
    stdout: bool,
    quiet: bool,
) -> Result<Value> {
    message::in_progress(quiet, "Creating run...");
    let created = local.create_run(workspace, params).await?;
    registered_now(local, workspace, created.workspace_registered, quiet).await;
    message::success(quiet, &format!("Created run `{}`.", created.run_id));
    self::follow_ups(local, workspace, created, follow_ups, stdout, quiet).await
}

/// Does what `follow_ups` asks for once the run `created` has started: with
/// `tail`, follows its logs on stderr until it finishes; with `logs`, waits
/// for the run and saves its logs; with `polling`, waits for the run and
/// returns its result. Without `polling`, returns `created`, the SDK's
/// `{"run_id": …}`.
///
/// # Errors
///
/// The SDK's errors of `follow_run_logs`, `get_run_logs` and `get_run`,
/// such as `Error::Wait` when polling runs out of time, and a failure when
/// the logs can't be written.
pub(crate) async fn follow_ups(
    local: &Local,
    workspace: &LocalWorkspaceRef,
    mut created: RunCreated,
    follow_ups: FollowUps,
    stdout: bool,
    quiet: bool,
) -> Result<Value> {
    // The 💡 line has said whether the run registered its workspace: stdout
    // holds the run's ID alone, as a platform run's.
    created.workspace_registered = false;
    let FollowUps {
        polling,
        tail,
        logs,
        output_dir,
    } = follow_ups;
    let run_id = created.run_id.as_str();
    let tailed = tail.is_some();
    if let Some(limits) = tail {
        self::tail(local, workspace, run_id, limits, quiet).await?;
    }
    if polling.is_none() && logs.is_none() {
        return commands::json(created);
    }
    // After `--tail`, the run is final: there is nothing to wait for, so the
    // later checks run at once instead of after the poller's initial delay.
    let at_once = |p: PollingOptions| PollingOptions {
        initial_delay: 0.0,
        ..p
    };
    let polling = if tailed {
        polling.map(at_once)
    } else {
        polling
    };
    if !tailed {
        message::in_progress(quiet, &format!("Waiting for run `{run_id}` to finish..."));
    }
    if let Some(file) = logs {
        let params = RunLogsGetParams {
            polling: Some(if tailed {
                at_once(polling.clone().unwrap_or_default())
            } else {
                polling.clone().unwrap_or_default()
            }),
        };
        let logs = local.get_run_logs(workspace, run_id, params).await?;
        std::fs::write(&file, logs.log).map_err(|e| {
            Error::Failed(format!(
                "Could not write the logs to `{}`: {e}",
                file.display()
            ))
        })?;
        message::success(quiet, &format!("Saved the logs to `{}`.", file.display()));
    }
    if polling.is_none() {
        return commands::json(created);
    }
    result(local, workspace, run_id, polling, output_dir, stdout, quiet).await
}

/// Follows the logs of the local run `run_id` of `workspace` until it is
/// final, within `limits`, printing each line on stderr as it comes, raw and
/// without a timestamp, which local lines don't have. The lines
/// print even with `quiet`; Ctrl-C stops following.
///
/// # Errors
///
/// The SDK's errors of `follow_run_logs`, such as `Error::Wait` when
/// `--timeout` runs out.
async fn tail(
    local: &Local,
    workspace: &LocalWorkspaceRef,
    run_id: &str,
    limits: PollingOptions,
    quiet: bool,
) -> Result<()> {
    message::in_progress(quiet, &format!("Following the logs of run `{run_id}`..."));
    let params = RunLogsFollowParams { polling: limits };
    local
        .follow_run_logs(workspace, run_id, params, message::log_line)
        .await?;
    Ok(())
}

/// Gets the local run `run_id` of `workspace`, with its message, waiting
/// for it with `polling`: the body of `local run get`. A multi-file output
/// is saved into `output_dir`, by default `<run_id>-output`.
///
/// # Errors
///
/// The SDK's errors of `get_run`, such as `Error::Wait` when polling runs
/// out of time.
pub(crate) async fn get_flow(
    local: &Local,
    workspace: &LocalWorkspaceRef,
    run_id: &str,
    polling: Option<PollingOptions>,
    output_dir: Option<PathBuf>,
    stdout: bool,
    quiet: bool,
) -> Result<Value> {
    let text = match polling {
        Some(_) => format!("Waiting for run `{run_id}` to finish..."),
        None => format!("Getting run `{run_id}`..."),
    };
    message::in_progress(quiet, &text);
    result(local, workspace, run_id, polling, output_dir, stdout, quiet).await
}

/// The result of the local run `run_id`, from `get_run`, without its
/// assets when it goes to `stdout`, and with 🚧 when the run waited
/// for ended failed or canceled.
async fn result(
    local: &Local,
    workspace: &LocalWorkspaceRef,
    run_id: &str,
    polling: Option<PollingOptions>,
    output_dir: Option<PathBuf>,
    stdout: bool,
    quiet: bool,
) -> Result<Value> {
    let waited = polling.is_some();
    let params = RunGetParams {
        polling,
        output_dir: Some(output_dir.unwrap_or_else(|| PathBuf::from(format!("{run_id}-output")))),
    };
    let result = local.get_run(workspace, run_id, params).await?;
    let ended = match result.information.metadata.status {
        RunStatus::Failed => Some("failed"),
        RunStatus::Canceled => Some("canceled"),
        _ => None,
    };
    if let (true, Some(status)) = (waited, ended) {
        message::warning(
            quiet,
            &format!("Run `{run_id}` ended with status `{status}`."),
        );
    }
    trim_assets(commands::json(result)?, stdout, quiet)
}

/// A run's result, without `output.assets` on stdout, with a 💡 line;
/// `--output` saves it all.
fn trim_assets(mut value: Value, stdout: bool, quiet: bool) -> Result<Value> {
    if !stdout {
        return Ok(value);
    }
    let assets = value
        .get_mut("output")
        .and_then(Value::as_object_mut)
        .and_then(|output| output.remove("assets"));
    if assets.is_some() {
        message::info(
            quiet,
            "Removed assets from the output for a cleaner display. Use `--output` to save the \
             full output.",
        );
    }
    Ok(value)
}
