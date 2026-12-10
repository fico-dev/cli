//! What every command does the same way, through the `fico` binary:
//! `--output`, `--quiet`, the exit codes, the confirmation without a
//! terminal, a request to the platform, and the texts of its errors.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer};
use serde_json::json;
use support::{API_KEY, Fico, temp_dir};

#[test]
fn writes_the_result_to_the_output_file() {
    let dir = temp_dir("output");
    let file = dir.join("version.json");
    let path = file.to_str().unwrap();
    let run = Fico::new(&["version", "--output", path]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(run.stderr(), format!("✅ Saved the result to `{path}`.\n"));
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, Fico::new(&["version"]).run().json());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_closed_stdout_is_not_an_error() {
    let run = Fico::new(&["version"]).run_with_closed_stdout();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
}

#[test]
fn quiet_drops_the_messages() {
    let dir = temp_dir("quiet");
    let file = dir.join("version.json");
    for args in [
        ["-o", file.to_str().unwrap(), "--quiet"],
        ["-o", file.to_str().unwrap(), "-q"],
    ] {
        let mut argv = vec!["version"];
        argv.extend(args);
        let run = Fico::new(&argv).run();
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
        assert_eq!(run.stdout(), "");
        assert_eq!(run.stderr(), "", "{args:?}");
    }
    let run = Fico::new(&["version", "-o", file.to_str().unwrap()])
        .env("FICO_QUIET", "1")
        .run();
    assert_eq!(run.stderr(), "");
    // A falsey value of the env var is no `--quiet`.
    let run = Fico::new(&["version", "-o", file.to_str().unwrap()])
        .env("FICO_QUIET", "false")
        .run();
    assert!(run.stderr().starts_with("✅ "), "{}", run.stderr());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_delete_without_a_terminal_needs_yes() {
    let args = [
        "decision",
        "platform",
        "workspace",
        "delete",
        "--workspace-id",
        "hare",
    ];
    let run = Fico::new(&args).run();
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
}

#[test]
fn a_platform_command_without_an_api_key_fails() {
    let args = ["decision", "platform", "workspace", "get", "-w", "hare"];
    let run = Fico::new(&args)
        .env("FICO_ENDPOINT", "http://127.0.0.1:9")
        .run();
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: No profile is configured. Run `fico configuration create`.\n"),
        "{}",
        run.stderr()
    );
}

/// Runs `fico` with `args` against a mock server with `responses`, and
/// returns the run and the server.
async fn against(
    responses: Vec<MockResponse>,
    args: &'static [&'static str],
) -> (support::Run, MockServer) {
    let server = MockServer::start(responses).await;
    let url = server.url().to_owned();
    let run = tokio::task::spawn_blocking(move || Fico::new(args).server(&url).run())
        .await
        .unwrap();
    (run, server)
}

const GET_HARE: &[&str] = &[
    "decision",
    "platform",
    "workspace",
    "get",
    "--workspace-id",
    "hare",
];

#[tokio::test(flavor = "multi_thread")]
async fn reaches_the_platform_from_the_environment() {
    let workspace = json!({ "id": "hare", "name": "Hare", "locked": false });
    let (run, server) = against(vec![MockResponse::json(200, workspace.clone())], GET_HARE).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), workspace);
    assert_eq!(run.stderr(), "⏳ Getting workspace `hare`...\n");

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.method, "GET");
    assert_eq!(request.target, "/v1/applications/hare");
    let authorization = format!("Bearer {API_KEY}");
    assert_eq!(
        request.header("authorization"),
        Some(authorization.as_str())
    );
    let user_agent = request.header("user-agent").unwrap();
    let prefix = format!("fico-cli/{} (", env!("CARGO_PKG_VERSION"));
    assert!(user_agent.starts_with(&prefix), "{user_agent}");
}

#[tokio::test(flavor = "multi_thread")]
async fn exits_1_when_a_check_is_false() {
    let args: &[&str] = &[
        "decision",
        "platform",
        "workspace",
        "exists",
        "--workspace-id",
        "hare",
    ];
    let (run, _server) = against(vec![MockResponse::new(404)], args).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "exists": false }));
}

