//! `fico docs`: the reference of every command, as one markdown page that
//! clap's own command tree builds.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::{self, PathBuf};

use clap::{Arg, Args, Command};
use serde_json::Value;

use crate::options::{self, Quiet};
use crate::{Error, Result, cli, message};

/// Generate the reference of the FICO CLI, in markdown.
///
/// Writes one markdown page with every command of the FICO CLI, as its
/// `--help` shows it: its description, usage, commands, arguments, options
/// and examples, with the options in tables. The page goes to stdout, as
/// markdown, not JSON, or to the file of `--output`.
#[derive(Args)]
#[command(
    // Its own `--output`, which writes the markdown, not the JSON result.
    args = [options::debug()],
    after_long_help = "\
Examples:

  - Print the reference on stdout.

      $ fico docs

  - Write the reference to `cli.md`.

      $ fico docs --output cli.md

  - Write it to `cli.md` too: `.md` is added when it is missing.

      $ fico docs --output cli
",
)]
pub(crate) struct Docs {
    /// Write the markdown to FILE instead of stdout. `.md` is added to FILE
    /// unless it ends with it.
    // Not `output`, the ID of the general option, which writes the JSON
    // result and is listed under "General".
    #[arg(
        id = "markdown_output",
        long = "output",
        short = 'o',
        value_name = "FILE"
    )]
    output: Option<PathBuf>,
    #[command(flatten)]
    quiet: Quiet,
}

impl Docs {
    /// Runs `fico docs`.
    pub(crate) fn run(self) -> Result<Value> {
        let page = markdown(cli::command());
        match self.output {
            None => {
                let mut stdout = io::stdout().lock();
                let written = stdout
                    .write_all(page.as_bytes())
                    .and_then(|()| stdout.flush());
                message::unless_closed(written).map_err(|e| {
                    Error::Failed(format!("Could not write the reference to stdout: {e}"))
                })?;
            }
            Some(file) => {
                let file = markdown_file(file)?;
                fs::write(&file, &page).map_err(|e| {
                    Error::Failed(format!(
                        "Could not write the reference to `{}`: {e}",
                        file.display()
                    ))
                })?;
                let text = format!("Saved the CLI reference to `{}`.", file.display());
                message::success(self.quiet.quiet, &text);
            }
        }
        // The markdown is the output: there is no JSON result.
        Ok(Value::Null)
    }
}

/// `file` with the `.md` extension: as it is when it ends with `.md`, in
/// any case, else with `.md` added, so `notes.txt` is `notes.txt.md`.
///
/// # Errors
///
/// A usage error when `file` names a directory: it ends with a path
/// separator or with `.` or `..`. Adding `.md` would name a hidden file in it.
fn markdown_file(file: PathBuf) -> Result<PathBuf> {
    let text = file.to_string_lossy();
    let last = text.rsplit(path::is_separator).next().unwrap_or_default();
    if text.is_empty()
        || text.ends_with(path::is_separator)
        || file.file_name().is_none()
        || last == "."
    {
        return Err(Error::Usage(format!(
            "`--output` needs a file name, such as `cli.md`, not `{text}`."
        )));
    }
    if file
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
    {
        return Ok(file);
    }
    let mut name = file.into_os_string();
    name.push(".md");
    Ok(PathBuf::from(name))
}

/// The reference of `root` and of every command under it that isn't
/// hidden, as markdown: the title, [`MADE_BY`](crate::commands::MADE_BY),
/// the table of contents, then a section per command, groups included,
/// depth first.
///
/// The root's epilog, the help's footer, is left out of its section: its
/// line follows the title instead.
pub(crate) fn markdown(root: Command) -> String {
    let mut root = root.after_long_help(None::<&str>);
    // Sets the commands' full names, such as `fico mcp serve`, and their
    // arguments' value names.
    root.build();
    let mut contents = String::new();
    let mut sections = String::new();
    walk(&mut root, 0, &mut contents, &mut sections);
    let made_by = crate::commands::MADE_BY;
    format!(
        "# FICO CLI Reference\n\n{made_by}\n\n{contents}\n{}\n",
        sections.trim_end()
    )
}

/// Appends the entry of `command` to `contents`, at `depth`, and its
/// section to `sections`, then those of its subcommands.
fn walk(command: &mut Command, depth: usize, contents: &mut String, sections: &mut String) {
    let name = full_name(command);
    let indent = "  ".repeat(depth);
    let _ = writeln!(contents, "{indent}- [`{name}`](#{})", anchor(&name));
    section(command, sections);
    for sub in command
        .get_subcommands_mut()
        .filter(|sub| !sub.is_hide_set())
    {
        walk(sub, depth + 1, contents, sections);
    }
}

