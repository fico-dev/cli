//! `fico decision local run`, through the `fico` binary, against temporary
//! `binary` workspaces whose entrypoint is a shell script, with a temporary
//! FICO home. The runs go through the hidden executor, as a user's do.
#![cfg(unix)]

mod support;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use support::{Fico, Run, temp_dir};

/// A script that echoes its JSON input and its arguments, with an asset,
/// and writes a line to stderr.
const ECHO: &str = r#"echo "solving" >&2
printf '{"input": %s, "args": "%s", "assets": [{"name": "cost"}]}' "$(cat)" "$*""#;

/// A temporary FICO home and a workspace, `routing`, next to it.
struct Workspace {
    root: PathBuf,
    home: PathBuf,
    src: PathBuf,
}

impl Workspace {
    /// A `binary` workspace with JSON input and output, whose entrypoint
    /// runs `script`.
    fn json(script: &str) -> Workspace {
        Workspace::new("type: binary\nfiles: [main]\n", script)
    }

    /// A `binary` workspace with multi-file input and output, whose
    /// entrypoint runs `script`.
    fn multi_file(script: &str) -> Workspace {
        let manifest = "type: binary\nfiles: [main]\nconfiguration:\n  content:\n    format: \
                        multi-file\n";
        Workspace::new(manifest, script)
    }

