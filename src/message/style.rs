//! The styles of what the CLI prints, in the colors of the Nextmv Python
//! CLI, which Rich and Typer draw: the code in backticks of messages, the
//! help's colors and its epilog, and whether stderr gets colors at all.

use std::io;

use anstream::{AutoStream, ColorChoice};
use clap::builder::StyledStr;
use clap::builder::styling::{AnsiColor, Style, Styles};

/// Commands in messages, as Rich's `[code]`: bold and reversed.
const CODE: Style = Style::new().bold().invert();
/// Options in messages, as in the help: bold cyan.
const OPTION: Style = AnsiColor::Cyan.on_default().bold();
/// IDs, values and paths in messages.
const VALUE: Style = AnsiColor::Magenta.on_default();
/// Text that matters less: the help's epilog.
const FAINT: Style = Style::new().dimmed().italic();

/// The help's colors, as Typer draws nextmv-py's: headings bold yellow,
/// commands and options bold cyan, placeholders yellow, and defaults and
/// env vars dim.
pub(crate) const HELP: Styles = Styles::styled()
    .header(AnsiColor::Yellow.on_default().bold())
    .usage(AnsiColor::Yellow.on_default().bold())
    .literal(AnsiColor::Cyan.on_default().bold())
    .placeholder(AnsiColor::Yellow.on_default())
    .error(AnsiColor::Red.on_default().bold())
    .valid(AnsiColor::Green.on_default().bold())
    .invalid(AnsiColor::Yellow.on_default().bold())
    .context(Style::new().dimmed())
    .context_value(AnsiColor::Yellow.on_default().dimmed());

/// The help's epilog, `text`, each of its lines dim and italic. clap drops
/// the styles when the help gets no colors.
pub(crate) fn epilog(text: &str) -> StyledStr {
    let lines: Vec<String> = text
        .lines()
        .map(|line| match line.is_empty() {
            true => String::new(),
            false => paint(FAINT, line),
        })
        .collect();
    StyledStr::from(lines.join("\n"))
}

/// `text` with its backtick spans styled and their backticks dropped:
/// commands (`` `fico …` ``) bold and reversed, options (`` `--wait` ``)
/// bold cyan, other code magenta. Without colors, it is left as it is.
pub(super) fn render(text: &str, colored: bool) -> String {
    let pieces: Vec<&str> = text.split('`').collect();
    if !colored || pieces.len().is_multiple_of(2) {
        return text.to_owned();
    }
    let mut out = String::new();
    for (i, piece) in pieces.iter().enumerate() {
        if i % 2 == 0 {
            out.push_str(piece);
        } else if *piece == "fico" || piece.starts_with("fico ") {
            out.push_str(&paint(CODE, piece));
        } else if piece.starts_with("--") {
            out.push_str(&paint(OPTION, piece));
        } else {
            out.push_str(&paint(VALUE, piece));
        }
    }
    out
}

/// `text` in `style`, when stderr has colors.
pub(super) fn styled(style: Style, text: &str) -> String {
    match colors() {
        true => paint(style, text),
        false => text.to_owned(),
    }
}

/// `text` in `style`.
pub(super) fn paint(style: Style, text: &str) -> String {
    format!("{}{text}{}", style.render(), style.render_reset())
}

/// Whether stderr gets colors: it is a terminal, `NO_COLOR` is unset or
/// empty, and `TERM` is not `dumb`, or `CLICOLOR_FORCE` is set.
pub(super) fn colors() -> bool {
    AutoStream::choice(&io::stderr()) != ColorChoice::Never
}
