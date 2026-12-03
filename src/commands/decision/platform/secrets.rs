//! `fico decision platform secrets`: the secrets collections of a
//! workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{SecretsCreateParams, SecretsUpdateParams};
use serde_json::Value;

use crate::Result;
use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Quiet, Workspace, Yes};

/// Create and manage the secrets collections of a workspace.
///
/// A secrets collection holds secrets that a decision model uses while it
/// runs. An environment's configuration or a run names a collection, and the
/// platform gives its secrets to the run as environment variables and files.
/// The platform never returns the values of the secrets.
#[derive(Subcommand)]
pub(crate) enum Secrets {
    Create(Create),
    Delete(Delete),
    Get(Get),
    List(List),
    Update(Update),
}

impl Secrets {
    /// Runs the `fico decision platform secrets` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Secrets::Create(command) => command.run().await,
            Secrets::Delete(command) => command.run().await,
            Secrets::Get(command) => command.run().await,
            Secrets::List(command) => command.run().await,
            Secrets::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--secrets-id`, which address a secrets collection.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the secrets collection.
    #[arg(long, env = "FICO_SECRETS_ID", value_name = "SECRETS_ID")]
    secrets_id: String,
}

/// Create a secrets collection.
///
/// Each secret has a `type`, a `location` and a `value`. An `env` secret
/// reaches the run as the environment variable named by its location, such
/// as `MAP_API_KEY`; a `file` secret as a file at its location, a path
/// relative to the run's directory, such as `licenses/solver.lic`.
///
/// Values given inline stay in the shell history and show in `ps`: put the
/// secrets in a JSON file and pass `--secrets @FILE`. The result has no
/// values.
///
/// Without `--secrets-id`, the ID is generated. The name defaults to the
/// ID.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = r#"Examples:

  - Create the secrets collection `keys` of the workspace `hare`, from the JSON
    array in `secrets.json`.

      $ fico decision platform secrets create --workspace-id hare \
          --secrets-id keys --secrets @secrets.json

  - Create a secrets collection named `Map service`, from two JSON files of one
    secret each, such as
    `{"type": "env", "location": "MAP_API_KEY", "value": "..."}`.

      $ fico decision platform secrets create --workspace-id hare \
          --name "Map service" --secrets @map-key.json --secrets @license.json
"#,
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The ID that the command creates, so it reads no env var.
    /// ID of the secrets collection. Generated when not given.
    #[arg(long, value_name = "SECRETS_ID")]
    secrets_id: Option<String>,
    /// Name of the secrets collection. Defaults to its ID.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the secrets collection.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Secrets: a JSON object or array, inline or `@FILE`. Repeat it to add
    /// more. Each is `{"type": "env" or "file", "location": …, "value": …}`.
    /// `@FILE` keeps the values out of the shell history and `ps`.
    #[arg(long, value_name = "JSON", required = true)]
    secrets: Vec<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform secrets create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        let params = SecretsCreateParams {
            collection_id: self.secrets_id,
            name: self.name,
            description: self.description,
            secrets: options::json_list("secrets", &self.secrets)?,
        };
        message::in_progress(self.quiet.quiet, "Creating secrets...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .create_secrets(&workspace, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Created secrets `{}`.", result.collection_id),
        );
        commands::json(result)
    }
}

/// Delete a secrets collection.
///
/// The environments and runs that name the collection no longer get its
/// secrets. In a terminal, the command asks for a confirmation first.
/// `--yes` skips it, and is required without a terminal.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the secrets collection `keys` of the workspace `hare`, after a
    confirmation.

      $ fico decision platform secrets delete --workspace-id hare \\
          --secrets-id keys

  - Delete it without asking for confirmation, as in a script.

      $ fico decision platform secrets delete --workspace-id hare \\
          --secrets-id keys --yes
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
    /// Runs `fico decision platform secrets delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            secrets_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question = format!(
            "Delete secrets `{secrets_id}` of workspace `{workspace}`? This cannot be undone."
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete secrets `{secrets_id}`."),
            );
            return Ok(commands::declined());
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_secrets(&workspace, &secrets_id)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Secrets `{secrets_id}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Deleted secrets `{secrets_id}`."),
        );
        Ok(commands::done())
    }
}

/// Get a secrets collection, including its secrets but not their values.
///
/// The result lists each secret's type and location. The platform never
/// returns the values: it masks them, and the command leaves them out.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the secrets collection `keys` of the workspace `hare`.

      $ fico decision platform secrets get --workspace-id hare --secrets-id keys

  - Save it to `keys.json`.

      $ fico decision platform secrets get --workspace-id hare \\
          --secrets-id keys --output keys.json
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
    /// Runs `fico decision platform secrets get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            secrets_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting secrets `{secrets_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .get_secrets(&workspace.workspace_id, &secrets_id)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Secrets `{secrets_id}` was not found."))
            })?;
        // The masked values, removed as the catalog row does.
        commands::json(result.without_values())
    }
}

/// List the secrets collections of a workspace, without their secrets.
///
/// The result is an array of every secrets collection of the workspace,
/// with its ID, name, description and dates. Get a collection to see its
/// secrets' types and locations.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the secrets collections of the workspace `hare`.

      $ fico decision platform secrets list --workspace-id hare

  - Save the list to `secrets.json`.

      $ fico decision platform secrets list --workspace-id hare \\
          --output secrets.json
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
    /// Runs `fico decision platform secrets list`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        message::in_progress(self.quiet.quiet, "Listing secrets...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform.list_secrets(&workspace).await.map_err(|error| {
            commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
        })?;
        commands::json(result)
    }
}

/// Update a secrets collection.
///
/// Give `--name`, `--description`, `--secrets` or several; what is not
/// given keeps its value. `--secrets` replaces every secret of the
/// collection: a secret with the type and location of an existing one
/// updates its value, a new one is added, and the existing secrets it
/// leaves out are deleted. So list every secret to keep, with its value,
/// or give `--keep-existing`, which keeps the secrets that `--secrets`
/// leaves out.
///
/// Values given inline stay in the shell history and show in `ps`: put the
/// secrets in a JSON file and pass `--secrets @FILE`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the secrets collection `keys` of the workspace `hare`.

      $ fico decision platform secrets update --workspace-id hare \\
          --secrets-id keys --name \"Map service\"

  - Replace its secrets with the JSON array in `secrets.json`.

      $ fico decision platform secrets update --workspace-id hare \\
          --secrets-id keys --secrets @secrets.json

  - Add or update the secrets in `new-secrets.json`, and keep the others.

      $ fico decision platform secrets update --workspace-id hare \\
          --secrets-id keys --secrets @new-secrets.json --keep-existing
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the secrets collection.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// New description of the secrets collection.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Secrets that replace all of the collection's, unless
    /// `--keep-existing`: a JSON object or array, inline or `@FILE`. Repeat
    /// it to add more. Each is `{"type": "env" or "file", "location": …,
    /// "value": …}`. `@FILE` keeps the values out of the shell history and
    /// `ps`.
    #[arg(long, value_name = "JSON")]
    secrets: Vec<String>,
    /// Keep the collection's secrets that `--secrets` leaves out, instead
    /// of deleting them: `--secrets` then only adds and updates secrets.
    #[arg(long, requires = "secrets")]
    keep_existing: bool,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform secrets update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            secrets_id,
        } = self.address;
        // Given, even as `[]`, which the SDK rejects, it replaces them all.
        let secrets = match self.secrets.is_empty() {
            true => None,
            false => Some(options::json_list("secrets", &self.secrets)?),
        };
        let params = SecretsUpdateParams {
            name: self.name,
            description: self.description,
            secrets,
            keep_existing: self.keep_existing,
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating secrets `{secrets_id}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform
            .update_secrets(&workspace.workspace_id, &secrets_id, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Secrets `{secrets_id}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Updated secrets `{secrets_id}`."),
        );
        commands::json(result)
    }
}
