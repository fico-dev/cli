//! `fico decision init`, in a pseudo-terminal that answers its questions,
//! from an existing model: a `binary` workspace whose `main` is a shell
//! script, so that its local run needs neither a download nor `uv`.

#![cfg(unix)]

mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use support::{Fico, Run, temp_dir};

/// A model directory with the shell script `main` and an `input.json`.
fn model(script: &str) -> PathBuf {
    let dir = temp_dir("init-model");
    let main = dir.join("main");
    std::fs::write(&main, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&main, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.join("input.json"), "{\"hello\": \"world\"}\n").unwrap();
    dir
}

/// Runs the tutorial on the model in `dir`, up to the result of its local
/// run, then answers `more`.
fn tutorial(dir: &Path, more: &[(&str, &str)]) -> Run {
    let path = format!("{}\r", dir.display());
    let mut answers = vec![
        ("Welcome to the FICO CLI!", "\r"),
        // Existing model, the third.
        ("How do you want to start?", "\x1b[B\x1b[B\r"),
        // binary, the fourth.
        ("Which type (language)", "\x1b[B\x1b[B\x1b[B\r"),
        ("Which input and output content format", "\r"),
        ("What is the path to your existing model?", &path),
        ("Start a run of the local workspace", "\r"),
        ("Type the command that builds it", "\r"),
        ("Which file or directory holds the input", "\r"),
        ("Get the result of local run", "\r"),
    ];
    answers.extend_from_slice(more);
    Fico::new(&["decision", "init"])
        .env_remove("FICO_API_KEY")
        .run_in_terminal(&answers)
}

#[test]
fn stops_at_a_failed_local_run_with_the_end_of_its_logs() {
    let dir = model("echo 'the model broke' >&2\nexit 3");
    let run = tutorial(&dir, &[]);
    let stderr = run.stderr();
    assert_eq!(run.code(), Some(1), "{stderr}");
    assert_eq!(run.stdout(), "");
    assert!(stderr.contains("💡 The run's logs end with:"), "{stderr}");
    assert!(stderr.contains("    the model broke"), "{stderr}");
    let error = "❌ Error: Local run `local-";
    let at = stderr.find(error).expect(stderr);
    let rest = &stderr[at + error.len()..];
    let id = &rest[..rest.find('`').unwrap()];
    assert!(
        rest.contains(&format!(
            "` ended with status `failed`. Get its logs with `fico decision local run logs --src \
             {} --run-id local-{id}`.",
            dir.display()
        )),
        "{stderr}"
    );
    assert!(
        stderr.contains("The tutorial was not completed."),
        "{stderr}"
    );
    assert!(
        stderr.contains("- Get the result of the local run:"),
        "{stderr}"
    );
    // It stops there: no configuration, no sync, no end.
    assert!(!stderr.contains("Configure the FICO CLI"), "{stderr}");
    assert!(!stderr.contains("Happy optimizing!"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prints_nothing_on_stdout_when_it_ends() {
    let dir = model("cat");
    // No to the configuration, which ends the tutorial.
    let run = tutorial(&dir, &[("Configure the FICO CLI now?", "\x1b[A\r")]);
    let stderr = run.stderr();
    assert_eq!(run.code(), Some(0), "{stderr}");
    assert_eq!(run.stdout(), "");
    assert!(stderr.contains("\"hello\": \"world\""), "{stderr}");
    assert!(stderr.contains("✨ Happy optimizing!"), "{stderr}");
    assert!(!stderr.contains("The run's logs end with:"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prints_nothing_on_stdout_when_declined() {
    let run = Fico::new(&["decision", "init"])
        .run_in_terminal(&[("Welcome to the FICO CLI!", "\x1b[B\r")]);
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr()
            .contains("You can run `fico decision init` at any time"),
        "{}",
        run.stderr()
    );
}