#[tokio::test(flavor = "multi_thread")]
async fn prints_ok_for_a_result_without_a_value() {
    let args: &[&str] = &[
        "decision",
        "platform",
        "workspace",
        "delete",
        "--workspace-id",
        "hare",
        "--yes",
    ];
    // A delete makes no workspace check: the delete itself is the request.
    let (run, server) = against(vec![MockResponse::new(204)], args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted workspace `hare`.\n");
    assert_eq!(server.requests()[0].method, "DELETE");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn prints_not_ok_when_a_confirmation_is_declined() {
    let server = MockServer::start(vec![]).await;
    let url = server.url().to_owned();
    let args = [
        "decision",
        "platform",
        "workspace",
        "delete",
        "--workspace-id",
        "hare",
    ];
    // No is preselected, so Enter declines.
    let answers = [("Delete workspace `hare`? This cannot be undone.", "\r")];
    let run = tokio::task::spawn_blocking(move || {
        Fico::new(&args).server(&url).run_in_terminal(&answers)
    })
    .await
    .unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": false }));
    assert!(
        run.stderr().contains("💡 Did not delete workspace `hare`."),
        "{}",
        run.stderr()
    );
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_stdin_alone_with_another_input_option() {
    let server = MockServer::start(vec![MockResponse::json(202, json!({ "run_id": "run-2" }))])
        .await
        .with_workspaces(&["hare"]);
    let url = server.url().to_owned();
    let args = [
        "decision",
        "platform",
        "run",
        "create",
        "--workspace-id",
        "hare",
        "--upload-id",
        "upload-1",
    ];
    let run = tokio::task::spawn_blocking(move || {
        Fico::new(&args).server(&url).stdin(r#"{"a": 1}"#).run()
    })
    .await
    .unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "run_id": "run-2" }));
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(body["upload_id"], "upload-1");
    assert!(body.get("input").is_none(), "{body}");
}

/// As [`fails`], with `text` after "❌ Error:" on stderr's last line.
async fn fails_with(
    args: &'static [&'static str],
    status: u16,
    body: serde_json::Value,
    text: &str,
) -> String {
    let stderr = fails(args, status, body).await;
    let last = stderr.lines().last().unwrap_or_default();
    assert_eq!(last, format!("❌ Error: {text}"), "{status}: {stderr}");
    stderr
}

const LIST: &[&str] = &["decision", "platform", "workspace", "list"];

