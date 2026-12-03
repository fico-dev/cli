//! `fico mcp`: the SDK's MCP server, with the CLI's profiles.

use std::net::{IpAddr, SocketAddr};
use std::path::Path;

use clap::{Args, Subcommand};
use fico_sdk::auth::ProfileProvider;
use fico_sdk::config::{self, Config, Env, EnvOverride};
use fico_sdk::mcp::{self, HttpOptions, Mode, RequestInfo, SurfaceOptions};
use fico_sdk::tool::Context;
use serde_json::Value;

use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Quiet};
use crate::{Error, Result};

/// Model Context Protocol (MCP) server for LLM integrations.
///
/// Start an MCP server so that any MCP-compatible client (Claude Code,
/// Cursor, VS Code, etc.) can interact with the FICO platform through
/// natural language.
#[derive(Subcommand)]
#[command(after_long_help = "\
Quick start:

  - Register with Claude Code.

      $ claude mcp add fico -- fico mcp serve
")]
pub(crate) enum Mcp {
    Serve(Serve),
}

impl Mcp {
    /// Runs the `fico mcp` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Mcp::Serve(command) => command.run().await,
        }
    }
}

/// Start the FICO MCP server.
///
/// Serves the operations of the FICO platform as tools that any MCP client
/// can call. With the default transport, `stdio`, the client starts the
/// command and talks to it over stdin and stdout, as Claude Code, Cursor and
/// most local clients expect: stdout carries only the protocol, and the
/// server stops when the client closes stdin. The local operations, which
/// run workspaces and read and write files on this machine, are served too.
///
/// With `--transport http`, the server listens on `--host` and `--port`
/// until Ctrl-C, without the local operations. It checks each request's
/// `Host` and `Origin` headers against `--allowed-host` and
/// `--allowed-origin`.
///
/// Every call acts with the credentials of the profile (`FICO_PROFILE`,
/// else `--profile`, else the default profile), or of `FICO_API_KEY`. A
/// client's own token is never sent to the platform. Over HTTP there is no
/// login: anyone who can reach the server acts with these credentials, so
/// it listens on this machine only by default. Without a profile, only the
/// local operations work, over stdio.
#[derive(Args)]
#[command(
    // No `--output`: in stdio mode, stdout carries the protocol.
    args = [options::debug()],
    after_long_help = "\
Examples:

  - Serve the tools on stdin and stdout, as an MCP client starts it.

      $ fico mcp serve

  - Register the server with Claude Code, with the profile `ci`.

      $ claude mcp add fico -- fico mcp serve --profile ci

  - Serve every operation as its own tool, and only those that read.

      $ fico mcp serve --mode granular --read-only

  - Serve over HTTP on port 9090 of this machine.

      $ fico mcp serve --transport http --port 9090

  - Serve over HTTP on every interface, for clients that reach it as
    `mcp.example.com`.

      $ fico mcp serve --transport http --host 0.0.0.0 \\
          --allowed-host mcp.example.com
