//! `fico auth`, the PKCE path of `fico configuration`, and the PKCE
//! credentials of platform commands, through the `fico` binary, with a
//! temporary `FICO_HOME`, no terminal, mock servers for the identity
//! provider and the platform, and a fake browser first on `PATH`, which calls
//! the login's loopback callback.
#![cfg(unix)]

mod mock_server;
mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use fico_sdk::config::{ACCOUNT_HEADER, Config};
use mock_server::{MockResponse, MockServer};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// The OAuth client ID of the identity provider.
const CLIENT_ID: &str = "fico-cli";
/// An ID token for [`CLIENT_ID`] that expires in 2100: `{"aud": "fico-cli",
/// "exp": 4102444800}`, unsigned, since the SDK reads it without checking
/// its signature.
const ID_TOKEN: &str = "eyJhbGciOiJub25lIn0.eyJhdWQiOiJmaWNvLWNsaSIsImV4cCI6NDEwMjQ0NDgwMH0.c2ln";
/// An ID token for [`CLIENT_ID`] that expired in 2001.
const EXPIRED_ID_TOKEN: &str =
    "eyJhbGciOiJub25lIn0.eyJhdWQiOiJmaWNvLWNsaSIsImV4cCI6MTAwMDAwMDAwMH0.c2ln";
/// Another ID token for [`CLIENT_ID`], which a refresh issues.
const NEW_ID_TOKEN: &str =
    "eyJhbGciOiJub25lIn0.eyJhdWQiOiJmaWNvLWNsaSIsImV4cCI6NDEwMjQ0NDgwMX0.c2ln";

const GET_HARE: &[&str] = &[
    "decision",
    "platform",
    "workspace",
    "get",
    "--workspace-id",
    "hare",
];

/// The fake browser: it logs the URL it opens, then calls the login's
/// redirect URI with the URL's state, or `FAKE_BROWSER_STATE`, and a code.
const FAKE_BROWSER: &str = r#"#!/bin/sh
printf '%s\n' "$1" >> "$FAKE_BROWSER_LOG"
redirect=$(printf '%s' "$1" | sed -n 's/.*[?&]redirect_uri=\([^&]*\).*/\1/p' | sed 's/%3A/:/g; s/%2F/\//g')
state=$(printf '%s' "$1" | sed -n 's/.*[?&]state=\([^&]*\).*/\1/p')
curl -s "$redirect/?code=the-code&state=${FAKE_BROWSER_STATE:-$state}" > /dev/null
"#;

/// A FICO home, and the directory of the fake browser.
struct Home {
    home: PathBuf,
    browser: PathBuf,
}

