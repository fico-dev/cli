//! `fico decision platform workspace`, through the `fico` binary, against
//! the mock server: the requests, stdout, stderr and the exit codes.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// The workspace `hare`, as the platform returns it.
fn hare() -> Value {
    json!({ "id": "hare", "name": "Hare", "locked": false })
}

/// Runs `fico decision platform workspace` with `args` and `env` against a
/// mock server with `responses`, and returns the run and the requests.
async fn workspace(
    responses: Vec<MockResponse>,
    args: &[&str],
    env: &[(&str, &str)],
) -> (Run, Vec<RecordedRequest>) {
    // Every command but create, delete, exists, get and list checks the
    // workspace first: the server answers that check outside `responses`.
    let checked = !matches!(
        args.first(),
        Some(&("create" | "delete" | "exists" | "get" | "list"))
    );
    let server = match checked {
        true => MockServer::start(responses)
            .await
            .with_workspaces(&["hare"]),
        false => MockServer::start(responses).await,
    };
    let url = server.url().to_owned();
    let mut argv = vec!["decision", "platform", "workspace"];
    argv.extend(args);
    let argv: Vec<String> = argv.into_iter().map(str::to_owned).collect();
    let env: Vec<(String, String)> = env
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    let run = tokio::task::spawn_blocking(move || {
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        let mut fico = Fico::new(&argv).server(&url);
        for (name, value) in &env {
            fico = fico.env(name, value);
        }
        fico.run()
    })
    .await
    .unwrap();
    (run, server.requests())
}

