//! What the CLI prints: the JSON result on stdout, and on stderr one
//! function per kind of message, each with its emoji, tables, log lines,
//! and the questions: yes/no, a choice, a text and a secret. A command
//! writes its text in full, ending it as it should; code in backticks is
//! styled. The kinds that `--quiet` drops take the command's `quiet`;
//! errors and questions always print. No state is kept here: there are no
//! global variables in the CLI.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, IsTerminal, Write};

use anstream::{AutoStream, ColorChoice};
use clap::builder::styling::{AnsiColor, Style};
use comfy_table::{Attribute, Cell, Color, Table};
use dialoguer::console::Term;
use dialoguer::theme::Theme;
use dialoguer::{Input, Password, Select};
use fico_sdk::decision::{ComparisonValues, RunComparison};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::{Error, Result};

/// Prints `value` on stdout, pretty-printed with a 2-space indent and sorted
/// keys, then a newline.
///
/// # Errors
///
/// A failure when stdout can't be written, e.g. a closed pipe.
pub(crate) fn print_json(value: &Value) -> Result<()> {
    let mut stdout = io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, value)
        .map_err(io::Error::from)
        .and_then(|()| writeln!(stdout))
        .and_then(|()| stdout.flush())
        .map_err(|e| Error::Failed(format!("Could not write the result to stdout: {e}")))
}

/// Prints `emoji` and `text`, unless `quiet`: for the kinds without a
/// function of their own, such as ✨ tips and 🚀 done lines.
pub(crate) fn message(quiet: bool, emoji: &str, text: &str) {
    if !quiet {
        print(&format!("{emoji} {}", render(text, colors())));
    }
}

/// 💡 `text`: something for the user to know.
pub(crate) fn info(quiet: bool, text: &str) {
    message(quiet, "💡", text);
}

/// ⏳ `text`: what the command is doing.
pub(crate) fn in_progress(quiet: bool, text: &str) {
    message(quiet, "⏳", text);
}

/// ✅ `text`: what the command did.
pub(crate) fn success(quiet: bool, text: &str) {
    message(quiet, "✅", text);
}

/// 🚧 Warning: `text`, with "Warning:" in yellow.
pub(crate) fn warning(quiet: bool, text: &str) {
    if !quiet {
        let label = styled(AnsiColor::Yellow.on_default(), "Warning:");
        print(&format!("🚧 {label} {}", render(text, colors())));
    }
}

/// ❌ Error: `text`, with "Error:" in red. Errors print even with
/// `--quiet`.
pub(crate) fn error(text: &str) {
    let label = styled(AnsiColor::Red.on_default(), "Error:");
    print(&format!("❌ {label} {}", render(text, colors())));
}

/// A log line that `--tail` follows, on stderr as it is: never
/// styled or read as markup, with whatever escape codes the run wrote, and
/// printed even with `--quiet`. The caller adds what goes before it,
/// such as a platform line's `[<timestamp>] `.
pub(crate) fn log_line(line: &str) {
    let _ = writeln!(io::stderr(), "{line}");
}

/// `text` indented by 4 spaces, unless `quiet`: the detail lines under a
/// message.
pub(crate) fn indented(quiet: bool, text: &str) {
    if !quiet {
        print(&format!("    {}", render(text, colors())));
    }
}

/// `text` as it is, unless `quiet`: what a program wrote, such as a line
/// of push's build command, whose backticks are not code.
pub(crate) fn raw(quiet: bool, text: &str) {
    if !quiet {
        print(text);
    }
}

/// Prints a line of a run's logs that `--tail` streams:
/// `[<timestamp>] <line>`, or the line alone when it has no timestamp, as
/// local logs don't. It is printed raw, with no styling, and even with
/// `--quiet`, which never drops logs asked for. The line's own
/// newline is dropped, since this prints one.
pub(crate) fn log(timestamp: Option<&str>, line: &str) {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    match timestamp {
        Some(timestamp) => print(&format!("[{timestamp}] {line}")),
        None => print(line),
    }
}

