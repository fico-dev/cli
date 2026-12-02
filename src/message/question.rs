//! The questions, which dialoguer asks on stderr's terminal: yes/no, a
//! choice, a text and a secret.

use std::fmt;
use std::io::{self, IsTerminal};

use clap::builder::styling::{AnsiColor, Style};
use dialoguer::console::Term;
use dialoguer::theme::Theme;
use dialoguer::{Input, Password, Select};
use zeroize::Zeroizing;

use super::style::{colors, render, styled};
use crate::{Error, Result};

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

/// The prompt of a question: ❓ and the question, with its code styled as in
/// every other message.
fn prompt(question: &str) -> String {
    format!("❓ {}", render(question, colors()))
}

/// The answer of a question, as in nextmv-py's questionary style, as are
/// the pointer and the highlighted item.
const ANSWER: Style = AnsiColor::Magenta.on_default();
/// The pointer of a picker.
const POINTER: Style = AnsiColor::Magenta.on_default().bold();
/// The item under a picker's pointer.
const HIGHLIGHTED: Style = AnsiColor::Magenta.on_default().bold().underline();
/// A text question's default.
const DEFAULT: Style = AnsiColor::Cyan.on_default().bold();

/// How questions look, in the colors of nextmv-py's questionary style: the
/// prompt as it is, a text's default in bold cyan brackets unless it is
/// empty, then ` › ` and the answer in magenta once given, where
/// dialoguer's default theme adds `:`. A secret's answer shows as
/// `[hidden]`. A picker points at its item with a bold magenta `»`, and
/// that item is bold, underlined and magenta.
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
            Some(default) if !default.is_empty() => {
                let default = styled(DEFAULT, default);
                write!(f, "{prompt} [{default}] {} ", styled(POINTER, "›"))
            }
            _ => write!(f, "{prompt} {} ", styled(POINTER, "›")),
        }
    }

    fn format_password_prompt(&self, f: &mut dyn fmt::Write, prompt: &str) -> fmt::Result {
        write!(f, "{prompt} {} ", styled(POINTER, "›"))
    }

    fn format_input_prompt_selection(
        &self,
        f: &mut dyn fmt::Write,
        prompt: &str,
        selection: &str,
    ) -> fmt::Result {
        let pointer = styled(POINTER, "›");
        write!(f, "{prompt} {pointer} {}", styled(ANSWER, selection))
    }

    fn format_select_prompt_item(
        &self,
        f: &mut dyn fmt::Write,
        text: &str,
        active: bool,
    ) -> fmt::Result {
        match active {
            true => write!(f, "{} {}", styled(POINTER, "»"), styled(HIGHLIGHTED, text)),
            false => write!(f, "  {text}"),
        }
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
