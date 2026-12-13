//! Command line definition. Parsing only: no business logic lives here.

use std::{collections::BTreeMap, net::SocketAddr, path::PathBuf};

use clap::{Args, Parser, Subcommand};

/// Tracersaurus: release traceability service.
#[derive(Debug, Parser)]
#[command(name = "tracersaurus", version, about, arg_required_else_help = true)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run the HTTP server.
    Serve(ServeArgs),
    /// Apply pending database migrations and exit.
    Migrate(MigrateArgs),
    /// Manage tenants (ADR 0015). Prints results on stdout, diagnostics on stderr.
    Tenant(TenantArgs),
}

#[derive(Debug, Args)]
pub struct TenantArgs {
    /// TOML configuration file (also `TRACERSAURUS_CONFIG`).
    #[arg(long, env = "TRACERSAURUS_CONFIG", value_name = "FILE", global = true)]
    pub config: Option<PathBuf>,

    #[command(subcommand)]
    pub command: TenantCommand,
}

#[derive(Debug, Subcommand)]
pub enum TenantCommand {
    /// Register a tenant and print its id. Fails if the name is taken.
    Create {
        /// Tenant name: 3 to 63 lowercase letters, digits and '-', starting
        /// with a letter. It must equal the token's tenant claim.
        name: String,
        /// Name shown in the UI (up to 200 characters).
        #[arg(long)]
        display_name: Option<String>,
    },
    /// List tenants: name, id and creation time, tab-separated.
    List,
}

#[derive(Debug, Args)]
pub struct MigrateArgs {
    /// TOML configuration file (also `TRACERSAURUS_CONFIG`).
    #[arg(long, env = "TRACERSAURUS_CONFIG", value_name = "FILE")]
    pub config: Option<PathBuf>,
}

/// Flags have the last word over the file and the environment. Secrets such as
/// the database URL have no flag, because command lines show up in process lists.
#[derive(Debug, Args)]
pub struct ServeArgs {
    /// TOML configuration file (also `TRACERSAURUS_CONFIG`).
    #[arg(long, env = "TRACERSAURUS_CONFIG", value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Address to listen on (default 127.0.0.1:8080). Set it explicitly to expose the service.
    #[arg(long)]
    pub bind: Option<SocketAddr>,

    /// Maximum request body size in bytes (default 1048576).
    #[arg(long)]
    pub max_body_bytes: Option<usize>,

    /// Request timeout in seconds (default 30).
    #[arg(long)]
    pub request_timeout_secs: Option<u64>,
}

impl ServeArgs {
    /// The flags that were given, as configuration values by key.
    pub fn flags(&self) -> BTreeMap<&'static str, String> {
        let mut flags = BTreeMap::new();
        if let Some(bind) = self.bind {
            flags.insert("bind", bind.to_string());
        }
        if let Some(bytes) = self.max_body_bytes {
            flags.insert("max_body_bytes", bytes.to_string());
        }
        if let Some(secs) = self.request_timeout_secs {
            flags.insert("request_timeout_secs", secs.to_string());
        }
        flags
    }
}

#[cfg(test)]
mod tests {
    use clap::{CommandFactory, Parser};

    use super::{Cli, Command, ServeArgs, TenantArgs, TenantCommand};

    fn serve_args(cli: Cli) -> Option<ServeArgs> {
        match cli.command {
            Command::Serve(args) => Some(args),
            Command::Migrate(_) | Command::Tenant(_) => None,
        }
    }

    #[test]
    fn definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn serve_without_flags_sets_no_values() {
        let cli = Cli::try_parse_from(["tracersaurus", "serve"]).unwrap();
        let args = serve_args(cli).unwrap();
        assert!(args.flags().is_empty());
    }

    #[test]
    fn serve_flags_become_configuration_values() {
        let cli = Cli::try_parse_from([
            "tracersaurus",
            "serve",
            "--bind",
            "127.0.0.1:9000",
            "--max-body-bytes",
            "2048",
            "--request-timeout-secs",
            "7",
        ])
        .unwrap();
        let args = serve_args(cli).unwrap();
        let flags = args.flags();
        assert_eq!(
            flags.get("bind").map(String::as_str),
            Some("127.0.0.1:9000")
        );
        assert_eq!(
            flags.get("max_body_bytes").map(String::as_str),
            Some("2048")
        );
        assert_eq!(
            flags.get("request_timeout_secs").map(String::as_str),
            Some("7")
        );
    }

    #[test]
    fn migrate_takes_only_a_config_file() {
        let cli = Cli::try_parse_from(["tracersaurus", "migrate", "--config", "x.toml"]).unwrap();
        assert!(matches!(cli.command, Command::Migrate(_)));
        assert!(Cli::try_parse_from(["tracersaurus", "migrate", "--database-url", "x"]).is_err());
    }

    #[test]
    fn there_is_no_flag_for_secrets_or_dev_mode_yet() {
        for flag in ["--database-url", "--dev-mode"] {
            assert!(
                Cli::try_parse_from(["tracersaurus", "serve", flag, "x"]).is_err(),
                "{flag}"
            );
        }
    }

    #[test]
    fn tenant_commands_parse() {
        let cli = Cli::try_parse_from([
            "tracersaurus",
            "tenant",
            "create",
            "acme",
            "--display-name",
            "Acme Inc",
        ])
        .unwrap();
        match cli.command {
            Command::Tenant(TenantArgs {
                command: TenantCommand::Create { name, display_name },
                ..
            }) => {
                assert_eq!(name, "acme");
                assert_eq!(display_name.as_deref(), Some("Acme Inc"));
            }
            other => unreachable!("{other:?}"),
        }
        assert!(Cli::try_parse_from(["tracersaurus", "tenant", "list"]).is_ok());
        assert!(Cli::try_parse_from(["tracersaurus", "tenant", "create"]).is_err());
        assert!(Cli::try_parse_from(["tracersaurus", "tenant", "delete", "acme"]).is_err());
    }

    #[test]
    fn serve_rejects_bad_address() {
        assert!(Cli::try_parse_from(["tracersaurus", "serve", "--bind", "nope"]).is_err());
    }
}
