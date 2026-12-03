//! `fico decision platform run`: the runs of a workspace.

use std::collections::BTreeMap;
use std::path::PathBuf;

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{
    Platform, RunCloneParams, RunCompareParams, RunCreateParams, RunDeleteParams, RunGetParams,
    RunInputGetParams, RunListParams, RunLogsFollowParams, RunLogsGetParams, RunTrackParams,
};
use fico_sdk::decision::{
    ContentFormat, Format, PollingOptions, RunConfiguration, RunCreated, RunStatus, RunType,
    RunTypeConfiguration, TrackedRun, TrackedRunStatus,
};
use serde_json::Value;

use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Polling, Profile, Queuing, Quiet, RunInput, Workspace, Yes};
use crate::{Error, Result};

/// Create and manage runs on the FICO platform.
///
/// A run executes a workspace's decision model on an input and produces an
/// output.
#[derive(Subcommand)]
pub(crate) enum Run {
    Cancel(Cancel),
    Clone(Clone),
    Compare(Compare),
    Create(Create),
    Delete(Delete),
    Get(Get),
    Information(Information),
    Input(Input),
    List(List),
    Logs(Logs),
    Track(Track),
}

impl Run {
    /// Runs the `fico decision platform run` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Run::Cancel(command) => command.run().await,
            Run::Clone(command) => command.run().await,
            Run::Compare(command) => command.run().await,
            Run::Create(command) => command.run().await,
            Run::Delete(command) => command.run().await,
            Run::Get(command) => command.run().await,
            Run::Information(command) => command.run().await,
            Run::Input(command) => command.run().await,
            Run::List(command) => command.run().await,
            Run::Logs(command) => command.run().await,
            Run::Track(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--run-id`, which address a run.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the run.
    #[arg(long, short = 'r', env = "FICO_RUN_ID", value_name = "RUN_ID")]
    run_id: String,
}

/// The options of a new run: its input, environment, name, description,
/// options and configuration.
#[derive(Debug, Args)]
pub(crate) struct NewRun {
    /// Input: a JSON file, a tar.gz or a directory of files. Without it, a
    /// JSON input is read from stdin when stdin is not a terminal.
    #[arg(long, short = 'i', value_name = "FILE_OR_DIR")]
    input: Option<PathBuf>,
    // Sources and fields that the command sets, so no env var.
    /// ID of the managed input.
    #[arg(long, short = 'm', value_name = "MANAGED_INPUT_ID")]
    managed_input_id: Option<String>,
    /// ID of an upload, from `fico decision platform upload create`.
    #[arg(long, short = 'u', value_name = "UPLOAD_ID")]
    upload_id: Option<String>,
    /// ID of the environment. `default` is the workspace's default
    /// environment.
    #[arg(long, short = 'e', value_name = "ENVIRONMENT_ID")]
    environment_id: Option<String>,
    /// Name of the run.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the run.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Option (parameter) of the decision model, as `KEY=VALUE`. Repeat it
    /// for each one, or separate them with commas, as `a=1,b=2`.
    #[arg(long, short = 'k', value_name = "KEY=VALUE", value_delimiter = ',')]
    options: Vec<String>,
    /// Execution class to run on, i.e. the machine size.
    #[arg(long, short = 'x', value_name = "CLASS")]
    execution_class: Option<String>,
    /// Content format of the input and output.
    #[arg(long, short = 'c', value_name = "FORMAT", value_parser = options::content_format())]
    content_format: Option<ContentFormat>,
    /// ID of the secrets collection.
    #[arg(long, value_name = "SECRETS_ID")]
    secrets_id: Option<String>,
    /// ID of the integration to run on, such as a Databricks workspace.
    /// The execution class becomes `integration`, so `--execution-class`
    /// must be `integration` or not given.
    #[arg(long, value_name = "INTEGRATION_ID")]
    integration_id: Option<String>,
    #[command(flatten)]
    queuing: Queuing,
    /// Kind of run. An ensemble run needs `--ensemble-id`.
    #[arg(long, value_name = "TYPE", value_parser = options::run_type())]
    run_type: Option<RunType>,
    /// ID of the ensemble definition.
    #[arg(long, value_name = "ENSEMBLE_ID")]
    ensemble_id: Option<String>,
}

/// The parts of a new run that the SDK's create and clone params share.
struct NewRunParams {
    input: RunInput,
    managed_input_id: Option<String>,
    upload_id: Option<String>,
    environment_id: Option<String>,
    name: Option<String>,
    description: Option<String>,
    options: BTreeMap<String, String>,
    configuration: Option<RunConfiguration>,
}

impl NewRun {
    /// The parts of the SDK's params: the input, where stdin is left alone
    /// when `--managed-input-id` or `--upload-id` gives it, and the
    /// configuration, when any of its options is given.
    fn params(self) -> Result<NewRunParams> {
        let other_input = self.managed_input_id.is_some() || self.upload_id.is_some();
        let input = options::run_input(self.input, other_input)?;
        let run_type = (self.run_type.is_some() || self.ensemble_id.is_some()).then_some(
            RunTypeConfiguration {
                run_type: self.run_type,
                definition_id: self.ensemble_id,
                reference_id: None,
            },
        );
        let configuration = RunConfiguration {
            execution_class: self.execution_class,
            format: self.content_format.map(Format::from),
            run_type,
            secrets_collection_id: self.secrets_id,
            queuing: self.queuing.options(),
            integration_id: self.integration_id,
        };
        Ok(NewRunParams {
            input,
            managed_input_id: self.managed_input_id,
            upload_id: self.upload_id,
            environment_id: self.environment_id,
            name: self.name,
            description: self.description,
            options: options::map("options", &self.options)?,
            configuration: (configuration != RunConfiguration::default()).then_some(configuration),
        })
    }
}

/// Cancel a queued or running run.
///
/// Stops the run on the platform, without asking for confirmation. The run
/// stays, with the status `canceled`. A run that already finished can't be
/// canceled: the platform rejects the request.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Cancel the run `burrow-123` of the workspace `hare`.

      $ fico decision platform run cancel --workspace-id hare \\
          --run-id burrow-123

  - Cancel the run `burrow-123` of the workspace `hare`, with the profile
    `staging`.

      $ fico decision platform run cancel --workspace-id hare \\
          --run-id burrow-123 --profile staging
",
)]
pub(crate) struct Cancel {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Cancel {
    /// Runs `fico decision platform run cancel`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let workspace = workspace.workspace_id;
        message::in_progress(self.quiet.quiet, &format!("Canceling run `{run_id}`..."));
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .cancel_run(&workspace, &run_id)
            .await
            .map_err(|error| {
                let text = format!("Run `{run_id}` of workspace `{workspace}` was not found.");
                commands::not_found(error, &text)
            })?;
        message::success(self.quiet.quiet, &format!("Canceled run `{run_id}`."));
        Ok(commands::done())
    }
}

/// Start a run with the input and configuration of an existing run.
///
/// The new run gets the cloned run's input, environment, name, description,
/// options and configuration, unless an option replaces them: `--input`, the
/// JSON on stdin, `--managed-input-id` or `--upload-id` for the input, and
/// `--environment-id`, `--name`, `--description`, `--options`,
/// `--execution-class`, `--content-format`, `--secrets-id`,
/// `--integration-id`, `--queuing`, `--no-queuing`, `--priority`,
/// `--run-type` and `--ensemble-id` for the rest. Each configuration field is replaced on its own, so `--priority`
/// keeps the cloned run's queuing setting. The new run records the ID of the
/// run it clones.
///
/// As with `fico decision platform run create`, the command prints the new
/// run's ID and returns while the run goes on. With `--tail`, it first
/// follows the run's logs on stderr, as `[<timestamp>] <line>`, even with
/// `--quiet`, until the run finishes. With `--logs`, it waits for the run and
/// saves its logs to a file. With `--wait`, it waits for the run and prints
/// its result instead of the ID, as `fico decision platform run get` does: a
/// multi-file output is saved into `--output-dir`, and a run that fails or is
/// canceled still prints its result, with a warning, and exits 0. `--timeout`
/// limits each wait.
#[derive(Args)]
#[command(
    args = [options::debug()],
    after_long_help = "\
Examples:

  - Clone the run `burrow-123` of the workspace `hare`, as it is.

      $ fico decision platform run clone --workspace-id hare --run-id burrow-123

  - Clone it with another option.

      $ fico decision platform run clone --workspace-id hare \\
          --run-id burrow-123 --options solve.duration=10s

  - Clone it on a new input, then wait at most 10 minutes for its result.

      $ fico decision platform run clone --workspace-id hare \\
          --run-id burrow-123 --input input.json --wait --timeout 600

  - Clone it on the JSON on stdin.

      $ cat input.json | fico decision platform run clone --workspace-id hare \\
          --run-id burrow-123

  - Clone it and follow its logs until it finishes.

      $ fico decision platform run clone --workspace-id hare \\
          --run-id burrow-123 --tail

  - Clone it, wait for it, and save its logs to `logs.txt`.

      $ fico decision platform run clone --workspace-id hare \\
          --run-id burrow-123 --logs logs.txt
",
)]
pub(crate) struct Clone {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    new: NewRun,
    #[command(flatten)]
    follow_ups: FollowUps,
    // The general `--output`, declared here to know whether it is given;
    // `main.rs` still writes the file.
    /// Write the JSON result to FILE instead of stdout, with the run's
    /// assets, which stdout leaves out.
    #[arg(long, short = 'o', value_name = "FILE")]
    output: Option<PathBuf>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Clone {
    /// Runs `fico decision platform run clone`: `clone_run`, with its
    /// messages, then the follow-ups of `run create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let workspace = workspace.workspace_id;
        let quiet = self.quiet.quiet;
        // Unlike `create`, no input is fine: the clone gets the cloned run's.
        let new = self.new.params()?;
        let params = RunCloneParams {
            input: new.input.input,
            input_file: new.input.input_file,
            input_dir: new.input.input_dir,
            managed_input_id: new.managed_input_id,
            upload_id: new.upload_id,
            environment_id: new.environment_id,
            name: new.name,
            description: new.description,
            options: new.options,
            configuration: new.configuration,
        };
        message::in_progress(quiet, &format!("Cloning run `{run_id}`..."));
        let platform = configuration::platform(&self.profile, quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, quiet).await?;
        let created = platform
            .clone_run(&workspace, &run_id, params)
            .await
            .map_err(|error| match failed_run(&error) {
                Some(id) if id == run_id => {
                    let text = format!("Run `{run_id}` of workspace `{workspace}` was not found.");
                    commands::not_found(error, &text)
                }
                _ => Error::Sdk(error),
            })?;
        message::success(
            quiet,
            &format!("Cloned run `{}` from run `{run_id}`.", created.run_id),
        );
        let stdout = self.output.is_none();
        follow_ups(
            &platform,
            &workspace,
            created,
            self.follow_ups,
            stdout,
            quiet,
        )
        .await
    }
}

