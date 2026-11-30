//! In-house mock HTTP/1.1 server for integration tests.
//!
//! Serves scripted responses in order, one per request, and records every
//! request it receives. Each connection handles a single request and is then
//! closed. [`MockServer::with_workspaces`] answers the workspace check of
//! the workspace-scoped commands outside the script.
#![allow(dead_code, reason = "each test crate uses a subset")]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// A request received by the mock server.
#[derive(Debug, Clone)]
pub struct RecordedRequest {
    pub method: String,
    /// Path and query, e.g. `/v1/apps?limit=5`.
    pub target: String,
    /// Header names are lowercase.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl RecordedRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// A scripted response.
#[derive(Debug, Clone)]
pub struct MockResponse {
    status: u16,
    body: Vec<u8>,
}

impl MockResponse {
    pub fn new(status: u16) -> Self {
        MockResponse {
            status,
            body: Vec::new(),
        }
    }

    pub fn json(status: u16, body: serde_json::Value) -> Self {
        MockResponse {
            status,
            body: body.to_string().into_bytes(),
        }
    }

    /// Answers with `body`, e.g. the bytes of a tar.gz download.
    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }
}

#[derive(Default)]
struct State {
    responses: VecDeque<MockResponse>,
    requests: Vec<RecordedRequest>,
    /// The workspaces whose first `GET /v1/applications/<id>` gets a 200
    /// outside the script, unrecorded.
    workspaces: Vec<String>,
}

pub struct MockServer {
    url: String,
    state: Arc<Mutex<State>>,
}

impl MockServer {
    /// Starts a server that answers requests with `responses`, in order.
    /// Requests beyond the script get a `500`.
    pub async fn start(responses: Vec<MockResponse>) -> MockServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State {
            responses: responses.into(),
            ..State::default()
        }));
        let server_state = Arc::clone(&state);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(handle(stream, Arc::clone(&server_state)));
            }
        });
        MockServer { url, state }
    }

    /// Base URL of the server, e.g. `http://127.0.0.1:54321`.
    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.state.lock().unwrap().requests.clone()
    }

    /// Answers the first `GET /v1/applications/<id>` for each of
    /// `workspaces` with a 200, outside the script and unrecorded: the
    /// workspace check that every workspace-scoped command makes first, so that a test scripts only the command's own requests. Later
    /// GETs of the workspace, such as a delete's polling, follow the script.
    pub fn with_workspaces(self, workspaces: &[&str]) -> MockServer {
        self.state.lock().unwrap().workspaces = workspaces.iter().map(|w| w.to_string()).collect();
        self
    }

    /// Answers one more workspace check of `workspace`, as
    /// [`MockServer::with_workspaces`] does, for a test that runs a second
    /// command against the same server.
    pub fn check_again(&self, workspace: &str) {
        self.state
            .lock()
            .unwrap()
            .workspaces
            .push(workspace.to_owned());
    }
}

async fn handle(stream: TcpStream, state: Arc<Mutex<State>>) {
    let mut stream = BufReader::new(stream);
    let Some((mut request, length)) = read_head(&mut stream).await else {
        return;
    };
    let mut body = vec![0; length];
    if stream.read_exact(&mut body).await.is_err() {
        return;
    }
    request.body = body;
    let response = {
        let mut state = state.lock().unwrap();
        let checked = match request.target.strip_prefix("/v1/applications/") {
            Some(id) if request.method == "GET" => {
                let position = state.workspaces.iter().position(|w| w == id);
                position.map(|i| state.workspaces.remove(i)).is_some()
            }
            _ => false,
        };
        match checked {
            true => Some(MockResponse::json(
                200,
                serde_json::json!({ "id": "checked" }),
            )),
            false => {
                state.requests.push(request);
                state.responses.pop_front()
            }
        }
    };
    let response = response.unwrap_or_else(|| MockResponse::new(500));
    let head = format!(
        "HTTP/1.1 {} Mock\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n",
        response.status,
        response.body.len()
    );
    let stream = stream.get_mut();
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(&response.body).await;
    let _ = stream.shutdown().await;
}

/// Reads the request line and headers, and returns the request without its
/// body, and the body's length.
async fn read_head(stream: &mut BufReader<TcpStream>) -> Option<(RecordedRequest, usize)> {
    let mut line = String::new();
    stream.read_line(&mut line).await.ok()?;
    let mut request_line = line.split_whitespace();
    let method = request_line.next()?.to_owned();
    let target = request_line.next()?.to_owned();

    let mut headers = Vec::new();
    loop {
        line.clear();
        stream.read_line(&mut line).await.ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
    }

    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0);
    let request = RecordedRequest {
        method,
        target,
        headers,
        body: Vec::new(),
    };
    Some((request, length))
}
