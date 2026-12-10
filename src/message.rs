//! What the CLI prints: the JSON result on stdout, and on stderr one
//! function per kind of message, each with its emoji, tables, log lines,
//! the banner, and the questions: yes/no, a choice, a text and a secret. A
//! command writes its text in full, ending it as it should; code in
//! backticks is styled. The kinds that `--quiet` drops take the command's
//! `quiet`; errors and questions always print. No state is kept here: there
//! are no global variables in the CLI.
//!
//! The colors are those of the Nextmv Python CLI, which Rich and Typer
//! draw: commands bold and reversed, values magenta, options and commands
//! of the help bold cyan, headings bold yellow, and JSON in Rich's colors.

use std::io::{self, Write};

use clap::builder::styling::AnsiColor;

mod banner;
mod json;
mod question;
mod style;
mod table;

pub(crate) use banner::banner;
pub(crate) use json::print_json;
pub(crate) use question::{can_ask, choice, confirmation, offer, secret, text};
pub(crate) use style::{HELP, epilog};
pub(crate) use table::{comparison_tables, header, table};

use style::{colors, render, styled};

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

/// `written`, the outcome of a write to stdout, as a success when the
/// reader closed stdout (a broken pipe), as `fico … | head` does once
/// `head` has its lines: the command did what it was asked.
pub(crate) fn unless_closed(written: io::Result<()>) -> io::Result<()> {
    match written {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        written => written,
    }
}

/// Writes `line` on stderr.
fn print(line: &str) {
    let _ = writeln!(anstream::stderr(), "{line}");
}

/// `text` ending as a sentence: with a final period unless it ends with
/// `.`, `!`, `?` or `…`.
pub(crate) fn sentence(text: &str) -> String {
    let text = text.trim_end();
    match text.chars().last() {
        None | Some('.' | '!' | '?' | '…') => text.to_owned(),
        Some(_) => format!("{text}."),
    }
}

/// `text` with its first letter in uppercase.
pub(crate) fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
