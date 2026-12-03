//! `fico decision platform ensemble`: the ensemble definitions of a
//! workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{EnsembleCreateParams, EnsembleUpdateParams};
use serde_json::Value;

use crate::Result;
use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Quiet, Workspace, Yes};

/// Create and manage the ensemble definitions of a workspace.
///
/// An ensemble definition says how to run several child runs of a
/// workspace, and how to pick the best result among them. Its run groups set
/// the environments and options to run with, and its evaluation rules pick
/// the best result by its metrics. Start an ensemble run with `fico decision
/// platform run create --ensemble-id`.
#[derive(Subcommand)]
pub(crate) enum Ensemble {
    Create(Create),
    Delete(Delete),
    Get(Get),
    List(List),
    Update(Update),
}

impl Ensemble {
    /// Runs the `fico decision platform ensemble` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Ensemble::Create(command) => command.run().await,
            Ensemble::Delete(command) => command.run().await,
            Ensemble::Get(command) => command.run().await,
            Ensemble::List(command) => command.run().await,
            Ensemble::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--ensemble-id`, which address an ensemble
/// definition.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the ensemble definition.
    #[arg(long, env = "FICO_ENSEMBLE_ID", value_name = "ENSEMBLE_ID")]
    ensemble_id: String,
}

/// Create an ensemble definition.
///
/// An ensemble run starts a child run for each run group and repetition,
/// then picks the best of them with the evaluation rules.
///
/// A run group runs an environment (`instance_id`), with `options` for the
/// decision model and `repetitions`, the number of extra runs with the same
/// environment and options. A rule compares a value of each run's metrics,
/// at the JSONPath `statistics_path`, such as `$.result.value`. Rules apply
/// in `index` order, from 0: the runs within the `tolerance` of the best one
/// under a rule compete under the next.
///
/// Without `--ensemble-id`, the ID is generated. The name defaults to the
/// ID, and the description to the name.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = r#"Examples:

  - Create the ensemble definition `fast-or-cheap` of the workspace `hare`,
    which runs the environment `prod` with the option `duration` at `5s` and at
    `60s`, and keeps the result with the lowest `$.result.value`.

      $ fico decision platform ensemble create --workspace-id hare \
          --ensemble-id fast-or-cheap \
          --run-groups '{"id": "fast", "instance_id": "prod", "options":
            {"duration": "5s"}}' \
          --run-groups '{"id": "slow", "instance_id": "prod", "options":
            {"duration": "60s"}}' \
          --rules '{"id": "cost", "statistics_path": "$.result.value",
            "objective": "minimize", "tolerance": {"value": 0.05, "type":
            "relative"}, "index": 0}'

  - Create an ensemble definition with a name and a description, from the JSON
    arrays in `run-groups.json` and `rules.json`.

      $ fico decision platform ensemble create --workspace-id hare \
          --name "Fast or cheap" --description "Picks the cheapest plan." \
          --run-groups @run-groups.json --rules @rules.json
"#,
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The ID that the command creates, so it reads no env var.
    /// ID of the ensemble definition. Generated when not given.
    #[arg(long, value_name = "ENSEMBLE_ID")]
    ensemble_id: Option<String>,
    /// Name of the ensemble definition. Defaults to its ID.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the ensemble definition. Defaults to its name.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Run groups: a JSON object or array, inline or `@FILE`. Repeat it to
    /// add more. Each is `{"id": …, "instance_id": …}`, with the optional
    /// `options`, an object of strings, and `repetitions`.
    #[arg(long, value_name = "JSON", required = true)]
    run_groups: Vec<String>,
    /// Evaluation rules: a JSON object or array, inline or `@FILE`. Repeat
    /// it to add more. Each is `{"id": …, "statistics_path": …,
    /// "objective": "maximize" or "minimize", "tolerance": {"value": …,
    /// "type": "absolute" or "relative"}, "index": …}`.
    #[arg(long, value_name = "JSON", required = true)]
    rules: Vec<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform ensemble create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        let params = EnsembleCreateParams {
            ensemble_id: self.ensemble_id,
            name: self.name,
            description: self.description,
            run_groups: options::json_list("run-groups", &self.run_groups)?,
            rules: options::json_list("rules", &self.rules)?,
        };
        message::in_progress(self.quiet.quiet, "Creating ensemble...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .create_ensemble(&workspace, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Created ensemble `{}`.", result.ensemble_id),
        );
        commands::json(result)
    }
}

