//! `fico decision init`: the guided tutorial.

use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use clap::Args;
use fico_sdk::Client;
use fico_sdk::config::{self, Env, NamedProfile};
use fico_sdk::decision::local::{
    Local, RunCreateParams as LocalRunParams, WorkspaceRegisterParams, WorkspaceSyncParams,
};
use fico_sdk::decision::manifest::{self, ManifestInitParams, ManifestValidateParams};
use fico_sdk::decision::platform::{
    Platform, RunCreateParams as PlatformRunParams, WorkspacePushParams,
};
use fico_sdk::decision::{
    ContentFormat, LocalWorkspace, LocalWorkspaceRef, ManifestType, PollingOptions,
};
use flate2::read::MultiGzDecoder;
use serde::Serialize;
use serde_json::{Value, json};

use super::local::{run as local_run, workspace as local_workspace};
use super::platform::run as platform_run;
use super::platform::workspace::{PushFlow, Terminal};
use crate::commands::configuration::{self, CreateParams};
use crate::commands::{self};
use crate::message;
use crate::options;
use crate::{Error, Result};

/// The examples repository, as `<owner>/<repo>`.
const EXAMPLES_REPO: &str = "nextmv-io/community-apps";
/// The branch of [`EXAMPLES_REPO`] that the examples come from.
const EXAMPLES_BRANCH: &str = "develop";
/// The longest wait for each part of the examples' download.
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Get started with the FICO CLI, in a guided tutorial.
///
/// The tutorial asks how you want to start: from an example of the FICO
/// examples repository, which it downloads into a new directory, or from
/// your own model, for which it writes a `workspace.yaml` manifest. It
/// registers the directory as a local workspace. Then it guides you through
/// a run of the workspace on this machine, the configuration of a profile,
/// a sync of the local runs with the FICO platform, a push of the workspace
/// to the platform and a run there, and prints the `fico` command of each
/// step.
///
/// It asks every question, so it needs a terminal: without one, it fails.
/// Each step after the workspace's asks first: declining one ends the
/// tutorial there, and a step that fails ends it with exit 1, after listing
/// the commands that ran. At the end, it prints a summary on stdout: the
/// workspace, what the other steps created, and the commands of the steps.
#[derive(Args)]
#[command(
    args = [options::debug()],
    after_long_help = "\
Examples:

  - Start the tutorial.

      $ fico decision init
",
)]
pub(crate) struct Init {}

impl Init {
    /// Runs `fico decision init`.
    pub(crate) async fn run(self) -> Result<Value> {
        let Init {} = self;
        if !message::can_ask() {
            return Err(Error::Failed(
                "`fico decision init` is an interactive tutorial. Run it in a terminal.".to_owned(),
            ));
        }
        let mut tutorial = Tutorial::default();
        message::banner();
        if !welcome().await? {
            message::info(
                false,
                "You can run `fico decision init` at any time to get started.",
            );
            return Ok(commands::declined());
        }
        let workspace = match ask_template().await? {
            Template::Example(example) => {
                let question = "Where would you like to create the workspace?";
                let destination = ask_destination(question).await?;
                create_from_example(&mut tutorial, example, &destination).await?
            }
            Template::Existing => {
                let manifest_type = ask_type().await?;
                let content_format = ask_content_format().await?;
                let question = "What is the path to your existing model?";
                let dir = ask_destination(question).await?;
                let created =
                    create_from_existing(&mut tutorial, manifest_type, content_format, &dir)
                        .await?;
                match created {
                    Some(workspace) => workspace,
                    None => return Ok(commands::declined()),
                }
            }
        };
        tutorial.workspace = Some(workspace);
        match steps(&mut tutorial).await {
            Ok(true) => {
                message::message(
                    false,
                    "🚀",
                    "Congratulations! You've completed the FICO CLI tutorial. These are the \
                     commands of each step:",
                );
                tutorial.list();
                tutorial.end()
            }
            Ok(false) => {
                message::info(false, "Here are the commands that ran so far:");
                tutorial.list();
                tutorial.end()
            }
            Err(Error::Interrupted) => Err(Error::Interrupted),
            Err(error) => {
                crate::error::report(error);
                message::info(
                    false,
                    "The tutorial was not completed. You can run `fico decision init` at any time.",
                );
                message::info(false, "Here are the commands that ran so far:");
                tutorial.list();
                Err(Error::Reported)
            }
        }
    }
}

/// What the tutorial did: the result of each step, and the commands that
/// do what the steps did, which the summary lists.
#[derive(Debug, Default, Serialize)]
struct Tutorial {
    /// The directory of the workspace of step 6, as the user gave it, so
    /// that the commands work from the current directory, which the CLI
    /// never changes. Not in the summary, whose `workspace` has its
    /// absolute path.
    #[serde(skip)]
    src: PathBuf,
    /// The workspace of step 6.
    workspace: Option<LocalWorkspace>,
    /// The local run of step 7.
    local_run: Option<Value>,
    /// The platform workspace of step 10.
    platform_workspace: Option<Value>,
    /// The build of step 11.
    build: Option<Value>,
    /// The environment of step 11.
    environment: Option<Value>,
    /// The platform run of step 12.
    platform_run: Option<Value>,
    /// The commands that do what the steps did, in order.
    commands: Vec<Step>,
}