impl Home {
    /// A new FICO home, with the fake browser.
    fn new(name: &str) -> Home {
        let home = temp_dir(name);
        let browser = temp_dir(&format!("{name}-browser"));
        for opener in ["open", "xdg-open"] {
            let path = browser.join(opener);
            std::fs::write(&path, FAKE_BROWSER).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Home { home, browser }
    }

    /// Writes `yaml` as `config.yaml`.
    fn config(&self, yaml: &str) {
        std::fs::write(self.home.join("config.yaml"), yaml).unwrap();
    }

    /// `config.yaml`, as the SDK reads it, in JSON.
    async fn read_config(&self) -> Value {
        let config = Config::load(&self.home).await.unwrap();
        serde_json::to_value(config).unwrap()
    }

    /// The token file of `session`.
    fn tokens_path(&self, session: &str) -> PathBuf {
        self.home.join("auth").join(session).join("tokens.json")
    }

    /// The tokens of `session`.
    fn tokens(&self, session: &str) -> Value {
        let text = std::fs::read_to_string(self.tokens_path(session)).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// Stores tokens of `session` for `endpoint`, with `id_token`, as a
    /// login would, valid until `expires_at`.
    fn write_tokens(&self, session: &str, endpoint: &str, id_token: &str, expires_at: &str) {
        let path = self.tokens_path(session);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let tokens = json!({
            "endpoint": endpoint,
            "token_type": "Bearer",
            "access_token": "access-0",
            "id_token": id_token,
            "refresh_token": "refresh-0",
            "expires_at": expires_at,
        });
        std::fs::write(path, tokens.to_string()).unwrap();
    }

    /// The URLs the fake browser opened.
    fn opened(&self) -> Vec<String> {
        std::fs::read_to_string(self.browser.join("opened.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Runs `fico` with `args` and `env` in this home, with the fake
    /// browser first on `PATH`, off the test's runtime, so that the mock
    /// servers keep answering.
    async fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Run {
        let mut fico = Fico::new(args)
            .env("FICO_HOME", self.home.to_str().unwrap())
            .env(
                "PATH",
                &format!(
                    "{}:{}",
                    self.browser.display(),
                    std::env::var("PATH").unwrap()
                ),
            )
            .env(
                "FAKE_BROWSER_LOG",
                self.browser.join("opened.log").to_str().unwrap(),
            );
        for (name, value) in env {
            fico = fico.env(name, value);
        }
        tokio::task::spawn_blocking(move || fico.run())
            .await
            .unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
        let _ = std::fs::remove_dir_all(&self.browser);
    }
}

/// The identity provider: a discovery document, and the token endpoint,
/// which answers with `tokens`, in order.
struct Idp {
    discovery: MockServer,
    tokens: MockServer,
}

impl Idp {
    async fn start(tokens: Vec<MockResponse>) -> Idp {
        let tokens = MockServer::start(tokens).await;
        let document = json!({
            "authorization_endpoint": format!("{}/oauth2/authorize", tokens.url()),
            "token_endpoint": format!("{}/oauth2/token", tokens.url()),
            "end_session_endpoint": format!("{}/logout", tokens.url()),
        });
        let discovery = MockServer::start(vec![MockResponse::json(200, document); 4]).await;
        Idp { discovery, tokens }
    }

    /// The `endpoints` entry of `endpoint` in `config.yaml`, with any free
    /// callback port, so tests can log in in parallel.
    fn endpoints(&self, endpoint: &str) -> String {
        let host = endpoint.trim_start_matches("http://");
        format!(
            "endpoints:\n  \"{host}\":\n    oidc_discovery_url: {}\n    client_id: {CLIENT_ID}\n    \
             callback_port: 0\n",
            self.discovery.url()
        )
    }

    /// The bodies of the requests to the token endpoint.
    fn token_requests(&self) -> Vec<String> {
        self.tokens
            .requests()
            .iter()
            .map(|request| String::from_utf8(request.body.clone()).unwrap())
            .collect()
    }
}

/// A token response with [`ID_TOKEN`].
fn issued() -> MockResponse {
    MockResponse::json(
        200,
        json!({
            "access_token": "access-1",
            "id_token": ID_TOKEN,
            "refresh_token": "refresh-1",
            "token_type": "Bearer",
            "expires_in": 3600,
        }),
    )
}

/// The teams of the user.
fn teams() -> MockResponse {
    MockResponse::json(
        200,
        json!([
            { "id": "team-1", "name": "Lynx", "role": "admin", "pending_invite": false },
            { "id": "team-2", "name": "Hare", "role": "member", "pending_invite": false },
        ]),
    )
}

/// A `config.yaml` with the PKCE profiles `work` (the default one, with the
/// team `team-1`) and `lab`, which share the session `work` on `endpoint`,
/// and `extra` profiles.
fn shared_session(endpoint: &str, extra: &str) -> String {
    format!(
        "default_profile: work\n\
         profiles:\n  \
           work:\n    auth_type: pkce\n    endpoint: {endpoint}\n    auth_session: work\n    \
             team_id: team-1\n  \
           lab:\n    auth_type: pkce\n    endpoint: {endpoint}\n    auth_session: work\n\
         {extra}"
    )
}

/// The lines of `run`'s stderr.
fn lines(run: &Run) -> Vec<&str> {
    run.stderr().lines().collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn login_logs_in_once_per_session_and_prints_the_url() {
    let home = Home::new("login");
    let idp = Idp::start(vec![issued(), issued()]).await;
    let endpoint = "http://127.0.0.1:1";
    home.config(&format!(
        "{}{}",
        shared_session(endpoint, ""),
        idp.endpoints(endpoint)
    ));

    let run = home.run(&["auth", "login", "--debug"], &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    assert_eq!(
        result["sessions"],
        json!([{
            "session": "work",
            "endpoint": endpoint,
            "profiles": ["work", "lab"],
            "expires_at": result["sessions"][0]["expires_at"],
        }])
    );
    assert!(result["sessions"][0]["expires_at"].is_string());
    let opened = home.opened();
    assert_eq!(opened.len(), 1);
    let authorize = format!("{}/oauth2/authorize?", idp.tokens.url());
    assert!(opened[0].starts_with(&authorize), "{}", opened[0]);
    assert_eq!(
        lines(&run),
        [
            "⏳ Logging in to session `work`, used by profiles `work` and `lab`. Your browser will \
             open: finish signing in there...",
            "💡 Open this URL in your browser if it does not open by itself:",
            &format!("    {}", opened[0]),
            "✅ Logged in to session `work`.",
        ]
    );
    let requests = idp.token_requests();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].contains("grant_type=authorization_code"),
        "{}",
        requests[0]
    );
    assert!(requests[0].contains("code=the-code"), "{}", requests[0]);
    let tokens = home.tokens("work");
    assert_eq!(tokens["id_token"], ID_TOKEN);
    assert_eq!(tokens["endpoint"], endpoint);
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let path = home.tokens_path("work");
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    assert_eq!(mode(&path), 0o600);

    // `--force` goes through the identity provider's logout, and the URL
    // still prints with `--quiet`.
    let run = home
        .run(
            &["auth", "login", "--profile", "lab", "--force", "--quiet"],
            &[],
        )
        .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["sessions"][0]["profiles"], json!(["lab"]));
    let opened = home.opened();
    assert_eq!(opened.len(), 2);
    let logout = format!("{}/logout?", idp.tokens.url());
    assert!(opened[1].starts_with(&logout), "{}", opened[1]);
    assert_eq!(
        run.stderr(),
        format!(
            "💡 Open this URL in your browser if it does not open by itself:\n    {}\n",
            opened[1]
        )
    );
    assert_eq!(idp.token_requests().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_login_exits_1_with_nothing_on_stdout() {
    let home = Home::new("login-bad-state");
    let idp = Idp::start(vec![issued()]).await;
    let endpoint = "http://127.0.0.1:1";
    home.config(&format!(
        "{}{}",
        shared_session(endpoint, ""),
        idp.endpoints(endpoint)
    ));
    let run = home
        .run(
            &["auth", "login", "--profile", "work"],
            &[("FAKE_BROWSER_STATE", "forged")],
        )
        .await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    let lines = lines(&run);
    assert_eq!(
        lines[lines.len() - 2..],
        [
            "🚧 Warning: Login failed for session `work`: the callback's state does not match \
             this login's, which may be a login CSRF attempt: log in again.",
            "❌ Error: Login failed for profile `work`.",
        ]
    );
    assert!(idp.token_requests().is_empty());
    assert!(!home.tokens_path("work").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn login_warns_when_the_sso_lookup_fails() {
    let home = Home::new("login-sso");
    let idp = Idp::start(vec![issued()]).await;
    let platform = MockServer::start(vec![MockResponse::new(500)]).await;
    let endpoint = platform.url();
    home.config(&format!(
        "default_profile: work\n\
         profiles:\n  \
           work:\n    auth_type: pkce\n    endpoint: {endpoint}\n    auth_session: work\n    \
             sso_domain: example.com\n\
         {}",
        idp.endpoints(endpoint)
    ));
    let run = home.run(&["auth", "login"], &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        lines(&run)[1],
        "🚧 Warning: Failed to check SSO status for domain `example.com`. Falling back to \
         standard login."
    );
    let requests = platform.requests();
    assert_eq!(
        requests[0].target,
        "/v1/enterprise/sso/domain?domain=example.com"
    );
    assert_eq!(requests[0].header("authorization"), None);
    assert!(!home.opened()[0].contains("identity_provider"));
}

#[tokio::test(flavor = "multi_thread")]
async fn login_checks_the_profiles() {
    let home = Home::new("login-profiles");
    let run = home.run(&["auth", "login"], &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "sessions": [] }));
    assert_eq!(
        run.stderr(),
        "💡 No pkce profiles found. Use `fico configuration create --auth-type pkce` to create \
         one.\n"
    );

    // `lab`'s endpoint has no OIDC settings: it is skipped, and fails.
    home.config(
        "default_profile: ci\n\
         profiles:\n  \
           ci:\n    auth_type: api_key\n    api_key: ci-key\n    endpoint: https://api.example.com\n  \
           lab:\n    auth_type: pkce\n    endpoint: https://api.example.com\n    auth_session: lab\n",
    );
    let cases: [(&[&str], &str); 3] = [
        (
            &["auth", "login", "--profile", "staging"],
            "❌ Error: Profile `staging` does not exist. Use `fico configuration create` to \
             create it.\n",
        ),
        (
            &["auth", "login", "--profile", "ci"],
            "❌ Error: Profile `ci` is not a pkce profile (it is `api_key`). Only pkce profiles \
             need `fico auth login`.\n",
        ),
        (
            &["auth", "login"],
            "🚧 Warning: Skipping profile `lab`: no OIDC settings for endpoint \
             `https://api.example.com`. Run `fico configuration create` for this endpoint \
             first.\n\
             ❌ Error: Login failed for profile `lab`.\n",
        ),
    ];
    for (args, stderr) in cases {
        let run = home.run(args, &[]).await;
        assert_eq!(run.code(), Some(1), "{args:?}");
        assert_eq!(run.stdout(), "", "{args:?}");
        assert_eq!(run.stderr(), stderr, "{args:?}");
    }
    assert!(home.opened().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn logout_deletes_the_tokens_of_the_sessions() {
    let home = Home::new("logout");
    let endpoint = "https://api.example.com";
    home.config(&shared_session(
        endpoint,
        "  ci:\n    auth_type: api_key\n    api_key: ci-key\n    endpoint: https://api.example.com\n  \
           solo:\n    auth_type: pkce\n    endpoint: https://api.example.com\n    auth_session: solo\n",
    ));
    home.write_tokens("work", endpoint, ID_TOKEN, "2100-01-01T00:00:00.000000Z");
    let run = home.run(&["auth", "logout"], &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json(),
        json!({ "sessions": [
            { "session": "solo", "endpoint": endpoint, "profiles": ["solo"] },
            { "session": "work", "endpoint": endpoint, "profiles": ["work", "lab"] },
        ] })
    );
    // `solo` had no tokens, and is logged out all the same.
    assert_eq!(
        run.stderr(),
        "✅ Logged out of session `solo`.\n✅ Logged out of session `work`.\n"
    );
    assert!(!home.tokens_path("work").exists());

    let run = home.run(&["auth", "logout", "--profile", "ci"], &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "❌ Error: Profile `ci` is not a pkce profile (it is `api_key`). Only pkce profiles \
         store tokens that can be deleted.\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blank_profile_is_read_as_unset() {
    let home = Home::new("blank-profile");
    let endpoint = "https://api.example.com";
    home.config(&shared_session(endpoint, ""));
    let run = home.run(&["auth", "logout"], &[("FICO_PROFILE", "")]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let run = home.run(&["auth", "logout", "--profile", " "], &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
}

#[tokio::test(flavor = "multi_thread")]
async fn create_logs_in_and_saves_a_pkce_profile() {
    let home = Home::new("create-pkce");
    let idp = Idp::start(vec![issued()]).await;
    let sso = MockResponse::json(200, json!({ "enabled": false, "domain_identifier": null }));
    let platform = MockServer::start(vec![sso, teams()]).await;
    let endpoint = platform.url();
    // The endpoint's stored settings take any free callback port.
    home.config(&idp.endpoints(endpoint));
    let run = home
        .run(
            &[
                "configuration",
                "create",
                "--profile",
                "work",
                "--auth-type",
                "pkce",
                "--endpoint",
                endpoint,
                "--auth-session",
                "Work",
                "--oidc-discovery-url",
                idp.discovery.url(),
                "--client-id",
                CLIENT_ID,
                "--email",
                "ada@example.com",
                "--team",
                "hare",
            ],
            &[],
        )
        .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let profile = json!({
        "auth_type": "pkce",
        "endpoint": endpoint,
        "auth_session": "work",
        "team_id": "team-2",
        "sso_domain": "example.com",
    });
    assert_eq!(run.json(), profile);
    let config = home.read_config().await;
    assert_eq!(config["profiles"]["work"], profile);
    assert_eq!(config["default_profile"], "work");
    let lines = lines(&run);
    assert_eq!(
        lines[0],
        "⏳ Logging in to session `work`, used by profile `work`. Your browser will open: \
         finish signing in there..."
    );
    assert_eq!(
        lines[lines.len() - 6..],
        [
            "✅ Logged in to session `work`.",
            "✅ Saved profile `work`.",
            "    Type: `pkce`",
            "    Session: `work`",
            "    Team: `Hare` (`team-2`)",
            &format!("    Endpoint: `{endpoint}`"),
        ]
    );
    assert_eq!(home.opened().len(), 1);
    assert_eq!(home.tokens("work")["id_token"], ID_TOKEN);
    let requests = platform.requests();
    assert_eq!(
        requests[0].target,
        "/v1/enterprise/sso/domain?domain=example.com"
    );
    assert_eq!(requests[1].target, "/v1/internal/me/organization");
    let bearer = format!("Bearer {ID_TOKEN}");
    assert_eq!(requests[1].header("authorization"), Some(bearer.as_str()));
}

#[tokio::test(flavor = "multi_thread")]
async fn create_reuses_valid_tokens_and_stores_the_oidc_settings() {
    let home = Home::new("create-pkce-tokens");
    let platform = MockServer::start(vec![teams(), teams()]).await;
    let endpoint = platform.url();
    home.write_tokens("work", endpoint, ID_TOKEN, "2100-01-01T00:00:00.000000Z");
    let create = |team: &'static str| {
        [
            "configuration",
            "create",
            "--profile",
            "work",
            "--auth-type",
            "pkce",
            "--endpoint",
            endpoint,
            "--auth-session",
            "work",
            "--oidc-discovery-url",
            "https://idp.example.com",
            "--client-id",
            CLIENT_ID,
            "--team",
            team,
        ]
    };
    let run = home.run(&create("Lynx"), &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["team_id"], "team-1");
    assert!(home.opened().is_empty());
    assert!(!run.stderr().contains("Logging in"), "{}", run.stderr());
    let host = endpoint.trim_start_matches("http://");
    assert_eq!(
        home.read_config().await["endpoints"][host],
        json!({
            "oidc_discovery_url": "https://idp.example.com/.well-known/openid-configuration",
            "client_id": CLIENT_ID,
        })
    );

    // A team that is not the user's: the error lists the user's teams.
    let run = home.run(&create("Badger"), &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!(
            "❌ Error: No team is named `Badger` on `{endpoint}`. Use `--team` with one of `Hare` \
             and `Lynx`.\n"
        )
    );
    let config = home.read_config().await;
    assert_eq!(config["profiles"]["work"]["team_id"], "team-1");
}

#[tokio::test(flavor = "multi_thread")]
async fn create_without_a_team_lists_the_teams_and_keeps_the_login() {
    let home = Home::new("create-pkce-no-team");
    let idp = Idp::start(vec![issued()]).await;
    let platform = MockServer::start(vec![teams(), teams()]).await;
    let endpoint = platform.url();
    home.config(&idp.endpoints(endpoint));
    let create = |extra: &[&'static str]| {
        let mut args = vec![
            "configuration",
            "create",
            "--profile",
            "work",
            "--auth-type",
            "pkce",
            "--endpoint",
            endpoint,
            "--auth-session",
            "work",
        ];
        args.extend(extra);
        args
    };
    // Without a terminal and `--team`, the login happens, then the error
    // lists the teams.
    let run = home.run(&create(&[]), &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().ends_with(
            "❌ Error: No team: use `--team` with one of `Hare` and `Lynx`, since there is no \
             terminal to ask for it in.\n"
        ),
        "{}",
        run.stderr()
    );
    assert_eq!(home.opened().len(), 1);
    assert!(home.read_config().await["profiles"]["work"].is_null());

    // The session kept its tokens, so the second call does not log in.
    let run = home.run(&create(&["--team", "Lynx"]), &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["team_id"], "team-1");
    assert_eq!(home.opened().len(), 1);
    assert_eq!(idp.token_requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_pkce_fails_before_a_login_without_a_terminal() {
    let home = Home::new("create-pkce-fails");
    let create = |extra: &[&'static str]| {
        let mut args = vec![
            "configuration",
            "create",
            "--auth-type",
            "pkce",
            "--endpoint",
            "api.example.com",
        ];
        args.extend(extra);
        args
    };
    let cases = [
        (
            create(&["--team", "Hare"]),
            "❌ Error: No session: use `--auth-session`, since the default session belongs to the \
             default endpoint.\n",
        ),
        (
            create(&["--auth-session", "work", "--team", "Hare"]),
            "❌ Error: Endpoint `https://api.example.com` has no OIDC settings: use \
             `--oidc-discovery-url` and `--client-id`, since there is no terminal to ask for \
             them in.\n",
        ),
    ];
    for (args, stderr) in cases {
        let run = home.run(&args, &[]).await;
        assert_eq!(run.code(), Some(1), "{args:?}");
        assert_eq!(run.stdout(), "", "{args:?}");
        assert_eq!(run.stderr(), stderr, "{args:?}");
    }
    assert!(!home.home.join("config.yaml").exists());
    assert!(home.opened().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn tokens_go_once_no_profile_uses_their_session() {
    let home = Home::new("forget");
    let endpoint = "https://api.example.com";
    home.config(&format!(
        "default_profile: solo\n\
         profiles:\n  \
           solo:\n    auth_type: pkce\n    endpoint: {endpoint}\n    auth_session: solo\n  \
           work:\n    auth_type: pkce\n    endpoint: {endpoint}\n    auth_session: work\n  \
           lab:\n    auth_type: pkce\n    endpoint: {endpoint}\n    auth_session: work\n"
    ));
    for session in ["solo", "work"] {
        home.write_tokens(session, endpoint, ID_TOKEN, "2100-01-01T00:00:00.000000Z");
    }
    let delete = |profile: &'static str| ["configuration", "delete", "--profile", profile, "--yes"];
    // `work` still uses the session of `lab`.
    let run = home.run(&delete("lab"), &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(home.tokens_path("work").exists());
    let run = home.run(&delete("work"), &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(!home.tokens_path("work").exists());
    // A PKCE profile that turns into an API-key one leaves its session.
    let run = home
        .run(
            &[
                "configuration",
                "create",
                "--profile",
                "solo",
                "--endpoint",
                endpoint,
                "--api-key",
                "key-1234",
            ],
            &[],
        )
        .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(!home.tokens_path("solo").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_platform_command_sends_the_session_token_and_the_team() {
    let home = Home::new("platform-pkce");
    let workspace = json!({ "id": "hare", "name": "Hare", "locked": false });
    let responses = vec![MockResponse::json(200, workspace.clone()); 2];
    let platform = MockServer::start(responses).await;
    let endpoint = platform.url();
    home.config(&shared_session(endpoint, ""));
    home.write_tokens("work", endpoint, ID_TOKEN, "2100-01-01T00:00:00.000000Z");
    let run = home.run(GET_HARE, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), workspace);
    let requests = platform.requests();
    let bearer = format!("Bearer {ID_TOKEN}");
    assert_eq!(requests[0].header("authorization"), Some(bearer.as_str()));
    assert_eq!(requests[0].header(ACCOUNT_HEADER), Some("team-1"));

    // `FICO_API_KEY` beats the session, and sends no team.
    let run = home.run(GET_HARE, &[("FICO_API_KEY", "secret")]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let requests = platform.requests();
    assert_eq!(requests[1].header("authorization"), Some("Bearer secret"));
    assert_eq!(requests[1].header(ACCOUNT_HEADER), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expired_token_is_refreshed_first() {
    let home = Home::new("platform-refresh");
    let refreshed = MockResponse::json(
        200,
        json!({
            "access_token": "access-2",
            "id_token": NEW_ID_TOKEN,
            "token_type": "Bearer",
            "expires_in": 3600,
        }),
    );
    let idp = Idp::start(vec![refreshed]).await;
    let workspace = json!({ "id": "hare", "name": "Hare", "locked": false });
    let platform = MockServer::start(vec![MockResponse::json(200, workspace)]).await;
    let endpoint = platform.url();
    home.config(&format!(
        "{}{}",
        shared_session(endpoint, ""),
        idp.endpoints(endpoint)
    ));
    home.write_tokens(
        "work",
        endpoint,
        EXPIRED_ID_TOKEN,
        "2001-01-01T00:00:00.000000Z",
    );
    let run = home.run(GET_HARE, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let requests = idp.token_requests();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].contains("grant_type=refresh_token"),
        "{}",
        requests[0]
    );
    assert!(
        requests[0].contains("refresh_token=refresh-0"),
        "{}",
        requests[0]
    );
    let bearer = format!("Bearer {NEW_ID_TOKEN}");
    assert_eq!(
        platform.requests()[0].header("authorization"),
        Some(bearer.as_str())
    );
    // The refresh token is kept, since the response left it out.
    let tokens = home.tokens("work");
    assert_eq!(tokens["id_token"], NEW_ID_TOKEN);
    assert_eq!(tokens["refresh_token"], "refresh-0");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_without_tokens_is_not_logged_in() {
    let home = Home::new("platform-no-tokens");
    home.config(&shared_session("http://127.0.0.1:1", ""));
    let cases: [(&[&str], &str); 2] = [
        (
            &["--profile", "lab"],
            "❌ Error: Session `work` of profile `lab` is not logged in. Run `fico auth login \
             --profile lab`.\n",
        ),
        (
            &[],
            "❌ Error: Session `work` is not logged in. Run `fico auth login`.\n",
        ),
    ];
    for (extra, stderr) in cases {
        let mut args = GET_HARE.to_vec();
        args.extend(extra);
        let run = home.run(&args, &[]).await;
        assert_eq!(run.code(), Some(1), "{extra:?}");
        assert_eq!(run.stdout(), "", "{extra:?}");
        assert!(run.stderr().ends_with(stderr), "{}", run.stderr());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rejected_credentials_name_their_profile() {
    let home = Home::new("platform-rejected");
    let rejected = MockResponse::json(401, json!({ "status": "error", "error": "unauthorized" }));
    let platform = MockServer::start(vec![rejected; 2]).await;
    let endpoint = platform.url();
    home.config(&shared_session(endpoint, ""));
    home.write_tokens("work", endpoint, ID_TOKEN, "2100-01-01T00:00:00.000000Z");
    let cases: [(&[&str], &str); 2] = [
        (
            &["--profile", "lab"],
            "❌ Error: The credentials of profile `lab` are missing or expired. Run `fico auth \
             login --profile lab`.\n",
        ),
        (
            &[],
            "❌ Error: The credentials of the default profile are missing or expired. Run `fico \
             auth login`.\n",
        ),
    ];
    for (extra, stderr) in cases {
        let mut args = GET_HARE.to_vec();
        args.extend(extra);
        let run = home.run(&args, &[]).await;
        assert_eq!(run.code(), Some(1), "{extra:?}");
        assert_eq!(run.stdout(), "", "{extra:?}");
        assert!(run.stderr().ends_with(stderr), "{}", run.stderr());
    }
}
