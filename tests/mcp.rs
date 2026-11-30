//! `fico mcp serve`, through the `fico` binary: the MCP protocol over stdio
//! and HTTP, the tools it advertises, and the profile that every call acts
//! with.

mod mock_server;
mod support;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use mock_server::{MockResponse, MockServer};
use serde_json::{Value, json};
use support::{API_KEY, Fico, Session, temp_dir};

/// An endpoint for the tests that make no request to the platform.
const NOWHERE: &str = "http://127.0.0.1:9";

/// The MCP version the tests speak.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// Sends the request `method` with `params` as `id`, and returns its
/// response, checking that the line it read is a JSON-RPC message.
fn request(session: &mut Session, id: u64, method: &str, params: Value) -> Value {
    let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    session.write_line(&message.to_string());
    let line = session.read_line().expect("the server answers");
    let response: Value = serde_json::from_str(&line)
        .unwrap_or_else(|e| panic!("stdout has a line that is not JSON ({e}): {line}"));
    assert_eq!(response["jsonrpc"], "2.0", "{line}");
    assert_eq!(response["id"], id, "{line}");
    response
}

/// Starts the session as a client does: `initialize`, then
/// `notifications/initialized`.
fn initialize(session: &mut Session) {
    let params = json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": { "name": "fico-cli-tests", "version": "0" },
    });
    let response = request(session, 1, "initialize", params);
    assert_eq!(
        response["result"]["serverInfo"]["name"], "fico",
        "{response}"
    );
    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    session.write_line(&initialized.to_string());
}

/// The tools that `tools/list` lists.
fn tools(session: &mut Session) -> Vec<Value> {
    let response = request(session, 2, "tools/list", json!({}));
    response["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("no tools: {response}"))
        .clone()
}

/// The names of `tools`.
fn names(tools: &[Value]) -> Vec<&str> {
    tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect()
}

/// The `tools/call` request of `decision_platform_workspace_get` for the
/// workspace `hare`, as `id`.
fn get_hare(id: u64) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {
            "name": "decision_platform_workspace_get",
            "arguments": { "workspace_id": "hare" },
        },
    })
}

/// The workspace `hare`, as the platform returns it.
fn hare() -> Value {
    json!({ "id": "hare", "name": "Hare", "locked": false })
}

#[test]
fn serves_only_the_protocol_on_stdout() {
    let mut session = Fico::new(&["mcp", "serve"]).server(NOWHERE).spawn();
    initialize(&mut session);
    assert!(!tools(&mut session).is_empty());
    let run = session.close();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(run.stderr(), "⏳ Serving MCP over stdio...\n");
}

#[test]
fn closing_stdin_before_a_session_exits_0() {
    let run = Fico::new(&["mcp", "serve", "--quiet"])
        .server(NOWHERE)
        .stdin("")
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(run.stderr(), "");
}

#[test]
fn the_mode_chooses_the_tools() {
    let list = |mode: &str| {
        let mut session = Fico::new(&["mcp", "serve", "--mode", mode])
            .server(NOWHERE)
            .spawn();
        initialize(&mut session);
        let tools = tools(&mut session);
        let names: Vec<String> = names(&tools).into_iter().map(str::to_owned).collect();
        assert_eq!(session.close().code(), Some(0));
        names
    };
    let granular = list("granular");
    assert!(
        granular
            .iter()
            .any(|name| name == "decision_platform_run_get")
    );
    let default = list("default");
    assert!(
        !default
            .iter()
            .any(|name| name == "decision_platform_run_get")
    );
    assert!(default.iter().any(|name| name == "fico_operation_search"));
    let minimal = list("minimal");
    assert!(
        minimal
            .iter()
            .all(|name| name.starts_with("fico_operation_"))
    );
    assert!(minimal.len() < default.len() && default.len() < granular.len());
}

