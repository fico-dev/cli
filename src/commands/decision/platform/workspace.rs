//! `fico decision platform workspace`: workspaces on the platform.

use std::path::PathBuf;

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{
    BuildCreateParams, EnvironmentCreateParams, EnvironmentUpdateParams, Platform, PushEvent,
    PushProgress, WorkspaceCreateParams, WorkspaceDeleteParams, WorkspacePushParams,
    WorkspaceUpdateParams,
};
use fico_sdk::decision::{Build, Environment};
use jiff::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};

use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Polling, Profile, Quiet, Workspace, Yes};
use crate::{Error, Result};

/// Create, manage, and push workspaces on the FICO platform.
///
/// A workspace holds a decision model as executable code. It can make a
/// run: take an input, execute the decision model, and produce an output.
#[derive(Subcommand)]
pub(crate) enum Workspaces {
    Create(Create),
    Delete(Delete),
    Exists(Exists),
    Get(Get),
    List(List),
    Push(Push),
    Update(Update),
}

impl Workspaces {
    /// Runs the `fico decision platform workspace` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Workspaces::Create(command) => command.run().await,
            Workspaces::Delete(command) => command.run().await,
            Workspaces::Exists(command) => command.run().await,
            Workspaces::Get(command) => command.run().await,
            Workspaces::List(command) => command.run().await,
            Workspaces::Push(command) => command.run().await,
            Workspaces::Update(command) => command.run().await,
        }
    }
}

/// `--default-environment-id` and `--default-experiment-environment`.
#[derive(Debug, Args)]
pub(crate) struct Defaults {
    /// ID of the environment that runs use by default, which the
    /// environment ID `default` names. Can't be `default`.
    #[arg(long, value_name = "ENVIRONMENT_ID")]
    default_environment_id: Option<String>,
    /// ID of the environment that experiments use by default. Can't be
    /// `default`.
    #[arg(long, value_name = "ENVIRONMENT_ID")]
    default_experiment_environment: Option<String>,
}

/// Create a workspace.
///
/// The new workspace is empty: push a decision model to it with `fico
/// decision platform workspace push`. Without `--workspace-id`, the ID is
/// generated, and without `--name`, the name is the ID.
///
/// With `--exist-ok`, the command returns the workspace with that ID if it
/// already exists, instead of failing. Scripts use it to make sure that a
/// workspace exists, whether or not an earlier run created it.
///
/// `--is-workflow` makes a workspace for a decision workflow, which runs
/// several decision models in steps, and `--no-is-workflow` one for a single
/// decision model. Without either, the platform's default applies. A
/// workspace's kind can't be changed later.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create a workspace named `Hare`, with a generated ID.

      $ fico decision platform workspace create --name Hare

  - Create the workspace `hare`, with a name and a description.

      $ fico decision platform workspace create --workspace-id hare \\
          --name Hare --description \"Routes for hares\"

  - Create the workspace `hare`, or get it if it already exists.

      $ fico decision platform workspace create --workspace-id hare --exist-ok

  - Create the workspace `hare-flow`, for a decision workflow.

      $ fico decision platform workspace create --workspace-id hare-flow \\
          --is-workflow

  - Create the workspace `hare`, whose runs use the environment `burrow` by
    default, and whose experiments use the environment `burrow-next`.

      $ fico decision platform workspace create --workspace-id hare \\
          --default-environment-id burrow \\
          --default-experiment-environment burrow-next
",
)]
pub(crate) struct Create {
    // The ID that the command creates, so it reads no env var.
    /// ID of the workspace.
    #[arg(long, short = 'w', value_name = "WORKSPACE_ID")]
    workspace_id: Option<String>,
    /// Name of the workspace.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the workspace.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    /// Make it a workspace for a decision workflow.
    #[arg(long, conflicts_with = "no_is_workflow")]
    is_workflow: bool,
    /// Make it a workspace for a single decision model.
    #[arg(long)]
    no_is_workflow: bool,
    /// Return it if it already exists, instead of failing. Needs its ID.
    #[arg(long)]
    exist_ok: bool,
    #[command(flatten)]
    defaults: Defaults,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform workspace create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = WorkspaceCreateParams {
            workspace_id: self.workspace_id,
            name: self.name,
            description: self.description,
            is_workflow: options::either(self.is_workflow, self.no_is_workflow),
            default_environment_id: self.defaults.default_environment_id,
            default_experiment_environment: self.defaults.default_experiment_environment,
            exist_ok: self.exist_ok,
        };
        let workspace = params.workspace_id.clone();
        message::in_progress(self.quiet.quiet, "Creating workspace...");
        let result = configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .create_workspace(params)
            .await
            .map_err(|error| match &workspace {
                Some(workspace) => commands::already_exists(
                    error,
                    &format!("Workspace `{workspace}` already exists."),
                ),
                None => error.into(),
            })?;
        match self.exist_ok {
            true => message::success(
                self.quiet.quiet,
                &format!("Workspace `{}` is ready.", result.workspace_id),
            ),
            false => message::success(
                self.quiet.quiet,
                &format!("Created workspace `{}`.", result.workspace_id),
            ),
        };
        commands::json(result)
    }
}

