//! `fico decision platform environment`: the environments of a workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{EnvironmentCreateParams, EnvironmentUpdateParams};
use fico_sdk::decision::{ContentFormat, EnvironmentConfiguration, Format};
use serde_json::{Value, json};

use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Queuing, Quiet, Workspace, Yes};
use crate::{Error, Result};

/// Create and manage the environments of a workspace.
///
/// An environment runs a build, with an optional configuration: its options
/// (parameters), execution class, secrets and queuing. Runs are made in an
/// environment: a new run picks one, and executes the code of its build.
#[derive(Subcommand)]
pub(crate) enum Environment {
    Create(Create),
    Delete(Delete),
    Exists(Exists),
    Get(Get),
    List(List),
    Update(Update),
}

impl Environment {
    /// Runs the `fico decision platform environment` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Environment::Create(command) => command.run().await,
            Environment::Delete(command) => command.run().await,
            Environment::Exists(command) => command.run().await,
            Environment::Get(command) => command.run().await,
            Environment::List(command) => command.run().await,
            Environment::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--environment-id`, which address an environment.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the environment.
    #[arg(
        long,
        short = 'e',
        env = "FICO_ENVIRONMENT_ID",
        value_name = "ENVIRONMENT_ID"
    )]
    environment_id: String,
}

/// The options of an environment's configuration.
#[derive(Debug, Args)]
pub(crate) struct Configuration {
    /// Content format of the runs' input.
    #[arg(long, short = 'c', value_name = "FORMAT", value_parser = options::content_format())]
    content_format: Option<ContentFormat>,
    /// Execution class of the runs, i.e. the machine size.
    #[arg(long, short = 'x', value_name = "CLASS")]
    execution_class: Option<String>,
    /// Option (parameter) of the decision model that every run uses, as
    /// `KEY=VALUE`. Repeat it for each one, or separate them with commas, as
    /// `a=1,b=2`.
    #[arg(long, short = 'k', value_name = "KEY=VALUE", value_delimiter = ',')]
    options: Vec<String>,
    // A field that the command sets, so it reads no env var.
    /// ID of the secrets collection that the runs get.
    #[arg(long, value_name = "SECRETS_ID")]
    secrets_id: Option<String>,
    // A field that the command sets, so it reads no env var.
    /// ID of the integration that the runs run on, such as a Databricks
    /// workspace. The execution class becomes `integration`, so
    /// `--execution-class` must be `integration` or not given. On update,
    /// an empty ID, or another execution class, removes the integration.
    #[arg(long, value_name = "INTEGRATION_ID")]
    integration_id: Option<String>,
    #[command(flatten)]
    queuing: Queuing,
}

impl Configuration {
    /// The SDK's configuration, when any of the options is given.
    fn options(self) -> Result<Option<EnvironmentConfiguration>> {
        let options = options::map("options", &self.options)?;
        let configuration = EnvironmentConfiguration {
            execution_class: self.execution_class,
            format: self.content_format.map(Format::from),
            options: (!options.is_empty()).then_some(options),
            secrets_collection_id: self.secrets_id,
            queuing: self.queuing.options(),
            integration_id: self.integration_id,
        };
        Ok((configuration != EnvironmentConfiguration::default()).then_some(configuration))
    }
}

/// Create an environment that runs a build.
///
/// The environment runs the build that `--build-id` names, with the
/// configuration that its runs get: options (parameters), execution class,
/// content format, secrets and queuing. What the options leave out takes the
/// platform's defaults. Without `--environment-id`, the ID is generated, and
/// the name defaults to the ID.
///
/// With `--exist-ok`, an environment that already has the ID
/// `--environment-id` is returned as it is, and its configuration doesn't
/// change, so a script can make sure that an environment exists.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create the environment `prod` of the workspace `hare`, running the build
    `v1`.

      $ fico decision platform environment create --workspace-id hare \\
          --build-id v1 --environment-id prod

  - Create the environment `prod` with a name and a description.

      $ fico decision platform environment create --workspace-id hare \\
          --build-id v1 --environment-id prod --name \"Production\" \\
          --description \"Plans the daily routes\"

  - Create the environment `prod`, whose runs use the option
    `solve.duration=10s`, run on the execution class `6c9500mb870s`, and have
    the highest priority in the queue.

      $ fico decision platform environment create --workspace-id hare \\
          --build-id v1 --environment-id prod --options solve.duration=10s \\
          --execution-class 6c9500mb870s --priority 1

  - Create the environment `prod`, whose runs run on the integration
    `databricks-prod`.

      $ fico decision platform environment create --workspace-id hare \\
          --build-id v1 --environment-id prod --integration-id databricks-prod

  - Create the environment `prod`, or get it if it already exists.

      $ fico decision platform environment create --workspace-id hare \\
          --build-id v1 --environment-id prod --exist-ok
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The build the environment runs: a field, so no env var.
    /// ID of the build that the environment runs.
    #[arg(long, short = 'b', value_name = "BUILD_ID")]
    build_id: String,
    // The ID that the command creates, so it reads no env var.
    /// ID of the environment. Generated when not set. Can't be `default`,
    /// which names the workspace's default environment.
    #[arg(long, short = 'e', value_name = "ENVIRONMENT_ID")]
    environment_id: Option<String>,
    /// Name of the environment. Defaults to its ID.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the environment.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Return the environment if it already exists, instead of failing.
    /// Needs `--environment-id`.
    #[arg(long)]
    exist_ok: bool,
    #[command(flatten)]
    configuration: Configuration,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform environment create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = EnvironmentCreateParams {
            environment_id: self.environment_id,
            name: self.name,
            description: self.description,
            configuration: self.configuration.options()?,
            exist_ok: self.exist_ok,
        };
        let environment = params.environment_id.clone();
        message::in_progress(self.quiet.quiet, "Creating environment...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .create_environment(&self.workspace.workspace_id, &self.build_id, params)
            .await
            .map_err(|error| match &environment {
                Some(environment) => commands::already_exists(
                    error,
                    &format!("Environment `{environment}` already exists."),
                ),
                None => error.into(),
            })?;
        match self.exist_ok {
            true => message::success(
                self.quiet.quiet,
                &format!("Environment `{}` is ready.", result.environment_id),
            ),
            false => message::success(
                self.quiet.quiet,
                &format!("Created environment `{}`.", result.environment_id),
            ),
        };
        commands::json(result)
    }
}

/// Delete an environment.
///
/// This cannot be undone, so the command asks for a confirmation first,
/// which `--yes` skips. Without a terminal to ask in, it needs `--yes`. The
/// platform refuses to delete a locked environment: unlock it first, with
/// `fico decision platform environment update --no-locked`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the environment `prod` of the workspace `hare`, after a confirmation.

      $ fico decision platform environment delete --workspace-id hare \\
          --environment-id prod

  - Delete the environment `prod` of the workspace `hare` without asking for
    confirmation.

      $ fico decision platform environment delete --workspace-id hare \\
          --environment-id prod --yes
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
    /// Runs `fico decision platform environment delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            environment_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question = format!(
            "Delete environment `{environment_id}` of workspace `{workspace}`? This cannot be undone."
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!(
                    "Did not delete environment `{environment_id}` of workspace `{workspace}`."
                ),
            );
            return Ok(commands::declined());
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_environment(&workspace, &environment_id)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!("Environment `{environment_id}` was not found."),
                )
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Deleted environment `{environment_id}`."),
        );
        Ok(commands::done())
    }
}

