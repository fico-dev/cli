//! `fico decision platform data`: uploads to presigned URLs.

use std::path::PathBuf;

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::DataUploadParams;
use serde_json::Value;

use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Quiet, RunInput};
use crate::{Error, Result};

/// Upload data for workspaces.
///
/// When data is too large (over 5 MiB), or in the `multi-file` content
/// format, upload it with this command. It needs a presigned upload URL: the
/// `upload_url` that `fico decision platform upload create` returns.
#[derive(Subcommand)]
pub(crate) enum Data {
    Upload(UploadData),
}

impl Data {
    /// Runs the `fico decision platform data` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Data::Upload(command) => command.run().await,
        }
    }
}

/// Upload data or files to an upload URL.
///
/// Uploads `--input` to `--upload-url`, the `upload_url` that `fico decision
/// platform upload create` returns: a file is sent as its bytes, such as a
/// JSON file or a tar.gz, and a directory as a tar.gz of its files. Without
/// `--input`, the JSON on stdin is uploaded. Then use the upload's
/// `upload_id`, e.g. with `fico decision platform run create --upload-id`.
#[derive(Args)]
#[command(
    name = "upload",
    args = options::general(),
    after_long_help = "\
Examples:

  - Upload `input.json` to an upload URL.

      $ fico decision platform data upload \\
          --upload-url \"https://example.com/upload?signature=abc\" \\
          --input input.json

  - Upload the files in `inputs`, as a tar.gz, to an upload URL.

      $ fico decision platform data upload \\
          --upload-url \"https://example.com/upload?signature=abc\" --input inputs

  - Upload the JSON on stdin to an upload URL.

      $ cat input.json | fico decision platform data upload \\
          --upload-url \"https://example.com/upload?signature=abc\"
",
)]
pub(crate) struct UploadData {
    /// Presigned URL to upload to, from `fico decision platform upload
    /// create`.
    #[arg(long, short = 'u', value_name = "URL")]
    upload_url: String,
    /// Input: a JSON file, a tar.gz or a directory of files. Without it, a
    /// JSON input is read from stdin when stdin is not a terminal.
    #[arg(long, short = 'i', value_name = "FILE_OR_DIR")]
    input: Option<PathBuf>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl UploadData {
    /// Runs `fico decision platform data upload`.
    pub(crate) async fn run(self) -> Result<Value> {
        let input = options::run_input(self.input, false)?;
        if input == RunInput::default() {
            return Err(Error::Failed(
                "Input data must be provided with `--input` or stdin.".to_owned(),
            ));
        }
        let params = DataUploadParams {
            upload_url: self.upload_url,
            data: input.input,
            data_file: input.input_file,
            data_dir: input.input_dir,
            bytes: None,
        };
        message::in_progress(self.quiet.quiet, "Uploading data...");
        configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .upload_data(params)
            .await?;
        message::success(self.quiet.quiet, "Uploaded the data.");
        Ok(commands::done())
    }
}
