//! `fico decision local workspace`, through the `fico` binary, with a
//! temporary `FICO_HOME`, temporary workspace directories and no terminal.
//! `sync` runs against the mock server, which is the platform and the
//! bucket of its presigned uploads.

mod mock_server;
mod support;

use std::path::{Path, PathBuf};

use mock_server::{MockResponse, MockServer, RecordedRequest};
use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// A FICO home and a directory for workspaces, the commands' current
/// directory, removed when dropped.
struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        Sandbox {
            root: temp_dir("local-workspace"),
        }
    }

    /// The workspace directory `name`, with a `workspace.yaml`, as the
    /// registry stores it: absolute, with symlinks resolved.
    fn workspace(&self, name: &str) -> PathBuf {
        let dir = self.root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("workspace.yaml"), "files: [main.py]\n").unwrap();
        dir.canonicalize().unwrap()
    }

    /// `fico decision local workspace` with `args`, in the sandbox's root.
    fn fico(&self, args: &[&str]) -> Fico {
        self.fico_in(&self.root, args)
    }

    /// `fico decision local workspace` with `args`, in `dir`.
    fn fico_in(&self, dir: &Path, args: &[&str]) -> Fico {
        let mut argv = vec!["decision", "local", "workspace"];
        argv.extend(args);
        let home = self.root.join("home");
        Fico::new(&argv)
            .env("FICO_HOME", home.to_str().unwrap())
            .current_dir(dir)
    }

    /// Registers `src` as `id`, and checks that it worked.
    fn register(&self, src: &str, id: &str) {
        let run = self
            .fico(&["register", "--src", src, "--workspace-id", id])
            .run();
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The fields of a `LocalWorkspace` that don't change with the time.
fn fields(entry: &Value) -> Value {
    assert!(entry["created_at"].is_string(), "{entry}");
    assert!(entry["updated_at"].is_string(), "{entry}");
    json!({
        "workspace_id": entry["workspace_id"],
        "src": entry["src"],
        "content_format": entry["content_format"],
        "description": entry["description"],
    })
}

/// The `LocalWorkspace` fields of the workspace `id` in `src`.
fn workspace(id: &str, src: &Path, description: Option<&str>) -> Value {
    json!({
        "workspace_id": id,
        "src": src.to_str().unwrap(),
        "content_format": "json",
        "description": description,
    })
}

/// Checks that `run` failed with exit 1, nothing on stdout and `error`.
fn assert_fails(run: &Run, error: &str) {
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().ends_with(&format!("❌ Error: {error}\n")),
        "{}",
        run.stderr()
    );
}

#[test]
fn registers_a_workspace() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    let args = [
        "register",
        "--src",
        "routing",
        "--workspace-id",
        "routing",
        "--description",
        "Routing model",
    ];
    let run = sandbox.fico(&args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        fields(&run.json()),
        workspace("routing", &src, Some("Routing model"))
    );
    assert_eq!(
        run.stderr(),
        format!(
            "⏳ Registering workspace...\n✅ Registered workspace `routing` at `{}`.\n",
            src.display()
        )
    );
}

#[test]
fn registers_under_a_generated_id_and_ignores_fico_workspace_id() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    let run = sandbox
        .fico(&["register", "--src", "routing"])
        .env("FICO_WORKSPACE_ID", "other")
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let entry = run.json();
    let id = entry["workspace_id"].as_str().unwrap();
    assert!(id.starts_with("local-workspace-"), "{id}");
    assert_eq!(fields(&entry), workspace(id, &src, None));
}

#[test]
fn registers_the_current_directory() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    let run = sandbox
        .fico_in(&src, &["register", "--workspace-id", "routing"])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(fields(&run.json()), workspace("routing", &src, None));
}