/// Compare runs field by field.
///
/// Compares the runs' information, metadata, metrics and options. Each field
/// has the value of every run, by run ID, and whether the values differ. The
/// comparison prints as JSON on stdout, and as tables on stderr, one per
/// section, with the fields that differ highlighted; `--quiet` drops the
/// tables. Give `--run-id` once per run, or once with the IDs separated by
/// commas, from 1 to 20 runs, each one once.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Compare the runs `burrow-1` and `burrow-2` of the workspace `hare`.

      $ fico decision platform run compare --workspace-id hare \\
          --run-id burrow-1 --run-id burrow-2

  - Compare three runs, and save the comparison to `comparison.json`.

      $ fico decision platform run compare --workspace-id hare \\
          --run-id burrow-1,burrow-2,burrow-3 --output comparison.json

  - Compare two runs and print only the JSON.

      $ fico decision platform run compare --workspace-id hare \\
          --run-id burrow-1 --run-id burrow-2 --quiet
",
)]
pub(crate) struct Compare {
    #[command(flatten)]
    workspace: Workspace,
    // Repeated once per run, so no env var.
    /// ID of a run to compare. Repeat it for each one, or separate them with
    /// commas, as `burrow-1,burrow-2`.
    #[arg(
        long,
        short = 'r',
        value_name = "RUN_ID",
        required = true,
        value_delimiter = ','
    )]
    run_id: Vec<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Compare {
    /// Runs `fico decision platform run compare`: the comparison on stdout,
    /// and its tables on stderr.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        let params = RunCompareParams {
            run_ids: self.run_id,
        };
        message::in_progress(self.quiet.quiet, "Comparing runs...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .compare_runs(&workspace, params)
            .await
            .map_err(|error| match failed_run(&error) {
                Some(run_id) => {
                    let text = format!("Run `{run_id}` of workspace `{workspace}` was not found.");
                    commands::not_found(error, &text)
                }
                None => Error::Sdk(error),
            })?;
        message::comparison_tables(self.quiet.quiet, &result);
        commands::json(result)
    }
}

