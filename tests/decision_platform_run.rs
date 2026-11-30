//! `fico decision platform run`, through the `fico` binary, against the mock
//! server: the requests each command sends, and its stdout, stderr and exit
//! code.

mod mock_server;
mod support;

use fico_sdk::decision::platform::DEFAULT_CONSOLE_URL;
use flate2::Compression;
use flate2::write::GzEncoder;
use mock_server::{MockResponse, MockServer};
use serde_json::{Value, json};
use support::{Fico, temp_dir};

/// A mock server with `responses`, which answers the check of the
/// workspace `hare` outside them.
async fn mock(responses: Vec<MockResponse>) -> MockServer {
    MockServer::start(responses)
        .await
        .with_workspaces(&["hare"])
}

/// The run `burrow-123` of the workspace `hare`, on the platform.
const RUN: &str = "/v1/applications/hare/runs/burrow-123";

/// Over the 5 MiB that the platform returns inline.
const LARGE: u64 = 6 * 1024 * 1024;

/// A run's information, as `GET …/metadata` returns it: the run
/// `burrow-123` of the workspace `hare`, with `status`, and small JSON
/// input and output.
fn information(status: &str) -> Value {
    json!({
        "id": "burrow-123",
        "user_email": "ana@example.com",
        "name": "Monday",
        "description": "Weekly plan",
        "metadata": {
            "status_v2": status,
            "created_at": "2026-10-07T14:19:02Z",
            "duration": 5021,
            "input_size": 1024,
            "output_size": 2048,
            "error": "",
            "application_id": "hare",
            "application_instance_id": "production",
            "application_version_id": "v1",
            "format": { "input": { "type": "json" }, "output": { "type": "json" } },
        },
    })
}

/// `information` with `output`, as `GET …/runs/burrow-123` returns it.
fn with_output(mut information: Value, output: Value) -> Value {
    information["output"] = output;
    information
}

/// A run as `GET …/runs` lists it.
fn listed(id: &str, status: &str) -> Value {
    json!({
        "id": id,
        "user_email": "ana@example.com",
        "name": "Monday",
        "description": "",
        "created_at": "2026-10-07T14:19:02Z",
        "application_id": "hare",
        "application_instance_id": "production",
        "application_version_id": "v1",
        "run_type": { "type": "standard" },
        "execution_class": "6c9500mb870s",
        "runtime": "default",
        "status_v2": status,
    })
}

/// A `GET …/logs/live` response: `items` as (timestamp, line), the run's
/// `status`, and the `since` of the next request. It asks for the next
/// request right away.
fn live(items: &[(&str, &str)], status: &str, token: Option<&str>) -> MockResponse {
    let items: Vec<Value> = items
        .iter()
        .map(|(timestamp, log)| json!({ "timestamp": timestamp, "log": log }))
        .collect();
    let mut page = json!({
        "items": items,
        "status_v2": status,
        "next_available_in_seconds": 0.01,
    });
    if let Some(token) = token {
        page["next_page_token"] = json!(token);
    }
    MockResponse::json(200, page)
}

