//! `fico auth`: PKCE logins.

use clap::{Args, Subcommand};
use fico_sdk::auth::{self, LoginOptions, PendingLogin, SessionLogin, SessionLogout};
use fico_sdk::config;
use serde::Serialize;
use serde_json::Value;

use crate::browser;
use crate::commands;
use crate::message;
use crate::options::{self, Profile, Quiet};
use crate::{Error, Result};

/// Authenticate and manage login sessions.
///
/// Log in to the FICO platform in the browser, for profiles that
/// authenticate with PKCE, and log out of their sessions. Profiles with an
/// API key need no login.
#[derive(Subcommand)]
pub(crate) enum Auth {
    Login(Login),
    Logout(Logout),
}

impl Auth {
    /// Runs the `fico auth` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Auth::Login(command) => command.run().await,
            Auth::Logout(command) => command.run().await,
        }
    }
}

/// The result of `auth login` and `auth logout`: `{"sessions": […]}`.
#[derive(Serialize)]
struct Sessions<T> {
    sessions: Vec<T>,
}

/// Log in with the browser, for profiles that use PKCE.
///
/// Logs in to the FICO platform for the profile `--profile`, or for every
/// PKCE profile, the default one first. Profiles that share a session log in
/// once. The command opens the identity provider's sign-in page in your
/// browser, and prints its URL too, to open by hand on a machine without a
/// browser, then waits up to 5 minutes for you to finish signing in there.
/// The tokens are stored in `auth/<session>/tokens.json`, in the FICO home,
/// and refresh on use. Use `--force` to sign in from scratch, e.g. as
/// another user.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Log in to the sessions of every PKCE profile.

      $ fico auth login

  - Log in to the session of the profile `work`.

      $ fico auth login --profile work

  - Sign in to the session of the profile `work` from scratch, e.g. as
    another user.

      $ fico auth login --profile work --force
",
)]
pub(crate) struct Login {
    /// Log out at the identity provider first, to start a fresh session.
    #[arg(long, short = 'f')]
    force: bool,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Login {
    /// Runs `fico auth login`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let home = config::home_dir()?;
        let options = LoginOptions::new().force(self.force);
        let results =
            auth::login_profiles(&home, profile_name(&self.profile), options, |pending| {
                show_login(pending, quiet);
            })
            .await
            .map_err(|error| profile_error(error, "Only pkce profiles need `fico auth login`."))?;
        if results.is_empty() {
            message::info(
                quiet,
                "No pkce profiles found. Use `fico configuration create --auth-type pkce` to \
                 create one.",
            );
            return commands::json(Sessions::<Value> { sessions: vec![] });
        }

        let mut logged_in = Vec::new();
        let mut failed: Vec<String> = Vec::new();
        for result in results {
            match result {
                SessionLogin::LoggedIn(login) => {
                    message::success(quiet, &format!("Logged in to session `{}`.", login.session));
                    logged_in.push(login);
                }
                SessionLogin::Failed { session, error, .. } => {
                    let reason = match error {
                        fico_sdk::Error::Login { reason, .. } => reason,
                        error => error.to_string(),
                    };
                    let text = format!("Login failed for session `{}`: {reason}", session.session);
                    message::warning(quiet, &message::sentence(&text));
                    failed.extend(session.profiles);
                }
                SessionLogin::Skipped { session, .. } => {
                    for profile in session.profiles {
                        message::warning(
                            quiet,
                            &format!(
                                "Skipping profile `{profile}`: no OIDC settings for endpoint \
                                 `{}`. Run `fico configuration create` for this endpoint first.",
                                session.endpoint
                            ),
                        );
                        failed.push(profile);
                    }
                }
                _ => {}
            }
        }
        match failed.as_slice() {
            [] => commands::json(Sessions {
                sessions: logged_in,
            }),
            [profile] => Err(Error::Failed(format!(
                "Login failed for profile `{profile}`."
            ))),
            profiles => Err(Error::Failed(format!(
                "Login failed for profiles {}.",
                listed(profiles)
            ))),
        }
    }
}

