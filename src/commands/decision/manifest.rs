//! `fico decision manifest`: `workspace.yaml` manifests.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fico_sdk::decision::manifest::{self, ManifestInitParams, ManifestValidateParams};
use fico_sdk::decision::{ContentFormat, ManifestType};
use serde::Serialize;
use serde_json::Value;

use crate::commands;
use crate::message;
use crate::options::{self, Quiet};
use crate::{Error, Result};

/// Manage `workspace.yaml` manifests.
///
/// A workspace's manifest, `workspace.yaml`, says how to build and run its
/// decision model: its type and runtime, its content format, its files and
/// its options. `fico decision manifest init` writes a sample one, and `fico
/// decision manifest validate` checks one.
#[derive(Subcommand)]
pub(crate) enum Manifest {
    Init(Init),
    Validate(Validate),
}

impl Manifest {
    /// Runs the `fico decision manifest` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Manifest::Init(command) => command.run().await,
            Manifest::Validate(command) => command.run().await,
        }
    }
}

/// Write a sample `workspace.yaml` manifest.
///
/// Writes the sample manifest of a workspace's type and content format, with
/// or without sample options, into a directory, which is created if it does
/// not exist, and prints the path of the file. In a terminal, it asks for
/// each of `--manifest-type`, `--content-format`, `--workspace-dir` and
/// `--with-options` that is not given; without one, it uses their defaults.
/// A `workspace.yaml` already in the directory is replaced only with
/// `--overwrite`, or in a terminal when you answer yes to replacing it.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Write the manifest in the current directory, with the answers to the
    questions in a terminal, or with the defaults (python, json, with options)
    without one.

      $ fico decision manifest init

  - Write the manifest of a Go workspace with multi-file input and output in the
    directory `routing`, which is created if it does not exist.

      $ fico decision manifest init --manifest-type go \\
          --content-format multi-file --workspace-dir ./routing

  - Write the manifest without sample options.

      $ fico decision manifest init --no-with-options

  - Replace the `workspace.yaml` in the directory `routing` without asking.

      $ fico decision manifest init --workspace-dir ./routing --overwrite
",
)]
pub(crate) struct Init {
    /// Type of the workspace: its language, or a prebuilt binary. Defaults to
    /// `python`.
    #[arg(long, value_name = "TYPE", value_parser = options::manifest_type())]
    manifest_type: Option<ManifestType>,
    /// Content format of the input and output. Defaults to `json`.
    #[arg(long, short = 'c', value_name = "FORMAT", value_parser = options::content_format())]
    content_format: Option<ContentFormat>,
    /// Directory to write the `workspace.yaml` into, created if it does not
    /// exist. A leading `~` is the home directory. Defaults to the current
    /// directory.
    #[arg(long, value_name = "DIR")]
    workspace_dir: Option<PathBuf>,
    /// Add sample options (parameters) to the manifest, as by default.
    #[arg(long, conflicts_with = "no_with_options")]
    with_options: bool,
    /// Write the manifest without sample options.
    #[arg(long)]
    no_with_options: bool,
    /// Replace a `workspace.yaml` that is already in the directory. Without
    /// it, the command asks first in a terminal, and fails without one.
    #[arg(long)]
    overwrite: bool,
    #[command(flatten)]
    quiet: Quiet,
}