/// A tar.gz of `files`, as (path, contents), as the platform stores
/// multi-file content.
fn tar_gz(files: &[(&str, &str)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for (path, contents) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(contents.len() as u64);
        header.set_mode(0o644);
        builder
            .append_data(&mut header, path, contents.as_bytes())
            .unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

/// Runs `fico decision platform run` with `args` against `server`, as
/// `setup` changes it, off the runtime, so that the server keeps answering.
async fn run_with(
    server: &MockServer,
    args: &[&str],
    setup: impl FnOnce(Fico) -> Fico + Send + 'static,
) -> support::Run {
    let mut argv = vec!["decision", "platform", "run"];
    argv.extend(args);
    let argv: Vec<String> = argv.into_iter().map(str::to_owned).collect();
    let url = server.url().to_owned();
    tokio::task::spawn_blocking(move || {
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        setup(Fico::new(&argv).server(&url)).run()
    })
    .await
    .unwrap()
}

/// As [`run_with`], with no setup.
async fn run(server: &MockServer, args: &[&str]) -> support::Run {
    run_with(server, args, |fico| fico).await
}

/// The method and target of each request `server` got, e.g.
/// `GET /v1/applications/hare/runs?pagereturn=true`.
fn sent(server: &MockServer) -> Vec<String> {
    let requests = server.requests();
    requests
        .iter()
        .map(|request| format!("{} {}", request.method, request.target))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn get_drops_the_assets_on_stdout() {
    let output = json!({ "solution": { "cost": 12.5 }, "assets": [{ "name": "map" }] });
    let server = mock(vec![
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, with_output(information("succeeded"), output)),
    ])
    .await;
    let run = run(&server, &["get", "-w", "hare", "-r", "burrow-123"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    assert_eq!(result["id"], "burrow-123");
    assert_eq!(result["output"], json!({ "solution": { "cost": 12.5 } }));
    assert_eq!(
        run.stderr(),
        "⏳ Getting run `burrow-123`...\n\
         💡 Removed assets from the output for a cleaner display. Use `--output` to save the full \
         output.\n"
    );
    assert_eq!(
        sent(&server),
        [format!("GET {RUN}/metadata"), format!("GET {RUN}")]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn get_keeps_empty_assets() {
    let output = json!({ "solution": {}, "assets": [] });
    let server = mock(vec![
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, with_output(information("succeeded"), output.clone())),
    ])
    .await;
    let run = run(&server, &["get", "-w", "hare", "-r", "burrow-123"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["output"], output);
    assert_eq!(run.stderr(), "⏳ Getting run `burrow-123`...\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn get_saves_the_full_result_to_the_output_file() {
    let output = json!({ "solution": {}, "assets": [{ "name": "map" }] });
    let server = mock(vec![
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, with_output(information("succeeded"), output.clone())),
    ])
    .await;
    let dir = temp_dir("run-get-output");
    let file = dir.join("result.json");
    let path = file.to_str().unwrap().to_owned();
    let args = ["get", "-w", "hare", "-r", "burrow-123", "--output", &path];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!("⏳ Getting run `burrow-123`...\n✅ Saved the result to `{path}`.\n")
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["output"], output);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn get_waits_for_the_run_to_finish() {
    let output = json!({ "solution": { "cost": 12.5 } });
    let server = mock(vec![
        MockResponse::json(200, information("running")),
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, with_output(information("succeeded"), output.clone())),
    ])
    .await;
    let run = run(
        &server,
        &["get", "-w", "hare", "-r", "burrow-123", "--wait"],
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["output"], output);
    assert_eq!(
        run.json()["console_url"],
        format!(
            "{}/app/hare/run/burrow-123?view=details",
            DEFAULT_CONSOLE_URL.expect("a default console URL")
        )
    );
    assert_eq!(
        run.stderr(),
        "⏳ Waiting for run `burrow-123` to finish...\n"
    );
    assert_eq!(
        sent(&server),
        [
            format!("GET {RUN}/metadata"),
            format!("GET {RUN}/metadata"),
            format!("GET {RUN}"),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn get_fails_when_the_wait_times_out() {
    let server = mock(vec![
        MockResponse::json(200, information("running")),
        MockResponse::json(200, information("running")),
    ])
    .await;
    let args = [
        "get",
        "-w",
        "hare",
        "-r",
        "burrow-123",
        "--wait",
        "--timeout",
        "1",
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    let last = run.stderr().lines().last().unwrap_or_default();
    assert!(
        last.starts_with("❌ Error: Stopped waiting: no terminal state after "),
        "{}",
        run.stderr()
    );
    assert_eq!(sent(&server).len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn get_warns_about_a_failed_run_and_exits_0() {
    let mut failed = information("failed");
    failed["error_log"] = json!({ "error": "the model crashed" });
    let server = mock(vec![
        MockResponse::json(200, information("failed")),
        MockResponse::json(200, failed),
    ])
    .await;
    let run = run(
        &server,
        &["get", "-w", "hare", "-r", "burrow-123", "--wait"],
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    assert_eq!(result["metadata"]["status_v2"], "failed");
    assert_eq!(result["error_log"]["error"], "the model crashed");
    assert_eq!(
        run.stderr(),
        "⏳ Waiting for run `burrow-123` to finish...\n\
         🚧 Warning: Run `burrow-123` ended with status `failed`.\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn get_unpacks_multi_file_output_into_the_default_directory() {
    let archive = tar_gz(&[("solution.csv", "vehicle,stop\n")]);
    let bucket = mock(vec![MockResponse::new(200).body(archive)]).await;
    let url = format!("{}/output.tar.gz", bucket.url());
    let mut multi_file = information("succeeded");
    multi_file["metadata"]["format"]["output"]["type"] = json!("multi-file");
    let server = mock(vec![
        MockResponse::json(200, multi_file.clone()),
        MockResponse::json(200, with_output(multi_file, json!({ "url": url }))),
        MockResponse::json(200, json!({ "url": url })),
    ])
    .await;
    let dir = temp_dir("run-get-multi-file");
    let cwd = dir.clone();
    let args = ["get", "-w", "hare", "-r", "burrow-123"];
    let run = run_with(&server, &args, move |fico| fico.current_dir(&cwd)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    assert_eq!(result["id"], "burrow-123");
    assert!(result.get("output").is_none(), "{result}");
    assert_eq!(
        run.stderr(),
        "⏳ Getting run `burrow-123`...\n✅ Saved the output to `burrow-123-output`.\n"
    );
    let solution = dir.join("burrow-123-output").join("solution.csv");
    assert_eq!(std::fs::read_to_string(solution).unwrap(), "vehicle,stop\n");
    assert_eq!(
        sent(&server),
        [
            format!("GET {RUN}/metadata"),
            format!("GET {RUN}?format=url"),
            format!("GET {RUN}/output?format=url"),
        ]
    );
    assert_eq!(sent(&bucket), ["GET /output.tar.gz"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn get_returns_large_json_output_inline() {
    let output = json!({ "solution": { "cost": 12.5 } });
    let bucket = mock(vec![MockResponse::json(200, output.clone())]).await;
    let url = format!("{}/output.json", bucket.url());
    let mut large = information("succeeded");
    large["metadata"]["output_size"] = json!(LARGE);
    let server = mock(vec![
        MockResponse::json(200, large.clone()),
        MockResponse::json(200, with_output(large, json!({ "url": url }))),
        MockResponse::json(200, json!({ "url": url })),
    ])
    .await;
    let dir = temp_dir("run-get-large");
    let cwd = dir.clone();
    let args = ["get", "-w", "hare", "-r", "burrow-123"];
    let run = run_with(&server, &args, move |fico| fico.current_dir(&cwd)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["output"], output);
    assert_eq!(run.stderr(), "⏳ Getting run `burrow-123`...\n");
    assert!(!dir.join("burrow-123-output").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn information_prints_the_run_without_its_output() {
    let server = mock(vec![MockResponse::json(200, information("running"))]).await;
    let args = [
        "information",
        "--workspace-id",
        "hare",
        "--run-id",
        "burrow-123",
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    assert_eq!(result["id"], "burrow-123");
    assert_eq!(result["metadata"]["status_v2"], "running");
    assert_eq!(
        run.stderr(),
        "⏳ Getting the information of run `burrow-123`...\n"
    );
    assert_eq!(sent(&server), [format!("GET {RUN}/metadata")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_env_vars_give_the_workspace_and_the_run() {
    let server = mock(vec![MockResponse::json(200, information("running"))]).await;
    let run = run_with(&server, &["information"], |fico| {
        fico.env("FICO_WORKSPACE_ID", "hare")
            .env("FICO_RUN_ID", "burrow-123")
    })
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(sent(&server), [format!("GET {RUN}/metadata")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_run_is_named() {
    let body = json!({ "status": "error", "error": "not found" });
    let server = mock(vec![MockResponse::json(404, body)]).await;
    let run = run(&server, &["get", "-w", "hare", "-r", "burrow-123"]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "⏳ Getting run `burrow-123`...\n\
         ❌ Error: Run `burrow-123` of workspace `hare` was not found.\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn input_prints_json_input() {
    let input = json!({ "stops": ["a", "b"] });
    let server = mock(vec![
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, input.clone()),
    ])
    .await;
    let run = run(&server, &["input", "-w", "hare", "-r", "burrow-123"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), input);
    assert_eq!(
        run.stderr(),
        "⏳ Getting the input of run `burrow-123`...\n"
    );
    assert_eq!(
        sent(&server),
        [format!("GET {RUN}/metadata"), format!("GET {RUN}/input")]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn input_unpacks_multi_file_input_into_the_output_dir() {
    let archive = tar_gz(&[("stops.csv", "a\nb\n")]);
    let bucket = mock(vec![MockResponse::new(200).body(archive)]).await;
    let url = format!("{}/input.tar.gz", bucket.url());
    let mut multi_file = information("succeeded");
    multi_file["metadata"]["format"]["input"]["type"] = json!("multi-file");
    let server = mock(vec![
        MockResponse::json(200, multi_file),
        MockResponse::json(200, json!({ "url": url })),
    ])
    .await;
    let dir = temp_dir("run-input-multi-file");
    let inputs = dir.join("inputs");
    let path = inputs.to_str().unwrap().to_owned();
    let args = [
        "input",
        "-w",
        "hare",
        "-r",
        "burrow-123",
        "--output-dir",
        &path,
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        format!("⏳ Getting the input of run `burrow-123`...\n✅ Saved the input to `{path}`.\n")
    );
    assert_eq!(
        std::fs::read_to_string(inputs.join("stops.csv")).unwrap(),
        "a\nb\n"
    );
    assert_eq!(
        sent(&server),
        [
            format!("GET {RUN}/metadata"),
            format!("GET {RUN}/input?format=url"),
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn list_filters_by_status_up_to_the_limit() {
    let page = json!({
        "runs": [listed("run-3", "succeeded"), listed("run-2", "failed"), listed("run-1", "failed")],
        "next_page_token": "page-2",
    });
    let server = mock(vec![MockResponse::json(200, page)]).await;
    let args = ["list", "-w", "hare", "--status", "failed", "--limit", "1"];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let runs = run.json();
    let ids: Vec<&str> = runs
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["run-2"]);
    assert_eq!(run.stderr(), "⏳ Listing runs...\n");
    // The first page has enough runs: no second request.
    assert_eq!(
        sent(&server),
        ["GET /v1/applications/hare/runs?pagereturn=true"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_prints_the_logs_of_a_finished_run() {
    let logs = json!({ "log": "solved in 1.2s\n" });
    let server = mock(vec![MockResponse::json(200, logs.clone())]).await;
    let run = run(&server, &["logs", "-w", "hare", "-r", "burrow-123"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), logs);
    assert_eq!(run.stderr(), "⏳ Getting the logs of run `burrow-123`...\n");
    assert_eq!(sent(&server), [format!("GET {RUN}/logs")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_waits_for_the_run_to_finish() {
    let logs = json!({ "log": "solved in 1.2s\n" });
    let server = mock(vec![
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, logs.clone()),
    ])
    .await;
    let run = run(
        &server,
        &["logs", "-w", "hare", "-r", "burrow-123", "--wait"],
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), logs);
    assert_eq!(
        run.stderr(),
        "⏳ Waiting for run `burrow-123` to finish...\n"
    );
    assert_eq!(
        sent(&server),
        [format!("GET {RUN}/metadata"), format!("GET {RUN}/logs")]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_of_an_unfinished_run_suggest_waiting_or_tailing() {
    let body = json!({
        "status": "error",
        "error": "The run is not in a final state, try again later",
    });
    let server = mock(vec![MockResponse::json(400, body)]).await;
    let run = run(&server, &["logs", "-w", "hare", "-r", "burrow-123"]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "⏳ Getting the logs of run `burrow-123`...\n\
         ❌ Error: Run `burrow-123` has no logs until it finishes. Use `--wait` to wait for it, \
         or `--tail` to follow its logs.\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_tail_follows_the_logs_then_prints_them() {
    let logs = json!({ "log": "start\n[word] solving [/x]\ndone\n" });
    let server = mock(vec![
        live(
            &[("2026-10-07T14:19:02Z", "start\n")],
            "running",
            Some("2026-10-07T14:19:02Z"),
        ),
        live(
            &[
                ("2026-10-07T14:19:03Z", "[word] solving [/x]\n"),
                ("2026-10-07T14:19:04Z", "done\n"),
            ],
            "succeeded",
            None,
        ),
        MockResponse::json(200, logs.clone()),
    ])
    .await;
    let run = run(
        &server,
        &[
            "logs",
            "-w",
            "hare",
            "-r",
            "burrow-123",
            "--tail",
            "--quiet",
        ],
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), logs);
    // Raw, and even with `--quiet`.
    assert_eq!(
        run.stderr(),
        "[2026-10-07T14:19:02Z] start\n\
         [2026-10-07T14:19:03Z] [word] solving [/x]\n\
         [2026-10-07T14:19:04Z] done\n"
    );
    assert_eq!(
        sent(&server),
        [
            format!("GET {RUN}/logs/live"),
            format!("GET {RUN}/logs/live?since=2026-10-07T14%3A19%3A02Z"),
            format!("GET {RUN}/logs"),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_tail_does_not_suggest_tailing_after_a_400() {
    // A finished run whose logs are over the inline limit also gets a 400.
    let body = json!({ "status": "error", "error": "The logs are too large" });
    let server = mock(vec![
        live(&[("2026-10-07T14:19:02Z", "done\n")], "succeeded", None),
        MockResponse::json(400, body),
    ])
    .await;
    let run = run(
        &server,
        &["logs", "-w", "hare", "-r", "burrow-123", "--tail"],
    )
    .await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: The platform rejected the request: The logs are too large.\n"),
        "{}",
        run.stderr()
    );
    assert!(
        !run.stderr().contains("--tail` to follow"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_tail_stops_at_the_timeout() {
    // The platform asks to wait 2s, which the 1s timeout cuts short: one
    // more request at 1s, then the follow stops.
    let running = json!({ "items": [], "status_v2": "running", "next_available_in_seconds": 2 });
    let server = mock(vec![
        MockResponse::json(200, running.clone()),
        MockResponse::json(200, running),
    ])
    .await;
    let args = [
        "logs",
        "-w",
        "hare",
        "-r",
        "burrow-123",
        "--tail",
        "--timeout",
        "1",
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    let last = run.stderr().lines().last().unwrap_or_default();
    assert!(
        last.starts_with("❌ Error: Stopped waiting: no terminal state after "),
        "{}",
        run.stderr()
    );
    assert_eq!(sent(&server).len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_prints_ok() {
    let server = mock(vec![MockResponse::new(200)]).await;
    let run = run(&server, &["cancel", "-w", "hare", "-r", "burrow-123"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Canceling run `burrow-123`...\n✅ Canceled run `burrow-123`.\n"
    );
    assert_eq!(sent(&server), [format!("PATCH {RUN}/cancel")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_without_a_terminal_needs_yes() {
    let server = mock(Vec::new()).await;
    let run = run(&server, &["delete", "-w", "hare", "-r", "burrow-123"]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
    assert!(sent(&server).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_yes_deletes_the_run() {
    let server = mock(vec![MockResponse::new(204)]).await;
    let run = run(
        &server,
        &["delete", "-w", "hare", "-r", "burrow-123", "--yes"],
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted run `burrow-123`.\n");
    assert_eq!(sent(&server), [format!("DELETE {RUN}")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn quiet_drops_the_messages() {
    let output = json!({ "solution": {}, "assets": [{ "name": "map" }] });
    let server = mock(vec![
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, with_output(information("succeeded"), output)),
        MockResponse::new(200),
    ])
    .await;
    let run_get = run(&server, &["get", "-w", "hare", "-r", "burrow-123", "-q"]).await;
    assert_eq!(run_get.code(), Some(0), "{}", run_get.stderr());
    assert!(run_get.json()["output"].get("assets").is_none());
    assert_eq!(run_get.stderr(), "");
    server.check_again("hare");
    let cancel = run(
        &server,
        &["cancel", "-w", "hare", "-r", "burrow-123", "--quiet"],
    )
    .await;
    assert_eq!(cancel.code(), Some(0), "{}", cancel.stderr());
    assert_eq!(cancel.stderr(), "");
}

#[tokio::test(flavor = "multi_thread")]
async fn create_fails_when_stdin_is_not_json() {
    let server = mock(vec![]).await;
    let run = run_with(&server, &["create", "-w", "hare"], |fico| {
        fico.stdin("not json")
    })
    .await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .starts_with("❌ Error: The input on stdin is not valid JSON: "),
        "{}",
        run.stderr()
    );
    assert!(server.requests().is_empty());
}

/// The runs of the workspace `hare`.
const RUNS: &str = "/v1/applications/hare/runs";

/// `POST …/runs`'s answer: the run `burrow-123` started.
fn created() -> MockResponse {
    MockResponse::json(202, json!({ "run_id": "burrow-123" }))
}

/// `POST …/runs/uploadurl`'s answer: an upload URL on `bucket`.
fn upload_url(bucket: &MockServer) -> MockResponse {
    let url = format!("{}/uploads/1?X-Amz-Signature=abc", bucket.url());
    MockResponse::json(200, json!({ "upload_id": "upload-1", "upload_url": url }))
}

/// The JSON body of the request `index` that `server` got.
fn body(server: &MockServer, index: usize) -> Value {
    serde_json::from_slice(&server.requests()[index].body).unwrap()
}

/// A run that `run create` uploads an input for, with `args`: the bucket
/// that got the upload, and the API's requests, which it checks.
async fn create_uploading(args: &[&str]) -> (MockServer, MockServer, support::Run) {
    let bucket = mock(vec![MockResponse::new(200)]).await;
    let server = mock(vec![upload_url(&bucket), created()]).await;
    let mut argv = vec!["create", "-w", "hare"];
    argv.extend(args);
    let run = run(&server, &argv).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "run_id": "burrow-123" }));
    assert_eq!(
        sent(&server),
        [format!("POST {RUNS}/uploadurl"), format!("POST {RUNS}")]
    );
    assert_eq!(body(&server, 1)["upload_id"], "upload-1");
    assert_eq!(bucket.requests()[0].method, "PUT");
    (bucket, server, run)
}

#[tokio::test(flavor = "multi_thread")]
async fn create_uploads_a_json_file() {
    let dir = temp_dir("create-json");
    let file = dir.join("input.json");
    std::fs::write(&file, r#"{"vehicles": 3}"#).unwrap();
    let (bucket, server, run) = create_uploading(&["--input", file.to_str().unwrap()]).await;
    assert_eq!(bucket.requests()[0].body, br#"{"vehicles": 3}"#);
    let format = &body(&server, 1)["configuration"]["format"];
    assert_eq!(format["input"]["type"], "json");
    assert_eq!(
        run.stderr(),
        "⏳ Creating run...\n✅ Created run `burrow-123`.\n"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn create_uploads_a_tar_gz_file() {
    let dir = temp_dir("create-tar");
    let file = dir.join("input.tar.gz");
    let archive = tar_gz(&[("orders.csv", "id\n1\n")]);
    std::fs::write(&file, &archive).unwrap();
    let (bucket, server, _) = create_uploading(&["--input", file.to_str().unwrap()]).await;
    assert_eq!(bucket.requests()[0].body, archive);
    let format = &body(&server, 1)["configuration"]["format"];
    assert_eq!(format["input"]["type"], "multi-file");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn create_uploads_a_directory_as_a_tar_gz() {
    let dir = temp_dir("create-dir");
    std::fs::write(dir.join("orders.csv"), "id\n1\n").unwrap();
    let args = [
        "--input",
        dir.to_str().unwrap(),
        "--content-format",
        "multi-file",
    ];
    let (bucket, server, _) = create_uploading(&args).await;
    // gzip's magic bytes.
    assert!(bucket.requests()[0].body.starts_with(&[0x1f, 0x8b]));
    let format = &body(&server, 1)["configuration"]["format"];
    assert_eq!(format["input"]["type"], "multi-file");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn create_sends_the_json_on_stdin() {
    let server = mock(vec![created()]).await;
    let run = run_with(&server, &["create", "-w", "hare"], |fico| {
        fico.stdin(r#"{"vehicles": 3}"#)
    })
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "run_id": "burrow-123" }));
    assert_eq!(sent(&server), [format!("POST {RUNS}")]);
    assert_eq!(body(&server, 0)["input"], json!({ "vehicles": 3 }));
}

#[tokio::test(flavor = "multi_thread")]
async fn create_does_not_read_stdin_with_input() {
    let dir = temp_dir("create-stdin");
    let file = dir.join("input.json");
    std::fs::write(&file, r#"{"vehicles": 4}"#).unwrap();
    let bucket = mock(vec![MockResponse::new(200)]).await;
    let server = mock(vec![upload_url(&bucket), created()]).await;
    let args = ["create", "-w", "hare", "--input", file.to_str().unwrap()];
    let run = run_with(&server, &args, |fico| fico.stdin("not json")).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(bucket.requests()[0].body, br#"{"vehicles": 4}"#);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn create_runs_on_a_managed_input() {
    let managed = json!({
        "id": "monday-orders",
        "format": { "input": { "type": "json" }, "output": { "type": "json" } },
    });
    let server = mock(vec![MockResponse::json(200, managed), created()]).await;
    let args = [
        "create",
        "-w",
        "hare",
        "--managed-input-id",
        "monday-orders",
    ];
    let run = run_with(&server, &args, |fico| fico.stdin(r#"{"ignored": true}"#)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        sent(&server),
        [
            "GET /v1/applications/hare/inputs/monday-orders".to_owned(),
            format!("POST {RUNS}"),
        ]
    );
    let sent = body(&server, 1);
    assert_eq!(sent["input_id"], "monday-orders");
    assert!(sent.get("input").is_none(), "{sent}");
}

#[tokio::test(flavor = "multi_thread")]
async fn create_needs_an_input() {
    for stdin in [None, Some(""), Some("  \n")] {
        let server = mock(vec![]).await;
        let run = run_with(
            &server,
            &["create", "-w", "hare"],
            move |fico| match stdin {
                Some(stdin) => fico.stdin(stdin),
                None => fico,
            },
        )
        .await;
        assert_eq!(run.code(), Some(1), "{stdin:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "");
        let last = run.stderr().lines().last().unwrap_or_default();
        // The SDK's check: an empty stdin counts as no input.
        assert_eq!(
            last,
            "❌ Error: Invalid argument: set exactly one of `input`, `input_file`, `input_dir`, \
             `managed_input_id` and `upload_id`."
        );
        assert!(server.requests().is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn create_sends_the_options_and_the_queuing() {
    let cases = [
        (vec!["--queuing"], json!({ "disabled": false })),
        (vec!["--no-queuing"], json!({ "disabled": true })),
        (vec!["--priority", "3"], json!({ "priority": 3 })),
        (vec![], Value::Null),
    ];
    for (flags, queuing) in cases {
        let server = mock(vec![created()]).await;
        let mut args = vec![
            "create",
            "-w",
            "hare",
            "--options",
            "a=b,f=g",
            "-k",
            "c=d=e",
        ];
        args.extend(&flags);
        let run = run_with(&server, &args, |fico| fico.stdin("{}")).await;
        assert_eq!(run.code(), Some(0), "{flags:?}: {}", run.stderr());
        let sent = body(&server, 0);
        // Split at commas, then each at its first `=`.
        assert_eq!(sent["options"], json!({ "a": "b", "c": "d=e", "f": "g" }));
        assert_eq!(sent["configuration"]["queuing"], queuing, "{flags:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn create_rejects_bad_values_as_usage_errors() {
    let server = mock(vec![]).await;
    for args in [
        vec!["create", "-w", "hare", "--content-format", "xml"],
        vec!["create", "-w", "hare", "--priority", "high"],
        vec!["create", "-w", "hare", "--options", "solve.duration"],
        vec!["create", "-w", "hare", "--options", "a=1,solve.duration"],
        vec!["create", "-w", "hare", "--queuing", "--no-queuing"],
    ] {
        let run = run_with(&server, &args, |fico| fico.stdin("{}")).await;
        assert_eq!(run.code(), Some(2), "{args:?}: {}", run.stderr());
    }
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn create_waits_for_the_result() {
    let output = json!({ "solution": { "cost": 12.5 }, "assets": [{ "name": "map" }] });
    let server = mock(vec![
        created(),
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, with_output(information("succeeded"), output)),
    ])
    .await;
    let run = run_with(&server, &["create", "-w", "hare", "--wait"], |fico| {
        fico.stdin("{}")
    })
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    assert_eq!(result["id"], "burrow-123");
    assert_eq!(result["output"], json!({ "solution": { "cost": 12.5 } }));
    assert_eq!(
        run.stderr(),
        "⏳ Creating run...\n\
         ✅ Created run `burrow-123`.\n\
         ⏳ Waiting for run `burrow-123` to finish...\n\
         💡 Removed assets from the output for a cleaner display. Use `--output` to save the full \
         output.\n"
    );
    assert_eq!(
        sent(&server),
        [
            format!("POST {RUNS}"),
            format!("GET {RUN}/metadata"),
            format!("GET {RUN}"),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_saves_the_full_result_to_the_output_file() {
    let output = json!({ "solution": {}, "assets": [{ "name": "map" }] });
    let server = mock(vec![
        created(),
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, with_output(information("succeeded"), output.clone())),
    ])
    .await;
    let dir = temp_dir("create-output");
    let file = dir.join("result.json");
    let args = [
        "create",
        "-w",
        "hare",
        "--wait",
        "--output",
        file.to_str().unwrap(),
    ];
    let run = run_with(&server, &args, |fico| fico.stdin("{}")).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["output"], output);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn create_warns_about_a_failed_run_and_exits_0() {
    let server = mock(vec![
        created(),
        MockResponse::json(200, information("failed")),
        MockResponse::json(200, information("failed")),
    ])
    .await;
    let run = run_with(&server, &["create", "-w", "hare", "--wait"], |fico| {
        fico.stdin("{}")
    })
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["metadata"]["status_v2"], "failed");
    let last = run.stderr().lines().last().unwrap_or_default();
    assert_eq!(
        last,
        "🚧 Warning: Run `burrow-123` ended with status `failed`."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_fails_when_the_wait_times_out() {
    let server = mock(vec![
        created(),
        MockResponse::json(200, information("running")),
        MockResponse::json(200, information("running")),
    ])
    .await;
    let args = ["create", "-w", "hare", "--timeout", "1"];
    let run = run_with(&server, &args, |fico| fico.stdin("{}")).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    let last = run.stderr().lines().last().unwrap_or_default();
    assert!(
        last.starts_with("❌ Error: Stopped waiting: no terminal state after "),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_tails_the_logs_then_prints_the_run_id() {
    let server = mock(vec![
        created(),
        live(
            &[("2026-10-07T14:19:02Z", "[word] solving [/x]\n")],
            "succeeded",
            None,
        ),
    ])
    .await;
    let args = ["create", "-w", "hare", "--tail", "--quiet"];
    let run = run_with(&server, &args, |fico| fico.stdin("{}")).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "run_id": "burrow-123" }));
    // Raw, and even with `--quiet`.
    assert_eq!(run.stderr(), "[2026-10-07T14:19:02Z] [word] solving [/x]\n");
    assert_eq!(
        sent(&server),
        [format!("POST {RUNS}"), format!("GET {RUN}/logs/live")]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_saves_the_logs_then_prints_the_run_id() {
    let server = mock(vec![
        created(),
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, json!({ "log": "solving\ndone\n" })),
    ])
    .await;
    let dir = temp_dir("create-logs");
    let file = dir.join("logs.txt");
    let path = file.to_str().unwrap().to_owned();
    let args = ["create", "-w", "hare", "--logs", &path];
    let run = run_with(&server, &args, |fico| fico.stdin("{}")).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "run_id": "burrow-123" }));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "solving\ndone\n");
    assert_eq!(
        run.stderr(),
        format!(
            "⏳ Creating run...\n\
             ✅ Created run `burrow-123`.\n\
             ⏳ Waiting for run `burrow-123` to finish...\n\
             ✅ Saved the logs to `{path}`.\n"
        )
    );
    assert_eq!(
        sent(&server),
        [
            format!("POST {RUNS}"),
            format!("GET {RUN}/metadata"),
            format!("GET {RUN}/logs"),
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// The requests of a clone of `burrow-123` that gets its input: the
/// metadata, the input, and the new run.
fn clone_script() -> Vec<MockResponse> {
    vec![
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(200, json!({ "vehicles": 3 })),
        MockResponse::json(202, json!({ "run_id": "burrow-456" })),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn clone_reuses_the_original_as_it_is() {
    let server = mock(clone_script()).await;
    let run = run(&server, &["clone", "-w", "hare", "-r", "burrow-123"]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "run_id": "burrow-456" }));
    assert_eq!(
        run.stderr(),
        "⏳ Cloning run `burrow-123`...\n✅ Cloned run `burrow-456` from run `burrow-123`.\n"
    );
    assert_eq!(
        sent(&server),
        [
            format!("GET {RUN}/metadata"),
            format!("GET {RUN}/input"),
            format!("POST {RUNS}?instance_id=production"),
        ]
    );
    let sent = body(&server, 2);
    assert_eq!(sent["tracking"]["cloned_run_id"], "burrow-123");
    assert_eq!(sent["input"], json!({ "vehicles": 3 }));
    assert_eq!(sent["name"], "Monday clone");
    assert_eq!(sent["description"], "Clone of Weekly plan");
}

#[tokio::test(flavor = "multi_thread")]
async fn clone_replaces_what_the_options_give() {
    let server = mock(clone_script()).await;
    let args = [
        "clone",
        "-w",
        "hare",
        "-r",
        "burrow-123",
        "-n",
        "Tuesday",
        "-k",
        "a=b",
        "--priority",
        "3",
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let sent = body(&server, 2);
    assert_eq!(sent["name"], "Tuesday");
    assert_eq!(sent["options"], json!({ "a": "b" }));
    assert_eq!(sent["configuration"]["queuing"]["priority"], 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn create_and_clone_send_the_integration() {
    let server = mock(vec![created()]).await;
    let args = ["create", "-w", "hare", "--integration-id", "dbx"];
    let created_run = run_with(&server, &args, |fico| fico.stdin("{}")).await;
    assert_eq!(created_run.code(), Some(0), "{}", created_run.stderr());
    let sent = body(&server, 0);
    assert_eq!(sent["configuration"]["integration_id"], "dbx");
    assert_eq!(sent["configuration"]["execution_class"], "integration");

    let server = mock(clone_script()).await;
    let args = [
        "clone",
        "-w",
        "hare",
        "-r",
        "burrow-123",
        "--integration-id",
        "dbx",
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let sent = body(&server, 2);
    assert_eq!(sent["configuration"]["integration_id"], "dbx");
    assert_eq!(sent["configuration"]["execution_class"], "integration");
}

#[tokio::test(flavor = "multi_thread")]
async fn clone_uploads_the_input_override() {
    let dir = temp_dir("clone-input");
    let file = dir.join("input.json");
    std::fs::write(&file, r#"{"vehicles": 9}"#).unwrap();
    let bucket = mock(vec![MockResponse::new(200)]).await;
    let server = mock(vec![
        MockResponse::json(200, information("succeeded")),
        upload_url(&bucket),
        MockResponse::json(202, json!({ "run_id": "burrow-456" })),
    ])
    .await;
    let args = ["clone", "-w", "hare", "-r", "burrow-123", "-i"];
    let args = [&args[..], &[file.to_str().unwrap()]].concat();
    let run = run_with(&server, &args, |fico| fico.stdin("not json")).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    // The original's input is never fetched.
    assert_eq!(
        sent(&server),
        [
            format!("GET {RUN}/metadata"),
            format!("POST {RUNS}/uploadurl"),
            format!("POST {RUNS}?instance_id=production"),
        ]
    );
    assert_eq!(bucket.requests()[0].body, br#"{"vehicles": 9}"#);
    assert_eq!(body(&server, 2)["upload_id"], "upload-1");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn clone_reads_stdin_only_without_an_input_option() {
    let server = mock(vec![
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(202, json!({ "run_id": "burrow-456" })),
    ])
    .await;
    let args = ["clone", "-w", "hare", "-r", "burrow-123"];
    let run = run_with(&server, &args, |fico| fico.stdin(r#"{"vehicles": 7}"#)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(body(&server, 1)["input"], json!({ "vehicles": 7 }));

    // An empty stdin counts as none: the original's input is used.
    let server = mock(clone_script()).await;
    let run = run_with(&server, &args, |fico| fico.stdin("")).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(body(&server, 2)["input"], json!({ "vehicles": 3 }));
}

#[tokio::test(flavor = "multi_thread")]
async fn clone_waits_for_the_result() {
    let output = json!({ "solution": { "cost": 12.5 }, "assets": [{ "name": "map" }] });
    let mut script = clone_script();
    script.push(MockResponse::json(200, information("succeeded")));
    script.push(MockResponse::json(
        200,
        with_output(information("succeeded"), output),
    ));
    let server = mock(script).await;
    let args = ["clone", "-w", "hare", "-r", "burrow-123", "--wait"];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    assert_eq!(result["output"], json!({ "solution": { "cost": 12.5 } }));
    assert!(
        run.stderr()
            .contains("⏳ Waiting for run `burrow-456` to finish..."),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn clone_tails_the_logs_then_prints_the_run_id() {
    let mut script = clone_script();
    script.push(live(
        &[("2026-10-07T14:19:02Z", "solving\n")],
        "succeeded",
        None,
    ));
    let server = mock(script).await;
    let args = ["clone", "-w", "hare", "-r", "burrow-123", "--tail", "-q"];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "run_id": "burrow-456" }));
    assert_eq!(run.stderr(), "[2026-10-07T14:19:02Z] solving\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn clone_reads_the_run_from_the_env_var() {
    let server = mock(clone_script()).await;
    let run = run_with(&server, &["clone"], |fico| {
        fico.env("FICO_WORKSPACE_ID", "hare")
            .env("FICO_RUN_ID", "burrow-123")
    })
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(sent(&server)[0], format!("GET {RUN}/metadata"));
}

#[tokio::test(flavor = "multi_thread")]
async fn clone_names_a_missing_run() {
    let body = json!({ "status": "error", "error": "not found" });
    let server = mock(vec![MockResponse::json(404, body)]).await;
    let run = run(&server, &["clone", "-w", "hare", "-r", "burrow-123"]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "⏳ Cloning run `burrow-123`...\n\
         ❌ Error: Run `burrow-123` of workspace `hare` was not found.\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn clone_keeps_the_sdk_error_of_another_missing_resource() {
    let body = json!({ "status": "error", "error": "not found" });
    let server = mock(vec![
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(404, body),
    ])
    .await;
    let args = [
        "clone",
        "-w",
        "hare",
        "-r",
        "burrow-123",
        "-m",
        "typo-input",
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        sent(&server),
        [
            format!("GET {RUN}/metadata"),
            "GET /v1/applications/hare/inputs/typo-input".to_owned(),
        ]
    );
    assert_eq!(
        run.stderr(),
        "⏳ Cloning run `burrow-123`...\n❌ Error: The requested resource was not found.\n"
    );
}

/// `information("succeeded")` for the run `id`, with `duration` and the
/// option `solve.duration` set to `option`.
fn compared(id: &str, duration: u64, option: &str) -> Value {
    let mut run = information("succeeded");
    run["id"] = json!(id);
    run["metadata"]["duration"] = json!(duration);
    run["metadata"]["options"] = json!({ "active_options": { "solve.duration": option } });
    run["metadata"]["metrics"] = json!({ "metrics": { "cost": duration as f64 / 2.0 } });
    run
}

#[tokio::test(flavor = "multi_thread")]
async fn compare_prints_json_and_the_tables() {
    let server = mock(vec![
        MockResponse::json(200, compared("burrow-1", 100, "10s")),
        MockResponse::json(200, compared("burrow-2", 200, "10s")),
    ])
    .await;
    let args = ["compare", "-w", "hare", "-r", "burrow-1", "-r", "burrow-2"];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        sent(&server),
        [
            "GET /v1/applications/hare/runs/burrow-1/metadata",
            "GET /v1/applications/hare/runs/burrow-2/metadata",
        ]
    );
    let comparison = run.json();
    assert_eq!(comparison["run_ids"], json!(["burrow-1", "burrow-2"]));
    assert_eq!(
        comparison["metrics"]["cost"],
        json!({ "has_differences": true, "values": { "burrow-1": 50.0, "burrow-2": 100.0 } })
    );
    assert_eq!(
        comparison["options"]["solve.duration"]["has_differences"],
        false
    );

    let stderr = run.stderr();
    assert!(stderr.starts_with("⏳ Comparing runs...\n─"), "{stderr}");
    let titles: Vec<&str> = stderr
        .lines()
        .filter(|line| ["Information", "Metadata", "Metrics", "Options"].contains(line))
        .collect();
    assert_eq!(titles, ["Information", "Metadata", "Metrics", "Options"]);
    assert!(
        stderr.contains("│ Metric ┆ burrow-1 ┆ burrow-2 │"),
        "{stderr}"
    );
    assert!(stderr.contains("│ cost   ┆ 50"), "{stderr}");
    assert!(stderr.contains("│ solve.duration ┆ 10s "), "{stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn compare_highlights_the_rows_that_differ() {
    let script = || {
        vec![
            MockResponse::json(200, compared("burrow-1", 100, "10s")),
            MockResponse::json(200, compared("burrow-2", 200, "20s")),
        ]
    };
    let args = ["compare", "-w", "hare", "-r", "burrow-1", "-r", "burrow-2"];
    let server = mock(script()).await;
    let colored = run_with(&server, &args, |fico| fico.env("CLICOLOR_FORCE", "1")).await;
    assert_eq!(colored.code(), Some(0), "{}", colored.stderr());
    // Italic yellow cells for the option that differs, in a row of its own.
    let row = colored
        .stderr()
        .lines()
        .find(|line| line.contains("solve.duration"))
        .unwrap()
        .to_owned();
    assert!(row.contains("\u{1b}[3m"), "{row:?}");
    assert!(row.contains("\u{1b}[38;5;11m"), "{row:?}");

    // Without colors, the same text, with no escape codes.
    let server = mock(script()).await;
    let plain = run_with(&server, &args, |fico| fico.env("NO_COLOR", "1")).await;
    assert!(!plain.stderr().contains('\u{1b}'), "{}", plain.stderr());
    assert!(
        plain.stderr().contains("│ solve.duration ┆ 10s"),
        "{}",
        plain.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn compare_quiet_prints_no_table() {
    let server = mock(vec![
        MockResponse::json(200, compared("burrow-1", 100, "10s")),
        MockResponse::json(200, compared("burrow-2", 200, "10s")),
    ])
    .await;
    let args = [
        "compare", "-w", "hare", "-r", "burrow-1", "-r", "burrow-2", "-q",
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    assert_eq!(run.json()["run_ids"], json!(["burrow-1", "burrow-2"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn compare_takes_run_ids_separated_by_commas() {
    let server = mock(vec![
        MockResponse::json(200, compared("burrow-1", 100, "10s")),
        MockResponse::json(200, compared("burrow-2", 200, "10s")),
        MockResponse::json(200, compared("burrow-3", 300, "10s")),
    ])
    .await;
    let args = [
        "compare",
        "-w",
        "hare",
        "-r",
        "burrow-1,burrow-2",
        "-r",
        "burrow-3",
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json()["run_ids"],
        json!(["burrow-1", "burrow-2", "burrow-3"])
    );
    assert_eq!(server.requests().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn compare_rejects_a_run_given_twice() {
    let server = mock(vec![]).await;
    let args = ["compare", "-w", "hare", "-r", "burrow-1", "-r", "burrow-1"];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(run.stderr().contains("more than once"), "{}", run.stderr());
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn compare_names_the_missing_run() {
    let body = json!({ "status": "error", "error": "not found" });
    let server = mock(vec![
        MockResponse::json(200, compared("burrow-1", 100, "10s")),
        MockResponse::json(404, body),
    ])
    .await;
    let args = ["compare", "-w", "hare", "-r", "burrow-1", "-r", "burrow-2"];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    let last = run.stderr().lines().last().unwrap_or_default();
    assert_eq!(
        last,
        "❌ Error: Run `burrow-2` of workspace `hare` was not found."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn compare_does_not_read_the_run_from_the_env_var() {
    let server = mock(vec![]).await;
    let run = run_with(&server, &["compare", "-w", "hare"], |fico| {
        fico.env("FICO_RUN_ID", "burrow-1")
    })
    .await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert!(server.requests().is_empty());
}

/// A track run of the workspace `hare` that uploads each part to `bucket`:
/// the API's answers for `uploads` uploads and the new run.
async fn track_uploading(args: &[&str], uploads: usize) -> (MockServer, MockServer, support::Run) {
    let bucket = mock(vec![MockResponse::new(200); uploads]).await;
    let mut script: Vec<MockResponse> = (0..uploads).map(|_| upload_url(&bucket)).collect();
    script.push(MockResponse::json(202, json!({ "run_id": "burrow-789" })));
    let server = mock(script).await;
    let mut argv = vec!["track", "-w", "hare"];
    argv.extend(args);
    let run = run(&server, &argv).await;
    (bucket, server, run)
}

#[tokio::test(flavor = "multi_thread")]
async fn track_uploads_json_files() {
    let dir = temp_dir("track-files");
    let input = dir.join("input.json");
    let output = dir.join("output.json");
    std::fs::write(&input, r#"{"vehicles": 3}"#).unwrap();
    std::fs::write(&output, r#"{"solution": 3}"#).unwrap();
    let args = [
        "--status",
        "succeeded",
        "--input",
        input.to_str().unwrap(),
        "--run-output",
        output.to_str().unwrap(),
    ];
    let (bucket, server, run) = track_uploading(&args, 2).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "run_id": "burrow-789" }));
    assert_eq!(
        run.stderr(),
        "⏳ Tracking run...\n✅ Tracked run `burrow-789`.\n"
    );
    let bodies: Vec<Vec<u8>> = bucket.requests().into_iter().map(|r| r.body).collect();
    assert_eq!(
        bodies,
        [
            br#"{"vehicles": 3}"#.to_vec(),
            br#"{"solution": 3}"#.to_vec()
        ]
    );
    let sent = body(&server, 2);
    assert_eq!(sent["configuration"]["run_type"]["type"], "external");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn track_uploads_directories_as_tar_gz() {
    let dir = temp_dir("track-dirs");
    let input = dir.join("inputs");
    let output = dir.join("outputs");
    std::fs::create_dir_all(&input).unwrap();
    std::fs::create_dir_all(&output).unwrap();
    std::fs::write(input.join("orders.csv"), "id\n1\n").unwrap();
    std::fs::write(output.join("routes.csv"), "id\n1\n").unwrap();
    let args = [
        "--status",
        "succeeded",
        "--input",
        input.to_str().unwrap(),
        "--run-output",
        output.to_str().unwrap(),
    ];
    let (bucket, server, run) = track_uploading(&args, 2).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    for request in bucket.requests() {
        assert!(request.body.starts_with(&[0x1f, 0x8b]));
    }
    let format = &body(&server, 2)["configuration"]["format"];
    assert_eq!(format["input"]["type"], "multi-file");
    assert_eq!(format["output"]["type"], "multi-file");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn track_reads_the_input_from_stdin() {
    let bucket = mock(vec![MockResponse::new(200); 2]).await;
    let server = mock(vec![
        upload_url(&bucket),
        upload_url(&bucket),
        MockResponse::json(202, json!({ "run_id": "burrow-789" })),
    ])
    .await;
    let dir = temp_dir("track-stdin");
    let output = dir.join("output.json");
    std::fs::write(&output, r#"{"solution": 3}"#).unwrap();
    let args = [
        "track",
        "-w",
        "hare",
        "--status",
        "succeeded",
        "--run-output",
        output.to_str().unwrap(),
    ];
    let run = run_with(&server, &args, |fico| fico.stdin(r#"{"vehicles": 5}"#)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    // The CLI parsed the JSON, and the SDK sends it compact.
    assert_eq!(bucket.requests()[0].body, br#"{"vehicles":5}"#);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn track_sends_metrics_assets_logs_and_the_error() {
    let dir = temp_dir("track-extras");
    let metrics = dir.join("metrics.json");
    let logs = dir.join("logs.txt");
    std::fs::write(&metrics, r#"{"cost": 12.5}"#).unwrap();
    std::fs::write(&logs, "solving\nfailed\n").unwrap();
    let metrics_arg = format!("@{}", metrics.display());
    let args = [
        "--status",
        "failed",
        "--error",
        "out of memory",
        "--duration",
        "5021",
        "--logs",
        logs.to_str().unwrap(),
        "--metrics",
        &metrics_arg,
        "--assets",
        r#"[{"name": "map"}]"#,
        "--name",
        "Imported",
    ];
    // Piped stdin gives the input; the logs, metrics and assets follow it.
    let bucket = mock(vec![MockResponse::new(200); 4]).await;
    let mut script: Vec<MockResponse> = (0..4).map(|_| upload_url(&bucket)).collect();
    script.push(MockResponse::json(202, json!({ "run_id": "burrow-789" })));
    let server = mock(script).await;
    let mut argv = vec!["track", "-w", "hare"];
    argv.extend(args);
    let run = run_with(&server, &argv, |fico| fico.stdin("{}")).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "run_id": "burrow-789" }));
    let bodies: Vec<Vec<u8>> = bucket.requests().into_iter().map(|r| r.body).collect();
    assert_eq!(bodies[1], b"solving\nfailed\n");
    assert_eq!(
        serde_json::from_slice::<Value>(&bodies[2]).unwrap(),
        json!({ "cost": 12.5 })
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&bodies[3]).unwrap(),
        json!({ "assets": [{ "name": "map" }] })
    );
    let sent = body(&server, 4);
    assert_eq!(sent["name"], "Imported");
    assert_eq!(sent["result"]["error_message"], "out of memory");
    assert_eq!(sent["result"]["execution_duration"], 5021);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn track_never_echoes_json_values_in_errors() {
    let server = mock(vec![]).await;
    for option in ["--metrics", "--assets"] {
        let args = [
            "track",
            "-w",
            "hare",
            "--status",
            "succeeded",
            option,
            r#"{"secret": oops"#,
        ];
        let run = run_with(&server, &args, |fico| fico.stdin("{}")).await;
        assert_eq!(run.code(), Some(2), "{option}: {}", run.stderr());
        assert!(!run.stderr().contains("oops"), "{}", run.stderr());
        assert!(run.stderr().contains(option), "{}", run.stderr());
    }
    // Valid JSON of the wrong shape names the option and the place.
    let args = [
        "track",
        "-w",
        "hare",
        "--status",
        "succeeded",
        "--metrics",
        r#"["secret-value"]"#,
    ];
    let run = run_with(&server, &args, |fico| fico.stdin("{}")).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert!(!run.stderr().contains("secret-value"), "{}", run.stderr());
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_waits_until_the_run_is_gone() {
    let server = mock(vec![
        MockResponse::new(204),
        MockResponse::json(200, information("succeeded")),
        MockResponse::json(404, json!({ "status": "error" })),
    ])
    .await;
    let args = [
        "delete",
        "-w",
        "hare",
        "-r",
        "burrow-123",
        "--yes",
        "--wait",
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.stderr(),
        "⏳ Deleting run `burrow-123`...\n✅ Deleted run `burrow-123`.\n"
    );
    assert_eq!(
        sent(&server),
        [
            format!("DELETE {RUN}"),
            format!("GET {RUN}/metadata"),
            format!("GET {RUN}/metadata"),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_sends_the_time_range_and_the_includes() {
    let server = mock(vec![MockResponse::json(200, json!({ "runs": [] }))]).await;
    let args = [
        "list",
        "-w",
        "hare",
        "--start-time",
        "2026-10-01T00:00:00Z",
        "--end-time",
        "2026-11-01T00:00:00Z",
        "--include-experiment-runs",
        "--include-shadow-runs",
        "--include-ensemble-runs",
    ];
    let run = run(&server, &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let target = sent(&server).remove(0);
    for part in [
        "start=2026-10-01T00%3A00%3A00Z",
        "end=2026-11-01T00%3A00%3A00Z",
        "include_exp_runs=true",
        "include_shad_runs=true",
        "include_ens_runs=true",
    ] {
        assert!(target.contains(part), "{part} in {target}");
    }
}
