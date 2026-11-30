//! `fico decision platform ensemble`, through the `fico` binary, against the
//! mock server, with no terminal.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// Runs `fico` with `args` and the env vars `env` against a mock server that
/// answers with `responses`, and returns the run and the requests it got.
async fn fico(
    responses: Vec<MockResponse>,
    args: &[&str],
    env: &[(&str, &str)],
) -> (Run, Vec<RecordedRequest>) {
    let server = MockServer::start(responses)
        .await
        .with_workspaces(&["hare"]);
    let url = server.url().to_owned();
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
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

/// `fico decision platform ensemble <command>`, then `args`.
fn ensemble<'a>(command: &'a str, args: &[&'a str]) -> Vec<&'a str> {
    let mut argv = vec!["decision", "platform", "ensemble", command];
    argv.extend(args);
    argv
}

/// The body of `request`, as JSON.
fn body(request: &RecordedRequest) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

/// An ensemble definition as the platform returns it.
fn definition() -> Value {
    json!({
        "id": "fast-or-cheap",
        "application_id": "hare",
        "name": "Fast or cheap",
        "description": "Picks the cheapest plan.",
        "run_groups": [
            { "id": "fast", "instance_id": "prod", "options": { "duration": "5s" } },
            { "id": "slow", "instance_id": "prod", "repetitions": 2 },
        ],
        "rules": [
            {
                "id": "cost",
                "statistics_path": "$.result.value",
                "objective": "minimize",
                "tolerance": { "value": 0.05, "type": "relative" },
                "index": 0,
            },
            {
                "id": "time",
                "statistics_path": "$.result.duration",
                "objective": "minimize",
                "tolerance": { "value": 1.5, "type": "absolute" },
                "index": 1,
            },
        ],
        "created_at": "2026-10-01T12:00:00Z",
        "updated_at": "2026-10-01T12:00:00Z",
    })
}

const COST: &str = r#"{"id": "cost", "statistics_path": "$.result.value", "objective": "minimize", "tolerance": {"value": 0.05, "type": "relative"}, "index": 0}"#;
const TIME: &str = r#"[{"id": "time", "statistics_path": "$.result.duration", "objective": "minimize", "tolerance": {"value": 1.5, "type": "absolute"}, "index": 1}]"#;

#[tokio::test(flavor = "multi_thread")]
async fn creates_an_ensemble_from_inline_json_and_a_file() {
    let dir = temp_dir("ensemble-create");
    let file = dir.join("groups.json");
    std::fs::write(
        &file,
        r#"[{"id": "slow", "instance_id": "prod", "repetitions": 2}]"#,
    )
    .unwrap();
    let groups = format!("@{}", file.display());
    let mut args = ensemble(
        "create",
        &["--workspace-id", "hare", "--ensemble-id", "fast-or-cheap"],
    );
    args.extend([
        "--run-groups",
        r#"{"id": "fast", "instance_id": "prod", "options": {"duration": "5s"}}"#,
        "--run-groups",
        &groups,
        "--rules",
        COST,
        "--rules",
        TIME,
    ]);
    let (run, requests) = fico(vec![MockResponse::json(200, definition())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), definition());
    assert_eq!(
        run.stderr(),
        "⏳ Creating ensemble...\n✅ Created ensemble `fast-or-cheap`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, "/v1/applications/hare/ensembles");
    let sent = body(&requests[0]);
    assert_eq!(sent["id"], "fast-or-cheap");
    assert_eq!(sent["run_groups"], definition()["run_groups"]);
    assert_eq!(sent["rules"], definition()["rules"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn create_reads_no_env_var_for_the_new_id() {
    let mut args = ensemble("create", &["--workspace-id", "hare"]);
    args.extend([
        "--run-groups",
        r#"{"id": "fast", "instance_id": "prod"}"#,
        "--rules",
        COST,
    ]);
    let env = [("FICO_ENSEMBLE_ID", "stale")];
    let (run, requests) = fico(vec![MockResponse::json(200, definition())], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let id = body(&requests[0])["id"].as_str().unwrap().to_owned();
    assert!(id.starts_with("ensemble-"), "{id}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_group_or_rule_that_does_not_decode_is_a_usage_error() {
    let cases: [(&str, &str, &str); 3] = [
        (
            r#"[{"id": "fast", "instance_id": "prod"}, {"id": "slow"}]"#,
            COST,
            "`--run-groups` is missing `[1].instance_id`.",
        ),
        (
            r#"{"id": "fast", "instance_id": "prod"}"#,
            r#"{"id": "cost", "statistics_path": "$.result.value", "objective": "minimize", "tolerance": {"value": "0.0731", "type": "relative"}, "index": 0}"#,
            "`--rules` has an invalid value at `[0].tolerance.value`.",
        ),
        (
            r#"{"id": "fast", "instance_id": "prod"}"#,
            r#"{"id": "cost", "statistics_path": "$.result.value", "objective": "minimize", "tolerance": {"type": "relative"}, "index": 0}"#,
            "`--rules` is missing `[0].tolerance.value`.",
        ),
    ];
    for (groups, rules, text) in cases {
        let mut args = ensemble("create", &["--workspace-id", "hare"]);
        args.extend(["--run-groups", groups, "--rules", rules]);
        let (run, requests) = fico(vec![], &args, &[]).await;
        assert_eq!(run.code(), Some(2), "{}", run.stderr());
        assert_eq!(run.stdout(), "");
        assert_eq!(run.stderr(), format!("❌ Error: {text}\n"));
        assert!(!run.stderr().contains("0.0731"), "{}", run.stderr());
        assert!(requests.is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_run_groups_is_the_sdk_error() {
    let mut args = ensemble("create", &["--workspace-id", "hare"]);
    args.extend(["--run-groups", "[]", "--rules", COST]);
    let (run, requests) = fico(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Invalid argument: `run_groups` needs at least one run group.\n"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_an_ensemble_with_yes() {
    let env = [
        ("FICO_WORKSPACE_ID", "hare"),
        ("FICO_ENSEMBLE_ID", "fast-or-cheap"),
    ];
    let args = ensemble("delete", &[]);
    let (run, requests) = fico(vec![], &args, &env).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());

    let args = ensemble("delete", &["--yes"]);
    let (run, requests) = fico(vec![MockResponse::new(204)], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted ensemble `fast-or-cheap`.\n");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(
        requests[0].target,
        "/v1/applications/hare/ensembles/fast-or-cheap"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn gets_an_ensemble() {
    let env = [("FICO_ENSEMBLE_ID", "fast-or-cheap")];
    let args = ensemble("get", &["--workspace-id", "hare"]);
    let (run, requests) = fico(vec![MockResponse::json(200, definition())], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), definition());
    assert_eq!(run.stderr(), "⏳ Getting ensemble `fast-or-cheap`...\n");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].target,
        "/v1/applications/hare/ensembles/fast-or-cheap"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_an_ensemble_to_the_output_file_or_quietly() {
    let dir = temp_dir("ensemble-output");
    let file = dir.join("ensemble.json");
    let path = file.to_str().unwrap().to_owned();
    let mut args = ensemble(
        "get",
        &["--workspace-id", "hare", "--ensemble-id", "fast-or-cheap"],
    );
    args.extend(["--output", &path]);
    let (run, _) = fico(vec![MockResponse::json(200, definition())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!("⏳ Getting ensemble `fast-or-cheap`...\n✅ Saved the result to `{path}`.\n")
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, definition());

    let args = ensemble(
        "get",
        &[
            "--workspace-id",
            "hare",
            "--ensemble-id",
            "fast-or-cheap",
            "-q",
        ],
    );
    let (run, _) = fico(vec![MockResponse::json(200, definition())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), definition());
    assert_eq!(run.stderr(), "");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_ensemble_is_named() {
    let args = ensemble("get", &["--workspace-id", "hare", "--ensemble-id", "nope"]);
    let not_found = json!({ "status": "error", "error": "not found" });
    let (run, _) = fico(vec![MockResponse::json(404, not_found)], &args, &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr().lines().last(),
        Some("❌ Error: Ensemble `nope` was not found.")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_the_ensembles() {
    let args = ensemble("list", &["--workspace-id", "hare"]);
    let page = json!({ "items": [definition()] });
    let (run, requests) = fico(vec![MockResponse::json(200, page)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!([definition()]));
    assert_eq!(run.stderr(), "⏳ Listing ensembles...\n");
    assert_eq!(requests[0].method, "GET");
    assert!(
        requests[0]
            .target
            .starts_with("/v1/applications/hare/ensembles?"),
        "{}",
        requests[0].target
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_the_name_of_an_ensemble() {
    let env = [("FICO_ENSEMBLE_ID", "fast-or-cheap")];
    let args = ensemble("update", &["--workspace-id", "hare", "--name", "Fast"]);
    let (run, requests) = fico(vec![MockResponse::json(200, definition())], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), definition());
    assert_eq!(
        run.stderr(),
        "⏳ Updating ensemble `fast-or-cheap`...\n✅ Updated ensemble `fast-or-cheap`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(
        requests[0].target,
        "/v1/applications/hare/ensembles/fast-or-cheap"
    );
    assert_eq!(body(&requests[0]), json!({ "name": "Fast" }));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_update_is_the_sdk_error() {
    let args = ensemble(
        "update",
        &["--workspace-id", "hare", "--ensemble-id", "fast-or-cheap"],
    );
    let (run, requests) = fico(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr()
            .ends_with("❌ Error: Invalid argument: an update needs `name` or `description`.\n"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}
