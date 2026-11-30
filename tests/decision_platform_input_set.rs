//! `fico decision platform input-set`, against the mock server: the
//! requests, the results, the messages and the exit codes.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

const PATH: &str = "/v1/applications/hare/experiments/inputsets";

/// An input set as the platform returns it.
fn input_set(id: &str) -> Value {
    json!({
        "id": id,
        "app_id": "hare",
        "name": id,
        "description": "",
        "input_ids": [],
        "inputs": [],
        "created_at": "2026-10-01T00:00:00Z",
        "updated_at": "2026-10-01T00:00:00Z",
    })
}

/// `fico decision platform input-set` with `args`.
fn input_set_args(args: &[&str]) -> Vec<String> {
    ["decision", "platform", "input-set"]
        .iter()
        .chain(args)
        .map(|arg| arg.to_string())
        .collect()
}

/// Runs `fico decision platform input-set` with `args` against a mock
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
    let args = input_set_args(args);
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
async fn create_sends_the_run_ids_as_given() {
    let args = [
        "create",
        "--workspace-id",
        "hare",
        "--input-set-id",
        "week",
        "--run-ids",
        "a,b",
        "--run-ids",
        "c",
    ];
    let (run, requests) =
        against(vec![MockResponse::json(200, input_set("week"))], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), input_set("week"));
    assert_eq!(
        run.stderr(),
        "⏳ Creating input set...\n✅ Created input set `week`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, PATH);
    // Unset options send nothing: no `maximum_runs`, no time range.
    assert_eq!(
        body(&requests[0]),
        json!({ "id": "week", "name": "week", "run_ids": ["a,b", "c"] })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_concatenates_the_inputs_inline_and_from_files() {
    let dir = temp_dir("inputs");
    let file = dir.join("inputs.json");
    std::fs::write(&file, r#"[{"id": "b", "name": "B"}, {"id": "c"}]"#).unwrap();
    let at_file = format!("@{}", file.display());
    let args = [
        "create",
        "-w",
        "hare",
        "--input-set-id",
        "mondays",
        "--name",
        "Mondays",
        "--description",
        "Every Monday",
        "--maximum-runs",
        "30",
        "--inputs",
        r#"{"id": "a"}"#,
        "--inputs",
        &at_file,
    ];
    let (run, requests) = against(
        vec![MockResponse::json(200, input_set("mondays"))],
        &args,
        &[],
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        body(&requests[0]),
        json!({
            "id": "mondays",
            "name": "Mondays",
            "description": "Every Monday",
            "maximum_runs": 30,
            "inputs": [{ "id": "a" }, { "id": "b", "name": "B" }, { "id": "c" }],
        })
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn create_from_a_time_range_sends_the_environment_as_its_instance() {
    let args = [
        "create",
        "-w",
        "hare",
        "--environment-id",
        "production",
        "--start-time",
        "2026-10-01T00:00:00Z",
        "--end-time",
        "2026-11-01T00:00:00Z",
    ];
    let env = [
        ("FICO_INPUT_SET_ID", "stale"),
        ("FICO_ENVIRONMENT_ID", "stale"),
    ];
    let (run, requests) = against(
        vec![MockResponse::json(200, input_set("october"))],
        &args,
        &env,
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    // The SDK generated the ID, which the ✅ line shows from the result.
    assert!(
        run.stderr().ends_with("✅ Created input set `october`.\n"),
        "{}",
        run.stderr()
    );
    let body = body(&requests[0]);
    assert_eq!(body["instance_id"], "production");
    assert_eq!(body["start_time"], "2026-10-01T00:00:00Z");
    assert_eq!(body["end_time"], "2026-11-01T00:00:00Z");
    let id = body["id"].as_str().unwrap();
    assert!(id.starts_with("input-set-"), "{id}");
    assert_eq!(body["name"], id);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_rejects_an_input_without_an_id_without_echoing_it() {
    let args = [
        "create",
        "-w",
        "hare",
        "--inputs",
        r#"[{"id": "a"}, {"name": "secret-name"}]"#,
    ];
    let (run, requests) = against(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(run.stderr(), "❌ Error: `--inputs` is missing `[1].id`.\n");
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn create_without_a_source_fails_with_the_sdk_message() {
    let (run, requests) = against(vec![], &["create", "-w", "hare"], &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().ends_with(
            "❌ Error: Invalid argument: set one source: `environment_id` (with a time range), \
             `run_ids` or `inputs`.\n"
        ),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn create_rejects_a_maximum_that_is_not_a_number() {
    let args = [
        "create",
        "-w",
        "hare",
        "--run-ids",
        "a",
        "--maximum-runs",
        "many",
    ];
    let (run, requests) = against(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert!(run.stderr().contains("--maximum-runs"), "{}", run.stderr());
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn get_reads_the_ids_from_the_environment() {
    let env = [("FICO_WORKSPACE_ID", "hare"), ("FICO_INPUT_SET_ID", "week")];
    let (run, requests) = against(
        vec![MockResponse::json(200, input_set("week"))],
        &["get"],
        &env,
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), input_set("week"));
    assert_eq!(run.stderr(), "⏳ Getting input set `week`...\n");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, format!("{PATH}/week"));
}

#[tokio::test(flavor = "multi_thread")]
async fn get_names_what_was_not_found() {
    let args = ["get", "-w", "hare", "--input-set-id", "week"];
    let body = json!({ "status": "error", "error": "not found" });
    let (run, _) = against(vec![MockResponse::json(404, body)], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Input set `week` of workspace `hare` was not found.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_writes_every_input_set_to_the_output_file() {
    let dir = temp_dir("list");
    let file = dir.join("input-sets.json");
    let path = file.to_str().unwrap();
    let page = json!({ "items": [input_set("week"), input_set("mondays")] });
    let args = ["list", "-w", "hare", "--output", path];
    let (run, requests) = against(vec![MockResponse::json(200, page)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!("⏳ Listing input sets...\n✅ Saved the result to `{path}`.\n")
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, json!([input_set("week"), input_set("mondays")]));
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, format!("{PATH}?pagereturn=true"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn update_keeps_the_fetched_input_set_and_replaces_its_inputs() {
    let mut current = input_set("week");
    current["inputs"] = json!([{ "id": "old" }]);
    current["extra"] = json!("kept");
    let mut updated = current.clone();
    updated["name"] = json!("Last week");
    updated["inputs"] = json!([{ "id": "a" }, { "id": "b" }]);
    let args = [
        "update",
        "--name",
        "Last week",
        "--inputs",
        r#"{"id": "a"}"#,
        "--inputs",
        r#"{"id": "b"}"#,
    ];
    let env = [("FICO_WORKSPACE_ID", "hare"), ("FICO_INPUT_SET_ID", "week")];
    let responses = vec![
        MockResponse::json(200, current),
        MockResponse::json(200, updated.clone()),
    ];
    let (run, requests) = against(responses, &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    // stdout is the SDK's `InputSet`, which has no `extra`.
    updated.as_object_mut().unwrap().remove("extra");
    assert_eq!(run.json(), updated);
    assert_eq!(
        run.stderr(),
        "⏳ Updating input set `week`...\n✅ Updated input set `week`.\n"
    );
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].method, "PUT");
    assert_eq!(requests[1].target, format!("{PATH}/week"));
    let sent = body(&requests[1]);
    assert_eq!(sent["name"], "Last week");
    assert_eq!(sent["extra"], "kept");
    assert_eq!(sent["inputs"], json!([{ "id": "a" }, { "id": "b" }]));
}

#[tokio::test(flavor = "multi_thread")]
async fn update_with_an_empty_list_removes_the_inputs() {
    let mut current = input_set("week");
    current["inputs"] = json!([{ "id": "old" }]);
    let args = [
        "update",
        "-w",
        "hare",
        "--input-set-id",
        "week",
        "--inputs",
        "[]",
        "-q",
    ];
    let responses = vec![
        MockResponse::json(200, current),
        MockResponse::json(200, input_set("week")),
    ];
    let (run, requests) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    assert_eq!(body(&requests[1])["inputs"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn update_without_a_change_fails_with_the_sdk_message() {
    let args = ["update", "-w", "hare", "--input-set-id", "week"];
    let (run, requests) = against(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr().ends_with(
            "❌ Error: Invalid argument: nothing to update: set `name`, `description` or \
             `inputs`.\n"
        ),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_without_a_terminal_needs_yes() {
    let args = ["delete", "-w", "hare", "--input-set-id", "week"];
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
async fn delete_with_yes_deletes_the_input_set() {
    let env = [("FICO_WORKSPACE_ID", "hare"), ("FICO_INPUT_SET_ID", "week")];
    let (run, requests) = against(vec![MockResponse::new(204)], &["delete", "--yes"], &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted input set `week`.\n");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].target, format!("{PATH}/week"));
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_wait_polls_until_the_input_set_is_gone() {
    let args = [
        "delete",
        "-w",
        "hare",
        "--input-set-id",
        "week",
        "-y",
        "--timeout",
        "30",
    ];
    let responses = vec![MockResponse::new(204), MockResponse::new(404)];
    let (run, requests) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Waiting for input set `week` to be deleted...\n✅ Deleted input set `week`.\n"
    );
    let calls: Vec<(&str, &str)> = requests
        .iter()
        .map(|request| (request.method.as_str(), request.target.as_str()))
        .collect();
    let path = format!("{PATH}/week");
    assert_eq!(calls, [("DELETE", path.as_str()), ("GET", path.as_str())]);
}