/// Check whether an environment exists.
///
/// Prints `{"exists": true}` and exits 0 when it does, and prints
/// `{"exists": false}` and exits 1 when it doesn't, so a script can test
/// it.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Check whether the environment `prod` of the workspace `hare` exists.

      $ fico decision platform environment exists --workspace-id hare \\
          --environment-id prod
",
)]
pub(crate) struct Exists {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Exists {
    /// Runs `fico decision platform environment exists`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            environment_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Checking whether environment `{environment_id}` exists..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let exists = platform
            .environment_exists(&workspace.workspace_id, &environment_id)
            .await?;
        // Exit 1 when it doesn't.
        match exists {
            true => Ok(json!({"exists": true})),
            false => Err(Error::No(json!({"exists": false}))),
        }
    }
}

/// Get an environment.
///
/// Prints the environment: its build, its configuration, whether it is
/// locked, and when it was created and last updated.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the environment `prod` of the workspace `hare`.

      $ fico decision platform environment get --workspace-id hare \\
          --environment-id prod

  - Get the environment `prod` and save it to `environment.json`.

      $ fico decision platform environment get --workspace-id hare \\
          --environment-id prod --output environment.json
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
    /// Runs `fico decision platform environment get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            environment_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting environment `{environment_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .get_environment(&workspace.workspace_id, &environment_id)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!("Environment `{environment_id}` was not found."),
                )
            })?;
        commands::json(result)
    }
}

