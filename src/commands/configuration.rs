//! `fico configuration`: the profiles, and the SDK roots that commands
//! build from them.

use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use comfy_table::{Attribute, Cell, Color, Table};
use fico_sdk::ProfileProblem;
use fico_sdk::config::{
    self, Config, Env, EnvOverride, NamedProfile, PkceParams, ProfileCreated, ProfileParams,
    UnusedSession,
};
use fico_sdk::decision::local::Local;
use fico_sdk::decision::platform::{Platform, WorkspaceCreateParams};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::commands;
use crate::message;
use crate::options::{self, Profile, Quiet, Yes};
use crate::{Error, Result};

/// The arguments of the hidden command that executes local runs.
const EXECUTOR_ARGS: [&str; 4] = ["decision", "local", "run", "execute"];

/// The SDK's platform root, for the command's `--profile`, with its
/// `quiet` for the warnings. Makes no request.
///
/// # Errors
///
/// A failure when no profile is configured, the profile does not exist, or
/// the environment is not valid. A PKCE session that is not logged in fails
/// at the first request, since its tokens are read then.
pub(crate) async fn platform(profile: &Profile, quiet: bool) -> Result<Platform> {
    let home = config::home_dir()?;
    let config = load(&home).await?;
    let resolved = match config.resolve(profile.profile.as_deref(), &Env::from_process()) {
        Ok(Some(resolved)) => resolved,
        Ok(None) => {
            return Err(Error::Failed(
                "No profile is configured. Run `fico configuration create`.".to_owned(),
            ));
        }
        Err(fico_sdk::Error::NotFound { id, .. }) => {
            return Err(Error::Failed(format!("Profile `{id}` does not exist.")));
        }
        // The SDK's reason says what is wrong, e.g. that `FICO_ENDPOINT` is
        // not a valid endpoint.
        Err(fico_sdk::Error::Invalid { reason, .. }) => {
            return Err(Error::Failed(format!("{}.", crate::capitalize(&reason))));
        }
        Err(fico_sdk::Error::Profile {
            profile,
            problem: ProfileProblem::NoEndpoint,
            ..
        }) => {
            return Err(Error::Failed(format!(
                "Profile `{profile}` has no endpoint. To save one in a profile, run `fico \
                 configuration create --endpoint`."
            )));
        }
        Err(error) => return Err(error.into()),
    };
    for env_override in &resolved.overrides {
        match env_override {
            EnvOverride::Endpoint { profile } => message::warning(
                quiet,
                &format!(
                    "`FICO_ENDPOINT` is set, and its value differs from the endpoint of profile \
                     `{profile}`. This may cause unexpected behavior. The env var takes \
                     precedence."
                ),
            ),
            EnvOverride::ApiKey { profile } => message::warning(
                quiet,
                &format!(
                    "`FICO_API_KEY` is set, and its value differs from the API key of profile \
                     `{profile}`. This may cause unexpected behavior. The env var takes \
                     precedence."
                ),
            ),
            _ => {}
        }
    }
    // A PKCE session's client reads its tokens before each request, and
    // sends the profile's team in the account header.
    let client = resolved
        .client_builder(&home)
        .user_agent(user_agent())
        .build()?;
    Ok(Platform::new(client).with_home(home))
}