/// Shows a login that waits for the browser, as `auth login` and
/// `configuration create` do: what logs in, the SSO fallback, and the
/// authorization URL, which it opens in the browser and prints too, even
/// with `quiet`, since the login can't finish without it.
pub(crate) fn show_login(pending: &PendingLogin, quiet: bool) {
    let session = pending.session();
    let text = match session.profiles.as_slice() {
        [profile] => format!(
            "Logging in to session `{}`, used by profile `{profile}`. Your browser will open: \
             finish signing in there...",
            session.session
        ),
        profiles => format!(
            "Logging in to session `{}`, used by profiles {}. Your browser will open: finish \
             signing in there...",
            session.session,
            listed(profiles)
        ),
    };
    message::in_progress(quiet, &text);
    if pending.sso_lookup_failed()
        && let Some(domain) = &session.sso_domain
    {
        message::warning(
            quiet,
            &format!(
                "Failed to check SSO status for domain `{domain}`. Falling back to standard \
                 login."
            ),
        );
    }
    let url = pending.authorization_url();
    message::info(
        false,
        "Open this URL in your browser if it does not open by itself:",
    );
    message::indented(false, url);
    // The URL is printed above, so a browser that can't start needs no line.
    let _ = browser::open(url);
}

/// Log out and delete the stored tokens of PKCE sessions.
///
/// Deletes the tokens of the session of the profile `--profile`, or of every
/// PKCE session. Profiles that share a session are logged out together.
/// Nothing is revoked at the identity provider, so the browser stays signed
/// in there: `fico auth login --force` signs in from scratch.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Log out of the sessions of every PKCE profile.

      $ fico auth logout

  - Log out of the session of the profile `work`.

      $ fico auth logout --profile work
",
)]
pub(crate) struct Logout {
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Logout {
    /// Runs `fico auth logout`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let home = config::home_dir()?;
        let results = auth::logout_profiles(&home, profile_name(&self.profile))
            .await
            .map_err(|error| {
                profile_error(
                    error,
                    "Only pkce profiles store tokens that can be deleted.",
                )
            })?;
        if results.is_empty() {
            message::info(
                quiet,
                "No pkce profiles found. Use `fico configuration create --auth-type pkce` to \
                 create one.",
            );
            return commands::json(Sessions::<Value> { sessions: vec![] });
        }

        let mut logged_out = Vec::new();
        let mut failed: Vec<String> = Vec::new();
        for result in results {
            match result {
                SessionLogout::LoggedOut { session, .. } => {
                    message::success(
                        quiet,
                        &format!("Logged out of session `{}`.", session.session),
                    );
                    logged_out.push(session);
                }
                SessionLogout::Failed { session, error, .. } => {
                    let name = session.session;
                    let text = format!("Failed to log out of session `{name}`: {error}");
                    message::warning(quiet, &message::sentence(&text));
                    failed.push(name);
                }
                _ => {}
            }
        }
        match failed.as_slice() {
            [] => commands::json(Sessions {
                sessions: logged_out,
            }),
            [session] => Err(Error::Failed(format!(
                "Logout failed for session `{session}`."
            ))),
            sessions => Err(Error::Failed(format!(
                "Logout failed for sessions {}.",
                listed(sessions)
            ))),
        }
    }
}

/// `--profile` or `FICO_PROFILE`, trimmed, or `None` when it is unset or
/// blank, as platform commands read it.
fn profile_name(profile: &Profile) -> Option<&str> {
    profile
        .profile
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

/// The error of `login_profiles` or `logout_profiles`: a profile that does
/// not exist, or is not a PKCE profile, which `only` explains; else the
/// SDK's reason.
fn profile_error(error: fico_sdk::Error, only: &str) -> Error {
    match error {
        fico_sdk::Error::NotFound { id, .. } => Error::Failed(format!(
            "Profile `{id}` does not exist. Use `fico configuration create` to create it."
        )),
        fico_sdk::Error::Profile {
            profile,
            problem: fico_sdk::ProfileProblem::NotPkce { auth_type, .. },
            ..
        } => Error::Failed(format!(
            "Profile `{profile}` is not a pkce profile (it is `{auth_type}`). {only}"
        )),
        error => commands::configuration::sdk(error),
    }
}

/// `names` in backticks, as a list: "`a` and `b`", or "`a`, `b` and `c`".
pub(crate) fn listed(names: &[String]) -> String {
    let quoted: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}
