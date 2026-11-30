//! `fico decision local`: workspaces and runs on this machine.

use clap::Subcommand;
use fico_sdk::decision::LocalWorkspaceRef;
use serde_json::Value;

use crate::Result;
use crate::message;

pub(crate) mod run;
pub(crate) mod workspace;

/// Interact with local workspaces and make runs.
///
/// Local workspaces are directories with a `workspace.yaml` on this
/// machine, listed in the local registry of the FICO home. Their runs
/// execute here, and their results stay in the workspace, in `.fico/runs`.
#[derive(Subcommand)]
pub(crate) enum Local {
    #[command(subcommand)]
    Run(run::Run),
    #[command(subcommand)]
    Workspace(workspace::Workspace),
}

impl Local {
    /// Runs the `fico decision local` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Local::Run(command) => command.run().await,
            Local::Workspace(command) => command.run().await,
        }
    }
}

/// Prints 💡 when the SDK has just registered `workspace`. `registered` is
/// the flag that the SDK's result carries, such as
/// `RunCreated::workspace_registered`: the SDK registers a workspace only
/// when a run starts in it, and the other calls find it by `--src` without
/// registering it.
pub(crate) async fn registered_now(
    local: &fico_sdk::decision::local::Local,
    workspace: &LocalWorkspaceRef,
    registered: bool,
    quiet: bool,
) {
    if !registered || quiet {
        return;
    }
    // The run has started already, so a failed read only drops the line.
    if let Ok(entry) = local.get_workspace(workspace).await {
        message::info(
            quiet,
            &format!(
                "Workspace at `{}` registered locally with ID `{}`.",
                entry.src.display(),
                entry.workspace_id
            ),
        );
    }
}
