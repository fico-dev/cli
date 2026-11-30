//! `fico decision platform switchback`, against the mock server: the
//! requests that the SDK sends, stdout, the messages and the exit codes.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

const SWITCHBACKS: &str = "/v1/applications/hare/experiments/switchback";
const SWITCHBACK: &str = "/v1/applications/hare/experiments/switchback/swap";

/// Runs `fico decision platform switchback` with `args` and the env vars
/// `env`, against a mock server with `responses`, and returns the run and
/// the requests that the server got.
async fn switchback(
    responses: Vec<MockResponse>,
    args: &[&str],
    env: &[(&str, &str)],
) -> (Run, Vec<RecordedRequest>) {
    let server = MockServer::start(responses)
        .await
        .with_workspaces(&["hare"]);
    let mut argv = vec!["decision", "platform", "switchback"];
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

/// The options of a create, with the required ones only.
const REQUIRED: [&str; 11] = [
    "create",
    "--workspace-id",
    "hare",
    "--baseline-environment-id",
    "prod",
    "--candidate-environment-id",
    "staging",
    "--unit-duration-minutes",
    "60",
    "--units",
    "2",
];

/// A switchback test as the platform returns it from a create, with its
/// plan.
fn switchback_json() -> Value {
    json!({
        "id": "swap",
        "name": "Swap hourly",
        "description": "Staging against prod, by the hour.",
        "created_at": "2026-11-03T14:00:00Z",
        "updated_at": "2026-11-03T14:00:00Z",
        "status": "draft",
        "comparison": { "baseline_instance_id": "prod", "candidate_instance_id": "staging" },
        "plan": {
            "start": "2026-11-10T09:00:00Z",
            "units": [
                { "duration_minutes": 60.0, "instance_id": "staging", "index": 0 },
                { "duration_minutes": 60.0, "instance_id": "prod", "index": 1 },
            ],
        },
    })
}

/// The metadata of a started switchback test.
fn metadata_json() -> Value {
    json!({
        "id": "swap",
        "name": "Swap hourly",
        "description": "Staging against prod, by the hour.",
        "app_id": "hare",
        "created_at": "2026-11-03T14:00:00Z",
        "updated_at": "2026-11-03T15:00:00Z",
        "status": "started",
    })
}

/// A run that the switchback test routed, as its runs' page lists it.
fn run_json() -> Value {
    json!({
        "id": "run-1",
        "user_email": "dev@example.com",
        "name": "",
        "description": "",
        "created_at": "2026-11-03T15:05:00Z",
        "application_id": "hare",
        "application_instance_id": "staging",
        "application_version_id": "v1",
        "run_type": { "type": "standard", "definition_id": "", "reference_id": "" },
        "execution_class": "6c9500mb870s",
        "runtime": "default",
        "status": "succeeded",
        "status_v2": "succeeded",
        "experiment_id": "swap",
    })
}

/// What the platform answers to an update: the ID, name, description and
/// timestamps.
fn updated_json() -> Value {
    json!({
        "id": "swap",
        "name": "Swap",
        "description": "Staging against prod, by the hour.",
        "created_at": "2026-11-03T14:00:00Z",
        "updated_at": "2026-11-03T16:00:00Z",
    })
}

/// The commands that address a switchback test, with the options each
/// needs besides the address, and the platform's answers.
fn addressed() -> Vec<(Vec<&'static str>, Vec<MockResponse>)> {
    vec![
        (vec!["delete", "--yes"], vec![MockResponse::new(204)]),
        (
            vec!["get"],
            vec![
                MockResponse::json(200, switchback_json()),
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
            vec!["update", "--name", "Swap"],
            vec![MockResponse::json(200, updated_json())],
        ),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_a_switchback_test() {
    let mut args = REQUIRED.to_vec();
    args.extend([
        "--switchback-id",
        "swap",
        "--name",
        "Swap hourly",
        "--description",
        "Staging against prod, by the hour.",
        "--start",
        "2026-11-10T09:00:00Z",
    ]);
    let responses = vec![MockResponse::json(200, switchback_json())];
    let (run, requests) = switchback(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), switchback_json());
    assert_eq!(
        run.stderr(),
        "⏳ Creating switchback...\n✅ Created switchback `swap`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, SWITCHBACKS);
    assert_eq!(
        body(&requests[0]),
        json!({
            "id": "swap",
            "name": "Swap hourly",
            "description": "Staging against prod, by the hour.",
            "comparison": { "baseline_instance_id": "prod", "candidate_instance_id": "staging" },
            "generate_random_plan": {
                "unit_duration_minutes": 60.0,
                "units": 2,
                "start": "2026-11-10T09:00:00Z",
            },
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_a_switchback_test_with_a_new_id() {
    let mut created = switchback_json();
    created["id"] = json!("switchback-new");
    // The ID that `create` makes reads no env var.
    let env = [("FICO_SWITCHBACK_ID", "stale")];
    let (run, requests) = switchback(vec![MockResponse::json(200, created)], &REQUIRED, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(
        run.stderr()
            .ends_with("✅ Created switchback `switchback-new`.\n"),
        "{}",
        run.stderr()
    );
    let body = body(&requests[0]);
    let id = body["id"].as_str().unwrap();
    assert!(id.starts_with("switchback-"), "{id}");
    assert_eq!(body["name"], id);
    assert_eq!(
        body["generate_random_plan"],
        json!({ "unit_duration_minutes": 60.0, "units": 2 })
    );
    assert_eq!(body.get("description"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sdk_checks_the_limits_and_times() {
    let cases = [
        (
            ("--units", "0"),
            "Invalid argument: `units` must be between 1 and 1000.",
        ),
        (
            ("--unit-duration-minutes", "20000"),
            "Invalid argument: `unit_duration_minutes` must be between 1 and 10080.",
        ),
        (
            ("--start", "tomorrow"),
            "Invalid argument: `start` must be an RFC 3339 timestamp, such as \
             `2026-10-01T12:00:00Z`.",
        ),
    ];
    for ((option, value), error) in cases {
        // The required options, with `option` set to `value`.
        let mut args: Vec<&str> = REQUIRED.to_vec();
        match args.iter().position(|arg| *arg == option) {
            Some(i) => args[i + 1] = value,
            None => args.extend([option, value]),
        }
        let (run, requests) = switchback(vec![], &args, &[]).await;
        assert_eq!(run.code(), Some(1), "{option}: {}", run.stderr());
        assert_eq!(run.stdout(), "");
        assert_eq!(
            run.stderr(),
            format!("⏳ Creating switchback...\n❌ Error: {error}\n")
        );
        assert!(requests.is_empty());
    }
}

#[test]
fn usage_errors_exit_2() {
    let mut many = REQUIRED.to_vec();
    many[10] = "many";
    let cases: [&[&str]; 3] = [
        &many,
        &["stop", "-w", "hare", "--switchback-id", "swap"],
        &[
            "stop",
            "-w",
            "hare",
            "--switchback-id",
            "swap",
            "--intent",
            "pause",
        ],
    ];
    for args in cases {
        let mut argv = vec!["decision", "platform", "switchback"];
        argv.extend(args);
        let run = Fico::new(&argv).run();
        assert_eq!(run.code(), Some(2), "{args:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "");
        assert!(run.stderr().starts_with("error: "), "{}", run.stderr());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_a_switchback_test_with_yes_only() {
    let args = [
        "delete",
        "--workspace-id",
        "hare",
        "--switchback-id",
        "swap",
    ];
    let (run, requests) = switchback(vec![MockResponse::new(204)], &args, &[]).await;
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
        "--switchback-id",
        "swap",
        "--yes",
    ];
    let (run, requests) = switchback(vec![MockResponse::new(204)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted switchback `swap`.\n");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].target, SWITCHBACK);
}

#[tokio::test(flavor = "multi_thread")]
async fn gets_a_switchback_test_with_its_runs() {
    let responses = vec![
        MockResponse::json(200, switchback_json()),
        MockResponse::json(200, json!({ "runs": [run_json()] })),
    ];
    let args = ["get", "--workspace-id", "hare", "--switchback-id", "swap"];
    let (run, requests) = switchback(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "⏳ Getting switchback `swap`...\n");
    let result = run.json();
    assert_eq!(result["plan"]["units"][0]["instance_id"], "staging");
    assert_eq!(result["runs"][0]["id"], "run-1");
    let targets: Vec<_> = requests.iter().map(|r| r.target.as_str()).collect();
    assert_eq!(
        targets,
        [
            SWITCHBACK.to_owned(),
            format!("{SWITCHBACK}/runs?pagereturn=true")
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_switchback_tests() {
    let responses = vec![MockResponse::json(
        200,
        json!({ "items": [switchback_json()] }),
    )];
    let (run, requests) = switchback(responses, &["list", "--workspace-id", "hare"], &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!([switchback_json()]));
    assert_eq!(run.stderr(), "⏳ Listing switchbacks...\n");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, format!("{SWITCHBACKS}?pagereturn=true"));
}

#[tokio::test(flavor = "multi_thread")]
async fn gets_the_metadata_of_a_switchback_test() {
    let args = [
        "metadata",
        "--workspace-id",
        "hare",
        "--switchback-id",
        "swap",
    ];
    let responses = vec![MockResponse::json(200, metadata_json())];
    let (run, requests) = switchback(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), metadata_json());
    assert_eq!(
        run.stderr(),
        "⏳ Getting the metadata of switchback `swap`...\n"
    );
    assert_eq!(requests[0].target, format!("{SWITCHBACK}/metadata"));
}

#[tokio::test(flavor = "multi_thread")]
async fn starts_a_switchback_test() {
    let args = ["start", "--workspace-id", "hare", "--switchback-id", "swap"];
    let (run, requests) = switchback(vec![MockResponse::new(204)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Starting switchback `swap`...\n✅ Started switchback `swap`.\n"
    );
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].target, format!("{SWITCHBACK}/start"));
}

#[tokio::test(flavor = "multi_thread")]
async fn stops_a_switchback_test() {
    let args = [
        "stop",
        "--workspace-id",
        "hare",
        "--switchback-id",
        "swap",
        "--intent",
        "cancel",
    ];
    let (run, requests) = switchback(vec![MockResponse::new(204)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Stopping switchback `swap`...\n✅ Stopped switchback `swap`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].target, format!("{SWITCHBACK}/stop"));
    assert_eq!(body(&requests[0]), json!({ "intent": "cancel" }));
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_a_switchback_test_and_waits() {
    let responses = vec![MockResponse::new(204), MockResponse::new(404)];
    let args = [
        "delete",
        "--workspace-id",
        "hare",
        "--switchback-id",
        "swap",
        "--yes",
        "--wait",
    ];
    let (run, requests) = switchback(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Deleting switchback `swap`...\n✅ Deleted switchback `swap`.\n"
    );
    let calls: Vec<_> = requests
        .iter()
        .map(|r| format!("{} {}", r.method, r.target))
        .collect();
    assert_eq!(
        calls,
        [
            format!("DELETE {SWITCHBACK}"),
            format!("GET {SWITCHBACK}/metadata")
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_a_switchback_test() {
    let args = [
        "update",
        "--workspace-id",
        "hare",
        "--switchback-id",
        "swap",
        "--description",
        "Staging against prod, by the hour.",
    ];
    let responses = vec![MockResponse::json(200, updated_json())];
    let (run, requests) = switchback(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), updated_json());
    assert_eq!(
        run.stderr(),
        "⏳ Updating switchback `swap`...\n✅ Updated switchback `swap`.\n"
    );
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].target, SWITCHBACK);
    assert_eq!(
        body(&requests[0]),
        json!({ "description": "Staging against prod, by the hour." })
    );

    // An empty change is the SDK's error.
    let args = [
        "update",
        "--workspace-id",
        "hare",
        "--switchback-id",
        "swap",
    ];
    let (run, requests) = switchback(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1));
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
async fn names_the_switchback_test_in_its_errors() {
    let args = [
        "stop",
        "-w",
        "hare",
        "--switchback-id",
        "swap",
        "--intent",
        "complete",
    ];
    let (run, _) = switchback(vec![MockResponse::new(404)], &args, &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "⏳ Stopping switchback `swap`...\n❌ Error: Switchback `swap` was not found.\n"
    );

    let mut args = REQUIRED.to_vec();
    args.extend(["--switchback-id", "swap"]);
    let (run, _) = switchback(vec![MockResponse::new(409)], &args, &[]).await;
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr()
            .ends_with("❌ Error: Switchback `swap` already exists.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_env_vars_address_the_switchback_test() {
    let env = [
        ("FICO_WORKSPACE_ID", "hare"),
        ("FICO_SWITCHBACK_ID", "swap"),
    ];
    for (args, responses) in addressed() {
        let (run, requests) = switchback(responses, &args, &env).await;
        assert_eq!(run.code(), Some(0), "{args:?}: {}", run.stderr());
        assert!(
            requests[0].target.starts_with(SWITCHBACK),
            "{args:?}: {}",
            requests[0].target
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn quiet_drops_every_message() {
    let address = [
        "--workspace-id",
        "hare",
        "--switchback-id",
        "swap",
        "--quiet",
    ];
    let mut commands: Vec<(Vec<&str>, Vec<MockResponse>)> = addressed()
        .into_iter()
        .map(|(mut args, responses)| {
            args.extend(address);
            (args, responses)
        })
        .collect();
    let mut create = REQUIRED.to_vec();
    create.push("-q");
    commands.push((create, vec![MockResponse::json(200, switchback_json())]));
    commands.push((
        vec!["list", "-w", "hare", "-q"],
        vec![MockResponse::json(200, json!({ "items": [] }))],
    ));
    for (args, responses) in commands {
        let (run, _) = switchback(responses, &args, &[]).await;
        assert_eq!(run.code(), Some(0), "{args:?}: {}", run.stderr());
        assert_eq!(run.stderr(), "", "{args:?}");
        run.json();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_the_result_to_the_output_file() {
    let dir = temp_dir("switchback-output");
    let file = dir.join("swap.json");
    let path = file.to_str().unwrap();
    let args = [
        "update",
        "--workspace-id",
        "hare",
        "--switchback-id",
        "swap",
        "--name",
        "Swap",
        "--output",
        path,
    ];
    let responses = vec![MockResponse::json(200, updated_json())];
    let (run, _) = switchback(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!(
            "⏳ Updating switchback `swap`...\n✅ Updated switchback `swap`.\n✅ Saved the result \
             to `{path}`.\n"
        )
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, updated_json());
    std::fs::remove_dir_all(dir).unwrap();
}
