//! Composition root: parse arguments, initialize tracing, start the command.

mod auth;
mod cli;
mod config;
mod database;
mod devmode;
mod jwks;
mod server;
mod tenants;
mod tls;
#[cfg(test)]
mod tls_testing;
#[cfg(test)]
mod webhook_delivery_tests;
mod webhook_sender;
mod webhooks;
mod worker;

use clap::Parser;
use tracing_subscriber::{EnvFilter, fmt::writer::BoxMakeWriter};

use crate::{
    cli::{Cli, Command, MigrateArgs, TenantArgs},
    config::Sources,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    // Configuration is read and validated before anything else starts, so an
    // invalid value stops the process with a message and a non-zero exit.
    let config = match &cli.command {
        Command::Serve(args) => config::load(Sources {
            file: args.config.as_deref().map(config::read_file).transpose()?,
            env: Sources::env_from_process(),
            flags: args.flags(),
        })?,
        Command::Migrate(MigrateArgs { config })
        | Command::Worker(MigrateArgs { config })
        | Command::Tenant(TenantArgs { config, .. }) => config::load(Sources {
            file: config.as_deref().map(config::read_file).transpose()?,
            env: Sources::env_from_process(),
            flags: Default::default(),
        })?,
    };

    // Tenant commands print their result on stdout, so their logs go to stderr.
    let writer = if matches!(cli.command, Command::Tenant(_)) {
        BoxMakeWriter::new(std::io::stderr)
    } else {
        BoxMakeWriter::new(std::io::stdout)
    };

    tracing_subscriber::fmt()
        .json()
        .with_writer(writer)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    tracing::info!(?config, "configuration loaded");

    match cli.command {
        Command::Serve(args) => server::serve(config, args.dev_mode.then(|| args.dev_role())).await,
        Command::Migrate(_) => database::migrate(&config).await,
        Command::Worker(_) => worker::run(&config).await,
        Command::Tenant(args) => tenants::run(&config, args.command).await,
    }
}
