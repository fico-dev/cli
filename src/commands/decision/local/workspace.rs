//! `fico decision local workspace`: the local registry of workspaces.

use std::path::PathBuf;

use clap::{Args, Subcommand};
use fico_sdk::decision::local::{
    Local, RunListParams, WorkspaceRegisterParams, WorkspaceSyncParams, WorkspaceUpdateParams,
};
use fico_sdk::decision::platform::{Platform, WorkspaceCreateParams};
use fico_sdk::decision::{LocalWorkspaceRef, RunSyncOutcome, WorkspaceSynced};
use serde_json::{Value, json};

use super::registered_now;
use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, LocalWorkspace, Profile, Quiet, Yes};
use crate::{Error, Result};

/// Manage and sync local workspaces.
///
/// A local workspace is a directory with a `workspace.yaml` manifest, which
/// holds a decision model as executable code. It can make a run: take an
/// input, execute the decision model, and produce an output. Its runs live
/// in the workspace, in `<src>/.fico/runs/`.
///
/// The local registry, `$HOME/.fico/decision/registry.json` (or under
/// `FICO_HOME`), lists the workspaces of this machine, each under an ID.
/// Commands find a workspace by its ID (`--workspace-id`), its directory
/// (`--src`) or both, and by default it is the one in the current
/// directory.
#[derive(Subcommand)]
pub(crate) enum Workspace {
    Delete(Delete),
    Get(Get),
    List(List),
    Register(Register),
    Registered(Registered),
    Sync(Sync),
    Update(Update),
}

impl Workspace {
    /// Runs the `fico decision local workspace` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Workspace::Delete(command) => command.run().await,
            Workspace::Get(command) => command.run().await,
            Workspace::List(command) => command.run().await,
            Workspace::Register(command) => command.run().await,
            Workspace::Registered(command) => command.run().await,
            Workspace::Sync(command) => command.run().await,
            Workspace::Update(command) => command.run().await,
        }
    }
}

/// Remove a workspace from the local registry.
///
/// Removes the workspace's entry from the registry, after a confirmation
/// that `--yes` skips; without a terminal, `--yes` is required. Find the
/// workspace by `--workspace-id`, `--src` or both; with neither, it is the
/// one in the current directory. Its directory, files and runs stay where
/// they are, so `fico decision local workspace register` can register it
/// again.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Remove the workspace `routing` from the registry, after a confirmation.

      $ fico decision local workspace delete --workspace-id routing

  - Remove the workspace `routing` from the registry, without asking for
    confirmation.

      $ fico decision local workspace delete --workspace-id routing --yes
",
)]
pub(crate) struct Delete {
    #[command(flatten)]
    workspace: LocalWorkspace,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl Delete {
    /// Runs `fico decision local workspace delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let name = self.workspace.name();
        let question = format!("Delete workspace `{name}`? This cannot be undone.");
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete workspace `{name}`."),
            );
            return Ok(commands::declined());
        }
        configuration::local()?
            .delete_workspace(&self.workspace.reference())
            .await?;
        message::success(self.quiet.quiet, &format!("Deleted workspace `{name}`."));
        Ok(commands::done())
    }
}

/// Get a workspace from the local registry.
///
/// Prints the workspace's entry: its ID, its directory (`src`), its content
/// format, read again from its `workspace.yaml`, its description, and when
/// it was registered and last changed. Find the workspace by
/// `--workspace-id`, `--src` or both; with neither, it is the one in the
/// current directory. A workspace that is not registered, or whose
/// `workspace.yaml` is gone, is an error.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the workspace `routing`.

      $ fico decision local workspace get --workspace-id routing

  - Get the workspace in the directory `routing`, and save it to
    `routing.json`.

      $ fico decision local workspace get --src ./routing --output routing.json

  - Get the workspace in the current directory.

      $ fico decision local workspace get
",
)]
pub(crate) struct Get {
    #[command(flatten)]
    workspace: LocalWorkspace,
    #[command(flatten)]
    quiet: Quiet,
}

impl Get {
    /// Runs `fico decision local workspace get`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting workspace `{}`...", self.workspace.name()),
        );
        let result = configuration::local()?
            .get_workspace(&self.workspace.reference())
            .await?;
        commands::json(result)
    }
}

/// List the workspaces in the local registry.
///
/// Prints every registered workspace, in the order they were registered,
/// with the content format of their last registration or update. Without
/// any, it prints `[]`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the registered workspaces.

      $ fico decision local workspace list

  - List the registered workspaces, and save them to `workspaces.json`.

      $ fico decision local workspace list --output workspaces.json
",
)]
pub(crate) struct List {
    #[command(flatten)]
    quiet: Quiet,
}

impl List {
    /// Runs `fico decision local workspace list`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(self.quiet.quiet, "Listing workspaces...");
        let result = configuration::local()?.list_workspaces().await?;
        commands::json(result)
    }
}