/// Delete a workspace.
///
/// Deletes the workspace and everything in it, such as its builds,
/// environments and runs. This cannot be undone. In a terminal, the command
/// asks first; `--yes` skips the question, and is required without a
/// terminal.
///
/// The platform finishes the delete in the background. With `--wait`, the
/// command waits until the workspace is gone.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the workspace `hare`, after confirming it.

      $ fico decision platform workspace delete --workspace-id hare

  - Delete the workspace `hare` without asking for confirmation.

      $ fico decision platform workspace delete --workspace-id hare --yes

  - Delete the workspace `hare`, and wait up to 5 minutes until it is gone.

      $ fico decision platform workspace delete --workspace-id hare --yes \\
          --timeout 300
",
)]
pub(crate) struct Delete {
    #[command(flatten)]
    workspace: Workspace,
    #[command(flatten)]
    polling: Polling,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl Delete {
    /// Runs `fico decision platform workspace delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        let question = format!("Delete workspace `{workspace}`? This cannot be undone.");
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete workspace `{workspace}`."),
            );
            return Ok(commands::declined());
        }
        let params = WorkspaceDeleteParams {
            polling: self.polling.options(),
        };
        if params.polling.is_some() {
            message::in_progress(
                self.quiet.quiet,
                &format!("Waiting for workspace `{workspace}` to be deleted..."),
            );
        }
        // No workspace check, as for `get` and `exists`: a missing workspace
        // is the 404 below, not an offer to create it just to delete it.
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        platform
            .delete_workspace(&workspace, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Deleted workspace `{workspace}`."),
        );
        Ok(commands::done())
    }
}

/// Check whether a workspace exists.
///
/// Prints `{"exists": true}` when it does. When it doesn't, it prints
/// `{"exists": false}` and exits with 1, so that scripts can test it. Any
/// other error also exits with 1, and prints nothing on stdout.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Check whether the workspace `hare` exists.

      $ fico decision platform workspace exists --workspace-id hare

  - Check whether the workspace `hare` exists, with the profile `prod`.

      $ fico decision platform workspace exists --workspace-id hare \\
          --profile prod
",
)]
pub(crate) struct Exists {
    #[command(flatten)]
    workspace: Workspace,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Exists {
    /// Runs `fico decision platform workspace exists`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        message::in_progress(
            self.quiet.quiet,
            &format!("Checking whether workspace `{workspace}` exists..."),
        );
        let exists = configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .workspace_exists(&workspace)
            .await?;
        // Exit 1 when it doesn't.
        match exists {
            true => Ok(json!({"exists": true})),
            false => Err(Error::No(json!({"exists": false}))),
        }
    }
}

/// Get a workspace.
///
/// Prints the workspace: its name and description, its kind, its default
/// environments, whether it is locked, its settings, and the binary that
/// its last push uploaded.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the workspace `hare`.

      $ fico decision platform workspace get --workspace-id hare

  - Get the workspace `hare`, and save it to `hare.json`.

      $ fico decision platform workspace get --workspace-id hare \\
          --output hare.json
",
)]
pub(crate) struct Get {
    #[command(flatten)]
    workspace: Workspace,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Get {
    /// Runs `fico decision platform workspace get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        message::in_progress(
            self.quiet.quiet,
            &format!("Getting workspace `{workspace}`..."),
        );
        let result = configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .get_workspace(&workspace)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
            })?;
        commands::json(result)
    }
}

/// List the workspaces.
///
/// Prints every workspace of the account, as a JSON array. The command
/// reads every page of the list.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the workspaces.

      $ fico decision platform workspace list

  - List the workspaces of the profile `prod`, and save them to
    `workspaces.json`.

      $ fico decision platform workspace list --profile prod \\
          --output workspaces.json
",
)]
pub(crate) struct List {
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl List {
    /// Runs `fico decision platform workspace list`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(self.quiet.quiet, "Listing workspaces...");
        let result = configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .list_workspaces()
            .await?;
        commands::json(result)
    }
}

