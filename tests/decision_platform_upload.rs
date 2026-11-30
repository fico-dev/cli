//! `fico decision platform upload`, through the `fico` binary, against the
//! mock server: the requests, the result, the messages and the exit code.

mod mock_server;
mod support;

use mock_server::{MockResponse, MockServer};
use serde_json::json;
use support::Fico;

#[tokio::test(flavor = "multi_thread")]
async fn create_prints_the_upload_id_and_url() {
    let upload = json!({
        "upload_id": "upload-1",
        "upload_url": "https://bucket.example.com/uploads/1?X-Amz-Signature=abc",
    });
    let server = MockServer::start(vec![MockResponse::json(200, upload.clone())])
        .await
        .with_workspaces(&["hare"]);
    let url = server.url().to_owned();
    let run = tokio::task::spawn_blocking(move || {
        let args = ["decision", "platform", "upload", "create", "-w", "hare"];
        Fico::new(&args).server(&url).run()
    })
    .await
    .unwrap();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), upload);
    assert_eq!(
        run.stderr(),
        "⏳ Creating upload...\n✅ Created upload `upload-1`.\n"
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, "/v1/applications/hare/runs/uploadurl");
}
