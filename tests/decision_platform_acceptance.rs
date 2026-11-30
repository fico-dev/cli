//! `fico decision platform acceptance`, against the mock server: what each
//! command sends, prints and exits with.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// Runs `fico` against a mock server with `responses`, and returns the run
/// and the requests the server got.
async fn against(responses: Vec<MockResponse>, fico: Fico) -> (Run, Vec<RecordedRequest>) {
    let server = MockServer::start(responses)
        .await
        .with_workspaces(&["hare"]);
    let fico = fico.server(server.url());
    let run = tokio::task::spawn_blocking(move || fico.run())
        .await
        .unwrap();
    (run, server.requests())
}

/// `fico decision platform acceptance` with `args`.
fn acceptance(args: &[&str]) -> Fico {
    let mut argv = vec!["decision", "platform", "acceptance"];
    argv.extend(args);
    Fico::new(&argv)
}

/// `acceptance create` of the test `next` of the workspace `hare`, with one
/// `--metrics` per value of `metrics`, then `extra`.
fn create(metrics: &[&str], extra: &[&str]) -> Fico {
    let mut args = vec![
        "create",
        "--workspace-id",
        "hare",
        "--acceptance-id",
        "next",
        "--baseline-environment-id",
        "prod",
        "--candidate-environment-id",
        "staging",
        "--input-set-id",
        "week",
    ];
    for value in metrics {
        args.extend(["--metrics", value]);
    }
    args.extend(extra);
    acceptance(&args)
}

/// A metric on `field`, as the platform and the CLI write it.
fn metric(field: &str) -> Value {
    json!({
        "field": field,
        "metric_type": "direct-comparison",
        "params": { "operator": "le", "tolerance": { "type": "relative", "value": 5.0 } },
        "statistic": "mean",
    })
}

/// The acceptance test `next` of the workspace `hare`, with `status`, as
/// the platform sends it and the CLI prints it.
fn test(status: &str) -> Value {
    json!({
        "id": "next",
        "name": "next",
        "description": "",
        "created_at": "2026-11-03T10:00:00Z",
        "updated_at": "2026-11-03T10:00:00Z",
        "app_id": "hare",
        "experiment_id": "next",
        "control": { "instance_id": "prod" },
        "candidate": { "instance_id": "staging" },
        "metrics": [metric("result.value")],
        "status": status,
    })
}

/// The responses of a create, before any polling: the input set `week`, the
/// batch experiment `next`, then the acceptance test.
fn created() -> Vec<MockResponse> {
    let input_set = json!({
        "id": "week",
        "app_id": "hare",
        "name": "Week",
        "description": "",
        "input_ids": ["input-1", "input-2"],
        "inputs": [],
        "created_at": "2026-11-03T09:00:00Z",
        "updated_at": "2026-11-03T09:00:00Z",
    });
    vec![
        MockResponse::json(200, input_set),
        MockResponse::json(201, json!({ "id": "next" })),
        MockResponse::json(201, test("started")),
    ]
}

/// A page of the runs of the batch experiment, with none.
fn no_runs() -> MockResponse {
    MockResponse::json(200, json!({ "runs": [] }))
}

/// The JSON body of `request`.
fn body(request: &RecordedRequest) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn create_prints_the_new_test() {
    let inline = metric("result.value").to_string();
    let (run, requests) = against(created(), create(&[&inline], &[])).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), test("started"));
    assert_eq!(
        run.stderr(),
        "⏳ Creating acceptance test...\n✅ Created acceptance test `next`.\n"
    );
    let targets: Vec<_> = requests
        .iter()
        .map(|r| format!("{} {}", r.method, r.target))
        .collect();
    assert_eq!(
        targets,
        [
            "GET /v1/applications/hare/experiments/inputsets/week",
            "POST /v1/applications/hare/experiments/batch",
            "POST /v1/applications/hare/experiments/acceptance",
        ]
    );
    // Both environments run both inputs.
    assert_eq!(body(&requests[1])["runs"].as_array().unwrap().len(), 4);
    let sent = body(&requests[2]);
    assert_eq!(sent["control"], json!({ "instance_id": "prod" }));
    assert_eq!(sent["candidate"], json!({ "instance_id": "staging" }));
    assert_eq!(sent["metrics"], json!([metric("result.value")]));
}

