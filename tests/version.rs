//! Tests for `fico version` and the root `--version/-v`, through the `fico`
//! binary.

use std::process::{Command, Output};

use serde_json::Value;

/// Runs `fico` with `args`.
fn fico(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fico"))
        .args(args)
        .output()
        .expect("fico runs")
}

fn stdout(output: &Output) -> &str {
    std::str::from_utf8(&output.stdout).expect("stdout is UTF-8")
}

fn stderr(output: &Output) -> &str {
    std::str::from_utf8(&output.stderr).expect("stderr is UTF-8")
}

#[test]
fn the_command_and_the_flags_print_the_same() {
    let version = fico(&["version"]);
    assert_eq!(version.status.code(), Some(0), "{}", stderr(&version));
    assert_eq!(stderr(&version), "");
    for flag in ["--version", "-v"] {
        let output = fico(&[flag]);
        assert_eq!(output.status.code(), Some(0), "{flag}: {}", stderr(&output));
        assert_eq!(stdout(&output), stdout(&version), "{flag}");
        assert_eq!(stderr(&output), "", "{flag}");
    }
}

#[test]
fn prints_the_commit_the_sdk_version_the_target_and_the_version() {
    let output = fico(&["version"]);
    let text = stdout(&output);
    let value: Value = serde_json::from_str(text).expect("stdout is JSON");
    let object = value.as_object().expect("stdout is a JSON object");
    let keys: Vec<&str> = object.keys().map(String::as_str).collect();
    assert_eq!(keys, ["commit", "sdk_version", "target", "version"]);
    assert_eq!(object["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(object["sdk_version"], fico_sdk::VERSION);
    for key in ["commit", "target"] {
        let field = object[key].as_str().expect("a string");
        assert!(!field.is_empty(), "{key} is empty");
    }
    // Pretty-printed with a 2-space indent, the keys in order, then a newline.
    assert_eq!(
        text,
        format!("{}\n", serde_json::to_string_pretty(&value).unwrap())
    );
    assert!(text.starts_with("{\n  \"commit\": "), "{text}");
}

#[test]
fn a_bare_fico_prints_the_help_and_exits_2() {
    let output = fico(&[]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout(&output), "");
    let help = stderr(&output);
    assert!(
        help.contains("The FICO® Command Line Interface (CLI)"),
        "{help}"
    );
    assert!(help.contains("Usage: fico"), "{help}");
}

#[test]
fn an_unknown_command_exits_2() {
    let output = fico(&["versio"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout(&output), "");
    assert!(stderr(&output).contains("versio"), "{}", stderr(&output));
}

#[test]
fn the_version_flag_is_on_the_root_only() {
    let output = fico(&["version", "-v"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout(&output), "");
}
