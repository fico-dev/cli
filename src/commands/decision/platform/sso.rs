//! `fico decision platform sso`: the SSO configuration of the account, and
//! its domains.

use std::path::PathBuf;

use clap::{Args, Subcommand};
use fico_sdk::decision::platform::{SsoCreateParams, SsoUpdateParams};
use serde_json::Value;

use crate::commands;
use crate::commands::configuration;
use crate::message;
use crate::options::{self, Profile, Quiet, Yes};
use crate::{Error, Result};

/// Manage SSO for your account (organization) on the FICO platform.
///
/// Single sign-on (SSO) lets the members of an account sign in through
/// their organization's identity provider, with SAML.
#[derive(Subcommand)]
pub(crate) enum Sso {
    Create(Create),
    Delete(Delete),
    Disable(Disable),
    #[command(subcommand)]
    Domain(Domain),
    Enable(Enable),
    Get(Get),
    Update(Update),
}

impl Sso {
    /// Runs the `fico decision platform sso` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Sso::Create(command) => command.run().await,
            Sso::Delete(command) => command.run().await,
            Sso::Disable(command) => command.run().await,
            Sso::Domain(command) => command.run().await,
            Sso::Enable(command) => command.run().await,
            Sso::Get(command) => command.run().await,
            Sso::Update(command) => command.run().await,
        }
    }
}

/// `--metadata-url/-u` and `--metadata-file/-f`: the identity provider's
/// SAML metadata document.
#[derive(Debug, Args)]
pub(crate) struct Metadata {
    /// URL of the identity provider's SAML metadata document.
    #[arg(long, short = 'u', value_name = "URL")]
    metadata_url: Option<String>,
    /// File with the identity provider's SAML metadata document, as XML.
    /// The command reads it and sends its content.
    #[arg(long, short = 'f', value_name = "FILE")]
    metadata_file: Option<PathBuf>,
}

impl Metadata {
    /// The URL, and the document read from the file.
    fn read(self) -> Result<(Option<String>, Option<String>)> {
        let document = match self.metadata_file {
            Some(path) => Some(std::fs::read_to_string(&path).map_err(|e| {
                Error::Failed(format!(
                    "Could not read `{}` for `--metadata-file`: {e}",
                    path.display()
                ))
            })?),
            None => None,
        };
        Ok((self.metadata_url, document))
    }
}

/// Create the SSO configuration of the account.
///
/// Creates the SSO configuration of your account from the identity
/// provider's SAML metadata: its URL, with `--metadata-url`, or its document,
/// with `--metadata-file`. Give one of them, not both. The SSO domain is the
/// domain of your email. SSO stays disabled unless `--enabled` is given;
/// enable it later with `fico decision platform sso enable`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Create the SSO configuration from the identity provider's metadata URL.

      $ fico decision platform sso create \\
          --metadata-url https://idp.example.com/metadata

  - Create the SSO configuration from the metadata document in `metadata.xml`,
    and enable SSO.

      $ fico decision platform sso create --metadata-file metadata.xml --enabled

  - Create the SSO configuration, and let users whose email is not in the SSO
    domain sign in too.

      $ fico decision platform sso create \\
          --metadata-url https://idp.example.com/metadata \\
          --allow-non-domain-users
",
)]
pub(crate) struct Create {
    /// Let users whose email is not in the SSO domain sign in too.
    #[arg(long)]
    allow_non_domain_users: bool,
    /// Enable SSO right away.
    #[arg(long)]
    enabled: bool,
    #[command(flatten)]
    metadata: Metadata,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Create {
    /// Runs `fico decision platform sso create`.
    pub(crate) async fn run(self) -> Result<Value> {
        let (metadata_url, metadata_document) = self.metadata.read()?;
        let params = SsoCreateParams {
            allow_non_domain_users: self.allow_non_domain_users,
            enabled: self.enabled,
            metadata_url,
            metadata_document,
        };
        message::in_progress(self.quiet.quiet, "Creating the SSO configuration...");
        configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .create_sso(params)
            .await
            .map_err(|error| {
                commands::already_exists(error, "The SSO configuration already exists.")
            })?;
        message::success(self.quiet.quiet, "Created the SSO configuration.");
        Ok(commands::done())
    }
}

/// Delete the SSO configuration of the account.
///
/// Deletes the SSO configuration of your account, after a confirmation that
/// `--yes` skips. You need the administrator role on the account. This
/// cannot be undone; create a new configuration with `fico decision platform
/// sso create`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Delete the SSO configuration, after a confirmation.

