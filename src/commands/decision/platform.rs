//! `fico decision platform`: the decision capability on the FICO platform.

use clap::Subcommand;
use serde_json::Value;

use crate::Result;

pub(crate) mod acceptance;
pub(crate) mod account;
pub(crate) mod build;
pub(crate) mod data;
pub(crate) mod ensemble;
pub(crate) mod environment;
pub(crate) mod input_set;
pub(crate) mod managed_input;
pub(crate) mod run;
pub(crate) mod scenario;
pub(crate) mod secrets;
pub(crate) mod shadow;
pub(crate) mod sso;
pub(crate) mod switchback;
pub(crate) mod upload;
pub(crate) mod workspace;

/// Interact with the FICO platform, which deploys and runs decision models.
///
/// The FICO platform hosts workspaces: it builds their decision models, runs
/// them in environments, and tests them against each other with
/// experiments.
#[derive(Subcommand)]
pub(crate) enum Platform {
    #[command(subcommand)]
    Acceptance(acceptance::Acceptance),
    #[command(subcommand)]
    Account(account::Account),
    #[command(subcommand)]
    Build(build::Build),
    #[command(subcommand)]
    Data(data::Data),
    #[command(subcommand)]
    Ensemble(ensemble::Ensemble),
    #[command(subcommand)]
    Environment(environment::Environment),
    #[command(subcommand)]
    InputSet(input_set::InputSet),
    #[command(subcommand)]
    ManagedInput(managed_input::ManagedInput),
    #[command(subcommand)]
    Run(run::Run),
    #[command(subcommand)]
    Scenario(scenario::Scenario),
    #[command(subcommand)]
    Secrets(secrets::Secrets),
    #[command(subcommand)]
    Shadow(shadow::Shadow),
    #[command(subcommand)]
    Sso(sso::Sso),
    #[command(subcommand)]
    Switchback(switchback::Switchback),
    #[command(subcommand)]
    Upload(upload::Upload),
    #[command(subcommand)]
    Workspace(workspace::Workspaces),
}

impl Platform {
    /// Runs the `fico decision platform` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Platform::Acceptance(command) => command.run().await,
            Platform::Account(command) => command.run().await,
            Platform::Build(command) => command.run().await,
            Platform::Data(command) => command.run().await,
            Platform::Ensemble(command) => command.run().await,
            Platform::Environment(command) => command.run().await,
            Platform::InputSet(command) => command.run().await,
            Platform::ManagedInput(command) => command.run().await,
            Platform::Run(command) => command.run().await,
            Platform::Scenario(command) => command.run().await,
            Platform::Secrets(command) => command.run().await,
            Platform::Shadow(command) => command.run().await,
            Platform::Sso(command) => command.run().await,
            Platform::Switchback(command) => command.run().await,
            Platform::Upload(command) => command.run().await,
            Platform::Workspace(command) => command.run().await,
        }
    }
}