/// Register a workspace directory in the local registry.
///
/// Registers the directory `--src`, by default the current one, which must
/// hold a valid `workspace.yaml`, under the ID `--workspace-id`, or under a
/// generated one. Other commands can then find the workspace by its ID,
/// from any directory. A directory that is already registered keeps its
/// entry, which the command prints. Registering it under another ID, or
/// under an ID that another directory has, is an error.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Register the directory `routing` as the workspace `routing`.

      $ fico decision local workspace register --src ./routing \\
          --workspace-id routing

  - Register the current directory under a generated ID, with a
    description.

      $ fico decision local workspace register --description \"Routing model\"
",
)]
pub(crate) struct Register {
    // The ID that the command creates, so it reads no env var.
    /// ID to register the workspace under, which no other workspace may
    /// have. Generated when not given.
    #[arg(long, short = 'w', value_name = "WORKSPACE_ID")]
    workspace_id: Option<String>,
    /// Source directory of the workspace: the directory with its
    /// `workspace.yaml`. Defaults to the current directory.
    #[arg(long, short = 's', env = "FICO_SRC", value_name = "DIR")]
    src: Option<PathBuf>,
    /// Description of the workspace.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Register {
    /// Runs `fico decision local workspace register`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = WorkspaceRegisterParams {
            src: self.src.unwrap_or_else(|| PathBuf::from(".")),
            workspace_id: self.workspace_id,
            description: self.description,
        };
        message::in_progress(self.quiet.quiet, "Registering workspace...");
        let result = configuration::local()?.register_workspace(params).await?;
        message::success(
            self.quiet.quiet,
            &format!(
                "Registered workspace `{}` at `{}`.",
                result.workspace_id,
                result.src.display()
            ),
        );
        commands::json(result)
    }
}

/// Check whether a workspace is in the local registry.
///
/// Prints `{"registered": true}` and exits 0 when it is, and prints
/// `{"registered": false}` and exits 1 when it is not, for scripts. Find the
/// workspace by `--workspace-id`, `--src` or both; with neither, it is the
/// one in the current directory. With both, both must match.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Check whether the workspace `routing` is registered.

      $ fico decision local workspace registered --workspace-id routing

  - Check whether the directory `routing` is registered.

      $ fico decision local workspace registered --src ./routing
",
)]
pub(crate) struct Registered {
    #[command(flatten)]
    workspace: LocalWorkspace,
    #[command(flatten)]
    quiet: Quiet,
}

impl Registered {
    /// Runs `fico decision local workspace registered`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(
            self.quiet.quiet,
            &format!(
                "Checking whether workspace `{}` is registered...",
                self.workspace.name()
            ),
        );
        let registered = configuration::local()?
            .workspace_registered(&self.workspace.reference())
            .await?;
        // Exit 1 when it doesn't.
        match registered {
            true => Ok(json!({"registered": true})),
            false => Err(Error::No(json!({"registered": false}))),
        }
    }
}

/// Upload the local runs of a workspace to a platform workspace.
///
/// Uploads the runs of the local workspace that have ended, every one or
/// those of `--run-id`, as runs of the platform workspace
/// `--platform-workspace-id`, in its default environment or in
/// `--environment-id`. A run synced to that platform workspace before, or
/// with `--environment-id` to that environment, is skipped, so syncing again
/// uploads only the new runs. Find the local workspace by `--workspace-id`,
/// `--src` or both; with neither, it is the one in the current directory. A
/// directory that is not registered yet is registered.
///
/// It needs a profile, or `FICO_API_KEY`. When the platform workspace does
/// not exist, the command asks in a terminal whether to create it. Without a
/// terminal, the platform workspace must exist already: the command fails
/// instead of creating it.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Sync the runs of the workspace in the directory `routing` to the platform
    workspace `routing`.

      $ fico decision local workspace sync --src ./routing \\
          --platform-workspace-id routing

  - Sync only the runs `local-3k9x0q2a` and `local-7m2c1d9e` of the workspace
    `routing`.

      $ fico decision local workspace sync --workspace-id routing \\
          --platform-workspace-id routing --run-id local-3k9x0q2a \\
          --run-id local-7m2c1d9e

  - Sync the runs of the workspace `routing` to the environment `production`
    of the platform workspace `routing`, with the profile `staging`.

      $ fico decision local workspace sync --workspace-id routing \\
          --platform-workspace-id routing --environment-id production \\
          --profile staging