/// Push a local workspace to the platform, and create a build of it.
///
/// Runs the build and pre-push commands of the workspace's `workspace.yaml`,
/// packages the files that it lists, with a Python workspace's
/// dependencies, and uploads them to the workspace `--workspace-id`.
/// `--src` is the directory of the local workspace, by default the current
/// one, and `--manifest` is a manifest to use instead of its
/// `workspace.yaml`.
///
/// Then the command can create a build of what it pushed, and link the
/// build to an environment: `--build` creates a build, and so does
/// `--build-id`, with that ID; `--update-environment` points an existing
/// environment at the new build, and `--create-environment` creates a new
/// environment that runs it. `--no-build` only pushes. In a terminal,
/// without these options, the command asks whether to create a build, with
/// Yes preselected, then which environment to link it to. Without a
/// terminal, it creates no build unless one of these options asks for one,
/// and links no environment unless one of the environment options says
/// which.
///
/// The build of `--build-id` and the environment of `--create-environment`
/// must not exist yet, and the environment of `--update-environment` must
/// exist. The command checks them before it uploads anything.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Push the workspace in the directory `routing` to the workspace `hare`.
    In a terminal, the command then asks whether to create a build, and
    which environment to link it to.

      $ fico decision platform workspace push --workspace-id hare --src routing

  - Push the workspace in the current directory to the workspace `hare`, and
    create a build of it without asking, as in a CI pipeline.

      $ fico decision platform workspace push --workspace-id hare --build

  - Push the workspace in the current directory to the workspace `hare`,
    create the build `v2`, and point the environment `prod` at it.

      $ fico decision platform workspace push --workspace-id hare \\
          --build-id v2 --update-environment prod

  - Push the workspace in the current directory to the workspace `hare`,
    create a build, and create the environment `staging`, which runs it.

      $ fico decision platform workspace push --workspace-id hare \\
          --create-environment staging

  - Push the workspace in the current directory to the workspace `hare`,
    without creating a build.

      $ fico decision platform workspace push --workspace-id hare --no-build

  - Push the Python workspace in the directory `routing` to the workspace
    `hare`, downloading its dependencies again instead of reading the
    dependency cache.

      $ fico decision platform workspace push --workspace-id hare \\
          --src routing --no-cache
",
)]
pub(crate) struct Push {
    #[command(flatten)]
    workspace: Workspace,
    /// Source directory of the local workspace: the directory with its
    /// `workspace.yaml`.
    #[arg(long, short = 's', env = "FICO_SRC", value_name = "DIR")]
    src: Option<PathBuf>,
    /// Manifest to use instead of the `workspace.yaml` in the source
    /// directory.
    #[arg(long, value_name = "FILE")]
    manifest: Option<PathBuf>,
    /// Bundle the Python dependencies without the dependency cache.
    #[arg(long)]
    no_cache: bool,
    /// Create a build of what was pushed, without asking.
    #[arg(long)]
    build: bool,
    // IDs that the command creates or links, so they read no env var.
    /// ID of the build to create, which must not exist yet. Generated when
    /// not set. Implies `--build`.
    #[arg(long, short = 'b', value_name = "BUILD_ID")]
    build_id: Option<String>,
    /// Only push: create no build.
    #[arg(
        long,
        conflicts_with_all = ["build", "build_id", "create_environment", "update_environment"]
    )]
    no_build: bool,
    /// Create this environment, which runs the new build. It must not exist
    /// yet. Implies `--build`.
    #[arg(
        long,
        value_name = "ENVIRONMENT_ID",
        conflicts_with = "update_environment"
    )]
    create_environment: Option<String>,
    /// Point this existing environment at the new build. Implies
    /// `--build`.
    #[arg(long, value_name = "ENVIRONMENT_ID")]
    update_environment: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Push {
    /// Runs `fico decision platform workspace push`.
    pub(crate) async fn run(self) -> Result<Value> {
        // An empty ID is not given.
        let given = |id: Option<String>| id.filter(|id| !id.is_empty());
        let link = match (
            given(self.create_environment),
            given(self.update_environment),
        ) {
            (Some(environment), _) => Some(Link::Create(environment)),
            (None, Some(environment)) => Some(Link::Update(environment)),
            (None, None) => None,
        };
        let flow = PushFlow {
            workspace_id: self.workspace.workspace_id,
            params: WorkspacePushParams {
                src: self.src,
                manifest: self.manifest,
                no_cache: self.no_cache,
            },
            build: self.build,
            build_id: given(self.build_id),
            no_build: self.no_build,
            link,
            quiet: self.quiet.quiet,
        };
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &flow.workspace_id, self.quiet.quiet).await?;
        match flow.run(platform, &mut Terminal).await? {
            Some(pushed) => commands::json(pushed),
            None => Ok(commands::done()),
        }
    }
}

/// The environment that push links its build to.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Link {
    /// A new environment to create with the build
    /// (`--create-environment`).
    Create(String),
    /// An existing environment to point at the build
    /// (`--update-environment`).
    Update(String),
}

/// The answers to push's questions: a terminal's, or a test's.
pub(crate) trait Answers {
    /// Whether the questions can be asked.
    fn can_ask(&self) -> bool;

    /// Asks the yes/no `question`, with Yes preselected, and returns
    /// whether the answer is Yes.
    async fn yes(&mut self, question: &str) -> Result<bool>;

