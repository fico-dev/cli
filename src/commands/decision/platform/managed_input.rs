//! `fico decision platform managed-input`: the managed inputs of a
//! workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::ContentFormat;
use fico_sdk::decision::platform::{ManagedInputCreateParams, ManagedInputUpdateParams};
use serde_json::Value;

use crate::Result;
use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Quiet, Workspace, Yes};

/// Create and manage the managed inputs of a workspace.
///
/// A managed input is a stored input that runs and experiments can use
/// again. Managed inputs organize the test cases and datasets of a
/// workspace.
#[derive(Subcommand)]
pub(crate) enum ManagedInput {
    Create(Create),
    Delete(Delete),
    Get(Get),
    List(List),
    Update(Update),
}

impl ManagedInput {
    /// Runs the `fico decision platform managed-input` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            ManagedInput::Create(command) => command.run().await,
            ManagedInput::Delete(command) => command.run().await,
            ManagedInput::Get(command) => command.run().await,
            ManagedInput::List(command) => command.run().await,
            ManagedInput::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--managed-input-id`, which address a managed
/// input.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the managed input.
    #[arg(
        long,
        short = 'm',
        env = "FICO_MANAGED_INPUT_ID",
        value_name = "MANAGED_INPUT_ID"
    )]
    managed_input_id: String,
}

/// Create a managed input from an upload or from a run's input.
///
/// Give exactly one source: `--upload-id`, for data uploaded with `fico
/// decision platform upload create` and `fico decision platform data
/// upload`, or `--run-id`, for the input of a run. Without
/// `--managed-input-id`, the managed input gets a generated ID, and without
/// `--name`, its ID as its name.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create the managed input `monday` of the workspace `hare` from the input of
    the run `burrow-123`.

      $ fico decision platform managed-input create --workspace-id hare \\
          --managed-input-id monday --run-id burrow-123

  - Create a managed input named \"Monday orders\" from the upload `upload-123`.

      $ fico decision platform managed-input create --workspace-id hare \\
          --upload-id upload-123 --name \"Monday orders\" \\
          --description \"The orders of a Monday\"

  - Create the managed input `monday-files` from the multi-file upload
    `upload-456`.

      $ fico decision platform managed-input create --workspace-id hare \\
          --managed-input-id monday-files --upload-id upload-456 \\
          --content-format multi-file
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The ID that the command creates, so it reads no env var.
    /// ID of the managed input. Generated when not given.
    #[arg(long, short = 'm', value_name = "MANAGED_INPUT_ID")]
    managed_input_id: Option<String>,
    /// Name of the managed input. Defaults to its ID.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the managed input.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// ID of the upload whose data becomes the managed input, from `fico
    /// decision platform upload create`.
    #[arg(long, short = 'u', value_name = "UPLOAD_ID")]
    upload_id: Option<String>,
    // The run whose input it stores: a source, so no env var.
    /// ID of the run whose input becomes the managed input.
    #[arg(long, short = 'r', value_name = "RUN_ID")]
    run_id: Option<String>,
    /// Content format of the managed input, for its input and its output.
    /// Defaults to `json`. With `--run-id`, it must match the run's input.
    #[arg(long, short = 'c', value_name = "FORMAT", value_parser = options::content_format())]
    content_format: Option<ContentFormat>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform managed-input create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = ManagedInputCreateParams {
            managed_input_id: self.managed_input_id,
            name: self.name,
            description: self.description,
            upload_id: self.upload_id,
            run_id: self.run_id,
            content_format: self.content_format,
        };
        message::in_progress(self.quiet.quiet, "Creating managed input...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .create_managed_input(&self.workspace.workspace_id, params)
            .await?;
        message::success(
            self.quiet.quiet,
            &format!("Created managed input `{}`.", result.managed_input_id),
        );
        commands::json(result)
    }
}

/// Delete a managed input.
///
/// This cannot be undone. The command asks for a confirmation first, which
/// `--yes` skips; without a terminal, `--yes` is required.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the managed input `monday` of the workspace `hare`, after a
    confirmation.

      $ fico decision platform managed-input delete --workspace-id hare \\
          --managed-input-id monday

  - Delete it without asking for confirmation.

      $ fico decision platform managed-input delete --workspace-id hare \\
          --managed-input-id monday --yes
",
)]
pub(crate) struct Delete {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl Delete {
    /// Runs `fico decision platform managed-input delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            managed_input_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question = format!(
            "Delete managed input `{managed_input_id}` of workspace `{workspace}`? This cannot be undone."
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!(
                    "Did not delete managed input `{managed_input_id}` of workspace `{workspace}`."
                ),
            );
            return Ok(commands::declined());
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_managed_input(&workspace, &managed_input_id)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Managed input `{managed_input_id}` of workspace `{workspace}` was not \
                         found."
                    ),
                )
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Deleted managed input `{managed_input_id}`."),
        );
        Ok(commands::done())
    }
}

/// Get a managed input.
///
/// Gets the name, the description, the format and the source of a managed
/// input: its upload or its run.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the managed input `monday` of the workspace `hare`.

      $ fico decision platform managed-input get --workspace-id hare \\
          --managed-input-id monday

  - Get it and save it to `monday.json`.

      $ fico decision platform managed-input get --workspace-id hare \\
          --managed-input-id monday --output monday.json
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
    /// Runs `fico decision platform managed-input get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            managed_input_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting managed input `{managed_input_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .get_managed_input(&workspace, &managed_input_id)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Managed input `{managed_input_id}` of workspace `{workspace}` was not \
                         found."
                    ),
                )
            })?;
        commands::json(result)
    }
}

/// List the managed inputs of a workspace.
///
/// Lists every managed input of the workspace as an array.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the managed inputs of the workspace `hare`.

      $ fico decision platform managed-input list --workspace-id hare

  - List them with the profile `staging`, and save them to
    `managed-inputs.json`.

      $ fico decision platform managed-input list --workspace-id hare \\
          --profile staging --output managed-inputs.json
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
    /// Runs `fico decision platform managed-input list`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(self.quiet.quiet, "Listing managed inputs...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .list_managed_inputs(&self.workspace.workspace_id)
            .await?;
        commands::json(result)
    }
}

/// Update a managed input.
///
/// Changes the name or the description of a managed input, and keeps the
/// rest. Give at least one of them.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the managed input `monday` of the workspace `hare`.

      $ fico decision platform managed-input update --workspace-id hare \\
          --managed-input-id monday --name \"Monday orders\"

  - Change its name and its description at once.

      $ fico decision platform managed-input update --workspace-id hare \\
          --managed-input-id monday --name \"Monday orders\" \\
          --description \"The orders of a Monday in October\"
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the managed input.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// New description of the managed input.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform managed-input update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            managed_input_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let params = ManagedInputUpdateParams {
            name: self.name,
            description: self.description,
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating managed input `{managed_input_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .update_managed_input(&workspace, &managed_input_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Managed input `{managed_input_id}` of workspace `{workspace}` was not \
                         found."
                    ),
                )
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Updated managed input `{managed_input_id}`."),
        );
        commands::json(result)
    }
}
