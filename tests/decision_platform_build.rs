//! `fico decision platform build`, through the `fico` binary, against the
//! mock server: the requests, stdout, stderr and the exit codes.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// The build `v1` of the workspace `hare`, as the platform returns it.
fn v1() -> Value {
    json!({
        "id": "v1",
        "application_id": "hare",
        "name": "v1",
        "description": "",
        "created_at": "2026-11-03T10:00:00Z",
        "updated_at": "2026-11-03T10:00:00Z",
    })
}

/// Runs `fico decision platform build` with `args` and `env` against a mock
/// server with `responses`, and returns the run and the requests.
async fn build(
    responses: Vec<MockResponse>,
    args: &[&str],
    env: &[(&str, &str)],
) -> (Run, Vec<RecordedRequest>) {
    let server = MockServer::start(responses)
        .await
        .with_workspaces(&["hare"]);
    let url = server.url().to_owned();
    let mut argv = vec!["decision", "platform", "build"];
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
async fn create_sends_the_options_given() {
    let args = [
        "create",
        "--workspace-id",
        "hare",
        "--build-id",
        "v1",
        "--description",
        "First release",
    ];
    let (run, requests) = build(vec![MockResponse::json(200, v1())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), v1());
    assert_eq!(
        run.stderr(),
        "⏳ Creating build...\n✅ Created build `v1`.\n"
    );
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, "/v1/applications/hare/versions");
    assert_eq!(
        body(&requests[0]),
        json!({ "id": "v1", "name": "v1", "description": "First release" })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_ignores_the_build_id_env_var() {
    let env = [("FICO_WORKSPACE_ID", "hare"), ("FICO_BUILD_ID", "v1")];
    let (run, requests) = build(vec![MockResponse::json(200, v1())], &["create"], &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(requests[0].target, "/v1/applications/hare/versions");
    let sent = body(&requests[0]);
    let id = sent["id"].as_str().unwrap();
    assert!(id.starts_with("build-"), "{sent}");
    assert_eq!(sent, json!({ "id": id, "name": id }));
}

#[tokio::test(flavor = "multi_thread")]
async fn create_with_exist_ok_returns_the_build() {
    let args = [
        "create",
        "--workspace-id",
        "hare",
        "--build-id",
        "v1",
        "--exist-ok",
    ];
    let (run, requests) = build(vec![MockResponse::json(200, v1())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), v1());
    assert_eq!(
        run.stderr(),
        "⏳ Creating build...\n✅ Build `v1` is ready.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, "/v1/applications/hare/versions/v1");

    let (run, requests) = build(vec![], &["create", "-w", "hare", "--exist-ok"], &[]).await;
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr()
            .ends_with("❌ Error: Invalid argument: `exist_ok` needs a `build_id`.\n"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn create_names_what_exists_or_is_missing() {
    let args = ["create", "--workspace-id", "hare", "--build-id", "v1"];
    let conflict = json!({ "status": "error", "error": "conflict" });
    let (run, _) = build(vec![MockResponse::json(409, conflict)], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Build `v1` of workspace `hare` already exists.\n"),
        "{}",
        run.stderr()
    );

    let missing = json!({ "status": "error", "error": "not found" });
    let (run, _) = build(vec![MockResponse::json(404, missing)], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr()
            .ends_with("❌ Error: Workspace `hare` was not found.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_needs_yes_without_a_terminal() {
    let args = ["delete", "--workspace-id", "hare", "--build-id", "v1"];
    let (run, requests) = build(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(run.stderr().contains("Use `--yes` to confirm."));
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_yes_deletes_it() {
    let env = [("FICO_WORKSPACE_ID", "hare"), ("FICO_BUILD_ID", "v1")];
    let (run, requests) = build(vec![MockResponse::new(204)], &["delete", "--yes"], &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted build `v1`.\n");
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].target, "/v1/applications/hare/versions/v1");
}

#[tokio::test(flavor = "multi_thread")]
async fn exists_prints_the_answer() {
    let args = ["exists", "--workspace-id", "hare", "--build-id", "v1"];
    let (run, requests) = build(vec![MockResponse::json(200, v1())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "exists": true }));
    assert_eq!(run.stderr(), "⏳ Checking whether build `v1` exists...\n");
    assert_eq!(requests[0].target, "/v1/applications/hare/versions/v1");

    let (run, _) = build(vec![MockResponse::new(404)], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "exists": false }));
}

#[tokio::test(flavor = "multi_thread")]
async fn get_prints_the_build() {
    // A set env var beats its flag, with a warning.
    let env = [("FICO_BUILD_ID", "v1")];
    let args = ["get", "--workspace-id", "hare", "--build-id", "v0"];
    let (run, requests) = build(vec![MockResponse::json(200, v1())], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), v1());
    assert_eq!(
        run.stderr(),
        "🚧 Warning: `FICO_BUILD_ID` is set, and its value differs from `--build-id`. This may cause unexpected behavior. The env var takes precedence.\n⏳ Getting build `v1`...\n"
    );
    assert_eq!(requests[0].target, "/v1/applications/hare/versions/v1");
    let args = ["get", "--workspace-id", "hare", "--build-id", "v1"];

    let missing = json!({ "status": "error", "error": "not found" });
    let (run, _) = build(vec![MockResponse::json(404, missing)], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Build `v1` of workspace `hare` was not found.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_build_or_workspace_is_named() {
    let missing = json!({ "status": "error", "error": "not found" });
    let build_missing = "Build `v1` of workspace `hare` was not found.";
    for (args, text) in [
        (
            &["delete", "-w", "hare", "-b", "v1", "--yes"][..],
            build_missing,
        ),
        (
            &["update", "-w", "hare", "-b", "v1", "--name", "x"][..],
            build_missing,
        ),
        (
            &["list", "-w", "hare"][..],
            "Workspace `hare` was not found.",
        ),
    ] {
        let (run, _) = build(vec![MockResponse::json(404, missing.clone())], args, &[]).await;
        assert_eq!(run.code(), Some(1), "{args:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "", "{args:?}");
        assert!(
            run.stderr().ends_with(&format!("❌ Error: {text}\n")),
            "{args:?}: {}",
            run.stderr()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn list_reads_the_workspace_from_the_env_var() {
    let dir = temp_dir("builds");
    let file = dir.join("builds.json");
    let path = file.to_str().unwrap();
    let page = json!({ "items": [v1()] });
    let env = [("FICO_WORKSPACE_ID", "hare")];
    let args = ["list", "--output", path, "--quiet"];
    let (run, requests) = build(vec![MockResponse::json(200, page)], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(run.stderr(), "");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, json!([v1()]));
    assert!(
        requests[0]
            .target
            .starts_with("/v1/applications/hare/versions?"),
        "{}",
        requests[0].target
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn update_puts_the_build_back_with_the_changes() {
    let mut updated = v1();
    updated["name"] = json!("v1.0.1");
    let responses = vec![
        MockResponse::json(200, v1()),
        MockResponse::json(200, updated.clone()),
    ];
    let args = [
        "update",
        "--workspace-id",
        "hare",
        "--build-id",
        "v1",
        "--name",
        "v1.0.1",
    ];
    let (run, requests) = build(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), updated);
    assert_eq!(
        run.stderr(),
        "⏳ Updating build `v1`...\n✅ Updated build `v1`.\n"
    );
    assert_eq!(requests[1].method, "PUT");
    assert_eq!(requests[1].target, "/v1/applications/hare/versions/v1");
    assert_eq!(body(&requests[1]), updated);
}