    /// Asks `question` for a text, typed, and returns the answer.
    async fn text(&mut self, question: &str) -> Result<String>;
}

/// The answers typed in the terminal, when stdin and stderr are terminals.
pub(crate) struct Terminal;

impl Answers for Terminal {
    fn can_ask(&self) -> bool {
        message::can_ask()
    }

    async fn yes(&mut self, question: &str) -> Result<bool> {
        let items = vec!["Yes".to_owned(), "No".to_owned()];
        Ok(message::choice(question, items, 0).await? == 0)
    }

    async fn text(&mut self, question: &str) -> Result<String> {
        message::text(question, "").await
    }
}

/// Push's flow: the checks, the push with its progress, the build, then
/// the environment, with their messages and questions. `decision init` runs
/// it too.
pub(crate) struct PushFlow {
    /// The platform workspace to push to.
    pub(crate) workspace_id: String,
    /// What to push.
    pub(crate) params: WorkspacePushParams,
    /// Create a build without asking (`--build`).
    pub(crate) build: bool,
    /// The ID of the build to create, generated when not set.
    pub(crate) build_id: Option<String>,
    /// Only push: create no build.
    pub(crate) no_build: bool,
    /// The environment to link the build to.
    pub(crate) link: Option<Link>,
    /// Print no messages, as `--quiet`.
    pub(crate) quiet: bool,
}

/// What push created: the build, and the environment it linked the build
/// to, if any.
#[derive(Debug, Serialize)]
pub(crate) struct Pushed {
    /// The new build.
    pub(crate) build: Build,
    /// The environment that runs the build, or `null`.
    pub(crate) environment: Option<Environment>,
}

impl PushFlow {
    /// Runs the flow on `platform`, and returns what it created, or `None`
    /// when it created no build. After the push, it asks `answers` what
    /// the options didn't say, when it can ask: whether to create the
    /// build, and which environment to link it to.
    ///
    /// # Errors
    ///
    /// A failure when a check fails, before anything is uploaded, the
    /// SDK's errors, such as `Error::Command` when the build command fails,
    /// and `Interrupted` for Ctrl-C at a question. What a failed step left,
    /// such as the pushed workspace, stays.
    pub(crate) async fn run(
        self,
        platform: Platform,
        answers: &mut impl Answers,
    ) -> Result<Option<Pushed>> {
        let PushFlow {
            workspace_id: workspace,
            params,
            build,
            build_id,
            no_build,
            link,
            quiet,
        } = self;
        let platform = platform.with_push_progress(progress(quiet));

        // The checks, before anything is uploaded.
        if let Some(build) = &build_id
            && platform.build_exists(&workspace, build).await?
        {
            return Err(Error::Failed(format!(
                "Used option `--build-id` but build `{build}` already exists for workspace \
                 `{workspace}`."
            )));
        }
        match &link {
            Some(Link::Update(environment))
                if !platform.environment_exists(&workspace, environment).await? =>
            {
                return Err(Error::Failed(format!(
                    "Used option `--update-environment` but environment `{environment}` does \
                     not exist. Use `--create-environment` instead."
                )));
            }
            Some(Link::Create(environment))
                if platform.environment_exists(&workspace, environment).await? =>
            {
                return Err(Error::Failed(format!(
                    "Used option `--create-environment` but environment `{environment}` \
                     already exists. Use `--update-environment` instead."
                )));
            }
            _ => {}
        }

        platform
            .push_workspace(&workspace, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
            })?;
        // Taken once, after the push.
        let now = Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ").to_string();

        // The build.
        if no_build {
            message::info(quiet, "Used option `--no-build`. Will not create a build.");
            message::message(quiet, "🚀", &format!("Pushed workspace `{workspace}`."));
            return Ok(None);
        }
        if let Some(build) = &build_id {
            message::info(
                quiet,
                &format!("Build `{build}` does not exist. A new build will be created."),
            );
        }
        match &link {
            Some(Link::Create(_)) => message::info(
                quiet,
                "Used option `--create-environment`, which requires a build. A new build will \
                 be created.",
            ),
            Some(Link::Update(_)) => message::info(
                quiet,
                "Used option `--update-environment`, which requires a build. A new build will \
                 be created.",
            ),
            None => {}
        }
        // Without an option that asks for a build, the question, or no
        // build without a terminal.
        if !build && build_id.is_none() && link.is_none() {
            if !answers.can_ask() {
                message::info(
                    quiet,
                    "Non-interactive terminal detected. Will not create a build. Use `--build` \
                     to create one.",
                );
                message::message(quiet, "🚀", &format!("Pushed workspace `{workspace}`."));
                return Ok(None);
            }
            let question = format!("Create a new build of workspace `{workspace}` now?");
            if !answers.yes(&question).await? {
                message::info(quiet, "Will not create a new build.");
                message::message(quiet, "🚀", &format!("Pushed workspace `{workspace}`."));
                return Ok(None);
            }
        }
        message::in_progress(quiet, "Creating a new build...");
        let params = BuildCreateParams {
            build_id,
            description: Some(format!("Build created automatically from push at {now}")),
            ..BuildCreateParams::default()
        };
        let build = platform.create_build(&workspace, params).await?;
        let build_id = build.build_id.clone();
        message::success(
            quiet,
            &format!("New build `{build_id}` created for workspace `{workspace}`."),
        );

