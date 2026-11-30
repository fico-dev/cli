//! `fico configuration` and the profiles that platform commands resolve,
//! through the `fico` binary, with a temporary `FICO_HOME` and no terminal.

mod mock_server;
mod support;

use std::path::Path;

use fico_sdk::config::Config;
use mock_server::{MockResponse, MockServer};
use serde_json::json;
use support::{API_KEY, Fico, temp_dir};

const GET_HARE: &[&str] = &[
    "decision",
    "platform",
    "workspace",
    "get",
    "--workspace-id",
    "hare",
];

/// Writes `yaml` as the `config.yaml` of the FICO home `home`.
fn write_config(home: &Path, yaml: &str) {
    std::fs::write(home.join("config.yaml"), yaml).unwrap();
}

/// Runs `GET_HARE` with `extra` arguments and `env`, and `FICO_ENDPOINT` set
/// to a mock server that answers once, with `home` as the FICO home, and
/// returns the run and the bearer token of the request, if one was made.
async fn get_hare(
    home: &Path,
    extra: &'static [&'static str],
    env: &'static [(&'static str, &'static str)],
) -> (support::Run, Option<String>) {
    let workspace = json!({ "id": "hare", "name": "Hare", "locked": false });
    let server = MockServer::start(vec![MockResponse::json(200, workspace)]).await;
    let url = server.url().to_owned();
    let home = home.to_owned();
    let run = tokio::task::spawn_blocking(move || {
        let mut args = GET_HARE.to_vec();
        args.extend(extra);
        let mut fico = Fico::new(&args)
            .env("FICO_HOME", home.to_str().unwrap())
            .env("FICO_ENDPOINT", &url);
        for (name, value) in env {
            fico = fico.env(name, value);
        }
        fico.run()
    })
    .await
    .unwrap();
    let bearer = server
        .requests()
        .first()
        .and_then(|request| request.header("authorization").map(str::to_owned));
    (run, bearer)
}

/// `fico` with `args`, and `home` as the FICO home.
fn fico(home: &Path, args: &[&str]) -> Fico {
    Fico::new(args).env("FICO_HOME", home.to_str().unwrap())
}

/// The `config.yaml` of the FICO home `home`, as the SDK reads it, in JSON.
fn read_config(home: &Path) -> serde_json::Value {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let config = runtime.block_on(Config::load(home)).unwrap();
    serde_json::to_value(config).unwrap()
}

