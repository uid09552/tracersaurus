//! Composition root: parse arguments, initialize tracing, start the command.

mod cli;
mod config;
mod server;

use clap::Parser;
use tracing_subscriber::EnvFilter;

use crate::{
    cli::{Cli, Command},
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
    };

    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    tracing::info!(?config, "configuration loaded");

    match cli.command {
        Command::Serve(_) => server::serve(config).await,
    }
}