/// The ID of the run whose request failed with a 404, from the segment after
/// `runs` in the request's URL (`…/runs/<id>/metadata`).
fn failed_run(error: &fico_sdk::Error) -> Option<String> {
    let fico_sdk::Error::Status {
        status: 404, url, ..
    } = error
    else {
        return None;
    };
    let url = url::Url::parse(url).ok()?;
    let mut segments = url.path_segments()?;
    segments.find(|segment| *segment == "runs")?;
    let id = segments.next().filter(|id| !id.is_empty())?;
    Some(
        percent_encoding::percent_decode_str(id)
            .decode_utf8_lossy()
            .into_owned(),
    )
}

/// Start a run.
///
/// Starts a run of the workspace on an input: `--input`, a JSON file, a
/// tar.gz or a directory of files; `--managed-input-id`; `--upload-id`, for
/// data uploaded with `fico decision platform data upload`; or else the JSON
/// on stdin. Without `--environment-id`, the run uses the workspace's default
/// environment.
///
/// The command prints the run's ID and returns while the run goes on. With
/// `--tail`, it first follows the run's logs on stderr, as `[<timestamp>]
/// <line>`, even with `--quiet`, until the run finishes. With `--logs`, it
/// waits for the run and saves its logs to a file. With `--wait`, it waits
/// for the run and prints its result instead of the ID, as `fico decision
/// platform run get` does: a multi-file output is saved into `--output-dir`,
/// and a run that fails or is canceled still prints its result, with a
/// warning, and exits 0. `--timeout` limits each wait.
#[derive(Args)]
#[command(
    args = [options::debug()],
    after_long_help = "\
Examples:

  - Start a run of the workspace `hare` on `input.json`.

      $ fico decision platform run create --workspace-id hare --input input.json

  - Start a run on the files in `inputs`, in the multi-file content format.

      $ fico decision platform run create --workspace-id hare --input inputs \\
          --content-format multi-file

  - Start a run on the JSON on stdin.

      $ cat input.json | fico decision platform run create --workspace-id hare

  - Start a run on the managed input `monday-orders`.

      $ fico decision platform run create --workspace-id hare \\
          --managed-input-id monday-orders

  - Start a run, then wait at most 10 minutes for its result.

      $ fico decision platform run create --workspace-id hare \\
          --input input.json --wait --timeout 600

  - Start a run and follow its logs until it finishes.

      $ fico decision platform run create --workspace-id hare \\
          --input input.json --tail

  - Start a run, wait for it, and save its logs to `logs.txt`.

      $ fico decision platform run create --workspace-id hare \\
          --input input.json --logs logs.txt

  - Start a run with the option `solve.duration`.

      $ fico decision platform run create --workspace-id hare \\
          --input input.json --options solve.duration=10s

  - Start a run on the integration `databricks-prod`.

      $ fico decision platform run create --workspace-id hare \\
          --input input.json --integration-id databricks-prod

  - Start a run with two options, separated by a comma.

      $ fico decision platform run create --workspace-id hare \\
          --input input.json --options solve.duration=10s,solve.iterations=50
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    #[command(flatten)]
    new: NewRun,
    #[command(flatten)]
    follow_ups: FollowUps,
    // The general `--output`, declared here to know whether it is given;
    // `main.rs` still writes the file.
    /// Write the JSON result to FILE instead of stdout, with the run's
    /// assets, which stdout leaves out.
    #[arg(long, short = 'o', value_name = "FILE")]
    output: Option<PathBuf>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform run create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let new = self.new.params()?;
        let params = RunCreateParams {
            input: new.input.input,
            input_file: new.input.input_file,
            input_dir: new.input.input_dir,
            managed_input_id: new.managed_input_id,
            upload_id: new.upload_id,
            environment_id: new.environment_id,
            name: new.name,
            description: new.description,
            options: new.options,
            configuration: new.configuration,
        };
        let workspace = self.workspace.workspace_id;
        let quiet = self.quiet.quiet;
        message::in_progress(quiet, "Creating run...");
        let platform = configuration::platform(&self.profile, quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, quiet).await?;
        let created = create(&platform, &workspace, params, quiet).await?;
        let stdout = self.output.is_none();
        follow_ups(
            &platform,
            &workspace,
            created,
            self.follow_ups,
            stdout,
            quiet,
        )
        .await
    }
}

