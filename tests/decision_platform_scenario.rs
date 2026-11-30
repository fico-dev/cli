//! `fico decision platform scenario`, against the mock server: what each
//! command sends, prints and exits with.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// Runs `fico` with `args` and the env vars `env` against a mock server
/// with `responses`, and returns the run and the server.
async fn against(
    responses: Vec<MockResponse>,
    args: &[&str],
    env: &[(&str, &str)],
) -> (Run, MockServer) {
    let server = MockServer::start(responses)
        .await
        .with_workspaces(&["hare"]);
    let url = server.url().to_owned();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let env: Vec<(String, String)> = env
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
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
    (run, server)
}

/// `fico decision platform scenario` and `args`.
fn scenario(args: &[&'static str]) -> Vec<&'static str> {
    let mut argv = vec!["decision", "platform", "scenario"];
    argv.extend(args);
    argv
}

/// The path of the scenario tests of the workspace `hare`.
const BATCH: &str = "/v1/applications/hare/experiments/batch";

/// A scenario that runs the environment `environment` on the input set
/// `input_set`.
fn a_scenario(environment: &str, input_set: &str) -> Value {
    json!({
        "instance_id": environment,
        "scenario_input": {
            "scenario_input_type": "input_set",
            "scenario_input_data": input_set,
        },
    })
}

/// The environment `id` of the workspace `hare`, as the platform sends it.
fn environment(id: &str) -> MockResponse {
    MockResponse::json(
        200,
        json!({
            "id": id,
            "application_id": "hare",
            "version_id": "build-1",
            "name": id,
            "description": "",
            "configuration": {},
            "locked": false,
            "created_at": "2026-11-03T12:00:00Z",
            "updated_at": "2026-11-03T12:00:00Z",
        }),
    )
}

/// The input set `id` of the workspace `hare`, with the inputs `inputs`.
fn input_set(id: &str, inputs: &[&str]) -> MockResponse {
    MockResponse::json(
        200,
        json!({
            "id": id,
            "app_id": "hare",
            "name": id,
            "description": "",
            "input_ids": inputs,
            "inputs": [],
            "created_at": "2026-11-03T12:00:00Z",
            "updated_at": "2026-11-03T12:00:00Z",
        }),
    )
}

/// The metadata of the scenario test `storms`, with `status`.
fn metadata(status: &str) -> Value {
    json!({
        "id": "storms",
        "name": "Storms",
        "app_id": "hare",
        "created_at": "2026-11-03T12:00:00Z",
        "updated_at": "2026-11-03T12:05:00Z",
        "status": status,
        "number_of_requested_runs": 2,
        "number_of_runs": 2,
        "number_of_completed_runs": 2,
    })
}

/// The scenario test `storms`, as the platform sends it, without runs.
fn scenario_test() -> Value {
    json!({
        "id": "storms",
        "name": "Storms",
        "created_at": "2026-11-03T12:00:00Z",
        "updated_at": "2026-11-03T12:05:00Z",
        "status": "completed",
        "input_set_id": "",
        "option_sets": { "scenario-1_0": {} },
    })
}

/// A run of the scenario test `storms`.
fn a_run() -> Value {
    json!({
        "id": "run-1",
        "user_email": "",
        "name": "",
        "description": "",
        "created_at": "2026-11-03T12:01:00Z",
        "application_id": "hare",
        "application_instance_id": "production",
        "application_version_id": "build-1",
        "run_type": {},
        "execution_class": "6c9500mb870s",
        "runtime": "default",
        "status_v2": "succeeded",
        "experiment_id": "storms",
        "scenario_id": "scenario-1",
    })
}

/// The responses of a get of the scenario test `storms`: the test, then
/// its runs.
fn the_test_and_its_runs() -> Vec<MockResponse> {
    vec![
        MockResponse::json(200, scenario_test()),
        MockResponse::json(200, json!({ "runs": [a_run()] })),
    ]
}

/// The JSON body of `request`.
fn body(request: &mock_server::RecordedRequest) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn create_takes_scenarios_inline_from_a_file_and_repeated() {
    let dir = temp_dir("scenarios");
    let file = dir.join("scenarios.json");
    let in_file = json!([{
        "scenario_id": "heatwave",
        "instance_id": "staging",
        "scenario_input": {
            "scenario_input_type": "input_set",
            "scenario_input_data": "heatwaves",
        },
    }]);
    std::fs::write(&file, in_file.to_string()).unwrap();
    let from_file = format!("@{}", file.display());
    let inline = json!({
        "scenario_id": "storm",
        "instance_id": "production",
        "scenario_input": {
            "scenario_input_type": "input_set",
            "scenario_input_data": "storms",
        },
        "configuration": [{ "name": "solve.duration", "values": ["5s", "10s"] }],
    })
    .to_string();
    let responses = vec![
        environment("production"),
        input_set("storms", &["monday"]),
        environment("staging"),
        input_set("heatwaves", &["tuesday"]),
        MockResponse::json(200, json!({ "id": "storms" })),
    ];
    let args = [
        "decision",
        "platform",
        "scenario",
        "create",
        "--workspace-id",
        "hare",
        "--scenario-id",
        "storms",
        "--scenarios",
        &inline,
        "--scenarios",
        &from_file,
        "--repetitions",
        "1",
    ];
    let (run, server) = against(responses, &args, &[]).await;
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "scenario_id": "storms" }));
    assert_eq!(
        run.stderr(),
        "⏳ Creating scenario test...\n✅ Created scenario test `storms`.\n"
    );
    let requests = server.requests();
    let targets: Vec<&str> = requests.iter().map(|r| r.target.as_str()).collect();
    assert_eq!(
        targets,
        [
            "/v1/applications/hare/instances/production",
            "/v1/applications/hare/experiments/inputsets/storms",
            "/v1/applications/hare/instances/staging",
            "/v1/applications/hare/experiments/inputsets/heatwaves",
            BATCH,
        ]
    );
    let created = body(&requests[4]);
    assert_eq!(created["id"], "storms");
    assert_eq!(created["type"], "scenario");
    // The inline scenario's two option values, then the file's scenario,
    // each run twice.
    let runs: Vec<(&str, &str, u64)> = created["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| {
            (
                run["scenario_id"].as_str().unwrap(),
                run["option_set"].as_str().unwrap(),
                run["repetition"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        runs,
        [
            ("storm", "storm_0", 0),
            ("storm", "storm_0", 1),
            ("storm", "storm_1", 0),
            ("storm", "storm_1", 1),
            ("heatwave", "heatwave_0", 0),
            ("heatwave", "heatwave_0", 1),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_waits_until_the_test_finishes() {
    let scenarios = a_scenario("production", "storms").to_string();
    let mut responses = vec![
        environment("production"),
        input_set("storms", &["monday"]),
        MockResponse::json(200, json!({ "id": "storms" })),
        MockResponse::json(200, metadata("started")),
        MockResponse::json(200, metadata("completed")),
    ];
    responses.extend(the_test_and_its_runs());
    let args = scenario(&["create", "-w", "hare", "--wait", "--scenarios"]);
    let mut args = args.clone();
    args.push(&scenarios);
    let (run, server) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let mut expected = scenario_test();
    expected["runs"] = json!([a_run()]);
    assert_eq!(run.json(), expected);
    assert_eq!(
        run.stderr(),
        "⏳ Creating scenario test...\n✅ Created scenario test `storms`.\n⏳ Waiting for \
         scenario test `storms` to finish...\n"
    );
    let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
    assert_eq!(targets[3], format!("{BATCH}/storms/metadata"));
    assert_eq!(targets[4], format!("{BATCH}/storms/metadata"));
    assert_eq!(targets[5], format!("{BATCH}/storms"));
    assert!(targets[6].starts_with(&format!("{BATCH}/storms/runs?")));
}

#[tokio::test(flavor = "multi_thread")]
async fn create_names_the_item_of_a_bad_scenario_without_its_values() {
    let good = json!({
        "instance_id": "production",
        "scenario_input": {
            "scenario_input_type": "input_set",
            "scenario_input_data": "storms",
        },
    })
    .to_string();
    let missing = json!({
        "instance_id": "hunter2",
        "scenario_input": { "scenario_input_type": "input_set" },
    })
    .to_string();
    let wrong = json!({
        "instance_id": "production",
        "scenario_input": {
            "scenario_input_type": "hunter2",
            "scenario_input_data": "storms",
        },
    })
    .to_string();
    for (scenarios, text) in [
        (
            &missing,
            "❌ Error: `--scenarios` is missing `[1].scenario_input.scenario_input_data`.\n",
        ),
        (
            &wrong,
            "❌ Error: `--scenarios` has an invalid value at `[1].scenario_input.scenario_input_type`.\n",
        ),
    ] {
        let mut args: Vec<&str> = scenario(&["create", "-w", "hare", "--scenarios"]);
        args.extend([good.as_str(), "--scenarios", scenarios]);
        let (run, server) = against(vec![], &args, &[]).await;
        assert_eq!(run.code(), Some(2), "{}", run.stderr());
        assert_eq!(run.stdout(), "");
        assert_eq!(run.stderr(), text);
        assert!(server.requests().is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn create_reads_no_env_var_for_the_new_id() {
    let scenarios = a_scenario("production", "storms").to_string();
    let responses = vec![
        environment("production"),
        input_set("storms", &["monday"]),
        MockResponse::json(200, json!({ "id": "scenario-new" })),
    ];
    let mut args = scenario(&["create", "-w", "hare", "--scenarios"]);
    args.push(&scenarios);
    let (run, server) = against(responses, &args, &[("FICO_SCENARIO_ID", "stale")]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let id = body(&server.requests()[2])["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(id.starts_with("scenario-"), "{id}");
}

#[tokio::test(flavor = "multi_thread")]
async fn create_refuses_negative_repetitions() {
    let scenarios = a_scenario("production", "storms").to_string();
    let mut args = scenario(&["create", "-w", "hare", "--repetitions=-1", "--scenarios"]);
    args.push(&scenarios);
    let (run, server) = against(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn get_prints_the_test_with_its_runs() {
    let args = scenario(&["get", "-w", "hare", "--scenario-id", "storms"]);
    let (run, server) = against(the_test_and_its_runs(), &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let mut expected = scenario_test();
    expected["runs"] = json!([a_run()]);
    assert_eq!(run.json(), expected);
    assert_eq!(run.stderr(), "⏳ Getting scenario test `storms`...\n");
    let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
    assert_eq!(targets[0], format!("{BATCH}/storms"));
    assert!(targets[1].starts_with(&format!("{BATCH}/storms/runs?")));
}

#[tokio::test(flavor = "multi_thread")]
async fn get_waits_until_the_test_finishes() {
    let mut responses = vec![MockResponse::json(200, metadata("completed"))];
    responses.extend(the_test_and_its_runs());
    let args = scenario(&["get", "-w", "hare", "--scenario-id", "storms", "--wait"]);
    let (run, server) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["runs"], json!([a_run()]));
    assert_eq!(
        run.stderr(),
        "⏳ Waiting for scenario test `storms` to finish...\n"
    );
    assert_eq!(
        server.requests()[0].target,
        format!("{BATCH}/storms/metadata")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn get_fails_when_the_timeout_runs_out() {
    let responses = (0..3)
        .map(|_| MockResponse::json(200, metadata("started")))
        .collect();
    let args = scenario(&[
        "get",
        "-w",
        "hare",
        "--scenario-id",
        "storms",
        "--timeout",
        "1",
    ]);
    let (run, _server) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("❌ Error: Stopped waiting: "),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_prints_every_scenario_test() {
    let items = json!([metadata("completed"), metadata("started")]);
    let responses = vec![MockResponse::json(200, json!({ "items": items }))];
    let args = scenario(&["list", "-w", "hare"]);
    let (run, server) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), items);
    assert_eq!(run.stderr(), "⏳ Listing scenario tests...\n");
    let target = &server.requests()[0].target;
    assert!(target.starts_with(&format!("{BATCH}?")), "{target}");
    assert!(target.contains("type=scenario"), "{target}");
}

#[tokio::test(flavor = "multi_thread")]
async fn metadata_prints_the_metadata() {
    let responses = vec![MockResponse::json(200, metadata("completed"))];
    let args = scenario(&["metadata", "-w", "hare", "--scenario-id", "storms"]);
    let (run, server) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), metadata("completed"));
    assert_eq!(
        run.stderr(),
        "⏳ Getting the metadata of scenario test `storms`...\n"
    );
    assert_eq!(
        server.requests()[0].target,
        format!("{BATCH}/storms/metadata")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn update_sends_the_change() {
    let information = json!({
        "id": "storms",
        "name": "Storm season",
        "created_at": "2026-11-03T12:00:00Z",
        "updated_at": "2026-11-03T12:10:00Z",
    });
    let responses = vec![MockResponse::json(200, information.clone())];
    let args = scenario(&[
        "update",
        "-w",
        "hare",
        "--scenario-id",
        "storms",
        "--name",
        "Storm season",
    ]);
    let (run, server) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), information);
    assert_eq!(
        run.stderr(),
        "⏳ Updating scenario test `storms`...\n✅ Updated scenario test `storms`.\n"
    );
    let request = &server.requests()[0];
    assert_eq!(request.method, "PATCH");
    assert_eq!(request.target, format!("{BATCH}/storms"));
    assert_eq!(body(request), json!({ "name": "Storm season" }));
}

#[tokio::test(flavor = "multi_thread")]
async fn update_without_a_change_fails() {
    let args = scenario(&["update", "-w", "hare", "--scenario-id", "storms"]);
    let (run, server) = against(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .contains("❌ Error: Invalid argument: nothing to update"),
        "{}",
        run.stderr()
    );
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_without_a_terminal_needs_yes() {
    let args = scenario(&["delete", "-w", "hare", "--scenario-id", "storms"]);
    let (run, server) = against(vec![MockResponse::new(204)], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_yes_deletes() {
    let args = scenario(&["delete", "-w", "hare", "--scenario-id", "storms", "--yes"]);
    let (run, server) = against(vec![MockResponse::new(204)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Deleting scenario test `storms`...\n✅ Deleted scenario test `storms`.\n"
    );
    let request = &server.requests()[0];
    assert_eq!(request.method, "DELETE");
    assert_eq!(request.target, format!("{BATCH}/storms"));
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_waits_until_the_test_is_gone() {
    let responses = vec![
        MockResponse::new(204),
        MockResponse::json(200, scenario_test()),
        MockResponse::json(404, json!({ "status": "error", "error": "not found" })),
    ];
    let args = scenario(&[
        "delete",
        "-w",
        "hare",
        "--scenario-id",
        "storms",
        "--yes",
        "--wait",
    ]);
    let (run, server) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Deleting scenario test `storms` and waiting until its runs are deleted...\n✅ \
         Deleted scenario test `storms`.\n"
    );
    let requests = server.requests();
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[2].method, "GET");
    assert_eq!(requests[2].target, format!("{BATCH}/storms"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_test_is_named() {
    let responses = vec![MockResponse::json(404, json!({ "error": "not found" }))];
    let args = scenario(&["metadata", "-w", "hare", "--scenario-id", "storms"]);
    let (run, _server) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "⏳ Getting the metadata of scenario test `storms`...\n❌ Error: Scenario test `storms` \
         of workspace `hare` was not found.\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn quiet_drops_the_messages() {
    let args = scenario(&["get", "-w", "hare", "--scenario-id", "storms", "--quiet"]);
    let (run, _server) = against(the_test_and_its_runs(), &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    assert_eq!(run.json()["id"], "storms");
}

#[tokio::test(flavor = "multi_thread")]
async fn output_writes_the_result_to_the_file() {
    let dir = temp_dir("scenario-output");
    let file = dir.join("storms.json");
    let path = file.to_str().unwrap();
    let responses = vec![MockResponse::json(200, metadata("completed"))];
    let mut args = scenario(&["metadata", "-w", "hare", "--scenario-id", "storms", "-o"]);
    args.push(path);
    let (run, _server) = against(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with(&format!("✅ Saved the result to `{path}`.\n")),
        "{}",
        run.stderr()
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, metadata("completed"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_address_comes_from_env_vars() {
    let env = [
        ("FICO_WORKSPACE_ID", "hare"),
        ("FICO_SCENARIO_ID", "storms"),
    ];
    let information = json!({
        "id": "storms",
        "name": "Storm season",
        "created_at": "2026-11-03T12:00:00Z",
        "updated_at": "2026-11-03T12:10:00Z",
    });
    let cases: [(&[&'static str], Vec<MockResponse>, &str); 4] = [
        (&["get"], the_test_and_its_runs(), "/storms"),
        (
            &["metadata"],
            vec![MockResponse::json(200, metadata("completed"))],
            "/storms/metadata",
        ),
        (
            &["update", "--name", "Storm season"],
            vec![MockResponse::json(200, information)],
            "/storms",
        ),
        (
            &["delete", "--yes"],
            vec![MockResponse::new(204)],
            "/storms",
        ),
    ];
    for (command, responses, path) in cases {
        let (run, server) = against(responses, &scenario(command), &env).await;
        assert_eq!(run.code(), Some(0), "{command:?}: {}", run.stderr());
        assert_eq!(
            server.requests()[0].target,
            format!("{BATCH}{path}"),
            "{command:?}"
        );
    }
}
