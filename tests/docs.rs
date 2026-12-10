//! Tests for `fico docs`, through the `fico` binary: the reference on
//! stdout, or in the file of `--output`, with `.md` added when it is
//! missing.

mod support;

use std::fs;

use support::{Fico, temp_dir};

/// The reference that `fico docs` prints on stdout.
fn reference() -> String {
    let run = Fico::new(&["docs"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    run.stdout().to_owned()
}

#[test]
fn prints_the_reference_on_stdout_as_markdown() {
    let page = reference();
    assert!(
        page.starts_with("# FICO CLI Reference\n\nMade by FICO® with ❤️\n\n- [`fico`](#fico)\n"),
        "{page}"
    );
    assert!(page.ends_with("```\n"), "{page}");
    assert!(!page.ends_with("\n\n"), "{page}");
    // Plain text, even when colors are forced.
    let run = Fico::new(&["docs"]).env("CLICOLOR_FORCE", "1").run();
    assert_eq!(run.stdout(), page);
    assert!(!page.contains('\x1b'));
    // The root's footer follows the title, and only there.
    assert_eq!(page.matches("Made by FICO").count(), 1, "{page}");
}

#[test]
fn a_closed_stdout_is_not_an_error() {
    // The page is larger than a pipe's buffer, so its write always meets
    // the closed pipe.
    let run = Fico::new(&["docs"]).run_with_closed_stdout();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
}

#[test]
fn has_a_section_for_every_command_in_its_contents() {
    let page = reference();
    let entries: Vec<(&str, &str)> = page
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("- [`"))
        .filter_map(|entry| entry.strip_suffix(')'))
        .filter_map(|entry| entry.split_once("`](#"))
        .collect();
    let sections: Vec<&str> = page
        .lines()
        .filter_map(|line| line.strip_prefix("## `"))
        .filter_map(|line| line.strip_suffix('`'))
        .collect();
    let names: Vec<&str> = entries.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, sections);
    for (name, anchor) in entries {
        assert_eq!(anchor, name.replace(' ', "-"), "{name}");
    }
    for name in [
        "fico",
        "fico auth login",
        "fico decision platform input-set create",
        "fico decision platform sso domain delete",
        "fico docs",
        "fico mcp serve",
        "fico version",
    ] {
        assert!(sections.contains(&name), "{name}");
    }
    // Hidden commands are left out.
    assert!(!page.contains("fico decision local run execute"), "{page}");
}

#[test]
fn a_section_has_the_help_of_its_command_with_the_options_in_tables() {
    let page = reference();
    let start = page.find("## `fico mcp serve`\n").expect("the section");
    let end = start + page[start..].find("\n## ").expect("a next section");
    let section = &page[start..end];
    for text in [
        "## `fico mcp serve`\n\nStart the FICO MCP server.\n\nServes the operations",
        "```text\nfico mcp serve [OPTIONS]\n```\n",
        "### Options\n\n| Option | Description |\n| --- | --- |\n",
        "| `--port <PORT>` | Port to listen on. HTTP only. Default: `8080`. |\n",
        "| `--transport <TRANSPORT>` | How clients reach the server: its stdin and stdout, or \
         HTTP. Default: `stdio`. Values: `stdio`, `http`. |\n",
        "| `--read-only` | Advertise only the tools that read",
        "### General\n\n",
        "| `-p, --profile <PROFILE>` | Profile to use. Manage profiles with `fico \
         configuration`. Env: `FICO_PROFILE`. |\n",
        "| `-h, --help` | Show this help and exit |\n",
        "### Examples\n\n```text\n- Serve the tools on stdin and stdout, as an MCP client \
         starts it.\n\n    $ fico mcp serve\n",
    ] {
        assert!(section.contains(text), "{text}\n---\n{section}");
    }
    // A group lists its commands, each linked to its section.
    assert!(
        page.contains("| [`serve`](#fico-mcp-serve) | Start the FICO MCP server |\n"),
        "{page}"
    );
    // A required option says so.
    assert!(
        page.contains("| `-w, --workspace-id <WORKSPACE_ID>` | ID of the workspace. Required. Env: `FICO_WORKSPACE_ID`. |"),
        "{page}"
    );
}

#[test]
fn writes_the_reference_to_the_output_file_with_md_added_when_it_is_missing() {
    let page = reference();
    let dir = temp_dir("docs");
    for (given, written) in [
        ("cli.md", "cli.md"),
        ("CLI.MD", "CLI.MD"),
        ("reference", "reference.md"),
        ("notes.txt", "notes.txt.md"),
    ] {
        let given = dir.join(given);
        let written = dir.join(written);
        for flag in ["--output", "-o"] {
            let run = Fico::new(&["docs", flag, given.to_str().unwrap()]).run();
            assert_eq!(run.code(), Some(0), "{}", run.stderr());
            assert_eq!(run.stdout(), "");
            assert_eq!(
                run.stderr(),
                format!("✅ Saved the CLI reference to `{}`.\n", written.display())
            );
            assert_eq!(fs::read_to_string(&written).unwrap(), page);
            fs::remove_file(&written).unwrap();
        }
        assert!(!given.exists() || given == written, "{}", given.display());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn quiet_drops_the_saved_line() {
    let dir = temp_dir("docs-quiet");
    let file = dir.join("cli.md");
    let run = Fico::new(&["docs", "-o", file.to_str().unwrap(), "--quiet"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    assert_eq!(run.stderr(), "");
    assert!(file.exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_it_cannot_write_exits_1() {
    let dir = temp_dir("docs-missing");
    let file = dir.join("missing").join("cli.md");
    let run = Fico::new(&["docs", "-o", file.to_str().unwrap()]).run();
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    let expected = format!("Could not write the reference to `{}`: ", file.display());
    assert!(run.stderr().contains(&expected), "{}", run.stderr());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_directory_is_a_usage_error() {
    let dir = temp_dir("docs-directory");
    let given = format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR);
    let run = Fico::new(&["docs", "-o", &given]).run();
    assert_eq!(run.code(), Some(2));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("`--output` needs a file name"),
        "{}",
        run.stderr()
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_dir_all(dir).unwrap();
}