/// Starts a run of `workspace` with `params`, with its ✅ line: the create
/// step of `run create`, after its ⏳ line, which `decision init` runs too.
///
/// # Errors
///
/// The SDK's errors of `create_run`.
pub(crate) async fn create(
    platform: &Platform,
    workspace: &str,
    params: RunCreateParams,
    quiet: bool,
) -> Result<RunCreated> {
    let created = platform.create_run(workspace, params).await?;
    message::success(quiet, &format!("Created run `{}`.", created.run_id));
    Ok(created)
}

/// Delete a run.
///
/// Deletes the run from the platform. This cannot be undone. In a terminal,
/// the command asks for confirmation first. Without a terminal, it needs
/// `--yes`, and fails without it. The platform deletes an ensemble run and
/// its child runs in the background: `--wait` waits until the run is gone.
#[derive(Args)]
#[command(
    args = options::general(),
    mut_arg("wait", |arg| arg.help("Wait until the run is gone")),
    mut_arg("timeout", |arg| arg.help("Wait at most SECONDS for it to be gone. Implies `--wait`")),
    after_long_help = "\
Examples:

  - Delete the run `burrow-123` of the workspace `hare`, after confirming in
    the terminal.

      $ fico decision platform run delete --workspace-id hare \\
          --run-id burrow-123

  - Delete the run `burrow-123` of the workspace `hare` without asking for
    confirmation.

      $ fico decision platform run delete --workspace-id hare \\
          --run-id burrow-123 --yes

  - Delete the run `burrow-123` without asking, and wait at most 5 minutes
    until it is gone.

      $ fico decision platform run delete --workspace-id hare \\
          --run-id burrow-123 --yes --wait --timeout 300
",
)]
pub(crate) struct Delete {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    polling: Polling,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl Delete {
    /// Runs `fico decision platform run delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let workspace = workspace.workspace_id;
        let question =
            format!("Delete run `{run_id}` of workspace `{workspace}`? This cannot be undone.");
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete run `{run_id}` of workspace `{workspace}`."),
            );
            return Ok(commands::declined());
        }
        let params = RunDeleteParams {
            polling: self.polling.options(),
        };
        if params.polling.is_some() {
            message::in_progress(self.quiet.quiet, &format!("Deleting run `{run_id}`..."));
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_run(&workspace, &run_id, params)
            .await
            .map_err(|error| {
                let text = format!("Run `{run_id}` of workspace `{workspace}` was not found.");
                commands::not_found(error, &text)
            })?;
        message::success(self.quiet.quiet, &format!("Deleted run `{run_id}`."));
        Ok(commands::done())
    }
}

