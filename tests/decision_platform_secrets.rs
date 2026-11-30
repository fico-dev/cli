//! `fico decision platform secrets`, through the `fico` binary, against the
//! mock server, with no terminal. No secret value is ever printed.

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

/// `fico decision platform secrets <command>`, then `args`.
fn secrets<'a>(command: &'a str, args: &[&'a str]) -> Vec<&'a str> {
    let mut argv = vec!["decision", "platform", "secrets", command];
    argv.extend(args);
    argv
}

/// The body of `request`, as JSON.
fn body(request: &RecordedRequest) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

/// A secrets collection summary as the platform returns it.
fn summary() -> Value {
    json!({
        "id": "keys",
        "application_id": "hare",
        "name": "Keys",
        "description": "Keys of the map service.",
        "created_at": "2026-10-01T12:00:00Z",
        "updated_at": "2026-10-02T08:30:00Z",
    })
}

/// A secrets collection as the platform returns it, with masked values.
fn collection() -> Value {
    let mut collection = summary();
    collection["secrets"] = json!([
        { "type": "env", "location": "MAP_API_KEY", "value": "***************" },
        { "type": "file", "location": "licenses/solver.lic", "value": "***************" },
    ]);
    collection
}

const MAP_KEY: &str = r#"{"type": "env", "location": "MAP_API_KEY", "value": "key-123"}"#;

#[tokio::test(flavor = "multi_thread")]
async fn creates_secrets_from_inline_json_and_a_file() {
    let dir = temp_dir("secrets-create");
    let file = dir.join("secrets.json");
    std::fs::write(
        &file,
        r#"[{"type": "file", "location": "licenses/solver.lic", "value": "license-456"}]"#,
    )
    .unwrap();
    let from_file = format!("@{}", file.display());
    let mut args = secrets(
        "create",
        &["--workspace-id", "hare", "--secrets-id", "keys"],
    );
    args.extend(["--secrets", MAP_KEY, "--secrets", &from_file]);
    let (run, requests) = fico(vec![MockResponse::json(200, summary())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), summary());
    assert_eq!(
        run.stderr(),
        "⏳ Creating secrets...\n✅ Created secrets `keys`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, "/v1/applications/hare/secrets");
    let sent = body(&requests[0]);
    assert_eq!(sent["id"], "keys");
    assert_eq!(
        sent["secrets"],
        json!([
            { "type": "env", "location": "MAP_API_KEY", "value": "key-123" },
            { "type": "file", "location": "licenses/solver.lic", "value": "license-456" },
        ])
    );
    assert!(!run.stdout().contains("key-123"), "{}", run.stdout());
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn create_reads_no_env_var_for_the_new_id() {
    let args = secrets("create", &["--workspace-id", "hare", "--secrets", MAP_KEY]);
    let env = [("FICO_SECRETS_ID", "stale")];
    let (run, requests) = fico(vec![MockResponse::json(200, summary())], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let id = body(&requests[0])["id"].as_str().unwrap().to_owned();
    assert!(id.starts_with("secrets-"), "{id}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secret_that_does_not_decode_never_shows_its_value() {
    let cases = [
        (
            r#"{"type": "env", "location": "K", "value": 12345}"#,
            "`--secrets` has an invalid value at `[0].value`.",
        ),
        (
            r#"[{"type": "env", "location": "K", "value": "v"}, {"type": "env", "value": "12345"}]"#,
            "`--secrets` is missing `[1].location`.",
        ),
        (
            r#"{"type": 12345, "location": "K", "value": "v"}"#,
            "`--secrets` has an invalid value at `[0].type`.",
        ),
        ("[12345]", "`--secrets` has an invalid value at `[0]`."),
    ];
    for (secret, text) in cases {
        for debug in [false, true] {
            let mut args = secrets("create", &["--workspace-id", "hare", "--secrets", secret]);
            if debug {
                args.push("--debug");
            }
            let (run, requests) = fico(vec![], &args, &[]).await;
            assert_eq!(run.code(), Some(2), "{}", run.stderr());
            assert_eq!(run.stdout(), "");
            assert_eq!(run.stderr(), format!("❌ Error: {text}\n"));
            assert!(!run.stderr().contains("12345"), "{}", run.stderr());
            assert!(requests.is_empty());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_secrets_is_the_sdk_error() {
    let args = secrets("create", &["--workspace-id", "hare", "--secrets", "[]"]);
    let (run, requests) = fico(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .ends_with("❌ Error: Invalid argument: `secrets` needs at least one secret.\n"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_secrets_with_yes() {
    let env = [("FICO_WORKSPACE_ID", "hare"), ("FICO_SECRETS_ID", "keys")];
    let (run, requests) = fico(vec![], &secrets("delete", &[]), &env).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());

    let args = secrets("delete", &["-y"]);
    let (run, requests) = fico(vec![MockResponse::new(204)], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted secrets `keys`.\n");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].target, "/v1/applications/hare/secrets/keys");
}

#[tokio::test(flavor = "multi_thread")]
async fn gets_secrets_without_their_values() {
    let env = [("FICO_SECRETS_ID", "keys")];
    let args = secrets("get", &["--workspace-id", "hare"]);
    let (run, requests) = fico(vec![MockResponse::json(200, collection())], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let mut expected = summary();
    expected["secrets"] = json!([
        { "type": "env", "location": "MAP_API_KEY" },
        { "type": "file", "location": "licenses/solver.lic" },
    ]);
    assert_eq!(run.json(), expected);
    assert!(!run.stdout().contains("value"), "{}", run.stdout());
    assert_eq!(run.stderr(), "⏳ Getting secrets `keys`...\n");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, "/v1/applications/hare/secrets/keys");
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_secrets_to_the_output_file_or_quietly() {
    let dir = temp_dir("secrets-output");
    let file = dir.join("keys.json");
    let path = file.to_str().unwrap().to_owned();
    let mut args = secrets("get", &["--workspace-id", "hare", "--secrets-id", "keys"]);
    args.extend(["--output", &path]);
    let (run, _) = fico(vec![MockResponse::json(200, collection())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!("⏳ Getting secrets `keys`...\n✅ Saved the result to `{path}`.\n")
    );
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains("value"), "{saved}");

    let args = secrets("list", &["--workspace-id", "hare", "--quiet"]);
    let page = json!({ "items": [summary()] });
    let (run, _) = fico(vec![MockResponse::json(200, page)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!([summary()]));
    assert_eq!(run.stderr(), "");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_secrets_are_named() {
    let args = secrets("get", &["--workspace-id", "hare", "--secrets-id", "nope"]);
    let not_found = json!({ "status": "error", "error": "not found" });
    let (run, _) = fico(vec![MockResponse::json(404, not_found)], &args, &[]).await;
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr().lines().last(),
        Some("❌ Error: Secrets `nope` was not found.")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_the_secrets() {
    let args = secrets("list", &["--workspace-id", "hare"]);
    let page = json!({ "items": [summary()] });
    let (run, requests) = fico(vec![MockResponse::json(200, page)], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!([summary()]));
    assert_eq!(run.stderr(), "⏳ Listing secrets...\n");
    assert_eq!(requests[0].method, "GET");
    assert!(
        requests[0]
            .target
            .starts_with("/v1/applications/hare/secrets?"),
        "{}",
        requests[0].target
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_the_name_without_secrets() {
    let env = [("FICO_SECRETS_ID", "keys")];
    let args = secrets("update", &["--workspace-id", "hare", "--name", "Map"]);
    let (run, requests) = fico(vec![MockResponse::json(200, summary())], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), summary());
    assert_eq!(
        run.stderr(),
        "⏳ Updating secrets `keys`...\n✅ Updated secrets `keys`.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "PATCH");
    assert_eq!(requests[0].target, "/v1/applications/hare/secrets/keys");
    assert_eq!(body(&requests[0]), json!({ "name": "Map" }));
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_replace_every_secret() {
    let mut args = secrets(
        "update",
        &["--workspace-id", "hare", "--secrets-id", "keys"],
    );
    args.extend(["--secrets", MAP_KEY]);
    let responses = vec![
        MockResponse::json(200, collection()),
        MockResponse::json(200, summary()),
    ];
    let (run, requests) = fico(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), summary());
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[1].method, "PATCH");
    assert_eq!(
        body(&requests[1]),
        json!({
            "operations": [
                { "op": "update", "type": "env", "location": "MAP_API_KEY", "value": "key-123" },
                { "op": "delete", "type": "file", "location": "licenses/solver.lic" },
            ]
        })
    );
    assert!(!run.stdout().contains("key-123"), "{}", run.stdout());
    assert!(!run.stderr().contains("key-123"), "{}", run.stderr());
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_keep_the_secrets_left_out_with_keep_existing() {
    let mut args = secrets(
        "update",
        &["--workspace-id", "hare", "--secrets-id", "keys"],
    );
    args.extend(["--secrets", MAP_KEY, "--keep-existing"]);
    let responses = vec![
        MockResponse::json(200, collection()),
        MockResponse::json(200, summary()),
    ];
    let (run, requests) = fico(responses, &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), summary());
    assert_eq!(requests.len(), 2);
    // No delete of `licenses/solver.lic`, which `--secrets` leaves out.
    assert_eq!(
        body(&requests[1]),
        json!({
            "operations": [
                { "op": "update", "type": "env", "location": "MAP_API_KEY", "value": "key-123" },
            ]
        })
    );

    // Without `--secrets`, there is nothing to keep: a usage error.
    let args = secrets(
        "update",
        &[
            "-w",
            "hare",
            "--secrets-id",
            "keys",
            "--name",
            "Map",
            "--keep-existing",
        ],
    );
    let (run, requests) = fico(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert!(requests.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_list_of_secrets_is_not_an_absent_one() {
    let mut args = secrets(
        "update",
        &["--workspace-id", "hare", "--secrets-id", "keys"],
    );
    args.extend(["--name", "Map", "--secrets", "[]"]);
    let (run, requests) = fico(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr()
            .ends_with("❌ Error: Invalid argument: `secrets` needs at least one secret.\n"),
        "{}",
        run.stderr()
    );
    assert!(requests.is_empty());
}