/// Makes sure the workspace `workspace_id` exists before a command uses
/// it: when it is missing, in a terminal, it warns and offers to create it,
/// with Yes preselected; No, or no terminal, fails, naming the command that
/// creates it, so that a mistyped ID in a script creates nothing. Every
/// workspace-scoped platform command calls it, after its confirmation, if
/// any.
///
/// # Errors
///
/// A failure when the workspace is missing and can't be created,
/// `Interrupted` for Ctrl-C at the question, and the errors of
/// `workspace_exists` and `create_workspace`.
pub(crate) async fn ensure_workspace(
    platform: &Platform,
    workspace_id: &str,
    quiet: bool,
) -> Result<()> {
    if platform.workspace_exists(workspace_id).await? {
        return Ok(());
    }
    let create = format!(
        "Create it with `fico decision platform workspace create --workspace-id {workspace_id}`."
    );
    if !message::can_ask() {
        return Err(Error::Failed(format!(
            "Workspace `{workspace_id}` does not exist. {create}"
        )));
    }
    message::warning(
        quiet,
        &format!("Workspace `{workspace_id}` does not exist."),
    );
    if !message::offer(&format!("Create workspace `{workspace_id}`?")).await? {
        return Err(Error::Failed(format!(
            "Workspace `{workspace_id}` was not created and does not exist. {create}"
        )));
    }
    message::in_progress(quiet, &format!("Creating workspace `{workspace_id}`..."));
    // Named after its ID.
    let params = WorkspaceCreateParams {
        workspace_id: Some(workspace_id.to_owned()),
        name: Some(workspace_id.to_owned()),
        ..WorkspaceCreateParams::default()
    };
    platform.create_workspace(params).await.map_err(|error| {
        commands::already_exists(
            error,
            &format!("Workspace `{workspace_id}` already exists."),
        )
    })?;
    message::success(quiet, &format!("Created workspace `{workspace_id}`."));
    Ok(())
}

/// The user agent of the CLI's requests: `fico-cli/<version> (<os>; <arch>)`.
fn user_agent() -> String {
    format!(
        "fico-cli/{} ({}; {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// `config.yaml` in the FICO home `home`: empty when it is missing.
///
/// # Errors
///
/// A failure when it can't be read or is not a valid configuration.
async fn load(home: &Path) -> Result<Config> {
    Config::load(home).await.map_err(sdk)
}

/// The error of an SDK call of `config`, whose reasons name the profile,
/// the file or the value at fault, never quoting a key: as a sentence. A
/// profile problem says which option fixes it.
pub(crate) fn sdk(error: fico_sdk::Error) -> Error {
    let text = match &error {
        fico_sdk::Error::Invalid { reason, .. } => format!("{}.", crate::capitalize(reason)),
        fico_sdk::Error::Profile { problem, .. } => match problem {
            ProfileProblem::NoEndpoint => {
                "No endpoint: use `--endpoint` or set `FICO_ENDPOINT`.".to_owned()
            }
            ProfileProblem::NoSession { .. } => "No session: use `--auth-session`, since the \
                                                 default session belongs to the default \
                                                 endpoint."
                .to_owned(),
            ProfileProblem::NoOidc { endpoint, .. } => format!(
                "Endpoint `{endpoint}` has no OIDC settings: use `--oidc-discovery-url` and \
                 `--client-id`, since there is no terminal to ask for them in."
            ),
            ProfileProblem::Team {
                endpoint,
                team,
                teams,
                ..
            } => match (team, teams.as_slice()) {
                (_, []) => format!("No teams found for your account on `{endpoint}`."),
                (Some(team), teams) => format!(
                    "No team is named `{team}` on `{endpoint}`. Use `--team` with one of {}.",
                    commands::auth::listed(teams)
                ),
                (None, teams) => format!(
                    "No team: use `--team` with one of {}, since there is no terminal to ask \
                     for it in.",
                    commands::auth::listed(teams)
                ),
            },
            _ => return error.into(),
        },
        _ => return error.into(),
    };
    Error::Failed(text)
}

/// The SDK's local root over the FICO home, which executes local runs
/// through the hidden `fico decision local run execute`.
///
/// # Errors
///
/// A failure when the FICO home can't be found.
pub(crate) fn local() -> Result<Local> {
    let program = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("fico"));
    Ok(Local::new()?.with_executor(program, EXECUTOR_ARGS))
}

/// Configure the CLI and manage profiles.
///
/// A profile holds an endpoint of the FICO platform and the credentials to
/// reach it: an API key, or a browser login (PKCE). Profiles live in
/// `config.yaml`, in the FICO home.
#[derive(Subcommand)]
pub(crate) enum Configuration {
    Create(Create),
    Delete(Delete),
    List(List),
}

impl Configuration {
    /// Runs the `fico configuration` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Configuration::Create(command) => command.run().await,
            Configuration::Delete(command) => command.run().await,
            Configuration::List(command) => command.run().await,
        }
    }
}

