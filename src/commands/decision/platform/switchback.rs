//! `fico decision platform switchback`: the switchback tests of a workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{
    SwitchbackCreateParams, SwitchbackDeleteParams, SwitchbackStopParams, SwitchbackUpdateParams,
};
use fico_sdk::decision::{StopIntent, TestComparisonSingle};
use serde_json::Value;

use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Polling, Profile, Quiet, Workspace, Yes};
use crate::{Error, Result};

/// Create and manage the switchback tests of a workspace.
///
/// A switchback test alternates between a baseline and a candidate
/// environment, unit of time by unit of time, picked at random, to compare
/// their results on live runs. It is created as a draft with its plan of
/// units, then started, and it ends with its last unit or when it is
/// stopped.
#[derive(Subcommand)]
pub(crate) enum Switchback {
    Create(Create),
    Delete(Delete),
    Get(Get),
    List(List),
    Metadata(Metadata),
    Start(Start),
    Stop(Stop),
    Update(Update),
}

impl Switchback {
    /// Runs the `fico decision platform switchback` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Switchback::Create(command) => command.run().await,
            Switchback::Delete(command) => command.run().await,
            Switchback::Get(command) => command.run().await,
            Switchback::List(command) => command.run().await,
            Switchback::Metadata(command) => command.run().await,
            Switchback::Start(command) => command.run().await,
            Switchback::Stop(command) => command.run().await,
            Switchback::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--switchback-id`, which address a switchback test.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the switchback test.
    #[arg(long, env = "FICO_SWITCHBACK_ID", value_name = "SWITCHBACK_ID")]
    switchback_id: String,
}

/// The error of a failed call on the switchback test `switchback_id`, with
/// its own text for a 404.
fn not_found(error: fico_sdk::Error, switchback_id: &str) -> Error {
    commands::not_found(
        error,
        &format!("Switchback `{switchback_id}` was not found."),
    )
}

/// Create a switchback test, as a draft.
///
/// The test's plan has `--units` units of `--unit-duration-minutes` minutes
/// each, and each unit runs the baseline or the candidate environment,
/// picked at random. It is created as a draft, which `fico decision
/// platform switchback start` starts. The plan begins when the test starts,
/// or at `--start`, which does not start the test: start it before then.
/// The test ends with the plan's last unit, or when `fico decision platform
/// switchback stop` stops it.
///
/// Without `--switchback-id`, the ID is generated, and the name defaults to
/// the ID.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create the switchback test `swap` of the workspace `hare`, which alternates
    between `prod` and `staging` every hour for a day.

      $ fico decision platform switchback create --workspace-id hare \\
          --switchback-id swap --baseline-environment-id prod \\
          --candidate-environment-id staging --unit-duration-minutes 60 \\
          --units 24

  - Have its plan begin on November 10 at 9:00 UTC, with 15-minute units for 8
    hours.

      $ fico decision platform switchback create --workspace-id hare \\
          --switchback-id swap --baseline-environment-id prod \\
          --candidate-environment-id staging --unit-duration-minutes 15 \\
          --units 32 --start 2026-11-10T09:00:00Z

  - Name and describe it, and let the platform pick its ID.

      $ fico decision platform switchback create --workspace-id hare \\
          --name \"Swap hourly\" \\
          --description \"Staging against prod, by the hour.\" \\
          --baseline-environment-id prod --candidate-environment-id staging \\
          --unit-duration-minutes 60 --units 24
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The ID that the command creates, so it reads no env var.
    /// ID of the switchback test. Generated when not given.
    #[arg(long, value_name = "SWITCHBACK_ID")]
    switchback_id: Option<String>,
    /// Name of the switchback test. Defaults to its ID.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the switchback test.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    // The environment IDs are fields that the command sets, so they read no
    // env var.
    /// ID of the baseline environment.
    #[arg(long, value_name = "ENVIRONMENT_ID")]
    baseline_environment_id: String,
    /// ID of the candidate environment.
    #[arg(long, value_name = "ENVIRONMENT_ID")]
    candidate_environment_id: String,
    /// How long each unit of the plan lasts, in minutes, from 1 to 10080 (a
    /// week).
    #[arg(long, value_name = "MINUTES")]
    unit_duration_minutes: f64,
    /// Number of units in the plan, from 1 to 1000.
    #[arg(long, value_name = "N")]
    units: u32,
    /// When the plan's first unit begins, in RFC 3339, in the future, e.g.
    /// `2026-11-10T09:00:00Z`. Without it, the plan begins when the test
    /// starts.
    #[arg(long, value_name = "TIME")]
    start: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform switchback create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = SwitchbackCreateParams {
            switchback_id: self.switchback_id,
            name: self.name,
            description: self.description,
            comparison: TestComparisonSingle {
                baseline_environment_id: self.baseline_environment_id,
                candidate_environment_id: self.candidate_environment_id,
            },
            unit_duration_minutes: self.unit_duration_minutes,
            units: self.units,
            start: self.start,
        };
        let switchback = params.switchback_id.clone();
        message::in_progress(self.quiet.quiet, "Creating switchback...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .create_switchback(&self.workspace.workspace_id, params)
            .await
            .map_err(|error| match &switchback {
                Some(switchback) => commands::already_exists(
                    error,
                    &format!("Switchback `{switchback}` already exists."),
                ),
                None => error.into(),
            })?;
        match &result.switchback_id {
            Some(id) => message::success(self.quiet.quiet, &format!("Created switchback `{id}`.")),
            None => message::success(self.quiet.quiet, "Created the switchback."),
        };
        commands::json(result)
    }
}

