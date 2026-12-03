//! `fico decision platform build`: the builds of a workspace.

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{BuildCreateParams, BuildUpdateParams};
use serde_json::{Value, json};

use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Quiet, Workspace, Yes};
use crate::{Error, Result};

/// Create and manage the builds of a workspace.
///
/// A build is a snapshot of a workspace's code at a point in time: the
/// binary that a push uploaded. Builds track the changes to the decision
/// model; think of them as git tags for a workspace. An environment runs a
/// build.
#[derive(Subcommand)]
pub(crate) enum Build {
    Create(Create),
    Delete(Delete),
    Exists(Exists),
    Get(Get),
    List(List),
    Update(Update),
}

impl Build {
    /// Runs the `fico decision platform build` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Build::Create(command) => command.run().await,
            Build::Delete(command) => command.run().await,
            Build::Exists(command) => command.run().await,
            Build::Get(command) => command.run().await,
            Build::List(command) => command.run().await,
            Build::Update(command) => command.run().await,
        }
    }
}

/// `--workspace-id` and `--build-id`, which address a build.
#[derive(Debug, Args)]
pub(crate) struct Address {
    #[command(flatten)]
    workspace: Workspace,
    /// ID of the build.
    #[arg(long, short = 'b', env = "FICO_BUILD_ID", value_name = "BUILD_ID")]
    build_id: String,
}

/// Create a build from the workspace's latest pushed binary.
///
/// The build keeps the binary that the workspace's last push uploaded, so
/// that an environment can run it even after later pushes. Without
/// `--build-id`, the ID is generated, and without `--name`, the name is the
/// ID.
///
/// With `--exist-ok`, the command returns the build with that ID if it
/// already exists, instead of failing. Scripts use it to make sure that a
/// build exists, whether or not an earlier run created it.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create a build of the workspace `hare`, with a generated ID.

      $ fico decision platform build create --workspace-id hare

  - Create the build `v1` of the workspace `hare`, with a name and a
    description.

      $ fico decision platform build create --workspace-id hare --build-id v1 \\
          --name \"v1.0.0\" --description \"First release\"

  - Create the build `v1` of the workspace `hare`, or get it if it already
    exists.

      $ fico decision platform build create --workspace-id hare --build-id v1 \\
          --exist-ok
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    // The ID that the command creates, so it reads no env var.
    /// ID of the build.
    #[arg(long, short = 'b', value_name = "BUILD_ID")]
    build_id: Option<String>,
    /// Name of the build.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the build.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Return it if it already exists, instead of failing. Needs its ID.
    #[arg(long)]
    exist_ok: bool,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform build create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        let params = BuildCreateParams {
            build_id: self.build_id,
            name: self.name,
            description: self.description,
            exist_ok: self.exist_ok,
        };
        let build = params.build_id.clone();
        message::in_progress(self.quiet.quiet, "Creating build...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .create_build(&workspace, params)
            .await
            .map_err(|error| {
                let missing = format!("Workspace `{workspace}` was not found.");
                match (commands::not_found(error, &missing), &build) {
                    (Error::Sdk(error), Some(build)) => commands::already_exists(
                        error,
                        &format!("Build `{build}` of workspace `{workspace}` already exists."),
                    ),
                    (error, _) => error,
                }
            })?;
        match self.exist_ok {
            true => message::success(
                self.quiet.quiet,
                &format!("Build `{}` is ready.", result.build_id),
            ),
            false => message::success(
                self.quiet.quiet,
                &format!("Created build `{}`.", result.build_id),
            ),
        };
        commands::json(result)
    }
}

