//! `fico version`.

use clap::Args;
use serde_json::{Map, Value};

use crate::Result;
use crate::options::{self, Quiet};

/// Show the version of the FICO CLI.
///
/// Shows the version of the FICO CLI, the version of the FICO SDK it is
/// built with, the git commit it is built from and its target. `fico
/// --version` and `fico -v` print the same.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Show the version of the FICO CLI.

      $ fico version
",
)]
pub(crate) struct Version {
    #[command(flatten)]
    quiet: Quiet,
}

impl Version {
    /// Runs `fico version`.
    pub(crate) fn run(self) -> Result<Value> {
        result()
    }
}

/// The result of `fico version` and `--version/-v`: the commit and the
/// target that `build.rs` passes, the SDK's version and the crate's.
pub(crate) fn result() -> Result<Value> {
    // Inserted in sorted order, so the keys stay sorted even if a dependency
    // turns on serde_json's `preserve_order`.
    let mut version = Map::new();
    version.insert("commit".into(), env!("FICO_COMMIT").into());
    version.insert("sdk_version".into(), fico_sdk::VERSION.into());
    version.insert("target".into(), env!("FICO_TARGET").into());
    version.insert("version".into(), env!("CARGO_PKG_VERSION").into());
    Ok(Value::Object(version))
}