/// Delete a switchback test.
///
/// Asks for a confirmation first, which `--yes` skips; without a terminal,
/// `--yes` is required. This cannot be undone. The test's runs stay, since
/// they are production runs. The platform deletes the test in the
/// background, canceling it first if it is running, so it can still be
/// read for a short while: `--wait` waits until it is gone.
#[derive(Args)]
#[command(
    args = options::general(),
    mut_arg("wait", |arg| arg.help("Wait until the switchback test is gone")),
    mut_arg("timeout", |arg| arg.help("Wait at most SECONDS for it to be gone. Implies `--wait`")),
    after_long_help = "\
Examples:

  - Delete the switchback test `swap` of the workspace `hare`, after a
    confirmation.

      $ fico decision platform switchback delete --workspace-id hare \\
          --switchback-id swap

  - Delete it without asking for a confirmation, as a script would.

      $ fico decision platform switchback delete --workspace-id hare \\
          --switchback-id swap --yes

  - Delete it, and wait until it is gone, for at most 5 minutes.

      $ fico decision platform switchback delete --workspace-id hare \\
          --switchback-id swap --yes --wait --timeout 300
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
    /// Runs `fico decision platform switchback delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            switchback_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question = format!(
            "Delete switchback `{switchback_id}` of workspace `{workspace}`? This cannot be undone."
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete switchback `{switchback_id}`."),
            );
            return Ok(commands::declined());
        }
        let params = SwitchbackDeleteParams {
            polling: self.polling.options(),
        };
        if params.polling.is_some() {
            message::in_progress(
                self.quiet.quiet,
                &format!("Deleting switchback `{switchback_id}`..."),
            );
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_switchback(&workspace, &switchback_id, params)
            .await
            .map_err(|error| not_found(error, &switchback_id))?;
        message::success(
            self.quiet.quiet,
            &format!("Deleted switchback `{switchback_id}`."),
        );
        Ok(commands::done())
    }
}

/// Get a switchback test, including its runs.
///
/// Gets the test's environments, its plan (which environment runs in each
/// unit), its status, and every run it routed. `fico decision platform
/// switchback metadata` gets its status without the rest.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the switchback test `swap` of the workspace `hare`.

      $ fico decision platform switchback get --workspace-id hare \\
          --switchback-id swap

  - Save it to `swap.json`.

      $ fico decision platform switchback get --workspace-id hare \\
          --switchback-id swap --output swap.json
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
    /// Runs `fico decision platform switchback get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            switchback_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting switchback `{switchback_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .get_switchback(&workspace.workspace_id, &switchback_id)
            .await
            .map_err(|error| not_found(error, &switchback_id))?;
        commands::json(result)
    }
}

/// List the switchback tests of a workspace.
///
/// Lists every switchback test of the workspace, as a JSON array, without
/// their runs: `fico decision platform switchback get` gets a test with its
/// runs.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the switchback tests of the workspace `hare`.

      $ fico decision platform switchback list --workspace-id hare

  - List them with the profile `prod`, and save them to `switchbacks.json`.

      $ fico decision platform switchback list --workspace-id hare \\
          --profile prod --output switchbacks.json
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
    /// Runs `fico decision platform switchback list`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(self.quiet.quiet, "Listing switchbacks...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .list_switchbacks(&self.workspace.workspace_id)
            .await?;
        commands::json(result)
    }
}

/// Get the metadata of a switchback test, without its runs.
///
/// Gets the test's ID, name, description, workspace, status and timestamps,
/// such as to check whether it has ended. `fico decision platform
/// switchback get` gets the whole test, with its plan and its runs.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the metadata of the switchback test `swap` of the workspace `hare`.

      $ fico decision platform switchback metadata --workspace-id hare \\
          --switchback-id swap

  - Get it without the progress message, for a script.

      $ fico decision platform switchback metadata --workspace-id hare \\
          --switchback-id swap --quiet