/// Appends the section of `command` to `out`, in the order of its
/// `--help`: the description, the usage, the commands, the arguments, the
/// options under each of their headings, then the examples.
fn section(command: &mut Command, out: &mut String) {
    let _ = writeln!(out, "## `{}`\n", full_name(command));
    if let Some(about) = command.get_long_about().or(command.get_about()) {
        let _ = writeln!(out, "{}\n", prose(&about.to_string()));
    }
    let usage = command.render_usage().to_string();
    let usage = usage.trim();
    let usage: Vec<&str> = usage
        .strip_prefix("Usage:")
        .unwrap_or(usage)
        .lines()
        .map(str::trim)
        .collect();
    let _ = writeln!(out, "{}\n", fence(&usage.join("\n")));

    let commands: Vec<[String; 2]> = command
        .get_subcommands()
        .filter(|sub| !sub.is_hide_set())
        .map(|sub| {
            let link = format!("[`{}`](#{})", sub.get_name(), anchor(&full_name(sub)));
            let about = sub.get_about().map(ToString::to_string).unwrap_or_default();
            [link, about]
        })
        .collect();
    table(out, "Commands", "Command", &commands);

    let shown = |arg: &&Arg| !arg.is_hide_set() && !arg.is_hide_long_help_set();
    let arguments: Vec<[String; 2]> = command
        .get_positionals()
        .filter(shown)
        .map(|arg| [format!("`{arg}`"), description(arg)])
        .collect();
    table(out, "Arguments", "Argument", &arguments);

    // Options without a heading first, under "Options", as clap lists
    // them, then each heading in the order of its first option.
    let options: Vec<&Arg> = command
        .get_arguments()
        .filter(|arg| !arg.is_positional())
        .filter(shown)
        .collect();
    let mut headings: Vec<Option<&str>> = vec![None];
    for arg in &options {
        if !headings.contains(&arg.get_help_heading()) {
            headings.push(arg.get_help_heading());
        }
    }
    for heading in headings {
        let rows: Vec<[String; 2]> = options
            .iter()
            .filter(|arg| arg.get_help_heading() == heading)
            .map(|arg| [format!("`{}`", option_name(arg)), description(arg)])
            .collect();
        table(out, heading.unwrap_or("Options"), "Option", &rows);
    }

    if let Some(epilog) = command.get_after_long_help().or(command.get_after_help()) {
        examples(out, &epilog.to_string());
    }
}

/// The full name of `command`, such as `fico mcp serve`, once the root is
/// built.
fn full_name(command: &Command) -> String {
    command
        .get_bin_name()
        .unwrap_or(command.get_name())
        .to_owned()
}

