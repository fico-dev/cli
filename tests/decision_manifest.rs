//! `fico decision manifest init` and `validate`, through the `fico` binary,
//! in a temporary directory, with a temporary `FICO_HOME` and no terminal,
//! so they ask nothing.

mod support;

use std::path::Path;

use fico_sdk::decision::manifest::{self, ManifestInitParams};
use fico_sdk::decision::{ContentFormat, ManifestType};
use serde_json::json;
use support::{Fico, temp_dir};

/// `fico decision manifest <args>`, run in `dir`.
fn manifest(dir: &Path, args: &[&str]) -> support::Run {
    let mut argv = vec!["decision", "manifest"];
    argv.extend(args);
    Fico::new(&argv).current_dir(dir).run()
}

/// The `workspace.yaml` that the SDK writes for `params`, as text.
fn sample(params: ManifestInitParams) -> String {
    let dir = temp_dir("manifest-sample");
    let params = ManifestInitParams {
        workspace_dir: Some(dir.clone()),
        ..params
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let path = runtime.block_on(manifest::init(params)).unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    text
}

#[test]
fn init_writes_the_default_sample_without_asking() {
    let dir = temp_dir("manifest-init");
    let run = manifest(&dir, &["init"]);
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    // The path as the SDK builds it, with the platform's separator.
    let printed = Path::new(".").join("workspace.yaml");
    assert_eq!(run.json(), json!({ "result": printed }));
    assert_eq!(
        run.stderr(),
        format!(
            "✅ `python`, `json` manifest initialized at `{}`, with options.\n",
            printed.display()
        )
    );
    let written = std::fs::read_to_string(dir.join("workspace.yaml")).unwrap();
    assert_eq!(written, sample(ManifestInitParams::default()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn init_writes_the_sample_of_its_options_into_a_new_directory() {
    let dir = temp_dir("manifest-init-options");
    let target = dir.join("a");
    let run = manifest(
        &dir,
        &[
            "init",
            "--manifest-type",
            "go",
            "--content-format",
            "multi-file",
            "--no-with-options",
            "--workspace-dir",
            target.to_str().unwrap(),
        ],
    );
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let path = target.join("workspace.yaml");
    assert_eq!(run.json(), json!({ "result": path }));
    assert_eq!(
        run.stderr(),
        format!(
            "✅ `go`, `multi-file` manifest initialized at `{}`, without options.\n",
            path.display()
        )
    );
    let expected = sample(ManifestInitParams {
        manifest_type: ManifestType::Go,
        content_format: ContentFormat::MultiFile,
        with_options: false,
        ..ManifestInitParams::default()
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn init_replaces_a_manifest_only_with_overwrite() {
    let dir = temp_dir("manifest-init-overwrite");
    let path = dir.join("workspace.yaml");
    std::fs::write(&path, "files: [main.py]\n").unwrap();
    let run = manifest(&dir, &["init"]);
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!(
            "❌ Error: `{}` already exists. Use `--overwrite` to replace it.\n",
            Path::new(".").join("workspace.yaml").display()
        )
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "files: [main.py]\n"
    );

    let run = manifest(&dir, &["init", "--overwrite"]);
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        sample(ManifestInitParams::default())
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn init_rejects_bad_options_as_usage_errors() {
    let dir = temp_dir("manifest-init-usage");
    for (args, error) in [
        (
            &["--with-options", "--no-with-options"][..],
            "error: the argument '--with-options' cannot be used with '--no-with-options'",
        ),
        (
            &["--content-format", "xml"][..],
            "error: invalid value 'xml' for '--content-format <FORMAT>'",
        ),
        (
            &["--manifest-type", "rust"][..],
            "error: invalid value 'rust' for '--manifest-type <TYPE>'",
        ),
    ] {
        let mut argv = vec!["init"];
        argv.extend(args);
        let run = manifest(&dir, &argv);
        assert_eq!(run.code(), Some(2), "{args:?}");
        assert_eq!(run.stdout(), "", "{args:?}");
        assert!(run.stderr().starts_with(error), "{}", run.stderr());
    }
    assert!(!dir.join("workspace.yaml").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn validate_prints_the_manifest_with_its_defaults() {
    let dir = temp_dir("manifest-validate");
    let init = [
        "init",
        "--manifest-type",
        "go",
        "--content-format",
        "multi-file",
    ];
    assert_eq!(manifest(&dir, &init).code(), Some(0));
    let run = manifest(&dir, &["validate"]);
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.stderr(),
        "⏳ Validating the manifest...\n✅ The manifest is valid.\n"
    );
    let manifest = run.json();
    assert_eq!(manifest["type"], "binary");
    assert_eq!(manifest["files"], json!(["main"]));
    assert_eq!(manifest["configuration"]["content"]["format"], "multi-file");
    assert_eq!(
        manifest["configuration"]["content"]["multi-file"]["input"]["path"],
        "inputs"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn validate_fails_on_a_missing_or_invalid_manifest() {
    let dir = temp_dir("manifest-validate-errors");
    let run = manifest(&dir, &["validate", "--workspace-dir", "empty"]);
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!(
            "⏳ Validating the manifest...\n❌ Error: Could not access `{}`.\n",
            Path::new("empty").join("workspace.yaml").display()
        )
    );

    std::fs::write(dir.join("workspace.yaml"), "type: python\nfiles: []\n").unwrap();
    let run = manifest(&dir, &["validate"]);
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert_eq!(
        run.stderr(),
        format!(
            "⏳ Validating the manifest...\n❌ Error: Invalid manifest `{}`: `files` must list \
             at least one file.\n",
            Path::new(".").join("workspace.yaml").display()
        )
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn output_and_quiet_apply_to_both_commands() {
    let dir = temp_dir("manifest-output");
    let result = dir.join("result.json");
    let file = result.to_str().unwrap();
    let saved = || -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(&result).unwrap()).unwrap()
    };
    let saved_line = format!("✅ Saved the result to `{file}`.\n");

    let run = manifest(&dir, &["init", "--output", file]);
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(run.stderr().ends_with(&saved_line), "{}", run.stderr());
    let printed = Path::new(".").join("workspace.yaml");
    assert_eq!(saved(), json!({ "result": printed }));

    let run = manifest(&dir, &["validate", "--output", file]);
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert!(run.stderr().ends_with(&saved_line), "{}", run.stderr());
    assert_eq!(saved()["type"], "python");

    for args in [&["init", "--overwrite"][..], &["validate"][..]] {
        let mut argv = args.to_vec();
        argv.extend(["--output", file, "--quiet"]);
        let run = manifest(&dir, &argv);
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
        assert_eq!(run.stdout(), "", "{args:?}");
        assert_eq!(run.stderr(), "", "{args:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
