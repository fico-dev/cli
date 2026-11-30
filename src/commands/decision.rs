//! `fico decision`: the decision capability.

use clap::Subcommand;
use serde_json::Value;

use crate::Result;

pub(crate) mod init;
pub(crate) mod local;
pub(crate) mod manifest;
pub(crate) mod platform;

/// Build, run and deploy decision models.
///
/// A decision model is code that takes an input, such as orders and
/// vehicles, and makes a decision, such as routes. A workspace holds a model
/// and its `workspace.yaml` manifest. Run it on this machine with `fico
/// decision local`, and push it to the FICO platform with `fico decision
/// platform`, which runs and tests it at scale.
#[derive(Subcommand)]
pub(crate) enum Decision {
    Init(init::Init),
    #[command(subcommand)]
    Local(local::Local),
    #[command(subcommand)]
    Manifest(manifest::Manifest),
    #[command(subcommand)]
    Platform(platform::Platform),
}

impl Decision {
    /// Runs the `fico decision` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Decision::Init(command) => command.run().await,
            Decision::Local(command) => command.run().await,
            Decision::Manifest(command) => command.run().await,
            Decision::Platform(command) => command.run().await,
        }
    }
}