",
)]
pub(crate) struct Sync {
    #[command(flatten)]
    workspace: LocalWorkspace,
    // Not a shared option, so it reads no env var.
    /// ID of the platform workspace to sync the runs to.
    #[arg(long, value_name = "PLATFORM_WORKSPACE_ID")]
    platform_workspace_id: String,
    // A field that the command sets: the environment to record the runs
    // in, so it reads no env var.
    /// ID of the platform environment to record the runs in. Defaults to the
    /// platform workspace's default environment, which `default` also names,
    /// or the platform's `devint`, which needs no push, when the workspace
    /// has none.
    #[arg(long, short = 'e', value_name = "ENVIRONMENT_ID")]
    environment_id: Option<String>,
    // The runs to sync, repeated: sources, not an address.
    /// ID of a local run to sync. Repeat it for each one, or separate them
    /// with commas, as `local-1,local-2`. Defaults to every run, oldest
    /// first.
    #[arg(long, short = 'r', value_name = "RUN_ID", value_delimiter = ',')]
    run_id: Vec<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Sync {
    /// Runs `fico decision local workspace sync`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let platform = configuration::platform(&self.profile, quiet).await?;
        let params = WorkspaceSyncParams {
            run_ids: self.run_id,
            environment_id: self.environment_id,
        };
        let synced = sync_flow(
            &configuration::local()?,
            &platform,
            &self.workspace.reference(),
            Some(&self.platform_workspace_id),
            params,
            quiet,
        )
        .await?;
        // The 💡 line has said whether the sync registered the workspace:
        // stdout holds the runs alone.
        let mut result = synced.result;
        result.workspace_registered = false;
        commands::json(result)
    }
}

/// What [`sync_flow`] did.
pub(crate) struct Synced {
    /// The SDK's result, which the command prints.
    pub(crate) result: WorkspaceSynced,
    /// ID of the platform workspace the runs were synced to.
    pub(crate) platform_workspace_id: String,
    /// Whether the flow created the platform workspace, so that `decision
    /// init` lists the command that creates it.
    pub(crate) created: bool,
}

/// Syncs the runs of the local workspace `workspace` to the platform
/// workspace `platform_workspace_id`, as `fico decision local workspace
/// sync` does, and as `decision init` does at its sync step: it
/// finds the local workspace, makes sure that the platform workspace exists
/// ([`ensure_platform_workspace`]), syncs the runs, which registers the
/// local workspace if it is not registered yet (💡), and prints a line
/// per run and how many it synced.
///
/// # Errors
///
/// The errors of finding the local workspace, of
/// [`ensure_platform_workspace`] and of `sync_workspace`.
pub(crate) async fn sync_flow(
    local: &Local,
    platform: &Platform,
    workspace: &LocalWorkspaceRef,
    platform_workspace_id: Option<&str>,
    params: WorkspaceSyncParams,
    quiet: bool,
) -> Result<Synced> {
    // Finds the workspace without registering it, so that a mistyped
    // `--workspace-id` or `--src` fails before the platform is asked.
    local.list_runs(workspace, RunListParams::default()).await?;
    let (platform_workspace, created) =
        ensure_platform_workspace(platform, platform_workspace_id, quiet).await?;
    let name = local_name(workspace);
    message::in_progress(
        quiet,
        &format!(
            "Syncing local workspace `{name}` to platform workspace `{platform_workspace}`..."
        ),
    );
    let result = local
        .sync_workspace(workspace, platform, &platform_workspace, params)
        .await?;
    registered_now(local, workspace, result.workspace_registered, quiet).await;
    report(&result, &name, &platform_workspace, quiet);
    Ok(Synced {
        result,
        platform_workspace_id: platform_workspace,
        created,
    })
}

/// Makes sure that the platform workspace `id` exists, and returns its ID
/// and whether this call created it. When it is missing, it asks in a
/// terminal whether to create it, with Yes preselected.
/// Without a terminal, or when the answer is No, it fails and creates
/// nothing, so a mistyped ID in a script creates no workspace. Without
/// an `id`, it asks whether to create a new platform workspace, whose ID the
/// SDK generates, for `decision init`'s blank answer.
///
/// # Errors
///
/// A failure when the workspace is missing and there is no terminal or the
/// answer is No, `Interrupted` for Ctrl-C at the question, and the errors of
/// `workspace_exists` and `create_workspace`.
pub(crate) async fn ensure_platform_workspace(
    platform: &Platform,
    id: Option<&str>,
    quiet: bool,
) -> Result<(String, bool)> {
    let Some(id) = id else {
        if !message::can_ask() || !message::offer("Create a new platform workspace?").await? {
            return Err(Error::Failed(
                "A new platform workspace was not created. Create one with `fico decision \
                 platform workspace create`."
                    .to_owned(),
            ));
        }
        message::in_progress(quiet, "Creating workspace...");
        let created = platform
            .create_workspace(WorkspaceCreateParams::default())
            .await?;
        message::success(
            quiet,
            &format!("Created workspace `{}`.", created.workspace_id),
        );
        return Ok((created.workspace_id, true));
    };
    message::in_progress(
        quiet,
        &format!("Checking whether workspace `{id}` exists..."),
    );
    if platform.workspace_exists(id).await? {
        return Ok((id.to_owned(), false));
    }
    let create =
        format!("Create it with `fico decision platform workspace create --workspace-id {id}`.");
    if !message::can_ask() {
        return Err(Error::Failed(format!(
            "Platform workspace `{id}` does not exist. {create}"
        )));
    }
    message::warning(quiet, &format!("Platform workspace `{id}` does not exist."));
    if !message::offer(&format!("Create platform workspace `{id}`?")).await? {
        return Err(Error::Failed(format!(
            "Platform workspace `{id}` was not created and does not exist. {create}"
        )));
    }
    message::in_progress(quiet, "Creating workspace...");
    // Named after its ID.
    let params = WorkspaceCreateParams {
        workspace_id: Some(id.to_owned()),
        name: Some(id.to_owned()),
        ..WorkspaceCreateParams::default()
    };
    let created = platform.create_workspace(params).await.map_err(|error| {
        commands::already_exists(error, &format!("Workspace `{id}` already exists."))
    })?;
    message::success(
        quiet,
        &format!("Created workspace `{}`.", created.workspace_id),
    );
    Ok((created.workspace_id, true))
}