/// Delete an ensemble definition.
///
/// In a terminal, the command asks for a confirmation first. `--yes` skips
/// it, and is required without a terminal.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the ensemble definition `fast-or-cheap` of the workspace `hare`,
    after a confirmation.

      $ fico decision platform ensemble delete --workspace-id hare \\
          --ensemble-id fast-or-cheap

  - Delete it without asking for confirmation, as in a script.

      $ fico decision platform ensemble delete --workspace-id hare \\
          --ensemble-id fast-or-cheap --yes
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
    /// Runs `fico decision platform ensemble delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            ensemble_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question = format!(
            "Delete ensemble `{ensemble_id}` of workspace `{workspace}`? This cannot be undone."
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete ensemble `{ensemble_id}`."),
            );
            return Ok(commands::declined());
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_ensemble(&workspace, &ensemble_id)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Ensemble `{ensemble_id}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Deleted ensemble `{ensemble_id}`."),
        );
        Ok(commands::done())
    }
}

/// Get an ensemble definition.
///
/// The result has its name, description, run groups and evaluation rules,
/// and when it was created and last updated.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the ensemble definition `fast-or-cheap` of the workspace `hare`.

      $ fico decision platform ensemble get --workspace-id hare \\
          --ensemble-id fast-or-cheap

  - Save it to `fast-or-cheap.json`.

      $ fico decision platform ensemble get --workspace-id hare \\
          --ensemble-id fast-or-cheap --output fast-or-cheap.json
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
    /// Runs `fico decision platform ensemble get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            ensemble_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting ensemble `{ensemble_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .get_ensemble(&workspace.workspace_id, &ensemble_id)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Ensemble `{ensemble_id}` was not found."))
            })?;
        commands::json(result)
    }
}

/// List the ensemble definitions of a workspace.
///
/// The result is an array of every ensemble definition of the workspace,
/// each with its run groups and evaluation rules.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the ensemble definitions of the workspace `hare`.

      $ fico decision platform ensemble list --workspace-id hare

  - Save the list to `ensembles.json`.

      $ fico decision platform ensemble list --workspace-id hare \\
          --output ensembles.json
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
    /// Runs `fico decision platform ensemble list`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        message::in_progress(self.quiet.quiet, "Listing ensembles...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform.list_ensembles(&workspace).await.map_err(|error| {
            commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
        })?;
        commands::json(result)
    }
}

/// Update the name or the description of an ensemble definition.
///
/// Give `--name`, `--description` or both; what is not given keeps its
/// value. The run groups and rules can't change: delete the ensemble
/// definition and create it again.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the ensemble definition `fast-or-cheap` of the workspace `hare`.

      $ fico decision platform ensemble update --workspace-id hare \\
          --ensemble-id fast-or-cheap --name \"Fast or cheap\"

  - Change its description.

      $ fico decision platform ensemble update --workspace-id hare \\
          --ensemble-id fast-or-cheap \\
          --description \"Picks the cheapest plan, then the fastest.\"
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the ensemble definition.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// New description of the ensemble definition.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform ensemble update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            ensemble_id,
        } = self.address;
        let params = EnsembleUpdateParams {
            name: self.name,
            description: self.description,
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating ensemble `{ensemble_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .update_ensemble(&workspace.workspace_id, &ensemble_id, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Ensemble `{ensemble_id}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Updated ensemble `{ensemble_id}`."),
        );
        commands::json(result)
    }
}