/// Get a run, including its output.
///
/// Gets the status, metadata and output of a run. Use `--wait` to wait
/// until the run finishes. JSON output comes back in the result; multi-file
/// output is downloaded into `--output-dir`.
///
/// On stdout, the output's assets are left out, for a cleaner display;
/// `--output` saves the full result. With `--wait`, a run that fails or is
/// canceled still prints its result, with a warning, and the command exits
/// 0: the result's status says how the run ended.
#[derive(Args)]
#[command(
    args = [options::debug()],
    after_long_help = "\
Examples:

  - Get the run `burrow-123` of the workspace `hare`.

      $ fico decision platform run get --workspace-id hare --run-id burrow-123

  - Wait for the run to finish, then save the result to `result.json`.

      $ fico decision platform run get --workspace-id hare --run-id burrow-123 \\
          --wait --output result.json

  - Wait at most 10 minutes for the run to finish.

      $ fico decision platform run get --workspace-id hare --run-id burrow-123 \\
          --timeout 600

  - Get a run with multi-file output, and download the files into `solution`.

      $ fico decision platform run get --workspace-id hare --run-id burrow-123 \\
          --output-dir solution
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
    /// Directory to download multi-file output into, by default
    /// `<RUN_ID>-output`. It is created only when the run succeeded with
    /// multi-file output. Files with the same names are overwritten.
    #[arg(long, value_name = "DIR")]
    output_dir: Option<PathBuf>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Get {
    /// Runs `fico decision platform run get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let workspace = workspace.workspace_id;
        let polling = self.polling.options();
        let quiet = self.quiet.quiet;
        match polling {
            Some(_) => {
                message::in_progress(quiet, &format!("Waiting for run `{run_id}` to finish..."))
            }
            None => message::in_progress(quiet, &format!("Getting run `{run_id}`...")),
        }
        let platform = configuration::platform(&self.profile, quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, quiet).await?;
        let stdout = self.output.is_none();
        let output_dir = self.output_dir;
        result(
            &platform, &workspace, &run_id, polling, output_dir, stdout, quiet,
        )
        .await
    }
}

/// Get a run's information and metadata, without its output.
///
/// Gets the run's name, description and metadata: its status, timing,
/// environment, build, format, sizes and options. It downloads no output, so
/// it is the quick way to check on a run; `fico decision platform run get`
/// gets the output too.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the information of the run `burrow-123` of the workspace `hare`.

      $ fico decision platform run information --workspace-id hare \\
          --run-id burrow-123

  - Save the information of the run to `information.json`.

      $ fico decision platform run information --workspace-id hare \\
          --run-id burrow-123 --output information.json
",
)]
pub(crate) struct Information {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Information {
    /// Runs `fico decision platform run information`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let workspace = workspace.workspace_id;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting the information of run `{run_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .get_run_information(&workspace, &run_id)
            .await
            .map_err(|error| {
                let text = format!("Run `{run_id}` of workspace `{workspace}` was not found.");
                commands::not_found(error, &text)
            })?;
        commands::json(result)
    }
}

/// Get the input of a run.
///
/// JSON input is the result, however large. Multi-file input is downloaded
/// into `--output-dir` instead, and the result is `{"ok": true}`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the input of the run `burrow-123` of the workspace `hare`.

      $ fico decision platform run input --workspace-id hare --run-id burrow-123

  - Save the JSON input of the run to `input.json`.

      $ fico decision platform run input --workspace-id hare \\
          --run-id burrow-123 --output input.json

  - Download the multi-file input of the run into `inputs`.

      $ fico decision platform run input --workspace-id hare \\
          --run-id burrow-123 --output-dir inputs
",
)]
pub(crate) struct Input {
    #[command(flatten)]
    address: Address,
    /// Directory to download multi-file input into, by default
    /// `<RUN_ID>-input`. It is created only for multi-file input. Files with
    /// the same names are overwritten.
    #[arg(long, value_name = "DIR")]
    output_dir: Option<PathBuf>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Input {
    /// Runs `fico decision platform run input`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let workspace = workspace.workspace_id;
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
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .get_run_input(&workspace, &run_id, params)
            .await
            .map_err(|error| {
                let text = format!("Run `{run_id}` of workspace `{workspace}` was not found.");
                commands::not_found(error, &text)
            })?;
        match result {
            Some(input) => commands::json(input),
            // Multi-file input, which the SDK unpacked into the directory.
            None => {
                message::success(
                    self.quiet.quiet,
                    &format!("Saved the input to `{}`.", output_dir.display()),
                );
                Ok(commands::done())
            }
        }
    }
}

/// List the runs of a workspace.
///
/// Lists the runs, newest first, through every page of the platform's list.
/// `--status` keeps only the runs with that status, and `--limit` stops at
/// that many runs. The list leaves out the runs of experiments (acceptance,
/// scenario and similar tests), the runs that shadow tests make on their
/// candidates and the child runs of ensemble runs; `--include-experiment-runs`,
/// `--include-shadow-runs` and `--include-ensemble-runs` add them. `--start-time`
/// and `--end-time` limit the list to a time range of creation.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the runs of the workspace `hare`.

      $ fico decision platform run list --workspace-id hare

  - List the runs of the workspace `hare` that failed.

      $ fico decision platform run list --workspace-id hare --status failed

  - List the 10 newest runs of the workspace `hare`.

      $ fico decision platform run list --workspace-id hare --limit 10

  - List the runs of the workspace `hare` created in October 2026.

      $ fico decision platform run list --workspace-id hare \\
          --start-time 2026-10-01T00:00:00Z --end-time 2026-11-01T00:00:00Z

  - List the runs of the workspace `hare`, with the runs of its experiments.

      $ fico decision platform run list --workspace-id hare \\
          --include-experiment-runs