/// The JSON body of `request`.
fn body(request: &RecordedRequest) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn create_sends_only_the_options_given() {
    let created = json!({ "id": "hare", "name": "Hare", "type": "pipeline", "locked": false });
    let args = [
        "create",
        "--workspace-id",
        "hare",
        "--name",
        "Hare",
        "--is-workflow",
        "--default-environment-id",
        "burrow",
    ];
    // An exported workspace ID is not the new workspace's.
    let env = [("FICO_WORKSPACE_ID", "other")];
    let (run, requests) =
        workspace(vec![MockResponse::json(200, created.clone())], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), created);
    assert_eq!(
        run.stderr(),
        "⏳ Creating workspace...\n✅ Created workspace `hare`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, "/v1/applications");
    assert_eq!(
        body(&requests[0]),
        json!({
            "id": "hare",
            "name": "Hare",
            "is_pipeline": true,
            "default_instance": "burrow",
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_without_options_generates_the_id() {
    let env = [("FICO_WORKSPACE_ID", "hare")];
    let (run, requests) = workspace(vec![MockResponse::json(200, hare())], &["create"], &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let sent = body(&requests[0]);
    let id = sent["id"].as_str().unwrap();
    assert!(id.starts_with("workspace-"), "{sent}");
    // The name defaults to the ID, and nothing else is sent.
    assert_eq!(sent, json!({ "id": id, "name": id }));
    // The ✅ line names the result's ID.
    assert!(run.stderr().ends_with("✅ Created workspace `hare`.\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn create_with_exist_ok_returns_the_workspace() {
    let args = ["create", "--workspace-id", "hare", "--exist-ok"];
    let (run, requests) = workspace(vec![MockResponse::json(200, hare())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), hare());
    assert_eq!(
        run.stderr(),
        "⏳ Creating workspace...\n✅ Workspace `hare` is ready.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, "/v1/applications/hare");
}

#[tokio::test(flavor = "multi_thread")]
async fn create_with_exist_ok_needs_an_id() {
    let (run, requests) = workspace(vec![], &["create", "--exist-ok"], &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Invalid argument: `exist_ok` needs a `workspace_id`.\n"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_needs_yes_without_a_terminal() {
    let (run, requests) = workspace(vec![], &["delete", "--workspace-id", "hare"], &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(run.stderr().contains("Use `--yes` to confirm."));
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_wait_waits_until_it_is_gone() {
    let responses = vec![MockResponse::new(204), MockResponse::new(404)];
    let args = ["delete", "--yes", "--wait"];
    let env = [("FICO_WORKSPACE_ID", "hare")];
    let (run, requests) = workspace(responses, &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Waiting for workspace `hare` to be deleted...\n✅ Deleted workspace `hare`.\n"
    );
    let calls: Vec<_> = requests
        .iter()
        .map(|request| (request.method.as_str(), request.target.as_str()))
        .collect();
    assert_eq!(
        calls,
        [
            ("DELETE", "/v1/applications/hare"),
            ("GET", "/v1/applications/hare"),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_of_a_missing_workspace_does_not_offer_to_create_it() {
    // Without a terminal the check would fail first, with the create hint;
    // delete goes straight to the 404, whatever the terminal.
    let missing = json!({ "status": "error", "error": "not found" });
    let args = ["delete", "--workspace-id", "ghost", "--yes"];
    let (run, requests) = workspace(vec![MockResponse::json(404, missing)], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Workspace `ghost` was not found.\n"),
        "{}",
        run.stderr()
    );
    let calls: Vec<_> = requests
        .iter()
        .map(|request| (request.method.as_str(), request.target.as_str()))
        .collect();
    assert_eq!(calls, [("DELETE", "/v1/applications/ghost")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn exists_prints_the_answer() {
    let args = ["exists", "--workspace-id", "hare"];
    let (run, requests) = workspace(vec![MockResponse::json(200, hare())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "exists": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Checking whether workspace `hare` exists...\n"
    );
    assert_eq!(requests[0].target, "/v1/applications/hare");

    let (run, _) = workspace(vec![MockResponse::new(404)], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "exists": false }));
}

#[tokio::test(flavor = "multi_thread")]
async fn get_reads_the_workspace_from_the_env_var() {
    let env = [("FICO_WORKSPACE_ID", "hare")];
    let (run, requests) = workspace(vec![MockResponse::json(200, hare())], &["get"], &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), hare());
    assert_eq!(requests[0].target, "/v1/applications/hare");

    // The env var beats the flag, with a warning.
    let args = ["get", "--workspace-id", "rabbit"];
    let (run, requests) = workspace(vec![MockResponse::json(200, hare())], &args, &env).await;
    assert_eq!(requests[0].target, "/v1/applications/hare");
    assert!(
        run.stderr().starts_with("🚧 Warning: `FICO_WORKSPACE_ID` is set, and its value differs from `--workspace-id`. This may cause unexpected behavior. The env var takes precedence.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_workspace_is_named() {
    let missing = json!({ "status": "error", "error": "not found" });
    for args in [
        &["delete", "--workspace-id", "hare", "--yes"][..],
        &["update", "--workspace-id", "hare", "--name", "Hare"][..],
    ] {
        let (run, _) = workspace(vec![MockResponse::json(404, missing.clone())], args, &[]).await;
        assert_eq!(run.code(), Some(1), "{args:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "", "{args:?}");
        assert!(
            run.stderr()
                .ends_with("❌ Error: Workspace `hare` was not found.\n"),
            "{args:?}: {}",
            run.stderr()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn list_writes_every_workspace_to_the_output_file() {
    let dir = temp_dir("workspaces");
    let file = dir.join("workspaces.json");
    let path = file.to_str().unwrap();
    let pages = vec![
        MockResponse::json(200, json!({ "items": [hare()], "next_page_token": "2" })),
        MockResponse::json(
            200,
            json!({ "items": [{ "id": "rabbit", "locked": false }] }),
        ),
    ];
    let (run, requests) = workspace(pages, &["list", "--output", path], &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!("⏳ Listing workspaces...\n✅ Saved the result to `{path}`.\n")
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, json!([hare(), { "id": "rabbit", "locked": false }]));
    assert_eq!(requests.len(), 2);
    assert!(
        requests[1].target.contains("pagetoken=2"),
        "{}",
        requests[1].target
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn update_puts_the_workspace_back_with_the_changes() {
    let current = json!({
        "id": "hare",
        "name": "Hare",
        "description": "Routes",
        "locked": false,
        "unmodeled": 1,
    });
    let updated = json!({ "id": "hare", "name": "Hare v2", "locked": false });
    let responses = vec![
        MockResponse::json(200, current),
        MockResponse::json(200, updated.clone()),
    ];
    let args = [
        "update",
        "--workspace-id",
        "hare",
        "--name",
        "Hare v2",
        "--settings",
        r#"{"links": [{"label": "Docs", "url": "https://example.com/hare"}]}"#,
        "--quiet",
    ];
    let (run, requests) = workspace(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), updated);
    assert_eq!(run.stderr(), "");
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].method, "PUT");
    assert_eq!(requests[1].target, "/v1/applications/hare");
    assert_eq!(
        body(&requests[1]),
        json!({
            "id": "hare",
            "name": "Hare v2",
            "description": "Routes",
            "locked": false,
            "unmodeled": 1,
            "settings": {
                "links": [{ "label": "Docs", "url": "https://example.com/hare", "description": "" }],
            },
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn update_locks_the_workspace() {
    let locked = json!({ "id": "hare", "name": "Hare", "locked": true });
    let args = ["update", "--workspace-id", "hare", "--locked"];
    let (run, requests) =
        workspace(vec![MockResponse::json(200, locked.clone())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), locked);
    assert_eq!(
        run.stderr(),
        "⏳ Updating workspace `hare`...\n✅ Updated workspace `hare`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].target, "/v1/applications/hare/lock");
    assert_eq!(body(&requests[0]), json!({ "locked": true }));
}

#[tokio::test(flavor = "multi_thread")]
async fn update_without_options_fails_before_any_request() {
    let (run, requests) = workspace(vec![], &["update", "--workspace-id", "hare"], &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .contains("❌ Error: Invalid argument: nothing to update"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

// `workspace push`. Its tests run the app's `echo` build and pre-push
// commands, which Windows lacks.

/// The build `v1` of the workspace `hare`, as the platform returns it.
#[cfg(unix)]
fn v1() -> Value {
    json!({
        "id": "v1",
        "application_id": "hare",
        "name": "v1",
        "description": "Build created automatically from push at 2026-11-06T12:00:00Z",
        "created_at": "2026-11-06T12:00:00Z",
        "updated_at": "2026-11-06T12:00:00Z",
    })
}

/// The environment `prod` of the workspace `hare`, which runs `build`, as
/// the platform returns it.
#[cfg(unix)]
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

/// A local binary workspace, in a new directory that is removed when it is
/// dropped, whose build command is `build` and whose pre-push command
/// prints a line.
#[cfg(unix)]
struct App(std::path::PathBuf);

#[cfg(unix)]
impl App {
    fn new(build: &str) -> App {
        let src = temp_dir("push");
        let manifest = format!(
            "type: binary\nfiles:\n  - main\n\
             build:\n  command: {build}\npre-push: echo pre-pushed\n"
        );
        std::fs::write(src.join("workspace.yaml"), manifest).unwrap();
        std::fs::write(src.join("main"), "#!/bin/sh\n").unwrap();
        App(src)
    }

    /// The directory, as an argument.
    fn src(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

#[cfg(unix)]
impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs `fico decision platform workspace push` on `app` with
/// `args`, against a platform that answers the checks with `checks`, the
/// push's two requests, then the build and environment steps with `steps`,
/// and a storage server for the upload. Returns the run, the platform's
/// requests and the storage's.
#[cfg(unix)]
async fn push(
    app: &App,
    checks: Vec<MockResponse>,
    steps: Vec<MockResponse>,
    args: &[&str],
) -> (Run, Vec<RecordedRequest>, Vec<RecordedRequest>) {
    let storage = MockServer::start(vec![MockResponse::new(200)]).await;
    let upload_url = format!("{}/bundle", storage.url());
    let mut responses = checks;
    // The upload URL, then the requirements.
    responses.push(MockResponse::json(200, json!({ "upload_url": upload_url })));
    responses.push(MockResponse::new(204));
    responses.extend(steps);
    let mut argv = vec!["push", "--workspace-id", "hare", "--src", app.src()];
    argv.extend(args);
    let (run, requests) = workspace(responses, &argv, &[]).await;
    (run, requests, storage.requests())
}

/// The method and path of each of `requests`.
#[cfg(unix)]
fn targets(requests: &[RecordedRequest]) -> Vec<String> {
    requests
        .iter()
        .map(|request| format!("{} {}", request.method, request.target))
        .collect()
}

/// Whether `text` is `<prefix><UTC time as %Y-%m-%dT%H:%M:%SZ>`.
#[cfg(unix)]
fn stamped(text: &str, prefix: &str) -> bool {
    let Some(time) = text.strip_prefix(prefix) else {
        return false;
    };
    let digits = |range: std::ops::Range<usize>| {
        time.get(range)
            .is_some_and(|part| part.bytes().all(|b| b.is_ascii_digit()))
    };
    time.len() == 20
        && digits(0..4)
        && digits(5..7)
        && digits(8..10)
        && digits(11..13)
        && digits(14..16)
        && digits(17..19)
        && time.get(4..5) == Some("-")
        && time.get(7..8) == Some("-")
        && time.get(10..11) == Some("T")
        && time.get(13..14) == Some(":")
        && time.get(16..17) == Some(":")
        && time.ends_with('Z')
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_with_build_pushes_then_creates_a_build() {
    let app = App::new("echo built `x`");
    let steps = vec![MockResponse::json(200, v1())];
    let (run, requests, uploads) = push(&app, vec![], steps, &["--build"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "build": v1(), "environment": null }));
    assert_eq!(
        targets(&requests),
        [
            "GET /v1/applications/hare/binary",
            "PUT /v1/applications/hare/binary",
            "POST /v1/applications/hare/versions",
        ]
    );
    assert_eq!(uploads.len(), 1);
    assert_eq!(uploads[0].method, "PUT");
    assert_eq!(uploads[0].target, "/bundle");
    let sent = body(&requests[2]);
    let id = sent["id"].as_str().unwrap();
    assert_eq!(sent["name"], id);
    let description = sent["description"].as_str().unwrap();
    assert!(
        stamped(description, "Build created automatically from push at "),
        "{description}"
    );
    let stderr = run.stderr();
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(
        lines[..8],
        [
            "💿 Starting the push to workspace `hare`.",
            "🔧 Running build command: `echo built `x``.",
            "built `x`",
            "🔨 Running pre-push command: `echo pre-pushed`.",
            "pre-pushed",
            "📋 Copying files listed in `workspace.yaml` manifest.",
            "💾 Compressing workspace into tarball.",
            lines[7],
        ],
        "{stderr}"
    );
    assert!(
        lines[7].starts_with("📦 Packaged workspace (2 files, ") && lines[7].ends_with(" total)."),
        "{stderr}"
    );
    assert_eq!(
        lines[8..],
        [
            "🌟 Pushing to workspace `hare`.",
            "💥 Successfully pushed to workspace `hare`.",
            "⏳ Creating a new build...",
            "✅ New build `v1` created for workspace `hare`.",
            "💡 Non-interactive terminal detected. Skipping environment linking. Use \
             `--create-environment` or `--update-environment` to link one.",
            "🚀 Pushed workspace `hare` and created build `v1`.",
        ],
        "{stderr}"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_with_quiet_prints_no_progress() {
    let app = App::new("echo built");
    let steps = vec![MockResponse::json(200, v1())];
    let (run, _, _) = push(&app, vec![], steps, &["--build", "--quiet"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    assert_eq!(run.json(), json!({ "build": v1(), "environment": null }));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_without_a_terminal_only_pushes() {
    let app = App::new("echo built");
    let (run, requests, uploads) = push(&app, vec![], vec![], &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        targets(&requests),
        [
            "GET /v1/applications/hare/binary",
            "PUT /v1/applications/hare/binary",
        ]
    );
    assert_eq!(uploads.len(), 1);
    assert!(
        run.stderr().ends_with(
            "💡 Non-interactive terminal detected. Will not create a build. Use `--build` to \
             create one.\n🚀 Pushed workspace `hare`.\n"
        ),
        "{}",
        run.stderr()
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_in_a_terminal_asks_to_create_a_build() {
    let app = App::new("echo built");
    let storage = MockServer::start(vec![MockResponse::new(200)]).await;
    let upload_url = format!("{}/bundle", storage.url());
    let server = MockServer::start(vec![
        MockResponse::json(200, json!({ "upload_url": upload_url })),
        MockResponse::new(204),
        MockResponse::json(200, v1()),
    ])
    .await
    .with_workspaces(&["hare"]);
    let url = server.url().to_owned();
    let src = app.src().to_owned();
    // Yes is preselected, so Enter creates the build; a blank environment
    // ID links none.
    let answers = [
        ("Create a new build of workspace `hare` now?", "\r"),
        ("Leave it blank to skip", "\r"),
    ];
    let run = tokio::task::spawn_blocking(move || {
        let args = [
            "decision",
            "platform",
            "workspace",
            "push",
            "-w",
            "hare",
            "-s",
            &src,
        ];
        Fico::new(&args).server(&url).run_in_terminal(&answers)
    })
    .await
    .unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "build": v1(), "environment": null }));
    assert_eq!(
        targets(&server.requests()),
        [
            "GET /v1/applications/hare/binary",
            "PUT /v1/applications/hare/binary",
            "POST /v1/applications/hare/versions",
        ]
    );
    assert!(
        run.stderr()
            .contains("No environment ID provided. Skipping environment linking."),
        "{}",
        run.stderr()
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_with_no_build_only_pushes() {
    let app = App::new("echo built");
    let (run, requests, uploads) = push(&app, vec![], vec![], &["--no-build"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        targets(&requests),
        [
            "GET /v1/applications/hare/binary",
            "PUT /v1/applications/hare/binary",
        ]
    );
    assert_eq!(uploads.len(), 1);
    assert!(
        run.stderr().ends_with(
            "💡 Used option `--no-build`. Will not create a build.\n\
             🚀 Pushed workspace `hare`.\n"
        ),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn push_options_that_conflict_are_usage_errors() {
    for args in [
        &["--no-build", "--build"][..],
        &["--no-build", "--build-id", "v1"][..],
        &["--no-build", "--create-environment", "prod"][..],
        &["--no-build", "--update-environment", "prod"][..],
        &[
            "--create-environment",
            "prod",
            "--update-environment",
            "prod",
        ][..],
    ] {
        let mut argv = vec!["push", "--workspace-id", "hare"];
        argv.extend(args);
        let (run, requests) = workspace(vec![], &argv, &[]).await;
        assert_eq!(run.code(), Some(2), "{args:?}: {}", run.stderr());
        assert!(
            run.stderr().contains("cannot be used with"),
            "{args:?}: {}",
            run.stderr()
        );
        assert!(requests.is_empty(), "{args:?}");
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_checks_fail_before_the_upload() {
    let found = || MockResponse::json(200, json!({}));
    let missing = || MockResponse::json(404, json!({ "error": "not found" }));
    let cases = [
        (
            vec!["--build-id", "v1"],
            found(),
            "GET /v1/applications/hare/versions/v1",
            "Used option `--build-id` but build `v1` already exists for workspace `hare`.",
        ),
        (
            vec!["--create-environment", "prod"],
            found(),
            "GET /v1/applications/hare/instances/prod",
            "Used option `--create-environment` but environment `prod` already exists. Use \
             `--update-environment` instead.",
        ),
        (
            vec!["--update-environment", "prod"],
            missing(),
            "GET /v1/applications/hare/instances/prod",
            "Used option `--update-environment` but environment `prod` does not exist. Use \
             `--create-environment` instead.",
        ),
    ];
    for (args, answer, check, error) in cases {
        let app = App::new("echo built");
        let (run, requests, uploads) = push(&app, vec![answer], vec![], &args).await;
        assert_eq!(run.code(), Some(1), "{args:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "", "{args:?}");
        assert_eq!(run.stderr(), format!("❌ Error: {error}\n"), "{args:?}");
        assert_eq!(targets(&requests), [check], "{args:?}");
        assert!(uploads.is_empty(), "{args:?}");
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_updates_the_environment_with_only_the_build() {
    let app = App::new("echo built");
    let checks = vec![
        MockResponse::json(404, json!({ "error": "not found" })),
        MockResponse::json(200, prod("v0")),
    ];
    let steps = vec![
        MockResponse::json(200, v1()),
        MockResponse::json(200, prod("v0")),
        MockResponse::json(200, prod("v1")),
    ];
    let args = ["--build-id", "v1", "--update-environment", "prod"];
    let (run, requests, _) = push(&app, checks, steps, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json(),
        json!({ "build": v1(), "environment": prod("v1") })
    );
    assert_eq!(
        targets(&requests),
        [
            "GET /v1/applications/hare/versions/v1",
            "GET /v1/applications/hare/instances/prod",
            "GET /v1/applications/hare/binary",
            "PUT /v1/applications/hare/binary",
            "POST /v1/applications/hare/versions",
            "GET /v1/applications/hare/instances/prod",
            "PUT /v1/applications/hare/instances/prod",
        ]
    );
    assert_eq!(body(&requests[4])["id"], "v1");
    // The environment as it was, with only its build changed.
    assert_eq!(body(&requests[6]), prod("v1"));
    assert!(
        run.stderr().ends_with(
            "💡 Build `v1` does not exist. A new build will be created.\n\
             💡 Used option `--update-environment`, which requires a build. A new build will be \
             created.\n\
             ⏳ Creating a new build...\n\
             ✅ New build `v1` created for workspace `hare`.\n\
             💡 Used option `--update-environment` to link the build to an existing environment.\n\
             ⏳ Updating environment `prod` to use build `v1`...\n\
             ✅ Environment `prod` updated to use build `v1` for workspace `hare`.\n\
             🚀 Pushed workspace `hare`, created build `v1` and linked it to environment `prod`.\n"
        ),
        "{}",
        run.stderr()
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_creates_the_environment_with_the_build() {
    let app = App::new("echo built");
    let checks = vec![MockResponse::json(404, json!({ "error": "not found" }))];
    let steps = vec![
        MockResponse::json(200, v1()),
        MockResponse::json(200, prod("v1")),
    ];
    let args = ["--create-environment", "prod"];
    let (run, requests, _) = push(&app, checks, steps, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json(),
        json!({ "build": v1(), "environment": prod("v1") })
    );
    assert_eq!(
        targets(&requests),
        [
            "GET /v1/applications/hare/instances/prod",
            "GET /v1/applications/hare/binary",
            "PUT /v1/applications/hare/binary",
            "POST /v1/applications/hare/versions",
            "POST /v1/applications/hare/instances",
        ]
    );
    let sent = body(&requests[4]);
    assert_eq!(sent["id"], "prod");
    assert_eq!(sent["version_id"], "v1");
    let description = sent["description"].as_str().unwrap();
    assert!(
        stamped(
            description,
            "Environment created automatically from push at "
        ),
        "{description}"
    );
    // One time for both descriptions.
    let build = body(&requests[3]);
    let build_time = build["description"].as_str().unwrap().rsplit(' ').next();
    assert_eq!(description.rsplit(' ').next(), build_time);
    assert!(
        run.stderr().ends_with(
            "💡 Used option `--create-environment` to link the build to a new environment.\n\
             ⏳ Creating a new environment with ID `prod`...\n\
             ✅ New environment `prod` created using build `v1` for workspace `hare`.\n\
             🚀 Pushed workspace `hare`, created build `v1` and linked it to environment `prod`.\n"
        ),
        "{}",
        run.stderr()
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_stops_when_the_build_command_fails() {
    let app = App::new("false");
    let (run, requests, uploads) = push(&app, vec![], vec![], &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Command `false` failed with exit code 1.\n"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
    assert!(uploads.is_empty());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_to_a_missing_workspace_names_it() {
    let app = App::new("echo built");
    let missing = MockResponse::json(404, json!({ "error": "not found" }));
    let (run, requests) = workspace(
        vec![missing],
        &["push", "--workspace-id", "hare", "--src", app.src()],
        &[],
    )
    .await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr()
            .ends_with("❌ Error: Workspace `hare` was not found.\n"),
        "{}",
        run.stderr()
    );
    assert_eq!(targets(&requests), ["GET /v1/applications/hare/binary"]);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn push_with_no_cache_bundles_without_the_cache() {
    let src = temp_dir("push-python");
    let manifest = "type: python\nfiles:\n  - main.py\npython:\n  pip-requirements: [numpy]\n";
    std::fs::write(src.join("workspace.yaml"), manifest).unwrap();
    std::fs::write(src.join("main.py"), "print()\n").unwrap();
    for (args, line) in [
        (
            &["--no-cache"][..],
            "🐍 Bundling Python dependencies - caching disabled.\n",
        ),
        (&[][..], "🐍 Bundling Python dependencies.\n"),
    ] {
        let mut argv = vec![
            "push",
            "--workspace-id",
            "hare",
            "--src",
            src.to_str().unwrap(),
        ];
        argv.extend(args);
        // A `uv` that fails, so that the push stops once bundling starts.
        let (run, requests) = workspace(vec![], &argv, &[("FICO_UV", "false")]).await;
        assert_eq!(run.code(), Some(1), "{args:?}: {}", run.stderr());
        assert!(run.stderr().contains(line), "{args:?}: {}", run.stderr());
        assert!(requests.is_empty(), "{args:?}");
    }
    let _ = std::fs::remove_dir_all(&src);
}
