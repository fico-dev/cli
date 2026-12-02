//! `fico decision platform shadow`: the shadow tests of a workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{
    ShadowCreateParams, ShadowDeleteParams, ShadowStopParams, ShadowUpdateParams,
};
use fico_sdk::decision::{StartEvents, StopIntent, TerminationEvents};
use serde_json::Value;

use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Polling, Profile, Quiet, Workspace, Yes};
use crate::{Error, Result};

/// Create and manage the shadow tests of a workspace.
///
/// A shadow test runs candidate environments next to a baseline
/// environment, on the same inputs as the baseline's runs, to compare their
/// results without affecting the runs the baseline returns. It is created
/// as a draft, then started, and it ends after a number of runs, at a time,
/// or when it is stopped.
#[derive(Subcommand)]
pub(crate) enum Shadow {
    Create(Create),
    Delete(Delete),
    Get(Get),
    List(List),
    Metadata(Metadata),
    Start(Start),
    Stop(Stop),
    Update(Update),
}

impl Shadow {
    /// Runs the `fico decision platform shadow` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Shadow::Create(command) => command.run().await,
            Shadow::Delete(command) => command.run().await,
            Shadow::Get(command) => command.run().await,
            Shadow::List(command) => command.run().await,
            Shadow::Metadata(command) => command.run().await,
            Shadow::Start(command) => command.run().await,
            Shadow::Stop(command) => command.run().await,
            Shadow::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--shadow-id`, which address a shadow test.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the shadow test.
    #[arg(long, env = "FICO_SHADOW_ID", value_name = "SHADOW_ID")]
    shadow_id: String,
}

/// The error of a failed call on the shadow test `shadow_id`, with its own
/// text for a 404.
fn not_found(error: fico_sdk::Error, shadow_id: &str) -> Error {
    commands::not_found(error, &format!("Shadow `{shadow_id}` was not found."))
}

/// Create a shadow test, as a draft.
///
/// The test compares each baseline environment of `--comparisons` with its
/// candidate environments: once it is started, each run of a baseline
/// environment also runs on its candidate environments, with the same
/// input. It is created as a draft, which `fico decision platform shadow
/// start` starts. It ends after `--termination-maximum-runs` runs of its
/// baseline environments, at `--termination-time`, or when `fico decision
/// platform shadow stop` stops it, whichever comes first.
///
/// Each value of `--comparisons` is a JSON object, or an array of them,
/// inline or `@FILE`, such as `{"baseline_instance_id": "prod",
/// "candidate_instance_ids": ["staging"]}`. A baseline environment can be in
/// only one comparison. Without `--shadow-id`, the ID is generated, and the
/// name defaults to the ID.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create the shadow test `mirror` of the workspace `hare`, which compares
    `staging` with `prod` for 100 runs of `prod`.

      $ fico decision platform shadow create --workspace-id hare \\
          --shadow-id mirror \\
          --comparisons '{\"baseline_instance_id\": \"prod\",
            \"candidate_instance_ids\": [\"staging\"]}' \\
          --termination-maximum-runs 100

  - Read the comparisons from `comparisons.json`, and end the test on December
    1, unless it reaches 300 runs before.

      $ fico decision platform shadow create --workspace-id hare \\
          --comparisons @comparisons.json --termination-maximum-runs 300 \\
          --termination-time 2026-12-01T00:00:00Z

  - Name and describe the test, and have it begin comparing runs on November 10
    at 9:00 UTC, once started.