        // The environment.
        let target = Target {
            platform: &platform,
            workspace: &workspace,
            build: &build_id,
            now: &now,
            quiet,
        };
        let environment = match link {
            Some(Link::Update(environment)) => {
                message::info(
                    quiet,
                    "Used option `--update-environment` to link the build to an existing \
                     environment.",
                );
                Some(target.update(&environment).await?)
            }
            Some(Link::Create(environment)) => {
                message::info(
                    quiet,
                    "Used option `--create-environment` to link the build to a new environment.",
                );
                Some(target.create(&environment).await?)
            }
            None if answers.can_ask() => target.ask(answers).await?,
            None => {
                message::info(
                    quiet,
                    "Non-interactive terminal detected. Skipping environment linking. Use \
                     `--create-environment` or `--update-environment` to link one.",
                );
                None
            }
        };

        match &environment {
            Some(environment) => message::message(
                quiet,
                "🚀",
                &format!(
                    "Pushed workspace `{workspace}`, created build `{build_id}` and linked it to \
                     environment `{}`.",
                    environment.environment_id
                ),
            ),
            None => message::message(
                quiet,
                "🚀",
                &format!("Pushed workspace `{workspace}` and created build `{build_id}`."),
            ),
        }
        Ok(Some(Pushed { build, environment }))
    }
}

/// The new build of push, which its environment step links.
struct Target<'a> {
    platform: &'a Platform,
    workspace: &'a str,
    build: &'a str,
    /// The time of the push, for the new environment's description.
    now: &'a str,
    quiet: bool,
}

impl Target<'_> {
    /// Asks which environment to link the build to, then whether to update
    /// it or create it, and returns the environment it linked, if any.
    async fn ask(&self, answers: &mut impl Answers) -> Result<Option<Environment>> {
        let Target {
            platform,
            workspace,
            build,
            quiet,
            ..
        } = *self;
        let question = format!(
            "Link build `{build}` to an environment? If so, enter the environment ID. Leave it \
             blank to skip"
        );
        let answer = answers.text(&question).await?;
        let environment = answer.trim();
        if environment.is_empty() {
            message::info(
                quiet,
                "No environment ID provided. Skipping environment linking.",
            );
            return Ok(None);
        }
        if platform.environment_exists(workspace, environment).await? {
            let question =
                format!("Environment `{environment}` exists. Link it to build `{build}`?");
            if !answers.yes(&question).await? {
                message::info(
                    quiet,
                    &format!("Will not update environment `{environment}`."),
                );
                return Ok(None);
            }
            return Ok(Some(self.update(environment).await?));
        }
        let question =
            format!("Environment `{environment}` does not exist. Create it using build `{build}`?");
        if !answers.yes(&question).await? {
            message::info(
                quiet,
                &format!("Will not create environment `{environment}`."),
            );
            return Ok(None);
        }
        Ok(Some(self.create(environment).await?))
    }

    /// Points the existing `environment` at the build, changing only its
    /// build.
    async fn update(&self, environment: &str) -> Result<Environment> {
        let Target {
            workspace,
            build,
            quiet,
            ..
        } = *self;
        message::in_progress(
            quiet,
            &format!("Updating environment `{environment}` to use build `{build}`..."),
        );
        let params = EnvironmentUpdateParams {
            build_id: Some(build.to_owned()),
            ..EnvironmentUpdateParams::default()
        };
        let updated = self
            .platform
            .update_environment(workspace, environment, params)
            .await
            .map_err(|error| {
                commands::not_found(
                    error,
                    &format!("Environment `{environment}` was not found."),
                )
            })?;
        message::success(
            quiet,
            &format!(
                "Environment `{environment}` updated to use build `{build}` for workspace \
                 `{workspace}`."
            ),
        );
        Ok(updated)
    }

    /// Creates `environment`, which runs the build.
    async fn create(&self, environment: &str) -> Result<Environment> {
        let Target {
            workspace,
            build,
            now,
            quiet,
            ..
        } = *self;
        message::in_progress(
            quiet,
            &format!("Creating a new environment with ID `{environment}`..."),
        );
        let params = EnvironmentCreateParams {
            environment_id: Some(environment.to_owned()),
            description: Some(format!(
                "Environment created automatically from push at {now}"
            )),
            ..EnvironmentCreateParams::default()
        };
        let created = self
            .platform
            .create_environment(workspace, build, params)
            .await?;
        message::success(
            quiet,
            &format!(
                "New environment `{}` created using build `{build}` for workspace \
                 `{workspace}`.",
                created.environment_id
            ),
        );
        Ok(created)
    }
}