",
)]
pub(crate) struct Serve {
    /// How clients reach the server: its stdin and stdout, or HTTP.
    #[arg(long, value_name = "TRANSPORT", value_parser = ["stdio", "http"], default_value = "stdio")]
    transport: String,
    /// IP address to listen on. HTTP only. The server has no login, so
    /// anyone who can reach it acts with the profile: the default keeps it
    /// on this machine.
    #[arg(long, value_name = "HOST", default_value = "127.0.0.1")]
    host: IpAddr,
    /// Port to listen on. HTTP only.
    #[arg(long, value_name = "PORT", default_value_t = 8080)]
    port: u16,
    /// Host name, or `host:port`, that a request's `Host` header may name;
    /// other requests get 403. Repeat it for each one. Giving any replaces
    /// the defaults, `localhost`, `127.0.0.1` and `::1`. HTTP only.
    #[arg(long, value_name = "HOST")]
    allowed_host: Vec<String>,
    /// Browser origin that may call the server, with its scheme and port,
    /// e.g. `https://app.example.com:443` (`:*` matches any port); other
    /// origins get 403. Repeat it for each one. By default, every request
    /// from a browser is refused. HTTP only.
    #[arg(long, value_name = "ORIGIN")]
    allowed_origin: Vec<String>,
    /// Which tools the server advertises: `default`, the workflow tools and
    /// four tools that find and call every other operation; `minimal`, only
    /// those four; or `granular`, every operation as its own tool.
    #[arg(
        long,
        value_name = "MODE",
        value_parser = ["default", "minimal", "granular"],
        default_value = "default",
    )]
    mode: String,
    /// Advertise only the tools that read, and none that start, change or
    /// delete anything.
    #[arg(long)]
    read_only: bool,
    /// Also serve the operations that administer the whole account: the
    /// account, SSO and integrations.
    #[arg(long)]
    admin: bool,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Serve {
    /// Runs `fico mcp serve`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let mode = match self.mode.as_str() {
            "minimal" => Mode::Minimal,
            "granular" => Mode::Granular,
            // `default`: clap checked the value.
            _ => Mode::Default,
        };
        let surface = SurfaceOptions::default()
            .mode(mode)
            .read_only(self.read_only)
            .admin(self.admin);
        let home = config::home_dir()?;
        let provider = provider(&home, &self.profile, quiet).await?;
        if self.transport == "http" {
            let Some(provider) = provider else {
                return Err(Error::Failed(
                    "No profile is configured. Run `fico configuration create`.".to_owned(),
                ));
            };
            let addr = SocketAddr::new(self.host, self.port);
            let mut options = HttpOptions::default()
                .allowed_origins(self.allowed_origin)
                .surface(surface);
            // An empty list turns the check off, so the defaults stay unless
            // some are given.
            if !self.allowed_host.is_empty() {
                options = options.allowed_hosts(self.allowed_host);
            }
            if !self.host.is_loopback() {
                message::warning(
                    quiet,
                    &format!(
                        "`{}` is not a loopback address, and the server has no login: anyone \
                         who can reach it acts with the credentials of the profile.",
                        self.host
                    ),
                );
            }
            message::in_progress(
                quiet,
                &format!("Serving MCP over HTTP on `http://{addr}` until Ctrl-C..."),
            );
            // It returns only when it can't listen on `addr`.
            mcp::serve_http(move |info| provider.context(info), addr, options).await?;
            return Ok(Value::Null);
        }
        let local = configuration::local()?;
        match provider {
            Some(provider) => {
                message::in_progress(quiet, "Serving MCP over stdio...");
                let provider = provider.with_local(local);
                mcp::serve_stdio(move |info| provider.context(info), surface).await?;
            }
            None => {
                message::warning(
                    quiet,
                    "No profile is configured, so only the local tools work. Run `fico \
                     configuration create`.",
                );
                message::in_progress(quiet, "Serving MCP over stdio...");
                let provider = move |_: RequestInfo| {
                    let context = Context::new().with_local(local.clone());
                    async move { Ok::<_, fico_sdk::Error>(context) }
                };
                mcp::serve_stdio(provider, surface).await?;
            }
        }
        // stdout carried the protocol: no result.
        Ok(Value::Null)
    }
}

/// The provider of every call's context, for `profile`: `None` when
/// nothing is configured. It refreshes the profile's tokens on each call.
/// Prints the warnings once, unless `quiet`. Makes no request.
///
/// # Errors
///
/// A failure when `config.yaml` can't be read, the profile does not exist,
/// or the environment is not valid.
async fn provider(home: &Path, profile: &Profile, quiet: bool) -> Result<Option<ProfileProvider>> {
    let config = Config::load(home).await.map_err(|error| match error {
        fico_sdk::Error::Invalid { reason, .. } => {
            Error::Failed(format!("{}.", message::capitalize(&reason)))
        }
        error => error.into(),
    })?;
    let resolved = match config.resolve(profile.profile.as_deref(), &Env::from_process()) {
        Ok(Some(resolved)) => resolved,
        Ok(None) => return Ok(None),
        Err(fico_sdk::Error::NotFound { id, .. }) => {
            return Err(Error::Failed(format!("Profile `{id}` does not exist.")));
        }
        // The SDK's reason says what is wrong, e.g. that `FICO_ENDPOINT` is
        // not a valid endpoint.
        Err(fico_sdk::Error::Invalid { reason, .. }) => {
            return Err(Error::Failed(format!("{}.", message::capitalize(&reason))));
        }
        Err(fico_sdk::Error::Profile {
            profile,
            problem: fico_sdk::ProfileProblem::NoEndpoint,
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
    let user_agent = format!(
        "fico-cli/{} ({}; {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let provider = ProfileProvider::new(home, &resolved, |builder| builder.user_agent(user_agent))?;
    Ok(Some(provider))
}