      $ fico decision platform shadow create --workspace-id hare \\
          --shadow-id mirror --name \"Mirror prod\" \\
          --description \"Staging against prod.\" \\
          --comparisons @comparisons.json --termination-maximum-runs 100 \\
          --start-time 2026-11-10T09:00:00Z
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The ID that the command creates, so it reads no env var.
    /// ID of the shadow test. Generated when not given.
    #[arg(long, value_name = "SHADOW_ID")]
    shadow_id: Option<String>,
    /// Name of the shadow test. Defaults to its ID.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the shadow test.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Environments to compare: a JSON object `{"baseline_instance_id": …,
    /// "candidate_instance_ids": […]}`, or an array of them, inline or
    /// `@FILE`. Repeat it to add more.
    #[arg(long, value_name = "JSON", required = true)]
    comparisons: Vec<String>,
    /// Most runs of the baseline environments before the test ends, from 1
    /// to 300.
    #[arg(long, value_name = "N")]
    termination_maximum_runs: u32,
    /// When the test ends, if it has not ended before, in RFC 3339, e.g.
    /// `2026-12-01T00:00:00Z`.
    #[arg(long, value_name = "TIME")]
    termination_time: Option<String>,
    /// When the test begins comparing runs, once started, in RFC 3339, e.g.
    /// `2026-11-10T09:00:00Z`. Without it, it begins when it is started.
    #[arg(long, value_name = "TIME")]
    start_time: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform shadow create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = ShadowCreateParams {
            shadow_id: self.shadow_id,
            name: self.name,
            description: self.description,
            comparisons: options::json_list("comparisons", &self.comparisons)?,
            termination_events: TerminationEvents {
                maximum_runs: self.termination_maximum_runs,
                time: self.termination_time,
            },
            start_events: self.start_time.map(|time| StartEvents { time: Some(time) }),
        };
        let shadow = params.shadow_id.clone();
        message::in_progress(self.quiet.quiet, "Creating shadow...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .create_shadow(&self.workspace.workspace_id, params)
            .await
            .map_err(|error| match &shadow {
                Some(shadow) => {
                    commands::already_exists(error, &format!("Shadow `{shadow}` already exists."))
                }
                None => error.into(),
            })?;
        match &result.shadow_id {
            Some(id) => message::success(self.quiet.quiet, &format!("Created shadow `{id}`.")),
            None => message::success(self.quiet.quiet, "Created the shadow."),
        };
        commands::json(result)
    }
}

/// Delete a shadow test.
///
/// Asks for a confirmation first, which `--yes` skips; without a terminal,
/// `--yes` is required. This cannot be undone. The platform deletes the
/// test in the background, so it can still be read for a short while:
/// `--wait` waits until it is gone.
#[derive(Args)]
#[command(
    args = options::general(),
    mut_arg("wait", |arg| arg.help("Wait until the shadow test is gone")),
    mut_arg("timeout", |arg| arg.help("Wait at most SECONDS for it to be gone. Implies `--wait`")),
    after_long_help = "\
Examples:

  - Delete the shadow test `mirror` of the workspace `hare`, after a
    confirmation.

      $ fico decision platform shadow delete --workspace-id hare \\
          --shadow-id mirror

  - Delete it without asking for a confirmation, as a script would.

      $ fico decision platform shadow delete --workspace-id hare \\
          --shadow-id mirror --yes

  - Delete it, and wait until it is gone, for at most 5 minutes.

      $ fico decision platform shadow delete --workspace-id hare \\
          --shadow-id mirror --yes --wait --timeout 300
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
    /// Runs `fico decision platform shadow delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            shadow_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question = format!(
            "Delete shadow `{shadow_id}` of workspace `{workspace}`? This cannot be undone."
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete shadow `{shadow_id}`."),
            );
            return Ok(commands::declined());
        }
        let params = ShadowDeleteParams {
            polling: self.polling.options(),
        };
        if params.polling.is_some() {
            message::in_progress(
                self.quiet.quiet,
                &format!("Deleting shadow `{shadow_id}`..."),
            );
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_shadow(&workspace, &shadow_id, params)
            .await
            .map_err(|error| not_found(error, &shadow_id))?;
        message::success(self.quiet.quiet, &format!("Deleted shadow `{shadow_id}`."));
        Ok(commands::done())
    }
}

/// Get a shadow test, including its runs.
///
/// Gets the test's comparisons, start and termination events, status, the
/// distributions of its runs' metrics, and every run it made. `fico
/// decision platform shadow metadata` gets its status without the rest.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the shadow test `mirror` of the workspace `hare`.

      $ fico decision platform shadow get --workspace-id hare --shadow-id mirror

  - Save it to `mirror.json`.

      $ fico decision platform shadow get --workspace-id hare \\
          --shadow-id mirror --output mirror.json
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
    /// Runs `fico decision platform shadow get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            shadow_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting shadow `{shadow_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .get_shadow(&workspace.workspace_id, &shadow_id)
            .await
            .map_err(|error| not_found(error, &shadow_id))?;
        commands::json(result)
    }
}

/// List the shadow tests of a workspace.
///
/// Lists every shadow test of the workspace, as a JSON array, without their
/// runs: `fico decision platform shadow get` gets a test with its runs.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the shadow tests of the workspace `hare`.

      $ fico decision platform shadow list --workspace-id hare

  - List them with the profile `prod`, and save them to `shadows.json`.

      $ fico decision platform shadow list --workspace-id hare --profile prod \\
          --output shadows.json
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
    /// Runs `fico decision platform shadow list`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(self.quiet.quiet, "Listing shadows...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform.list_shadows(&self.workspace.workspace_id).await?;
        commands::json(result)
    }
}

