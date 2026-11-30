//! `fico decision platform account`, against the mock server: the requests
//! that the SDK sends, stdout, the messages and the exit codes.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// Runs `fico decision platform account` with `args` and the env vars
/// `env` against a mock server with `responses`, and returns the run and
/// the server.
async fn account(
    responses: Vec<MockResponse>,
    args: &[&str],
    env: &[(&str, &str)],
) -> (Run, MockServer) {
    let server = MockServer::start(responses).await;
    let url = server.url().to_owned();
    let mut argv = vec!["decision", "platform", "account"];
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
    (run, server)
}

/// The JSON body of `request`.
fn body(request: &RecordedRequest) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

/// The last line of stderr.
fn last_line(run: &Run) -> &str {
    run.stderr().lines().last().unwrap_or_default()
}

fn hare() -> Value {
    json!({
        "id": "hare",
        "name": "Hare Logistics",
        "members": [
            { "email": "ana@example.com", "role": "admin", "pending_invite": false },
        ],
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_an_account_without_splitting_admins_at_commas() {
    let args = [
        "create",
        "--name",
        "Hare Logistics",
        "--admins",
        "ana@example.com",
        "--admins",
        "bo@example.com,cy@example.com",
    ];
    let (run, server) = account(vec![MockResponse::json(201, hare())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), hare());
    assert_eq!(
        run.stderr(),
        "⏳ Creating account...\n✅ Created account `hare`.\n"
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, "/v1/organization");
    assert_eq!(
        body(&requests[0]),
        json!({
            "name": "Hare Logistics",
            "admins": ["ana@example.com", "bo@example.com,cy@example.com"],
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn create_needs_admins() {
    let (run, server) = account(vec![], &["create", "--name", "Hare"], &[]).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("--admins <EMAIL>"),
        "{}",
        run.stderr()
    );
    assert!(server.requests().is_empty());

    let args = ["create", "--name", "Hare", "--admins", ""];
    let (run, server) = account(vec![], &args, &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        last_line(&run),
        "❌ Error: Invalid argument: `admins` has a blank email."
    );
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn gets_the_account_of_the_env_var_or_the_flag() {
    let env = [("FICO_ACCOUNT_ID", "hare")];
    let (run, server) = account(vec![MockResponse::json(200, hare())], &["get"], &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), hare());
    assert_eq!(run.stderr(), "⏳ Getting account `hare`...\n");
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, "/v1/organization/hare");

    // The env var beats the flag, with a warning.
    let args = ["get", "--account-id", "other"];
    let (run, server) = account(vec![MockResponse::json(200, hare())], &args, &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(server.requests()[0].target, "/v1/organization/hare");
    assert!(
        run.stderr().starts_with("🚧 Warning: `FICO_ACCOUNT_ID` is set, and its value differs from `--account-id`. This may cause unexpected behavior. The env var takes precedence.\n"),
        "{}",
        run.stderr()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_the_account_to_the_output_file_quietly() {
    let dir = temp_dir("account");
    let file = dir.join("account.json");
    let path = file.to_str().unwrap();
    let args = ["get", "--account-id", "hare", "--output", path];
    let (run, _server) = account(vec![MockResponse::json(200, hare())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!("⏳ Getting account `hare`...\n✅ Saved the result to `{path}`.\n")
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, hare());

    let args = ["get", "--account-id", "hare", "--output", path, "--quiet"];
    let (run, _server) = account(vec![MockResponse::json(200, hare())], &args, &[]).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(run.stderr(), "");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_the_whole_account() {
    let env = [("FICO_ACCOUNT_ID", "hare")];
    let responses = vec![
        MockResponse::json(200, hare()),
        MockResponse::json(200, json!({ "name": "Hare Freight" })),
    ];
    let (run, server) = account(responses, &["update", "--name", "Hare Freight"], &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let mut updated = hare();
    updated["name"] = json!("Hare Freight");
    assert_eq!(run.json(), updated);
    assert_eq!(
        run.stderr(),
        "⏳ Updating account `hare`...\n✅ Updated account `hare`.\n"
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, "/v1/organization/hare");
    assert_eq!(requests[1].method, "PUT");
    assert_eq!(requests[1].target, "/v1/organization/hare");
    // The members go back too.
    assert_eq!(body(&requests[1]), updated);
}

#[tokio::test(flavor = "multi_thread")]
async fn update_needs_a_name() {
    let (run, server) = account(vec![], &["update", "--account-id", "hare"], &[]).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        last_line(&run),
        "❌ Error: Invalid argument: nothing to update: set `name`."
    );
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_an_account_with_yes_only() {
    let env = [("FICO_ACCOUNT_ID", "hare")];
    let (run, server) = account(vec![MockResponse::new(204)], &["delete"], &env).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
    assert!(server.requests().is_empty());

    let (run, server) = account(vec![MockResponse::new(204)], &["delete", "--yes"], &env).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted account `hare`.\n");
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].target, "/v1/organization/hare");
}

#[tokio::test(flavor = "multi_thread")]
async fn names_the_account_that_was_not_found() {
    let not_found = || MockResponse::json(404, json!({ "error": "not found" }));
    for args in [
        &["get", "--account-id", "hare"][..],
        &["update", "--account-id", "hare", "--name", "Hare Freight"],
        &["delete", "--account-id", "hare", "--yes"],
    ] {
        let (run, _server) = account(vec![not_found()], args, &[]).await;
        assert_eq!(run.code(), Some(1), "{args:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "", "{args:?}");
        assert_eq!(
            last_line(&run),
            "❌ Error: Account `hare` was not found.",
            "{args:?}"
        );
    }
}