/// Delete a build.
///
/// This cannot be undone. In a terminal, the command asks first; `--yes`
/// skips the question, and is required without a terminal.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the build `v1` of the workspace `hare`, after confirming it.

      $ fico decision platform build delete --workspace-id hare --build-id v1

  - Delete the build `v1` of the workspace `hare` without asking for
    confirmation.

      $ fico decision platform build delete --workspace-id hare --build-id v1 \\
          --yes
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
    /// Runs `fico decision platform build delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            build_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let question =
            format!("Delete build `{build_id}` of workspace `{workspace}`? This cannot be undone.");
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete build `{build_id}` of workspace `{workspace}`."),
            );
            return Ok(commands::declined());
        }
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        platform
            .delete_build(&workspace, &build_id)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!("Build `{build_id}` of workspace `{workspace}` was not found."),
                )
            })?;
        message::success(self.quiet.quiet, &format!("Deleted build `{build_id}`."));
        Ok(commands::done())
    }
}

/// Check whether a build exists.
///
/// Prints `{"exists": true}` when it does. When it doesn't, it prints
/// `{"exists": false}` and exits with 1, so that scripts can test it. Any
/// other error also exits with 1, and prints nothing on stdout.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Check whether the build `v1` of the workspace `hare` exists.

      $ fico decision platform build exists --workspace-id hare --build-id v1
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
    /// Runs `fico decision platform build exists`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            build_id,
        } = self.address;
        message::in_progress(
            self.quiet.quiet,
            &format!("Checking whether build `{build_id}` exists..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace.workspace_id, self.quiet.quiet)
            .await?;
        let exists = platform
            .build_exists(&workspace.workspace_id, &build_id)
            .await?;
        // Exit 1 when it doesn't.
        match exists {
            true => Ok(json!({"exists": true})),
            false => Err(Error::No(json!({"exists": false}))),
        }
    }
}

/// Get a build.
///
/// Prints the build: its name and description, when it was created, and
/// its binary, with what the binary needs to run, such as its runtime and
/// its options.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the build `v1` of the workspace `hare`.

      $ fico decision platform build get --workspace-id hare --build-id v1

  - Get the build `v1` of the workspace `hare`, and save it to `v1.json`.

      $ fico decision platform build get --workspace-id hare --build-id v1 \\
          --output v1.json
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
    /// Runs `fico decision platform build get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            build_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        message::in_progress(self.quiet.quiet, &format!("Getting build `{build_id}`..."));
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .get_build(&workspace, &build_id)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!("Build `{build_id}` of workspace `{workspace}` was not found."),
                )
            })?;
        commands::json(result)
    }
}

/// List the builds of a workspace.
///
/// Prints every build of the workspace, as a JSON array. The command reads
/// every page of the list.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the builds of the workspace `hare`.

      $ fico decision platform build list --workspace-id hare

  - List the builds of the workspace `hare`, and save them to `builds.json`.

      $ fico decision platform build list --workspace-id hare \\
          --output builds.json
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
    /// Runs `fico decision platform build list`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        message::in_progress(self.quiet.quiet, "Listing builds...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform.list_builds(&workspace).await.map_err(|error| {
            commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
        })?;
        commands::json(result)
    }
}

/// Update a build.
///
/// Changes the name or the description of the build, and keeps everything
/// else as it is. Set at least one of them. A build's binary can't be
/// changed: push the workspace and create another build instead.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the build `v1` of the workspace `hare`.

      $ fico decision platform build update --workspace-id hare --build-id v1 \\
          --name \"v1.0.1\"

  - Describe the build `v1` of the workspace `hare`.

      $ fico decision platform build update --workspace-id hare --build-id v1 \\
          --description \"First release\"

  - Rename and describe the build `v1` of the workspace `hare`.

      $ fico decision platform build update --workspace-id hare --build-id v1 \\
          --name \"v1.0.1\" --description \"First release, with fixes\"
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// Name of the build.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the build.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform build update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Address {
            workspace,
            build_id,
        } = self.address;
        let workspace = workspace.workspace_id;
        let params = BuildUpdateParams {
            name: self.name,
            description: self.description,
        };
        message::in_progress(self.quiet.quiet, &format!("Updating build `{build_id}`..."));
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .update_build(&workspace, &build_id, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!("Build `{build_id}` of workspace `{workspace}` was not found."),
                )
            })?;
        message::success(self.quiet.quiet, &format!("Updated build `{build_id}`."));
        commands::json(result)
    }
}