/// Get the metadata of a shadow test, without its runs.
///
/// Gets the test's ID, name, description, workspace, status and timestamps,
/// such as to check whether it has ended. `fico decision platform shadow
/// get` gets the whole test, with its runs.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the metadata of the shadow test `mirror` of the workspace `hare`.

      $ fico decision platform shadow metadata --workspace-id hare \\
          --shadow-id mirror

  - Get it without the progress message, for a script.

      $ fico decision platform shadow metadata --workspace-id hare \\
          --shadow-id mirror --quiet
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
    /// Runs `fico decision platform shadow metadata`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            shadow_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting the metadata of shadow `{shadow_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .get_shadow_metadata(&workspace.workspace_id, &shadow_id)
            .await
            .map_err(|error| not_found(error, &shadow_id))?;
        commands::json(result)
    }
}

/// Start a shadow test.
///
/// Starts a draft made by `fico decision platform shadow create`; starting
/// a test that already started does nothing. Once started, it ends after
/// its maximum runs, at its termination time, or when `fico decision
/// platform shadow stop` stops it.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Start the shadow test `mirror` of the workspace `hare`.

      $ fico decision platform shadow start --workspace-id hare \\
          --shadow-id mirror

  - Start it with the profile `prod`.

      $ fico decision platform shadow start --workspace-id hare \\
          --shadow-id mirror --profile prod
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
    /// Runs `fico decision platform shadow start`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            shadow_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Starting shadow `{shadow_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        platform
            .start_shadow(&workspace.workspace_id, &shadow_id)
            .await
            .map_err(|error| not_found(error, &shadow_id))?;
        message::success(self.quiet.quiet, &format!("Started shadow `{shadow_id}`."));
        Ok(commands::done())
    }
}

/// Stop a shadow test.
///
/// Stops a started shadow test, and marks it as completed or as canceled.
/// A draft, which never started, can't be stopped: `fico decision platform
/// shadow delete` deletes it. The platform stops the test in the
/// background: `--wait` waits until it has stopped.
#[derive(Args)]
#[command(
    args = options::general(),
    mut_arg("wait", |arg| arg.help("Wait until the shadow test has stopped")),
    mut_arg("timeout", |arg| arg.help("Wait at most SECONDS for it to stop. Implies `--wait`")),
    after_long_help = "\
Examples:

  - Stop the shadow test `mirror` of the workspace `hare`, and mark it as
    completed.

      $ fico decision platform shadow stop --workspace-id hare \\
          --shadow-id mirror --intent complete

  - Stop it, and mark it as canceled.

      $ fico decision platform shadow stop --workspace-id hare \\
          --shadow-id mirror --intent cancel

  - Stop it, and wait until it has stopped, for at most 5 minutes.

      $ fico decision platform shadow stop --workspace-id hare \\
          --shadow-id mirror --intent complete --wait --timeout 300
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
    /// Runs `fico decision platform shadow stop`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            shadow_id,
        } = self.address;
        let params = ShadowStopParams {
            intent: self.intent,
            polling: self.polling.options(),
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Stopping shadow `{shadow_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        platform
            .stop_shadow(&workspace.workspace_id, &shadow_id, params)
            .await
            .map_err(|error| not_found(error, &shadow_id))?;
        message::success(self.quiet.quiet, &format!("Stopped shadow `{shadow_id}`."));
        Ok(commands::done())
    }
}

/// Update a shadow test.
///
/// Changes the test's name, its description, or both: give at least one.
/// What is not given stays as it is. The result has the test's ID, name,
/// description and timestamps only.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the shadow test `mirror` of the workspace `hare`.

      $ fico decision platform shadow update --workspace-id hare \\
          --shadow-id mirror --name \"Mirror prod\"

  - Change its description.

      $ fico decision platform shadow update --workspace-id hare \\
          --shadow-id mirror --description \"Staging and canary against prod.\"

  - Change both, and save the result to `mirror.json`.

      $ fico decision platform shadow update --workspace-id hare \\
          --shadow-id mirror --name \"Mirror prod\" \\
          --description \"Staging against prod.\" --output mirror.json
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the shadow test.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// New description of the shadow test.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform shadow update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            shadow_id,
        } = self.address;
        let params = ShadowUpdateParams {
            name: self.name,
            description: self.description,
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating shadow `{shadow_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .update_shadow(&workspace.workspace_id, &shadow_id, params)
            .await
            .map_err(|error| not_found(error, &shadow_id))?;
        message::success(self.quiet.quiet, &format!("Updated shadow `{shadow_id}`."));
        commands::json(result)
    }
}
