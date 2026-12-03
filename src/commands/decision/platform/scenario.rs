//! `fico decision platform scenario`: the scenario tests of a workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{
    ScenarioCreateParams, ScenarioDeleteParams, ScenarioGetParams, ScenarioUpdateParams,
};
use serde_json::Value;

use crate::Result;
use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Polling, Profile, Quiet, Workspace, Yes};

/// Create and manage the scenario tests of a workspace.
///
/// A scenario test runs a workspace's environments on inputs and option
/// values, its scenarios, to compare their outcomes. Each scenario is an
/// environment, an input and the option values to try; the test runs every
/// combination of them, and repeats each run as many times as it was asked
/// to.
#[derive(Subcommand)]
pub(crate) enum Scenario {
    Create(Create),
    Delete(Delete),
    Get(Get),
    List(List),
    Metadata(Metadata),
    Update(Update),
}

impl Scenario {
    /// Runs the `fico decision platform scenario` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Scenario::Create(command) => command.run().await,
            Scenario::Delete(command) => command.run().await,
            Scenario::Get(command) => command.run().await,
            Scenario::List(command) => command.run().await,
            Scenario::Metadata(command) => command.run().await,
            Scenario::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--scenario-id`, which address a scenario test.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the scenario test.
    #[arg(long, env = "FICO_SCENARIO_ID", value_name = "SCENARIO_ID")]
    scenario_id: String,
}

/// Create a scenario test from a list of scenarios.
// The long description is a literal, not the doc comment's, since clap
// joins a doc comment's lines, and with them the lines of the JSON.
#[derive(Args)]
#[command(
    args = options::general(),
    long_about = "\
Create a scenario test from a list of scenarios.

A scenario is an environment, an input and options to try. The test runs each scenario's \
environment on each of its inputs, once for every combination of its option values, and runs \
each of those runs `--repetitions` more times. Use `--wait` to wait until the test finishes, \
then print it with its runs.

Give a scenario to `--scenarios` as a JSON object, or several as a JSON array, inline or from a \
file with `@FILE`. Repeat the option to add more. A scenario has these fields:

  - `instance_id`: ID of the environment to run. Required.
  - `scenario_input`: the input, an object with `scenario_input_type` and
    `scenario_input_data`. Required. By type, the data is:
      - `input_set`: the ID of an input set.
      - `input`: a list of IDs of managed inputs, which become a new input set.
      - `new`: a list of JSON inputs, uploaded as new managed inputs of a new
        input set.
  - `scenario_id`: ID of the scenario, unique in the test. By default
    `scenario-<n>`, where `<n>` is its position in the list, from 1.
  - `configuration`: the options to try, each with its `name` and a list of
    `values`. Without it, each input runs once, with no options.

This scenario runs the environment `production` on each input of the input set `storms`, once \
with the option `solve.duration` at `5s` and once at `10s`:

  {
    \"instance_id\": \"production\",
    \"scenario_input\": {
      \"scenario_input_type\": \"input_set\",
      \"scenario_input_data\": \"storms\"
    },
    \"configuration\": [
      { \"name\": \"solve.duration\", \"values\": [\"5s\", \"10s\"] }
    ]
  }",
    after_long_help = "\
Examples:

  - Create a scenario test of the workspace `hare` that runs the environment
    `production` on the input set `storms`.

      $ fico decision platform scenario create --workspace-id hare \\
          --scenarios '{\"instance_id\": \"production\", \"scenario_input\":
            {\"scenario_input_type\": \"input_set\", \"scenario_input_data\":
            \"storms\"}}'

  - Create the scenario test `storm-season` from the scenarios in `storms.json`
    and `heatwaves.json`.

      $ fico decision platform scenario create --workspace-id hare \\
          --scenario-id storm-season --name \"Storm season\" \\
          --scenarios @storms.json --scenarios @heatwaves.json

  - Create a scenario test, wait at most 10 minutes for it to finish, then print
    it with its runs.

      $ fico decision platform scenario create --workspace-id hare \\
          --scenarios @scenarios.json --wait --timeout 600

  - Create a scenario test that runs each run three times.

      $ fico decision platform scenario create --workspace-id hare \\
          --scenarios @scenarios.json --repetitions 2
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The ID that the command creates, so it reads no env var.
    /// ID of the scenario test. Generated when not set.
    #[arg(long, value_name = "SCENARIO_ID")]
    scenario_id: Option<String>,
    /// Name of the scenario test. Defaults to its ID.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the scenario test.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Scenarios to run: a JSON object, or an array of them, inline or as
    /// `@FILE`. Repeat it to add more. The description above lists their
    /// fields.
    #[arg(long, value_name = "JSON", required = true)]
    scenarios: Vec<String>,
    /// How many more times to run each run: 0, the default, runs each once,
    /// and 2 runs each three times.
    #[arg(long, value_name = "N")]
    repetitions: Option<u32>,
    #[command(flatten)]
    polling: Polling,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform scenario create`: creates the test, then,
    /// with `--wait` or `--timeout`, gets it with polling.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = ScenarioCreateParams {
            scenario_id: self.scenario_id,
            name: self.name,
            description: self.description,
            scenarios: options::json_list("scenarios", &self.scenarios)?,
            repetitions: self.repetitions,
        };
        let workspace = self.workspace.workspace_id;
        message::in_progress(self.quiet.quiet, "Creating scenario test...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let created = platform.create_scenario(&workspace, params).await?;
        let scenario_id = created.scenario_id.clone();
        message::success(
            self.quiet.quiet,
            &format!("Created scenario test `{scenario_id}`."),
        );
        let Some(polling) = self.polling.options() else {
            return commands::json(created);
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Waiting for scenario test `{scenario_id}` to finish..."),
        );
        let params = ScenarioGetParams {
            polling: Some(polling),
        };
        let result = platform
            .get_scenario(&workspace, &scenario_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Scenario test `{scenario_id}` of workspace `{workspace}` was not found."
                    ),
                )
            })?;
        commands::json(result)
    }
}