",
)]
pub(crate) struct Metadata {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Metadata {
    /// Runs `fico decision platform switchback metadata`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            switchback_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting the metadata of switchback `{switchback_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .get_switchback_metadata(&workspace.workspace_id, &switchback_id)
            .await
            .map_err(|error| not_found(error, &switchback_id))?;
        commands::json(result)
    }
}

/// Start a switchback test.
///
/// Starts a draft made by `fico decision platform switchback create`;
/// starting a test that already started does nothing. Its plan begins now,
/// or at the `--start` the test was created with. It ends with the plan's
/// last unit, or when `fico decision platform switchback stop` stops it.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Start the switchback test `swap` of the workspace `hare`.

      $ fico decision platform switchback start --workspace-id hare \\
          --switchback-id swap

  - Start it with the profile `prod`.

      $ fico decision platform switchback start --workspace-id hare \\
          --switchback-id swap --profile prod
",
)]
pub(crate) struct Start {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Start {
    /// Runs `fico decision platform switchback start`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            switchback_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Starting switchback `{switchback_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        platform
            .start_switchback(&workspace.workspace_id, &switchback_id)
            .await
            .map_err(|error| not_found(error, &switchback_id))?;
        message::success(
            self.quiet.quiet,
            &format!("Started switchback `{switchback_id}`."),
        );
        Ok(commands::done())
    }
}

/// Stop a switchback test.
///
/// Stops a started switchback test before the end of its plan, and marks
/// it as completed or as canceled. A draft, which never started, can't be
/// stopped: `fico decision platform switchback delete` deletes it. The
/// platform stops the test in the background: `--wait` waits until it has
/// stopped.
#[derive(Args)]
#[command(
    args = options::general(),
    mut_arg("wait", |arg| arg.help("Wait until the switchback test has stopped")),
    mut_arg("timeout", |arg| arg.help("Wait at most SECONDS for it to stop. Implies `--wait`")),
    after_long_help = "\
Examples:

  - Stop the switchback test `swap` of the workspace `hare`, and mark it as
    completed.

      $ fico decision platform switchback stop --workspace-id hare \\
          --switchback-id swap --intent complete

  - Stop it, and mark it as canceled.

      $ fico decision platform switchback stop --workspace-id hare \\
          --switchback-id swap --intent cancel

  - Stop it, and wait until it has stopped, for at most 5 minutes.

      $ fico decision platform switchback stop --workspace-id hare \\
          --switchback-id swap --intent complete --wait --timeout 300
",
)]
pub(crate) struct Stop {
    #[command(flatten)]
    address: Address,
    /// How to mark the stopped test: as completed (`complete`) or as
    /// canceled (`cancel`).
    #[arg(long, value_name = "INTENT", value_parser = options::stop_intent())]
    intent: StopIntent,
    #[command(flatten)]
    polling: Polling,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Stop {
    /// Runs `fico decision platform switchback stop`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            switchback_id,
        } = self.address;
        let params = SwitchbackStopParams {
            intent: self.intent,
            polling: self.polling.options(),
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Stopping switchback `{switchback_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        platform
            .stop_switchback(&workspace.workspace_id, &switchback_id, params)
            .await
            .map_err(|error| not_found(error, &switchback_id))?;
        message::success(
            self.quiet.quiet,
            &format!("Stopped switchback `{switchback_id}`."),
        );
        Ok(commands::done())
    }
}

/// Update a switchback test.
///
/// Changes the test's name, its description, or both: give at least one.
/// What is not given stays as it is. The result has the test's ID, name,
/// description and timestamps only.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the switchback test `swap` of the workspace `hare`.

      $ fico decision platform switchback update --workspace-id hare \\
          --switchback-id swap --name \"Swap hourly\"

  - Change its description.

      $ fico decision platform switchback update --workspace-id hare \\
          --switchback-id swap \\
          --description \"Staging against prod, by the hour.\"

  - Change both, and save the result to `swap.json`.

      $ fico decision platform switchback update --workspace-id hare \\
          --switchback-id swap --name \"Swap hourly\" \\
          --description \"Staging against prod, by the hour.\" --output swap.json
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the switchback test.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// New description of the switchback test.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform switchback update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            switchback_id,
        } = self.address;
        let params = SwitchbackUpdateParams {
            name: self.name,
            description: self.description,
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating switchback `{switchback_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .update_switchback(&workspace.workspace_id, &switchback_id, params)
            .await
            .map_err(|error| not_found(error, &switchback_id))?;
        message::success(
            self.quiet.quiet,
            &format!("Updated switchback `{switchback_id}`."),
        );
        commands::json(result)
    }
}