/// A command that does what a step did.
#[derive(Debug, Serialize)]
struct Step {
    /// What the command does, e.g. "Register the workspace".
    explanation: String,
    /// The command, e.g. `fico decision local workspace register --src
    /// python-hello-world`.
    command: String,
}

impl Tutorial {
    /// Records `command`, which does what a step did.
    fn record(&mut self, explanation: &str, command: String) {
        self.commands.push(Step {
            explanation: explanation.to_owned(),
            command,
        });
    }

    /// Prints the commands that the steps recorded, one indented line each.
    fn list(&self) {
        for step in &self.commands {
            let text = format!("- {}: `{}`", step.explanation, step.command);
            message::indented(false, &text);
        }
    }

    /// The end of the tutorial: an empty line and ✨ "Happy optimizing!" on
    /// stderr, then the summary, for stdout.
    fn end(self) -> Result<Value> {
        eprintln!();
        message::message(false, "✨", "Happy optimizing!");
        commands::json(self)
    }
}

/// Step 1: whether the user wants to start.
async fn welcome() -> Result<bool> {
    let question = "Welcome to the FICO CLI! This tutorial guides you through your first steps.";
    let items = vec!["🚀 Let's go!".to_owned(), "Maybe later.".to_owned()];
    Ok(message::choice(question, items, 0).await? == 0)
}

/// How the workspace starts.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Template {
    /// An example of the examples repository, by its folder's name.
    Example(&'static str),
    /// The user's own model.
    Existing,
}

/// Step 2: how the user wants to start.
async fn ask_template() -> Result<Template> {
    let templates = [
        Template::Example("python-hello-world"),
        Template::Example("python-xpress-knapsack"),
        Template::Existing,
    ];
    let question = "How do you want to start?";
    let items = vec![
        "Example - hello world: A simple example to get started with the basics of the FICO CLI."
            .to_owned(),
        "Example - knapsack with FICO® Xpress: A knapsack problem, solved with the FICO® Xpress \
         optimizer."
            .to_owned(),
        "Existing model: I already have a model and want to make it work with the FICO CLI."
            .to_owned(),
    ];
    Ok(templates[message::choice(question, items, 0).await?])
}

/// Step 3, for existing code: the type of the workspace.
async fn ask_type() -> Result<ManifestType> {
    let types = [
        ManifestType::Python,
        ManifestType::Go,
        ManifestType::Java,
        ManifestType::Binary,
    ];
    let question = "Which type (language) do you want to work with?";
    let items = vec![
        "python".to_owned(),
        "go".to_owned(),
        "java".to_owned(),
        "binary".to_owned(),
    ];
    Ok(types[message::choice(question, items, 0).await?])
}

/// Step 4, for existing code: the content format of the input and output.
async fn ask_content_format() -> Result<ContentFormat> {
    let formats = [ContentFormat::Json, ContentFormat::MultiFile];
    let question = "Which input and output content format do you prefer?";
    let items = vec![
        "json: JSON format, utf-8 encoded. JSON is read from stdin and written to stdout."
            .to_owned(),
        "multi-file: Multi-file format. Read/write one or more files from/to disk (a directory)."
            .to_owned(),
    ];
    Ok(formats[message::choice(question, items, 0).await?])
}

/// Step 5: the directory to create the workspace in, or of the existing
/// model. An empty answer is `.`, and a leading `~` is the home directory:
/// an answer is not expanded by a shell.
async fn ask_destination(question: &str) -> Result<PathBuf> {
    let answer = message::text(question, ".").await?;
    let answer = answer.trim();
    let path = PathBuf::from(if answer.is_empty() { "." } else { answer });
    Ok(expand_home(path, std::env::home_dir()))
}

/// `path` with a leading `~` component replaced by `home`, as the SDK
/// expands the paths of the manifest commands.
fn expand_home(path: PathBuf, home: Option<PathBuf>) -> PathBuf {
    match (path.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path,
    }
}

/// `path` quoted for a POSIX shell, for the commands the summary lists.
fn quote(path: &Path) -> String {
    shell_words::quote(&path.to_string_lossy()).into_owned()
}

/// Step 6, for an example: downloads it into a new directory in
/// `destination`, adds its `workspace.yaml` and registers it. The new
/// directory is removed when a step after its creation fails.
async fn create_from_example(
    tutorial: &mut Tutorial,
    example: &'static str,
    destination: &Path,
) -> Result<LocalWorkspace> {
    message::in_progress(false, &format!("Downloading example `{example}`..."));
    let tarball = download().await?;
    let dir = claim_dir(destination, example)?;
    let created = RemoveOnDrop(Some(dir.clone()));
    unpack(&tarball, example, &dir)?;
    add_manifest(&dir).await?;
    let params = WorkspaceRegisterParams {
        src: dir.clone(),
        workspace_id: None,
        description: Some(format!(
            "Workspace initialized from example `{example}` with the FICO CLI."
        )),
    };
    let workspace = configuration::local()?.register_workspace(params).await?;
    created.keep();
    tutorial.src = dir.clone();
    message::success(
        false,
        &format!(
            "Created workspace `{}` from example `{example}` at `{}`.",
            workspace.workspace_id,
            workspace.src.display()
        ),
    );
    tutorial.record(
        "Register the workspace",
        format!(
            "fico decision local workspace register --src {}",
            quote(&dir)
        ),
    );
    Ok(workspace)
}