/// Delete a scenario test.
///
/// Deletes the scenario test and its runs, which cannot be undone. In a
/// terminal, it asks for confirmation first; `--yes` skips the question,
/// and is required without a terminal. The platform deletes the runs in
/// the background: use `--wait` to wait until they are gone, and
/// `--timeout` to wait at most so many seconds.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the scenario test `storms` of the workspace `hare`, after confirming
    it.

      $ fico decision platform scenario delete --workspace-id hare \\
          --scenario-id storms

  - Delete the scenario test `storms` of the workspace `hare` without asking for
    confirmation.

      $ fico decision platform scenario delete --workspace-id hare \\
          --scenario-id storms --yes

  - Delete it, then wait at most 10 minutes until it and its runs are gone.

      $ fico decision platform scenario delete --workspace-id hare \\
          --scenario-id storms --yes --wait --timeout 600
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
    /// Runs `fico decision platform scenario delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            scenario_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question = format!(
            "Delete scenario test `{scenario_id}` of workspace `{workspace}`? This cannot be undone."
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!(
                    "Did not delete scenario test `{scenario_id}` of workspace `{workspace}`."
                ),
            );
            return Ok(commands::declined());
        }
        let params = ScenarioDeleteParams {
            polling: self.polling.options(),
        };
        let text = match params.polling {
            Some(_) => format!(
                "Deleting scenario test `{scenario_id}` and waiting until its runs are deleted..."
            ),
            None => format!("Deleting scenario test `{scenario_id}`..."),
        };
        message::in_progress(self.quiet.quiet, &text);
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_scenario(&workspace, &scenario_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Scenario test `{scenario_id}` of workspace `{workspace}` was not found."
                    ),
                )
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Deleted scenario test `{scenario_id}`."),
        );
        Ok(commands::done())
    }
}

/// Get a scenario test, including its runs.
///
/// Gets the status, option sets, metric summaries and runs of a scenario
/// test. Use `--wait` to wait until it finishes, and `--timeout` to wait at
/// most so many seconds, after which it fails.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the scenario test `storms` of the workspace `hare`.

      $ fico decision platform scenario get --workspace-id hare \\
          --scenario-id storms

  - Wait at most 10 minutes for the scenario test `storms` to finish, then save
    it to `storms.json`.

      $ fico decision platform scenario get --workspace-id hare \\
          --scenario-id storms --wait --timeout 600 --output storms.json
",
)]
pub(crate) struct Get {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    polling: Polling,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Get {
    /// Runs `fico decision platform scenario get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            scenario_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let params = ScenarioGetParams {
            polling: self.polling.options(),
        };
        let text = match params.polling {
            Some(_) => format!("Waiting for scenario test `{scenario_id}` to finish..."),
            None => format!("Getting scenario test `{scenario_id}`..."),
        };
        message::in_progress(self.quiet.quiet, &text);
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .get_scenario(&workspace, &scenario_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Scenario test `{scenario_id}` of workspace `{workspace}` was not found."
                    ),
                )
            })?;
        commands::json(result)
    }
}

/// List the scenario tests of a workspace.
///
/// Lists every scenario test of the workspace, without their runs. The list
/// reports a test's status only as `started` or `completed`, and any other
/// status as `unknown`: get a test's metadata for its exact status.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the scenario tests of the workspace `hare`.

      $ fico decision platform scenario list --workspace-id hare

  - Save the list of scenario tests of the workspace `hare` to `scenarios.json`.

      $ fico decision platform scenario list --workspace-id hare \\
          --output scenarios.json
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
    /// Runs `fico decision platform scenario list`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(self.quiet.quiet, "Listing scenario tests...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .list_scenarios(&self.workspace.workspace_id)
            .await?;
        commands::json(result)
    }
}

/// Get the metadata of a scenario test, without its runs.
///
/// Gets the status, run counts and timestamps of a scenario test, without
/// fetching its runs, which makes it quicker than `fico decision platform
/// scenario get` to check whether a test has finished.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the metadata of the scenario test `storms` of the workspace `hare`.

      $ fico decision platform scenario metadata --workspace-id hare \\
          --scenario-id storms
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
    /// Runs `fico decision platform scenario metadata`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            scenario_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting the metadata of scenario test `{scenario_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .get_scenario_metadata(&workspace, &scenario_id)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Scenario test `{scenario_id}` of workspace `{workspace}` was not found."
                    ),
                )
            })?;
        commands::json(result)
    }
}

/// Update the name or the description of a scenario test.
///
/// Changes what `--name` and `--description` give, and leaves the rest as
/// it is. Give at least one of them.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the scenario test `storms` of the workspace `hare`.

      $ fico decision platform scenario update --workspace-id hare \\
          --scenario-id storms --name \"Storm season\"

  - Change the description of the scenario test `storms` of the workspace
    `hare`.

      $ fico decision platform scenario update --workspace-id hare \\
          --scenario-id storms --description \"Routes in the autumn storms\"
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the scenario test.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// New description of the scenario test.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform scenario update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            scenario_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let params = ScenarioUpdateParams {
            name: self.name,
            description: self.description,
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating scenario test `{scenario_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .update_scenario(&workspace, &scenario_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Scenario test `{scenario_id}` of workspace `{workspace}` was not found."
                    ),
                )
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Updated scenario test `{scenario_id}`."),
        );
        commands::json(result)
    }
}