#[tokio::test(flavor = "multi_thread")]
async fn prints_the_text_of_each_status() {
    let error = |message: &str| json!({ "status": "error", "error": message });
    fails_with(
        LIST,
        400,
        error("the name is too long"),
        "The platform rejected the request: the name is too long.",
    )
    .await;
    fails_with(
        LIST,
        401,
        error("unauthorized"),
        "The API key in `FICO_API_KEY` is not valid.",
    )
    .await;
    fails_with(
        LIST,
        403,
        error("forbidden"),
        "You do not have permission to do this.",
    )
    .await;
    fails_with(
        LIST,
        404,
        error("not found"),
        "The requested resource was not found.",
    )
    .await;
    fails_with(LIST, 409, error("conflict"), "The resource already exists.").await;
    // A 429 that the platform says not to retry, so the SDK doesn't wait.
    fails_with(
        LIST,
        429,
        json!({ "status": "error", "detail": { "should_retry": false } }),
        "The platform is rate limiting requests. Wait a moment and try again.",
    )
    .await;
    fails_with(
        LIST,
        500,
        error("boom"),
        "The FICO platform had an unexpected error. Try again later.",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_names_what_was_not_found_or_exists() {
    let body = json!({ "status": "error", "error": "not found" });
    fails_with(GET_HARE, 404, body, "Workspace `hare` was not found.").await;
    let create: &[&str] = &[
        "decision",
        "platform",
        "workspace",
        "create",
        "--workspace-id",
        "hare",
    ];
    let body = json!({ "status": "error", "error": "conflict" });
    fails_with(create, 409, body, "Workspace `hare` already exists.").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn debug_adds_the_request() {
    let args: &[&str] = &["decision", "platform", "workspace", "list", "--debug"];
    let body = json!({ "status": "error", "error": "forbidden" });
    let stderr = fails(args, 403, body.clone()).await;
    assert!(
        stderr.contains("❌ Error: You do not have permission to do this.\n"),
        "{stderr}"
    );
    assert!(stderr.contains("    URL: http://127.0.0.1:"), "{stderr}");
    assert!(stderr.contains("/v1/applications"), "{stderr}");
    assert!(stderr.contains("    Status: 403\n"), "{stderr}");
    assert!(stderr.contains(&format!("    Body: {body}\n")), "{stderr}");
}

/// Runs `fico` with `args` against a server that answers `status` with
/// `body`: exit 1 and nothing on stdout. Returns stderr.
async fn fails(args: &'static [&'static str], status: u16, body: serde_json::Value) -> String {
    let (run, _server) = against(vec![MockResponse::json(status, body)], args).await;
    assert_eq!(run.code(), Some(1), "{status}: {}", run.stderr());
    assert_eq!(run.stdout(), "", "{status}");
    run.stderr().to_owned()
}

/// Every workspace-scoped platform command, with its required options, on
/// the workspace `ghost`.
const SCOPED: &[&[&str]] = &[
    &[
        "acceptance",
        "create",
        "--baseline-environment-id",
        "a",
        "--candidate-environment-id",
        "b",
        "--input-set-id",
        "i",
        "--metrics",
        r#"{"field": "result.value", "metric_type": "direct-comparison", "params": {"operator": "lt", "tolerance": {"value": 0, "type": "absolute"}}, "statistic": "mean"}"#,
    ],
    &["acceptance", "delete", "--acceptance-id", "t", "--yes"],
    &["acceptance", "get", "--acceptance-id", "t"],
    &["acceptance", "list"],
    &[
        "acceptance",
        "update",
        "--acceptance-id",
        "t",
        "--name",
        "n",
    ],
    &["build", "create"],
    &["build", "delete", "--build-id", "b", "--yes"],
    &["build", "exists", "--build-id", "b"],
    &["build", "get", "--build-id", "b"],
    &["build", "list"],
    &["build", "update", "--build-id", "b", "--name", "n"],
    &[
        "ensemble",
        "create",
        "--run-groups",
        r#"{"id": "g", "instance_id": "e"}"#,
        "--rules",
        r#"{"id": "r", "statistics_path": "$.result.value", "objective": "minimize", "tolerance": {"value": 0, "type": "absolute"}, "index": 0}"#,
    ],
    &["ensemble", "delete", "--ensemble-id", "d", "--yes"],
    &["ensemble", "get", "--ensemble-id", "d"],
    &["ensemble", "list"],
    &["ensemble", "update", "--ensemble-id", "d", "--name", "n"],
    &["environment", "create", "--build-id", "b"],
    &["environment", "delete", "--environment-id", "e", "--yes"],
    &["environment", "exists", "--environment-id", "e"],
    &["environment", "get", "--environment-id", "e"],
    &["environment", "list"],
    &[
        "environment",
        "update",
        "--environment-id",
        "e",
        "--name",
        "n",
    ],
    &["input-set", "create", "--environment-id", "e"],
    &["input-set", "delete", "--input-set-id", "s", "--yes"],
    &["input-set", "get", "--input-set-id", "s"],
    &["input-set", "list"],
    &["input-set", "update", "--input-set-id", "s", "--name", "n"],
    &["managed-input", "create", "--upload-id", "u"],
    &[
        "managed-input",
        "delete",
        "--managed-input-id",
        "m",
        "--yes",
    ],
    &["managed-input", "get", "--managed-input-id", "m"],
    &["managed-input", "list"],
    &[
        "managed-input",
        "update",
        "--managed-input-id",
        "m",
        "--name",
        "n",
    ],
    &["run", "cancel", "--run-id", "r"],
    &["run", "clone", "--run-id", "r"],
    &["run", "compare", "--run-id", "r,s"],
    &["run", "create", "--managed-input-id", "m"],
    &["run", "delete", "--run-id", "r", "--yes"],
    &["run", "get", "--run-id", "r"],
    &["run", "information", "--run-id", "r"],
    &["run", "input", "--run-id", "r"],
    &["run", "list"],
    &["run", "logs", "--run-id", "r"],
    &[
        "run",
        "track",
        "--status",
        "succeeded",
        "--input",
        "Cargo.toml",
    ],
    &[
        "scenario",
        "create",
        "--scenarios",
        r#"{"instance_id": "e", "scenario_input": {"scenario_input_type": "input_set", "scenario_input_data": "s"}}"#,
    ],
    &["scenario", "delete", "--scenario-id", "t", "--yes"],
    &["scenario", "get", "--scenario-id", "t"],
    &["scenario", "list"],
    &["scenario", "metadata", "--scenario-id", "t"],
    &["scenario", "update", "--scenario-id", "t", "--name", "n"],
    &[
        "secrets",
        "create",
        "--secrets",
        r#"{"type": "env", "location": "K", "value": "v"}"#,
    ],
    &["secrets", "delete", "--secrets-id", "k", "--yes"],
    &["secrets", "get", "--secrets-id", "k"],
    &["secrets", "list"],
    &["secrets", "update", "--secrets-id", "k", "--name", "n"],
    &[
        "shadow",
        "create",
        "--comparisons",
        r#"{"baseline_instance_id": "a", "candidate_instance_ids": ["b"]}"#,
        "--termination-maximum-runs",
        "10",
    ],
    &["shadow", "delete", "--shadow-id", "t", "--yes"],
    &["shadow", "get", "--shadow-id", "t"],
    &["shadow", "list"],
    &["shadow", "metadata", "--shadow-id", "t"],
    &["shadow", "start", "--shadow-id", "t"],
    &["shadow", "stop", "--shadow-id", "t", "--intent", "complete"],
    &["shadow", "update", "--shadow-id", "t", "--name", "n"],
    &[
        "switchback",
        "create",
        "--baseline-environment-id",
        "a",
        "--candidate-environment-id",
        "b",
        "--unit-duration-minutes",
        "2",
        "--units",
        "5",
    ],
    &["switchback", "delete", "--switchback-id", "t", "--yes"],
    &["switchback", "get", "--switchback-id", "t"],
    &["switchback", "list"],
    &["switchback", "metadata", "--switchback-id", "t"],
    &["switchback", "start", "--switchback-id", "t"],
    &[
        "switchback",
        "stop",
        "--switchback-id",
        "t",
        "--intent",
        "complete",
    ],
    &[
        "switchback",
        "update",
        "--switchback-id",
        "t",
        "--name",
        "n",
    ],
    &["upload", "create"],
    &["workspace", "push", "--no-build"],
    &["workspace", "update", "--name", "n"],
];

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_workspace_fails_every_scoped_command_without_a_terminal() {
    assert_eq!(SCOPED.len(), 73);
    let missing = json!({ "error": "application not found" });
    for command in SCOPED {
        let server = MockServer::start(vec![MockResponse::json(404, missing.clone())]).await;
        let url = server.url().to_owned();
        let mut args = vec!["decision", "platform"];
        args.extend(*command);
        args.extend(["--workspace-id", "ghost"]);
        let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
        let run = tokio::task::spawn_blocking(move || {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            Fico::new(&args).server(&url).run()
        })
        .await
        .unwrap();
        assert_eq!(run.code(), Some(1), "{command:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "", "{command:?}");
        assert!(
            run.stderr().ends_with(
                "❌ Error: Workspace `ghost` does not exist. Create it with `fico decision \
                 platform workspace create --workspace-id ghost`.\n"
            ),
            "{command:?}: {}",
            run.stderr()
        );
        let sent: Vec<String> = server
            .requests()
            .iter()
            .map(|request| format!("{} {}", request.method, request.target))
            .collect();
        assert_eq!(sent, ["GET /v1/applications/ghost"], "{command:?}");
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_workspace_is_created_or_not_in_a_terminal() {
    let missing = || MockResponse::json(404, json!({ "error": "application not found" }));
    let ghost = json!({ "id": "ghost", "name": "ghost", "locked": false });
    let ask = "Create workspace `ghost`?";
    // Yes is preselected: Enter creates it, and the command goes on.
    let server = MockServer::start(vec![
        missing(),
        MockResponse::json(200, ghost.clone()),
        MockResponse::json(200, json!({ "items": [] })),
    ])
    .await;
    let url = server.url().to_owned();
    let run = tokio::task::spawn_blocking(move || {
        let args = ["decision", "platform", "build", "list", "-w", "ghost"];
        Fico::new(&args)
            .server(&url)
            .run_in_terminal(&[(ask, "\r")])
    })
    .await
    .unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!([]));
    assert!(
        run.stderr()
            .contains("🚧 Warning: Workspace `ghost` does not exist."),
        "{}",
        run.stderr()
    );
    assert!(
        run.stderr().contains("✅ Created workspace `ghost`."),
        "{}",
        run.stderr()
    );
    let requests = server.requests();
    let sent: Vec<String> = requests
        .iter()
        .map(|request| format!("{} {}", request.method, request.target))
        .collect();
    assert_eq!(
        sent,
        [
            "GET /v1/applications/ghost",
            "POST /v1/applications",
            "GET /v1/applications/ghost/versions?pagereturn=true",
        ]
    );
    let created: serde_json::Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert_eq!(created, json!({ "id": "ghost", "name": "ghost" }));

    // No exits 1 and creates nothing.
    let server = MockServer::start(vec![missing()]).await;
    let url = server.url().to_owned();
    let run = tokio::task::spawn_blocking(move || {
        let args = ["decision", "platform", "build", "list", "-w", "ghost"];
        Fico::new(&args)
            .server(&url)
            .run_in_terminal(&[(ask, "\x1b[A\r")])
    })
    .await
    .unwrap();
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains(
            "❌ Error: Workspace `ghost` was not created and does not exist. Create it with \
             `fico decision platform workspace create --workspace-id ghost`."
        ),
        "{}",
        run.stderr()
    );
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_env_var_beats_its_option_with_a_warning() {
    let warning = "🚧 Warning: `FICO_WORKSPACE_ID` is set, and its value differs from \
                   `--workspace-id`. This may cause unexpected behavior. The env var takes \
                   precedence.\n";
    // A read: the env var's workspace is listed.
    let server = MockServer::start(vec![MockResponse::json(200, json!({ "items": [] }))])
        .await
        .with_workspaces(&["hare"]);
    let url = server.url().to_owned();
    let run = tokio::task::spawn_blocking(move || {
        let args = [
            "decision",
            "platform",
            "build",
            "list",
            "--workspace-id",
            "other",
        ];
        Fico::new(&args)
            .server(&url)
            .env("FICO_WORKSPACE_ID", "hare")
            .run()
    })
    .await
    .unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(run.stderr().starts_with(warning), "{}", run.stderr());
    assert_eq!(
        server.requests()[0].target,
        "/v1/applications/hare/versions?pagereturn=true"
    );

    // A delete acts on the env var's ID too, and warns before it.
    let server = MockServer::start(vec![MockResponse::new(204)])
        .await
        .with_workspaces(&["hare"]);
    let url = server.url().to_owned();
    let run = tokio::task::spawn_blocking(move || {
        let args = [
            "decision",
            "platform",
            "workspace",
            "delete",
            "-w",
            "other",
            "--yes",
        ];
        Fico::new(&args)
            .server(&url)
            .env("FICO_WORKSPACE_ID", "hare")
            .run()
    })
    .await
    .unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.stderr(),
        format!("{warning}✅ Deleted workspace `hare`.\n")
    );
    assert_eq!(server.requests()[0].method, "DELETE");
    assert_eq!(server.requests()[0].target, "/v1/applications/hare");

    // The same value, or no option, warns about nothing.
    for args in [
        &["decision", "platform", "build", "list", "-w", "hare"][..],
        &["decision", "platform", "build", "list"][..],
    ] {
        let server = MockServer::start(vec![MockResponse::json(200, json!({ "items": [] }))])
            .await
            .with_workspaces(&["hare"]);
        let url = server.url().to_owned();
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let run = tokio::task::spawn_blocking(move || {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            Fico::new(&args)
                .server(&url)
                .env("FICO_WORKSPACE_ID", "hare")
                .run()
        })
        .await
        .unwrap();
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
        assert!(!run.stderr().contains("🚧"), "{}", run.stderr());
    }
}

#[test]
fn fico_profile_beats_the_profile_option() {
    let home = temp_dir("profiles");
    let yaml = "default_profile: a\nprofiles:\n  a:\n    auth_type: api_key\n    endpoint: \
                https://a.example.com\n    api_key: key-a\n";
    std::fs::write(home.join("config.yaml"), yaml).unwrap();
    // A profile that doesn't exist names the one `FICO_PROFILE` gives.
    let run = Fico::new(&[
        "decision",
        "platform",
        "workspace",
        "list",
        "--profile",
        "a",
    ])
    .env("FICO_HOME", home.to_str().unwrap())
    .env("FICO_PROFILE", "missing")
    .run();
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr().starts_with(
            "🚧 Warning: `FICO_PROFILE` is set, and its value differs from `--profile`. This may \
             cause unexpected behavior. The env var takes precedence.\n"
        ),
        "{}",
        run.stderr()
    );
    assert!(
        run.stderr()
            .ends_with("❌ Error: Profile `missing` does not exist.\n"),
        "{}",
        run.stderr()
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn the_help_wraps_at_80_columns_on_a_wide_terminal() {
    for args in [&["--help"][..], &["decision", "--help"]] {
        let run = Fico::new(args).env("COLUMNS", "200").run();
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
        let widest = run.stdout().lines().map(|line| line.chars().count()).max();
        assert!(widest <= Some(80), "{widest:?}:\n{}", run.stdout());
        assert!(widest > Some(70), "{widest:?}:\n{}", run.stdout());
    }
}

#[test]
fn the_help_wraps_at_a_narrower_terminal() {
    let run = Fico::new(&["--help"]).env("COLUMNS", "50").run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let widest = run.stdout().lines().map(|line| line.chars().count()).max();
    assert!(widest <= Some(50), "{widest:?}:\n{}", run.stdout());
}