/// `bytes` as a readable size in binary units, with two decimals: `512 B`,
/// `1.50 KiB`, `12.35 MiB` or `2.00 GiB`.
pub(crate) fn format_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;
    let size = bytes as f64;
    match bytes {
        ..KIB => format!("{bytes} B"),
        KIB..MIB => format!("{:.2} KiB", size / KIB as f64),
        MIB..GIB => format!("{:.2} MiB", size / MIB as f64),
        GIB.. => format!("{:.2} GiB", size / GIB as f64),
    }
}

/// Prints `table` on stderr, unless `quiet`. comfy-table draws it,
/// and colors it when stderr gets colors, the same rule as every message.
pub(crate) fn table(quiet: bool, table: Table) {
    if quiet {
        return;
    }
    for line in table_lines(table) {
        print(&line);
    }
}

/// Prints the tables of a run comparison on stderr, unless `quiet`:
/// Information, Metadata, then Metrics and Options when the runs have any,
/// each after a rule and under its title. Each run has a column, in the
/// order of `run_ids`. The rows whose values differ are italic yellow,
/// except in Information.
pub(crate) fn comparison_tables(quiet: bool, comparison: &RunComparison) {
    if quiet {
        return;
    }
    let sections = [
        ("Information", "Field", Some(&comparison.information), false),
        ("Metadata", "Field", Some(&comparison.metadata), true),
        ("Metrics", "Metric", comparison.metrics.as_ref(), true),
        ("Options", "Option", comparison.options.as_ref(), true),
    ];
    for (title, first_column, fields, highlight) in sections {
        // Metrics and Options are left out when the runs have none.
        let Some(fields) = fields.filter(|fields| first_column == "Field" || !fields.is_empty())
        else {
            continue;
        };
        let table = comparison_table(first_column, &comparison.run_ids, fields, highlight);
        let lines = table_lines(table);
        // The table's top border has no styles, so its width is its length.
        let width = lines.first().map_or(0, |line| line.chars().count());
        print(&styled(RULE, &"─".repeat(width)));
        print(&styled(TITLE, title));
        for line in lines {
            print(&line);
        }
    }
}

/// The table of one section of a run comparison: `first_column` and a
/// column per run, a row per field, with the rows that differ italic yellow
/// when `highlight`.
fn comparison_table(
    first_column: &str,
    run_ids: &[String],
    fields: &BTreeMap<String, ComparisonValues>,
    highlight: bool,
) -> Table {
    let mut table = Table::new();
    let header = std::iter::once(first_column).chain(run_ids.iter().map(String::as_str));
    table.set_header(header.map(|text| Cell::new(text).fg(Color::Cyan)));
    for (field, compared) in fields {
        let values = run_ids.iter().map(|run_id| {
            compared
                .values
                .get(run_id)
                .map(cell_text)
                .unwrap_or_default()
        });
        let cells = std::iter::once(field.clone()).chain(values).map(Cell::new);
        match highlight && compared.has_differences {
            true => table
                .add_row(cells.map(|cell| cell.fg(Color::Yellow).add_attribute(Attribute::Italic))),
            false => table.add_row(cells),
        };
    }
    table
}

/// A compared value as a cell's text: a string as it is, anything else as
/// compact JSON.
fn cell_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}

/// The lines of `table`, drawn with the `UTF8_FULL_CONDENSED` box, and
/// colored when stderr gets colors.
fn table_lines(mut table: Table) -> Vec<String> {
    table.load_style(comfy_table::presets::UTF8_FULL_CONDENSED);
    match colors() {
        true => table.force_no_tty().enforce_styling(),
        false => table.force_no_tty(),
    };
    table.lines().collect()
}

/// Whether the CLI can ask questions: stdin and stderr are terminals.
pub(crate) fn can_ask() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