    fn new(manifest: &str, script: &str) -> Workspace {
        use std::os::unix::fs::PermissionsExt;

        let root = temp_dir("local-run");
        let home = root.join("home");
        let src = root.join("routing");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("workspace.yaml"), manifest).unwrap();
        let main = src.join("main");
        std::fs::write(&main, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&main, std::fs::Permissions::from_mode(0o755)).unwrap();
        let src = src.canonicalize().unwrap();
        Workspace { root, home, src }
    }

    /// `fico decision local run <args>`, with the workspace's FICO home.
    fn fico(&self, args: &[&str]) -> Fico {
        let mut argv = vec!["decision", "local", "run"];
        argv.extend(args);
        Fico::new(&argv).env("FICO_HOME", self.home.to_str().unwrap())
    }

    /// `fico decision local run <command> --src <src> <args>`.
    fn command(&self, command: &str, args: &[&str]) -> Fico {
        let mut argv = vec![command, "--src", self.src.to_str().unwrap()];
        argv.extend(args);
        self.fico(&argv)
    }

    /// Starts `fico decision local run <command> --src <src> <args>`, as
    /// [`Workspace::command`] does, with stdin closed and stderr written to
    /// `stderr`, to read it while the command runs.
    fn start(&self, command: &str, args: &[&str], stderr: &Path) -> Child {
        let mut fico = Command::new(env!("CARGO_BIN_EXE_fico"));
        fico.args(["decision", "local", "run", command, "--src"])
            .arg(&self.src)
            .args(args);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("FICO_") {
                fico.env_remove(name);
            }
        }
        fico.env("FICO_HOME", &self.home)
            .env_remove("NO_COLOR")
            .env_remove("CLICOLOR_FORCE")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(stderr).unwrap())
            .spawn()
            .expect("fico runs")
    }

    /// Makes the workspace's entrypoint write `[step] one` to stderr, wait
    /// for the file [`Workspace::go`] for up to 20 seconds, then write
    /// `two [done]`.
    fn wait_for_go(&self) {
        let script = format!(
            "#!/bin/sh\ncat > /dev/null\necho '[step] one' >&2\ni=0\nwhile [ ! -e '{}' ] && [ $i -lt \
             200 ]; do sleep 0.1; i=$((i + 1)); done\necho 'two [done]' >&2\nprintf '{{}}'\n",
            self.go().display()
        );
        std::fs::write(self.src.join("main"), script).unwrap();
    }

    /// The file that lets the entrypoint of [`Workspace::wait_for_go`] go on.
    fn go(&self) -> PathBuf {
        self.path("go")
    }

    /// A file of the temporary directory, outside the workspace.
    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// Writes `input.json`, outside the workspace, and returns its path.
    fn input(&self, input: &str) -> String {
        let path = self.path("input.json");
        std::fs::write(&path, input).unwrap();
        path.to_str().unwrap().to_owned()
    }

    /// Starts a run with `args`, and returns its ID.
    fn create(&self, args: &[&str]) -> String {
        let run = self.command("create", args).run();
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
        run.json()["run_id"].as_str().unwrap().to_owned()
    }

    /// Waits for the run `run_id`, and returns its result.
    fn wait(&self, run_id: &str) -> Value {
        let run = self
            .command("get", &["--run-id", run_id, "--wait", "--timeout", "30"])
            .run();
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
        run.json()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The status of a run's result or information.
fn status(value: &Value) -> &str {
    value["metadata"]["status_v2"].as_str().unwrap()
}

/// Asserts that `run` failed with exit 1, and that its last line of stderr
/// starts with `text`.
fn assert_fails(run: &Run, text: &str) {
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    let last = run.stderr().lines().last().unwrap_or_default();
    assert!(last.starts_with(text), "{}", run.stderr());
}

#[test]
fn creates_a_run_that_goes_on_after_the_command() {
    let workspace = Workspace::json(&format!("sleep 2\n{ECHO}"));
    let input = workspace.input(r#"{"vehicles": 2}"#);
    let started = Instant::now();
    let run = workspace.command("create", &["--input", &input]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    let created = run.json();
    let run_id = created["run_id"].as_str().unwrap();
    assert!(run_id.starts_with("local-"), "{created}");
    // The first run registers the workspace, and says so on stderr only:
    // stdout holds the run's ID alone, as a platform run's.
    assert_eq!(created, json!({ "run_id": run_id }));
    let src = workspace.src.display();
    assert!(
        run.stderr().starts_with(&format!(
            "⏳ Creating run...\n💡 Workspace at `{src}` registered locally with ID `local-workspace-"
        )),
        "{}",
        run.stderr()
    );
    assert!(
        run.stderr()
            .ends_with(&format!("✅ Created run `{run_id}`.\n")),
        "{}",
        run.stderr()
    );

    // The run is still going.
    let run = workspace
        .command("information", &["--run-id", run_id])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_ne!(status(&run.json()), "succeeded");

    let result = workspace.wait(run_id);
    assert_eq!(status(&result), "succeeded", "{result}");
    assert_eq!(result["output"]["input"], json!({ "vehicles": 2 }));

    // The workspace is registered now.
    let run = workspace.command("create", &["--input", &input]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(run.json().get("workspace_registered").is_none());
    assert!(!run.stderr().contains("💡"), "{}", run.stderr());
}

#[test]
fn waits_for_the_run_and_drops_its_assets() {
    let workspace = Workspace::json(ECHO);
    let input = workspace.input(r#"{"vehicles": 2}"#);
    let run = workspace
        .command("create", &["--input", &input, "--wait"])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    let run_id = result["id"].as_str().unwrap();
    assert_eq!(status(&result), "succeeded");
    assert_eq!(result["output"]["input"], json!({ "vehicles": 2 }));
    assert!(result["output"].get("assets").is_none(), "{result}");
    let stderr = run.stderr();
    assert!(
        stderr.contains(&format!(
            "✅ Created run `{run_id}`.\n⏳ Waiting for run `{run_id}` to finish...\n💡 Removed \
             assets from the output for a cleaner display. Use `--output` to save the full \
             output.\n"
        )),
        "{stderr}"
    );
}

#[test]
fn saves_the_full_result_and_the_logs() {
    let workspace = Workspace::json(ECHO);
    let input = workspace.input(r#"{"vehicles": 2}"#);
    let output = workspace.path("result.json");
    let logs = workspace.path("logs.log");
    let (output_path, logs_path) = (output.to_str().unwrap(), logs.to_str().unwrap());
    let args = [
        "--input",
        &input,
        "--wait",
        "--output",
        output_path,
        "--logs",
        logs_path,
    ];
    let run = workspace.command("create", &args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    let stderr = run.stderr();
    assert!(
        stderr.contains(&format!("✅ Saved the logs to `{logs_path}`.\n")),
        "{stderr}"
    );
    assert!(
        stderr.ends_with(&format!("✅ Saved the result to `{output_path}`.\n")),
        "{stderr}"
    );
    assert_eq!(std::fs::read_to_string(&logs).unwrap(), "solving\n");
    let result: Value = serde_json::from_str(&std::fs::read_to_string(&output).unwrap()).unwrap();
    assert_eq!(result["output"]["assets"], json!([{ "name": "cost" }]));

    // `--logs` alone waits for the logs, and prints the run's ID.
    std::fs::remove_file(&logs).unwrap();
    let run = workspace
        .command("create", &["--input", &input, "--logs", logs_path])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(run.json()["run_id"].is_string());
    assert_eq!(std::fs::read_to_string(&logs).unwrap(), "solving\n");
}

#[test]
fn reads_the_input_from_stdin() {
    let workspace = Workspace::json(ECHO);
    let run = workspace
        .command("create", &[])
        .stdin(r#"{"vehicles": 3}"#)
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let run_id = run.json()["run_id"].as_str().unwrap().to_owned();
    let result = workspace.wait(&run_id);
    assert_eq!(result["output"]["input"], json!({ "vehicles": 3 }));

    // With `--input`, stdin is not read, even when it is not JSON.
    let input = workspace.input(r#"{"vehicles": 4}"#);
    let run = workspace
        .command("create", &["--input", &input])
        .stdin("not json")
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let run_id = run.json()["run_id"].as_str().unwrap().to_owned();
    let result = workspace.wait(&run_id);
    assert_eq!(result["output"]["input"], json!({ "vehicles": 4 }));
}

#[test]
fn needs_an_input() {
    let workspace = Workspace::json(ECHO);
    let text = "❌ Error: Input data must be provided with `--input` or stdin.";
    for stdin in [None, Some(""), Some("  \n")] {
        let fico = workspace.command("create", &[]);
        let run = match stdin {
            Some(stdin) => fico.stdin(stdin).run(),
            None => fico.run(),
        };
        assert_fails(&run, text);
    }
    let missing = workspace.path("missing.json");
    let missing = missing.to_str().unwrap();
    let run = workspace.command("create", &["--input", missing]).run();
    assert_fails(&run, "❌ Error: ");
    assert!(run.stderr().contains(missing), "{}", run.stderr());
    // Nothing started.
    assert!(!workspace.src.join(".fico").exists());
}

#[test]
fn takes_the_options_repeated_or_separated_by_commas() {
    let workspace = Workspace::json(ECHO);
    let input = workspace.input("{}");
    let args = [
        "--input",
        &input,
        "--options",
        "stops=3,depot=a=b",
        "-k",
        "solve.duration=10s",
        "--wait",
    ];
    let run = workspace.command("create", &args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    // The workspace gets them as `-key value`, in name order.
    assert_eq!(
        run.json()["output"]["args"],
        "-depot a=b -solve.duration 10s -stops 3"
    );
}

#[test]
fn runs_on_multi_file_input() {
    let workspace = Workspace::multi_file(
        "mkdir -p outputs/solutions && cp inputs/stops.csv outputs/solutions/copy.csv",
    );
    let inputs = workspace.path("inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    std::fs::write(inputs.join("stops.csv"), "id\n1\n").unwrap();
    let outputs = workspace.path("outputs");
    let args = [
        "--input",
        inputs.to_str().unwrap(),
        "--content-format",
        "multi-file",
        "--wait",
        "--output-dir",
        outputs.to_str().unwrap(),
    ];
    let run = workspace.command("create", &args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    assert_eq!(status(&result), "succeeded", "{result}");
    assert!(result.get("output").is_none(), "{result}");
    let copy = std::fs::read_to_string(outputs.join("copy.csv")).unwrap();
    assert_eq!(copy, "id\n1\n");

    // The input files go to `--output-dir`, and the result is `{}`.
    let run_id = result["id"].as_str().unwrap();
    let copied = workspace.path("copied");
    let copied_path = copied.to_str().unwrap();
    let run = workspace
        .command("input", &["--run-id", run_id, "--output-dir", copied_path])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "ok": true }));
    assert!(
        run.stderr()
            .ends_with(&format!("✅ Saved the input files to `{copied_path}`.\n")),
        "{}",
        run.stderr()
    );
    let stops = std::fs::read_to_string(copied.join("stops.csv")).unwrap();
    assert_eq!(stops, "id\n1\n");
}

#[test]
fn warns_when_the_run_fails() {
    let workspace = Workspace::json("echo boom >&2\nexit 3");
    let input = workspace.input("{}");
    let run = workspace
        .command("create", &["--input", &input, "--wait"])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    let run_id = result["id"].as_str().unwrap();
    assert_eq!(status(&result), "failed");
    assert!(result["error_log"]["error"].is_string(), "{result}");
    assert!(
        run.stderr().ends_with(&format!(
            "🚧 Warning: Run `{run_id}` ended with status `failed`.\n"
        )),
        "{}",
        run.stderr()
    );

    // Without `--wait`, `get` prints the run without a warning.
    let run = workspace.command("get", &["--run-id", run_id]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(status(&run.json()), "failed");
    assert!(!run.stderr().contains("🚧"), "{}", run.stderr());

    let run = workspace.command("logs", &["--run-id", run_id]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(
        run.json()["log"].as_str().unwrap().starts_with("boom\n"),
        "{}",
        run.stdout()
    );
}

#[test]
fn stops_waiting_after_the_timeout() {
    let workspace = Workspace::json(&format!("sleep 5\n{ECHO}"));
    let run_id = workspace.create(&["--input", &workspace.input("{}")]);
    let started = Instant::now();
    let run = workspace
        .command("get", &["--run-id", &run_id, "--timeout", "1"])
        .run();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_fails(&run, "❌ Error: Stopped waiting: ");
    assert!(
        run.stderr()
            .starts_with(&format!("⏳ Waiting for run `{run_id}` to finish...\n")),
        "{}",
        run.stderr()
    );
}

#[test]
fn reads_a_run() {
    let workspace = Workspace::json(ECHO);
    let run_id = workspace.create(&["--input", &workspace.input(r#"{"vehicles": 2}"#)]);
    let args = ["--run-id", run_id.as_str(), "--wait"];
    let run = workspace.command("logs", &args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "log": "solving\n" }));

    let run = workspace
        .command("information", &["--run-id", &run_id])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let information = run.json();
    assert_eq!(information["id"], run_id.as_str());
    assert_eq!(status(&information), "succeeded");
    assert!(information.get("output").is_none(), "{information}");
    assert_eq!(
        run.stderr(),
        format!("⏳ Getting the information of run `{run_id}`...\n")
    );

    let run = workspace.command("input", &["--run-id", &run_id]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({ "vehicles": 2 }));
    // A JSON input is printed, not saved.
    assert!(!workspace.root.join(format!("{run_id}-input")).exists());

    let run = workspace.command("get", &["--run-id", &run_id]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["output"]["input"], json!({ "vehicles": 2 }));
    assert!(
        run.stderr()
            .starts_with(&format!("⏳ Getting run `{run_id}`...\n")),
        "{}",
        run.stderr()
    );

    let run = workspace
        .command("get", &["--run-id", "local-missing"])
        .run();
    assert_fails(&run, "❌ Error: Local run `local-missing` not found.");
}

#[test]
fn lists_the_runs() {
    let workspace = Workspace::json("echo boom >&2\nexit 3");
    let run = workspace.command("list", &[]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!([]));
    assert_eq!(run.stderr(), "⏳ Listing runs...\n");

    let input = workspace.input("{}");
    let failed = workspace.create(&["--input", &input]);
    workspace.wait(&failed);
    let run = workspace.command("list", &[]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let runs = run.json();
    assert_eq!(runs.as_array().unwrap().len(), 1, "{runs}");
    assert_eq!(runs[0]["id"], failed.as_str());

    for (status, count) in [("failed", 1), ("succeeded", 0)] {
        let run = workspace.command("list", &["--status", status]).run();
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
        assert_eq!(run.json().as_array().unwrap().len(), count, "{status}");
    }
}

#[test]
fn finds_the_workspace_by_id_or_in_the_current_directory() {
    let workspace = Workspace::json(ECHO);
    let input = workspace.input(r#"{"vehicles": 2}"#);
    let run_id = workspace.create(&["--input", &input, "--workspace-id", "routing"]);
    workspace.wait(&run_id);
    // By its ID alone, from another directory.
    let run = workspace
        .fico(&["get", "--workspace-id", "routing", "--run-id", &run_id])
        .current_dir(&workspace.root)
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["id"], run_id.as_str());
    // Without either option, in the current directory.
    let run = workspace
        .fico(&["information", "--run-id", &run_id])
        .current_dir(&workspace.src)
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["id"], run_id.as_str());
    let run = workspace
        .fico(&["create", "--input", &input])
        .current_dir(&workspace.src)
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(run.json()["run_id"].is_string());
}

#[test]
fn quiet_drops_the_messages() {
    let workspace = Workspace::json(ECHO);
    let input = workspace.input("{}");
    let run = workspace
        .command("create", &["--input", &input, "--wait", "--quiet"])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    assert_eq!(status(&run.json()), "succeeded");
}

#[test]
fn a_clone_that_registers_its_workspace_says_so_on_stderr_only() {
    let workspace = Workspace::json(ECHO);
    let input = workspace.input(r#"{"vehicles": 2}"#);
    let original = workspace.create(&["--input", &input]);
    workspace.wait(&original);
    // A FICO home that has never seen the workspace: the clone registers it.
    let fresh_home = workspace.root.join("fresh-home");
    let src = workspace.src.to_str().unwrap();
    let argv = [
        "decision", "local", "run", "clone", "--src", src, "--run-id", &original, "--input", &input,
    ];
    let run = Fico::new(&argv)
        .env("FICO_HOME", fresh_home.to_str().unwrap())
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let created = run.json();
    let clone = created["run_id"].as_str().unwrap().to_owned();
    assert_eq!(created, json!({ "run_id": clone }));
    assert!(
        run.stderr().contains("💡 Workspace at `"),
        "{}",
        run.stderr()
    );
}

#[test]
fn clones_a_run_with_a_new_input() {
    let workspace = Workspace::json(ECHO);
    let input = workspace.input(r#"{"vehicles": 2}"#);
    let original = workspace.create(&["--input", &input, "--name", "Monday", "-k", "stops=3"]);
    workspace.wait(&original);
    let input = workspace.input(r#"{"vehicles": 5}"#);
    let run = workspace
        .command("clone", &["--run-id", &original, "--input", &input])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let clone = run.json()["run_id"].as_str().unwrap().to_owned();
    assert_ne!(clone, original);
    assert_eq!(
        run.stderr(),
        format!("⏳ Cloning run `{original}`...\n✅ Cloned run `{clone}` from run `{original}`.\n")
    );
    let result = workspace.wait(&clone);
    assert_eq!(result["output"]["input"], json!({ "vehicles": 5 }));
    // The SDK keeps the cloned run's options, and names the clone after it.
    assert_eq!(result["output"]["args"], "-stops 3");
    assert_eq!(result["name"], "Monday clone");
    assert_eq!(
        result["metadata"]["tracking"]["cloned_run_id"],
        original.as_str()
    );
}

#[test]
fn clones_a_run_with_its_own_input() {
    let workspace = Workspace::json(ECHO);
    let original = workspace.create(&["--input", &workspace.input(r#"{"vehicles": 2}"#)]);
    workspace.wait(&original);
    // No stdin, empty stdin and blank stdin all reuse the cloned run's input.
    for stdin in [None, Some(""), Some("  \n")] {
        let fico = workspace.command("clone", &["--run-id", &original]);
        let run = match stdin {
            Some(stdin) => fico.stdin(stdin).run(),
            None => fico.run(),
        };
        assert_eq!(run.code(), Some(0), "{stdin:?}: {}", run.stderr());
        let clone = run.json()["run_id"].as_str().unwrap().to_owned();
        let result = workspace.wait(&clone);
        assert_eq!(result["output"]["input"], json!({ "vehicles": 2 }));
    }
    // A JSON input on stdin replaces it.
    let run = workspace
        .command("clone", &["--run-id", &original])
        .stdin(r#"{"vehicles": 7}"#)
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let clone = run.json()["run_id"].as_str().unwrap().to_owned();
    let result = workspace.wait(&clone);
    assert_eq!(result["output"]["input"], json!({ "vehicles": 7 }));
}

#[test]
fn clones_a_run_and_waits_for_it() {
    let workspace = Workspace::multi_file(
        "mkdir -p outputs/solutions && cp inputs/stops.csv outputs/solutions/copy.csv",
    );
    let inputs = workspace.path("inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    std::fs::write(inputs.join("stops.csv"), "id\n1\n").unwrap();
    let original = workspace.create(&["--input", inputs.to_str().unwrap()]);
    // `get --wait` would save the output files into the current directory.
    let args = ["--run-id", original.as_str(), "--wait"];
    let run = workspace.command("logs", &args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let outputs = workspace.path("outputs");
    let args = [
        "--run-id",
        &original,
        "--wait",
        "--output-dir",
        outputs.to_str().unwrap(),
    ];
    let run = workspace.command("clone", &args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    let clone = result["id"].as_str().unwrap();
    assert_ne!(clone, original);
    assert_eq!(status(&result), "succeeded", "{result}");
    assert!(
        run.stderr().contains(&format!(
            "✅ Cloned run `{clone}` from run `{original}`.\n⏳ Waiting for run `{clone}` to \
             finish...\n"
        )),
        "{}",
        run.stderr()
    );
    let copy = std::fs::read_to_string(outputs.join("copy.csv")).unwrap();
    assert_eq!(copy, "id\n1\n");

    let run = workspace
        .command("clone", &["--run-id", "local-missing"])
        .run();
    assert_fails(&run, "❌ Error: Local run `local-missing` not found.");
}

/// A script that solves its input `{"vehicles": N}` with the metric
/// `cost` N.5.
const SOLVE: &str = r#"vehicles=$(cat | tr -cd 0-9)
printf '{"solution": %s, "metrics": {"cost": %s.5}}' "$vehicles" "$vehicles""#;

#[test]
fn compares_runs() {
    let workspace = Workspace::json(SOLVE);
    let first = workspace.create(&["--input", &workspace.input(r#"{"vehicles": 2}"#)]);
    let input = workspace.input(r#"{"vehicles": 3}"#);
    let second = workspace.create(&["--input", &input, "-k", "solve.duration=1s"]);
    workspace.wait(&first);
    workspace.wait(&second);
    // Separated by a comma, as repeated.
    let both = format!("{second},{first}");
    let run = workspace.command("compare", &["--run-id", &both]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json()["run_ids"], json!([second, first]));
    let args = ["--run-id", second.as_str(), "--run-id", first.as_str()];
    let run = workspace.command("compare", &args).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let comparison = run.json();
    assert_eq!(comparison["run_ids"], json!([second, first]));
    assert_eq!(
        comparison["metrics"]["cost"],
        json!({ "has_differences": true, "values": { first.as_str(): 2.5, second.as_str(): 3.5 } })
    );
    assert_eq!(
        comparison["metadata"]["status"]["has_differences"], false,
        "{comparison}"
    );
    assert_eq!(
        comparison["options"]["solve.duration"]["values"],
        json!({ second.as_str(): "1s" })
    );

    // The tables, in order, with a column per run in the order given.
    let stderr = run.stderr();
    assert!(stderr.starts_with("⏳ Comparing runs...\n─"), "{stderr}");
    let titles: Vec<&str> = stderr
        .lines()
        .filter(|line| ["Information", "Metadata", "Metrics", "Options"].contains(line))
        .collect();
    assert_eq!(titles, ["Information", "Metadata", "Metrics", "Options"]);
    let header = format!("│ Metric ┆ {second} ┆ {first} │");
    assert!(stderr.contains(&header), "{stderr}");
    assert!(stderr.contains("│ cost   ┆ 3.5 "), "{stderr}");
    assert!(stderr.contains("│ solve.duration ┆ 1s "), "{stderr}");

    let run = workspace
        .command("compare", &[&args[..], &["--quiet"]].concat())
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    assert_eq!(run.json(), comparison);
}

#[test]
fn compares_runs_without_metrics_or_options() {
    let workspace = Workspace::json(ECHO);
    let first = workspace.create(&["--input", &workspace.input("{}")]);
    workspace.wait(&first);
    let run = workspace.command("compare", &["--run-id", &first]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(run.json().get("options").is_none(), "{}", run.stdout());
    let stderr = run.stderr();
    assert!(stderr.contains("\nMetadata\n"), "{stderr}");
    assert!(!stderr.contains("\nOptions\n"), "{stderr}");
    assert!(!stderr.contains("\nMetrics\n"), "{stderr}");
}

#[test]
fn rejects_a_run_compared_twice() {
    let workspace = Workspace::json(ECHO);
    let run_id = workspace.create(&["--input", &workspace.input("{}")]);
    workspace.wait(&run_id);
    let args = ["--run-id", run_id.as_str(), "--run-id", run_id.as_str()];
    let run = workspace.command("compare", &args).run();
    assert_fails(&run, "❌ Error: ");
    assert!(run.stderr().contains("more than once"), "{}", run.stderr());
}

/// A script whose output has a Plotly visual, `cost`, and a GeoJSON one,
/// `routes`.
const VISUALS: &str = r#"cat > /dev/null
printf '{"solution": 1, "assets": [%s, %s]}' \
  '{"name": "cost", "content_type": "json", "visual": {"schema": "plotly", "label": "cost", "type": "custom-tab"}, "content": {"data": [{"type": "bar", "y": [1, 2]}]}}' \
  '{"name": "routes", "content_type": "json", "visual": {"schema": "geojson", "label": "routes", "type": "custom-tab"}, "content": {"type": "FeatureCollection", "features": []}}'"#;

/// A directory with fake `open` and `xdg-open` commands that append the
/// path they get to `opened.txt` next to them, then `PATH` with it first.
fn fake_opener(workspace: &Workspace) -> (PathBuf, String) {
    use std::os::unix::fs::PermissionsExt;

    let bin = workspace.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = bin.join("opened.txt");
    for name in ["open", "xdg-open"] {
        let script = bin.join(name);
        let body = format!("#!/bin/sh\necho \"$1\" >> '{}'\n", log.display());
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    (log, path)
}

/// Waits up to 20 seconds for `done`, checking it every 50 ms, for what
/// happens in the background.
fn wait_until(mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() && started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn gets_the_visuals_of_a_run() {
    let workspace = Workspace::json(VISUALS);
    let run_id = workspace.create(&["--input", &workspace.input("{}")]);
    workspace.wait(&run_id);
    let (opened, path) = fake_opener(&workspace);

    // With `--no-open`, the paths print, and nothing opens.
    let args = ["--run-id", run_id.as_str(), "--no-open"];
    let run = workspace.command("visuals", &args).env("PATH", &path).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let paths: Vec<String> = serde_json::from_value(run.json()).unwrap();
    let visuals = workspace
        .src
        .join(".fico/runs")
        .join(&run_id)
        .join("visuals");
    let expected = [visuals.join("cost.html"), visuals.join("routes.html")];
    let expected: Vec<String> = expected.iter().map(|p| p.display().to_string()).collect();
    assert_eq!(paths, expected);
    assert!(std::path::Path::new(&paths[0]).is_file());
    assert_eq!(
        run.stderr(),
        format!("⏳ Getting the visuals of run `{run_id}`...\n")
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(!opened.exists());

    // Without it, each one opens once. The openers run side by side, so
    // they may record the paths in any order.
    let run = workspace
        .command("visuals", &["--run-id", &run_id])
        .env("PATH", &path)
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!(expected));
    let lines = || std::fs::read_to_string(&opened).unwrap_or_default();
    wait_until(|| lines().lines().count() >= 2);
    let mut lines: Vec<String> = lines().lines().map(str::to_owned).collect();
    lines.sort();
    assert_eq!(lines, expected);
}

#[test]
fn prints_the_visuals_without_a_browser() {
    let workspace = Workspace::json(VISUALS);
    let run_id = workspace.create(&["--input", &workspace.input("{}")]);
    workspace.wait(&run_id);
    // A `PATH` without an opener.
    let empty = workspace.path("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let run = workspace
        .command("visuals", &["--run-id", &run_id])
        .env("PATH", empty.to_str().unwrap())
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json().as_array().unwrap().len(), 2);
    let warnings = run
        .stderr()
        .lines()
        .filter(|line| line.starts_with("🚧 Warning: Could not open `"))
        .count();
    assert_eq!(warnings, 2, "{}", run.stderr());
}

#[test]
fn says_when_a_run_has_no_visuals() {
    let workspace = Workspace::json(ECHO);
    let run_id = workspace.create(&["--input", &workspace.input("{}")]);
    workspace.wait(&run_id);
    let run = workspace
        .command("visuals", &["--run-id", &run_id, "--no-open"])
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!([]));
    assert!(
        run.stderr()
            .ends_with(&format!("💡 Run `{run_id}` has no visuals.\n")),
        "{}",
        run.stderr()
    );
}

/// Reads the file `stderr` that a command started with [`Workspace::start`]
/// writes, once it holds `[step] one`, and checks that the command is still
/// following the run. Then lets the run go on, and returns the command's
/// output, with its stderr from the file.
fn follow(workspace: &Workspace, mut child: Child, stderr: &Path) -> (Value, String) {
    let read = || std::fs::read_to_string(stderr).unwrap();
    wait_until(|| read().contains("[step] one\n"));
    let so_far = read();
    assert!(so_far.ends_with("[step] one\n"), "{so_far}");
    assert!(matches!(child.try_wait(), Ok(None)), "{so_far}");
    std::fs::write(workspace.go(), "").unwrap();
    let output = child.wait_with_output().unwrap();
    let stderr = read();
    assert!(output.status.success(), "{stderr}");
    (serde_json::from_slice(&output.stdout).unwrap(), stderr)
}

#[test]
fn tails_the_logs_of_a_new_run() {
    let workspace = Workspace::json(ECHO);
    workspace.wait_for_go();
    let input = workspace.input("{}");
    let stderr = workspace.path("stderr.txt");
    // The lines print as the run writes them, raw, even with `--quiet`.
    let args = ["--input", input.as_str(), "--tail", "--quiet"];
    let child = workspace.start("create", &args, &stderr);
    let (created, stderr) = follow(&workspace, child, &stderr);
    assert!(created["run_id"].is_string(), "{created}");
    assert_eq!(stderr, "[step] one\ntwo [done]\n");
}

#[test]
fn tails_the_logs_of_a_run() {
    let workspace = Workspace::json(ECHO);
    workspace.wait_for_go();
    let run_id = workspace.create(&["--input", &workspace.input("{}")]);
    let stderr = workspace.path("stderr.txt");
    let child = workspace.start("logs", &["--run-id", &run_id, "-t"], &stderr);
    let (logs, stderr) = follow(&workspace, child, &stderr);
    assert_eq!(logs, json!({ "log": "[step] one\ntwo [done]\n" }));
    assert_eq!(
        stderr,
        format!("⏳ Following the logs of run `{run_id}`...\n[step] one\ntwo [done]\n")
    );
}

#[test]
fn tails_the_logs_then_saves_them_and_waits() {
    let workspace = Workspace::json(ECHO);
    let original = workspace.create(&["--input", &workspace.input("{}")]);
    workspace.wait(&original);
    let logs = workspace.path("logs.log");
    let logs_path = logs.to_str().unwrap();
    let args = [
        "--run-id",
        original.as_str(),
        "--tail",
        "--logs",
        logs_path,
        "--wait",
    ];
    let started = Instant::now();
    let run = workspace.command("clone", &args).run();
    // Only the tail waits for the poller's 1 s initial delay; the saving of
    // the logs and the wait check at once.
    assert!(
        started.elapsed() < Duration::from_millis(2500),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let result = run.json();
    let clone = result["id"].as_str().unwrap();
    assert_eq!(status(&result), "succeeded", "{result}");
    assert_eq!(std::fs::read_to_string(&logs).unwrap(), "solving\n");
    // The run is final once the logs are followed: nothing waits after.
    let stderr = run.stderr();
    assert!(
        stderr.contains(&format!(
            "✅ Cloned run `{clone}` from run `{original}`.\n⏳ Following the logs of run \
             `{clone}`...\nsolving\n✅ Saved the logs to `{logs_path}`.\n"
        )),
        "{stderr}"
    );
    assert!(!stderr.contains("Waiting for run"), "{stderr}");
}

#[test]
fn stops_tailing_after_the_timeout() {
    let workspace = Workspace::json(&format!("sleep 5\n{ECHO}"));
    let run_id = workspace.create(&["--input", &workspace.input("{}")]);
    let started = Instant::now();
    let args = ["--run-id", run_id.as_str(), "--tail", "--timeout", "1"];
    let run = workspace.command("logs", &args).run();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_fails(&run, "❌ Error: Stopped waiting: ");
}