",
)]
pub(crate) struct List {
    #[command(flatten)]
    workspace: Workspace,
    /// List only the runs with this status.
    #[arg(long, value_name = "STATUS", value_parser = options::run_status())]
    status: Option<RunStatus>,
    /// Most items to list, at least 1. No limit by default.
    #[arg(long, value_name = "N")]
    limit: Option<u32>,
    /// List only the runs created at or after this time, in RFC 3339, e.g.
    /// `2026-10-01T00:00:00Z`. Defaults to a year before `--end-time`.
    #[arg(long, value_name = "TIME")]
    start_time: Option<String>,
    /// List only the runs created before this time, in RFC 3339. Defaults to
    /// now.
    #[arg(long, value_name = "TIME")]
    end_time: Option<String>,
    /// List the runs of experiments too, such as the runs of an acceptance or
    /// scenario test.
    #[arg(long)]
    include_experiment_runs: bool,
    /// List the runs that a shadow test made on its candidates too.
    #[arg(long)]
    include_shadow_runs: bool,
    /// List the child runs of ensemble runs too.
    #[arg(long)]
    include_ensemble_runs: bool,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl List {
    /// Runs `fico decision platform run list`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = RunListParams {
            status: self.status,
            limit: self.limit,
            start_time: self.start_time,
            end_time: self.end_time,
            include_experiment_runs: self.include_experiment_runs.then_some(true),
            include_shadow_runs: self.include_shadow_runs.then_some(true),
            include_ensemble_runs: self.include_ensemble_runs.then_some(true),
        };
        let workspace = self.workspace.workspace_id;
        message::in_progress(self.quiet.quiet, "Listing runs...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .list_runs(&workspace, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
            })?;
        commands::json(result)
    }
}

/// Get the logs of a run.
///
/// Gets what the run wrote to stderr, as `{"log": …}`. The platform has the
/// logs once the run finishes, so the command fails for a queued or running
/// run: use `--wait` to wait for it to finish first, or `--tail` to follow
/// the logs as the run writes them.
///
/// With `--tail`, each line is printed on stderr as it arrives, as
/// `[<timestamp>] <line>`, even with `--quiet`, until the run finishes;
/// then the logs are printed on stdout as without it. `--timeout` limits how
/// long the command follows or waits.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the logs of the run `burrow-123` of the workspace `hare`.

      $ fico decision platform run logs --workspace-id hare --run-id burrow-123

  - Wait for the run to finish, then get its logs.

      $ fico decision platform run logs --workspace-id hare \\
          --run-id burrow-123 --wait

  - Wait at most 10 minutes for the run to finish, then save its logs to
    `logs.json`.

      $ fico decision platform run logs --workspace-id hare \\
          --run-id burrow-123 --timeout 600 --output logs.json

  - Follow the logs of the run as it writes them, then get them all.

      $ fico decision platform run logs --workspace-id hare \\
          --run-id burrow-123 --tail

  - Follow the logs of the run for at most 10 minutes.

      $ fico decision platform run logs --workspace-id hare \\
          --run-id burrow-123 --tail --timeout 600
",
)]
pub(crate) struct Logs {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    polling: Polling,
    /// Follow the logs on stderr until the run finishes, then get them.
    #[arg(long, short = 't')]
    tail: bool,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Logs {
    /// Runs `fico decision platform run logs`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address { workspace, run_id } = self.address;
        let workspace = workspace.workspace_id;
        let polling = self.polling.options();
        // Once the logs were followed, the run has finished: get them at once.
        let params = RunLogsGetParams {
            polling: polling.clone().filter(|_| !self.tail),
        };
        let waits = params.polling.is_some();
        let tails = self.tail;
        match waits {
            true => message::in_progress(
                self.quiet.quiet,
                &format!("Waiting for run `{run_id}` to finish..."),
            ),
            false => message::in_progress(
                self.quiet.quiet,
                &format!("Getting the logs of run `{run_id}`..."),
            ),
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        if self.tail {
            tail(&platform, &workspace, &run_id, polling).await?;
        }
        let result = platform
            .get_run_logs(&workspace, &run_id, params)
            .await
            .map_err(|error| match &error {
                // The platform has no logs until the run finishes. After
                // `--tail` it has finished, so the hint would not apply.
                fico_sdk::Error::Status { status: 400, .. } if !waits && !tails => Error::Described {
                    text: format!(
                        "Run `{run_id}` has no logs until it finishes. Use `--wait` to wait for \
                         it, or `--tail` to follow its logs."
                    ),
                    error,
                },
                _ => {
                    let text = format!("Run `{run_id}` of workspace `{workspace}` was not found.");
                    commands::not_found(error, &text)
                }
            })?;
        commands::json(result)
    }
}

/// Record a run that ran outside the platform.
///
/// Records a run in the workspace, with the input, output, logs, metrics and
/// assets that you give, so that it shows up next to the platform's runs. It
/// prints the new run's ID. `--status` says how the run ended, and `--error`
/// is its error message, only for a run that failed. The input is
/// `--input`, a JSON file, a tar.gz or a directory of files, or else the JSON
/// on stdin. The output is `--run-output`, a JSON file or a directory of
/// files, and `--logs` is a text file to read the logs from. `--metrics` and
/// `--assets` are JSON, inline or as `@FILE`. Without `--environment-id`,
/// the run is recorded in the `latest` environment; `default` records it in
/// the workspace's default environment.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Record a run of the workspace `hare` that succeeded outside the platform.