/// Asks the yes/no `question`, with No preselected, and returns whether the
/// answer is Yes. With `yes` (`--yes`), it doesn't ask.
///
/// # Errors
///
/// A failure without a terminal and without `--yes`, and
/// `Interrupted` for Ctrl-C.
pub(crate) async fn confirmation(question: &str, yes: bool) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    if !can_ask() {
        return Err(Error::Failed(
            "This needs a confirmation, and there is no terminal to ask in. Use `--yes` to \
             confirm."
                .to_owned(),
        ));
    }
    let question = question.to_owned();
    ask(move |term| {
        Select::with_theme(&QuestionTheme)
            .with_prompt(prompt(&question))
            .items(["No", "Yes"])
            .default(0)
            .interact_on_opt(term)
            .map(|choice| choice == Some(1))
    })
    .await
}

/// Asks the yes/no `question`, with Yes preselected, and returns whether
/// the answer is Yes: an offer to do something, such as a step of `decision
/// init`, not a delete confirmation, whose default is No. Ask only
/// when [`can_ask`].
///
/// # Errors
///
/// A failure when there is no terminal, and `Interrupted` for Ctrl-C.
pub(crate) async fn offer(question: &str) -> Result<bool> {
    let items = vec!["No".to_owned(), "Yes".to_owned()];
    Ok(choice(question, items, 1).await? == 1)
}

/// Asks `question` with a picker of `items`, `default` preselected, and
/// returns the index of the answer. Ask only when [`can_ask`].
///
/// # Errors
///
/// A failure when there is no terminal, and `Interrupted` for Ctrl-C.
pub(crate) async fn choice(question: &str, items: Vec<String>, default: usize) -> Result<usize> {
    let question = question.to_owned();
    ask(move |term| {
        Select::with_theme(&QuestionTheme)
            .with_prompt(prompt(&question))
            .items(&items)
            .default(default)
            .interact_on(term)
    })
    .await
}

/// Asks `question` for a text, typed, with `default` shown, and returns the
/// answer, or `default` when the answer is empty. Ask only when
/// [`can_ask`].
///
/// # Errors
///
/// A failure when there is no terminal, and `Interrupted` for Ctrl-C.
pub(crate) async fn text(question: &str, default: &str) -> Result<String> {
    let question = question.to_owned();
    let default = default.to_owned();
    ask(move |term| {
        Input::with_theme(&QuestionTheme)
            .with_prompt(prompt(&question))
            .default(default)
            .interact_text_on(term)
    })
    .await
}

/// Asks `question` for a secret, typed hidden, and returns the answer as
/// it is, possibly empty, zeroized when dropped. Ask only when
/// [`can_ask`].
///
/// # Errors
///
/// A failure when there is no terminal, and `Interrupted` for Ctrl-C.
pub(crate) async fn secret(question: &str) -> Result<Zeroizing<String>> {
    let question = question.to_owned();
    #[cfg(unix)]
    let _restore = RestoreTerminal::save();
    ask(move |term| {
        Password::with_theme(&QuestionTheme)
            .with_prompt(prompt(&question))
            .allow_empty_password(true)
            .interact_on(term)
            .map(Zeroizing::new)
    })
    .await
}

/// The terminal's settings before a hidden question, put back when the
/// question ends or its future is dropped. The question turns echo off
/// until it reads a line, and Ctrl-C drops its future while it waits, which
/// would leave echo off in shells that don't reset the terminal, such as
/// bash.
#[cfg(unix)]
struct RestoreTerminal(Option<rustix::termios::Termios>);

#[cfg(unix)]
impl RestoreTerminal {
    /// The settings of stdin's terminal, which the question reads.
    fn save() -> RestoreTerminal {
        RestoreTerminal(rustix::termios::tcgetattr(io::stdin()).ok())
    }
}

#[cfg(unix)]
impl Drop for RestoreTerminal {
    fn drop(&mut self) {
        if let Some(termios) = &self.0 {
            let now = rustix::termios::OptionalActions::Now;
            let _ = rustix::termios::tcsetattr(io::stdin(), now, termios);
        }
    }
}

/// Writes `line` on stderr.
fn print(line: &str) {
    let _ = writeln!(anstream::stderr(), "{line}");
}

/// Options and commands in messages.
const BOLD: Style = Style::new().bold();
/// IDs, values and paths in messages.
const VALUE: Style = AnsiColor::Magenta.on_default();
/// The rule before each table of a run comparison.
const RULE: Style = AnsiColor::Magenta.on_default();
/// The title of each table of a run comparison.
const TITLE: Style = AnsiColor::Magenta.on_default().bold();

