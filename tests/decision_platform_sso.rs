//! `fico decision platform sso`, against the mock server: the requests that
//! the SDK sends, `--metadata-file`, the confirmations, stdout, the
//! messages and the exit codes.

mod mock_server;
mod support;

use std::path::PathBuf;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// Runs `fico decision platform sso` with `args`, and `stdin` piped in when
/// given, against a mock server with `responses`, and returns the run and
/// the server.
async fn sso(
    responses: Vec<MockResponse>,
    args: &[&str],
    stdin: Option<&str>,
) -> (Run, MockServer) {
    let server = MockServer::start(responses).await;
    let url = server.url().to_owned();
    let mut argv = vec!["decision", "platform", "sso"];
    argv.extend(args);
    let argv: Vec<String> = argv.into_iter().map(str::to_owned).collect();
    let stdin = stdin.map(str::to_owned);
    let run = tokio::task::spawn_blocking(move || {
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        let fico = Fico::new(&argv).server(&url);
        match &stdin {
            Some(stdin) => fico.stdin(stdin).run(),
            None => fico.run(),
        }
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

/// A metadata document.
const DOCUMENT: &str = "<EntityDescriptor entityID=\"https://idp.example.com\"/>\n";

/// A new `metadata.xml` with [`DOCUMENT`], in a new directory.
fn metadata_file() -> (PathBuf, PathBuf) {
    let dir = temp_dir("sso");
    let file = dir.join("metadata.xml");
    std::fs::write(&file, DOCUMENT).unwrap();
    (dir, file)
}

fn configuration() -> Value {
    json!({
        "allow_non_domain_users": false,
        "enabled": true,
        "metadata_url": "https://idp.example.com/metadata",
        "mapped_domains": ["example.org"],
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_from_the_metadata_file_and_ignores_stdin() {
    let (dir, file) = metadata_file();
    let args = [
        "create",
        "--metadata-file",
        file.to_str().unwrap(),
        "--enabled",
    ];
    let stdin = Some("<Other/>");
    let (run, server) = sso(vec![MockResponse::new(204)], &args, stdin).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Creating the SSO configuration...\n✅ Created the SSO configuration.\n"
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, "/v1/enterprise/sso");
    assert_eq!(
        body(&requests[0]),
        json!({
            "allow_non_domain_users": false,
            "enabled": true,
            "metadata_document": DOCUMENT,
        })
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_from_the_metadata_url_without_a_document() {
    let args = [
        "create",
        "-u",
        "https://idp.example.com/metadata",
        "--allow-non-domain-users",
    ];
    let (run, server) = sso(vec![MockResponse::new(204)], &args, Some(DOCUMENT)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        body(&server.requests()[0]),
        json!({
            "allow_non_domain_users": true,
            "enabled": false,
            "metadata_url": "https://idp.example.com/metadata",
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_metadata_file_sends_nothing() {
    let dir = temp_dir("sso");
    let missing = dir.join("missing.xml");
    let path = missing.to_str().unwrap();
    for command in ["create", "update"] {
        let (run, server) = sso(vec![], &[command, "-f", path], None).await;
        assert_eq!(run.code(), Some(1), "{command}: {}", run.stderr());
        assert_eq!(run.stdout(), "", "{command}");
        let stderr = run.stderr();
        assert!(
            stderr.starts_with(&format!(
                "❌ Error: Could not read `{path}` for `--metadata-file`: "
            )),
            "{command}: {stderr}"
        );
        assert!(server.requests().is_empty(), "{command}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn create_needs_metadata_and_names_an_existing_configuration() {
    let (run, server) = sso(vec![], &["create", "--enabled"], None).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(
        last_line(&run),
        "❌ Error: Invalid argument: set `metadata_url` or `metadata_document`."
    );
    assert!(server.requests().is_empty());

    let conflict = MockResponse::json(409, json!({ "error": "conflict" }));
    let args = [
        "create",
        "--metadata-url",
        "https://idp.example.com/metadata",
    ];
    let (run, _server) = sso(vec![conflict], &args, None).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        last_line(&run),
        "❌ Error: The SSO configuration already exists."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn gets_the_configuration() {
    let (run, server) = sso(
        vec![MockResponse::json(200, configuration())],
        &["get"],
        None,
    )
    .await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), configuration());
    assert_eq!(run.stderr(), "⏳ Getting the SSO configuration...\n");
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, "/v1/enterprise/sso");

    let dir = temp_dir("sso");
    let file = dir.join("sso.json");
    let path = file.to_str().unwrap();
    let args = ["get", "--output", path, "--quiet"];
    let (run, _server) = sso(vec![MockResponse::json(200, configuration())], &args, None).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(run.stderr(), "");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, configuration());
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_the_document_from_the_metadata_file() {
    let (dir, file) = metadata_file();
    let args = ["update", "--metadata-file", file.to_str().unwrap()];
    let responses = vec![
        MockResponse::json(200, configuration()),
        MockResponse::new(204),
    ];
    let (run, server) = sso(responses, &args, None).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Updating the SSO configuration...\n✅ Updated the SSO configuration.\n"
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[1].method, "PUT");
    assert_eq!(requests[1].target, "/v1/enterprise/sso");
    // The document replaces the URL, and every other field keeps its value.
    assert_eq!(
        body(&requests[1]),
        json!({
            "allow_non_domain_users": false,
            "enabled": true,
            "metadata_document": DOCUMENT,
            "mapped_domains": ["example.org"],
        })
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_only_the_fields_given() {
    let args = ["update", "--no-enabled", "--allow-non-domain-users"];
    let responses = vec![
        MockResponse::json(200, configuration()),
        MockResponse::new(204),
    ];
    let (run, server) = sso(responses, &args, None).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let mut updated = configuration();
    updated["enabled"] = json!(false);
    updated["allow_non_domain_users"] = json!(true);
    assert_eq!(body(&server.requests()[1]), updated);
}

#[tokio::test(flavor = "multi_thread")]
async fn update_needs_a_change() {
    let (run, server) = sso(vec![], &["update"], None).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        last_line(&run).starts_with("❌ Error: Invalid argument: nothing to update: "),
        "{}",
        run.stderr()
    );
    assert!(server.requests().is_empty());

    let (run, server) = sso(vec![], &["update", "--enabled", "--no-enabled"], None).await;
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(server.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn confirms_delete_enable_and_disable() {
    let cases = [
        ("delete", "DELETE", "/v1/enterprise/sso", "", "Deleted"),
        (
            "enable",
            "PUT",
            "/v1/enterprise/sso/enable",
            "⏳ Enabling the SSO configuration...\n",
            "Enabled",
        ),
        (
            "disable",
            "PUT",
            "/v1/enterprise/sso/disable",
            "⏳ Disabling the SSO configuration...\n",
            "Disabled",
        ),
    ];
    for (command, method, target, progress, done) in cases {
        let (run, server) = sso(vec![MockResponse::new(204)], &[command], None).await;
        assert_eq!(run.code(), Some(1), "{command}: {}", run.stderr());
        assert_eq!(run.stdout(), "", "{command}");
        assert!(
            run.stderr().contains("Use `--yes` to confirm."),
            "{command}: {}",
            run.stderr()
        );
        assert!(server.requests().is_empty(), "{command}");

        let (run, server) = sso(vec![MockResponse::new(204)], &[command, "-y"], None).await;
        assert_eq!(run.code(), Some(0), "{command}: {}", run.stderr());
        assert_eq!(run.json(), json!({ "ok": true }), "{command}");
        assert_eq!(
            run.stderr(),
            format!("{progress}✅ {done} the SSO configuration.\n"),
            "{command}"
        );
        let requests = server.requests();
        assert_eq!(requests.len(), 1, "{command}");
        assert_eq!(requests[0].method, method, "{command}");
        assert_eq!(requests[0].target, target, "{command}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn says_when_there_is_no_configuration() {
    let not_found = || MockResponse::json(404, json!({ "error": "not found" }));
    for args in [
        &["get"][..],
        &["update", "--enabled"],
        &["delete", "--yes"],
        &["enable", "--yes"],
        &["disable", "--yes"],
    ] {
        let (run, _server) = sso(vec![not_found()], args, None).await;
        assert_eq!(run.code(), Some(1), "{args:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "", "{args:?}");
        assert_eq!(
            last_line(&run),
            "❌ Error: The SSO configuration was not found.",
            "{args:?}"
        );
    }
}