/// Create a profile or update an existing one.
///
/// A profile holds the endpoint of the FICO platform and how to
/// authenticate there. Profiles live in `config.yaml`, in the FICO home
/// (`$HOME/.fico` or `FICO_HOME`). The first profile becomes the default
/// one, which commands use without `--profile`; `--default` makes another
/// one the default.
///
/// Without `--endpoint`, the profile uses the default endpoint. A profile
/// with an API key takes it from `--api-key` or `FICO_API_KEY`, or asks for
/// it, hidden, in a terminal. Without a terminal the command asks nothing,
/// so pass the API key as an option or an env var.
///
/// A profile that logs in with the browser (`--auth-type pkce`) on the
/// default endpoint needs nothing else: its session and OIDC settings are
/// built in. On another endpoint it needs a session, `--auth-session`, which
/// profiles on the same endpoint share to log in once, and the OIDC settings
/// of its endpoint, from `--oidc-discovery-url` and `--client-id`; in a
/// terminal, the command asks for the ones that are missing.
/// Unless the session is logged in already, the command logs in, as `fico
/// auth login` does, then sets the profile's team: `--team`, or the one you
/// pick in a terminal. With `--email`, the login goes through the SSO
/// provider of your email's domain.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create the profile `default` on the default endpoint, and type its API
    key when asked.

      $ fico configuration create

  - Create the profile `ci` with the API key in `FICO_API_KEY`, and make it
    the default profile.

      $ fico configuration create --profile ci --default

  - Create the PKCE profile `work` on the default endpoint, for the team
    `Hare`, and log in with the browser.

      $ fico configuration create --profile work --auth-type pkce --team Hare

  - Create the PKCE profile `lab` on the endpoint `api.example.com`, in the
    session `lab`, for the team `Hare`, and log in with the browser.

      $ fico configuration create --profile lab --auth-type pkce --endpoint api.example.com --auth-session lab --oidc-discovery-url https://idp.example.com --client-id fico-cli --team Hare
",
)]
pub(crate) struct Create {
    // The one exception to the shared options: here it names the profile to
    // write, so a set `FICO_PROFILE` only fills in a missing `--profile`
    // (`main.rs`, `TARGET_PROFILE`).
    /// Profile to create or update. Defaults to `default`.
    #[arg(
        id = "target_profile",
        long = "profile",
        short = 'p',
        env = "FICO_PROFILE",
        value_name = "PROFILE"
    )]
    profile: Option<String>,
    /// Make the profile the default one. The first profile always is.
    #[arg(long)]
    default: bool,
    /// How the profile authenticates: with an API key, or a browser login
    /// (PKCE). `--api-key` implies `api_key`; otherwise, in a terminal, the
    /// command asks.
    #[arg(long, value_name = "TYPE", value_parser = ["api_key", "pkce"])]
    auth_type: Option<String>,
    /// API key of the profile. Implies `--auth-type api_key`. The env var or
    /// the hidden question is safer, since a flag's value stays in the shell
    /// history.
    #[arg(
        long,
        value_name = "API_KEY",
        env = "FICO_API_KEY",
        hide_env_values = true
    )]
    api_key: Option<String>,
    /// Host of the FICO platform, e.g. `api.example.com`, where `https://`
    /// is assumed. Defaults to the default endpoint.
    #[arg(long, value_name = "ENDPOINT", env = "FICO_ENDPOINT")]
    endpoint: Option<String>,
    /// PKCE session to share with other profiles. Required with an endpoint
    /// other than the default one; asked for in a terminal.
    #[arg(long, value_name = "SESSION")]
    auth_session: Option<String>,
    /// Team of a PKCE profile, by name, in any case.
    #[arg(long, value_name = "TEAM")]
    team: Option<String>,
    /// Your login email, to find your SSO provider. Only its domain is
    /// stored.
    #[arg(long, value_name = "EMAIL")]
    email: Option<String>,
    /// OAuth client ID of the endpoint's identity provider, for PKCE. Built
    /// in for the default endpoint.
    #[arg(long, value_name = "CLIENT_ID")]
    client_id: Option<String>,
    /// OIDC discovery URL of the endpoint's identity provider, for PKCE. Built
    /// in for the default endpoint.
    #[arg(long, value_name = "URL")]
    oidc_discovery_url: Option<String>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico configuration create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = CreateParams {
            profile: self.profile,
            default: self.default,
            auth_type: self.auth_type,
            api_key: self.api_key.map(Zeroizing::new),
            endpoint: self.endpoint,
            auth_session: self.auth_session,
            team: self.team,
            email: self.email,
            client_id: self.client_id,
            oidc_discovery_url: self.oidc_discovery_url,
            quiet: self.quiet.quiet,
        };
        let created = create_flow(params).await?;
        commands::json(created.profile.profile)
    }
}

