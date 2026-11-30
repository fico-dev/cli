//! `fico decision platform sso domain`, against the mock server: the
//! confirmation, the encoded domain, stdout, the messages and the exit
//! codes.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer};
use serde_json::json;
use support::{Fico, Run, temp_dir};

/// Runs `fico decision platform sso domain` with `args` against a mock
/// server with `responses`, and returns the run and the server.
async fn domain(responses: Vec<MockResponse>, args: &[&str]) -> (Run, MockServer) {
    let server = MockServer::start(responses).await;
    let url = server.url().to_owned();
    let mut argv = vec!["decision", "platform", "sso", "domain"];
    argv.extend(args);
    let argv: Vec<String> = argv.into_iter().map(str::to_owned).collect();
    let run = tokio::task::spawn_blocking(move || {
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        Fico::new(&argv).server(&url).run()
    })
    .await
    .unwrap();
    (run, server)
}

/// The last line of stderr.
fn last_line(run: &Run) -> &str {
    run.stderr().lines().last().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_a_domain_with_yes_only() {
    let args = ["delete", "--domain", "example.com"];
    let (run, server) = domain(vec![MockResponse::new(204)], &args).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
    assert!(server.requests().is_empty());

    let args = ["delete", "--domain", "example.com", "--yes"];
    let (run, server) = domain(vec![MockResponse::new(204)], &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted domain `example.com`.\n");
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].target, "/v1/enterprise/sso/domains/example.com");
}

#[tokio::test(flavor = "multi_thread")]
async fn encodes_the_domain_and_rejects_a_slash() {
    let args = ["delete", "--domain", "a b", "--yes"];
    let (run, server) = domain(vec![MockResponse::new(204)], &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        server.requests()[0].target,
        "/v1/enterprise/sso/domains/a%20b"
    );

    // The SDK rejects a `/`, which the platform would decode into the path.
    let args = ["delete", "--domain", "a/b", "--yes"];
    let (run, server) = domain(vec![MockResponse::new(204)], &args).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        last_line(&run),
        "❌ Error: Invalid argument: `a/b` is not a valid ID: it contains `/` or `\\`."
    );
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn needs_a_domain_and_names_a_missing_one() {
    let (run, server) = domain(vec![], &["delete", "--yes"]).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(server.requests().is_empty());

    let not_found = MockResponse::json(404, json!({ "error": "not found" }));
    let args = ["delete", "--domain", "example.com", "--yes"];
    let (run, _server) = domain(vec![not_found], &args).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        last_line(&run),
        "❌ Error: Domain `example.com` was not found."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_the_result_to_the_output_file_quietly() {
    let dir = temp_dir("sso-domain");
    let file = dir.join("result.json");
    let path = file.to_str().unwrap();
    let args = [
        "delete",
        "--domain",
        "example.com",
        "-y",
        "-q",
        "--output",
        path,
    ];
    let (run, _server) = domain(vec![MockResponse::new(204)], &args).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(run.stderr(), "");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "{\n  \"ok\": true\n}\n"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
