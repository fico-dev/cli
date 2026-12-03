//! `fico decision platform acceptance`: the acceptance tests of a
//! workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{
    AcceptanceCreateParams, AcceptanceDeleteParams, AcceptanceGetParams, AcceptanceUpdateParams,
};
use serde_json::Value;

use crate::Result;
use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Polling, Profile, Quiet, Workspace, Yes};

/// Create and manage the acceptance tests of a workspace.
///
/// An acceptance test checks a candidate environment against a baseline,
/// such as a new build against the one in use. Both environments run every
/// input of an input set, and the test compares the metrics of their runs:
/// the candidate passes when every metric is within its tolerance of the
/// baseline's.
#[derive(Subcommand)]
pub(crate) enum Acceptance {
    Create(Create),
    Delete(Delete),
    Get(Get),
    List(List),
    Update(Update),
}

impl Acceptance {
    /// Runs the `fico decision platform acceptance` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Acceptance::Create(command) => command.run().await,
            Acceptance::Delete(command) => command.run().await,
            Acceptance::Get(command) => command.run().await,
            Acceptance::List(command) => command.run().await,
            Acceptance::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--acceptance-id`, which address an acceptance test.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the acceptance test.
    #[arg(
        long,
        short = 'a',
        env = "FICO_ACCEPTANCE_ID",
        value_name = "ACCEPTANCE_ID"
    )]
    acceptance_id: String,
}

/// Create an acceptance test that compares a candidate environment with a baseline
///
/// Both environments run every input of the input set, then the test
/// compares the metrics of their runs. It runs in the background: the
/// command prints the new test, or with `--wait`, waits until it finishes
/// and prints its results, and `--timeout` waits at most so long. Without
/// `--acceptance-id`, an ID is generated, and the name defaults to the ID.
///
/// Each metric is a JSON object, inline or in a file given as `@FILE`. A
/// value of `--metrics` is one metric or an array of them; repeat the
/// option to add more. A metric looks like this:
///
///     {
///       "field": "result.value",
///       "metric_type": "direct-comparison",
///       "params": {
///         "operator": "le",
///         "tolerance": {"type": "relative", "value": 5}
///       },
///       "statistic": "mean"
///     }
///
/// - `field`: the key of the metric in the runs' metrics.
/// - `metric_type`: `direct-comparison`, the only type.
/// - `statistic`: what sums up the metric's values over each environment's
///   runs: `min`, `max`, `mean`, `std`, `shifted_geometric_mean`, or a
///   percentile: `p01`, `p05`, `p10`, `p25`, `p50`, `p75`, `p90`, `p95` or
///   `p99`.
/// - `params.operator`: how the candidate's statistic compares with the
///   baseline's: `eq`, `ne`, `gt`, `ge`, `lt` or `le`.
/// - `params.tolerance`: how far the candidate may be from the baseline and
///   still pass. Its `type` is `absolute`, a difference, or `relative`, a
///   percentage of the baseline's value, where `5` is 5%. Its `value` is 0
///   or more, and 0 for `ne`.
// `verbatim_doc_comment` keeps the metric's JSON as written. It keeps the
// one-line description as written too, so that line has no period, as
// clap shows the other commands' one-line descriptions.
#[derive(Args)]
#[command(
    verbatim_doc_comment,
    args = options::general(),
    after_long_help = "\
Examples:

  - Create the acceptance test `next` of the workspace `hare`, which compares
    the environment `staging` with `prod` on the inputs of the input set `week`,
    with one metric.

      $ fico decision platform acceptance create --workspace-id hare \\
          --acceptance-id next --baseline-environment-id prod \\
          --candidate-environment-id staging --input-set-id week \\
          --metrics '{\"field\": \"result.value\", \"metric_type\":
            \"direct-comparison\", \"params\": {\"operator\": \"le\", \"tolerance\":
            {\"type\": \"relative\", \"value\": 5}}, \"statistic\": \"mean\"}'

  - Create it with the metrics in `metrics.json`, an array of metrics.

      $ fico decision platform acceptance create --workspace-id hare \\
          --acceptance-id next --baseline-environment-id prod \\
          --candidate-environment-id staging --input-set-id week \\
          --metrics @metrics.json

  - Create it, then wait at most 10 minutes for it to finish, and print its
    results.

      $ fico decision platform acceptance create --workspace-id hare \\
          --acceptance-id next --baseline-environment-id prod \\
          --candidate-environment-id staging --input-set-id week \\
          --metrics @metrics.json --wait --timeout 600
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The ID that the command creates, so it reads no env var.
    /// ID of the acceptance test. Generated when not given.
    #[arg(long, short = 'a', value_name = "ACCEPTANCE_ID")]
    acceptance_id: Option<String>,
    /// Name of the acceptance test. Defaults to its ID.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the acceptance test.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// ID of the baseline environment, which the candidate is compared with.
    #[arg(long, value_name = "ENVIRONMENT_ID")]
    baseline_environment_id: String,
    /// ID of the candidate environment, the one to test.
    #[arg(long, value_name = "ENVIRONMENT_ID")]
    candidate_environment_id: String,
    // The inputs it runs on: a source, so no env var.
    /// ID of the input set whose inputs both environments run.
    #[arg(long, value_name = "INPUT_SET_ID")]
    input_set_id: String,
    /// Metrics to check: a JSON object or array, inline or as `@FILE`.
    /// Repeat it to add more.
    #[arg(long, value_name = "JSON", required = true)]
    metrics: Vec<String>,
    #[command(flatten)]
    polling: Polling,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform acceptance create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        let params = AcceptanceCreateParams {
            acceptance_id: self.acceptance_id,
            name: self.name,
            description: self.description,
            baseline_environment_id: self.baseline_environment_id,
            candidate_environment_id: self.candidate_environment_id,
            input_set_id: self.input_set_id,
            metrics: options::json_list("metrics", &self.metrics)?,
        };
        message::in_progress(self.quiet.quiet, "Creating acceptance test...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let created = platform.create_acceptance(&workspace, params).await?;
        let acceptance_id = created.acceptance_id.clone();
        message::success(
            self.quiet.quiet,
            &format!("Created acceptance test `{acceptance_id}`."),
        );
        let Some(polling) = self.polling.options() else {
            return commands::json(created);
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Waiting for acceptance test `{acceptance_id}` to finish..."),
        );
        let params = AcceptanceGetParams {
            polling: Some(polling),
        };
        let result = platform
            .get_acceptance(&workspace, &acceptance_id, params)
            .await?;
        commands::json(result)
    }
}

/// Delete an acceptance test, with its runs.
///
/// Deletes the acceptance test, then the runs of both environments, unless
/// another acceptance test uses them too. The platform deletes the runs in
/// the background: use `--wait` to wait until they are gone, and
/// `--timeout` to wait at most so long.
///
/// It asks for a confirmation first, in a terminal. `--yes` skips it, and
/// without a terminal, `--yes` is required.
// The polling options are shared, but here they wait for the runs.
#[derive(Args)]
#[command(
    args = options::general(),
    mut_arg("wait", |arg| arg.help("Wait until the runs are deleted too")),
    mut_arg("timeout", |arg| {
        arg.help("Wait at most SECONDS for the runs to be deleted. Implies `--wait`")
    }),
    after_long_help = "\
Examples:

  - Delete the acceptance test `next` of the workspace `hare`, after a
    confirmation.

      $ fico decision platform acceptance delete --workspace-id hare \\
          --acceptance-id next

  - Delete it without asking for confirmation, and wait until its runs are gone.

      $ fico decision platform acceptance delete --workspace-id hare \\
          --acceptance-id next --yes --wait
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
    /// Runs `fico decision platform acceptance delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            acceptance_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question = format!(
            "Delete acceptance test `{acceptance_id}` of workspace `{workspace}`? This cannot be undone."
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!(
                    "Did not delete acceptance test `{acceptance_id}` of workspace `{workspace}`."
                ),
            );
            return Ok(commands::declined());
        }
        let params = AcceptanceDeleteParams {
            polling: self.polling.options(),
        };
        if params.polling.is_some() {
            message::in_progress(
                self.quiet.quiet,
                &format!(
                    "Deleting acceptance test `{acceptance_id}` and waiting until its runs are \
                     deleted..."
                ),
            );
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_acceptance(&workspace, &acceptance_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Acceptance test `{acceptance_id}` of workspace `{workspace}` was not \
                         found."
                    ),
                )
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Deleted acceptance test `{acceptance_id}`."),
        );
        Ok(commands::done())
    }
}