/// Prints a line per run of the sync `result`, then how many runs it synced
/// of those it looked at. The SDK prints nothing, so these lines are the
/// command's.
fn report(result: &WorkspaceSynced, local: &str, platform: &str, quiet: bool) {
    let mut synced = 0;
    for run in &result.runs {
        let id = &run.run_id;
        match &run.outcome {
            RunSyncOutcome::Synced { synced_run, .. } => {
                synced += 1;
                message::success(
                    quiet,
                    &format!(
                        "Synced local run `{id}` as platform run `{}`.",
                        synced_run.run_id
                    ),
                );
            }
            RunSyncOutcome::AlreadySynced { .. } => message::info(
                quiet,
                &format!("Skipped local run `{id}`: it is already synced."),
            ),
            RunSyncOutcome::Skipped { reason, .. } => {
                message::warning(quiet, &format!("Skipped local run `{id}`: {reason}."))
            }
            // An outcome that this CLI does not know yet only counts in the
            // total.
            _ => {}
        }
    }
    message::message(
        quiet,
        "🚀",
        &format!(
            "Synced {synced} of {} local runs of workspace `{local}` to platform workspace \
             `{platform}`.",
            result.runs.len()
        ),
    );
}

/// The local workspace `workspace`, for messages: its ID, else its
/// directory, as [`LocalWorkspace::name`] has it.
fn local_name(workspace: &LocalWorkspaceRef) -> String {
    match (&workspace.workspace_id, &workspace.src) {
        (Some(id), _) => id.clone(),
        (None, Some(src)) => src.display().to_string(),
        (None, None) => ".".to_owned(),
    }
}

/// Update a workspace in the local registry.
///
/// Changes the workspace's description, its ID, or both: give at least one
/// of `--description` and `--new-workspace-id`. Find the workspace by
/// `--workspace-id`, `--src` or both; with neither, it is the one in the
/// current directory. A directory that is not registered yet is registered
/// first, unless the update fails. Runs made before keep the ID they were
/// made with.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Set the description of the workspace in the directory `routing`, and
    register it if it is not registered yet.

      $ fico decision local workspace update --src ./routing \\
          --description \"Routing model\"

  - Change the ID of the workspace `routing` to `routing-v2`.

      $ fico decision local workspace update --workspace-id routing \\
          --new-workspace-id routing-v2
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    workspace: LocalWorkspace,
    /// New description of the workspace.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    // A field that the command sets, so it reads no env var.
    /// New ID of the workspace, which no other workspace may have.
    #[arg(long, value_name = "NEW_WORKSPACE_ID")]
    new_workspace_id: Option<String>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision local workspace update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let params = WorkspaceUpdateParams {
            description: self.description,
            new_workspace_id: self.new_workspace_id,
        };
        let workspace = self.workspace.reference();
        let local = configuration::local()?;
        // The update registers a directory that is not registered yet, in
        // the same change, without saying so: the check before it tells.
        let registered = local.workspace_registered(&workspace).await?;
        message::in_progress(
            quiet,
            &format!("Updating workspace `{}`...", self.workspace.name()),
        );
        let result = local.update_workspace(&workspace, params).await?;
        if !registered {
            message::info(
                quiet,
                &format!(
                    "Workspace at `{}` registered locally with ID `{}`.",
                    result.src.display(),
                    result.workspace_id
                ),
            );
        }
        message::success(
            quiet,
            &format!("Updated workspace `{}`.", result.workspace_id),
        );
        commands::json(result)
    }
}