/// What `configuration create` takes: its options, as [`create_flow`] reads
/// them.
#[derive(Default)]
pub(crate) struct CreateParams {
    /// The profile to create or update, by default `default`.
    pub(crate) profile: Option<String>,
    /// Make the profile the default one.
    pub(crate) default: bool,
    /// `api_key` or `pkce`; asked for in a terminal when unset.
    pub(crate) auth_type: Option<String>,
    /// The API key, zeroized when dropped; asked for in a terminal when
    /// unset.
    pub(crate) api_key: Option<Zeroizing<String>>,
    /// The endpoint, by default the SDK's default endpoint.
    pub(crate) endpoint: Option<String>,
    /// The PKCE session; asked for in a terminal when the endpoint needs
    /// one.
    pub(crate) auth_session: Option<String>,
    /// The team of a PKCE profile; asked for in a terminal when unset.
    pub(crate) team: Option<String>,
    /// The login email, for SSO; asked for in a terminal when unset.
    pub(crate) email: Option<String>,
    /// The OAuth client ID of the endpoint's identity provider.
    pub(crate) client_id: Option<String>,
    /// The OIDC discovery URL of the endpoint's identity provider.
    pub(crate) oidc_discovery_url: Option<String>,
    /// Print no messages, as `--quiet`.
    pub(crate) quiet: bool,
}

/// The flow of `configuration create`, as `decision init` runs it
/// at its configuration step: the auth type, then an API key or the
/// PKCE login, with their questions in a terminal, then the save and its
/// messages. Returns what the SDK saved.
///
/// # Errors
///
/// A failure when something is missing and there is no terminal to ask for
/// it, `Interrupted` for Ctrl-C at a question, and the SDK's errors of
/// `create_profile`, as sentences.
pub(crate) async fn create_flow(mut params: CreateParams) -> Result<ProfileCreated> {
    let quiet = params.quiet;
    let api_key = params
        .api_key
        .take()
        .filter(|api_key| !api_key.trim().is_empty());
    let oidc = params.client_id.is_some() || params.oidc_discovery_url.is_some();
    let pkce = match (&api_key, params.auth_type.as_deref()) {
        (Some(api_key), Some("pkce")) => {
            // A set `FICO_API_KEY` is the value of `--api-key`.
            let from_env = std::env::var(config::API_KEY_ENV)
                .is_ok_and(|env| env.as_str() == api_key.as_str());
            let text = match from_env {
                true => {
                    "`FICO_API_KEY` is set, and it takes precedence over `--auth-type pkce`, so \
                     the profile uses its API key. Unset `FICO_API_KEY` to create a PKCE profile."
                }
                false => {
                    "`--api-key` takes precedence over `--auth-type pkce`, so the profile uses \
                     its API key. Leave out `--api-key` to create a PKCE profile."
                }
            };
            message::warning(quiet, text);
            false
        }
        (Some(_), _) => false,
        (None, Some(auth_type)) => auth_type == "pkce",
        (None, None) if oidc => true,
        (None, None) if message::can_ask() => {
            let types = vec!["api_key".to_owned(), "pkce".to_owned()];
            message::choice("Select the authentication type", types, 0).await? == 1
        }
        (None, None) => false,
    };
    let endpoint = params
        .endpoint
        .take()
        .filter(|endpoint| !endpoint.trim().is_empty());
    let name = params
        .profile
        .take()
        .unwrap_or_else(|| "default".to_owned());
    if pkce {
        return create_pkce(params, name, endpoint).await;
    }
    let api_key = match api_key {
        Some(api_key) => api_key,
        None if message::can_ask() => loop {
            let question = format!("Enter the API key of profile `{}`", name.trim());
            let api_key = message::secret(&question).await?;
            if !api_key.trim().is_empty() {
                break api_key;
            }
            message::warning(quiet, "The API key cannot be empty. Please try again.");
        },
        None => {
            return Err(Error::Failed(
                "No API key: use `--api-key` or set `FICO_API_KEY`, since there is no terminal \
                 to ask for it in."
                    .to_owned(),
            ));
        }
    };

    let home = config::home_dir()?;
    let profile = ProfileParams::ApiKey {
        endpoint,
        api_key: api_key.to_string(),
    };
    // An API-key profile has no login.
    let created = config::create_profile(&home, &name, profile, params.default, |_| {})
        .await
        .map_err(sdk)?;
    saved(created, false, quiet)
}