      $ fico decision platform sso delete

  - Delete the SSO configuration without asking for confirmation.

      $ fico decision platform sso delete --yes
",
)]
pub(crate) struct Delete {
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl Delete {
    /// Runs `fico decision platform sso delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let question = "Delete the SSO configuration? This cannot be undone.";
        if !message::confirmation(question, self.yes.yes).await? {
            message::info(self.quiet.quiet, "Did not delete the SSO configuration.");
            return Ok(commands::declined());
        }
        configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .delete_sso()
            .await
            .map_err(|error| commands::not_found(error, "The SSO configuration was not found."))?;
        message::success(self.quiet.quiet, "Deleted the SSO configuration.");
        Ok(commands::done())
    }
}

/// Disable SSO for the account.
///
/// Disables SSO for your account, after a confirmation that `--yes` skips.
/// The SSO configuration is kept: enable it again with `fico decision
/// platform sso enable`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Disable SSO, after a confirmation.

      $ fico decision platform sso disable

  - Disable SSO without asking for confirmation.

      $ fico decision platform sso disable --yes
",
)]
pub(crate) struct Disable {
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl Disable {
    /// Runs `fico decision platform sso disable`.
    pub(crate) async fn run(self) -> Result<Value> {
        let question = "Disable SSO for this account?";
        if !message::confirmation(question, self.yes.yes).await? {
            message::info(self.quiet.quiet, "Did not disable the SSO configuration.");
            return Ok(commands::declined());
        }
        message::in_progress(self.quiet.quiet, "Disabling the SSO configuration...");
        configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .disable_sso()
            .await
            .map_err(|error| commands::not_found(error, "The SSO configuration was not found."))?;
        message::success(self.quiet.quiet, "Disabled the SSO configuration.");
        Ok(commands::done())
    }
}

/// Manage the SSO domains of your account (organization).
///
/// Mapped domains send the users of more email domains to your identity
/// provider, for federated sign-in.
#[derive(Subcommand)]
pub(crate) enum Domain {
    Delete(DomainDelete),
}

impl Domain {
    /// Runs the `fico decision platform sso domain` command.
    pub(crate) async fn run(self) -> Result<Value> {
        match self {
            Domain::Delete(command) => command.run().await,
        }
    }
}

/// Remove a domain from the SSO configuration of the account.
///
/// Removes a mapped domain, after a confirmation that `--yes` skips, so that
/// users with an email in that domain no longer sign in through your
/// identity provider. `fico decision platform sso get` lists the mapped
/// domains.
#[derive(Args)]
#[command(
    name = "delete",
    args = options::general(),
    after_long_help = "\
Examples:

  - Remove the domain `example.com`, after a confirmation.

      $ fico decision platform sso domain delete --domain example.com

  - Remove the domain `example.com` without asking for confirmation.

      $ fico decision platform sso domain delete --domain example.com --yes
",
)]
pub(crate) struct DomainDelete {
    /// Email domain to remove, e.g. `example.com`.
    #[arg(long, value_name = "DOMAIN")]
    domain: String,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl DomainDelete {
    /// Runs `fico decision platform sso domain delete`.
    pub(crate) async fn run(self) -> Result<Value> {
        let domain = self.domain;
        let question = format!("Delete domain `{domain}`? This cannot be undone.");
        if !message::confirmation(&question, self.yes.yes).await? {
            message::info(
                self.quiet.quiet,
                &format!("Did not delete domain `{domain}`."),
            );
            return Ok(commands::declined());
        }
        configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .delete_sso_domain(&domain)
            .await
            .map_err(|error| {
                commands::not_found(error, &format!("Domain `{domain}` was not found."))
            })?;
        message::success(self.quiet.quiet, &format!("Deleted domain `{domain}`."));
        Ok(commands::done())
    }
}

/// Enable SSO for the account.
///
/// Enables SSO for your account, after a confirmation that `--yes` skips,
/// so that its members sign in through the identity provider. Disable it
/// with `fico decision platform sso disable`.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Enable SSO, after a confirmation.