/// Downloads the tarball of the examples repository, without a token.
async fn download() -> Result<Vec<u8>> {
    let url =
        format!("https://codeload.github.com/{EXAMPLES_REPO}/tar.gz/refs/heads/{EXAMPLES_BRANCH}");
    // The SDK's message names the URL; the innermost cause says why.
    let failed = |error: fico_sdk::Error| {
        let cause =
            std::iter::successors(std::error::Error::source(&error), |cause| cause.source())
                .last()
                .map_or_else(|| error.to_string(), ToString::to_string);
        Error::Failed(format!(
            "Could not download the examples from `{url}`: {cause}."
        ))
    };
    let client = Client::builder(&url)
        .read_timeout(DOWNLOAD_READ_TIMEOUT)
        .build()
        .map_err(failed)?;
    let response = client.get("").send().await.map_err(failed)?;
    Ok(response.into_bytes())
}

/// Creates the new directory of `example` in `destination`, which is
/// created if it does not exist: `<example>`, else the first of
/// `<example>-1`, `<example>-2`, … that does not exist.
fn claim_dir(destination: &Path, example: &str) -> Result<PathBuf> {
    let failed = |path: &Path, error: io::Error| {
        Error::Failed(format!("Could not create `{}`: {error}.", path.display()))
    };
    fs::create_dir_all(destination).map_err(|e| failed(destination, e))?;
    let mut n = 0;
    loop {
        let dir = match n {
            0 => destination.join(example),
            n => destination.join(format!("{example}-{n}")),
        };
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(error) => return Err(failed(&dir, error)),
        }
    }
}

/// A directory that is removed when this is dropped, unless it is kept:
/// the new directory of an example, until it is registered. A failure, or
/// Ctrl-C, which drops the command, removes it.
struct RemoveOnDrop(Option<PathBuf>);

impl RemoveOnDrop {
    /// Keeps the directory.
    fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Unpacks the folder `example` of the examples' `tarball` into `dir`,
/// without the folder itself. The tarball has one top folder, with the
/// examples in it; every entry outside `<top>/<example>/` is skipped. It
/// checks every entry of the folder first, and refuses links, special
/// files, absolute paths and `..`, so it writes nothing outside `dir`.
fn unpack(tarball: &[u8], example: &str, dir: &Path) -> Result<()> {
    let mut found = false;
    each_entry(tarball, example, |path, kind, _| {
        found = true;
        let problem = if !stays_inside(path) {
            "is outside the example's folder"
        } else if kind.is_symlink() || kind.is_hard_link() {
            "is a link"
        } else if !(kind.is_file() || kind.is_dir()) {
            "is not a file or directory"
        } else {
            return Ok(());
        };
        Err(Error::Failed(format!(
            "The download of example `{example}` is not valid: `{}` {problem}.",
            path.display()
        )))
    })?;
    if !found {
        return Err(Error::Failed(format!(
            "The examples do not have example `{example}`."
        )));
    }
    let failed = |path: &Path, error: io::Error| {
        Error::Failed(format!("Could not write `{}`: {error}.", path.display()))
    };
    each_entry(tarball, example, |path, kind, content| {
        let target = dir.join(path);
        if kind.is_dir() {
            return fs::create_dir_all(&target).map_err(|e| failed(&target, e));
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| failed(parent, e))?;
        }
        let mut file = fs::File::create_new(&target).map_err(|e| failed(&target, e))?;
        io::copy(content, &mut file).map_err(|e| failed(&target, e))?;
        Ok(())
    })
}

/// Calls `visit` with each entry of `tarball` in the folder `example` of
/// its top folder: its path in that folder, its kind and its content.
/// Metadata entries, such as `git archive`'s comment, are skipped.
fn each_entry(
    tarball: &[u8],
    example: &str,
    mut visit: impl FnMut(&Path, tar::EntryType, &mut dyn Read) -> Result<()>,
) -> Result<()> {
    let malformed = |error: io::Error| {
        Error::Failed(format!(
            "The download of example `{example}` is not a valid tar.gz: {error}."
        ))
    };
    let mut archive = tar::Archive::new(MultiGzDecoder::new(tarball));
    for entry in archive.entries().map_err(malformed)? {
        let mut entry = entry.map_err(malformed)?;
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions()
            || kind.is_pax_local_extensions()
            || kind.is_gnu_longname()
            || kind.is_gnu_longlink()
        {
            continue;
        }
        let path = entry.path().map_err(malformed)?.into_owned();
        if let Some(path) = in_example(&path, example) {
            visit(&path, kind, &mut entry)?;
        }
    }
    Ok(())
}