      $ fico decision platform run track --workspace-id hare \\
          --status succeeded --input input.json --run-output output.json

  - Record it with its metrics, read from `metrics.json`.

      $ fico decision platform run track --workspace-id hare \\
          --status succeeded --input input.json --run-output output.json \\
          --metrics @metrics.json

  - Record a run that failed, with its error message, logs and duration in
    milliseconds.

      $ fico decision platform run track --workspace-id hare --status failed \\
          --input input.json --logs logs.txt \\
          --error 'Solver ran out of memory' --duration 5021

  - Record a run with the files in `inputs` and `outputs`, in the multi-file
    content format.

      $ fico decision platform run track --workspace-id hare \\
          --status succeeded --input inputs --run-output outputs \\
          --content-format multi-file

  - Record a run on the JSON on stdin.

      $ cat input.json | fico decision platform run track --workspace-id hare \\
          --status succeeded --run-output output.json
",
)]
pub(crate) struct Track {
    #[command(flatten)]
    workspace: Workspace,
    /// How the run ended.
    #[arg(long, value_name = "STATUS", value_parser = options::tracked_run_status())]
    status: TrackedRunStatus,
    /// Input: a JSON file, a tar.gz or a directory of files. Without it, a
    /// JSON input is read from stdin when stdin is not a terminal.
    #[arg(long, short = 'i', value_name = "FILE_OR_DIR")]
    input: Option<PathBuf>,
    /// Output of the run: a JSON file, or a directory of files.
    #[arg(long, value_name = "FILE_OR_DIR")]
    run_output: Option<PathBuf>,
    /// File with the logs of the run.
    #[arg(long, short = 'l', value_name = "FILE")]
    logs: Option<PathBuf>,
    /// Metrics of the run: a JSON object, or `@FILE`.
    #[arg(long, value_name = "JSON")]
    metrics: Option<String>,
    /// Assets of the run: a JSON object or array, or `@FILE`.
    /// Repeatable.
    #[arg(long, value_name = "JSON")]
    assets: Vec<String>,
    /// How long the run took, in milliseconds.
    #[arg(long, value_name = "MILLISECONDS")]
    duration: Option<u64>,
    /// Error message of a run that failed.
    #[arg(long, value_name = "MESSAGE")]
    error: Option<String>,
    /// Name of the run.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the run.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    // The environment to record it in: a field, so no env var.
    /// ID of the environment to record the run in. Defaults to `latest`.
    /// `default` is the workspace's default environment, or the platform's
    /// `devint`, which needs no push, when the workspace has none.
    #[arg(long, short = 'e', value_name = "ENVIRONMENT_ID")]
    environment_id: Option<String>,
    /// Content format of the input and output.
    #[arg(long, short = 'c', value_name = "FORMAT", value_parser = options::content_format())]
    content_format: Option<ContentFormat>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Track {
    /// Runs `fico decision platform run track`.
    pub(crate) async fn run(self) -> Result<Value> {
        let input = options::run_input(self.input, false)?;
        let (output_file, output_dir_path) = match self.run_output {
            Some(path) if path.is_dir() => (None, Some(path)),
            path => (path, None),
        };
        let assets = options::json_list("assets", &self.assets)?;
        let tracked_run = TrackedRun {
            status: self.status,
            input: input.input,
            input_file: input.input_file,
            input_dir_path: input.input_dir,
            output: None,
            output_file,
            output_dir_path,
            duration: self.duration,
            error: self.error,
            logs: None,
            logs_file: self.logs,
            name: self.name,
            description: self.description,
            metrics: options::json("metrics", self.metrics.as_deref())?,
            assets: (!assets.is_empty()).then_some(assets),
        };
        let params = RunTrackParams {
            tracked_run,
            environment_id: self.environment_id,
            content_format: self.content_format,
        };
        let workspace = self.workspace.workspace_id;
        message::in_progress(self.quiet.quiet, "Tracking run...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .track_run(&workspace, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Tracked run `{}`.", result.run_id),
        );
        commands::json(result)
    }
}

/// What `--tail`, `--logs`, `--wait`, `--timeout` and `--output-dir` ask
/// for once a run has started.
#[derive(Debug, Args)]
pub(crate) struct FollowUps {
    #[command(flatten)]
    polling: Polling,
    /// Follow the run's logs on stderr until it finishes.
    #[arg(long, short = 't')]
    tail: bool,
    /// Wait for the run to finish, then save its logs to FILE, created or
    /// overwritten.
    #[arg(long, short = 'l', value_name = "FILE")]
    logs: Option<PathBuf>,
    /// Directory to download multi-file output into, by default
    /// `<RUN_ID>-output`. It is created only when the run succeeded with
    /// multi-file output. Files with the same names are overwritten. Used
    /// with `--wait`.
    #[arg(long, value_name = "DIR")]
    output_dir: Option<PathBuf>,
}

