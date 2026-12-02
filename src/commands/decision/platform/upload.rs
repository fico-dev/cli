//! `fico decision platform upload`: presigned upload URLs.

use clap::{Args, Subcommand};
use serde_json::Value;

use crate::Result;
use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Quiet, Workspace};

/// Create temporary upload URLs for workspaces.
///
/// When data is too large, or you are working with several files, upload it
/// to a presigned upload URL, with `fico decision platform data upload`,
/// then start a run or create a managed input from its upload ID.
#[derive(Subcommand)]
pub(crate) enum Upload {
    Create(Create),
}

impl Upload {
    /// Runs the `fico decision platform upload` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Upload::Create(command) => command.run().await,
        }
    }
}

/// Create a presigned URL to upload a large input or a file to.
///
/// Prints `{"upload_id": …, "upload_url": …}`. Upload the data to the
/// `upload_url` with `fico decision platform data upload --upload-url`, then
/// use the `upload_id`: start a run on it with `fico decision platform run
/// create --upload-id`, or create a managed input from it with `fico decision
/// platform managed-input create --upload-id`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create an upload URL in the workspace `hare`.

      $ fico decision platform upload create --workspace-id hare

  - Create an upload URL, and save it to `upload.json`.

      $ fico decision platform upload create --workspace-id hare \\
          --output upload.json
",
)]
pub(crate) struct Create {
    #[command(flatten)]
    workspace: Workspace,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform upload create`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(self.quiet.quiet, "Creating upload...");
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &self.workspace.workspace_id, self.quiet.quiet)
            .await?;
        let result = platform.create_upload(&self.workspace.workspace_id).await?;
        message::success(
            self.quiet.quiet,
            &format!("Created upload `{}`.", result.upload_id),
        );
        commands::json(result)
    }
}