/// The sink of push's progress events: each one printed on stderr, unless
/// `quiet`.
fn progress(quiet: bool) -> PushProgress {
    PushProgress::new(move |event| show(quiet, event))
}

/// Prints the push `event`, with its emoji and text. An event that this CLI
/// doesn't know is not printed.
fn show(quiet: bool, event: &PushEvent) {
    match event {
        PushEvent::PushStarted { workspace_id, .. } => message::message(
            quiet,
            "💿",
            &format!("Starting the push to workspace `{workspace_id}`."),
        ),
        PushEvent::BuildCommand { command, .. } => {
            message::message(quiet, "🔧", &format!("Running build command: `{command}`."))
        }
        PushEvent::PrePushCommand { command, .. } => message::message(
            quiet,
            "🔨",
            &format!("Running pre-push command: `{command}`."),
        ),
        PushEvent::CommandOutput { text, .. } => message::raw(quiet, text),
        PushEvent::InstallingUv { version, .. } => {
            message::in_progress(quiet, &format!("Installing uv {version}..."))
        }
        PushEvent::BundlingStarted { cache, .. } => match cache {
            true => message::message(quiet, "🐍", "Bundling Python dependencies."),
            false => message::message(
                quiet,
                "🐍",
                "Bundling Python dependencies - caching disabled.",
            ),
        },
        PushEvent::DependenciesCached { cached, total, .. } => match total {
            1 => message::indented(
                quiet,
                &format!("⏫ {cached}/{total} compressed dependency found in cache."),
            ),
            _ => message::indented(
                quiet,
                &format!("⏫ {cached}/{total} compressed dependencies found in cache."),
            ),
        },
        PushEvent::DependenciesDownloading { count, .. } => match count {
            1 => message::indented(
                quiet,
                "🐇 Downloading and compressing 1 dependency from package index.",
            ),
            _ => message::indented(
                quiet,
                &format!("🐇 Downloading and compressing {count} dependencies from package index."),
            ),
        },
        PushEvent::DirectRequirementsBuilding { count, .. } => match count {
            1 => message::indented(
                quiet,
                "🛠️ Building and compressing 1 local or direct requirement from source.",
            ),
            _ => message::indented(
                quiet,
                &format!(
                    "🛠️ Building and compressing {count} local or direct requirements from source."
                ),
            ),
        },
        PushEvent::CopyingFiles { .. } => message::message(
            quiet,
            "📋",
            "Copying files listed in `workspace.yaml` manifest.",
        ),
        PushEvent::Compressing { .. } => {
            message::message(quiet, "💾", "Compressing workspace into tarball.")
        }
        PushEvent::Packaged {
            files,
            bytes,
            with_dependencies,
            ..
        } => {
            let size = message::format_bytes(*bytes);
            let text = match (files, with_dependencies) {
                (1, false) => format!("Packaged workspace (1 file, {size} total)."),
                (1, true) => format!("Packaged workspace (1 file, {size} with dependencies)."),
                (_, false) => format!("Packaged workspace ({files} files, {size} total)."),
                (_, true) => {
                    format!("Packaged workspace ({files} files, {size} with dependencies).")
                }
            };
            message::message(quiet, "📦", &text);
        }
        PushEvent::Uploading { workspace_id, .. } => message::message(
            quiet,
            "🌟",
            &format!("Pushing to workspace `{workspace_id}`."),
        ),
        PushEvent::Pushed { workspace_id, .. } => message::message(
            quiet,
            "💥",
            &format!("Successfully pushed to workspace `{workspace_id}`."),
        ),
        // Events of a newer SDK.
        _ => {}
    }
}