#[test]
fn read_only_advertises_no_write_tool() {
    let list = |extra: &[&str]| {
        let mut args = vec!["mcp", "serve", "--mode", "granular"];
        args.extend(extra);
        let mut session = Fico::new(&args).server(NOWHERE).spawn();
        initialize(&mut session);
        tools(&mut session)
    };
    let read_only = |tool: &Value| tool["annotations"]["readOnlyHint"] == true;
    assert!(!list(&[]).iter().all(read_only));
    let tools = list(&["--read-only"]);
    assert!(!tools.is_empty());
    for tool in &tools {
        assert!(read_only(tool), "{tool}");
    }
}

#[test]
fn admin_adds_the_account_operations() {
    let list = |extra: &[&str]| {
        let mut args = vec!["mcp", "serve", "--mode", "granular"];
        args.extend(extra);
        let mut session = Fico::new(&args).server(NOWHERE).spawn();
        initialize(&mut session);
        let tools = tools(&mut session);
        names(&tools)
            .into_iter()
            .any(|name| name == "decision_platform_account_get")
    };
    assert!(!list(&[]));
    assert!(list(&["--admin"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_call_reaches_the_platform_with_the_api_key() {
    let server = MockServer::start(vec![MockResponse::json(200, hare())]).await;
    let url = server.url().to_owned();
    let response = tokio::task::spawn_blocking(move || {
        let mut session = Fico::new(&["mcp", "serve", "--mode", "granular"])
            .server(&url)
            .spawn();
        initialize(&mut session);
        session.write_line(&get_hare(3).to_string());
        let line = session.read_line().expect("the server answers");
        let run = session.close();
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
        assert_eq!(run.stdout(), "");
        serde_json::from_str::<Value>(&line).unwrap()
    })
    .await
    .unwrap();
    let result = &response["result"];
    assert_ne!(result["isError"], true, "{response}");
    assert_eq!(result["structuredContent"], hare(), "{response}");
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].target, "/v1/applications/hare");
    let bearer = format!("Bearer {API_KEY}");
    assert_eq!(requests[0].header("authorization"), Some(bearer.as_str()));
    let user_agent = requests[0].header("user-agent").unwrap_or_default();
    assert!(user_agent.starts_with("fico-cli/"), "{user_agent}");
}

/// Serves stdio with the profile `default` of `endpoint` and `FICO_API_KEY`
/// set to another key, calls `decision_platform_workspace_get` twice, and
/// returns stderr.
fn twice_with_an_override(home: &Path, endpoint: &str, extra: &[&str]) -> String {
    let yaml = format!(
        "default_profile: default\n\
         profiles:\n  \
           default:\n    auth_type: api_key\n    api_key: default-key\n    endpoint: {endpoint}\n"
    );
    std::fs::write(home.join("config.yaml"), yaml).unwrap();
    let mut args = vec!["mcp", "serve", "--mode", "granular"];
    args.extend(extra);
    let mut session = Fico::new(&args)
        .env("FICO_HOME", home.to_str().unwrap())
        .env("FICO_API_KEY", API_KEY)
        .spawn();
    initialize(&mut session);
    for id in [3, 4] {
        session.write_line(&get_hare(id).to_string());
        let line = session.read_line().expect("the server answers");
        assert!(!line.contains("\"isError\":true"), "{line}");
    }
    let run = session.close();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    run.stderr().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn prints_the_override_warnings_once() {
    let responses = vec![MockResponse::json(200, hare()); 4];
    let server = MockServer::start(responses).await;
    let url = server.url().to_owned();
    let home = temp_dir("mcp-override");
    let (loud, quiet) = tokio::task::spawn_blocking(move || {
        let loud = twice_with_an_override(&home, &url, &[]);
        let quiet = twice_with_an_override(&home, &url, &["--quiet"]);
        std::fs::remove_dir_all(&home).unwrap();
        (loud, quiet)
    })
    .await
    .unwrap();
    let warning = "🚧 Warning: `FICO_API_KEY` is set, and its value differs from the API key of \
                   profile `default`. This may cause unexpected behavior. The env var takes \
                   precedence.\n";
    assert_eq!(loud.matches(warning).count(), 1, "{loud}");
    assert_eq!(quiet, "");
    // The env var's key served every call.
    let bearer = format!("Bearer {API_KEY}");
    for request in server.requests() {
        assert_eq!(request.header("authorization"), Some(bearer.as_str()));
    }
}

#[test]
fn without_a_profile_only_the_local_tools_work_over_stdio() {
    let mut session = Fico::new(&["mcp", "serve", "--mode", "granular"]).spawn();
    initialize(&mut session);
    let response = request(&mut session, 3, "tools/call", get_hare(3)["params"].clone());
    assert_eq!(response["result"]["isError"], true, "{response}");
    let text = response["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("needs the platform"), "{text}");
    let list = json!({ "name": "decision_local_workspace_list", "arguments": {} });
    let response = request(&mut session, 4, "tools/call", list);
    assert_ne!(response["result"]["isError"], true, "{response}");
    let run = session.close();
    assert_eq!(run.code(), Some(0));
    assert_eq!(
        run.stderr(),
        "🚧 Warning: No profile is configured, so only the local tools work. Run `fico \
         configuration create`.\n⏳ Serving MCP over stdio...\n"
    );

    let run = Fico::new(&["mcp", "serve", "--transport", "http"]).run();
    assert_eq!(run.code(), Some(1));
    assert_eq!(
        run.stderr(),
        "❌ Error: No profile is configured. Run `fico configuration create`.\n"
    );
}

/// The `tools/list` request.
fn tools_list() -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} })
}

