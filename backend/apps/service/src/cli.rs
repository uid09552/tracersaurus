//! Command line definition. Parsing only: no business logic lives here.

use std::net::SocketAddr;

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
}

#[derive(Debug, Args)]
pub struct ServeArgs {
    /// Address to listen on. Loopback by default; set explicitly to expose the service.
    #[arg(long, env = "TRACERSAURUS_BIND", default_value = "127.0.0.1:8080")]
    pub bind: SocketAddr,

    /// Maximum request body size in bytes.
    #[arg(long, env = "TRACERSAURUS_MAX_BODY_BYTES", default_value_t = 1_048_576)]
    pub max_body_bytes: usize,

    /// Request timeout in seconds.
    #[arg(long, env = "TRACERSAURUS_REQUEST_TIMEOUT_SECS", default_value_t = 30)]
    pub request_timeout_secs: u64,
}

#[cfg(test)]
mod tests {
    use clap::{CommandFactory, Parser};

    use super::{Cli, Command};

    #[test]
    fn definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn serve_uses_loopback_by_default() {
        let cli = Cli::try_parse_from(["tracersaurus", "serve"]).unwrap();
        let Command::Serve(args) = cli.command;
        assert!(args.bind.ip().is_loopback());
        assert_eq!(args.bind.port(), 8080);
    }

    #[test]
    fn serve_rejects_bad_address() {
        assert!(Cli::try_parse_from(["tracersaurus", "serve", "--bind", "nope"]).is_err());
    }
}