/// The anchor of the heading `` `name` ``, as GitHub makes it: in lowercase,
/// with spaces as hyphens and without punctuation but `-` and `_`.
fn anchor(name: &str) -> String {
    name.chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

/// The name of the option `arg` in its table, as the help shows it, such
/// as `-o, --output <FILE>` or `--wait`.
fn option_name(arg: &Arg) -> String {
    match (arg.get_short(), arg.get_long()) {
        (Some(short), Some(_)) => format!("-{short}, {arg}"),
        _ => arg.to_string(),
    }
}

/// The description of `arg` in its table: its help, then whether it is
/// required, its default, its values and its env var, as the help shows
/// them.
fn description(arg: &Arg) -> String {
    let help = arg
        .get_long_help()
        .or(arg.get_help())
        .map(|help| help.to_string().trim().to_owned())
        .unwrap_or_default();
    let quoted = |values: Vec<String>| {
        values
            .iter()
            .map(|value| format!("`{value}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let takes_values = arg.get_action().takes_values();
    let mut extras = Vec::new();
    if arg.is_required_set() && !arg.is_positional() {
        extras.push("Required.".to_owned());
    }
    let defaults: Vec<String> = arg
        .get_default_values()
        .iter()
        .map(|value| value.to_string_lossy().into_owned())
        .collect();
    if takes_values && !arg.is_hide_default_value_set() && !defaults.is_empty() {
        extras.push(format!("Default: {}.", quoted(defaults)));
    }
    let values: Vec<String> = arg
        .get_possible_values()
        .iter()
        .filter(|value| !value.is_hide_set())
        .map(|value| value.get_name().to_owned())
        .collect();
    if takes_values && !arg.is_hide_possible_values_set() && !values.is_empty() {
        extras.push(format!("Values: {}.", quoted(values)));
    }
    if let Some(env) = arg.get_env()
        && !arg.is_hide_env_set()
    {
        extras.push(format!("Env: `{}`.", env.to_string_lossy()));
    }
    match (help.is_empty(), extras.is_empty()) {
        (_, true) => help,
        (true, false) => extras.join(" "),
        (false, false) => format!("{} {}", message::sentence(&help), extras.join(" ")),
    }
}

/// Appends the table `heading` to `out`, with a `column` and a
/// "Description" column, unless it has no `rows`.
fn table(out: &mut String, heading: &str, column: &str, rows: &[[String; 2]]) {
    if rows.is_empty() {
        return;
    }
    let _ = writeln!(out, "### {heading}\n");
    let _ = writeln!(out, "| {column} | Description |\n| --- | --- |");
    for [name, description] in rows {
        let _ = writeln!(out, "| {} | {} |", cell(name), cell(description));
    }
    out.push('\n');
}

/// `text` in a table cell: its `|` escaped, and its lines joined with
/// `<br>`, as a cell is one line.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', "<br>")
}

/// Appends the examples of an `epilog` to `out`: its first line, such as
/// `Examples:`, as a heading, and the rest as it is written, in a code
/// block.
fn examples(out: &mut String, epilog: &str) {
    let epilog = epilog.trim();
    let body = match epilog.split_once("\n\n") {
        Some((heading, body)) if !heading.contains('\n') && heading.ends_with(':') => {
            let _ = writeln!(out, "### {}\n", heading.trim_end_matches(':'));
            body
        }
        _ => epilog,
    };
    let _ = writeln!(out, "{}\n", fence(&dedent(body)));
}

/// `text`, a description, as markdown: its paragraphs as they are, but
/// each one whose lines are all indented, such as a JSON example, in a code
/// block, unless it is a list.
fn prose(text: &str) -> String {
    text.trim()
        .split("\n\n")
        .map(|block| {
            let indented = block.lines().all(|line| line.starts_with(' '));
            let list = block.trim_start().starts_with("- ");
            match indented && !list {
                true => fence(&dedent(block)),
                false => block.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// `text` in a `text` code block, whose fence is longer than any run of
/// backticks in it.
fn fence(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}text\n{text}\n{fence}")
}

/// `text` without its lines' common indent, and without blank lines around
/// it.
fn dedent(text: &str) -> String {
    let indent = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    text.lines()
        .map(|line| line.get(indent..).unwrap_or("").trim_end())
        .collect::<Vec<_>>()
        .join("\n")
        .trim_matches('\n')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_ending_in_md_is_kept() {
        for file in ["cli.md", "docs/cli.md", "CLI.MD", "cli.Md"] {
            assert_eq!(markdown_file(file.into()).unwrap(), PathBuf::from(file));
        }
    }

    #[test]
    fn md_is_added_to_any_other_file() {
        for (file, expected) in [
            ("cli", "cli.md"),
            ("docs/cli", "docs/cli.md"),
            ("notes.txt", "notes.txt.md"),
            ("cli.mdx", "cli.mdx.md"),
            ("cli.", "cli..md"),
        ] {
            assert_eq!(markdown_file(file.into()).unwrap(), PathBuf::from(expected));
        }
    }

    #[test]
    fn a_directory_or_an_empty_name_is_a_usage_error() {
        for file in ["", "docs/", "/", ".", "..", "docs/.", "docs/.."] {
            assert!(
                matches!(markdown_file(file.into()), Err(Error::Usage(_))),
                "{file:?}"
            );
        }
    }

    #[test]
    fn anchors_are_github_s() {
        assert_eq!(anchor("fico"), "fico");
        assert_eq!(
            anchor("fico decision platform input-set"),
            "fico-decision-platform-input-set"
        );
    }

    #[test]
    fn a_cell_is_one_line_with_its_pipes_escaped() {
        assert_eq!(cell("a | b\nc"), "a \\| b<br>c");
    }

    #[test]
    fn a_fence_is_longer_than_the_backticks_in_it() {
        assert_eq!(fence("a ```` b"), "`````text\na ```` b\n`````");
        assert_eq!(fence("`a`"), "```text\n`a`\n```");
    }

    #[test]
    fn an_indented_paragraph_is_a_code_block_unless_it_is_a_list() {
        let text = "A scenario:\n\n  {\n    \"id\": 1\n  }\n\n  - `id`: its ID.\n\nThe end.";
        assert_eq!(
            prose(text),
            "A scenario:\n\n```text\n{\n  \"id\": 1\n}\n```\n\n  - `id`: its ID.\n\nThe end."
        );
    }

    #[test]
    fn dedent_drops_the_common_indent() {
        assert_eq!(dedent("\n  - a\n\n      $ b\n"), "- a\n\n    $ b");
    }
}