/// A `config.yaml` with the API-key profiles `default` (the default one) and
/// `ci`, on `endpoint`.
fn two_profiles(endpoint: &str) -> String {
    format!(
        "default_profile: default\n\
         profiles:\n  \
           default:\n    auth_type: api_key\n    api_key: default-key\n    endpoint: {endpoint}\n  \
           ci:\n    auth_type: api_key\n    api_key: ci-key\n    endpoint: {endpoint}\n"
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_platform_command_uses_the_default_profile() {
    let home = temp_dir("resolve-default");
    let workspace = json!({ "id": "hare", "name": "Hare", "locked": false });
    let server = MockServer::start(vec![MockResponse::json(200, workspace.clone())]).await;
    write_config(&home, &two_profiles(server.url()));
    let path = home.clone();
    let run = tokio::task::spawn_blocking(move || {
        Fico::new(GET_HARE)
            .env("FICO_HOME", path.to_str().unwrap())
            .run()
    })
    .await
    .unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), workspace);
    assert_eq!(run.stderr(), "⏳ Getting workspace `hare`...\n");
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].header("authorization"),
        Some("Bearer default-key")
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn fico_profile_beats_the_profile_flag() {
    let home = temp_dir("resolve-flag");
    // The endpoint comes from `FICO_ENDPOINT`, which matches no profile's:
    // the bearer says which profile was used.
    write_config(&home, &two_profiles("http://127.0.0.1:1"));
    let (run, bearer) = get_hare(&home, &[], &[("FICO_PROFILE", "ci")]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(bearer.as_deref(), Some("Bearer ci-key"));
    // `FICO_PROFILE` beats `--profile`, with a warning.
    let (run, bearer) = get_hare(&home, &["--profile", "default"], &[("FICO_PROFILE", "ci")]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(bearer.as_deref(), Some("Bearer ci-key"));
    assert!(
        run.stderr().starts_with("🚧 Warning: `FICO_PROFILE` is set, and its value differs from `--profile`. This may cause unexpected behavior. The env var takes precedence.\n"),
        "{}",
        run.stderr()
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_env_vars_override_the_profile_with_a_warning() {
    let home = temp_dir("resolve-override");
    write_config(&home, &two_profiles("http://127.0.0.1:1"));
    let (run, bearer) = get_hare(&home, &[], &[("FICO_API_KEY", API_KEY)]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(bearer, Some(format!("Bearer {API_KEY}")));
    assert_eq!(
        run.stderr(),
        "⏳ Getting workspace `hare`...\n\
         🚧 Warning: `FICO_ENDPOINT` is set, and its value differs from the endpoint of profile \
         `default`. This may cause unexpected behavior. The env var takes precedence.\n\
         🚧 Warning: `FICO_API_KEY` is set, and its value differs from the API key of profile \
         `default`. This may cause unexpected behavior. The env var takes precedence.\n"
    );
    let (run, _) = get_hare(&home, &["--quiet"], &[("FICO_API_KEY", API_KEY)]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    std::fs::remove_dir_all(home).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_env_var_equal_to_the_profile_gives_no_warning() {
    let home = temp_dir("resolve-equal");
    write_config(&home, &two_profiles("http://127.0.0.1:1"));
    let (run, bearer) = get_hare(&home, &[], &[("FICO_API_KEY", "default-key")]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(bearer.as_deref(), Some("Bearer default-key"));
    assert!(!run.stderr().contains("`FICO_API_KEY`"), "{}", run.stderr());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_unknown_profile_fails() {
    let home = temp_dir("resolve-unknown");
    write_config(&home, &two_profiles("http://127.0.0.1:1"));
    let mut args = GET_HARE.to_vec();
    args.extend(["--profile", "staging"]);
    let run = Fico::new(&args)
        .env("FICO_HOME", home.to_str().unwrap())
        .run();
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Profile `staging` does not exist.\n"),
        "{}",
        run.stderr()
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_invalid_endpoint_in_the_environment_says_why() {
    let run = Fico::new(GET_HARE)
        .env("FICO_API_KEY", API_KEY)
        .env("FICO_ENDPOINT", "ftp://api.example.com")
        .run();
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "⏳ Getting workspace `hare`...\n❌ Error: Invalid endpoint `ftp://api.example.com`: use \
         `https://`, `http://` or no scheme.\n"
    );
}

const CREATE: &[&str] = &["configuration", "create", "--endpoint", "api.example.com"];

/// `CREATE` with `extra` arguments.
fn create(extra: &[&'static str]) -> Vec<&'static str> {
    let mut args = CREATE.to_vec();
    args.extend(extra);
    args
}

#[test]
fn create_saves_an_api_key_profile() {
    let home = temp_dir("create");
    let run = fico(&home, &create(&["--api-key", "abcdef123456"])).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json(),
        json!({
            "auth_type": "api_key",
            "endpoint": "https://api.example.com",
            "api_key": "ab****56",
        })
    );
    assert_eq!(
        run.stderr(),
        "✅ Saved profile `default`.\n    Type: `api_key`\n    Endpoint: \
         `https://api.example.com`\n    API key: `ab****56`\n"
    );
    assert_eq!(
        read_config(&home),
        json!({
            "default_profile": "default",
            "profiles": {
                "default": {
                    "auth_type": "api_key",
                    "endpoint": "https://api.example.com",
                    "api_key": "abcdef123456",
                },
            },
            "endpoints": {},
        })
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(home.join("config.yaml"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn create_moves_the_default_only_with_default() {
    let home = temp_dir("create-default");
    for args in [
        create(&["--api-key", "first-key"]),
        create(&["--profile", "dev", "--api-key", "dev-key"]),
    ] {
        let run = fico(&home, &args).run();
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
    }
    assert_eq!(read_config(&home)["default_profile"], "default");
    let run = fico(&home, &create(&["--profile", "ci", "--default"]))
        .env("FICO_API_KEY", "ci-key-from-env")
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["api_key"], "ci****nv");
    let config = read_config(&home);
    assert_eq!(config["default_profile"], "ci");
    assert_eq!(config["profiles"]["ci"]["api_key"], "ci-key-from-env");
    assert_eq!(config["profiles"]["dev"]["api_key"], "dev-key");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn create_warns_when_an_api_key_beats_pkce() {
    let home = temp_dir("create-pkce-key");
    let run = fico(
        &home,
        &create(&["--api-key", "key-1234", "--auth-type", "pkce"]),
    )
    .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(
        run.stderr().starts_with(
            "🚧 Warning: `--api-key` takes precedence over `--auth-type pkce`, so the profile uses \
             its API key. Leave out `--api-key` to create a PKCE profile.\n"
        ),
        "{}",
        run.stderr()
    );
    let run = fico(&home, &create(&["--auth-type", "pkce"]))
        .env("FICO_API_KEY", "key-1234")
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(
        run.stderr().starts_with(
            "🚧 Warning: `FICO_API_KEY` is set, and it takes precedence over `--auth-type pkce`, \
             so the profile uses its API key. Unset `FICO_API_KEY` to create a PKCE profile.\n"
        ),
        "{}",
        run.stderr()
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn create_fails_without_a_key() {
    let home = temp_dir("create-fails");
    let args = create(&[]);
    let run = fico(&home, &args).run();
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "❌ Error: No API key: use `--api-key` or set `FICO_API_KEY`, since there is no terminal \
         to ask for it in.\n"
    );
    assert!(!home.join("config.yaml").exists());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn create_without_an_endpoint_uses_the_default_one() {
    let home = temp_dir("create-default-endpoint");
    let args = ["configuration", "create", "--api-key", "abcdef123456"];
    let run = fico(&home, &args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json(),
        json!({ "auth_type": "api_key", "api_key": "ab****56" })
    );
    assert_eq!(
        run.stderr(),
        "✅ Saved profile `default`.\n    Type: `api_key`\n    API key: `ab****56`\n"
    );
    assert_eq!(
        read_config(&home)["profiles"]["default"],
        json!({ "auth_type": "api_key", "api_key": "abcdef123456" })
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_created_profile_reaches_the_platform() {
    let home = temp_dir("create-use");
    let server = MockServer::start(vec![MockResponse::json(200, json!({ "id": "hare" }))]).await;
    let url = server.url().to_owned();
    let path = home.clone();
    let run = tokio::task::spawn_blocking(move || {
        let created = fico(
            &path,
            &[
                "configuration",
                "create",
                "--api-key",
                "created-key",
                "--endpoint",
                &url,
            ],
        )
        .run();
        assert_eq!(created.code(), Some(0), "{}", created.stderr());
        fico(&path, GET_HARE).run()
    })
    .await
    .unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        server.requests()[0].header("authorization"),
        Some("Bearer created-key")
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn list_prints_the_masked_profiles_and_a_table() {
    let home = temp_dir("list");
    write_config(
        &home,
        "default_profile: ci\n\
         profiles:\n  \
           ci:\n    auth_type: api_key\n    api_key: ci-key-1234\n    endpoint: https://api.example.com\n  \
           sso:\n    auth_type: pkce\n    endpoint: https://api.staging.example.com\n    \
           auth_session: work\n",
    );
    let run = fico(&home, &["configuration", "list"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json(),
        json!([
            {
                "name": "ci",
                "default": true,
                "auth_type": "api_key",
                "api_key": "ci****34",
                "endpoint": "https://api.example.com",
            },
            {
                "name": "sso",
                "default": false,
                "auth_type": "pkce",
                "auth_session": "work",
                "endpoint": "https://api.staging.example.com",
            },
        ])
    );
    assert_eq!(
        run.stderr(),
        "\
⏳ Listing profiles...
┌──────────────┬─────────┬─────────┬──────────┬─────────────────────────────────┐
│ Profile name ┆ Type    ┆ Session ┆ API Key  ┆ Endpoint                        │
╞══════════════╪═════════╪═════════╪══════════╪═════════════════════════════════╡
│ ci           ┆ api_key ┆ —       ┆ ci****34 ┆ https://api.example.com         │
│ sso          ┆ pkce    ┆ work    ┆ Not set  ┆ https://api.staging.example.com │
└──────────────┴─────────┴─────────┴──────────┴─────────────────────────────────┘
"
    );
    let quiet = fico(&home, &["configuration", "list", "--quiet"]).run();
    assert_eq!(quiet.code(), Some(0), "{}", quiet.stderr());
    assert_eq!(quiet.stderr(), "");
    assert_eq!(quiet.json(), run.json());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn list_without_profiles_fails() {
    let run = Fico::new(&["configuration", "list"]).run();
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: No profile is configured. Run `fico configuration create`.\n"),
        "{}",
        run.stderr()
    );
}

#[test]
fn delete_with_yes_deletes_the_profile() {
    let home = temp_dir("delete");
    write_config(&home, &two_profiles("https://api.example.com"));
    let run = fico(
        &home,
        &["configuration", "delete", "--profile", "ci", "--yes"],
    )
    .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted profile `ci`.\n");
    let config = read_config(&home);
    assert_eq!(config["default_profile"], "default");
    assert_eq!(config["profiles"].as_object().unwrap().len(), 1);
    // `FICO_PROFILE` names the profile too; the last one leaves none.
    let run = fico(&home, &["configuration", "delete", "--yes"])
        .env("FICO_PROFILE", "default")
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        read_config(&home),
        json!({ "profiles": {}, "endpoints": {} })
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn fico_profile_does_not_redirect_configuration_delete() {
    // `--profile` names the profile to delete here, not the one to use, so
    // a `FICO_PROFILE` in the shell must not replace it, nor warn.
    let home = temp_dir("delete-env-profile");
    write_config(&home, &two_profiles("https://api.example.com"));
    let run = fico(
        &home,
        &["configuration", "delete", "--profile", "ci", "--yes"],
    )
    .env("FICO_PROFILE", "default")
    .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "✅ Deleted profile `ci`.\n");
    let config = read_config(&home);
    assert_eq!(config["profiles"].as_object().unwrap().len(), 1);
    assert!(config["profiles"]["default"].is_object());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn fico_profile_does_not_redirect_configuration_create() {
    let home = temp_dir("create-env-profile");
    write_config(&home, &two_profiles("https://api.example.com"));
    let run = fico(
        &home,
        &[
            "configuration",
            "create",
            "--profile",
            "ci",
            "--api-key",
            "new-ci-key",
        ],
    )
    .env("FICO_PROFILE", "default")
    .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(
        run.stderr().starts_with("✅ Saved profile `ci`.\n"),
        "{}",
        run.stderr()
    );
    let config = read_config(&home);
    assert_eq!(config["profiles"]["ci"]["api_key"], "new-ci-key");
    assert_eq!(config["profiles"]["default"]["api_key"], "default-key");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn delete_fails_without_yes_an_unknown_profile_or_a_new_default() {
    let home = temp_dir("delete-fails");
    let config = two_profiles("https://api.example.com");
    write_config(&home, &config);
    let cases: [(&[&str], &str); 3] = [
        (
            &["configuration", "delete", "--profile", "ci"],
            "❌ Error: This needs a confirmation, and there is no terminal to ask in. Use `--yes` \
             to confirm.\n",
        ),
        (
            &["configuration", "delete", "--profile", "staging", "--yes"],
            "❌ Error: Profile `staging` does not exist.\n",
        ),
        (
            &["configuration", "delete", "--profile", "default", "--yes"],
            "❌ Error: Profile `default` is the default profile, and there is no terminal to ask \
             which profile becomes the default. Run `fico configuration create --profile <name> \
             --default` first.\n",
        ),
    ];
    for (args, stderr) in cases {
        let run = fico(&home, args).run();
        assert_eq!(run.code(), Some(1), "{args:?}");
        assert_eq!(run.stdout(), "", "{args:?}");
        assert_eq!(run.stderr(), stderr, "{args:?}");
    }
    assert_eq!(
        std::fs::read_to_string(home.join("config.yaml")).unwrap(),
        config
    );
    std::fs::remove_dir_all(home).unwrap();
}