/// The PKCE path of [`create_flow`], for the profile
/// `name` on `endpoint`: the SDK checks the profile, stores the OIDC
/// settings, logs in unless the session has valid tokens, and finds the
/// team. The CLI asks for what is missing, in a terminal, and calls again.
async fn create_pkce(
    params: CreateParams,
    name: String,
    endpoint: Option<String>,
) -> Result<ProfileCreated> {
    let quiet = params.quiet;
    let home = config::home_dir()?;
    let sso_email = match params.email {
        Some(email) => Some(email),
        None if message::can_ask() => {
            Some(message::text("Your login email (leave it empty if you don't use SSO)", "").await?)
        }
        None => None,
    };
    // Blank options are unset, as the SDK reads them, so that a missing one
    // is asked for.
    let given = |value: Option<String>| value.filter(|value| !value.trim().is_empty());
    let mut pkce = PkceParams {
        endpoint,
        auth_session: params.auth_session,
        sso_email,
        oidc_discovery_url: given(params.oidc_discovery_url),
        client_id: given(params.client_id),
        team: given(params.team),
    };
    // Whether any call logged in: the call that asks for the team does, and
    // the one after it finds valid tokens.
    let mut logged_in = false;
    loop {
        let created = config::create_profile(
            &home,
            &name,
            ProfileParams::Pkce(pkce.clone()),
            params.default,
            |pending| {
                logged_in = true;
                commands::auth::show_login(pending, quiet);
            },
        )
        .await;
        let error = match created {
            Ok(created) => return saved(created, logged_in, quiet),
            Err(error) => error,
        };
        // What the SDK can't decide: asked in a terminal, then the call
        // again, whose tokens are valid by then, so it logs in once.
        let problem = match &error {
            fico_sdk::Error::Profile { problem, .. } if message::can_ask() => problem,
            _ => return Err(sdk(error)),
        };
        match problem {
            // The default session belongs to the default endpoint, so a
            // session typed as `default` is asked for again.
            ProfileProblem::NoSession { endpoint, .. } => {
                let question = format!("Enter the PKCE session of endpoint `{endpoint}`");
                pkce.auth_session = Some(ask_text(&question, quiet).await?);
            }
            ProfileProblem::NoOidc { endpoint, .. } => {
                if pkce.oidc_discovery_url.is_none() {
                    let question = format!("Enter the OIDC discovery URL of endpoint `{endpoint}`");
                    pkce.oidc_discovery_url = Some(ask_text(&question, quiet).await?);
                }
                if pkce.client_id.is_none() {
                    let question = format!("Enter the OAuth client ID of endpoint `{endpoint}`");
                    pkce.client_id = Some(ask_text(&question, quiet).await?);
                }
            }
            ProfileProblem::Team {
                team: None, teams, ..
            } if !teams.is_empty() => {
                let index =
                    message::choice("Select the team of this profile", teams.clone(), 0).await?;
                pkce.team = Some(teams[index].clone());
            }
            _ => return Err(sdk(error)),
        }
    }
}