/// The path of `path` in the folder `example` of the tarball's top folder,
/// or `None` when it is not in it, or is the folder itself.
fn in_example(path: &Path, example: &str) -> Option<PathBuf> {
    let mut components = path.components();
    match components.next()? {
        Component::Normal(_) => {}
        _ => return None,
    }
    match components.next()? {
        Component::Normal(name) if name == example => {}
        _ => return None,
    }
    let rest = components.as_path();
    (!rest.as_os_str().is_empty()).then(|| rest.to_owned())
}

/// Whether `path` is relative and has no `..`, so that joining it to a
/// directory stays inside that directory.
fn stays_inside(path: &Path) -> bool {
    path.components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

/// Adds the `workspace.yaml` of the example in `dir`, from its `app.yaml`,
/// which it keeps, and lists `app.yaml` in its `files`: the examples read
/// their options from `app.yaml`.
async fn add_manifest(dir: &Path) -> Result<()> {
    let app = dir.join("app.yaml");
    let path = dir.join("workspace.yaml");
    tokio::fs::copy(&app, &path).await.map_err(|error| {
        Error::Failed(format!(
            "Could not copy `{}` to `{}`: {error}.",
            app.display(),
            path.display()
        ))
    })?;
    let params = ManifestValidateParams {
        workspace_dir: Some(dir.to_owned()),
    };
    let mut manifest = manifest::validate(params).await?;
    if !manifest.files.iter().any(|file| file == "app.yaml") {
        manifest.files.push("app.yaml".to_owned());
    }
    manifest::write(dir, &manifest).await?;
    Ok(())
}

/// Step 6, for existing code: writes the `workspace.yaml` of the model in
/// `dir`, after asking before it replaces one, and registers the directory.
/// `None` when the user does not replace it.
async fn create_from_existing(
    tutorial: &mut Tutorial,
    manifest_type: ManifestType,
    content_format: ContentFormat,
    dir: &Path,
) -> Result<Option<LocalWorkspace>> {
    if !dir.is_dir() {
        return Err(Error::Failed(format!(
            "`{}` is not a directory.",
            dir.display()
        )));
    }
    let manifest = dir.join("workspace.yaml");
    let overwrite = manifest.exists();
    if overwrite {
        let question = format!("Replace `{}`?", manifest.display());
        if !message::confirmation(&question, false).await? {
            let text = format!("Did not replace `{}`.", manifest.display());
            message::info(false, &text);
            return Ok(None);
        }
    }
    let params = ManifestInitParams {
        workspace_dir: Some(dir.to_owned()),
        manifest_type,
        content_format,
        with_options: true,
        overwrite,
    };
    let path = manifest::init(params).await?;
    message::success(
        false,
        &format!("Created the manifest `{}`.", path.display()),
    );
    tutorial.record(
        "Write the manifest",
        format!(
            "fico decision manifest init --manifest-type {} --content-format {} --workspace-dir \
             {}{}",
            wire(manifest_type),
            wire(content_format),
            quote(dir),
            if overwrite { " --overwrite" } else { "" },
        ),
    );
    let params = WorkspaceRegisterParams {
        src: dir.to_owned(),
        workspace_id: None,
        description: None,
    };
    let workspace = configuration::local()?.register_workspace(params).await?;
    tutorial.src = dir.to_owned();
    message::success(
        false,
        &format!(
            "Registered workspace `{}` at `{}`.",
            workspace.workspace_id,
            workspace.src.display()
        ),
    );
    tutorial.record(
        "Register the workspace",
        format!(
            "fico decision local workspace register --src {}",
            quote(dir)
        ),
    );
    Ok(Some(workspace))
}

/// Steps 7 to 14, from the workspace of step 6, each after its question:
/// whether the tutorial got to its end, or `false` when the user declined a
/// step, which printed its hint then.
///
/// # Errors
///
/// The error of the step that failed, which stops the tutorial.
async fn steps(tutorial: &mut Tutorial) -> Result<bool> {
    let local = configuration::local()?;
    let workspace = LocalWorkspaceRef {
        workspace_id: None,
        src: Some(tutorial.src.clone()),
    };
    let input = sample_input(&tutorial.src);
    let Some(run_id) = local_run_step(tutorial, &local, &workspace, &input).await? else {
        return Ok(false);
    };
    if !local_result_step(tutorial, &local, &workspace, &run_id).await? {
        return Ok(false);
    }
    if !configuration_step(tutorial).await? {
        return Ok(false);
    }
    let Some((platform, workspace_id)) = sync_step(tutorial, &local, &workspace).await? else {
        return Ok(false);
    };
    let Some(environment) = push_step(tutorial, &platform, &workspace_id).await? else {
        return Ok(false);
    };
    let environment = environment.as_deref();
    let Some(run_id) =
        platform_run_step(tutorial, &platform, &workspace_id, environment, &input).await?
    else {
        return Ok(false);
    };
    platform_result_step(tutorial, &platform, &workspace_id, &run_id).await
}

/// The input that the runs of `src` start from: its `input.json`, else its
/// `inputs` directory, else `src` itself.
fn sample_input(src: &Path) -> PathBuf {
    ["input.json", "inputs"]
        .into_iter()
        .map(|name| src.join(name))
        .find(|path| path.exists())
        .unwrap_or_else(|| src.to_owned())
}

/// Asks for the input of a run, with `default`, and returns its path, with
/// a leading `~` expanded.
async fn ask_input(default: &Path) -> Result<PathBuf> {
    let default = default.display().to_string();
    let question = "Which file or directory holds the input of the run?";
    let answer = message::text(question, &default).await?;
    let answer = answer.trim();
    let path = PathBuf::from(if answer.is_empty() { &default } else { answer });
    Ok(expand_home(path, std::env::home_dir()))
}

/// Step 7: the build command of a workspace that is not Python, then a run
/// of the workspace on `input` or the input the user picks. Returns the
/// run's ID, or `None` when the user declined the step.
async fn local_run_step(
    tutorial: &mut Tutorial,
    local: &Local,
    workspace: &LocalWorkspaceRef,
    input: &Path,
) -> Result<Option<String>> {
    let src = quote(&tutorial.src);
    let question = format!(
        "Start a run of the local workspace at `{}` now?",
        tutorial.src.display()
    );
    if !message::offer(&question).await? {
        message::info(
            false,
            &format!(
                "You can start a local run at any time with `fico decision local run create \
                 --src {src} --input {}`.",
                quote(input)
            ),
        );
        return Ok(None);
    }
    let params = ManifestValidateParams {
        workspace_dir: Some(tutorial.src.clone()),
    };
    let manifest_type = manifest::validate(params).await?.manifest_type;
    if manifest_type != ManifestType::Python {
        let question = format!(
            "This workspace is of type `{}`. Type the command that builds it (leave it empty to \
             skip)",
            wire(manifest_type)
        );
        let answer = message::text(&question, "").await?;
        let command = answer.trim();
        if !command.is_empty() {
            message::in_progress(false, &format!("Building the workspace: `{command}`..."));
            build(&tutorial.src, command).await?;
            message::success(false, "Built the workspace.");
            let explanation = format!("Build the workspace, in {src}");
            tutorial.record(&explanation, command.to_owned());
        }
    }
    let path = ask_input(input).await?;
    let command = format!(
        "fico decision local run create --src {src} --input {}",
        quote(&path)
    );
    message::in_progress(false, &format!("Starting a local run: `{command}`..."));
    let input = options::run_input(Some(path), false)?;
    let params = LocalRunParams {
        input_file: input.input_file,
        input_dir: input.input_dir,
        ..LocalRunParams::default()
    };
    let follow_ups = local_run::FollowUps::default();
    let created = local_run::create_flow(local, workspace, params, follow_ups, true, false).await?;
    let Some(run_id) = created.get("run_id").and_then(Value::as_str) else {
        return Err(Error::Failed(
            "The local run started, but its ID is missing from the result.".to_owned(),
        ));
    };
    tutorial.record("Start a local run", command);
    Ok(Some(run_id.to_owned()))
}

/// Runs the build `command` that the user typed in `src`, through the
/// system's shell, with its output on stderr, since stdout is the
/// summary's. Ctrl-C, which drops it, stops it.
///
/// # Errors
///
/// A failure when the shell can't start, or the command does not exit 0.
async fn build(src: &Path, command: &str) -> Result<()> {
    #[cfg(windows)]
    let mut shell = {
        let mut shell = tokio::process::Command::new("cmd");
        shell.arg("/C").raw_arg(command);
        shell
    };
    #[cfg(not(windows))]
    let mut shell = {
        let mut shell = tokio::process::Command::new("sh");
        shell.arg("-c").arg(command);
        shell
    };
    let status = shell
        .current_dir(src)
        .stdout(io::stderr())
        .kill_on_drop(true)
        .status()
        .await
        .map_err(|e| Error::Failed(format!("Could not run the build command: {e}.")))?;
    match status.code() {
        Some(0) => Ok(()),
        Some(code) => Err(Error::Failed(format!(
            "The build command exited with code {code}."
        ))),
        None => Err(Error::Failed(
            "The build command was stopped by a signal.".to_owned(),
        )),
    }
}

/// Step 8: waits for the local run `run_id` and gets its result. `false`
/// when the user declined the step.
async fn local_result_step(
    tutorial: &mut Tutorial,
    local: &Local,
    workspace: &LocalWorkspaceRef,
    run_id: &str,
) -> Result<bool> {
    let command = format!(
        "fico decision local run get --src {} --run-id {} --wait",
        quote(&tutorial.src),
        word(run_id)
    );
    if !message::offer(&format!("Get the result of local run `{run_id}` now?")).await? {
        message::info(
            false,
            &format!("You can get the result at any time with `{command}`."),
        );
        return Ok(false);
    }
    message::in_progress(
        false,
        &format!("Getting the result of the local run: `{command}`..."),
    );
    let polling = Some(PollingOptions::default());
    let result = local_run::get_flow(local, workspace, run_id, polling, None, false, false).await?;
    let result = without_assets(result);
    show(&result);
    tutorial.local_run = Some(result);
    tutorial.record("Get the result of the local run", command);
    Ok(true)
}

/// Step 9: creates a profile with `configuration create`'s flow, unless a
/// profile exists or `FICO_API_KEY` is set. `false` when the user declined
/// the step.
async fn configuration_step(tutorial: &mut Tutorial) -> Result<bool> {
    let env = Env::from_process();
    let home = config::home_dir()?;
    let profiles = config::list_profiles(&home)
        .await
        .map_err(configuration::sdk)?;
    if !profiles.is_empty() || env.api_key.is_some() {
        message::success(
            false,
            "The FICO CLI is already configured. Skipping the configuration step.",
        );
        return Ok(true);
    }
    if !message::offer("Configure the FICO CLI now?").await? {
        message::info(
            false,
            "You can configure the FICO CLI at any time with `fico configuration create`.",
        );
        return Ok(false);
    }
    let profile = env.profile.unwrap_or_else(|| "default".to_owned());
    message::in_progress(
        false,
        &format!(
            "Configuring the FICO CLI: `fico configuration create --profile {}`...",
            word(&profile)
        ),
    );
    let params = CreateParams {
        profile: Some(profile),
        endpoint: env.endpoint,
        ..CreateParams::default()
    };
    let created = configuration::create_flow(params).await?;
    tutorial.record(
        "Configure the FICO CLI",
        configure_command(&created.profile),
    );
    Ok(true)
}

/// The `configuration create` command that creates `profile`, without its
/// API key.
fn configure_command(profile: &NamedProfile) -> String {
    let mut command = format!(
        "fico configuration create --profile {}",
        word(&profile.name)
    );
    let (auth_type, endpoint, session) = match &profile.profile {
        config::Profile::ApiKey { endpoint, .. } => ("api_key", endpoint, &None),
        config::Profile::Pkce {
            endpoint,
            auth_session,
            ..
        } => ("pkce", endpoint, auth_session),
        _ => return command,
    };
    command.push_str(&format!(" --auth-type {auth_type}"));
    if let Some(endpoint) = endpoint {
        command.push_str(&format!(" --endpoint {}", word(endpoint)));
    }
    if let Some(session) = session {
        command.push_str(&format!(" --auth-session {}", word(session)));
    }
    command
}

/// Step 10: syncs the local runs to the platform workspace that the user
/// types, or to a new one, which `sync_flow` creates after asking. Returns
/// the platform root, for the next steps, and the platform workspace's ID,
/// or `None` when the user declined the step.
async fn sync_step(
    tutorial: &mut Tutorial,
    local: &Local,
    workspace: &LocalWorkspaceRef,
) -> Result<Option<(Platform, String)>> {
    let src = quote(&tutorial.src);
    if !message::offer("Sync the local workspace with the FICO platform?").await? {
        message::info(
            false,
            &format!(
                "You can sync at any time with `fico decision local workspace sync --src {src} \
                 --platform-workspace-id <PLATFORM_WORKSPACE_ID>`."
            ),
        );
        return Ok(None);
    }
    // After step 9, so that a profile it created is the one resolved.
    let platform = configuration::platform(&options::Profile { profile: None }, false).await?;
    let question = "ID of the platform workspace to sync to (leave it empty for a new one)";
    let answer = message::text(question, "").await?;
    let id = Some(answer.trim()).filter(|id| !id.is_empty());
    match id {
        Some(id) => message::in_progress(
            false,
            &format!(
                "Syncing the local workspace with the platform: `fico decision local workspace \
                 sync --src {src} --platform-workspace-id {}`...",
                word(id)
            ),
        ),
        None => message::in_progress(
            false,
            "Syncing the local workspace with a new platform workspace...",
        ),
    }
    let params = WorkspaceSyncParams::default();
    let synced = local_workspace::sync_flow(local, &platform, workspace, id, params, false).await?;
    let id = synced.platform_workspace_id;
    if synced.created {
        tutorial.record(
            "Create a platform workspace",
            format!(
                "fico decision platform workspace create --workspace-id {}",
                word(&id)
            ),
        );
    }
    tutorial.record(
        "Sync the local workspace with the platform",
        format!(
            "fico decision local workspace sync --src {src} --platform-workspace-id {}",
            word(&id)
        ),
    );
    if let Some(url) = platform.workspace_console_url(&id) {
        message::info(
            false,
            &format!("You can see the synced runs in the console at `{url}`."),
        );
    }
    tutorial.platform_workspace = Some(json!({ "workspace_id": id }));
    Ok(Some((platform, id)))
}

/// Step 11: pushes the workspace to the platform workspace `workspace_id`,
/// with push's questions about the build and the environment. Returns the
/// ID of the environment that push linked, if any, or `None` when the user
/// declined the step.
async fn push_step(
    tutorial: &mut Tutorial,
    platform: &Platform,
    workspace_id: &str,
) -> Result<Option<Option<String>>> {
    let command = format!(
        "fico decision platform workspace push --workspace-id {} --src {}",
        word(workspace_id),
        quote(&tutorial.src)
    );
    if !message::offer("Push the workspace to the platform now?").await? {
        message::info(
            false,
            &format!("You can push at any time with `{command}`."),
        );
        return Ok(None);
    }
    message::in_progress(
        false,
        &format!("Pushing the workspace to the platform: `{command}`..."),
    );
    let flow = PushFlow {
        workspace_id: workspace_id.to_owned(),
        params: WorkspacePushParams {
            src: Some(tutorial.src.clone()),
            ..WorkspacePushParams::default()
        },
        build: false,
        build_id: None,
        no_build: false,
        link: None,
        quiet: false,
    };
    let mut environment_id = None;
    if let Some(pushed) = flow.run(platform.clone(), &mut Terminal).await? {
        environment_id = pushed
            .environment
            .as_ref()
            .map(|environment| environment.environment_id.clone());
        tutorial.build = Some(commands::json(pushed.build)?);
        tutorial.environment = pushed.environment.map(commands::json).transpose()?;
    }
    tutorial.record("Push the workspace to the platform", command);
    Ok(Some(environment_id))
}

/// Step 12: starts a run of the platform workspace `workspace_id` on the
/// input the user picks, `input` by default, in `environment` if push
/// linked one. Returns the run's ID, or `None` when the user declined the
/// step.
async fn platform_run_step(
    tutorial: &mut Tutorial,
    platform: &Platform,
    workspace_id: &str,
    environment: Option<&str>,
    input: &Path,
) -> Result<Option<String>> {
    let workspace = word(workspace_id);
    if !message::offer("Start a run on the platform now?").await? {
        message::info(
            false,
            &format!(
                "You can start a run at any time with `fico decision platform run create \
                 --workspace-id {workspace} --input {}`.",
                quote(input)
            ),
        );
        return Ok(None);
    }
    let path = ask_input(input).await?;
    let mut command = format!(
        "fico decision platform run create --workspace-id {workspace} --input {}",
        quote(&path)
    );
    if let Some(environment) = environment {
        command.push_str(&format!(" --environment-id {}", word(environment)));
    }
    message::in_progress(
        false,
        &format!("Starting a run on the platform: `{command}`..."),
    );
    let input = options::run_input(Some(path), false)?;
    let params = PlatformRunParams {
        input_file: input.input_file,
        input_dir: input.input_dir,
        environment_id: environment.map(str::to_owned),
        ..PlatformRunParams::default()
    };
    let created = platform_run::create(platform, workspace_id, params, false).await?;
    tutorial.record("Start a run on the platform", command);
    Ok(Some(created.run_id))
}

/// Step 13: waits for the platform run `run_id` and gets its result, then
/// prints its console link, when the SDK has one. `false` when the user
/// declined the step.
async fn platform_result_step(
    tutorial: &mut Tutorial,
    platform: &Platform,
    workspace_id: &str,
    run_id: &str,
) -> Result<bool> {
    let command = format!(
        "fico decision platform run get --workspace-id {} --run-id {} --wait",
        word(workspace_id),
        word(run_id)
    );
    if !message::offer(&format!("Get the result of run `{run_id}`?")).await? {
        message::info(
            false,
            &format!("You can get the result at any time with `{command}`."),
        );
        return Ok(false);
    }
    message::in_progress(
        false,
        &format!("Getting the result of the platform run: `{command}`..."),
    );
    let polling = Some(PollingOptions::default());
    let result =
        platform_run::result(platform, workspace_id, run_id, polling, None, false, false).await?;
    let result = without_assets(result);
    show(&result);
    if let Some(url) = platform.run_console_url(workspace_id, run_id) {
        message::info(
            false,
            &format!("You can see the run in the console at `{url}`."),
        );
    }
    tutorial.platform_run = Some(result);
    tutorial.record("Get the result of the platform run", command);
    Ok(true)
}

/// `result` without `output.assets`. The tutorial does this itself, since
/// the shared flows' hint to use `--output` names an option `decision init`
/// doesn't have.
fn without_assets(mut result: Value) -> Value {
    if let Some(output) = result.get_mut("output").and_then(Value::as_object_mut) {
        output.remove("assets");
    }
    result
}

/// Prints a run's `result` on stderr, as pretty JSON: stdout gets only the
/// summary.
fn show(result: &Value) {
    if let Ok(text) = serde_json::to_string_pretty(result) {
        message::raw(false, &text);
    }
}

/// `text` quoted for a POSIX shell, for the commands the summary lists.
fn word(text: &str) -> String {
    shell_words::quote(text).into_owned()
}

/// The name of `value` on the wire, as the options take it, such as
/// `multi-file`.
fn wire(value: impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(name)) => name,
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    /// An entry of a test tarball.
    enum Entry<'a> {
        /// A directory.
        Dir(&'a str),
        /// A file and its content.
        File(&'a str, &'a str),
        /// A symbolic link and its target.
        Symlink(&'a str, &'a str),
    }

    /// A tar.gz of `entries`. Paths are written as they are, `..` included,
    /// as a hostile tarball would hold them.
    fn tarball(entries: &[Entry<'_>]) -> Vec<u8> {
        let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for entry in entries {
            let mut header = tar::Header::new_gnu();
            let (path, kind, content) = match entry {
                Entry::Dir(path) => (*path, tar::EntryType::Directory, ""),
                Entry::File(path, content) => (*path, tar::EntryType::Regular, *content),
                Entry::Symlink(path, target) => {
                    header.set_link_name(target).unwrap();
                    (*path, tar::EntryType::Symlink, "")
                }
            };
            let name = &mut header.as_old_mut().name;
            name[..path.len()].copy_from_slice(path.as_bytes());
            header.set_entry_type(kind);
            header.set_size(content.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append(&header, content.as_bytes()).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    /// A new empty directory, removed by the caller.
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fico-cli-init-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The paths of the files under `dir`, relative to it, sorted.
    fn files(dir: &Path) -> Vec<String> {
        let mut found = Vec::new();
        let mut stack = vec![dir.to_owned()];
        while let Some(next) = stack.pop() {
            for entry in fs::read_dir(next).unwrap() {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => stack.push(path),
                    false => found.push(
                        path.strip_prefix(dir)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    ),
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn unpacks_only_the_example_without_its_folder() {
        let dir = temp_dir("unpack");
        let tarball = tarball(&[
            Entry::Dir("top/"),
            Entry::File("top/README.md", "repo"),
            Entry::Dir("top/tests/golden/hello/"),
            Entry::File("top/tests/golden/hello/input.json", "golden"),
            Entry::Dir("top/hello/"),
            Entry::File("top/hello/app.yaml", "type: python"),
            Entry::Dir("top/hello/inputs/"),
            Entry::File("top/hello/inputs/input.json", "{}"),
            Entry::File("top/hello-other/main.py", "other"),
            Entry::Symlink("top/other/link", "../../etc/passwd"),
        ]);
        unpack(&tarball, "hello", &dir).unwrap();
        assert_eq!(files(&dir), ["app.yaml", "inputs/input.json"]);
        assert_eq!(
            fs::read_to_string(dir.join("app.yaml")).unwrap(),
            "type: python"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_an_unsafe_example_and_writes_nothing() {
        let unsafe_entries = [
            Entry::Symlink("top/hello/link", "../../etc/passwd"),
            Entry::File("top/hello/../../escape", "x"),
        ];
        for bad in unsafe_entries {
            let dir = temp_dir("unsafe");
            let tarball = tarball(&[Entry::File("top/hello/app.yaml", "type: python"), bad]);
            let error = unpack(&tarball, "hello", &dir).unwrap_err();
            let Error::Failed(text) = error else {
                panic!("not a failure: {error:?}");
            };
            assert!(
                text.starts_with("The download of example `hello` is not valid: "),
                "{text}"
            );
            assert_eq!(files(&dir), Vec::<String>::new());
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn fails_without_the_example() {
        let dir = temp_dir("missing");
        let tarball = tarball(&[Entry::File("top/other/app.yaml", "type: python")]);
        let error = unpack(&tarball, "hello", &dir).unwrap_err();
        assert!(
            matches!(&error, Error::Failed(text) if text == "The examples do not have example `hello`."),
            "{error:?}"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn claims_the_first_free_directory() {
        let destination = temp_dir("claim");
        let nested = destination.join("models");
        let first = claim_dir(&nested, "hello").unwrap();
        let second = claim_dir(&nested, "hello").unwrap();
        fs::create_dir(nested.join("hello-3")).unwrap();
        let third = claim_dir(&nested, "hello").unwrap();
        let fourth = claim_dir(&nested, "hello").unwrap();
        assert_eq!(first, nested.join("hello"));
        assert_eq!(second, nested.join("hello-1"));
        assert_eq!(third, nested.join("hello-2"));
        assert_eq!(fourth, nested.join("hello-4"));
        fs::remove_dir_all(destination).unwrap();
    }

    #[test]
    fn expands_a_leading_tilde_only() {
        let home = Some(PathBuf::from("/home/me"));
        let expand = |path: &str| expand_home(PathBuf::from(path), home.clone());
        assert_eq!(expand("~"), PathBuf::from("/home/me"));
        assert_eq!(expand("~/models"), PathBuf::from("/home/me/models"));
        assert_eq!(expand("./~/models"), PathBuf::from("./~/models"));
        assert_eq!(expand("~other/models"), PathBuf::from("~other/models"));
        assert_eq!(
            expand_home(PathBuf::from("~/models"), None),
            PathBuf::from("~/models")
        );
    }

    #[test]
    fn quotes_paths_with_spaces() {
        assert_eq!(quote(Path::new("models/hello")), "models/hello");
        assert_eq!(quote(Path::new("my model")), "'my model'");
    }

    #[tokio::test]
    async fn adds_the_app_yaml_to_the_files_once() {
        for files_line in ["files:\n  - main.py\n", "files:\n  - app.yaml\n"] {
            let dir = temp_dir("manifest");
            let app = format!("type: python\n{files_line}");
            fs::write(dir.join("app.yaml"), app).unwrap();
            add_manifest(&dir).await.unwrap();
            let manifest = fs::read_to_string(dir.join("workspace.yaml")).unwrap();
            assert_eq!(manifest.matches("app.yaml").count(), 1, "{manifest}");
            assert!(dir.join("app.yaml").exists());
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn removes_the_directory_unless_kept() {
        let dir = temp_dir("guard");
        let kept = dir.join("kept");
        let dropped = dir.join("dropped");
        fs::create_dir(&kept).unwrap();
        fs::create_dir(&dropped).unwrap();
        RemoveOnDrop(Some(kept.clone())).keep();
        drop(RemoveOnDrop(Some(dropped.clone())));
        assert!(kept.exists());
        assert!(!dropped.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