/// Get an acceptance test, including its results.
///
/// Prints the acceptance test with its status, the runs of both
/// environments, and once it has completed, its results: for each metric,
/// the statistics of both environments and whether the candidate passed.
/// Use `--wait` to wait until it finishes, and `--timeout` to wait at most
/// so long.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the acceptance test `next` of the workspace `hare`.

      $ fico decision platform acceptance get --workspace-id hare \\
          --acceptance-id next

  - Wait at most 10 minutes for it to finish, then save it to `next.json`.

      $ fico decision platform acceptance get --workspace-id hare \\
          --acceptance-id next --wait --timeout 600 --output next.json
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
    /// Runs `fico decision platform acceptance get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            acceptance_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let params = AcceptanceGetParams {
            polling: self.polling.options(),
        };
        let text = match params.polling {
            Some(_) => format!("Waiting for acceptance test `{acceptance_id}` to finish..."),
            None => format!("Getting acceptance test `{acceptance_id}`..."),
        };
        message::in_progress(self.quiet.quiet, &text);
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .get_acceptance(&workspace, &acceptance_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Acceptance test `{acceptance_id}` of workspace `{workspace}` was not \
                         found."
                    ),
                )
            })?;
        commands::json(result)
    }
}

/// List the acceptance tests of a workspace.
///
/// Prints every acceptance test of the workspace, without its status,
/// results and runs, which `fico decision platform acceptance get` prints.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the acceptance tests of the workspace `hare`.

      $ fico decision platform acceptance list --workspace-id hare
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
    /// Runs `fico decision platform acceptance list`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        message::in_progress(self.quiet.quiet, "Listing acceptance tests...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .list_acceptances(&workspace)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
            })?;
        commands::json(result)
    }
}

/// Update the name or description of an acceptance test.
///
/// Changes only what is given, and at least one of them is needed. The
/// environments, input set and metrics of a test can't change: create
/// another test instead.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the acceptance test `next` of the workspace `hare`.

      $ fico decision platform acceptance update --workspace-id hare \\
          --acceptance-id next --name \"Next release\"

  - Change its description.

      $ fico decision platform acceptance update --workspace-id hare \\
          --acceptance-id next \\
          --description \"Checks the next release against production.\"
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the acceptance test.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// New description of the acceptance test.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform acceptance update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            acceptance_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let params = AcceptanceUpdateParams {
            name: self.name,
            description: self.description,
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating acceptance test `{acceptance_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .update_acceptance(&workspace, &acceptance_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!(
                        "Acceptance test `{acceptance_id}` of workspace `{workspace}` was not \
                         found."
                    ),
                )
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Updated acceptance test `{acceptance_id}`."),
        );
        commands::json(result)
    }
}
