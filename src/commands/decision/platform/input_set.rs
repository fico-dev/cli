//! `fico decision platform input-set`: the input sets of a workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{
    InputSetCreateParams, InputSetDeleteParams, InputSetUpdateParams,
};
use serde_json::Value;

use crate::Result;
use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Polling, Profile, Quiet, Workspace, Yes};

/// Create and manage the input sets of a workspace.
///
/// An input set is a collection of inputs, from runs or managed inputs, that
/// several experiments can use again. It tests different configurations of a
/// decision model on the same inputs, for a consistent comparison.
#[derive(Subcommand)]
pub(crate) enum InputSet {
    Create(Create),
    Delete(Delete),
    Get(Get),
    List(List),
    Update(Update),
}

impl InputSet {
    /// Runs the `fico decision platform input-set` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            InputSet::Create(command) => command.run().await,
            InputSet::Delete(command) => command.run().await,
            InputSet::Get(command) => command.run().await,
            InputSet::List(command) => command.run().await,
            InputSet::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--input-set-id`, which address an input set.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the input set.
    #[arg(long, env = "FICO_INPUT_SET_ID", value_name = "INPUT_SET_ID")]
    input_set_id: String,
}

/// Create an input set: a named group of inputs for experiments.
///
/// The inputs come from one source: the runs in `--run-ids`, the managed
/// inputs in `--inputs`, or the runs of the environment `--environment-id`
/// between `--start-time` and `--end-time`. Without `--input-set-id`, the
/// input set gets a generated ID, and without `--name`, its ID as its name.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create the input set `week` of the workspace `hare` from the inputs of two
    runs.

      $ fico decision platform input-set create --workspace-id hare \\
          --input-set-id week --run-ids burrow-1 --run-ids burrow-2

  - Create the input set `mondays` from the managed inputs `monday-1` and
    `monday-2`, named \"Mondays\".

      $ fico decision platform input-set create --workspace-id hare \\
          --input-set-id mondays --name Mondays \\
          --inputs '[{\"id\": \"monday-1\"}, {\"id\": \"monday-2\"}]'

  - Create the input set `october` from the runs of the environment `production`
    in October 2026.

      $ fico decision platform input-set create --workspace-id hare \\
          --input-set-id october --environment-id production \\
          --start-time 2026-10-01T00:00:00Z --end-time 2026-11-01T00:00:00Z
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The ID that the command creates, so it reads no env var.
    /// ID of the input set. Generated when not given.
    #[arg(long, value_name = "INPUT_SET_ID")]
    input_set_id: Option<String>,
    /// Name of the input set. Defaults to its ID.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the input set.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Run whose input joins the input set. Repeat it for each run, up to 20.
    #[arg(long, value_name = "RUN_ID")]
    run_ids: Vec<String>,
    /// Managed inputs of the input set: a JSON object with the `id` of one,
    /// and optionally its `name` and `description`, or an array of them,
    /// inline or `@FILE`. Repeat it to add more.
    #[arg(long, value_name = "JSON")]
    inputs: Vec<String>,
    // The environment whose runs it takes: a source, so no env var.
    /// ID of the environment whose runs between `--start-time` and
    /// `--end-time` make up the input set. `default` is the workspace's
    /// default environment, or `latest` when the workspace has none.
    #[arg(long, short = 'e', value_name = "ENVIRONMENT_ID")]
    environment_id: Option<String>,
    /// Start of the time range of the environment's runs, in RFC 3339, e.g.
    /// `2026-10-01T00:00:00Z`. Defaults to a day before `--end-time`.
    #[arg(long, value_name = "TIME")]
    start_time: Option<String>,
    /// End of the time range of the environment's runs, in RFC 3339.
    /// Defaults to now.
    #[arg(long, value_name = "TIME")]
    end_time: Option<String>,
    /// Most inputs the input set holds, up to 1000. Without it, or with 0,
    /// the platform's maximum.
    #[arg(long, value_name = "N")]
    maximum_runs: Option<u32>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform input-set create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let inputs = (!self.inputs.is_empty())
            .then(|| options::json_list("inputs", &self.inputs))
            .transpose()?;
        let params = InputSetCreateParams {
            input_set_id: self.input_set_id,
            name: self.name,
            description: self.description,
            environment_id: self.environment_id,
            start_time: self.start_time,
            end_time: self.end_time,
            maximum_runs: self.maximum_runs,
            run_ids: (!self.run_ids.is_empty()).then_some(self.run_ids),
            inputs,
        };
        message::in_progress(self.quiet.quiet, "Creating input set...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .create_input_set(&self.workspace.workspace_id, params)
            .await?;
        message::success(
            self.quiet.quiet,
            &format!("Created input set `{}`.", result.input_set_id),
        );
        commands::json(result)
    }
}

/// Delete an input set.
///
/// This cannot be undone. The command asks for a confirmation first, which
/// `--yes` skips; without a terminal, `--yes` is required.
///
/// The platform deletes the input set in the background, and not at all
/// while an experiment uses it, without an error. `--wait` waits until it is
/// gone, so give it a `--timeout`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the input set `week` of the workspace `hare`, after a confirmation.

      $ fico decision platform input-set delete --workspace-id hare \\
          --input-set-id week

  - Delete it without asking for confirmation, and wait up to 60 seconds until
    it is gone.

      $ fico decision platform input-set delete --workspace-id hare \\
          --input-set-id week --yes --timeout 60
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
    /// Runs `fico decision platform input-set delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            input_set_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question = format!(
            "Delete input set `{input_set_id}` of workspace `{workspace}`? This cannot be undone."
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete input set `{input_set_id}` of workspace `{workspace}`."),
            );
            return Ok(commands::declined());
        }
        let params = InputSetDeleteParams {
            polling: self.polling.options(),
        };
        if params.polling.is_some() {
            message::in_progress(
                self.quiet.quiet,
                &format!("Waiting for input set `{input_set_id}` to be deleted..."),
            );
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_input_set(&workspace, &input_set_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Input set `{input_set_id}` of workspace `{workspace}` was not found."
                    ),
                )
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Deleted input set `{input_set_id}`."),
        );
        Ok(commands::done())
    }
}

