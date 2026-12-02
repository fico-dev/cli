//! `fico decision platform account`: accounts (organizations).

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{AccountCreateParams, AccountUpdateParams};
use serde_json::Value;

use crate::Result;
use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Quiet, Yes};

/// Manage your account (organization) on the FICO platform.
///
/// An account is an organization on the FICO platform, with its members.
/// Use `fico decision platform sso` to manage the SSO configuration of the
/// account.
#[derive(Subcommand)]
pub(crate) enum Account {
    Create(Create),
    Delete(Delete),
    Get(Get),
    Update(Update),
}

impl Account {
    /// Runs the `fico decision platform account` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Account::Create(command) => command.run().await,
            Account::Delete(command) => command.run().await,
            Account::Get(command) => command.run().await,
            Account::Update(command) => command.run().await,
        }
    }
}

/// `--account-id`, which addresses an account.
#[derive(Debug, Args)]
pub(crate) struct Address {
    /// ID of the account.
    #[arg(long, env = "FICO_ACCOUNT_ID", value_name = "ACCOUNT_ID")]
    account_id: String,
}

/// Create an account.
///
/// Creates an account (an organization) under yours, with its
/// administrators, and returns it with its ID and members. Your account
/// needs an enabled SSO configuration: see `fico decision platform sso`.
/// Repeat `--admins` for each administrator; a value is never split at
/// commas.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create the account `Hare Logistics`, administered by `ana@example.com`.

      $ fico decision platform account create --name \"Hare Logistics\" \\
          --admins ana@example.com

  - Create the account `Hare Logistics`, administered by `ana@example.com` and
    `bo@example.com`.

      $ fico decision platform account create --name \"Hare Logistics\" \\
          --admins ana@example.com --admins bo@example.com

  - Create the account `Hare Logistics` with the profile `prod`.

      $ fico decision platform account create --name \"Hare Logistics\" \\
          --admins ana@example.com --profile prod
",
)]
pub(crate) struct Create {
    /// Name of the account.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: String,
    /// Email of an administrator of the account. Repeat it for each one.
    #[arg(long, value_name = "EMAIL", required = true)]
    admins: Vec<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform account create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let params = AccountCreateParams {
            name: self.name,
            admins: self.admins,
        };
        message::in_progress(self.quiet.quiet, "Creating account...");
        let result = configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .create_account(params)
            .await?;
        match &result.account_id {
            Some(id) => message::success(self.quiet.quiet, &format!("Created account `{id}`.")),
            None => message::success(self.quiet.quiet, "Created the account."),
        };
        commands::json(result)
    }
}

/// Delete an account.
///
/// Deletes the account, after a confirmation that `--yes` skips. You need
/// the administrator role on the account. This cannot be undone.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the account `hare-logistics`, after a confirmation.

      $ fico decision platform account delete --account-id hare-logistics

  - Delete the account `hare-logistics` without asking for confirmation.

      $ fico decision platform account delete --account-id hare-logistics --yes
",
)]
pub(crate) struct Delete {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl Delete {
    /// Runs `fico decision platform account delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let account = self.address.account_id;
        let question = format!("Delete account `{account}`? This cannot be undone.");
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete account `{account}`."),
            );
            return Ok(commands::declined());
        }
        configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .delete_account(&account)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Account `{account}` was not found."))
            })?;
        message::success(self.quiet.quiet, &format!("Deleted account `{account}`."));
        Ok(commands::done())
    }
}

/// Get an account, including its members.
///
/// Gets the account's ID and name, and its members, each with their email,
/// their role and whether their invitation is still pending.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the account `hare-logistics`.

      $ fico decision platform account get --account-id hare-logistics

  - Get the account `hare-logistics`, and save it to `account.json`.

      $ fico decision platform account get --account-id hare-logistics \\
          --output account.json
",
)]
pub(crate) struct Get {
    #[command(flatten)]
    address: Address,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Get {
    /// Runs `fico decision platform account get`.
    pub(crate) async fn run(self) -> Result<Value> {
        let account = self.address.account_id;
        message::in_progress(self.quiet.quiet, &format!("Getting account `{account}`..."));
        let result = configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .get_account(&account)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Account `{account}` was not found."))
            })?;
        commands::json(result)
    }
}

/// Update an account.
///
/// Renames the account, and returns the whole updated account. Every other
/// field keeps its value, members included. The name is the only field to
/// change, so the command fails without `--name`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Rename the account `hare-logistics` to `Hare Freight`.

      $ fico decision platform account update --account-id hare-logistics \\
          --name \"Hare Freight\"

  - Rename the account `hare-logistics`, and save the updated account to
    `account.json`.

      $ fico decision platform account update --account-id hare-logistics \\
          --name \"Hare Freight\" --output account.json
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    address: Address,
    /// New name of the account.
    #[arg(long, short = 'n', value_name = "NAME")]
    name: Option<String>,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform account update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let account = self.address.account_id;
        let params = AccountUpdateParams { name: self.name };
        message::in_progress(
            self.quiet.quiet,
            &format!("Updating account `{account}`..."),
        );
        let result = configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .update_account(&account, params)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Account `{account}` was not found."))
            })?;
        message::success(self.quiet.quiet, &format!("Updated account `{account}`."));
        commands::json(result)
    }
}
