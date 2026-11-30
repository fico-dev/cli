//! `fico decision platform managed-input`, against the mock server: the
//! requests, the results, the messages and the exit codes.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

const PATH: &str = "/v1/applications/hare/inputs";

/// A managed input as the platform returns it.
fn managed_input(id: &str) -> Value {
    json!({
        "id": id,
        "name": id,
        "run_id": "burrow-123",
        "format": { "input": { "type": "json" }, "output": { "type": "json" } },
        "created_at": "2026-10-01T00:00:00Z",
        "updated_at": "2026-10-01T00:00:00Z",
    })
}

/// `fico decision platform managed-input` with `args`.
fn managed_input_args(args: &[&str]) -> Vec<String> {
    ["decision", "platform", "managed-input"]
        .iter()
        .chain(args)
        .map(|arg| arg.to_string())
        .collect()
}

/// Runs `fico decision platform managed-input` with `args` against a mock
/// server with `responses`, with the environment variables `env`, and
/// returns the run and the requests.
async fn against(
    responses: Vec<MockResponse>,
    args: &[&str],
    env: &[(&str, &str)],
) -> (Run, Vec<RecordedRequest>) {
    let server = MockServer::start(responses)
        .await
        .with_workspaces(&["hare"]);
    let url = server.url().to_owned();
    let args = managed_input_args(args);
    let env: Vec<(String, String)> = env
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    let run = tokio::task::spawn_blocking(move || {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut fico = Fico::new(&args).server(&url);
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
async fn create_from_a_run_sends_the_default_format() {
    let args = [
        "create",
        "--workspace-id",
        "hare",
        "--managed-input-id",
        "monday",
        "--run-id",
        "burrow-123",
    ];
    let env = [("FICO_MANAGED_INPUT_ID", "stale"), ("FICO_RUN_ID", "stale")];
    let (run, requests) = against(
        vec![MockResponse::json(200, managed_input("monday"))],
        &args,
        &env,
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), managed_input("monday"));
    assert_eq!(
        run.stderr(),
        "⏳ Creating managed input...\n✅ Created managed input `monday`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, PATH);
    assert_eq!(
        body(&requests[0]),
        json!({
            "id": "monday",
            "name": "monday",
            "run_id": "burrow-123",
            "format": { "input": { "type": "json" }, "output": { "type": "json" } },
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_from_an_upload_sends_the_content_format() {
    let args = [
        "create",
        "-w",
        "hare",
        "-u",
        "upload-456",
        "-n",
        "Monday files",
        "-d",
        "Files of a Monday",
        "-c",
        "multi-file",
    ];
    let mut created = managed_input("monday-files");
    created["upload_id"] = json!("upload-456");
    let (run, requests) = against(vec![MockResponse::json(200, created)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    // The SDK generated the ID, which the ✅ line shows from the result.
    assert!(
        run.stderr()
            .ends_with("✅ Created managed input `monday-files`.\n"),
        "{}",
        run.stderr()
    );
    let body = body(&requests[0]);
    let id = body["id"].as_str().unwrap();
    assert!(id.starts_with("managed-input-"), "{id}");
    assert_eq!(body["name"], "Monday files");
    assert_eq!(body["description"], "Files of a Monday");
    assert_eq!(body["upload_id"], "upload-456");
    assert_eq!(
        body["format"],
        json!({ "input": { "type": "multi-file" }, "output": { "type": "multi-file" } })
    );
    assert!(body.get("run_id").is_none(), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn create_without_a_source_fails_with_the_sdk_message() {
    let (run, requests) = against(vec![], &["create", "-w", "hare"], &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().ends_with(
            "❌ Error: Invalid argument: a managed input needs exactly one of `upload_id` and \
             `run_id`.\n"
        ),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn create_rejects_a_content_format_outside_the_list() {
    let args = [
        "create",
        "-w",
        "hare",
        "-r",
        "burrow-123",
        "--content-format",
        "text",
    ];
    let (run, requests) = against(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert!(
        run.stderr().contains("--content-format"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn get_reads_the_ids_from_the_environment() {
    let env = [
        ("FICO_WORKSPACE_ID", "hare"),
        ("FICO_MANAGED_INPUT_ID", "monday"),
    ];
    let (run, requests) = against(
        vec![MockResponse::json(200, managed_input("monday"))],
        &["get"],
        &env,
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), managed_input("monday"));
    assert_eq!(run.stderr(), "⏳ Getting managed input `monday`...\n");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, format!("{PATH}/monday"));
}

#[tokio::test(flavor = "multi_thread")]
async fn get_names_what_was_not_found() {
    let args = ["get", "-w", "hare", "-m", "monday"];
    let body = json!({ "status": "error", "error": "not found" });
    let (run, _) = against(vec![MockResponse::json(404, body)], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Managed input `monday` of workspace `hare` was not found.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_writes_every_managed_input_to_the_output_file() {
    let dir = temp_dir("list");
    let file = dir.join("managed-inputs.json");
    let path = file.to_str().unwrap();
    let page = json!({ "items": [managed_input("monday"), managed_input("tuesday")] });
    let args = ["list", "-w", "hare", "-o", path];
    let (run, requests) = against(vec![MockResponse::json(200, page)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!("⏳ Listing managed inputs...\n✅ Saved the result to `{path}`.\n")
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        saved,
        json!([managed_input("monday"), managed_input("tuesday")])
    );
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, format!("{PATH}?pagereturn=true"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn update_keeps_the_fetched_managed_input() {
    let mut current = managed_input("monday");
    current["extra"] = json!("kept");
    let mut updated = managed_input("monday");
    updated["description"] = json!("The orders of a Monday");
    let args = ["update", "--description", "The orders of a Monday"];
    let env = [
        ("FICO_WORKSPACE_ID", "hare"),
        ("FICO_MANAGED_INPUT_ID", "monday"),
    ];
    let responses = vec![
        MockResponse::json(200, current),
        MockResponse::json(200, updated.clone()),
    ];
    let (run, requests) = against(responses, &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), updated);
    assert_eq!(
        run.stderr(),
        "⏳ Updating managed input `monday`...\n✅ Updated managed input `monday`.\n"
    );
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].method, "PUT");
    assert_eq!(requests[1].target, format!("{PATH}/monday"));
    let sent = body(&requests[1]);
    assert_eq!(sent["description"], "The orders of a Monday");
    assert_eq!(sent["name"], "monday");
    assert_eq!(sent["extra"], "kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn update_without_a_change_fails_with_the_sdk_message() {
    let args = ["update", "-w", "hare", "-m", "monday"];
    let (run, requests) = against(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr().ends_with(
            "❌ Error: Invalid argument: nothing to update: set `name` or `description`.\n"
        ),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_without_a_terminal_needs_yes() {
    let args = ["delete", "-w", "hare", "-m", "monday"];
    let (run, requests) = against(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_yes_deletes_the_managed_input() {
    let env = [
        ("FICO_WORKSPACE_ID", "hare"),
        ("FICO_MANAGED_INPUT_ID", "monday"),
    ];
    let (run, requests) = against(vec![MockResponse::new(204)], &["delete", "-y"], &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted managed input `monday`.\n");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].target, format!("{PATH}/monday"));
}

#[tokio::test(flavor = "multi_thread")]
async fn quiet_drops_the_messages() {
    let args = ["delete", "-w", "hare", "-m", "monday", "--yes", "--quiet"];
    let (run, _) = against(vec![MockResponse::new(204)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "");
}