/// Does what `follow_ups` asks for once the run `created` of `workspace`
/// has started, in order: follows its logs with `--tail`; waits for it and
/// saves its logs with `--logs`; and waits for it and returns its result
/// with `--wait`. Without `--wait`, returns `created`, the SDK's
/// `{"run_id": …}`. `stdout` says whether the result goes to stdout, which
/// drops its assets. Each wait has `--timeout` as its limit.
///
/// # Errors
///
/// The SDK's errors of `follow_run_logs`, `get_run_logs` and `get_run`,
/// such as `Error::Wait` when a wait runs out of time, and a failure when
/// the logs can't be written.
async fn follow_ups(
    platform: &Platform,
    workspace: &str,
    created: RunCreated,
    follow_ups: FollowUps,
    stdout: bool,
    quiet: bool,
) -> Result<Value> {
    let FollowUps {
        polling,
        tail: tails,
        logs,
        output_dir,
    } = follow_ups;
    let polling = polling.options();
    let run_id = created.run_id.as_str();
    if tails {
        tail(platform, workspace, run_id, polling.clone()).await?;
    }
    if logs.is_none() && polling.is_none() {
        return commands::json(created);
    }
    message::in_progress(quiet, &format!("Waiting for run `{run_id}` to finish..."));
    if let Some(file) = logs {
        let params = RunLogsGetParams {
            polling: Some(polling.clone().unwrap_or_default()),
        };
        let logs = platform.get_run_logs(workspace, run_id, params).await?;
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
    result(
        platform, workspace, run_id, polling, output_dir, stdout, quiet,
    )
    .await
}

/// The run `run_id` of `workspace`, from `get_run`, waiting for it with
/// `polling`: the body of `run get`, after its ⏳ line, which `decision init`
/// runs too. A multi-file output is saved into `output_dir`, by default
/// `<run_id>-output`, with ✅; a run waited for that ended failed or canceled
/// warns 🚧 and is still the result; and stdout gets it without its
/// assets.
///
/// # Errors
///
/// The SDK's errors of `get_run`, such as `Error::Wait` when polling runs
/// out of time, and "Run `<id>` of workspace `<ws>` was not found." for a
/// 404.
pub(crate) async fn result(
    platform: &Platform,
    workspace: &str,
    run_id: &str,
    polling: Option<PollingOptions>,
    output_dir: Option<PathBuf>,
    stdout: bool,
    quiet: bool,
) -> Result<Value> {
    let output_dir = output_dir.unwrap_or_else(|| PathBuf::from(format!("{run_id}-output")));
    let waits = polling.is_some();
    let params = RunGetParams {
        polling,
        output_dir: Some(output_dir.clone()),
    };
    let result = platform
        .get_run(workspace, run_id, params)
        .await
        .map_err(|error| {
            let text = format!("Run `{run_id}` of workspace `{workspace}` was not found.");
            commands::not_found(error, &text)
        })?;
    let status = result.information.metadata.status;
    // The SDK leaves `output` out once it has unpacked the files.
    if status == RunStatus::Succeeded && result.output.is_none() {
        message::success(
            quiet,
            &format!("Saved the output to `{}`.", output_dir.display()),
        );
    }
    // A run that ended badly is still a result.
    match status {
        RunStatus::Failed if waits => message::warning(
            quiet,
            &format!("Run `{run_id}` ended with status `failed`."),
        ),
        RunStatus::Canceled if waits => message::warning(
            quiet,
            &format!("Run `{run_id}` ended with status `canceled`."),
        ),
        _ => {}
    }
    trim_assets(commands::json(result)?, stdout, quiet)
}

/// Follows the logs of the run `run_id` of `workspace` until it finishes,
/// printing each line on stderr as it arrives, raw, even with `--quiet`, with `polling`'s maximum duration as the limit: `--tail`.
///
/// # Errors
///
/// The SDK's errors of `follow_run_logs`, such as `Error::Wait` when
/// following runs out of time, and "Run `<id>` of workspace `<ws>` was not
/// found." for a 404.
async fn tail(
    platform: &Platform,
    workspace: &str,
    run_id: &str,
    polling: Option<PollingOptions>,
) -> Result<()> {
    let params = RunLogsFollowParams {
        polling: polling.unwrap_or_default(),
    };
    platform
        .follow_run_logs(workspace, run_id, params, |entry| {
            message::log(Some(&entry.timestamp), &entry.log);
        })
        .await
        .map_err(|error| {
            let text = format!("Run `{run_id}` of workspace `{workspace}` was not found.");
            commands::not_found(error, &text)
        })?;
    Ok(())
}

/// A run's result, without `output.assets` on stdout, with a 💡 line;
/// `--output` saves it all. Empty assets stay.
fn trim_assets(mut value: Value, stdout: bool, quiet: bool) -> Result<Value> {
    if !stdout {
        return Ok(value);
    }
    let Some(output) = value.get_mut("output").and_then(Value::as_object_mut) else {
        return Ok(value);
    };
    let empty = match output.get("assets") {
        None | Some(Value::Null) => true,
        Some(Value::Array(assets)) => assets.is_empty(),
        Some(Value::Object(assets)) => assets.is_empty(),
        Some(_) => false,
    };
    if !empty {
        output.remove("assets");
        message::info(
            quiet,
            "Removed assets from the output for a cleaner display. Use `--output` to save the \
             full output.",
        );
    }
    Ok(value)
}
