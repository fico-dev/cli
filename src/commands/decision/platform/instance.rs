//! `fico decision platform instance`: the instances of a workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{InstanceCreateParams, InstanceUpdateParams};
use fico_sdk::decision::{ContentFormat, Format, InstanceConfiguration};
use serde_json::{Value, json};

use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Queuing, Quiet, Workspace, Yes};
use crate::{Error, Result};

/// Create and manage the instances of a workspace.
///
/// An instance runs a build, with an optional configuration: its options
/// (parameters), execution class, secrets and queuing. Runs are made in an
/// instance: a new run picks one, and executes the code of its build.
#[derive(Subcommand)]
pub(crate) enum Instance {
    Create(Create),
    Delete(Delete),
    Exists(Exists),
    Get(Get),
    List(List),
    Update(Update),
}

impl Instance {
    /// Runs the `fico decision platform instance` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Instance::Create(command) => command.run().await,
            Instance::Delete(command) => command.run().await,
            Instance::Exists(command) => command.run().await,
            Instance::Get(command) => command.run().await,
            Instance::List(command) => command.run().await,
            Instance::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--instance-id`, which address an instance.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the instance.
    #[arg(
        long,
        short = 'e',
        env = "FICO_INSTANCE_ID",
        value_name = "INSTANCE_ID"
    )]
    instance_id: String,
}

/// The options of an instance's configuration.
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
    fn options(self) -> Result<Option<InstanceConfiguration>> {
        let options = options::map("options", &self.options)?;
        let configuration = InstanceConfiguration {
            execution_class: self.execution_class,
            format: self.content_format.map(Format::from),
            options: (!options.is_empty()).then_some(options),
            secrets_collection_id: self.secrets_id,
            queuing: self.queuing.options(),
            integration_id: self.integration_id,
        };
        Ok((configuration != InstanceConfiguration::default()).then_some(configuration))
    }
}

/// Create an instance that runs a build.
///
/// The instance runs the build that `--build-id` names, with the
/// configuration that its runs get: options (parameters), execution class,
/// content format, secrets and queuing. What the options leave out takes the
/// platform's defaults. Without `--instance-id`, the ID is generated, and
/// the name defaults to the ID.
///
/// With `--exist-ok`, an instance that already has the ID
/// `--instance-id` is returned as it is, and its configuration doesn't
/// change, so a script can make sure that an instance exists.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create the instance `prod` of the workspace `hare`, running the build `v1`.

      $ fico decision platform instance create --workspace-id hare \\
          --build-id v1 --instance-id prod

  - Create the instance `prod` with a name and a description.

      $ fico decision platform instance create --workspace-id hare \\
          --build-id v1 --instance-id prod --name \"Production\" \\
          --description \"Plans the daily routes\"

  - Create the instance `prod`, whose runs use the option `solve.duration=10s`,
    run on the execution class `6c9500mb870s`, and have the highest priority in
    the queue.

      $ fico decision platform instance create --workspace-id hare \\
          --build-id v1 --instance-id prod --options solve.duration=10s \\
          --execution-class 6c9500mb870s --priority 1

  - Create the instance `prod`, whose runs run on the integration
    `databricks-prod`.

      $ fico decision platform instance create --workspace-id hare \\
          --build-id v1 --instance-id prod --integration-id databricks-prod

  - Create the instance `prod`, or get it if it already exists.

      $ fico decision platform instance create --workspace-id hare \\
          --build-id v1 --instance-id prod --exist-ok
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The build the instance runs: a field, so no env var.
    /// ID of the build that the instance runs.
    #[arg(long, short = 'b', value_name = "BUILD_ID")]
    build_id: String,
    // The ID that the command creates, so it reads no env var.
    /// ID of the instance. Generated when not set. Can't be `default`,
    /// which names the workspace's default instance.
    #[arg(long, short = 'e', value_name = "INSTANCE_ID")]
    instance_id: Option<String>,
    /// Name of the instance. Defaults to its ID.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the instance.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Return the instance if it already exists, instead of failing.
    /// Needs `--instance-id`.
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
    /// Runs `fico decision platform instance create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = InstanceCreateParams {
            instance_id: self.instance_id,
            name: self.name,
            description: self.description,
            configuration: self.configuration.options()?,
            exist_ok: self.exist_ok,
        };
        let instance = params.instance_id.clone();
        message::in_progress(self.quiet.quiet, "Creating instance...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .create_instance(&self.workspace.workspace_id, &self.build_id, params)
            .await
            .map_err(|error| match &instance {
                Some(instance) => commands::already_exists(
                    error,
                    &format!("Instance `{instance}` already exists."),
                ),
                None => error.into(),
            })?;
        match self.exist_ok {
            true => message::success(
                self.quiet.quiet,
                &format!("Instance `{}` is ready.", result.instance_id),
            ),
            false => message::success(
                self.quiet.quiet,
                &format!("Created instance `{}`.", result.instance_id),
            ),
        };
        commands::json(result)
    }
}

