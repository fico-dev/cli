//! The root command, `fico`, as clap builds it from the commands' derive
//! types: every command's `-h/--help`, the help's colors and width, the
//! general options under "General", and the env vars that win over the
//! command line.

use std::env;
use std::ffi::OsString;

use clap::builder::{TypedValueParser, ValueParser};
use clap::parser::ValueSource;
use clap::{Arg, ArgAction, ArgMatches, Command};

use crate::{commands, message};

/// Builds the root command, `fico`, with every subcommand, from the
/// commands' derive types.
///
/// Every command gets `-h/--help`, which prints its long help on stdout and
/// exits 0 before any other check, and every group needs a command: run
/// without one, it is a usage error.
pub(crate) fn command() -> Command {
    finish(commands::command(), true)
}

/// The ID of the `--profile` of `configuration create` and `configuration
/// delete`, which names the profile to write or delete, not the one to use.
/// A set `FICO_PROFILE` only fills it in when it is missing, as clap does,
/// so `FICO_PROFILE=prod fico configuration delete -p staging` deletes
/// `staging`; `env_first` and the warning skip it.
const TARGET_PROFILE: &str = "target_profile";

/// The IDs of the general options, which the help lists under
/// "General".
const GENERAL: [&str; 7] = [
    "version", "output", "quiet", "profile", "debug", "yes", "help",
];

/// The most columns that the help takes: it wraps at the terminal's width,
/// or at this one on a wider terminal, so that its text stays readable.
const HELP_WIDTH: usize = 80;

/// `command` and its subcommands, each with our `-h/--help`, which prints
/// the long help in the CLI's colors, wrapped at [`HELP_WIDTH`] at most, the
/// general options under "General", and without clap's help subcommand and
/// version flag; groups other than the root need a command.
fn finish(command: Command, root: bool) -> Command {
    let group = command.has_subcommands();
    command
        .styles(message::HELP)
        .max_term_width(HELP_WIDTH)
        .disable_help_flag(true)
        .disable_help_subcommand(true)
        .disable_version_flag(true)
        .subcommand_required(group && !root)
        .arg(
            Arg::new("help")
                .short('h')
                .long("help")
                .action(ArgAction::HelpLong)
                .help("Show this help and exit"),
        )
        .mut_args(|arg| match GENERAL.contains(&arg.get_id().as_str()) {
            true => env_first(arg.help_heading("General")),
            false => env_first(arg),
        })
        .mut_subcommands(|sub| finish(sub, false))
}

/// The value parser of an option with an env var, which takes the env var's
/// value when it is set, over the command line's: `inner` parses
/// whichever wins.
#[derive(Clone)]
struct EnvFirst<P> {
    /// The env var.
    env: OsString,
    /// The option's own parser.
    inner: P,
}

impl<P: TypedValueParser> TypedValueParser for EnvFirst<P> {
    type Value = P::Value;

    fn parse_ref(
        &self,
        cmd: &Command,
        arg: Option<&Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<Self::Value, clap::Error> {
        match env_value(&self.env) {
            Some(set) => self.inner.parse_ref(cmd, arg, &set),
            None => self.inner.parse_ref(cmd, arg, value),
        }
    }
}

/// The value of the env var `name`, unless it is unset, empty or blank, as
/// the SDK reads its own.
fn env_value(name: &std::ffi::OsStr) -> Option<OsString> {
    env::var_os(name).filter(|value| !value.to_string_lossy().trim().is_empty())
}

/// `arg` with its env var first, when it is an option with an env var
/// and a string or path value.
fn env_first(arg: Arg) -> Arg {
    let Some(env) = arg.get_env().map(ToOwned::to_owned) else {
        return arg;
    };
    if arg.get_id() == TARGET_PROFILE {
        return arg;
    }
    let parser = arg.get_value_parser().type_id();
    if parser == ValueParser::string().type_id() {
        let inner = clap::builder::StringValueParser::new();
        arg.value_parser(EnvFirst { env, inner })
    } else if parser == ValueParser::path_buf().type_id() {
        let inner = clap::builder::PathBufValueParser::new();
        arg.value_parser(EnvFirst { env, inner })
    } else {
        arg
    }
}

/// Warns, before the command runs, about each option of `command` that is
/// given on the command line and whose env var is set to another value,
/// which wins, such as `FICO_PROFILE` and `--profile`.
pub(crate) fn warn_env_overrides(command: &Command, matches: &ArgMatches, quiet: bool) {
    for arg in command.get_arguments() {
        let (Some(env), Some(long)) = (arg.get_env(), arg.get_long()) else {
            continue;
        };
        // An option that names its target, not what to use, keeps its value.
        if arg.get_id() == TARGET_PROFILE {
            continue;
        }
        // Flags, such as `--quiet`, only turn something on.
        if !matches!(arg.get_action(), ArgAction::Set | ArgAction::Append) {
            continue;
        }
        if matches.value_source(arg.get_id().as_str()) != Some(ValueSource::CommandLine) {
            continue;
        }
        let Some(set) = env_value(env) else {
            continue;
        };
        let given = matches
            .get_raw(arg.get_id().as_str())
            .into_iter()
            .flatten()
            .any(|value| value != set);
        if given {
            message::warning(
                quiet,
                &format!(
                    "`{}` is set, and its value differs from `--{long}`. This may cause \
                     unexpected behavior. The env var takes precedence.",
                    env.to_string_lossy()
                ),
            );
        }
    }
}