/// Asks `question` until the answer is not empty, and returns it, trimmed.
///
/// # Errors
///
/// `Interrupted` for Ctrl-C, and a failure when the question fails.
async fn ask_text(question: &str, quiet: bool) -> Result<String> {
    loop {
        let answer = message::text(question, "").await?.trim().to_owned();
        if !answer.is_empty() {
            return Ok(answer);
        }
        message::warning(quiet, "The answer cannot be empty. Please try again.");
    }
}

/// The messages of `configuration create` for `created`, which it returns.
/// `logged_in` is whether the login happened in this command, in this call
/// or in an earlier one.
fn saved(mut created: ProfileCreated, logged_in: bool, quiet: bool) -> Result<ProfileCreated> {
    let stale_session = created.stale_session.take();
    let ProfileCreated {
        profile,
        oidc_overridden,
        session,
        team,
        ..
    } = &created;
    if let Some(session) = session
        .as_ref()
        .filter(|session| logged_in || session.logged_in)
    {
        message::success(
            quiet,
            &format!("Logged in to session `{}`.", session.session),
        );
    }
    if *oidc_overridden && let Some(session) = session {
        message::warning(
            quiet,
            &format!(
                "Overriding the OIDC settings of endpoint `{}`.",
                session.endpoint
            ),
        );
    }
    unused(stale_session, quiet);
    message::success(quiet, &format!("Saved profile `{}`.", profile.name));
    match &profile.profile {
        config::Profile::ApiKey { endpoint, api_key } => {
            message::indented(quiet, "Type: `api_key`");
            if let Some(endpoint) = endpoint {
                message::indented(quiet, &format!("Endpoint: `{endpoint}`"));
            }
            message::indented(quiet, &format!("API key: `{api_key}`"));
        }
        config::Profile::Pkce { endpoint, .. } => {
            message::indented(quiet, "Type: `pkce`");
            if let Some(session) = session {
                message::indented(quiet, &format!("Session: `{}`", session.session));
            }
            if let Some(team) = team {
                message::indented(
                    quiet,
                    &format!("Team: `{}` (`{}`)", team.name, team.team_id),
                );
            }
            if let Some(endpoint) = endpoint {
                message::indented(quiet, &format!("Endpoint: `{endpoint}`"));
            }
        }
        _ => {}
    }
    Ok(created)
}

/// Warns when the tokens of `session`, which no profile uses anymore, could
/// not be deleted. The configuration is saved by then, so it is no error.
fn unused(session: Option<UnusedSession>, quiet: bool) {
    if let Some(UnusedSession {
        session,
        deleted: Err(error),
        ..
    }) = session
    {
        let text = format!(
            "Could not delete the tokens of session `{session}`, which no profile uses anymore: \
             {error}"
        );
        message::warning(quiet, &crate::sentence(&text));
    }
}

/// Delete a profile from the configuration.
///
/// Deletes the profile from `config.yaml`, after a confirmation that
/// `--yes` skips, and the tokens of its PKCE session when no other profile
/// uses that session. When it is the default profile and others exist, the
/// command asks which one becomes the default; without a terminal, make
/// another profile the default first with `fico configuration create
/// --profile <name> --default`. Deleting the last profile leaves none.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the profile `ci`, after a confirmation.

      $ fico configuration delete --profile ci

  - Delete the profile `ci` without asking for confirmation.

      $ fico configuration delete --profile ci --yes