#[test]
fn gets_a_workspace_by_id_by_src_and_from_the_current_directory() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    sandbox.register("routing", "routing");
    let expected = workspace("routing", &src, None);

    let run = sandbox.fico(&["get", "--workspace-id", "routing"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(fields(&run.json()), expected);
    assert_eq!(run.stderr(), "⏳ Getting workspace `routing`...\n");

    let run = sandbox.fico(&["get", "--src", "./routing"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(fields(&run.json()), expected);

    let run = sandbox.fico_in(&src, &["get"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(fields(&run.json()), expected);

    // `FICO_WORKSPACE_ID` is the address of `get`.
    let run = sandbox
        .fico(&["get"])
        .env("FICO_WORKSPACE_ID", "routing")
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(fields(&run.json()), expected);

    let run = sandbox.fico(&["get", "--workspace-id", "nope"]).run();
    assert_fails(&run, "Local workspace `nope` not found.");
}

#[test]
fn lists_the_workspaces() {
    let sandbox = Sandbox::new();
    let run = sandbox.fico(&["list"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!([]));
    assert_eq!(run.stderr(), "⏳ Listing workspaces...\n");

    let routing = sandbox.workspace("routing");
    let hare = sandbox.workspace("hare");
    sandbox.register("routing", "routing");
    sandbox.register("hare", "hare");
    let run = sandbox.fico(&["list"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let listed: Vec<Value> = run.json().as_array().unwrap().iter().map(fields).collect();
    assert_eq!(
        listed,
        [
            workspace("routing", &routing, None),
            workspace("hare", &hare, None)
        ]
    );
}

#[test]
fn says_whether_a_workspace_is_registered() {
    let sandbox = Sandbox::new();
    sandbox.workspace("routing");
    sandbox.register("routing", "routing");

    let run = sandbox
        .fico(&["registered", "--workspace-id", "routing"])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "registered": true }));
    assert_eq!(
        run.stderr(),
        "⏳ Checking whether workspace `routing` is registered...\n"
    );

    // Not registered: the JSON still prints, and the exit code is 1.
    let run = sandbox
        .fico(&["registered", "--workspace-id", "nope"])
        .run();
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "registered": false }));
}

#[test]
fn updates_the_description_and_the_id() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    sandbox.register("routing", "routing");

    let args = [
        "update",
        "--src",
        "routing",
        "--description",
        "Routing model",
    ];
    let run = sandbox.fico(&args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        fields(&run.json()),
        workspace("routing", &src, Some("Routing model"))
    );
    assert_eq!(
        run.stderr(),
        "⏳ Updating workspace `routing`...\n✅ Updated workspace `routing`.\n"
    );

    let args = [
        "update",
        "--workspace-id",
        "routing",
        "--new-workspace-id",
        "routing-v2",
    ];
    let run = sandbox.fico(&args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        fields(&run.json()),
        workspace("routing-v2", &src, Some("Routing model"))
    );
    assert_eq!(
        run.stderr(),
        "⏳ Updating workspace `routing`...\n✅ Updated workspace `routing-v2`.\n"
    );
    let run = sandbox.fico(&["get", "--workspace-id", "routing-v2"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
}

#[test]
fn update_registers_a_workspace_that_is_not_registered() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    let args = [
        "update",
        "--src",
        "routing",
        "--description",
        "Routing model",
    ];
    let run = sandbox.fico(&args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let entry = run.json();
    let id = entry["workspace_id"].as_str().unwrap();
    assert_eq!(fields(&entry), workspace(id, &src, Some("Routing model")));
    assert_eq!(
        run.stderr(),
        format!(
            "⏳ Updating workspace `routing`...\n\
             💡 Workspace at `{}` registered locally with ID `{id}`.\n\
             ✅ Updated workspace `{id}`.\n",
            src.display()
        )
    );
}

#[test]
fn update_without_a_change_fails() {
    let sandbox = Sandbox::new();
    sandbox.workspace("routing");
    let run = sandbox.fico(&["update", "--src", "routing"]).run();
    assert_fails(
        &run,
        "Invalid argument: set `description` or `new_workspace_id` to update a local workspace.",
    );
    // A failed update registers nothing.
    let run = sandbox.fico(&["registered", "--src", "routing"]).run();
    assert_eq!(run.json(), json!({ "registered": false }));
}

#[test]
fn deletes_a_workspace() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    sandbox.register("routing", "routing");

    // Without a terminal, `--yes` is required, and nothing is deleted.
    let run = sandbox.fico(&["delete", "--workspace-id", "routing"]).run();
    assert_fails(
        &run,
        "This needs a confirmation, and there is no terminal to ask in. Use `--yes` to confirm.",
    );
    let run = sandbox
        .fico(&["registered", "--workspace-id", "routing"])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());

    let run = sandbox
        .fico(&["delete", "--workspace-id", "routing", "--yes"])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert_eq!(run.stderr(), "✅ Deleted workspace `routing`.\n");
    let run = sandbox.fico(&["list"]).run();
    assert_eq!(run.json(), json!([]));
    // The workspace's files stay.
    assert!(src.join("workspace.yaml").is_file());

    let run = sandbox
        .fico(&["delete", "--workspace-id", "routing", "--yes"])
        .run();
    assert_fails(&run, "Local workspace `routing` not found.");
}

#[test]
fn writes_the_result_to_the_output_file() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    sandbox.register("routing", "routing");
    let file = sandbox.root.join("routing.json");
    let path = file.to_str().unwrap();
    let run = sandbox
        .fico(&["get", "--workspace-id", "routing", "--output", path])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!("⏳ Getting workspace `routing`...\n✅ Saved the result to `{path}`.\n")
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(fields(&saved), workspace("routing", &src, None));
}