#[tokio::test(flavor = "multi_thread")]
async fn create_concatenates_the_metrics_of_every_value() {
    let dir = temp_dir("metrics");
    let file = dir.join("metrics.json");
    let array = json!([metric("run.duration"), metric("result.custom.unassigned")]);
    std::fs::write(&file, array.to_string()).unwrap();
    let from_file = format!("@{}", file.display());
    let inline = metric("result.value").to_string();
    let (run, requests) = against(created(), create(&[&inline, &from_file], &[])).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        body(&requests[2])["metrics"],
        json!([
            metric("result.value"),
            metric("run.duration"),
            metric("result.custom.unassigned"),
        ])
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn create_waits_for_the_test_to_finish() {
    let mut responses = created();
    responses.extend([
        MockResponse::json(200, test("started")),
        MockResponse::json(200, test("completed")),
        no_runs(),
    ]);
    let inline = metric("result.value").to_string();
    let (run, requests) = against(responses, create(&[&inline], &["--wait"])).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let mut expected = test("completed");
    expected["runs"] = json!([]);
    assert_eq!(run.json(), expected);
    assert_eq!(
        run.stderr(),
        "⏳ Creating acceptance test...\n✅ Created acceptance test `next`.\n⏳ Waiting for \
         acceptance test `next` to finish...\n"
    );
    let targets: Vec<_> = requests[3..].iter().map(|r| r.target.as_str()).collect();
    assert_eq!(
        targets,
        [
            "/v1/applications/hare/experiments/acceptance/next",
            "/v1/applications/hare/experiments/acceptance/next",
            "/v1/applications/hare/experiments/batch/next/runs?pagereturn=true",
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_quiet_prints_only_the_result() {
    let inline = metric("result.value").to_string();
    let (run, _) = against(created(), create(&[&inline], &["--quiet"])).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), test("started"));
    assert_eq!(run.stderr(), "");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metric_that_does_not_decode_is_a_usage_error() {
    let mut wrong_type = metric("result.value");
    wrong_type["params"]["tolerance"]["value"] = json!("secret-five");
    let mut missing = metric("run.duration");
    missing.as_object_mut().unwrap().remove("statistic");
    let cases = [
        (
            vec![wrong_type.to_string()],
            "❌ Error: `--metrics` has an invalid value at `[0].params.tolerance.value`.\n",
        ),
        // The index counts the metrics of every value.
        (
            vec![
                metric("result.value").to_string(),
                json!([metric("run.duration"), missing]).to_string(),
            ],
            "❌ Error: `--metrics` is missing `[2].statistic`.\n",
        ),
    ];
    for (metrics, stderr) in cases {
        let metrics: Vec<&str> = metrics.iter().map(String::as_str).collect();
        let (run, requests) = against(vec![], create(&metrics, &[])).await;
        assert_eq!(run.code(), Some(2), "{}", run.stderr());
        assert_eq!(run.stdout(), "");
        assert_eq!(run.stderr(), stderr);
        assert!(requests.is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metric_with_an_unknown_value_fails_before_any_request() {
    let mut unknown = metric("result.value");
    unknown["params"]["operator"] = json!("secret-op");
    let (run, requests) = against(vec![], create(&[&unknown.to_string()], &[])).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Invalid argument: `metrics[0].params.operator` must be set to a known value.\n"),
        "{}",
        run.stderr()
    );
    assert!(!run.stderr().contains("secret-op"), "{}", run.stderr());
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn create_reads_no_env_var_for_its_ids() {
    let inline = metric("result.value").to_string();
    // `--input-set-id` is a source, so `FICO_INPUT_SET_ID` doesn't give it.
    let fico = acceptance(&[
        "create",
        "--workspace-id",
        "hare",
        "--baseline-environment-id",
        "prod",
        "--candidate-environment-id",
        "staging",
        "--metrics",
        &inline,
    ])
    .env("FICO_INPUT_SET_ID", "week");
    let (run, requests) = against(vec![], fico).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert!(run.stderr().contains("--input-set-id"), "{}", run.stderr());
    assert!(requests.is_empty());

    // The new test's ID is generated, not the stale `FICO_ACCEPTANCE_ID`.
    // The mock's batch experiment has another ID, so the SDK stops there.
    let fico = acceptance(&[
        "create",
        "--workspace-id",
        "hare",
        "--baseline-environment-id",
        "prod",
        "--candidate-environment-id",
        "staging",
        "--input-set-id",
        "week",
        "--metrics",
        &inline,
    ])
    .env("FICO_ACCEPTANCE_ID", "stale");
    let (_, requests) = against(created(), fico).await;
    let id = body(&requests[1])["id"].as_str().unwrap().to_owned();
    assert!(id.starts_with("acceptance-"), "{id}");
}

#[tokio::test(flavor = "multi_thread")]
async fn get_prints_the_test_with_its_runs() {
    let fico = acceptance(&["get"])
        .env("FICO_WORKSPACE_ID", "hare")
        .env("FICO_ACCEPTANCE_ID", "next");
    let responses = vec![MockResponse::json(200, test("started")), no_runs()];
    let (run, requests) = against(responses, fico).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let mut expected = test("started");
    expected["runs"] = json!([]);
    assert_eq!(run.json(), expected);
    assert_eq!(run.stderr(), "⏳ Getting acceptance test `next`...\n");
    assert_eq!(
        requests[0].target,
        "/v1/applications/hare/experiments/acceptance/next"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn get_waits_until_a_terminal_status() {
    let args = ["get", "-w", "hare", "-a", "next", "--wait"];
    let responses = vec![
        MockResponse::json(200, test("started")),
        MockResponse::json(200, test("failed")),
        no_runs(),
    ];
    let (run, requests) = against(responses, acceptance(&args)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["status"], "failed");
    assert_eq!(
        run.stderr(),
        "⏳ Waiting for acceptance test `next` to finish...\n"
    );
    assert_eq!(requests.len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn get_stops_waiting_at_the_timeout() {
    let args = ["get", "-w", "hare", "-a", "next", "--timeout", "1"];
    let responses = vec![
        MockResponse::json(200, test("started")),
        MockResponse::json(200, test("started")),
    ];
    let (run, _) = against(responses, acceptance(&args)).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    let last = run.stderr().lines().last().unwrap();
    assert!(last.starts_with("❌ Error: Stopped waiting: "), "{last}");
}

#[tokio::test(flavor = "multi_thread")]
async fn get_writes_the_output_file() {
    let dir = temp_dir("acceptance-output");
    let file = dir.join("next.json");
    let path = file.to_str().unwrap();
    let args = ["get", "-w", "hare", "-a", "next", "--output", path];
    let responses = vec![MockResponse::json(200, test("completed")), no_runs()];
    let (run, _) = against(responses, acceptance(&args)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with(&format!("✅ Saved the result to `{path}`.\n")),
        "{}",
        run.stderr()
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["status"], "completed");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_test_is_named() {
    let args = ["get", "-w", "hare", "-a", "next"];
    let not_found = json!({ "status": "error", "error": "not found" });
    let (run, _) = against(vec![MockResponse::json(404, not_found)], acceptance(&args)).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Acceptance test `next` of workspace `hare` was not found.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_prints_every_test() {
    let page = json!({ "items": [test("completed"), test("started")] });
    let fico = acceptance(&["list"]).env("FICO_WORKSPACE_ID", "hare");
    let (run, requests) = against(vec![MockResponse::json(200, page)], fico).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!([test("completed"), test("started")]));
    assert_eq!(run.stderr(), "⏳ Listing acceptance tests...\n");
    assert_eq!(
        requests[0].target,
        "/v1/applications/hare/experiments/acceptance?pagereturn=true"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn update_sends_the_change() {
    let mut updated = test("completed");
    updated["name"] = json!("Next release");
    let fico = acceptance(&["update", "--name", "Next release"])
        .env("FICO_WORKSPACE_ID", "hare")
        .env("FICO_ACCEPTANCE_ID", "next");
    let (run, requests) = against(vec![MockResponse::json(200, updated.clone())], fico).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), updated);
    assert_eq!(
        run.stderr(),
        "⏳ Updating acceptance test `next`...\n✅ Updated acceptance test `next`.\n"
    );
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(
        requests[0].target,
        "/v1/applications/hare/experiments/acceptance/next"
    );
    assert_eq!(body(&requests[0]), json!({ "name": "Next release" }));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_update_fails() {
    let args = ["update", "-w", "hare", "-a", "next"];
    let (run, requests) = against(vec![], acceptance(&args)).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .contains("❌ Error: Invalid argument: nothing to update"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_without_a_terminal_needs_yes() {
    let args = ["delete", "-w", "hare", "-a", "next"];
    let (run, requests) = against(vec![], acceptance(&args)).await;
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
async fn delete_removes_the_test_and_its_runs() {
    let responses = vec![
        MockResponse::json(200, json!({ "items": [test("completed")] })),
        MockResponse::new(204),
        MockResponse::new(204),
    ];
    let fico = acceptance(&["delete", "--yes"])
        .env("FICO_WORKSPACE_ID", "hare")
        .env("FICO_ACCEPTANCE_ID", "next");
    let (run, requests) = against(responses, fico).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted acceptance test `next`.\n");
    let deletes: Vec<_> = requests
        .iter()
        .filter(|r| r.method == "DELETE")
        .map(|r| r.target.as_str())
        .collect();
    assert_eq!(
        deletes,
        [
            "/v1/applications/hare/experiments/acceptance/next",
            "/v1/applications/hare/experiments/batch/next",
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_waits_until_the_runs_are_gone() {
    let responses = vec![
        MockResponse::json(200, json!({ "items": [test("completed")] })),
        MockResponse::new(204),
        MockResponse::new(204),
        MockResponse::json(404, json!({ "status": "error", "error": "not found" })),
    ];
    let args = ["delete", "-w", "hare", "-a", "next", "--yes", "--wait"];
    let (run, requests) = against(responses, acceptance(&args)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Deleting acceptance test `next` and waiting until its runs are deleted...\n✅ \
         Deleted acceptance test `next`.\n"
    );
    assert_eq!(requests[3].method, "GET");
    assert_eq!(
        requests[3].target,
        "/v1/applications/hare/experiments/batch/next"
    );
}
