//! `fico decision platform data`, through the `fico` binary, against a mock
//! bucket: what is uploaded to the presigned URL, the result, the messages
//! and the exit code.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::json;
use support::{Fico, temp_dir};

/// Runs `fico decision platform data upload` to an upload URL on a mock
/// bucket, with `args` and `stdin`, and returns the run and what the
/// bucket got. The platform itself gets no request.
async fn upload(args: &[&str], stdin: Option<&str>) -> (support::Run, Vec<RecordedRequest>) {
    let platform = MockServer::start(vec![]).await;
    let endpoint = platform.url().to_owned();
    let bucket = MockServer::start(vec![MockResponse::new(200)]).await;
    let url = format!("{}/uploads/1?X-Amz-Signature=abc", bucket.url());
    let mut argv = vec![
        "decision",
        "platform",
        "data",
        "upload",
        "--upload-url",
        &url,
    ];
    argv.extend(args);
    let argv: Vec<String> = argv.into_iter().map(str::to_owned).collect();
    let stdin = stdin.map(str::to_owned);
    let run = tokio::task::spawn_blocking(move || {
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        let fico = Fico::new(&argv).server(&endpoint);
        match &stdin {
            Some(stdin) => fico.stdin(stdin).run(),
            None => fico.run(),
        }
    })
    .await
    .unwrap();
    assert!(platform.requests().is_empty());
    (run, bucket.requests())
}

/// Checks that `run` uploaded once to the presigned URL, with no bearer
/// token, and printed `{}`, and returns the body it sent.
fn uploaded(run: &support::Run, requests: &[RecordedRequest]) -> Vec<u8> {
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Uploading data...\n✅ Uploaded the data.\n"
    );
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].target, "/uploads/1?X-Amz-Signature=abc");
    assert_eq!(requests[0].header("authorization"), None);
    requests[0].body.clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn uploads_a_file_as_its_bytes() {
    let dir = temp_dir("data-file");
    let file = dir.join("input.json");
    let text = "{ \"vehicles\":  3 }\n";
    std::fs::write(&file, text).unwrap();
    let (run, requests) = upload(&["--input", file.to_str().unwrap()], None).await;
    assert_eq!(uploaded(&run, &requests), text.as_bytes());
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn uploads_a_directory_as_a_tar_gz() {
    let dir = temp_dir("data-dir");
    std::fs::write(dir.join("orders.csv"), "id\n1\n").unwrap();
    let (run, requests) = upload(&["--input", dir.to_str().unwrap()], None).await;
    // gzip's magic bytes.
    assert!(uploaded(&run, &requests).starts_with(&[0x1f, 0x8b]));
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn uploads_the_json_on_stdin() {
    let (run, requests) = upload(&[], Some(r#"{"vehicles": 3}"#)).await;
    let body: serde_json::Value = serde_json::from_slice(&uploaded(&run, &requests)).unwrap();
    assert_eq!(body, json!({ "vehicles": 3 }));
}

#[tokio::test(flavor = "multi_thread")]
async fn needs_an_input() {
    for stdin in [None, Some(""), Some("  \n")] {
        let (run, requests) = upload(&[], stdin).await;
        assert_eq!(run.code(), Some(1), "{stdin:?}: {}", run.stderr());
        assert_eq!(run.stdout(), "");
        assert_eq!(
            run.stderr(),
            "❌ Error: Input data must be provided with `--input` or stdin.\n"
        );
        assert!(requests.is_empty());
    }
}
