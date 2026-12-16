//! `fico decision platform instance`, against the mock server: the
//! requests the SDK sends for each command's options, stdout, the messages
//! and the exit codes.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// The path of the instances of the workspace `hare`.
const INSTANCES: &str = "/v1/applications/hare/instances";

/// The instance `prod` of the workspace `hare`, as the platform returns
/// it, with `configuration`.
fn instance(configuration: Value) -> Value {
    json!({
        "id": "prod",
        "application_id": "hare",
        "version_id": "v1",
        "name": "prod",
        "description": "",
        "configuration": configuration,
        "locked": false,
        "created_at": "2026-11-03T12:00:00Z",
        "updated_at": "2026-11-03T12:00:00Z",
    })
}

/// Runs `fico decision platform instance` with `args` against a mock
/// server with `responses`, and with the env vars `env`. Returns the run
/// and the requests the server got.
async fn instance_command(
    args: &[&str],
    env: &[(&str, &str)],
    responses: Vec<MockResponse>,
) -> (Run, Vec<RecordedRequest>) {
    let server = MockServer::start(responses)
        .await
        .with_workspaces(&["hare"]);
    let url = server.url().to_owned();
    let mut argv = vec!["decision", "platform", "instance"];
    argv.extend(args);
    let argv: Vec<String> = argv.into_iter().map(str::to_owned).collect();
    let env: Vec<(String, String)> = env
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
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
async fn create_sends_the_configuration_of_its_options() {
    let created = instance(json!({ "options": { "a": "b=c", "d": "e", "f": "g" } }));
    let args = [
        "create",
        "--workspace-id",
        "hare",
        "--build-id",
        "v1",
        "--instance-id",
        "prod",
        "--name",
        "Production",
        "--description",
        "Plans the daily routes",
        "-k",
        "a=b=c",
        "-k",
        "d=e,f=g",
        "--execution-class",
        "6c9500mb870s",
        "--content-format",
        "multi-file",
        "--secrets-id",
        "keys",
        "--no-queuing",
        "--priority",
        "2",
    ];
    let (run, requests) =
        instance_command(&args, &[], vec![MockResponse::json(201, created.clone())]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), created);
    assert_eq!(
        run.stderr(),
        "⏳ Creating instance...\n✅ Created instance `prod`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, INSTANCES);
    assert_eq!(
        body(&requests[0]),
        json!({
            "id": "prod",
            "name": "Production",
            "description": "Plans the daily routes",
            "version_id": "v1",
            "configuration": {
                "execution_class": "6c9500mb870s",
                "format": { "input": { "type": "multi-file" } },
                "options": { "a": "b=c", "d": "e", "f": "g" },
                "secrets_collection_id": "keys",
                "queuing": { "priority": 2, "disabled": true },
            },
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_and_update_send_the_integration() {
    let created = instance(json!({ "integration_id": "dbx", "execution_class": "integration" }));
    let args = [
        "create",
        "-w",
        "hare",
        "-b",
        "v1",
        "-e",
        "prod",
        "--integration-id",
        "dbx",
    ];
    let (run, requests) =
        instance_command(&args, &[], vec![MockResponse::json(201, created.clone())]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        body(&requests[0])["configuration"],
        json!({ "integration_id": "dbx", "execution_class": "integration" })
    );

    let stored = instance(json!({ "execution_class": "6c9500mb870s" }));
    let responses = vec![
        MockResponse::json(200, stored),
        MockResponse::json(200, created.clone()),
    ];
    let args = [
        "update",
        "-w",
        "hare",
        "-e",
        "prod",
        "--integration-id",
        "dbx",
    ];
    let (run, requests) = instance_command(&args, &[], responses).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let sent = body(&requests[1]);
    assert_eq!(sent["configuration"]["integration_id"], "dbx");
    assert_eq!(sent["configuration"]["execution_class"], "integration");

    // Another execution class is rejected before any request.
    let args = [
        "create",
        "-w",
        "hare",
        "-b",
        "v1",
        "--integration-id",
        "dbx",
        "--execution-class",
        "6c9500mb870s",
    ];
    let (run, requests) = instance_command(&args, &[], vec![]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr().contains("`integration_id`"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn create_sends_no_configuration_without_its_options() {
    // The ID variables of other nouns are fields here, and the new ID is
    // the command's own: none of them is read.
    let env = [
        ("FICO_WORKSPACE_ID", "hare"),
        ("FICO_INSTANCE_ID", "stale"),
        ("FICO_BUILD_ID", "stale"),
        ("FICO_SECRETS_ID", "stale"),
    ];
    let created = instance(json!({}));
    let args = ["create", "--build-id", "v1"];
    let (run, requests) =
        instance_command(&args, &env, vec![MockResponse::json(201, created)]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(
        run.stderr().ends_with("✅ Created instance `prod`.\n"),
        "{}",
        run.stderr()
    );
    let body = body(&requests[0]);
    assert_eq!(requests[0].target, INSTANCES);
    assert_eq!(body["version_id"], "v1");
    let id = body["id"].as_str().unwrap();
    assert!(id.starts_with("instance-"), "{id}");
    assert_eq!(body["name"], id);
    assert!(body.get("configuration").is_none(), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn create_with_exist_ok_returns_the_existing_instance() {
    let existing = instance(json!({ "execution_class": "6c9500mb870s" }));
    let args = [
        "create",
        "-w",
        "hare",
        "-b",
        "v2",
        "-e",
        "prod",
        "--exist-ok",
        "--priority",
        "1",
    ];
    let (run, requests) =
        instance_command(&args, &[], vec![MockResponse::json(200, existing.clone())]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), existing);
    assert_eq!(
        run.stderr(),
        "⏳ Creating instance...\n✅ Instance `prod` is ready.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, format!("{INSTANCES}/prod"));
}

#[tokio::test(flavor = "multi_thread")]
async fn create_names_the_instance_that_exists() {
    let args = ["create", "-w", "hare", "-b", "v1", "-e", "prod"];
    let conflict = json!({ "error": "conflict" });
    let (run, _requests) =
        instance_command(&args, &[], vec![MockResponse::json(409, conflict)]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Instance `prod` already exists.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_leaves_the_priority_range_to_the_sdk() {
    let args = ["create", "-w", "hare", "-b", "v1", "--priority", "10"];
    let (run, requests) = instance_command(&args, &[], vec![]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(run.stderr().contains("between 1 and 9"), "{}", run.stderr());
    assert!(requests.is_empty(), "{requests:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_needs_yes_without_a_terminal() {
    let args = ["delete", "-w", "hare", "-e", "prod"];
    let (run, requests) = instance_command(&args, &[], vec![]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty(), "{requests:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_yes_deletes_it() {
    let env = [("FICO_WORKSPACE_ID", "hare"), ("FICO_INSTANCE_ID", "prod")];
    let (run, requests) =
        instance_command(&["delete", "--yes"], &env, vec![MockResponse::new(204)]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted instance `prod`.\n");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].target, format!("{INSTANCES}/prod"));
}

#[tokio::test(flavor = "multi_thread")]
async fn exists_exits_1_when_it_does_not() {
    let args = ["exists", "-w", "hare", "-e", "prod"];
    let found = MockResponse::json(200, instance(json!({})));
    let (run, requests) = instance_command(&args, &[], vec![found]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "exists": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Checking whether instance `prod` exists...\n"
    );
    assert_eq!(requests[0].target, format!("{INSTANCES}/prod"));

    let (run, _requests) = instance_command(&args, &[], vec![MockResponse::new(404)]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "exists": false }));
}

#[tokio::test(flavor = "multi_thread")]
async fn get_reads_the_instance_from_its_env_var() {
    let env = [("FICO_WORKSPACE_ID", "hare"), ("FICO_INSTANCE_ID", "prod")];
    let found = instance(json!({ "execution_class": "6c9500mb870s" }));
    let (run, requests) =
        instance_command(&["get"], &env, vec![MockResponse::json(200, found.clone())]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), found);
    assert_eq!(run.stderr(), "⏳ Getting instance `prod`...\n");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, format!("{INSTANCES}/prod"));

    // The env var beats the flag, with a warning.
    let (run, requests) = instance_command(
        &["get", "-e", "dev"],
        &env,
        vec![MockResponse::json(200, found)],
    )
    .await;
    assert_eq!(requests[0].target, format!("{INSTANCES}/prod"));
    assert!(
        run.stderr().starts_with("🚧 Warning: `FICO_INSTANCE_ID` is set, and its value differs from `--instance-id`. This may cause unexpected behavior. The env var takes precedence.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn get_writes_the_output_file_quietly() {
    let dir = temp_dir("instance");
    let file = dir.join("instance.json");
    let path = file.to_str().unwrap();
    let found = instance(json!({}));
    let args = ["get", "-w", "hare", "-e", "prod", "--output", path];
    let (run, _requests) =
        instance_command(&args, &[], vec![MockResponse::json(200, found.clone())]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!("⏳ Getting instance `prod`...\n✅ Saved the result to `{path}`.\n")
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, found);

    let args = ["get", "-w", "hare", "-e", "prod", "-o", path, "--quiet"];
    let (run, _requests) = instance_command(&args, &[], vec![MockResponse::json(200, found)]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn get_names_the_instance_that_was_not_found() {
    let args = ["get", "-w", "hare", "-e", "prod"];
    let missing = json!({ "error": "not found" });
    let (run, _requests) =
        instance_command(&args, &[], vec![MockResponse::json(404, missing)]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        "⏳ Getting instance `prod`...\n❌ Error: Instance `prod` was not found.\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_prints_every_instance() {
    let page = json!({ "items": [instance(json!({})), instance(json!({}))] });
    let (run, requests) = instance_command(
        &["list", "-w", "hare"],
        &[],
        vec![MockResponse::json(200, page.clone())],
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), page["items"]);
    assert_eq!(run.stderr(), "⏳ Listing instances...\n");
    assert_eq!(requests[0].method, "GET");
    assert!(
        requests[0].target.starts_with(INSTANCES),
        "{}",
        requests[0].target
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn update_changes_only_the_fields_it_sets() {
    // The ID variables of what the command sets are not read.
    let env = [
        ("FICO_WORKSPACE_ID", "hare"),
        ("FICO_INSTANCE_ID", "prod"),
        ("FICO_BUILD_ID", "stale"),
        ("FICO_SECRETS_ID", "stale"),
    ];
    let mut stored = instance(json!({
        "execution_class": "6c9500mb870s",
        "options": { "solve.duration": "10s" },
        "secrets_collection_id": "keys",
        "queuing": { "priority": 6, "disabled": true },
    }));
    stored["unmodeled"] = json!("kept");
    let updated = instance(json!({}));
    let responses = vec![
        MockResponse::json(200, stored.clone()),
        MockResponse::json(200, updated.clone()),
    ];
    let (run, requests) = instance_command(&["update", "--priority", "1"], &env, responses).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), updated);
    assert_eq!(
        run.stderr(),
        "⏳ Updating instance `prod`...\n✅ Updated instance `prod`.\n"
    );
    let methods: Vec<(&str, &str)> = requests
        .iter()
        .map(|request| (request.method.as_str(), request.target.as_str()))
        .collect();
    let path = format!("{INSTANCES}/prod");
    assert_eq!(methods, [("GET", path.as_str()), ("PUT", path.as_str())]);
    let mut expected = stored;
    expected["configuration"]["queuing"]["priority"] = json!(1);
    assert_eq!(body(&requests[1]), expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn update_with_locked_also_locks_it() {
    let mut locked = instance(json!({}));
    locked["locked"] = json!(true);
    let responses = vec![
        MockResponse::json(200, instance(json!({}))),
        MockResponse::json(200, instance(json!({}))),
        MockResponse::json(200, locked.clone()),
    ];
    let args = ["update", "-w", "hare", "-e", "prod", "-b", "v2", "--locked"];
    let (run, requests) = instance_command(&args, &[], responses).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), locked);
    let methods: Vec<(&str, &str)> = requests
        .iter()
        .map(|request| (request.method.as_str(), request.target.as_str()))
        .collect();
    let path = format!("{INSTANCES}/prod");
    let lock = format!("{path}/lock");
    assert_eq!(
        methods,
        [
            ("GET", path.as_str()),
            ("PUT", path.as_str()),
            ("PUT", lock.as_str())
        ]
    );
    assert_eq!(body(&requests[1])["version_id"], "v2");
    assert_eq!(body(&requests[2]), json!({ "locked": true }));
}

#[tokio::test(flavor = "multi_thread")]
async fn update_names_the_instance_that_was_not_found() {
    let args = ["update", "-w", "hare", "-e", "prod", "-n", "Production"];
    let missing = json!({ "error": "not found" });
    let (run, _requests) =
        instance_command(&args, &[], vec![MockResponse::json(404, missing)]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Instance `prod` was not found.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_option_values_are_usage_errors() {
    let create = ["create", "-w", "hare", "-b", "v1"];
    for extra in [
        &["--priority", "high"][..],
        &["--content-format", "text"],
        &["--queuing", "--no-queuing"],
        &["--options", "novalue"],
    ] {
        let mut args = create.to_vec();
        args.extend(extra);
        let (run, requests) = instance_command(&args, &[], vec![]).await;
        assert_eq!(run.code(), Some(2), "{extra:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "", "{extra:?}");
        assert!(requests.is_empty(), "{extra:?}: {requests:?}");
    }
    let args = [
        "update",
        "-w",
        "hare",
        "-e",
        "prod",
        "--locked",
        "--no-locked",
    ];
    let (run, _requests) = instance_command(&args, &[], vec![]).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
}