/// Delete an instance.
///
/// This cannot be undone, so the command asks for a confirmation first,
/// which `--yes` skips. Without a terminal to ask in, it needs `--yes`. The
/// platform refuses to delete a locked instance: unlock it first, with
/// `fico decision platform instance update --no-locked`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the instance `prod` of the workspace `hare`, after a confirmation.

      $ fico decision platform instance delete --workspace-id hare \\
          --instance-id prod

  - Delete the instance `prod` of the workspace `hare` without asking for
    confirmation.

      $ fico decision platform instance delete --workspace-id hare \\
          --instance-id prod --yes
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
    /// Runs `fico decision platform instance delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            instance_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question = format!(
            "Delete instance `{instance_id}` of workspace `{workspace}`? This cannot be undone."
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete instance `{instance_id}` of workspace `{workspace}`."),
            );
            return Ok(commands::declined());
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_instance(&workspace, &instance_id)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Instance `{instance_id}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Deleted instance `{instance_id}`."),
        );
        Ok(commands::done())
    }
}

/// Check whether an instance exists.
///
/// Prints `{"exists": true}` and exits 0 when it does, and prints
/// `{"exists": false}` and exits 1 when it doesn't, so a script can test
/// it.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Check whether the instance `prod` of the workspace `hare` exists.

      $ fico decision platform instance exists --workspace-id hare \\
          --instance-id prod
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
    /// Runs `fico decision platform instance exists`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            instance_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Checking whether instance `{instance_id}` exists..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let exists = platform
            .instance_exists(&workspace.workspace_id, &instance_id)
            .await?;
        // Exit 1 when it doesn't.
        match exists {
            true => Ok(json!({"exists": true})),
            false => Err(Error::No(json!({"exists": false}))),
        }
    }
}

/// Get an instance.
///
/// Prints the instance: its build, its configuration, whether it is
/// locked, and when it was created and last updated.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the instance `prod` of the workspace `hare`.

      $ fico decision platform instance get --workspace-id hare \\
          --instance-id prod

  - Get the instance `prod` and save it to `instance.json`.

      $ fico decision platform instance get --workspace-id hare \\
          --instance-id prod --output instance.json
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
    /// Runs `fico decision platform instance get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            instance_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting instance `{instance_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .get_instance(&workspace.workspace_id, &instance_id)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Instance `{instance_id}` was not found."))
            })?;
        commands::json(result)
    }
}

/// List the instances of a workspace.
///
/// Prints every instance of the workspace, as a JSON array.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the instances of the workspace `hare`.

      $ fico decision platform instance list --workspace-id hare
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
    /// Runs `fico decision platform instance list`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        message::in_progress(self.quiet.quiet, "Listing instances...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform.list_instances(&workspace).await.map_err(|error| {
            commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
        })?;
        commands::json(result)
    }
}

/// Update an instance.
///
/// Only what the options set changes; every other field keeps its value,
/// inside the configuration too: `--priority` alone keeps the queuing on or
/// off, and `--execution-class` alone keeps the options. `--options`
/// replaces all the options with the ones given. The update needs at least
/// one option that changes something.
///
/// The platform refuses to update a locked instance. `--no-locked`
/// unlocks it before the other changes, and `--locked` locks it after them.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Make the instance `prod` of the workspace `hare` run the build `v2`.

      $ fico decision platform instance update --workspace-id hare \\
          --instance-id prod --build-id v2

  - Replace the options of the instance `prod` with `solve.duration=30s`, and
    give its runs the highest priority in the queue.

      $ fico decision platform instance update --workspace-id hare \\
          --instance-id prod --options solve.duration=30s --priority 1

  - Replace the options of the instance `prod` with two options, separated by a
    comma.

      $ fico decision platform instance update --workspace-id hare \\
          --instance-id prod --options solve.duration=30s,solve.iterations=50

  - Make the runs of the instance `prod` run on the integration
    `databricks-prod`.

      $ fico decision platform instance update --workspace-id hare \\
          --instance-id prod --integration-id databricks-prod

  - Lock the instance `prod`, so that it can't be updated or deleted.

      $ fico decision platform instance update --workspace-id hare \\
          --instance-id prod --locked

  - Unlock the instance `prod`, and make it run the build `v3`.

      $ fico decision platform instance update --workspace-id hare \\
          --instance-id prod --no-locked --build-id v3
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the instance.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// New description of the instance.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    // The new build: a field that the command sets, so no env var.
    /// ID of the new build that the instance runs.
    #[arg(long, short = 'b', value_name = "BUILD_ID")]
    build_id: Option<String>,
    /// Lock the instance, so that it can't be updated or deleted.
    #[arg(long, conflicts_with = "no_locked")]
    locked: bool,
    /// Unlock the instance.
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
    /// Runs `fico decision platform instance update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            instance_id,
        } = self.address;
        let params = InstanceUpdateParams {
            name: self.name,
            description: self.description,
            build_id: self.build_id,
            configuration: self.configuration.options()?,
            locked: options::either(self.locked, self.no_locked),
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating instance `{instance_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .update_instance(&workspace.workspace_id, &instance_id, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Instance `{instance_id}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Updated instance `{instance_id}`."),
        );
        commands::json(result)
    }
}
