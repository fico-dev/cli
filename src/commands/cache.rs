//! `fico cache`: the cache of the Python dependencies that push bundles.

use clap::{Args, Subcommand};
use fico_sdk::{cache, config};
use serde_json::{Value, json};

use crate::Result;
use crate::commands;
use crate::message;
use crate::options::{self, Quiet, Yes};

/// Manage the cache used for FICO operations.
///
/// The cache holds the Python dependencies that `fico decision platform
/// workspace push` bundles, so that later pushes reuse them. It lives in
/// `cache/deps` in the FICO home, `$HOME/.fico` or `FICO_HOME`. Push keeps
/// at most 2,000 dependencies and 5 GiB, and removes the least recently used
/// first. These commands need no profile.
#[derive(Subcommand)]
pub(crate) enum Cache {
    Delete(Delete),
    Get(Get),
}

impl Cache {
    /// Runs the `fico cache` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Cache::Delete(command) => command.run().await,
            Cache::Get(command) => command.run().await,
        }
    }
}

/// Delete the cache and reset it to an empty state.
///
/// Deletes every cached dependency, after a confirmation that `--yes`
/// skips; without a terminal, `--yes` is required. This cannot be undone:
/// the next push downloads the dependencies again. Prints the number of
/// dependencies deleted and their size in bytes.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the cache, after a confirmation.

      $ fico cache delete

  - Delete the cache without asking for confirmation.

      $ fico cache delete --yes
",
)]
pub(crate) struct Delete {
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl Delete {
    /// Runs `fico cache delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let quiet = self.quiet.quiet;
        let home = config::home_dir()?;
        let info = cache::info(&home).await?;
        if info.num_dependencies == 0 {
            message::info(quiet, "The cache is already empty.");
            return Ok(json!({"deleted_dependencies": 0, "deleted_bytes": 0}));
        }
        let question = format!(
            "Delete the cache: {}, {}? This cannot be undone.",
            dependencies(info.num_dependencies),
            message::format_bytes(info.total_size_bytes)
        );
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(quiet, "Did not delete the cache.");
            return Ok(commands::declined());
        }
        let cleared = cache::clear(&home).await?;
        message::success(
            quiet,
            &format!(
                "Deleted {} ({}) from the cache.",
                dependencies(cleared.deleted_dependencies),
                message::format_bytes(cleared.deleted_bytes)
            ),
        );
        commands::json(cleared)
    }
}

/// `count` dependencies, as "1 dependency" or "2 dependencies".
fn dependencies(count: u64) -> String {
    match count {
        1 => "1 dependency".to_owned(),
        _ => format!("{count} dependencies"),
    }
}

/// Get general information about the cache.
///
/// Prints the cache's directory, the number of cached dependencies, the size
/// of every file in the cache in bytes, and the dependencies, most recently
/// used first: each with its key, name, version, Python version and
/// platform, when a push last used it, and the size of its compressed files
/// in bytes. An empty cache has no dependencies.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the cached dependencies and their sizes.

      $ fico cache get

  - Get the size of the cache in bytes, without the message.

      $ fico cache get --quiet | jq .total_size_bytes
",
)]
pub(crate) struct Get {
    #[command(flatten)]
    quiet: Quiet,
}

impl Get {
    /// Runs `fico cache get`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(self.quiet.quiet, "Getting the cache...");
        let info = cache::info(&config::home_dir()?).await?;
        commands::json(info)
    }
}