/// Starts `fico mcp serve --transport http` with `args`, against the
/// platform at `url`, on a port that was free, and returns it with its port
/// and its answer to `tools/list`, once it answers. Another process of this
/// machine can take the port before `fico` listens on it, so it tries
/// another port then.
fn serve_http(url: &str, args: &[&str]) -> (Session, u16, (u16, String)) {
    for _ in 0..5 {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .unwrap()
            .port();
        let port_arg = port.to_string();
        let mut argv = vec!["mcp", "serve", "--transport", "http", "--port", &port_arg];
        argv.extend(args);
        let mut session = Fico::new(&argv).server(url).spawn();
        // The `Host` the server accepts: an `--allowed-host` replaces the
        // loopback defaults.
        let host = args
            .windows(2)
            .find(|pair| pair[0] == "--allowed-host")
            .map_or_else(|| format!("127.0.0.1:{port}"), |pair| pair[1].to_owned());
        let start = Instant::now();
        while session.running() && start.elapsed() < Duration::from_secs(30) {
            // An MCP answer, from `fico` and not another process.
            if let Ok(list) = try_post(port, &host, &[], &tools_list())
                && list.0 == 200
                && list.1.contains("\"tools\"")
            {
                return (session, port, list);
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    panic!("`fico mcp serve --transport http` did not start");
}

/// Posts `message` to the server on `port` as an MCP client does, with the
/// `Host` header `host` and `headers`, and returns the response's status
/// and body.
fn post(port: u16, host: &str, headers: &[(&str, &str)], message: &Value) -> (u16, String) {
    try_post(port, host, headers, message).unwrap()
}

/// [`post`], failing when the request does.
fn try_post(
    port: u16,
    host: &str,
    headers: &[(&str, &str)],
    message: &Value,
) -> std::io::Result<(u16, String)> {
    let body = message.to_string();
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nhost: {host}\r\naccept: application/json, text/event-stream\r\n\
         content-type: application/json\r\nmcp-protocol-version: {PROTOCOL_VERSION}\r\n\
         content-length: {}\r\nconnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    // In one write: the server may answer a request it refuses as soon as
    // it has the head, and a body that arrives after it closed the
    // connection resets it.
    stream.write_all(format!("{head}\r\n{body}").as_bytes())?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let (head, body) = response
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("not an HTTP response: {response}"));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|status| status.parse().ok())
        .unwrap_or_else(|| panic!("no status: {head}"));
    Ok((status, body.to_owned()))
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_over_http() {
    let server = MockServer::start(vec![MockResponse::json(200, hare())]).await;
    let url = server.url().to_owned();
    let (stderr, list, call, foreign) = tokio::task::spawn_blocking(move || {
        let args = ["--mode", "granular"];
        let (session, port, list) = serve_http(&url, &args);
        let host = format!("127.0.0.1:{port}");
        // The client's own token is never sent on to the platform.
        let call = post(
            port,
            &host,
            &[("authorization", "Bearer client-token")],
            &get_hare(2),
        );
        let foreign = post(port, "evil.example", &[], &tools_list());
        (session.kill(), list, call, foreign)
    })
    .await
    .unwrap();
    let (status, body) = list;
    assert_eq!(status, 200, "{body}");
    let response: Value = serde_json::from_str(&body).unwrap();
    let tools = response["result"]["tools"].as_array().unwrap();
    assert!(names(tools).contains(&"decision_platform_run_get"));
    // Remote mode serves no local-only tool.
    assert!(!names(tools).contains(&"decision_local_workspace_list"));

    let (status, body) = call;
    assert_eq!(status, 200, "{body}");
    let response: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(response["result"]["structuredContent"], hare(), "{body}");
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    let bearer = format!("Bearer {API_KEY}");
    assert_eq!(requests[0].header("authorization"), Some(bearer.as_str()));

    assert_eq!(foreign.0, 403, "{}", foreign.1);
    assert!(
        stderr.starts_with("⏳ Serving MCP over HTTP on `http://127.0.0.1:"),
        "{stderr}"
    );
}

/// `--allowed-host` replaces the loopback defaults, which stay on without it
/// (`serves_over_http` covers that).
#[tokio::test(flavor = "multi_thread")]
async fn allowed_host_replaces_the_defaults() {
    let server = MockServer::start(vec![]).await;
    let url = server.url().to_owned();
    let (given, loopback) = tokio::task::spawn_blocking(move || {
        let (session, port, _) = serve_http(&url, &["--allowed-host", "mcp.example.com"]);
        let given = post(port, "mcp.example.com", &[], &tools_list());
        let loopback = post(port, &format!("localhost:{port}"), &[], &tools_list());
        session.kill();
        (given, loopback)
    })
    .await
    .unwrap();
    assert_eq!(given.0, 200, "{}", given.1);
    assert_eq!(loopback.0, 403, "{}", loopback.1);
}

#[test]
fn a_port_in_use_fails() {
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let run = Fico::new(&["mcp", "serve", "--transport", "http", "--port", &port])
        .server(NOWHERE)
        .run();
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    let error = format!("❌ Error: MCP server failed: could not listen on 127.0.0.1:{port}.\n");
    assert!(run.stderr().ends_with(&error), "{}", run.stderr());
}

#[test]
fn a_non_loopback_host_warns() {
    // TEST-NET-1 (RFC 5737), which no interface has, so it can't be bound.
    let args = ["mcp", "serve", "--transport", "http", "--host", "192.0.2.1"];
    let run = Fico::new(&args).server(NOWHERE).run();
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr().starts_with(
            "🚧 Warning: `192.0.2.1` is not a loopback address, and the server has no login: \
             anyone who can reach it acts with the credentials of the profile.\n"
        ),
        "{}",
        run.stderr()
    );
    assert!(
        run.stderr()
            .ends_with("❌ Error: MCP server failed: could not listen on 192.0.2.1:8080.\n"),
        "{}",
        run.stderr()
    );
}

#[test]
fn rejects_an_unknown_transport() {
    let run = Fico::new(&["mcp", "serve", "--transport", "xml"]).run();
    assert_eq!(run.code(), Some(2));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .contains("invalid value 'xml' for '--transport"),
        "{}",
        run.stderr()
    );
}

#[test]
fn has_no_output_option() {
    let run = Fico::new(&["mcp", "serve", "--help"]).run();
    assert_eq!(run.code(), Some(0));
    assert!(run.stdout().contains("--transport"), "{}", run.stdout());
    assert!(!run.stdout().contains("--output"), "{}", run.stdout());
    let run = Fico::new(&["mcp", "serve", "--output", "x.json"]).run();
    assert_eq!(run.code(), Some(2));
}