/// Get an input set.
///
/// Gets the name, the description and the inputs of an input set: the IDs
/// of its runs, or its managed inputs.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the input set `week` of the workspace `hare`.

      $ fico decision platform input-set get --workspace-id hare \\
          --input-set-id week

  - Get it and save it to `week.json`.

      $ fico decision platform input-set get --workspace-id hare \\
          --input-set-id week --output week.json
",
)]
pub(crate) struct Get {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Get {
    /// Runs `fico decision platform input-set get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            input_set_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting input set `{input_set_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .get_input_set(&workspace, &input_set_id)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Input set `{input_set_id}` of workspace `{workspace}` was not found."
                    ),
                )
            })?;
        commands::json(result)
    }
}

/// List the input sets of a workspace.
///
/// Lists every input set of the workspace, with its inputs, as an array.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the input sets of the workspace `hare`.

      $ fico decision platform input-set list --workspace-id hare

  - List them with the profile `staging`, and save them to `input-sets.json`.

      $ fico decision platform input-set list --workspace-id hare \\
          --profile staging --output input-sets.json
",
)]
pub(crate) struct List {
    #[command(flatten)]
    workspace: Workspace,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl List {
    /// Runs `fico decision platform input-set list`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(self.quiet.quiet, "Listing input sets...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .list_input_sets(&self.workspace.workspace_id)
            .await?;
        commands::json(result)
    }
}

/// Update an input set.
///
/// Changes the name, the description or the managed inputs of an input set,
/// and keeps the rest. Give at least one of them. `--inputs` replaces all of
/// the managed inputs, so list every one to keep; `--inputs '[]'` removes
/// them all.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the input set `week` of the workspace `hare`.

      $ fico decision platform input-set update --workspace-id hare \\
          --input-set-id week --name \"Last week\"

  - Replace its managed inputs with the ones in `inputs.json`, and describe it.

      $ fico decision platform input-set update --workspace-id hare \\
          --input-set-id week --inputs @inputs.json \\
          --description \"The orders of last week\"
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the input set.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// New description of the input set.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Managed inputs that replace the input set's ones: a JSON object with
    /// the `id` of one, and optionally its `name` and `description`, or an
    /// array of them, inline or `@FILE`. Repeat it to add more.
    #[arg(long, value_name = "JSON")]
    inputs: Vec<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform input-set update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            input_set_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        // Given, even as `[]`, it replaces the inputs; absent, it keeps them.
        let inputs = (!self.inputs.is_empty())
            .then(|| options::json_list("inputs", &self.inputs))
            .transpose()?;
        let params = InputSetUpdateParams {
            name: self.name,
            description: self.description,
            inputs,
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating input set `{input_set_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .update_input_set(&workspace, &input_set_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Input set `{input_set_id}` of workspace `{workspace}` was not found."
                    ),
                )
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Updated input set `{input_set_id}`."),
        );
        commands::json(result)
    }
}