#[test]
fn quiet_drops_the_messages() {
    let sandbox = Sandbox::new();
    sandbox.workspace("routing");
    let args = [
        "update",
        "--src",
        "routing",
        "--description",
        "Routing model",
    ];
    let mut quiet = args.to_vec();
    quiet.push("--quiet");
    let run = sandbox.fico(&quiet).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    assert!(run.json()["workspace_id"].is_string());
}

/// Writes the local run `run_id` of the workspace in `src` that ended in
/// `status`, created at second `second` of the day, as the run-directory
/// layout has it: its information file, its JSON input, its output if it
/// succeeded, and its logs.
fn write_run(src: &Path, run_id: &str, status: &str, second: u32) {
    let dir = src.join(".fico").join("runs").join(run_id);
    std::fs::create_dir_all(dir.join("inputs")).unwrap();
    std::fs::create_dir_all(dir.join("logs")).unwrap();
    let created_at = format!("2026-10-13T15:00:{second:02}.123456Z");
    let information = json!({
        "id": run_id,
        "name": format!("local run {run_id}"),
        "description": format!("Local run created at {created_at}"),
        "user_email": "",
        "console_url": "",
        "metadata": {
            "application_id": "routing",
            "application_instance_id": "",
            "application_version_id": "",
            "created_at": created_at,
            "duration": 1250.0,
            "error": "",
            "execution_class": "local",
            "execution_duration": 1250.0,
            "experiment_id": "",
            "experiment_type": "",
            "format": { "input": { "type": "json" }, "output": { "type": "json" } },
            "initiated_at": created_at,
            "input_size": 16.0,
            "output_size": 0.0,
            "queuing_disabled": true,
            "queuing_priority": 0,
            "run_type": { "type": "standard", "definition_id": "", "reference_id": "" },
            "runtime": "local",
            "secrets_collection_id": "",
            "status_v2": status,
            "tracking": { "cloned_run_id": "", "input_id": "" }
        }
    });
    let file = dir.join(format!("{run_id}.json"));
    std::fs::write(file, serde_json::to_vec_pretty(&information).unwrap()).unwrap();
    std::fs::write(dir.join("inputs/input.json"), r#"{"stops": ["a"]}"#).unwrap();
    if status == "succeeded" {
        let solutions = dir.join("outputs/solutions");
        std::fs::create_dir_all(&solutions).unwrap();
        std::fs::write(solutions.join("solution.json"), r#"{"routes": []}"#).unwrap();
    }
    std::fs::write(dir.join("logs/logs.log"), format!("solving {run_id}\n")).unwrap();
}

/// The `synced_runs` of the local run `run_id` of the workspace in `src`.
fn synced_runs(src: &Path, run_id: &str) -> Value {
    let file = src
        .join(".fico")
        .join("runs")
        .join(run_id)
        .join(format!("{run_id}.json"));
    let information: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    information["synced_runs"].clone()
}

/// The mock platform's answers to a sync to the platform workspace
/// `routing`, which exists, of runs with `uploads` uploads each: an upload
/// URL on `bucket` per upload, then the created run, `run-<i>`.
fn sync_responses(bucket: &MockServer, uploads: &[usize]) -> Vec<MockResponse> {
    let mut responses = vec![MockResponse::json(200, json!({ "id": "routing" }))];
    // Without `--environment-id`, the SDK reads it again, for its default
    // environment, once a run is to be synced: none here, so the platform's
    // fallback.
    if !uploads.is_empty() {
        responses.push(MockResponse::json(200, json!({ "id": "routing" })));
    }
    responses.extend(track_responses(bucket, uploads));
    responses
}

/// The answers to tracking runs with `uploads` uploads each, on `bucket`.
fn track_responses(bucket: &MockServer, uploads: &[usize]) -> Vec<MockResponse> {
    let mut responses = Vec::new();
    let mut n = 0;
    for (i, count) in uploads.iter().enumerate() {
        for _ in 0..*count {
            let url = format!("{}/uploads/{n}?X-Amz-Signature=abc", bucket.url());
            let upload = json!({ "upload_id": format!("upload-{n}"), "upload_url": url });
            responses.push(MockResponse::json(200, upload));
            n += 1;
        }
        let created = json!({ "run_id": format!("run-{i}") });
        responses.push(MockResponse::json(202, created));
    }
    responses
}

/// A bucket for presigned uploads that accepts `uploads` of them.
async fn bucket(uploads: usize) -> MockServer {
    MockServer::start(vec![MockResponse::new(200); uploads]).await
}

/// The method and target of each request.
fn sent(requests: &[RecordedRequest]) -> Vec<String> {
    let line = |r: &RecordedRequest| format!("{} {}", r.method, r.target);
    requests.iter().map(line).collect()
}

/// The JSON body of `request`.
fn body(request: &RecordedRequest) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

/// `value` without the `synced_at` of its synced run records, which change
/// with the time.
fn without_times(mut value: Value) -> Value {
    match &mut value {
        Value::Object(map) => {
            map.remove("synced_at");
            for item in map.values_mut() {
                *item = without_times(item.take());
            }
        }
        Value::Array(items) => {
            for item in items {
                *item = without_times(item.take());
            }
        }
        _ => {}
    }
    value
}

/// Runs `fico` off the runtime's threads, so that the mock servers can
/// answer it.
async fn execute(fico: Fico) -> Run {
    tokio::task::spawn_blocking(move || fico.run())
        .await
        .unwrap()
}

/// `fico decision local workspace sync` with `args` in the sandbox's root,
/// against `server` with its API key.
fn sync(sandbox: &Sandbox, server: &MockServer, args: &[&str]) -> Fico {
    let mut argv = vec!["sync"];
    argv.extend(args);
    sandbox.fico(&argv).server(server.url())
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_registers_the_workspace_and_syncs_the_runs_that_ended() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    // Written out of order: the oldest run is synced first.
    write_run(&src, "local-failed", "failed", 2);
    write_run(&src, "local-done", "succeeded", 1);
    write_run(&src, "local-no-input", "succeeded", 3);
    let no_input = src.join(".fico/runs/local-no-input/inputs/input.json");
    std::fs::remove_file(no_input).unwrap();
    // The succeeded run uploads its input, output and logs; the failed one
    // its input and logs.
    let bucket = bucket(5).await;
    let server = MockServer::start(sync_responses(&bucket, &[3, 2])).await;
    let args = ["--src", "./routing", "--platform-workspace-id", "routing"];
    let run = execute(sync(&sandbox, &server, &args)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());

    assert_eq!(
        without_times(run.json()),
        json!({
            "runs": [
                {
                    "run_id": "local-done",
                    "outcome": "synced",
                    "synced_run": { "run_id": "run-0", "app_id": "routing" },
                },
                {
                    "run_id": "local-failed",
                    "outcome": "synced",
                    "synced_run": { "run_id": "run-1", "app_id": "routing" },
                },
                {
                    "run_id": "local-no-input",
                    "outcome": "skipped",
                    "reason": "local run `local-no-input` has no input: its input files are gone",
                },
            ],
        })
    );
    // The sync registered the directory, under a generated ID.
    let registered = sandbox.fico(&["get", "--src", "routing"]).run().json();
    let local_id = registered["workspace_id"].as_str().unwrap();
    assert!(local_id.starts_with("local-workspace-"), "{local_id}");
    assert_eq!(
        run.stderr(),
        format!(
            "⏳ Checking whether workspace `routing` exists...\n\
             ⏳ Syncing local workspace `./routing` to platform workspace `routing`...\n\
             💡 Workspace at `{}` registered locally with ID `{local_id}`.\n\
             ✅ Synced local run `local-done` as platform run `run-0`.\n\
             ✅ Synced local run `local-failed` as platform run `run-1`.\n\
             🚧 Warning: Skipped local run `local-no-input`: local run `local-no-input` has no \
             input: its input files are gone.\n\
             🚀 Synced 2 of 3 local runs of workspace `./routing` to platform workspace \
             `routing`.\n",
            src.display()
        )
    );

    let requests = server.requests();
    // The workspace check, then the default environment's read.
    let mut expected = vec!["GET /v1/applications/routing".to_owned(); 2];
    for uploads in [3, 2] {
        for _ in 0..uploads {
            expected.push("POST /v1/applications/routing/runs/uploadurl".to_owned());
        }
        // The workspace has no default environment: none, for the
        // platform's fallback.
        expected.push("POST /v1/applications/routing/runs".to_owned());
    }
    assert_eq!(sent(&requests), expected);
    let created = body(&requests[5]);
    assert_eq!(created["upload_id"], "upload-0");
    assert_eq!(created["name"], "local run local-done");
    assert_eq!(created["result"]["status"], "succeeded");
    assert_eq!(body(&requests[8])["result"]["status"], "failed");
    let uploads: Vec<Vec<u8>> = bucket.requests().into_iter().map(|r| r.body).collect();
    assert_eq!(uploads.len(), 5);
    assert_eq!(uploads[0], br#"{"stops": ["a"]}"#);
    assert_eq!(uploads[1], br#"{"routes": []}"#);
    assert_eq!(uploads[2], b"solving local-done\n");

    // The runs keep the record of their sync; the skipped one has none.
    assert_eq!(
        without_times(synced_runs(&src, "local-done")),
        json!([{ "run_id": "run-0", "app_id": "routing" }])
    );
    assert_eq!(synced_runs(&src, "local-no-input"), Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_skips_the_runs_it_synced_before() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    sandbox.register("routing", "routing");
    write_run(&src, "local-done", "succeeded", 1);
    let bucket = bucket(3).await;
    let mut responses = sync_responses(&bucket, &[3]);
    // The second sync checks the platform workspace only.
    responses.push(MockResponse::json(200, json!({ "id": "routing" })));
    let server = MockServer::start(responses).await;
    let args = [
        "--workspace-id",
        "routing",
        "--platform-workspace-id",
        "routing",
    ];
    let first = execute(sync(&sandbox, &server, &args)).await;
    assert_eq!(first.code(), Some(0), "{}", first.stderr());
    let record = first.json()["runs"][0]["synced_run"].clone();

    let second = execute(sync(&sandbox, &server, &args)).await;
    assert_eq!(second.code(), Some(0), "{}", second.stderr());
    assert_eq!(
        second.json(),
        json!({
            "runs": [{ "run_id": "local-done", "outcome": "already_synced", "synced_run": record }],
        })
    );
    assert_eq!(
        second.stderr(),
        "⏳ Checking whether workspace `routing` exists...\n\
         ⏳ Syncing local workspace `routing` to platform workspace `routing`...\n\
         💡 Skipped local run `local-done`: it is already synced.\n\
         🚀 Synced 0 of 1 local runs of workspace `routing` to platform workspace `routing`.\n"
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 7, "{:?}", sent(&requests));
    assert_eq!(requests[6].target, "/v1/applications/routing");
    assert_eq!(synced_runs(&src, "local-done").as_array().unwrap().len(), 1);

    // `--quiet` drops the messages, not the result.
    let mut quiet = args.to_vec();
    quiet.push("--quiet");
    let exists = MockResponse::json(200, json!({ "id": "routing" }));
    let server = MockServer::start(vec![exists]).await;
    let third = execute(sync(&sandbox, &server, &quiet)).await;
    assert_eq!(third.code(), Some(0), "{}", third.stderr());
    assert_eq!(third.stderr(), "");
    assert_eq!(third.json()["runs"][0]["outcome"], "already_synced");
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_syncs_only_the_runs_given() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    sandbox.register("routing", "routing");
    write_run(&src, "local-3k9x0q2a", "succeeded", 1);
    write_run(&src, "local-7m2c1d9e", "succeeded", 2);
    write_run(&src, "local-5p8w4n6b", "succeeded", 3);
    let bucket = bucket(6).await;
    let server = MockServer::start(sync_responses(&bucket, &[3, 3])).await;
    // The second example of the help, in the order given, separated by a
    // comma.
    let args = [
        "--workspace-id",
        "routing",
        "--platform-workspace-id",
        "routing",
        "--run-id",
        "local-7m2c1d9e,local-3k9x0q2a",
    ];
    let run = execute(sync(&sandbox, &server, &args)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let ids: Vec<Value> = run.json()["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["run_id"].clone())
        .collect();
    assert_eq!(ids, [json!("local-7m2c1d9e"), json!("local-3k9x0q2a")]);
    assert!(
        run.stderr().ends_with(
            "🚀 Synced 2 of 2 local runs of workspace `routing` to platform workspace \
             `routing`.\n"
        ),
        "{}",
        run.stderr()
    );
    assert_eq!(server.requests().len(), 10);
    assert_eq!(synced_runs(&src, "local-5p8w4n6b"), Value::Null);

    // A run that does not exist fails the sync before any run is synced.
    let server = MockServer::start(sync_responses(&bucket, &[])).await;
    let args = [
        "--workspace-id",
        "routing",
        "--platform-workspace-id",
        "routing",
        "--run-id",
        "local-gone",
    ];
    let run = execute(sync(&sandbox, &server, &args)).await;
    assert_fails(&run, "Local run `local-gone` not found.");
    assert_eq!(sent(&server.requests()), ["GET /v1/applications/routing"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_records_the_runs_in_the_environment_with_the_profile() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    sandbox.register("routing", "routing");
    write_run(&src, "local-done", "succeeded", 1);
    let bucket = bucket(3).await;
    // The workspace check; `production` needs no default environment.
    let mut responses = vec![MockResponse::json(200, json!({ "id": "routing" }))];
    responses.extend(track_responses(&bucket, &[3]));
    let server = MockServer::start(responses).await;
    let home = sandbox.root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let config = format!(
        "default_profile: default\n\
         profiles:\n  \
           default:\n    auth_type: api_key\n    api_key: default-key\n    endpoint: {url}\n  \
           staging:\n    auth_type: api_key\n    api_key: staging-key\n    endpoint: {url}\n",
        url = server.url()
    );
    std::fs::write(home.join("config.yaml"), config).unwrap();
    // The third example of the help.
    let args = [
        "sync",
        "--workspace-id",
        "routing",
        "--platform-workspace-id",
        "routing",
        "--environment-id",
        "production",
        "--profile",
        "staging",
    ];
    let run = execute(sandbox.fico(&args)).await;
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let requests = server.requests();
    for request in &requests {
        assert_eq!(request.header("authorization"), Some("Bearer staging-key"));
    }
    assert_eq!(
        requests[4].target,
        "/v1/applications/routing/runs?instance_id=production"
    );
    assert_eq!(
        without_times(synced_runs(&src, "local-done")),
        json!([{ "run_id": "run-0", "app_id": "routing", "instance_id": "production" }])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_without_a_terminal_creates_no_platform_workspace() {
    let sandbox = Sandbox::new();
    let src = sandbox.workspace("routing");
    write_run(&src, "local-done", "succeeded", 1);
    let missing = json!({ "error": "application not found" });
    let server = MockServer::start(vec![MockResponse::json(404, missing)]).await;
    let args = ["--src", "./routing", "--platform-workspace-id", "routing"];
    let run = execute(sync(&sandbox, &server, &args)).await;
    assert_fails(
        &run,
        "Platform workspace `routing` does not exist. Create it with `fico decision platform \
         workspace create --workspace-id routing`.",
    );
    // No `POST v1/applications`, and nothing synced or registered.
    assert_eq!(sent(&server.requests()), ["GET /v1/applications/routing"]);
    assert_eq!(synced_runs(&src, "local-done"), Value::Null);
    let registered = sandbox.fico(&["registered", "--src", "routing"]).run();
    assert_eq!(registered.json(), json!({ "registered": false }));
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_finds_the_local_workspace_before_asking_the_platform() {
    let sandbox = Sandbox::new();
    let server = MockServer::start(vec![]).await;
    let args = [
        "--workspace-id",
        "missing",
        "--platform-workspace-id",
        "routing",
    ];
    let run = execute(sync(&sandbox, &server, &args)).await;
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    // No request: the platform was not asked.
    assert_eq!(sent(&server.requests()), Vec::<String>::new());
}

#[test]
fn sync_needs_a_profile() {
    let sandbox = Sandbox::new();
    sandbox.workspace("routing");
    let args = [
        "sync",
        "--src",
        "./routing",
        "--platform-workspace-id",
        "routing",
    ];
    let run = sandbox.fico(&args).run();
    assert_fails(
        &run,
        "No profile is configured. Run `fico configuration create`.",
    );
    assert_eq!(
        run.stderr(),
        "❌ Error: No profile is configured. Run `fico configuration create`.\n"
    );
}
