//! `fico decision platform shadow`, against the mock server: the requests
//! that the SDK sends, stdout, the messages and the exit codes.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

const SHADOWS: &str = "/v1/applications/hare/experiments/shadow";
const SHADOW: &str = "/v1/applications/hare/experiments/shadow/mirror";

/// Runs `fico decision platform shadow` with `args` and the env vars `env`,
/// against a mock server with `responses`, and returns the run and the
/// requests that the server got.
async fn shadow(
    responses: Vec<MockResponse>,
    args: &[&str],
    env: &[(&str, &str)],
) -> (Run, Vec<RecordedRequest>) {
    let server = MockServer::start(responses)
        .await
        .with_workspaces(&["hare"]);
    let mut argv = vec!["decision", "platform", "shadow"];
    argv.extend(args);
    let mut fico = Fico::new(&argv).server(server.url());
    for (name, value) in env {
        fico = fico.env(name, value);
    }
    let run = tokio::task::spawn_blocking(move || fico.run())
        .await
        .unwrap();
    (run, server.requests())
}

/// The JSON body of `request`.
fn body(request: &RecordedRequest) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

/// A shadow test as the platform returns it from a create.
fn shadow_json() -> Value {
    json!({
        "id": "mirror",
        "name": "Mirror prod",
        "description": "Staging against prod.",
        "app_id": "hare",
        "created_at": "2026-11-03T14:00:00Z",
        "updated_at": "2026-11-03T14:00:00Z",
        "status": "draft",
        "comparisons": [
            { "baseline_instance_id": "prod", "candidate_instance_ids": ["staging"] },
        ],
        "start_events": { "time": "2026-11-10T09:00:00Z" },
        "termination_events": { "maximum_runs": 100, "time": "2026-12-01T00:00:00Z" },
    })
}

/// The metadata of a started shadow test.
fn metadata_json() -> Value {
    json!({
        "id": "mirror",
        "name": "Mirror prod",
        "description": "Staging against prod.",
        "app_id": "hare",
        "created_at": "2026-11-03T14:00:00Z",
        "updated_at": "2026-11-03T15:00:00Z",
        "status": "started",
    })
}

/// A run of the shadow test, as its runs' page lists it.
fn run_json() -> Value {
    json!({
        "id": "run-1",
        "user_email": "dev@example.com",
        "name": "",
        "description": "",
        "created_at": "2026-11-03T15:05:00Z",
        "application_id": "hare",
        "application_instance_id": "prod",
        "application_version_id": "v1",
        "run_type": { "type": "standard", "definition_id": "", "reference_id": "" },
        "execution_class": "6c9500mb870s",
        "runtime": "default",
        "status": "succeeded",
        "status_v2": "succeeded",
        "experiment_id": "mirror",
    })
}

/// What the platform answers to an update: the ID, name, description and
/// timestamps.
fn updated_json() -> Value {
    json!({
        "id": "mirror",
        "name": "Mirror",
        "description": "Staging against prod.",
        "created_at": "2026-11-03T14:00:00Z",
        "updated_at": "2026-11-03T16:00:00Z",
    })
}