/// `text` with its backtick spans styled and their backticks dropped:
/// options (`` `--wait` ``) and commands (`` `fico …` ``) bold, other code
/// magenta. Without colors, it is left as it is.
fn render(text: &str, colored: bool) -> String {
    let pieces: Vec<&str> = text.split('`').collect();
    if !colored || pieces.len().is_multiple_of(2) {
        return text.to_owned();
    }
    let mut out = String::new();
    for (i, piece) in pieces.iter().enumerate() {
        if i % 2 == 0 {
            out.push_str(piece);
        } else if piece.starts_with("--") || *piece == "fico" || piece.starts_with("fico ") {
            out.push_str(&paint(BOLD, piece));
        } else {
            out.push_str(&paint(VALUE, piece));
        }
    }
    out
}

/// `text` in `style`, when stderr has colors.
fn styled(style: Style, text: &str) -> String {
    match colors() {
        true => paint(style, text),
        false => text.to_owned(),
    }
}

/// `text` in `style`.
fn paint(style: Style, text: &str) -> String {
    format!("{}{text}{}", style.render(), style.render_reset())
}

/// Whether stderr gets colors: it is a terminal, `NO_COLOR` is unset or
/// empty, and `TERM` is not `dumb`, or `CLICOLOR_FORCE` is set.
fn colors() -> bool {
    AutoStream::choice(&io::stderr()) != ColorChoice::Never
}

/// The prompt of a question: ❓ and the question, with its code styled as in
/// every other message.
fn prompt(question: &str) -> String {
    format!("❓ {}", render(question, colors()))
}

/// How questions look: the prompt as it is, a text's default in brackets
/// unless it is empty, then ` › ` and the answer once given, where
/// dialoguer's default theme adds `:`. A secret's answer shows as
/// `[hidden]`.
struct QuestionTheme;

impl Theme for QuestionTheme {
    fn format_prompt(&self, f: &mut dyn fmt::Write, prompt: &str) -> fmt::Result {
        write!(f, "{prompt}")
    }

    fn format_input_prompt(
        &self,
        f: &mut dyn fmt::Write,
        prompt: &str,
        default: Option<&str>,
    ) -> fmt::Result {
        match default {
            Some(default) if !default.is_empty() => write!(f, "{prompt} [{default}] › "),
            _ => write!(f, "{prompt} › "),
        }
    }

    fn format_password_prompt(&self, f: &mut dyn fmt::Write, prompt: &str) -> fmt::Result {
        write!(f, "{prompt} › ")
    }

    fn format_input_prompt_selection(
        &self,
        f: &mut dyn fmt::Write,
        prompt: &str,
        selection: &str,
    ) -> fmt::Result {
        write!(f, "{prompt} › {selection}")
    }
}

/// Runs the question `prompt` on stderr's terminal, off the runtime's
/// thread, so that Ctrl-C can still stop the command. The cursor is shown
/// again when it fails.
async fn ask<T: Send + 'static>(
    prompt: impl FnOnce(&Term) -> dialoguer::Result<T> + Send + 'static,
) -> Result<T> {
    let answer = tokio::task::spawn_blocking(move || {
        let term = Term::stderr();
        let answer = prompt(&term);
        if answer.is_err() {
            let _ = term.show_cursor();
        }
        answer
    })
    .await;
    match answer {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(e)) => Err(question_error(e)),
        Err(e) => Err(Error::Failed(format!("Could not ask the question: {e}"))),
    }
}

/// The error of a question that failed. Ctrl-C reaches a picker as the key
/// it reads in raw mode, which `console` returns as `Interrupted`: that is
/// Ctrl-C, not a failure.
fn question_error(error: dialoguer::Error) -> Error {
    let dialoguer::Error::IO(error) = error;
    match error.kind() {
        io::ErrorKind::Interrupted => Error::Interrupted,
        _ => Error::Failed(format!("Could not ask the question: {error}")),
    }
}