/// Update a workspace.
///
/// Changes what the options set, and keeps everything else as it is. Set
/// at least one option. A workspace's kind can't be changed: create another
/// workspace instead.
///
/// `--settings` replaces the workspace's settings, such as the links that
/// the console shows on its page. `--locked` locks the workspace, and
/// `--no-locked` unlocks it. A locked workspace stays locked after the
/// other changes.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the workspace `hare`.

      $ fico decision platform workspace update --workspace-id hare \\
          --name \"Hare v2\"

  - Change the description of the workspace `hare`.

      $ fico decision platform workspace update --workspace-id hare \\
          --description \"Routes for hares and rabbits\"

  - Make the runs of the workspace `hare` use the environment `burrow` by
    default, and its experiments the environment `burrow-next`.

      $ fico decision platform workspace update --workspace-id hare \\
          --default-environment-id burrow \\
          --default-experiment-environment burrow-next

  - Show a link to the docs on the console page of the workspace `hare`.

      $ fico decision platform workspace update --workspace-id hare \\
          --settings '{\"links\": [{\"label\": \"Docs\", \"url\":
            \"https://example.com/hare\"}]}'

  - Lock the workspace `hare`.

      $ fico decision platform workspace update --workspace-id hare --locked
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    workspace: Workspace,
    /// Name of the workspace.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    /// Description of the workspace.
    #[arg(long, short = 'd', value_name = "DESCRIPTION")]
    description: Option<String>,
    #[command(flatten)]
    defaults: Defaults,
    /// Settings of the workspace, which replace the current ones: a JSON
    /// object, or `@FILE`, such as `{"links": [{"label": "Docs", "url":
    /// "https://example.com"}]}`. `{"links": []}` removes every link.
    #[arg(long, value_name = "JSON")]
    settings: Option<String>,
    /// Lock the workspace.
    #[arg(long, conflicts_with = "no_locked")]
    locked: bool,
    /// Unlock the workspace.
    #[arg(long)]
    no_locked: bool,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform workspace update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let workspace = self.workspace.workspace_id;
        let params = WorkspaceUpdateParams {
            name: self.name,
            description: self.description,
            default_environment_id: self.defaults.default_environment_id,
            default_experiment_environment: self.defaults.default_experiment_environment,
            settings: options::json("settings", self.settings.as_deref())?,
            locked: options::either(self.locked, self.no_locked),
        };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating workspace `{workspace}`..."),
        );
        let platform = configuration::platform(&self.profile, self.quiet.quiet).await?;
        configuration::ensure_workspace(&platform, &workspace, self.quiet.quiet).await?;
        let result = platform
            .update_workspace(&workspace, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Workspace `{workspace}` was not found."))
            })?;
        message::success(
            self.quiet.quiet,
            &format!("Updated workspace `{workspace}`."),
        );
        commands::json(result)
    }
}

/// The in-house mock server of the tests of the binary, for the tests of
/// push's questions.
#[cfg(test)]
#[path = "../../../../tests/mock_server/mod.rs"]
mod mock_server;

#[cfg(test)]
mod tests {
    //! Push's questions, with scripted answers, since the tests of the
    //! binary have no terminal.

    use std::collections::VecDeque;
    use std::path::PathBuf;

    use fico_sdk::Client;

    use super::mock_server::{MockResponse, MockServer, RecordedRequest};

    use super::*;

    /// Answers that a test scripts: the yes/no answers and the texts, in
    /// order, and the questions asked.
    #[derive(Default)]
    struct Scripted {
        yes: VecDeque<bool>,
        texts: VecDeque<&'static str>,
        asked: Vec<String>,
    }

    impl Answers for Scripted {
        fn can_ask(&self) -> bool {
            true
        }

        async fn yes(&mut self, question: &str) -> Result<bool> {
            self.asked.push(question.to_owned());
            Ok(self.yes.pop_front().expect("a scripted yes/no answer"))
        }

        async fn text(&mut self, question: &str) -> Result<String> {
            self.asked.push(question.to_owned());
            Ok(self.texts.pop_front().expect("a scripted text").to_owned())
        }
    }

    /// A local binary workspace without commands, in a new directory that
    /// is removed when it is dropped.
    struct App(PathBuf);