      $ fico decision platform sso enable

  - Enable SSO without asking for confirmation.

      $ fico decision platform sso enable --yes
",
)]
pub(crate) struct Enable {
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    yes: Yes,
    #[command(flatten)]
    quiet: Quiet,
}

impl Enable {
    /// Runs `fico decision platform sso enable`.
    pub(crate) async fn run(self) -> Result<Value> {
        let question = "Enable SSO for this account?";
        if !message::confirmation(question, self.yes.yes).await? {
            message::info(self.quiet.quiet, "Did not enable the SSO configuration.");
            return Ok(commands::declined());
        }
        message::in_progress(self.quiet.quiet, "Enabling the SSO configuration...");
        configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .enable_sso()
            .await
            .map_err(|error| commands::not_found(error, "The SSO configuration was not found."))?;
        message::success(self.quiet.quiet, "Enabled the SSO configuration.");
        Ok(commands::done())
    }
}

/// Get the SSO configuration of the account.
///
/// Gets whether SSO is enabled, whether users whose email is not in the SSO
/// domain may sign in, the identity provider's metadata URL or document, and
/// the mapped domains.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Get the SSO configuration.

      $ fico decision platform sso get

  - Get the SSO configuration, and save it to `sso.json`.

      $ fico decision platform sso get --output sso.json
",
)]
pub(crate) struct Get {
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Get {
    /// Runs `fico decision platform sso get`.
    pub(crate) async fn run(self) -> Result<Value> {
        message::in_progress(self.quiet.quiet, "Getting the SSO configuration...");
        let result = configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .get_sso()
            .await
            .map_err(|error| commands::not_found(error, "The SSO configuration was not found."))?;
        commands::json(result)
    }
}

/// Update the SSO configuration of the account.
///
/// Changes only the fields that its options set, and keeps the others. A
/// new metadata URL or document replaces the current one, so the
/// configuration can switch from one to the other; give one of them, not
/// both. The command fails when no option sets a field.
#[derive(Args)]
#[command(
    args = options::general(),
    after_long_help = "\
Examples:

  - Replace the SSO metadata with the document in `metadata.xml`.

      $ fico decision platform sso update --metadata-file metadata.xml

  - Replace the SSO metadata with the identity provider's metadata URL.

      $ fico decision platform sso update \\
          --metadata-url https://idp.example.com/metadata

  - Let only users whose email is in the SSO domain sign in.

      $ fico decision platform sso update --no-allow-non-domain-users
",
)]
pub(crate) struct Update {
    #[command(flatten)]
    metadata: Metadata,
    /// Enable SSO.
    #[arg(long, conflicts_with = "no_enabled")]
    enabled: bool,
    /// Disable SSO.
    #[arg(long)]
    no_enabled: bool,
    /// Let users whose email is not in the SSO domain sign in too.
    #[arg(long, conflicts_with = "no_allow_non_domain_users")]
    allow_non_domain_users: bool,
    /// Let only users whose email is in the SSO domain sign in.
    #[arg(long)]
    no_allow_non_domain_users: bool,
    #[command(flatten)]
    profile: Profile,
    #[command(flatten)]
    quiet: Quiet,
}

impl Update {
    /// Runs `fico decision platform sso update`.
    pub(crate) async fn run(self) -> Result<Value> {
        let (metadata_url, metadata_document) = self.metadata.read()?;
        let params = SsoUpdateParams {
            metadata_url,
            metadata_document,
            enabled: options::either(self.enabled, self.no_enabled),
            allow_non_domain_users: options::either(
                self.allow_non_domain_users,
                self.no_allow_non_domain_users,
            ),
        };
        message::in_progress(self.quiet.quiet, "Updating the SSO configuration...");
        configuration::platform(&self.profile, self.quiet.quiet)
            .await?
            .update_sso(params)
            .await
            .map_err(|error| commands::not_found(error, "The SSO configuration was not found."))?;
        message::success(self.quiet.quiet, "Updated the SSO configuration.");
        Ok(commands::done())
    }
}