/// List the environments of a workspace.
///
/// Prints every environment of the workspace, as a JSON array.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the environments of the workspace `hare`.

      $ fico decision platform environment list --workspace-id hare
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
    /// Runs `fico decision platform environment list`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        message::in_progress(self.quiet.quiet, "Listing environments...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .list_environments(&workspace)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
            })?;
        commands::json(result)
    }
}

/// Update an environment.
///
/// Only what the options set changes; every other field keeps its value,
/// inside the configuration too: `--priority` alone keeps the queuing on or
/// off, and `--execution-class` alone keeps the options. `--options`
/// replaces all the options with the ones given. The update needs at least
/// one option that changes something.
///
/// The platform refuses to update a locked environment. `--no-locked`
/// unlocks it before the other changes, and `--locked` locks it after them.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Make the environment `prod` of the workspace `hare` run the build `v2`.

      $ fico decision platform environment update --workspace-id hare \\
          --environment-id prod --build-id v2

  - Replace the options of the environment `prod` with `solve.duration=30s`, and
    give its runs the highest priority in the queue.

      $ fico decision platform environment update --workspace-id hare \\
          --environment-id prod --options solve.duration=30s --priority 1

  - Replace the options of the environment `prod` with two options, separated by
    a comma.

      $ fico decision platform environment update --workspace-id hare \\
          --environment-id prod --options solve.duration=30s,solve.iterations=50

  - Make the runs of the environment `prod` run on the integration
    `databricks-prod`.

      $ fico decision platform environment update --workspace-id hare \\
          --environment-id prod --integration-id databricks-prod

  - Lock the environment `prod`, so that it can't be updated or deleted.

      $ fico decision platform environment update --workspace-id hare \\
          --environment-id prod --locked

  - Unlock the environment `prod`, and make it run the build `v3`.

      $ fico decision platform environment update --workspace-id hare \\
          --environment-id prod --no-locked --build-id v3
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the environment.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// New description of the environment.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    // The new build: a field that the command sets, so no env var.
    /// ID of the new build that the environment runs.
    #[arg(long, short = 'b', value_name = "BUILD_ID")]
    build_id: Option<String>,
    /// Lock the environment, so that it can't be updated or deleted.
    #[arg(long, conflicts_with = "no_locked")]
    locked: bool,
    /// Unlock the environment.
    #[arg(long)]
    no_locked: bool,
    #[command(flatten)]
    configuration: Configuration,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform environment update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            environment_id,
        } = self.address;
        let params = EnvironmentUpdateParams {
            name: self.name,
            description: self.description,
            build_id: self.build_id,
            configuration: self.configuration.options()?,
            locked: options::either(self.locked, self.no_locked),
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating environment `{environment_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .update_environment(&workspace.workspace_id, &environment_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!("Environment `{environment_id}` was not found."),
                )
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Updated environment `{environment_id}`."),
        );
        commands::json(result)
    }
}