    impl App {
        fn new() -> App {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("fico-cli-push-unit-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let manifest = "type: binary\nfiles:\n  - main\n";
            std::fs::write(dir.join("workspace.yaml"), manifest).unwrap();
            std::fs::write(dir.join("main"), "").unwrap();
            App(dir)
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The build `v1` of the workspace `hare`, as the platform returns it.
    fn v1() -> Value {
        json!({
            "id": "v1",
            "application_id": "hare",
            "name": "v1",
            "description": "",
            "created_at": "2026-11-06T12:00:00Z",
            "updated_at": "2026-11-06T12:00:00Z",
        })
    }

    /// The environment `prod` of the workspace `hare`, which runs `build`.
    fn prod(build: &str) -> Value {
        json!({
            "id": "prod",
            "application_id": "hare",
            "version_id": build,
            "name": "prod",
            "description": "",
            "configuration": {},
            "locked": false,
            "created_at": "2026-11-06T12:00:00Z",
            "updated_at": "2026-11-06T12:00:00Z",
        })
    }

    /// Runs the flow without options on a new app, against a platform that
    /// answers the push, then `steps`, with `answers`. Returns the result
    /// and the requests after the push's.
    async fn run(
        steps: Vec<MockResponse>,
        answers: &mut Scripted,
    ) -> (Option<Value>, Vec<RecordedRequest>) {
        let app = App::new();
        let storage = MockServer::start(vec![MockResponse::new(200)]).await;
        let upload_url = format!("{}/bundle", storage.url());
        let mut responses = vec![
            MockResponse::json(200, json!({ "upload_url": upload_url })),
            MockResponse::new(204),
        ];
        responses.extend(steps);
        let server = MockServer::start(responses).await;
        let platform = Platform::new(Client::new(server.url()).unwrap());
        let flow = PushFlow {
            workspace_id: "hare".to_owned(),
            params: WorkspacePushParams {
                src: Some(app.0.clone()),
                ..WorkspacePushParams::default()
            },
            build: false,
            build_id: None,
            no_build: false,
            link: None,
            quiet: true,
        };
        let pushed = flow.run(platform, answers).await.unwrap();
        let pushed = pushed.map(|pushed| serde_json::to_value(pushed).unwrap());
        let mut requests = server.requests();
        assert_eq!(storage.requests().len(), 1, "the push uploaded");
        (pushed, requests.split_off(2))
    }

    /// The method and path of each of `requests`.
    fn targets(requests: &[RecordedRequest]) -> Vec<String> {
        requests
            .iter()
            .map(|request| format!("{} {}", request.method, request.target))
            .collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_declined_build_stops_after_the_push() {
        let mut answers = Scripted {
            yes: [false].into(),
            ..Scripted::default()
        };
        let (pushed, requests) = run(vec![], &mut answers).await;
        assert_eq!(pushed, None);
        assert!(requests.is_empty());
        assert_eq!(
            answers.asked,
            ["Create a new build of workspace `hare` now?"]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_existing_environment_is_updated() {
        let mut answers = Scripted {
            yes: [true, true].into(),
            texts: [" prod "].into(),
            ..Scripted::default()
        };
        let steps = vec![
            MockResponse::json(200, v1()),
            MockResponse::json(200, prod("v0")),
            MockResponse::json(200, prod("v0")),
            MockResponse::json(200, prod("v1")),
        ];
        let (pushed, requests) = run(steps, &mut answers).await;
        assert_eq!(
            pushed,
            Some(json!({ "build": v1(), "environment": prod("v1") }))
        );
        assert_eq!(
            targets(&requests),
            [
                "POST /v1/applications/hare/versions",
                "GET /v1/applications/hare/instances/prod",
                "GET /v1/applications/hare/instances/prod",
                "PUT /v1/applications/hare/instances/prod",
            ]
        );
        assert_eq!(
            answers.asked,
            [
                "Create a new build of workspace `hare` now?",
                "Link build `v1` to an environment? If so, enter the environment ID. Leave it \
                 blank to skip",
                "Environment `prod` exists. Link it to build `v1`?",
            ]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_missing_environment_is_created() {
        let mut answers = Scripted {
            yes: [true, true].into(),
            texts: ["prod"].into(),
            ..Scripted::default()
        };
        let steps = vec![
            MockResponse::json(200, v1()),
            MockResponse::json(404, json!({ "error": "not found" })),
            MockResponse::json(200, prod("v1")),
        ];
        let (pushed, requests) = run(steps, &mut answers).await;
        assert_eq!(
            pushed,
            Some(json!({ "build": v1(), "environment": prod("v1") }))
        );
        assert_eq!(
            targets(&requests),
            [
                "POST /v1/applications/hare/versions",
                "GET /v1/applications/hare/instances/prod",
                "POST /v1/applications/hare/instances",
            ]
        );
        let sent: Value = serde_json::from_slice(&requests[2].body).unwrap();
        assert_eq!(sent["id"], "prod");
        assert_eq!(sent["version_id"], "v1");
        assert_eq!(
            answers.asked[2],
            "Environment `prod` does not exist. Create it using build `v1`?"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_blank_or_declined_environment_links_none() {
        let cases = [
            // A blank answer.
            (
                vec![true],
                vec!["  "],
                vec![MockResponse::json(200, v1())],
                1,
            ),
            // An existing environment, declined.
            (
                vec![true, false],
                vec!["prod"],
                vec![
                    MockResponse::json(200, v1()),
                    MockResponse::json(200, prod("v0")),
                ],
                2,
            ),
            // A missing environment, declined.
            (
                vec![true, false],
                vec!["prod"],
                vec![
                    MockResponse::json(200, v1()),
                    MockResponse::json(404, json!({ "error": "not found" })),
                ],
                2,
            ),
        ];
        for (yes, texts, steps, request_count) in cases {
            let mut answers = Scripted {
                yes: yes.into(),
                texts: texts.into(),
                ..Scripted::default()
            };
            let (pushed, requests) = run(steps, &mut answers).await;
            assert_eq!(pushed, Some(json!({ "build": v1(), "environment": null })));
            assert_eq!(requests.len(), request_count, "{:?}", targets(&requests));
        }
    }
}