",
)]
pub(crate) struct Delete {
    // The one exception to the shared options: here it names the profile to
    // delete, so a set `FICO_PROFILE` only fills in a missing `--profile`
    // (`main.rs`, `TARGET_PROFILE`).
    /// Profile to delete.
    #[arg(
        id = "target_profile",
        long = "profile",
        short = 'p',
        env = "FICO_PROFILE",
        value_name = "PROFILE"
    )]
    profile: String,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl Delete {
    /// Runs `fico configuration delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let home = config::home_dir()?;
        let name = self.profile.trim();
        // Before the question, so that it is not asked in vain.
        match config::get_profile(&home, name).await {
            Ok(_) => {}
            Err(fico_sdk::Error::NotFound { .. }) => {
                return Err(Error::Failed(format!("Profile `{name}` does not exist.")));
            }
            Err(error) => return Err(sdk(error)),
        }
        let question = format!("Delete profile `{name}`? This cannot be undone.");
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(quiet, &format!("Did not delete profile `{name}`."));
            return Ok(commands::declined());
        }
        let mut new_default = None;
        let deleted = loop {
            let error = match config::delete_profile(&home, name, new_default.as_deref()).await {
                Ok(deleted) => break deleted,
                Err(error) => error,
            };
            // The SDK needs the profile that becomes the default, which the
            // user picks in a terminal, then the call again.
            let profiles = match &error {
                fico_sdk::Error::Profile {
                    problem: ProfileProblem::NewDefaultNeeded { profiles, .. },
                    ..
                } if new_default.is_none() => profiles.clone(),
                _ => return Err(sdk(error)),
            };
            if !message::can_ask() {
                return Err(Error::Failed(format!(
                    "Profile `{name}` is the default profile, and there is no terminal to ask \
                     which profile becomes the default. Run `fico configuration create --profile \
                     <name> --default` first."
                )));
            }
            let question = format!(
                "Profile `{name}` is the default profile. Select the profile that becomes the \
                 default"
            );
            let index = message::choice(&question, profiles.clone(), 0).await?;
            new_default = Some(profiles[index].clone());
        };
        unused(deleted.unused_session, quiet);
        message::success(quiet, &format!("Deleted profile `{name}`."));
        if let Some(new_default) = new_default {
            message::info(
                quiet,
                &format!("Profile `{new_default}` is the default profile now."),
            );
        }
        Ok(commands::done())
    }
}

/// List the profiles, with their API keys masked.
///
/// Prints the profiles as a JSON array, the default profile first: each
/// with its name, whether it is the default, its type and its settings,
/// with the API keys masked as `ab****yz`. A table of the profiles goes to
/// stderr; `--quiet` leaves it out.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - List the profiles.

      $ fico configuration list

  - Get the name of the default profile, without the table.

      $ fico configuration list --quiet | jq -r '.[] | select(.default) | .name'
",
)]
pub(crate) struct List {
    #[command(flatten)]
    quiet: Quiet,
}

impl List {
    /// Runs `fico configuration list`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        message::in_progress(quiet, "Listing profiles...");
        let profiles = config::list_profiles(&config::home_dir()?)
            .await
            .map_err(sdk)?;
        if profiles.is_empty() {
            return Err(Error::Failed(
                "No profile is configured. Run `fico configuration create`.".to_owned(),
            ));
        }
        // The default profile first, in bold yellow.
        let mut table = Table::new();
        table.set_header(
            ["Profile name", "Type", "Session", "API Key", "Endpoint"]
                .map(|header| Cell::new(header).add_attribute(Attribute::Bold)),
        );
        let not_set = || Cell::new("Not set").add_attribute(Attribute::Italic);
        let endpoint =
            |endpoint: &Option<String>| endpoint.as_ref().map_or_else(not_set, Cell::new);
        for NamedProfile {
            name,
            profile,
            default,
            ..
        } in &profiles
        {
            let row = match profile {
                config::Profile::Pkce {
                    endpoint: url,
                    auth_session,
                    ..
                } => [
                    Cell::new(name),
                    Cell::new("pkce"),
                    Cell::new(auth_session.as_deref().unwrap_or(config::DEFAULT_SESSION)),
                    not_set(),
                    endpoint(url),
                ],
                config::Profile::ApiKey {
                    endpoint: url,
                    api_key,
                } => [
                    Cell::new(name),
                    Cell::new("api_key"),
                    Cell::new("—")
                        .add_attribute(Attribute::Italic)
                        .add_attribute(Attribute::Dim),
                    Cell::new(api_key),
                    endpoint(url),
                ],
                _ => continue,
            };
            let row = match default {
                true => row.map(|cell| cell.fg(Color::Yellow).add_attribute(Attribute::Bold)),
                false => row,
            };
            table.add_row(row);
        }
        message::table(quiet, table);
        commands::json(profiles)
    }
}
