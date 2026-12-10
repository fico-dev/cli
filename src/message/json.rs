//! The JSON result on stdout, in Rich's JSON colors on a terminal.

use std::io::{self, IsTerminal, Write};

use anstream::{AutoStream, ColorChoice};
use clap::builder::styling::{AnsiColor, Style};
use serde_json::Value;

use super::style::paint;
use crate::{Error, Result};

/// Prints `value` on stdout, pretty-printed with a 2-space indent and sorted
/// keys, then a newline. On a terminal that gets colors, it is in Rich's
/// JSON colors, as nextmv-py prints it; a pipe or a file always gets plain
/// JSON, even with `CLICOLOR_FORCE`, so that `fico … | jq` works.
///
/// # Errors
///
/// A failure when stdout can't be written, but not when its reader closed
/// it, as `fico … | head` does.
pub(crate) fn print_json(value: &Value) -> Result<()> {
    let colored =
        io::stdout().is_terminal() && AutoStream::choice(&io::stdout()) != ColorChoice::Never;
    let written = match colored {
        true => {
            let mut text = String::new();
            colored_json(&mut text, value, 0);
            let mut stdout = anstream::stdout().lock();
            writeln!(stdout, "{text}").and_then(|()| stdout.flush())
        }
        false => {
            let mut stdout = io::stdout().lock();
            serde_json::to_writer_pretty(&mut stdout, value)
                .map_err(io::Error::from)
                .and_then(|()| writeln!(stdout))
                .and_then(|()| stdout.flush())
        }
    };
    super::unless_closed(written)
        .map_err(|e| Error::Failed(format!("Could not write the result to stdout: {e}")))
}

/// Object keys in JSON: bold blue.
const JSON_KEY: Style = AnsiColor::Blue.on_default().bold();
/// Strings in JSON: green.
const JSON_STRING: Style = AnsiColor::Green.on_default();
/// Numbers in JSON: bold cyan.
const JSON_NUMBER: Style = AnsiColor::Cyan.on_default().bold();
/// `true` in JSON: italic bright green.
const JSON_TRUE: Style = AnsiColor::BrightGreen.on_default().italic();
/// `false` in JSON: italic bright red.
const JSON_FALSE: Style = AnsiColor::BrightRed.on_default().italic();
/// `null` in JSON: italic magenta.
const JSON_NULL: Style = AnsiColor::Magenta.on_default().italic();
/// Brackets and braces in JSON: bold.
const JSON_BRACE: Style = Style::new().bold();

/// Appends `value` to `out` as `serde_json`'s pretty printer writes it, at
/// `indent` levels of 2 spaces, with each token in its color.
fn colored_json(out: &mut String, value: &Value, indent: usize) {
    let pad = |out: &mut String, level: usize| out.push_str(&"  ".repeat(level));
    match value {
        Value::Null => out.push_str(&paint(JSON_NULL, "null")),
        Value::Bool(true) => out.push_str(&paint(JSON_TRUE, "true")),
        Value::Bool(false) => out.push_str(&paint(JSON_FALSE, "false")),
        Value::Number(number) => out.push_str(&paint(JSON_NUMBER, &number.to_string())),
        Value::String(_) => out.push_str(&paint(JSON_STRING, &value.to_string())),
        Value::Array(items) if items.is_empty() => out.push_str(&paint(JSON_BRACE, "[]")),
        Value::Object(fields) if fields.is_empty() => out.push_str(&paint(JSON_BRACE, "{}")),
        Value::Array(items) => {
            out.push_str(&paint(JSON_BRACE, "["));
            for (i, item) in items.iter().enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                pad(out, indent + 1);
                colored_json(out, item, indent + 1);
            }
            out.push('\n');
            pad(out, indent);
            out.push_str(&paint(JSON_BRACE, "]"));
        }
        Value::Object(fields) => {
            out.push_str(&paint(JSON_BRACE, "{"));
            for (i, (key, field)) in fields.iter().enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                pad(out, indent + 1);
                let key = Value::String(key.clone()).to_string();
                out.push_str(&paint(JSON_KEY, &key));
                out.push_str(": ");
                colored_json(out, field, indent + 1);
            }
            out.push('\n');
            pad(out, indent);
            out.push_str(&paint(JSON_BRACE, "}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::colored_json;

    /// The colored JSON is the plain JSON once its styles are dropped.
    #[test]
    fn colored_json_is_the_pretty_json() {
        let value = json!({
            "empty": {"array": [], "object": {}},
            "escaped": "a \"quote\", a\nnewline and ❤️",
            "list": [1, -2.5, 1e100, true, false, null, [{"nested": "yes"}]],
            "nothing": null,
        });
        let mut colored = String::new();
        colored_json(&mut colored, &value, 0);
        assert!(colored.contains('\u{1b}'), "{colored:?}");
        let plain = anstream::adapter::strip_str(&colored).to_string();
        assert_eq!(plain, serde_json::to_string_pretty(&value).unwrap());
    }
}