impl Init {
    /// Runs `fico decision manifest init`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let defaults = ManifestInitParams::default();
        let ask = message::can_ask();
        let manifest_type = match self.manifest_type {
            Some(manifest_type) => manifest_type,
            None if ask => {
                let types = [
                    ManifestType::Python,
                    ManifestType::Go,
                    ManifestType::Java,
                    ManifestType::Binary,
                ];
                let items = vec![
                    "python".to_owned(),
                    "go".to_owned(),
                    "java".to_owned(),
                    "binary".to_owned(),
                ];
                let default = types
                    .iter()
                    .position(|t| *t == defaults.manifest_type)
                    .unwrap_or(0);
                let question = "What is the type (language) of your workspace?";
                types[message::choice(question, items, default).await?]
            }
            None => defaults.manifest_type,
        };
        let content_format = match self.content_format {
            Some(content_format) => content_format,
            None if ask => {
                let formats = [ContentFormat::Json, ContentFormat::MultiFile];
                let items = vec![
                    "json: JSON format, utf-8 encoded. JSON is read from stdin and written to \
                     stdout."
                        .to_owned(),
                    "multi-file: Multi-file format. Read/write one or more files from/to disk \
                     (a directory)."
                        .to_owned(),
                ];
                let default = formats
                    .iter()
                    .position(|f| *f == defaults.content_format)
                    .unwrap_or(0);
                let question = "What is the I/O (input/output) content format of your workspace?";
                formats[message::choice(question, items, default).await?]
            }
            None => defaults.content_format,
        };
        let workspace_dir = match self.workspace_dir {
            Some(dir) => Some(dir),
            None if ask => {
                let question = "In which directory would you like to initialize the manifest?";
                Some(PathBuf::from(message::text(question, ".").await?))
            }
            None => None,
        };
        let with_options = match options::either(self.with_options, self.no_with_options) {
            Some(with_options) => with_options,
            None if ask => {
                let question = "Would you like to add options (parameters) to your manifest?";
                let items = vec!["Yes".to_owned(), "No".to_owned()];
                let default = usize::from(!defaults.with_options);
                message::choice(question, items, default).await? == 0
            }
            None => defaults.with_options,
        };
        // The file that the SDK writes, unless `--workspace-dir` starts with
        // `~`, which only the SDK expands.
        let manifest = workspace_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("workspace.yaml");
        let mut overwrite = self.overwrite;
        if !overwrite && ask && manifest.exists() {
            let question = format!("Replace `{}`?", manifest.display());
            if !message::confirmation(&question, false).await? {
                let text = format!("Did not replace `{}`.", manifest.display());
                message::info(quiet, &text);
                return Ok(commands::declined());
            }
            overwrite = true;
        }
        let params = ManifestInitParams {
            workspace_dir,
            manifest_type,
            content_format,
            with_options,
            overwrite,
        };
        let path = manifest::init(params)
            .await
            .map_err(|error| already_exists(error, &manifest))?;
        let text = format!(
            "`{}`, `{}` manifest initialized at `{}`, {} options.",
            wire(manifest_type),
            wire(content_format),
            path.display(),
            if with_options { "with" } else { "without" },
        );
        message::success(quiet, &text);
        commands::json(path)
    }
}

/// The error of `manifest::init`, with the command's own text when the SDK
/// refuses to replace the `workspace.yaml` at `manifest`, or at the path the
/// SDK made of it by expanding a leading `~`. A file where the directory
/// should be fails the same way, and keeps the SDK's text.
fn already_exists(error: fico_sdk::Error, manifest: &Path) -> Error {
    let expected = manifest.strip_prefix("~").unwrap_or(manifest);
    let text = match &error {
        fico_sdk::Error::Io { path, source, .. }
            if source.kind() == ErrorKind::AlreadyExists && path.ends_with(expected) =>
        {
            format!(
                "`{}` already exists. Use `--overwrite` to replace it.",
                path.display()
            )
        }
        _ => return Error::Sdk(error),
    };
    Error::Described { text, error }
}

/// The name of the SDK's enum `value` on the wire, such as `multi-file`.
fn wire(value: impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(name)) => name,
        _ => String::new(),
    }
}

/// Check that a `workspace.yaml` manifest is valid.
///
/// Reads the `workspace.yaml` in a directory, checks it, and prints it as
/// JSON, with the defaults filled in, such as the input and output locations
/// of the `multi-file` content format. It reports the first problem it finds.
/// It does not check that the files the manifest lists exist: runs and
/// pushes do.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Check the manifest in the current directory.

      $ fico decision manifest validate

  - Check the manifest in the directory `routing`, and save it, with its
    defaults, to `manifest.json`.

      $ fico decision manifest validate --workspace-dir ./routing \\
          --output manifest.json
",
)]
pub(crate) struct Validate {
    /// Directory that holds the `workspace.yaml`. A leading `~` is the home
    /// directory. Defaults to the current directory.
    #[arg(long, value_name = "DIR")]
    workspace_dir: Option<PathBuf>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Validate {
    /// Runs `fico decision manifest validate`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = ManifestValidateParams {
            workspace_dir: self.workspace_dir,
        };
        message::in_progress(self.quiet.quiet, "Validating the manifest...");
        let result = manifest::validate(params).await?;
        message::success(self.quiet.quiet, "The manifest is valid.");
        commands::json(result)
    }
}