/// The commands that address a shadow test, with the options each needs
/// besides the address, and the platform's answers.
fn addressed() -> Vec<(Vec<&'static str>, Vec<MockResponse>)> {
    vec![
        (vec!["delete", "--yes"], vec![MockResponse::new(204)]),
        (
            vec!["get"],
            vec![
                MockResponse::json(200, shadow_json()),
                MockResponse::json(200, json!({ "runs": [] })),
            ],
        ),
        (
            vec!["metadata"],
            vec![MockResponse::json(200, metadata_json())],
        ),
        (vec!["start"], vec![MockResponse::new(204)]),
        (
            vec!["stop", "--intent", "complete"],
            vec![MockResponse::new(204)],
        ),
        (
            vec!["update", "--name", "Mirror"],
            vec![MockResponse::json(200, updated_json())],
        ),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_a_shadow_test() {
    let args = [
        "create",
        "--workspace-id",
        "hare",
        "--shadow-id",
        "mirror",
        "--name",
        "Mirror prod",
        "--description",
        "Staging against prod.",
        "--comparisons",
        r#"{"baseline_instance_id": "prod", "candidate_instance_ids": ["staging", "canary"]}"#,
        "--comparisons",
        r#"[{"baseline_instance_id": "legacy", "candidate_instance_ids": ["next"]}]"#,
        "--termination-maximum-runs",
        "100",
        "--termination-time",
        "2026-12-01T00:00:00Z",
        "--start-time",
        "2026-11-10T09:00:00Z",
    ];
    let (run, requests) = shadow(vec![MockResponse::json(200, shadow_json())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), shadow_json());
    assert_eq!(
        run.stderr(),
        "⏳ Creating shadow...\n✅ Created shadow `mirror`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, SHADOWS);
    assert_eq!(
        body(&requests[0]),
        json!({
            "id": "mirror",
            "name": "Mirror prod",
            "description": "Staging against prod.",
            "comparisons": { "prod": ["staging", "canary"], "legacy": ["next"] },
            "termination_events": { "maximum_runs": 100, "time": "2026-12-01T00:00:00Z" },
            "start_events": { "time": "2026-11-10T09:00:00Z" },
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_a_shadow_test_from_a_file_with_a_new_id() {
    let dir = temp_dir("shadow");
    let file = dir.join("comparisons.json");
    let comparisons =
        json!([{ "baseline_instance_id": "prod", "candidate_instance_ids": ["staging"] }]);
    std::fs::write(&file, comparisons.to_string()).unwrap();
    let comparisons = format!("@{}", file.display());
    let mut created = shadow_json();
    created["id"] = json!("shadow-new");
    let args = [
        "create",
        "--workspace-id",
        "hare",
        "--comparisons",
        &comparisons,
        "--termination-maximum-runs",
        "5",
    ];
    // The ID that `create` makes reads no env var.
    let env = [("FICO_SHADOW_ID", "stale")];
    let (run, requests) = shadow(vec![MockResponse::json(200, created)], &args, &env).await;
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(
        run.stderr().ends_with("✅ Created shadow `shadow-new`.\n"),
        "{}",
        run.stderr()
    );
    let body = body(&requests[0]);
    let id = body["id"].as_str().unwrap();
    assert!(id.starts_with("shadow-"), "{id}");
    assert_eq!(body["name"], id);
    assert_eq!(body["comparisons"], json!({ "prod": ["staging"] }));
    assert_eq!(body["termination_events"], json!({ "maximum_runs": 5 }));
    assert_eq!(body.get("start_events"), None);
    assert_eq!(body.get("description"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_comparison_without_its_baseline_names_where_it_fails() {
    let args = [
        "create",
        "--workspace-id",
        "hare",
        "--comparisons",
        r#"{"baseline_instance_id": "prod", "candidate_instance_ids": ["staging"]}"#,
        "--comparisons",
        r#"[{"candidate_instance_ids": ["hunter2"]}]"#,
        "--termination-maximum-runs",
        "100",
    ];
    let (run, requests) = shadow(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(2));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "❌ Error: `--comparisons` is missing `[1].baseline_instance_id`.\n"
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sdk_checks_the_limits_and_times() {
    let cases: [(&[&str], &str); 3] = [
        (
            &["--termination-maximum-runs", "301"],
            "Invalid argument: `termination_events.maximum_runs` must be between 1 and 300.",
        ),
        (
            &[
                "--termination-maximum-runs",
                "100",
                "--termination-time",
                "tomorrow",
            ],
            "Invalid argument: `termination_events.time` must be an RFC 3339 timestamp, such as \
             `2026-10-01T12:00:00Z`.",
        ),
        (
            &[
                "--termination-maximum-runs",
                "100",
                "--start-time",
                "2026-11-10 09:00",
            ],
            "Invalid argument: `start_events.time` must be an RFC 3339 timestamp, such as \
             `2026-10-01T12:00:00Z`.",
        ),
    ];
    for (options, error) in cases {
        let mut args = vec![
            "create",
            "--workspace-id",
            "hare",
            "--comparisons",
            r#"{"baseline_instance_id": "prod", "candidate_instance_ids": ["staging"]}"#,
        ];
        args.extend(options);
        let (run, requests) = shadow(vec![], &args, &[]).await;
        assert_eq!(run.code(), Some(1), "{options:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "");
        assert_eq!(
            run.stderr(),
            format!("⏳ Creating shadow...\n❌ Error: {error}\n")
        );
        assert!(requests.is_empty());
    }
}

#[test]
fn usage_errors_exit_2() {
    let comparisons = r#"{"baseline_instance_id": "prod", "candidate_instance_ids": ["staging"]}"#;
    let cases: [&[&str]; 3] = [
        &[
            "create",
            "-w",
            "hare",
            "--comparisons",
            comparisons,
            "--termination-maximum-runs",
            "many",
        ],
        &["stop", "-w", "hare", "--shadow-id", "mirror"],
        &[
            "stop",
            "-w",
            "hare",
            "--shadow-id",
            "mirror",
            "--intent",
            "pause",
        ],
    ];
    for args in cases {
        let mut argv = vec!["decision", "platform", "shadow"];
        argv.extend(args);
        let run = Fico::new(&argv).run();
        assert_eq!(run.code(), Some(2), "{args:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "");
        assert!(run.stderr().starts_with("error: "), "{}", run.stderr());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_a_shadow_test_with_yes_only() {
    let args = ["delete", "--workspace-id", "hare", "--shadow-id", "mirror"];
    let (run, requests) = shadow(vec![MockResponse::new(204)], &args, &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());

    let args = [
        "delete",
        "--workspace-id",
        "hare",
        "--shadow-id",
        "mirror",
        "--yes",
    ];
    let (run, requests) = shadow(vec![MockResponse::new(204)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted shadow `mirror`.\n");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].target, SHADOW);
}

#[tokio::test(flavor = "multi_thread")]
async fn gets_a_shadow_test_with_its_runs() {
    let responses = vec![
        MockResponse::json(200, shadow_json()),
        MockResponse::json(200, json!({ "runs": [run_json()] })),
    ];
    let args = ["get", "--workspace-id", "hare", "--shadow-id", "mirror"];
    let (run, requests) = shadow(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "⏳ Getting shadow `mirror`...\n");
    let result = run.json();
    assert_eq!(result["id"], "mirror");
    assert_eq!(result["runs"][0]["id"], "run-1");
    assert_eq!(result["runs"][0]["application_instance_id"], "prod");
    let targets: Vec<_> = requests.iter().map(|r| r.target.as_str()).collect();
    assert_eq!(
        targets,
        [SHADOW.to_owned(), format!("{SHADOW}/runs?pagereturn=true")]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_shadow_tests() {
    let responses = vec![MockResponse::json(200, json!({ "items": [shadow_json()] }))];
    let (run, requests) = shadow(responses, &["list", "--workspace-id", "hare"], &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!([shadow_json()]));
    assert_eq!(run.stderr(), "⏳ Listing shadows...\n");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, format!("{SHADOWS}?pagereturn=true"));
}

#[tokio::test(flavor = "multi_thread")]
async fn gets_the_metadata_of_a_shadow_test() {
    let args = [
        "metadata",
        "--workspace-id",
        "hare",
        "--shadow-id",
        "mirror",
    ];
    let responses = vec![MockResponse::json(200, metadata_json())];
    let (run, requests) = shadow(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), metadata_json());
    assert_eq!(
        run.stderr(),
        "⏳ Getting the metadata of shadow `mirror`...\n"
    );
    assert_eq!(requests[0].target, format!("{SHADOW}/metadata"));
}

#[tokio::test(flavor = "multi_thread")]
async fn starts_a_shadow_test() {
    let args = ["start", "--workspace-id", "hare", "--shadow-id", "mirror"];
    let (run, requests) = shadow(vec![MockResponse::new(204)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Starting shadow `mirror`...\n✅ Started shadow `mirror`.\n"
    );
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].target, format!("{SHADOW}/start"));
}

#[tokio::test(flavor = "multi_thread")]
async fn stops_a_shadow_test_and_waits() {
    let mut canceled = metadata_json();
    canceled["status"] = json!("canceled");
    let responses = vec![MockResponse::new(204), MockResponse::json(200, canceled)];
    let args = [
        "stop",
        "--workspace-id",
        "hare",
        "--shadow-id",
        "mirror",
        "--intent",
        "cancel",
        "--wait",
    ];
    let (run, requests) = shadow(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Stopping shadow `mirror`...\n✅ Stopped shadow `mirror`.\n"
    );
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].target, format!("{SHADOW}/stop"));
    assert_eq!(body(&requests[0]), json!({ "intent": "cancel" }));
    assert_eq!(requests[1].target, format!("{SHADOW}/metadata"));
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_a_shadow_test() {
    let args = [
        "update",
        "--workspace-id",
        "hare",
        "--shadow-id",
        "mirror",
        "--name",
        "Mirror",
    ];
    let responses = vec![MockResponse::json(200, updated_json())];
    let (run, requests) = shadow(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), updated_json());
    assert_eq!(
        run.stderr(),
        "⏳ Updating shadow `mirror`...\n✅ Updated shadow `mirror`.\n"
    );
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].target, SHADOW);
    assert_eq!(body(&requests[0]), json!({ "name": "Mirror" }));

    // An empty change is the SDK's error.
    let args = ["update", "--workspace-id", "hare", "--shadow-id", "mirror"];
    let (run, requests) = shadow(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr()
            .ends_with("❌ Error: Invalid argument: an update needs `name` or `description`.\n"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn names_the_shadow_test_in_its_errors() {
    let args = ["get", "--workspace-id", "hare", "--shadow-id", "mirror"];
    let (run, _) = shadow(vec![MockResponse::new(404)], &args, &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "⏳ Getting shadow `mirror`...\n❌ Error: Shadow `mirror` was not found.\n"
    );

    let args = [
        "create",
        "--workspace-id",
        "hare",
        "--shadow-id",
        "mirror",
        "--comparisons",
        r#"{"baseline_instance_id": "prod", "candidate_instance_ids": ["staging"]}"#,
        "--termination-maximum-runs",
        "100",
    ];
    let (run, _) = shadow(vec![MockResponse::new(409)], &args, &[]).await;
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr()
            .ends_with("❌ Error: Shadow `mirror` already exists.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_env_vars_address_the_shadow_test() {
    let env = [("FICO_WORKSPACE_ID", "hare"), ("FICO_SHADOW_ID", "mirror")];
    for (args, responses) in addressed() {
        let (run, requests) = shadow(responses, &args, &env).await;
        assert_eq!(run.code(), Some(0), "{args:?}: {}", run.stderr());
        assert!(
            requests[0].target.starts_with(SHADOW),
            "{args:?}: {}",
            requests[0].target
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn quiet_drops_every_message() {
    let address = ["--workspace-id", "hare", "--shadow-id", "mirror", "--quiet"];
    let mut commands: Vec<(Vec<&str>, Vec<MockResponse>)> = addressed()
        .into_iter()
        .map(|(mut args, responses)| {
            args.extend(address);
            (args, responses)
        })
        .collect();
    commands.push((
        vec![
            "create",
            "-w",
            "hare",
            "--comparisons",
            r#"{"baseline_instance_id": "prod", "candidate_instance_ids": ["staging"]}"#,
            "--termination-maximum-runs",
            "100",
            "-q",
        ],
        vec![MockResponse::json(200, shadow_json())],
    ));
    commands.push((
        vec!["list", "-w", "hare", "-q"],
        vec![MockResponse::json(200, json!({ "items": [] }))],
    ));
    for (args, responses) in commands {
        let (run, _) = shadow(responses, &args, &[]).await;
        assert_eq!(run.code(), Some(0), "{args:?}: {}", run.stderr());
        assert_eq!(run.stderr(), "", "{args:?}");
        run.json();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_the_result_to_the_output_file() {
    let dir = temp_dir("shadow-output");
    let file = dir.join("mirror.json");
    let path = file.to_str().unwrap();
    let args = [
        "metadata",
        "--workspace-id",
        "hare",
        "--shadow-id",
        "mirror",
        "--output",
        path,
    ];
    let responses = vec![MockResponse::json(200, metadata_json())];
    let (run, _) = shadow(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!(
            "⏳ Getting the metadata of shadow `mirror`...\n✅ Saved the result to `{path}`.\n"
        )
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, metadata_json());
    std::fs::remove_dir_all(dir).unwrap();
}
